use gpui_kit::SharedString;
use lb_client::{LbClient, desktop_counter_id};
use serde::Deserialize;

use super::{live::session_error_detail, market_overview::MarketDistribution};

#[derive(Deserialize)]
pub(crate) struct CompanyProfile {
    basic_info: BasicInfo,
    company_profile: CompanyFacts,
    #[serde(skip)]
    overview: Option<CompanyOverview>,
}

#[derive(Deserialize)]
struct BasicInfo {
    name: Option<SharedString>,
    profile: Option<SharedString>,
    intro: Option<SharedString>,
    industry: Option<Industry>,
}

#[derive(Deserialize)]
struct Industry {
    counter_id: Option<String>,
    name: Option<SharedString>,
}

#[derive(Deserialize)]
struct CompanyFacts {
    company_name: Option<SharedString>,
    location: Option<SharedString>,
    address: Option<SharedString>,
    webpage: Option<SharedString>,
    company_desc: Option<SharedString>,
}

#[derive(Deserialize)]
struct CompanyOverview {
    company_name: Option<SharedString>,
    founded: Option<SharedString>,
    market: Option<SharedString>,
    manager: Option<SharedString>,
    year_end: Option<SharedString>,
    employees: Option<SharedString>,
    profile: Option<SharedString>,
}

/// `/v1/stock-info/ranking-in-industry`
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct IndustryRanking {
    #[serde(default)]
    pub(crate) currency: Option<String>,
    #[serde(default)]
    pub(crate) total: Option<u64>,
    #[serde(default)]
    pub(crate) indicators: Vec<RankingIndicator>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct RankingIndicator {
    #[serde(default)]
    pub(crate) code: Option<String>,
    #[serde(default)]
    pub(crate) name: Option<String>,
    #[serde(default)]
    pub(crate) ranking: Option<u64>,
    #[serde(default)]
    pub(crate) value: Option<String>,
    #[serde(default)]
    pub(crate) unit: Option<String>,
}

pub(crate) struct StockProfile {
    pub(crate) company: CompanyProfile,
    pub(crate) overview_error: Option<String>,
    pub(crate) distribution: Option<Result<MarketDistribution, String>>,
    pub(crate) ranking: Result<IndustryRanking, String>,
}

impl CompanyProfile {
    pub(crate) fn description(&self) -> Option<SharedString> {
        [
            self.overview
                .as_ref()
                .and_then(|overview| overview.profile.as_ref()),
            self.basic_info.profile.as_ref(),
            self.company_profile.company_desc.as_ref(),
            self.basic_info.intro.as_ref(),
        ]
        .into_iter()
        .flatten()
        .find(|text| !text.trim().is_empty())
        .cloned()
    }

    pub(crate) fn facts(&self) -> impl Iterator<Item = (&'static str, SharedString)> + '_ {
        let overview = self.overview.as_ref();
        let first_text = |first, second| nonempty(first).or_else(|| nonempty(second));
        [
            (
                "公司名称",
                first_text(
                    overview.and_then(|data| data.company_name.as_ref()),
                    self.company_profile.company_name.as_ref(),
                ),
            ),
            ("证券名称", nonempty(self.basic_info.name.as_ref())),
            (
                "所属市场",
                first_text(
                    overview.and_then(|data| data.market.as_ref()),
                    self.company_profile.location.as_ref(),
                ),
            ),
            (
                "成立日期",
                nonempty(overview.and_then(|data| data.founded.as_ref())),
            ),
            (
                "财年结日",
                nonempty(overview.and_then(|data| data.year_end.as_ref())),
            ),
            (
                "公司负责人",
                nonempty(overview.and_then(|data| data.manager.as_ref())),
            ),
            (
                "员工数量",
                nonempty(overview.and_then(|data| data.employees.as_ref())),
            ),
        ]
        .into_iter()
        .filter_map(|(label, value)| Some((label, value?.clone())))
    }

    pub(crate) fn contact_details(
        &self,
    ) -> impl Iterator<Item = (&'static str, SharedString)> + '_ {
        [
            ("公司地址", self.company_profile.address.as_ref()),
            ("公司网站", self.company_profile.webpage.as_ref()),
        ]
        .into_iter()
        .filter_map(|(label, value)| Some((label, nonempty(value)?.clone())))
    }

    pub(crate) fn industry_name(&self) -> Option<SharedString> {
        self.basic_info
            .industry
            .as_ref()?
            .name
            .as_ref()
            .filter(|name| !name.trim().is_empty())
            .cloned()
    }

    fn industry_id(&self) -> Option<&str> {
        self.basic_info
            .industry
            .as_ref()?
            .counter_id
            .as_deref()
            .filter(|id| !id.trim().is_empty())
    }
}

fn nonempty(value: Option<&SharedString>) -> Option<&SharedString> {
    value.filter(|text| !text.trim().is_empty())
}

pub(super) async fn load(client: &LbClient, symbol: &str) -> Result<StockProfile, String> {
    let counter_id = desktop_counter_id(symbol);
    let (company, overview) = tokio::join!(
        client.company_profile(&counter_id),
        client.company_overview(&counter_id),
    );
    let mut company: CompanyProfile =
        serde_json::from_value(company.map_err(|error| session_error_detail(&error))?.data)
            .map_err(|_| "公司资料响应格式错误".to_owned())?;
    let (overview, overview_error) = match overview
        .map_err(|error| session_error_detail(&error))
        .and_then(|response| {
            serde_json::from_value(response.data).map_err(|_| "公司概况响应格式错误".into())
        }) {
        Ok(data) => (Some(data), None),
        Err(error) => (None, Some(error)),
    };
    company.overview = overview;
    let (distribution, ranking) = tokio::join!(
        async {
            let id = company.industry_id()?;
            Some(match client.market_distribution(id).await {
                Ok(response) => MarketDistribution::decode(response.data)
                    .map_err(|error| session_error_detail(&error)),
                Err(error) => Err(session_error_detail(&error)),
            })
        },
        client.stock_info_ranking_in_industry(&counter_id),
    );
    let ranking = ranking
        .map_err(|error| session_error_detail(&error))
        .and_then(|response| {
            serde_json::from_value(response.data).map_err(|_| "行业排名响应格式错误".into())
        });
    Ok(StockProfile {
        company,
        overview_error,
        distribution,
        ranking,
    })
}

#[cfg(test)]
impl StockProfile {
    pub(super) fn fixture() -> Self {
        use serde_json::json;

        Self {
            company: serde_json::from_value(json!({
                "basic_info": {"name": "苹果", "profile": "公司简介测试数据",
                    "industry": {"counter_id": "BK/US/IN00350", "name": "硬件、存储及外设"}},
                "company_profile": {"company_name": "Apple Inc.", "location": "美股市场",
                    "address": "Cupertino, California"}
            }))
            .unwrap(),
            overview_error: None,
            distribution: Some(
                MarketDistribution::decode(json!({
                    "rise_less_than_three": 9, "rise_three_to_five": 3,
                    "rise_five_to_seven": 2, "rise_more_than_seven": 4, "rise_halted": 0,
                    "fall_less_than_three": 7, "fall_three_to_five": 3,
                    "fall_five_to_seven": 0, "fall_more_than_seven": 5, "fall_halted": 0,
                    "flatline": 2
                }))
                .map_err(|error| error.to_string()),
            ),
            ranking: Ok(serde_json::from_value(json!({
                "currency":"USD","total":50,"indicators":[
                    {"name":"营业收入(TTM)","ranking":1,"unit":"","value":"478834000000"}
                ]
            }))
            .unwrap()),
        }
    }
}
