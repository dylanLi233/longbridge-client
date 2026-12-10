use lb_client::{LbClient, desktop_counter_id};
use serde::Deserialize;

use super::{FinancialPeriod, live::session_error_detail};

#[derive(Clone, Copy, Debug, Default, Hash, Eq, PartialEq)]
pub(crate) enum FinanceTab {
    #[default]
    Earnings,
    Revenue,
    Rating,
    Indicators,
    Income,
    Balance,
    CashFlow,
    Returns,
}

impl FinanceTab {
    pub(crate) const ALL: [Self; 8] = [
        Self::Earnings,
        Self::Revenue,
        Self::Rating,
        Self::Indicators,
        Self::Income,
        Self::Balance,
        Self::CashFlow,
        Self::Returns,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Earnings => "财报",
            Self::Revenue => "收入细分",
            Self::Rating => "财务评分",
            Self::Indicators => "关键指标",
            Self::Income => "利润表",
            Self::Balance => "资产负债表",
            Self::CashFlow => "现金流量表",
            Self::Returns => "股东回报",
        }
    }

    pub(crate) fn uses_period(self) -> bool {
        !matches!(self, Self::Rating | Self::Returns)
    }

    pub(super) fn cache_period(self, period: FinancialPeriod) -> FinancialPeriod {
        if self.uses_period() {
            period
        } else {
            FinancialPeriod::default()
        }
    }

    fn statement_code(self) -> &'static str {
        match self {
            Self::Income => "IS",
            Self::Balance => "BS",
            Self::CashFlow => "CF",
            _ => unreachable!("a statement tab has a statement code"),
        }
    }
}

pub(crate) enum WatchlistFinance {
    Earnings(Box<Earnings>),
    Revenue(Revenue),
    Rating(Rating),
    Indicators(Indicators),
    Statement(Statement),
    Returns(Returns),
}

impl WatchlistFinance {
    pub(super) async fn load(
        client: &LbClient,
        symbol: &str,
        tab: FinanceTab,
        period: FinancialPeriod,
    ) -> Result<Self, String> {
        let counter = desktop_counter_id(symbol);
        let params = [("counter_id", counter.as_str()), ("report", period.code())];
        let response = match tab {
            FinanceTab::Earnings => {
                client
                    .get_raw("/v2/stock-info/latest-fin-view", &params)
                    .await
            }
            FinanceTab::Revenue => {
                client
                    .get_raw("/v3/stock-info/revenue-sankey", &params)
                    .await
            }
            FinanceTab::Rating => client.stock_info_security_ratings(&counter).await,
            FinanceTab::Indicators => {
                client
                    .get_raw(
                        "/v5/stock-info/financial-reports",
                        &[params[0], params[1], ("kind", "ALL")],
                    )
                    .await
            }
            FinanceTab::Income | FinanceTab::Balance | FinanceTab::CashFlow => {
                client
                    .get_raw(
                        "/v3/stock-info/statement",
                        &[params[0], params[1], ("kind", tab.statement_code())],
                    )
                    .await
            }
            FinanceTab::Returns => client.stock_info_shareholder_return(&counter).await,
        }
        .map_err(|error| session_error_detail(&error))?;
        if tab.uses_period()
            && let Some(report) = response.data.get("report").and_then(|value| value.as_str())
            && !report.is_empty()
            && report != period.code()
        {
            return Err("服务端返回了不同的财报周期".to_owned());
        }
        Self::decode(tab, response.data).map_err(|_| format!("{}响应格式无效", tab.label()))
    }

    pub(super) fn decode(tab: FinanceTab, value: serde_json::Value) -> serde_json::Result<Self> {
        fn decode<T: serde::de::DeserializeOwned>(
            value: serde_json::Value,
        ) -> serde_json::Result<T> {
            serde_json::from_value(value)
        }
        match tab {
            FinanceTab::Earnings => decode(value).map(Self::Earnings),
            FinanceTab::Revenue => decode(value).map(Self::Revenue),
            FinanceTab::Rating => decode(value).map(Self::Rating),
            FinanceTab::Indicators => decode(value).map(Self::Indicators),
            FinanceTab::Income | FinanceTab::Balance | FinanceTab::CashFlow => {
                decode(value).map(Self::Statement)
            }
            FinanceTab::Returns => decode(value).map(Self::Returns),
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct Earnings {
    pub(crate) report_title: Option<String>,
    pub(crate) report_desc: Option<String>,
    pub(crate) currency: Option<String>,
    pub(crate) fp_start: Option<String>,
    pub(crate) fp_end: Option<String>,
    #[serde(default)]
    pub(crate) opt_reports: Vec<String>,
    pub(crate) revenue: Option<Metric>,
    pub(crate) ebit: Option<Metric>,
    pub(crate) eps: Option<Metric>,
    pub(crate) upcoming: Option<Upcoming>,
}

#[derive(Deserialize)]
pub(crate) struct Metric {
    pub(crate) actual: Option<String>,
    pub(crate) est: Option<String>,
    pub(crate) value_vs: Option<String>,
    pub(crate) actual_yoy: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct Upcoming {
    pub(crate) rpt_date: Option<String>,
    pub(crate) est_revenue: Option<String>,
    pub(crate) est_ebit: Option<String>,
    pub(crate) est_eps: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct Revenue {
    pub(crate) list: Vec<RevenuePeriod>,
}

#[derive(Deserialize)]
pub(crate) struct RevenuePeriod {
    pub(crate) period: String,
    pub(crate) currency: String,
    pub(crate) nodes: Vec<RevenueNode>,
}

#[derive(Deserialize)]
pub(crate) struct RevenueNode {
    pub(crate) name: String,
    pub(crate) level: u8,
    pub(crate) show_value: String,
    pub(crate) yoy: String,
}

#[derive(Deserialize)]
pub(crate) struct Rating {
    pub(crate) multi_letter: Option<String>,
    pub(crate) multi_score: Option<String>,
    pub(crate) industry_rank: Option<u64>,
    pub(crate) industry_total: Option<u64>,
    pub(crate) industry_name: Option<String>,
    pub(crate) report_period_txt: Option<String>,
    #[serde(default)]
    pub(crate) ratings: Vec<RatingGroup>,
}

#[derive(Deserialize)]
pub(crate) struct RatingGroup {
    pub(crate) indicator: RatingValue,
    #[serde(default)]
    pub(crate) sub_indicators: Vec<RatingItem>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum RatingItem {
    Group(RatingGroup),
    Value(RatingValue),
}

#[derive(Deserialize)]
pub(crate) struct RatingValue {
    pub(crate) name: String,
    pub(crate) score: String,
    pub(crate) letter: String,
}

#[derive(Deserialize)]
pub(crate) struct Indicators {
    pub(crate) list: std::collections::HashMap<String, IndicatorGroup>,
}

#[derive(Deserialize)]
pub(crate) struct IndicatorGroup {
    pub(crate) indicators: Vec<Indicator>,
}

#[derive(Deserialize)]
pub(crate) struct Indicator {
    pub(crate) accounts: Vec<IndicatorAccount>,
}

#[derive(Deserialize)]
pub(crate) struct IndicatorAccount {
    pub(crate) name: String,
    pub(crate) percent: bool,
    pub(crate) values: Vec<IndicatorValue>,
}

#[derive(Deserialize)]
pub(crate) struct IndicatorValue {
    pub(crate) period: String,
    pub(crate) value: String,
    pub(crate) yoy: String,
}

#[derive(Deserialize)]
pub(crate) struct Statement {
    pub(crate) currency: String,
    pub(crate) list: Vec<StatementPeriod>,
}

#[derive(Deserialize)]
pub(crate) struct StatementPeriod {
    pub(crate) report_txt: String,
    pub(crate) fields: Vec<StatementField>,
}

#[derive(Deserialize)]
pub(crate) struct StatementField {
    pub(crate) name: String,
    pub(crate) level: u8,
    pub(crate) value: String,
    pub(crate) value_type: String,
    pub(crate) yoy: String,
}

#[derive(Deserialize)]
pub(crate) struct Returns {
    pub(crate) shareholder_yield: Option<Yield>,
    pub(crate) shareholder_yield_history: Vec<Yield>,
}

#[derive(Deserialize)]
pub(crate) struct Yield {
    pub(crate) fiscal_year: String,
    pub(crate) dividend_yield: String,
    pub(crate) net_buyback_yield: String,
    pub(crate) total_shareholder_yield: String,
}
