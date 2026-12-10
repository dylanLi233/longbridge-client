use std::time::Duration;

use gpui_kit::component::{
    ActiveTheme as _,
    chart::{BarChart, LineChart, PieChart},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::DepthPanel;
use crate::{
    prefs::{format_compact_cn, up_down_colors},
    store::quote_activity::{
        CapitalFlow, FlowDistribution, QuoteActivity, ShortTrade, ShortTrades,
    },
};

impl DepthPanel {
    pub(super) fn clear_activity(&mut self) {
        self.activity_symbol.clear();
        self.activity_task = None;
        self.activity = None;
    }

    pub(super) fn load_activity(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let symbol = self.symbol(store).to_owned();
        if (self.activity_symbol == symbol && self.activity_task.is_some())
            || !store.logged_in()
            || symbol.is_empty()
            || !lb_client::desktop_counter_id(&symbol).starts_with("ST/")
        {
            return;
        }
        self.clear_activity();
        self.activity_symbol.clone_from(&symbol);
        let executor = cx.background_executor().clone();
        self.activity_task = Some(cx.spawn(async move |view, cx| {
            let mut include_short_trades = true;
            loop {
                let Ok(request) = view.update(cx, |this, cx| {
                    this.store
                        .read(cx)
                        .request_quote_activity(symbol.clone(), include_short_trades)
                }) else {
                    break;
                };
                let result = match request {
                    Ok(receiver) => receiver.await.ok(),
                    Err(_) => None,
                };
                let connected = result.is_some();
                let next = result
                    .as_ref()
                    .and_then(|result| result.flow.as_ref().ok())
                    .and_then(|flow| flow.detail.as_ref())
                    .map(|detail| detail.next_pull_interval)
                    .filter(|interval| *interval > 0)
                    .map_or(60, |interval| interval.clamp(5, 86_400));
                include_short_trades = result
                    .as_ref()
                    .is_some_and(|result| matches!(result.short_trades, Some(Err(_))));
                let updated = view.update(cx, |this, cx| {
                    if this.activity_symbol != symbol {
                        return false;
                    }
                    let mut result = result.unwrap_or_else(|| QuoteActivity {
                        flow: Err("行情连接已断开".into()),
                        short_trades: None,
                    });
                    if result.short_trades.is_none() {
                        result.short_trades = this
                            .activity
                            .take()
                            .and_then(|activity| activity.short_trades);
                    }
                    this.activity = Some(result);
                    cx.notify();
                    true
                });
                if !connected || !updated.unwrap_or(false) {
                    break;
                }
                executor.timer(Duration::from_secs(next)).await;
            }
        }));
    }

    pub(super) fn render_activity(
        &self,
        symbol: &str,
        counter: &str,
        cx: &App,
    ) -> impl IntoElement {
        let panel = v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_3()
            .px_3()
            .py_3()
            .border_t_1()
            .border_color(cx.theme().border);
        let Some(activity) = self
            .activity
            .as_ref()
            .filter(|_| self.activity_symbol == symbol)
        else {
            return panel
                .child(section_title("资金流向", "", cx))
                .child(message("正在加载…", cx));
        };
        let market = counter.split('/').nth(1).unwrap_or("");
        let panel = match &activity.flow {
            Ok(flow) => panel.children(capital_flow(flow, symbol, market, cx)),
            Err(error) => panel
                .child(section_title("资金流向", "", cx))
                .child(message(error, cx)),
        };
        match &activity.short_trades {
            Some(Ok(data)) => panel.child(short_trades(data, cx)),
            Some(Err(error)) => panel
                .child(section_title("做空成交比例", "", cx))
                .child(message(error, cx)),
            None => panel,
        }
    }
}

fn section_title(title: &'static str, unit: &'static str, cx: &App) -> Div {
    h_flex()
        .w_full()
        .justify_between()
        .gap_2()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(unit),
        )
}

fn message(text: &str, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
}

fn time_label(zone: &Option<jiff::tz::TimeZone>, seconds: i64, format: &str) -> String {
    let Ok(time) = jiff::Timestamp::from_second(seconds) else {
        return "—".into();
    };
    match zone {
        Some(zone) => zone.to_datetime(time).strftime(format).to_string(),
        None => time.strftime(format).to_string(),
    }
}

fn capital_flow(flow: &CapitalFlow, symbol: &str, market: &str, cx: &App) -> [AnyElement; 3] {
    let unit = match market {
        "US" => "万美元",
        "HK" => "万港元",
        "SG" => "万新元",
        _ => "万元",
    };
    let zone = jiff::tz::TimeZone::get(match market {
        "US" => "America/New_York",
        "SG" => "Asia/Singapore",
        _ => "Asia/Shanghai",
    })
    .ok();

    let axis_zone = zone.clone();
    let (up, down) = up_down_colors(symbol, cx);
    let minutes = flow
        .minute
        .as_ref()
        .map_or(&[][..], |data| data.flowminutes.as_slice());
    let intraday = LineChart::new(minutes.iter().copied())
        .id("quote-intraday-flow-line")
        .appear(false)
        .name("累计净流入")
        .x(move |point| time_label(&axis_zone, point.timestamp, "%H:%M"))
        .y(|point| point.inflow)
        .linear()
        .stroke(cx.theme().primary)
        .reference_line(0.0)
        .x_tick_count(3)
        .y_axis(true)
        .y_tick_count(3)
        .y_tick_format(|value| format!("{value:.0}"))
        .tooltip_value(move |_, value| format!("{value:.2} {unit}").into());
    let intraday = v_flex()
        .id("quote-intraday-flow")
        .debug_selector(|| "quote-intraday-flow".into())
        .gap_1()
        .child(section_title("实时资金流向", unit, cx))
        .child(if minutes.is_empty() {
            message("暂无分时资金流", cx).into_any_element()
        } else {
            div()
                .w_full()
                .h(px(155.))
                .child(intraday)
                .into_any_element()
        });

    let daily = flow
        .kline
        .as_ref()
        .map_or(&[][..], |data| data.flowklines.as_slice());
    let daily_zone = zone.clone();
    let history = BarChart::new(daily.iter().copied())
        .id("quote-history-flow-bars")
        .appear(false)
        .name("净流入")
        .band(move |point| time_label(&daily_zone, point.timestamp, "%m-%d"))
        .value(|point| point.inflow)
        .fill(move |point, _, _, _| if point.inflow >= 0.0 { up } else { down })
        .label_axis(false)
        .value_axis(true)
        .value_tick_count(3)
        .value_tick_format(|value| format!("{value:.0}"))
        .tooltip_value(move |_, value| format!("{value:.2} {unit}").into());
    let history = v_flex()
        .id("quote-history-flow")
        .test_support()
        .role(Role::Group)
        .aria_label("历史资金流向")
        .debug_selector(|| "quote-history-flow".into())
        .gap_1()
        .child(section_title("历史资金流向", unit, cx))
        .child(match daily.first().zip(daily.last()) {
            None => message("暂无历史资金流", cx).into_any_element(),
            Some((first, last)) => v_flex()
                .w_full()
                .child(div().w_full().h(px(125.)).child(history))
                .child(
                    h_flex()
                        .justify_between()
                        .pl_8()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(time_label(&zone, first.timestamp, "%m-%d"))
                        .child(time_label(&zone, last.timestamp, "%m-%d")),
                )
                .into_any_element(),
        });

    [
        if let Some(detail) = &flow.detail {
            distribution(detail, unit, up, down, cx).into_any_element()
        } else {
            v_flex()
                .child(section_title("成交统计", unit, cx))
                .child(message("暂无资金分布", cx))
                .into_any_element()
        },
        intraday.into_any_element(),
        history.into_any_element(),
    ]
}

struct FlowSlice {
    order_size: &'static str,
    side: &'static str,
    amount: f64,
    color: Hsla,
}

fn distribution_ring(
    slices: Vec<FlowSlice>,
    (incoming, outgoing): (f64, f64),
    unit: &'static str,
    cx: &App,
) -> impl IntoElement {
    let net = incoming - outgoing;
    let net_label = if net > 0. { "净流入" } else if net < 0. { "净流出" } else { "净流向" };
    let chart = PieChart::new(slices.into_iter().filter(|slice| slice.amount > 0.))
        .id("quote-flow-ring-chart")
        .appear(false)
        .value(|slice| slice.amount as f32)
        .color(|slice| slice.color)
        .inner_radius_ratio(0.72)
        .pad_angle(0.022)
        .tooltip_name(|slice| format!("{}{}", slice.order_size, slice.side).into())
        .tooltip_value(move |slice, _, percent| format!("{:.2} {unit}（{percent:.1}%）", slice.amount).into());
    v_flex()
        .id("quote-flow-ring")
        .test_support()
        .role(Role::Group)
        .aria_label("成交统计环图")
        .debug_selector(|| "quote-flow-ring".into())
        .w_full()
        .child(
            div()
                .relative()
                .h(px(154.))
                .child(chart)
                .child(
                    v_flex()
                        .absolute()
                        .inset_0()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .child(div().text_color(cx.theme().muted_foreground).child(net_label))
                        .child(
                            div()
                                .font_family(cx.theme().mono_font_family.clone())
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("{net:+.2}")),
                        ),
                ),
        )
        .child(
            h_flex()
                .justify_center()
                .flex_wrap()
                .gap_2()
                .pb_1()
                .text_xs()
                .child(format!("总流入 {incoming:.2}"))
                .child(format!("总流出 {outgoing:.2}")),
        )
}

fn distribution(
    data: &FlowDistribution,
    unit: &'static str,
    up: Hsla,
    down: Hsla,
    cx: &App,
) -> impl IntoElement {
    let rows = [
        ("大单", data.inflow.large, data.outflow.large),
        ("中单", data.inflow.medium, data.outflow.medium),
        ("小单", data.inflow.small, data.outflow.small),
    ];
    let intensity = [1., 0.77, 0.54];
    let slices: Vec<_> = [("流入", up), ("流出", down)].into_iter()
        .flat_map(|(side, color)| {
            rows.into_iter().zip(intensity).map(move |((order_size, buy, sell), intensity)| FlowSlice {
                order_size,
                side,
                amount: if side == "流入" { buy } else { sell },
                color: color.opacity(intensity),
            })
        })
        .collect();
    let max = slices.iter().fold(0.0_f64, |max, slice| max.max(slice.amount));
    let has_ring = max > 0. && slices.iter().all(|slice| slice.amount >= 0.);

    let scale = |value: f64| {
        if max > 0.0 {
            (value / max).clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    };
    v_flex()
        .id("quote-flow-distribution")
        .test_support()
        .role(Role::Group)
        .aria_label("资金分布")
        .gap_1()
        .child(section_title("成交统计", unit, cx))
        .when(has_ring, |section| {
            section.child(distribution_ring(slices, (data.inflow.total(), data.outflow.total()), unit, cx))
        })
        .child(
            h_flex()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(div().flex_1().text_right().child("流入"))
                .child(div().w_12())
                .child(div().flex_1().child("流出")),
        )
        .children(rows.into_iter().zip(intensity).map(|((label, buy, sell), intensity)| {
            h_flex()
                .w_full()
                .text_xs()
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .text_right()
                        .child(
                            div()
                                .absolute()
                                .right_0()
                                .h_full()
                                .w(relative(scale(buy)))
                                .bg(up.opacity(0.18)),
                        )
                        .child(
                            h_flex().relative().justify_end().gap_1().px_1()
                                .child(format!("{buy:.2}"))
                                .child(div().size_2().rounded_sm().bg(up.opacity(intensity))),
                        ),
                )
                .child(div().w_12().text_center().child(label))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .h_full()
                                .w(relative(scale(sell)))
                                .bg(down.opacity(0.18)),
                        )
                        .child(
                            h_flex().relative().justify_start().gap_1().px_1()
                                .child(div().size_2().rounded_sm().bg(down.opacity(intensity)))
                                .child(format!("{sell:.2}")),
                        ),
                )
        }))
}

fn short_trades(data: &ShortTrades, cx: &App) -> impl IntoElement {
    let panel = v_flex()
        .id("quote-short-trades")
        .test_support()
        .role(Role::Group)
        .aria_label("做空成交比例")
        .debug_selector(|| "quote-short-trades".into())
        .gap_1()
        .child(section_title("做空成交比例", "", cx));
    let Some(last) = data.data.last() else {
        return panel.child(message("暂无做空成交数据", cx));
    };
    let source = data.sources;
    let (source_name, shares_label) = match source {
        1 => ("纳斯达克 · ", "纳斯达克做空股数"),
        2 => ("纽交所 · ", "纽交所做空股数"),
        _ => ("", "做空股数"),
    };
    let zone = jiff::tz::TimeZone::get("America/New_York").ok();
    let tooltip_zone = zone.clone();
    let chart = LineChart::new(data.data.iter().copied())
        .id("quote-short-rate-line")
        .appear(false)
        .x(move |point| time_label(&zone, point.timestamp, "%m-%d"))
        .y(|point| point.rate * 100.)
        .stroke(cx.theme().primary)
        .linear()
        .x_tick_count(3)
        .y_axis(true)
        .y_tick_count(3)
        .y_tick_format(|value| format!("{value:.0}%"))
        .tooltip_content(move |point: &ShortTrade, _, cx| {
            v_flex()
                .gap_1()
                .text_xs()
                .child(time_label(&tooltip_zone, point.timestamp, "%Y-%m-%d"))
                .child(format!("做空成交比例 {:.2}%", point.rate * 100.))
                .child(format!("收盘价 {:.3}", point.close))
                .child(format!("{shares_label} {}", point.shares(source)))
                .text_color(cx.theme().foreground)
        });
    panel
        .child(message(
            &format!(
                "{source_name}{:.2}%  ·  收盘价 {:.3}  ·  做空股数 {}",
                last.rate * 100.,
                last.close,
                format_compact_cn(last.shares(source) as f64)
            ),
            cx,
        ))
        .child(div().w_full().h(px(130.)).child(chart))
}
