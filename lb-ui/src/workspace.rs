use std::rc::Rc;

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Placement, Sizable as _, ThemeMode, TitleBar,
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    dock::{DockArea, DockEvent, DockLayout, DockPlacement, DockSkin, ToggleZoom, panel_handle},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    status_bar::StatusBar,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use lb_contract::SessionState;
use serde::Deserialize;

use crate::{
    layout_store::{LayoutPage, LayoutStore, restore_dock},
    pages::{
        AssetsView, AssetsViewEvent, MarketView, MarketViewEvent, QuantView, ScreenerView,
        ScreenerViewEvent, SettingsView, TilesView, TilesViewEvent,
    },
    panels::{
        AlertsPanel, ChartPanel, ConstituentPanel, DepthPanel, DiscussionPanel,
        FlowPanel, NewsPanel, QuoteDetailPanel, StockDetailTab, WatchlistPanel,
        stock_account::{StockAccountPanel, StockAccountTab},
        stock_orders::{OrderTab, StockOrdersPanel},
        watchlist_research::{ResearchKind, WatchlistResearchPanel},
    },
    prefs::{AppPrefs, change_color, format_change_percent, parse_change_percent},
    store::{QuoteStoreEntity, QuoteStoreUiEvent, ScanState},
};

actions!(
    lb_ui,
    [
        FocusSearch,
        ToggleThemeMode,
        CycleColorScheme,
        ResetLayout,
        OpenLoginDialog,
        ToggleSidebar
    ]
);

#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = lb_ui, no_json)]
pub struct NavigateHistory(pub NavSection);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub enum NavSection {
    /// 个股工作台（四区 Dock：自选 + K线 + 盘口 + 资金流 + 异动）
    Stock,
    /// 自选列表全屏视图
    Watchlist,
    /// 市场（沪深/港股 概览 · 板块 · 热力图 · 财报日历 · 异动）
    #[default]
    Market,
    /// 资产（总览 · 分布 · 盈亏 · 持仓 · 订单）
    Assets,
    /// 选股器（预设策略卡片 + 智能选股器）
    Screener,
    /// 多股同列（官方 custom 工作区，Tiles 宫格）
    Tiles,
    /// 量化（指标/策略编辑器 + 信号预警）
    Quant,
    /// 设置（涨跌配色 · 主题 · 数据源）
    Settings,
}


impl NavSection {
    fn label(self) -> &'static str {
        match self {
            NavSection::Stock => "个股",
            NavSection::Watchlist => "自选",
            NavSection::Market => "市场",
            NavSection::Assets => "资产",
            NavSection::Screener => "选股器",
            NavSection::Tiles => "自定义",
            NavSection::Quant => "量化",
            NavSection::Settings => "设置",
        }
    }

    fn icon(self) -> IconName {
        match self {
            NavSection::Stock => IconName::ChartPie,
            NavSection::Watchlist => IconName::Heart,
            NavSection::Market => IconName::LayoutDashboard,
            NavSection::Assets => IconName::CircleCheck,
            NavSection::Screener => IconName::Search,
            NavSection::Tiles => IconName::Frame,
            NavSection::Quant => IconName::SquareTerminal,
            NavSection::Settings => IconName::Settings,
        }
    }
}

const MAIN_DOCK_ID: &str = "lb-main-dock";
/// 自选页独立 dock（官方 watchlist_groups 是独立于 stocks 的一份布局）
const WATCHLIST_DOCK_ID: &str = "lb-watchlist-dock";

pub struct LbWorkspace {
    store: Entity<QuoteStoreEntity>,
    active_nav: NavSection,
    ticker_market: crate::prefs::MarketFilter,
    nav_back: Vec<NavSection>,
    nav_forward: Vec<NavSection>,
    nav_history: Vec<NavSection>,
    sidebar_expanded: bool,
    login_dialog_open: bool,
    dock_area: Entity<DockArea>,
    /// 自选页独立的 DockArea（官方 watchlist_groups 是独立布局，不能复用个股页 dock）
    watchlist_dock_area: Entity<DockArea>,
    watchlist_panel: Entity<WatchlistPanel>,
    full_watchlist_panel: Entity<WatchlistPanel>,
    chart_panel: Entity<ChartPanel>,
    depth_panel: Entity<DepthPanel>,
    stock_account_panels: [Entity<StockAccountPanel>; 2],
    stock_order_panels: [Entity<StockOrdersPanel>; 3],
    quote_detail_panel: Entity<QuoteDetailPanel>,
    constituent_panel: Entity<ConstituentPanel>,
    news_panel: Entity<NewsPanel>,
    discussion_panel: Entity<DiscussionPanel>,
    /// 自选页专属面板（PanelId 来自 entity_id，同一实体不能挂两个 DockArea）
    watchlist_depth_panel: Entity<DepthPanel>,
    watchlist_quote_detail_panel: Entity<QuoteDetailPanel>,
    watchlist_constituent_panel: Entity<ConstituentPanel>,
    watchlist_news_panel: Entity<NewsPanel>,
    watchlist_financial_panel: Entity<WatchlistResearchPanel>,
    watchlist_profile_panel: Entity<WatchlistResearchPanel>,
    market_view: Entity<MarketView>,
    tiles_view: Entity<TilesView>,
    assets_view: Entity<AssetsView>,
    screener_view: Entity<ScreenerView>,
    quant_view: Entity<QuantView>,
    settings_view: Entity<SettingsView>,
    _skin: Rc<DockSkin>,
    _watchlist_skin: Rc<DockSkin>,
    _subscriptions: Vec<Subscription>,
}

impl LbWorkspace {
    #[cfg(test)]
    pub(crate) fn stock_dock(&self) -> &Entity<DockArea> {
        &self.dock_area
    }

    /// 市场页实体（快照工具 / 测试用）
    pub fn market_view(&self) -> &Entity<MarketView> {
        &self.market_view
    }

    #[doc(hidden)]
    #[doc(hidden)]
    pub fn screener_preview_loaded(&self, cx: &App) -> bool {
        self.screener_view.read(cx).preview_data_loaded()
    }

    #[doc(hidden)]
    pub fn stock_snapshot_data(&self, cx: &App) -> Option<(usize, usize)> {
        let store = self.store.read(cx);
        let detail = store.stock_quote_detail().value()?.as_ref().ok()?;
        let depth = store.selected_depth().filter(|depth| !depth.bids.is_empty() || !depth.asks.is_empty());
        let levels = depth.as_deref().map_or_else(|| detail.depth(), Clone::clone);
        let depth_count = levels.bids.len() + levels.asks.len();
        let trades = self.depth_panel.read(cx).recent_trade_count()?;
        self.chart_panel.read(cx).intraday_loaded()
            .then_some((depth_count, trades))
    }

    pub fn show_screener_snapshot_market(&self, market: crate::prefs::MarketFilter, window: &mut Window, cx: &mut App) {
        self.screener_view.update(cx, |view, cx| view.show_snapshot_market(market, window, cx));
    }


    /// 当前导航区名（快照工具诊断用）
    pub fn active_nav_name(&self) -> &'static str {
        self.active_nav.label()
    }


    pub fn bind_keys(cx: &mut App) {
        MarketView::bind_keys(cx);
        cx.bind_keys([
            KeyBinding::new("/", FocusSearch, None),
            KeyBinding::new("cmd-k", FocusSearch, None),
            KeyBinding::new("cmd-b", ToggleSidebar, None),
            KeyBinding::new("shift-escape", ToggleZoom, None),
            KeyBinding::new("cmd-shift-l", ToggleThemeMode, None),
            KeyBinding::new("cmd-shift-c", CycleColorScheme, None),
            KeyBinding::new("cmd-/", OpenLoginDialog, None),
        ]);
    }

    pub fn new(
        store: Entity<QuoteStoreEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (dock_area, skin) =
            DockSkin::dock_area(MAIN_DOCK_ID, Some(LayoutPage::Stock.version()), window, cx);
        let (watchlist_dock_area, watchlist_skin) = DockSkin::dock_area(
            WATCHLIST_DOCK_ID, Some(LayoutPage::Watchlist.version()), window, cx,
        );

        let watchlist_panel = cx.new(|cx| WatchlistPanel::new(store.clone(), false, window, cx));
        let full_watchlist_panel = cx.new(|cx| WatchlistPanel::new(store.clone(), true, window, cx));
        let chart_panel = cx.new(|cx| ChartPanel::new(store.clone(), window, cx));
        let depth_panel = cx.new(|cx| DepthPanel::new(store.clone(), window, cx));
        let stock_account_panels = [StockAccountTab::Trade, StockAccountTab::Positions].map(|tab| {
            cx.new(|cx| StockAccountPanel::new(store.clone(), tab, cx))
        });
        let stock_order_panels = [OrderTab::Today, OrderTab::History, OrderTab::Grid].map(|tab| {
            cx.new(|cx| StockOrdersPanel::new(store.clone(), tab, window, cx))
        });
        // 官方个股页右侧五个面板：行情详情 / 成分股 / 报价(盘口) / 资讯 / 讨论
        let quote_detail_panel = cx.new(|cx| QuoteDetailPanel::new(store.clone(), window, cx));
        let constituent_panel = cx.new(|cx| ConstituentPanel::new(store.clone(), window, cx));
        let news_panel = cx.new(|cx| NewsPanel::new(store.clone(), window, cx));
        let discussion_panel = cx.new(|cx| DiscussionPanel::new(store.clone(), window, cx));
        // 自选页右 dock 专属面板（同一实体不能挂两个 DockArea）
        let watchlist_depth_panel = cx.new(|cx| DepthPanel::new(store.clone(), window, cx).for_watchlist());
        let watchlist_quote_detail_panel =
            cx.new(|cx| QuoteDetailPanel::new(store.clone(), window, cx));
        let watchlist_constituent_panel =
            cx.new(|cx| ConstituentPanel::new(store.clone(), window, cx));
        let watchlist_news_panel = cx.new(|cx| NewsPanel::new(store.clone(), window, cx));
        let watchlist_financial_panel =
            cx.new(|cx| WatchlistResearchPanel::new(store.clone(), ResearchKind::Financials, window, cx));
        let watchlist_profile_panel =
            cx.new(|cx| WatchlistResearchPanel::new(store.clone(), ResearchKind::Profile, window, cx));
        let market_view = cx.new(|cx| MarketView::new(store.clone(), window, cx));
        let tiles_view = cx.new(|cx| TilesView::new(store.clone(), window, cx));
        store.update(cx, |store, cx| {
            store.load_market_indexes(cx);
            store.load_market_overview(cx);
        });
        // 板块数据由市场页按当前市场和子页加载。
        market_view.update(cx, |view, cx| view.ensure_sectors_loaded(cx));
        let assets_view = cx.new(|cx| AssetsView::new(store.clone(), window, cx));
        let screener_view = cx.new(|cx| ScreenerView::new(store.clone(), window, cx));
        let quant_view = cx.new(|cx| QuantView::new(store.clone(), window, cx));
        let settings_view = cx.new(|_| SettingsView);

        Self::apply_default_layout(
            &dock_area,
            &watchlist_panel,
            &chart_panel,
            &depth_panel,
            &stock_account_panels,
            &stock_order_panels,
            &quote_detail_panel,
            &constituent_panel,
            &news_panel,
            &discussion_panel,
            window,
            cx,
        );
        Self::apply_watchlist_layout(
            &watchlist_dock_area,
            &full_watchlist_panel,
            &watchlist_depth_panel,
            &watchlist_quote_detail_panel,
            &watchlist_constituent_panel,
            &watchlist_news_panel,
            &watchlist_financial_panel,
            &watchlist_profile_panel,
            window,
            cx,
        );

        let mut subscriptions = Vec::new();
        let layout_store = match LayoutStore::open_default() {
            Ok(store) => Some(Rc::new(store)),
            Err(error) => {
                eprintln!("[layout] 无法打开布局库: {error:#}");
                None
            }
        };
        if let Some(store) = &layout_store {
            for (page, dock) in [
                (LayoutPage::Stock, &dock_area),
                (LayoutPage::Watchlist, &watchlist_dock_area),
            ] {
                if let Some(state) = store.restore(page)
                    && let Err(error) = restore_dock(page, dock, state, window, cx)
                {
                    eprintln!("[layout] 无法应用保存的布局，将使用默认布局: {error:#}");
                }
                let store = store.clone();
                subscriptions.push(cx.subscribe(dock, move |_, dock, event, cx| {
                    if matches!(event, DockEvent::LayoutChanged) {
                        store.persist(page, dock.read(cx).dump(cx));
                    }
                }));
            }
            if let Some(state) = store.restore(LayoutPage::Screener) {
                screener_view.update(cx, |view, _| view.restore_layout(state));
            }
            if let Some(state) = store.restore(LayoutPage::Tiles) {
                tiles_view.update(cx, |view, cx| view.restore_layout(state, cx));
            }
        }

        let sync_quote_header = |dock: &Entity<DockArea>, chart: &Entity<ChartPanel>, cx: &mut App| {
            let area = dock.read(cx);
            let right = DockPlacement::Right;
            let has_quote = !area.is_zoomed()
                && area.is_dock_open(right)
                && area.layout(right).is_some_and(|tree| {
                    tree.panels().any(|id| {
                        area.panel(id).is_some_and(|panel| panel.panel_name(cx) == "quote-detail")
                    })
                });
            chart.update(cx, |chart, cx| chart.show_quote_header(!has_quote, cx));
        };
        sync_quote_header(&dock_area, &chart_panel, cx);
        subscriptions.push(cx.observe(&dock_area, move |this, dock, cx| {
            sync_quote_header(&dock, &this.chart_panel, cx);
        }));

        let tiles_layout_store = layout_store.clone();
        let sub_store = cx.subscribe_in(
            &store,
            window,
            |this, store, ev: &QuoteStoreUiEvent, window, cx| match ev {
                QuoteStoreUiEvent::SessionChanged => {
                    if store.read(cx).logged_in() {
                        if this.login_dialog_open {
                            this.login_dialog_open = false;
                            window.close_dialog(cx);
                        }
                        this.load_active_section(cx);
                        store.update(cx, QuoteStoreEntity::load_market_overview);
                        // 登录前右栏面板缓存被标成 LoginRequired（构造首帧即请求），
                        // 清除登录前的状态，让成分股和资讯重新加载。
                        store.update(cx, QuoteStoreEntity::resume_side_panels);
                    }
                    cx.notify();
                }
                QuoteStoreUiEvent::SessionDiagnosticsChanged => {
                    cx.notify();
                    window.refresh();
                }
                QuoteStoreUiEvent::ScanChanged => window.refresh(),
                QuoteStoreUiEvent::QuotesUpdated
                | QuoteStoreUiEvent::FilterChanged => cx.notify(),
                QuoteStoreUiEvent::SelectionChanged => {
                    this.dock_area.update(cx, |_, cx| cx.notify());
                    this.watchlist_dock_area.update(cx, |_, cx| cx.notify());
                    cx.notify();
                }
                _ => {}
            },
        );
        subscriptions.push(sub_store);

        // 从市场页点击标的，打开个股图表。
        let sub_market = cx.subscribe_in(
            &market_view,
            window,
            |this, _, ev: &MarketViewEvent, _, cx| match ev {
                MarketViewEvent::OpenStock(symbol) => {
                    this.store.update(cx, |store, cx| {
                        store.select_symbol(symbol.clone(), cx);
                    });
                    this.chart_panel.update(cx, |panel, cx| {
                        panel.set_active_tab(StockDetailTab::Chart, cx);
                    });
                    this.navigate_to(NavSection::Stock, cx);
                }
            },
        );
        subscriptions.push(sub_market);

        let sub_assets = cx.subscribe_in(
            &assets_view,
            window,
            |this, _, ev: &AssetsViewEvent, _, cx| match ev {
                AssetsViewEvent::OpenStock(symbol) => {
                    this.store.update(cx, |store, cx| {
                        store.select_symbol(symbol.clone(), cx);
                    });
                    this.chart_panel.update(cx, |panel, cx| {
                        panel.set_active_tab(StockDetailTab::Chart, cx);
                    });
                    this.navigate_to(NavSection::Stock, cx);
                }
            },
        );
        subscriptions.push(sub_assets);

        let sub_screener = cx.subscribe_in(
            &screener_view,
            window,
            move |this, view, ev: &ScreenerViewEvent, window, cx| match ev {
                ScreenerViewEvent::LayoutChanged => {
                    if let Some(store) = &layout_store {
                        store.persist(LayoutPage::Screener, view.read(cx).layout_state(window, cx));
                    }
                }
                ScreenerViewEvent::OpenStock(symbol) => {
                    this.store.update(cx, |store, cx| {
                        store.select_symbol(symbol.clone(), cx);
                    });
                    this.chart_panel.update(cx, |panel, cx| {
                        panel.set_active_tab(StockDetailTab::Chart, cx);
                    });
                    this.navigate_to(NavSection::Stock, cx);
                }
            },
        );
        subscriptions.push(sub_screener);

        // 从多股同列点击标的，打开个股图表。
        let sub_tiles = cx.subscribe_in(
            &tiles_view,
            window,
            move |this, view, ev: &TilesViewEvent, window, cx| match ev {
                TilesViewEvent::LayoutChanged => {
                    if let Some(store) = &tiles_layout_store {
                        store.persist(LayoutPage::Tiles, view.read(cx).layout_state(window, cx));
                    }
                }
                TilesViewEvent::OpenStock(symbol) => {
                    this.store.update(cx, |store, cx| {
                        store.select_symbol(symbol.clone(), cx);
                    });
                    this.chart_panel.update(cx, |panel, cx| {
                        panel.set_active_tab(StockDetailTab::Chart, cx);
                    });
                    this.navigate_to(NavSection::Stock, cx);
                }
            },
        );
        subscriptions.push(sub_tiles);

        Self {
            store,
            active_nav: NavSection::Market,
            ticker_market: crate::prefs::MarketFilter::default_tab(),
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            nav_history: vec![NavSection::Market],
            sidebar_expanded: true,
            login_dialog_open: false,
            dock_area,
            watchlist_dock_area,
            watchlist_panel,
            full_watchlist_panel,
            chart_panel,
            depth_panel,
            stock_account_panels,
            stock_order_panels,
            quote_detail_panel,
            constituent_panel,
            news_panel,
            discussion_panel,
            watchlist_depth_panel,
            watchlist_quote_detail_panel,
            watchlist_constituent_panel,
            watchlist_news_panel,
            watchlist_financial_panel,
            watchlist_profile_panel,
            market_view,
            tiles_view,
            assets_view,
            screener_view,
            quant_view,
            settings_view,
            _skin: skin,
            _watchlist_skin: watchlist_skin,
            _subscriptions: subscriptions,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_default_layout(
        dock_area: &Entity<DockArea>,
        watchlist_panel: &Entity<WatchlistPanel>,
        chart_panel: &Entity<ChartPanel>,
        depth_panel: &Entity<DepthPanel>,
        account_panels: &[Entity<StockAccountPanel>; 2],
        order_panels: &[Entity<StockOrdersPanel>; 3],
        quote_detail_panel: &Entity<QuoteDetailPanel>,
        constituent_panel: &Entity<ConstituentPanel>,
        news_panel: &Entity<NewsPanel>,
        discussion_panel: &Entity<DiscussionPanel>,
        window: &mut Window,
        cx: &mut App,
    ) {
        // 个股采用参考截图对应的展开布局。拆分尺寸取自较新的 mainspace_tabs 记录。
        let center = DockLayout::tabs().panel_view(panel_handle(chart_panel.clone()), cx);
        let left = DockLayout::tabs().panel_view(panel_handle(watchlist_panel.clone()), cx);
        let right_bottom = DockLayout::tabs()
            .panel_view(panel_handle(depth_panel.clone()), cx)
            .panel_view(panel_handle(news_panel.clone()), cx)
            .panel_view(panel_handle(discussion_panel.clone()), cx)
            .panel_view(panel_handle(constituent_panel.clone()), cx);
        let viewport = window.viewport_size();
        let right = DockLayout::v_split()
            .child(
                DockLayout::tabs().panel_view(panel_handle(quote_detail_panel.clone()), cx),
                Some(px(430.).min(viewport.height * 0.43)),
            )
            .child(right_bottom, None);
        let bottom = DockLayout::tabs()
            .panel_view(panel_handle(account_panels[0].clone()), cx)
            .panel_view(panel_handle(order_panels[0].clone()), cx)
            .panel_view(panel_handle(order_panels[1].clone()), cx)
            .panel_view(panel_handle(order_panels[2].clone()), cx)
            .panel_view(panel_handle(account_panels[1].clone()), cx);

        // 小窗口先给图表让出空间，宽窗口再展开右侧报价和成交列。
        let right_width = px(660.)
            .min(viewport.width * 0.36)
            .min((viewport.width - px(400.)).max(px(0.)) * 0.5);
        dock_area.update(cx, |area, cx| {
            area.set_center(center, window, cx);
            for (placement, layout, size) in [
                (DockPlacement::Left, left, px(330.).min(viewport.width * 0.20)),
                (DockPlacement::Right, right, right_width),
                (DockPlacement::Bottom, bottom, px(360.).min(viewport.height * 0.36)),
            ] {
                area.set_dock(placement, layout, window, cx);
                area.set_dock_size(placement, size, window, cx);
                area.set_dock_collapsible(placement, true, window, cx);
                if !area.is_dock_open(placement) {
                    area.toggle_dock(placement, window, cx);
                }
            }

            // 回读实际生效的尺寸与开合状态。
            layout_dbg!(
                "[layout] 左栏={:?} 右栏={:?}(open={}) 下栏={:?}",
                area.dock_size(DockPlacement::Left),
                area.dock_size(DockPlacement::Right),
                area.is_dock_open(DockPlacement::Right),
                area.dock_size(DockPlacement::Bottom),
            );
            // 右栏内部结构单独回读：用 `dump()` 导出 DockAreaState，
            // 这和官方客户端存在 SQLite `mainspace_tabs` 里的结构是同一份格式，
            // 直接比对才算"结构和官方一致"，而不是只看外框尺寸。
            let state = area.dump(cx);
            if let Some(dock) = &state.right_dock {
                layout_dbg!(
                    "[layout] 右栏结构 节点={} 子节点={} info={:?}",
                    dock.panel().panel_name,
                    dock.panel().children.len(),
                    dock.panel().info,
                );
                for child in &dock.panel().children {
                    let tabs: Vec<&str> = child
                        .children
                        .iter()
                        .map(|tab| tab.panel_name.as_str())
                        .collect();
                    layout_dbg!(
                        "  [layout]   子节点 {} info={:?} tabs={:?}",
                        child.panel_name, child.info, tabs
                    );
                }
            }
        });
    }

    /// 自选列表占据中心区域，右侧是报价详情和可切换的盘口、资讯等关联面板。
    #[allow(clippy::too_many_arguments)]
    fn apply_watchlist_layout(
        dock_area: &Entity<DockArea>,
        watchlist_panel: &Entity<WatchlistPanel>,
        depth_panel: &Entity<DepthPanel>,
        quote_detail_panel: &Entity<QuoteDetailPanel>,
        constituent_panel: &Entity<ConstituentPanel>,
        news_panel: &Entity<NewsPanel>,
        financial_panel: &Entity<WatchlistResearchPanel>,
        profile_panel: &Entity<WatchlistResearchPanel>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let center = DockLayout::tabs().panel_view(panel_handle(watchlist_panel.clone()), cx);
        let right_bottom = DockLayout::tabs()
            .panel_view(panel_handle(depth_panel.clone()), cx)
            .panel_view(panel_handle(constituent_panel.clone()), cx)
            .panel_view(panel_handle(news_panel.clone()), cx)
            .panel_view(panel_handle(financial_panel.clone()), cx)
            .panel_view(panel_handle(profile_panel.clone()), cx);
        let viewport = window.viewport_size();
        let right = DockLayout::v_split()
            .child(
                DockLayout::tabs().panel_view(panel_handle(quote_detail_panel.clone()), cx),
                Some(px(430.).min(viewport.height * 0.43)),
            )
            .child(right_bottom, None);

        let right_width = px(380.).min(viewport.width * 0.3);
        dock_area.update(cx, |area, cx| {
            area.remove_dock(DockPlacement::Left, window, cx);
            area.remove_dock(DockPlacement::Bottom, window, cx);
            area.set_center(center, window, cx);
            area.set_dock(DockPlacement::Right, right, window, cx);
            area.set_dock_size(DockPlacement::Right, right_width, window, cx);
            area.set_dock_collapsible(DockPlacement::Right, true, window, cx);
            if !area.is_dock_open(DockPlacement::Right) {
                area.toggle_dock(DockPlacement::Right, window, cx);
            }

            // 回读结构与官方对照
            layout_dbg!(
                "[layout] 自选页 右dock={:?}(open={})",
                area.dock_size(DockPlacement::Right),
                area.is_dock_open(DockPlacement::Right),
            );
            let state = area.dump(cx);
            if let Some(center) = Some(&state.center) {
                layout_dbg!(
                    "[layout] 自选页 center 节点={} info={:?}",
                    center.panel_name, center.info
                );
                for child in &center.children {
                    let tabs: Vec<&str> = child
                        .children
                        .iter()
                        .map(|tab| tab.panel_name.as_str())
                        .collect();
                    layout_dbg!(
                        "  [layout]   子节点 {} info={:?} tabs={:?}",
                        child.panel_name, child.info, tabs
                    );
                }
            }
            if let Some(dock) = &state.right_dock {
                layout_dbg!(
                    "[layout] 自选页 右dock结构 节点={} info={:?}",
                    dock.panel().panel_name,
                    dock.panel().info,
                );
                for child in &dock.panel().children {
                    let tabs: Vec<&str> = child
                        .children
                        .iter()
                        .map(|tab| tab.panel_name.as_str())
                        .collect();
                    layout_dbg!(
                        "  [layout]   子节点 {} info={:?} tabs={:?}",
                        child.panel_name, child.info, tabs
                    );
                }
            }
        });
    }

    fn open_login_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.login_dialog_open || self.store.read(cx).logged_in() {
            return;
        }
        self.login_dialog_open = true;
        let store = self.store.clone();
        let workspace = cx.entity().downgrade();

        window.open_dialog(cx, move |dialog, _, cx| {
            let quote_store = store.read(cx);
            let start_scan = {
                let store = store.clone();
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    store.update(cx, |store, cx| store.start_scan(cx));
                }
            };
            let scan = match quote_store.scan() {
                ScanState::Idle => Button::new("login-qr")
                    .label("生成二维码")
                    .on_click(start_scan)
                    .into_any_element(),
                ScanState::Loading => div().text_sm().child("正在生成二维码…").into_any_element(),
                ScanState::Ready(image) => v_flex()
                    .items_center()
                    .gap_2()
                    .child("请使用长桥 App 扫码")
                    .child(img(image.clone()).size_40())
                    .into_any_element(),
                ScanState::Failed(error) => v_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        div()
                            .whitespace_normal()
                            .text_color(cx.theme().danger)
                            .child(error.clone()),
                    )
                    .child(
                        Button::new("login-retry")
                            .outline()
                            .label("重试生成二维码")
                            .on_click(start_scan),
                    )
                    .into_any_element(),
            };
            let workspace_on_close = workspace.clone();
            let workspace_on_button = workspace.clone();
            let expired = matches!(quote_store.session(), SessionState::Expired);
            let messages = [
                quote_store.renewal_error(),
                quote_store.credential_error(),
                quote_store.import_error(),
            ];

            dialog
                .title(if expired {
                    "会话已失效"
                } else {
                    "登录长桥"
                })
                .width(px(360.))
                .overlay_closable(false)
                .close_button(false)
                .on_close(move |_, _, cx| {
                    let _ = workspace_on_close
                        .update(cx, |workspace, _| workspace.login_dialog_open = false);
                })
                .child(
                    v_flex()
                        .w_full()
                        .gap_3()
                        .py_2()
                        .text_sm()
                        .children(messages.into_iter().flatten().map(|message| {
                            div()
                                .whitespace_normal()
                                .text_color(cx.theme().danger)
                                .child(message.to_owned())
                        }))
                        // 恢复路径引导：让用户知道两条路的区别，不用猜
                        .child(
                            div()
                                .w_full()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("两种方式恢复登录：① 已在官方客户端登录 → 点下方「导入官方登录态」立即恢复；② 没有官方登录 → 扫码重新登录"),
                        )
                        .child(scan)
                        // 官方客户端导入：显式按钮，读取本机官方桌面端数据库中最新的登录态
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("已登录官方桌面客户端？"),
                                )
                                .child(
                                    Button::new("login-import-desktop")
                                        .xsmall()
                                        .outline()
                                        .label("导入官方登录态")
                                        .on_click({
                                            let store = store.clone();
                                            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                                                store.update(cx, |store, cx| {
                                                    store.import_desktop(cx)
                                                });
                                            }
                                        }),
                                ),
                        ),
                )
                .footer(
                    Button::new("login-cancel")
                        .label("关闭")
                        .on_click(move |_, window, cx| {
                            let _ = workspace_on_button
                                .update(cx, |workspace, _| workspace.login_dialog_open = false);
                            window.close_dialog(cx);
                        }),
                )
        });
    }

    fn on_focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_nav != NavSection::Stock && self.active_nav != NavSection::Watchlist {
            self.set_active_nav(NavSection::Stock, cx);
            cx.notify();
        }
        let target = if self.active_nav == NavSection::Watchlist {
            &self.full_watchlist_panel
        } else {
            &self.watchlist_panel
        };
        target.update(cx, |panel, cx| {
            panel.focus_search(window, cx);
        });
    }

    fn on_toggle_theme(
        &mut self,
        _: &ToggleThemeMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next_mode = if cx.theme().mode.is_dark() {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };
        // 必须走官方主题的对应模式。单纯 `Theme::change` 会切回 gpui-kit
        // 默认主题，用户一按切换视觉就跟官方跑偏了。
        crate::theme::adopt_mode(cx, next_mode);
        let _ = window;
        cx.notify();
    }

    fn on_cycle_color_scheme(
        &mut self,
        _: &CycleColorScheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        AppPrefs::cycle_color_scheme(cx);
        window.refresh();
        cx.notify();
    }

    fn record_history(&mut self, section: NavSection) {
        self.nav_history.retain(|&item| item != section);
        self.nav_history.insert(0, section);
        self.nav_history.truncate(10);
    }

    fn set_active_nav(&mut self, section: NavSection, cx: &mut Context<Self>) {
        if self.active_nav == section {
            return;
        }
        let news = match self.active_nav {
            NavSection::Stock => Some(&self.news_panel),
            NavSection::Watchlist => Some(&self.watchlist_news_panel),
            _ => None,
        };
        if let Some(news) = news {
            news.update(cx, NewsPanel::stop_refresh);
        }
        self.active_nav = section;
    }

    fn activate_section(&mut self, section: NavSection, cx: &mut Context<Self>) {
        if self.active_nav == NavSection::Screener && section != NavSection::Screener {
            self.screener_view.update(cx, |view, cx| view.stop_preview(cx));
        }
        if self.active_nav == NavSection::Tiles || section == NavSection::Tiles {
            self.tiles_view.update(cx, |view, cx| view.set_active(section == NavSection::Tiles, cx));
        }
        self.set_active_nav(section, cx);
        self.record_history(section);
        self.load_active_section(cx);
        cx.notify();
    }

    fn load_active_section(&self, cx: &mut Context<Self>) {
        match self.active_nav {
            NavSection::Market => {
                self.store.update(cx, |store, cx| store.load_market_indexes(cx));
                // 板块数据由市场页按当前市场和子页加载。
                self.market_view.update(cx, |view, cx| view.ensure_sectors_loaded(cx));
            }
            NavSection::Assets => {
                let currency = self.assets_view.read(cx).currency();
                self.store.update(cx, |store, cx| {
                    store.load_portfolio(cx);
                    store.load_pnl_trend(currency, cx);
                });
                self.assets_view
                    .update(cx, |view, cx| view.load_trade_analysis(cx));
            }
            NavSection::Quant => self.store.update(cx, |store, cx| store.load_quant(cx)),
            NavSection::Screener => self.screener_view.update(cx, |view, cx| view.refresh_landing_strategies(cx)),
            _ => {}
        }
    }

    /// 切到指定导航区。pub 是给快照工具 / 测试用的，和侧栏点击走同一条路径。
    pub fn navigate_to(&mut self, target: NavSection, cx: &mut Context<Self>) {
        if self.active_nav == target {
            return;
        }
        self.nav_back.push(self.active_nav);
        self.nav_forward.clear();
        self.activate_section(target, cx);
    }

    fn navigate_back(&mut self, cx: &mut Context<Self>) {
        if let Some(prev) = self.nav_back.pop() {
            self.nav_forward.push(self.active_nav);
            self.activate_section(prev, cx);
        }
    }

    fn navigate_forward(&mut self, cx: &mut Context<Self>) {
        if let Some(next) = self.nav_forward.pop() {
            self.nav_back.push(self.active_nav);
            self.activate_section(next, cx);
        }
    }

    fn on_navigate_history(
        &mut self,
        action: &NavigateHistory,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate_to(action.0, cx);
    }

    fn on_toggle_sidebar(&mut self, _: &ToggleSidebar, _: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_expanded = !self.sidebar_expanded;
        cx.notify();
    }

    fn on_reset_layout(&mut self, _: &ResetLayout, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_nav {
            NavSection::Stock => Self::apply_default_layout(
                &self.dock_area,
                &self.watchlist_panel,
                &self.chart_panel,
                &self.depth_panel,
                &self.stock_account_panels,
                &self.stock_order_panels,
                &self.quote_detail_panel,
                &self.constituent_panel,
                &self.news_panel,
                &self.discussion_panel,
                window,
                cx,
            ),
            NavSection::Watchlist => Self::apply_watchlist_layout(
                &self.watchlist_dock_area,
                &self.full_watchlist_panel,
                &self.watchlist_depth_panel,
                &self.watchlist_quote_detail_panel,
                &self.watchlist_constituent_panel,
                &self.watchlist_news_panel,
                &self.watchlist_financial_panel,
                &self.watchlist_profile_panel,
                window,
                cx,
            ),
            NavSection::Screener => self.screener_view.update(cx, |view, cx| view.reset_layout(cx)),
            _ => return,
        }
        cx.notify();
    }

    fn on_open_login_dialog(
        &mut self,
        _: &OpenLoginDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_login_dialog(window, cx);
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let expanded = self.sidebar_expanded;
        let nav_item = |section: NavSection, cx: &mut Context<Self>| {
            let active = self.active_nav == section;
            let id = SharedString::from(format!("sidebar-nav-{section:?}"));
            Button::new(id.clone())
                .debug_selector(move || id.to_string())
                .w_full()
                .h_9()
                .flex_shrink_0()
                .small()
                .accessibility_label(section.label())
                .toggled(active)
                .when(active, |button| button.secondary().font_weight(FontWeight::SEMIBOLD))
                .when(!active, |button| button.ghost().text_color(cx.theme().muted_foreground))
                .when(expanded, |button| button.px_3())
                .when(!expanded, |button| {
                    button.tooltip(section.label()).tooltip_placement(Placement::Right)
                })
                .child(h_flex().w_full().gap_2p5()
                    .child(Icon::new(section.icon()).small())
                    .when(expanded, |row| row.child(div().text_sm().child(section.label())))
                    .when(!expanded, |row| row.justify_center()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if section == NavSection::Screener && this.active_nav == section {
                        this.screener_view.update(cx, |view, cx| view.show_landing(cx));
                    } else {
                        this.navigate_to(section, cx);
                    }
                }))
        };

        v_flex()
            .id("workspace-sidebar")
            .debug_selector(|| "workspace-sidebar".into())
            .when(expanded, |sidebar| sidebar.w_40())
            .when(!expanded, |sidebar| sidebar.w(rems(3.5)))
            .h_full()
            .flex_shrink_0()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().border)
            .p_2()
            .justify_between()
            .child(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(
                        // 品牌区（对照长桥截图左侧顶部）
                        h_flex()
                            .w_full()
                            .h_9()
                            .mb_1()
                            .gap_2()
                            .items_center()
                            .when(expanded, |brand| brand.px_2p5())
                            .when(!expanded, |brand| brand.justify_center())
                            .child(
                                Icon::new(IconName::ChartPie)
                                    .small()
                                    .text_color(cx.theme().primary),
                            )
                            .when(expanded, |brand| brand.child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(cx.theme().foreground)
                                    .child("LONGBRIDGE"),
                            )),
                    )
                    .child(nav_item(NavSection::Stock, cx))
                    .child(nav_item(NavSection::Watchlist, cx))
                    .child(nav_item(NavSection::Assets, cx))
                    .child(nav_item(NavSection::Market, cx))
                    .child(nav_item(NavSection::Tiles, cx))
                    .child(nav_item(NavSection::Screener, cx))
                    .child(nav_item(NavSection::Quant, cx)),
            )
            .child(
                v_flex()
                    .w_full()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(nav_item(NavSection::Settings, cx)),
            )
    }

    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let color_scheme = AppPrefs::global(cx).color_scheme();
        let is_dark = cx.theme().mode.is_dark();
        let title = if self.active_nav == NavSection::Screener {
            self.active_nav.label().to_owned()
        } else {
            let selected_label = self
                .store
                .read(cx)
                .selected_quote()
                .map(|q| format!("{} · {}", q.name, q.symbol))
                .unwrap_or_else(|| "长桥行情".to_string());
            format!("{} · {selected_label}", self.active_nav.label())
        };
        let session_label = match self.store.read(cx).session() {
            SessionState::LoggedIn { nickname } if nickname.is_empty() => "已登录".to_owned(),
            SessionState::LoggedIn { nickname } => nickname.clone(),
            SessionState::NeedsScan if self.store.read(cx).credential_error().is_some() => {
                "登录详情".to_owned()
            }
            SessionState::NeedsScan => "扫码登录".to_owned(),
            SessionState::Expired => "重新登录".to_owned(),
        };

        TitleBar::new().child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .pr_2()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("tb-toggle-sidebar")
                                .debug_selector(|| "tb-toggle-sidebar".into())
                                .xsmall()
                                .ghost()
                                .icon(IconName::PanelLeft)
                                .aria_expanded(self.sidebar_expanded)
                                .accessibility_label(if self.sidebar_expanded { "折叠侧边栏" } else { "展开侧边栏" })
                                .tooltip(if self.sidebar_expanded { "折叠侧边栏 (Cmd+B)" } else { "展开侧边栏 (Cmd+B)" })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.on_toggle_sidebar(&ToggleSidebar, window, cx);
                                })),
                        )
                        .child({
                            let history = self.nav_history.clone();
                            let active = self.active_nav;
                            Button::new("tb-nav-history")
                                .xsmall()
                                .ghost()
                                .icon(IconName::Undo)
                                .tooltip("浏览历史")
                                .dropdown_menu(move |mut menu, _, _| {
                                    for section in &history {
                                        menu = menu.menu_with_check(
                                            section.label(),
                                            *section == active,
                                            Box::new(NavigateHistory(*section)),
                                        );
                                    }
                                    menu
                                })
                                .anchor(Anchor::TopLeft)
                        })
                        .child(
                            Button::new("tb-nav-back")
                                .xsmall()
                                .ghost()
                                .disabled(self.nav_back.is_empty())
                                .icon(IconName::ChevronLeft)
                                .tooltip("返回上一页")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.navigate_back(cx);
                                })),
                        )
                        .child(
                            Button::new("tb-nav-forward")
                                .xsmall()
                                .ghost()
                                .disabled(self.nav_forward.is_empty())
                                .icon(IconName::ChevronRight)
                                .tooltip("前进到下一页")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.navigate_forward(cx);
                                })),
                        )
                        .child(
                            div()
                                .pl_1()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(cx.theme().muted_foreground)
                                .child(title),
                        ),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Button::new("tb-quick-search")
                                .xsmall()
                                .outline()
                                .icon(IconName::Search)
                                .label("按下 / 开始搜索")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.on_focus_search(&FocusSearch, window, cx);
                                })),
                        )
                        .child(
                            Button::new("tb-color-scheme")
                                .xsmall()
                                .ghost()
                                .label(color_scheme.label())
                                .tooltip("切换涨跌配色（红涨绿跌 / 绿涨红跌 / 跟随市场）")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.on_cycle_color_scheme(&CycleColorScheme, window, cx);
                                })),
                        )
                        .child(
                            Button::new("tb-theme-toggle")
                                .xsmall()
                                .ghost()
                                .icon(if is_dark {
                                    IconName::Sun
                                } else {
                                    IconName::Moon
                                })
                                .tooltip("切换明暗主题")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.on_toggle_theme(&ToggleThemeMode, window, cx);
                                })),
                        )
                        .when(matches!(self.active_nav, NavSection::Stock | NavSection::Watchlist | NavSection::Screener), |this| {
                            this.child(
                                Button::new("tb-reset-layout")
                                    .debug_selector(|| "tb-reset-layout".into())
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::LayoutDashboard)
                                    .tooltip("恢复当前页面的默认布局")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.on_reset_layout(&ResetLayout, window, cx);
                                    })),
                            )
                        })
                        .child(
                            Button::new("tb-session-login")
                                .xsmall()
                                .outline()
                                .label(session_label)
                                .disabled(self.store.read(cx).logged_in())
                                .tooltip("打开扫码登录弹窗")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_login_dialog(window, cx);
                                })),
                        ),
                ),
        )
    }

    fn render_session_diagnostics(&self, cx: &App) -> impl IntoElement {
        let store = self.store.read(cx);
        let messages = [store.credential_error(), store.renewal_error()];
        v_flex()
            .w_full()
            .gap_1()
            .px_3()
            .py_2()
            .text_sm()
            .text_color(cx.theme().danger)
            .when_some(store.credential_error(), |banner, _| {
                banner.child("本次会话可用，重启恢复所需的凭证尚未保存。")
            })
            .children(
                messages
                    .into_iter()
                    .flatten()
                    .map(|message| div().whitespace_normal().child(message.to_owned())),
            )
    }

    /// 官方客户端运行警告：长桥单会话，官方一起来就轮换 token 抢走链头。
    /// 只读 pgrep 检测，不启动官方。检测到就出横幅，提示用户退出官方。
    fn render_official_client_warning(&self, cx: &App) -> Option<impl IntoElement> {
        if !self.store.read(cx).logged_in() {
            return None;
        }
        let running = std::process::Command::new("pgrep")
            .args(["-f", "Longbridge.app/Contents/MacOS"])
            .output()
            .is_ok_and(|output| output.status.success());
        if !running {
            return None;
        }
        Some(
            h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .px_3()
                .py_1p5()
                .text_sm()
                .bg(cx.theme().warning.opacity(0.12))
                .text_color(cx.theme().warning)
                .child(Icon::new(IconName::TriangleAlert).size_4())
                .child("检测到官方长桥客户端正在运行：它会轮换登录态把当前会话顶掉（403201）。请退出官方客户端，然后点「导入官方登录态」恢复。"),
        )
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let mono = cx.theme().mono_font_family.clone();

        // 底部核心指数跑马灯（对照长桥底栏：沪深/港股/美股指数）
        use crate::prefs::MarketFilter;
        let market = self.ticker_market;
        let ticker_items: Vec<_> = store.market_indexes().value().into_iter()
            .flat_map(|group| &group.indexes)
            .filter(|index| market.matches_market(index.counter_id.split('/').nth(1).unwrap_or(&index.market)))
            .filter_map(|index| store.quote(&index.counter_id).cloned())
            .take(3).collect();
        let workspace = cx.weak_entity();
        let picker = Button::new("sb-index-market").ghost().xsmall().label(market.label())
            .dropdown_menu(move |mut menu, _, _| {
                for option in MarketFilter::SELECTABLE {
                    let workspace = workspace.clone();
                    menu = menu.item(gpui_kit::component::menu::PopupMenuItem::new(option.label())
                        .checked(market == option).on_click(move |_, _, cx| {
                            let _ = workspace.update(cx, |this, cx| {
                                this.ticker_market = option;
                                cx.notify();
                            });
                        }));
                }
                menu
            });
        let mut bar = StatusBar::new().left(picker);
        if self.active_nav == NavSection::Stock {
            let stock_store = self.store.clone();
            bar = bar
                .left(
                    Button::new("sb-toggle-left-dock")
                        .ghost()
                        .xsmall()
                        .icon(IconName::PanelLeft)
                        .tooltip("折叠/展开自选行情")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dock_area.update(cx, |area, cx| {
                                area.toggle_dock(DockPlacement::Left, window, cx);
                            });
                        })),
                )
                .left(
                    Button::new("sb-toggle-bottom-dock")
                        .ghost()
                        .xsmall()
                        .icon(IconName::PanelBottom)
                        .accessibility_label("折叠或展开交易栏")
                        .tooltip("折叠或展开交易栏")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dock_area.update(cx, |area, cx| {
                                area.toggle_dock(DockPlacement::Bottom, window, cx);
                            });
                        })),
                )
                .left(Button::new("stock-quote-tools").ghost().xsmall().label("行情工具")
                    .dropdown_menu(move |menu, _, _| {
                        let flow_store = stock_store.clone();
                        let alerts_store = stock_store.clone();
                        menu.item(PopupMenuItem::new("资金流向").on_click(move |_, window, cx| {
                            let panel = cx.new(|cx| FlowPanel::new(flow_store.clone(), window, cx));
                            window.open_dialog(cx, move |dialog, _, _| {
                                dialog.title("资金流向").width(px(620.))
                                    .child(div().h(px(380.)).child(panel.clone()))
                            });
                        }))
                        .item(PopupMenuItem::new("市场异动").on_click(move |_, window, cx| {
                            let panel = cx.new(|cx| AlertsPanel::new(alerts_store.clone(), window, cx));
                            window.open_dialog(cx, move |dialog, _, _| {
                                dialog.title("市场异动").width(px(680.))
                                    .child(div().h(px(420.)).child(panel.clone()))
                            });
                        }))
                    }));
        }
        let quote_dock = match self.active_nav {
            NavSection::Stock => Some(self.dock_area.clone()),
            NavSection::Watchlist => Some(self.watchlist_dock_area.clone()),
            _ => None,
        };
        if let Some(dock) = quote_dock {
            bar = bar.left(
                div().debug_selector(|| "sb-toggle-right-dock".into()).child(
                    Button::new("sb-toggle-right-dock")
                        .ghost()
                        .xsmall()
                        .icon(IconName::PanelRight)
                        .accessibility_label("折叠或展开报价栏")
                        .tooltip("折叠或展开报价栏")
                        .on_click(move |_, window, cx| {
                            dock.update(cx, |area, cx| {
                                area.toggle_dock(DockPlacement::Right, window, cx);
                            });
                        }),
                ),
            );
        }

        for q in ticker_items {
            let pct = parse_change_percent(&q.change_percent);
            let color = change_color(pct, &q.symbol, cx);
            let target_sym = q.symbol.clone();
            bar = bar.left(
                h_flex()
                    .id(ElementId::Name(SharedString::from(format!(
                        "sb-ticker-{}",
                        q.symbol
                    ))))
                    .px_2()
                    .gap_1p5()
                    .items_center()
                    .rounded(cx.theme().radius)
                    .hover(|s| s.bg(cx.theme().secondary.opacity(0.6)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.store.update(cx, |store, cx| {
                            store.select_symbol(target_sym.clone(), cx);
                        });
                        this.set_active_nav(NavSection::Stock, cx);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(q.name),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_family(mono.clone())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color)
                            .child(format!(
                                "{} {}",
                                q.last_done,
                                format_change_percent(&q.change_percent)
                            )),
                    ),
            );
        }

        bar
    }
}

impl Render for LbWorkspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let main_content = match self.active_nav {
            NavSection::Stock => self.dock_area.clone().into_any_element(),
            NavSection::Watchlist => self.watchlist_dock_area.clone().into_any_element(),
            NavSection::Market => self.market_view.clone().into_any_element(),
            NavSection::Assets => self.assets_view.clone().into_any_element(),
            NavSection::Screener => self.screener_view.clone().into_any_element(),
            NavSection::Tiles => self.tiles_view.clone().into_any_element(),
            NavSection::Quant => self.quant_view.clone().into_any_element(),
            NavSection::Settings => self.settings_view.clone().into_any_element(),
        };

        v_flex()
            .id("lb-workspace")
            .on_action(cx.listener(Self::on_focus_search))
            .on_action(cx.listener(Self::on_toggle_theme))
            .on_action(cx.listener(Self::on_cycle_color_scheme))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_navigate_history))
            .on_action(cx.listener(Self::on_reset_layout))
            .on_action(cx.listener(Self::on_open_login_dialog))
            .size_full()
            .bg(cx.theme().background)
            .child(self.render_title_bar(cx))
            .when_some(self.render_official_client_warning(cx), |this, warning| {
                this.child(warning)
            })
            .when(
                {
                    let store = self.store.read(cx);
                    store.logged_in()
                        && (store.credential_error().is_some() || store.renewal_error().is_some())
                },
                |this| this.child(self.render_session_diagnostics(cx)),
            )
            .child(
                h_flex()
                    .items_stretch()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.render_sidebar(cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            // 不加 h_full：flex_1 已分配高度，h_full(100%) 在 flex 父里会
                            // 解析成 auto，导致下面 flex_1 的 main_content 分不到高度
                            .child(div().flex_1().min_h_0().w_full().child(main_content))
                            .child(self.render_status_bar(cx)),
                    ),
            )
    }
}

pub(crate) fn request_login(window: &mut Window, cx: &mut App) {
    window.dispatch_action(Box::new(OpenLoginDialog), cx);
}
