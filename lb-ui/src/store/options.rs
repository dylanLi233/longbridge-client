use std::collections::{BTreeSet, HashMap};

use chrono::NaiveDate;
use lb_client::{LbClient, LbError};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::Value;

use super::RemoteData;

#[derive(Default)]
pub struct OptionsData {
    pub expirations: RemoteData<Vec<OptionExpiration>>,
    pub selected: usize,
    pub chains: HashMap<usize, RemoteData<OptionChain>>,
    pub activity: RemoteData<OptionActivity>,
}

impl OptionsData {
    pub fn chain(&self) -> &RemoteData<OptionChain> {
        self.chains.get(&self.selected).unwrap_or(&RemoteData::Idle)
    }
}

pub enum OptionChain {
    Unsupported,
    Strikes(Vec<OptionStrike>),
}

#[derive(Clone, Deserialize)]
pub struct OptionExpiration {
    #[serde(default, deserialize_with = "text")]
    pub expire_date: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub standard_attr: Option<String>,
}

#[derive(Default)]
pub(super) struct OptionExpirations {
    pub dates: Vec<OptionExpiration>,
    pub selected: usize,
}

#[derive(Deserialize)]
struct Expirations {
    #[serde(default, deserialize_with = "optional")]
    expire_date_list: Option<Vec<Value>>,
    #[serde(default, deserialize_with = "optional")]
    expire_dates: Option<Vec<Value>>,
    #[serde(default, deserialize_with = "text")]
    default_expire_date: Option<String>,
}

#[derive(Deserialize)]
struct Strikes {
    #[serde(
        default,
        deserialize_with = "optional",
        alias = "list",
        alias = "items"
    )]
    strike_price: Option<Vec<Value>>,
}

#[derive(Deserialize)]
pub struct OptionStrike {
    #[serde(default, deserialize_with = "numeric", alias = "strike_price")]
    pub price: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub call: Option<OptionQuote>,
    #[serde(default, deserialize_with = "optional")]
    pub put: Option<OptionQuote>,
    #[serde(default, deserialize_with = "text")]
    call_counter_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    put_counter_id: Option<String>,
}

#[derive(Default, Deserialize)]
pub struct OptionQuote {
    #[serde(default, deserialize_with = "numeric")]
    pub last_done: Option<String>,
    #[serde(default, deserialize_with = "numeric")]
    pub chg: Option<String>,
    #[serde(default, deserialize_with = "numeric")]
    pub open_interest: Option<String>,
    #[serde(default, deserialize_with = "numeric")]
    pub volume: Option<String>,
    #[serde(default, deserialize_with = "numeric")]
    pub implied_volatility: Option<String>,
    #[serde(default, deserialize_with = "numeric")]
    pub iv: Option<String>,
}

#[derive(Deserialize)]
pub struct OptionVolume {
    #[serde(default, deserialize_with = "numeric")]
    total_volume: Option<String>,
    #[serde(default, deserialize_with = "numeric", alias = "c")]
    pub total_call_volume: Option<String>,
    #[serde(default, deserialize_with = "numeric", alias = "p")]
    pub total_put_volume: Option<String>,
}

impl OptionVolume {
    pub fn total_volume(&self) -> Option<String> {
        self.total_volume.clone().or_else(|| {
            let call = self.total_call_volume.as_deref()?.parse::<u64>().ok()?;
            let put = self.total_put_volume.as_deref()?.parse::<u64>().ok()?;
            call.checked_add(put).map(|total| total.to_string())
        })
    }
}

#[derive(Deserialize)]
pub struct OptionAlert {
    #[serde(default, deserialize_with = "text")]
    pub counter_id: Option<String>,
    #[serde(default, deserialize_with = "text")]
    pub alert_name: Option<String>,
    #[serde(default, deserialize_with = "numeric")]
    pub last_done: Option<String>,
    #[serde(default, deserialize_with = "numeric")]
    pub amount: Option<String>,
    #[serde(default, deserialize_with = "numeric")]
    pub total_amount: Option<String>,
    #[serde(default, deserialize_with = "numeric")]
    pub balance: Option<String>,
    #[serde(default, deserialize_with = "numeric")]
    pub open_interest: Option<String>,
    #[serde(default, deserialize_with = "numeric")]
    pub vol_div_oi: Option<String>,
}

#[derive(Deserialize)]
struct Alerts {
    #[serde(
        default,
        deserialize_with = "optional",
        alias = "list",
        alias = "items"
    )]
    lists: Option<Vec<Value>>,
}

pub struct OptionActivity {
    pub volume: Option<OptionVolume>,
    pub bigorders: Option<Vec<OptionAlert>>,
    pub unusual_volume: Option<Vec<OptionAlert>>,
}

fn optional<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(Value::deserialize(deserializer)
        .ok()
        .and_then(|value| serde_json::from_value(value).ok()))
}

fn scalar(value: Value) -> Option<String> {
    match value {
        Value::String(value) if !value.trim().is_empty() => Some(value),
        Value::Number(value) => Some(value.to_string()),
        _ => None,
    }
}

fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(Value::deserialize(deserializer).ok().and_then(scalar))
}

fn numeric<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(text(deserializer)?
        .map(|value| value.trim().to_owned())
        .filter(|value| decimal(value.strip_suffix('%').unwrap_or(value)).is_some()))
}

fn decimal(value: &str) -> Option<f64> {
    value
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
}

fn expiration_day(date: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .or_else(|_| NaiveDate::parse_from_str(date, "%Y%m%d"))
        .ok()
}

fn parse_expirations(data: Value) -> anyhow::Result<OptionExpirations> {
    let (values, default_day) = match data {
        Value::Array(values) => (values, None),
        data => {
            let data: Expirations = serde_json::from_value(data)?;
            let values = data
                .expire_date_list
                .or(data.expire_dates)
                .ok_or_else(|| anyhow::anyhow!("期权响应缺少有效列表"))?;
            let default_day = data.default_expire_date.as_deref().and_then(expiration_day);
            (values, default_day)
        }
    };
    let has_values = !values.is_empty();
    let mut dates: Vec<_> = values
        .into_iter()
        .filter_map(|value| {
            let expiration = if value.is_object() {
                serde_json::from_value::<OptionExpiration>(value).ok()?
            } else {
                OptionExpiration {
                    expire_date: scalar(value),
                    standard_attr: None,
                }
            };
            let day = expiration_day(expiration.expire_date.as_deref()?)?;
            Some((day, expiration))
        })
        .collect();
    anyhow::ensure!(!has_values || !dates.is_empty(), "期权响应中的到期日无效");
    dates.sort_by_key(|(day, _)| *day);
    dates.dedup_by_key(|(day, _)| *day);
    let selected = default_day
        .and_then(|default_day| dates.iter().position(|(day, _)| *day == default_day))
        .unwrap_or_default();
    let dates = dates
        .into_iter()
        .map(|(_, expiration)| expiration)
        .collect();
    Ok(OptionExpirations { dates, selected })
}

fn parse_strikes(data: Value) -> anyhow::Result<Vec<OptionStrike>> {
    let mut rows = decode_rows(list_payload(data, |data: Strikes| data.strike_price)?);
    rows.sort_by(|left: &OptionStrike, right| {
        let price = |row: &OptionStrike| row.price.as_deref().and_then(decimal);
        match (price(left), price(right)) {
            (Some(left), Some(right)) => left.total_cmp(&right),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
    });
    Ok(rows)
}

fn list_payload<T: DeserializeOwned>(
    data: Value,
    list: impl FnOnce(T) -> Option<Vec<Value>>,
) -> anyhow::Result<Vec<Value>> {
    if let Value::Array(rows) = data {
        return Ok(rows);
    }
    list(serde_json::from_value(data)?).ok_or_else(|| anyhow::anyhow!("期权响应缺少有效列表"))
}

fn decode_rows<T: DeserializeOwned>(values: Vec<Value>) -> Vec<T> {
    values
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect()
}

fn unsupported(error: &LbError) -> bool {
    matches!(
        error,
        LbError::Rest { status, code, .. }
            if status.as_u16() == 404 || matches!(code, Some(404 | 404000..=404999))
    )
}

pub(super) async fn load_expirations(
    client: &LbClient,
    counter: &str,
) -> anyhow::Result<OptionExpirations> {
    match client.optionchain_date_list(counter).await {
        Ok(response) => parse_expirations(response.data),
        Err(error) if unsupported(&error) => Ok(OptionExpirations::default()),
        Err(error) => Err(error.into()),
    }
}

pub(super) async fn load_chain(
    client: &LbClient,
    counter: &str,
    date: &OptionExpiration,
) -> anyhow::Result<OptionChain> {
    let expire_date = date
        .expire_date
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("缺少期权到期日"))?;
    let response = match date.standard_attr.as_deref() {
        Some(attr) => {
            client
                .option_list_with_standard_attr(counter, expire_date, attr)
                .await
        }
        None => client.option_list(counter, expire_date).await,
    };
    let response = match response {
        Ok(response) => response,
        Err(error) if unsupported(&error) => return Ok(OptionChain::Unsupported),
        Err(error) => return Err(error.into()),
    };
    let mut rows = parse_strikes(response.data)?;
    complete_quotes(client, &mut rows).await;
    Ok(OptionChain::Strikes(rows))
}

async fn complete_quotes(client: &LbClient, rows: &mut [OptionStrike]) {
    let ids: Vec<_> = rows
        .iter()
        .flat_map(|row| {
            [
                (row.call_counter_id.as_deref(), row.call.as_ref()),
                (row.put_counter_id.as_deref(), row.put.as_ref()),
            ]
        })
        .filter_map(|(id, quote)| id.filter(|_| !quote.is_some_and(OptionQuote::is_complete)))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut fields = HashMap::new();
    for batch in ids.chunks(100) {
        match client.option_fields(batch).await {
            Ok(quotes) => fields.extend(
                quotes
                    .into_iter()
                    .filter_map(|quote| Some((quote.counter_id?, quote.field?))),
            ),
            Err(error) => {
                eprintln!("期权链批量报价加载失败：{error}");
                break;
            }
        }
    }
    for row in rows {
        for (id, quote) in [
            (&row.call_counter_id, &mut row.call),
            (&row.put_counter_id, &mut row.put),
        ] {
            if let Some(fields) = id.as_ref().and_then(|id| fields.get(id)) {
                quote.get_or_insert_with(OptionQuote::default).fill(fields);
            }
        }
    }
}

impl OptionQuote {
    fn is_complete(&self) -> bool {
        self.last_done.is_some()
            && self.chg.is_some()
            && self.open_interest.is_some()
            && self.volume.is_some()
            && (self.implied_volatility.is_some() || self.iv.is_some())
    }

    fn fill(&mut self, fields: &lb_client::proto::gateway::OptionFields) {
        let valid = |value: &Option<String>| {
            value
                .as_ref()
                .filter(|value| decimal(value).is_some())
                .cloned()
        };
        if self.last_done.is_none() {
            self.last_done = valid(&fields.last_done);
        }
        if self.chg.is_none()
            && let Some(last_done) = fields.last_done.as_deref().and_then(decimal)
            && let Some(prev_close) = fields.prev_close.as_deref().and_then(decimal)
            && prev_close > 0.
        {
            let change = last_done - prev_close;
            if change.is_finite() {
                self.chg = Some(format!("{change:+.2}"));
            }
        }
        if self.open_interest.is_none() {
            self.open_interest = fields.open_interest.map(|value| value.to_string());
        }
        if self.volume.is_none() {
            self.volume = fields.amount.map(|value| value.to_string());
        }
        if self.implied_volatility.is_none() && self.iv.is_none() {
            self.implied_volatility = valid(&fields.implied_volatility);
        }
    }
}

impl OptionActivity {
    pub(super) async fn load(client: &LbClient, counter: &str) -> Self {
        let (volume, bigorders, unusual_volume) = tokio::join!(
            client.option_volume_stats(counter),
            client.opchange_bigorders_for(counter),
            client.opchange_unusual_volume_for(counter),
        );
        Self {
            volume: volume.ok().and_then(|response| {
                let value = response.data.get("stats").cloned().unwrap_or(response.data);
                serde_json::from_value(value).ok()
            }),
            bigorders: read_alerts(bigorders),
            unusual_volume: read_alerts(unusual_volume),
        }
    }
}

fn read_alerts(
    result: lb_client::Result<lb_client::RestResponse<Value>>,
) -> Option<Vec<OptionAlert>> {
    let values = list_payload(result.ok()?.data, |data: Alerts| data.lists).ok()?;
    Some(decode_rows(values))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn orders_expirations_and_keeps_each_dates_contract_attribute() {
        let OptionExpirations { dates, selected } = parse_expirations(json!({
            "default_expire_date": "20261218",
            "expire_date_list": [
                {"expire_date": "2026-12-18", "standard_attr": "1"},
                {"expire_date": "2026-12-04", "standard_attr": 0},
                {"expire_date": {}, "standard_attr": null}
            ],
        }))
        .unwrap();
        assert_eq!(selected, 1);
        assert_eq!(dates[0].expire_date.as_deref(), Some("2026-12-04"));
        assert_eq!(dates[0].standard_attr.as_deref(), Some("0"));
        assert_eq!(dates[1].expire_date.as_deref(), Some("2026-12-18"));
        assert!(
            parse_expirations(json!({"expire_dates": []}))
                .unwrap()
                .dates
                .is_empty()
        );
        assert!(parse_expirations(json!({"expire_date_list": [null]})).is_err());
    }

    #[test]
    fn falls_back_to_the_earliest_listed_expiration_without_a_matching_default() {
        for data in [
            json!(["2026-12-18", "2026-12-04"]),
            json!({"expire_dates": ["2026-12-18", "2026-12-04"]}),
            json!({
                "expire_dates": ["2026-12-18", "2026-12-04"],
                "default_expire_date": "2026-12-25"
            }),
        ] {
            let OptionExpirations { dates, selected } = parse_expirations(data).unwrap();
            assert_eq!(dates[selected].expire_date.as_deref(), Some("2026-12-04"));
        }
    }

    #[test]
    fn sums_volume_only_from_valid_counts_without_overflow() {
        for (data, expected) in [
            (json!({"c": "120", "p": 34}), Some("154")),
            (json!({"c": 0, "p": "0"}), Some("0")),
            (json!({"c": 12}), None),
            (json!({"p": 12}), None),
            (json!({"c": -1, "p": 12}), None),
            (json!({"c": u64::MAX, "p": 1}), None),
            (json!({"total_volume": "42"}), Some("42")),
        ] {
            let volume: OptionVolume = serde_json::from_value(data).unwrap();
            assert_eq!(volume.total_volume().as_deref(), expected);
        }
    }

    #[test]
    fn preserves_valid_strike_and_quote_fields_when_neighbors_are_malformed() {
        let rows = parse_strikes(json!({
            "strike_price": [
                {"price": "200", "call": false},
                {"price": 195, "call_counter_id": "CALL", "call": {
                    "last_done": {"invalid": "type"},
                    "chg": "0.25",
                    "open_interest": null,
                    "volume": 0,
                    "iv": "23.40%"
                }},
                {"price": "n/a", "put": {"last_done": "3.15"}}
            ]
        }))
        .unwrap();
        assert_eq!(rows[0].price.as_deref(), Some("195"));
        let call = rows[0].call.as_ref().unwrap();
        assert_eq!(call.last_done, None);
        assert_eq!(call.chg.as_deref(), Some("0.25"));
        assert_eq!(call.volume.as_deref(), Some("0"));
        assert_eq!(call.iv.as_deref(), Some("23.40%"));
        assert!(rows[1].call.is_none());
        assert!(rows[2].price.is_none());
        assert_eq!(
            rows[2].put.as_ref().unwrap().last_done.as_deref(),
            Some("3.15")
        );
    }

    #[test]
    fn only_not_found_rest_responses_mean_unsupported() {
        let rest_error = |status: u16, code| LbError::Rest {
            endpoint: "/v4/gemini/option-list".into(),
            status: status.try_into().unwrap(),
            code,
        };
        assert!(unsupported(&rest_error(404, None)));
        assert!(unsupported(&rest_error(200, Some(404001))));
        assert!(!unsupported(&rest_error(403, None)));
        assert!(!unsupported(&rest_error(503, None)));
    }
}
