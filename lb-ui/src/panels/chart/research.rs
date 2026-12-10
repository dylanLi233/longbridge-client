use super::{ChartPanel, detail_row};
use crate::{
    pages::data_empty,
    prefs::format_compact_cn,
    store::{EtfCategory, FinancialConsensus, FinancialMetricKey, RelatedEtf, StockProfile},
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        scroll::ScrollableElement as _,
        tab::{Tab, TabBar},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

impl ChartPanel {
    pub(super) fn render_etf(&self, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let category = self.etf_category;
        let content = self.render_stock_detail(
            store.related_etfs(),
            |etfs| match etfs.rows(category) {
                Ok(rows) if rows.is_empty() => {
                    data_empty("该类别暂无相关 ETF", cx).into_any_element()
                }
                Ok(rows) => {
                    let rows = rows.clone();
                    let columns = match category {
                        EtfCategory::Holding => ["基金", "代码", "持仓占比", "报告日期"],
                        _ => ["基金", "代码", "杠杆倍数", "市场"],
                    };
                    let list_id = SharedString::from(format!(
                        "etfs-{}-{}",
                        store.selected_symbol(),
                        category.label()
                    ));
                    v_flex()
                        .debug_selector(|| "stock-related-etfs".into())
                        .flex_1()
                        .min_h_0()
                        .child(
                            detail_row(columns.map(SharedString::from), true, cx).flex_shrink_0(),
                        )
                        .child(
                            uniform_list(list_id, rows.len(), move |range, _, cx| {
                                range
                                    .map(|index| etf_row(index, &rows[index], category, cx))
                                    .collect()
                            })
                            .flex_1()
                            .min_h_0(),
                        )
                        .into_any_element()
                }
                Err(error) => self.research_error("相关 ETF 加载失败", error, cx),
            },
            cx,
        );
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .px_3()
                    .gap_3()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("相关 ETF"),
                    )
                    .child(
                        TabBar::new("related-etf-categories")
                            .pill()
                            .xsmall()
                            .selected_index(category as usize)
                            .children(EtfCategory::ALL.map(|category| {
                                Tab::new()
                                    .label(category.label())
                                    .aria_label(category.label())
                            }))
                            .on_click(cx.listener(|this, &index, _, cx| {
                                if let Some(&category) = EtfCategory::ALL.get(index) {
                                    this.etf_category = category;
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .child(content)
            .into_any_element()
    }

    pub(super) fn render_profile(&self, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        self.render_stock_detail(
            store.company_profile(),
            |result| match result {
                Ok(profile) => profile_content(
                    profile,
                    self.show_full_profile,
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.show_full_profile = !this.show_full_profile;
                        cx.notify();
                    }),
                    |message, error| self.research_error(message, error, cx),
                    cx,
                ),
                Err(error) => self.research_error("公司简况加载失败", error, cx),
            },
            cx,
        )
    }

    pub(super) fn research_error(
        &self,
        message: &'static str,
        error: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        data_empty(message, cx)
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(error.to_owned()),
            )
            .child(
                Button::new(message)
                    .xsmall()
                    .outline()
                    .label("重试")
                    .on_click(cx.listener(|this, _, _, cx| this.load_stock_detail(true, cx))),
            )
            .into_any_element()
    }

}

pub(in crate::panels) fn profile_content(
    profile: &StockProfile,
    expanded: bool,
    sidebar: bool,
    toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    render_error: impl Fn(&'static str, &str) -> AnyElement,
    cx: &App,
) -> AnyElement {
    let company = &profile.company;
    const INTRO_PREVIEW: usize = 120;

    let description = company.description();
    let industry = company.industry_name();
    let long_intro = description
        .as_ref()
        .is_some_and(|text| text.chars().nth(INTRO_PREVIEW).is_some());
    let has_contact_details = company.contact_details().next().is_some();
    let no_company_data =
        company.facts().next().is_none() && description.is_none() && !has_contact_details;
    let overview = v_flex()
        .p_3()
        .gap_2()
        .child(
            h_flex()
                .justify_between()
                .child(section_title(if sidebar { "概况" } else { "公司简况" }))
                .when(long_intro || has_contact_details, |heading| {
                    heading.child(
                        Button::new("stock-profile-more")
                            .xsmall()
                            .ghost()
                            .label(if expanded {
                                "收起资料"
                            } else {
                                "展开资料"
                            })
                            .on_click(toggle),
                    )
                }),
        )
        .when_some(description, |section, description| {
            let description = if long_intro && !expanded {
                SharedString::from(
                    description.chars().take(INTRO_PREVIEW).collect::<String>() + "…",
                )
            } else {
                description
            };
            section.child(
                div()
                    .debug_selector(|| "stock-company-intro".into())
                    .text_sm()
                    .whitespace_normal()
                    .child(description),
            )
        })
        .child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .items_start()
                .children(company.facts().map(|(label, value)| {
                    company_fact(label, value, cx)
                        .min_w(px(if sidebar { 145. } else { 220. }))
                        .flex_basis(relative(0.48))
                        .flex_grow(1.)
                })),
        )
        .when(expanded, |section| {
            section.children(
                company
                    .contact_details()
                    .map(|(label, value)| company_fact(label, value, cx)),
            )
        })
        .when(no_company_data, |section| {
            section.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("暂无公司资料"),
            )
        });
    let overview = overview.when_some(profile.overview_error.as_deref(), |overview, error| {
        overview.child(render_error("部分公司资料加载失败", error))
    });
    let distribution = match &profile.distribution {
        Some(Ok(data)) => {
            let (up, down) = data.totals();
            let number = |value: u64| SharedString::from(value.to_string());
            let bands = ["0–3%", "3–5%", "5–7%", "7% 以上"];
            v_flex()
                .debug_selector(|| "stock-industry-distribution".into())
                .child(
                    div()
                        .id("industry-breadth")
                        .role(Role::Label)
                        .aria_label(format!(
                            "上涨 {up} 家，平盘 {} 家，下跌 {down} 家",
                            data.flat
                        ))
                        .px_4()
                        .py_1()
                        .text_sm()
                        .child(format!("上涨 {up} · 平盘 {} · 下跌 {down}", data.flat)),
                )
                .child(detail_row(
                    ["涨跌幅区间", "下跌家数", "上涨家数"].map(SharedString::from),
                    true,
                    cx,
                ))
                .children(bands.into_iter().enumerate().map(|(index, band)| {
                    detail_row(
                        [
                            band.into(),
                            number(data.falls[index]),
                            number(data.rises[index]),
                        ],
                        false,
                        cx,
                    )
                }))
                .into_any_element()
        }
        Some(Err(error)) => render_error("行业涨跌分布加载失败", error),
        None => div()
            .px_4()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child("暂无行业涨跌分布")
            .into_any_element(),
    };
    let ranking = match &profile.ranking {
        Ok(ranking) if !ranking.indicators.is_empty() => {
            let currency = ranking
                .currency
                .as_deref()
                .filter(|value| !value.is_empty());
            v_flex()
                .debug_selector(|| "stock-industry-ranking".into())
                .child(detail_row(
                    ["指标".into(), "数值".into(), "排名".into()],
                    true,
                    cx,
                ))
                .children(ranking.indicators.iter().filter_map(|indicator| {
                    let name = indicator.name.as_deref().filter(|name| !name.is_empty())?;
                    let rank = indicator.ranking.filter(|rank| *rank > 0).map(|rank| {
                        ranking.total.filter(|total| *total >= rank).map_or_else(
                            || rank.to_string(),
                            |total| format!("{rank} / {total}"),
                        )
                    });
                    let value = indicator
                        .value
                        .as_deref()
                        .filter(|value| !value.trim().is_empty())
                        .map(|value| match indicator.unit.as_deref() {
                                Some("%") => value.trim_end_matches('%').parse::<f64>()
                                    .map_or_else(|_| value.to_owned(), |rate| format!("{rate:.2}%")),
                            _ if matches!(
                                indicator.code.as_deref(),
                                Some("operating_revenue" | "net_profit")
                            ) =>
                            {
                                let formatted = value
                                    .parse::<f64>()
                                    .ok()
                                    .filter(|number| number.is_finite())
                                    .map_or_else(|| value.to_owned(), format_compact_cn);
                                currency.map_or(formatted.clone(), |currency| {
                                    format!("{formatted} {currency}")
                                })
                            }
                            _ => value.to_owned(),
                        });
                    Some(detail_row(
                        [name.into(), display(value), display(rank)],
                        false,
                        cx,
                    ))
                }))
                .into_any_element()
        }
        Ok(_) => div()
            .px_4()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child("暂无行业排名")
            .into_any_element(),
        Err(error) => render_error("行业排名加载失败", error),
    };

    v_flex()
        .debug_selector(|| "stock-quote-facts".into())
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scrollbar()
        .child(overview)
        .child(
            v_flex()
                .py_3()
                .gap_2()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(div().px_4().child(section_title(if sidebar { "行业" } else { "所属行业" })))
                .when_some(industry, |section, name| {
                    section.child(div().px_4().text_sm().child(name))
                })
                .child(distribution),
        )
        .child(
            v_flex()
                .py_3()
                .gap_2()
                .child(div().px_4().child(section_title("行业内排名")))
                .child(ranking),
        )
        .into_any_element()
}

pub(in crate::panels) fn financial_content(data: &FinancialConsensus, forecast: bool, cx: &App) -> AnyElement {
    let rows: Vec<_> = data
        .list
        .iter()
        .filter_map(|row| {
            let revenue = row.value(FinancialMetricKey::Revenue, forecast);
            let income = row.value(FinancialMetricKey::NetIncome, forecast);
            let eps = row.value(FinancialMetricKey::Eps, forecast);
            if revenue.is_none() && income.is_none() && eps.is_none() {
                return None;
            }
            let money = |value: Option<f64>| {
                value.map_or_else(
                    || "—".to_owned(),
                    |value| {
                        if value.abs() < 1e4 {
                            format!("{value:.2}")
                        } else {
                            format_compact_cn(value)
                        }
                    },
                )
            };
            Some(detail_row(
                [
                    row.period_text.clone().into(),
                    money(revenue).into(),
                    money(income).into(),
                    eps.map_or_else(|| "—".to_owned(), |value| format!("{value:.2}"))
                        .into(),
                ],
                false,
                cx,
            ))
        })
        .collect();
    if rows.is_empty() {
        return data_empty(
            if forecast {
                "暂无共识预期"
            } else {
                "暂无历史财报"
            },
            cx,
        )
        .into_any_element();
    }
    let (revenue, income, eps) = if forecast {
        ("营收预期", "净利润预期", "每股收益预期")
    } else {
        ("营收", "净利润", "每股收益")
    };
    div()
        .flex_1()
        .min_h_0()
        .id("stock-financial-rows")
        .debug_selector(|| "stock-financial-rows".into())
        .overflow_y_scrollbar()
        .when(!data.currency.is_empty(), |view| {
            view.child(
                div()
                    .px_4()
                    .pt_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("币种 {}", data.currency)),
            )
        })
        .child(detail_row(
            ["财报期", revenue, income, eps].map(SharedString::from),
            true,
            cx,
        ))
        .children(rows)
        .into_any_element()
}

fn company_fact(label: &'static str, value: SharedString, cx: &App) -> Div {
    h_flex()
        .items_baseline()
        .gap_3()
        .text_xs()
        .child(
            div()
                .flex_shrink_0()
                .w_16()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(div().flex_1().min_w_0().whitespace_normal().child(value))
}

fn section_title(title: &'static str) -> impl IntoElement {
    div()
        .id(title)
        .role(Role::Heading)
        .aria_label(title)
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(title)
}

fn display(value: Option<String>) -> SharedString {
    value.map_or_else(|| "—".into(), SharedString::from)
}

fn etf_row(index: usize, row: &RelatedEtf, category: EtfCategory, cx: &App) -> Stateful<Div> {
    let (metric, note) = match category {
        EtfCategory::Holding => (
            row.position_ratio
                .as_deref()
                .filter(|value| !value.is_empty())
                .map(|value| format!("{value}%")),
            row.report_date.clone(),
        ),
        _ => (
            row.leverage_ratio
                .as_deref()
                .filter(|value| !value.is_empty())
                .map(|value| format!("{value}×")),
            row.market.clone(),
        ),
    };
    let metric = display(metric);
    let note = note.unwrap_or_else(|| "—".into());
    let label = format!("{} {}，{}，{}", row.code, row.name, metric, note);
    detail_row(
        [row.name.clone(), row.code.clone(), metric, note],
        false,
        cx,
    )
    .debug_selector(|| "stock-related-etf-row".into())
    .id(("related-etf", index))
    .role(Role::ListItem)
    .aria_label(label)
}
