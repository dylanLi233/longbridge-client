use std::{fmt::Display, str::FromStr, sync::Arc, time::{Duration, SystemTime}};

use reqwest::{Method, StatusCode, Url};
use serde::{
    Deserialize, Deserializer,
    de::{DeserializeOwned, Error as _},
};
use serde_json::{Value, json};
use tokio::{
    sync::{Mutex, MutexGuard},
    time::{Instant, sleep_until},
};

use crate::{
    ChangeAlert, Credentials, FlowDetail, GridOrderBatch, LbError, OrderBatch, OrderQuery, QuoteSocket, Result,
    ScanChallenge, auth::ScanReply, http_sign, order_symbol, proto::gateway,
};

const API_ORIGIN: &str = "https://api.lbkrs.com/";
const API_KEY: &str = "be28a2a8c8c503c266345c95efa5cedd";
const SCAN_API_KEY: &str = "41fc6d99c85b024dd0bf4c3266e506c1";
const PNL_LATEST_DT: &str = "/v1/portfolio/pnl/latest_dt";
const PNL_PROFIT_SUMMARY: &str = "/portfolio/asset/GetProfitAnalysisSummary";
const TRADE_ANALYSIS: &str = "/v1/orders/trade_analysis";
/// 选股器：真正的筛选查询。需要 account_token（x-authorization），缺了 → 403201。
const SCREENER_AI_SEARCH: &str = "/v1/calc/filter/ai/search";
/// 模拟盘 trade token 的换取与续期
const TRADE_AUTH: &str = "/member/trade/auth";
const TRADE_REFRESH_TOKEN: &str = "/member/trade/refresh_token";
const FINANCE_DATE_POINT: &str = "/v1/stock_info/finance_calendar/date_point";
const FINANCE_CALENDAR: &str = "/v2/stock_info/finance_calendar";
const FINANCE_INDUSTRY: &str = "/v1/stock_info/finance_calendar/industry";
const USER_AGENT: &str = "macos/aarch64(26.6.2) engine/v0.12.4 longbridge-gpui/1.2.0";
const REST_INTERVAL: Duration = Duration::from_millis(150);
static LAST_REQUEST: Mutex<Option<Instant>> = Mutex::const_new(None);

#[derive(Debug)]
pub struct RestResponse<T> {
    pub status: StatusCode,
    pub data: T,
}

#[derive(Debug, Clone, Default)]
pub struct RecentTrade {
    pub trade: crate::proto::quote::Trade,
    pub exchange_id: Option<u32>,
}

impl RecentTrade {
    pub fn exchange_name(&self) -> Option<&'static str> {
        // exchange_detail from the desktop /v2/quote/app_config response.
        const NAMES: [&str; 19] = [
            "AMEX", "BX", "NSX", "EDGA", "EDGX", "LTSE", "CHX", "NYSE", "ARCA", "NASDAQ",
            "PHLX", "FINRA", "IEX", "BYX", "BZX", "MIAX", "MEMX", "BOATS", "IBKR",
        ];
        let index = self.exchange_id?.checked_sub(1)? as usize;
        NAMES.get(index).copied()
    }
}

/// 会话续期观察者：滚动刷新成功后以新凭证 JSON 调用
type RefreshObserver = Arc<dyn Fn(&str) + Send + Sync>;
type RenewalRejectionObserver = Arc<dyn Fn(&LbError) + Send + Sync>;

#[derive(Clone)]
pub struct LbClient {
    inner: Arc<ClientInner>,
}

struct ClientInner {
    http: reqwest::Client,
    origin: Url,
    device_id: String,
    guest_token: Option<String>,
    session: Mutex<Session>,
    /// 会话续期成功后的观察者（落盘保活用）：参数为刷新后的完整凭证 JSON
    refresh_observer: Mutex<Option<RefreshObserver>>,
    renewal_rejection_observer: Mutex<Option<RenewalRejectionObserver>>,
}

struct Session {
    credentials: Option<Credentials>,
    rejected: bool,
}

struct RestAuth<'a> {
    token: &'a str,
    api_key: &'static str,
    account_token: Option<&'a str>,
}

impl<'a> RestAuth<'a> {
    fn scan(token: &'a str) -> Self {
        Self {
            token,
            api_key: SCAN_API_KEY,
            account_token: None,
        }
    }

    fn session(token: &'a str) -> Self {
        Self {
            token,
            api_key: API_KEY,
            account_token: None,
        }
    }

    fn for_get(endpoint: &str, credentials: &'a Credentials) -> Result<Self> {
        let mut auth = Self::session(credentials.token());
        if Credentials::needs_trade_token(endpoint) {
            auth.account_token = Some(credentials.account_token()?);
        }
        Ok(auth)
    }
}

/// `/member/trade/auth` 与 `/member/trade/refresh_token` 的 data.token 形状
struct TradeToken {
    token: String,
    refresh: Option<String>,
}

fn trade_token_of(data: &Value) -> Option<TradeToken> {
    // typed request() 已解 envelope，data 就是 data 字段本身；兼容未解包的
    let root = data.get("data").unwrap_or(data);
    let t = root.get("token")?;
    Some(TradeToken {
        token: t.get("token")?.as_str()?.to_owned(),
        refresh: t.get("refresh_token").and_then(Value::as_str).map(str::to_owned),
    })
}

#[derive(Deserialize)]
struct Envelope {
    code: i64,
    data: Option<Value>,
}

impl LbClient {
    pub fn new(device_id: impl Into<String>, credentials: Option<Credentials>) -> Result<Self> {
        Self::with_guest_token(device_id, credentials, None)
    }

    /// Use an anonymous session token supplied by the caller if the scan endpoint requires one.
    pub fn with_guest_token(
        device_id: impl Into<String>,
        credentials: Option<Credentials>,
        guest_token: Option<String>,
    ) -> Result<Self> {
        Self::with_origin(
            Url::parse(API_ORIGIN).map_err(|_| LbError::Invalid("API URL"))?,
            device_id.into(),
            credentials,
            guest_token,
        )
    }

    pub(crate) fn with_origin(
        origin: Url,
        device_id: String,
        credentials: Option<Credentials>,
        guest_token: Option<String>,
    ) -> Result<Self> {
        let http = http_client()?;
        Ok(Self {
            inner: Arc::new(ClientInner {
                http,
                origin,
                device_id,
                guest_token,
                session: Mutex::new(Session {
                    credentials,
                    rejected: false,
                }),
                refresh_observer: Mutex::new(None),
                renewal_rejection_observer: Mutex::new(None),
            }),
        })
    }

    /// 注册会话续期观察者：每次滚动刷新成功后以新凭证 JSON 调用（落盘保活用）
    pub async fn set_refresh_observer(&self, observer: Arc<dyn Fn(&str) + Send + Sync>) {
        *self.inner.refresh_observer.lock().await = Some(observer);
    }

    /// Reports a terminal renewal rejection, including renewals triggered by data requests.
    pub async fn set_renewal_rejection_observer(
        &self,
        observer: Arc<dyn Fn(&LbError) + Send + Sync>,
    ) {
        *self.inner.renewal_rejection_observer.lock().await = Some(observer);
    }

    pub async fn credentials(&self) -> Option<Credentials> {
        let session = self.inner.session.lock().await;
        if session.rejected {
            None
        } else {
            session.credentials.clone()
        }
    }

    pub(crate) async fn set_credentials(&self, credentials: Credentials) {
        *self.inner.session.lock().await = Session {
            credentials: Some(credentials),
            rejected: false,
        };
    }

    /// 载入外部显式提供的登录态（如官方客户端数据库导入），替换当前会话。
    pub async fn replace_credentials(&self, credentials: Credentials) {
        self.set_credentials(credentials).await;
    }

    pub async fn flow_kline(&self, counter_id: &str, count: u32) -> Result<RestResponse<Value>> {
        let count = count.to_string();
        self.get(
            "/v1/quote/flow/kline",
            &[("counter_id", counter_id), ("count", &count)],
        )
        .await
    }

    pub async fn flow_minutes(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.get("/v1/quote/flow/minutes", &[("counter_id", counter_id)])
            .await
    }

    pub async fn flow_aggregate(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.get(
            "/v1/quote/flow/aggregate",
            &[("counter_id", counter_id), ("line_num", "20")],
        )
        .await
    }

    pub async fn us_short_trades(
        &self,
        counter_id: &str,
        last_timestamp: i64,
    ) -> Result<RestResponse<Value>> {
        self.get(
            "/v2/quote/us_short_trades",
            &[
                ("counter_id", counter_id),
                ("last_timestamp", &last_timestamp.to_string()),
                ("page_size", "20"),
            ],
        )
        .await
    }

    /// 桌面端同款K线接口：REST GET /v3/quote/kline，protobuf 响应（lb.quote.gateway.KlineResponse）。
    /// 实测（2026-11-25 客户端日志）：A股/港股/美股统一走此接口，counter 全格式（ST/US/AAPL 等）。
    /// line_type 用官方 Period 枚举值（1=1m, 5=5m, 1000=日K, 2000=周K, 3000=月K）。
    /// 响应为信封 {2:status_msg, 3:Any{1:type_url, 2:KlineResponse}}，此处解包 Any。
    pub async fn klines_proto(
        &self,
        counter_id: &str,
        line_type: u32,
        line_num: u32,
        timestamp: i64,
        direction: u32,
        adjust_type: u32,
    ) -> Result<crate::proto::gateway::KlineResponse> {
        let raw = self
            .get_proto(
                "/v3/quote/kline",
                &[
                    ("counter_id", counter_id),
                    ("line_type", &line_type.to_string()),
                    ("line_num", &line_num.to_string()),
                    ("timestamp", &timestamp.to_string()),
                    ("direction", &direction.to_string()),
                    ("adjust_type", &adjust_type.to_string()),
                    ("kline_session", "100"),
                    ("new_version_kline", "true"),
                    ("include_turnover_rate", "true"),
                    ("time_range", "0"),
                ],
            )
            .await?;
        decode_gateway_envelope(&raw, "type.googleapis.com/lb.quote.gateway.KlineResponse")
    }

    pub async fn flow_detail(&self, counter_id: &str) -> Result<FlowDetail> {
        let response = self
            .get("/v1/quote/flow/detail", &[("counter_id", counter_id)])
            .await?;
        decode_flow(response.data)
    }

    pub async fn market_distribution(&self, market: &str) -> Result<RestResponse<Value>> {
        self.get("/quote/index/statics", &[("counter_id", market)])
            .await
    }

    /// 官方热力图（`/v2/newmarket/global/industry_chart`，2026-11-30 实测 200）：
    /// `items[]` 行业（name/chg/market_cap/market_weight + stocks[] 个股
    /// amplitude/chg/this_year_chg/turnover_rate/volume_rate/market_cap）
    /// + `all_industry_chg`。官方 treemap 按市值切块、涨跌着色。
    pub async fn industry_heatmap(&self, market: &str) -> Result<RestResponse<Value>> {
        self.get(
            "/v2/newmarket/global/industry_chart",
            &[("market", market)],
        )
        .await
    }

    pub async fn market_alerts(&self, market: &str) -> Result<Vec<ChangeAlert>> {
        let response = self
            .change_list(&[("category", "0"), ("size", "50"), ("market", market)])
            .await?;
        Ok(decode_alerts(response.data)?
            .into_iter()
            .map(|(_, alert)| alert)
            .collect())
    }

    pub async fn change_list(&self, query: &[(&str, &str)]) -> Result<RestResponse<Value>> {
        self.get("/v1/quote/change/list", query).await
    }

    pub async fn brokers(&self, query: &[(&str, &str)]) -> Result<RestResponse<Value>> {
        self.get("/v1/quote/brokers", query).await
    }

    pub async fn industry(&self, query: &[(&str, &str)]) -> Result<RestResponse<Value>> {
        self.get("/newmarket/show_industry", query).await
    }

    pub async fn concept_stocks(&self, query: &[(&str, &str)]) -> Result<RestResponse<Value>> {
        self.get("/market/concept_stocks", query).await
    }

    pub async fn watchlist(&self) -> Result<RestResponse<Value>> {
        self.get("/v7/watchlist/groups/all", &[]).await
    }

    pub async fn social_comments(&self, query: &[(&str, &str)]) -> Result<RestResponse<Value>> {
        self.get("/v2/social/comments", query).await
    }

    pub async fn social_topics(&self, query: &[(&str, &str)]) -> Result<RestResponse<Value>> {
        self.get("/v2/social/topics", query).await
    }

    pub async fn stock_news_posts(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.post_raw(
            "/content/stock_news/posts",
            json!({"counter_ids": [counter_id], "limit": 30}),
        )
        .await
    }

    /// 财务中心（官方 financial-hub 面板）接口族，2026-11-30 实测全部 200：
    /// latest-fin-view（财报速览）、security-ratings（评级）、
    /// financial-consensus（一致预期）、panorama（全景/公司简介）、
    /// ranking-in-industry（行业排名）、dividends-info（分红历史）、
    /// shareholder-return（股东回报）。全部只吃 counter_id。
    pub async fn stock_info_latest_fin_view(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.get("/v2/stock-info/latest-fin-view", &[("counter_id", counter_id)])
            .await
    }

    pub async fn stock_info_security_ratings(
        &self,
        counter_id: &str,
    ) -> Result<RestResponse<Value>> {
        self.get("/v2/stock-info/security-ratings", &[("counter_id", counter_id)])
            .await
    }

    pub async fn stock_info_financial_consensus(
        &self,
        counter_id: &str,
    ) -> Result<RestResponse<Value>> {
        self.get(
            "/v2/stock-info/financial-consensus",
            &[("counter_id", counter_id)],
        )
        .await
    }

    pub async fn stock_info_panorama(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.get("/v1/stock-info/panorama", &[("counter_id", counter_id)])
            .await
    }

    pub async fn stock_info_ranking_in_industry(
        &self,
        counter_id: &str,
    ) -> Result<RestResponse<Value>> {
        self.get(
            "/v1/stock-info/ranking-in-industry",
            &[("counter_id", counter_id)],
        )
        .await
    }

    pub async fn stock_info_dividends_info(
        &self,
        counter_id: &str,
    ) -> Result<RestResponse<Value>> {
        self.get(
            "/v1/stock-info/get_company_dividends_info",
            &[("counter_id", counter_id)],
        )
        .await
    }

    pub async fn stock_info_shareholder_return(
        &self,
        counter_id: &str,
    ) -> Result<RestResponse<Value>> {
        self.get(
            "/v1/stock-info/get_shareholder_return_overview",
            &[("counter_id", counter_id)],
        )
        .await
    }

    /// wiki（个股全景）接口族，2026-11-30 实测：
    /// - valuation-detail：同行业对比（stocks 全行业市值；indicator 选指标）
    /// - stockfeed/dividend：历次派息明细（除权日/派息日/金额描述）
    /// - financial-consensus：未来数季度一致预期（营收/EPS 预估值 + 是否已发布）
    /// - etf-info / asset-allocation / etf-dividend：ETF 三件套，非 ETF 标的返回空
    pub async fn wiki_valuation_detail(
        &self,
        counter_id: &str,
        indicator: &str,
    ) -> Result<RestResponse<Value>> {
        self.get(
            "/stock-info/valuation-detail",
            &[("counter_id", counter_id), ("indicator", indicator)],
        )
        .await
    }

    pub async fn wiki_dividend_feed(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.get("/v1/stockfeed/dividend", &[("counter_id", counter_id)])
            .await
    }

    pub async fn wiki_financial_consensus(
        &self,
        counter_id: &str,
    ) -> Result<RestResponse<Value>> {
        self.get(
            "/v2/stock-info/financial-consensus",
            &[("counter_id", counter_id)],
        )
        .await
    }

    pub async fn leveraged_etfs_by_underlying(
        &self,
        counter_id: &str,
    ) -> Result<RestResponse<Value>> {
        self.get(
            "/v1/stock-info/get_li_etfs_by_underlying",
            &[("counter_id", counter_id)],
        )
        .await
    }

    pub async fn etfs_holding_stock(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.get("/v2/stock-info/reverse/stock", &[("counter_id", counter_id)])
            .await
    }

    pub async fn company_overview(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.get("/stock-info/comp-overview", &[("counter_id", counter_id)])
            .await
    }

    pub async fn company_profile(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.get("/stock-info/company-wiki-agg", &[("counter_id", counter_id)])
            .await
    }

    pub async fn social_activities_featured(&self) -> Result<RestResponse<Value>> {
        self.get("/v3/social/activities/featured", &[]).await
    }

    pub async fn optionchain_date_list(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.get(
            "/v4/gemini/optionchain-date-list",
            &[("underlying_counter_id", counter_id)],
        )
        .await
    }

    pub async fn option_list(
        &self,
        counter_id: &str,
        expire_date: &str,
    ) -> Result<RestResponse<Value>> {
        self.option_list_with_standard_attr(counter_id, expire_date, "0")
            .await
    }

    pub async fn option_list_with_standard_attr(
        &self,
        counter_id: &str,
        expire_date: &str,
        standard_attr: &str,
    ) -> Result<RestResponse<Value>> {
        self.get(
            "/v4/gemini/option-list",
            &[
                ("underlying_counter_id", counter_id),
                ("expire_date", expire_date),
                ("standard_attr", standard_attr),
            ],
        )
        .await
    }

    pub async fn option_volume_stats(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.get(
            "/v1/quote/option/volume_stats",
            &[("underlying_counter_id", counter_id)],
        )
        .await
    }

    pub async fn option_fields(
        &self,
        counter_ids: &[&str],
    ) -> Result<Vec<gateway::OptionSecurity>> {
        use prost::Message as _;

        let request = gateway::OptionFieldsRequest {
            securities: counter_ids
                .iter()
                .map(|id| gateway::OptionCounter {
                    counter_id: (*id).to_owned(),
                })
                .collect(),
            // Quote field selectors: LastDone, PrevClose, Amount, OpenInterest, ImpliedVolatility.
            fields: vec![2, 4, 8, 204, 208],
        };
        let raw = self
            .request_proto(
                Method::POST,
                "/v2/quote/option/fields",
                &[],
                Some(request.encode_to_vec()),
            )
            .await?;
        let response = gateway::GatewayResponse::decode(raw.as_slice())?;
        let data = response
            .data
            .filter(|_| response.code == 0)
            .ok_or(LbError::Invalid("option fields payload"))?;
        Ok(gateway::OptionFieldsResponse::decode(data.value.as_slice())?.securities)
    }

    pub async fn opchange_bigorders(&self) -> Result<RestResponse<Value>> {
        self.opchange_bigorders_query(&[]).await
    }

    pub async fn opchange_bigorders_for(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.opchange_bigorders_query(&[("underlying_counter_id", counter_id)])
            .await
    }

    async fn opchange_bigorders_query(
        &self,
        query: &[(&str, &str)],
    ) -> Result<RestResponse<Value>> {
        self.get("/v1/opchange/bigorder/lists", query).await
    }

    pub async fn opchange_unusual_volume(&self) -> Result<RestResponse<Value>> {
        self.opchange_unusual_volume_query(&[]).await
    }

    pub async fn opchange_unusual_volume_for(
        &self,
        counter_id: &str,
    ) -> Result<RestResponse<Value>> {
        self.opchange_unusual_volume_query(&[("underlying_counter_id", counter_id)])
            .await
    }

    async fn opchange_unusual_volume_query(
        &self,
        query: &[(&str, &str)],
    ) -> Result<RestResponse<Value>> {
        self.get("/v1/opchange/unusualvol/lists", query).await
    }

    pub async fn shareholders_major(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.get(
            "/v1/stock-info/get_company_major_shareholders",
            &[("counter_id", counter_id)],
        )
        .await
    }

    pub async fn shareholders_summary(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.get(
            "/v1/stock-info/get_company_sharholders_summary",
            &[("counter_id", counter_id)],
        )
        .await
    }

    pub async fn financial_consensus(
        &self,
        counter_id: &str,
        period_type: &str,
    ) -> Result<RestResponse<Value>> {
        self.get(
            "/v2/stock-info/financial-consensus",
            &[("counter_id", counter_id), ("period_type", period_type)],
        )
        .await
    }

    pub async fn portfolio(&self) -> Result<RestResponse<Value>> {
        self.get("/v6/portfolio/detail", &[]).await
    }

    pub async fn trade_analysis(&self, market: &str) -> Result<RestResponse<Value>> {
        self.get(TRADE_ANALYSIS, &[("market", market)]).await
    }

    pub async fn pnl_latest_dt(&self) -> Result<RestResponse<Value>> {
        self.get(PNL_LATEST_DT, &[]).await
    }

    pub async fn pnl_profit_summary(
        &self,
        currency: &str,
        start: i64,
        end: i64,
    ) -> Result<RestResponse<Value>> {
        self.get(
            PNL_PROFIT_SUMMARY,
            &[
                ("currency", currency),
                ("start", &start.to_string()),
                ("end", &end.to_string()),
            ],
        )
        .await
    }

    pub async fn quant_strategies(&self) -> Result<RestResponse<Value>> {
        self.get("/v1/quote/quant/strategies", &[]).await
    }

    pub async fn quant_signal_alerts(&self) -> Result<RestResponse<Value>> {
        self.get("/v1/quote/quant/signal_alerts", &[]).await
    }

    pub async fn quant_backtestes(&self, query: &[(&str, &str)]) -> Result<RestResponse<Value>> {
        self.get("/v1/quote/quant/backtestes", query).await
    }

    pub async fn quant_signal_triggers(
        &self,
        query: &[(&str, &str)],
    ) -> Result<RestResponse<Value>> {
        self.get("/v1/quote/quant/signal_alert/triggers", query)
            .await
    }

    pub async fn market_indexes(&self) -> Result<RestResponse<Value>> {
        self.get("/market/indexes", &[("market", "ALL")]).await
    }

    /// 当日分时线（分钟级价格序列，含昨收，用于面积分时图）。
    ///
    /// 注意：官方二进制里 `/v1/quote/price_line` 紧跟 `portfolio/asset/`，是
    /// **持仓资产分时线**；对个股/指数一律返回 200 + `prices: []`，用它画分时图
    /// 必然空图（曾表现为「分时线响应无法解析」）。看盘用的是
    /// `/v5/quote/stock/timeshares`。
    pub async fn timeshares(&self, counter_id: &str) -> Result<RestResponse<Value>> {
        self.get(
            "/v5/quote/stock/timeshares",
            &[("counter_id", counter_id)],
        )
        .await
    }

    pub(crate) async fn stock_detail(&self, counter_id: &str) -> Result<gateway::StockDetail> {
        let raw = self
            .get_proto("/v3/quote/stock/detail", &[("counter_id", counter_id)])
            .await?;
        let detail: gateway::StockDetail =
            decode_gateway_envelope(&raw, "type.googleapis.com/lb.quote.gateway.StockDetail")?;
        if detail.counter_id != counter_id {
            return Err(LbError::Invalid("stock detail counter ID"));
        }
        Ok(detail)
    }

    pub async fn websocket_otp(&self) -> Result<String> {
        let otp: Otp = self.get("/v2/websocket/otp", &[]).await?.data;
        if otp.otp.is_empty() {
            return Err(LbError::Invalid("WebSocket OTP"));
        }
        Ok(otp.otp)
    }

    pub async fn request_scan(&self) -> Result<ScanChallenge> {
        let response = self
            .request::<ScanReply>(
                Method::POST,
                "/v1/auth/request_scan_login",
                &[],
                None,
                RestAuth::scan(self.guest_token()),
            )
            .await?;
        ScanChallenge::from_reply(response.data)
    }

    /// Waits up to the challenge expiration time, polling no faster than every two seconds.
    pub async fn complete_scan(&self, challenge: &ScanChallenge) -> Result<Credentials> {
        loop {
            let next = Instant::now() + Duration::from_secs(2);
            if next >= challenge.deadline {
                sleep_until(challenge.deadline).await;
                return Err(LbError::ScanExpired);
            }
            sleep_until(next).await;
            let response = tokio::time::timeout_at(
                challenge.deadline,
                self.request::<Value>(
                    Method::POST,
                    "/v1/auth/scan_login",
                    &[],
                    Some(json!({ "token": &challenge.token })),
                    RestAuth::scan(self.guest_token()),
                ),
            )
            .await
            .map_err(|_| LbError::ScanExpired)??;
            match response.data.get("credentials") {
                Some(Value::Null) => {}
                Some(_) => {
                    let credentials = Credentials::from_data(&response.data)?;
                    self.set_credentials(credentials.clone()).await;
                    return Ok(credentials);
                }
                None => return Err(LbError::Invalid("scan poll response")),
            }
        }
    }

    fn guest_token(&self) -> &str {
        self.inner.guest_token.as_deref().unwrap_or_default()
    }

    pub(crate) async fn valid_credentials(&self) -> Result<Credentials> {
        self.renew(None).await
    }

    /// 需要 trade token 的接口，先确保 `account_token` 新鲜（5 分钟有效期，临期自动换）。
    /// 换法：优先 `trade_refresh_token`（24h）→ `/member/trade/refresh_token`；
    /// 没有或被拒 → `/member/trade/auth`（模拟盘不校验密码，密文随便发）。
    /// 换到的凭证写回 session 并落盘（经 refresh observer）。
    pub(crate) async fn ensure_trade_token(&self, endpoint: &str) -> Result<Credentials> {
        let credentials = self.valid_credentials().await?;
        if !Credentials::needs_trade_token(endpoint) || !credentials.trade_token_stale() {
            return Ok(credentials);
        }
        let headers = [
            ("account-channel", "lb_papertrading"),
            ("x-target-org-id", "1"),
        ];
        let mut next: Option<Credentials> = None;
        if let Some(refresh) = credentials.trade_refresh_token().filter(|r| !r.is_empty()) {
            let body = json!({ "refresh_token": refresh });
            if let Ok(response) = self
                .request_with(
                    Method::POST,
                    TRADE_REFRESH_TOKEN,
                    &[],
                    Some(body),
                    RestAuth::session(credentials.token()),
                    &headers,
                )
                .await
                && let Some(token) = trade_token_of(&response.data)
            {
                next = Some(credentials.with_trade_token(&token.token, token.refresh.as_deref()));
            }
        }
        if next.is_none() {
            // 模拟盘不校验交易密码：密文随便发也 200（2026-12-01 实测 A/B 账户均如此）
            let body = json!({ "trade_password": "", "type": "trade" });
            let response = self
                .request_with(
                    Method::POST,
                    TRADE_AUTH,
                    &[],
                    Some(body),
                    RestAuth::session(credentials.token()),
                    &headers,
                )
                .await?;
            let token = trade_token_of(&response.data)
                .ok_or_else(|| LbError::Invalid("trade/auth 响应无 token"))?;
            next = Some(credentials.with_trade_token(&token.token, token.refresh.as_deref()));
        }
        let next = next.expect("trade token 已换到");
        if next.trade_token_stale() {
            return Err(LbError::Invalid("换到的 trade token 已过期"));
        }
        let mut session = self.inner.session.lock().await;
        session.credentials = Some(next.clone());
        drop(session);
        if let Some(observer) = self.inner.refresh_observer.lock().await.as_ref() {
            observer(&next.to_persisted_json());
        }
        Ok(next)
    }

    /// 会话保活：主动触发续期检查（临期自动滚动），供外部 KeepAlive 调用。
    /// 返回当前有效凭证；无会话或已失效时返回 Err。
    pub async fn keepalive(&self) -> Result<Credentials> {
        self.valid_credentials().await
    }

    async fn renew(&self, rejected_token: Option<&str>) -> Result<Credentials> {
        // Keep the session locked through renewal so concurrent requests share a single rotation.
        let mut session = self.inner.session.lock().await;
        if session.rejected {
            return Err(LbError::SessionExpired);
        }
        let credentials = session.credentials.as_ref().ok_or(LbError::NoSession)?;
        if rejected_token != Some(credentials.token()) && !credentials.renew_soon()? {
            return Ok(credentials.clone());
        }
        if credentials.refresh_token().is_empty() {
            session.rejected = true;
            return Err(LbError::SessionExpired);
        }

        let refreshed = self
            .request::<Value>(
                Method::POST,
                "/auth/refresh_token",
                &[],
                Some(json!({"refresh_token": credentials.refresh_token()})),
                RestAuth::session(credentials.token()),
            )
            .await;
        let response = match refreshed {
            Err(error @ LbError::Rest { status, .. })
                if status.is_client_error()
                    && !matches!(
                        status,
                        StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT
                    ) =>
            {
                session.rejected = true;
                let error = LbError::SessionRenewal(Box::new(error));
                let observer = self.inner.renewal_rejection_observer.lock().await.clone();
                drop(session);
                if let Some(observer) = observer {
                    observer(&error);
                }
                return Err(error);
            }
            result => result?,
        };
        let next = Credentials::from_data(&response.data)?;
        let next = credentials.refreshed(next);
        if next.renew_soon()? {
            return Err(LbError::Invalid("renewed JWT expiration"));
        }
        session.credentials = Some(next.clone());
        let observer = self.inner.refresh_observer.lock().await.clone();
        drop(session);

        if let Some(observer) = observer {
            observer(&next.to_persisted_json());
        }
        Ok(next)
    }

    /// 原始 GET 探测：把未建模的接口响应原样交回调用方。
    ///
    /// 用途是给 `examples/*_probe.rs` 核对官方接口真实形状，业务代码不应依赖它；
    /// 已验证的接口应当补上强类型方法（如 `timeshares`）。
    /// Recent exchange trades returned by the desktop quote service.
    pub async fn recent_trades(&self, symbol: &str, count: usize) -> Result<Vec<crate::proto::quote::Trade>> {
        Ok(self.recent_trades_with_exchanges(symbol, count).await?
            .into_iter().map(|row| row.trade).collect())
    }

    pub async fn recent_trades_with_exchanges(&self, symbol: &str, count: usize) -> Result<Vec<RecentTrade>> {
        self.desktop_trades(symbol, count, false).await
    }

    pub async fn pre_market_trades(&self, symbol: &str, count: usize) -> Result<Vec<RecentTrade>> {
        self.desktop_trades(symbol, count, true).await
    }

    async fn desktop_trades(&self, symbol: &str, count: usize, pre_market: bool) -> Result<Vec<RecentTrade>> {
        use crate::proto::quote::Trade;

        #[derive(Deserialize)]
        struct QuoteTrades {
            trades: Vec<TradeRow>,
            #[serde(default)]
            display_exchange: bool,
        }

        #[derive(Deserialize)]
        struct TradeRow {
            price: String,
            amount: String,
            timestamp: String,
            trade_type: String,
            direction: i32,
            trade_session: i32,
            exchange_id: Option<u32>,
        }

        let counter = crate::desktop_counter_id(symbol);
        let count = count.to_string();
        let mut query = vec![("counter_id", counter.as_str()), ("count", count.as_str())];
        if pre_market {
            // This endpoint selects the session with trade_type.
            query.push(("trade_type", "1"));
        }
        let response: RestResponse<QuoteTrades> = self.get("/v1/quote/trades", &query).await?;
        let QuoteTrades { trades, display_exchange } = response.data;
        if pre_market && trades.iter().any(|trade| trade.trade_session != 1) {
            return Err(LbError::Invalid("pre-market trade session"));
        }
        let mut trades = trades.into_iter().map(|row| {
            let volume = row.amount.parse().map_err(|_| LbError::Invalid("trade quantity"))?;
            let timestamp = row.timestamp.parse().map_err(|_| LbError::Invalid("trade timestamp"))?;
            if volume <= 0 || timestamp <= 0 || crate::market::decimal(&row.price)? <= 0. {
                return Err(LbError::Invalid("trade response data"));
            }
            Ok(RecentTrade {
                trade: Trade {
                    price: row.price, volume, timestamp, trade_type: row.trade_type,
                    direction: row.direction, trade_session: row.trade_session,
                },
                exchange_id: row.exchange_id.filter(|&id| display_exchange && id != 0),
            })
        }).collect::<Result<Vec<_>>>()?;
        trades.reverse();
        trades.sort_by_key(|row| std::cmp::Reverse(row.trade.timestamp));
        Ok(trades)
    }

    pub async fn get_raw(
        &self,
        endpoint: &str,
        query: &[(&str, &str)],
    ) -> Result<RestResponse<Value>> {
        self.get(endpoint, query).await
    }

    /// 官方选股器推荐策略（服务端下发，含 filter 定义）。
    /// 不需要 account_token。`market` 取 `CN` / `HK` / `US` / `SG`。
    pub async fn screener_strategies(
        &self,
        market: &str,
    ) -> Result<RestResponse<Value>> {
        self.get("/calc/screener/ai/recommend/strategy", &[("market", market)])
            .await
    }

    /// 官方选股器指标字典（6 组 39 个指标，各指标的 min/max/默认值）。
    pub async fn screener_indicator_config(&self) -> Result<RestResponse<Value>> {
        self.get("/v1/calc/screener/ai/config/web", &[]).await
    }

    /// 官方选股器筛选查询。body 形状（抓包 2026-12-01）：
    /// `{page, size, market, tags:[], industries:[], returns:[key...], sort_by, sort_order,
    ///   filters:[{key, min?, max?, value?}]}`
    /// 响应 `data = {total, items:[{counter_id, name, indicators:[{key, name, value}]}]}`。
    /// 需要 account_token。
    pub async fn screener_search(&self, body: Value) -> Result<RestResponse<Value>> {
        // 官方客户端所有请求带 account-channel / x-target-org-id（不参与签名，服务端校验）
        let credentials = self.ensure_trade_token(SCREENER_AI_SEARCH).await?;
        self.request_with(
            Method::POST,
            SCREENER_AI_SEARCH,
            &[],
            Some(body),
            RestAuth::for_get(SCREENER_AI_SEARCH, &credentials)?,
            &[("account-channel", "lb_papertrading"), ("x-target-org-id", "1")],
        )
        .await
    }

    /// 带额外头的 POST 探针。官方客户端所有请求都带 `account-channel` / `x-target-org-id` /
    /// `x-target-aaid`，`/member/trade/auth` 等接口校验它们。
    pub async fn post_raw_with_headers(
        &self,
        endpoint: &str,
        body: Value,
        extra_headers: &[(&str, &str)],
    ) -> Result<RestResponse<Value>> {
        let credentials = self.ensure_trade_token(endpoint).await?;
        self.request_with(
            Method::POST,
            endpoint,
            &[],
            Some(body),
            RestAuth::for_get(endpoint, &credentials)?,
            extra_headers,
        )
        .await
    }

    /// 财报日历：日历上的点（哪些天有披露）。`markets` 取 `CN` / `HK` / `US`。
    /// 不需要 trade token，只要 POST 签名对（2026-12-01 实测 A 账户 200）。
    pub async fn finance_calendar_date_points(
        &self,
        start_date: &str,
        end_date: &str,
        markets: &[&str],
    ) -> Result<RestResponse<Value>> {
        let body = json!({
            "calendar_type": "earning",
            "start_date": start_date,
            "end_date": end_date,
            "activity_type": "",
            "industry_ids": [],
            "with_calendar_items": true,
            "markets": markets,
        });
        self.post_raw(FINANCE_DATE_POINT, body).await
    }

    /// 财报日历：披露列表。
    /// `count` 是**每天几条**：周卡片摘要用 3，展开某天用那天的总数。
    /// `date == date_end` 单日全量；`date < date_end` 多日摘要。
    pub async fn finance_calendar_list(
        &self,
        date: &str,
        date_end: &str,
        count: usize,
        markets: &[&str],
    ) -> Result<RestResponse<Value>> {
        let body = json!({
            "date": date,
            "date_end": date_end,
            "types": ["earning"],
            "next": "later",
            "count": count.to_string(),
            "markets": markets,
        });
        self.post_raw(FINANCE_CALENDAR, body).await
    }

    /// 财报日历：行业筛选项（中金一级 24 个）
    pub async fn finance_calendar_industries(&self) -> Result<RestResponse<Value>> {
        self.get_raw(FINANCE_INDUSTRY, &[]).await
    }

    /// 任意 POST 接口探针：按官方客户端的 JSON body 形状直发，返回原始 `data`。
    /// 用于逆向尚未接入的接口（如财报日历），确认形状后再写 typed 封装。
    pub async fn post_raw(
        &self,
        endpoint: &str,
        body: Value,
    ) -> Result<RestResponse<Value>> {
        let credentials = self.valid_credentials().await?;
        self.request(
            Method::POST,
            endpoint,
            &[],
            Some(body),
            RestAuth::for_get(endpoint, &credentials)?,
        )
        .await
    }

    async fn get<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        query: &[(&str, &str)],
    ) -> Result<RestResponse<T>> {
        let credentials = self.valid_credentials().await?;
        let response = self
            .request(
                Method::GET,
                endpoint,
                query,
                None,
                RestAuth::for_get(endpoint, &credentials)?,
            )
            .await;
        let Err(error) = response else {
            return response;
        };
        if !error.auth_rejected() {
            return Err(error);
        }
        let next = self
            .renew(Some(credentials.token()))
            .await
            .map_err(|renewal| LbError::Reauthentication {
                request: Box::new(error),
                renewal: Box::new(renewal),
            })?;
        let response = self
            .request(
                Method::GET,
                endpoint,
                query,
                None,
                RestAuth::for_get(endpoint, &next)?,
            )
            .await;
        if let Err(error) = &response
            && error.auth_rejected()
        {
            let mut session = self.inner.session.lock().await;
            if session
                .credentials
                .as_ref()
                .is_some_and(|current| current.token() == next.token())
            {
                session.rejected = true;
            }
        }
        response
    }

    async fn request<T: DeserializeOwned>(
        &self,
        method: Method,
        endpoint: &str,
        query: &[(&str, &str)],
        body: Option<Value>,
        auth: RestAuth<'_>,
    ) -> Result<RestResponse<T>> {
        self.request_with(method, endpoint, query, body, auth, &[]).await
    }

    /// `request` 的带额外请求头版本。`/member/trade/auth` 需要 `account-channel` /
    /// `x-target-org-id` / `x-target-aaid`（官方客户端登录流程里带，不参与签名）。
    async fn request_with<T: DeserializeOwned>(
        &self,
        method: Method,
        endpoint: &str,
        query: &[(&str, &str)],
        body: Option<Value>,
        auth: RestAuth<'_>,
        extra_headers: &[(&str, &str)],
    ) -> Result<RestResponse<T>> {
        let RestAuth {
            token,
            api_key,
            account_token,
        } = auth;
        let mut url = self
            .inner
            .origin
            .join(endpoint)
            .map_err(|_| LbError::Invalid("REST path"))?;
        // Encode query parameters individually and preserve slash in the counter_id value.
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
            let serialized = url.query().ok_or(LbError::Invalid("REST query"))?;
            let serialized = serialized.replace("%2F", "/");
            url.set_query(Some(&serialized));
        }
        let mut last = wait_for_rest_slot().await;
        let timestamp = http_sign::timestamp()?;
        let resource = match url.query() {
            Some(query) => format!("{}?{query}", url.path()),
            None => url.path().to_owned(),
        };
        // POST 的签名要把 body 展平后拼进去（GET 为 None）
        let signature = http_sign::sign(
            method.as_str(),
            &resource,
            &timestamp,
            token,
            body.as_ref(),
        );
        let mut request = self
            .inner
            .http
            .request(method, url)
            .header("x-api-key", api_key)
            .header("x-api-signature", signature)
            .header("x-timestamp", timestamp)
            .header("x-device-id", &self.inner.device_id)
            .header("x-app-id", "longbridge");
        if !token.is_empty() {
            request = request.header("authorization", token);
        }
        if let Some(token) = account_token {
            request = request.header("x-authorization", token);
        }
        for (name, value) in extra_headers {
            request = request.header(*name, *value);
        }
        if let Some(body) = &body {
            request = request.json(body);
        }
        *last = Some(Instant::now());
        let response = request.send().await;
        drop(last);
        decode_response(response?, endpoint).await
    }

    /// proto 版 GET：与 request() 相同的签名头，外加 accept: application/proto，
    /// 返回原始响应字节（proto 解码由调用方做）。桌面端 /v3/quote/kline 即此形态。
    async fn get_proto(&self, endpoint: &str, query: &[(&str, &str)]) -> Result<Vec<u8>> {
        self.request_proto(Method::GET, endpoint, query, None).await
    }

    async fn request_proto(
        &self,
        method: Method,
        endpoint: &str,
        query: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> Result<Vec<u8>> {
        let credentials = self.valid_credentials().await?;
        let mut url = self
            .inner
            .origin
            .join(endpoint)
            .map_err(|_| LbError::Invalid("REST path"))?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
            let serialized = url.query().ok_or(LbError::Invalid("REST query"))?;
            let serialized = serialized.replace("%2F", "/");
            url.set_query(Some(&serialized));
        }
        let mut last = wait_for_rest_slot().await;
        let timestamp = http_sign::timestamp()?;
        let resource = match url.query() {
            Some(query) => format!("{}?{query}", url.path()),
            None => url.path().to_owned(),
        };
        let auth = RestAuth::session(credentials.token());
        let signature = http_sign::sign(method.as_str(), &resource, &timestamp, auth.token, None);
        let mut request = self
            .inner
            .http
            .request(method, url)
            .header("accept", "application/proto")
            .header("x-api-key", auth.api_key)
            .header("x-api-signature", signature)
            .header("x-timestamp", timestamp)
            .header("x-device-id", &self.inner.device_id)
            .header("x-app-id", "longbridge")
            .header("authorization", auth.token);
        if let Some(body) = body {
            request = request
                .header("content-type", "application/proto")
                .body(body);
        }
        let response = request.send().await;
        *last = Some(Instant::now());
        drop(last);
        let response = response?;
        let status = response.status();
        let raw = response.bytes().await?;
        if !status.is_success() {
            return Err(LbError::Rest {
                endpoint: endpoint.to_owned(),
                status,
                code: None,
            });
        }
        Ok(raw.to_vec())
    }
}

fn http_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(10))
        .build()?)
}

async fn wait_for_rest_slot() -> MutexGuard<'static, Option<Instant>> {
    let last = LAST_REQUEST.lock().await;
    if let Some(previous) = *last {
        sleep_until(previous + REST_INTERVAL).await;
    }
    last
}

async fn decode_response<T: DeserializeOwned>(
    response: reqwest::Response,
    endpoint: &str,
) -> Result<RestResponse<T>> {
    let status = response.status();
    let raw = response.bytes().await?;
    let envelope = serde_json::from_slice::<Envelope>(&raw);
    if !status.is_success() || envelope.as_ref().is_ok_and(|value| value.code != 0) {
        let code = envelope.ok().map(|value| value.code);
        // 持仓 / 盈亏等资产接口的付费墙：映射成有名字的错误，UI 才能给出准确文案。
        // 只对资产接口生效 —— 其它接口 402001 可能是别的含义（如 /v1/account/setting）
        if code == Some(402_001) && (endpoint.starts_with("/v6/portfolio") || endpoint.starts_with("/portfolio")) {
            return Err(LbError::AccountPaymentRequired);
        }
        return Err(LbError::Rest {
            endpoint: endpoint.to_owned(),
            status,
            code,
        });
    }
    let data = serde_json::from_value(envelope?.data.unwrap_or(Value::Null))?;
    Ok(RestResponse { status, data })
}

#[derive(Deserialize)]
struct Otp {
    otp: String,
}

fn decode_gateway_envelope<T: prost::Message + Default>(raw: &[u8], type_url: &str) -> Result<T> {
    use prost::Message as _;

    let response = gateway::GatewayResponse::decode(raw)?;
    let data = response
        .data
        .filter(|data| response.code == 0 && data.type_url == type_url)
        .ok_or(LbError::Invalid("gateway envelope payload"))?;
    Ok(T::decode(data.value.as_slice())?)
}

#[derive(Clone)]
pub(crate) struct OpenApi {
    http: reqwest::Client,
    token: Arc<str>,
}

impl OpenApi {
    pub fn new(token: String) -> Result<Self> {
        Ok(Self {
            http: http_client()?,
            token: token.into(),
        })
    }

    pub async fn connect(
        &self,
    ) -> Result<(QuoteSocket, crate::proto::control::DesktopAuthResponse)> {
        const ENDPOINT: &str = "/v1/socket/token";
        const HTTP_URL: &str = "https://openapi.longbridge.com/v1/socket/token";
        const WS_URL: &str = "wss://openapi-quote.longbridge.com/v2";
        let mut last = wait_for_rest_slot().await;
        let request = self
            .http
            .get(HTTP_URL)
            .bearer_auth(&*self.token)
            .header("content-type", "application/json; charset=utf-8");
        *last = Some(Instant::now());
        let response = request.send().await;
        drop(last);
        let response: RestResponse<Otp> = decode_response(response?, ENDPOINT).await?;
        QuoteSocket::connect_with_otp(WS_URL, response.data.otp).await
    }
}

/// The OpenAPI trade.read integration uses a user-authorized OAuth token.
pub struct OrderReader {
    api: OpenApi,
    origin: Url,
}

impl OrderReader {
    pub fn new(token: String) -> Result<Self> {
        Self::with_origin(token, Url::parse("https://openapi.longbridge.com/").expect("static OpenAPI origin"))
    }

    pub(crate) fn with_origin(token: String, origin: Url) -> Result<Self> {
        if token.is_empty() {
            return Err(LbError::AccountAuthorizationRequired);
        }
        Ok(Self { api: OpenApi::new(token)?, origin })
    }

    pub async fn orders(&self, query: OrderQuery, workspace_symbol: &str) -> Result<OrderBatch> {
        let symbol = order_symbol(workspace_symbol).ok_or(LbError::Invalid("order symbol"))?;
        let endpoint = match query {
            OrderQuery::Today => "/v1/trade/order/today",
            OrderQuery::History { .. } => "/v1/trade/order/history",
        };
        let mut url = self.origin.join(endpoint).map_err(|_| LbError::Invalid("OpenAPI path"))?;
        url.query_pairs_mut().append_pair("symbol", &symbol);
        if let OrderQuery::History { days } = query {
            if !(1..=90).contains(&days) {
                return Err(LbError::Invalid("order history range"));
            }
            let end = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_secs();
            let start = end.saturating_sub(u64::from(days) * 86_400);
            url.query_pairs_mut()
                .append_pair("start_at", &start.to_string())
                .append_pair("end_at", &end.to_string());
        }
        let mut batch: OrderBatch = self.read(url, endpoint).await?;
        batch.orders.retain(|row| order_symbol(&row.symbol).as_deref() == Some(symbol.as_str()));
        batch.orders.sort_by_key(|row| std::cmp::Reverse(row.submitted_at));
        Ok(batch)
    }

    pub async fn grid_orders(&self, workspace_symbol: &str, page: u32) -> Result<GridOrderBatch> {
        const ENDPOINT: &str = "/v1/gridtrading/list";
        if page == 0 {
            return Err(LbError::Invalid("grid order page"));
        }
        let symbol = order_symbol(workspace_symbol).ok_or(LbError::Invalid("order symbol"))?;
        let mut url = self.origin.join(ENDPOINT).map_err(|_| LbError::Invalid("OpenAPI path"))?;
        url.query_pairs_mut().append_pair("symbol", &symbol)
            .append_pair("page", &page.to_string()).append_pair("limit", "50");
        let mut batch: GridOrderBatch = self.read(url, ENDPOINT).await?;
        batch.orders.retain(|row| order_symbol(&row.symbol).as_deref() == Some(symbol.as_str()));
        Ok(batch)
    }

    async fn read<T: DeserializeOwned>(&self, url: Url, endpoint: &str) -> Result<T> {
        let mut last = wait_for_rest_slot().await;
        let response = self.api.http.get(url)
            .bearer_auth(&*self.api.token)
            .header("accept", "application/json")
            .header("content-type", "application/json; charset=utf-8");
        *last = Some(Instant::now());
        let response = response.send().await;
        drop(last);
        Ok(decode_response(response?, endpoint).await?.data)
    }
}

pub(crate) fn decode_alerts(value: Value) -> Result<Vec<(String, ChangeAlert)>> {
    #[derive(Deserialize)]
    struct Wire {
        id: String,
        counter_id: String,
        name: String,
        alert_type: u32,
        alert_name: String,
        #[serde(deserialize_with = "number")]
        alert_time: i64,
        change_values: Vec<String>,
    }
    #[derive(Deserialize)]
    struct WireBatch {
        changes: Vec<Wire>,
    }

    let wire: WireBatch = serde_json::from_value(value)?;
    Ok(wire
        .changes
        .into_iter()
        .map(|alert| {
            let mut parts = alert.counter_id.split('/');
            let symbol = match (parts.next(), parts.next(), parts.next(), parts.next()) {
                (Some("ST"), Some(market), Some(ticker), None) => format!("{ticker}.{market}"),
                _ => alert.counter_id,
            };
            (
                alert.id,
                ChangeAlert {
                    symbol,
                    name: alert.name,
                    alert_type: alert.alert_type,
                    alert_name: alert.alert_name,
                    timestamp: alert.alert_time,
                    values: alert.change_values,
                },
            )
        })
        .collect())
}

pub(crate) fn decode_flow(value: Value) -> Result<FlowDetail> {
    #[derive(Deserialize)]
    struct Amounts {
        large: String,
        medium: String,
        small: String,
    }
    #[derive(Deserialize)]
    struct Wire {
        #[serde(deserialize_with = "number")]
        timestamp: i64,
        inflow: Amounts,
        outflow: Amounts,
        #[serde(deserialize_with = "number")]
        next_pull_interval: u64,
    }
    let wire: Wire = serde_json::from_value(value)?;
    Ok(FlowDetail {
        timestamp: wire.timestamp,
        inflow_large: wire.inflow.large,
        inflow_medium: wire.inflow.medium,
        inflow_small: wire.inflow.small,
        outflow_large: wire.outflow.large,
        outflow_medium: wire.outflow.medium,
        outflow_small: wire.outflow.small,
        next_pull_secs: wire.next_pull_interval,
    })
}

pub(crate) fn number<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: FromStr + Deserialize<'de>,
    T::Err: Display,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Wire<T> {
        Number(T),
        Text(String),
    }
    match Wire::deserialize(deserializer)? {
        Wire::Number(value) => Ok(value),
        Wire::Text(value) => value.parse().map_err(D::Error::custom),
    }
}
