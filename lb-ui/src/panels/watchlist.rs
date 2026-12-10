use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, Size,
    button::Button,
    dock::{Panel, PanelControl},
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    table::{Column, ColumnFixed, ColumnSort, DataTable, TableDelegate, TableEvent, TableState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use lb_contract::Quote;

use crate::{
    prefs::{
        MarketFilter, change_color, format_change_percent, format_compact_cn, format_signed_change,
        market_badge, parse_change_percent, trade_status_label,
    },
    store::{QuoteStoreEntity, QuoteStoreUiEvent},
};

struct WatchlistTableDelegate {
    rows: Vec<Quote>,
    columns: Vec<Column>,
    sort_col: Option<usize>,
    sort_dir: ColumnSort,
    selected_symbol: String,
}

impl WatchlistTableDelegate {
    fn new(full_width: bool) -> Self {
        let mut columns = vec![
                Column::new("symbol", "名称 / 代码")
                    .width(136.)
                    .fixed(ColumnFixed::Left)
                    .resizable(true)
                    .min_width(110.),
                Column::new("last_done", "最新价")
                    .width(84.)
                    .sortable()
                    .text_right()
                    .resizable(true),
                Column::new("change_percent", "涨跌幅")
                    .width(84.)
                    .sortable()
                    .text_right()
                    .resizable(true),
                Column::new("change", "涨跌额")
                    .width(76.)
                    .sortable()
                    .text_right()
                    .resizable(true),
                Column::new("volume", "成交量")
                    .width(86.)
                    .sortable()
                    .text_right()
                    .resizable(true),
                Column::new("turnover", "成交额")
                    .width(88.)
                    .sortable()
                    .text_right()
                    .resizable(true),
                Column::new("status", "状态")
                    .width(68.)
                    .text_right(),
        ];
        if full_width {
            columns[0] = Column::new("ticker", "股票代码").width(104.).fixed(ColumnFixed::Left).resizable(true);
            columns.insert(1, Column::new("name", "股票名称").width(188.).fixed(ColumnFixed::Left).resizable(true));
            columns.insert(columns.len() - 1, Column::new("high", "最高价").width(86.).sortable().text_right().resizable(true));
            columns.insert(columns.len() - 1, Column::new("low", "最低价").width(86.).sortable().text_right().resizable(true));
        }
        Self {
            rows: Vec::new(),
            columns,
            sort_col: None,
            sort_dir: ColumnSort::Default,
            selected_symbol: String::new(),
        }
    }

    fn set_rows(&mut self, rows: Vec<Quote>, selected_symbol: &str) {
        self.rows = rows;
        self.selected_symbol = selected_symbol.to_string();
        self.apply_sort();
    }

    fn apply_sort(&mut self) {
        let Some(col_ix) = self.sort_col else {
            return;
        };
        if matches!(self.sort_dir, ColumnSort::Default) {
            return;
        }
        let ascending = matches!(self.sort_dir, ColumnSort::Ascending);
        let key = self.columns[col_ix].key.as_ref();
        self.rows.sort_by(|a, b| {
            let value = |quote: &Quote| -> Option<f64> {
                match key {
                    "last_done" => quote.last_done.parse().ok(),
                    "change_percent" => quote.change_percent.parse().ok(),
                    "change" => quote.change.parse().ok(),
                    "volume" => Some(quote.volume as f64),
                    "turnover" => Some(quote.turnover),
                    "high" => quote.high.parse().ok(),
                    "low" => quote.low.parse().ok(),
                    _ => None,
                }.filter(|value: &f64| value.is_finite())
            };
            match (value(a), value(b)) {
                (Some(a), Some(b)) if ascending => a.total_cmp(&b),
                (Some(a), Some(b)) => b.total_cmp(&a),
                (a, b) => b.is_some().cmp(&a.is_some()),
            }
        });
    }

    fn symbol_at(&self, row_ix: usize) -> Option<String> {
        self.rows.get(row_ix).map(|q| q.symbol.clone())
    }
}

impl TableDelegate for WatchlistTableDelegate {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        self.columns[col_ix].clone()
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        self.sort_col = Some(col_ix);
        self.sort_dir = sort;
        self.apply_sort();
        cx.notify();
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let col = &self.columns[col_ix];
        div()
            .w_full()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(col.name.clone())
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let row_id: ElementId = self
            .rows
            .get(row_ix)
            .map(|q| ElementId::Name(SharedString::from(format!("wl-row-{}", q.symbol))))
            .unwrap_or_else(|| ElementId::from(("wl-row", row_ix)));
        let is_selected = self
            .rows
            .get(row_ix)
            .is_some_and(|q| q.symbol == self.selected_symbol);

        div()
            .id(row_id)
            .when(is_selected, |this| this.bg(cx.theme().secondary))
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(quote) = self.rows.get(row_ix) else {
            return div().into_any_element();
        };

        let chg_pct = parse_change_percent(&quote.change_percent);
        let color = change_color(chg_pct, &quote.symbol, cx);
        let mono = cx.theme().mono_font_family.clone();

        match self.columns[col_ix].key.as_ref() {
            "symbol" => {
                let badge = market_badge(&quote.symbol);
                v_flex()
                    .w_full()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(cx.theme().foreground)
                            .truncate()
                            .child(quote.name.clone()),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .px_1()
                                    .rounded(cx.theme().radius)
                                    .bg(cx.theme().muted)
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(badge),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_family(mono)
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(quote.symbol.clone()),
                            ),
                    )
                    .into_any_element()
            }
            "ticker" => {
                let counter = lb_client::desktop_counter_id(&quote.symbol);
                let ticker = counter.rsplit('/').next().unwrap_or(&counter);
                div().text_sm().font_family(mono).truncate().child(ticker.to_owned()).into_any_element()
            }
            "name" => div().text_sm().truncate().child(quote.name.clone()).into_any_element(),
            "last_done" => div()
                .w_full()
                .text_right()
                .text_sm()
                .font_family(mono)
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .child(quote.last_done.clone())
                .into_any_element(),
            "change_percent" => div()
                .w_full()
                .text_right()
                .text_sm()
                .font_family(mono)
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .child(format_change_percent(&quote.change_percent))
                .into_any_element(),
            "change" => div()
                .w_full()
                .text_right()
                .text_xs()
                .font_family(mono)
                .text_color(color)
                .child(format_signed_change(&quote.change))
                .into_any_element(),
            "volume" => div()
                .w_full()
                .text_right()
                .text_xs()
                .font_family(mono)
                .text_color(cx.theme().foreground)
                .child(format_compact_cn(quote.volume as f64))
                .into_any_element(),
            "turnover" => div()
                .w_full()
                .text_right()
                .text_xs()
                .font_family(mono)
                .text_color(cx.theme().foreground)
                .child(format_compact_cn(quote.turnover))
                .into_any_element(),
            key @ ("high" | "low") => {
                let price = if key == "high" { &quote.high } else { &quote.low };
                div().w_full().text_right().text_xs().font_family(mono)
                    .child(if price.is_empty() { "—".to_owned() } else { price.clone() })
                    .into_any_element()
            }
            "status" => div()
                .w_full()
                .text_right()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(trade_status_label(quote.trade_status))
                .into_any_element(),
            _ => div().into_any_element(),
        }
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        crate::pages::data_empty("暂无数据", cx)
    }
}

pub struct WatchlistPanel {
    store: Entity<QuoteStoreEntity>,
    table: Entity<TableState<WatchlistTableDelegate>>,
    search_input: Entity<InputState>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for WatchlistPanel {}

impl Focusable for WatchlistPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl gpui_kit::base::dock::Panel for WatchlistPanel {
    fn panel_name(&self) -> &'static str {
        "watchlist"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for WatchlistPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("自选列表".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "自选列表"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Menu)
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl WatchlistPanel {
    pub fn new(
        store: Entity<QuoteStoreEntity>,
        full_width: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索代码 / 名称…"));

        let mut delegate = WatchlistTableDelegate::new(full_width);
        {
            let s = store.read(cx);
            delegate.set_rows(s.watchlist_quotes(), s.selected_symbol());
        }

        let table = cx.new(|cx| {
            TableState::new(delegate, window, cx)
                .sortable(true)
                .col_resizable(true)
                .col_movable(false)
                .row_selectable(true)
        });

        let mut subscriptions = Vec::new();

        // 订阅 Store 报价/筛选/选中变化，更新表格数据
        let sub_store = cx.subscribe_in(
            &store,
            window,
            |this, store, ev: &QuoteStoreUiEvent, _, cx| match ev {
                QuoteStoreUiEvent::QuotesUpdated
                | QuoteStoreUiEvent::WatchlistChanged
                | QuoteStoreUiEvent::FilterChanged
                | QuoteStoreUiEvent::SelectionChanged => {
                    let rows = store.read(cx).watchlist_quotes();
                    let selected = store.read(cx).selected_symbol().to_string();
                    this.table.update(cx, |table, cx| {
                        table.delegate_mut().set_rows(rows, &selected);
                        cx.notify();
                    });
                    cx.notify();
                }
                QuoteStoreUiEvent::SessionChanged => cx.notify(),
                _ => {}
            },
        );
        subscriptions.push(sub_store);

        // 订阅表格行选中事件，切换主图标的
        let sub_table = cx.subscribe_in(
            &table,
            window,
            |this, table, ev: &TableEvent, _, cx| match ev {
                TableEvent::SelectRow(row_ix) | TableEvent::DoubleClickedRow(row_ix) => {
                    if let Some(symbol) = table.read(cx).delegate().symbol_at(*row_ix) {
                        this.store.update(cx, |store, cx| {
                            store.select_symbol(symbol, cx);
                        });
                    }
                }
                _ => {}
            },
        );
        subscriptions.push(sub_table);

        // 订阅搜索框变化
        let sub_input = cx.subscribe_in(
            &search_input,
            window,
            |this, input, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    let query = input.read(cx).value().to_string();
                    this.store.update(cx, |store, cx| {
                        store.set_search_query(query, cx);
                    });
                }
            },
        );
        subscriptions.push(sub_input);

        Self {
            store,
            table,
            search_input,
            focus_handle,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_input.update(cx, |input, cx| {
            input.focus(window, cx);
        });
    }
}

impl Render for WatchlistPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let active_filter = store.market_filter();
        let logged_in = store.logged_in();
        let count = self.table.read(cx).delegate().rows.len();
        let store = self.store.clone();
        let filter_menu = Button::new("wl-market-filter")
            .xsmall()
            .outline()
            .label(if active_filter == MarketFilter::All { "全部标的" } else { active_filter.label() })
            .dropdown_menu(move |menu, _, _| {
                [MarketFilter::All].into_iter().chain(MarketFilter::SELECTABLE).fold(menu, |menu, filter| {
                    let store = store.clone();
                    let label = if filter == MarketFilter::All { "全部标的" } else { filter.label() };
                    menu.item(PopupMenuItem::new(label).checked(filter == active_filter).on_click(move |_, _, cx| {
                        store.update(cx, |store, cx| store.set_market_filter(filter, cx));
                    }))
                })
            });

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(
                // 市场筛选 + 搜索栏
                v_flex()
                    .w_full()
                    .px_2()
                    .py_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_1()
                            .child(filter_menu)
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("{count} 支")),
                            ),
                    )
                    .child(Input::new(&self.search_input).small()),
            )
            .child(
                // 虚拟化行情表格
                if count == 0 && !logged_in {
                    crate::pages::data_empty("登录后查看自选行情", cx).into_any_element()
                } else {
                    div().flex_1().min_h_0().w_full().child(
                        DataTable::new(&self.table).with_size(Size::Small).stripe(true).bordered(false),
                    ).into_any_element()
                },
            )
    }
}
