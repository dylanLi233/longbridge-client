use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::{Duration, Instant},
};

use lb_client::LbClient;
use lb_contract::Quote;
use serde::Deserialize;
use serde_json::Value;

const QUOTE_WAIT: Duration = Duration::from_secs(12);
// Keep a full regular session at one quote per minute, including both endpoints.
const MAX_SAMPLES: usize = 481;

#[derive(Deserialize)]
pub struct MarketIndex {
    pub counter_id: String,
    pub name: String,
    pub market: String,
}

pub struct MarketIndexes {
    pub indexes: Vec<MarketIndex>,
    quotes: HashMap<String, IndexQuote>,
    deadline: Instant,
    waiting: bool,
}

#[derive(Default)]
pub struct IndexQuote {
    pub last: f64,
    pub change: Option<f64>,
    pub change_percent: Option<f64>,
    pub samples: VecDeque<IndexSample>,
}

pub struct IndexSample {
    pub timestamp: i64,
    pub point: f64,
}

impl MarketIndexes {
    pub async fn load(client: &LbClient) -> Option<Self> {
        let response = match client.market_indexes().await {
            Ok(response) => response,
            Err(error) => {
                eprintln!("市场指数请求失败：{error}");
                return None;
            }
        };
        let Some(indexes) = decode_indexes(response.data) else {
            eprintln!("市场指数列表无法解析");
            return None;
        };
        Some(Self {
            waiting: !indexes.is_empty(),
            indexes,
            quotes: HashMap::new(),
            deadline: Instant::now() + QUOTE_WAIT,
        })
    }

    #[cfg(test)]
    pub(super) fn fixture(payload: Value) -> Self {
        Self {
            indexes: decode_indexes(payload).unwrap(),
            quotes: HashMap::new(),
            deadline: Instant::now(),
            waiting: false,
        }
    }

    pub fn quote(&self, symbol: &str) -> Option<&IndexQuote> {
        self.quotes.get(symbol)
    }

    pub fn waiting(&self) -> bool {
        self.waiting
    }

    pub(super) fn update_quote(&mut self, quote: &Quote) -> bool {
        self.indexes
            .iter()
            .any(|index| index.counter_id == quote.symbol)
            && keep_quote(&mut self.quotes, quote)
    }

    pub(super) fn end_wait(&mut self) -> bool {
        if self.waiting && Instant::now() >= self.deadline {
            self.waiting = false;
            return true;
        }
        false
    }
}

fn keep_quote(quotes: &mut HashMap<String, IndexQuote>, quote: &Quote) -> bool {
    let Some(point) = parse_finite(&quote.last_done).filter(|point| *point > 0.0) else {
        return false;
    };
    let current = quotes.entry(quote.symbol.clone()).or_default();
    if current
        .samples
        .back()
        .is_some_and(|sample| quote.timestamp < sample.timestamp)
    {
        return false;
    }
    current.last = point;
    current.change = parse_finite(&quote.change);
    current.change_percent = parse_finite(&quote.change_percent);
    if quote.timestamp > 0 {
        if let Some(last) = current
            .samples
            .back_mut()
            .filter(|sample| sample.timestamp / 60 == quote.timestamp / 60)
        {
            last.timestamp = quote.timestamp;
            last.point = point;
        } else {
            current.samples.push_back(IndexSample {
                timestamp: quote.timestamp,
                point,
            });
            if current.samples.len() > MAX_SAMPLES {
                current.samples.pop_front();
            }
        }
    }
    true
}

fn parse_finite(value: &str) -> Option<f64> {
    value
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
}

fn decode_indexes(data: Value) -> Option<Vec<MarketIndex>> {
    #[derive(Deserialize)]
    struct Payload {
        indexes: Vec<MarketIndex>,
    }

    let mut indexes = serde_json::from_value::<Payload>(data).ok()?.indexes;
    let mut known = HashSet::new();
    if indexes.iter().any(|index| {
        !index.counter_id.starts_with("IX/") || index.name.is_empty() || index.market.is_empty()
    }) {
        return None;
    }
    indexes.retain(|index| known.insert(index.counter_id.clone()));
    Some(indexes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captured_index_metadata_is_enriched_by_quote_store_updates() {
        assert!(
            decode_indexes(serde_json::json!({"indexes": []}))
                .unwrap()
                .is_empty()
        );
        assert!(decode_indexes(serde_json::json!({"indexes": [{}]})).is_none());
        let fixture: Value =
            serde_json::from_str(include_str!("../../../mock-data/mock_responses.json"))
                .expect("captured REST fixtures");
        let indexes =
            decode_indexes(fixture["responses_by_path"]["/market/indexes"]["data"].clone())
                .expect("index metadata");
        let index = indexes
            .iter()
            .find(|index| index.counter_id == "IX/SH/000001")
            .unwrap();
        assert_eq!(index.name, "SSE");
        assert_eq!(index.market, "CN");
        for id in ["IX/US/.DJI", "IX/US/.IXIC", "IX/US/.SPX"] {
            assert!(
                indexes
                    .iter()
                    .any(|index| index.market == "US" && index.counter_id == id)
            );
        }

        let mut quotes = HashMap::new();
        for (timestamp, last_done, change, change_percent) in [
            (119, "3500", "50", "0.0145"),
            (120, "3500.5", "50.5", "0.0146"),
            (121, "3501", "51", "0.0148"),
            (120, "3499", "49", "0.0142"),
        ] {
            keep_quote(
                &mut quotes,
                &Quote {
                    symbol: index.counter_id.clone(),
                    timestamp,
                    last_done: last_done.to_owned(),
                    change: change.to_owned(),
                    change_percent: change_percent.to_owned(),
                    ..Quote::default()
                },
            );
        }
        let quote = &quotes[&index.counter_id];
        assert_eq!(quote.last, 3501.0);
        assert_eq!(quote.change, Some(51.0));
        assert_eq!(quote.change_percent, Some(0.0148));
        assert_eq!(quote.samples.len(), 2);
        assert_eq!(quote.samples[1].timestamp, 121);
        assert_eq!(quote.samples[1].point, 3501.0);
    }
}
