use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    dock::Panel,
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{
    pages::{data_empty, data_login, data_trade_account},
    prefs::format_compact_cn,
    store::{QuoteStoreEntity, QuoteStoreUiEvent, RemoteData},
};

pub(crate) const STOCK_TRADE: &str = "stock-trade";
pub(crate) const STOCK_POSITIONS: &str = "stock-positions";

#[derive(Clone, Copy)]
pub(crate) enum StockAccountTab {
    Trade,
    Positions,
}

impl StockAccountTab {
    fn label(self) -> &'static str {
        match self {
            Self::Trade => "交易",
            Self::Positions => "持仓",
        }
    }
}

pub(crate) struct StockAccountPanel {
    store: Entity<QuoteStoreEntity>,
    tab: StockAccountTab,
    focus: FocusHandle,
    open_failed: bool,
    _subscription: Subscription,
}

impl StockAccountPanel {
    pub(crate) fn new(
        store: Entity<QuoteStoreEntity>,
        tab: StockAccountTab,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscription = cx.subscribe(&store, |_, _, event: &QuoteStoreUiEvent, cx| {
            if matches!(
                event,
                QuoteStoreUiEvent::PortfolioChanged
                    | QuoteStoreUiEvent::SelectionChanged
                    | QuoteStoreUiEvent::SessionChanged
            ) {
                cx.notify();
            }
        });
        Self {
            store,
            tab,
            focus: cx.focus_handle(),
            open_failed: false,
            _subscription: subscription,
        }
    }

    fn trade(&self, cx: &Context<Self>) -> AnyElement {
        data_empty("在长桥客户端交易", cx)
            .child(
                Button::new("stock-open-official-trade")
                    .debug_selector(|| "stock-open-official-trade".into())
                    .outline()
                    .label(if cfg!(target_os = "macos") {
                        "打开官方客户端"
                    } else {
                        "获取官方客户端"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        #[cfg(target_os = "macos")]
                        {
                            this.open_failed = false;
                            let launch = cx.background_executor().spawn(async {
                                std::process::Command::new("/usr/bin/open")
                                    .args(["-b", "com.longbridge.app.desktop"])
                                    .output()
                                    .is_ok_and(|output| output.status.success())
                            });
                            cx.spawn(async move |panel, cx| {
                                let opened = launch.await;
                                _ = panel.update(cx, |panel, cx| {
                                    panel.open_failed = !opened;
                                    cx.notify();
                                });
                            }).detach();
                        }
                        #[cfg(not(target_os = "macos"))]
                        {
                            this.open_failed = false;
                            cx.open_url("https://longbridge.com/desktop/zh-CN/");
                        }
                    })),
            )
            .when(self.open_failed, |view| {
                view.child(
                    Button::new("stock-official-download")
                        .ghost()
                        .label("获取官方客户端")
                        .on_click(|_, _, cx| cx.open_url("https://longbridge.com/desktop/zh-CN/")),
                )
            })
            .into_any_element()
    }

    fn positions(&self, cx: &mut Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        if !store.logged_in() {
            return data_login(cx).into_any_element();
        }
        let selected = lb_client::desktop_counter_id(store.selected_symbol());
        if matches!(
            store.portfolio(),
            RemoteData::Idle | RemoteData::LoginRequired
        ) {
            let store = self.store.clone();
            cx.defer(move |cx| store.update(cx, QuoteStoreEntity::load_portfolio));
        }
        let store = self.store.read(cx);
        let content = match store.portfolio() {
            RemoteData::Ready(portfolio) => {
                let mut positions = portfolio
                    .positions
                    .iter()
                    .filter(|row| lb_client::desktop_counter_id(&row.symbol) == selected)
                    .peekable();
                if positions.peek().is_none() {
                    data_empty("当前标的暂无持仓", cx).into_any_element()
                } else {
                    v_flex()
                        .id("stock-position-table")
                        .size_full()
                        .overflow_scrollbar()
                        .child(
                            v_flex()
                                .min_w(px(750.))
                                .w_full()
                                .child(position_row(
                                    [
                                        "代码",
                                        "名称",
                                        "持仓数量",
                                        "可用数量",
                                        "成本价",
                                        "市值",
                                        "当日盈亏",
                                        "未实现盈亏",
                                        "币种",
                                    ]
                                    .map(SharedString::from),
                                    true,
                                    cx,
                                ))
                                .children(positions.map(|position| {
                                    let amount = |value: Option<f64>| {
                                        value.map_or_else(
                                            || SharedString::from("—"),
                                            |value| SharedString::from(format_compact_cn(value)),
                                        )
                                    };
                                    position_row(
                                        [
                                            position.symbol.clone().into(),
                                            position.name.clone().into(),
                                            position.quantity.to_string().into(),
                                            position.available.to_string().into(),
                                            format!("{:.4}", position.cost).into(),
                                            amount(position.value),
                                            amount(position.today_pnl),
                                            amount(position.unrealized_pnl),
                                            position.currency.clone().into(),
                                        ],
                                        false,
                                        cx,
                                    )
                                    .debug_selector(|| "stock-position-row".into())
                                })),
                        )
                        .into_any_element()
                }
            }
            RemoteData::Failed
                if matches!(
                    store.portfolio_error(),
                    Some(
                        lb_client::LbError::AccountAuthorizationRequired
                            | lb_client::LbError::AccountPaymentRequired
                    )
                ) =>
            {
                data_trade_account(cx).into_any_element()
            }
            RemoteData::Failed => data_empty("持仓查询失败，请刷新重试", cx).into_any_element(),
            _ => data_empty("正在查询持仓…", cx).into_any_element(),
        };
        v_flex()
            .size_full()
            .min_h_0()
            .child(
                h_flex()
                    .w_full()
                    .px_2()
                    .py_1()
                    .justify_between()
                    .child(div().text_xs().child(store.selected_symbol().to_owned()))
                    .child(
                        Button::new("stock-positions-refresh")
                            .xsmall()
                            .ghost()
                            .label("刷新")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store.update(cx, QuoteStoreEntity::load_portfolio)
                            })),
                    ),
            )
            .child(div().min_h_0().flex_1().w_full().child(content))
            .into_any_element()
    }
}

fn position_row(values: [SharedString; 9], header: bool, cx: &App) -> Div {
    h_flex()
        .w_full()
        .gap_2()
        .px_2()
        .py_1p5()
        .text_xs()
        .border_b_1()
        .border_color(cx.theme().border)
        .when(header, |row| row.text_color(cx.theme().muted_foreground))
        .children(values.into_iter().enumerate().map(|(column, text)| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(column >= 2, |cell| cell.text_right())
                .child(text)
        }))
}

impl Focusable for StockAccountPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for StockAccountPanel {}

impl gpui_kit::base::dock::Panel for StockAccountPanel {
    fn panel_name(&self) -> &'static str {
        match self.tab {
            StockAccountTab::Trade => STOCK_TRADE,
            StockAccountTab::Positions => STOCK_POSITIONS,
        }
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for StockAccountPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.tab.label().into())
    }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.tab.label()
    }
    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Render for StockAccountPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.tab {
            StockAccountTab::Trade => self.trade(cx),
            StockAccountTab::Positions => self.positions(cx),
        }
    }
}
