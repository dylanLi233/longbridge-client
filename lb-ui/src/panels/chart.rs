use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    chart::{AreaChart, BarChart, CandlestickChart},
    dock::{Panel, PanelControl},
    h_flex,
    scroll::ScrollableElement as _,
    tab::{Tab, TabBar},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use lb_contract::Candle;
use serde_json::Value;

use crate::{
    pages::{data_empty, data_login, market::{index_session_points, timeline_y_domain}},
    prefs::{
        ALL_PERIODS, brand_accent, change_color, format_candle_time, format_change_percent,
        format_compact_cn, format_signed_change, market_badge, parse_change_percent, period_label,
        trade_status_label, up_down_colors,
    },
    store::{
        FinancialMetricKey, FinancialPeriod, IndexTimeline, QuoteStoreEntity, QuoteStoreUiEvent,
        RemoteData, Shareholders, StockWiki,
    },
};

mod options;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StockDetailTab {
    #[default]
    Chart,
    Etf,
    Financials,
    Forecast,
    Valuation,
    Shareholders,
    Options,
    Profile,
}

impl StockDetailTab {
    fn label(self) -> &'static str {
        match self {
            StockDetailTab::Chart => "图表",
            StockDetailTab::Etf => "ETF",
            StockDetailTab::Financials => "财务",
            StockDetailTab::Forecast => "预测",
            StockDetailTab::Valuation => "估值",
            StockDetailTab::Shareholders => "股东",
            StockDetailTab::Options => "期权",
            StockDetailTab::Profile => "简况",
        }
    }

    fn unavailable(self) -> &'static str {
        match self {
            Self::Chart => "K 线行情暂不可用",
            Self::Etf => "ETF 数据暂不可用",
            Self::Financials => "财务数据暂不可用",
            Self::Forecast => "盈利预测暂不可用",
            Self::Valuation => "估值数据暂不可用",
            Self::Shareholders => "股东数据暂不可用",
            Self::Options => "期权行情暂不可用",
            Self::Profile => "证券简况暂不可用",
        }
    }
}

#[derive(Clone)]
struct ChartBar {
    label: SharedString,
    candle: Candle,
}

pub struct ChartPanel {
    store: Entity<QuoteStoreEntity>,
    active_tab: StockDetailTab,
    financial_period: FinancialPeriod,
    show_option_activity: bool,
    show_quote_header: bool,
    intraday: bool,
    timeline_symbol: String,
    timeline_quote_minute: Option<i64>,
    timeline: Option<Result<Option<IndexTimeline>, String>>,
    timeline_task: Option<Task<()>>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for ChartPanel {}

impl Focusable for ChartPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl gpui_kit::base::dock::Panel for ChartPanel {
    fn panel_name(&self) -> &'static str {
        "chart-hub"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

fn chart_ticker(symbol: &str) -> &str {
    let code = symbol.rsplit('/').next().unwrap_or(symbol);
    match code.rsplit_once('.') {
        Some((ticker, "US" | "HK" | "SH" | "SZ" | "SG")) => ticker,
        _ => code,
    }
}

fn etf_value(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        let value = value.get(*key)?;
        match value {
            Value::String(text) if !text.trim().is_empty() => Some(text.clone()),
            Value::Number(number) if number.as_f64().is_some_and(|value| value != 0.0) => {
                Some(number.to_string())
            }
            Value::Bool(true) => Some("是".into()),
            _ => None,
        }
    })
}

fn etf_row_name(row: &Value, index: usize) -> String {
    etf_value(
        row,
        &[
            "name",
            "security_name",
            "stock_name",
            "fund_name",
            "symbol",
            "counter_id",
        ],
    )
    .unwrap_or_else(|| format!("成分 {index}"))
}

fn etf_row_weight(row: &Value) -> String {
    etf_value(
        row,
        &["weight", "ratio", "percentage", "proportion", "weight_percent"],
    )
    .unwrap_or_else(|| "—".into())
}

fn etf_section_header(title: &str, cx: &Context<ChartPanel>) -> Div {
    div()
        .w_full()
        .px_3()
        .pt_2()
        .pb_1()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(title.to_owned())
}

fn etf_kv_row(label: &str, value: String, cx: &Context<ChartPanel>) -> Div {
    h_flex()
        .w_full()
        .px_3()
        .py_0p5()
        .justify_between()
        .text_xs()
        .child(div().text_color(cx.theme().muted_foreground).child(label.to_owned()))
        .child(div().text_color(cx.theme().foreground).child(value))
}

fn render_etf_data(wiki: &StockWiki, cx: &Context<ChartPanel>) -> AnyElement {
    let Some(etf) = wiki.etf.as_ref() else {
        return data_empty("该标的暂无 ETF 数据", cx).into_any_element();
    };

    let mut sections = Vec::new();
    let info_rows: &[(&str, &[&str])] = &[
        (
            "基金规模",
            &["scale_txt_value", "scale_description", "fund_size"],
        ),
        (
            "投资风格",
            &["invest_style_description", "style_txt_value"],
        ),
        ("评级", &["rating", "rating_date"]),
    ];
    let mut info_section = v_flex().w_full().border_b_1().border_color(cx.theme().border);
    let mut info_count = 0;
    for (label, keys) in info_rows {
        if let Some(value) = etf_value(&etf.info, keys) {
            info_section = info_section.child(etf_kv_row(label, value, cx));
            info_count += 1;
        }
    }
    if info_count > 0 {
        sections.push(
            info_section
                .child(etf_section_header("ETF 概览", cx))
                .into_any_element(),
        );
    }

    if !etf.allocation.is_empty() {
        let mut allocation = v_flex().w_full().border_b_1().border_color(cx.theme().border);
        allocation = allocation.child(etf_section_header("资产配置", cx));
        for (index, row) in etf.allocation.iter().take(12).enumerate() {
            allocation = allocation.child(etf_kv_row(
                &etf_row_name(row, index + 1),
                etf_row_weight(row),
                cx,
            ));
        }
        sections.push(allocation.into_any_element());
    }

    if !wiki.dividends.is_empty() {
        let mut dividends = v_flex().w_full().border_b_1().border_color(cx.theme().border);
        dividends = dividends.child(etf_section_header("分红记录", cx));
        for row in wiki.dividends.iter().take(8) {
            let label = row.ex_date.as_deref().unwrap_or("—");
            let value = row.desc.as_deref().unwrap_or("—").to_owned();
            dividends = dividends.child(etf_kv_row(label, value, cx));
        }
        sections.push(dividends.into_any_element());
    }

    if sections.is_empty() {
        return data_empty("该标的暂无 ETF 数据", cx).into_any_element();
    }

    v_flex()
        .debug_selector(|| "stock-etf-data".into())
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scrollbar()
        .children(sections)
        .into_any_element()
}

impl Panel for ChartPanel {
    fn tab_name(&self, cx: &App) -> Option<SharedString> {
        let ticker = chart_ticker(self.store.read(cx).selected_symbol());
        Some(if ticker.is_empty() { "图表" } else { ticker }.to_owned().into())
    }

    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let ticker = self.tab_name(cx).unwrap_or_else(|| "图表".into());
        let compact_quote = store.selected_quote().filter(|quote| {
            !self.show_quote_header && !quote.last_done.is_empty()
        });
        h_flex()
            .min_w_0()
            .gap_2()
            .child(ticker)
            .when_some(compact_quote, |title, quote| {
                let color = change_color(parse_change_percent(&quote.change_percent), &quote.symbol, cx);
                let value = if quote.change_percent.trim().is_empty() {
                    quote.last_done.clone()
                } else {
                    format!("{} ({})", quote.last_done, format_change_percent(&quote.change_percent))
                };
                title.child(
                    div()
                        .debug_selector(|| "stock-chart-title-price".into())
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(color)
                        .child(value),
                )
            })
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Toolbar)
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl ChartPanel {
    pub fn new(
        store: Entity<QuoteStoreEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let sub_store = cx.subscribe_in(
            &store,
            window,
            |this, _, ev: &QuoteStoreUiEvent, _, cx| match ev {
                QuoteStoreUiEvent::SelectionChanged | QuoteStoreUiEvent::SessionChanged => {
                    if matches!(ev, QuoteStoreUiEvent::SessionChanged)
                        || this.timeline_symbol != this.store.read(cx).selected_symbol()
                    {
                        this.timeline_symbol.clear();
                        this.timeline_quote_minute = None;
                        this.timeline = None;
                        this.timeline_task = None;
                    }
                    this.load_stock_detail(false, cx);
                    cx.notify();
                }
                QuoteStoreUiEvent::QuotesUpdated => {
                    if !this.timeline_symbol.is_empty() && this.intraday && this.active_tab == StockDetailTab::Chart {
                        this.load_timeline(false, cx);
                    }
                    cx.notify();
                }
                QuoteStoreUiEvent::StockDetailsChanged
                | QuoteStoreUiEvent::SidePanelsChanged
                | QuoteStoreUiEvent::CandlesUpdated => {
                    cx.notify();
                }
                _ => {}
            },
        );
        Self {
            store,
            active_tab: StockDetailTab::Chart,
            financial_period: FinancialPeriod::default(),
            show_option_activity: false,
            show_quote_header: true,
            intraday: true,
            timeline_symbol: String::new(),
            timeline_quote_minute: None,
            timeline: None,
            timeline_task: None,
            focus_handle,
            _subscriptions: vec![sub_store],
        }
    }

    pub(crate) fn show_quote_header(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.show_quote_header != show {
            self.show_quote_header = show;
            cx.notify();
        }
    }

    pub fn set_active_tab(&mut self, tab: StockDetailTab, cx: &mut Context<Self>) {
        if self.active_tab != tab {
            self.active_tab = tab;
            self.load_stock_detail(false, cx);
            cx.notify();
        }
    }

    fn load_stock_detail(&self, retry: bool, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        if !store.logged_in() {
            return;
        }
        let period = self.financial_period;
        match self.active_tab {
            StockDetailTab::Options => self.store.update(cx, QuoteStoreEntity::load_options),
            StockDetailTab::Etf
            | StockDetailTab::Financials
            | StockDetailTab::Forecast
            | StockDetailTab::Shareholders
            | StockDetailTab::Valuation
            | StockDetailTab::Profile
                if store.selected_symbol().starts_with("IX/") => {}
            StockDetailTab::Etf if retry || matches!(store.wiki(), RemoteData::Idle) => {
                self.store.update(cx, QuoteStoreEntity::load_wiki);
            }
            StockDetailTab::Valuation | StockDetailTab::Profile => {
                let load_intro = self.active_tab == StockDetailTab::Profile
                    && matches!(store.financial_hub(), RemoteData::Idle | RemoteData::LoginRequired);
                self.store.update(cx, |store, cx| {
                    store.load_stock_quote_detail(retry, cx);
                    if load_intro {
                        store.load_financial_hub(cx);
                    }
                });
            }
            StockDetailTab::Shareholders
                if retry || matches!(store.shareholders(), RemoteData::Idle) =>
            {
                self.store.update(cx, QuoteStoreEntity::load_shareholders);
            }
            StockDetailTab::Financials | StockDetailTab::Forecast
                if retry || matches!(store.financial_consensus(period), RemoteData::Idle) =>
            {
                self.store
                    .update(cx, |store, cx| store.load_financial_consensus(period, cx));
            }
            _ => {}
        }
    }

    fn render_stock_detail<T>(
        &self,
        state: &RemoteData<T>,
        render: impl FnOnce(&T) -> AnyElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        match state {
            RemoteData::Idle | RemoteData::Loading => {
                data_empty("正在加载…", cx).into_any_element()
            }
            RemoteData::LoginRequired => data_login(cx).into_any_element(),
            RemoteData::Failed => data_empty(self.active_tab.unavailable(), cx)
                .child(
                    Button::new("stock-detail-retry")
                        .xsmall()
                        .outline()
                        .label("重试")
                        .on_click(cx.listener(|this, _, _, cx| this.load_stock_detail(true, cx))),
                )
                .into_any_element(),
            RemoteData::Ready(data) => render(data),
        }
    }

    fn render_financials(&self, forecast: bool, cx: &mut Context<Self>) -> Div {
        let store = self.store.read(cx);
        let selected = self.financial_period;
        let state = store.financial_consensus(selected);
        let periods = state.value().or_else(|| {
            FinancialPeriod::ALL
                .iter()
                .find_map(|period| store.financial_consensus(*period).value())
        });
        let periods = periods.map_or(FinancialPeriod::ALL.as_slice(), |data| {
            if data.opt_periods.is_empty() {
                &FinancialPeriod::ALL
            } else {
                &data.opt_periods
            }
        });
        let controls = h_flex()
            .gap_1()
            .px_4()
            .py_1p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .children(periods.iter().copied().map(|period| {
                Button::new(period.code())
                    .xsmall()
                    .when(period == selected, |button| button.primary())
                    .when(period != selected, |button| button.ghost())
                    .label(period.label())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.financial_period = period;
                        this.load_stock_detail(false, cx);
                        cx.notify();
                    }))
            }));

        let content = self.render_stock_detail(
            state,
            |data| {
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
            },
            cx,
        );

        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(controls)
            .child(content)
    }

    fn render_shareholders(&self, cx: &Context<Self>) -> AnyElement {
        let state = self.store.read(cx).shareholders();
        self.render_stock_detail(state, |data| render_shareholder_rows(data, cx), cx)
    }

    fn render_etf(&self, cx: &Context<Self>) -> AnyElement {
        let state = self.store.read(cx).wiki_snapshot();
        self.render_stock_detail(&state, |wiki| render_etf_data(wiki, cx), cx)
    }

    fn render_quote_facts(&self, tab: StockDetailTab, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        self.render_stock_detail(store.stock_quote_detail(), |result| {
            let detail = match result {
                Ok(detail) => detail,
                Err(error) => return data_empty(tab.unavailable(), cx)
                    .child(div().text_xs().text_color(cx.theme().danger).child(error.clone()))
                    .child(Button::new("stock-facts-retry").xsmall().outline().label("重试")
                        .on_click(cx.listener(|this, _, _, cx| this.load_stock_detail(true, cx))))
                    .into_any_element(),
            };
            let fields: Vec<(&str, String)> = match tab {
                StockDetailTab::Valuation => {
                    let price = store.selected_quote().map(|quote| quote.last_done.as_str())
                        .or(detail.last_done.as_deref())
                        .and_then(|price| price.parse::<f64>().ok())
                        .filter(|price| price.is_finite() && *price > 0.);
                    detail.metrics(price).into_iter().filter_map(|(name, value)| {
                        let value = value?;
                        let value = match name {
                            "总市值" | "流通市值" => format_compact_cn(value),
                            "市盈率 (TTM)" | "市净率" => format!("{value:.2}"),
                            "股息率" => format!("{value:.2}%"),
                            _ => return None,
                        };
                        Some((name, value))
                    }).collect()
                }
                _ => [
                    ("证券名称", store.selected_quote().map(|quote| quote.name.as_str())),
                    ("证券代码", Some(chart_ticker(store.selected_symbol()))),
                    ("交易所", detail.exchange.as_deref()),
                    ("交易币种", detail.currency.as_deref()),
                ].into_iter().filter_map(|(label, value)| {
                    value.filter(|value| !value.is_empty()).map(|value| (label, value.to_owned()))
                }).collect(),
            };
            if fields.is_empty() {
                return data_empty(tab.unavailable(), cx).into_any_element();
            }
            let intro = (tab == StockDetailTab::Profile)
                .then(|| store.financial_hub().value()?.panorama.as_ref()?.intro())
                .flatten()
                .filter(|text| !text.trim().is_empty());
            v_flex()
                .debug_selector(|| "stock-quote-facts".into())
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_4()
                .gap_2()
                .children(fields.into_iter().map(|(label, value)| {
                    metric_kv(label, value, cx.theme().mono_font_family.clone(), cx)
                }))
                .when_some(intro, |facts, text| {
                    facts.child(
                        v_flex().gap_2().pt_2()
                            .debug_selector(|| "stock-company-intro".into())
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("公司简介"))
                            .child(div().text_sm().whitespace_normal().child(text.to_owned())),
                    )
                })
                .into_any_element()
        }, cx)
    }

    fn render_detail_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        const TABS: &[StockDetailTab] = &[
            StockDetailTab::Chart,
            StockDetailTab::Options,
            StockDetailTab::Etf,
            StockDetailTab::Financials,
            StockDetailTab::Forecast,
            StockDetailTab::Valuation,
            StockDetailTab::Shareholders,
            StockDetailTab::Profile,
        ];
        let selected = TABS.iter().position(|tab| *tab == self.active_tab).unwrap_or(0);
        TabBar::new("stock-detail-tabs")
            .pill()
            .xsmall()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .menu(true)
            .selected_index(selected)
            .children(TABS.iter().map(|tab| Tab::new().label(tab.label()).aria_label(tab.label())))
            .on_click(cx.listener(|this, &index, _, cx| {
                this.set_active_tab(TABS[index], cx);
            }))
    }

    fn render_quote_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let symbol = store.selected_symbol().to_string();
        let quote = store.selected_quote().cloned();
        let mono = cx.theme().mono_font_family.clone();

        let Some(q) = quote else {
            return h_flex()
                .debug_selector(|| "stock-chart-quote-header".into())
                .w_full()
                .px_4()
                .py_3()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(if store.logged_in() {
                            format!("{symbol} 行情暂不可用")
                        } else {
                            symbol
                        }),
                )
                .into_any_element();
        };

        let chg_pct = parse_change_percent(&q.change_percent);
        let price_color = change_color(chg_pct, &q.symbol, cx);
        let status_text = store.stock_quote_detail().value()
            .and_then(|result| result.as_deref().ok())
            .and_then(|detail| detail.status_desc.as_ref())
            .map(|status| status.status_desc.as_str())
            .filter(|status| !status.is_empty())
            .unwrap_or_else(|| trade_status_label(q.trade_status))
            .to_owned();
        v_flex()
            .debug_selector(|| "stock-chart-quote-header".into())
            .w_full()
            .px_4()
            .py_2p5()
            .gap_1p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                // 最新价、涨跌与交易状态
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .flex_wrap()
                    .gap_x_3()
                    .gap_y_1()
                    .child(
                        h_flex()
                            .min_w_0()
                            .items_baseline()
                            .flex_wrap()
                            .gap_x_2()
                            .gap_y_1()
                            .child(
                                div()
                                    .min_w_0()
                                    .max_w_full()
                                    .truncate()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().foreground)
                                    .child(q.name.clone()),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(cx.theme().radius)
                                    .bg(cx.theme().muted)
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(market_badge(&q.symbol)),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_family(mono.clone())
                                    .text_color(cx.theme().muted_foreground)
                                    .child(q.symbol.clone()),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .items_baseline()
                                    .gap_2()
                                    .font_family(mono.clone())
                                    .text_color(price_color)
                                    .child(div().text_2xl().font_weight(FontWeight::BOLD).child(q.last_done.clone()))
                                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(format!(
                                        "{}  {}",
                                        format_signed_change(&q.change),
                                        format_change_percent(&q.change_percent)
                                    ))),
                            ),
                    )
                    .child(
                        h_flex().items_center().gap_1p5().child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded(cx.theme().radius)
                                .bg(cx.theme().secondary)
                                .text_xs()
                                .text_color(cx.theme().secondary_foreground)
                                .child(status_text),
                        ),
                    ),
            )
            .child(
                // 今开 / 昨收 / 最高 / 最低 / 成交量 / 成交额
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        h_flex()
                            .gap_4()
                            .flex_wrap()
                            .child(metric_kv("今开", q.open, mono.clone(), cx))
                            .child(metric_kv("昨收", q.prev_close, mono.clone(), cx))
                            .child(metric_kv("最高", q.high, mono.clone(), cx))
                            .child(metric_kv("最低", q.low, mono.clone(), cx))
                            .child(metric_kv(
                                "成交量",
                                format_compact_cn(q.volume as f64),
                                mono.clone(),
                                cx,
                            ))
                            .child(metric_kv(
                                "成交额",
                                format_compact_cn(q.turnover),
                                mono.clone(),
                                cx,
                            )),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn intraday_loaded(&self) -> bool {
        matches!(&self.timeline, Some(Ok(Some(data))) if !data.points.is_empty())
    }

    fn load_timeline(&mut self, retry: bool, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let symbol = store.selected_symbol().to_owned();
        if !store.logged_in() || symbol.is_empty() || self.timeline_task.is_some() {
            return;
        }
        let quote_minute = store.selected_quote().map(|quote| quote.timestamp)
            .filter(|timestamp| *timestamp > 0)
            .map(|timestamp| timestamp / if timestamp >= 100_000_000_000 { 60_000 } else { 60 });
        if !retry && self.timeline_symbol == symbol
            && !quote_minute.is_some_and(|minute| Some(minute) > self.timeline_quote_minute)
        {
            return;
        }
        self.timeline_symbol = symbol.clone();
        self.timeline_quote_minute = quote_minute;
        match store.request_stock_timeline(symbol.clone()) {
            Ok(receiver) => {
                self.timeline_task = Some(cx.spawn(async move |view, cx| {
                    let result = receiver.await.unwrap_or_else(|_| Err("行情连接已断开".into()));
                    let _ = view.update(cx, |this, cx| {
                        this.timeline_task = None;
                        if this.store.read(cx).selected_symbol() == symbol {
                            this.timeline = Some(result);
                            cx.notify();
                        }
                    });
                }));
            }
            Err(error) => self.timeline = Some(Err(error.to_owned())),
        }
        cx.notify();
    }

    fn render_intraday(&self, symbol: &str, cx: &mut Context<Self>) -> AnyElement {
        if self.timeline_symbol != symbol {
            let panel = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = panel.update(cx, |panel, cx| panel.load_timeline(false, cx));
            });
        }
        let data = match &self.timeline {
            Some(Ok(Some(data))) if data.symbol == symbol => data,
            Some(Err(error)) => return data_empty("盘中分时加载失败", cx)
                .child(div().text_xs().text_color(cx.theme().danger).child(error.clone()))
                .child(Button::new("stock-intraday-retry").xsmall().outline().label("重试")
                    .on_click(cx.listener(|this, _, _, cx| this.load_timeline(true, cx))))
                .into_any_element(),
            Some(Ok(_)) => return data_empty("暂无盘中分时", cx)
                .child(Button::new("stock-intraday-retry").xsmall().outline().label("刷新")
                    .on_click(cx.listener(|this, _, _, cx| this.load_timeline(true, cx))))
                .into_any_element(),
            None => return data_empty("正在加载盘中分时…", cx).into_any_element(),
        };
        let counter = lb_client::desktop_counter_id(symbol);
        let (points, _) = index_session_points(&counter, &data.points, &[]);
        let Some((min, max)) = timeline_y_domain(&points, data.prev_close) else {
            return data_empty("暂无盘中分时", cx).into_any_element();
        };
        let color = brand_accent(cx);
        let zone = match counter.split('/').nth(1) {
            Some("US") => "America/New_York",
            Some("SG") => "Asia/Singapore",
            _ => "Asia/Shanghai",
        };
        let zone = jiff::tz::TimeZone::get(zone).ok();
        let chart = AreaChart::new(points)
            .id("stock-intraday-area")
            .appear_key(symbol)
            .x(move |point| {
                let time = jiff::Timestamp::from_millisecond(point.timestamp_ms).ok();
                zone.as_ref().zip(time).map_or_else(
                    || crate::prefs::format_hms(point.timestamp_ms / 1_000),
                    |(zone, time)| zone.to_datetime(time).time().strftime("%H:%M").to_string(),
                )
            })
            .x_position(|point| point.position)
            .y(|point| point.value)
            .linear()
            .stroke(color)
            .fill(color.opacity(0.13))
            .y_domain(min, max)
            .y_axis(true)
            .y_tick_format(|price| format!("{price:.3}"))
            .x_axis(false)
            .grid_columns(4)
            .tooltip_value(|_, _, price| format!("{price:.3}").into())
            .when_some(data.prev_close, |chart, close| chart.reference_line(close));
        div().debug_selector(|| "stock-intraday-chart".into()).flex_1().min_h_0().w_full().px_3().py_2()
            .child(chart).into_any_element()
    }

    fn render_period_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_period = self.store.read(cx).selected_period();

        h_flex()
            .id("stock-period-bar")
            .w_full()
            .px_4()
            .py_1p5()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .overflow_x_scroll()
            .child(Button::new("period-intraday").xsmall().flex_shrink_0()
                .when(self.intraday, |button| button.primary())
                .when(!self.intraday, |button| button.ghost())
                .label("盘中")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.intraday = true;
                    this.load_timeline(false, cx);
                    cx.notify();
                })))
            .children(ALL_PERIODS.iter().copied().map(|period| {
                let selected = !self.intraday && period == active_period;
                let id = ElementId::Name(SharedString::from(format!("period-{:?}", period)));
                Button::new(id)
                    .xsmall()
                    .flex_shrink_0()
                    .when(selected, |b| b.primary())
                    .when(!selected, |b| b.ghost())
                    .label(period_label(period))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.intraday = false;
                        this.store.update(cx, |store, cx| store.select_period(period, cx));
                        cx.notify();
                    }))
            }))
    }
}

fn render_shareholder_rows(data: &Shareholders, cx: &App) -> AnyElement {
    if data.major.is_empty() && data.summary.is_empty() {
        return data_empty("暂无股东数据", cx).into_any_element();
    }
    div()
        .flex_1()
        .min_h_0()
        .id("stock-shareholder-rows")
        .overflow_y_scrollbar()
        .when(!data.summary.is_empty(), |view| {
            view.child(h_flex().px_4().py_2().gap_3().flex_wrap().children(
                data.summary.iter().map(|category| {
                    metric_kv(
                        category.name.clone(),
                        category.display_percent.clone(),
                        cx.theme().mono_font_family.clone(),
                        cx,
                    )
                }),
            ))
        })
        .when(data.major.is_empty(), |view| {
            view.child(data_empty("暂无主要股东", cx))
        })
        .when(!data.major.is_empty(), |view| {
            view.child(detail_row(
                ["股东", "持股数", "占比", "持股变动"].map(SharedString::from),
                true,
                cx,
            ))
            .children(data.major.iter().map(|holder| {
                let shares = |value: &str| {
                    if value.is_empty() {
                        return "—".into();
                    }
                    SharedString::from(value.strip_suffix(".00").unwrap_or(value).to_owned())
                };
                detail_row(
                    [
                        holder.name.clone().into(),
                        shares(&holder.shares_held),
                        holder.percent_shares_held.clone().into(),
                        shares(&holder.shares_changed),
                    ],
                    false,
                    cx,
                )
            }))
        })
        .into_any_element()
}

fn detail_row(values: [SharedString; 4], header: bool, cx: &App) -> Div {
    h_flex()
        .w_full()
        .px_4()
        .py_1p5()
        .gap_2()
        .text_xs()
        .border_b_1()
        .border_color(cx.theme().border)
        .when(header, |row| row.text_color(cx.theme().muted_foreground))
        .children(values.into_iter().enumerate().map(|(column, value)| {
            div()
                .min_w_0()
                .when(column == 0, |cell| cell.flex_grow(1.).flex_basis(px(140.)))
                .when(column != 0, |cell| {
                    cell.flex_1().text_right().when(!header, |cell| {
                        cell.font_family(cx.theme().mono_font_family.clone())
                    })
                })
                .truncate()
                .child(value)
        }))
}

fn metric_kv(
    label: impl Into<SharedString>,
    value: String,
    mono: SharedString,
    cx: &App,
) -> impl IntoElement {
    h_flex()
        .gap_1()
        .items_baseline()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(label.into()),
        )
        .child(
            div()
                .text_xs()
                .font_family(mono)
                .font_weight(FontWeight::MEDIUM)
                .text_color(cx.theme().foreground)
                .child(value),
        )
}

impl Render for ChartPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let symbol = store.selected_symbol().to_string();
        let period = store.selected_period();
        let candles_opt = store.selected_candles();
        let logged_in = store.logged_in();
        let candles_loading = store.candles_loading();
        let (bullish, bearish) = up_down_colors(&symbol, cx);
        let appear_key = (symbol.clone(), period as u8);

        let bars: Vec<ChartBar> = candles_opt
            .as_ref()
            .map(|list| {
                list.iter()
                    .map(|c| ChartBar {
                        label: SharedString::from(format_candle_time(c.time, period)),
                        candle: *c,
                    })
                    .collect()
            })
            .unwrap_or_default();

        let tick_margin = bars.len().div_ceil(8).max(1);

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .when(self.show_quote_header, |panel| panel.child(self.render_quote_header(cx)))
            .child(self.render_detail_tabs(cx))
            .child(match self.active_tab {
                _ if !logged_in => data_login(cx).into_any_element(),
                StockDetailTab::Chart if self.intraday => v_flex()
                    .flex_1().min_h_0().w_full()
                    .child(self.render_period_bar(cx))
                    .child(self.render_intraday(&symbol, cx))
                    .into_any_element(),
                StockDetailTab::Chart => v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.render_period_bar(cx))
                    .child(if bars.is_empty() {
                        if candles_loading {
                            data_empty("正在加载 K 线…", cx).into_any_element()
                        } else if candles_opt.is_some() {
                            data_empty("暂无 K 线", cx).into_any_element()
                        } else {
                            data_empty(StockDetailTab::Chart.unavailable(), cx)
                                .child(
                                    Button::new("candles-retry")
                                        .xsmall()
                                        .outline()
                                        .label("重试")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.store.update(
                                                cx,
                                                QuoteStoreEntity::reload_selected_candles,
                                            );
                                        })),
                                )
                                .into_any_element()
                        }
                    } else {
                        let vol_bars = bars.clone();
                        let vol_bullish = bullish;
                        let vol_bearish = bearish;

                        v_flex()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .px_3()
                            .py_2()
                            .gap_2()
                            .child(
                                div().flex_1().min_h_0().w_full().child(
                                    CandlestickChart::new(bars)
                                        .id("main-kline-chart")
                                        .x(|b| b.label.clone())
                                        .open(|b| b.candle.open)
                                        .high(|b| b.candle.high)
                                        .low(|b| b.candle.low)
                                        .close(|b| b.candle.close)
                                        .bullish(bullish)
                                        .bearish(bearish)
                                        .tick_margin(tick_margin)
                                        .grid(true)
                                        .x_axis(true)
                                        .appear(true)
                                        .appear_key(appear_key)
                                        .tooltip_value(|_, _, val| {
                                            SharedString::from(format!("{val:.2}"))
                                        }),
                                ),
                            )
                            .child(
                                v_flex()
                                    .w_full()
                                    .h_32()
                                    .flex_shrink_0()
                                    .border_t_1()
                                    .border_color(cx.theme().border)
                                    .pt_1()
                                    .child(
                                        div()
                                            .px_1()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("成交量"),
                                    )
                                    .child(
                                        div().flex_1().min_h_0().w_full().child(
                                            BarChart::new(vol_bars)
                                                .id("main-volume-chart")
                                                .name("成交量")
                                                .band(|b| b.label.clone())
                                                .value(|b| b.candle.volume as f64)
                                                .fill(move |b, _, _, _| {
                                                    if b.candle.close >= b.candle.open {
                                                        vol_bullish.opacity(0.75)
                                                    } else {
                                                        vol_bearish.opacity(0.75)
                                                    }
                                                })
                                                .tick_margin(tick_margin)
                                                .grid(false)
                                                .appear(false)
                                                .tooltip_value(|_, val| {
                                                    SharedString::from(format_compact_cn(val))
                                                }),
                                        ),
                                    ),
                            )
                            .into_any_element()
                    })
                    .into_any_element(),
                StockDetailTab::Financials
                | StockDetailTab::Forecast
                | StockDetailTab::Etf
                | StockDetailTab::Shareholders
                | StockDetailTab::Valuation
                | StockDetailTab::Profile
                    if symbol.starts_with("IX/") =>
                {
                    data_empty("该指数没有公司数据", cx).into_any_element()
                }
                StockDetailTab::Financials => self.render_financials(false, cx).into_any_element(),
                StockDetailTab::Forecast => self.render_financials(true, cx).into_any_element(),
                StockDetailTab::Shareholders => self.render_shareholders(cx),
                StockDetailTab::Etf => self.render_etf(cx),
                StockDetailTab::Options => self.render_options(cx),
                tab @ (StockDetailTab::Valuation | StockDetailTab::Profile) => {
                    self.render_quote_facts(tab, cx)
                }
            })
    }
}
