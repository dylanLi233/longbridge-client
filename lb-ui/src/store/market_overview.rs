use std::collections::HashMap;

use lb_client::{LbClient, LbError};
use lb_contract::ChangeAlert;
use serde::Deserialize;

use crate::prefs::MarketFilter;

pub struct MarketOverview {
    cn: MarketSnapshot,
    hk: MarketSnapshot,
    sg: MarketSnapshot,
    us: MarketSnapshot,
    all_alerts: Option<Vec<ChangeAlert>>,
}

impl MarketOverview {
    #[cfg(test)]
    pub(super) fn shanghai_alert_fixture(alerts: Vec<ChangeAlert>) -> Self {
        let empty = || MarketSnapshot {
            alerts: Some(Vec::new()),
            distribution: None,
        };
        Self {
            cn: MarketSnapshot {
                alerts: Some(alerts),
                distribution: Some(MarketDistribution {
                    rises: [2325, 834, 203, 88, 0],
                    falls: [1466, 83, 14, 9, 0],
                    flat: 194,
                    timestamp: Some(1_796_117_099),
                }),
            },
            hk: empty(),
            sg: empty(),
            us: empty(),
            all_alerts: None,
        }
    }

    pub(super) async fn load(client: &LbClient) -> Self {
        // 官方自选按交易时段分组：asia = [HK, CN, SG]，europe = [US]，
        // 所以「全部异动」的合并口径也照这个四市场来。
        let (cn, hk, sg, us) = tokio::join!(
            MarketSnapshot::load(client, "CN"),
            MarketSnapshot::load(client, "HK"),
            MarketSnapshot::load(client, "SG"),
            MarketSnapshot::load(client, "US"),
        );
        let all_alerts = cn
            .alerts
            .as_ref()
            .zip(hk.alerts.as_ref())
            .zip(sg.alerts.as_ref())
            .zip(us.alerts.as_ref())
            .map(|(((cn, hk), sg), us)| {
                let mut alerts: Vec<_> = cn.iter().chain(hk).chain(sg).chain(us).cloned().collect();
                alerts.sort_by_key(|alert| std::cmp::Reverse(alert.timestamp));
                alerts.truncate(80);
                alerts
            });
        Self {
            cn,
            hk,
            sg,
            us,
            all_alerts,
        }
    }

    fn snapshot(&self, market: MarketFilter) -> Option<&MarketSnapshot> {
        match market {
            // 官方 overview 接口只有 CN/HK/SG/US 四个业务市场，
            // 单看沪市或深市时回落到 CN 快照。
            MarketFilter::Cn | MarketFilter::Sh | MarketFilter::Sz => Some(&self.cn),
            MarketFilter::Hk => Some(&self.hk),
            MarketFilter::Sg => Some(&self.sg),
            MarketFilter::Us => Some(&self.us),
            MarketFilter::All => None,
        }
    }

    pub fn alerts(&self, market: MarketFilter) -> Option<&[ChangeAlert]> {
        if market == MarketFilter::All {
            self.all_alerts.as_deref()
        } else {
            self.snapshot(market)?.alerts.as_deref()
        }
    }

    pub fn distribution(&self, market: MarketFilter) -> Option<&MarketDistribution> {
        self.snapshot(market)?.distribution.as_ref()
    }
}

struct MarketSnapshot {
    alerts: Option<Vec<ChangeAlert>>,
    distribution: Option<MarketDistribution>,
}

impl MarketSnapshot {
    async fn load(client: &LbClient, market: &str) -> Self {
        let (alerts, distribution) = tokio::join!(
            client.market_alerts(market),
            client.market_distribution(market),
        );
        Self {
            alerts: alerts
                .map_err(|error| eprintln!("{market} 市场异动请求失败：{error}"))
                .ok(),
            distribution: distribution
                .and_then(|response| MarketDistribution::decode(response.data))
                .map_err(|error| eprintln!("{market} 涨跌分布请求失败：{error}"))
                .ok(),
        }
    }
}

pub struct MarketDistribution {
    pub rises: [u64; 5],
    pub falls: [u64; 5],
    pub flat: u64,
    pub timestamp: Option<i64>,
}

impl MarketDistribution {
    pub(super) fn decode(value: serde_json::Value) -> Result<Self, LbError> {
        #[derive(Deserialize)]
        struct Wire {
            flatline: u64,
            rise_less_than_three: u64,
            rise_three_to_five: u64,
            rise_five_to_seven: u64,
            rise_more_than_seven: u64,
            rise_halted: u64,
            fall_less_than_three: u64,
            fall_three_to_five: u64,
            fall_five_to_seven: u64,
            fall_more_than_seven: u64,
            fall_halted: u64,
        }
        let timestamp = value.get("timestamp").and_then(|timestamp| {
            timestamp
                .as_i64()
                .or_else(|| timestamp.as_str()?.parse().ok())
        });
        let timestamp = timestamp
            .filter(|timestamp| *timestamp > 0)
            .map(|timestamp| {
                if timestamp >= 100_000_000_000 {
                    timestamp / 1000
                } else {
                    timestamp
                }
            });
        let wire: Wire = serde_json::from_value(value)?;
        Ok(Self {
            rises: [
                wire.rise_less_than_three,
                wire.rise_three_to_five,
                wire.rise_five_to_seven,
                wire.rise_more_than_seven,
                wire.rise_halted,
            ],
            falls: [
                wire.fall_less_than_three,
                wire.fall_three_to_five,
                wire.fall_five_to_seven,
                wire.fall_more_than_seven,
                wire.fall_halted,
            ],
            flat: wire.flatline,
            timestamp,
        })
    }

    pub fn totals(&self) -> (u64, u64) {
        // 涨跌停单独显示。涨跌家数使用覆盖所有幅度的四个区间。
        (self.rises[..4].iter().sum(), self.falls[..4].iter().sum())
    }
}

/// Individual security fields used by the market table, queried in viewport-sized batches.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct MarketQuoteFields {
    #[serde(skip)]
    pub(crate) financing_margin: Option<f64>,
    #[serde(skip)]
    pub(crate) short_margin: Option<f64>,
    #[serde(skip)]
    pub(crate) short_interest: Option<f64>,
    pub(crate) amount: Option<String>,
    pub(crate) balance: Option<String>,
    pub(crate) open: Option<String>,
    pub(crate) high: Option<String>,
    pub(crate) low: Option<String>,
    pub(crate) trade_status: Option<u32>,
    pub(crate) five_minutes_rise: Option<String>,
    pub(crate) depth_rate: Option<String>,
    pub(crate) eps_ttm: Option<String>,
    pub(crate) total_shares: Option<String>,
    pub(crate) circulating_shares: Option<String>,
    pub(crate) one_week_prev_close: Option<String>,
    pub(crate) ten_day_prev_close: Option<String>,
    pub(crate) twenty_day_prev_close: Option<String>,
    pub(crate) prev_year_close: Option<String>,
    pub(crate) six_month_prev_close: Option<String>,
}

impl MarketQuoteFields {
    pub(super) async fn load(
        client: &LbClient,
        symbols: &[String],
        margin_account: &mut Option<MarketRatesAccount>,
    ) -> Result<Vec<(String, Self)>, LbError> {
        let (quotes, rates) = tokio::join!(
            Self::load_quotes(client, symbols),
            load_market_rates(client, symbols, margin_account),
        );
        let rates = match rates {
            Ok(rates) if !rates.is_empty() => rates,
            Ok(_) => return quotes,
            Err(error) => {
                eprintln!("行情列表账户资料加载失败：{error}");
                return quotes;
            }
        };
        let mut fields: HashMap<_, _> = match quotes {
            Ok(quotes) => quotes.into_iter().collect(),
            Err(error) => {
                eprintln!("行情列表扩展字段加载失败：{error}");
                HashMap::new()
            }
        };
        for (symbol, rates) in rates {
            let quote = fields.entry(symbol).or_default();
            quote.financing_margin = rates.financing_margin;
            quote.short_margin = rates.short_margin;
            quote.short_interest = rates.short_interest;
        }
        Ok(fields.into_iter().collect())
    }

    async fn load_quotes(
        client: &LbClient,
        symbols: &[String],
    ) -> Result<Vec<(String, Self)>, LbError> {
        #[derive(Deserialize)]
        struct Response {
            securities: Vec<Security>,
        }
        #[derive(Deserialize)]
        struct Security {
            counter_id: String,
            field: Option<MarketQuoteFields>,
        }
        let securities: Vec<_> = symbols
            .iter()
            .map(|symbol| serde_json::json!({"counter_id": symbol}))
            .collect();
        let response = client
            .post_raw(
                "/v3/quote/stock/fields",
                serde_json::json!({
                    "securities": securities,
                    "fields": [3, 5, 6, 8, 9, 24, 29, 33, 35, 47, 48, 49, 101, 103, 104]
                }),
            )
            .await?;
        let response: Response = serde_json::from_value(response.data)?;
        Ok(response
            .securities
            .into_iter()
            .filter_map(|item| Some((item.counter_id, item.field?)))
            .collect())
    }
}

#[derive(Deserialize)]
struct MarketMarginRatios {
    #[serde(default)]
    margin_ratios: Vec<FinancingMargin>,
    #[serde(default)]
    short_sell_ratios: HashMap<String, ShortMargin>,
}

#[derive(Deserialize)]
struct FinancingMargin {
    counter_id: String,
    im_factor: Option<String>,
}

#[derive(Deserialize)]
struct ShortMargin {
    im_factor: Option<String>,
}

#[derive(Deserialize)]
struct MarketLendingRates {
    #[serde(default)]
    security_lending_infos: HashMap<String, LendingRate>,
}

#[derive(Deserialize)]
struct LendingRate {
    exists: bool,
    rate: Option<String>,
}

#[derive(Default)]
struct MarketRates {
    financing_margin: Option<f64>,
    short_margin: Option<f64>,
    short_interest: Option<f64>,
}

async fn load_market_rates(
    client: &LbClient,
    symbols: &[String],
    account: &mut Option<MarketRatesAccount>,
) -> Result<HashMap<String, MarketRates>, LbError> {
    if account.is_none() {
        let response = client.get_raw("/v3/account/list", &[]).await?;
        *account = Some(MarketRatesAccount::from_list(response.data)?);
    }
    let account = account
        .as_ref()
        .ok_or(LbError::Invalid("market rates account"))?;
    let headers = [
        ("account-channel", account.account_channel.as_str()),
        ("x-target-org-id", account.org.org_id.as_str()),
        ("x-target-aaid", account.aaid.as_str()),
    ];
    let mut rates = HashMap::new();
    for batch in symbols.chunks(30) {
        let (margins, lending) = tokio::join!(
            client.post_raw_with_headers(
                "/v2/risk/batch_account_stock_margin_ratio/query",
                serde_json::json!({ "aaid": account.aaid, "counter_ids": batch }),
                &headers,
            ),
            client.post_raw_with_headers(
                "/v1/billing/targets_fee_info",
                serde_json::json!({
                    "aaid": account.aaid,
                    "financing_currencys": ["USD"],
                    "security_lending_counter_ids": batch
                }),
                &headers,
            ),
        );
        match margins
            .and_then(|response| Ok(serde_json::from_value::<MarketMarginRatios>(response.data)?))
        {
            Ok(margins) => margins.merge_into(&mut rates),
            Err(error) => eprintln!("行情列表保证金率加载失败：{error}"),
        }
        match lending
            .and_then(|response| Ok(serde_json::from_value::<MarketLendingRates>(response.data)?))
        {
            Ok(lending) => lending.merge_into(&mut rates),
            Err(error) => eprintln!("行情列表卖空参考券息加载失败：{error}"),
        }
    }
    Ok(rates)
}

#[derive(Clone, Deserialize)]
pub(super) struct MarketRatesAccount {
    aaid: String,
    account_channel: String,
    org: MarketRatesOrganization,
    account_open: bool,
    disable: bool,
}

#[derive(Clone, Deserialize)]
struct MarketRatesOrganization {
    org_id: String,
}

impl MarketRatesAccount {
    fn from_list(data: serde_json::Value) -> Result<Self, LbError> {
        #[derive(Deserialize)]
        struct Accounts {
            status: Vec<MarketRatesAccount>,
        }
        let accounts: Accounts = serde_json::from_value(data)?;
        let available = accounts.status.iter().filter(|account| {
            !account.disable
                && !account.aaid.is_empty()
                && !account.account_channel.is_empty()
                && !account.org.org_id.is_empty()
        });
        let mut active = available
            .clone()
            .filter(|account| account.account_open && account.aaid != "0");
        if let Some(first) = active.next() {
            if active.any(|account| account.aaid != first.aaid) {
                return Err(LbError::Invalid(
                    "multiple active accounts for market margin rates",
                ));
            }
            return Ok(first.clone());
        }
        // Account 0 is the default for indicative market rates before account opening.
        available
            .filter(|account| account.aaid == "0")
            .min_by_key(|account| account.account_channel != "lb_papertrading")
            .cloned()
            .ok_or(LbError::Invalid("default account for market rates"))
    }
}

fn parse_market_rate(value: Option<String>) -> Option<f64> {
    let value = value?.parse::<f64>().ok()?;
    (value.is_finite() && value >= 0.).then_some(value)
}

impl MarketMarginRatios {
    fn merge_into(self, rates: &mut HashMap<String, MarketRates>) {
        for item in self.margin_ratios {
            if let Some(rate) = parse_market_rate(item.im_factor) {
                rates.entry(item.counter_id).or_default().financing_margin = Some(rate);
            }
        }
        for (symbol, item) in self.short_sell_ratios {
            // The initial margin factor and short-sale eligibility are independent fields.
            if let Some(rate) = parse_market_rate(item.im_factor) {
                rates.entry(symbol).or_default().short_margin = Some(rate);
            }
        }
    }
}

impl MarketLendingRates {
    fn merge_into(self, rates: &mut HashMap<String, MarketRates>) {
        for (symbol, item) in self.security_lending_infos {
            if item.exists
                && let Some(rate) = parse_market_rate(item.rate)
            {
                rates.entry(symbol).or_default().short_interest = Some(rate);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn margin_factors_merge_independently_of_quote_and_short_sale_eligibility() {
        let ratios: MarketMarginRatios = serde_json::from_value(serde_json::json!({
            "margin_ratios": [
                {"counter_id": "ST/SH/688001", "im_factor": "1"},
                {"counter_id": "ST/US/AAPL", "im_factor": "0.8"},
                {"counter_id": "ST/US/MSFT", "im_factor": "NaN"}
            ],
            "short_sell_ratios": {
                "ST/SH/688001": {"im_factor": "1", "short_sellable": false},
                "ST/US/AAPL": {"im_factor": "1.35", "short_sellable": true},
                "ST/US/MSFT": {"im_factor": null}
            }
        }))
        .unwrap();
        let lending: MarketLendingRates = serde_json::from_value(serde_json::json!({
            "security_lending_infos": {
                "ST/SH/688001": {"rate": "0", "exists": false},
                "ST/US/AAPL": {"rate": "0.0351", "exists": true},
                "ST/US/MSFT": {"rate": "0", "exists": true}
            }
        }))
        .unwrap();
        let mut rates = HashMap::new();
        ratios.merge_into(&mut rates);
        lending.merge_into(&mut rates);
        assert_eq!(rates["ST/SH/688001"].financing_margin, Some(1.));
        assert_eq!(rates["ST/SH/688001"].short_margin, Some(1.));
        assert_eq!(rates["ST/SH/688001"].short_interest, None);
        assert_eq!(rates["ST/US/AAPL"].financing_margin, Some(0.8));
        assert_eq!(rates["ST/US/AAPL"].short_margin, Some(1.35));
        assert_eq!(rates["ST/US/AAPL"].short_interest, Some(0.0351));
        assert_eq!(rates["ST/US/MSFT"].financing_margin, None);
        assert_eq!(rates["ST/US/MSFT"].short_interest, Some(0.));
    }

    #[test]
    fn margin_account_uses_the_default_or_the_single_open_account() {
        let account = |aaid: &str, account_open, disable| {
            serde_json::json!({
                "aaid": aaid, "account_open": account_open, "disable": disable,
                "account_channel": "lb_papertrading", "org": {"org_id": "1"}
            })
        };
        let default_account = account("0", false, false);
        let first = account("fixture-account-1", true, false);
        let second = account("fixture-account-2", true, false);
        let disabled = account("fixture-account-3", true, true);
        let select = |status| MarketRatesAccount::from_list(serde_json::json!({"status": status}));
        assert_eq!(select(vec![default_account.clone()]).unwrap().aaid, "0");
        assert_eq!(
            select(vec![default_account, first.clone(), disabled])
                .unwrap()
                .aaid,
            "fixture-account-1"
        );
        assert!(select(vec![first, second]).is_err());
    }

    #[test]
    fn distribution_keeps_live_buckets_and_requires_every_count() {
        let fixtures: serde_json::Value =
            serde_json::from_str(include_str!("../../../mock-data/mock_responses.json")).unwrap();
        let data = &fixtures["responses_by_path"]["/quote/index/statics"]["data"];
        let decoded = MarketDistribution::decode(data.clone()).unwrap();
        assert_eq!(decoded.rises, [422, 51, 29, 18, 58]);
        assert_eq!(decoded.falls, [1564, 1365, 963, 704, 49]);
        assert_eq!(decoded.flat, 80);
        assert_eq!(decoded.timestamp, Some(1_795_593_811));
        assert_eq!(decoded.totals(), (520, 4596));

        let mut missing = data.clone();
        missing.as_object_mut().unwrap().remove("flatline");
        assert!(MarketDistribution::decode(missing).is_err());
    }
}
