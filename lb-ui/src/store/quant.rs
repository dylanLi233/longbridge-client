use lb_client::RestResponse;
use serde::Deserialize;
use serde_json::Value;

use super::{RemoteData, portfolio::symbol_from_counter};

#[derive(Default)]
pub struct QuantData {
    pub strategies: RemoteData<Vec<Strategy>>,
    pub alerts: RemoteData<Vec<Alert>>,
    pub backtests: RemoteData<Vec<Backtest>>,
}

impl QuantData {
    pub(super) fn set_login_required(&mut self) {
        self.strategies = RemoteData::LoginRequired;
        self.alerts = RemoteData::LoginRequired;
        self.backtests = RemoteData::LoginRequired;
    }
}

#[derive(Clone, Deserialize)]
pub struct Strategy {
    pub uuid: String,
    pub name: String,
    pub script: String,
    pub remark: Option<String>,
}

#[derive(Deserialize)]
pub struct Alert {
    pub uuid: String,
    pub strategy_uuid: String,
    pub strategy: Option<AlertStrategy>,
    pub counter_ids: Vec<String>,
    pub status: i32,
    pub created_at: Option<Value>,
}

impl Alert {
    pub fn enabled(&self) -> bool {
        // Desktop SignalAlertView renders the enable switch as status != -1.
        self.status != -1
    }
}

pub fn alert_counter_label(counter: &str) -> String {
    symbol_from_counter(counter).unwrap_or_else(|| counter.to_owned())
}

#[derive(Deserialize)]
pub struct AlertStrategy {
    pub name: String,
}

#[derive(Deserialize)]
pub struct Backtest {
    pub backtest_uuid: String,
    pub strategy_name: String,
    pub counter_id: String,
    pub created_at: Option<Value>,
    pub start_time: Option<Value>,
    pub end_time: Option<Value>,
    pub strategy_return: Option<Value>,
}

impl Backtest {
    pub fn symbol(&self) -> String {
        symbol_from_counter(&self.counter_id).unwrap_or_else(|| self.counter_id.clone())
    }

    pub fn return_label(&self) -> String {
        let Some(value) = &self.strategy_return else {
            return "—".into();
        };
        if let Some(text) = value.as_str().filter(|text| text.ends_with('%')) {
            return text.to_owned();
        }
        value
            .as_f64()
            .or_else(|| value.as_str()?.parse().ok())
            .filter(|rate: &f64| rate.is_finite())
            .map(|rate| format!("{:+.2}%", 100.0 * rate))
            .unwrap_or_else(|| "—".into())
    }
}

pub fn date_label(value: Option<&Value>, format: &str) -> String {
    let Some(value) = value else {
        return "—".into();
    };
    let timestamp = value.as_i64().or_else(|| value.as_str()?.parse().ok());
    if let Some(timestamp) = timestamp {
        return chrono::DateTime::from_timestamp(timestamp, 0)
            .map(|date| {
                date.with_timezone(&chrono::Local)
                    .format(format)
                    .to_string()
            })
            .unwrap_or_else(|| "—".into());
    }
    value.as_str().unwrap_or("—").to_owned()
}

pub(super) fn decode_list<T: serde::de::DeserializeOwned>(
    result: lb_client::Result<RestResponse<Value>>,
    label: &str,
) -> Option<Vec<T>> {
    match result {
        Ok(response) => {
            #[derive(Deserialize)]
            struct List<T> {
                list: Vec<T>,
            }
            match serde_json::from_value::<List<T>>(response.data) {
                Ok(payload) => Some(payload.list),
                Err(error) => {
                    eprintln!("{label}响应无法解析：{error}");
                    None
                }
            }
        }
        Err(error) => {
            eprintln!("{label}请求失败：{error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captured_quant_lists_are_empty_successes() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../../mock-data/mock_responses.json"))
                .expect("captured REST fixtures");
        let response = |path: &str| {
            Ok(RestResponse {
                status: 200u16.try_into().unwrap(),
                data: fixture["responses_by_path"][path]["data"].clone(),
            })
        };
        assert!(
            decode_list::<Strategy>(response("/v1/quote/quant/strategies"), "策略")
                .unwrap()
                .is_empty()
        );
        assert!(
            decode_list::<Alert>(response("/v1/quote/quant/signal_alerts"), "提醒")
                .unwrap()
                .is_empty()
        );
        assert!(
            decode_list::<Backtest>(response("/v1/quote/quant/backtestes"), "回测")
                .unwrap()
                .is_empty()
        );
        assert!(decode_list::<Alert>(response("/missing"), "提醒").is_none());
    }
}
