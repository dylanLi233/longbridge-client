use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    chart::LineChart,
    h_flex,
    scroll::ScrollableElement as _,
    skeleton::Skeleton,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{
    prefs::{MarketFilter, avatar_color, brand_accent, change_color, market_badge},
    store::{Position, QuoteStoreEntity, QuoteStoreUiEvent, RemoteData},
};

use super::{data_empty, data_empty_text, data_login, data_trade_account};

#[derive(Debug, Clone)]
pub enum AssetsViewEvent {
    OpenStock(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum AllocMode {
    #[default]
    ByType,
    ByCurrency,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum OrderTab {
    #[default]
    Today,
    History,
}

/// 左下角 tabs：官方 `profitloss_trend` / `profitloss_ranking`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PnlTab {
    #[default]
    Trend,
    Ranking,
}

const TRADE_MARKETS: [(&str, MarketFilter); 2] =
    [("HK", MarketFilter::Hk), ("US", MarketFilter::Us)];

pub struct AssetsView {
    store: Entity<QuoteStoreEntity>,
    hide_amounts: bool,
    currency: &'static str,
    alloc_mode: AllocMode,
    pos_filter: MarketFilter,
    order_tab: OrderTab,
    pnl_tab: PnlTab,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<AssetsViewEvent> for AssetsView {}

impl AssetsView {
    pub fn new(
        store: Entity<QuoteStoreEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.subscribe_in(
            &store,
            window,
            |_, _, ev: &QuoteStoreUiEvent, _, cx| {
                if matches!(
                    ev,
                    QuoteStoreUiEvent::QuotesUpdated
                        | QuoteStoreUiEvent::PortfolioChanged
                        | QuoteStoreUiEvent::TradeAnalysisChanged
                        | QuoteStoreUiEvent::PnlTrendChanged
                ) {
                    cx.notify();
                }
            },
        );

        Self {
            store,
            hide_amounts: false,
            currency: "CNH",
            alloc_mode: AllocMode::ByType,
            pos_filter: MarketFilter::All,
            order_tab: OrderTab::Today,
            pnl_tab: PnlTab::Trend,
            _subscriptions: vec![sub],
        }
    }

    pub fn currency(&self) -> &'static str {
        self.currency
    }

    pub fn load_trade_analysis(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            for (market, _) in TRADE_MARKETS {
                if self.pos_filter.matches_market(market) {
                    store.load_trade_analysis(market, cx);
                }
            }
        });
    }

    fn render_trade_analysis(&self, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let markets = TRADE_MARKETS
            .into_iter()
            .filter(|(market, _)| self.pos_filter.matches_market(market));
        let muted = cx.theme().muted_foreground;
        let note = |text: &'static str| div().text_xs().text_color(muted).child(text);
        let card = v_flex()
            .flex_shrink_0()
            .px_4()
            .py_2()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("当日成交统计"),
            );

        if self.pos_filter == MarketFilter::Cn {
            return card.child(note("暂无沪深成交统计"));
        }
        if !store.logged_in() {
            return card.child(data_login(cx));
        }

        card.child(
            h_flex()
                .gap_3()
                .flex_wrap()
                .children(markets.map(|(market, filter)| {
                    let state = store.trade_analysis(market);
                    let title = state.value().map_or_else(
                        || filter.label().to_owned(),
                        |data| {
                            format!(
                                "{} · {} · {}",
                                filter.label(),
                                data.currency,
                                data.natural_date
                            )
                        },
                    );
                    let section = v_flex()
                        .flex_grow(1.)
                        .flex_basis(px(280.))
                        .min_w_0()
                        .gap_1()
                        .child(div().text_xs().font_weight(FontWeight::MEDIUM).child(title));
                    let retry = |message| {
                        h_flex().gap_2().child(note(message)).child(
                            Button::new(market)
                                .xsmall()
                                .outline()
                                .label("重试")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.update(cx, |store, cx| {
                                        store.load_trade_analysis(market, cx)
                                    });
                                })),
                        )
                    };
                    match state {
                        RemoteData::Idle | RemoteData::Loading => section.child(note("正在加载…")),
                        RemoteData::LoginRequired => section.child(note("需要开通交易账户")),
                        RemoteData::Failed => section.child(retry("加载失败")),
                        RemoteData::Ready(data) if data.is_empty() => {
                            section.child(note("暂无成交"))
                        }
                        RemoteData::Ready(data) => section.child(
                            h_flex().gap_3().flex_wrap().children(
                                [
                                    ("买入", data.buy_amount, data.buy_trades, data.buy_orders),
                                    ("卖出", data.sell_amount, data.sell_trades, data.sell_orders),
                                    (
                                        "合计",
                                        data.total_trade_amount,
                                        data.total_trades,
                                        data.total_orders,
                                    ),
                                ]
                                .map(
                                    |(label, amount, trades, orders)| {
                                        v_flex()
                                            .gap_0p5()
                                            .child(stat_cell(
                                                label,
                                                self.fmt_money(amount),
                                                cx.theme().foreground,
                                                cx.theme().mono_font_family.clone(),
                                                cx,
                                            ))
                                            .child(div().text_xs().text_color(muted).child(
                                                format!("成交 {trades} 笔 · 委托 {orders} 笔"),
                                            ))
                                    },
                                ),
                            ),
                        ),
                    }
                })),
        )
    }

    fn fmt_money(&self, val: f64) -> String {
        if self.hide_amounts {
            return "****".to_string();
        }
        format_thousands(val)
    }

    fn fmt_amount(&self, value: Option<f64>) -> String {
        value.map_or_else(|| "—".to_owned(), |value| self.fmt_money(value))
    }

    fn fmt_pnl(&self, value: Option<f64>) -> String {
        match value {
            Some(_) if self.hide_amounts => "****".to_owned(),
            Some(value) => format_signed_money(value),
            None => "—".to_owned(),
        }
    }

    fn render_pnl_trend(&self, cx: &Context<Self>) -> Div {
        let state = self.store.read(cx).pnl_trend(self.currency);
        match state {
            RemoteData::Idle | RemoteData::Loading => {
                div().w_full().child(Skeleton::new().w_full().h_32())
            }
            RemoteData::LoginRequired if self.store.read(cx).logged_in() => data_trade_account(cx),
            RemoteData::LoginRequired => data_login(cx),
            RemoteData::Failed => data_empty("盈亏趋势加载失败", cx).child(
                Button::new("assets-pnl-retry")
                    .xsmall()
                    .outline()
                    .label("重试")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.store.update(cx, |store, cx| store.load_pnl_trend(this.currency, cx));
                    })),
            ),
            RemoteData::Ready(days) => {
                let Some(((date, amount), earlier)) = days.split_last() else {
                    return data_empty("暂无每日盈亏数据", cx);
                };
                let header = h_flex()
                    .w_full()
                    .justify_between()
                    .gap_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("每日盈亏趋势 ({})", self.currency))
                    .child(if self.hide_amounts {
                        "****".to_owned()
                    } else {
                        format!("{date} {}", format_signed_money(*amount))
                    });
                let trend = v_flex().w_full().gap_2().child(header);
                if self.hide_amounts || earlier.is_empty() {
                    return trend;
                }

                let chart = LineChart::new(days.iter().copied())
                    .x(|(date, _)| date.to_string())
                    .y(|(_, amount)| *amount)
                    .name("每日盈亏")
                    .linear()
                    .y_axis(true)
                    .y_tick_count(3)
                    .y_tick_format(format_thousands)
                    .y_padding(8., 8.)
                    .x_tick_count(3)
                    .grid_dashed(false)
                    .reference_line(0.)
                    .tooltip_value(|_, value| format_signed_money(value).into());
                let chart = if days.iter().all(|(_, amount)| *amount == 0.) {
                    chart.y_domain(-0.01, 0.01)
                } else {
                    chart
                };
                trend.child(div().h_32().w_full().child(chart))
            }
        }
    }
    /// 盈亏排行（官方 `profitloss_ranking`）：按当日盈亏排序的持仓排行。
    ///
    /// 官方这个面板展示持仓个股的涨跌贡献排行，从持仓列表排序即可得到，
    /// 不需要单独接口。
    fn render_pnl_ranking(&self, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let mono = cx.theme().mono_font_family.clone();
        let muted = cx.theme().muted_foreground;

        let Some(portfolio) = store.portfolio().value() else {
            return div().child(Skeleton::new().w_full().h_24());
        };
        let mut rows: Vec<&Position> = portfolio
            .positions
            .iter()
            .filter(|p| self.pos_filter.matches_symbol(&p.symbol))
            .collect();
        // 按当日盈亏从高到低（涨跌贡献最大的排前面）
        rows.sort_by_key(|p| {
            std::cmp::Reverse(p.today_pnl.map(|value| (value * 1000.0) as i64).unwrap_or(0))
        });

        let header = h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .text_xs()
            .text_color(muted)
            .child(div().w_5().child("#"))
            .child(div().flex_1().min_w_0().child("名称"))
            .child(div().w_16().text_right().child("当日涨跌"))
            .child(div().w_24().text_right().child("当日盈亏"));

        if rows.is_empty() {
            return v_flex()
                .w_full()
                .gap_1()
                .child(header)
                .child(div().text_xs().text_color(muted).child("暂无持仓排行"));
        }

        let rows_el: Vec<_> = rows
            .into_iter()
            .take(10)
            .enumerate()
            .map(|(ix, p)| {
                let color = change_color(p.today_pnl.unwrap_or_default(), &p.symbol, cx);
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .text_xs()
                    .child(
                        div()
                            .w_5()
                            .font_family(mono.clone())
                            .text_color(muted)
                            .child(format!("{}", ix + 1)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(cx.theme().foreground)
                            .child(p.name.clone()),
                    )
                    .child(
                        div()
                            .w_16()
                            .text_right()
                            .font_family(mono.clone())
                            .text_color(color)
                            .child(format_percent(p.today_pct, true, 2)),
                    )
                    .child(
                        div()
                            .w_24()
                            .text_right()
                            .font_family(mono.clone())
                            .text_color(color)
                            .child(self.fmt_pnl(p.today_pnl)),
                    )
            })
            .collect();

        v_flex().w_full().gap_1().child(header).children(rows_el)
    }

}

fn format_signed_money(value: f64) -> String {
    let sign = if value > 1e-6 { "+" } else { "" };
    format!("{sign}{}", format_thousands(value))
}

fn fx(currency: &str, target: &str) -> Option<f64> {
    match (currency, target) {
        ("CNH" | "CNY", "CNH") | ("HKD", "HKD") => Some(1.0),
        _ => None,
    }
}

fn sum_amounts(positions: &[Position], value: impl Fn(&Position) -> Option<f64>) -> Option<f64> {
    positions.iter().map(value).sum()
}

fn format_percent(value: Option<f64>, signed: bool, decimals: usize) -> String {
    match value.map(|value| value * 100.0) {
        Some(value) if signed => format!("{value:+.decimals$}%"),
        Some(value) => format!("{value:.decimals$}%"),
        None => "—".to_owned(),
    }
}

fn format_thousands(val: f64) -> String {
    let neg = val < 0.0;
    let abs = val.abs();
    let s = format!("{abs:.2}");
    let mut parts = s.split('.');
    let int_part = parts.next().unwrap_or("0");
    let frac_part = parts.next().unwrap_or("00");
    let mut grouped = String::new();
    for (i, ch) in int_part.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let int_fmt: String = grouped.chars().rev().collect();
    if neg {
        format!("-{int_fmt}.{frac_part}")
    } else {
        format!("{int_fmt}.{frac_part}")
    }
}

impl Render for AssetsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let portfolio = store.portfolio();
        if matches!(portfolio, RemoteData::Failed)
            && matches!(store.portfolio_error(), Some(lb_client::LbError::AccountPaymentRequired))
        {
            return v_flex().size_full().items_center().justify_center().p_4()
                .bg(cx.theme().background)
                .child(v_flex().w_full().max_w_96().p_6().gap_3()
                    .rounded(cx.theme().radius_lg).border_1().border_color(cx.theme().border)
                    .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("还未开通交易账户"))
                    .child(div().text_sm().text_color(cx.theme().muted_foreground)
                        .child("开通后可查看持仓、成交统计和盈亏。"))
                    .child(Button::new("assets-account-recheck").debug_selector(|| "assets-account-recheck".into())
                        .small().outline().label("重新检查账户")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |store, cx| store.load_portfolio(cx));
                        }))))
                .into_any_element();
        }
        let loading = matches!(portfolio, RemoteData::Idle | RemoteData::Loading);
        let mono = cx.theme().mono_font_family.clone();
        let accent = brand_accent(cx);
        let accent_fg = cx.theme().primary_foreground;

        let fx = |currency: &str| fx(currency, self.currency);
        let cash: Option<f64> = portfolio.value().and_then(|portfolio| {
            portfolio.cash.as_ref()?.iter()
                .map(|(currency, value)| Some(value * fx(currency)?))
                .sum()
        });

        let totals = |value: fn(&Position) -> Option<f64>| {
            let portfolio = portfolio.value()?;
            sum_amounts(&portfolio.positions, |p| Some(value(p)? * fx(&p.currency)?))
        };
        let total_mv = totals(|p| p.value);
        let total_pnl = totals(|p| p.unrealized_pnl);
        let today_pnl = totals(|p| p.today_pnl);
        let total_assets = cash.zip(total_mv).map(|(cash, mv)| cash + mv);
        let stock_ratio = total_mv
            .zip(total_assets.filter(|value| *value > 0.0))
            .map(|(mv, assets)| (mv / assets).clamp(0.0, 1.0) as f32);
        let cash_ratio = stock_ratio.map(|ratio| 1.0 - ratio);

        let visible_positions: Vec<_> = portfolio
            .value()
            .into_iter()
            .flat_map(|portfolio| &portfolio.positions)
            .filter(|p| self.pos_filter.matches_symbol(&p.symbol))
            .cloned()
            .collect();

        let pnl_color = change_color(total_pnl.unwrap_or_default(), "600519.SH", cx);
        let today_color = change_color(today_pnl.unwrap_or_default(), "600519.SH", cx);

        // 布局与官方对齐（数值取自官方 mainspace_tabs `portfolio` 的 DockAreaState）：
        //   <左右> 31.4% : 68.6%
        //     <左上下> asset-overview 63.1% | tabs[profitloss_trend / profitloss_ranking] 36.9%
        //     <右上下> today_statistics 26.5% | asset-holding 36.7% | tabs[今日/历史订单] 36.9%
        const LEFT_COL: f32 = 0.3138;
        const LEFT_TOP: f32 = 0.6313;
        const RIGHT_STAT: f32 = 0.2645;
        const RIGHT_HOLD: f32 = 0.3670;

        static REPORTED: std::sync::Once = std::sync::Once::new();
        REPORTED.call_once(|| {
            println!(
                "[layout] 资产页 左右={:.1}%/{:.1}%  左列上下={:.1}%/{:.1}%  右列上下={:.1}%/{:.1}%/{:.1}%",
                LEFT_COL * 100.0,
                (1.0 - LEFT_COL) * 100.0,
                LEFT_TOP * 100.0,
                (1.0 - LEFT_TOP) * 100.0,
                RIGHT_STAT * 100.0,
                RIGHT_HOLD * 100.0,
                (1.0 - RIGHT_STAT - RIGHT_HOLD) * 100.0,
            );
        });

        h_flex()
            .id("assets-page")
            .items_stretch()
            .size_full()
            .bg(cx.theme().background)
            .child(
                // ===== 左列（31.4%）：资产总览 + 盈亏走势/排行 =====
                v_flex()
                    .flex_basis(relative(LEFT_COL))
                    .flex_grow_0()
                    .flex_shrink(1.)
                    .min_w_0()
                    .h_full()
                    .border_r_1()
                    .border_color(cx.theme().border)
                    .child(
                        // 上（左列 63.1%）：资产总览
                        v_flex()
                            .flex_basis(relative(LEFT_TOP))
                            .flex_shrink(1.)
                            .flex_grow(0.)
                            .min_h_0()
                            .h_full()
                            .overflow_y_scrollbar()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(
                                v_flex()
                                    .w_full()
                                    .p_4()
                                    .gap_3()
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(cx.theme().foreground)
                                                    .child("资产总览"),
                                            )
                                            .child(
                                                h_flex()
                                                    .gap_1()
                                                    .child(
                                                        Button::new("assets-currency")
                                                            .xsmall()
                                                            .ghost()
                                                            .label(format!("{} ▾", self.currency))
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.currency =
                                                                        if this.currency == "CNH" {
                                                                            "HKD"
                                                                        } else {
                                                                            "CNH"
                                                                        };
                                                                    this.store.update(cx, |store, cx| {
                                                                        store.load_pnl_trend(
                                                                            this.currency, cx,
                                                                        )
                                                                    });
                                                                    cx.notify();
                                                                },
                                                            )),
                                                    )
                                                    .child(
                                                        Button::new("assets-hide")
                                                            .xsmall()
                                                            .ghost()
                                                            .label(if self.hide_amounts {
                                                                "显示"
                                                            } else {
                                                                "隐藏"
                                                            })
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.hide_amounts =
                                                                        !this.hide_amounts;
                                                                    cx.notify();
                                                                },
                                                            )),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        v_flex()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(format!(
                                                        "总资产 ({})",
                                                        self.currency
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_2xl()
                                                    .font_family(mono.clone())
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(cx.theme().foreground)
                                                    .child(self.fmt_amount(total_assets)),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .justify_between()
                                            .pt_1()
                                            .child(stat_cell(
                                                "当日盈亏",
                                                self.fmt_pnl(today_pnl),
                                                today_color,
                                                mono.clone(),
                                                cx,
                                            ))
                                            .child(stat_cell(
                                                "持仓总市值",
                                                self.fmt_amount(total_mv),
                                                cx.theme().foreground,
                                                mono.clone(),
                                                cx,
                                            ))
                                            .child(stat_cell(
                                                "持仓总盈亏",
                                                self.fmt_pnl(total_pnl),
                                                pnl_color,
                                                mono.clone(),
                                                cx,
                                            )),
                                    ),
                            )
                            .child(
                                // 资产分布
                                v_flex()
                                    .w_full()
                                    .p_4()
                                    .gap_2p5()
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(cx.theme().foreground)
                                                    .child("资产分布"),
                                            )
                                            .child(
                                                h_flex()
                                                    .gap_1()
                                                    .child(
                                                        Button::new("alloc-type")
                                                            .xsmall()
                                                            .when(
                                                                self.alloc_mode == AllocMode::ByType,
                                                                |b| b.outline(),
                                                            )
                                                            .when(
                                                                self.alloc_mode != AllocMode::ByType,
                                                                |b| b.ghost(),
                                                            )
                                                            .label("按品类")
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.alloc_mode =
                                                                        AllocMode::ByType;
                                                                    cx.notify();
                                                                },
                                                            )),
                                                    )
                                                    .child(
                                                        Button::new("alloc-cur")
                                                            .xsmall()
                                                            .when(
                                                                self.alloc_mode
                                                                    == AllocMode::ByCurrency,
                                                                |b| b.outline(),
                                                            )
                                                            .when(
                                                                self.alloc_mode
                                                                    != AllocMode::ByCurrency,
                                                                |b| b.ghost(),
                                                            )
                                                            .label("按币种")
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.alloc_mode =
                                                                        AllocMode::ByCurrency;
                                                                    cx.notify();
                                                                },
                                                            )),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .h_1p5()
                                            .rounded_full()
                                            .overflow_hidden()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(cash_ratio.unwrap_or_default()))
                                                    .bg(accent),
                                            )
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(stock_ratio.unwrap_or_default()))
                                                    // 官方 chart.stack_colors 首色，不用 Tailwind 裸蓝
                                                    .bg(crate::theme::palette(cx).stack_colors()[0]),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .justify_between()
                                            .text_xs()
                                            .child(
                                                div()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(format!(
                                                        "{} {}",
                                                        if self.alloc_mode
                                                            == AllocMode::ByType
                                                        {
                                                            "现金"
                                                        } else {
                                                            "CNH"
                                                        },
                                                        format_percent(
                                                            cash_ratio.map(f64::from),
                                                            false,
                                                            2
                                                        )
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(format!(
                                                        "{} {}",
                                                        if self.alloc_mode
                                                            == AllocMode::ByType
                                                        {
                                                            "股票"
                                                        } else {
                                                            "HKD"
                                                        },
                                                        format_percent(
                                                            stock_ratio.map(f64::from),
                                                            false,
                                                            2
                                                        )
                                                    )),
                                            ),
                                    )
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .pt_1()
                                            .gap_1p5()
                                            .child(alloc_row(
                                                "股票",
                                                self.fmt_amount(total_mv),
                                                self.fmt_pnl(total_pnl),
                                                pnl_color,
                                                mono.clone(),
                                                cx,
                                            ))
                                            .child(alloc_row(
                                                "现金",
                                                self.fmt_amount(cash),
                                                self.fmt_amount(cash),
                                                cx.theme().foreground,
                                                mono.clone(),
                                                cx,
                                            )),
                                    ),
                            ),
                    )
                    .child(
                        // 下（左列 36.9%）：tabs 盈亏走势 / 盈亏排行
                        v_flex()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .p_4()
                            .gap_2()
                            .overflow_hidden()
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_baseline()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_family(mono.clone())
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(pnl_color)
                                            .child(self.fmt_pnl(total_pnl)),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_family(mono.clone())
                                            .text_color(pnl_color)
                                            .child(format_percent(
                                                total_pnl.zip(
                                                    total_assets.filter(|value| *value > 0.0),
                                                )
                                                .map(|(pnl, assets)| pnl / assets),
                                                true,
                                                2,
                                            )),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_3()
                                    .items_center()
                                    .children(
                                        [
                                            (PnlTab::Trend, "盈亏走势"),
                                            (PnlTab::Ranking, "盈亏排行"),
                                        ]
                                        .into_iter()
                                        .map(|(tab, label)| {
                                            let active = self.pnl_tab == tab;
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "assets-pnl-{:?}",
                                                    tab
                                                ))))
                                                .text_sm()
                                                .pb_0p5()
                                                .when(active, |d| {
                                                    d.font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(cx.theme().foreground)
                                                        .border_b_1()
                                                        .border_color(accent)
                                                })
                                                .when(!active, |d| {
                                                    d.text_color(cx.theme().muted_foreground)
                                                        .hover(|style| style.bg(cx.theme().list_hover))
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, _, cx| {
                                                        this.pnl_tab = tab;
                                                        cx.notify();
                                                    },
                                                ))
                                                .child(label)
                                        }),
                                    ),
                            )
                            .child(match self.pnl_tab {
                                PnlTab::Trend => self
                                    .render_pnl_trend(cx)
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .into_any_element(),
                                PnlTab::Ranking => self
                                    .render_pnl_ranking(cx)
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .into_any_element(),
                            }),
                    ),
            )
            .child(
                // ===== 右列（68.6%）：今日统计 + 持仓 + 订单 =====
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    // 上（右列 26.5%）：当日成交统计（官方 today_statistics）
                    .child(
                        div()
                            .flex_basis(relative(RIGHT_STAT))
                            .flex_grow_0()
                            .flex_shrink(1.)
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(self.render_trade_analysis(cx)),
                    )
                    .child(
                        // 中（右列 36.7%）：持仓列表（官方 asset-holding）
                        v_flex()
                            .flex_basis(relative(RIGHT_HOLD))
                            .flex_grow_0()
                            .flex_shrink(1.)
                            .min_h_0()
                            .w_full()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(
                                h_flex()
                                    .w_full()
                                    .px_4()
                                    .py_2()
                                    .gap_2()
                                    .items_center()
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(cx.theme().foreground)
                                            .child("持仓"),
                                    )
                                    .children(
                                        [MarketFilter::All, MarketFilter::Cn, MarketFilter::Hk, MarketFilter::Us]
                                            .into_iter()
                                            .map(|m| {
                                                let active = self.pos_filter == m;
                                                div()
                                                    .id(ElementId::Name(SharedString::from(format!(
                                                        "assets-pos-{:?}",
                                                        m
                                                    ))))
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .text_xs()
                                                    .when(active, |d| {
                                                        d.bg(accent)
                                                            .text_color(accent_fg)
                                                            .font_weight(FontWeight::MEDIUM)
                                                    })
                                                    .when(!active, |d| {
                                                        d.text_color(cx.theme().muted_foreground)
                                                            .hover(|s| s.bg(cx.theme().secondary))
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if this.pos_filter != m {
                                                            this.pos_filter = m;
                                                            this.load_trade_analysis(cx);
                                                            cx.notify();
                                                        }
                                                    }))
                                                    .child(m.label())
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .px_4()
                                    .py_1p5()
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(div().w_40().child("名称 / 代码"))
                                    .child(div().flex_1().text_right().child("当日盈亏"))
                                    .child(div().flex_1().text_right().child("未实现盈亏"))
                                    .child(div().w_24().text_right().child("持仓市值"))
                                    .child(div().w_20().text_right().child("持仓/可用"))
                                    .child(div().w_20().text_right().child("最新价"))
                                    .child(div().w_20().text_right().child("成本价"))
                                    .child(div().w_16().text_right().child("占比/币种")),
                            )
                            .child(
                                v_flex()
                                    .id("assets-pos-list")
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .overflow_y_scrollbar()
                                    .when(loading, |list| {
                                        list.children((0..4).map(|_| {
                                            div().px_4().py_2().child(Skeleton::new().w_full().h_6())
                                        }))
                                    })
                                    .when(matches!(portfolio, RemoteData::LoginRequired), |list| {
                                        list.child(data_login(cx))
                                    })
                                    .when(matches!(portfolio, RemoteData::Failed), |list| {
                                        let reason = match store.portfolio_error() {
                                            Some(lb_client::LbError::AccountAuthorizationRequired) => "当前会话缺少资产查询授权".to_owned(),
                                            Some(error) => format!("持仓加载失败：{error}"),
                                            None => "持仓加载失败".to_owned(),
                                        };
                                        list.child(data_empty_text(reason, cx).child(
                                            Button::new("assets-positions-retry")
                                                .small()
                                                .outline()
                                                .label("重试")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.store.update(cx, |store, cx| store.load_portfolio(cx));
                                                })),
                                        ))
                                    })
                                    .when(portfolio.value().is_some() && visible_positions.is_empty(), |list| {
                                        list.child(data_empty("暂无持仓", cx))
                                    })
                                    .children(visible_positions.into_iter().map(
                                        |p| {
                                            let sym = p.symbol.to_string();
                                            let av_bg = avatar_color(&p.symbol);
                                            let ch = p
                                                .name
                                                .chars()
                                                .next()
                                                .map(|c| c.to_string())
                                                .unwrap_or_default();
                                            let c_day = change_color(p.today_pnl.unwrap_or_default(), &p.symbol, cx);
                                            let c_pnl = change_color(p.unrealized_pnl.unwrap_or_default(), &p.symbol, cx);

                                            h_flex()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "pos-row-{}",
                                                    p.symbol
                                                ))))
                                                .w_full()
                                                .px_4()
                                                .py_2()
                                                .items_center()
                                                .border_b_1()
                                                .border_color(cx.theme().border.opacity(0.4))
                                                .hover(|s| s.bg(cx.theme().list_hover))
                                                .on_click(cx.listener(move |_, _, _, cx| {
                                                    cx.emit(AssetsViewEvent::OpenStock(sym.clone()));
                                                }))
                                                .child(
                                                    h_flex()
                                                        .w_40()
                                                        .gap_2()
                                                        .items_center()
                                                        .child(
                                                            div()
                                                                .size_6()
                                                                .flex_shrink_0()
                                                                .rounded_full()
                                                                .bg(av_bg)
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .text_xs()
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_color(accent_fg)
                                                                .child(ch),
                                                        )
                                                        .child(
                                                            v_flex()
                                                                .min_w_0()
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .font_weight(FontWeight::MEDIUM)
                                                                        .text_color(cx.theme().foreground)
                                                                        .truncate()
                                                                        .child(p.name),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .font_family(mono.clone())
                                                                        .text_color(cx.theme().muted_foreground)
                                                                        .child(format!(
                                                                            "{} {}",
                                                                            market_badge(&p.symbol),
                                                                            p.symbol
                                                                        )),
                                                                ),
                                                        ),
                                                )
                                                .child(
                                                    v_flex()
                                                        .flex_1()
                                                        .items_end()
                                                        .text_xs()
                                                        .font_family(mono.clone())
                                                        .text_color(c_day)
                                                        .child(self.fmt_pnl(p.today_pnl))
                                                        .child(format_percent(p.today_pct, true, 2)),
                                                )
                                                .child(
                                                    v_flex()
                                                        .flex_1()
                                                        .items_end()
                                                        .text_xs()
                                                        .font_family(mono.clone())
                                                        .text_color(c_pnl)
                                                        .child(self.fmt_pnl(p.unrealized_pnl))
                                                        .child(format_percent(p.unrealized_pct, true, 2)),
                                                )
                                                .child(
                                                    div()
                                                        .w_24()
                                                        .text_right()
                                                        .text_xs()
                                                        .font_family(mono.clone())
                                                        .text_color(cx.theme().foreground)
                                                        .child(self.fmt_amount(p.value)),
                                                )
                                                .child(
                                                    div()
                                                        .w_20()
                                                        .text_right()
                                                        .text_xs()
                                                        .font_family(mono.clone())
                                                        .text_color(cx.theme().foreground)
                                                        .child(format!("{}/{}", p.quantity, p.available)),
                                                )
                                                .child(
                                                    div()
                                                        .w_20()
                                                        .text_right()
                                                        .text_xs()
                                                        .font_family(mono.clone())
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(c_day)
                                                        .child(self.fmt_amount(p.last)),
                                                )
                                                .child(
                                                    div()
                                                        .w_20()
                                                        .text_right()
                                                        .text_xs()
                                                        .font_family(mono.clone())
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(format!("{:.2}", p.cost)),
                                                )
                                                .child({
                                                    let hold_ratio = p.value.zip(fx(&p.currency))
                                                        .zip(total_mv.filter(|value| *value > 0.0))
                                                        .map(|((value, rate), total)| value * rate / total);
                                                    v_flex()
                                                        .w_16()
                                                        .items_end()
                                                        .text_xs()
                                                        .font_family(mono.clone())
                                                        .child(format_percent(hold_ratio, false, 1))
                                                        .child(
                                                            div()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                )
                                                                .child(p.currency),
                                                        )
                                                })
                                        },
                                    )),
                            ),
                    )
                    .child(
                        // 下（右列 36.9%）：今日订单 / 历史订单
                        v_flex()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .child(
                                h_flex()
                                    .w_full()
                                    .px_4()
                                    .py_2()
                                    .gap_3()
                                    .items_center()
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .children(
                                        [(OrderTab::Today, "当日订单"), (OrderTab::History, "历史订单")]
                                            .into_iter()
                                            .map(|(tab, label)| {
                                                let active = self.order_tab == tab;
                                                div()
                                                    .id(ElementId::Name(SharedString::from(format!(
                                                        "assets-ord-{:?}",
                                                        tab
                                                    ))))
                                                    .text_sm()
                                                    .when(active, |d| {
                                                        d.font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(cx.theme().foreground)
                                                    })
                                                    .when(!active, |d| {
                                                        d.text_color(cx.theme().muted_foreground)
                                                            .hover(|style| style.bg(cx.theme().list_hover))
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.order_tab = tab;
                                                        cx.notify();
                                                    }))
                                                    .child(label)
                                            }),
                                    ),
                            )
                            .child(data_empty("订单查询即将推出", cx)),
                    ),
            )
            .into_any_element()
    }
}

fn stat_cell(
    label: &'static str,
    value: String,
    color: Hsla,
    mono: SharedString,
    cx: &App,
) -> impl IntoElement {
    v_flex()
        .gap_0p5()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(
            div()
                .text_xs()
                .font_family(mono)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(value),
        )
}

fn alloc_row(
    label: &'static str,
    col1: String,
    col2: String,
    col2_color: Hsla,
    mono: SharedString,
    cx: &App,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .justify_between()
        .items_center()
        .text_xs()
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(cx.theme().foreground)
                .child(label),
        )
        .child(
            h_flex()
                .gap_4()
                .font_family(mono)
                .child(div().text_color(cx.theme().foreground).child(col1))
                .child(div().text_color(col2_color).child(col2)),
        )
}
