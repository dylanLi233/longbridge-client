use super::*;

use crate::store::{OptionActivity, OptionAlert, OptionChain, OptionQuote, OptionStrike};

impl ChartPanel {
    pub(super) fn render_options(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(data) = self.store.read(cx).options() else {
            return data_empty("正在加载期权到期日…", cx).into_any_element();
        };
        self.render_stock_detail(
            &data.expirations,
            |dates| {
                if dates.is_empty() {
                    return data_empty("该标的不支持期权", cx).into_any_element();
                }
                let dates = h_flex()
                    .id("option-expirations")
                    .flex_1()
                    .min_w_0()
                    .py_1()
                    .gap_1()
                    .overflow_x_scrollbar()
                    .children(dates.iter().enumerate().filter_map(|(index, date)| {
                        let date = date.expire_date.as_ref()?;
                        let selected = index == data.selected;
                        Some(
                            Button::new(SharedString::from(format!("option-date-{index}")))
                                .xsmall()
                                .flex_shrink_0()
                                .when(selected, |button| button.primary())
                                .when(!selected, |button| button.ghost())
                                .label(date.clone())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.show_option_activity = false;
                                    this.store.update(cx, |store, cx| {
                                        store.select_option_expiration(index, cx);
                                    });
                                    cx.notify();
                                })),
                        )
                    }));
                let supports_options =
                    !matches!(data.chain(), RemoteData::Ready(OptionChain::Unsupported));
                let show_activity = self.show_option_activity && supports_options;
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        h_flex()
                            .px_3()
                            .gap_2()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(dates)
                            .when(supports_options, |bar| {
                                bar.child(
                                    Button::new("option-activity")
                                        .xsmall()
                                        .flex_shrink_0()
                                        .when(show_activity, |button| button.primary())
                                        .when(!show_activity, |button| button.outline())
                                        .label("期权异动")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.show_option_activity = !this.show_option_activity;
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .when_some(
                        data.activity
                            .value()
                            .and_then(|data| data.volume.as_ref())
                            .filter(|_| supports_options),
                        |body, volume| {
                            let theme = cx.theme();
                            let total_volume = volume.total_volume();
                            body.child(
                                h_flex().px_3().py_1().gap_3().flex_wrap().children(
                                    [
                                        ("成交量", total_volume.as_deref()),
                                        ("看涨成交量", volume.total_call_volume.as_deref()),
                                        ("看跌成交量", volume.total_put_volume.as_deref()),
                                    ]
                                    .into_iter()
                                    .map(|(label, volume)| {
                                        metric_kv(
                                            label,
                                            cell_text(volume),
                                            theme.mono_font_family.clone(),
                                            cx,
                                        )
                                    }),
                                ),
                            )
                        },
                    )
                    .child(if show_activity {
                        self.render_stock_detail(
                            &data.activity,
                            |data| render_activity(data, cx),
                            cx,
                        )
                    } else {
                        self.render_stock_detail(
                            data.chain(),
                            |chain| match chain {
                                OptionChain::Unsupported => {
                                    data_empty("该标的不支持期权", cx).into_any_element()
                                }
                                OptionChain::Strikes(rows) if rows.is_empty() => {
                                    data_empty("该到期日暂无期权", cx).into_any_element()
                                }
                                OptionChain::Strikes(rows) => render_chain(rows, cx),
                            },
                            cx,
                        )
                    })
                    .into_any_element()
            },
            cx,
        )
    }
}

fn render_chain(rows: &[OptionStrike], cx: &App) -> AnyElement {
    let border = cx.theme().border;
    let labels = ["最新价", "涨跌额", "未平仓", "成交量", "隐含波动率"];
    v_flex()
        .id("option-chain-table")
        .flex_1()
        .min_h_0()
        .min_w_0()
        .overflow_scrollbar()
        .child(
            v_flex()
                .w_full()
                .min_w(px(770.))
                .child(
                    h_flex()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .bg(cx.theme().secondary)
                        .border_b_1()
                        .border_color(border)
                        .child(div().flex_1().py_1().text_center().child("看涨 Call"))
                        .child(strike_cell("行权价".into(), cx))
                        .child(div().flex_1().py_1().text_center().child("看跌 Put")),
                )
                .child(
                    h_flex()
                        .text_color(cx.theme().muted_foreground)
                        .border_b_1()
                        .border_color(border)
                        .child(quote_cells(labels.into_iter().rev().map(str::to_owned)))
                        .child(strike_cell(String::new(), cx))
                        .child(quote_cells(labels.into_iter().map(str::to_owned))),
                )
                .children(rows.iter().map(|row| {
                    h_flex()
                        .border_b_1()
                        .border_color(border)
                        .font_family(cx.theme().mono_font_family.clone())
                        .child(quote_cells(
                            quote_values(row.call.as_ref()).into_iter().rev(),
                        ))
                        .child(strike_cell(cell_text(row.price.as_deref()), cx))
                        .child(quote_cells(quote_values(row.put.as_ref())))
                })),
        )
        .into_any_element()
}

fn strike_cell(value: String, cx: &App) -> Div {
    div()
        .w(px(74.))
        .flex_shrink_0()
        .py_1()
        .text_xs()
        .text_center()
        .font_weight(FontWeight::MEDIUM)
        .bg(cx.theme().secondary)
        .truncate()
        .child(value)
}

fn quote_cells(values: impl IntoIterator<Item = String>) -> Div {
    h_flex()
        .flex_1()
        .min_w_0()
        .children(values.into_iter().map(|value| {
            div()
                .flex_1()
                .min_w_0()
                .px_1()
                .py_1()
                .text_xs()
                .text_right()
                .truncate()
                .child(value)
        }))
}

fn quote_values(quote: Option<&OptionQuote>) -> [String; 5] {
    let Some(quote) = quote else {
        return std::array::from_fn(|_| "—".into());
    };
    [
        cell_text(quote.last_done.as_deref()),
        cell_text(quote.chg.as_deref()),
        cell_text(quote.open_interest.as_deref()),
        cell_text(quote.volume.as_deref()),
        percent(quote.implied_volatility.as_deref().or(quote.iv.as_deref())),
    ]
}

fn cell_text(value: Option<&str>) -> String {
    value.unwrap_or("—").to_owned()
}

fn percent(value: Option<&str>) -> String {
    match value {
        Some(value) if value.ends_with('%') => value.to_owned(),
        Some(value) => value
            .parse::<f64>()
            .ok()
            .filter(|rate| (*rate * 100.).is_finite())
            .map_or_else(|| "—".into(), |rate| format!("{:.2}%", rate * 100.)),
        None => "—".into(),
    }
}

fn render_activity(data: &OptionActivity, cx: &App) -> AnyElement {
    v_flex()
        .id("option-activity-content")
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .child(alert_section(
            "期权大单",
            data.bigorders.as_deref(),
            true,
            cx,
        ))
        .child(alert_section(
            "成交量异动",
            data.unusual_volume.as_deref(),
            false,
            cx,
        ))
        .into_any_element()
}

fn alert_section(
    title: &'static str,
    rows: Option<&[OptionAlert]>,
    bigorders: bool,
    cx: &App,
) -> Div {
    v_flex()
        .w_full()
        .child(
            div()
                .px_4()
                .pt_3()
                .pb_1()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .child(match rows {
            Some([]) => data_empty("暂无记录", cx).into_any_element(),
            None => data_empty("数据暂不可用", cx).into_any_element(),
            Some(rows) => v_flex()
                .w_full()
                .child(detail_row(
                    if bigorders {
                        ["合约", "类型", "最新价", "成交额"]
                    } else {
                        ["合约", "成交量", "未平仓", "成交量 / 未平仓"]
                    }
                    .map(SharedString::from),
                    true,
                    cx,
                ))
                .children(rows.iter().map(|row| {
                    let values = if bigorders {
                        [
                            row.alert_name.as_deref(),
                            row.last_done.as_deref(),
                            row.balance.as_deref(),
                        ]
                    } else {
                        [
                            row.total_amount.as_deref().or(row.amount.as_deref()),
                            row.open_interest.as_deref(),
                            row.vol_div_oi.as_deref(),
                        ]
                    };
                    let [a, b, c] = values;
                    detail_row(
                        [row.counter_id.as_deref(), a, b, c].map(|value| cell_text(value).into()),
                        false,
                        cx,
                    )
                }))
                .into_any_element(),
        })
}
