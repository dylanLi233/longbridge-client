use super::{data_empty, data_login};
use std::collections::BTreeSet;

use gpui_kit::base::InteractiveElementExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, IndexPath, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    dock::{DockAreaState, DockPlacement, DockState, PanelInfo, PanelState},
    h_flex,
    resizable::{h_resizable, resizable_panel, ResizableState},
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    scroll::{ScrollableElement as _, Scrollbar, ScrollbarMode},
    searchable_list::SearchableListItem,
    select::{Select, SelectEvent, SelectState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{
    layout_store::LayoutPage,
    panels::{depth::{DepthPanel, render_depth_levels}, news::render_news_article},
    prefs::{
        MarketFilter, brand_accent, change_color, format_change_percent, format_compact_cn, parse_change_percent,
        trade_status_label,
    },
    store::{
        ScopeOption, OfficialFilter, QuoteStoreEntity, QuoteStoreUiEvent, ScreenerFundamentals, ScreenerMarket,
        ScreenerQuotePreview, DEFAULT_RETURNS, RemoteData, search_body,
    },
};

mod model;
mod saved;

use model::{
    CUSTOM, FILTER_FIELDS, FilterGroup, GAINERS, GROUPS, Metric, ResultRow, Strategy, Thresholds,
    invalid_range, presets, supports_deepseek,
};
use saved::SavedStrategy;

#[derive(Debug, Clone)]
pub enum ScreenerViewEvent {
    OpenStock(String),
    LayoutChanged,
}

actions!(lb_screener, [CreateCustomStrategy, SaveNewStrategy, SaveExistingStrategy, ToggleRightPanel, ToggleLandingPanel]);

#[derive(Clone, Copy, PartialEq, Eq)]
enum PreviewTab {
    Quotes,
    News,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResultColumns {
    Overview,
    Group(FilterGroup),
}

impl ResultColumns {
    fn label(self) -> &'static str {
        match self {
            Self::Overview => "概览",
            Self::Group(group) => group.label(),
        }
    }
}

const SCOPE_LABELS: [&str; 2] = ["行业", "主题和概念"];

impl SearchableListItem for ScopeOption {
    type Value = u64;
    fn title(&self) -> SharedString { self.name.clone().into() }
    fn value(&self) -> &u64 { &self.id }
}

impl SearchableListItem for MarketFilter {
    type Value = Self;

    fn title(&self) -> SharedString {
        match self {
            Self::Us => "美国",
            Self::Hk => "香港",
            Self::Cn => "沪深",
            market => market.label(),
        }
        .into()
    }

    fn value(&self) -> &Self {
        self
    }
}

#[derive(Clone, Copy)]
struct ActiveStrategy {
    preset: Strategy,
    market: MarketFilter,
    saved_index: Option<usize>,
}

fn published_strategy_name(preset: Strategy) -> String {
    match preset.label {
        "高股息稳健成长" => "高股息的稳健成长公司".to_owned(),
        "高质量盈利公司" => "高质量盈利的公司".to_owned(),
        name => name.chars().filter(|ch| !ch.is_whitespace()).collect(),
    }
}

fn published_preset(items: &[crate::store::OfficialStrategy], preset: Strategy) -> Option<(&crate::store::OfficialStrategy, Thresholds)> {
    let name = published_strategy_name(preset);
    let mut matches = items.iter().filter(|item| item.name.chars().filter(|ch| !ch.is_whitespace()).eq(name.chars()));
    let item = matches.next()?;
    if matches.next().is_some() || item.filter.tags.is_empty() == preset.deepseek_only
        || (item.filter.filters.is_empty() && item.filter.tags.is_empty()) { return None; }
    Some((item, model::published_thresholds(&item.filter.filters)?))
}

const RESULTS_PER_PAGE: usize = 50;
const INDUSTRY_KEY: &str = "filter_industry";

const QUICK_SHORTCUTS: &[&str] = &[
    "港股低估值",
    "美股低估值",
    "沪深高股息",
    "港股DeepSeek 概念",
];

pub struct ScreenerView {
    store: Entity<QuoteStoreEntity>,
    market: Entity<SelectState<Vec<MarketFilter>>>,
    strategy: Option<ActiveStrategy>,
    saved_strategies: Vec<SavedStrategy>,
    save_feedback: Option<Result<&'static str, String>>,
    thresholds: Thresholds,
    deepseek_only: bool,
    inputs: [Entity<InputState>; FILTER_FIELDS.len()],
    error: Option<String>,
    scope_tab: bool,
    scope: [Option<ScopeOption>; 2],
    scope_inputs: [Entity<SelectState<Vec<ScopeOption>>>; 2],
    scope_market: Option<ScreenerMarket>,
    filter_group: FilterGroup,
    editing_financial_range: Option<Metric>,
    columns: ResultColumns,
    split: Entity<ResizableState>,
    table_scroll: ScrollHandle,
    results_revision: usize,
    page: usize,
    sort_key: &'static str,
    sort_ascending: bool,
    user_sorted: bool,
    selected_symbol: Option<String>,
    last_result_quote: Option<lb_contract::Quote>,
    checked_symbols: BTreeSet<String>,
    watchlist_feedback: Option<String>,
    shortcut_input: Entity<InputState>,
    shortcut_error: bool,
    right_panel_open: bool,
    landing_quote_override: Option<bool>,
    preview_tab: PreviewTab,
    preview_trades: Entity<DepthPanel>,
    preview_symbol: Option<String>,
    preview_data: Option<Result<ScreenerQuotePreview, String>>,
    preview_task: Option<Task<()>>,
    /// 官方选股器服务端结果（Own 一份，`ResultRow` 借用它）
    official: OfficialScreenerState,
    /// 搜索防抖任务：输入停 400ms 再发，避免每个按键打一次接口
    search_task: Option<gpui::Task<()>>,
    _subscriptions: Vec<Subscription>,
}

/// 官方选股器（服务端筛选）的视图侧状态
#[derive(Default)]
struct OfficialScreenerState {
    quotes: Vec<lb_contract::Quote>,
    fundamentals: Vec<ScreenerFundamentals>,
    total: usize,
}

impl EventEmitter<ScreenerViewEvent> for ScreenerView {}

impl ScreenerView {
    pub fn new(
        store: Entity<QuoteStoreEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let inputs =
            std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx).placeholder("不限")));
        let shortcut_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("例如：美股低估值"));
        let market = cx.new(|cx| {
            SelectState::new(
                vec![MarketFilter::Us, MarketFilter::Hk, MarketFilter::Sg, MarketFilter::Cn],
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let mut subscriptions = vec![
            cx.subscribe_in(&store, window, |this, _, event: &QuoteStoreUiEvent, window, cx| {
                if matches!(
                    event,
                    QuoteStoreUiEvent::QuotesUpdated
                        | QuoteStoreUiEvent::DepthUpdated
                        | QuoteStoreUiEvent::SidePanelsChanged
                        | QuoteStoreUiEvent::WatchlistChanged
                        | QuoteStoreUiEvent::SessionChanged
                        | QuoteStoreUiEvent::ScreenerChanged
                ) {
                    if let QuoteStoreUiEvent::ScreenerChanged = event {
                        this.sync_official_result(cx);
                        if this.scope_market != Some(Self::official_market(this.market(cx))) { this.sync_scope(window, cx); }
                        let store = this.store.read(cx);
                        if this.deepseek_only
                            && this.strategy.is_some()
                            && this.search_task.is_none()
                            && matches!(store.screener_result(), crate::store::RemoteData::Idle)
                            && store.logged_in()
                            && Self::deepseek_tags(store, Self::official_market(this.market(cx))).is_some()
                        {
                            this.schedule_search(cx, true);
                        }
                    }
                    if matches!(event, QuoteStoreUiEvent::SessionChanged) {
                        if this.store.read(cx).logged_in() {
                            let store = this.store.read(cx);
                            if matches!(store.screener_strategies(), crate::store::RemoteData::Idle | crate::store::RemoteData::LoginRequired) {
                                this.store.update(cx, |store, cx| store.load_screener_strategies(cx));
                            }
                        }
                        this.load_preview(cx);
                        this.load_indicator_counts(cx);
                        this.schedule_search(cx, true);
                    }
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &market,
                window,
                |this, _, event: &SelectEvent<Vec<MarketFilter>>, window, cx| {
                    if let SelectEvent::Confirm(Some(market)) = event {
                        this.change_market(*market, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &shortcut_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.apply_shortcut(window, cx);
                    }
                },
            ),
        ];
        let scope_inputs = std::array::from_fn(|_| cx.new(|cx| {
            SelectState::new(Vec::<ScopeOption>::new(), None, window, cx).searchable(true)
        }));
        for (index, input) in scope_inputs.iter().enumerate() {
            subscriptions.push(cx.subscribe_in(input, window, move |this, _, event: &SelectEvent<Vec<ScopeOption>>, _, cx| {
                let SelectEvent::Confirm(value) = event;
                this.scope[index] = value.and_then(|id| {
                    this.scope_options(index, cx)?.iter().find(|option| option.id == id).cloned()
                });
                if index == 1 {
                    this.deepseek_only = false;
                }
                this.save_feedback = None;
                this.schedule_search(cx, true);
                cx.notify();
            }));
        }
        for input in &inputs {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                        this.save_feedback = None;
                        this.apply_filters(cx);
                    }
                },
            ));
        }

        let (saved_strategies, save_feedback) =
            match saved::strategy_path().and_then(|path| saved::load(&path)) {
                Ok(strategies) => (strategies, None),
                Err(error) => (Vec::new(), Some(Err(error.to_string()))),
            };
        store.update(cx, |store, cx| store.load_screener_strategies(cx));
        let preview_trades = cx.new(|cx| DepthPanel::for_screener(store.clone(), window, cx));
        Self {
            store,
            market,
            strategy: None,
            saved_strategies,
            save_feedback,
            thresholds: [None; FILTER_FIELDS.len()],
            deepseek_only: false,
            inputs,
            error: None,
            scope_tab: true, scope: [None, None], scope_inputs, scope_market: None,
            filter_group: FilterGroup::Quotes,
            editing_financial_range: None,
            columns: ResultColumns::Overview,
            split: cx.new(|_| ResizableState::default()),
            table_scroll: ScrollHandle::new(),
            results_revision: 0,
            page: 0,
            sort_key: Metric::Change.official_key(),
            sort_ascending: false,
            user_sorted: false,
            selected_symbol: None,
            last_result_quote: None,
            checked_symbols: BTreeSet::new(),
            watchlist_feedback: None,
            shortcut_input,
            shortcut_error: false,
            right_panel_open: true,
            landing_quote_override: None,
            preview_tab: PreviewTab::Quotes,
            preview_trades,
            preview_symbol: None,
            preview_data: None,
            preview_task: None,
            official: OfficialScreenerState::default(),
            search_task: None,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn restore_layout(&mut self, state: DockAreaState) {
        if let Some(right) = state.right_dock.filter(|dock| dock.placement() == DockPlacement::Right) {
            self.right_panel_open = right.open();
            let tabs = right.panel();
            self.preview_tab = tabs.info.active_index()
                .and_then(|index| tabs.children.get(index))
                .filter(|tab| tab.panel_name == "news")
                .map_or(PreviewTab::Quotes, |_| PreviewTab::News);
        }
        self.landing_quote_override = state.center.children.first()
            .and_then(|tabs| tabs.children.iter().find(|panel| panel.panel_name == "screener"))
            .and_then(|panel| match &panel.info {
                PanelInfo::Panel(info) => info.get("landing_quote_override")?.as_bool(),
                _ => None,
            });
    }

    pub(crate) fn layout_state(&self, window: &Window, cx: &App) -> DockAreaState {
        let tab = |children, active_index| PanelState {
            panel_name: "TabPanel".to_owned(), children,
            info: PanelInfo::tabs(active_index),
        };
        let mut page = PanelState::new("screener");
        page.info = PanelInfo::panel(serde_json::json!({
            "landing_quote_override": self.landing_quote_override,
        }));
        let viewport_rems = window.viewport_size().width / window.rem_size();
        let quote_mode = self.show_quote_panel(cx);
        let right_width = if !quote_mode {
            window.rem_size() * 14.
        } else if viewport_rems < 78. {
            window.rem_size() * 16.
        } else {
            window.rem_size() * 18.
        };
        DockAreaState {
            version: Some(LayoutPage::Screener.version()),
            center: PanelState {
                panel_name: "StackPanel".to_owned(),
                children: vec![tab(vec![page], 0)],
                info: PanelInfo::stack(vec![(window.viewport_size().width - right_width).max(px(1.))], Axis::Horizontal),
            },
            right_dock: Some(DockState::new(
                tab(vec![PanelState::new("quotes"), PanelState::new("news")], usize::from(self.preview_tab == PreviewTab::News)),
                DockPlacement::Right, right_width, self.right_panel_open,
            )),
            ..Default::default()
        }
    }

    pub(crate) fn reset_layout(&mut self, cx: &mut Context<Self>) {
        self.right_panel_open = true;
        self.landing_quote_override = None;
        self.preview_tab = PreviewTab::Quotes;
        self.layout_changed(cx);
    }

    fn toggle_right_panel(&mut self, cx: &mut Context<Self>) {
        self.right_panel_open = !self.right_panel_open;
        self.layout_changed(cx);
    }

    fn layout_changed(&self, cx: &mut Context<Self>) {
        cx.emit(ScreenerViewEvent::LayoutChanged);
        cx.notify();
    }

    pub(crate) fn show_landing(&mut self, cx: &mut Context<Self>) {
        if self.strategy.take().is_some() {
            self.save_feedback = None;
            self.schedule_search(cx, true);
            cx.notify();
        }
        self.refresh_landing_strategies(cx);
    }

    pub(crate) fn refresh_landing_strategies(&self, cx: &mut Context<Self>) {
        if self.strategy.is_none() {
            self.refresh_strategies(false, cx);
        }
    }

    fn refresh_strategies(&self, force: bool, cx: &mut Context<Self>) {
        let market = Self::official_market(self.market(cx));
        self.store.update(cx, |store, cx| store.refresh_screener_strategies(market, force, cx));
    }

    pub(crate) fn show_snapshot_market(&mut self, market: MarketFilter, window: &mut Window, cx: &mut Context<Self>) {
        self.market.update(cx, |select, cx| select.set_selected_value(&market, window, cx));
        self.change_market(market, window, cx);
    }

    fn market(&self, cx: &App) -> MarketFilter {
        self.market
            .read(cx)
            .selected_value()
            .copied()
            .unwrap_or(MarketFilter::Hk)
    }

    /// 本地市场 → 官方选股器市场码。CN 覆盖沪深（和 `screener_market_cn` 一致）
    fn official_market(market: MarketFilter) -> ScreenerMarket {
        match market {
            MarketFilter::Us => ScreenerMarket::Us,
            MarketFilter::Hk => ScreenerMarket::Hk,
            MarketFilter::Sg => ScreenerMarket::Sg,
            _ => ScreenerMarket::Cn,
        }
    }

    /// 把 store 里的服务端结果同步到视图（`ResultRow` 要借用，所以 Own 一份）
    fn sync_official_result(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let Some(result) = store.screener_result().value() else {
            self.official = OfficialScreenerState::default();
            return;
        };
        let last_page = result.total.saturating_sub(1) / RESULTS_PER_PAGE;
        if self.page > last_page && result.hits.is_empty() {
            self.search_page(last_page, true, cx);
            return;
        }
        self.official.total = result.total;
        self.official.quotes = result
            .hits
            .iter()
            .map(|hit| lb_contract::Quote {
                symbol: hit.symbol.clone(),
                name: hit.name.clone(),
                last_done: hit.price.clone().unwrap_or_default(),
                change_percent: format!("{:.6}", hit.fundamentals.change / 100.0),
                turnover: hit.fundamentals.turnover_yuan,
                volume: hit.fundamentals.volume as u64,
                ..Default::default()
            })
            .collect();
        self.official.fundamentals = result.hits.iter().map(|hit| hit.fundamentals.clone()).collect();
    }

    fn scope_options<'a>(&self, index: usize, cx: &'a App) -> Option<&'a Vec<ScopeOption>> {
        self.store.read(cx).screener_strategies().value()?.scope
            .get(&Self::official_market(self.market(cx)))?[index].as_ref()
    }

    fn sync_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let market = Self::official_market(self.market(cx));
        for (index, input) in self.scope_inputs.iter().enumerate() {
            let mut options = vec![ScopeOption { id: 0, name: "全部".into() }];
            if let Some(items) = self.scope_options(index, cx) { options.extend_from_slice(items); }
            let id = if index == 1 && self.deepseek_only {
                Self::deepseek_tags(self.store.read(cx), market)
                    .and_then(|tags| tags.first())
                    .and_then(|id| id.as_u64().or_else(|| id.as_str()?.parse().ok()))
                    .unwrap_or(0)
            } else {
                self.scope[index].as_ref().map_or(0, |item| item.id)
            };
            input.update(cx, |state, cx| {
                state.set_items(options, window, cx);
                state.set_selected_value(&id, window, cx);
            });
        }
        self.scope_market = self.store.read(cx).screener_strategies().value().map(|_| market);
    }

    fn official_filters(&self) -> Vec<OfficialFilter> {
        FILTER_FIELDS.iter()
            .zip(self.thresholds)
            .filter_map(|(field, value)| value.map(|value| field.official_filter(value)))
            .collect()
    }

    fn deepseek_tags(store: &QuoteStoreEntity, market: ScreenerMarket) -> Option<&[serde_json::Value]> {
        store.screener_strategies().value()?
            .for_market(market).iter()
            .find(|strategy| strategy.name.split_whitespace().collect::<String>().eq_ignore_ascii_case("DeepSeek概念") && !strategy.filter.tags.is_empty())
            .map(|strategy| strategy.filter.tags.as_slice())
    }

    fn schedule_search(&mut self, cx: &mut Context<Self>, force: bool) {
        self.search_page(0, force, cx);
    }

    fn search_page(&mut self, page: usize, immediately: bool, cx: &mut Context<Self>) {
        if self.columns == ResultColumns::Overview && !self.user_sorted {
            let market_only = self.thresholds.iter().all(Option::is_none)
                && self.scope.iter().all(Option::is_none)
                && !self.deepseek_only;
            let metric = if market_only { Metric::Price } else { Metric::Change };
            self.sort_key = metric.official_key();
        }
        self.page = page;
        self.results_revision = self.results_revision.wrapping_add(1);
        self.selected_symbol = None;
        self.checked_symbols.clear();
        self.watchlist_feedback = None;
        self.search_task = None;
        self.official = OfficialScreenerState::default();
        self.store.update(cx, |store, cx| store.reset_screener_search(cx));
        let Some(active) = self.strategy else { return };
        let market = Self::official_market(active.market);
        let filters = self.official_filters();
        let store = self.store.read(cx);
        let tags = if self.deepseek_only {
            let Some(tags) = Self::deepseek_tags(store, market) else { return };
            tags
        } else {
            &[]
        };
        let mut body = search_body(market, &filters, tags, DEFAULT_RETURNS, page, RESULTS_PER_PAGE);
        if let Some(industry) = &self.scope[0] {
            body["industries"] = serde_json::json!([industry.id]);
        }
        if let Some(topic) = &self.scope[1] {
            body["tags"] = serde_json::json!([topic.id]);
        }
        if let Some(sort_index) = DEFAULT_RETURNS.iter().position(|key| *key == self.sort_key) {
            body["sort_by"] = sort_index.into();
        }
        body["sort_order"] = u8::from(!self.sort_ascending).into();
        let store = self.store.clone();
        if immediately {
            store.update(cx, |store, cx| store.run_screener_search(body, cx));
            return;
        }
        self.search_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
            let _ = this.update(cx, |this, cx| {
                this.search_task = None;
                store.update(cx, |store, cx| store.run_screener_search(body, cx));
            });
        }));
    }

    fn market_select(&self, id: &'static str) -> Select<Vec<MarketFilter>> {
        Select::new(&self.market)
            .id(id)
            .accessibility_label("市场")
            .small()
            .w_24()
    }

    fn open_strategy(&mut self, strategy: Strategy, window: &mut Window, cx: &mut Context<Self>) {
        let market = self.market(cx);
        self.strategy = Some(ActiveStrategy {
            preset: strategy,
            market,
            saved_index: None,
        });
        self.selected_symbol = None;
        self.checked_symbols.clear();
        self.watchlist_feedback = None;
        self.save_feedback = None;
        self.scope = [None, None];
        self.scope_tab = true;
        self.deepseek_only = strategy.deepseek_only;
        self.sync_scope(window, cx);
        self.filter_group = strategy.initial_group();
        self.set_columns(ResultColumns::Overview);
        self.set_filters(self.preset_thresholds(strategy, market, cx), window, cx);
    }

    fn preset_thresholds(&self, strategy: Strategy, market: MarketFilter, cx: &App) -> Thresholds {
        self.store.read(cx).screener_strategies().value()
            .and_then(|all| published_preset(all.for_market(Self::official_market(market)), strategy))
            .map_or_else(|| strategy.thresholds(market), |(_, thresholds)| thresholds)
    }

    fn open_saved(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let saved = &self.saved_strategies[index];
        let preset = saved.preset();
        let market = saved.market;
        let thresholds = saved.thresholds();
        self.strategy = Some(ActiveStrategy {
            preset,
            market,
            saved_index: Some(index),
        });
        self.selected_symbol = None;
        self.checked_symbols.clear();
        self.watchlist_feedback = None;
        self.save_feedback = None;
        self.scope = saved.scope.clone();
        self.scope_tab = true;
        self.deepseek_only = saved.deepseek_only && supports_deepseek(market);
        self.filter_group = if preset.id == CUSTOM.id {
            FILTER_FIELDS
                .iter()
                .zip(thresholds)
                .find_map(|(field, value)| value.map(|_| field.group()))
                .unwrap_or_else(|| preset.initial_group())
        } else {
            preset.initial_group()
        };
        self.set_columns(ResultColumns::Overview);
        self.sync_scope(window, cx);
        self.set_filters(thresholds, window, cx);
    }

    fn change_market(&mut self, market: MarketFilter, window: &mut Window, cx: &mut Context<Self>) {
        self.shortcut_error = false;
        if self.strategy.is_none_or(|active| active.market != market) { self.scope = [None, None]; }
        self.sync_scope(window, cx);
        if let Some(active) = self.strategy.filter(|active| active.market != market) {
            if active.saved_index.is_some() || !active.preset.available_in(market) {
                self.strategy = None;
                self.save_feedback = None;
            } else if active.preset.id == CUSTOM.id {
                self.strategy = Some(ActiveStrategy { market, ..active });
                self.deepseek_only &= supports_deepseek(market);
            } else {
                self.open_strategy(active.preset, window, cx);
                return;
            }
            self.schedule_search(cx, true);
        }
        self.refresh_landing_strategies(cx);
        self.load_indicator_counts(cx);
        cx.notify();
    }

    fn load_indicator_counts(&self, cx: &mut Context<Self>) {
        let group = self.filter_group;
        if self.strategy.is_some() && !self.scope_tab && group != FilterGroup::Quotes {
            let market = Self::official_market(self.market(cx));
            let keys = group.metrics().iter().copied()
                .filter(|metric| metric.group() == group)
                .map(Metric::official_key);
            self.store.update(cx, |store, _| store.load_screener_indicator_counts(market, keys));
        }
    }

    fn set_columns(&mut self, columns: ResultColumns) {
        self.user_sorted = false;
        self.columns = columns;
        self.table_scroll.set_offset(point(px(0.), px(0.)));
        self.sort_key = match columns {
            ResultColumns::Overview | ResultColumns::Group(FilterGroup::Quotes) => Metric::Change,
            ResultColumns::Group(group) => group.metrics()[0],
        }
        .official_key();
        self.sort_ascending = false;
    }

    fn set_filters(&mut self, thresholds: Thresholds, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_financial_range = None;
        for (input, threshold) in self.inputs.iter().zip(thresholds) {
            input.update(cx, |input, cx| {
                input.set_value(
                    threshold.map(|value| value.to_string()).unwrap_or_default(),
                    window,
                    cx,
                );
            });
        }
        self.thresholds = thresholds;
        self.error = None;
        self.schedule_search(cx, true);
        cx.notify();
    }

    fn restore_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = self.strategy else { return };
        let (thresholds, deepseek_only) = match active.saved_index {
            Some(index) => {
                let saved = &self.saved_strategies[index];
                (saved.thresholds(), saved.deepseek_only)
            }
            None => (
                self.preset_thresholds(active.preset, active.market, cx),
                active.preset.deepseek_only,
            ),
        };
        self.scope = active.saved_index.map(|ix| self.saved_strategies[ix].scope.clone()).unwrap_or_default();
        self.deepseek_only = deepseek_only && supports_deepseek(active.market);
        self.sync_scope(window, cx);
        self.save_feedback = None;
        self.set_filters(thresholds, window, cx);
    }

    fn set_indicator_range(
        &mut self,
        metric: Metric,
        range: (Option<f64>, Option<f64>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (field, input) in FILTER_FIELDS.iter().zip(&self.inputs) {
            if field.metric() == metric {
                let bound = if field.is_upper_bound() { range.1 } else { range.0 };
                input.update(cx, |input, cx| {
                    input.set_value(bound.map(|value| value.to_string()).unwrap_or_default(), window, cx);
                });
            }
        }
        self.editing_financial_range = None;
        self.save_feedback = None;
        self.apply_filters(cx);
    }

    fn apply_filters(&mut self, cx: &mut Context<Self>) {
        let mut thresholds = [None; FILTER_FIELDS.len()];
        for (index, field) in FILTER_FIELDS.iter().enumerate() {
            let text = self.inputs[index].read(cx).value();
            let input = text.trim();
            if input.is_empty() {
                continue;
            }
            let Some(value) = field.parse(input) else {
                self.error = Some(format!("请为「{}」输入有效数字。", field.metric().label()));
                cx.notify();
                return;
            };
            thresholds[index] = Some(value);
        }
        if let Some(field) = invalid_range(&thresholds) {
            self.error = Some(format!("「{}」的上限须大于下限。", field.metric().label()));
            cx.notify();
            return;
        }
        self.error = None;
        if self.thresholds != thresholds {
            self.thresholds = thresholds;
            self.schedule_search(cx, false);
        }
        cx.notify();
    }

    fn save_strategy(&mut self, name: &str, overwrite: bool, cx: &mut Context<Self>) -> bool {
        let Some(active) = self.strategy else {
            return false;
        };
        self.apply_filters(cx);
        let name = name.trim();
        let result = match &self.error {
            Some(error) => Err(error.clone()),
            None if name.is_empty() => Err("请输入策略名称。".to_owned()),
            None => {
                let mut strategy = SavedStrategy::new(
                    name.to_owned(),
                    active.market,
                    active.preset,
                    self.thresholds,
                    self.deepseek_only,
                );
                strategy.scope = self.scope.clone();
                saved::strategy_path()
                    .and_then(|path| saved::save(&path, strategy, overwrite))
                    .map_err(|error| error.to_string())
            }
        };
        let success = result.is_ok();
        self.save_feedback = Some(result.map(|(strategies, index)| {
            self.saved_strategies = strategies;
            self.strategy = Some(ActiveStrategy {
                saved_index: Some(index),
                ..active
            });
            "策略已保存"
        }));
        cx.notify();
        success
    }

    fn open_save_dialog(&mut self, overwrite: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_filters(cx);
        if self.error.is_some() {
            return;
        }
        self.save_feedback = None;
        let view = cx.entity().downgrade();
        let name = (!overwrite).then(|| cx.new(|cx| InputState::new(window, cx).placeholder("策略名称")));
        let existing = if overwrite {
            let market = self.market(cx);
            let names: Vec<_> = self.saved_strategies.iter()
                .filter(|saved| saved.market == market)
                .map(|saved| saved.name.clone())
                .collect();
            if names.is_empty() {
                return;
            }
            Some(cx.new(|cx| SelectState::new(names, None, window, cx)))
        } else {
            None
        };
        window.open_dialog(cx, move |dialog, _, cx| {
            let error = view.upgrade().and_then(|view| {
                view.read(cx)
                    .save_feedback
                    .as_ref()?
                    .as_ref()
                    .err()
                    .cloned()
            });
            let view = view.clone();
            let name_for_save = name.clone();
            let existing_for_save = existing.clone();
            let title = if overwrite { "保存到已有策略" } else { "保存为新策略" };
            let ready = name.as_ref().is_some_and(|input| !input.read(cx).value().trim().is_empty())
                || existing.as_ref().is_some_and(|select| select.read(cx).selected_value().is_some());
            dialog.title(title).width(px(380.)).child(
                v_flex()
                    .gap_3()
                    .when_some(name.as_ref(), |body, name| {
                        body.child(Input::new(name).id("scr-strategy-name").w_full())
                    })
                    .when_some(existing.as_ref(), |body, existing| {
                        body.child(
                            Select::new(existing).id("scr-existing-strategy")
                                .accessibility_label("选择要覆盖的策略")
                                .placeholder("选择要覆盖的策略").w_full(),
                        )
                    })
                    .when_some(error, |body, error| {
                        body.child(div().text_xs().text_color(cx.theme().danger).child(error))
                    })
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("scr-cancel-save")
                                    .label("取消")
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("scr-confirm-save")
                                    .primary()
                                    .label(if overwrite { "确认覆盖" } else { "确定" })
                                    .disabled(!ready)
                                    .on_click(move |_, window, cx| {
                                        let name = name_for_save.as_ref()
                                            .map(|input| input.read(cx).value().to_string())
                                            .or_else(|| existing_for_save.as_ref()?.read(cx).selected_value().cloned());
                                        if view
                                            .update(cx, |this, cx| {
                                                if let Some(name) = &name {
                                                    this.save_strategy(name, overwrite, cx)
                                                } else {
                                                    this.save_feedback = Some(Err("请选择要覆盖的策略。".to_owned()));
                                                    cx.notify();
                                                    false
                                                }
                                            })
                                            .unwrap_or(false)
                                        {
                                            window.close_dialog(cx);
                                        } else {
                                            window.refresh();
                                        }
                                    }),
                            ),
                    ),
            )
        });
    }

    fn rename_saved_strategy(
        &mut self,
        market: MarketFilter,
        old_name: &str,
        new_name: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let result = saved::strategy_path()
            .and_then(|path| saved::rename(&path, market, old_name, new_name))
            .map_err(|e| e.to_string());
        match result {
            Ok(strategies) => {
                self.saved_strategies = strategies;
                self.save_feedback = Some(Ok("策略已重命名"));
                cx.notify();
                Ok(())
            }
            Err(err) => {
                self.save_feedback = Some(Err(err.clone()));
                cx.notify();
                Err(err)
            }
        }
    }

    fn delete_saved_strategy(&mut self, market: MarketFilter, name: &str, cx: &mut Context<Self>) {
        let result = saved::strategy_path()
            .and_then(|path| saved::delete(&path, market, name))
            .map_err(|e| e.to_string());
        match result {
            Ok(strategies) => {
                self.saved_strategies = strategies;
                self.save_feedback = Some(Ok("策略已删除"));
            }
            Err(err) => {
                self.save_feedback = Some(Err(err));
            }
        }
        cx.notify();
    }

    fn open_rename_dialog(
        &mut self,
        market: MarketFilter,
        old_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_feedback = None;
        let view = cx.entity().downgrade();
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(old_name.clone())
                .placeholder("新的策略名称")
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let error = view.upgrade().and_then(|view| {
                view.read(cx)
                    .save_feedback
                    .as_ref()?
                    .as_ref()
                    .err()
                    .cloned()
            });
            let view = view.clone();
            let old_name = old_name.clone();
            let name_for_save = name_input.clone();
            dialog.title("重命名策略").width(px(360.)).child(
                v_flex()
                    .gap_3()
                    .child(Input::new(&name_input).id("scr-rename-input").w_full())
                    .when_some(error, |body, error| {
                        body.child(div().text_xs().text_color(cx.theme().danger).child(error))
                    })
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("scr-rename-cancel")
                                    .label("取消")
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("scr-rename-ok")
                                    .primary()
                                    .label("保存")
                                    .on_click(move |_, window, cx| {
                                        let next = name_for_save.read(cx).value().to_string();
                                        let ok = view
                                            .update(cx, |this, cx| {
                                                this.rename_saved_strategy(
                                                    market, &old_name, &next, cx,
                                                )
                                                .is_ok()
                                            })
                                            .unwrap_or(false);
                                        if ok {
                                            window.close_dialog(cx);
                                        } else {
                                            window.refresh();
                                        }
                                    }),
                            ),
                    ),
            )
        });
    }

    fn open_delete_confirm_dialog(
        &mut self,
        market: MarketFilter,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let view = view.clone();
            let name_for_delete = name.clone();
            dialog.title("删除策略").width(px(360.)).child(
                v_flex()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("确认删除策略「{}」？删除后无法恢复。", name)),
                    )
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("scr-delete-cancel")
                                    .label("取消")
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("scr-delete-confirm")
                                    .danger()
                                    .label("确认删除")
                                    .on_click(move |_, window, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.delete_saved_strategy(
                                                market,
                                                &name_for_delete,
                                                cx,
                                            );
                                        });
                                        window.close_dialog(cx);
                                    }),
                            ),
                    ),
            )
        });
    }

    fn open_clear_confirm_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let view = view.clone();
            dialog.title("清空全部条件").width(px(360.)).child(
                v_flex()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("清空已应用的筛选条件和输入内容？"),
                    )
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("scr-clear-cancel")
                                    .label("取消")
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("scr-clear-confirm")
                                    .danger()
                                    .label("确认清空")
                                    .on_click(move |_, window, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.scope = [None, None];
                                            this.sync_scope(window, cx);
                                            this.deepseek_only = false;
                                            this.save_feedback = None;
                                            this.set_filters(
                                                [None; FILTER_FIELDS.len()],
                                                window,
                                                cx,
                                            );
                                        });
                                        window.close_dialog(cx);
                                    }),
                            ),
                    ),
            )
        });
    }

    fn open_reset_confirm_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let view = view.clone();
            dialog.title("重置筛选条件").width(px(360.)).child(
                v_flex()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("将还原为当前策略的初始筛选条件，未保存的修改会丢失。"),
                    )
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("scr-reset-cancel")
                                    .label("取消")
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("scr-reset-confirm")
                                    .primary()
                                    .label("确认重置")
                                    .on_click(move |_, window, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.restore_filters(window, cx);
                                        });
                                        window.close_dialog(cx);
                                    }),
                            ),
                    ),
            )
        });
    }

    fn open_pl_calc_dialog(
        &mut self,
        symbol: Option<String>,
        name: Option<String>,
        last_price: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let price_str = last_price.unwrap_or_else(|| "10.00".to_owned());
        let cost_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(price_str.clone())
                .placeholder("买入均价")
        });
        let qty_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("100")
                .placeholder("持股数量")
        });
        let target_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(price_str)
                .placeholder("目标/卖出价")
        });
        let stock_label = match (name, symbol.as_deref()) {
            (Some(n), Some(s)) => format!("{n} ({s})"),
            (None, Some(s)) => s.to_owned(),
            _ => "未选中个股".to_owned(),
        };
        let sym_for_color = symbol.unwrap_or_else(|| "00700.HK".to_owned());

        window.open_dialog(cx, move |dialog, _, cx| {
            let cost = cost_input
                .read(cx)
                .value()
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.0);
            let qty = qty_input
                .read(cx)
                .value()
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0);
            let target = target_input
                .read(cx)
                .value()
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0);
            let (total_cost, market_val, pnl, pnl_pct) = match (cost, qty, target) {
                (Some(c), Some(q), Some(t)) => {
                    let tc = c * q;
                    let mv = t * q;
                    let diff = mv - tc;
                    let pct = if tc > 0.0 { diff / tc } else { 0.0 };
                    (
                        format!("{tc:.2}"),
                        format!("{mv:.2}"),
                        format!("{:+.2}", diff),
                        (format!("{:+.2}%", pct * 100.0), pct),
                    )
                }
                _ => ("—".into(), "—".into(), "—".into(), ("—".into(), 0.0)),
            };
            let pnl_color = change_color(pnl_pct.1, &sym_for_color, cx);
            let mono = cx.theme().mono_font_family.clone();

            dialog.title("盈亏计算").width(px(400.)).child(
                v_flex()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("参考标的：{stock_label}")),
                    )
                    .child(
                        div()
                            .grid()
                            .grid_cols(3)
                            .gap_2()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("买入均价"),
                                    )
                                    .child(Input::new(&cost_input).id("scr-pl-cost").small()),
                            )
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("持股数量"),
                                    )
                                    .child(Input::new(&qty_input).id("scr-pl-qty").small()),
                            )
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("目标 / 卖出价"),
                                    )
                                    .child(Input::new(&target_input).id("scr-pl-target").small()),
                            ),
                    )
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap_x_4()
                            .gap_y_1p5()
                            .p_2p5()
                            .rounded(cx.theme().radius)
                            .bg(cx.theme().secondary.opacity(0.35))
                            .child(
                                h_flex()
                                    .justify_between()
                                    .text_xs()
                                    .child(
                                        div()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("持仓成本"),
                                    )
                                    .child(div().font_family(mono.clone()).child(total_cost)),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .text_xs()
                                    .child(
                                        div()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("目标市值"),
                                    )
                                    .child(div().font_family(mono.clone()).child(market_val)),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .text_xs()
                                    .child(
                                        div()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("预计盈亏"),
                                    )
                                    .child(
                                        div()
                                            .font_family(mono.clone())
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(pnl_color)
                                            .child(pnl),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .text_xs()
                                    .child(
                                        div()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("收益率"),
                                    )
                                    .child(
                                        div()
                                            .font_family(mono)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(pnl_color)
                                            .child(pnl_pct.0),
                                    ),
                            ),
                    )
                    .child(
                        h_flex().justify_end().child(
                            Button::new("scr-pl-close")
                                .small()
                                .outline()
                                .label("关闭")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                    ),
            )
        });
    }

    fn apply_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.shortcut_input.read(cx).value().to_string();
        self.apply_shortcut_text(&text, window, cx);
    }

    fn apply_shortcut_text(&mut self, raw: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = raw.to_ascii_lowercase();
        let text = text.trim();
        let (market, text) = [
            ("美股", MarketFilter::Us),
            ("美国", MarketFilter::Us),
            ("港股", MarketFilter::Hk),
            ("香港", MarketFilter::Hk),
            ("新加坡", MarketFilter::Sg),
            ("沪深", MarketFilter::Cn),
            ("a股", MarketFilter::Cn),
        ]
        .into_iter()
        .find_map(|(prefix, market)| text.strip_prefix(prefix).map(|rest| (market, rest)))
        .unwrap_or((self.market(cx), text));
        let label = text.trim();
        let strategy = if label == "大涨" {
            Some(GAINERS)
        } else {
            let compact_label: String = label.split_whitespace().collect();
            presets(market).find(|preset| {
                preset.label.eq_ignore_ascii_case(label)
                    || published_strategy_name(*preset).eq_ignore_ascii_case(&compact_label)
            })
        };

        self.shortcut_error = strategy.is_none();
        if let Some(strategy) = strategy {
            if self.market(cx) != market {
                self.market.update(cx, |state, cx| {
                    state.set_selected_value(&market, window, cx)
                });
            }
            self.open_strategy(strategy, window, cx);
        }
        cx.notify();
    }

    /// `ResultRow` 借用当前页，渲染时仍可更新选中标的。
    fn official_snapshot(&self) -> (Vec<lb_contract::Quote>, Vec<ScreenerFundamentals>) {
        (self.official.quotes.clone(), self.official.fundamentals.clone())
    }

    fn show_quote_panel(&self, cx: &App) -> bool {
        self.landing_quote_override.unwrap_or_else(|| {
            if let Some(active) = self.strategy {
                active.preset.id != CUSTOM.id || active.saved_index.is_some()
            } else {
                self.market(cx) != MarketFilter::Sg
            }
        })
    }

    fn render_panel_controls(
        &self,
        id_prefix: &'static str,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let open = self.right_panel_open;
        let show_quote = self.show_quote_panel(cx);
        let toggle_tooltip = if open { "收起" } else { "展开" };
        let toggle_icon = if open {
            IconName::PanelRightClose
        } else {
            IconName::PanelRightOpen
        };

        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .child(
                Button::new((id_prefix, 0usize))
                    .xsmall()
                    .ghost()
                    .icon(IconName::Ellipsis)
                    .tooltip("更多操作")
                    .dropdown_menu(move |menu, _, _| {
                        menu.menu("创建自定义策略", Box::new(CreateCustomStrategy))
                            .menu(
                                if open {
                                    "收起右侧面板"
                                } else {
                                    "展开右侧面板"
                                },
                                Box::new(ToggleRightPanel),
                            )
                            .menu(if show_quote { "显示快捷筛选" } else { "显示个股行情" }, Box::new(ToggleLandingPanel))
                    })
                    .anchor(Anchor::TopRight),
            )
            .child(
                Button::new((id_prefix, 1usize))
                    .xsmall()
                    .ghost()
                    .icon(toggle_icon)
                    .tooltip(toggle_tooltip)
                    .debug_selector(move || format!("{id_prefix}-toggle"))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_right_panel(cx))),
            )
    }

    fn landing_preview<'a>(
        &'a self,
        store: &'a QuoteStoreEntity,
        market: MarketFilter,
    ) -> Option<ResultRow<'a>> {
        if let Some(quote) = &self.last_result_quote {
            let quote = store.quote(&quote.symbol).unwrap_or(quote);
            return Some(ResultRow { quote, fundamentals: None });
        }
        let preferred: &[&str] = match market {
            MarketFilter::Us => &["US/AAPL", "AAPL.US"],
            MarketFilter::Hk => &["00700.HK", "700.HK"],
            MarketFilter::Sg => &["D05.SG"],
            _ => &["600519.SH"],
        };
        let quote = preferred
            .iter()
            .find_map(|symbol| store.quote(symbol))
            .or_else(|| {
                store.quotes().find(|quote| {
                    !quote.symbol.starts_with("IX/")
                        && !quote.symbol.starts_with("BK/")
                        && market.matches_symbol(&quote.symbol)
                })
            })?;
        Some(ResultRow { quote, fundamentals: None })
    }

    pub(crate) fn preview_data_loaded(&self) -> bool {
        self.preview_data.as_ref().is_some_and(|preview| {
            preview.as_ref().is_ok_and(|preview| preview.detail.is_ok())
        })
    }

    pub(crate) fn stop_preview(&mut self, cx: &mut Context<Self>) {
        self.set_preview_symbol(None, cx);
    }

    fn set_preview_symbol(&mut self, symbol: Option<String>, cx: &mut Context<Self>) {
        let depth = symbol.clone().filter(|_| self.preview_tab == PreviewTab::Quotes);
        self.store.update(cx, |store, _| store.set_screener_depth_symbol(depth.clone()));
        self.preview_trades.update(cx, |panel, cx| panel.set_preview_symbol(depth, cx));
        if self.preview_symbol != symbol {
            self.preview_symbol = symbol;
            self.load_preview(cx);
        }
        if self.preview_tab == PreviewTab::News {
            self.load_preview_news(false, cx);
        }
    }

    fn load_preview_news(&self, refresh: bool, cx: &mut Context<Self>) {
        if let Some(symbol) = self.preview_symbol.clone() {
            self.store.update(cx, |store, cx| store.load_stock_news_for(symbol, refresh, cx));
        }
    }

    fn load_preview(&mut self, cx: &mut Context<Self>) {
        self.preview_task = None;
        self.preview_data = None;
        let Some(symbol) = self.preview_symbol.clone() else { return };
        if !self.store.read(cx).logged_in() { return; }
        match self.store.read(cx).screener_quote_preview(symbol) {
            Ok(receiver) => {
                self.preview_task = Some(cx.spawn(async move |view, cx| {
                    let result = receiver.await.map_err(|_| "行情连接已断开".to_owned());
                    let _ = view.update(cx, |view, cx| {
                        view.preview_task = None;
                        view.preview_data = Some(result);
                        cx.notify();
                    });
                }));
            }
            Err(error) => self.preview_data = Some(Err(error.to_owned())),
        }
        cx.notify();
    }

    fn sync_depth_preview(&self, symbol: Option<String>, cx: &mut Context<Self>) {
        let depth = symbol.as_deref().filter(|_| self.preview_tab == PreviewTab::Quotes);
        if self.preview_symbol != symbol || self.store.read(cx).screener_depth_symbol() != depth {
            let view = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = view.update(cx, |view, cx| view.set_preview_symbol(symbol, cx));
            });
        }
    }

    fn split_panels(&self, main: impl IntoElement, side: Option<AnyElement>) -> AnyElement {
        let Some(side) = side else { return main.into_any_element() };
        h_resizable("screener-split")
            .with_state(&self.split)
            .child(resizable_panel().flex_basis(relative(0.68))
                .size_range(px(300.)..Pixels::MAX).child(main))
            .child(resizable_panel().flex_basis(relative(0.32))
                .size_range(px(200.)..Pixels::MAX)
                .child(div().size_full().debug_selector(|| "scr-side-pane".into()).child(side)))
            .into_any_element()
    }

    fn render_landing(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let market = self.market(cx);
        let official_market = Self::official_market(market);
        let (refreshing, refresh_error) = store.screener_strategy_refresh_status(official_market);
        let published = store.screener_strategies().value()
            .map(|strategies| strategies.for_market(official_market))
            .unwrap_or_default();
        let preset_list: Vec<Strategy> = presets(market).collect();
        let quote_mode = self.show_quote_panel(cx);
        let preview_quote = self.landing_preview(store, market);
        let saved_for_market = self
            .saved_strategies
            .iter()
            .enumerate()
            .filter(|(_, saved)| saved.market == market)
            .collect::<Vec<_>>();
        let viewport_rems = window.viewport_size().width / window.rem_size();
        let show_side_panel = viewport_rems >= 58.0 && self.right_panel_open;
        let content_rems = viewport_rems - if show_side_panel { if quote_mode { 26.0 } else { 20.0 } } else { 6.0 };
        let columns = if !quote_mode && content_rems >= 46.0 { 3 }
            else if content_rems >= 28.0 { 2 }
            else { 1 };
        let mono = cx.theme().mono_font_family.clone();

        let main = v_flex()
            .id("screener-start")
            .size_full()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                // 顶部说明与操作区（参考桌面端：第一行标题+市场，第二行引导语+主按钮创建策略）
                v_flex()
                    .flex_shrink_0()
                    .px_4()
                    .pt_3()
                    .pb_2p5()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2p5()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("选股器"),
                                    )
                                    .child(self.market_select("scr-landing-market")),
                            )
                            .child(self.render_panel_controls("scr-landing-ctl", cx)),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(
                                        "从预设策略开始，或创建自己的筛选条件。",
                                    ),
                            )
                            .child(
                                Button::new(CUSTOM.id)
                                    .small()
                                    .primary()
                                    .icon(IconName::Plus)
                                    .label("创建策略")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_strategy(CUSTOM, window, cx)
                                    })),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .id(SharedString::from(format!(
                        "screener-strategy-list-{}",
                        Self::official_market(market).code(),
                    )))
            .when(!show_side_panel && self.right_panel_open && !quote_mode, |this| {
                this.child(self.render_compact_shortcut_bar(cx))
            })
            .when(!saved_for_market.is_empty(), |panel| {
                panel.child(
                    v_flex()
                        .px_4()
                        .pt_3()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("我的策略"),
                        )
                        .child(h_flex().flex_wrap().gap_2().children(
                            saved_for_market.into_iter().map(|(index, saved)| {
                                let saved_name = saved.name.clone();
                                let saved_name_for_rename = saved_name.clone();
                                let saved_name_for_delete = saved_name.clone();
                                let saved_market = saved.market;
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .px_2()
                                    .py_1()
                                    .rounded(cx.theme().radius)
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .bg(cx.theme().background)
                                    .child(
                                        Button::new(("scr-saved-strategy", index))
                                            .xsmall()
                                            .ghost()
                                            .label(saved_name)
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| {
                                                    this.open_saved(
                                                        index, window, cx,
                                                    );
                                                },
                                            )),
                                    )
                                    .child(
                                        Button::new(("scr-saved-rename", index))
                                            .xsmall()
                                            .ghost()
                                            .icon(IconName::Replace)
                                            .tooltip("重命名策略")
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| {
                                                    this.open_rename_dialog(
                                                        saved_market,
                                                        saved_name_for_rename
                                                            .clone(),
                                                        window,
                                                        cx,
                                                    );
                                                },
                                            )),
                                    )
                                    .child(
                                        Button::new(("scr-saved-delete", index))
                                            .xsmall()
                                            .ghost()
                                            .icon(IconName::Delete)
                                            .tooltip("删除策略")
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| {
                                                    this.open_delete_confirm_dialog(
                                                        saved_market,
                                                        saved_name_for_delete
                                                            .clone(),
                                                        window,
                                                        cx,
                                                    );
                                                },
                                            )),
                                    )
                            }),
                        )),
                )
            })
            .when_some(
                self.save_feedback
                    .as_ref()
                    .and_then(|result| result.as_ref().err())
                    .cloned(),
                |panel, error| {
                    panel.child(
                        div()
                            .px_4()
                            .pt_2()
                            .text_xs()
                            .text_color(cx.theme().danger)
                            .child(error),
                    )
                },
            )
            .child(
                v_flex()
                    .p_4()
                    .gap_3()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("预设策略"))
                            .child(
                                Button::new("scr-refresh-strategies")
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::RefreshCw)
                                    .loading(refreshing)
                                    .disabled(!store.logged_in())
                                    .accessibility_label("刷新预设策略")
                                    .tooltip("刷新预设策略")
                                    .debug_selector(|| "scr-refresh-strategies".into())
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh_strategies(true, cx))),
                            ),
                    )
                    .when_some(refresh_error, |panel, error| {
                        panel.child(div().text_xs().text_color(cx.theme().danger).child(
                            if published.is_empty() {
                                format!("策略加载失败 · {error}")
                            } else {
                                format!("策略刷新失败，仍显示上次获取的数据 · {error}")
                            },
                        ))
                    })
                    .child(div().grid().grid_cols(columns).gap_3().children(
                        preset_list.into_iter().map(|strategy| {
                            let metrics = published_preset(published, strategy).map(|(item, _)| item);
                            let title = metrics.map_or(strategy.label, |item| item.name.as_str()).to_owned();
                            let performance = metrics.and_then(|item| item.three_month_return());
                            let risk = metrics.and_then(|item| item.risk_label()).unwrap_or("—");
                            let perf_text = performance.map_or_else(|| "—".to_owned(), |value| {
                                format_change_percent(&value.to_string())
                            });
                            let symbol = match market {
                                MarketFilter::Us => ".US",
                                MarketFilter::Hk => ".HK",
                                MarketFilter::Sg => ".SG",
                                _ => ".SH",
                            };
                            let perf_color = performance.map_or(cx.theme().muted_foreground, |value| {
                                change_color(value, symbol, cx)
                            });

                            Button::new(strategy.id)
                                .outline()
                                .accessibility_label(title.clone())
                                .debug_selector(move || strategy.id.into())
                                .w_full()
                                .h(rems(7.5))
                                .px_3p5()
                                .py_2p5()
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.open_strategy(strategy, window, cx)
                                    },
                                ))
                                .child(
                                    v_flex()
                                        .w_full()
                                        .h_full()
                                        .items_start()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            v_flex()
                                                .w_full()
                                                .gap_1()
                                                .child(
                                                    h_flex()
                                                        .w_full()
                                                        .justify_between()
                                                        .items_center()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .text_sm()
                                                                .font_weight(
                                                                    FontWeight::SEMIBOLD,
                                                                )
                                                                .text_color(
                                                                    cx.theme()
                                                                        .foreground,
                                                                )
                                                                .truncate()
                                                                .child(title),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .max_h_8()
                                                        .overflow_hidden()
                                                        .text_xs()
                                                        .line_height(rems(1.0))
                                                        .whitespace_normal()
                                                        .text_color(
                                                            cx.theme()
                                                                .muted_foreground,
                                                        )
                                                        .child(
                                                            metrics.map(|item| item.description.as_str())
                                                                .filter(|text| !text.is_empty())
                                                                .unwrap_or(if metrics.is_some() { "点击查看筛选条件" } else { strategy.description }).to_owned(),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .w_full()
                                                .justify_between()
                                                .items_end()
                                                .gap_2()
                                                .child(
                                                    v_flex()
                                                        .items_start()
                                                        .gap_0p5()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(
                                                                    cx.theme()
                                                                        .muted_foreground,
                                                                )
                                                                .child("三个月回报"),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_sm()
                                                                .font_family(
                                                                    mono.clone(),
                                                                )
                                                                .font_weight(
                                                                    FontWeight::SEMIBOLD,
                                                                )
                                                                .text_color(perf_color)
                                                                .child(perf_text),
                                                        ),
                                                )
                                                .child(
                                                    v_flex()
                                                        .items_end()
                                                        .gap_0p5()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(
                                                                    cx.theme()
                                                                        .muted_foreground,
                                                                )
                                                                .child("风险等级"),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(
                                                                    FontWeight::SEMIBOLD,
                                                                )
                                                                .text_color(cx.theme().muted_foreground)
                                                                .child(risk),
                                                        ),
                                                ),
                                        ),
                                )
                        }),
                    )),
            ),
            );
        self.split_panels(main, show_side_panel.then(|| {
            if quote_mode {
                self.render_preview(preview_quote.as_ref(), cx).into_any_element()
            } else {
                self.render_shortcut(cx).into_any_element()
            }
        }))
    }

    /// 窄窗下折叠到顶部的紧凑快捷筛选条，保证卡片网格不拥挤
    fn render_compact_shortcut_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        v_flex()
            .flex_shrink_0()
            .px_4()
            .py_2()
            .gap_1p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary.opacity(0.18))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("快捷筛选"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.shortcut_input).id("scr-shortcut").small()),
                    )
                    .child(
                        Button::new("scr-run-shortcut")
                            .small()
                            .outline()
                            .label("打开策略")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.apply_shortcut(window, cx)),
                            ),
                    ),
            )
            .when(self.shortcut_error, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child("这个市场没有该预设策略。"),
                )
            })
    }

    fn render_shortcut(&self, cx: &Context<Self>) -> impl IntoElement {
        v_flex()
            .flex_shrink_0()
            .size_full()
            .border_l_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary.opacity(0.16))
            .p_3()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("快捷筛选"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("输入策略名称，可加市场前缀，如「美股低估值」。"),
                    ),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(Input::new(&self.shortcut_input).id("scr-shortcut").small())
                    .child(
                        Button::new("scr-run-shortcut")
                            .small()
                            .outline()
                            .w_full()
                            .label("打开策略")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.apply_shortcut(window, cx)),
                            ),
                    ),
            )
            .when(self.shortcut_error, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child("这个市场没有该预设策略。"),
                )
            })
            .child(
                v_flex()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().border.opacity(0.6))
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("常用入口"),
                    )
                    .child(h_flex().flex_wrap().gap_1().children(
                        QUICK_SHORTCUTS.iter().enumerate().map(|(ix, query)| {
                            Button::new(("scr-quick-chip", ix))
                                .xsmall()
                                .ghost()
                                .label(*query)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.shortcut_input.update(cx, |input, cx| {
                                        input.set_value(*query, window, cx)
                                    });
                                    this.apply_shortcut_text(query, window, cx);
                                }))
                        }),
                    )),
            )
    }

    fn indicator_range_menu(
        &self,
        metric: Metric,
        market: MarketFilter,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let key = metric.official_key();
        let ranges = self.store.read(cx).screener_strategies().value()?
            .indicator_ranges.get(key)?.get(Self::official_market(market).code())?.clone();
        let financial = metric != Metric::Price;
        let mut selected = (None, None);
        for (field, threshold) in FILTER_FIELDS.iter().zip(self.thresholds) {
            if field.metric() == metric {
                if field.is_upper_bound() { selected.1 = threshold; } else { selected.0 = threshold; }
            }
        }
        let id = if financial { format!("scr-range-{key}") } else { "scr-price-ranges".to_owned() };
        let label = if !financial {
            "价格区间"
        } else if selected == (None, None) {
            "全部"
        } else {
            ranges.iter().find(|range| (range.min, range.max) == selected)
                .map_or("自定义区间", |range| range.name.as_str())
        }.to_owned();
        let aria_label = format!("{}区间", metric.label());
        let view = cx.weak_entity();
        Some(
            Button::new(id)
                .xsmall()
                .outline()
                .when(financial, |button| button.w_full())
                .label(label)
                .accessibility_label(aria_label)
                .icon(IconName::ChevronDown)
                .dropdown_menu(move |menu, _, _| {
                    let options = std::iter::once(("全部", (None, None))).chain(
                        ranges.iter().map(|range| (range.name.as_str(), (range.min, range.max))),
                    );
                    let menu = options.fold(menu, |menu, (label, bounds)| {
                        let view = view.clone();
                        menu.item(PopupMenuItem::new(label.to_owned())
                            .checked(selected == bounds)
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |view, cx| view.set_indicator_range(metric, bounds, window, cx));
                            }))
                    });
                    if financial {
                        let view = view.clone();
                        menu.item(PopupMenuItem::new("自定义区间").on_click(move |_, _, cx| {
                            let _ = view.update(cx, |view, cx| {
                                view.editing_financial_range = Some(metric);
                                cx.notify();
                            });
                        }))
                    } else {
                        menu
                    }
                })
                .anchor(Anchor::TopLeft),
        )
    }

    fn render_filters(
        &self,
        active: ActiveStrategy,
        save_name: Option<String>,
        field_cols: u16,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let enabled_group = self.filter_group;
        let market = self.market(cx);
        let can_overwrite = self.saved_strategies.iter().any(|strategy| strategy.market == market);
        let currency = match market {
            MarketFilter::Us => "USD",
            MarketFilter::Hk => "HKD",
            MarketFilter::Sg => "SGD",
            _ => "CNY",
        };
        let mut ranges: Vec<(Metric, Vec<(usize, f64)>)> = Vec::new();
        for (index, threshold) in self.thresholds.iter().enumerate() {
            let Some(value) = threshold else { continue };
            let metric = FILTER_FIELDS[index].metric();
            if let Some((_, bounds)) = ranges.iter_mut().find(|(key, _)| *key == metric) {
                bounds.push((index, *value));
            } else {
                ranges.push((metric, vec![(index, *value)]));
            }
        }
        let scope_count = 1 + self.scope.iter().flatten().count() + usize::from(self.deepseek_only);
        let applied_count = ranges.len() + scope_count - 1;
        let can_clear = applied_count > 0
            || self.error.is_some()
            || self
                .inputs
                .iter()
                .any(|input| !input.read(cx).value().is_empty());
        let total_applied = applied_count + 1; // 包含市场范围
        let accent = brand_accent(cx);
        let store = self.store.read(cx);
        let mono = cx.theme().mono_font_family.clone();

        v_flex()
            .flex_shrink_0()
            .gap_2()
            .px_4()
            .py_2p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary.opacity(0.12))
            .child(
                // 第 1 层：已应用的筛选器计数 + 重置 / 清空 / 保存操作
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("已应用的筛选器"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_family(mono.clone())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(accent)
                                    .child(total_applied.to_string()),
                            )
                            .when_some(self.save_feedback.clone(), |row, feedback| {
                                let (text, color) = match feedback {
                                    Ok(message) => (message.to_owned(), accent),
                                    Err(message) => (message, cx.theme().danger),
                                };
                                row.child(div().pl_2().text_xs().text_color(color).child(text))
                            }),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new("scr-reset")
                                    .xsmall()
                                    .ghost()
                                    .label("清空")
                                    .disabled(!can_clear)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_clear_confirm_dialog(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("scr-restore")
                                    .xsmall()
                                    .outline()
                                    .label("重置")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_reset_confirm_dialog(window, cx)
                                    })),
                            )
                            .when_some(save_name, |bar, name| {
                                bar.child(
                                    Button::new("scr-save-changes")
                                        .xsmall()
                                        .primary()
                                        .label("保存修改")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.save_strategy(&name, true, cx);
                                        })),
                                )
                            })
                            .when(active.saved_index.is_none(), |bar| bar.child(
                                Button::new("scr-save-as")
                                    .xsmall()
                                    .primary()
                                    .label("保存")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_save_dialog(false, window, cx)
                                    })),
                            ))
                            .child(
                                Button::new("scr-save-options")
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::ChevronDown)
                                    .accessibility_label("保存选项")
                                    .tooltip("保存选项")
                                    .dropdown_menu(move |menu, _, _| {
                                        menu.menu("保存为新策略", Box::new(SaveNewStrategy))
                                            .menu_with_enable("保存到已有策略", Box::new(SaveExistingStrategy), can_overwrite)
                                    })
                                    .anchor(Anchor::TopRight),
                            ),
                    ),
            )
            .child(
                // 第 2 层：市场选择器与已应用条件标签同行紧凑排布
                h_flex()
                    .w_full()
                    .items_center()
                    .flex_wrap()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("市场"),
                            )
                            .when(!self.scope_tab, |row| row.child(self.market_select("scr-filter-market")))
                            .when(self.scope_tab, |row| row.child(self.market(cx).title()))
                            .child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(cx.theme().radius)
                                    .bg(cx.theme().secondary)
                                    .text_xs()
                                    .font_family(mono.clone())
                                    .text_color(cx.theme().muted_foreground)
                                    .child(currency),
                            ),
                    )
                    .when(supports_deepseek(market), |row| {
                        row.child(
                            Checkbox::new("scr-deepseek")
                                .small()
                                .label("DeepSeek 概念")
                                .checked(self.deepseek_only)
                                .on_click(cx.listener(|this, checked, window, cx| {
                                    this.deepseek_only = *checked;
                                    this.scope[1] = None;
                                    this.sync_scope(window, cx);
                                    this.save_feedback = None;
                                    this.schedule_search(cx, true);
                                    cx.notify();
                                })),
                        )
                    })
                    .children(self.scope.iter().enumerate().filter_map(|(ix, value)| {
                        Some(Button::new(("scr-remove-scope", ix)).xsmall().outline()
                            .label(format!("{} {} ×", SCOPE_LABELS[ix], value.as_ref()?.name))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.scope[ix] = None;
                                this.sync_scope(window, cx);
                                this.schedule_search(cx, true);
                            })))
                    }))
                    .children(ranges.iter().map(|(metric, bounds)| {
                        let (index, value) = bounds[0];
                        let field = FILTER_FIELDS[index];
                        let label = if let Some(&(_, other)) = bounds.get(1) {
                            let (min, max) = if field.is_upper_bound() { (other, value) } else { (value, other) };
                            if min == max {
                                format!("{} = {min} ×", metric.filter_label())
                            } else {
                                format!("{} {min} 至 {max} ×", metric.filter_label())
                            }
                        } else {
                            format!("{} ×", field.condition(value))
                        };
                        let metric = *metric;
                        Button::new(("scr-remove-filter", index))
                            .xsmall()
                            .outline()
                            .label(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                for (field, input) in FILTER_FIELDS.iter().zip(&this.inputs) {
                                    if field.metric() == metric {
                                        input.update(cx, |input, cx| input.set_value("", window, cx));
                                    }
                                }
                                this.save_feedback = None;
                                this.apply_filters(cx);
                            }))
                    })),
            )
            .child(
                // 第 3 层：分类条件编辑器（带分组激活计数 + 等宽网格输入，无孤儿行）
                v_flex()
                    .w_full()
                    .pt_2()
                    .gap_2()
                    .border_t_1()
                    .border_color(cx.theme().border.opacity(0.6))
                    .child(h_flex().items_center().flex_wrap().gap_1()
                        .child(Button::new("scr-scope-tab").xsmall().label(format!("范围 {scope_count}"))
                            .when(self.scope_tab, |b| b.primary()).when(!self.scope_tab, |b| b.ghost())
                            .on_click(cx.listener(|this, _, window, cx| { this.scope_tab = true; this.sync_scope(window, cx); cx.notify(); })))
                        .children(
                        GROUPS.into_iter().enumerate().map(|(ix, group)| {
                            let group_active_count = ranges
                                .iter()
                                .filter(|(_, bounds)| FILTER_FIELDS[bounds[0].0].group() == group)
                                .count();
                            let label = if group_active_count > 0 {
                                format!("{} {group_active_count}", group.label())
                            } else {
                                group.label().to_owned()
                            };
                            Button::new(("scr-filter-group", ix))
                                .xsmall()
                                .label(label)
                                .when(!self.scope_tab && group == enabled_group, |button| button.primary())
                                .when(self.scope_tab || group != enabled_group, |button| button.ghost())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.scope_tab = false;
                                    this.filter_group = group;
                                    this.load_indicator_counts(cx);
                                    cx.notify();
                                }))
                        }),
                    ))
                    .when(!self.scope_tab, |panel| panel.child(
                        div()
                            .w_full()
                            .grid()
                            .grid_cols(field_cols)
                            .gap_x_3()
                            .gap_y_2()
                            .children(enabled_group.metrics().iter().filter_map(|&metric| {
                                let mut fields: Vec<_> = FILTER_FIELDS
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, field)| field.group() == enabled_group && field.metric() == metric)
                                    .collect();
                                fields.sort_by_key(|(_, field)| field.is_upper_bound());
                                let (_, first) = fields.first()?;
                                let active = fields.iter().any(|(index, _)| self.thresholds[*index].is_some());
                                let label = if fields.len() > 1 {
                                    metric.filter_label()
                                } else {
                                    first.label()
                                };
                                let financial = enabled_group != FilterGroup::Quotes;
                                let menu = if financial || metric == Metric::Price {
                                    self.indicator_range_menu(metric, market, cx)
                                } else {
                                    None
                                };
                                let show_inputs = !financial || menu.is_none() || self.editing_financial_range == Some(metric);
                                let (label_menu, field_menu) = if financial { (None, menu) } else { (menu, None) };
                                let count = store.screener_indicator_count(Self::official_market(market), metric.official_key());
                                Some(
                                    v_flex()
                                        .min_w_0()
                                        .gap_1()
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .text_xs()
                                                        .text_color(if active {
                                                            cx.theme().foreground
                                                        } else {
                                                            cx.theme().muted_foreground
                                                        })
                                                        .truncate()
                                                        .child(label),
                                                )
                                                .when_some(count, |row, count| {
                                                    row.child(div().flex_shrink_0().text_xs().text_color(accent)
                                                        .debug_selector(move || format!("scr-count-{}", metric.official_key()))
                                                        .child(count.to_string()))
                                                })
                                                .when_some(label_menu, |row, menu| row.child(div().ml_auto().child(menu))),
                                        )
                                        .children(field_menu)
                                        .when(show_inputs, |col| col.child(
                                            h_flex().gap_1p5().items_center().children(
                                                fields.into_iter().enumerate().flat_map(|(position, (index, field))| {
                                                    let input = div().flex_1().min_w_0().child(
                                                        Input::new(&self.inputs[index])
                                                            .id(("scr-input", index))
                                                            .aria_label(field.label())
                                                            .small()
                                                            .w_full(),
                                                    );
                                                    (position > 0)
                                                        .then(|| div().text_xs().text_color(cx.theme().muted_foreground).child("至"))
                                                        .into_iter()
                                                        .chain(std::iter::once(input))
                                                }),
                                            ),
                                        )),
                                )
                            })),
                    ))
                    .when(self.scope_tab, |panel| panel.child(
                        div().w_full().grid().grid_cols(2).gap_2()
                            .child(v_flex().gap_1().text_xs().child("市场").child(self.market_select("scr-filter-market")))
                            .children(SCOPE_LABELS.into_iter().enumerate().map(|(ix, label)| {
                                let available = self.scope_options(ix, cx).is_some();
                                v_flex().gap_1().min_w_0().text_xs().child(label)
                                    .child(Select::new(&self.scope_inputs[ix]).id(["scr-industry-picker", "scr-topic-picker"][ix])
                                        .accessibility_label(format!("筛选{label}")).small().w_full().disabled(!available))
                                    .when(!available, |col| col.child("选项未就绪"))
                            }))
                    )),
            )
            .when_some(self.error.clone(), |this, error| {
                this.child(div().text_xs().text_color(cx.theme().danger).child(error))
            })
    }

    fn sort_button(
        &self,
        key: &'static str,
        label: &'static str,
        cx: &Context<Self>,
    ) -> Button {
        let indicator = if self.sort_key != key {
            ""
        } else if self.sort_ascending {
            " ↑"
        } else {
            " ↓"
        };
        Button::new(key)
            .xsmall()
            .ghost()
            .label(format!("{label}{indicator}"))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.sort_ascending = if this.sort_key == key {
                    !this.sort_ascending
                } else {
                    key == INDUSTRY_KEY
                };
                this.user_sorted = true;
                this.sort_key = key;
                this.schedule_search(cx, true);
                cx.notify();
            }))
    }

    fn render_table(
        &self,
        rows: &[ResultRow<'_>],
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let columns = match self.columns {
            ResultColumns::Overview => &[Metric::Price, Metric::Change][..],
            ResultColumns::Group(group) => group.metrics(),
        };
        let mono = cx.theme().mono_font_family.clone();
        let accent = brand_accent(cx);
        let all_row_symbols: Vec<String> = rows.iter().map(|r| r.quote.symbol.clone()).collect();
        let all_checked = !all_row_symbols.is_empty()
            && all_row_symbols
                .iter()
                .all(|sym| self.checked_symbols.contains(sym));
        let checked_in_view: Vec<String> = all_row_symbols
            .iter()
            .filter(|sym| self.checked_symbols.contains(*sym))
            .cloned()
            .collect();
        let checked_count = checked_in_view.len();
        let store = self.store.read(cx);
        let result_ready = store.screener_result().value().is_some();
        let loading = matches!(store.screener_result(), crate::store::RemoteData::Loading)
            || self.search_task.is_some();
        let count = self.official.total;
        let count_label = result_ready.then(|| format!("符合条件的股票 {count} 只"));
        let page_count = count.div_ceil(RESULTS_PER_PAGE);
        let show_industry = self.columns == ResultColumns::Overview;
        let (to_remove, to_add): (Vec<_>, Vec<_>) = checked_in_view
            .into_iter()
            .partition(|symbol| store.is_watched(symbol));
        let active_quote = rows
            .iter()
            .find(|r| self.selected_symbol.as_deref() == Some(r.quote.symbol.as_str()))
            .or_else(|| rows.first())
            .map(|r| {
                (
                    r.quote.symbol.clone(),
                    r.quote.name.clone(),
                    r.quote.last_done.clone(),
                )
            });

        let table_min_width = rems(20.0 + 6.0 * columns.len() as f32 + if show_industry { 8. } else { 0. });
        let table_header =
            // 表头：多选框 + 「代码」「名称」+ 右对齐数值列
            h_flex()
                .flex_shrink_0()
                .px_4()
                .py_1()
                .gap_2()
                .items_center()
                .border_y_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().secondary.opacity(0.32))
                .child(
                    Checkbox::new("scr-select-all")
                        .small()
                        .checked(all_checked)
                        .on_click(cx.listener(move |this, checked, _, cx| {
                            if *checked {
                                for sym in &all_row_symbols {
                                    this.checked_symbols.insert(sym.clone());
                                }
                            } else {
                                for sym in &all_row_symbols {
                                    this.checked_symbols.remove(sym);
                                }
                            }
                            this.watchlist_feedback = None;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .w_32()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("代码"),
                )
                .child(
                    div()
                        .min_w_32()
                        .when(show_industry, |name| name.flex_1())
                        .when(!show_industry, |name| name.w_32().flex_shrink_0())
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("名称"),
                )
                .children(columns.iter().map(|metric| {
                    h_flex().flex_1().min_w_20().justify_end().child(
                        self.sort_button(metric.official_key(), metric.column_label(), cx),
                    )
                }))
                .when(show_industry, |header| {
                    header.child(
                        h_flex()
                            .flex_1()
                            .min_w_32()
                            .child(self.sort_button(INDUSTRY_KEY, "行业", cx)),
                    )
                });
        let table_rows =
            // 数据行：单行高密度桌面表格（代码徽章 + 名称 + 涨跌着色价格/涨跌幅 + 等宽数值）
            v_flex()
                .id("screener-results")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .id(("screener-results-scroll", self.results_revision))
                .when(rows.is_empty(), |list| {
                    if !store.logged_in() {
                        list.child(data_login(cx))
                    } else {
                        list.child(match store.screener_result() {
                            crate::store::RemoteData::Failed => super::data_empty_text(
                                store.screener_error().unwrap_or("筛选失败").to_owned(), cx,
                            ).child(Button::new("scr-retry").xsmall().outline().label("重试")
                                .on_click(cx.listener(|this, _, _, cx| this.search_page(this.page, true, cx)))),
                            crate::store::RemoteData::Loading => data_empty("正在筛选…", cx),
                            crate::store::RemoteData::Idle if self.search_task.is_some() => data_empty("正在筛选…", cx),
                            crate::store::RemoteData::Idle if self.deepseek_only => data_empty("暂无该市场的 DeepSeek 概念筛选条件", cx),
                            _ => data_empty("暂无符合条件的股票", cx),
                        })
                    }
                })
                .children(rows.iter().enumerate().map(|(row_ix, row)| {
                    let quote = row.quote;
                    let result_quote = quote.clone();
                    let symbol = quote.symbol.clone();
                    let (code, market_tag) = match symbol.rsplit_once('.') {
                        Some((ticker, suffix)) => (ticker.to_owned(), Some(suffix.to_owned())),
                        None => (symbol.clone(), None),
                    };
                    let selected = self.selected_symbol.as_deref() == Some(symbol.as_str());
                    let is_checked = self.checked_symbols.contains(&symbol);
                    let in_watchlist = store.is_watched(&symbol);
                    let sym_for_check = symbol.clone();
                    let price_change_color = change_color(
                        parse_change_percent(&quote.change_percent),
                        &quote.symbol,
                        cx,
                    );
                    h_flex()
                        .id(SharedString::from(format!("scr-stock-{symbol}")))
                        .debug_selector(move || format!("scr-stock-row-{row_ix}"))
                        .w_full()
                        .flex_shrink_0()
                        .gap_2()
                        .px_4()
                        .py_1p5()
                        .items_center()
                        .border_b_1()
                        .border_color(cx.theme().border.opacity(0.4))
                        .when(!selected && row_ix % 2 == 1, |row| {
                            row.bg(cx.theme().secondary.opacity(0.18))
                        })
                        .when(selected, |row| row.bg(cx.theme().list_active))
                        .hover(|style| style.bg(cx.theme().secondary.opacity(0.55)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected_symbol = Some(symbol.clone());
                            this.last_result_quote = Some(result_quote.clone());
                            cx.notify();
                        }))
                        .child(
                            Checkbox::new(SharedString::from(format!(
                                "scr-row-check-{row_ix}"
                            )))
                            .small()
                            .checked(is_checked)
                            .on_click(cx.listener(
                                move |this, checked, _, cx| {
                                    if *checked {
                                        this.checked_symbols.insert(sym_for_check.clone());
                                    } else {
                                        this.checked_symbols.remove(&sym_for_check);
                                    }
                                    this.watchlist_feedback = None;
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            h_flex()
                                .w_32()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1()
                                .overflow_hidden()
                                .when_some(market_tag, |cell, tag| {
                                    cell.child(
                                        div()
                                            .flex_shrink_0()
                                            .px_1()
                                            .rounded(px(3.))
                                            .bg(cx.theme().secondary)
                                            .text_xs()
                                            .font_family(mono.clone())
                                            .text_color(cx.theme().muted_foreground)
                                            .child(tag),
                                    )
                                })
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(mono.clone())
                                        .text_color(cx.theme().muted_foreground)
                                        .truncate()
                                        .child(code),
                                ),
                        )
                        .child(
                            h_flex()
                                .min_w_32()
                                .when(show_industry, |name| name.flex_1())
                                .when(!show_industry, |name| name.w_32().flex_shrink_0())
                                .items_center()
                                .gap_1()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .truncate()
                                        .child(quote.name.clone()),
                                )
                                .when(in_watchlist, |cell| {
                                    cell.child(
                                        Icon::new(IconName::StarFill)
                                            .xsmall()
                                            .text_color(accent),
                                    )
                                }),
                        )
                        .children(columns.iter().copied().map(|metric| {
                            let color = if metric == Metric::Price || metric == Metric::Change {
                                price_change_color
                            } else {
                                cx.theme().foreground
                            };
                            div()
                                .flex_1()
                                .min_w_20()
                                .pr_2()
                                .truncate()
                                .text_right()
                                .text_xs()
                                .font_family(mono.clone())
                                .font_weight(
                                    if metric == Metric::Price || metric == Metric::Change {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    },
                                )
                                .text_color(color)
                                .child(metric.display_value(row))
                        }))
                        .when(show_industry, |cell| {
                            cell.child(
                                div()
                                    .flex_1()
                                    .min_w_32()
                                    .truncate()
                                    .text_xs()
                                    .child(
                                        row.fundamentals
                                            .and_then(|data| data.industry.clone())
                                            .unwrap_or_else(|| "—".to_owned()),
                                    ),
                            )
                        })
                }));

        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                // 结果字段分组
                h_flex()
                    .flex_shrink_0()
                    .flex_wrap()
                    .gap_2()
                    .px_4()
                    .py_1p5()
                    .items_center()
                    .child(
                        h_flex().flex_wrap().items_center().gap_1().children(
                            std::iter::once(ResultColumns::Overview)
                                .chain(GROUPS.into_iter().map(ResultColumns::Group))
                                .enumerate()
                                .map(|(ix, columns)| {
                                    Button::new(("scr-columns", ix))
                                        .xsmall()
                                        .label(columns.label())
                                        .when(columns == self.columns, |button| button.primary())
                                        .when(columns != self.columns, |button| button.ghost())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.columns != columns {
                                                this.set_columns(columns);
                                                this.schedule_search(cx, true);
                                                cx.notify();
                                            }
                                        }))
                                }),
                        ),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .child(
                        h_flex()
                            .id("screener-table-viewport")
                            .size_full()
                            .overflow_x_scroll()
                            .lock_scroll_axis()
                            .track_scroll(&self.table_scroll)
                            .child(
                                v_flex()
                                    .size_full()
                                    .min_w(table_min_width)
                                    .flex_shrink_0()
                                    .child(table_header)
                                    .child(table_rows),
                            ),
                    )
                    .child(
                        div().absolute().inset_0().child(
                            Scrollbar::horizontal(&self.table_scroll)
                                .mode(ScrollbarMode::Always)
                                .viewport_from_layout(),
                        ),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .px_4()
                    .py_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .when_some(count_label, |bar, label| {
                                bar.child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(label),
                                )
                            })
                            .when(page_count > 1 || self.page > 0, |bar| {
                                bar.child(
                                    Button::new("scr-page-prev").xsmall().outline().label("上一页")
                                        .disabled(loading || self.page == 0)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.search_page(this.page.saturating_sub(1), true, cx);
                                        })),
                                )
                                .child(div().text_xs().text_color(cx.theme().muted_foreground)
                                    .child(if result_ready {
                                        format!("{} / {}", self.page + 1, page_count.max(1))
                                    } else {
                                        format!("第 {} 页", self.page + 1)
                                    }))
                                .child(
                                    Button::new("scr-page-next").xsmall().outline().label("下一页")
                                        .disabled(loading || self.page + 1 >= page_count)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.search_page(this.page + 1, true, cx);
                                        })),
                                )
                            })
                            .when(checked_count > 0, |bar| {
                                bar.child(
                                    div()
                                        .text_xs()
                                        .font_family(mono.clone())
                                        .text_color(accent)
                                        .child(format!("已选 {checked_count} 只")),
                                )
                                .when(!to_add.is_empty(), |bar| {
                                    bar.child(
                                        Button::new("scr-add-watchlist")
                                            .xsmall()
                                            .primary()
                                            .icon(IconName::Star)
                                            .label("加入自选")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.set_watchlist(&to_add, true, cx);
                                            })),
                                    )
                                })
                                .when(
                                    !to_remove.is_empty(),
                                    |bar| {
                                        bar.child(
                                            Button::new("scr-remove-watchlist")
                                                .xsmall()
                                                .outline()
                                                .label("取消自选")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.set_watchlist(&to_remove, false, cx);
                                                })),
                                        )
                                    },
                                )
                            })
                            .when_some(self.watchlist_feedback.clone(), |bar, msg| {
                                bar.child(div().text_xs().text_color(accent).child(msg))
                            }),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("scr-pl-calc")
                                    .xsmall()
                                    .ghost()
                                    .label("盈亏计算")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let (symbol, name, price) = match &active_quote {
                                            Some((symbol, name, price)) => {
                                                (Some(symbol.clone()), Some(name.clone()), Some(price.clone()))
                                            }
                                            None => (None, None, None),
                                        };
                                        this.open_pl_calc_dialog(symbol, name, price, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("scr-refresh-results")
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::RefreshCw)
                                    .accessibility_label("刷新筛选结果")
                                    .tooltip("刷新筛选结果")
                                    .disabled(loading || !store.logged_in())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.search_page(this.page, true, cx);
                                    })),
                            ),
                    ),
            )
    }

    fn set_watchlist(&mut self, symbols: &[String], watched: bool, cx: &mut Context<Self>) {
        let count = self.store.update(cx, |store, cx| {
            store.set_watchlist_membership(symbols, watched, cx)
        });
        for symbol in symbols {
            self.checked_symbols.remove(symbol);
        }
        let action = if watched {
            "已加入自选"
        } else {
            "已取消自选"
        };
        self.watchlist_feedback = (count > 0).then(|| format!("{action} {count} 只"));
        cx.notify();
    }

    fn render_detail(&self, row: &ResultRow<'_>, cx: &Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let live_quote = store.quote(&row.quote.symbol);
        let quote = live_quote.unwrap_or(row.quote);
        let symbol = quote.symbol.clone();
        let mono = cx.theme().mono_font_family.clone();

        let preview = (self.preview_symbol.as_deref() == Some(symbol.as_str()))
            .then_some(self.preview_data.as_ref()).flatten();
        let detail = preview.and_then(|preview| preview.as_ref().ok())
            .and_then(|preview| preview.detail.as_ref().ok());
        let detail_error = preview.and_then(|preview| match preview {
            Ok(preview) => preview.detail.as_ref().err(),
            Err(error) => Some(error),
        });
        let live_depth = store.depth_for(&symbol).map(AsRef::as_ref)
            .filter(|depth| !depth.bids.is_empty() || !depth.asks.is_empty());
        let snapshot_depth = detail.map(|detail| detail.depth());
        let depth = live_depth.or(snapshot_depth.as_ref());
        let depth_source = if live_depth.is_some() { None } else { detail.and_then(|detail| detail.depth_label()) };
        let snapshot = detail.filter(|_| live_quote.is_none());
        let raw_price = snapshot.and_then(|detail| detail.last_done.as_deref()).unwrap_or(&quote.last_done);
        let price = preview_price(raw_price);
        let previous = preview_price(snapshot.and_then(|detail| detail.prev_close.as_deref()).unwrap_or(&quote.prev_close));
        let open = preview_price(snapshot.and_then(|detail| detail.open.as_deref()).unwrap_or(&quote.open));
        let high = preview_price(snapshot.and_then(|detail| detail.high.as_deref()).unwrap_or(&quote.high));
        let low = preview_price(snapshot.and_then(|detail| detail.low.as_deref()).unwrap_or(&quote.low));
        let price_change = price.zip(previous).map(|(price, previous)| (price - previous, (price - previous) / previous));
        let price_color = price_change.map_or_else(
            || change_color(parse_change_percent(&quote.change_percent), &symbol, cx),
            |(_, ratio)| change_color(ratio, &symbol, cx),
        );
        let price_change = price_change.map_or_else(
            || format_change_percent(&quote.change_percent),
            |(change, ratio)| format!("{change:+.3}  {:+.2}%", ratio * 100.),
        );
        let timestamp = snapshot.and_then(|detail| detail.timestamp.as_deref())
            .and_then(|timestamp| timestamp.parse().ok()).unwrap_or(quote.timestamp);
        let amplitude = high.zip(low).zip(previous).map(|((high, low), previous)| (high - low) / previous * 100.);
        let quoted_row = ResultRow { quote, fundamentals: None };
        let mut quote_pairs = vec![
            ("今开", preview_metric("今开", open)),
            ("昨收", preview_metric("昨收", previous)),
            ("最高", preview_metric("最高", high)),
            ("最低", preview_metric("最低", low)),
            ("成交量", Metric::Volume.display_value(&quoted_row)),
            ("成交额", Metric::Turnover.display_value(&quoted_row)),
            ("振幅", preview_metric("振幅", amplitude)),
        ];
        if let Some(detail) = detail {
            quote_pairs.extend(detail.metrics(price).into_iter().filter_map(|(label, value)| {
                Some((label, preview_metric(label, Some(value?))))
            }));
        } else if row.fundamentals.is_some() {
            quote_pairs.extend([
                ("总市值", Metric::MarketCap.display_value(row)),
                ("流通市值", Metric::FloatMarketCap.display_value(row)),
                ("市盈率 (TTM)", Metric::Pe.display_value(row)),
                ("市净率", Metric::Pb.display_value(row)),
                ("股息率", Metric::Dividend.display_value(row)),
            ]);
        }
        let session_quote = detail.and_then(|detail| detail.market_price()).map(|(session_price, timestamp)| {
            format!("时段快照 {session_price:.3} · {}", preview_time(timestamp))
        });
        let quality_metrics = [
            ("净资产收益率", Metric::ReturnOnEquity.display_value(row)),
            ("营业净利率", Metric::NetMargin.display_value(row)),
            ("营收增幅", Metric::RevenueGrowth.display_value(row)),
            ("净利润增幅", Metric::ProfitGrowth.display_value(row)),
            ("资产负债率", Metric::DebtRatio.display_value(row)),
        ];

        let content = v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_3()
            .when_some(detail_error, |panel, error| {
                panel.child(h_flex().items_start().gap_2()
                    .child(div().flex_1().min_w_0().text_xs().text_color(cx.theme().danger)
                        .child(format!("扩展行情加载失败：{error}")))
                    .child(Button::new("scr-preview-retry").xsmall().outline().label("重试")
                        .on_click(cx.listener(|this, _, _, cx| this.load_preview(cx)))))
            })
            .when(self.preview_tab == PreviewTab::Quotes, |panel| {
                let levels = depth.map_or(1, |depth| depth.bids.len().max(depth.asks.len()).clamp(1, 5));
                panel
                    .when(store.logged_in(), |panel| panel.child(
                        v_flex().debug_selector(|| "screener-depth-preview".into()).gap_1()
                            .child(h_flex().justify_between().gap_2().text_xs()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child("买卖盘口"))
                                .when_some(depth_source, |header, source| header.child(
                                    div().text_color(cx.theme().muted_foreground).child(source.to_owned())
                                )))
                            .child(render_depth_levels(&symbol, depth, levels, cx))
                            .child(self.preview_trades.clone())
                    ))
                    .when(row.fundamentals.is_some(), |panel| panel.child(
                        // 盈利与财务
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .pb_1()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().muted_foreground)
                                    .child("盈利与财务"),
                            )
                            .children(quality_metrics.into_iter().map(|(label, value)| {
                                h_flex()
                                    .py_1()
                                    .gap_2()
                                    .justify_between()
                                    .items_center()
                                    .border_b_1()
                                    .border_color(cx.theme().border.opacity(0.4))
                                    .text_xs()
                                    .child(
                                        div().text_color(cx.theme().muted_foreground).child(label),
                                    )
                                    .child(
                                        div()
                                            .font_family(mono.clone())
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(value),
                                    )
                            })),
                    ))
            })
            .when(self.preview_tab == PreviewTab::News, |panel| {
                if !store.logged_in() {
                    return panel.child(data_empty("登录后可查看个股资讯", cx));
                }
                let panel = panel.when_some(store.stock_news_refresh_error_for(&symbol), |panel, error| {
                    panel.child(div().text_xs().text_color(cx.theme().muted_foreground)
                        .child(format!("资讯刷新失败 · {error}")))
                });
                match store.stock_news_for(&symbol) {
                    RemoteData::Ready(Ok(news)) if !news.articles().is_empty() => {
                        panel.children(news.articles().iter().enumerate().map(|(index, article)| {
                            render_news_article(article, index, true, cx)
                        }))
                    }
                    RemoteData::Ready(Ok(_)) => panel.child(data_empty("暂无相关资讯", cx)),
                    RemoteData::Ready(Err(error)) => panel.child(data_empty("资讯加载失败", cx)
                        .child(div().text_xs().whitespace_normal().child(error.clone()))),
                    RemoteData::Failed => panel.child(data_empty("资讯加载失败", cx)),
                    _ => panel.child(data_empty("正在加载资讯…", cx)),
                }
            });

        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(
                // 标的身份与主报价
                v_flex()
                    .flex_shrink_0()
                    .debug_selector(|| "scr-preview-quote-header".into())
                    .gap_1()
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_baseline()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(quote.name.clone()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .font_family(mono.clone())
                                    .text_color(cx.theme().muted_foreground)
                                    .child(detail.and_then(|detail| detail.exchange.as_deref())
                                        .map_or_else(|| quote.symbol.clone(), |exchange| format!("{} · {exchange}", quote.symbol))),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_baseline()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_baseline()
                                    .gap_2()
                                    .text_color(price_color)
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_family(mono.clone())
                                            .font_weight(FontWeight::BOLD)
                                            .child(price.map_or("—", |_| raw_price).to_owned()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_family(mono.clone())
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(price_change),
                                    ),
                            )
                            .when_some(detail.and_then(|detail| detail.currency.clone()), |row, currency| {
                                row.child(div().text_xs().text_color(cx.theme().muted_foreground).child(currency))
                            }),
                    )
                    .when(live_quote.is_some() || detail.is_some(), |header| {
                        let status = detail.and_then(|detail| detail.status_desc.as_ref())
                            .map(|status| status.status_desc.as_str()).filter(|status| !status.is_empty())
                            .unwrap_or_else(|| trade_status_label(quote.trade_status));
                        let status = if timestamp > 0 {
                            format!("{status} · 本机 {}", preview_time(timestamp))
                        } else {
                            status.to_owned()
                        };
                        header.child(div().text_xs().text_color(cx.theme().muted_foreground).child(status))
                    })
                    .when_some(session_quote, |header, text| {
                        header.child(div().debug_selector(|| "scr-session-quote".into()).text_xs()
                            .text_color(cx.theme().muted_foreground).child(text))
                    }),
            )
            .child(
                // 盘口与成交 2 列紧凑网格（加宽列间距，避免数值贴边碰撞）
                div()
                    .flex_shrink_0()
                    .grid()
                    .grid_cols(2)
                    .gap_x_4()
                    .gap_y_1p5()
                    .px_2p5()
                    .py_2()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().secondary.opacity(0.32))
                    .children(quote_pairs.into_iter().map(|(label, value)| {
                        h_flex()
                            .min_w_0()
                            .justify_between()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(cx.theme().muted_foreground)
                                        .child(if label == "市盈率 (TTM)" { "PE (TTM)" } else { label }),
                            )
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .font_weight(FontWeight::MEDIUM)
                                    .flex_shrink_0()
                                    .child(value),
                            )
                    })),
            )
            .child(
                // 行情 / 资讯 页签栏（对照参考图右侧个股预览下半区）
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .justify_between()
                    .items_center()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .pb_1()
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("scr-preview-tab-quotes")
                                    .xsmall()
                                    .label("行情")
                                    .when(self.preview_tab == PreviewTab::Quotes, |b| b.primary())
                                    .when(self.preview_tab != PreviewTab::Quotes, |b| b.ghost())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.preview_tab = PreviewTab::Quotes;
                                        this.layout_changed(cx);
                                    })),
                            )
                            .child(
                                Button::new("scr-preview-tab-news")
                                    .xsmall()
                                    .label("资讯")
                                    .debug_selector(|| "scr-preview-tab-news".into())
                                    .when(self.preview_tab == PreviewTab::News, |b| b.primary())
                                    .when(self.preview_tab != PreviewTab::News, |b| b.ghost())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.preview_tab = PreviewTab::News;
                                        this.load_preview_news(false, cx);
                                        this.layout_changed(cx);
                                    })),
                            ),
                    )
                    .when(self.preview_tab == PreviewTab::News, |tabs| {
                        tabs.child(Button::new("scr-refresh-news").xsmall().ghost()
                            .icon(IconName::RefreshCw).accessibility_label("刷新资讯").tooltip("刷新资讯")
                            .debug_selector(|| "scr-refresh-news".into())
                            .disabled(!store.logged_in())
                            .on_click(cx.listener(|this, _, _, cx| this.load_preview_news(true, cx))))
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .id(("scr-preview-scroll", usize::from(self.preview_tab == PreviewTab::News)))
                    .child(content),
            )
    }

    fn render_preview(
        &self,
        selected: Option<&ResultRow<'_>>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let open_symbol = selected.map(|row| row.quote.symbol.clone());
        let content = match selected {
            Some(row) => self.render_detail(row, cx).into_any_element(),
            None => div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(if self.store.read(cx).logged_in() {
                    "暂无可预览的个股"
                } else {
                    "登录后可查看个股行情"
                })
                .into_any_element(),
        };
        v_flex()
            .id("screener-stock-preview")
            .w_full()
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .overflow_hidden()
            .border_l_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .flex_shrink_0()
                    .justify_between()
                    .items_center()
                    .px_3()
                    .py_1p5()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().muted_foreground)
                            .child("个股预览"),
                    )
                    .when_some(open_symbol, |bar, symbol| {
                        bar.child(
                            Button::new("scr-open-stock")
                                .xsmall()
                                .outline()
                                .label("打开个股")
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(ScreenerViewEvent::OpenStock(symbol.clone()))
                                })),
                        )
                    }),
            )
            .child(v_flex().flex_1().min_h_0().p_3().child(content))
    }
}

fn preview_price(text: &str) -> Option<f64> {
    text.parse::<f64>().ok().filter(|price| price.is_finite() && *price > 0.)
}

fn preview_metric(label: &str, value: Option<f64>) -> String {
    let Some(value) = value.filter(|value| value.is_finite()) else { return "—".to_owned() };
    match label {
        "总市值" | "流通市值" => format_compact_cn(value),
        "振幅" | "换手率" | "股息率" => format!("{value:.2}%"),
        "市盈率 (TTM)" | "市净率" | "量比" => format!("{value:.2}"),
        _ => format!("{value:.3}"),
    }
}

fn preview_time(timestamp: i64) -> String {
    let date = if timestamp >= 100_000_000_000 {
        chrono::DateTime::from_timestamp_millis(timestamp)
    } else {
        chrono::DateTime::from_timestamp(timestamp, 0)
    };
    date.map_or_else(|| "—".to_owned(), |date| {
        date.with_timezone(&chrono::Local).format("%m-%d %H:%M:%S").to_string()
    })
}

impl Render for ScreenerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .id("screener-root")
            .on_action(cx.listener(|this, _: &CreateCustomStrategy, window, cx| {
                this.open_strategy(CUSTOM, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveNewStrategy, window, cx| {
                this.open_save_dialog(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveExistingStrategy, window, cx| {
                this.open_save_dialog(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleRightPanel, _, cx| this.toggle_right_panel(cx)))
            .on_action(cx.listener(|this, _: &ToggleLandingPanel, _, cx| {
                let show_quote = this.show_quote_panel(cx);
                this.landing_quote_override = Some(!show_quote);
                this.right_panel_open = true;
                this.layout_changed(cx);
            }))
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground);
        let Some(active) = self.strategy else {
            let market = self.market(cx);
            let quote_mode = self.show_quote_panel(cx);
            let show_quotes = self.right_panel_open && quote_mode && window.viewport_size().width / window.rem_size() >= 58.;
            let symbol = show_quotes.then(|| self.landing_preview(self.store.read(cx), market))
                .flatten().map(|row| row.quote.symbol.clone());
            self.sync_depth_preview(symbol, cx);
            return root.child(self.render_landing(window, cx));
        };
        let strategy = active.preset;
        let name = active
            .saved_index
            .map(|index| self.saved_strategies[index].name.clone());
        let save_name = name.clone();
        let (official_q, official_f) = self.official_snapshot();
        let rows: Vec<_> = official_q.iter().zip(&official_f)
            .map(|(quote, fundamentals)| ResultRow { quote, fundamentals: Some(fundamentals) })
            .collect();
        let selected = rows
            .iter()
            .find(|row| self.selected_symbol.as_deref() == Some(row.quote.symbol.as_str()))
            .or_else(|| rows.first());
        let selected_symbol = selected.map(|row| row.quote.symbol.as_str());
        if self.selected_symbol.as_deref() != selected_symbol {
            self.selected_symbol = selected_symbol.map(str::to_owned);
        }

        let viewport_rems = window.viewport_size().width / window.rem_size();
        let quote_mode = self.show_quote_panel(cx);
        let sidebar = self.right_panel_open && viewport_rems >= 58.;
        let filter_width = if sidebar { (viewport_rems - 10.) * 0.68 } else { viewport_rems - 10. };
        let field_cols = if filter_width >= 78. { 4 } else if filter_width >= 48. { 3 } else { 2 };
        let depth_symbol = selected_symbol.filter(|_| sidebar && quote_mode).map(str::to_owned);
        let main = v_flex()
            .size_full()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .px_4()
                    .py_2()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_2p5()
                            .items_center()
                            .child(
                                Button::new("scr-back")
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::ChevronLeft)
                                    .accessibility_label("返回选股器")
                                    .tooltip("返回选股器")
                                    .debug_selector(|| "scr-back".into())
                                    .on_click(cx.listener(|this, _, _, cx| this.show_landing(cx))),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(
                                        name.unwrap_or_else(|| {
                                            strategy.label.to_owned()
                                        }),
                                    ),
                            ),
                    )
                    .child(self.render_panel_controls("scr-detail-ctl", cx)),
            )
            .child(self.render_filters(
                active,
                save_name,
                field_cols,
                cx,
            ))
            .when(self.right_panel_open && !quote_mode && !sidebar, |col| {
                col.child(self.render_compact_shortcut_bar(cx))
            })
            .child(self.render_table(&rows, cx));
        let page = root.child(self.split_panels(main, sidebar.then(|| {
            if quote_mode {
                self.render_preview(selected, cx).into_any_element()
            } else {
                self.render_shortcut(cx).into_any_element()
            }
        })));
        self.sync_depth_preview(depth_symbol, cx);
        page
    }
}
