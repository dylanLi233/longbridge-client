use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, Size,
    button::{Button, ButtonVariants as _},
    dock::Panel,
    h_flex,
    table::{Column, ColumnFixed, DataTable, TableDelegate, TableState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use lb_client::{
    GridOrder, GridOrderBatch, LbError, OrderBatch, OrderQuery, ReadOnlyOrder, order_symbol,
};

use crate::{
    pages::{data_empty, data_trade_account},
    store::{QuoteStoreEntity, QuoteStoreUiEvent},
};

pub(crate) const TODAY_ORDERS: &str = "stock-orders-today";
pub(crate) const HISTORY_ORDERS: &str = "stock-orders-history";
pub(crate) const GRID_ORDERS: &str = "stock-orders-grid";

#[derive(Clone, Copy)]
pub(crate) enum OrderTab {
    Today,
    History,
    Grid,
}

impl OrderTab {
    fn title(self) -> &'static str {
        match self {
            Self::Today => "当日订单",
            Self::History => "历史订单",
            Self::Grid => "网格交易",
        }
    }
}

enum OrderState {
    Idle,
    Loading,
    Ready { has_more: bool },
    Failed(LbError),
}

enum OrderRequest {
    Regular(tokio::sync::oneshot::Receiver<lb_client::Result<OrderBatch>>),
    Grid(tokio::sync::oneshot::Receiver<lb_client::Result<GridOrderBatch>>),
}

impl OrderRequest {
    async fn receive(self) -> lb_client::Result<(OrderRows, bool)> {
        match self {
            Self::Regular(response) => {
                let batch = response.await.map_err(|_| LbError::Closed)??;
                Ok((OrderRows::Regular(batch.orders), batch.has_more))
            }
            Self::Grid(response) => {
                let batch = response.await.map_err(|_| LbError::Closed)??;
                Ok((OrderRows::Grid(batch.orders), batch.has_more))
            }
        }
    }
}

pub(crate) struct StockOrdersPanel {
    store: Entity<QuoteStoreEntity>,
    table: Entity<TableState<OrderTable>>,
    tab: OrderTab,
    days: u16,
    page: u32,
    focus: FocusHandle,
    state: OrderState,
    request: Option<Task<()>>,
    _subscription: Subscription,
}

impl StockOrdersPanel {
    pub(crate) fn new(
        store: Entity<QuoteStoreEntity>,
        tab: OrderTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let table =
            cx.new(|cx| TableState::new(OrderTable::new(tab), window, cx).col_resizable(true));
        let subscription = cx.subscribe(&store, |this, _, event: &QuoteStoreUiEvent, cx| {
            if matches!(
                event,
                QuoteStoreUiEvent::SelectionChanged | QuoteStoreUiEvent::SessionChanged
            ) {
                this.page = 1;
                this.clear(cx);
            }
        });
        Self {
            store,
            table,
            tab,
            days: 90,
            page: 1,
            focus: cx.focus_handle(),
            state: OrderState::Idle,
            request: None,
            _subscription: subscription,
        }
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.request = None;
        self.state = OrderState::Idle;
        self.table.update(cx, |table, cx| {
            table.delegate_mut().clear();
            table.scroll_to_row(0, cx);
            cx.notify();
        });
        cx.notify();
    }

    fn load(&mut self, symbol: String, cx: &mut Context<Self>) {
        if !matches!(self.state, OrderState::Idle)
            || self.store.read(cx).selected_symbol() != symbol
        {
            return;
        }
        let store = self.store.read(cx);
        let request = match self.tab {
            OrderTab::Today => store
                .request_stock_orders(symbol, OrderQuery::Today)
                .map(OrderRequest::Regular),
            OrderTab::History => store
                .request_stock_orders(symbol, OrderQuery::History { days: self.days })
                .map(OrderRequest::Regular),
            OrderTab::Grid => store
                .request_stock_grid_orders(symbol, self.page)
                .map(OrderRequest::Grid),
        };
        let response = match request {
            Ok(response) => response,
            Err(error) => {
                self.state = OrderState::Failed(error);
                cx.notify();
                return;
            }
        };
        self.state = OrderState::Loading;
        self.request = Some(cx.spawn(async move |panel, cx| {
            let result = response.receive().await;
            _ = panel.update(cx, |panel, cx| {
                panel.state = match result {
                    Ok((rows, has_more)) => {
                        panel.table.update(cx, |table, cx| {
                            table.delegate_mut().rows = rows;
                            table.scroll_to_row(0, cx);
                            cx.notify();
                        });
                        OrderState::Ready { has_more }
                    }
                    Err(error) => OrderState::Failed(error),
                };
                cx.notify();
            });
        }));
    }
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for StockOrdersPanel {}

impl Focusable for StockOrdersPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl gpui_kit::base::dock::Panel for StockOrdersPanel {
    fn panel_name(&self) -> &'static str {
        match self.tab {
            OrderTab::Today => TODAY_ORDERS,
            OrderTab::History => HISTORY_ORDERS,
            OrderTab::Grid => GRID_ORDERS,
        }
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        if !active {
            self.clear(cx);
        }
    }

    fn on_removed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.clear(cx);
    }
}

impl Panel for StockOrdersPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.tab.title().into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.tab.title()
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Render for StockOrdersPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let symbol = self.store.read(cx).selected_symbol().to_owned();
        let Some(label) = order_symbol(&symbol) else {
            return data_empty("当前标的不支持订单查询", cx).into_any_element();
        };
        if matches!(self.state, OrderState::Idle) {
            let panel = cx.entity();
            cx.defer(move |cx| panel.update(cx, |panel, cx| panel.load(symbol, cx)));
        }
        let toolbar = h_flex()
            .w_full()
            .px_2()
            .py_1()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().text_xs().font_weight(FontWeight::MEDIUM).child(label))
            .when(matches!(self.tab, OrderTab::History), |bar| {
                bar.children([(7, "近 7 天"), (30, "近 30 天"), (90, "近 90 天")].map(
                    |(days, label)| {
                        Button::new(("stock-orders-days", days as usize))
                            .xsmall()
                            .ghost()
                            .toggled(self.days == days)
                            .label(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.days != days {
                                    this.days = days;
                                    this.clear(cx);
                                }
                            }))
                    },
                ))
            })
            .child(div().flex_1())
            .when(matches!(self.tab, OrderTab::Grid), |bar| {
                let next = matches!(self.state, OrderState::Ready { has_more: true });
                let loading = matches!(self.state, OrderState::Idle | OrderState::Loading);
                bar.child(
                    Button::new("grid-prev")
                        .xsmall()
                        .ghost()
                        .label("上一页")
                        .disabled(loading || self.page <= 1)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.page = this.page.saturating_sub(1).max(1);
                            this.clear(cx);
                        })),
                )
                .child(div().text_xs().child(format!("第 {} 页", self.page)))
                .child(
                    Button::new("grid-next")
                        .xsmall()
                        .ghost()
                        .label("下一页")
                        .disabled(!next)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.page = this.page.saturating_add(1);
                            this.clear(cx);
                        })),
                )
            })
            .child(
                Button::new("stock-orders-refresh")
                    .xsmall()
                    .ghost()
                    .label("刷新")
                    .disabled(matches!(self.state, OrderState::Idle | OrderState::Loading))
                    .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
            );
        let content = match &self.state {
            OrderState::Idle | OrderState::Loading => {
                data_empty("正在查询订单…", cx).into_any_element()
            }
            OrderState::Ready { has_more } => v_flex()
                .size_full()
                .min_h_0()
                .when(*has_more && matches!(self.tab, OrderTab::History), |view| {
                    view.child(
                        div()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("查询结果已达上限。可缩短查询范围。"),
                    )
                })
                .child(
                    div().min_h_0().flex_1().w_full().child(
                        DataTable::new(&self.table)
                            .accessibility_label(self.tab.title())
                            .with_size(Size::Small)
                            .stripe(true)
                            .bordered(false),
                    ),
                )
                .into_any_element(),
            OrderState::Failed(
                LbError::AccountPaymentRequired
                | LbError::Rest {
                    code: Some(402_001),
                    ..
                },
            ) => data_trade_account(cx).into_any_element(),
            OrderState::Failed(LbError::AccountAuthorizationRequired) => {
                data_empty("尚未配置订单只读授权", cx)
                    .debug_selector(|| "stock-orders-auth-required".into())
                    .into_any_element()
            }
            OrderState::Failed(LbError::Rest { status, code, .. })
                if status.as_u16() == 401
                    || status.as_u16() == 403
                    || matches!(code, Some(401_000..=401_999 | 403_308)) =>
            {
                data_empty("订单授权已失效或未包含 trade.read 权限", cx).into_any_element()
            }
            OrderState::Failed(LbError::Io(_)) => {
                data_empty("无法读取订单授权文件", cx).into_any_element()
            }
            OrderState::Failed(_) => data_empty("订单查询失败，请刷新重试", cx).into_any_element(),
        };
        v_flex()
            .size_full()
            .min_h_0()
            .debug_selector(|| "stock-orders-panel".into())
            .child(toolbar)
            .child(div().flex_1().min_h_0().w_full().child(content))
            .into_any_element()
    }
}

struct OrderTable {
    rows: OrderRows,
    columns: Vec<Column>,
}

enum OrderRows {
    Regular(Vec<ReadOnlyOrder>),
    Grid(Vec<GridOrder>),
}

impl OrderTable {
    fn new(tab: OrderTab) -> Self {
        if matches!(tab, OrderTab::Grid) {
            return Self {
                rows: OrderRows::Grid(Vec::new()),
                columns: vec![
                    Column::new("symbol", "代码")
                        .width(95.)
                        .fixed(ColumnFixed::Left),
                    Column::new("name", "名称").width(105.),
                    Column::new("status", "状态").width(94.),
                    Column::new("price", "当前基准价").width(104.).text_right(),
                    Column::new("range", "价格区间").width(168.).text_right(),
                    Column::new("triggers", "触发次数").width(86.).text_right(),
                    Column::new("profit", "已实现收益").width(112.).text_right(),
                    Column::new("currency", "币种").width(60.),
                    Column::new("id", "订单号").width(158.),
                ],
            };
        }
        Self {
            rows: OrderRows::Regular(Vec::new()),
            columns: vec![
                Column::new("symbol", "代码")
                    .width(95.)
                    .fixed(ColumnFixed::Left),
                Column::new("name", "名称").width(110.),
                Column::new("status", "状态").width(84.),
                Column::new("side", "方向").width(56.),
                Column::new("type", "订单类型").width(90.),
                Column::new("quantity", "数量").width(82.).text_right(),
                Column::new("price", "委托价").width(88.).text_right(),
                Column::new("currency", "币种").width(60.),
                Column::new("time", "委托时间（本地）").width(160.),
                Column::new("executed_price", "成交均价")
                    .width(88.)
                    .text_right(),
                Column::new("executed_quantity", "已成交")
                    .width(82.)
                    .text_right(),
                Column::new("validity", "有效期").width(88.),
                Column::new("id", "订单号").width(158.),
                Column::new("message", "消息").width(240.),
            ],
        }
    }

    fn clear(&mut self) {
        match &mut self.rows {
            OrderRows::Regular(rows) => rows.clear(),
            OrderRows::Grid(rows) => rows.clear(),
        }
    }
}

impl TableDelegate for OrderTable {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        match &self.rows {
            OrderRows::Regular(rows) => rows.len(),
            OrderRows::Grid(rows) => rows.len(),
        }
    }

    fn column(&self, col: usize, _: &App) -> Column {
        self.columns[col].clone().resizable(true)
    }

    fn render_tr(
        &mut self,
        row: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        div().id(("stock-order-row", row)).debug_selector({
            let grid = matches!(self.rows, OrderRows::Grid(_));
            move || {
                if grid {
                    "stock-grid-order-row".into()
                } else {
                    "stock-order-row".into()
                }
            }
        })
    }

    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let column = self.columns[col].key.as_ref();
        let order = match &self.rows {
            OrderRows::Regular(rows) => &rows[row],
            OrderRows::Grid(rows) => return order_cell(grid_value(&rows[row], column)),
        };
        let display_time;
        let text = match column {
            "symbol" => &order.symbol,
            "name" => &order.stock_name,
            "status" => match order.status.as_str() {
                "NotReported" | "WaitToNew" => "待提交",
                "NewStatus" => "已提交",
                "FilledStatus" => "已成交",
                "PartialFilledStatus" => "部分成交",
                "WaitToCancel" | "PendingCancelStatus" => "撤单中",
                "CanceledStatus" => "已撤单",
                "PartialWithdrawal" => "部分撤单",
                "RejectedStatus" => "已拒绝",
                "ExpiredStatus" => "已过期",
                "WaitToReplace" | "PendingReplaceStatus" => "改单中",
                "ReplacedStatus" => "已改单",
                other => other,
            },
            "side" => match order.side.as_str() {
                "Buy" => "买入",
                "Sell" => "卖出",
                other => other,
            },
            "type" => match order.order_type.as_str() {
                "LO" => "限价单",
                "MO" => "市价单",
                "ELO" => "增强限价单",
                "AO" => "竞价单",
                "ALO" => "竞价限价单",
                other => other,
            },
            "quantity" => &order.quantity,
            "price" => &order.price,
            "currency" => &order.currency,
            "time" => {
                display_time =
                    chrono::DateTime::from_timestamp(order.submitted_at, 0).map(|time| {
                        time.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M:%S")
                            .to_string()
                    });
                display_time.as_deref().unwrap_or("—")
            }
            "executed_price" if order.executed_quantity.parse::<f64>() == Ok(0.0) => "—",
            "executed_price" => &order.executed_price,
            "executed_quantity" => &order.executed_quantity,
            "validity" => match order.time_in_force.as_str() {
                "Day" => "当日有效",
                "GTC" => "撤单前有效",
                "GTD" => "到期前有效",
                other => other,
            },
            "id" => &order.order_id,
            "message" => &order.msg,
            _ => "",
        };
        order_cell(text.to_owned())
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        data_empty(
            if matches!(self.rows, OrderRows::Grid(_)) {
                "当前标的暂无网格订单"
            } else {
                "当前标的暂无订单"
            },
            cx,
        )
        .debug_selector(|| "stock-orders-empty".into())
    }
}

fn order_cell(text: String) -> Div {
    div()
        .w_full()
        .text_xs()
        .truncate()
        .child(if text.is_empty() { "—".into() } else { text })
}

fn grid_value(order: &GridOrder, column: &str) -> String {
    match column {
        "symbol" => order.symbol.clone(),
        "name" => order.stock_name.clone(),
        "status" => match if order.grid_status.is_empty() {
            &order.status
        } else {
            &order.grid_status
        }
        .as_str()
        {
            "Performing" => "运行中".into(),
            "Suspended" => "已暂停".into(),
            "Terminated" => "已终止".into(),
            status => status.to_owned(),
        },
        "price" => order.current_base_price.clone(),
        "range" => format!(
            "{} – {}",
            if order.lower_limit_price.is_empty() {
                "—"
            } else {
                &order.lower_limit_price
            },
            if order.upper_limit_price.is_empty() {
                "—"
            } else {
                &order.upper_limit_price
            }
        ),
        "triggers" => order.trigger_times.to_string(),
        "profit" => order.total_profit_balance.clone(),
        "currency" => order.settlement_currency.clone(),
        "id" => order.order_id.clone(),
        _ => String::new(),
    }
}
