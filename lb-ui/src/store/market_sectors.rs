use lb_client::LbClient;
use serde::Deserialize;
use serde_json::Value;

use crate::prefs::MarketFilter;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SectorMarket {
    Us,
    Hk,
    Cn,
    Sg,
}

impl From<MarketFilter> for SectorMarket {
    fn from(market: MarketFilter) -> Self {
        match market {
            MarketFilter::Us => Self::Us,
            MarketFilter::Hk => Self::Hk,
            MarketFilter::Sg => Self::Sg,
            MarketFilter::All | MarketFilter::Cn | MarketFilter::Sh | MarketFilter::Sz => Self::Cn,
        }
    }
}

impl SectorMarket {
    pub(crate) fn has_concepts(self) -> bool {
        matches!(self, Self::Us | Self::Hk)
    }

    fn query(self) -> &'static str {
        match self {
            Self::Us => "us",
            Self::Hk => "hk",
            Self::Cn => "cn",
            Self::Sg => "sg",
        }
    }

    fn matches(self, market: &str) -> bool {
        match self {
            Self::Us => market == "US",
            Self::Hk => market == "HK",
            Self::Cn => matches!(market, "CN" | "SH" | "SZ" | "BJ"),
            Self::Sg => market == "SG",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SectorDataset {
    Overview(SectorMarket),
    Directory(SectorMarket),
    Concepts(SectorMarket),
}

const RANK_INDICATORS: [&str; 14] = [
    "last_done",
    "chg",
    "change",
    "rise",
    "fall",
    "total_amount",
    "total_balance",
    "amplitude",
    "market_cap",
    "five_day_chg",
    "ten_day_chg",
    "twenty_day_chg",
    "this_year_chg",
    "half_year_chg",
];

const RANK_PAGE_SIZE: &str = "500";

#[derive(Clone)]
pub struct SectorRow {
    pub code: String,
    pub name: String,
    pub market: String,
    pub chg: Option<f64>,
    pub quote: Option<SectorQuote>,
    pub rise_num: u32,
    pub fall_num: u32,
    pub leading_name: String,
    pub leading_chg: Option<f64>,
    pub constituents: Vec<(String, f64)>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SectorQuote {
    last_done: Option<String>,
    prev_close: Option<String>,
    open: Option<String>,
    high: Option<String>,
    low: Option<String>,
    amount: Option<String>,
    balance: Option<String>,
    year_high: Option<String>,
    year_low: Option<String>,
    market_cap: Option<String>,
    one_week_prev_close: Option<String>,
    ten_day_prev_close: Option<String>,
    twenty_day_prev_close: Option<String>,
    prev_year_close: Option<String>,
    six_month_prev_close: Option<String>,
    turnover_rate: Option<String>,
    currency: Option<String>,
    timestamp: Option<String>,
    #[serde(skip)]
    ranking: Option<RankMetrics>,
}

#[derive(Clone, Debug, Default)]
struct RankMetrics {
    change: Option<f64>,
    amplitude: Option<f64>,
    returns: [Option<f64>; 5],
}

#[derive(Clone, Copy)]
pub enum SectorReturnPeriod {
    FiveDays,
    TenDays,
    TwentyDays,
    YearToDate,
    SixMonths,
}

impl SectorQuote {
    pub fn period_return(&self, period: SectorReturnPeriod) -> Option<f64> {
        let (index, reference) = match period {
            SectorReturnPeriod::FiveDays => (0, &self.one_week_prev_close),
            SectorReturnPeriod::TenDays => (1, &self.ten_day_prev_close),
            SectorReturnPeriod::TwentyDays => (2, &self.twenty_day_prev_close),
            SectorReturnPeriod::YearToDate => (3, &self.prev_year_close),
            SectorReturnPeriod::SixMonths => (4, &self.six_month_prev_close),
        };
        if let Some(ranking) = &self.ranking {
            return ranking.returns[index];
        }
        let base = reference
            .as_deref()
            .and_then(finite)
            .filter(|&price| price > 0.)?;
        let last = self.last().filter(|&price| price > 0.)?;
        let ratio = (last - base) / base;
        ratio.is_finite().then_some(ratio)
    }

    pub fn last(&self) -> Option<f64> {
        self.last_done.as_deref().and_then(finite)
    }
    pub fn previous(&self) -> Option<f64> {
        self.prev_close
            .as_deref()
            .and_then(finite)
            .filter(|value| *value > 0.)
    }
    pub fn open(&self) -> Option<f64> {
        self.open.as_deref().and_then(finite)
    }
    pub fn high(&self) -> Option<f64> {
        self.high.as_deref().and_then(finite)
    }
    pub fn low(&self) -> Option<f64> {
        self.low.as_deref().and_then(finite)
    }
    pub fn volume(&self) -> Option<f64> {
        self.amount.as_deref().and_then(finite)
    }
    pub fn turnover(&self) -> Option<f64> {
        self.balance.as_deref().and_then(finite)
    }
    pub fn year_high(&self) -> Option<f64> {
        self.year_high.as_deref().and_then(finite)
    }
    pub fn year_low(&self) -> Option<f64> {
        self.year_low.as_deref().and_then(finite)
    }
    pub fn market_cap(&self) -> Option<f64> {
        self.market_cap.as_deref().and_then(finite)
    }
    pub fn turnover_rate(&self) -> Option<f64> {
        self.turnover_rate.as_deref().and_then(finite)
    }
    pub fn currency(&self) -> Option<&str> {
        self.currency.as_deref().filter(|value| !value.is_empty())
    }
    pub fn timestamp(&self) -> Option<i64> {
        self.timestamp
            .as_deref()?
            .parse()
            .ok()
            .filter(|value| *value > 0)
    }
    pub fn change(&self) -> Option<f64> {
        if let Some(ranking) = &self.ranking {
            return ranking.change;
        }
        Some(self.last()? - self.previous()?)
    }

    pub fn amplitude(&self) -> Option<f64> {
        if let Some(ranking) = &self.ranking {
            return ranking.amplitude.map(|ratio| ratio * 100.);
        }
        Some((self.high()? - self.low()?) / self.previous()? * 100.)
    }
}

pub(super) async fn load_quote(client: &LbClient, code: &str) -> Option<SectorQuote> {
    #[derive(Deserialize)]
    struct Detail {
        counter_id: String,
        #[serde(flatten)]
        quote: SectorQuote,
    }
    let response = client
        .get_raw("/v3/quote/stock/detail", &[("counter_id", code)])
        .await
        .map_err(|error| eprintln!("板块 {code} 报价加载失败：{error}"))
        .ok()?;
    let detail: Detail = serde_json::from_value(response.data)
        .map_err(|error| eprintln!("板块 {code} 报价响应无法解析：{error}"))
        .ok()?;
    (detail.counter_id == code).then_some(detail.quote)
}

pub(super) async fn load(client: &LbClient, dataset: SectorDataset) -> Option<Vec<SectorRow>> {
    let result = match dataset {
        SectorDataset::Overview(market) => load_industry(client, market, "9", "30").await,
        SectorDataset::Directory(market) => {
            let (ranked, industry) = tokio::join!(
                load_ranking(client, market, "bk_industry"),
                load_industry(client, market, RANK_PAGE_SIZE, "0"),
            );
            ranked.map(|mut rows| {
                if let Ok(industry) = industry {
                    let mut leaders: std::collections::HashMap<_, _> = industry
                        .into_iter()
                        .map(|row| (row.code, (row.leading_name, row.leading_chg)))
                        .collect();
                    for row in &mut rows {
                        if let Some((name, change)) = leaders.remove(&row.code) {
                            row.leading_name = name;
                            row.leading_chg = change;
                        }
                    }
                }
                rows
            })
        }
        SectorDataset::Concepts(market) => load_ranking(client, market, "bk_concept").await,
    };
    result
        .map_err(|error| eprintln!("板块 {dataset:?} 加载失败：{error}"))
        .ok()
}

async fn load_industry(
    client: &LbClient,
    market: SectorMarket,
    limit: &str,
    sub_count: &str,
) -> lb_client::Result<Vec<SectorRow>> {
    let response = client
        .industry(&[
            ("market", market.query()),
            ("limit", limit),
            ("sub_count", sub_count),
        ])
        .await?;
    decode(response.data, market).ok_or(lb_client::LbError::Invalid("industry board response"))
}

#[derive(Deserialize)]
struct RankingPage {
    market: String,
    total: usize,
    list: Vec<RankingRow>,
}

#[derive(Deserialize)]
struct RankingRow {
    counter_id: String,
    name: String,
    indicators: [Option<String>; RANK_INDICATORS.len()],
}

impl RankingRow {
    fn into_sector(self, market: SectorMarket, prefix: &str) -> lb_client::Result<SectorRow> {
        let (venue, _) = self
            .counter_id
            .strip_prefix("BK/")
            .and_then(|id| id.split_once('/'))
            .filter(|(venue, code)| market.matches(venue) && code.starts_with(prefix))
            .ok_or(lb_client::LbError::Invalid("board ranking symbol"))?;
        let venue = venue.to_owned();
        let [
            last_done,
            chg,
            change,
            rise,
            fall,
            amount,
            balance,
            amplitude,
            market_cap,
            p5,
            p10,
            p20,
            ytd,
            p6m,
        ] = self.indicators;
        let number = |raw: Option<String>| raw.as_deref().and_then(finite);
        let count = |raw: Option<String>| {
            raw.as_deref()
                .and_then(|value| value.parse().ok())
                .ok_or(lb_client::LbError::Invalid("board ranking count"))
        };
        Ok(SectorRow {
            code: self.counter_id,
            name: self.name,
            market: venue,
            chg: number(chg),
            quote: Some(SectorQuote {
                last_done,
                amount,
                balance,
                market_cap,
                ranking: Some(RankMetrics {
                    change: number(change),
                    amplitude: number(amplitude),
                    returns: [p5, p10, p20, ytd, p6m].map(number),
                }),
                ..Default::default()
            }),
            rise_num: count(rise)?,
            fall_num: count(fall)?,
            leading_name: String::new(),
            leading_chg: None,
            constituents: Vec::new(),
        })
    }
}

async fn load_ranking(
    client: &LbClient,
    market: SectorMarket,
    key: &str,
) -> lb_client::Result<Vec<SectorRow>> {
    let market_name = market.query().to_ascii_uppercase();
    let mut rows = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let prefix = if key == "bk_concept" { "CP" } else { "IN" };
    loop {
        let offset = rows.len().to_string();
        let mut query = vec![("key", key), ("market", market_name.as_str())];
        query.extend(RANK_INDICATORS.map(|indicator| ("indicators", indicator)));
        query.extend([
            ("sort_indicator", "chg"),
            ("order", "desc"),
            ("offset", offset.as_str()),
            ("limit", RANK_PAGE_SIZE),
        ]);
        let response = client
            .get_raw("/newmarket/revision/rank/pc/list", &query)
            .await?;
        let page: RankingPage = serde_json::from_value(response.data)?;
        if page.market != market_name || (page.list.is_empty() && rows.len() < page.total) {
            return Err(lb_client::LbError::Invalid("board ranking page"));
        }
        for entry in page.list {
            if !seen.insert(entry.counter_id.clone()) {
                return Err(lb_client::LbError::Invalid(
                    "duplicate board ranking symbol",
                ));
            }
            rows.push(entry.into_sector(market, prefix)?);
        }
        if rows.len() >= page.total {
            return Ok(rows);
        }
    }
}

fn decode(data: Value, requested_market: SectorMarket) -> Option<Vec<SectorRow>> {
    #[derive(Deserialize)]
    struct Payload {
        lists: Vec<Group>,
    }

    #[derive(Deserialize)]
    struct Group {
        lists: Vec<Industry>,
    }

    #[derive(Deserialize)]
    struct Industry {
        counter_id: String,
        name: String,
        chg: Option<String>,
        rise_num: u32,
        fall_num: u32,
        leading_name: String,
        leading_chg: Option<String>,
        #[serde(default)]
        stocks: Vec<Stock>,
    }

    #[derive(Deserialize)]
    struct Stock {
        name: String,
        chg: Option<String>,
    }

    let payload: Payload = serde_json::from_value(data).ok()?;
    payload
        .lists
        .into_iter()
        .flat_map(|group| group.lists)
        .map(|industry| {
            // The mainland directory uses BK/SH identifiers for combined SH/SZ sectors.
            let market = industry.counter_id.strip_prefix("BK/")?.split_once('/')?.0;
            if !requested_market.matches(market) {
                return None;
            }
            let market = market.to_owned();
            let leading_chg = industry.leading_chg.as_deref().and_then(finite);
            let constituents = industry
                .stocks
                .into_iter()
                .filter_map(|stock| {
                    let chg = stock.chg.as_deref().and_then(finite)?;
                    (!stock.name.is_empty()).then_some((stock.name, chg))
                })
                .collect();
            Some(SectorRow {
                code: industry.counter_id,
                name: translate_sector_name(&industry.name),
                market,
                chg: industry.chg.as_deref().and_then(finite),
                quote: None,
                rise_num: industry.rise_num,
                fall_num: industry.fall_num,
                leading_name: industry.leading_name,
                leading_chg,
                constituents,
            })
        })
        .collect()
}

fn finite(value: &str) -> Option<f64> {
    value.parse::<f64>().ok().filter(|value| value.is_finite())
}

fn translate_sector_name(raw: &str) -> String {
    match raw {
        "Brewers" => "啤酒酿造业".into(),
        "Drug Retail" => "药品零售商".into(),
        "Home Furnishings" => "家具/家居零售".into(),
        "Education Services" => "教育服务".into(),
        "Department Stores" => "零售百货".into(),
        "Distillers & Vintners" => "酿酒业".into(),
        "Hotels, Resorts & Cruise Lines" => "酒店与旅游".into(),
        "Oil & Gas Exploration & Production" => "油气勘探与生产".into(),
        "Semiconductors" => "半导体".into(),
        "Interactive Media & Services" => "互联网与传媒".into(),
        "Banks" => "银行".into(),
        "Insurance" => "保险".into(),
        other => other.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concepts_are_supported_independently_of_industry_markets() {
        assert_eq!(SectorMarket::from(MarketFilter::Sh), SectorMarket::Cn);
        assert_eq!(SectorMarket::from(MarketFilter::Sz), SectorMarket::Cn);
        assert!(SectorMarket::Us.has_concepts());
        assert!(SectorMarket::Hk.has_concepts());
        assert!(!SectorMarket::Cn.has_concepts());
        assert!(!SectorMarket::Sg.has_concepts());
    }

    #[test]
    fn ranking_keeps_concept_identity_and_uses_reported_values() {
        let value = serde_json::json!({
            "counter_id": "BK/US/CP00079", "name": "数字货币概念股",
            "indicators": ["346.377", "0.0709", "22.940", "16", "3", "431747420",
                "7450612728", "0.0411", "103093859218", "0.1377", "-0.0315",
                "-0.2505", null, "-0.5098"]
        });
        let row: RankingRow = serde_json::from_value(value.clone()).unwrap();
        let row = row.into_sector(SectorMarket::Us, "CP").unwrap();
        let quote = row.quote.unwrap();
        assert_eq!(row.code, "BK/US/CP00079");
        assert_eq!(row.chg, Some(0.0709));
        assert_eq!((row.rise_num, row.fall_num), (16, 3));
        assert_eq!(quote.last(), Some(346.377));
        assert_eq!(quote.change(), Some(22.94));
        assert_eq!(quote.turnover(), Some(7_450_612_728.));
        assert_eq!(format!("{:.2}%", quote.amplitude().unwrap()), "4.11%");
        assert_eq!(
            quote.period_return(SectorReturnPeriod::TwentyDays),
            Some(-0.2505)
        );
        assert_eq!(quote.period_return(SectorReturnPeriod::YearToDate), None);
        let row: RankingRow = serde_json::from_value(value.clone()).unwrap();
        assert!(row.into_sector(SectorMarket::Us, "IN").is_err());
        let row: RankingRow = serde_json::from_value(value).unwrap();
        assert!(row.into_sector(SectorMarket::Hk, "CP").is_err());
    }

    #[test]
    fn period_returns_match_the_sector_snapshot() {
        let quote: SectorQuote = serde_json::from_value(serde_json::json!({
            "last_done": "641.88", "market_cap": "29673292016.82",
            "one_week_prev_close": "557.072", "ten_day_prev_close": "619.097",
            "twenty_day_prev_close": "643.437", "prev_year_close": "1000.839",
            "six_month_prev_close": "882.555"
        }))
        .unwrap();
        assert_eq!(quote.market_cap(), Some(29_673_292_016.82));
        for (period, percent) in [
            (SectorReturnPeriod::FiveDays, "+15.22%"),
            (SectorReturnPeriod::TenDays, "+3.68%"),
            (SectorReturnPeriod::TwentyDays, "-0.24%"),
            (SectorReturnPeriod::YearToDate, "-35.87%"),
            (SectorReturnPeriod::SixMonths, "-27.27%"),
        ] {
            assert_eq!(
                format!("{:+.2}%", 100. * quote.period_return(period).unwrap()),
                percent
            );
        }
        let missing: SectorQuote = serde_json::from_value(serde_json::json!({
            "last_done": "641.88", "one_week_prev_close": "0", "ten_day_prev_close": ""
        }))
        .unwrap();
        assert_eq!(missing.period_return(SectorReturnPeriod::FiveDays), None);
        assert_eq!(missing.period_return(SectorReturnPeriod::TenDays), None);
    }

    #[test]
    fn keeps_the_full_directory_and_unknown_changes() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../../mock-data/mock_responses.json")).unwrap();
        let mut data = fixture["responses_by_path"]["/newmarket/show_industry"]["data"].clone();
        let entries = data["lists"][0]["lists"].as_array_mut().unwrap();
        assert!(entries.len() > 6);
        let count = entries.len();
        entries[6]["chg"] = Value::String(String::new());
        let rows = decode(data.clone(), SectorMarket::Cn).unwrap();
        assert_eq!(rows.len(), count);
        assert_eq!(rows[6].chg, None);
        assert_eq!(rows[6].market, "SH");
        assert!(rows[7].chg.is_some());
        assert!(decode(data, SectorMarket::Us).is_none());
        assert!(
            decode(serde_json::json!({"lists": []}), SectorMarket::Cn)
                .unwrap()
                .is_empty()
        );
        assert!(decode(serde_json::json!({"anything": []}), SectorMarket::Cn).is_none());
    }
}
