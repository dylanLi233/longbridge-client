//! 个股右侧栏「wiki 全景」面板数据（官方面板名 `wiki`）。
//!
//! 2026-11-30 实测（`examples/finhub_probe.rs`，贵州茅台）：
//! - `/stock-info/valuation-detail?indicator=pe_ttm`
//!   → `stocks`: 全行业市值对比（31 家），`overview/history/layouts` 对个股为空
//! - `/v1/stockfeed/dividend`
//!   → `list`: 历次派息（desc 含「每股派息 N CNY」+ 除权日/派息日/股权登记日）
//! - `/v2/stock-info/financial-consensus`
//!   → `list`: 未来数季度一致预期（revenue/ebit/eps 预估值 + is_released）
//! - ETF 三件套（etf-info / asset-allocation / etf-dividend）
//!   对非 ETF 标的全部返回空，建模为「ETF 时才有」的独立块。
//!
//! 与 financial-hub 的分界：financial-hub 讲「这家公司财务怎么样」，
//! wiki 讲「它在行业里处于什么位置 + 历史派息 + 未来预期」。

use lb_client::{LbClient, desktop_counter_id};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Default)]
pub struct StockWiki {
    /// 同行业市值对比（peers；当前标的也包含在内）
    pub industry_peers: Option<IndustryPeers>,
    /// 历次派息明细
    pub dividends: Vec<DividendRecord>,
    /// 一致预期（按季度，含未来期）
    pub consensus: Vec<ConsensusPeriod>,
    /// ETF 评级、风格和持仓。非 ETF 标的为 `None`。
    pub etf: Option<EtfData>,
}

#[derive(Debug, Clone, Default)]
pub struct EtfData {
    /// `/v1/stock-info/etf-info` 原始对象，字段会随市场和 ETF 类型变化。
    pub info: Value,
    /// `/v2/stock-info/asset-allocation` 的 `info` 行。
    pub allocation: Vec<Value>,
}

impl EtfData {
    fn has_data(&self) -> bool {
        has_meaningful_value(&self.info) || !self.allocation.is_empty()
    }
}

fn has_meaningful_value(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|value| value != 0.0),
        Value::String(value) => !value.trim().is_empty(),
        Value::Array(values) => values.iter().any(has_meaningful_value),
        Value::Object(values) => values.values().any(has_meaningful_value),
    }
}

/// `/stock-info/valuation-detail` 的 `stocks` 段
#[derive(Debug, Clone, Deserialize)]
pub struct IndustryPeers {
    /// 行业名（来自 panorama，这里直接带 counter_id 键的表）
    #[serde(flatten)]
    pub stocks: Vec<PeerRow>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PeerRow {
    pub counter_id: String,
    pub name: String,
    #[serde(default)]
    pub market_cap: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DividendRecord {
    #[serde(default)]
    pub desc: Option<String>,
    #[serde(default)]
    pub ex_date: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConsensusPeriod {
    #[serde(default)]
    pub period_text: Option<String>,
    #[serde(default)]
    pub details: Vec<ConsensusDetail>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConsensusDetail {
    #[serde(default)]
    pub key: Option<String>,
    /// 实际值（已发布财报的季度才有；未发布期为空字符串）
    #[serde(default)]
    pub actual: Option<String>,
    #[serde(default)]
    pub estimate: Option<String>,
    #[serde(default)]
    pub is_released: Option<bool>,
}

impl IndustryPeers {
    pub fn from_value(value: &Value) -> Option<Self> {
        let map = value.as_object()?;
        let mut rows: Vec<PeerRow> = map
            .iter()
            .filter_map(|(counter_id, row)| {
                let name = row.get("name")?.as_str()?.to_owned();
                let market_cap = row
                    .get("market_cap")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                Some(PeerRow {
                    counter_id: counter_id.clone(),
                    name,
                    market_cap,
                })
            })
            .collect();
        if rows.is_empty() {
            return None;
        }
        // 按市值从大到小
        rows.sort_by_key(|row| {
            std::cmp::Reverse(
                row.market_cap
                    .as_deref()
                    .and_then(|v| v.parse::<f64>().ok())
                    .map(|v| (v * 1000.0) as i64)
                    .unwrap_or(0),
            )
        });
        Some(Self { stocks: rows })
    }
}

impl ConsensusPeriod {
    /// 指定期key的预期值（已格式化的 f64 原文）
    pub fn estimate(&self, key: &str) -> Option<&str> {
        let detail = self.details.iter().find(|d| d.key.as_deref() == Some(key))?;
        let estimate = detail.estimate.as_deref().filter(|v| !v.is_empty())?;
        Some(estimate)
    }

    /// 实际值（已发布期才有）
    pub fn actual(&self, key: &str) -> Option<&str> {
        let detail = self.details.iter().find(|d| d.key.as_deref() == Some(key))?;
        let actual = detail.actual.as_deref().filter(|v| !v.is_empty())?;
        Some(actual)
    }

    pub fn released(&self, key: &str) -> bool {
        self.details
            .iter()
            .find(|d| d.key.as_deref() == Some(key))
            .and_then(|d| d.is_released)
            .unwrap_or(false)
    }
}

pub(super) async fn load(client: &LbClient, symbol: &str) -> Option<StockWiki> {
    let counter_id = desktop_counter_id(symbol);
    let mut wiki = StockWiki::default();
    let mut etf = EtfData::default();

    if let Ok(response) = client.wiki_valuation_detail(&counter_id, "pe_ttm").await {
        wiki.industry_peers = response
            .data
            .get("stocks")
            .and_then(IndustryPeers::from_value);
    }
    if let Ok(response) = client.wiki_dividend_feed(&counter_id).await
        && let Some(rows) = response.data.get("list").and_then(Value::as_array)
    {
        wiki.dividends = rows
            .iter()
            .filter_map(|row| serde_json::from_value(row.clone()).ok())
            .collect();
    }
    if let Ok(response) = client.wiki_financial_consensus(&counter_id).await
        && let Some(rows) = response.data.get("list").and_then(Value::as_array)
    {
        wiki.consensus = rows
            .iter()
            .filter_map(|row| serde_json::from_value(row.clone()).ok())
            .collect();
    }

    if let Ok(response) = client.stock_info_etf_info(&counter_id).await {
        etf.info = response.data;
    }
    if let Ok(response) = client.stock_info_asset_allocation(&counter_id).await {
        etf.allocation = response
            .data
            .get("info")
            .and_then(Value::as_array)
            .cloned()
            .or_else(|| response.data.as_array().cloned())
            .unwrap_or_default();
    }
    if etf.has_data() {
        wiki.etf = Some(etf);
    }

    (wiki.industry_peers.is_some()
        || !wiki.dividends.is_empty()
        || !wiki.consensus.is_empty()
        || wiki.etf.is_some())
        .then_some(wiki)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn peers_sorted_by_market_cap_desc() {
        let value = json!({
            "ST/SH/600059": {"name": "古越龙山", "market_cap": "7201185062.7"},
            "ST/SH/600519": {"name": "贵州茅台", "market_cap": "1860000000000.0"},
            "ST/SH/600199": {"name": "金种子酒", "market_cap": "4374348879.6"}
        });
        let peers = IndustryPeers::from_value(&value).unwrap();
        assert_eq!(peers.stocks.len(), 3);
        assert_eq!(peers.stocks[0].name, "贵州茅台");
        assert_eq!(peers.stocks[2].name, "金种子酒");
    }

    #[test]
    fn peers_empty_returns_none() {
        assert!(IndustryPeers::from_value(&json!({})).is_none());
    }

    #[test]
    fn empty_etf_payload_is_not_data() {
        let empty = EtfData {
            info: json!({
                "counter_id": "",
                "rating": 0,
                "invest_style_description": "",
            }),
            allocation: Vec::new(),
        };
        assert!(!empty.has_data());

        let populated = EtfData {
            info: json!({"counter_id": "ST/US/QQQ"}),
            allocation: Vec::new(),
        };
        assert!(populated.has_data());
    }

    #[test]
    fn consensus_estimate_lookup_and_released_flag() {
        let period: ConsensusPeriod = serde_json::from_value(json!({
            "period_text": "Q1 2027",
            "fiscal_year": 2027,
            "details": [
                {"key": "revenue", "estimate": "57000000000.0000", "is_released": false},
                {"key": "eps", "estimate": "", "is_released": null}
            ]
        }))
        .unwrap();
        assert_eq!(period.estimate("revenue"), Some("57000000000.0000"));
        // 空字符串按无值处理
        assert_eq!(period.estimate("eps"), None);
        assert!(!period.released("revenue"));
        // 未发布期没有 actual
        assert_eq!(period.actual("revenue"), None);
    }

    /// 已发布期：actual 有值，面板应优先显示 actual（而非 estimate）
    #[test]
    fn consensus_released_period_exposes_actual() {
        let period: ConsensusPeriod = serde_json::from_value(json!({
            "period_text": "Q3 2026",
            "details": [
                {"key": "revenue", "actual": "40267482690.0000",
                 "estimate": "41502790000.0000", "is_released": true}
            ]
        }))
        .unwrap();
        assert!(period.released("revenue"));
        assert_eq!(period.actual("revenue"), Some("40267482690.0000"));
        // estimate 仍可读（对照用）
        assert_eq!(period.estimate("revenue"), Some("41502790000.0000"));
    }

    #[test]
    fn dividend_records_decode() {
        let record: DividendRecord = serde_json::from_value(json!({
            "desc": "每股派息 28.0242 CNY",
            "ex_date": "2026.06.26",
            "payment_date": "2026.06.26",
            "record_date": "2026.06.25"
        }))
        .unwrap();
        assert_eq!(record.desc.as_deref(), Some("每股派息 28.0242 CNY"));
        assert_eq!(record.ex_date.as_deref(), Some("2026.06.26"));
    }
}
