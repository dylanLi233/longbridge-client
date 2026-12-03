//! 个股右侧栏「成分股」面板数据。
//!
//! 数据源：`/v2/discovery/index-constituents`（路径取自官方二进制字符串表，
//! 对应官方面板名 `constituent`）。实测响应：
//!
//! ```text
//! { rise_num, fall_num, flat_num, total,
//!   stocks: [ { counter_id, name, last_done, prev_close, chg,
//!               amount, balance, circulating_shares, inflow, market, ... } ] }
//! ```
//!
//! `chg` 的口径随板块和指数数据而异。最新价和昨收都可用时，
//! 直接用两者计算涨跌额和涨跌幅。

use lb_client::{LbClient, desktop_counter_id};
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct Constituent {
    pub symbol: String,
    pub name: String,
    pub last_done: String,
    pub change_percent: Option<f64>,
    pub change: Option<f64>,
    pub inflow: Option<f64>,
    pub turnover: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct IndexConstituents {
    pub rise: u64,
    pub fall: u64,
    pub flat: u64,
    pub total: u64,
    pub stocks: Vec<Constituent>,
}

#[derive(Deserialize)]
struct Wire {
    #[serde(default)]
    stocks: Vec<WireStock>,
    #[serde(default)]
    rise_num: Option<u64>,
    #[serde(default)]
    fall_num: Option<u64>,
    #[serde(default)]
    flat_num: Option<u64>,
    #[serde(default)]
    total: Option<u64>,
}

#[derive(Deserialize)]
struct WireStock {
    #[serde(default)]
    counter_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    last_done: Option<String>,
    #[serde(default)]
    prev_close: Option<String>,
    #[serde(default)]
    chg: Option<String>,
    #[serde(default)]
    inflow: Option<String>,
    #[serde(default)]
    balance: Option<String>,
    /// 部分标的直接给百分值，优先用它。
    #[serde(default, alias = "chg_percent", alias = "change_percent")]
    chg_pct: Option<String>,
}

fn parse_number(raw: &str) -> Option<f64> {
    raw.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

/// 把 `ST/HK/700` 这类 counter 还原成 UI symbol（`00700.HK` 无从还原位数，
/// 所以直接用 `stocks[].market` 缺省时按 counter 原文展示）。
fn counter_to_symbol(counter: &str) -> String {
    counter.to_owned()
}

pub(super) async fn load(client: &LbClient, symbol: &str) -> Option<IndexConstituents> {
    let counter_id = if symbol.starts_with("BK/") {
        symbol.to_owned()
    } else {
        desktop_counter_id(symbol)
    };
    let response = client
        .get_raw(
            "/v2/discovery/index-constituents",
            &[("counter_id", counter_id.as_str())],
        )
        .await
        .map_err(|error| eprintln!("成分股 {symbol} 加载失败：{error}"))
        .ok()?;

    decode(&response.data, counter_id.starts_with("BK/"))
}

pub(super) fn decode(data: &serde_json::Value, sector: bool) -> Option<IndexConstituents> {
    let wire: Wire = serde_json::from_value(data.clone()).ok()?;
    let stocks: Vec<Constituent> = wire
        .stocks
        .iter()
        .filter_map(|stock| {
            let counter = stock.counter_id.as_deref()?.trim();
            if counter.is_empty() {
                return None;
            }
            let last = stock.last_done.as_deref().and_then(parse_number);
            let previous = stock.prev_close.as_deref().and_then(parse_number).filter(|&v| v > 0.0);
            let raw_change = stock.chg.as_deref().and_then(parse_number);
            let change = last.zip(previous).map(|(last, previous)| last - previous)
                .or_else(|| if sector { previous.zip(raw_change).map(|(previous, ratio)| previous * ratio) } else { raw_change });
            let change_percent = stock.chg_pct.as_deref().and_then(parse_number).or_else(|| {
                if sector {
                    // The sector feed supplies the rounded ratio displayed in the market table.
                    if let Some(ratio) = raw_change {
                        return Some(ratio * 100.0);
                    }
                }
                let change = change?;
                let base = previous.or_else(|| (!sector).then_some(last? - change))?;
                (base > 0.0).then(|| change / base * 100.0)
            });
            Some(Constituent {
                symbol: counter_to_symbol(counter),
                name: stock.name.clone().unwrap_or_default(),
                last_done: stock.last_done.clone().unwrap_or_default(),
                change_percent,
                change,
                inflow: stock.inflow.as_deref().and_then(parse_number),
                turnover: stock.balance.as_deref().and_then(parse_number),
            })
        })
        .collect();

    Some(IndexConstituents {
        rise: wire.rise_num.unwrap_or(0),
        fall: wire.fall_num.unwrap_or(0),
        flat: wire.flat_num.unwrap_or(0),
        total: wire.total.unwrap_or(stocks.len() as u64),
        stocks,
    })
}

#[cfg(test)]
mod tests {
    use super::decode;

    /// 真实响应形状（IX/SH/000001 实测字段）。
    #[test]
    fn decodes_real_constituent_payload() {
        let data = serde_json::json!({
            "rise_num": 11,
            "fall_num": 8,
            "flat_num": 1,
            "total": 20,
            "stocks": [
                {
                    "counter_id": "ST/SH/600519",
                    "name": "贵州茅台",
                    "last_done": "1472.36",
                    "prev_close": "1470.00",
                    "chg": "2.3600",
                    "circulating_shares": "1256197800"
                }
            ]
        });
        let parsed = decode(&data, false).expect("真实响应必须能解析");
        assert_eq!(parsed.rise, 11);
        assert_eq!(parsed.fall, 8);
        assert_eq!(parsed.flat, 1);
        assert_eq!(parsed.total, 20);
        assert_eq!(parsed.stocks.len(), 1);
        let stock = &parsed.stocks[0];
        assert_eq!(stock.symbol, "ST/SH/600519");
        assert_eq!(stock.name, "贵州茅台");
        // chg 是涨跌额 2.36，折算成百分比 ≈ 0.16%
        let pct = stock.change_percent.expect("应能折算涨跌幅");
        assert!((pct - 0.1605).abs() < 0.001, "实际 {pct}");
    }

    #[test]
    fn sector_constituents_use_ratio_for_percent_and_prices_for_change() {
        let data = serde_json::json!({"stocks": [{
            "counter_id": "ST/SZ/002183", "last_done": "3.89", "prev_close": "3.54",
            "chg": "0.0989", "inflow": "56943142", "balance": "453549644"
        }]});
        let data = decode(&data, true).unwrap();
        let stock = &data.stocks[0];
        assert!((stock.change_percent.unwrap() - 9.89).abs() < 1e-9);
        assert!((stock.change.unwrap() - 0.35).abs() < 1e-9);
        assert_eq!(stock.inflow, Some(56_943_142.));
        assert_eq!(stock.turnover, Some(453_549_644.));
    }

    /// 给了 `chg_pct` 就直接用，不再从涨跌额反推。
    #[test]
    fn prefers_explicit_change_percent() {
        let data = serde_json::json!({
            "stocks": [{
                "counter_id": "ST/SZ/000858",
                "name": "五粮液",
                "last_done": "72.55",
                "chg": "0.35",
                "chg_pct": "0.48"
            }]
        });
        let parsed = decode(&data, false).unwrap();
        assert_eq!(parsed.stocks[0].change_percent, Some(0.48));
    }

    /// 缺 counter_id 的行直接丢弃，不要产出空占位行。
    #[test]
    fn skips_rows_without_counter_id() {
        let data = serde_json::json!({
            "stocks": [
                {"name": "无代码"},
                {"counter_id": "  ", "name": "空白代码"},
                {"counter_id": "ST/SH/601318", "name": "中国平安", "last_done": "50.0", "chg": "0"}
            ]
        });
        let parsed = decode(&data, false).unwrap();
        assert_eq!(parsed.stocks.len(), 1);
        assert_eq!(parsed.stocks[0].name, "中国平安");
        // total 缺失时回落到实际条数
        assert_eq!(parsed.total, 1);
    }

    /// 非指数标的（个股）没有成分股时返回空列表而不是失败。
    #[test]
    fn empty_stock_list_is_valid() {
        let parsed = decode(&serde_json::json!({"stocks": []}), false).unwrap();
        assert!(parsed.stocks.is_empty());
        assert_eq!(parsed.total, 0);
    }
}
