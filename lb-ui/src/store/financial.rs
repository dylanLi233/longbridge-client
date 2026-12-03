//! 个股右侧栏「财务中心」面板数据（官方面板名 `financial-hub`）。
//!
//! 数据源（2026-11-30 用 `examples/finhub_probe.rs` 实测全部 200，只吃 counter_id）：
//! - `/v1/stock-info/panorama`                公司简介/行业归属/概念
//! - `/v2/stock-info/security-ratings`        综合评级（multi_letter/industry_rank 等）
//! - `/v2/stock-info/latest-fin-view`         最新财报速览（实际 vs 预期 + 下次财报日）
//! - `/v2/stock-info/financial-consensus`     一致预期（各项指标预期值）
//! - `/v1/stock-info/ranking-in-industry`     行业内排名（营收/净利/ROE/股息率）
//! - `/v1/stock-info/get_company_dividends_info`           分红历史
//! - `/v1/stock-info/get_shareholder_return_overview`      股东回报总览 + 历史
//!
//! 每个接口独立成 RemoteData，失败互不拖累 —— 官方面板也是分块各自加载。

use lb_client::{LbClient, desktop_counter_id};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Default)]
pub struct FinancialHub {
    /// 公司全景（名称/简介/行业归属/概念）
    pub panorama: Option<Panorama>,
    /// 综合评级
    pub ratings: Option<SecurityRatings>,
    /// 最新财报速览
    pub latest_fin: Option<LatestFinView>,
    /// 行业排名
    pub ranking: Option<IndustryRanking>,
    /// 股东回报（总览 + 按年）
    pub shareholder_return: Option<ShareholderReturn>,
}

/// `/v1/stock-info/panorama`
#[derive(Debug, Clone, Deserialize)]
pub struct Panorama {
    #[serde(default)]
    pub belonged_industry: Option<Value>,
    #[serde(default)]
    pub logo: Option<Value>,
}

impl Panorama {
    pub fn industry_rank_text(&self) -> Option<String> {
        let industry = self.belonged_industry.as_ref()?;
        let rank = industry.get("rank")?.as_u64()?;
        let total = industry.get("stock_num")?.as_u64()?;
        let rise = industry.get("rise_num")?.as_u64()?;
        let fall = industry.get("fall_num")?.as_u64()?;
        Some(format!("第 {rank}/{total} 名 · 行业内涨 {rise} 跌 {fall}"))
    }

    pub fn intro(&self) -> Option<&str> {
        self.logo.as_ref()?.get("intro").and_then(Value::as_str)
    }
}

/// `/v2/stock-info/security-ratings`
#[derive(Debug, Clone, Deserialize)]
pub struct SecurityRatings {
    #[serde(default)]
    pub multi_letter: Option<String>,
    #[serde(default)]
    pub multi_score: Option<Value>,
    #[serde(default)]
    pub industry_rank: Option<u64>,
    #[serde(default)]
    pub industry_total: Option<u64>,
    #[serde(default)]
    pub invest_style_description: Option<String>,
}

/// `/v2/stock-info/latest-fin-view`
#[derive(Debug, Clone, Deserialize)]
pub struct LatestFinView {
    #[serde(default)]
    pub report_title: Option<String>,
    /// 服务端已写好的财报概要（中文一句话），直接展示
    #[serde(default)]
    pub report_desc: Option<String>,
    #[serde(default)]
    pub revenue: Option<FinMetric>,
    #[serde(default)]
    pub eps: Option<FinMetric>,
    #[serde(default)]
    pub upcoming: Option<Value>,
}

impl LatestFinView {
    pub fn upcoming_text(&self) -> Option<String> {
        let upcoming = self.upcoming.as_ref()?;
        let date = upcoming.get("rpt_date")?.as_str()?;
        Some(format!("下次财报：{date}"))
    }
}

/// 财报速览里的单个指标（营收/EBIT/EPS）
#[derive(Debug, Clone, Deserialize)]
pub struct FinMetric {
    #[serde(default)]
    pub actual: Option<String>,
    #[serde(default)]
    pub actual_yoy: Option<String>,
    #[serde(default)]
    pub compare: Option<String>,
}

impl FinMetric {
    /// beat_est = 超预期（红），miss_est = 不及预期（绿）；中国配色语义
    pub fn beat(&self) -> Option<bool> {
        match self.compare.as_deref()? {
            "beat_est" => Some(true),
            "miss_est" => Some(false),
            _ => None,
        }
    }
}

/// `/v1/stock-info/ranking-in-industry`
#[derive(Debug, Clone, Deserialize)]
pub struct IndustryRanking {
    #[serde(default)]
    pub total: Option<u64>,
    #[serde(default)]
    pub indicators: Vec<RankingIndicator>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RankingIndicator {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub ranking: Option<u64>,
}

/// `/v1/stock-info/get_shareholder_return_overview`
#[derive(Debug, Clone, Deserialize)]
pub struct ShareholderReturn {
    #[serde(default)]
    pub shareholder_yield: Option<Value>,
    #[serde(default)]
    pub shareholder_yield_history: Vec<Value>,
}

impl ShareholderReturn {
    pub fn total_yield(&self) -> Option<&str> {
        self.shareholder_yield
            .as_ref()?
            .get("total_shareholder_yield")
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
    }

    pub fn dividend_yield(&self) -> Option<&str> {
        self.shareholder_yield
            .as_ref()?
            .get("dividend_yield")
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
    }

    /// 按年回撤 [年度, 总回报]，只留有值的年份
    pub fn history(&self) -> Vec<(String, String)> {
        self.shareholder_yield_history
            .iter()
            .filter_map(|row| {
                let year = row.get("fiscal_year")?.as_str()?.to_owned();
                let total = row
                    .get("total_shareholder_yield")?
                    .as_str()
                    .filter(|v| !v.is_empty())?
                    .to_owned();
                Some((year, total))
            })
            .collect()
    }
}

fn number_text(value: Option<&str>) -> String {
    // "171355138508" → 1713.6 亿 的简短人类可读格式由 UI 层处理，这里原样返回
    value.unwrap_or_default().to_owned()
}

pub(super) async fn load(client: &LbClient, symbol: &str) -> Option<FinancialHub> {
    let counter_id = desktop_counter_id(symbol);
    let mut hub = FinancialHub::default();

    if let Ok(response) = client.stock_info_panorama(&counter_id).await {
        hub.panorama = serde_json::from_value(response.data).ok();
    }
    if let Ok(response) = client.stock_info_security_ratings(&counter_id).await {
        hub.ratings = serde_json::from_value(response.data).ok();
    }
    if let Ok(response) = client.stock_info_latest_fin_view(&counter_id).await {
        hub.latest_fin = serde_json::from_value(response.data).ok();
    }
    if let Ok(response) = client.stock_info_ranking_in_industry(&counter_id).await {
        hub.ranking = serde_json::from_value(response.data).ok();
    }
    if let Ok(response) = client.stock_info_shareholder_return(&counter_id).await {
        hub.shareholder_return = serde_json::from_value(response.data).ok();
    }

    // 全空说明接口层全挂（未登录/网络），让上层按失败处理
    let _ = number_text(None);
    (hub.panorama.is_some()
        || hub.ratings.is_some()
        || hub.latest_fin.is_some()
        || hub.ranking.is_some()
        || hub.shareholder_return.is_some())
    .then_some(hub)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn decodes_panorama_industry_and_intro() {
        let data = json!({
            "belonged_industry": {
                "counter_id": "BK/SH/IN40161", "name": "酿酒业", "rank": 1,
                "rise_num": 25, "fall_num": 6, "stock_num": 31
            },
            "logo": {"intro": "中国白酒第一品牌", "name": "贵州茅台"}
        });
        let panorama: Panorama = serde_json::from_value(data).unwrap();
        assert_eq!(
            panorama.industry_rank_text().as_deref(),
            Some("第 1/31 名 · 行业内涨 25 跌 6")
        );
        assert_eq!(panorama.intro(), Some("中国白酒第一品牌"));
    }

    #[test]
    fn decodes_latest_fin_view_metrics_and_upcoming() {
        let data = json!({
            "report_title": "2026 年 Q3 财报",
            "report_desc": "概要：贵州茅台（600519）的营业收入是 403 亿（+1.15%），不及预期",
            "currency": "CNY",
            "revenue": {
                "actual": "40267482690.0000", "actual_yoy": "1.15",
                "compare": "miss_est", "desc": "不及预期"
            },
            "eps": {"actual": "15.9600", "actual_yoy": "3.97", "compare": "beat_est"},
            "upcoming": {"rpt_date": "2027 年 4 月 2 日"}
        });
        let view: LatestFinView = serde_json::from_value(data).unwrap();
        assert_eq!(view.revenue.as_ref().and_then(FinMetric::beat), Some(false));
        assert_eq!(view.eps.as_ref().and_then(FinMetric::beat), Some(true));
        assert_eq!(
            view.upcoming_text().as_deref(),
            Some("下次财报：2027 年 4 月 2 日")
        );
        assert_eq!(view.report_title.as_deref(), Some("2026 年 Q3 财报"));
    }

    #[test]
    fn decodes_shareholder_return_history_filtering_empty() {
        let data = json!({
            "shareholder_yield": {"total_shareholder_yield": "3.87%", "dividend_yield": "3.53%"},
            "shareholder_yield_history": [
                {"fiscal_year": "FY 2021", "total_shareholder_yield": "1.06%"},
                {"fiscal_year": "FY 2022", "total_shareholder_yield": ""},
                {"fiscal_year": "FY 2023", "total_shareholder_yield": "1.79%"}
            ]
        });
        let ret: ShareholderReturn = serde_json::from_value(data).unwrap();
        assert_eq!(ret.total_yield(), Some("3.87%"));
        assert_eq!(ret.dividend_yield(), Some("3.53%"));
        let history = ret.history();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0], ("FY 2021".to_owned(), "1.06%".to_owned()));
    }
}
