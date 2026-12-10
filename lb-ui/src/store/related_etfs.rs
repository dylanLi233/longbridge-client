use std::sync::Arc;

use gpui_kit::SharedString;
use lb_client::{LbClient, desktop_counter_id};
use serde::Deserialize;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum EtfCategory {
    #[default]
    Long,
    Short,
    Holding,
}

impl EtfCategory {
    pub(crate) const ALL: [Self; 3] = [Self::Long, Self::Short, Self::Holding];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Long => "做多",
            Self::Short => "做空",
            Self::Holding => "被动持有",
        }
    }
}

#[derive(Clone, Deserialize)]
pub(crate) struct RelatedEtf {
    pub(crate) name: SharedString,
    #[serde(alias = "ticker", alias = "code")]
    pub(crate) code: SharedString,
    #[serde(default)]
    pub(crate) leverage_ratio: Option<SharedString>,
    #[serde(default)]
    pub(crate) position_ratio: Option<SharedString>,
    #[serde(default)]
    pub(crate) report_date: Option<SharedString>,
    #[serde(default)]
    pub(crate) market: Option<SharedString>,
}

type Rows = Arc<[RelatedEtf]>;

pub(crate) struct RelatedEtfs {
    directional: Result<(Rows, Rows), String>,
    holdings: Result<Rows, String>,
}

impl RelatedEtfs {
    pub(crate) fn rows(&self, category: EtfCategory) -> Result<&Rows, &str> {
        match category {
            EtfCategory::Long => self.directional.as_ref().map(|(long, _)| long),
            EtfCategory::Short => self.directional.as_ref().map(|(_, short)| short),
            EtfCategory::Holding => self.holdings.as_ref(),
        }
        .map_err(String::as_str)
    }
}

#[derive(Deserialize)]
struct DirectionalList {
    list: Vec<DirectionalEtf>,
}

#[derive(Deserialize)]
struct DirectionalEtf {
    #[serde(flatten)]
    etf: RelatedEtf,
    positioning: Positioning,
}

#[derive(Deserialize)]
enum Positioning {
    Long,
    Short,
}

#[derive(Deserialize)]
struct HoldingList {
    lists: Vec<RelatedEtf>,
}

pub(super) async fn load(client: &LbClient, symbol: &str) -> RelatedEtfs {
    let counter_id = desktop_counter_id(symbol);
    let (directional, holdings) = tokio::join!(
        client.leveraged_etfs_by_underlying(&counter_id),
        client.etfs_holding_stock(&counter_id),
    );
    RelatedEtfs {
        directional: directional
            .map_err(|error| super::live::session_error_detail(&error))
            .and_then(|response| {
                decode_directional(response.data).map_err(|_| "做多与做空 ETF 响应格式错误".into())
            }),
        holdings: holdings
            .map_err(|error| super::live::session_error_detail(&error))
            .and_then(|response| {
                serde_json::from_value::<HoldingList>(response.data)
                    .map(|data| data.lists.into())
                    .map_err(|_| "持仓 ETF 响应格式错误".into())
            }),
    }
}

fn decode_directional(data: serde_json::Value) -> serde_json::Result<(Rows, Rows)> {
    let mut long = Vec::new();
    let mut short = Vec::new();
    for row in serde_json::from_value::<DirectionalList>(data)?.list {
        match row.positioning {
            Positioning::Long => long.push(row.etf),
            Positioning::Short => short.push(row.etf),
        }
    }
    Ok((long.into(), short.into()))
}

#[cfg(test)]
impl RelatedEtfs {
    pub(super) fn fixture() -> Self {
        Self {
            directional: decode_directional(serde_json::json!({"list": [
                {"ticker": "AAPU", "name": "Apple Long ETF", "leverage_ratio": "2", "positioning": "Long"},
                {"ticker": "AAPD", "name": "Apple Short ETF", "leverage_ratio": "-1", "positioning": "Short"}
            ]})).map_err(|error| error.to_string()),
            holdings: Ok(serde_json::from_value::<HoldingList>(serde_json::json!({"lists": [
                {"code": "VOO", "name": "S&P 500 ETF", "position_ratio": "6.5", "report_date": "2026.11.30"}
            ]})).unwrap().lists.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn separates_directions_and_keeps_holding_fields() {
        let etfs = RelatedEtfs::fixture();
        assert_eq!(
            etfs.rows(EtfCategory::Long).unwrap()[0].code.as_ref(),
            "AAPU"
        );
        assert_eq!(
            etfs.rows(EtfCategory::Short).unwrap()[0]
                .leverage_ratio
                .as_deref(),
            Some("-1")
        );
        assert_eq!(
            etfs.rows(EtfCategory::Holding).unwrap()[0]
                .position_ratio
                .as_deref(),
            Some("6.5")
        );
    }

    #[test]
    fn distinguishes_empty_results_from_bad_payloads() {
        let (long, short) = decode_directional(json!({"list":[]})).unwrap();
        assert!(long.is_empty() && short.is_empty());
        assert!(decode_directional(json!({})).is_err());
        assert!(
            decode_directional(json!({"list":[{"ticker":"A","name":"ETF","positioning":"Other"}]}))
                .is_err()
        );
        assert!(
            serde_json::from_value::<HoldingList>(json!({"lists":[]}))
                .unwrap()
                .lists
                .is_empty()
        );
        assert!(serde_json::from_value::<HoldingList>(json!({"list":[]})).is_err());
    }
}
