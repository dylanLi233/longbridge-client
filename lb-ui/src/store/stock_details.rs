use anyhow::Context as _;
use lb_client::LbClient;
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Copy, Default, Hash, PartialEq, Eq, Deserialize)]
pub enum FinancialPeriod {
    #[default]
    #[serde(rename = "qf")]
    Quarter,
    #[serde(rename = "saf")]
    HalfYear,
    #[serde(rename = "af")]
    Year,
}

impl FinancialPeriod {
    pub const ALL: [Self; 3] = [Self::Quarter, Self::HalfYear, Self::Year];

    pub fn code(self) -> &'static str {
        match self {
            Self::Quarter => "qf",
            Self::HalfYear => "saf",
            Self::Year => "af",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Quarter => "季报",
            Self::HalfYear => "半年报",
            Self::Year => "年报",
        }
    }
}

pub struct Shareholders {
    pub major: Vec<MajorShareholder>,
    pub summary: Vec<ShareholderCategory>,
}

#[derive(Deserialize)]
pub struct MajorShareholder {
    pub name: String,
    pub shares_held: String,
    pub percent_shares_held: String,
    pub shares_changed: String,
}

#[derive(Deserialize)]
pub struct ShareholderCategory {
    pub name: String,
    pub display_percent: String,
}

#[derive(Deserialize)]
struct MajorShareholders {
    periods: Vec<String>,
    info: Vec<ShareholderPeriod>,
}

#[derive(Deserialize)]
struct ShareholderPeriod {
    period: String,
    share_holders: Vec<MajorShareholder>,
}

#[derive(Deserialize)]
struct ShareholderSummary {
    share_holders_summary: Vec<ShareholderCategory>,
}

impl Shareholders {
    pub(super) async fn load(client: &LbClient, counter_id: &str) -> anyhow::Result<Self> {
        let major = client
            .shareholders_major(counter_id)
            .await
            .context("查询主要股东")?;
        let summary = client
            .shareholders_summary(counter_id)
            .await
            .context("查询股东构成")?;
        Self::parse(major.data, summary.data)
    }

    fn parse(major: Value, summary: Value) -> anyhow::Result<Self> {
        let major =
            serde_json::from_value::<MajorShareholders>(major).context("主要股东响应无效")?;
        let summary =
            serde_json::from_value::<ShareholderSummary>(summary).context("股东构成响应无效")?;
        let latest = major.periods.first();
        let rows = major
            .info
            .into_iter()
            .find(|group| Some(&group.period) == latest)
            .map_or_else(Vec::new, |group| group.share_holders);
        Ok(Self {
            major: rows,
            summary: summary.share_holders_summary,
        })
    }
}

#[derive(Deserialize)]
pub struct FinancialConsensus {
    pub list: Vec<FinancialConsensusRow>,
    pub currency: String,
    pub opt_periods: Vec<FinancialPeriod>,
    current_period: Option<FinancialPeriod>,
}

#[derive(Deserialize)]
pub struct FinancialConsensusRow {
    pub period_text: String,
    details: Vec<FinancialMetric>,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FinancialMetricKey {
    Revenue,
    NetIncome,
    Eps,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct FinancialMetric {
    key: FinancialMetricKey,
    actual: Option<FinancialAmount>,
    estimate: Option<FinancialAmount>,
    is_released: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum FinancialAmount {
    Number(f64),
    Text(String),
}

impl FinancialConsensusRow {
    pub fn value(&self, key: FinancialMetricKey, forecast: bool) -> Option<f64> {
        let metric = self
            .details
            .iter()
            .find(|metric| metric.key == key && metric.is_released != forecast)?;
        let amount = if forecast {
            &metric.estimate
        } else {
            &metric.actual
        };
        let value = match amount.as_ref()? {
            FinancialAmount::Number(value) => *value,
            FinancialAmount::Text(value) => value.parse().ok()?,
        };
        value.is_finite().then_some(value)
    }
}

impl FinancialConsensus {
    pub(super) async fn load(
        client: &LbClient,
        counter_id: &str,
        period: FinancialPeriod,
    ) -> anyhow::Result<Self> {
        let response = client
            .financial_consensus(counter_id, period.code())
            .await?;
        Self::parse(response.data, period)
    }

    fn parse(data: Value, period: FinancialPeriod) -> anyhow::Result<Self> {
        let data: Self = serde_json::from_value(data).context("财务共识响应无效")?;
        anyhow::ensure!(
            data.current_period == Some(period)
                || (data.current_period.is_none() && data.list.is_empty()),
            "财务共识响应的周期与请求不符",
        );
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn selects_latest_shareholders_by_period_and_reads_summary() {
        let data = Shareholders::parse(
            json!({
                "periods": ["最新", "Q3 2026"],
                "info": [
                    {"period": "Q3 2026", "share_holders": []},
                    {"period": "最新", "share_holders": [{
                        "name": "BlackRock, Inc.",
                        "shares_held": "1157077341.00",
                        "percent_shares_held": "7.96%",
                        "shares_changed": "-5919598.00"
                    }]}
                ]
            }),
            json!({
                "share_holders_summary": [
                    {"name": "机构投资者", "percent": "0.654599717578544", "display_percent": "65.46%"}
                ]
            }),
        )
        .unwrap();
        assert_eq!(data.major[0].shares_held, "1157077341.00");
        assert_eq!(data.major[0].shares_changed, "-5919598.00");
        assert_eq!(data.summary[0].display_percent, "65.46%");
    }

    #[test]
    fn captured_empty_consensus_keeps_period_switches() {
        let payload = json!({
            "list": [],
            "currency": "",
            "opt_periods": ["qf", "saf", "af"],
            "current_period": "qf",
            "item_keys": {}
        });
        assert!(FinancialConsensus::parse(payload.clone(), FinancialPeriod::Year).is_err());
        let data = FinancialConsensus::parse(payload, FinancialPeriod::Quarter).unwrap();
        assert!(data.list.is_empty());
        assert!(data.opt_periods == FinancialPeriod::ALL);
    }

    #[test]
    fn separates_reported_values_from_future_estimates() {
        let data = FinancialConsensus::parse(
            json!({
                "currency": "USD",
                "current_period": "af",
                "opt_periods": ["qf", "saf", "af"],
                "list": [
                    {"period_text": "FY 2025", "details": [
                        {"key": "revenue", "is_released": true, "actual": "120000", "estimate": "118000"},
                        {"key": "net_income", "is_released": true, "actual": 0, "estimate": "2000"}
                    ]},
                    {"period_text": "FY 2026", "details": [
                        {"key": "revenue", "is_released": false, "actual": null, "estimate": 130000},
                        {"key": "net_income", "is_released": false, "estimate": ""}
                    ]}
                ]
            }),
            FinancialPeriod::Year,
        )
        .unwrap();
        use FinancialMetricKey::{NetIncome, Revenue};
        assert_eq!(data.list[0].value(Revenue, false), Some(120_000.));
        assert_eq!(data.list[0].value(NetIncome, false), Some(0.));
        assert_eq!(data.list[0].value(Revenue, true), None);
        assert_eq!(data.list[1].value(Revenue, false), None);
        assert_eq!(data.list[1].value(Revenue, true), Some(130_000.));
        assert_eq!(data.list[1].value(NetIncome, true), None);
    }
}
