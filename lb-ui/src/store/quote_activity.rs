use lb_client::{LbClient, desktop_counter_id};
use serde::{Deserialize, Deserializer};

use super::live::session_error_detail;

pub(crate) struct QuoteActivity {
    pub flow: Result<CapitalFlow, String>,
    pub short_trades: Option<Result<ShortTrades, String>>,
}

impl QuoteActivity {
    pub(super) async fn load(client: &LbClient, symbol: &str, include_short_trades: bool) -> Self {
        let counter = desktop_counter_id(symbol);
        let flow = async {
            let response = client
                .flow_aggregate(&counter)
                .await
                .map_err(|error| session_error_detail(&error))?;
            serde_json::from_value(response.data).map_err(|_| "资金流向响应格式无效".to_owned())
        };
        let short_trades = async {
            if !include_short_trades || !counter.starts_with("ST/US/") {
                return None;
            }
            let result = client
                .us_short_trades(&counter, jiff::Timestamp::now().as_second())
                .await
                .map_err(|error| session_error_detail(&error))
                .and_then(|response| {
                    serde_json::from_value(response.data)
                        .map_err(|_| "做空成交响应格式无效".to_owned())
                });
            Some(result)
        };
        let (flow, short_trades) = tokio::join!(flow, short_trades);
        Self { flow, short_trades }
    }
}

/// All amounts are in ten thousands of the trading currency.
#[derive(Deserialize)]
pub(crate) struct CapitalFlow {
    pub detail: Option<FlowDistribution>,
    pub minute: Option<FlowMinutes>,
    pub kline: Option<FlowHistory>,
}

#[derive(Deserialize)]
pub(crate) struct FlowDistribution {
    pub inflow: OrderSizes,
    pub outflow: OrderSizes,
    #[serde(default, deserialize_with = "number")]
    pub next_pull_interval: u64,
}

#[derive(Deserialize)]
pub(crate) struct OrderSizes {
    #[serde(deserialize_with = "decimal")]
    pub large: f64,
    #[serde(deserialize_with = "decimal")]
    pub medium: f64,
    #[serde(deserialize_with = "decimal")]
    pub small: f64,
    total_balance: Option<FlowAmount>,
}

#[derive(Deserialize)]
#[serde(transparent)]
struct FlowAmount(#[serde(deserialize_with = "decimal")] f64);

impl OrderSizes {
    pub fn total(&self) -> f64 {
        self.total_balance.as_ref().map_or(self.large + self.medium + self.small, |amount| amount.0)
    }
}

#[derive(Deserialize)]
pub(crate) struct FlowMinutes {
    pub flowminutes: Vec<FlowPoint>,
}

#[derive(Deserialize)]
pub(crate) struct FlowHistory {
    pub flowklines: Vec<FlowPoint>,
}

#[derive(Clone, Copy, Deserialize)]
pub(crate) struct FlowPoint {
    #[serde(deserialize_with = "number")]
    pub timestamp: i64,
    #[serde(deserialize_with = "decimal")]
    pub inflow: f64,
}

#[derive(Deserialize)]
pub(crate) struct ShortTrades {
    pub data: Vec<ShortTrade>,
    pub sources: u8,
}

#[derive(Clone, Copy, Deserialize)]
pub(crate) struct ShortTrade {
    #[serde(deserialize_with = "number")]
    pub timestamp: i64,
    #[serde(deserialize_with = "decimal")]
    pub rate: f64,
    #[serde(deserialize_with = "decimal")]
    pub close: f64,
    #[serde(deserialize_with = "number")]
    nus_amount: u64,
    #[serde(deserialize_with = "number")]
    ny_amount: u64,
}

impl ShortTrade {
    pub fn shares(self, source: u8) -> u64 {
        match source {
            1 => self.nus_amount,
            2 => self.ny_amount,
            _ => self.nus_amount.saturating_add(self.ny_amount),
        }
    }
}

fn number<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + std::str::FromStr,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Wire<T> {
        Number(T),
        Text(String),
    }
    match Wire::<T>::deserialize(deserializer)? {
        Wire::Number(value) => Ok(value),
        Wire::Text(value) => value
            .parse()
            .map_err(|_| serde::de::Error::custom("invalid quote value")),
    }
}

fn decimal<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let value: f64 = number(deserializer)?;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(serde::de::Error::custom("non-finite quote value"))
    }
}
