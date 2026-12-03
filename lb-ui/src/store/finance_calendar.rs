//! 财报日历（官方 `crates/earnings_calendar`：panel / grid / list / stock_popover 四块）。
//!
//! 2026-12-01 对齐二进制 + TRACE 日志：
//! - `POST /v1/stock_info/finance_calendar/date_point`：一周每天 count（周卡片的 `+N`）
//! - `POST /v2/stock_info/finance_calendar`：`count` 是**每天几条**（周卡片摘要 3 条；
//!   展开某天时 count = 那天总数，`date == date_end` 单日全量）
//! - `GET  /v1/stock_info/finance_calendar/industry`：行业筛选项
//!
//! **不需要 trade token**，只要 POST 签名对。

use chrono::{Datelike as _, Months, NaiveDate};
use lb_client::{LbClient, RestResponse};
use serde::Deserialize;
use serde_json::Value;

use crate::prefs::MarketFilter;

pub(super) fn market_codes(market: MarketFilter) -> &'static [&'static str] {
    match market {
        MarketFilter::All => &["US", "HK", "CN", "SG"],
        MarketFilter::Us => &["US"],
        MarketFilter::Hk => &["HK"],
        MarketFilter::Cn => &["CN"],
        MarketFilter::Sh => &["SH"],
        MarketFilter::Sz => &["SZ"],
        MarketFilter::Sg => &["SG"],
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CalendarView {
    #[default]
    Week,
    Month,
}

impl CalendarView {
    pub fn label(self) -> &'static str {
        match self {
            Self::Week => "周",
            Self::Month => "月",
        }
    }

    pub fn range(self, date: &str) -> (String, String) {
        match self {
            Self::Week => {
                let start = week_start(date);
                let end = add_days(&start, 6);
                (start, end)
            }
            Self::Month => {
                let start = NaiveDate::parse_from_str(date, "%Y-%m-%d")
                    .ok()
                    .and_then(|date| date.with_day(1));
                match start.and_then(|start| {
                    let end = start.checked_add_months(Months::new(1))?.pred_opt()?;
                    Some((start.to_string(), end.to_string()))
                }) {
                    Some(range) => range,
                    None => (date.to_owned(), date.to_owned()),
                }
            }
        }
    }

    pub fn shift(self, date: &str, delta: i32) -> String {
        match self {
            Self::Week => add_days(date, i64::from(delta) * 7),
            Self::Month => {
                let (start, _) = self.range(date);
                NaiveDate::parse_from_str(&start, "%Y-%m-%d")
                    .ok()
                    .and_then(|start| {
                        let months = Months::new(delta.unsigned_abs());
                        if delta < 0 {
                            start.checked_sub_months(months)
                        } else {
                            start.checked_add_months(months)
                        }
                    })
                    .map_or(start, |date| date.to_string())
            }
        }
    }
}

/// 一条财报事件（公司 × 日期）
#[derive(Clone, Debug, Deserialize)]
pub struct CalendarEntry {
    #[serde(default)]
    pub counter_id: String,
    #[serde(default)]
    pub counter_name: String,
    /// "2026 财年第 3 季度业绩披露"
    #[serde(default)]
    pub content: String,
    /// "2026.11.30 (美东)" / "今天 2026.12.01"
    #[serde(default)]
    pub date: String,
    /// "盘后" / "盘前" / ""
    #[serde(default)]
    pub date_type: String,
    #[serde(default)]
    pub market: String,
    /// 头像 URL
    #[serde(default)]
    pub icon: String,
    /// 实际/预期 营收/EPS
    #[serde(default)]
    pub data_kv: Vec<DataKv>,
    #[serde(default)]
    pub ext: Option<Ext>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct DataKv {
    /// estimate_eps / estimate_revenue / actual_eps / actual_revenue
    #[serde(default, rename = "type")]
    pub kind: String,
    /// 显示值（"5.98 亿"），"--" 表示无
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub value_raw: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Ext {
    /// "(美东)" / ""
    #[serde(default)]
    pub date_zone: String,
    /// "食品分销商"
    #[serde(default)]
    pub industry: String,
    #[serde(default)]
    pub local_date: String,
    #[serde(default)]
    pub financial_report: Option<FinancialReport>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct FinancialReport {
    #[serde(default)]
    pub fiscal_year: String,
    /// "3" = Q3
    #[serde(default)]
    pub period: String,
    /// "qf" = 季报
    #[serde(default)]
    pub period_type: String,
}

impl CalendarEntry {
    /// 用户口径 symbol：`ST/SH/601091` → `601091.SH`
    pub fn symbol(&self) -> String {
        let parts: Vec<&str> = self.counter_id.split('/').collect();
        match parts.as_slice() {
            ["ST", market, ticker] => format!("{ticker}.{market}"),
            _ => self.counter_id.clone(),
        }
    }

    fn kv(&self, kind: &str) -> &str {
        self.data_kv
            .iter()
            .find(|kv| kv.kind == kind)
            .map(|kv| kv.value.as_str())
            .unwrap_or("--")
    }

    pub fn actual_revenue(&self) -> &str {
        self.kv("actual_revenue")
    }
    pub fn estimate_revenue(&self) -> &str {
        self.kv("estimate_revenue")
    }
    pub fn actual_eps(&self) -> &str {
        self.kv("actual_eps")
    }
    pub fn estimate_eps(&self) -> &str {
        self.kv("estimate_eps")
    }

    /// 股票代码（`ST/US/WILCF` → `WILCF`）
    pub fn ticker(&self) -> &str {
        self.counter_id.rsplit('/').next().unwrap_or(&self.counter_id)
    }

    /// 头像首字母（没 icon 时用）
    pub fn initial(&self) -> char {
        self.counter_name
            .chars()
            .find(|c| c.is_alphanumeric())
            .unwrap_or('?')
    }
}

/// 某天
#[derive(Clone, Debug, Deserialize)]
pub struct CalendarDay {
    /// `date_point` 每天有；`v2` 的 group 由 load 填
    #[serde(default)]
    pub date: String,
    pub count: usize,
    #[serde(default)]
    pub infos: Vec<CalendarEntry>,
}

/// 一周：每天 count（周卡片 `+N`）
#[derive(Clone, Debug, Default)]
pub struct CalendarWeek {
    pub days: Vec<CalendarDay>,
}

impl CalendarWeek {
    pub fn count_of(&self, date: &str) -> usize {
        self.days
            .iter()
            .find(|d| d.date == date)
            .map(|d| d.count)
            .unwrap_or(0)
    }
}

/// 一周：每天 3 条摘要（周卡片里的公司）
#[derive(Clone, Debug, Default)]
pub struct CalendarWeekPreview {
    pub days: Vec<CalendarDay>,
}

/// 某天全量（展开）
#[derive(Clone, Debug, Default)]
pub struct CalendarDayFull {
    pub date: String,
    pub entries: Vec<CalendarEntry>,
}

/// 行业筛选项
#[derive(Clone, Debug, Deserialize)]
pub struct Industry {
    pub industry_id: String,
    pub industry_name: String,
}

/// `date_point` 的 key 是 `items`，`v2` 的 key 是 `list`，两个都认
fn decode_days(data: &Value) -> Vec<CalendarDay> {
    let root = data.get("data").unwrap_or(data);
    root.get("items")
        .or_else(|| root.get("list"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|d| serde_json::from_value(d.clone()).ok())
                .collect()
        })
        .unwrap_or_default()
}

pub(super) async fn load_week(
    client: &LbClient,
    start: &str,
    end: &str,
    markets: &[&str],
) -> Option<CalendarWeek> {
    match client.finance_calendar_date_points(start, end, markets).await {
        Ok(response) => Some(CalendarWeek { days: decode_days(&response.data) }),
        Err(error) => {
            eprintln!("财报日历（周）请求失败：{error}");
            None
        }
    }
}

/// 一周每天摘要（周卡片里显示的 3 家）
pub(super) async fn load_week_preview(
    client: &LbClient,
    start: &str,
    end: &str,
    markets: &[&str],
) -> Option<CalendarWeekPreview> {
    let response: RestResponse<Value> = match client
        .finance_calendar_list(start, end, 3, markets)
        .await
    {
        Ok(response) => response,
        Err(error) => {
            eprintln!("财报日历（周摘要）请求失败：{error}");
            return None;
        }
    };
    let top_date = response
        .data
        .get("date")
        .and_then(Value::as_str)
        .unwrap_or(start)
        .to_owned();
    let mut days = decode_days(&response.data);
    for (i, d) in days.iter_mut().enumerate() {
        if d.date.is_empty() {
            d.date = add_days(&top_date, i as i64);
        }
    }
    Some(CalendarWeekPreview { days })
}

/// 某天全量（count = 那天总数）
pub(super) async fn load_day(
    client: &LbClient,
    date: &str,
    count: usize,
    markets: &[&str],
) -> Option<CalendarDayFull> {
    let response: RestResponse<Value> = match client
        .finance_calendar_list(date, date, count.max(1), markets)
        .await
    {
        Ok(response) => response,
        Err(error) => {
            eprintln!("财报日历（日）请求失败：{error}");
            return None;
        }
    };
    let mut days = decode_days(&response.data);
    let entries = days
        .first_mut()
        .map(|d| std::mem::take(&mut d.infos))
        .unwrap_or_default();
    Some(CalendarDayFull {
        date: date.to_owned(),
        entries,
    })
}

pub(super) async fn load_industries(client: &LbClient) -> Option<Vec<Industry>> {
    match client.finance_calendar_industries().await {
        Ok(response) => {
            let root = response.data.get("data").unwrap_or(&response.data);
            Some(
                root.get("items")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|i| serde_json::from_value(i.clone()).ok())
                            .collect()
                    })
                    .unwrap_or_default(),
            )
        }
        Err(error) => {
            eprintln!("财报日历（行业）请求失败：{error}");
            None
        }
    }
}

/// 今天 `YYYY-MM-DD`（本地时区）
pub fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_date(secs)
}

/// Unix 秒 → `YYYY-MM-DD`（UTC+8 固定，中国用户）
pub fn format_date(unix_secs: u64) -> String {
    let days = (unix_secs + 8 * 3600) / 86400;
    civil_from_days(days as i64)
}

/// Howard Hinnant 的 days→civil 算法
fn civil_from_days(z: i64) -> String {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// `YYYY-MM-DD` 加 n 天
pub fn add_days(date: &str, n: i64) -> String {
    let parts: Vec<i64> = date.split('-').filter_map(|s| s.parse().ok()).collect();
    if parts.len() != 3 {
        return date.to_owned();
    }
    civil_from_days(days_from_civil(parts[0], parts[1], parts[2]) + n)
}

/// 周日（0）..周六（6）
pub fn weekday(date: &str) -> usize {
    let parts: Vec<i64> = date.split('-').filter_map(|s| s.parse().ok()).collect();
    if parts.len() != 3 {
        return 0;
    }
    let days = days_from_civil(parts[0], parts[1], parts[2]);
    // 1970-01-01 是周四（4）
    ((days + 4).rem_euclid(7)) as usize
}

/// 所在周的周日（周视图第一天）
pub fn week_start(date: &str) -> String {
    let wd = weekday(date) as i64;
    add_days(date, -wd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn date_math_round_trips() {
        assert_eq!(format_date(1796117099), "2026-12-01");
        assert_eq!(add_days("2026-12-01", -1), "2026-11-30");
        assert_eq!(add_days("2026-12-31", 1), "2027-01-01");
        assert_eq!(add_days("2024-02-28", 1), "2024-02-29", "闰年");
        assert_eq!(weekday("2026-12-01"), 2, "周二");
        assert_eq!(weekday("2026-11-29"), 0, "周日");
        assert_eq!(week_start("2026-12-01"), "2026-11-29");
        assert_eq!(week_start("2026-11-29"), "2026-11-29");
    }

    #[test]
    fn calendar_period_crosses_month_and_year_boundaries() {
        assert_eq!(
            CalendarView::Week.range("2026-12-01"),
            ("2026-11-29".to_owned(), "2026-12-05".to_owned()),
        );
        assert_eq!(
            CalendarView::Month.range("2024-02-12"),
            ("2024-02-01".to_owned(), "2024-02-29".to_owned()),
        );
        assert_eq!(CalendarView::Week.shift("2026-12-29", 1), "2027-01-05");
        assert_eq!(CalendarView::Month.shift("2026-12-31", 1), "2027-01-01");
        assert_eq!(CalendarView::Month.shift("2026-01-31", -1), "2025-12-01");
    }

    #[test]
    fn decodes_official_shapes() {
        let week = json!({"items":[
            {"date":"2026-11-30","count":11,"infos":[{"counter_id":"ST/US/CHA","market":"US","content":"","counter_name":"霸王茶姬","date_type":"","date":"","chart_uid":"","data_kv":[],"type":"","datetime":"0","icon":"","star":0,"live":null,"id":"1"}]}
        ]});
        let days = decode_days(&week);
        assert_eq!(days[0].count, 11);
        assert_eq!(days[0].infos[0].counter_name, "霸王茶姬");

        let list = json!({"date":"2026-11-29","next_date":"2026-12-02","result":{},
            "list":[{"count":1,"infos":[{"counter_id":"ST/SH/601091","counter_name":"沈鼓集团","content":"2026 财年第 3 季度业绩披露","date":"2026.12.01","date_type":"盘后",
                "data_kv":[{"type":"estimate_eps","value":"0.35","value_raw":""},{"type":"actual_revenue","value":"5.98 亿","value_raw":""}],"icon":"https://x/y.png",
                "ext":{"date_zone":"(美东)","industry":"食品分销商","local_date":"2026-11-29","financial_report":{"fiscal_year":"2026","period":"3","period_type":"qf"}}}]}]});
        let days = decode_days(&list);
        let e = &days[0].infos[0];
        assert_eq!(e.symbol(), "601091.SH");
        assert_eq!(e.ticker(), "601091");
        assert_eq!(e.date_type, "盘后");
        assert_eq!(e.estimate_eps(), "0.35");
        assert_eq!(e.actual_revenue(), "5.98 亿");
        assert_eq!(e.actual_eps(), "--", "缺的 kv 显示 --");
        assert_eq!(e.icon, "https://x/y.png");
        assert_eq!(e.ext.as_ref().unwrap().industry, "食品分销商");
        assert!(days[0].date.is_empty(), "v2 group 不带日期，由 load 填");
        assert_eq!(e.initial(), '沈');
    }
}
