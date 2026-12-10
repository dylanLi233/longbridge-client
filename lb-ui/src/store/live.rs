use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use lb_client::{Credentials, GridOrderBatch, LbClient, LbError, OrderBatch, OrderQuery, OrderReader, desktop_counter_id};
use serde::Deserialize;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::prefs::MarketFilter;

use super::quant::{Alert, Backtest, Strategy, decode_list};
use super::watchlist_finance::{FinanceTab, WatchlistFinance};
use super::{
    constituents::{self, IndexConstituents},
    discussion::{self, DiscussionComment},
    finance_calendar::{self},
    heatmap::{self},
    screener::{self},
    market_indexes::MarketIndexes,
    market_overview::{MarketOverview, MarketQuoteFields},
    market_sectors::{self, SectorDataset, SectorQuote, SectorRow},
    options::{self, OptionActivity, OptionChain, OptionExpiration, OptionExpirations},
    portfolio::{self, PnlTrend, Portfolio, TradeAnalysis},
    stock_details::{FinancialConsensus, FinancialPeriod, Shareholders},
};

/// 指数分时线（当日分钟级价格序列，REST /v5/quote/stock/timeshares）
#[derive(Clone)]
pub struct IndexTimeline {
    pub symbol: String,
    pub prev_close: Option<f64>,
    /// Each point is (Unix milliseconds, price).
    pub points: Vec<(i64, f64)>,
}

/// 解析 /v5/quote/stock/timeshares：
/// ```text
/// { avg_price_algo: 0,
///   base_price: "3606.49",
///   timeshares: [ { date, pre_close, trade_session,
///                   minutes: [ { price, timestamp, avg_price, volume, ... } ] } ] }
/// ```
///
/// 取 `timeshares[*]` 里分钟数最多的那一段（A 股含集合竞价可能有多个
/// trade_session 段），价格与时间戳都按字符串解析，时间戳统一成毫秒。
///
/// 返回 `None` 表示「当前确实没有分时数据」，由上层区分展示，
/// 不再与解析失败混为一谈。
pub(super) fn decode_timeshares(symbol: String, data: serde_json::Value) -> Option<IndexTimeline> {
    #[derive(Deserialize)]
    struct Wire {
        #[serde(default)]
        base_price: Option<String>,
        #[serde(default)]
        timeshares: Vec<Segment>,
    }
    #[derive(Deserialize)]
    struct Segment {
        #[serde(default)]
        pre_close: Option<String>,
        #[serde(default)]
        minutes: Vec<Minute>,
    }
    #[derive(Deserialize)]
    struct Minute {
        price: String,
        timestamp: String,
    }

    let wire: Wire = serde_json::from_value(data).ok()?;
    let parse = |raw: &str| raw.parse::<f64>().ok().filter(|v| v.is_finite());

    // 时间戳可能是秒或毫秒，统一按秒判断（< 1e11 视为秒）
    let to_millis = |raw: &str| -> Option<i64> {
        let value = raw.parse::<i64>().ok()?;
        Some(if value < 100_000_000_000 {
            value * 1000
        } else {
            value
        })
    };

    let segment = wire
        .timeshares
        .iter()
        .filter(|segment| !segment.minutes.is_empty())
        .max_by_key(|segment| segment.minutes.len())?;

    let points: Vec<_> = segment
        .minutes
        .iter()
        .filter_map(|minute| Some((to_millis(&minute.timestamp)?, parse(&minute.price)?)))
        .collect();
    if points.is_empty() {
        return None;
    }

    let prev_close = segment
        .pre_close
        .as_deref()
        .and_then(parse)
        .or_else(|| wire.base_price.as_deref().and_then(parse));

    Some(IndexTimeline {
        symbol,
        prev_close,
        points,
    })
}

// Same device identifier as the existing lb-client acceptance examples.
const DEFAULT_DEVICE_ID: &str = "D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251";

/// 财报日历覆盖的市场（官方底栏可切美股/港股，先全拉）

#[derive(Default, Clone)]
pub enum RemoteData<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
    Failed,
    LoginRequired,
}

impl<T> RemoteData<T> {
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            _ => None,
        }
    }

    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Idle | Self::Loading)
    }

    fn request(&mut self, command: Command, sender: &UnboundedSender<Command>) {
        *self = if sender.send(command).is_ok() {
            Self::Loading
        } else {
            Self::Failed
        };
    }

    pub(super) fn complete(&mut self, data: Option<T>) {
        *self = data.map_or(Self::Failed, Self::Ready);
    }
}

pub enum Command {
    Scan,
    /// 从官方桌面客户端数据库显式导入登录态（用户点击按钮触发，结果经事件回报）
    ImportDesktop,
    KeepAlive,
    Portfolio,
    StockOrders {
        symbol: String,
        query: OrderQuery,
        output: tokio::sync::oneshot::Sender<lb_client::Result<OrderBatch>>,
    },
    GridOrders {
        symbol: String,
        page: u32,
        output: tokio::sync::oneshot::Sender<lb_client::Result<GridOrderBatch>>,
    },
    TradeAnalysis(&'static str),
    PnlTrend(&'static str),
    Shareholders(String),
    FinancialConsensus(String, FinancialPeriod),
    OptionExpirations(String),
    OptionChain(String, usize, OptionExpiration),
    OptionActivity(String),
    Discussion(String),
    QuantStrategies,
    QuantAlerts,
    QuantBacktests,
    StockFlow {
        symbol: String,
        output: tokio::sync::oneshot::Sender<lb_client::Result<lb_contract::FlowDetail>>,
    },
    QuoteActivity {
        symbol: String,
        include_short_trades: bool,
        output: tokio::sync::oneshot::Sender<super::quote_activity::QuoteActivity>,
    },
    RecentTrades {
        symbol: String,
        pre_market: bool,
        output: tokio::sync::oneshot::Sender<lb_client::Result<Vec<lb_client::RecentTrade>>>,
    },
    ScreenerQuotePreview {
        symbol: String,
        output: tokio::sync::oneshot::Sender<super::ScreenerQuotePreview>,
    },
    QuantDailyHistory {
        symbol: String,
        output: tokio::sync::oneshot::Sender<lb_client::Result<Vec<lb_contract::Candle>>>,
    },
    MarketIndexes,
    MarketOverview,
    MarketQuoteFields(Vec<String>),
    MarketSectors(SectorDataset),
    SectorQuote(String),
    /// 指数分时线（REST /v5/quote/stock/timeshares，当日分钟级）
    IndexTimeline(String),
    StockTimeline {
        symbol: String,
        output: tokio::sync::oneshot::Sender<Result<Option<IndexTimeline>, String>>,
    },
    StockQuoteDetail(String),
    RelatedEtfs(String),
    CompanyProfile(String),
    /// 指数成分股（REST /v2/discovery/index-constituents）
    IndexConstituents(String),
    /// 个股与自选共用的股票资讯。
    StockNews {
        symbol: String,
        output: tokio::sync::oneshot::Sender<Result<super::StockNews, String>>,
    },
    WatchlistFinance(String, FinanceTab, FinancialPeriod),
    /// 热力图（官方 industry_chart，market 参数）
    Heatmap(String),
    /// 首次加载四个市场的策略及筛选字典。
    ScreenerStrategies,
    RefreshScreenerStrategies(screener::ScreenerMarket),
    ScreenerIndicatorCount(screener::ScreenerMarket, &'static str),
    /// 官方选股器：筛选查询
    ScreenerSearch(u64, serde_json::Value),
    /// 财报日历：期间每天的条数。
    FinanceCalendarWeek(u64, MarketFilter, String, String),
    /// 财报日历：期间每天最多 3 条摘要。
    FinanceCalendarWeekPreview(u64, MarketFilter, String, String),
    /// 财报日历：某天的列表，最多取该日条数。
    FinanceCalendarDay(u64, MarketFilter, String, usize),
    /// 财报日历：行业筛选项
    FinanceCalendarIndustries,
}

#[allow(clippy::large_enum_variant)] // 历史变体 Vec<u8>/Portfolio 占大；Box 化收益小
pub enum Event {
    ScanReady(Vec<u8>),
    ScanFinished(Result<String, LbError>),
    /// 显式导入官方客户端登录态的结果（成功为昵称，失败为具体原因）
    ImportFinished(Result<String, String>),
    CredentialsSaved(Result<(), String>),
    RenewalRejected(String),
    KeepAliveFinished {
        result: Result<(), LbError>,
        expired: bool,
    },
    SessionLost,
    Portfolio(lb_client::Result<Portfolio>),
    TradeAnalysis(&'static str, Result<TradeAnalysis, LbError>),
    PnlTrend(&'static str, Option<PnlTrend>, bool /* needs_trade_account */),
    Shareholders(String, Option<Shareholders>),
    FinancialConsensus(String, FinancialPeriod, Option<FinancialConsensus>),
    OptionExpirations(String, Option<OptionExpirations>),
    OptionChain(String, usize, Option<OptionChain>),
    OptionActivity(String, OptionActivity),
    Discussion(String, Option<Vec<DiscussionComment>>),
    QuantStrategies(Option<Vec<Strategy>>),
    QuantAlerts(Option<Vec<Alert>>),
    QuantBacktests(Option<Vec<Backtest>>),
    MarketIndexes(Option<MarketIndexes>),
    MarketOverview(Box<MarketOverview>),
    MarketQuoteFields(Vec<String>, lb_client::Result<Vec<(String, MarketQuoteFields)>>),
    MarketSectors(SectorDataset, Option<Vec<SectorRow>>),
    SectorQuote(String, Box<Option<SectorQuote>>),
    /// 指数分时线：Err 携带具体原因，界面必须显示，不留空白
    IndexTimeline(String, Result<IndexTimeline, String>),
    StockQuoteDetail(String, Result<Box<screener::ScreenerQuoteDetail>, String>),
    RelatedEtfs(String, super::RelatedEtfs),
    CompanyProfile(String, Result<Box<super::StockProfile>, String>),
    IndexConstituents(String, Option<IndexConstituents>),
    WatchlistFinance(String, FinanceTab, FinancialPeriod, Result<WatchlistFinance, String>),
    Heatmap(String, Option<heatmap::HeatmapData>),
    ScreenerStrategies(screener::ScreenerStrategies),
    ScreenerStrategiesRefreshed(screener::ScreenerMarket, Result<Vec<screener::OfficialStrategy>, String>),
    ScreenerIndicatorCount(screener::ScreenerMarket, &'static str, Option<u64>),
    ScreenerSearch(u64, lb_client::Result<screener::ScreenerResult>),
    FinanceCalendarWeek(u64, Option<finance_calendar::CalendarWeek>),
    FinanceCalendarWeekPreview(u64, Option<finance_calendar::CalendarWeekPreview>),
    FinanceCalendarDay(u64, String, Option<finance_calendar::CalendarDayFull>),
    FinanceCalendarIndustries(Option<Vec<finance_calendar::Industry>>),
}

impl Event {
    async fn after_request(self, client: &LbClient) -> Self {
        match self {
            Self::ScanFinished(_)
            | Self::ImportFinished(_)
            | Self::KeepAliveFinished { .. }
            | Self::SessionLost => self,
            _ if client.credentials().await.is_none() => Self::SessionLost,
            _ => self,
        }
    }
}

pub(super) fn session_error_detail(error: &LbError) -> String {
    match error {
        LbError::Rest { status, code, .. } => match code {
            Some(code) => format!("HTTP {}，业务错误码 {code}", status.as_u16()),
            None => format!("HTTP {}", status.as_u16()),
        },
        LbError::SessionRenewal(cause) => session_error_detail(cause),
        LbError::ScanExpired => "二维码已失效".to_owned(),
        LbError::NoSession => "缺少有效会话".to_owned(),
        LbError::SessionExpired => "会话已过期或被服务端拒绝".to_owned(),
        LbError::Http(_) => "网络请求失败".to_owned(),
        LbError::Json(_) => "服务端响应格式错误".to_owned(),
        LbError::Invalid(field) => format!("无效字段：{field}"),
        LbError::Png(_) | LbError::Qr(_) => "无法生成二维码图像".to_owned(),
        LbError::Clock(_) => "本机时间异常".to_owned(),
        _ => "会话操作失败".to_owned(),
    }
}

pub(super) fn request<T>(
    logged_in: bool,
    state: &mut RemoteData<T>,
    command: Command,
    sender: &UnboundedSender<Command>,
) {
    if !logged_in {
        *state = RemoteData::LoginRequired;
    } else if !matches!(state, RemoteData::Loading) {
        state.request(command, sender);
    }
}

pub(super) fn start(
    client: LbClient,
    path: Result<PathBuf, &'static str>,
) -> io::Result<(UnboundedSender<Command>, mpsc::Receiver<Event>)> {
    let (commands, mut input) = unbounded_channel();
    let (output, events) = mpsc::channel();
    let saver = Arc::new(CredentialSaver {
        path,
        pending: Mutex::new(None),
        events: output.clone(),
    });
    let observer = saver.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let rejection_output = output.clone();
    runtime.block_on(async {
        client
            .set_refresh_observer(Arc::new(move |payload| observer.save(payload.to_owned())))
            .await;
        client
            .set_renewal_rejection_observer(Arc::new(move |error| {
                let _ = rejection_output.send(Event::RenewalRejected(session_error_detail(error)));
            }))
            .await;
    });

    thread::Builder::new()
        .name("lb-ui-live-store".into())
        .spawn(move || {
            runtime.block_on(async {
                let mut market_margin_account = None;
                while let Some(command) = input.recv().await {
                    let event = match command {
                        Command::Scan => {
                            market_margin_account = None;
                            Event::ScanFinished(scan(&client, &output, &saver).await)
                        }
                        Command::ImportDesktop => {
                            market_margin_account = None;
                            Event::ImportFinished(import_desktop(&client, &saver).await)
                        }
                        Command::KeepAlive => {
                            let result = client.keepalive().await.map(|_| ());
                            let expired = result.is_err() && client.credentials().await.is_none();
                            if !expired {
                                saver.retry_pending();
                            }
                            Event::KeepAliveFinished { result, expired }
                        }
                        Command::StockOrders { symbol, query, mut output } => {
                            tokio::spawn(async move {
                                tokio::select! {
                                    biased;
                                    _ = output.closed() => {}
                                    result = async { order_reader()?.orders(query, &symbol).await } => {
                                        let _ = output.send(result);
                                    }
                                }
                            });
                            continue;
                        }
                        Command::GridOrders { symbol, page, mut output } => {
                            tokio::spawn(async move {
                                tokio::select! {
                                    biased;
                                    _ = output.closed() => {}
                                    result = async { order_reader()?.grid_orders(&symbol, page).await } => {
                                        let _ = output.send(result);
                                    }
                                }
                            });
                            continue;
                        }
                        _ if client.credentials().await.is_none() => Event::SessionLost,
                        Command::Portfolio => Event::Portfolio(Portfolio::load(&client).await),
                        Command::TradeAnalysis(market) => {
                            Event::TradeAnalysis(market, TradeAnalysis::load(&client, market).await)
                        }
                        Command::PnlTrend(currency) => {
                            // account_token 缺失/过期时映射为登录态提示，而非笼统失败
                            let result = portfolio::load_pnl_trend(&client, currency).await;
                            // 403（缺 account_token）和 402001（服务端付费墙）都 → LoginRequired
                            let needs_account_auth = result.as_ref().is_err_and(|error| {
                                error
                                    .downcast_ref::<lb_client::LbError>()
                                    .is_some_and(|lb_error| {
                                        matches!(
                                            lb_error,
                                            lb_client::LbError::AccountAuthorizationRequired
                                                | lb_client::LbError::AccountPaymentRequired
                                        )
                                    })
                            });
                            let payload = if needs_account_auth {
                                eprintln!("盈亏趋势需要开通交易账户（402/缺 account_token），已降级为提示");
                                None
                            } else {
                                result
                                    .map_err(|error| {
                                        eprintln!("盈亏趋势加载失败：{error:#}");
                                    })
                                    .ok()
                            };
                            Event::PnlTrend(currency, payload, needs_account_auth)
                        }
                        Command::Shareholders(symbol) => {
                            let result = Shareholders::load(&client, &desktop_counter_id(&symbol))
                                .await
                                .map_err(|error| eprintln!("股东加载失败：{error:#}"))
                                .ok();
                            Event::Shareholders(symbol, result)
                        }
                        Command::FinancialConsensus(symbol, period) => {
                            let result = FinancialConsensus::load(
                                &client,
                                &desktop_counter_id(&symbol),
                                period,
                            )
                            .await
                            .map_err(|error| eprintln!("财务共识加载失败：{error:#}"))
                            .ok();
                            Event::FinancialConsensus(symbol, period, result)
                        }
                        Command::OptionExpirations(symbol) => {
                            let result =
                                options::load_expirations(&client, &desktop_counter_id(&symbol))
                                    .await
                                    .map_err(|error| eprintln!("期权到期日加载失败：{error:#}"))
                                    .ok();
                            Event::OptionExpirations(symbol, result)
                        }
                        Command::OptionChain(symbol, date, expiration) => {
                            let result = options::load_chain(
                                &client,
                                &desktop_counter_id(&symbol),
                                &expiration,
                            )
                            .await
                            .map_err(|error| eprintln!("期权链加载失败：{error:#}"))
                            .ok();
                            Event::OptionChain(symbol, date, result)
                        }
                        Command::OptionActivity(symbol) => {
                            let activity =
                                OptionActivity::load(&client, &desktop_counter_id(&symbol)).await;
                            Event::OptionActivity(symbol, activity)
                        }
                        Command::Discussion(symbol) => {
                            let comments = discussion::load(&client, &symbol).await;
                            Event::Discussion(symbol, comments)
                        }
                        Command::QuantStrategies => Event::QuantStrategies(decode_list(
                            client.quant_strategies().await,
                            "策略列表",
                        )),
                        Command::QuantAlerts => Event::QuantAlerts(decode_list(
                            client.quant_signal_alerts().await,
                            "信号提醒列表",
                        )),
                        Command::StockFlow { symbol, output: flow } => {
                            let client = client.clone();
                            tokio::spawn(async move {
                                if !flow.is_closed() {
                                    let _ = flow.send(client.flow_detail(&desktop_counter_id(&symbol)).await);
                                }
                            });
                            continue;
                        }
                        Command::QuoteActivity { symbol, include_short_trades, output: activity } => {
                            let client = client.clone();
                            tokio::spawn(async move {
                                if !activity.is_closed() {
                                    let result = super::quote_activity::QuoteActivity::load(
                                        &client, &symbol, include_short_trades,
                                    ).await;
                                    let _ = activity.send(result);
                                }
                            });
                            continue;
                        }
                        Command::RecentTrades { symbol, pre_market, output } => {
                            let client = client.clone();
                            tokio::spawn(async move {
                                if !output.is_closed() {
                                    let result = if pre_market {
                                        client.pre_market_trades(&symbol, 30).await
                                    } else {
                                        client.recent_trades_with_exchanges(&symbol, 30).await
                                    };
                                    let _ = output.send(result);
                                }
                            });
                            continue;
                        }
                        Command::ScreenerQuotePreview { symbol, output: preview } => {
                            let client = client.clone();
                            tokio::spawn(async move {
                                if !preview.is_closed() {
                                    let _ = preview.send(super::ScreenerQuotePreview::load(&client, &symbol).await);
                                }
                            });
                            continue;
                        }
                        Command::QuantDailyHistory { symbol, output: history } => {
                            let result = client.history_candles(&symbol, lb_contract::Period::Day, 900).await;
                            let _ = history.send(result);
                            if client.credentials().await.is_none() {
                                let _ = output.send(Event::SessionLost);
                            }
                            continue;
                        }
                        Command::QuantBacktests => Event::QuantBacktests(decode_list(
                            client.quant_backtestes(&[]).await,
                            "回测列表",
                        )),
                        Command::MarketSectors(dataset) => Event::MarketSectors(
                            dataset,
                            market_sectors::load(&client, dataset).await,
                        ),
                        Command::SectorQuote(code) => {
                            let quote = market_sectors::load_quote(&client, &code).await;
                            Event::SectorQuote(code, Box::new(quote))
                        }
                        Command::MarketIndexes => {
                            Event::MarketIndexes(MarketIndexes::load(&client).await)
                        }
                        Command::MarketOverview => {
                            Event::MarketOverview(Box::new(MarketOverview::load(&client).await))
                        }
                        Command::MarketQuoteFields(symbols) => {
                            let fields = MarketQuoteFields::load(&client, &symbols, &mut market_margin_account).await;
                            Event::MarketQuoteFields(symbols, fields)
                        }
                        Command::IndexTimeline(symbol) => {
                            let result = client
                                .timeshares(&desktop_counter_id(&symbol))
                                .await
                                .map_err(|error| format!("分时线请求失败：{error}"))
                                .and_then(|response| {
                                    decode_timeshares(symbol.clone(), response.data).ok_or_else(
                                        || "当前无分时数据".to_owned(),
                                    )
                                });
                            Event::IndexTimeline(symbol, result)
                        }
                        Command::StockTimeline { symbol, output } => {
                            let client = client.clone();
                            tokio::spawn(async move {
                                if output.is_closed() {
                                    return;
                                }
                                let result = client.timeshares(&desktop_counter_id(&symbol)).await
                                    .map(|response| decode_timeshares(symbol, response.data))
                                    .map_err(|error| error.to_string());
                                let _ = output.send(result);
                            });
                            continue;
                        }
                        Command::StockQuoteDetail(symbol) => {
                            let client = client.clone();
                            let output = output.clone();
                            tokio::spawn(async move {
                                let result = screener::ScreenerQuoteDetail::load(&client, &symbol).await
                                    .map(Box::new).map_err(|error| error.to_string());
                                let event = Event::StockQuoteDetail(symbol, result).after_request(&client).await;
                                let _ = output.send(event);
                            });
                            continue;
                        }
                        Command::RelatedEtfs(symbol) => Event::RelatedEtfs(
                            symbol.clone(),
                            super::related_etfs::load(&client, &symbol).await,
                        ),
                        Command::CompanyProfile(symbol) => Event::CompanyProfile(
                            symbol.clone(),
                            super::company_profile::load(&client, &symbol).await.map(Box::new),
                        ),
                        Command::IndexConstituents(symbol) => {
                            // load 内部已记录失败原因，这里只传 None
                            Event::IndexConstituents(
                                symbol.clone(),
                                constituents::load(&client, &symbol).await,
                            )
                        }
                        Command::WatchlistFinance(symbol, tab, period) => Event::WatchlistFinance(
                            symbol.clone(), tab, period, WatchlistFinance::load(&client, &symbol, tab, period).await,
                        ),
                        Command::StockNews { symbol, output } => {
                            let client = client.clone();
                            tokio::spawn(async move {
                                if !output.is_closed() {
                                    let _ = output.send(super::StockNews::load(&client, &symbol).await);
                                }
                            });
                            continue;
                        }
                        Command::Heatmap(market) => Event::Heatmap(
                            market.clone(),
                            heatmap::load(&client, &market).await,
                        ),
                        Command::ScreenerStrategies => {
                            Event::ScreenerStrategies(screener::load_strategies(&client).await)
                        }
                        Command::RefreshScreenerStrategies(market) => {
                            let client = client.clone();
                            let output = output.clone();
                            tokio::spawn(async move {
                                let result = screener::load_market_strategies(&client, market).await;
                                let _ = output.send(Event::ScreenerStrategiesRefreshed(market, result));
                            });
                            continue;
                        }
                        Command::ScreenerIndicatorCount(market, key) => {
                            let client = client.clone();
                            let output = output.clone();
                            tokio::spawn(async move {
                                let count = screener::load_indicator_count(&client, market, key).await;
                                let _ = output.send(Event::ScreenerIndicatorCount(market, key, count));
                            });
                            continue;
                        }
                        Command::ScreenerSearch(request, body) => {
                            let client = client.clone();
                            let output = output.clone();
                            tokio::spawn(async move {
                                let result = screener::search(&client, body).await;
                                let event = Event::ScreenerSearch(request, result).after_request(&client).await;
                                let _ = output.send(event);
                            });
                            continue;
                        }
                        Command::FinanceCalendarWeek(request, market, start, end) => {
                            let markets = finance_calendar::market_codes(market);
                            let data = finance_calendar::load_week(&client, &start, &end, markets).await;
                            Event::FinanceCalendarWeek(request, data)
                        }
                        Command::FinanceCalendarWeekPreview(request, market, start, end) => {
                            let markets = finance_calendar::market_codes(market);
                            let data = finance_calendar::load_week_preview(&client, &start, &end, markets).await;
                            Event::FinanceCalendarWeekPreview(request, data)
                        }
                        Command::FinanceCalendarDay(request, market, date, count) => {
                            let markets = finance_calendar::market_codes(market);
                            let data = finance_calendar::load_day(&client, &date, count, markets).await;
                            Event::FinanceCalendarDay(request, date, data)
                        }
                        Command::FinanceCalendarIndustries => Event::FinanceCalendarIndustries(
                            finance_calendar::load_industries(&client).await,
                        ),
                    };
                    let event = event.after_request(&client).await;
                    if output.send(event).is_err() {
                        break;
                    }
                }
            });
        })?;
    Ok((commands, events))
}

fn order_reader() -> lb_client::Result<OrderReader> {
    let path = env::var_os("LB_ORDER_TOKEN_FILE")
        .filter(|path| !path.is_empty())
        .ok_or(LbError::AccountAuthorizationRequired)?;
    let token = fs::read_to_string(path)?;
    OrderReader::new(token.trim().to_owned())
}

async fn scan(
    client: &LbClient,
    output: &mpsc::Sender<Event>,
    saver: &CredentialSaver,
) -> Result<String, LbError> {
    let challenge = client.request_scan().await?;
    if output
        .send(Event::ScanReady(challenge.png.clone()))
        .is_err()
    {
        return Err(LbError::NoSession);
    }
    let credentials = client.complete_scan(&challenge).await?;
    saver.save(credentials.to_persisted_json());
    Ok(credentials.nickname().to_owned())
}

/// 显式导入官方桌面客户端数据库中的登录态。
/// 只在用户点击「导入」时调用；来源、结果、失败原因均回报界面，不做静默回退。
async fn import_desktop(client: &LbClient, saver: &CredentialSaver) -> Result<String, String> {
    let credentials = read_desktop_credentials().await?;
    let nickname = credentials.nickname().to_owned();
    client.replace_credentials(credentials.clone()).await;
    saver.save(credentials.to_persisted_json());
    Ok(nickname)
}

/// 读取官方桌面客户端 `db.sqlite3`（kvstore.accounts:prod）中最近登录的账户凭证。
/// 任何失败都返回具体原因，由界面显示。
async fn read_desktop_credentials() -> Result<Credentials, String> {
    let home = std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .ok_or("无法确定 HOME 目录")?;
    let path = PathBuf::from(home).join("Library/Application Support/Longbridge/db.sqlite3");
    // 用 blocking 线程跑 SQLite 读取，避免占住 live-store 的异步运行时。
    let path_clone = path.clone();
    let encoded = tokio::task::spawn_blocking(move || -> Result<String, String> {
        use rusqlite::{Connection, OpenFlags};

        let db = Connection::open_with_flags(&path_clone, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|error| {
                format!("无法打开官方客户端数据库 {}：{error}", path_clone.display())
            })?;
        db.query_row(
            "SELECT value FROM kvstore WHERE name = 'accounts:prod'",
            [],
            |row| row.get::<_, String>(0),
        )
        .map_err(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => format!(
                "官方客户端数据库 {} 中没有 accounts:prod 记录（官方客户端尚未登录过）",
                path_clone.display()
            ),
            error => format!("读取官方客户端凭证失败：{error}"),
        })
    })
    .await
    .map_err(|error| format!("官方客户端凭证读取线程失败：{error}"))??;

    #[derive(serde::Deserialize)]
    struct Accounts {
        accounts: Vec<Account>,
    }

    #[derive(serde::Deserialize)]
    struct Account {
        token: String,
        #[serde(default)]
        refresh_token: String,
        #[serde(default)]
        nickname: String,
        last_login_at: i64,
    }

    let accounts: Accounts = serde_json::from_str(&encoded)
        .map_err(|error| format!("官方客户端凭证 JSON 解析失败：{error}"))?;
    let account = accounts
        .accounts
        .into_iter()
        .max_by_key(|account| account.last_login_at)
        .ok_or("官方客户端没有已登录账户")?;
    let nickname = account.nickname;
    Credentials::new(account.token, account.refresh_token, nickname.clone())
        .map_err(|error| {
            format!(
                "官方客户端凭证无效（{}）：{error}",
                session_error_detail(&error)
            )
        })
        .map(|credentials| credentials.with_nickname(nickname))
}

pub(super) fn client(
    path: &Result<PathBuf, &'static str>,
) -> lb_client::Result<(LbClient, Result<String, String>)> {
    let (credentials, login) = match path
        .as_deref()
        .map_err(|error| error.to_string())
        .and_then(read_credentials)
    {
        Ok(credentials) => {
            let nickname = credentials.nickname().to_owned();
            (Some(credentials), Ok(nickname))
        }
        Err(error) => {
            eprintln!("{error}");
            (None, Err(error))
        }
    };
    let device_id = env::var("LB_DEVICE_ID").unwrap_or_else(|_| DEFAULT_DEVICE_ID.into());
    let guest_token = env::var("LB_GUEST_TOKEN")
        .ok()
        .filter(|token| !token.is_empty());
    Ok((
        LbClient::with_guest_token(device_id, credentials, guest_token)?,
        login,
    ))
}

pub(super) fn credentials_path() -> Result<PathBuf, &'static str> {
    if let Some(path) = env::var_os("LB_CREDENTIALS_FILE") {
        if path.is_empty() {
            return Err("LB_CREDENTIALS_FILE 为空，请指定凭证文件路径");
        }
        return Ok(PathBuf::from(path));
    }
    env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join(".lb-ui-credentials.json"))
        .ok_or("无法确定凭证文件路径，请设置 LB_CREDENTIALS_FILE")
}

struct CredentialSaver {
    path: Result<PathBuf, &'static str>,
    pending: Mutex<Option<String>>,
    events: mpsc::Sender<Event>,
}

impl CredentialSaver {
    fn save(&self, payload: String) {
        let mut pending = self.pending.lock().expect("凭证保存锁异常");
        *pending = Some(payload);
        self.flush(&mut pending);
    }

    fn retry_pending(&self) {
        self.flush(&mut self.pending.lock().expect("凭证保存锁异常"));
    }

    fn flush(&self, pending: &mut Option<String>) {
        let Some(payload) = pending.as_deref() else {
            return;
        };
        let result = match &self.path {
            Ok(path) => persist_credentials(path, payload)
                .map_err(|error| format!("无法保存登录凭证 {}：{error}", path.display())),
            Err(error) => Err((*error).to_owned()),
        };
        match &result {
            Ok(()) => *pending = None,
            Err(error) => eprintln!("{error}"),
        }
        let _ = self.events.send(Event::CredentialsSaved(result));
    }
}

fn persist_credentials(path: &Path, payload: &str) -> io::Result<()> {
    let directory = path
        .parent()
        .filter(|directory| !directory.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    #[cfg(unix)]
    temporary
        .as_file()
        .set_permissions(fs::Permissions::from_mode(0o600))?;
    temporary.write_all(payload.as_bytes())?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    Ok(())
}

fn read_credentials(path: &Path) -> Result<Credentials, String> {
    let bytes = fs::read(path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            format!("登录凭证文件不存在：{}", path.display())
        } else {
            format!("无法读取登录凭证 {}：{error}", path.display())
        }
    })?;
    Credentials::from_capture(&bytes).map_err(|error| {
        // JSON 数据类型错误可能包含原始字段值，只显示错误类别和位置。
        let reason = match error {
            LbError::Json(error) if error.is_data() => "凭证字段缺失或类型错误".to_owned(),
            LbError::Json(error) => format!(
                "JSON 格式错误（第 {} 行，第 {} 列）",
                error.line(),
                error.column()
            ),
            LbError::Invalid(field) => format!("无效字段：{field}"),
            _ => "无法解析凭证".to_owned(),
        };
        format!("登录凭证解析失败 {}：{reason}", path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn credential_writes_replace_the_file_with_owner_only_permissions() {
        use std::io::Read;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("credentials.json");
        fs::write(&path, "previous").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let mut previous = fs::File::open(&path).unwrap();

        let payload = r#"{"token":"replacement"}"#;
        persist_credentials(&path, payload).unwrap();

        let mut previous_contents = String::new();
        previous.read_to_string(&mut previous_contents).unwrap();
        assert_eq!(previous_contents, "previous");
        assert_eq!(fs::read_to_string(&path).unwrap(), payload);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn credential_read_errors_distinguish_missing_unreadable_and_invalid_files() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("credentials.json");
        let missing = read_credentials(&path).err().unwrap();
        assert!(missing.contains("文件不存在"));
        assert!(missing.contains(path.to_str().unwrap()));

        let unreadable = read_credentials(directory.path()).err().unwrap();
        assert!(unreadable.contains("无法读取"));

        fs::write(&path, r#""secret-fixture-value""#).unwrap();
        let invalid = read_credentials(&path).err().unwrap();
        assert!(invalid.contains("解析失败"));
        assert!(invalid.contains("字段缺失或类型错误"));
        assert!(!invalid.contains("secret-fixture-value"));
    }

    #[test]
    fn failed_credential_save_retries_only_the_latest_payload_at_the_same_path() {
        let directory = tempfile::tempdir().unwrap();
        let parent = directory.path().join("credentials");
        let path = parent.join("active.json");
        let (sender, receiver) = mpsc::channel();
        let saver = CredentialSaver {
            path: Ok(path.clone()),
            pending: Mutex::new(None),
            events: sender,
        };

        for (refresh_token, nickname) in [("first", "old name"), ("rotated", "new name")] {
            saver.save(
                serde_json::json!({
                    "token": "e30.eyJleHAiOjF9.sig",
                    "refresh_token": refresh_token,
                    "nickname": nickname,
                })
                .to_string(),
            );
            assert!(matches!(
                receiver.try_recv(),
                Ok(Event::CredentialsSaved(Err(_)))
            ));
            assert!(!path.exists());
        }

        fs::create_dir(&parent).unwrap();
        saver.retry_pending();
        assert!(matches!(
            receiver.try_recv(),
            Ok(Event::CredentialsSaved(Ok(())))
        ));
        let restored = read_credentials(&path).unwrap();
        assert_eq!(restored.refresh_token(), "rotated");
        assert_eq!(restored.nickname(), "new name");
        saver.retry_pending();
        assert!(matches!(
            receiver.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
    }

    #[test]
    fn scan_and_renewal_errors_survive_the_missing_session_check() {
        let client = LbClient::with_guest_token("test-device", None, None).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            let rejected = || LbError::Rest {
                endpoint: "/test/auth".to_owned(),
                status: "403".parse().unwrap(),
                code: Some(403201),
            };
            let scan = Event::ScanFinished(Err(rejected()));
            let Event::ScanFinished(Err(error)) = scan.after_request(&client).await else {
                panic!("扫码错误被会话状态覆盖");
            };
            assert_eq!(session_error_detail(&error), "HTTP 403，业务错误码 403201");

            let renewal = Event::KeepAliveFinished {
                result: Err(LbError::SessionRenewal(Box::new(rejected()))),
                expired: true,
            };
            let Event::KeepAliveFinished {
                result: Err(error),
                expired: true,
            } = renewal.after_request(&client).await
            else {
                panic!("续期错误被会话状态覆盖");
            };
            assert_eq!(session_error_detail(&error), "HTTP 403，业务错误码 403201");

            let import = Event::ImportFinished(Err("官方客户端没有已登录账户".to_owned()));
            let Event::ImportFinished(Err(reason)) = import.after_request(&client).await else {
                panic!("导入失败原因被会话状态覆盖");
            };
            assert_eq!(reason, "官方客户端没有已登录账户");

            assert!(matches!(
                Event::Portfolio(Err(LbError::Invalid("test"))).after_request(&client).await,
                Event::SessionLost
            ));
        });
    }

    #[test]
    fn requests_wait_for_login_and_can_be_retried_after_failure() {
        let (sender, mut receiver) = unbounded_channel();
        let mut state = RemoteData::<Vec<()>>::Idle;

        request(false, &mut state, Command::Portfolio, &sender);
        assert!(matches!(state, RemoteData::LoginRequired));
        assert!(receiver.try_recv().is_err());

        request(true, &mut state, Command::Portfolio, &sender);
        assert!(matches!(state, RemoteData::Loading));
        assert!(matches!(receiver.try_recv(), Ok(Command::Portfolio)));
        request(true, &mut state, Command::Portfolio, &sender);
        assert!(receiver.try_recv().is_err());

        state.complete(None);
        assert!(matches!(state, RemoteData::Failed));
        request(true, &mut state, Command::Portfolio, &sender);
        assert!(matches!(receiver.try_recv(), Ok(Command::Portfolio)));
        state.complete(Some(vec![]));
        assert!(state.value().unwrap().is_empty());
    }

    #[test]
    fn a_closed_request_channel_is_a_failure() {
        let (sender, receiver) = unbounded_channel();
        drop(receiver);
        let mut state = RemoteData::<()>::Idle;

        request(true, &mut state, Command::MarketIndexes, &sender);
        assert!(matches!(state, RemoteData::Failed));
    }

    /// 真实响应形状（IX/SH/000001 实测）：取分钟最多的一段，
    /// 秒级时间戳要换成毫秒，昨收缺失时退回 base_price。
    #[test]
    fn timeshares_response_decodes_real_shape() {
        let data = serde_json::json!({
            "avg_price_algo": 0,
            "base_price": "3606.49",
            "timeshares": [
                {
                    "date": "1795968000",
                    "pre_close": "",
                    "trade_session": 1,
                    "minutes": []
                },
                {
                    "date": "1795968000",
                    "pre_close": "3600.00",
                    "trade_session": 0,
                    "minutes": [
                        { "price": "3606.49", "timestamp": "1796000000", "volume": "0" },
                        { "price": "3610.12", "timestamp": "1796000060", "volume": "12" }
                    ]
                }
            ]
        });

        let timeline = decode_timeshares("IX/SH/000001".to_owned(), data)
            .expect("真实响应必须能解析出分时点");

        assert_eq!(timeline.symbol, "IX/SH/000001");
        assert_eq!(timeline.prev_close, Some(3600.0));
        // 秒级时间戳统一放大到毫秒
        assert_eq!(timeline.points[0].0, 1_796_000_000_000);
        assert_eq!(timeline.points[0].1, 3606.49);
        assert_eq!(timeline.points[1].0, 1_796_000_060_000);
    }

    /// 毫秒时间戳不能被再次放大，否则分时图会把点堆到未来。
    #[test]
    fn timeshares_decoding_is_idempotent_for_millisecond_timestamps() {
        let data = serde_json::json!({
            "base_price": "100.0",
            "timeshares": [{
                "pre_close": "99.0",
                "minutes": [{ "price": "100.5", "timestamp": "1796000000123" }]
            }]
        });

        let timeline = decode_timeshares("ST/SH/600519".to_owned(), data).expect("应能解析");
        assert_eq!(timeline.points[0].0, 1_796_000_000_123);
    }

    /// 无分时数据返回 None，由上层显示「当前无分时数据」而非"解析失败"。
    #[test]
    fn empty_timeshares_are_not_a_parse_failure() {
        let data = serde_json::json!({
            "base_price": "",
            "timeshares": [{ "pre_close": "", "minutes": [] }]
        });
        assert!(decode_timeshares("IX/SH/000001".to_owned(), data).is_none());
    }
}
