//! 热力图数据（官方 `market::heatmap::heatmap` 面板）。
//!
//! 数据源 `/v2/newmarket/global/industry_chart`（2026-11-30 实测 200）：
//! ```text
//! { all_industry_chg: "0.0227",
//!   items: [ { name, counter_id, chg, market_cap, market_weight,
//!              last_done, prev_close, amount, balance, balance_proportion,
//!              stocks: [ { name, counter_id, chg, market_cap, last_done,
//!                          prev_close, amplitude, this_year_chg,
//!                          turnover_rate, volume_rate } ] } ] }
//! ```
//!
//! 官方是 treemap：行业内个股按市值占块，颜色按涨跌（红涨绿跌）。
//! 着色维度官方支持五种（kvstore `heatmap:display_settings` 的 `value` 字段）：
//! price（涨跌）/ amplitude（振幅）/ this_year_chg / turnover_rate / volume_rate。

use lb_client::LbClient;
use serde::Deserialize;
use serde_json::Value;

pub const HEATMAP_CN_CONNECT: &str = "market_cn_connect";

/// 着色维度（官方 heatmap:display_settings.value 枚举）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HeatmapMetric {
    /// 涨跌幅（官方默认）
    #[default]
    Price,
    Amplitude,
    ThisYearChg,
    TurnoverRate,
    VolumeRate,
}

impl HeatmapMetric {
    pub fn label(self) -> &'static str {
        match self {
            Self::Price => "今日涨跌幅",
            Self::Amplitude => "振幅",
            Self::ThisYearChg => "今年涨跌",
            Self::TurnoverRate => "换手率",
            Self::VolumeRate => "量比",
        }
    }

    pub(crate) fn is_signed(self) -> bool {
        matches!(self, Self::Price | Self::ThisYearChg)
    }

    pub(crate) fn format_value(self, value: f64) -> String {
        match self {
            Self::VolumeRate => format!("{value:.2}×"),
            _ if value == 0.0 => "0.00%".into(),
            _ if self.is_signed() => format!("{:+.2}%", value * 100.0),
            _ => format!("{:.2}%", value * 100.0),
        }
    }

    pub const ALL: [Self; 5] = [
        Self::Price,
        Self::Amplitude,
        Self::ThisYearChg,
        Self::TurnoverRate,
        Self::VolumeRate,
    ];

    #[allow(dead_code)] // 预留：右键循环切换着色维度
    pub fn next(self) -> Self {
        let ix = Self::ALL.iter().position(|m| *m == self).unwrap_or(0);
        Self::ALL[(ix + 1) % Self::ALL.len()]
    }
}

#[derive(Debug, Clone, Default)]
#[allow(dead_code)] // all_industry_chg 留给顶栏汇总条
pub struct HeatmapData {
    pub all_industry_chg: Option<f64>,
    pub industries: Vec<HeatmapIndustry>,
}

/// 宽松字符串反序列化
fn de_opt_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value: Option<Value> = serde::Deserialize::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::String(s)) => Some(s),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    })
}

/// 字符串/数字两用 f64 反序列化（官方接口数值字段两种形态混用）
fn de_opt_f64<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value: Option<Value> = serde::Deserialize::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.parse::<f64>().ok(),
        _ => None,
    }
    .filter(|value| value.is_finite()))
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)] // 官方形状全量建模，UI 用子集
pub struct HeatmapIndustry {
    pub name: String,
    #[serde(default)]
    pub counter_id: String,
    /// 行业涨跌幅（小数，如 -0.0130 = -1.30%）
    #[serde(default, deserialize_with = "de_opt_f64")]
    pub chg: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    pub market_cap: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    pub market_weight: Option<f64>,
    #[serde(default)]
    pub stocks: Vec<HeatmapStock>,
}

impl HeatmapIndustry {
    pub(crate) fn header_change(&self) -> Option<f64> {
        self.chg.or_else(|| {
            let (change, weight) = self
                .stocks
                .iter()
                .filter_map(|stock| Some((stock.chg?, stock.weight())))
                .fold(
                    (0.0, 0.0),
                    |(change, weight), (stock_change, stock_weight)| {
                        (change + stock_change * stock_weight, weight + stock_weight)
                    },
                );
            (weight > 0.0).then(|| change / weight)
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)] // 官方形状全量建模，UI 用子集
pub struct HeatmapStock {
    pub name: String,
    #[serde(default)]
    pub counter_id: String,
    #[serde(default, deserialize_with = "de_opt_f64")]
    pub chg: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    pub market_cap: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    pub last_done: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    pub prev_close: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    pub amplitude: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    pub this_year_chg: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    pub turnover_rate: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    pub volume_rate: Option<f64>,
}

impl HeatmapStock {
    /// 当前着色维度下的数值（渲染 + 排序共用）
    pub fn metric_value(&self, metric: HeatmapMetric) -> Option<f64> {
        match metric {
            HeatmapMetric::Price => self.chg,
            HeatmapMetric::Amplitude => self.amplitude,
            HeatmapMetric::ThisYearChg => self.this_year_chg,
            HeatmapMetric::TurnoverRate => self.turnover_rate,
            HeatmapMetric::VolumeRate => self.volume_rate,
        }
    }

    /// 块面积权重（市值，官方 size_by 默认）
    pub fn weight(&self) -> f64 {
        self.market_cap.unwrap_or(0.0).max(0.0)
    }
}

pub(super) async fn load(client: &LbClient, market: &str) -> Option<HeatmapData> {
    let response = if market == HEATMAP_CN_CONNECT {
        client
            .get_raw(
                "/v2/newmarket/global/industry_chart",
                &[
                    ("market", "CN"),
                    ("index_key", HEATMAP_CN_CONNECT),
                    ("limit", "20"),
                ],
            )
            .await
    } else {
        client.industry_heatmap(market).await
    };
    let response = match response {
        Ok(response) => response,
        Err(error) => {
            eprintln!("热力图请求失败：{error}");
            return None;
        }
    };
    decode(response.data)
}

pub(super) fn decode(data: Value) -> Option<HeatmapData> {
    #[derive(Deserialize)]
    struct Wire {
        #[serde(default, deserialize_with = "de_opt_string")]
        all_industry_chg: Option<String>,
        items: Vec<HeatmapIndustry>,
    }
    let wire: Wire = serde_json::from_value(data).ok()?;
    Some(HeatmapData {
        all_industry_chg: wire.all_industry_chg.and_then(|v| v.parse::<f64>().ok()),
        industries: wire.items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn decodes_official_shape() {
        let data = json!({
            "all_industry_chg": "0.0227",
            "items": [{
                "name": "多元化银行", "counter_id": "BK/SH/IN40239",
                "chg": "-0.0130", "market_cap": "16482837898073",
                "market_weight": "0.1406", "last_done": "1789.60",
                "prev_close": "1813.11",
                "stocks": [{
                    "name": "建设银行", "counter_id": "ST/SH/601939",
                    "chg": "-0.0064", "market_cap": "3225532703389",
                    "amplitude": "0.0306", "this_year_chg": "0.3584",
                    "turnover_rate": "0.0228", "volume_rate": "0.00"
                }]
            }]
        });
        let heatmap = decode(data).expect("decode");
        assert_eq!(heatmap.industries.len(), 1);
        assert_eq!(heatmap.industries[0].name, "多元化银行");
        assert_eq!(heatmap.industries[0].header_change(), Some(-0.013));
        assert_eq!(heatmap.all_industry_chg, Some(0.0227));
        let stock = &heatmap.industries[0].stocks[0];
        assert_eq!(stock.name, "建设银行");
        assert_eq!(stock.metric_value(HeatmapMetric::Amplitude), Some(0.0306));
        assert_eq!(stock.metric_value(HeatmapMetric::ThisYearChg), Some(0.3584));
        assert_eq!(stock.weight(), 3_225_532_703_389.0);
    }

    #[test]
    fn missing_industry_change_uses_quoted_members_only() {
        let heatmap = decode(json!({"items": [{"name": "行业", "chg": "", "stocks": [
            {"name": "甲", "market_cap": "3", "chg": "0.02"},
            {"name": "乙", "market_cap": "1", "chg": "-0.02"},
            {"name": "丙", "market_cap": "10"}
        ]}, {"name": "无报价"}]}))
        .unwrap();
        assert!((heatmap.industries[0].header_change().unwrap() - 0.01).abs() < 1e-9);
        assert_eq!(heatmap.industries[1].header_change(), None);
    }

    #[test]
    fn empty_items_means_no_data() {
        assert!(decode(json!({"items": []})).unwrap().industries.is_empty());
        assert!(decode(json!({})).is_none());
    }

    #[test]
    fn metric_labels_report_volume_ratio_as_a_multiple() {
        assert_eq!(HeatmapMetric::VolumeRate.format_value(1.5), "1.50×");
        assert_eq!(HeatmapMetric::TurnoverRate.format_value(0.015), "1.50%");
        assert_eq!(HeatmapMetric::Price.format_value(-0.015), "-1.50%");
        assert_eq!(HeatmapMetric::Price.format_value(0.0033), "+0.33%");
        assert_eq!(HeatmapMetric::Price.format_value(-0.0), "0.00%");
    }

    #[test]
    fn metric_labels_round_trip() {
        assert_eq!(HeatmapMetric::default().label(), "今日涨跌幅");
        let next = HeatmapMetric::Price.next();
        assert_eq!(next, HeatmapMetric::Amplitude);
        assert_eq!(next.label(), "振幅");
        // 循环一周回到原点
        let mut m = HeatmapMetric::Price;
        for _ in 0..5 {
            m = m.next();
        }
        assert_eq!(m, HeatmapMetric::Price);
    }
}
