use serde::Deserialize;

use crate::desktop_counter_id;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OrderQuery {
    Today,
    History { days: u16 },
}

#[derive(Debug, Deserialize)]
pub struct OrderBatch {
    #[serde(default)]
    pub orders: Vec<ReadOnlyOrder>,
    #[serde(default)]
    pub has_more: bool,
}

#[derive(Debug, Deserialize)]
pub struct ReadOnlyOrder {
    pub order_id: String,
    pub symbol: String,
    pub stock_name: String,
    pub status: String,
    pub side: String,
    pub order_type: String,
    pub quantity: String,
    pub price: String,
    pub executed_quantity: String,
    pub executed_price: String,
    pub currency: String,
    pub time_in_force: String,
    #[serde(deserialize_with = "crate::rest::number")]
    pub submitted_at: i64,
    #[serde(default)]
    pub msg: String,
}

#[derive(Debug, Deserialize)]
pub struct GridOrderBatch {
    #[serde(default, rename = "grid_order")]
    pub orders: Vec<GridOrder>,
    pub has_more: bool,
}

#[derive(Debug, Deserialize)]
pub struct GridOrder {
    pub order_id: String,
    pub symbol: String,
    pub stock_name: String,
    pub status: String,
    pub grid_status: String,
    pub current_base_price: String,
    pub lower_limit_price: String,
    pub upper_limit_price: String,
    pub trigger_times: u32,
    pub total_profit_balance: String,
    pub settlement_currency: String,
}

/// Convert the workspace identifier into the OpenAPI trade symbol.
pub fn order_symbol(symbol: &str) -> Option<String> {
    let counter = desktop_counter_id(symbol);
    let mut parts = counter.split('/');
    let (Some("ST"), Some(market @ ("US" | "HK")), Some(ticker), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    if ticker.is_empty()
        || !ticker
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
    {
        return None;
    }
    Some(format!("{ticker}.{market}"))
}
