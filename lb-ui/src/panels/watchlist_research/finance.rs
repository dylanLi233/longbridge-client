use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::WatchlistResearchPanel;
use crate::{
    pages::data_empty,
    prefs::format_compact_cn,
    store::{
        FinancialPeriod, RemoteData,
        watchlist_finance::{
            Earnings, FinanceTab, RatingGroup, RatingItem, RatingValue, WatchlistFinance,
        },
    },
};

impl WatchlistResearchPanel {
    pub(super) fn render_finance(&self, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let state = store.watchlist_finance(self.finance_tab, self.period);
        let tabs = h_flex()
            .w_full()
            .flex_wrap()
            .gap_1()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .children(FinanceTab::ALL.map(|tab| {
                let selected = self.finance_tab == tab;
                Button::new(tab.label())
                    .xsmall()
                    .flex_shrink_0()
                    .toggled(selected)
                    .when(selected, |button| button.primary())
                    .when(!selected, |button| button.ghost())
                    .label(tab.label())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.finance_tab == tab {
                            return;
                        }
                        this.finance_tab = tab;
                        this.period = match tab {
                            FinanceTab::Income | FinanceTab::Balance | FinanceTab::CashFlow => {
                                FinancialPeriod::Year
                            }
                            _ => FinancialPeriod::Quarter,
                        };
                        this.record = None;
                        cx.notify();
                    }))
            }));
        let body = match state {
            RemoteData::Ready(Ok(data)) => self.finance_content(data, cx),
            RemoteData::Ready(Err(error)) => self.retry("财务数据加载失败", Some(error), cx),
            RemoteData::Failed => self.retry("财务数据加载失败", None, cx),
            _ => data_empty("正在加载财务数据…", cx).into_any_element(),
        };
        let available = FinancialPeriod::ALL
            .into_iter()
            .filter(|period| match state.value() {
                Some(Ok(WatchlistFinance::Earnings(data))) if !data.opt_reports.is_empty() => {
                    data.opt_reports.iter().any(|code| code == period.code())
                }
                _ => true,
            });
        v_flex()
            .size_full()
            .min_h_0()
            .child(tabs)
            .when(self.finance_tab.uses_period(), |panel| {
                panel.child(
                    h_flex()
                        .w_full()
                        .gap_1()
                        .px_2()
                        .py_1()
                        .children(available.map(|period| {
                            Button::new(period.code())
                                .xsmall()
                                .ghost()
                                .toggled(self.period == period)
                                .label(period.label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.period = period;
                                    this.record = None;
                                    cx.notify();
                                }))
                        })),
                )
            })
            .child(div().flex_1().min_h_0().w_full().child(body))
            .into_any_element()
    }

    fn record_picker(
        &self,
        periods: Vec<String>,
        selected: usize,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let panel = cx.weak_entity();
        Button::new("watchlist-report-record")
            .xsmall()
            .outline()
            .label(periods[selected].clone())
            .dropdown_menu(move |menu, _, _| {
                periods
                    .iter()
                    .enumerate()
                    .rev()
                    .fold(menu, |menu, (index, label)| {
                        let panel = panel.clone();
                        menu.item(
                            PopupMenuItem::new(label.clone())
                                .checked(index == selected)
                                .on_click(move |_, _, cx| {
                                    _ = panel.update(cx, |panel, cx| {
                                        panel.record = Some(index);
                                        cx.notify();
                                    });
                                }),
                        )
                    })
            })
    }

    fn finance_content(&self, data: &WatchlistFinance, cx: &Context<Self>) -> AnyElement {
        let mut view = v_flex();
        let content = match data {
            WatchlistFinance::Earnings(data) => self.earnings(view, data, cx),
            WatchlistFinance::Revenue(data) => {
                let Some(index) = self.record_index(data.list.len()) else {
                    return data_empty("暂无收入细分", cx).into_any_element();
                };
                let series = &data.list[index];
                view.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .items_center()
                        .child(
                            self.record_picker(
                                data.list
                                    .iter()
                                    .map(|series| series.period.clone())
                                    .collect(),
                                index,
                                cx,
                            ),
                        )
                        .child(div().text_xs().child(series.currency.clone())),
                )
                .child(finance_row(
                    ["项目", "金额", "同比"].map(SharedString::from),
                    true,
                    cx,
                ))
                .children(series.nodes.iter().map(|node| {
                    let main = node.level <= 2;
                    finance_row(
                        [
                            if main {
                                node.name.clone().into()
                            } else {
                                format!("  {}", node.name).into()
                            },
                            amount(Some(&node.show_value)),
                            percent(Some(&node.yoy)),
                        ],
                        false,
                        cx,
                    )
                }))
                .into_any_element()
            }
            WatchlistFinance::Rating(data) => {
                if data.multi_letter.as_deref().is_none_or(str::is_empty) && data.ratings.is_empty()
                {
                    return data_empty("暂无财务评分", cx).into_any_element();
                }
                let summary = [
                    ("综合评级", plain(data.multi_letter.as_deref())),
                    ("综合评分", amount(data.multi_score.as_deref())),
                    ("所属行业", plain(data.industry_name.as_deref())),
                    (
                        "行业排名",
                        data.industry_rank.zip(data.industry_total).map_or_else(
                            || "—".into(),
                            |(rank, total)| format!("{rank} / {total}").into(),
                        ),
                    ),
                ];
                view = view.children(
                    summary
                        .into_iter()
                        .map(|(label, value)| finance_row([label.into(), value], false, cx)),
                );
                view.when_some(nonempty(data.report_period_txt.as_deref()), |view, date| {
                    view.child(note(date, cx))
                })
                .child(finance_row(
                    ["指标", "评分"].map(SharedString::from),
                    true,
                    cx,
                ))
                .children(data.ratings.iter().flat_map(|group| rating_rows(group, cx)))
                .into_any_element()
            }
            WatchlistFinance::Indicators(data) => {
                if data.list.is_empty() {
                    return data_empty("暂无关键指标", cx).into_any_element();
                }
                view.children(
                    [("IS", "盈利能力"), ("BS", "资产与负债"), ("CF", "现金流")]
                        .into_iter()
                        .filter_map(|(key, name)| {
                            let group = data.list.get(key)?;
                            Some(
                                v_flex()
                                    .child(heading(name))
                                    .child(finance_row(
                                        ["指标", "报告期", "数值", "同比"].map(SharedString::from),
                                        true,
                                        cx,
                                    ))
                                    .children(
                                        group
                                            .indicators
                                            .iter()
                                            .flat_map(|metric| metric.accounts.iter())
                                            .filter_map(|account| {
                                                let latest = account.values.first()?;
                                                let shown = if account.percent {
                                                    percent(Some(&latest.value))
                                                } else {
                                                    amount(Some(&latest.value))
                                                };
                                                Some(finance_row(
                                                    [
                                                        account.name.clone().into(),
                                                        latest.period.clone().into(),
                                                        shown,
                                                        percent(Some(&latest.yoy)),
                                                    ],
                                                    false,
                                                    cx,
                                                ))
                                            }),
                                    ),
                            )
                        }),
                )
                .into_any_element()
            }
            WatchlistFinance::Statement(data) => {
                let Some(index) = self.record_index(data.list.len()) else {
                    return data_empty("暂无该周期的报表", cx).into_any_element();
                };
                let current = &data.list[index];
                view.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .items_center()
                        .child(self.record_picker(
                            data.list.iter().map(|row| row.report_txt.clone()).collect(),
                            index,
                            cx,
                        ))
                        .child(div().text_xs().child(data.currency.clone())),
                )
                .child(finance_row(
                    ["会计科目", "本期金额", "同比"].map(SharedString::from),
                    true,
                    cx,
                ))
                .children(current.fields.iter().map(|field| {
                    let label = if field.level > 1 {
                        format!("  {}", field.name)
                    } else {
                        field.name.clone()
                    };
                    let value = if field.value_type == "percent" {
                        percent(Some(&field.value))
                    } else {
                        amount(Some(&field.value))
                    };
                    finance_row([label.into(), value, percent(Some(&field.yoy))], false, cx)
                        .when(field.level == 1, |row| {
                            row.font_weight(FontWeight::SEMIBOLD)
                        })
                }))
                .into_any_element()
            }
            WatchlistFinance::Returns(data) => {
                if data.shareholder_yield.is_none() && data.shareholder_yield_history.is_empty() {
                    return data_empty("暂无股东回报", cx).into_any_element();
                }
                view.child(finance_row(
                    ["报告期", "股息率", "回购收益率", "股东总回报率"].map(SharedString::from),
                    true,
                    cx,
                ))
                .children(data.shareholder_yield.iter().map(|row| {
                    finance_row(
                        [
                            "当前".into(),
                            plain(Some(&row.dividend_yield)),
                            plain(Some(&row.net_buyback_yield)),
                            plain(Some(&row.total_shareholder_yield)),
                        ],
                        false,
                        cx,
                    )
                }))
                .children(data.shareholder_yield_history.iter().rev().map(|row| {
                    finance_row(
                        [
                            plain(Some(&row.fiscal_year)),
                            plain(Some(&row.dividend_yield)),
                            plain(Some(&row.net_buyback_yield)),
                            plain(Some(&row.total_shareholder_yield)),
                        ],
                        false,
                        cx,
                    )
                }))
                .into_any_element()
            }
        };
        v_flex()
            .id("watchlist-finance-data")
            .debug_selector(|| "watchlist-finance-data".into())
            .size_full()
            .overflow_y_scrollbar()
            .child(content)
            .into_any_element()
    }

    fn record_index(&self, len: usize) -> Option<usize> {
        len.checked_sub(1)
            .map(|last| self.record.unwrap_or(last).min(last))
    }

    fn earnings(&self, view: Div, data: &Earnings, cx: &App) -> AnyElement {
        let metrics = [
            ("营业收入", &data.revenue),
            ("息税前利润", &data.ebit),
            ("每股收益", &data.eps),
        ];
        if data.report_title.as_deref().is_none_or(str::is_empty)
            && metrics.iter().all(|(_, metric)| metric.is_none())
            && data.upcoming.is_none()
        {
            return data_empty("暂无财报", cx).into_any_element();
        }
        view.when_some(nonempty(data.report_title.as_deref()), |view, title| {
            view.child(heading(title))
        })
        .when_some(
            data.fp_start.as_deref().zip(data.fp_end.as_deref()),
            |view, (start, end)| {
                view.child(note(
                    &format!(
                        "{start} – {end}  {}",
                        data.currency.as_deref().unwrap_or("")
                    ),
                    cx,
                ))
            },
        )
        .when_some(nonempty(data.report_desc.as_deref()), |view, summary| {
            view.child(note(summary, cx))
        })
        .child(finance_row(
            ["项目", "公布值", "预期值", "差额"].map(SharedString::from),
            true,
            cx,
        ))
        .children(metrics.into_iter().filter_map(|(label, metric)| {
            let metric = metric.as_ref()?;
            Some(
                v_flex()
                    .child(finance_row(
                        [
                            label.into(),
                            amount(metric.actual.as_deref()),
                            amount(metric.est.as_deref()),
                            amount(metric.value_vs.as_deref()),
                        ],
                        false,
                        cx,
                    ))
                    .when_some(nonempty(metric.actual_yoy.as_deref()), |row, yoy| {
                        row.child(note(&format!("同比 {}", percent(Some(yoy))), cx))
                    }),
            )
        }))
        .when_some(
            data.upcoming
                .as_ref()
                .filter(|upcoming| nonempty(upcoming.rpt_date.as_deref()).is_some()),
            |view, upcoming| {
                view.child(heading("即将发布的财报")).children(
                    [
                        ("发布日期", plain(upcoming.rpt_date.as_deref())),
                        ("预期营业收入", amount(upcoming.est_revenue.as_deref())),
                        ("预期息税前利润", amount(upcoming.est_ebit.as_deref())),
                        ("预期每股收益", amount(upcoming.est_eps.as_deref())),
                    ]
                    .into_iter()
                    .map(|(label, value)| finance_row([label.into(), value], false, cx)),
                )
            },
        )
        .into_any_element()
    }
}

fn finance_row<const N: usize>(values: [SharedString; N], header: bool, cx: &App) -> Div {
    h_flex()
        .w_full()
        .gap_1p5()
        .px_2()
        .py_1()
        .text_xs()
        .border_b_1()
        .border_color(cx.theme().border)
        .when(header, |row| row.text_color(cx.theme().muted_foreground))
        .children(values.into_iter().enumerate().map(|(index, value)| {
            div()
                .min_w_0()
                .when(index == 0, |cell| {
                    cell.flex_basis(relative(if N == 2 { 0.5 } else { 0.30 }))
                })
                .when(index > 0, |cell| cell.flex_1().text_right())
                .whitespace_normal()
                .child(value)
        }))
}

fn heading(title: &str) -> Div {
    div()
        .px_3()
        .pt_2()
        .pb_1()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.to_owned())
}

fn note(text: &str, cx: &App) -> Div {
    div()
        .px_3()
        .py_1()
        .text_xs()
        .whitespace_normal()
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
}

fn rating_rows(group: &RatingGroup, cx: &App) -> Vec<Div> {
    let row = |value: &RatingValue| {
        let score = nonempty(Some(&value.letter)).map_or_else(
            || amount(Some(&value.score)),
            |letter| format!("{letter}  {}", amount(Some(&value.score))).into(),
        );
        finance_row([value.name.clone().into(), score], false, cx)
    };
    let mut rows = vec![row(&group.indicator)];
    for indicator in &group.sub_indicators {
        match indicator {
            RatingItem::Group(group) => rows.extend(rating_rows(group, cx)),
            RatingItem::Value(value) => rows.push(row(value)),
        }
    }
    rows
}

fn nonempty(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|text| !text.is_empty())
}

fn plain(text: Option<&str>) -> SharedString {
    nonempty(text).unwrap_or("—").to_owned().into()
}

fn amount(text: Option<&str>) -> SharedString {
    let Some(text) = nonempty(text) else {
        return "—".into();
    };
    match text.parse::<f64>().ok().filter(|value| value.is_finite()) {
        Some(value) if value.abs() >= 10_000. => format_compact_cn(value).into(),
        Some(value) => {
            let formatted = format!("{value:.4}");
            formatted
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned()
                .into()
        }
        _ => plain(Some(text)),
    }
}

fn percent(text: Option<&str>) -> SharedString {
    let Some(text) = nonempty(text) else {
        return "—".into();
    };
    match text
        .trim_end_matches('%')
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
    {
        Some(value) => format!("{value:.2}%").into(),
        None => plain(Some(text)),
    }
}
