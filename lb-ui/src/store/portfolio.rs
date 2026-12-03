use std::collections::HashMap;

use anyhow::Context as _;
use chrono::NaiveDate;
use lb_client::{LbClient, LbError, QuoteSocket};
use serde_json::Value;

pub(super) type PnlTrend = Vec<(NaiveDate, f64)>;

pub struct TradeAnalysis {
    pub natural_date: NaiveDate,
    pub currency: String,
    pub total_orders: u64,
    pub total_trades: u64,
    pub total_trade_amount: f64,
    pub buy_orders: u64,
    pub buy_trades: u64,
    pub buy_amount: f64,
    pub sell_orders: u64,
    pub sell_trades: u64,
    pub sell_amount: f64,
}

impl TradeAnalysis {
    pub(super) async fn load(client: &LbClient, market: &str) -> Result<Self, LbError> {
        let response = client.trade_analysis(market).await?;
        Self::parse(&response.data, market).ok_or(LbError::Invalid("trade analysis payload"))
    }

    fn parse(data: &Value, market: &str) -> Option<Self> {
        if field_text(data, "market")? != market {
            return None;
        }
        let count = |key: &str| {
            let value = data.get(key)?;
            value.as_u64().or_else(|| value.as_str()?.parse().ok())
        };
        Some(Self {
            natural_date: NaiveDate::parse_from_str(field_text(data, "natural_date")?, "%Y-%m-%d")
                .ok()?,
            currency: field_text(data, "currency")?.to_owned(),
            total_orders: count("total_orders")?,
            total_trades: count("total_trades")?,
            total_trade_amount: number(data, "total_trade_amount")?,
            buy_orders: count("buy_orders")?,
            buy_trades: count("buy_trades")?,
            buy_amount: number(data, "buy_amount")?,
            sell_orders: count("sell_orders")?,
            sell_trades: count("sell_trades")?,
            sell_amount: number(data, "sell_amount")?,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.total_orders == 0 && self.total_trades == 0
    }
}

pub(super) async fn load_pnl_trend(client: &LbClient, currency: &str) -> anyhow::Result<PnlTrend> {
    let dates = client.pnl_latest_dt().await.context("查询盈亏日期范围")?;
    let Some((start, end)) = pnl_query_range(&dates.data)? else {
        return Ok(Vec::new());
    };
    let summary = client
        .pnl_profit_summary(currency, start, end)
        .await
        .context("查询每日盈亏")?;
    parse_pnl_trend(&summary.data, currency).context("每日盈亏响应无效")
}

fn pnl_query_range(data: &Value) -> anyhow::Result<Option<(i64, i64)>> {
    let start = data["start_date"].as_str().context("缺少盈亏起始日期")?;
    let end = data["end_date"].as_str().context("缺少盈亏结束日期")?;
    if start.is_empty() && end.is_empty() {
        return Ok(None);
    }
    let start = NaiveDate::parse_from_str(start, "%Y-%m-%d").context("盈亏起始日期无效")?;
    let end = NaiveDate::parse_from_str(end, "%Y-%m-%d").context("盈亏结束日期无效")?;
    anyhow::ensure!(start <= end, "盈亏起始日期晚于结束日期");

    // 抓包中的查询时间戳以 UTC+8 的日界线为准，end 包含当天最后一秒。
    const UTC_OFFSET: i64 = 8 * 60 * 60;
    let midnight = |date: NaiveDate| date.and_time(chrono::NaiveTime::MIN).and_utc().timestamp();
    Ok(Some((
        midnight(start) - UTC_OFFSET,
        midnight(end) - UTC_OFFSET + 86_399,
    )))
}

fn parse_pnl_trend(data: &Value, currency: &str) -> Option<PnlTrend> {
    if field_text(data, "currency")? != currency {
        return None;
    }
    let mut days = data
        .get("sum_amount_chart")?
        .as_array()?
        .iter()
        .map(|row| {
            let date = NaiveDate::parse_from_str(field_text(row, "date_time")?, "%Y-%m-%d").ok()?;
            Some((date, number(row, "current_day_profit")?))
        })
        .collect::<Option<PnlTrend>>()?;
    days.sort_unstable_by_key(|(date, _)| *date);
    if days.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return None;
    }
    Some(days)
}

pub struct Portfolio {
    pub positions: Vec<Position>,
    pub cash: Option<Vec<(String, f64)>>,
}

#[derive(Clone)]
pub struct Position {
    pub symbol: String,
    pub name: String,
    pub currency: String,
    pub quantity: f64,
    pub available: f64,
    pub cost: f64,
    pub last: Option<f64>,
    pub prev_close: Option<f64>,
    pub value: Option<f64>,
    pub today_pnl: Option<f64>,
    pub today_pct: Option<f64>,
    pub unrealized_pnl: Option<f64>,
    pub unrealized_pct: Option<f64>,
}

impl Portfolio {
    /// 返回 `Result`：`AccountPaymentRequired`（402001）要原样带给 UI，
    /// 之前 `Option` 把它吞成 None → 通用「加载失败」，用户不知道是没开户。
    pub async fn load(client: &LbClient) -> lb_client::Result<Self> {
        let response = client.portfolio().await.inspect_err(|error| {
            if !matches!(error, lb_client::LbError::AccountPaymentRequired) {
                eprintln!("持仓请求失败：{error}");
            }
        })?;
        // LbClient unwraps the REST envelope before returning it.
        let Some(mut portfolio) = Self::parse(&response.data) else {
            eprintln!("持仓响应为空或无法解析");
            return Err(lb_client::LbError::Invalid("portfolio payload"));
        };
        let missing_prices: Vec<_> = portfolio
            .positions
            .iter()
            .filter(|position| position.last.is_none())
            .map(|position| position.symbol.clone())
            .collect();
        if !missing_prices.is_empty() {
            match async {
                let (mut socket, _) = QuoteSocket::connect(client).await?;
                socket.snapshots(missing_prices).await
            }
            .await
            {
                Ok(quotes) => {
                    let quotes: HashMap<_, _> = quotes
                        .into_iter()
                        .map(|(quote, _)| (quote.symbol.clone(), quote))
                        .collect();
                    for position in &mut portfolio.positions {
                        if let Some(quote) = quotes.get(&position.symbol) {
                            position.last = position.last.or(quote
                                .last_done
                                .parse()
                                .ok()
                                .filter(|price| positive(*price)));
                            position.prev_close = position.prev_close.or(quote
                                .prev_close
                                .parse()
                                .ok()
                                .filter(|price| positive(*price)));
                        }
                    }
                }
                Err(error) => eprintln!("持仓行情查询失败：{error}"),
            }
        }
        for position in &mut portfolio.positions {
            position.complete_values();
        }
        Ok(portfolio)
    }

    fn parse(data: &Value) -> Option<Self> {
        let rows = data.get("stockhold")?.get("holdings")?.as_array()?;
        let positions = rows.iter().map(Position::parse).collect::<Option<_>>()?;
        let cash = data
            .get("account")
            .and_then(|account| account.get("cash_balance"))
            .and_then(Value::as_array)
            .and_then(|rows| {
                rows.iter()
                    .map(|row| {
                        Some((
                            field_text(row, "currency")?.to_owned(),
                            number(row, "balance")?,
                        ))
                    })
                    .collect()
            });
        Some(Self { positions, cash })
    }
}

impl Position {
    fn complete_values(&mut self) {
        let cost_basis = self.cost * self.quantity;
        self.value = self.value.or_else(|| Some(self.last? * self.quantity));
        self.unrealized_pnl = self
            .unrealized_pnl
            .or_else(|| Some(self.value? - cost_basis));
        if cost_basis != 0.0 {
            self.unrealized_pct = self
                .unrealized_pct
                .or_else(|| Some(self.unrealized_pnl? / cost_basis.abs()));
        }
        if let (Some(last), Some(prev_close)) = (self.last, self.prev_close) {
            self.today_pct = self.today_pct.or(Some(last / prev_close - 1.0));
        }
    }

    fn parse(row: &Value) -> Option<Self> {
        let symbol = symbol_from_counter(field_text(row, "counter_id")?)?;
        let quantity = number(row, "quantity")?;
        Some(Self {
            symbol,
            name: field_text(row, "security_name")
                .or_else(|| field_text(row, "name"))?
                .into(),
            currency: field_text(row, "currency")?.into(),
            quantity,
            available: number(row, "available_quantity")?,
            cost: number(row, "average_cost")?,
            last: number(row, "last_done").filter(|price| positive(*price)),
            prev_close: number(row, "prev_close").filter(|price| positive(*price)),
            value: number(row, "market_price")
                .filter(|price| positive(*price))
                .map(|price| price * quantity),
            today_pnl: number(row, "today_pl"),
            today_pct: None,
            unrealized_pnl: None,
            unrealized_pct: None,
        })
    }
}

pub(super) fn field_text<'a>(row: &'a Value, field: &str) -> Option<&'a str> {
    row.get(field)?.as_str().filter(|text| !text.is_empty())
}

pub(super) fn symbol_from_counter(counter: &str) -> Option<String> {
    let (_, rest) = counter.split_once('/')?;
    let (market, ticker) = rest.split_once('/')?;
    if ticker.is_empty() || ticker.contains('/') {
        return None;
    }
    match market {
        "HK" => Some(format!("{ticker:0>5}.HK")),
        "SH" | "SZ" | "US" => Some(format!("{ticker}.{market}")),
        _ => None,
    }
}

fn positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

fn number(row: &Value, key: &str) -> Option<f64> {
    let value = row.get(key)?;
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|value: &f64| value.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn captured_trade_analysis_checks_market_and_distinguishes_empty_activity() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../../mock-data/mock_responses.json"))
                .expect("captured REST fixtures");
        let mut data = fixture["responses_by_path"]["/v1/orders/trade_analysis"]["data"].clone();
        let empty = TradeAnalysis::parse(&data, "US").unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.currency, "USD");
        assert!(TradeAnalysis::parse(&data, "HK").is_none());

        data["total_orders"] = json!("2");
        data["buy_orders"] = json!("2");
        assert!(!TradeAnalysis::parse(&data, "US").unwrap().is_empty());
        data["total_trades"] = json!("1");
        data["buy_trades"] = json!("1");
        data["buy_amount"] = json!("123.45");
        data["total_trade_amount"] = json!("123.45");
        let active = TradeAnalysis::parse(&data, "US").unwrap();
        assert_eq!(active.buy_trades, 1);
        assert_eq!(active.buy_amount, 123.45);
        assert_eq!(active.sell_amount, 0.);
        assert_eq!(active.total_trade_amount, 123.45);
        data["sell_amount"] = json!("");
        assert!(TradeAnalysis::parse(&data, "US").is_none());
    }

    #[test]
    fn captured_pnl_uses_the_date_range_and_keeps_zero_days() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../../mock-data/mock_responses.json"))
                .expect("captured REST fixtures");
        let responses = &fixture["responses_by_path"];
        let dates = &responses["/v1/portfolio/pnl/latest_dt"]["data"];
        assert_eq!(
            pnl_query_range(dates).unwrap(),
            Some((1795449600, 1795622399))
        );

        let summary = &responses["/portfolio/asset/GetProfitAnalysisSummary"]["data"];
        let days = parse_pnl_trend(summary, "CNH").unwrap();
        assert_eq!(days.len(), 2);
        assert_eq!(
            days[0],
            (NaiveDate::from_ymd_opt(2026, 11, 24).unwrap(), 0.)
        );
        assert_eq!(
            days[1],
            (NaiveDate::from_ymd_opt(2026, 11, 25).unwrap(), 0.)
        );
        assert!(parse_pnl_trend(summary, "HKD").is_none());
    }

    #[test]
    fn pnl_distinguishes_empty_data_from_invalid_responses() {
        assert_eq!(
            pnl_query_range(&json!({"start_date": "", "end_date": ""})).unwrap(),
            None
        );
        assert!(
            pnl_query_range(&json!({"start_date": "2026-11-26", "end_date": "2026-11-24"}))
                .is_err()
        );
        assert!(pnl_query_range(&json!({})).is_err());

        assert!(
            parse_pnl_trend(&json!({"currency": "CNH", "sum_amount_chart": []}), "CNH")
                .unwrap()
                .is_empty()
        );
        assert!(parse_pnl_trend(&json!({"currency": "CNH"}), "CNH").is_none());
        let mut data = json!({"currency": "CNH", "sum_amount_chart": [
            {"date_time": "2026-11-25", "current_day_profit": "-4.5"},
            {"date_time": "2026-11-24", "current_day_profit": 12.5}
        ]});
        let days = parse_pnl_trend(&data, "CNH").unwrap();
        assert_eq!([days[0].1, days[1].1], [12.5, -4.5]);
        data["sum_amount_chart"][0]["current_day_profit"] = json!("NaN");
        assert!(parse_pnl_trend(&data, "CNH").is_none());
    }

    #[test]
    fn captured_empty_holdings_are_a_success() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../../mock-data/mock_responses.json"))
                .expect("captured REST fixtures");
        let data = &fixture["responses_by_path"]["/v6/portfolio/detail"]["data"];
        assert!(Portfolio::parse(data).unwrap().positions.is_empty());
        assert!(Portfolio::parse(&serde_json::json!({"stockhold": {}})).is_none());
    }

    #[test]
    fn stockhold_fields_keep_fractional_quantity_and_distinguish_profit_types() {
        // The user account's capture has no rows. Use the desktop StockHold schema for this row.
        let data = serde_json::json!({
            "stockhold": {"holdings": [{
                "counter_id": "ST/HK/700", "security_name": "腾讯控股", "currency": "HKD",
                "market": "HK", "quantity": "2.5", "available_quantity": "1.5",
                "average_cost": "380", "last_done": "400", "prev_close": "390", "today_pl": "25"
            }]}
        });
        let mut position = Portfolio::parse(&data).unwrap().positions.remove(0);
        position.complete_values();
        assert_eq!(position.symbol, "00700.HK");
        assert_eq!(position.available, 1.5);
        assert_eq!(position.value, Some(1000.0));
        assert_eq!(position.today_pnl, Some(25.0));
        assert_eq!(position.unrealized_pnl, Some(50.0));
    }
}
