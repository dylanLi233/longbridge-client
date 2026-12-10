//! 官方选股器（服务端筛选）。
//!
//! 2026-12-01 从官方客户端抓包对齐（`captures/screener_official.json`）：
//! - `GET /calc/screener/ai/recommend/strategy?market=` 服务端下发的推荐策略，含 filter 定义
//! - `POST /v1/calc/filter/ai/search` 真正的筛选查询，需要 account_token（x-authorization）
//!
//! 响应 `data = {total, items:[{counter_id, name, indicators:[{key, name, value}]}]}`，
//! `indicators[].value` 是**原始值**：市值/负债/成交额单位为元，比率类为百分点。

use lb_client::{LbClient, RestResponse};
use lb_contract::{Depth, PriceLevel};

use serde::Deserialize;
use serde_json::{Value, json};

#[cfg_attr(test, derive(serde::Deserialize))]
#[derive(Clone, Debug, Default)]
pub struct ScreenerFundamentals {
    pub shares_in_billions: f64,
    pub pe: f64,
    pub pb: f64,
    pub dividend_yield_percent: f64,
    pub float_fraction: f64,
    pub debt_in_hundred_millions: f64,
    pub debt_ratio: f64,
    pub assets_in_hundred_millions: Option<f64>,
    pub leverage: Option<f64>,
    pub book_value_per_share: Option<f64>,
    pub book_value_growth: Option<f64>,
    pub revenue_in_hundred_millions: Option<f64>,
    pub net_income_in_hundred_millions: Option<f64>,
    pub earnings_per_share: Option<f64>,
    pub return_on_equity: f64,
    pub net_margin: f64,
    pub profit_growth: f64,
    pub revenue_growth: f64,
    pub earnings_per_share_growth: f64,
    pub dividend_growth: f64,
    pub return_on_assets: Option<f64>,
    pub asset_turnover: Option<f64>,
    pub asset_growth: Option<f64>,
    pub dividend_payout: Option<f64>,
    pub five_year_average_dividend: Option<f64>,
    pub dividend_per_share: Option<f64>,
    pub month_change: f64,
    pub year_change: f64,
    /// 官方指标里直接给的行情：涨跌幅（百分点）、成交额（元）、成交量。
    #[cfg_attr(test, serde(default))]
    pub change: f64,
    #[cfg_attr(test, serde(default))]
    pub turnover_yuan: f64,
    #[cfg_attr(test, serde(default))]
    pub volume: f64,
    #[cfg_attr(test, serde(default))]
    pub deepseek_concept: bool,
    #[cfg_attr(test, serde(default))]
    pub industry: Option<String>,
}

pub(crate) struct ScreenerQuotePreview {
    pub(crate) detail: Result<ScreenerQuoteDetail, String>,
}

impl ScreenerQuotePreview {
    pub(super) async fn load(client: &LbClient, symbol: &str) -> Self {
        Self {
            detail: ScreenerQuoteDetail::load(client, symbol).await.map_err(|error| error.to_string()),
        }
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct ScreenerQuoteDetail {
    counter_id: String,
    pub(crate) exchange: Option<String>,
    pub(crate) currency: Option<String>,
    pub(crate) status_desc: Option<ScreenerQuoteStatus>,
    pub(crate) last_done: Option<String>,
    pub(crate) prev_close: Option<String>,
    pub(crate) open: Option<String>,
    pub(crate) high: Option<String>,
    pub(crate) low: Option<String>,
    pub(crate) timestamp: Option<String>,
    market_price: Option<String>,
    market_timestamp: Option<String>,
    trade_status: Option<u32>,
    pretrade_close: Option<String>,
    posttrade_close: Option<String>,
    market_amount: Option<String>,
    market_balance: Option<String>,
    total_shares: Option<String>,
    circulating_shares: Option<String>,
    eps_ttm: Option<String>,
    bps: Option<String>,
    dps_rate: Option<String>,
    turnover_rate: Option<String>,
    volume_rate: Option<String>,
    year_high: Option<String>,
    year_low: Option<String>,
    #[serde(default)]
    available_levels: Vec<String>,
    #[serde(default)]
    bid_depths: Vec<ScreenerDepthLevel>,
    #[serde(default)]
    ask_depths: Vec<ScreenerDepthLevel>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ScreenerQuoteStatus {
    pub(crate) status_desc: String,
}

#[derive(Debug, Deserialize)]
struct ScreenerDepthLevel {
    price: String,
    price_level: u32,
    volume: String,
}

impl ScreenerQuoteDetail {
    pub(crate) async fn load(client: &LbClient, symbol: &str) -> anyhow::Result<Self> {
        let counter = lb_client::desktop_counter_id(symbol);
        let response = client.get_raw("/v3/quote/stock/detail", &[("counter_id", &counter)]).await?;
        let detail: Self = serde_json::from_value(response.data)?;
        anyhow::ensure!(detail.counter_id == counter, "报价响应标的与请求不一致");
        Ok(detail)
    }

    pub(crate) fn market_price(&self) -> Option<(f64, i64)> {
        Some((positive(self.market_price.as_deref())?, self.market_timestamp.as_deref()?.parse().ok()?))
    }

    pub(crate) fn is_pre_market(&self) -> bool {
        self.counter_id.starts_with("ST/US/") && self.trade_status == Some(201)
    }

    pub(crate) fn extended_hours_quote(&self) -> Option<(&'static str, f64, i64, Option<f64>)> {
        if !self.counter_id.starts_with("ST/US/") {
            return None;
        }
        let (session, close) = match self.trade_status? {
            201 => ("盘前", &self.pretrade_close),
            203 => ("盘后", &self.posttrade_close),
            _ => return None,
        };
        let (price, timestamp) = self.market_price()?;
        if timestamp <= 0 {
            return None;
        }
        Some((session, price, timestamp, positive(close.as_deref())))
    }

    pub(crate) fn depth_label(&self) -> Option<&str> {
        self.available_levels.first().map(String::as_str)
    }

    pub(crate) fn depth(&self) -> Depth {
        fn levels(rows: &[ScreenerDepthLevel]) -> Vec<PriceLevel> {
            let mut rows: Vec<_> = rows.iter().filter(|row| row.price_level > 0).collect();
            rows.sort_by_key(|row| row.price_level);
            rows.into_iter().filter_map(|row| {
                positive(Some(&row.price))?;
                let volume = row.volume.parse().ok().filter(|value| *value > 0)?;
                Some(PriceLevel { price: row.price.clone(), volume })
            }).collect()
        }
        Depth { bids: levels(&self.bid_depths), asks: levels(&self.ask_depths) }
    }

    pub(crate) fn metrics(&self, price: Option<f64>) -> [(&'static str, Option<f64>); 10] {
        let field = |value: &Option<String>| value.as_deref().and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite());
        let positive_field = |value: &Option<String>| positive(value.as_deref());
        [
            ("总市值", price.zip(positive_field(&self.total_shares)).map(|(price, shares)| price * shares)),
            ("流通市值", price.zip(positive_field(&self.circulating_shares)).map(|(price, shares)| price * shares)),
            ("市盈率 (TTM)", price.zip(positive_field(&self.eps_ttm)).map(|(price, eps)| price / eps)),
            ("市净率", price.zip(positive_field(&self.bps)).map(|(price, bps)| price / bps)),
            ("股息率", field(&self.dps_rate)),
            ("换手率", field(&self.turnover_rate)),
            ("量比", field(&self.volume_rate)),
            ("52 周高", positive_field(&self.year_high)),
            ("52 周低", positive_field(&self.year_low)),
            ("时段均价", positive_field(&self.market_balance).zip(positive_field(&self.market_amount)).map(|(value, quantity)| value / quantity)),
        ]
    }

    pub(crate) fn stock_quote_fundamentals(&self) -> [(&'static str, Option<f64>); 4] {
        let number = |value: &Option<String>| {
            value.as_deref()?.parse::<f64>().ok().filter(|value| value.is_finite())
        };
        [
            ("总股本", positive(self.total_shares.as_deref())),
            ("流通股本", positive(self.circulating_shares.as_deref())),
            ("每股收益 (TTM)", number(&self.eps_ttm)),
            ("每股净资产", number(&self.bps)),
        ]
    }
}

fn positive(raw: Option<&str>) -> Option<f64> {
    raw?.parse::<f64>().ok().filter(|value| value.is_finite() && *value > 0.)
}

/// 官方市场码。`CN` 覆盖沪深（和 `screener_market_cn` 一致），不是 `SH`/`SZ`。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScreenerMarket {
    Cn,
    Hk,
    Sg,
    Us,
}

impl ScreenerMarket {
    pub fn code(self) -> &'static str {
        match self {
            Self::Cn => "CN",
            Self::Hk => "HK",
            Self::Sg => "SG",
            Self::Us => "US",
        }
    }
}

/// 服务端下发的筛选条件。`min`/`max` 是区间，`value` 是枚举（如标签）。
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct OfficialFilter {
    pub key: String,
    #[serde(default)]
    pub min: Option<String>,
    #[serde(default)]
    pub max: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct OfficialStrategy {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub filter: OfficialStrategyFilter,
    #[serde(default)]
    three_months_chg: Value,
    #[serde(default)]
    risk: Value,
}

impl OfficialStrategy {
    pub(crate) fn three_month_return(&self) -> Option<f64> {
        num(&self.three_months_chg).filter(|value| (value * 100.).is_finite())
    }

    pub(crate) fn risk_label(&self) -> Option<&'static str> {
        match num(&self.risk)? {
            1. => Some("低"),
            2. => Some("中"),
            3. => Some("高"),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct OfficialStrategyFilter {
    #[serde(default)]
    pub filters: Vec<OfficialFilter>,
    /// 标签筛选（如 DeepSeek 概念）：`tags` 是标签 id 列表
    #[serde(default)]
    pub tags: Vec<Value>,
}

/// 搜索结果里的单只股票
#[derive(Clone, Debug)]
pub struct ScreenerHit {
    pub counter_id: String,
    /// 用户口径 symbol（`700.HK` / `US/AAPL` / `600519.SH`），由 counter_id 转
    pub symbol: String,
    pub name: String,
    pub price: Option<String>,
    /// 官方 indicators → 项目内 `ScreenerFundamentals`（已换算单位）
    pub fundamentals: ScreenerFundamentals,
}

#[derive(Clone, Debug, Default)]
pub struct ScreenerResult {
    pub total: usize,
    pub hits: Vec<ScreenerHit>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, Deserialize)]
pub struct ScopeOption {
    pub id: u64,
    pub name: String,
}

#[derive(Clone, Debug)]
pub(crate) struct ScreenerIndicatorRange {
    pub name: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

type IndicatorRanges = std::collections::HashMap<String, std::collections::HashMap<String, Vec<ScreenerIndicatorRange>>>;

#[derive(Clone, Debug, Default)]
pub struct ScreenerStrategies {
    pub scope: std::collections::HashMap<ScreenerMarket, [Option<Vec<ScopeOption>>; 2]>,
    pub(crate) indicator_ranges: IndicatorRanges,
    pub cn: Vec<OfficialStrategy>,
    pub hk: Vec<OfficialStrategy>,
    pub sg: Vec<OfficialStrategy>,
    pub us: Vec<OfficialStrategy>,
}

impl ScreenerStrategies {
    pub fn for_market(&self, market: ScreenerMarket) -> &[OfficialStrategy] {
        match market {
            ScreenerMarket::Cn => &self.cn,
            ScreenerMarket::Hk => &self.hk,
            ScreenerMarket::Sg => &self.sg,
            ScreenerMarket::Us => &self.us,
        }
    }

    pub(super) fn replace_market(&mut self, market: ScreenerMarket, strategies: Vec<OfficialStrategy>) {
        *match market {
            ScreenerMarket::Cn => &mut self.cn,
            ScreenerMarket::Hk => &mut self.hk,
            ScreenerMarket::Sg => &mut self.sg,
            ScreenerMarket::Us => &mut self.us,
        } = strategies;
    }
}

/// `search` 请求体。照抓包形状，字段顺序无关（服务端按 JSON 解）。
pub fn search_body(
    market: ScreenerMarket,
    filters: &[OfficialFilter],
    tags: &[Value],
    returns: &[&str],
    page: usize,
    size: usize,
) -> Value {
    let mut ranges: Vec<Value> = Vec::new();
    for f in filters {
        let index = ranges
            .iter()
            .position(|v| v["key"] == f.key)
            .unwrap_or_else(|| {
                ranges.push(json!({"key": f.key}));
                ranges.len() - 1
            });
        let v = &mut ranges[index];
        if let Some(min) = &f.min {
            v["min"] = json!(min);
        }
        if let Some(max) = &f.max {
            v["max"] = json!(max);
        }
        if let Some(value) = &f.value {
            v["value"] = json!(value);
        }
    }
    json!({
        "page": page,
        "size": size,
        "market": market.code(),
        "tags": tags,
        "industries": [],
        "returns": returns,
        "sort_by": 1,
        "sort_order": 1,
        "filters": ranges,
    })
}

/// 结果表和排序共用的字段顺序。新增字段加在末尾以保持既有排序索引。
pub const DEFAULT_RETURNS: &[&str] = &[
    "filter_prevclose",
    "filter_prevchg",
    "filter_turnover_rate",
    "filter_total_amount",
    "filter_balance",
    "filter_prevonemonthchg",
    "filter_prevyearchg",
    "filter_marketcap",
    "filter_circulating_marketcap",
    "filter_liabilities",
    "filter_la",
    "filter_pettm",
    "filter_pbmrq",
    "filter_roe",
    "filter_netmargin",
    "filter_netincomegrowthyoy",
    "filter_salesgrowthyoy",
    "filter_epsgrowthyoy",
    "filter_divyld",
    "filter_dpsyoy",
    "filter_industry",
    "filter_assets",
    "filter_leverage",
    "filter_bpsmrq",
    "filter_bpsgrowthyoy",
    "filter_sales",
    "filter_netincome",
    "filter_epsttm",
    "filter_roa",
    "filter_asset_turnover",
    "filter_assetgrowthyoy",
    "filter_dpseps",
    "filter_fiveyearavgdps",
    "filter_dividend",
];

pub(super) async fn load_market_strategies(
    client: &LbClient,
    market: ScreenerMarket,
) -> Result<Vec<OfficialStrategy>, String> {
    let response = client.screener_strategies(market.code()).await
        .map_err(|error| super::live::session_error_detail(&error))?;
    let strategies = decode_strategies(&response.data);
    if strategies.is_empty() {
        return Err("服务端未返回可用的预设策略".to_owned());
    }
    Ok(strategies)
}

pub(super) async fn load_strategies(client: &LbClient) -> ScreenerStrategies {
    let load = |market: ScreenerMarket| async move {
        load_market_strategies(client, market).await.unwrap_or_else(|error| {
            eprintln!("选股器策略（{}）加载失败：{error}", market.code());
            Vec::new()
        })
    };
    async fn options(client: &LbClient, market: ScreenerMarket, endpoint: &str, key: &str) -> Option<Vec<ScopeOption>> {
        let response = client.get_raw(endpoint, &[("market", market.code())]).await.ok()?;
        let data = response.data.get("data").unwrap_or(&response.data);
        serde_json::from_value(data.get(key)?.clone()).ok()
    }
    let catalog = |market: ScreenerMarket| async move {
        let (strategies, industries, topics) = tokio::join!(
            load(market),
            options(client, market, "/v1/calc/filter/industry/config", "industries"),
            options(client, market, "/v1/calc/filter/tag/config", "tags"),
        );
        (strategies, (market, [industries, topics]))
    };
    let ((cn, a), (hk, b), (sg, c), (us, d), indicators) = tokio::join!(
        catalog(ScreenerMarket::Cn), catalog(ScreenerMarket::Hk),
        catalog(ScreenerMarket::Sg), catalog(ScreenerMarket::Us),
        client.screener_indicator_config(),
    );
    let indicator_ranges = indicators.map(|response| decode_indicator_ranges(&response.data)).unwrap_or_default();
    ScreenerStrategies { cn, hk, sg, us, scope: [a, b, c, d].into_iter().collect(), indicator_ranges }
}

pub(super) fn decode_indicator_ranges(data: &Value) -> IndicatorRanges {
    let bound = |value: &Value| {
        if value.is_null() || value.as_str().is_some_and(|text| text.trim().is_empty()) {
            Some(None)
        } else {
            num(value).map(Some)
        }
    };
    data["groups"].as_array().into_iter().flatten()
        .flat_map(|group| group["indicators"].as_array().into_iter().flatten())
        .filter_map(|indicator| {
            let key = indicator["key"].as_str()?;
            if !DEFAULT_RETURNS.contains(&key) {
                return None;
            }
            let markets = indicator["default_range"].as_object()?.iter().filter_map(|(market, config)| {
                let ranges: Vec<_> = config["items"].as_array()?.iter().filter_map(|item| {
                    let name = item["name"].as_str()?.trim();
                    let min = bound(&item["min"])?;
                    let max = bound(&item["max"])?;
                if name.is_empty() || (min.is_none() && max.is_none())
                    || min.zip(max).is_some_and(|(min, max)| min > max || (min == max && min != 0.0))
                {
                        return None;
                    }
                    Some(ScreenerIndicatorRange { name: name.to_owned(), min, max })
                }).collect();
                (!ranges.is_empty()).then(|| (market.clone(), ranges))
            }).collect();
            Some((key.to_owned(), markets))
        }).collect()
}

pub(super) async fn load_indicator_count(client: &LbClient, market: ScreenerMarket, key: &str) -> Option<u64> {
    let payload = client.get_raw("/v1/calc/filter/indicator/drawing", &[("market", market.code()), ("key", key)])
        .await.ok()?;
    drawing_count(&payload.data)
}

fn drawing_count(data: &Value) -> Option<u64> {
    let bins = data["items"].as_array()?;
    bins.iter().try_fold(0_u64, |total, bin| {
        let count = &bin["item_values"][1];
        let count = count.as_u64().or_else(|| count.as_str()?.parse().ok())?;
        total.checked_add(count)
    })
}

pub(super) async fn search(client: &LbClient, body: Value) -> lb_client::Result<ScreenerResult> {
    let response: RestResponse<Value> = client.screener_search(body).await?;
    decode_result(&response.data)
}

fn decode_strategies(data: &Value) -> Vec<OfficialStrategy> {
    // `data` 可能是 envelope 整体（get_raw）或已解包（typed get）；两处都兼容
    let root = data.get("data").unwrap_or(data);
    let Some(list) = root.get("strategys").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter(|s| {
            let empty = |v: &Value| {
                v.is_null()
                    || v.as_array().is_some_and(Vec::is_empty)
                    || v.as_object().is_some_and(|m| m.is_empty())
                    || v.as_str() == Some("")
            };
            s["filter"].as_object().is_some_and(|group| {
                group
                    .iter()
                    .all(|(k, v)| matches!(k.as_str(), "filters" | "tags") || empty(v))
            }) && s["filter"]["filters"].as_array().is_none_or(|filters| {
                filters.iter().all(|filter| {
                    filter.as_object().is_some_and(|obj| {
                        obj.iter().all(|(k, v)| {
                            matches!(k.as_str(), "key" | "min" | "max" | "value") || empty(v)
                        })
                    })
                })
            })
        })
        .filter_map(|s| serde_json::from_value(s.clone()).ok())
        .collect()
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .filter(|x| x.is_finite())
}

/// `BK/US/IN00310` 风格 counter_id 中段即市场；`ST/HK/700` → `700.HK`
fn symbol_from_counter(counter_id: &str) -> String {
    let parts: Vec<&str> = counter_id.split('/').collect();
    match parts.as_slice() {
        ["ST", market, ticker] => format!("{ticker}.{market}"),
        _ => counter_id.to_owned(),
    }
}

fn decode_result(data: &Value) -> lb_client::Result<ScreenerResult> {
    let root = data.get("data").unwrap_or(data);
    let total = root["total"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or(lb_client::LbError::Invalid("选股响应缺少有效 total"))?;
    let items = root["items"]
        .as_array()
        .ok_or(lb_client::LbError::Invalid("选股响应缺少 items 数组"))?;
    let hits = items
        .iter()
        .map(|item| {
            let counter_id = item.get("counter_id")?.as_str()?.to_owned();
            let name = item.get("name")?.as_str()?.to_owned();
            let mut m = std::collections::HashMap::new();
            let mut price_text = None;
            let mut industry = None;
            for ind in item.get("indicators")?.as_array()? {
                let Some(key) = ind["key"].as_str() else { continue };
                let value = &ind["value"];
                if key == "filter_industry" {
                    industry = value.as_str().map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned);
                }
                if let Some(number) = num(value) {
                    m.insert(key, number);
                    if key == "filter_prevclose" {
                        price_text = Some(value.as_str().map_or_else(|| value.to_string(), |price| price.trim().to_owned()));
                    }
                }
            }
            let g = |k: &str| m.get(k).copied();
            let price = g("filter_prevclose").unwrap_or(f64::NAN);
            let cap = g("filter_marketcap").unwrap_or(0.0);
            // model 约定：市值用「亿」= price × shares_in_billions × 10
            // → shares_in_billions = cap(元) / 1e9 / price
            let shares_in_billions = if price.is_finite() && price > 0.0 {
                cap / 1e9 / price
            } else {
                0.0
            };
            let float_fraction = {
                let circ = g("filter_circulating_marketcap").unwrap_or(0.0);
                if cap > 0.0 {
                    (circ / cap).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            };
            Some(ScreenerHit {
                symbol: symbol_from_counter(&counter_id),
                counter_id,
                name,
                price: price_text,
                fundamentals: ScreenerFundamentals {
                    shares_in_billions,
                    pe: g("filter_pettm").unwrap_or(f64::NAN),
                    pb: g("filter_pbmrq").unwrap_or(f64::NAN),
                    dividend_yield_percent: g("filter_divyld").unwrap_or(f64::NAN),
                    float_fraction,
                    debt_in_hundred_millions: g("filter_liabilities")
                        .map(|v| v / 1e8)
                        .unwrap_or(f64::NAN),
                    debt_ratio: g("filter_la").unwrap_or(f64::NAN),
                    assets_in_hundred_millions: g("filter_assets").map(|value| value / 1e8),
                    leverage: g("filter_leverage"),
                    book_value_per_share: g("filter_bpsmrq"),
                    book_value_growth: g("filter_bpsgrowthyoy"),
                    revenue_in_hundred_millions: g("filter_sales").map(|value| value / 1e8),
                    net_income_in_hundred_millions: g("filter_netincome").map(|value| value / 1e8),
                    earnings_per_share: g("filter_epsttm"),
                    return_on_equity: g("filter_roe").unwrap_or(f64::NAN),
                    net_margin: g("filter_netmargin").unwrap_or(f64::NAN),
                    profit_growth: g("filter_netincomegrowthyoy").unwrap_or(f64::NAN),
                    revenue_growth: g("filter_salesgrowthyoy").unwrap_or(f64::NAN),
                    earnings_per_share_growth: g("filter_epsgrowthyoy").unwrap_or(f64::NAN),
                    dividend_growth: g("filter_dpsyoy").unwrap_or(f64::NAN),
                    return_on_assets: g("filter_roa"),
                    asset_turnover: g("filter_asset_turnover"),
                    asset_growth: g("filter_assetgrowthyoy"),
                    dividend_payout: g("filter_dpseps"),
                    five_year_average_dividend: g("filter_fiveyearavgdps"),
                    dividend_per_share: g("filter_dividend"),
                    month_change: g("filter_prevonemonthchg").unwrap_or(f64::NAN),
                    year_change: g("filter_prevyearchg").unwrap_or(f64::NAN),
                    change: g("filter_prevchg").unwrap_or(f64::NAN),
                    turnover_yuan: g("filter_balance").unwrap_or(f64::NAN),
                    volume: g("filter_total_amount").unwrap_or(f64::NAN),
                    deepseek_concept: false,
                    industry,
                },
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(lb_client::LbError::Invalid(
            "选股结果行缺少代码、名称或指标数组",
        ))?;
    Ok(ScreenerResult { total, hits })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn adds_indicator_bucket_counts_and_preserves_unknowns() {
        assert_eq!(drawing_count(&json!({"items":[
            {"item_values":["-2.4", "18"]},
            {"item_values":["-0.3", 32]},
            {"item_values":["0.1", "160"]},
        ]})), Some(210));
        assert_eq!(drawing_count(&json!({"items":[{"item_values":["0.1","invalid"]}]})), None);
        assert_eq!(drawing_count(&json!({})), None);
    }

    #[test]
    fn decodes_official_strategy_shape() {
        let data = json!({"code":0,"data":{"strategys":[
            {"id":"54","market":"CN","name":"今日大涨股票","description":"今天大幅度上涨的股票",
             "three_months_chg":"-0.3508","risk":3,
             "filter":{"filters":[{"key":"filter_prevchg","min":"20"}]} },
            {"id":"63","market":"CN","name":"高股息","description":"股息率较高的股票",
             "filter":{"filters":[{"key":"filter_divyld","min":"6"},{"key":"filter_dpsyoy","min":"0"}]}}
        ]}});
        let list = decode_strategies(&data);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "今日大涨股票");
        assert_eq!(list[0].filter.filters[0].key, "filter_prevchg");
        assert_eq!(list[0].filter.filters[0].min.as_deref(), Some("20"));
        assert_eq!(list[0].three_month_return(), Some(-0.3508));
        assert_eq!(list[0].risk_label(), Some("高"));
        assert_eq!(list[1].three_month_return(), None);
        assert_eq!(list[1].risk_label(), None);
    }

    #[test]
    fn decodes_official_result_and_converts_units() {
        // 腾讯控股样本（2026-12-01 抓包）：市值 3.18 万亿元、负债 1.23 万亿元、ROE 等
        let data = json!({"code":0,"data":{"total":2872,"items":[{
        "counter_id":"ST/HK/700","name":"腾讯控股",
        "indicators":[
            {"key":"filter_prevclose","name":"价格","value":349.6},
            {"key":"filter_prevchg","name":"最新涨跌幅","value":-2.67},
            {"key":"filter_marketcap","name":"市值","value":3178788632218.4},
            {"key":"filter_circulating_marketcap","name":"流通市值","value":3178788632218.4},
            {"key":"filter_liabilities","name":"总负债","value":1227058936645.0},
            {"key":"filter_la","name":"资产负债率","value":44.691},
            {"key":"filter_roe","name":"ROE","value":"22.5"}
        ]}]}});
        let r = decode_result(&data).unwrap();
        assert_eq!(r.total, 2872);
        assert_eq!(r.hits.len(), 1);
        let h = &r.hits[0];
        assert_eq!(h.symbol, "700.HK");
        assert!((h.fundamentals.shares_in_billions - 3178788632218.4 / 1e9 / 349.6).abs() < 1e-6);
        assert!((h.fundamentals.float_fraction - 1.0).abs() < 1e-9);
        assert!((h.fundamentals.debt_in_hundred_millions - 12270.589).abs() < 0.01);
        assert!((h.fundamentals.debt_ratio - 44.691).abs() < 1e-9);
        assert_eq!(h.fundamentals.return_on_equity, 22.5, "字符串数字也要能解");
    }

    #[test]
    fn decodes_new_fundamentals_and_preserves_unknown_values() {
        let result = decode_result(&json!({"total": 2, "items": [
            {"counter_id":"ST/HK/700","name":"有数据","indicators":[
                {"key":"filter_roa","value":"-5.2"},
                {"key":"filter_asset_turnover","value":0.62},
                {"key":"filter_assetgrowthyoy","value":"11.2"},
                {"key":"filter_dpseps","value":30.1},
                {"key":"filter_fiveyearavgdps","value":"1.01"},
                {"key":"filter_dividend","value":0}
            ]},
            {"counter_id":"ST/HK/789","name":"暂无数据","indicators":[
                {"key":"filter_fiveyearavgdps","value":null}
            ]}
        ]})).unwrap();
        let present = &result.hits[0].fundamentals;
        let missing = &result.hits[1].fundamentals;
        for (actual, expected, unknown) in [
            (present.return_on_assets, -5.2, missing.return_on_assets),
            (present.asset_turnover, 0.62, missing.asset_turnover),
            (present.asset_growth, 11.2, missing.asset_growth),
            (present.dividend_payout, 30.1, missing.dividend_payout),
            (present.five_year_average_dividend, 1.01, missing.five_year_average_dividend),
            (present.dividend_per_share, 0.0, missing.dividend_per_share),
        ] {
            assert_eq!(actual, Some(expected));
            assert_eq!(unknown, None);
        }
    }

    #[test]
    fn distinguishes_missing_results_from_empty_matches() {
        assert!(decode_result(&json!({"items":[]})).is_err());
        assert!(decode_result(&json!({"total":1,"items":[{}]})).is_err());
        assert!(
            decode_result(&json!({"total":0,"items":[]}))
                .unwrap()
                .hits
                .is_empty()
        );
    }

    #[test]
    fn screener_keeps_price_precision_and_industry_text() {
        let result = decode_result(&json!({"total": 1, "items": [{
            "counter_id": "ST/US/PBLA",
            "name": "Sample",
            "indicators": [
                {"key": "filter_prevclose", "value": "0.0002"},
                {"key": "filter_industry", "value": " 生物科技 "}
            ]
        }]})).unwrap();
        assert_eq!(result.hits[0].price.as_deref(), Some("0.0002"));
        assert_eq!(result.hits[0].fundamentals.industry.as_deref(), Some("生物科技"));
    }

    #[test]
    fn search_body_matches_captured_shape() {
        let body = search_body(
            ScreenerMarket::Cn,
            &[OfficialFilter {
                key: "filter_roe".into(),
                min: Some("10".into()),
                max: None,
                value: None,
            }],
            &[],
            &["filter_prevclose"],
            0,
            50,
        );
        assert_eq!(body["market"], "CN");
        assert_eq!(body["page"], 0);
        assert_eq!(body["size"], 50);
        assert_eq!(body["returns"][0], "filter_prevclose");
        assert_eq!(body["filters"][0]["key"], "filter_roe");
        assert_eq!(body["filters"][0]["min"], "10");
        assert!(body["filters"][0].get("max").is_none(), "没有的区间端不传");
    }
}
