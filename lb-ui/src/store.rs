use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, mpsc::Receiver},
    time::{Duration, Instant},
};

use gpui_kit::{Context, EventEmitter, Image, ImageFormat, Task};
use lb_client::{LbClient, LbError, QuoteStore, QuoteStoreOptions};
use lb_contract::{
    Candle, Depth, FlowDetail, Period, Quote, QuoteStoreHandle, SessionState, StoreEvent,
};

use crate::prefs::MarketFilter;

mod constituents;
mod discussion;
mod finance_calendar;
mod financial;
mod live;
mod market_indexes;
mod market_overview;
mod market_sectors;
mod options;
mod portfolio;
pub mod quant;
mod screener;
mod stock_details;
mod topics;
mod wiki;
mod heatmap;

pub use constituents::IndexConstituents;
pub use discussion::DiscussionComment;
pub use financial::FinancialHub;
pub use heatmap::{HEATMAP_CN_CONNECT, HeatmapData, HeatmapIndustry, HeatmapMetric, HeatmapStock};
pub use live::{IndexTimeline, RemoteData};
use live::{Command, Event};
use market_indexes::MarketIndexes;
use market_overview::MarketOverview;
pub(crate) use market_overview::MarketQuoteFields;
pub use market_sectors::{SectorDataset, SectorMarket, SectorQuote, SectorReturnPeriod, SectorRow};
pub use options::{
    OptionActivity, OptionAlert, OptionChain, OptionQuote, OptionStrike, OptionsData,
};
use portfolio::PnlTrend;
pub use portfolio::{Portfolio, Position, TradeAnalysis};
pub use finance_calendar::{CalendarDay, CalendarDayFull, CalendarEntry, CalendarWeek, CalendarView, CalendarWeekPreview, Industry};
pub use finance_calendar::{add_days as calendar_add_days, today as calendar_today, weekday as calendar_weekday};
pub use screener::{DEFAULT_RETURNS, OfficialFilter, OfficialStrategy, ScreenerFundamentals, ScreenerHit, ScreenerMarket, ScreenerResult, ScreenerStrategies, search_body};
pub(crate) use screener::{ScreenerQuoteDetail, ScreenerQuotePreview};
use quant::QuantData;
pub use stock_details::{FinancialConsensus, FinancialMetricKey, FinancialPeriod, Shareholders};
pub use topics::Topics;
pub use wiki::{EtfData, StockWiki};

/// UI 内部细粒度事件，让各 Dock 面板按需刷新
#[derive(Debug, Clone)]
pub enum QuoteStoreUiEvent {
    QuotesUpdated,
    WatchlistChanged,
    SelectionChanged,
    CandlesUpdated,
    StockDetailsChanged,
    DepthUpdated,
    FlowUpdated,
    FilterChanged,
    SessionChanged,
    SessionDiagnosticsChanged,
    ScanChanged,
    PortfolioChanged,
    TradeAnalysisChanged,
    PnlTrendChanged,
    QuantChanged,
    ScreenerChanged,
    FinanceCalendarChanged,
    MarketIndexesChanged,
    MarketOverviewChanged,
    MarketQuoteFieldsChanged,
    MarketSectorsChanged,
    IndexTimelineChanged,
    /// 右侧栏（成分股 / 资讯）数据变化
    SidePanelsChanged,
    HeatmapChanged,
}

#[derive(Default)]
pub enum ScanState {
    #[default]
    Idle,
    Loading,
    Ready(Arc<Image>),
    Failed(String),
}

const MARKET_OVERVIEW_REFRESH: Duration = Duration::from_secs(60);
const CANDLE_WAIT: Duration = Duration::from_secs(12);

/// 初始订阅标的。
///
/// 覆盖官方 `SortMode::MarketTime` 的全部市场：
/// 亚洲时段 `HK / CN / SG` + 欧洲时段 `US`。
/// 少了任何一个市场，对应市场的「行情列表」就会是空的 —— 数据源在这里，
/// 不是市场页的筛选逻辑。
const INITIAL_SYMBOLS: &[&str] = &[
    // --- 沪深（SHSE / SZSE）---
    "600519.SH",
    "601318.SH",
    "600036.SH",
    "300750.SZ",
    "000858.SZ",
    "002594.SZ",
    // --- 港股（HKEX）---
    "00700.HK",
    "09988.HK",
    "03690.HK",
    "01810.HK",
    "00941.HK",
    // --- 新加坡（SGX）---
    // 注意格式：SG 必须写成 `XXX.SG`（→ `ST/SG/XXX`），
    // 写成 `SG/XXX` 会被拼成 `ST/US/SG/XXX` 静默返回空。
    "D05.SG",
    "O39.SG",
    "U11.SG",
    // --- 美股（NASDAQ / NYSE）---
    "US/AAPL",
    "US/NVDA",
    "US/MSFT",
    "US/TSLA",
    "US/GOOG",
    "US/AMZN",
    "US/META",
];

pub const US_POPULAR_SYMBOLS: &[&str] = &["US/AAPL", "US/TSLA", "US/NVDA", "US/MSFT", "US/GOOG"];

/// 桥接 `lb_contract::QuoteStoreHandle` 与 GPUI 视图树的状态中心
pub struct QuoteStoreEntity {
    client: LbClient,
    market: Option<(QuoteStore, Receiver<StoreEvent>)>,
    quotes: HashMap<String, Quote>,
    symbol_order: Vec<String>,
    watchlist: HashSet<String>,
    selected_symbol: String,
    screener_depth_symbol: Option<String>,
    canvas_symbols: HashSet<String>,
    selected_period: Period,
    candles: HashMap<(String, u8), Arc<Vec<Candle>>>,
    candle_deadline: Option<Instant>,
    depths: HashMap<String, Arc<Depth>>,
    flow: Option<FlowDetail>,
    market_filter: MarketFilter,
    search_query: String,
    session: SessionState,
    credential_error: Option<String>,
    renewal_error: Option<String>,
    import_error: Option<String>,
    import_in_flight: bool,
    scan: ScanState,
    live_commands: tokio::sync::mpsc::UnboundedSender<Command>,
    portfolio: RemoteData<Portfolio>,
    /// 官方选股器：推荐策略（三市场一次拉）与最近一次筛选结果
    screener_strategies: RemoteData<ScreenerStrategies>,
    screener_result: RemoteData<ScreenerResult>,
    screener_request: u64,
    screener_error: Option<String>,
    /// 财报日历当前选中的日期
    finance_calendar_anchor: String,
    finance_calendar_market: MarketFilter,
    finance_calendar_request: u64,
    finance_calendar_filtering: bool,
    finance_calendar_view: CalendarView,
    /// 一周每天的 count
    finance_calendar_week: RemoteData<CalendarWeek>,
    /// 一周每天的摘要（周卡片里的 3 家）
    finance_calendar_preview: RemoteData<CalendarWeekPreview>,
    /// 某天全量（按日期缓存）
    finance_calendar_days: std::collections::HashMap<String, RemoteData<CalendarDayFull>>,
    finance_calendar_industries: RemoteData<Vec<Industry>>,
    /// 持仓加载失败的具体原因（402 付费墙 / 网络 / 解析），给 UI 显示准确文案
    portfolio_error: Option<LbError>,
    trade_analysis: HashMap<&'static str, RemoteData<TradeAnalysis>>,
    pnl_trends: HashMap<&'static str, RemoteData<PnlTrend>>,
    shareholders: HashMap<String, RemoteData<Shareholders>>,
    financial_consensus: HashMap<String, HashMap<FinancialPeriod, RemoteData<FinancialConsensus>>>,
    options: HashMap<String, OptionsData>,
    discussions: HashMap<String, RemoteData<Vec<DiscussionComment>>>,
    quant: QuantData,
    market_indexes: RemoteData<MarketIndexes>,
    market_overview: RemoteData<MarketOverview>,
    market_overview_refresh: Option<Instant>,
    market_sectors: HashMap<SectorDataset, RemoteData<Vec<SectorRow>>>,
    sector_quotes: HashMap<String, RemoteData<SectorQuote>>,
    index_timeline: RemoteData<IndexTimeline>,
    index_timeline_error: Option<String>,
    stock_quote_details: HashMap<String, RemoteData<Result<Box<screener::ScreenerQuoteDetail>, String>>>,
    /// 右侧栏成分股（按选中标的缓存，切回来不用重拉）
    constituents: HashMap<String, RemoteData<IndexConstituents>>,
    /// 右侧栏资讯 / 讨论
    topics: HashMap<String, RemoteData<Result<Topics, String>>>,
    financial_hubs: HashMap<String, RemoteData<FinancialHub>>,
    wikis: HashMap<String, RemoteData<StockWiki>>,
    heatmaps: HashMap<String, RemoteData<HeatmapData>>,
    market_quote_fields: HashMap<String, RemoteData<Arc<MarketQuoteFields>>>,
    timeline_symbol: String,
    _poll_task: Task<()>,
}

impl EventEmitter<QuoteStoreUiEvent> for QuoteStoreEntity {}

impl QuoteStoreEntity {
    pub fn new(cx: &mut Context<Self>) -> lb_client::Result<Self> {
        Self::new_with_credentials_path(live::credentials_path(), cx)
    }

    pub(crate) fn new_with_credentials_path(
        path: Result<PathBuf, &'static str>,
        cx: &mut Context<Self>,
    ) -> lb_client::Result<Self> {
        let (client, login) = live::client(&path)?;
        let (live_commands, live_events) = live::start(client.clone(), path)?;
        let initial_symbols: Vec<_> = INITIAL_SYMBOLS
            .iter()
            .map(|symbol| (*symbol).to_owned())
            .collect();

        let poll_task = cx.spawn(async move |this, cx| {
            let mut last_keepalive = Instant::now();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                if last_keepalive.elapsed() >= Duration::from_secs(5 * 60) {
                    last_keepalive = Instant::now();
                    if this
                        .update(cx, |store, cx| {
                            if store.logged_in()
                                && store.live_commands.send(Command::KeepAlive).is_err()
                            {
                                store.set_renewal_error(Some("会话保活服务已停止".to_owned()), cx);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                if this
                    .update(cx, |store, cx| {
                        let batch = store.market.as_ref().map_or_else(Vec::new, |(_, events)| {
                            events.try_iter().take(128).collect()
                        });
                        store.apply_events(batch, cx);
                        for event in live_events.try_iter() {
                            store.apply_live_event(event, cx);
                        }
                        if store
                            .market_overview_refresh
                            .is_some_and(|deadline| Instant::now() >= deadline)
                        {
                            store.load_market_overview(cx);
                        }
                        if store
                            .candle_deadline
                            .is_some_and(|deadline| Instant::now() >= deadline)
                        {
                            store.candle_deadline = None;
                            cx.emit(QuoteStoreUiEvent::CandlesUpdated);
                        }
                        if let RemoteData::Ready(indexes) = &mut store.market_indexes
                            && indexes.end_wait()
                        {
                            cx.emit(QuoteStoreUiEvent::MarketIndexesChanged);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        let (session, credential_error) = match login {
            Ok(nickname) => (SessionState::LoggedIn { nickname }, None),
            Err(error) => (SessionState::NeedsScan, Some(error)),
        };
        let market_overview = if matches!(&session, SessionState::LoggedIn { .. }) {
            RemoteData::Idle
        } else {
            RemoteData::LoginRequired
        };
        let mut store = Self {
            client,
            market: None,
            quotes: HashMap::new(),
            watchlist: initial_symbols.iter().cloned().collect(),
            symbol_order: initial_symbols.clone(),
            selected_symbol: initial_symbols[0].clone(),
            screener_depth_symbol: None,
            canvas_symbols: HashSet::new(),
            selected_period: Period::Day,
            candles: HashMap::new(),
            candle_deadline: None,
            depths: HashMap::new(),
            flow: None,
            market_filter: MarketFilter::All,
            search_query: String::new(),
            session,
            credential_error,
            renewal_error: None,
            import_error: None,
            import_in_flight: false,
            scan: ScanState::Idle,
            live_commands,
            portfolio: RemoteData::Idle,
            portfolio_error: None,
            screener_strategies: RemoteData::Idle,
            screener_result: RemoteData::Idle,
            screener_request: 0,
            screener_error: None,
            finance_calendar_anchor: finance_calendar::today(),
            finance_calendar_market: MarketFilter::default_tab(),
            finance_calendar_request: 0,
            finance_calendar_filtering: false,
            finance_calendar_view: CalendarView::Week,
            finance_calendar_week: RemoteData::Idle,
            finance_calendar_preview: RemoteData::Idle,
            finance_calendar_days: std::collections::HashMap::new(),
            finance_calendar_industries: RemoteData::Idle,
            trade_analysis: HashMap::new(),
            pnl_trends: HashMap::new(),
            shareholders: HashMap::new(),
            financial_consensus: HashMap::new(),
            options: HashMap::new(),
            discussions: HashMap::new(),
            quant: QuantData::default(),
            market_indexes: RemoteData::Idle,
            market_overview,
            market_overview_refresh: None,
            market_sectors: HashMap::new(),
            sector_quotes: HashMap::new(),
            index_timeline: RemoteData::Idle,
            index_timeline_error: None,
            constituents: HashMap::new(),
            stock_quote_details: HashMap::new(),
            topics: HashMap::new(),
financial_hubs: HashMap::new(),
wikis: HashMap::new(),
heatmaps: HashMap::new(),
            market_quote_fields: HashMap::new(),
            timeline_symbol: initial_symbols[0].clone(),
            _poll_task: poll_task,
        };
        if store.logged_in() {
            store.connect_market();
        }
        Ok(store)
    }

    fn connect_market(&mut self) {
        match QuoteStore::new(self.client.clone(), QuoteStoreOptions::new(":memory:")) {
            Ok(handle) => {
                let events = handle.subscribe();
                let mut symbols: Vec<_> = self
                    .watchlist
                    .iter()
                    .cloned()
                    .chain(US_POPULAR_SYMBOLS.iter().map(|symbol| (*symbol).to_owned()))
                    .chain(self.screener_depth_symbol.iter().cloned())
                    .chain(self.canvas_symbols.iter().cloned())
                    .collect();
                if !symbols.contains(&self.selected_symbol) {
                    symbols.push(self.selected_symbol.clone());
                }
                handle.watch(symbols);
                handle.load_candles(self.selected_symbol.clone(), self.selected_period);
                self.market = Some((handle, events));
                self.candle_deadline = Some(Instant::now() + CANDLE_WAIT);
            }
            Err(error) => eprintln!("行情连接初始化失败：{error}"),
        }
    }

    fn handle(&self) -> Option<&QuoteStore> {
        self.market.as_ref().map(|(handle, _)| handle)
    }

    pub fn logged_in(&self) -> bool {
        matches!(self.session, SessionState::LoggedIn { .. })
    }

    pub fn scan(&self) -> &ScanState {
        &self.scan
    }

    pub fn import_error(&self) -> Option<&str> {
        self.import_error.as_deref()
    }

    pub fn credential_error(&self) -> Option<&str> {
        self.credential_error.as_deref()
    }

    pub fn renewal_error(&self) -> Option<&str> {
        self.renewal_error.as_deref()
    }

    fn set_renewal_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        if self.renewal_error != error {
            self.renewal_error = error;
            cx.emit(QuoteStoreUiEvent::SessionDiagnosticsChanged);
        }
    }

    pub fn start_scan(&mut self, cx: &mut Context<Self>) {
        if self.logged_in() || matches!(self.scan, ScanState::Loading | ScanState::Ready(_)) {
            return;
        }
        self.scan = if self.live_commands.send(Command::Scan).is_ok() {
            ScanState::Loading
        } else {
            ScanState::Failed("扫码登录服务已停止".to_owned())
        };
        cx.emit(QuoteStoreUiEvent::ScanChanged);
    }

    /// 显式导入官方桌面客户端登录态（用户点击「导入」按钮触发）。
    pub fn import_desktop(&mut self, cx: &mut Context<Self>) {
        if self.logged_in() || self.import_in_flight {
            return;
        }
        self.import_error = None;
        if self.live_commands.send(Command::ImportDesktop).is_ok() {
            self.import_in_flight = true;
        } else {
            self.import_error = Some("登录态导入服务已停止".to_owned());
            cx.emit(QuoteStoreUiEvent::SessionDiagnosticsChanged);
        }
    }

    fn expire_session(&mut self, cx: &mut Context<Self>) {
        if !self.logged_in() {
            return;
        }
        self.market = None;
        self.session = SessionState::Expired;
        self.portfolio = RemoteData::LoginRequired;
        self.trade_analysis.clear();
        self.pnl_trends.clear();
        self.shareholders.clear();
        self.financial_consensus.clear();
        self.options.clear();
        self.discussions.clear();
        // 新增面板缓存也要清，否则失效后仍显示上一会话的陈旧数据
        self.financial_hubs.clear();
        self.wikis.clear();
        self.heatmaps.clear();
        self.market_quote_fields.clear();
        self.constituents.clear();
        self.stock_quote_details.clear();
        self.topics.clear();
        self.quant.set_login_required();
        self.market_indexes = RemoteData::LoginRequired;
        self.market_overview = RemoteData::LoginRequired;
        self.market_overview_refresh = None;
        self.market_sectors.clear();
        self.sector_quotes.clear();
        self.reset_finance_calendar_results();
        self.finance_calendar_industries = RemoteData::Idle;
        self.index_timeline = RemoteData::LoginRequired;
        self.index_timeline_error = None;
        self.quotes.clear();
        self.candles.clear();
        self.candle_deadline = None;
        self.depths.clear();
        self.flow = None;
        for event in [
            QuoteStoreUiEvent::PortfolioChanged,
            QuoteStoreUiEvent::TradeAnalysisChanged,
            QuoteStoreUiEvent::PnlTrendChanged,
            QuoteStoreUiEvent::QuantChanged,
            QuoteStoreUiEvent::MarketIndexesChanged,
            QuoteStoreUiEvent::MarketOverviewChanged,
            QuoteStoreUiEvent::MarketSectorsChanged,
            QuoteStoreUiEvent::FinanceCalendarChanged,
            QuoteStoreUiEvent::IndexTimelineChanged,
            QuoteStoreUiEvent::QuotesUpdated,
            QuoteStoreUiEvent::CandlesUpdated,
            QuoteStoreUiEvent::DepthUpdated,
            QuoteStoreUiEvent::FlowUpdated,
            QuoteStoreUiEvent::SessionChanged,
        ] {
            cx.emit(event);
        }
        cx.notify();
    }

    fn apply_live_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::ScanReady(png) => {
                self.scan = ScanState::Ready(Arc::new(Image::from_bytes(ImageFormat::Png, png)));
                cx.emit(QuoteStoreUiEvent::ScanChanged);
            }
            Event::ScanFinished(Ok(nickname)) => {
                self.scan = ScanState::Idle;
                self.renewal_error = None;
                self.session = SessionState::LoggedIn { nickname };
                self.connect_market();
                cx.emit(QuoteStoreUiEvent::SessionChanged);
                cx.notify();
            }
            Event::ImportFinished(Ok(nickname)) => {
                self.import_in_flight = false;
                self.renewal_error = None;
                self.import_error = None;
                // credential_error 由 CredentialsSaved 事件管理：落盘失败提示不能被登录成功抹掉。
                self.session = SessionState::LoggedIn { nickname };
                self.connect_market();
                cx.emit(QuoteStoreUiEvent::SessionChanged);
                cx.notify();
            }
            Event::ImportFinished(Err(error)) => {
                self.import_in_flight = false;
                eprintln!("官方客户端登录态导入失败：{error}");
                self.import_error = Some(error);
                cx.emit(QuoteStoreUiEvent::SessionDiagnosticsChanged);
            }
            Event::ScanFinished(Err(error)) => {
                let message = format!("扫码登录失败：{}", live::session_error_detail(&error));
                eprintln!("{message}");
                self.scan = ScanState::Failed(message);
                cx.emit(QuoteStoreUiEvent::ScanChanged);
            }
            Event::CredentialsSaved(result) => {
                let error = result.err();
                // 续期成功写盘是保活链路的唯一「心跳证据」，打一行让用户能确认
                // （失败路径已有 eprintln；成功路径之前是静默的）
                if error.is_none() {
                    let now = chrono::Local::now().format("%m-%d %H:%M:%S");
                    eprintln!("[keepalive] {now} 续期成功，新凭证已写盘");
                }
                if self.credential_error != error {
                    self.credential_error = error;
                    cx.emit(QuoteStoreUiEvent::SessionDiagnosticsChanged);
                }
            }
            Event::RenewalRejected(detail) => {
                let error = format!("会话续期失败：{detail}");
                eprintln!("{error}");
                self.set_renewal_error(Some(error), cx);
                self.expire_session(cx);
            }
            Event::KeepAliveFinished { result, expired } => {
                // 会话失效后保留已显示的原因，避免较早的保活结果覆盖它。
                if !self.logged_in() && self.renewal_error.is_some() {
                    return;
                }
                match result {
                    // 终止续期的具体原因已由观察者送达。
                    Err(LbError::SessionRenewal(_)) => {}
                    Err(error) => {
                        let error = format!("会话续期失败：{}", live::session_error_detail(&error));
                        eprintln!("{error}");
                        self.set_renewal_error(Some(error), cx);
                    }
                    Ok(()) => self.set_renewal_error(None, cx),
                }
                if expired {
                    self.expire_session(cx);
                }
            }
            Event::SessionLost => self.expire_session(cx),
            _ if !self.logged_in() => {}
            Event::FinanceCalendarWeek(request, week) if request == self.finance_calendar_request => {
                self.finance_calendar_week.complete(week);
                self.load_calendar_days();
                cx.emit(QuoteStoreUiEvent::FinanceCalendarChanged);
            }
            Event::FinanceCalendarWeekPreview(request, preview)
                if request == self.finance_calendar_request =>
            {
                self.finance_calendar_preview.complete(preview);
                self.load_calendar_days();
                cx.emit(QuoteStoreUiEvent::FinanceCalendarChanged);
            }
            Event::FinanceCalendarDay(request, date, day)
                if request == self.finance_calendar_request =>
            {
                if let Some(state) = self.finance_calendar_days.get_mut(&date) {
                    state.complete(day);
                    cx.emit(QuoteStoreUiEvent::FinanceCalendarChanged);
                }
            }
            Event::FinanceCalendarWeek(_, _)
            | Event::FinanceCalendarWeekPreview(_, _)
            | Event::FinanceCalendarDay(_, _, _) => {}
            Event::FinanceCalendarIndustries(list) => {
                self.finance_calendar_industries.complete(list);
                cx.emit(QuoteStoreUiEvent::FinanceCalendarChanged);
            }
            Event::ScreenerStrategies(list) => {
                self.screener_strategies.complete(Some(list));
                cx.emit(QuoteStoreUiEvent::ScreenerChanged);
            }
            Event::ScreenerSearch(request, result) => {
                if request == self.screener_request {
                    self.screener_error = result.as_ref().err().map(ToString::to_string);
                    self.screener_result.complete(result.ok());
                    cx.emit(QuoteStoreUiEvent::ScreenerChanged);
                }
            }
            Event::Portfolio(result) => {
                match result {
                    Ok(portfolio) => {
                        self.portfolio_error = None;
                        self.portfolio.complete(Some(portfolio));
                    }
                    Err(error) => {
                        self.portfolio_error = Some(error);
                        self.portfolio.complete(None);
                    }
                }
                cx.emit(QuoteStoreUiEvent::PortfolioChanged);
            }
            Event::TradeAnalysis(market, result) => {
                let state = match result {
                    Ok(data) => RemoteData::Ready(data),
                    // 403（本地无 account_token）和 402（服务端付费墙）对用户是同一件事：
                    // 需要开通交易账户
                    Err(LbError::AccountAuthorizationRequired | LbError::AccountPaymentRequired) => {
                        RemoteData::LoginRequired
                    }
                    Err(error) => {
                        eprintln!("{market} 成交统计加载失败：{error}");
                        RemoteData::Failed
                    }
                };
                self.trade_analysis.insert(market, state);
                cx.emit(QuoteStoreUiEvent::TradeAnalysisChanged);
            }
            Event::PnlTrend(currency, result, needs_trade_account) => {
                self.pnl_trends.entry(currency).or_default().complete(result);
                if needs_trade_account {
                    self.pnl_trends.insert(currency, RemoteData::LoginRequired);
                }
                cx.emit(QuoteStoreUiEvent::PnlTrendChanged);
            }
            Event::Shareholders(symbol, result) => {
                self.shareholders
                    .entry(symbol)
                    .or_default()
                    .complete(result);
                cx.emit(QuoteStoreUiEvent::StockDetailsChanged);
            }
            Event::FinancialConsensus(symbol, period, result) => {
                self.financial_consensus
                    .entry(symbol)
                    .or_default()
                    .entry(period)
                    .or_default()
                    .complete(result);
                cx.emit(QuoteStoreUiEvent::StockDetailsChanged);
            }
            Event::OptionExpirations(symbol, result) => {
                let data = self.options.entry(symbol.clone()).or_default();
                let selected = result
                    .as_ref()
                    .map_or(0, |expirations| expirations.selected);
                data.expirations
                    .complete(result.map(|expirations| expirations.dates));
                if data
                    .expirations
                    .value()
                    .is_some_and(|dates| !dates.is_empty())
                {
                    self.request_option_chain(&symbol, selected);
                    live::request(
                        true,
                        &mut self.options.entry(symbol.clone()).or_default().activity,
                        Command::OptionActivity(symbol),
                        &self.live_commands,
                    );
                }
                cx.emit(QuoteStoreUiEvent::StockDetailsChanged);
            }
            Event::OptionChain(symbol, date, result) => {
                let data = self.options.entry(symbol).or_default();
                data.chains.entry(date).or_default().complete(result);
                cx.emit(QuoteStoreUiEvent::StockDetailsChanged);
            }
            Event::OptionActivity(symbol, activity) => {
                self.options
                    .entry(symbol)
                    .or_default()
                    .activity
                    .complete(Some(activity));
                cx.emit(QuoteStoreUiEvent::StockDetailsChanged);
            }
            Event::Discussion(symbol, comments) => {
                self.discussions
                    .entry(symbol)
                    .or_default()
                    .complete(comments);
                cx.emit(QuoteStoreUiEvent::StockDetailsChanged);
            }
            Event::QuantStrategies(result) => {
                self.quant.strategies.complete(result);
                cx.emit(QuoteStoreUiEvent::QuantChanged);
            }
            Event::QuantAlerts(result) => {
                self.quant.alerts.complete(result);
                cx.emit(QuoteStoreUiEvent::QuantChanged);
            }
            Event::QuantBacktests(result) => {
                self.quant.backtests.complete(result);
                cx.emit(QuoteStoreUiEvent::QuantChanged);
            }
            Event::MarketSectors(dataset, result) => {
                self.market_sectors
                    .entry(dataset)
                    .or_default()
                    .complete(result);
                cx.emit(QuoteStoreUiEvent::MarketSectorsChanged);
            }
            Event::SectorQuote(code, result) => {
                if let Some(state) = self.sector_quotes.get_mut(&code) {
                    state.complete(*result);
                    cx.emit(QuoteStoreUiEvent::SidePanelsChanged);
                }
            }
            Event::IndexTimeline(symbol, result) => {
                // 仅当响应仍对应当前选中指数时更新，过期响应丢弃
                if symbol == self.timeline_symbol {
                    match result {
                        Ok(timeline) => self.index_timeline.complete(Some(timeline)),
                        Err(error) => {
                            eprintln!("指数 {symbol} 分时线加载失败：{error}");
                            self.index_timeline.complete(None);
                            self.index_timeline_error = Some(error);
                        }
                    }
                    cx.emit(QuoteStoreUiEvent::IndexTimelineChanged);
                }
            }
            Event::IndexConstituents(symbol, result) => {
                self.constituents
                    .entry(symbol)
                    .or_default()
                    .complete(result);
                cx.emit(QuoteStoreUiEvent::SidePanelsChanged);
            }
            Event::StockQuoteDetail(symbol, result) => {
                if let Some(state @ RemoteData::Loading) = self.stock_quote_details.get_mut(&symbol) {
                    state.complete(Some(result));
                    cx.emit(QuoteStoreUiEvent::SidePanelsChanged);
                }
            }
            Event::StockTopics(symbol, result) => {
                if let Some(state @ RemoteData::Loading) = self.topics.get_mut(&symbol) {
                    state.complete(Some(result));
                    cx.emit(QuoteStoreUiEvent::SidePanelsChanged);
                }
            }
            Event::FinancialHub(symbol, result) => {
                self.financial_hubs
                    .entry(symbol)
                    .or_default()
                    .complete(result);
                cx.emit(QuoteStoreUiEvent::SidePanelsChanged);
            }
            Event::Wiki(symbol, result) => {
                self.wikis.entry(symbol).or_default().complete(result);
                cx.emit(QuoteStoreUiEvent::SidePanelsChanged);
            }
            Event::Heatmap(market, result) => {
                self.heatmaps.entry(market).or_default().complete(result);
                cx.emit(QuoteStoreUiEvent::HeatmapChanged);
            }
            Event::MarketQuoteFields(symbols, result) => {
                let mut fields: HashMap<_, _> = match result {
                    Ok(fields) => fields.into_iter().collect(),
                    Err(error) => {
                        eprintln!("行情列表扩展字段加载失败：{error}");
                        HashMap::new()
                    }
                };
                for symbol in symbols {
                    if let Some(state @ RemoteData::Loading) = self.market_quote_fields.get_mut(&symbol) {
                        state.complete(fields.remove(&symbol).map(Arc::new));
                    }
                }
                cx.emit(QuoteStoreUiEvent::MarketQuoteFieldsChanged);
            }
            Event::MarketOverview(overview) => {
                self.market_overview.complete(Some(*overview));
                self.market_overview_refresh = Some(Instant::now() + MARKET_OVERVIEW_REFRESH);
                cx.emit(QuoteStoreUiEvent::MarketOverviewChanged);
            }
            Event::MarketIndexes(mut result) => {
                if let Some(indexes) = &mut result {
                    for quote in self.quotes.values() {
                        indexes.update_quote(quote);
                    }
                }
                if let (Some(handle), Some(indexes)) = (self.handle(), &result) {
                    handle.watch(
                        indexes
                            .indexes
                            .iter()
                            .map(|index| index.counter_id.clone())
                            .collect(),
                    );
                }
                self.market_indexes.complete(result);
                cx.emit(QuoteStoreUiEvent::MarketIndexesChanged);
            }
        }
    }

    /// 官方选股器：拉推荐策略（CN/HK/SG/US）
    pub fn load_screener_strategies(&mut self, cx: &mut Context<Self>) {
        // is_loading() 含 Idle，只挡真正的 Loading / 已就位
        if self.screener_strategies.value().is_some()
            || matches!(self.screener_strategies, RemoteData::Loading)
        {
            return;
        }
        live::request(
            self.logged_in(),
            &mut self.screener_strategies,
            Command::ScreenerStrategies,
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::ScreenerChanged);
    }

    /// 官方选股器：执行筛选。`body` 见 `store::screener::search_body`。
    pub(crate) fn reset_screener_search(&mut self, cx: &mut Context<Self>) {
        self.screener_request = self.screener_request.wrapping_add(1);
        self.screener_result = RemoteData::Idle;
        self.screener_error = None;
        cx.emit(QuoteStoreUiEvent::ScreenerChanged);
    }

    pub fn run_screener_search(&mut self, body: serde_json::Value, cx: &mut Context<Self>) {
        self.screener_request = self.screener_request.wrapping_add(1);
        self.screener_error = None;
        self.screener_result = RemoteData::Idle;
        live::request(
            self.logged_in(),
            &mut self.screener_result,
            Command::ScreenerSearch(self.screener_request, body),
            &self.live_commands,
        );
        if matches!(self.screener_result, RemoteData::Failed) {
            self.screener_error = Some("选股筛选服务已停止".to_owned());
        }
        cx.emit(QuoteStoreUiEvent::ScreenerChanged);
    }

    pub(crate) fn screener_error(&self) -> Option<&str> {
        self.screener_error.as_deref()
    }

    pub fn screener_strategies(&self) -> &RemoteData<ScreenerStrategies> {
        &self.screener_strategies
    }

    pub fn screener_result(&self) -> &RemoteData<ScreenerResult> {
        &self.screener_result
    }

    pub(crate) fn set_finance_calendar_market(&mut self, market: MarketFilter, cx: &mut Context<Self>) {
        if market == self.finance_calendar_market {
            return;
        }
        self.finance_calendar_market = market;
        self.reset_finance_calendar_results();
        self.load_finance_calendar(cx);
    }

    fn reset_finance_calendar_results(&mut self) {
        self.finance_calendar_request = self.finance_calendar_request.wrapping_add(1);
        self.finance_calendar_week = RemoteData::Idle;
        self.finance_calendar_preview = RemoteData::Idle;
        self.finance_calendar_days.clear();
    }

    pub fn load_finance_calendar(&mut self, cx: &mut Context<Self>) {
        let logged_in = self.logged_in();
        let sender = self.live_commands.clone();
        let request = self.finance_calendar_request;
        let market = self.finance_calendar_market;
        let (start, end) = self.finance_calendar_range();
        if matches!(
            self.finance_calendar_week,
            RemoteData::Idle | RemoteData::LoginRequired
        ) {
            live::request(
                logged_in,
                &mut self.finance_calendar_week,
                Command::FinanceCalendarWeek(request, market, start.clone(), end.clone()),
                &sender,
            );
        }
        if matches!(
            self.finance_calendar_preview,
            RemoteData::Idle | RemoteData::LoginRequired
        ) {
            live::request(
                logged_in,
                &mut self.finance_calendar_preview,
                Command::FinanceCalendarWeekPreview(request, market, start, end),
                &sender,
            );
        }
        self.load_calendar_days();
        cx.emit(QuoteStoreUiEvent::FinanceCalendarChanged);
    }

    pub fn retry_finance_calendar(&mut self, cx: &mut Context<Self>) {
        if matches!(self.finance_calendar_week, RemoteData::Failed) {
            self.finance_calendar_week = RemoteData::Idle;
        }
        if matches!(self.finance_calendar_preview, RemoteData::Failed) {
            self.finance_calendar_preview = RemoteData::Idle;
        }
        let selected = &self.finance_calendar_anchor;
        let filtering = self.finance_calendar_filtering;
        self.finance_calendar_days.retain(|date, state| {
            !(matches!(state, RemoteData::Failed) && (filtering || date == selected))
        });
        self.load_finance_calendar(cx);
    }

    pub(crate) fn set_finance_calendar_filtering(&mut self, filtering: bool, cx: &mut Context<Self>) {
        self.finance_calendar_filtering = filtering;
        self.load_calendar_days();
        cx.emit(QuoteStoreUiEvent::FinanceCalendarChanged);
    }

    pub(crate) fn finance_calendar_market(&self) -> MarketFilter {
        self.finance_calendar_market
    }

    pub fn finance_calendar_view(&self) -> CalendarView {
        self.finance_calendar_view
    }

    pub fn set_finance_calendar_view(&mut self, view: CalendarView, cx: &mut Context<Self>) {
        if view == self.finance_calendar_view {
            return;
        }
        let anchor = self.finance_calendar_anchor.clone();
        let previous_range = self.finance_calendar_range();
        self.finance_calendar_view = view;
        self.set_calendar_anchor(anchor, previous_range, cx);
    }

    pub fn finance_calendar_shift(&mut self, delta: i32, cx: &mut Context<Self>) {
        let range = self.finance_calendar_range();
        let anchor = self
            .finance_calendar_view
            .shift(&self.finance_calendar_anchor, delta);
        self.set_calendar_anchor(anchor, range, cx);
    }

    pub fn finance_calendar_go_today(&mut self, cx: &mut Context<Self>) {
        self.set_calendar_anchor(finance_calendar::today(), self.finance_calendar_range(), cx);
    }

    pub fn finance_calendar_select(&mut self, date: String, cx: &mut Context<Self>) {
        let previous_range = self.finance_calendar_range();
        self.finance_calendar_view = CalendarView::Week;
        self.set_calendar_anchor(date, previous_range, cx);
    }

    fn set_calendar_anchor(
        &mut self,
        date: String,
        previous_range: (String, String),
        cx: &mut Context<Self>,
    ) {
        self.finance_calendar_anchor = date;
        if self.finance_calendar_range() != previous_range {
            self.reset_finance_calendar_results();
        }
        self.load_finance_calendar(cx);
    }

    pub(crate) fn load_finance_calendar_day(&mut self, date: &str, cx: &mut Context<Self>) {
        let count = self.finance_calendar_week.value().map_or(0, |week| week.count_of(date));
        if count == 0 {
            return;
        }
        if matches!(self.finance_calendar_days.get(date), Some(RemoteData::Failed)) {
            self.finance_calendar_days.remove(date);
        }
        self.request_calendar_day(date.to_owned(), count);
        cx.emit(QuoteStoreUiEvent::FinanceCalendarChanged);
    }

    fn request_calendar_day(&mut self, date: String, count: usize) {
        let logged_in = self.logged_in();
        let state = self.finance_calendar_days.entry(date.clone()).or_default();
        if matches!(state, RemoteData::Idle | RemoteData::LoginRequired) {
            live::request(
                logged_in, state,
                Command::FinanceCalendarDay(
                    self.finance_calendar_request, self.finance_calendar_market, date, count,
                ),
                &self.live_commands,
            );
        }
    }

    fn load_calendar_days(&mut self) {
        let Some(period) = self.finance_calendar_week.value() else {
            return;
        };
        let selected = self.finance_calendar_anchor.as_str();
        let preview = self.finance_calendar_preview.value();
        let days: Vec<_> = period.days.iter().filter(|day| {
            let shown = preview.and_then(|preview| preview.days.iter().find(|item| item.date == day.date));
            let preview_incomplete = shown.is_none_or(|item| item.infos.len() < day.count);
            day.count > 0 && (day.date == selected
                || (self.finance_calendar_filtering && preview.is_some() && preview_incomplete))
        }).map(|day| (day.date.clone(), day.count)).collect();
        for (date, count) in days {
            self.request_calendar_day(date, count);
        }
    }

    pub fn finance_calendar_range(&self) -> (String, String) {
        self.finance_calendar_view
            .range(&self.finance_calendar_anchor)
    }

    pub fn finance_calendar_week(&self) -> &RemoteData<CalendarWeek> {
        &self.finance_calendar_week
    }
    pub fn finance_calendar_preview(&self) -> &RemoteData<CalendarWeekPreview> {
        &self.finance_calendar_preview
    }
    pub fn finance_calendar_selected(&self) -> &str {
        &self.finance_calendar_anchor
    }
    pub fn finance_calendar_day(&self, date: &str) -> Option<&RemoteData<CalendarDayFull>> {
        self.finance_calendar_days.get(date)
    }
    pub fn finance_calendar_industries(&self) -> &RemoteData<Vec<Industry>> {
        &self.finance_calendar_industries
    }
    pub fn load_finance_calendar_industries(&mut self, cx: &mut Context<Self>) {
        let logged_in = self.logged_in();
        let sender = self.live_commands.clone();
        if self.finance_calendar_industries.value().is_none()
            && !matches!(self.finance_calendar_industries, RemoteData::Loading)
        {
            live::request(
                logged_in,
                &mut self.finance_calendar_industries,
                Command::FinanceCalendarIndustries,
                &sender,
            );
        }
        cx.emit(QuoteStoreUiEvent::FinanceCalendarChanged);
    }

    pub fn load_portfolio(&mut self, cx: &mut Context<Self>) {
        if matches!(self.portfolio, RemoteData::Loading) {
            return;
        }
        self.portfolio_error = None;
        live::request(
            self.logged_in(),
            &mut self.portfolio,
            Command::Portfolio,
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::PortfolioChanged);
    }

    pub fn portfolio(&self) -> &RemoteData<Portfolio> {
        &self.portfolio
    }

    pub(crate) fn portfolio_error(&self) -> Option<&LbError> {
        self.portfolio_error.as_ref()
    }

    pub fn load_trade_analysis(&mut self, market: &'static str, cx: &mut Context<Self>) {
        live::request(
            self.logged_in(),
            self.trade_analysis.entry(market).or_default(),
            Command::TradeAnalysis(market),
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::TradeAnalysisChanged);
    }

    pub fn trade_analysis(&self, market: &str) -> &RemoteData<TradeAnalysis> {
        self.trade_analysis
            .get(market)
            .unwrap_or(if self.logged_in() {
                &RemoteData::Idle
            } else {
                &RemoteData::LoginRequired
            })
    }

    pub fn load_pnl_trend(&mut self, currency: &'static str, cx: &mut Context<Self>) {
        live::request(
            self.logged_in(),
            self.pnl_trends.entry(currency).or_default(),
            Command::PnlTrend(currency),
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::PnlTrendChanged);
    }

    pub fn pnl_trend(&self, currency: &str) -> &RemoteData<PnlTrend> {
        self.pnl_trends
            .get(currency)
            .unwrap_or(if self.logged_in() {
                &RemoteData::Idle
            } else {
                &RemoteData::LoginRequired
            })
    }

    pub fn shareholders(&self) -> &RemoteData<Shareholders> {
        self.shareholders
            .get(&self.selected_symbol)
            .unwrap_or(&RemoteData::Idle)
    }

    pub fn load_shareholders(&mut self, cx: &mut Context<Self>) {
        let symbol = self.selected_symbol.clone();
        live::request(
            self.logged_in(),
            self.shareholders.entry(symbol.clone()).or_default(),
            Command::Shareholders(symbol),
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::StockDetailsChanged);
    }

    pub fn financial_consensus(&self, period: FinancialPeriod) -> &RemoteData<FinancialConsensus> {
        self.financial_consensus
            .get(&self.selected_symbol)
            .and_then(|periods| periods.get(&period))
            .unwrap_or(&RemoteData::Idle)
    }

    pub fn load_financial_consensus(&mut self, period: FinancialPeriod, cx: &mut Context<Self>) {
        let symbol = self.selected_symbol.clone();
        live::request(
            self.logged_in(),
            self.financial_consensus
                .entry(symbol.clone())
                .or_default()
                .entry(period)
                .or_default(),
            Command::FinancialConsensus(symbol, period),
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::StockDetailsChanged);
    }

    pub fn options(&self) -> Option<&OptionsData> {
        self.options.get(&self.selected_symbol)
    }

    pub fn discussion(&self) -> &RemoteData<Vec<DiscussionComment>> {
        self.discussions
            .get(&self.selected_symbol)
            .unwrap_or(&RemoteData::Idle)
    }

    pub fn load_discussion(&mut self, cx: &mut Context<Self>) {
        let symbol = self.selected_symbol.clone();
        live::request(
            self.logged_in(),
            self.discussions.entry(symbol.clone()).or_default(),
            Command::Discussion(symbol),
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::StockDetailsChanged);
    }

    /// 财务中心（官方 financial-hub）缓存，按选中标的取。
    pub fn financial_hub(&self) -> &RemoteData<FinancialHub> {
        self.financial_hubs
            .get(&self.selected_symbol)
            .unwrap_or(&RemoteData::Idle)
    }

    /// 面板渲染用的 owned 快照：`RemoteData<FinancialHub>` 整体 Clone，
    /// 让面板释放 store 读锁后再用 `cx` 渲染。
    pub fn financial_hub_snapshot(&self) -> RemoteData<FinancialHub> {
        self.financial_hub().clone()
    }

    pub fn load_financial_hub(&mut self, cx: &mut Context<Self>) {
        let symbol = self.selected_symbol.clone();
        live::request(
            self.logged_in(),
            self.financial_hubs.entry(symbol.clone()).or_default(),
            Command::FinancialHub(symbol),
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::StockDetailsChanged);
    }

    /// 财务中心重试：清状态重拉。
    pub fn retry_financial_hub(&mut self, cx: &mut Context<Self>) {
        let symbol = self.selected_symbol.clone();
        if self.financial_hubs.contains_key(&symbol) {
            self.financial_hubs.insert(symbol.clone(), RemoteData::Idle);
        }
        self.load_financial_hub(cx);
    }

    /// wiki 全景（同财务中心的模式）
    pub fn wiki(&self) -> &RemoteData<StockWiki> {
        self.wikis
            .get(&self.selected_symbol)
            .unwrap_or(&RemoteData::Idle)
    }

    pub fn wiki_snapshot(&self) -> RemoteData<StockWiki> {
        self.wiki().clone()
    }

    pub fn load_wiki(&mut self, cx: &mut Context<Self>) {
        let symbol = self.selected_symbol.clone();
        live::request(
            self.logged_in(),
            self.wikis.entry(symbol.clone()).or_default(),
            Command::Wiki(symbol),
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::StockDetailsChanged);
    }

    pub fn retry_wiki(&mut self, cx: &mut Context<Self>) {
        let symbol = self.selected_symbol.clone();
        if self.wikis.contains_key(&symbol) {
            self.wikis.insert(symbol.clone(), RemoteData::Idle);
        }
        self.load_wiki(cx);
    }

    /// 热力图（官方 industry_chart），按市场键缓存（US/HK/CN/SG）。
    pub fn heatmap(&self, market: &str) -> &RemoteData<HeatmapData> {
        if !self.logged_in() {
            return &RemoteData::LoginRequired;
        }
        self.heatmaps.get(market).unwrap_or(&RemoteData::Idle)
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn debug_seed_heatmap(&mut self, market: &str, payload: serde_json::Value, cx: &mut Context<Self>) {
        self.session = SessionState::LoggedIn { nickname: "离屏样本".into() };
        self.credential_error = None;
        self.apply_live_event(Event::Heatmap(market.to_owned(), heatmap::decode(payload)), cx);
    }

    pub fn heatmap_snapshot(&self, market: &str) -> RemoteData<HeatmapData> {
        self.heatmap(market).clone()
    }

    pub fn load_heatmap(&mut self, market: String, cx: &mut Context<Self>) {
        live::request(
            self.logged_in(),
            self.heatmaps.entry(market.clone()).or_default(),
            Command::Heatmap(market),
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::HeatmapChanged);
    }

    pub fn retry_heatmap(&mut self, market: &str, cx: &mut Context<Self>) {
        if self.heatmaps.contains_key(market) {
            self.heatmaps.insert(market.to_owned(), RemoteData::Idle);
        }
        self.load_heatmap(market.to_owned(), cx);
    }

    pub fn load_options(&mut self, cx: &mut Context<Self>) {
        let symbol = self.selected_symbol.clone();
        let logged_in = self.logged_in();
        let data = self.options.entry(symbol.clone()).or_default();
        if data.expirations.value().is_some() {
            let date = data.selected;
            if matches!(data.chain(), RemoteData::Idle | RemoteData::Failed) {
                self.request_option_chain(&symbol, date);
            }
        } else {
            live::request(
                logged_in,
                &mut data.expirations,
                Command::OptionExpirations(symbol),
                &self.live_commands,
            );
        }
        cx.emit(QuoteStoreUiEvent::StockDetailsChanged);
    }

    pub fn select_option_expiration(&mut self, date: usize, cx: &mut Context<Self>) {
        if self.options().is_some_and(|data| data.selected != date) {
            self.request_option_chain(&self.selected_symbol.clone(), date);
            cx.emit(QuoteStoreUiEvent::StockDetailsChanged);
        }
    }

    fn request_option_chain(&mut self, symbol: &str, date: usize) {
        let logged_in = self.logged_in();
        let Some(data) = self.options.get_mut(symbol) else {
            return;
        };
        let Some(expiration) = data.expirations.value().and_then(|dates| dates.get(date)) else {
            return;
        };
        data.selected = date;
        live::request(
            logged_in,
            data.chains.entry(date).or_default(),
            Command::OptionChain(symbol.to_owned(), date, expiration.clone()),
            &self.live_commands,
        );
    }

    pub fn load_quant(&mut self, cx: &mut Context<Self>) {
        self.load_quant_strategies(cx);
        self.load_quant_alerts(cx);
        self.load_quant_backtests(cx);
    }

    pub fn load_quant_strategies(&mut self, cx: &mut Context<Self>) {
        live::request(
            self.logged_in(),
            &mut self.quant.strategies,
            Command::QuantStrategies,
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::QuantChanged);
    }

    pub fn load_quant_alerts(&mut self, cx: &mut Context<Self>) {
        live::request(
            self.logged_in(),
            &mut self.quant.alerts,
            Command::QuantAlerts,
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::QuantChanged);
    }

    pub(crate) fn screener_quote_preview(
        &self,
        symbol: String,
    ) -> Result<tokio::sync::oneshot::Receiver<ScreenerQuotePreview>, &'static str> {
        if !self.logged_in() {
            return Err("登录后可加载扩展行情");
        }
        let (output, receiver) = tokio::sync::oneshot::channel();
        self.live_commands.send(Command::ScreenerQuotePreview { symbol, output })
            .map_err(|_| "行情连接已断开")?;
        Ok(receiver)
    }

    pub(crate) fn request_stock_timeline(
        &self,
        symbol: String,
    ) -> Result<tokio::sync::oneshot::Receiver<Result<Option<IndexTimeline>, String>>, &'static str> {
        let (output, receiver) = tokio::sync::oneshot::channel();
        self.live_commands.send(Command::StockTimeline { symbol, output })
            .map_err(|_| "行情连接已断开")?;
        Ok(receiver)
    }

    pub(crate) fn request_stock_flow(
        &self,
        symbol: String,
    ) -> Result<tokio::sync::oneshot::Receiver<lb_client::Result<FlowDetail>>, &'static str> {
        let (output, receiver) = tokio::sync::oneshot::channel();
        self.live_commands.send(Command::StockFlow { symbol, output })
            .map_err(|_| "行情连接已断开")?;
        Ok(receiver)
    }

    pub(crate) fn recent_trades(
        &self,
        symbol: String,
    ) -> Result<tokio::sync::oneshot::Receiver<lb_client::Result<Vec<lb_client::proto::quote::Trade>>>, &'static str> {
        if !self.logged_in() {
            return Err("登录后可查询逐笔成交");
        }
        let (output, receiver) = tokio::sync::oneshot::channel();
        self.live_commands.send(Command::RecentTrades { symbol, output })
            .map_err(|_| "行情连接已断开")?;
        Ok(receiver)
    }

    pub(crate) fn quant_daily_history(
        &self,
        symbol: String,
    ) -> Result<tokio::sync::oneshot::Receiver<lb_client::Result<Vec<Candle>>>, &'static str> {
        if !self.logged_in() {
            return Err("登录后可加载历史日线");
        }
        let (output, receiver) = tokio::sync::oneshot::channel();
        self.live_commands
            .send(Command::QuantDailyHistory { symbol, output })
            .map_err(|_| "历史行情连接已断开")?;
        Ok(receiver)
    }

    pub fn load_quant_backtests(&mut self, cx: &mut Context<Self>) {
        live::request(
            self.logged_in(),
            &mut self.quant.backtests,
            Command::QuantBacktests,
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::QuantChanged);
    }

    pub fn quant(&self) -> &QuantData {
        &self.quant
    }

    pub fn load_market_indexes(&mut self, cx: &mut Context<Self>) {
        match &self.market_indexes {
            RemoteData::Loading => return,
            RemoteData::Ready(_) => return,
            _ => {}
        }
        self.retry_market_indexes(cx);
    }

    pub fn retry_market_indexes(&mut self, cx: &mut Context<Self>) {
        if let (Some(handle), Some(indexes)) = (self.handle(), self.market_indexes.value()) {
            handle.unwatch(
                indexes
                    .indexes
                    .iter()
                    .map(|index| &index.counter_id)
                    .filter(|id| **id != self.selected_symbol && !self.watchlist.contains(*id))
                    .cloned()
                    .collect(),
            );
        }
        live::request(
            self.logged_in(),
            &mut self.market_indexes,
            Command::MarketIndexes,
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::MarketIndexesChanged);
    }

    pub fn market_indexes(&self) -> &RemoteData<MarketIndexes> {
        &self.market_indexes
    }

    /// 拉取指数当日分时线（失败时保留具体错误文案供界面显示）。
    /// 仅在状态 Idle（或切换指数）时发请求，可在渲染路径安全调用。
    pub fn load_index_timeline(&mut self, symbol: String, cx: &mut Context<Self>) {
        if self.timeline_symbol != symbol {
            self.timeline_symbol = symbol.clone();
            self.index_timeline = RemoteData::Idle;
            self.index_timeline_error = None;
        } else if !matches!(self.index_timeline, RemoteData::Idle) {
            // Loading / Ready / Failed / LoginRequired：渲染路径不自动重试
            return;
        }
        if !self.logged_in() {
            self.index_timeline = RemoteData::LoginRequired;
        } else if self
            .live_commands
            .send(Command::IndexTimeline(symbol))
            .is_ok()
        {
            self.index_timeline = RemoteData::Loading;
        } else {
            self.index_timeline = RemoteData::Failed;
            self.index_timeline_error = Some("分时线加载服务已停止".to_owned());
        }
        cx.emit(QuoteStoreUiEvent::IndexTimelineChanged);
    }

    pub fn retry_index_timeline(&mut self, cx: &mut Context<Self>) {
        let symbol = self.timeline_symbol.clone();
        self.index_timeline = RemoteData::Idle;
        self.index_timeline_error = None;
        self.load_index_timeline(symbol, cx);
    }

    pub fn index_timeline(&self) -> (&RemoteData<IndexTimeline>, Option<&str>) {
        (&self.index_timeline, self.index_timeline_error.as_deref())
    }

    pub(crate) fn selected_supports_constituents(&self) -> bool {
        self.selected_symbol.starts_with("IX/") || self.selected_symbol.starts_with("BK/")
    }

    /// 成分股面板的当前状态（按选中标的取）。
    pub fn constituents(&self) -> &RemoteData<IndexConstituents> {
        self.constituents_for(&self.selected_symbol)
    }

    pub(crate) fn constituents_for(&self, symbol: &str) -> &RemoteData<IndexConstituents> {
        self.constituents.get(symbol).unwrap_or(&RemoteData::Idle)
    }

    pub(crate) fn load_constituents_for(&mut self, symbol: &str, cx: &mut Context<Self>) {
        live::request(
            self.logged_in(),
            self.constituents.entry(symbol.to_owned()).or_default(),
            Command::IndexConstituents(symbol.to_owned()),
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::SidePanelsChanged);
    }

    /// 资讯 / 讨论面板的当前状态（按选中标的取）。
    pub(crate) fn stock_quote_detail(&self) -> &RemoteData<Result<Box<screener::ScreenerQuoteDetail>, String>> {
        self.stock_quote_details.get(&self.selected_symbol).unwrap_or(&RemoteData::Idle)
    }

    pub(crate) fn load_stock_quote_detail(&mut self, retry: bool, cx: &mut Context<Self>) {
        let symbol = self.selected_symbol.clone();
        if symbol.is_empty() || symbol.starts_with("IX/") {
            return;
        }
        let logged_in = self.logged_in();
        let state = self.stock_quote_details.entry(symbol.clone()).or_default();
        if retry || matches!(state, RemoteData::Idle | RemoteData::LoginRequired) {
            live::request(logged_in, state, Command::StockQuoteDetail(symbol), &self.live_commands);
            cx.emit(QuoteStoreUiEvent::SidePanelsChanged);
        }
    }

    pub(crate) fn load_stock_topics(&mut self, retry: bool, cx: &mut Context<Self>) {
        let symbol = self.selected_symbol.clone();
        let logged_in = self.logged_in();
        let state = self.topics.entry(symbol.clone()).or_default();
        if retry || matches!(state, RemoteData::Idle | RemoteData::LoginRequired) {
            live::request(logged_in, state, Command::StockTopics(symbol), &self.live_commands);
            cx.emit(QuoteStoreUiEvent::SidePanelsChanged);
        }
    }

    pub fn topics(&self) -> &RemoteData<Result<Topics, String>> {
        self.topics
            .get(&self.selected_symbol)
            .unwrap_or(&RemoteData::Idle)
    }

    /// 拉取右侧栏数据。渲染路径可安全调用：只有 Idle 才发请求，
    /// 已在途 / 已有结果 / 已失败都不重复打接口。
    pub fn load_side_panels(&mut self, _cx: &mut Context<Self>) {
        let symbol = self.selected_symbol.clone();

        if !self.logged_in() {
            if self.selected_supports_constituents()
                && self.constituents.get(&symbol).is_none_or(|state| matches!(state, RemoteData::Idle))
            {
                self.constituents
                    .insert(symbol.clone(), RemoteData::LoginRequired);
            }
            if self
                .topics
                .get(&symbol)
                .is_none_or(|state| matches!(state, RemoteData::Idle))
            {
                self.topics.insert(symbol.clone(), RemoteData::LoginRequired);
            }
            return;
        }

        let wants_constituents = self.selected_supports_constituents()
            && self.constituents.get(&symbol).is_none_or(|state| matches!(state, RemoteData::Idle));
        let wants_topics = self
            .topics
            .get(&symbol)
            .is_none_or(|state| matches!(state, RemoteData::Idle));

        if wants_constituents {
            match self.live_commands.send(Command::IndexConstituents(symbol.clone())) {
                Ok(()) => {
                    self.constituents
                        .insert(symbol.clone(), RemoteData::Loading);
                }
                Err(_) => {
                    self.constituents
                        .insert(symbol.clone(), RemoteData::Failed);
                }
            }
        }
        if wants_topics {
            match self.live_commands.send(Command::StockTopics(symbol.clone())) {
                Ok(()) => {
                    self.topics.insert(symbol.clone(), RemoteData::Loading);
                }
                Err(_) => {
                    self.topics.insert(symbol.clone(), RemoteData::Failed);
                }
            }
        }
    }

    /// 登录恢复：把所有标的缓存里的 LoginRequired 清回 Idle。
    /// 登录前面板构造首帧请求会被标成 LoginRequired，登录成功后
    /// SessionChanged 调这里，让面板渲染时重新发请求。
    pub fn resume_side_panels(&mut self, cx: &mut Context<Self>) {
        macro_rules! clear_login_required {
            ($cache:expr) => {
                for state in $cache.values_mut() {
                    if matches!(state, RemoteData::LoginRequired) {
                        *state = RemoteData::Idle;
                    }
                }
            };
        }
        clear_login_required!(self.constituents);
        clear_login_required!(self.topics);
        clear_login_required!(self.financial_hubs);
        clear_login_required!(self.wikis);
        clear_login_required!(self.heatmaps);
        // 清完立即重拉右栏四件套（切标的懒加载只在 render 时触发，
        // 这里显式发一轮请求让面板马上有数据）
        let symbol = self.selected_symbol.clone();
        if self.logged_in() {
            if self.selected_supports_constituents()
                && self.constituents.get(&symbol).is_none_or(|s| matches!(s, RemoteData::Idle))
            {
                self.constituents.insert(symbol.clone(), RemoteData::Idle);
                live::request(
                    true,
                    self.constituents.entry(symbol.clone()).or_default(),
                    Command::IndexConstituents(symbol.clone()),
                    &self.live_commands,
                );
            }
            if self.topics.get(&symbol).is_none_or(|s| matches!(s, RemoteData::Idle)) {
                self.topics.insert(symbol.clone(), RemoteData::Idle);
                live::request(
                    true,
                    self.topics.entry(symbol.clone()).or_default(),
                    Command::StockTopics(symbol.clone()),
                    &self.live_commands,
                );
            }
            if self.financial_hubs.get(&symbol).is_none_or(|s| matches!(s, RemoteData::Idle)) {
                self.financial_hubs.insert(symbol.clone(), RemoteData::Idle);
                live::request(
                    true,
                    self.financial_hubs.entry(symbol.clone()).or_default(),
                    Command::FinancialHub(symbol.clone()),
                    &self.live_commands,
                );
            }
            if self.wikis.get(&symbol).is_none_or(|s| matches!(s, RemoteData::Idle)) {
                self.wikis.insert(symbol.clone(), RemoteData::Idle);
                live::request(
                    true,
                    self.wikis.entry(symbol.clone()).or_default(),
                    Command::Wiki(symbol.clone()),
                    &self.live_commands,
                );
            }
        }
        cx.emit(QuoteStoreUiEvent::SidePanelsChanged);
    }

    /// 重试右侧栏（两个面板一起清状态重拉）。
    pub fn retry_side_panels(&mut self, cx: &mut Context<Self>) {
        let symbol = self.selected_symbol.clone();
        if self.constituents.contains_key(&symbol) {
            self.constituents.insert(symbol.clone(), RemoteData::Idle);
        }
        if self.topics.contains_key(&symbol) {
            self.topics.insert(symbol.clone(), RemoteData::Idle);
        }
        self.load_side_panels(cx);
        cx.emit(QuoteStoreUiEvent::SidePanelsChanged);
    }

    pub fn load_market_overview(&mut self, cx: &mut Context<Self>) {
        if !self.logged_in()
            || matches!(self.market_overview, RemoteData::Loading)
            || (self.market_overview.value().is_some() && self.market_overview_refresh.is_none())
        {
            return;
        }
        // Clearing the deadline marks a refresh in flight while the last response stays visible.
        self.market_overview_refresh = None;
        if self.live_commands.send(Command::MarketOverview).is_err() {
            self.market_overview = RemoteData::Failed;
        } else if self.market_overview.value().is_none() {
            self.market_overview = RemoteData::Loading;
        }
        cx.emit(QuoteStoreUiEvent::MarketOverviewChanged);
    }

    pub(crate) fn market_quote_fields(&self, counter_id: &str) -> Option<&Arc<MarketQuoteFields>> {
        self.market_quote_fields.get(counter_id)?.value()
    }

    pub(crate) fn load_market_quote_fields(&mut self, mut symbols: Vec<String>) {
        if !self.logged_in() {
            return;
        }
        symbols.retain(|symbol| !self.market_quote_fields.contains_key(symbol));
        if symbols.is_empty() {
            return;
        }
        if self.live_commands.send(Command::MarketQuoteFields(symbols.clone())).is_ok() {
            for symbol in symbols {
                self.market_quote_fields.insert(symbol, RemoteData::Loading);
            }
        }
    }

    pub(crate) fn refresh_market_quote_fields(&mut self) {
        self.market_quote_fields.retain(|_, state| matches!(state, RemoteData::Loading));
    }

    pub fn market_overview(&self) -> &RemoteData<MarketOverview> {
        &self.market_overview
    }

    pub fn load_market_sectors(&mut self, dataset: SectorDataset, cx: &mut Context<Self>) {
        live::request(
            self.logged_in(),
            self.market_sectors.entry(dataset).or_default(),
            Command::MarketSectors(dataset),
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::MarketSectorsChanged);
    }

    pub(crate) fn sector_quote(&self, code: &str) -> &RemoteData<SectorQuote> {
        self.sector_quotes.get(code).unwrap_or(&RemoteData::Idle)
    }

    pub(crate) fn load_sector_quote(&mut self, code: &str, cx: &mut Context<Self>) {
        live::request(
            self.logged_in(),
            self.sector_quotes.entry(code.to_owned()).or_default(),
            Command::SectorQuote(code.to_owned()),
            &self.live_commands,
        );
        cx.emit(QuoteStoreUiEvent::SidePanelsChanged);
    }

    pub fn market_sectors(&self, dataset: SectorDataset) -> &RemoteData<Vec<SectorRow>> {
        self.market_sectors
            .get(&dataset)
            .unwrap_or(if self.logged_in() {
                &RemoteData::Idle
            } else {
                &RemoteData::LoginRequired
            })
    }

    fn apply_events(&mut self, events: Vec<StoreEvent>, cx: &mut Context<Self>) {
        let mut quotes_dirty = false;
        let mut candles_dirty = false;
        let mut depth_dirty = false;
        let mut flow_dirty = false;
        let mut indexes_dirty = false;

        for event in events {
            match event {
                StoreEvent::QuoteUpdated(quote) => {
                    if let RemoteData::Ready(indexes) = &mut self.market_indexes {
                        indexes_dirty |= indexes.update_quote(&quote);
                    }
                    if !self.quotes.contains_key(&quote.symbol)
                        && !self.symbol_order.contains(&quote.symbol)
                    {
                        self.symbol_order.push(quote.symbol.clone());
                    }
                    self.quotes.insert(quote.symbol.clone(), quote);
                    quotes_dirty = true;
                }
                StoreEvent::CandleReplaced {
                    symbol,
                    period,
                    candles,
                } => {
                    if symbol == self.selected_symbol && period == self.selected_period {
                        self.candle_deadline = None;
                    }
                    self.candles.insert((symbol, period as u8), candles);
                    candles_dirty = true;
                }
                StoreEvent::CandleAppended { symbol, candle } => {
                    let period = self.selected_period;
                    let key = (symbol, period as u8);
                    if let Some(existing) = self.candles.get_mut(&key) {
                        let list = Arc::make_mut(existing);
                        if let Some(last) = list.last_mut()
                            && last.time == candle.time
                        {
                            *last = candle;
                        } else {
                            list.push(candle);
                            if list.len() > 120 {
                                list.remove(0);
                            }
                        }
                        candles_dirty = true;
                    }
                }
                StoreEvent::DepthUpdated { symbol, depth } => {
                    self.depths.insert(symbol, depth);
                    depth_dirty = true;
                }
                StoreEvent::FlowUpdated(flow) => {
                    self.flow = Some(flow);
                    flow_dirty = true;
                }
                StoreEvent::AlertsBatch(_) => {}
                StoreEvent::SessionState(SessionState::Expired | SessionState::NeedsScan) => {
                    self.expire_session(cx);
                    return;
                }
                StoreEvent::SessionState(SessionState::LoggedIn { .. }) => {}
            }
        }

        if quotes_dirty {
            cx.emit(QuoteStoreUiEvent::QuotesUpdated);
        }
        if candles_dirty {
            cx.emit(QuoteStoreUiEvent::CandlesUpdated);
        }
        if depth_dirty {
            cx.emit(QuoteStoreUiEvent::DepthUpdated);
        }
        if flow_dirty {
            cx.emit(QuoteStoreUiEvent::FlowUpdated);
        }
        if indexes_dirty {
            cx.emit(QuoteStoreUiEvent::MarketIndexesChanged);
        }
        if quotes_dirty || candles_dirty || depth_dirty || flow_dirty {
            cx.notify();
        }
    }

    pub fn selected_symbol(&self) -> &str {
        &self.selected_symbol
    }

    pub fn selected_period(&self) -> Period {
        self.selected_period
    }

    pub fn market_filter(&self) -> MarketFilter {
        self.market_filter
    }

    pub fn session(&self) -> &SessionState {
        &self.session
    }

    pub fn selected_quote(&self) -> Option<&Quote> {
        self.quote(&self.selected_symbol)
    }

    pub fn quote(&self, symbol: &str) -> Option<&Quote> {
        self.quotes.get(symbol)
    }

    /// 当前选中标的；没选过时回落到自选第一只。
    /// 盘口 / 资金流这类「必须有标的才有数据」的面板用它，初始不会空白。
    pub fn effective_selected_symbol(&self) -> &str {
        if !self.selected_symbol.is_empty() {
            return &self.selected_symbol;
        }
        // 顺序和自选表一致（走 symbol_order），不要从 HashMap 里随便拿
        self.quotes()
            .find(|quote| self.is_watched(&quote.symbol))
            .map(|quote| quote.symbol.as_str())
            .unwrap_or(&self.selected_symbol)
    }

    pub fn selected_depth(&self) -> Option<Arc<Depth>> {
        self.depth_for(self.effective_selected_symbol()).cloned()
    }

    pub(crate) fn depth_for(&self, symbol: &str) -> Option<&Arc<Depth>> {
        self.depths.get(symbol)
    }

    pub(crate) fn screener_depth_symbol(&self) -> Option<&str> {
        self.screener_depth_symbol.as_deref()
    }

    pub(crate) fn set_screener_depth_symbol(&mut self, symbol: Option<String>) {
        if self.screener_depth_symbol == symbol {
            return;
        }
        let previous = std::mem::replace(&mut self.screener_depth_symbol, symbol.clone());
        if let Some(handle) = self.handle() {
            if let Some(previous) = previous.filter(|symbol| !self.keeps_subscription(symbol)) {
                handle.unwatch(vec![previous]);
            }
            if let Some(symbol) = symbol {
                handle.watch(vec![symbol]);
            }
        }
    }

    pub(crate) fn set_canvas_symbols(&mut self, symbols: HashSet<String>) {
        if self.canvas_symbols == symbols {
            return;
        }
        let previous = std::mem::replace(&mut self.canvas_symbols, symbols);
        if let Some(handle) = self.handle() {
            let added: Vec<_> = self.canvas_symbols.difference(&previous).cloned().collect();
            let removed: Vec<_> = previous
                .difference(&self.canvas_symbols)
                .filter(|symbol| !self.keeps_subscription(symbol))
                .cloned()
                .collect();
            if !added.is_empty() {
                handle.watch(added);
            }
            if !removed.is_empty() {
                handle.unwatch(removed);
            }
        }
    }

    /// 盘口缓存概况：(条数, 是否含当前有效标的)。收盘后服务端不推盘口，条数为 0 是正常的
    #[cfg(test)]
    pub fn depth_status(&self) -> (usize, bool) {
        let n = self.depths.len();
        (n, self.depths.contains_key(self.effective_selected_symbol()))
    }

    pub fn flow(&self) -> Option<&FlowDetail> {
        self.flow.as_ref()
    }

    pub fn quotes(&self) -> impl Iterator<Item = &Quote> {
        self.symbol_order
            .iter()
            .filter_map(|sym| self.quotes.get(sym))
    }

    pub fn is_watched(&self, symbol: &str) -> bool {
        self.watchlist.contains(symbol)
    }

    pub(crate) fn watched_counter_ids(&self) -> HashSet<String> {
        self.watchlist.iter().map(|symbol| lb_client::desktop_counter_id(symbol)).collect()
    }

    pub fn set_watchlist_membership(
        &mut self,
        symbols: &[String],
        watched: bool,
        cx: &mut Context<Self>,
    ) -> usize {
        let changed: Vec<_> = symbols
            .iter()
            .filter(|symbol| {
                if watched {
                    self.watchlist.insert((*symbol).clone())
                } else {
                    self.watchlist.remove(*symbol)
                }
            })
            .cloned()
            .collect();
        let count = changed.len();
        if count > 0 {
            if let Some(handle) = self.handle() {
                if watched {
                    handle.watch(changed);
                } else {
                    handle.unwatch(
                        changed
                            .into_iter()
                            .filter(|symbol| !self.keeps_subscription(symbol))
                            .collect(),
                    );
                }
            }
            cx.emit(QuoteStoreUiEvent::WatchlistChanged);
            cx.notify();
        }
        count
    }

    pub fn watchlist_quotes(&self) -> Vec<Quote> {
        self.quotes_matching_view()
            .filter(|quote| self.is_watched(&quote.symbol))
            .cloned()
            .collect()
    }

    pub fn filtered_quotes(&self) -> Vec<Quote> {
        self.quotes_matching_view().cloned().collect()
    }

    fn quotes_matching_view(&self) -> impl Iterator<Item = &Quote> {
        let query = self.search_query.trim().to_lowercase();
        self.quotes()
            .filter(|q| self.market_filter.matches_symbol(&q.symbol))
            .filter(move |q| {
                query.is_empty()
                    || q.symbol.to_lowercase().contains(&query)
                    || q.name.to_lowercase().contains(&query)
            })
    }

    pub fn selected_candles(&self) -> Option<Arc<Vec<Candle>>> {
        self.candles
            .get(&(self.selected_symbol.clone(), self.selected_period as u8))
            .cloned()
    }

    fn keeps_subscription(&self, symbol: &str) -> bool {
        self.selected_symbol == symbol
            || self.screener_depth_symbol.as_deref() == Some(symbol)
            || self.canvas_symbols.contains(symbol)
            || self.watchlist.contains(symbol)
            || US_POPULAR_SYMBOLS.contains(&symbol)
            || self.market_indexes.value().is_some_and(|indexes| {
                indexes
                    .indexes
                    .iter()
                    .any(|index| index.counter_id == symbol)
            })
    }

    pub fn select_symbol(&mut self, symbol: String, cx: &mut Context<Self>) {
        if self.selected_symbol == symbol {
            return;
        }
        let previous = std::mem::replace(&mut self.selected_symbol, symbol.clone());
        if let Some(handle) = self.handle() {
            if !self.keeps_subscription(&previous) {
                handle.unwatch(vec![previous]);
            }
            handle.watch(vec![symbol]);
        }
        self.reload_selected_candles(cx);
        // 换标的时右侧栏数据也要跟着换：成分股和资讯都按标的缓存，
        // 首次进入该标的才会真正发请求。
        self.load_side_panels(cx);
        cx.emit(QuoteStoreUiEvent::SelectionChanged);
        cx.notify();
    }

    pub fn select_period(&mut self, period: Period, cx: &mut Context<Self>) {
        if self.selected_period == period {
            return;
        }
        self.selected_period = period;
        self.reload_selected_candles(cx);
        cx.emit(QuoteStoreUiEvent::SelectionChanged);
        cx.notify();
    }

    pub fn reload_selected_candles(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.handle() {
            handle.load_candles(self.selected_symbol.clone(), self.selected_period);
            self.candle_deadline = Some(Instant::now() + CANDLE_WAIT);
            cx.emit(QuoteStoreUiEvent::CandlesUpdated);
        }
    }

    pub fn candles_loading(&self) -> bool {
        self.candle_deadline.is_some()
    }

    pub fn set_market_filter(&mut self, filter: MarketFilter, cx: &mut Context<Self>) {
        if self.market_filter == filter {
            return;
        }
        self.market_filter = filter;
        cx.emit(QuoteStoreUiEvent::FilterChanged);
        cx.notify();
    }

    pub fn set_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        if self.search_query == query {
            return;
        }
        self.search_query = query;
        cx.emit(QuoteStoreUiEvent::FilterChanged);
        cx.notify();
    }
}


#[cfg(test)]
mod market_page_tests {
    use super::*;
    use crate::pages::MarketView;
    use gpui::{AppContext as _, TestAppContext};
    use gpui_kit::test::TestWindowExt as _;

    #[gpui::test]
    fn screener_ignores_results_from_previous_conditions(cx: &mut TestAppContext) {
        let store = cx.update(|cx| {
            cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap())
        });
        cx.update(|cx| store.update(cx, |store, cx| {
            let (sender, mut commands) = tokio::sync::mpsc::unbounded_channel();
            store.live_commands = sender;
            store.session = SessionState::LoggedIn { nickname: String::new() };
            store.run_screener_search(serde_json::json!({"market": "US"}), cx);
            let Command::ScreenerSearch(previous, _) = commands.try_recv().unwrap() else { panic!("search command") };
            store.reset_screener_search(cx);
            store.apply_live_event(Event::ScreenerSearch(previous, Ok(ScreenerResult { total: 5, hits: vec![] })), cx);
            assert!(matches!(store.screener_result(), RemoteData::Idle));
            store.run_screener_search(serde_json::json!({"market": "HK"}), cx);
            let Command::ScreenerSearch(current, _) = commands.try_recv().unwrap() else { panic!("search command") };
            store.apply_live_event(Event::ScreenerSearch(previous, Err(LbError::Invalid("old request"))), cx);
            assert!(matches!(store.screener_result(), RemoteData::Loading));
            store.apply_live_event(Event::ScreenerSearch(current, Ok(ScreenerResult::default())), cx);
            assert_eq!(store.screener_result().value().unwrap().total, 0);
        }));
    }

    #[gpui::test]
    fn quant_backtest_uses_history_response_and_reports_failures(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            cx.set_global(crate::prefs::AppPrefs::default());
        });
        let store = cx.update(|cx| {
            cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap())
        });
        let mut commands = cx.update(|cx| store.update(cx, |store, _| {
            let (sender, commands) = tokio::sync::mpsc::unbounded_channel();
            store.live_commands = sender;
            store.session = SessionState::LoggedIn { nickname: String::new() };
            commands
        }));
        let (_, cx) = cx.add_window_view(move |window, cx| crate::pages::QuantView::new(store, window, cx));
        let click = |cx: &mut gpui::VisualTestContext, id| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let target = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(target, Default::default());
            cx.run_until_parked();
        };
        click(cx, "quant-stage-mode-1");
        click(cx, "quant-bt-start");
        let (_, failed) = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
            Command::QuantDailyHistory { symbol, output } => Some((symbol, output)),
            _ => None,
        }).expect("historical data request");
        failed.send(Err(LbError::Invalid("test response"))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("quant-bt-error").is_some());
        assert!(cx.debug_bounds("quant-bt-assumptions").is_none());
        click(cx, "quant-bt-start");
        let Command::QuantDailyHistory { symbol, output } = commands.try_recv().unwrap() else {
            panic!("expected another historical data request");
        };
        assert_eq!(symbol, "00700.HK");
        let history = (1..=45).rev().map(|day| Candle {
            time: (chrono::Utc::now() - chrono::Days::new(day)).timestamp(),
            open: 10., high: 10., low: 10., close: 10., volume: 100, turnover: 1000.,
        }).collect();
        output.send(Ok(history)).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("quant-bt-error").is_none());
        assert!(cx.debug_bounds("quant-bt-assumptions").is_some());
    }

    #[gpui::test]
    fn assets_show_unopened_state_only_for_account_requirement(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            cx.set_global(crate::prefs::AppPrefs::default());
        });
        let store = cx.update(|cx| {
            cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap())
        });
        cx.update(|cx| store.update(cx, |store, _| {
            store.session = SessionState::LoggedIn { nickname: String::new() };
        }));
        let store_for_view = store.clone();
        let (_, cx) = cx.add_window_view(move |window, cx| crate::pages::AssetsView::new(store_for_view, window, cx));
        for (result, expected) in [
            (Err(LbError::AccountAuthorizationRequired), false),
            (Err(LbError::AccountPaymentRequired), true),
            (Ok(Portfolio { positions: vec![], cash: None }), false),
        ] {
            cx.update(|_, cx| {
                store.update(cx, |store, cx| store.apply_live_event(Event::Portfolio(result), cx));
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(cx.debug_bounds("assets-account-recheck").is_some(), expected);
        }
    }

    #[gpui::test]
    fn recent_trades_retry_after_request_error(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            cx.set_global(crate::prefs::AppPrefs::default());
        });
        let (store, commands) = cx.update(|cx| {
            let (sender, commands) = tokio::sync::mpsc::unbounded_channel();
            let store = cx.new(|cx| {
                let mut store = QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap();
                store.live_commands = sender;
                store.session = SessionState::LoggedIn { nickname: String::new() };
                store.selected_symbol = "AAPL.US".to_owned();
                store
            });
            (store, commands)
        });
        let mut commands = commands;
        let (_, cx) = cx.add_window_view(move |window, cx| crate::panels::DepthPanel::new(store, window, cx));
        for result in [Err(LbError::Timeout("test trade response")), Ok(Vec::new())] {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            if result.is_ok() {
                let target = cx.debug_bounds("recent-trades-load").unwrap().center();
                cx.simulate_click(target, Default::default());
            }
            cx.run_until_parked();
            let Command::RecentTrades { symbol, output } = commands.try_recv().unwrap() else {
                panic!("expected recent trades request");
            };
            assert_eq!(symbol, "AAPL.US");
            let failed = result.is_err();
            output.send(result).unwrap();
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(cx.debug_bounds("recent-trades-error").is_some(), failed);
            assert_eq!(cx.debug_bounds("recent-trades-empty").is_some(), !failed);
        }
    }

    #[gpui::test]
    fn stock_defaults_to_intraday_and_exposes_quotes_and_news(cx: &mut TestAppContext) {
        use gpui_kit::{component::Root, test::{TestQueryExt as _, TestWindowExt as _}};
        let (_home, _guard) = crate::ui_tests::sandbox_home();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            cx.set_global(crate::prefs::AppPrefs::default());
        });
        let (sender, mut commands) = tokio::sync::mpsc::unbounded_channel();
        let store = cx.update(|cx| cx.new(|cx| {
            let mut store = QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap();
            store.live_commands = sender;
            store.session = SessionState::LoggedIn { nickname: String::new() };
            store.selected_symbol = "US/AAPL".into();
            store
        }));
        let view_store = store.clone();
        let mut dock = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| crate::workspace::LbWorkspace::new(view_store, window, cx));
            view.update(cx, |view, cx| view.navigate_to(crate::workspace::NavSection::Stock, cx));
            dock = Some(view.read(cx).stock_dock().clone());
            Root::new(view, window, cx)
        });
        let dock = dock.unwrap();
        let set_dock_width = |cx: &mut gpui::VisualTestContext, width| {
            cx.update(|window, cx| dock.update(cx, |dock, cx| {
                dock.set_dock_size(gpui_kit::base::dock::DockPlacement::Right, gpui::px(width), window, cx);
            }));
        };
        cx.simulate_resize(gpui::size(gpui::px(1460.), gpui::px(940.)));
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| window.render_frame(cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
        };
        draw(cx);
        let mut timeline = None;
        let mut trades = None;
        let mut flow = None;
        let mut snapshot_requested = false;
        while let Ok(command) = commands.try_recv() {
            match command {
                Command::StockTimeline { symbol, output } if symbol == "US/AAPL" => timeline = Some(output),
                Command::RecentTrades { symbol, output } if symbol == "US/AAPL" => trades = Some(output),
                Command::StockFlow { symbol, output } if symbol == "US/AAPL" => flow = Some(output),
                Command::StockQuoteDetail(symbol) if symbol == "US/AAPL" => snapshot_requested = true,
                _ => {}
            }
        }
        assert!(snapshot_requested);
        let open = chrono::DateTime::parse_from_rfc3339("2026-12-02T09:30:00-05:00").unwrap().timestamp_millis();
        assert!(timeline.unwrap().send(Ok(Some(IndexTimeline {
            symbol: "US/AAPL".into(), prev_close: Some(100.), points: vec![(open, 101.), (open + 60_000, 103.)],
        }))).is_ok());
        let rows = (0..30).map(|index| lb_client::proto::quote::Trade {
            timestamp: open / 1_000 + index,
            price: "101.000".into(),
            volume: 5,
            ..Default::default()
        }).collect();
        assert!(trades.unwrap().send(Ok(rows)).is_ok());
        let detail = serde_json::from_value(serde_json::json!({
            "counter_id": "ST/US/AAPL", "last_done": "103", "prev_close": "100", "available_levels": ["NBBO"],
            "open": "101.000", "high": "103.000", "low": "100.000", "currency": "USD",
            "total_shares": "100000000", "eps_ttm": "5.00", "year_high": "110", "year_low": "89",
            "bid_depths": [{"price":"102.99","volume":"80","price_level":1}],
            "ask_depths": [{"price":"103.01","volume":"20","price_level":1}]
        })).unwrap();
        cx.update(|_, cx| store.update(cx, |store, cx| {
            store.apply_live_event(Event::StockQuoteDetail("US/AAPL".into(), Ok(Box::new(detail))), cx);
            store.apply_events(vec![StoreEvent::QuoteUpdated(Quote {
                symbol: "US/AAPL".into(),
                name: "苹果".into(),
                last_done: "103.000".into(),
                prev_close: "100.000".into(),
                open: "101.000".into(),
                high: "103.000".into(),
                low: "100.000".into(),
                change: "3.000".into(),
                change_percent: "0.03".into(),
                ..Default::default()
            })], cx);
            let panorama = serde_json::from_value(serde_json::json!({"logo": {"intro": "公司简介测试数据"}})).unwrap();
            store.apply_live_event(Event::FinancialHub("US/AAPL".into(), Some(FinancialHub {
                panorama: Some(panorama),
                ..Default::default()
            })), cx);
        }));
        draw(cx);
        assert!(cx.debug_bounds("stock-intraday-chart").is_some());
        assert!(cx.debug_bounds("recent-trades-summary").is_some());
        for (width, quote_columns, trade_columns) in [(280., 1, 1), (395., 2, 2), (655., 4, 3)] {
            set_dock_width(cx, width);
            draw(cx);
            let quote = ["stock-quote-column-0", "stock-quote-column-1", "stock-quote-column-2", "stock-quote-column-3"];
            let trade = ["stock-trade-column-0", "stock-trade-column-1", "stock-trade-column-2"];
            for (selectors, count) in [(&quote[..], quote_columns), (&trade[..], trade_columns)] {
                let first = cx.debug_bounds(selectors[0]).unwrap();
                for (index, selector) in selectors.iter().enumerate().skip(1) {
                    let current = cx.debug_bounds(selector);
                    assert_eq!(current.is_some(), index < count, "{selector} at width {width}");
                    if let Some(current) = current {
                        assert_eq!(current.origin.y, first.origin.y);
                        assert!((current.size.width - first.size.width).abs() <= gpui::px(1.),
                            "{selector} at width {width}: {:?} vs {:?}", current.size.width, first.size.width);
                    }
                }
            }
            let open = cx.debug_bounds("stock-quote-value-今开").unwrap();
            let high = cx.debug_bounds("stock-quote-value-最高").unwrap();
            let year_high = cx.debug_bounds("stock-quote-value-52 周高").unwrap();
            let year_low = cx.debug_bounds("stock-quote-value-52 周低").unwrap();
            assert_eq!(open.right(), high.right());
            assert_eq!(year_high.right(), year_low.right());
            assert!(year_low.top() > year_high.top());
        }
        cx.update(|window, cx| window.click("period-Day", cx));
        draw(cx);
        assert!(cx.debug_bounds("stock-intraday-chart").is_none());
        cx.update(|window, cx| window.click("period-intraday", cx));
        draw(cx);
        assert!(cx.debug_bounds("stock-intraday-chart").is_some());
        set_dock_width(cx, 395.);
        draw(cx);
        let right_edge = cx.debug_bounds("quote-detail-panel").unwrap().left();
        let select_tab = |cx: &mut gpui::VisualTestContext, label, on_right| {
            let find_tab = |window: &gpui::Window| {
                window.find_all_by_label(label).into_iter()
                    .find(|tab| (tab.bounds().left() >= right_edge) == on_right)
                    .unwrap_or_else(|| panic!("找不到标签 {label}"))
            };
            let point = cx.update(|window, _| find_tab(window).bounds().center());
            cx.simulate_click(point, Default::default());
            draw(cx);
            assert_eq!(cx.update(|window, _| find_tab(window).selected()), Some(true), "{label}");
        };
        assert!(cx.debug_bounds("stock-chart-title-price").is_some());
        assert!(cx.debug_bounds("stock-quote-last").is_some());
        for tab in ["期权", "ETF", "财务", "预测", "估值", "股东", "简况", "图表"] {
            select_tab(cx, tab, false);
            if matches!(tab, "估值" | "简况") {
                assert!(cx.debug_bounds("stock-quote-facts").is_some(), "{tab}");
            }
            assert_eq!(cx.debug_bounds("stock-company-intro").is_some(), tab == "简况");
        }
        for tab in ["市场异动", "资金流向"] {
            select_tab(cx, tab, false);
        }
        for tab in ["讨论", "财务", "全景", "行情", "资讯"] {
            select_tab(cx, tab, true);
        }
        assert!(std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(command,
            Command::StockTopics(symbol) if symbol == "US/AAPL"
        )));
        let topics = topics::decode(&serde_json::json!({"topics":[{"description":"Apple test story"}]}))
            .map_err(|error| error.to_string());
        cx.update(|_, cx| store.update(cx, |store, cx| {
            store.apply_live_event(Event::StockTopics("US/AAPL".into(), topics), cx);
        }));
        draw(cx);
        assert!(cx.debug_bounds("stock-news-item").is_some());
        assert!(cx.debug_bounds("recent-trades-summary").is_none());
        assert!(cx.debug_bounds("stock-chart-quote-header").is_none());
        assert!(cx.update(|window, _| window.try_find_by_label("成分股").is_none()));
        cx.update(|window, cx| dock.update(cx, |dock, cx| {
            dock.toggle_dock(gpui_kit::base::dock::DockPlacement::Right, window, cx);
        }));
        draw(cx);
        assert!(cx.debug_bounds("stock-chart-quote-header").is_some());
        assert!(cx.debug_bounds("stock-chart-title-price").is_none());
        cx.update(|window, cx| dock.update(cx, |dock, cx| {
            use gpui_kit::base::dock::DockPlacement;
            dock.toggle_dock(DockPlacement::Right, window, cx);
            let center = dock.layout(DockPlacement::Center).unwrap();
            let chart = center.panels().find(|panel| {
                dock.panel(*panel).is_some_and(|view| view.panel_name(cx) == "chart-hub")
            }).unwrap();
            dock.set_zoomed_in(center.find_panel_node(chart).unwrap(), window, cx);
        }));
        draw(cx);
        assert!(cx.debug_bounds("stock-chart-quote-header").is_some());
        assert!(cx.debug_bounds("stock-quote-last").is_none());
        cx.update(|window, cx| dock.update(cx, |dock, cx| dock.set_zoomed_out(window, cx)));
        draw(cx);
        assert!(cx.debug_bounds("stock-chart-title-price").is_some());
        cx.update(|_, cx| store.update(cx, |store, cx| store.select_symbol("IX/SH/000001".into(), cx)));
        draw(cx);
        assert!(flow.expect("苹果资金流请求").is_closed());
        assert!(cx.update(|window, _| window.try_find_by_label("成分股").is_some()));
        assert!(std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(command,
            Command::IndexConstituents(symbol) if symbol == "IX/SH/000001"
        )));
        cx.update(|_, cx| store.update(cx, |store, cx| store.select_symbol("600519.SH".into(), cx)));
        draw(cx);
        assert!(cx.update(|window, _| window.try_find_by_label("成分股").is_none()));
        let commands: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
        assert!(!commands.iter().any(|command| matches!(command,
            Command::IndexConstituents(symbol) if symbol == "600519.SH"
        )));
        assert!(commands.iter().any(|command| matches!(command,
            Command::StockFlow { symbol, .. } if symbol == "600519.SH"
        )));
    }

    #[gpui::test]
    fn screener_preview_uses_its_own_symbol_for_depth(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            cx.set_global(crate::prefs::AppPrefs::default());
        });
        let store = cx.update(|cx| {
            cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap())
        });
        let (sender, mut commands) = tokio::sync::mpsc::unbounded_channel();
        let selected = cx.update(|cx| store.update(cx, |store, cx| {
            store.session = SessionState::LoggedIn { nickname: String::new() };
            store.live_commands = sender;
            store.apply_events(vec![
                StoreEvent::QuoteUpdated(Quote {
                    symbol: "US/NVDA".into(), name: "Other quote".into(), ..Quote::default()
                }),
                StoreEvent::QuoteUpdated(Quote {
                    symbol: "US/AAPL".into(), name: "Apple quote".into(), ..Quote::default()
                }),
            ], cx);
            store.selected_symbol().to_owned()
        }));
        let from_view = store.clone();
        let (_, cx) = cx.add_window_view(move |window, cx| crate::pages::ScreenerView::new(from_view, window, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("screener-depth-preview").is_some());
        cx.update(|_, cx| {
            assert_eq!(store.read(cx).selected_symbol(), selected);
            assert_eq!(store.read(cx).screener_depth_symbol(), Some("US/AAPL"));
        });
        let mut trades = None;
        let mut detail = None;
        while let Ok(command) = commands.try_recv() {
            match command {
                Command::RecentTrades { symbol, output } => {
                    assert_eq!(symbol, "US/AAPL");
                    trades = Some(output);
                }
                Command::ScreenerQuotePreview { symbol, output } => {
                    assert_eq!(symbol, "US/AAPL");
                    detail = Some(output);
                }
                _ => {}
            }
        }
        let quote = serde_json::from_value(serde_json::json!({
            "counter_id": "ST/US/AAPL",
            "market_price": "351.970", "market_timestamp": "1796221120",
            "available_levels": ["NBBO"],
            "bid_depths": [{"price": "351.860", "price_level": 1, "volume": "1"}],
            "ask_depths": [{"price": "351.970", "price_level": 1, "volume": "40"}]
        })).unwrap();
        assert!(detail.expect("选股器右栏自动请求扩展报价").send(ScreenerQuotePreview {
            detail: Ok(quote), topics: Some(Topics::default()),
        }).is_ok());
        trades.expect("选股器右栏自动请求逐笔成交").send(Ok(vec![lb_client::proto::quote::Trade {
            price: "351.970".into(), volume: 40, timestamp: 1796221120, ..Default::default()
        }])).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("scr-session-quote").is_some());
        assert!(cx.debug_bounds("depth-imbalance").is_some());
        assert!(cx.debug_bounds("recent-trades-summary").is_some());

        let toggle = cx.debug_bounds("scr-landing-ctl-toggle").unwrap().center();
        cx.simulate_click(toggle, Default::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        assert!(cx.update(|_, cx| store.read(cx).screener_depth_symbol().is_none()));
        assert!(cx.debug_bounds("recent-trades-summary").is_none());
    }

    #[gpui::test]
    fn market_quotes_are_independent_of_watchlist_filters(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let store = cx.update(|cx| {
            cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap())
        });
        let symbol = US_POPULAR_SYMBOLS[0];
        cx.update(|cx| store.update(cx, |store, cx| {
            store.apply_events(vec![StoreEvent::QuoteUpdated(Quote {
                symbol: symbol.into(), name: "Test quote".into(), ..Quote::default()
            })], cx);
            store.set_market_filter(MarketFilter::Hk, cx);
            store.set_search_query("no matching symbol".into(), cx);
            assert!(store.filtered_quotes().is_empty());
        }));
        let (view, cx) = cx.add_window_view(move |window, cx| MarketView::new(store, window, cx));
        assert_eq!(cx.update(|_, cx| view.read(cx).quote_table_rows(cx)), 1);
    }

    #[gpui::test]
    fn market_overview_dividers_resize_the_three_sections(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            cx.set_global(crate::prefs::AppPrefs::default());
        });
        let store = cx.update(|cx| {
            cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap())
        });
        let (_, cx) = cx.add_window_view(move |window, cx| MarketView::new(store, window, cx));
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
        };
        let heights = |cx: &mut gpui::VisualTestContext| {
            ["mkt-overview-top", "mkt-overview-industry", "mkt-overview-quotes"]
                .map(|id| cx.debug_bounds(id).expect(id).size.height)
        };
        let drag = |cx: &mut gpui::VisualTestContext, handle: usize, delta| {
            cx.update(|window, cx| {
                let from = window.find(("resizable-handle", handle)).bounds().center();
                window.drag(from, from + gpui::point(gpui::px(0.), gpui::px(delta)), cx);
            });
            draw(cx);
        };

        cx.simulate_resize(gpui::size(gpui::px(1565.), gpui::px(1001.)));
        draw(cx);
        let [top, industry, quotes] = heights(cx);
        let total = top + industry + quotes;
        assert!((top / total - 0.4652).abs() < 0.01);
        assert!((industry / total - 0.3074).abs() < 0.01);
        drag(cx, 0, 100.);
        let [more_top, less_industry, same_quotes] = heights(cx);
        assert!(more_top > top + gpui::px(80.));
        assert!(less_industry < industry - gpui::px(80.));
        assert!((same_quotes - quotes).as_f32().abs() < 2.);
        drag(cx, 0, -100.);
        let [top, industry, quotes] = heights(cx);
        assert!(top < more_top - gpui::px(80.));
        drag(cx, 1, -90.);
        let [same_top, less_industry, more_quotes] = heights(cx);
        assert!((same_top - top).as_f32().abs() < 2.);
        assert!(less_industry < industry - gpui::px(70.));
        assert!(more_quotes > quotes + gpui::px(70.));

        cx.update(|window, cx| window.click("mkt-subtab-Sectors", cx));
        draw(cx);
        cx.update(|window, cx| window.click("mkt-subtab-Overview", cx));
        draw(cx);
        assert_eq!(heights(cx), [same_top, less_industry, more_quotes]);

        cx.simulate_resize(gpui::size(gpui::px(900.), gpui::px(600.)));
        draw(cx);
        drag(cx, 0, 280.);
        let [top, industry, quotes] = heights(cx);
        assert!(top >= gpui::px(146.) && industry >= gpui::px(84.) && quotes >= gpui::px(110.));
        assert!(top + industry + quotes <= gpui::px(600.));
    }

    #[gpui::test]
    fn market_overview_clicks_filter_quotes_and_open_the_selected_instrument(cx: &mut TestAppContext) {
        use crate::workspace::LbWorkspace;
        use gpui_kit::component::Root;

        let (_home, _guard) = crate::ui_tests::sandbox_home();
        cx.update(|cx| {
            gpui_kit::init(cx);
            LbWorkspace::bind_keys(cx);
            crate::theme::init(cx);
            cx.set_global(crate::prefs::AppPrefs::default());
        });
        let (sender, mut commands) = tokio::sync::mpsc::unbounded_channel();
        let store = cx.update(|cx| cx.new(|cx| {
            let mut store = QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap();
            store.session = SessionState::LoggedIn { nickname: String::new() };
            store.live_commands = sender;
            store
        }));
        cx.update(|cx| store.update(cx, |store, cx| {
            let indexes = MarketIndexes::fixture(serde_json::json!({"indexes": [
                {"market": "CN", "counter_id": "IX/SH/000001", "name": "上证指数"},
                {"market": "CN", "counter_id": "IX/SH/000016", "name": "上证50"},
                {"market": "CN", "counter_id": "IX/SZ/399001", "name": "深证成指"},
                {"market": "HK", "counter_id": "IX/HK/HSI", "name": "恒生指数"}
            ]}));
            store.apply_live_event(Event::MarketIndexes(Some(indexes)), cx);
            store.apply_events([
                ("IX/SH/000001", "200"), ("IX/SH/000016", "100"),
                ("IX/SZ/399001", "100"), ("IX/HK/HSI", "100"),
                ("600519.SH", "100"), ("688001.SH", "100"),
            ].into_iter().map(|(symbol, price)| StoreEvent::QuoteUpdated(Quote {
                symbol: symbol.into(), name: symbol.into(), last_done: price.into(), ..Quote::default()
            })).collect(), cx);
        }));
        let view_store = store.clone();
        let mut workspace = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| LbWorkspace::new(view_store, window, cx));
            workspace = Some(view.clone());
            Root::new(view, window, cx)
        });
        let workspace = workspace.unwrap();
        cx.simulate_resize(gpui::size(gpui::px(1565.), gpui::px(1001.)));
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
        };
        draw(cx);
        let market_button = cx.debug_bounds("sidebar-nav-Market").unwrap().center();
        cx.simulate_click(market_button, Default::default());
        draw(cx);
        for button in ["mkt-top-Sh", "mkt-idx-IX/SH/000016"] {
            cx.update(|window, cx| window.click(button, cx));
            draw(cx);
        }
        assert!(std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(command,
            Command::IndexTimeline(symbol) if symbol == "IX/SH/000016"
        )));

        cx.update(|_, cx| cx.set_reduce_motion(false));
        let load_timeline = |cx: &mut gpui::VisualTestContext, price| {
            let symbol = "IX/SH/000016".to_owned();
            let open = chrono::DateTime::parse_from_rfc3339("2026-12-02T09:30:00+08:00")
                .unwrap().timestamp_millis();
            cx.update(|_, cx| store.update(cx, |store, cx| {
                store.apply_live_event(Event::IndexTimeline(symbol.clone(), Ok(IndexTimeline {
                    symbol,
                    prev_close: Some(100.),
                    points: vec![(open, 100.), (open + 60_000, 103.), (open + 120_000, price)],
                })), cx);
            }));
            draw(cx);
        };
        load_timeline(cx, 101.);
        cx.executor().advance_clock(std::time::Duration::from_millis(150));
        assert!(cx.update(|window, cx| window.simulate_next_frame(cx)) > 0);
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        load_timeline(cx, 102.);
        assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);

        cx.update(|window, cx| window.click("mkt-index-detail", cx));
        draw(cx);
        cx.update(|_, cx| {
            assert_eq!(workspace.read(cx).active_nav_name(), "个股");
            assert_eq!(store.read(cx).selected_symbol(), "IX/SH/000016");
        });
        cx.update(|window, cx| window.click("tb-nav-back", cx));
        draw(cx);
        assert_eq!(cx.update(|_, cx| workspace.read(cx).active_nav_name()), "市场");
        cx.update(|window, cx| window.click("mkt-index-more", cx));
        draw(cx);
        cx.update(|window, cx| {
            use gpui_kit::test::TestQueryExt as _;
            assert!(window.find_by_label("HK · 恒生指数").visible());
            window.press("down", cx);
            window.press("enter", cx);
        });
        draw(cx);
        assert!(std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(command,
            Command::IndexTimeline(symbol) if symbol == "IX/HK/HSI"
        )));
        for (button, present, absent) in [
            ("mkt-board-MainBoard", "mkt-row-600519.SH", "mkt-row-688001.SH"),
            ("mkt-board-TechGrowth", "mkt-row-688001.SH", "mkt-row-600519.SH"),
            ("mkt-board-Indexes", "mkt-row-IX/SH/000016", "mkt-row-688001.SH"),
        ] {
            cx.update(|window, cx| window.click(button, cx));
            draw(cx);
            assert!(cx.debug_bounds(present).is_some(), "{button}: {present}");
            assert!(cx.debug_bounds(absent).is_none(), "{button}: {absent}");
        }
        for order in [true, false, true] {
            cx.update(|window, cx| window.click(("icon-sort", 3usize), cx));
            draw(cx);
            let base = cx.debug_bounds("mkt-row-IX/SH/000001").unwrap();
            let higher = cx.debug_bounds("mkt-row-IX/SH/000016").unwrap();
            assert_eq!(base.top() < higher.top(), order);
        }
        for row in ["mkt-row-IX/SH/000001", "mkt-row-IX/SH/000016"] {
            cx.update(|window, cx| {
                window.click(row, cx);
                assert_eq!(window.find(row).selected(), Some(true));
            });
            draw(cx);
            assert_eq!(cx.update(|_, cx| workspace.read(cx).active_nav_name()), "市场");
            assert_eq!(cx.update(|_, cx| store.read(cx).selected_symbol().to_owned()), "IX/SH/000016");
        }
        cx.update(|window, cx| window.click(("icon-sort", 3usize), cx));
        draw(cx);
        cx.update(|window, _| {
            assert_eq!(window.find("mkt-row-IX/SH/000016").selected(), Some(true));
            assert_eq!(window.find("mkt-row-IX/SH/000001").selected(), Some(false));
        });
        cx.update(|window, cx| window.double_click("mkt-row-IX/SH/000001", cx));
        draw(cx);
        assert_eq!(cx.update(|_, cx| workspace.read(cx).active_nav_name()), "个股");
        assert_eq!(cx.update(|_, cx| store.read(cx).selected_symbol().to_owned()), "IX/SH/000001");
        cx.update(|window, cx| window.click("tb-nav-back", cx));
        draw(cx);
        cx.update(|window, cx| window.click("mkt-board-TechGrowth", cx));
        draw(cx);
        cx.update(|window, cx| {
            window.click("mkt-row-688001.SH", cx);
            assert_eq!(window.find("mkt-row-688001.SH").selected(), Some(true));
        });
        draw(cx);
        assert_eq!(cx.update(|_, cx| workspace.read(cx).active_nav_name()), "市场");
        cx.update(|window, cx| window.press("enter", cx));
        draw(cx);
        assert_eq!(cx.update(|_, cx| workspace.read(cx).active_nav_name()), "个股");
        assert_eq!(cx.update(|_, cx| store.read(cx).selected_symbol().to_owned()), "688001.SH");
        cx.update(|window, cx| window.click("tb-nav-back", cx));
        draw(cx);
        cx.update(|_, cx| store.update(cx, |store, cx| {
            let alert = |symbol: &str| lb_contract::ChangeAlert {
                symbol: symbol.into(), name: symbol.into(), alert_type: 1,
                alert_name: "大笔买入".into(), timestamp: 1_796_117_099, values: vec!["100 股".into()],
            };
            let mut alerts = vec![alert("600519.SH"), alert("688001.SH")];
            alerts.extend((0..18).map(|index| alert(&format!("6001{index:02}.SH"))));
            store.apply_live_event(Event::MarketOverview(Box::new(MarketOverview::shanghai_alert_fixture(alerts))), cx);
        }));
        draw(cx);
        let fall = cx.debug_bounds("mkt-dist-bar-3").expect("下跌区间柱");
        let flat = cx.debug_bounds("mkt-dist-bar-4").expect("平盘柱");
        let rise = cx.debug_bounds("mkt-dist-bar-5").expect("上涨区间柱");
        assert!(fall.center().x < flat.center().x && flat.center().x < rise.center().x);
        assert_eq!(fall.bottom(), rise.bottom());
        assert!(rise.size.height > fall.size.height && fall.size.height > flat.size.height);
        assert!(cx.debug_bounds("mkt-dist-summary").unwrap().top() > rise.bottom());

        let watched = "mkt-ov-alert-600519.SH-1796117099-0";
        let unwatched = "mkt-ov-alert-688001.SH-1796117099-1";
        assert!(cx.debug_bounds(unwatched).is_some());
        assert!(cx.debug_bounds("mkt-ov-alert-600113.SH-1796117099-15").is_some());
        cx.update(|window, cx| window.click("mkt-alerts-watchlist", cx));
        draw(cx);
        assert!(cx.debug_bounds(watched).is_some());
        assert!(cx.debug_bounds(unwatched).is_none());
        cx.update(|window, cx| window.click("mkt-alerts-market", cx));
        draw(cx);
        assert!(cx.debug_bounds(unwatched).is_some());
        cx.simulate_resize(gpui::size(gpui::px(900.), gpui::px(600.)));
        draw(cx);
        let top = cx.debug_bounds("mkt-overview-top").unwrap();
        let bar = cx.debug_bounds("mkt-dist-bar-5").unwrap();
        let summary = cx.debug_bounds("mkt-dist-summary").unwrap();
        assert!(bar.size.height > gpui::px(20.) && summary.bottom() <= top.bottom());
        cx.update(|window, cx| window.click("mkt-alerts-more", cx));
        draw(cx);
        assert!(cx.debug_bounds("mkt-full-alert-1796117099-0").is_some());
        cx.update(|window, cx| window.click("mkt-alerts-back", cx));
        draw(cx);
        assert!(cx.debug_bounds("mkt-alerts-more").is_some());
        cx.update(|window, cx| window.click("mkt-alerts-more", cx));
        draw(cx);
        let alert = cx.debug_bounds("mkt-full-alert-1796117099-0").unwrap().center();
        cx.simulate_click(alert, Default::default());
        draw(cx);
        assert_eq!(cx.update(|_, cx| workspace.read(cx).active_nav_name()), "个股");
        cx.update(|_, cx| assert_eq!(store.read(cx).selected_symbol(), "600519.SH"));
    }

    #[gpui::test]
    fn market_quotes_load_snapshot_rows_and_visible_fields(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            cx.set_global(crate::prefs::AppPrefs::default());
        });
        let (sender, mut commands) = tokio::sync::mpsc::unbounded_channel();
        let store = cx.update(|cx| cx.new(|cx| {
            let mut store = QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap();
            store.session = SessionState::LoggedIn { nickname: String::new() };
            store.live_commands = sender;
            store
        }));
        let view_store = store.clone();
        let (view, cx) = cx.add_window_view(move |window, cx| MarketView::new(view_store, window, cx));
        cx.simulate_resize(gpui::size(gpui::px(1565.), gpui::px(1001.)));
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
        };
        draw(cx);
        cx.update(|window, cx| window.click("mkt-top-Sh", cx));
        let stocks: Vec<_> = (0..76).map(|index| serde_json::json!({
            "counter_id": format!("ST/SH/688{index:03}"), "name": format!("标的 {index}"),
            "last_done": "20", "prev_close": "19", "chg": "0.05", "market_cap": index + 1,
        })).collect();
        cx.update(|_, cx| store.update(cx, |store, cx| {
            let snapshot = heatmap::decode(serde_json::json!({"items": [
                {"name": "软件", "stocks": stocks}
            ]})).unwrap();
            store.apply_live_event(Event::Heatmap("CN".into(), Some(snapshot)), cx);
        }));
        draw(cx);
        draw(cx);
        assert_eq!(cx.update(|_, cx| view.read(cx).quote_table_rows(cx)), 76);
        let batch = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
            Command::MarketQuoteFields(symbols) => Some(symbols),
            _ => None,
        }).expect("visible market quotes should request extended fields");
        assert!(batch.len() < 76 && batch.contains(&"ST/SH/688000".to_string()));
        let symbol = "ST/SH/688000".to_owned();
        cx.update(|_, cx| store.update(cx, |store, cx| {
            let mut fields: MarketQuoteFields = serde_json::from_value(serde_json::json!({
                "amount":"1000", "eps_ttm":"2", "depth_rate":"17.5"
            })).unwrap();
            fields.financing_margin = Some(0.8);
            fields.short_margin = Some(1.35);
            fields.short_interest = Some(0.0351);
            store.apply_live_event(Event::MarketQuoteFields(batch, Ok(vec![(symbol.clone(), fields)])), cx);
            assert!(store.market_quote_fields(&symbol).is_some());
        }));
        draw(cx);
        cx.update(|window, _| {
            let row = window.within("mkt-row-ST/SH/688000");
            for value in ["80.00%", "135.00%", "3.51%"] {
                assert!(row.find_by_label(value).visible(), "{value}");
            }
        });
        cx.update(|window, cx| window.scroll(("col-header", 2usize),
            gpui::ScrollDelta::Pixels(gpui::point(gpui::px(-4000.), gpui::px(0.))), cx));
        draw(cx);
        let status_column = cx.debug_bounds("mkt-quote-column-30").expect("rightmost column");
        assert!(status_column.left() < gpui::px(1565.));
        assert!(cx.debug_bounds("mkt-quote-column-2").is_some());
    }

    #[gpui::test]
    fn heatmap_has_drawable_space_after_loading(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            cx.set_global(crate::prefs::AppPrefs::default());
        });
        let store = cx.update(|cx| {
            cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap())
        });
        cx.update(|cx| store.update(cx, |store, cx| {
            store.session = SessionState::LoggedIn { nickname: String::new() };
            let fixture = heatmap::decode(serde_json::json!({"items": [{
                "name": "测试行业", "stocks": [{
                    "name": "测试标的", "counter_id": "ST/SH/600519", "market_cap": "100", "chg": "0.02"
                }, {
                    "name": "小格标的", "counter_id": "ST/SH/600000", "market_cap": "1.5", "chg": "-0.02"
                }]
            }]})).unwrap();
            store.apply_live_event(Event::Heatmap(HEATMAP_CN_CONNECT.into(), Some(fixture)), cx);
            let all = heatmap::decode(serde_json::json!({"items": [{
                "name": "另一行业", "stocks": [{"name": "全部沪深样本", "counter_id": "ST/SZ/000001", "market_cap": "100"}]
            }]})).unwrap();
            store.apply_live_event(Event::Heatmap("CN".into(), Some(all)), cx);
        }));
        let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let view_store = store.clone();
        let (view, cx) = cx.add_window_view(move |window, cx| MarketView::new(view_store, window, cx));
        let events = opened.clone();
        let _subscription = cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event: &crate::pages::MarketViewEvent, _| {
                let crate::pages::MarketViewEvent::OpenStock(symbol) = event;
                events.borrow_mut().push(symbol.clone());
            })
        });
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            for _ in 0..3 {
                cx.update(|window, cx| window.render_frame(cx));
            }
        };
        draw(cx);
        cx.update(|window, cx| window.click("mkt-top-Sh", cx));
        cx.update(|window, cx| window.click("mkt-subtab-Heatmap", cx));
        draw(cx);
        let canvas = cx.debug_bounds("heatmap-canvas").expect("heatmap canvas");
        assert!(canvas.size.height > gpui::px(100.));
        assert!(cx.debug_bounds("hm-name-ST/SH/600519").is_some());
        assert!(cx.debug_bounds("hm-stock-ST/SH/600000").is_some());
        assert!(cx.debug_bounds("hm-name-ST/SH/600000").is_none());
        for (index, metric) in HeatmapMetric::ALL.into_iter().enumerate() {
            cx.update(|window, cx| window.click("hm-metric-menu", cx));
            draw(cx);
            cx.update(|window, cx| window.within("popup-menu").click(index, cx));
            draw(cx);
            assert_eq!(cx.update(|_, cx| view.read(cx).active_heatmap_metric()), metric);
        }
        assert!(cx.debug_bounds("hm-industry-header").is_some());
        cx.update(|window, cx| window.click("hm-group-menu", cx));
        draw(cx);
        cx.update(|window, cx| window.within("popup-menu").click(1usize, cx));
        draw(cx);
        assert!(cx.debug_bounds("hm-industry-header").is_none());
        assert!(cx.debug_bounds("hm-stock-ST/SH/600519").is_some());
        cx.update(|window, cx| window.click("hm-scope-all", cx));
        draw(cx);
        assert!(cx.debug_bounds("hm-stock-ST/SZ/000001").is_some());
        assert!(cx.debug_bounds("hm-stock-ST/SH/600519").is_none());
        cx.update(|window, cx| window.click("hm-scope-connect", cx));
        draw(cx);
        assert!(cx.debug_bounds("hm-stock-ST/SZ/000001").is_none());
        for (id, symbol) in [
            ("hm-stock-ST/SH/600519", "ST/SH/600519"),
            ("hm-stock-ST/SH/600000", "ST/SH/600000"),
        ] {
            let tile = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(tile, Default::default());
            draw(cx);
            assert_eq!(opened.borrow().last().map(String::as_str), Some(symbol));
        }
        cx.update(|window, cx| window.click("mkt-top-Hk", cx));
        draw(cx);
        assert!(cx.debug_bounds("hm-stock-ST/SH/600519").is_none());
        let hk = heatmap::decode(serde_json::json!({"items": [{
            "name": "测试行业", "stocks": [{"name": "港股标的", "counter_id": "ST/HK/700", "market_cap": "100"}]
        }]})).unwrap();
        cx.update(|_, cx| store.update(cx, |store, cx| {
            store.apply_live_event(Event::Heatmap("HK".to_owned(), Some(hk)), cx);
        }));
        draw(cx);
        assert!(cx.debug_bounds("hm-stock-ST/HK/700").is_some());
        cx.update(|window, cx| window.click("mkt-top-Sz", cx));
        draw(cx);
        assert!(cx.debug_bounds("hm-stock-ST/HK/700").is_none());
        assert!(cx.debug_bounds("hm-stock-ST/SH/600519").is_some());
    }

    #[gpui::test]
    fn sector_kind_changes_the_dataset_and_keeps_single_click_in_the_list(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            cx.set_global(crate::prefs::AppPrefs::default());
        });
        let (sender, mut commands) = tokio::sync::mpsc::unbounded_channel();
        let store = cx.update(|cx| cx.new(|cx| {
            let mut store = QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap();
            store.session = SessionState::LoggedIn { nickname: String::new() };
            store.live_commands = sender;
            store
        }));
        let industry = SectorDataset::Directory(SectorMarket::Us);
        let concepts = SectorDataset::Concepts(SectorMarket::Us);
        let fixture = |code: &str, name: &str| SectorRow {
            code: code.into(), name: name.into(), market: "US".into(), chg: Some(0.02),
            quote: None, rise_num: 1, fall_num: 0, leading_name: String::new(),
            leading_chg: None, constituents: Vec::new(),
        };
        let industry_code = "BK/US/IN00336";
        let concept_code = "BK/US/CP00079";
        let view_store = store.clone();
        let (view, cx) = cx.add_window_view(move |window, cx| MarketView::new(view_store, window, cx));
        cx.simulate_resize(gpui::size(gpui::px(1440.), gpui::px(900.)));
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
        };
        draw(cx);
        cx.update(|window, cx| window.click("mkt-subtab-Sectors", cx));
        draw(cx);
        cx.update(|window, cx| {
            assert_eq!(window.find("mkt-sector-industry").checked(), Some(true));
            window.click("mkt-sector-concept", cx);
        });
        draw(cx);
        assert!(std::iter::from_fn(|| commands.try_recv().ok()).any(|cmd|
            matches!(cmd, Command::MarketSectors(dataset) if dataset == concepts)));
        cx.update(|_, cx| store.update(cx, |store, cx| {
            store.apply_live_event(
                Event::MarketSectors(industry, Some(vec![fixture(industry_code, "海运")])), cx,
            );
        }));
        draw(cx);
        assert!(cx.debug_bounds("market-sector-row-BK/US/IN00336").is_none());
        cx.update(|_, cx| store.update(cx, |store, cx| {
            store.apply_live_event(
                Event::MarketSectors(concepts, Some(vec![fixture(concept_code, "数字货币概念股")])), cx,
            );
        }));
        draw(cx);
        let row = "sector-row-BK/US/CP00079";
        cx.update(|window, cx| {
            assert_eq!(window.find("mkt-sector-concept").checked(), Some(true));
            window.click(row, cx);
            assert_eq!(window.find(row).selected(), Some(true));
        });
        draw(cx);
        assert!(cx.debug_bounds("market-sector-detail").is_none());
        assert_eq!(cx.update(|_, cx| view.read(cx).highlighted_sector(cx)).as_deref(), Some(concept_code));
        assert!(commands.try_recv().is_err());
        cx.update(|window, cx| window.double_click(row, cx));
        draw(cx);
        assert!(cx.debug_bounds("market-sector-detail").is_some());
        assert!(matches!(commands.try_recv(), Ok(Command::IndexConstituents(code)) if code == concept_code));
        assert!(matches!(commands.try_recv(), Ok(Command::SectorQuote(code)) if code == concept_code));
        cx.update(|window, cx| window.click("mkt-sector-industry", cx));
        draw(cx);
        assert!(cx.debug_bounds("market-sector-row-BK/US/IN00336").is_some());
        assert!(cx.debug_bounds("market-sector-row-BK/US/CP00079").is_none());
        assert!(cx.debug_bounds("market-sector-detail").is_none());
        cx.update(|window, cx| window.click("mkt-top-Sh", cx));
        draw(cx);
        assert!(cx.update(|window, _| window.try_find("mkt-sector-concept").is_none()));
    }

    #[gpui::test]
    fn selecting_a_sector_loads_its_constituents_without_changing_the_stock(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            cx.set_global(crate::prefs::AppPrefs::default());
        });
        let store = cx.update(|cx| {
            cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap())
        });
        let code = "BK/SH/IN123";
        let mut commands = cx.update(|cx| store.update(cx, |store, cx| {
            let (sender, commands) = tokio::sync::mpsc::unbounded_channel();
            store.live_commands = sender;
            store.session = SessionState::LoggedIn { nickname: String::new() };
            let rows: Vec<_> = (0..10).map(|index| SectorRow {
                code: if index == 6 { code.into() } else { format!("BK/SH/IN{index}") },
                name: format!("测试板块 {index}"), market: "SH".into(), chg: Some(index as f64 / 100.),
                quote: Some(serde_json::from_value(serde_json::json!({
                    "last_done": (100 + index).to_string(), "six_month_prev_close": "100"
                })).unwrap()),
                rise_num: 1, fall_num: 0, leading_name: String::new(), leading_chg: None, constituents: Vec::new(),
            }).collect();
            let mut overview: Vec<_> = std::iter::once(&rows[6])
                .chain(rows.iter().filter(|row| row.code != code).take(8))
                .cloned()
                .collect();
            for (sector, count) in overview.iter_mut().zip([30, 24, 2]) {
                sector.constituents = (1..=count).map(|rank| (format!("成员 {rank}"), 0.1)).collect();
            }
            store.apply_live_event(Event::MarketSectors(SectorDataset::Overview(SectorMarket::Cn), Some(overview)), cx);
            store.apply_live_event(Event::MarketSectors(SectorDataset::Directory(SectorMarket::Cn), Some(rows)), cx);
            commands
        }));
        let view_store = store.clone();
        let (view, cx) = cx.add_window_view(move |window, cx| MarketView::new(view_store, window, cx));
        cx.simulate_resize(gpui::size(gpui::px(1565.), gpui::px(1001.)));
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("mkt-top-Sh", cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        cx.simulate_resize(gpui::size(gpui::px(900.), gpui::px(600.)));
        cx.update(|window, cx| window.render_frame(cx));
        let strip = cx.debug_bounds("hot-sectors-strip").expect("hot sector strip");
        let scroll = |cx: &mut gpui::VisualTestContext, position, x, y| {
            cx.simulate_event(gpui::ScrollEvent {
                position,
                delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(x), gpui::px(y))),
                ..Default::default()
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
        };
        let first = "hot-sec-member-BK/SH/IN123-成员 1";
        let last = "hot-sec-member-BK/SH/IN123-成员 30";
        let neighbor = "hot-sec-member-BK/SH/IN0-成员 1";
        let neighbor_last = "hot-sec-member-BK/SH/IN0-成员 24";
        let short = "hot-sec-member-BK/SH/IN1-成员 1";
        let last_column = "hot-sec-BK/SH/IN8";
        let card_id = "hot-sec-BK/SH/IN123";
        let card = cx.debug_bounds(card_id).unwrap();
        let first_row = cx.debug_bounds(first).unwrap();
        let neighbor_row = cx.debug_bounds(neighbor).unwrap();
        let short_row = cx.debug_bounds(short).unwrap();
        assert!(cx.debug_bounds(last).unwrap().top() > strip.bottom());
        assert!(cx.debug_bounds(neighbor_last).unwrap().top() > strip.bottom());
        assert!(cx.debug_bounds(last_column).unwrap().left() > strip.right());

        scroll(cx, first_row.center(), 0., -1000.);
        let scrolled = cx.debug_bounds(last).unwrap();
        assert!(scrolled.bottom() <= strip.bottom(), "row {scrolled:?}, viewport {strip:?}");
        assert_eq!(cx.debug_bounds(card_id).unwrap(), card);
        assert_eq!(cx.debug_bounds(neighbor).unwrap(), neighbor_row);
        assert_eq!(cx.debug_bounds(short).unwrap(), short_row);
        scroll(cx, short_row.center(), 0., -1000.);
        assert_eq!(cx.debug_bounds(short).unwrap(), short_row);
        assert_eq!(cx.debug_bounds(last).unwrap(), scrolled);
        scroll(cx, neighbor_row.center(), 0., -1000.);
        assert!(cx.debug_bounds(neighbor_last).unwrap().bottom() <= strip.bottom());
        assert_eq!(cx.debug_bounds(last).unwrap(), scrolled);

        scroll(cx, first_row.center(), -1000., 0.);
        assert!(cx.debug_bounds(last_column).unwrap().right() <= strip.right());
        scroll(cx, strip.center(), 1000., 0.);
        assert_eq!(cx.debug_bounds(last).unwrap(), scrolled);
        scroll(cx, first_row.center(), 0., 1000.);
        assert_eq!(cx.debug_bounds(first).unwrap(), first_row);
        cx.simulate_resize(gpui::size(gpui::px(1565.), gpui::px(1001.)));
        cx.update(|window, cx| window.render_frame(cx));
        assert!(matches!(commands.try_recv(), Ok(Command::Heatmap(market)) if market == "CN"));
        let first_row = cx.debug_bounds(first).unwrap();
        let card = cx.debug_bounds(card_id).unwrap();
        let header = gpui::point(card.center().x, (card.top() + first_row.top()) / 2.);
        for position in [first_row.center(), header] {
            cx.simulate_click(position, Default::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(cx.debug_bounds("hot-sectors-strip").is_some());
            assert!(cx.debug_bounds("market-sector-detail").is_none());
            assert!(commands.try_recv().is_err());
        }

        cx.update(|window, cx| window.click("hot-sectors-all", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.debug_bounds("hot-sectors-strip").is_none());
        assert!(cx.debug_bounds("market-sector-detail").is_none());
        cx.update(|window, cx| window.double_click("sector-row-BK/SH/IN123", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(cx.update(|_, cx| view.read(cx).highlighted_sector(cx)).as_deref(), Some(code));
        assert!(matches!(commands.try_recv(), Ok(Command::IndexConstituents(symbol)) if symbol == code));
        assert!(matches!(commands.try_recv(), Ok(Command::SectorQuote(symbol)) if symbol == code));
        cx.update(|window, cx| window.click(("icon-sort", 4usize), cx));
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| view.read(cx).highlighted_sector(cx)).as_deref(), Some(code));
        cx.update(|_, cx| store.update(cx, |store, cx| {
            assert_eq!(store.selected_symbol(), INITIAL_SYMBOLS[0]);
            let data = constituents::decode(&serde_json::json!({"stocks": [{
                "counter_id": "ST/SH/600519", "name": "测试标的", "last_done": "100"
            }]}), true).unwrap();
            store.apply_live_event(Event::IndexConstituents(code.into(), Some(data)), cx);
            let quote = serde_json::from_value(serde_json::json!({
                "last_done": "641.88", "prev_close": "611.76", "high": "642.68", "low": "613.18",
                "amount": "1621225", "balance": "909941525.38", "market_cap": "29673292016.82",
                "currency": "CNY", "timestamp": "1796195010"
            })).unwrap();
            store.apply_live_event(Event::SectorQuote(code.into(), Box::new(Some(quote))), cx);
        }));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("market-sector-components").expect("constituent list").size.height > gpui::px(0.));
        let opened = std::rc::Rc::new(std::cell::RefCell::new(None));
        let observed = opened.clone();
        let _subscription = cx.update(|_, cx| cx.subscribe(&view, move |_, event: &crate::pages::MarketViewEvent, _| {
            let crate::pages::MarketViewEvent::OpenStock(symbol) = event;
            *observed.borrow_mut() = Some(symbol.clone());
        }));
        let stock = cx.debug_bounds("sector-stock-ST/SH/600519").expect("constituent row");
        cx.simulate_click(stock.center(), Default::default());
        cx.run_until_parked();
        assert_eq!(opened.borrow().as_deref(), Some("ST/SH/600519"));

        let click_menu_item = |cx: &mut gpui::VisualTestContext, label: &str| {
            use gpui_kit::test::TestQueryExt as _;
            let position = cx.update(|window, cx| {
                window.click("market-sector-detail-menu", cx);
                window.render_frame(cx);
                window.find_by_label(label).bounds().center()
            });
            cx.simulate_click(position, Default::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
        };
        let normal_width = cx.debug_bounds("market-sector-detail").unwrap().size.width;
        click_menu_item(cx, "放大详情");
        assert!(cx.debug_bounds("market-sector-detail").unwrap().size.width > normal_width);
        click_menu_item(cx, "添加自选");
        assert!(cx.update(|_, cx| store.read(cx).is_watched(code)));
        click_menu_item(cx, "移出自选");
        assert!(!cx.update(|_, cx| store.read(cx).is_watched(code)));
        click_menu_item(cx, "查看板块详情");
        assert_eq!(opened.borrow().as_deref(), Some(code));
        click_menu_item(cx, "恢复面板宽度");
        assert_eq!(cx.debug_bounds("market-sector-detail").unwrap().size.width, normal_width);

        cx.update(|window, cx| window.click("market-sectors-toggle", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.debug_bounds("market-sector-detail").is_none());
        let scroll_columns = |cx: &mut gpui::VisualTestContext, delta| {
            cx.update(|window, cx| window.scroll(("col-header", 2usize),
                gpui::ScrollDelta::Pixels(gpui::point(gpui::px(delta), gpui::px(0.))), cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
        };
        scroll_columns(cx, -2400.);
        let row_order = |cx: &mut gpui::VisualTestContext| {
            let first = cx.debug_bounds("market-sector-row-BK/SH/IN0").unwrap().origin.y;
            let last = cx.debug_bounds("market-sector-row-BK/SH/IN9").unwrap().origin.y;
            first < last
        };
        cx.update(|window, cx| window.click(("icon-sort", 16usize), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        let first_order = row_order(cx);
        cx.update(|window, cx| window.click(("icon-sort", 16usize), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert_ne!(row_order(cx), first_order);
        assert!(cx.debug_bounds("market-sector-detail").is_none());
        scroll_columns(cx, 2400.);
        cx.update(|window, cx| window.click("market-sectors-toggle", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.debug_bounds("market-sector-detail").is_some());
        cx.update(|window, cx| window.click("market-sector-components-refresh", cx));
        assert!(matches!(commands.try_recv(), Ok(Command::IndexConstituents(symbol)) if symbol == code));
        cx.update(|_, cx| store.update(cx, |store, cx| {
            store.apply_live_event(Event::IndexConstituents(code.into(), Some(IndexConstituents::default())), cx);
        }));

        cx.update(|window, cx| window.click("mkt-top-Sz", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(commands.try_recv().is_err(), "沪深复用已加载的合并行业列表");
        assert!(cx.debug_bounds("market-sector-row-BK/SH/IN123").is_some());
        assert_eq!(cx.update(|_, cx| view.read(cx).highlighted_sector(cx)), None);
        let row = cx.debug_bounds("market-sector-row-BK/SH/IN123").unwrap();
        cx.simulate_click(row.center(), Default::default());
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| view.read(cx).highlighted_sector(cx)).as_deref(), Some(code));
        let cn = SectorDataset::Directory(SectorMarket::Cn);
        let rows = cx.update(|_, cx| store.read(cx).market_sectors(cn).value().unwrap().clone());
        cx.update(|window, cx| window.click("market-sectors-refresh", cx));
        assert!(matches!(commands.try_recv(), Ok(Command::MarketSectors(dataset)) if dataset == cn));
        assert!(matches!(commands.try_recv(), Ok(Command::SectorQuote(symbol)) if symbol == code));
        cx.update(|_, cx| store.update(cx, |store, cx| {
            store.apply_live_event(Event::MarketSectors(cn, Some(rows)), cx);
        }));
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| view.read(cx).highlighted_sector(cx)).as_deref(), Some(code));

        let hk = SectorDataset::Directory(SectorMarket::Hk);
        cx.update(|window, cx| window.click("mkt-top-Hk", cx));
        cx.run_until_parked();
        assert!(matches!(commands.try_recv(), Ok(Command::MarketSectors(dataset)) if dataset == hk));
        cx.update(|_, cx| store.update(cx, |store, cx| store.apply_live_event(Event::MarketSectors(hk, None), cx)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("market-sector-row-BK/SH/IN123").is_none());
        let retry = cx.debug_bounds("sectors-retry").expect("板块加载失败后应可重试");
        cx.simulate_click(retry.center(), Default::default());
        cx.run_until_parked();
        assert!(matches!(commands.try_recv(), Ok(Command::MarketSectors(dataset)) if dataset == hk));
    }
}

#[cfg(test)]
mod finance_calendar_tests {
    use super::*;
    use gpui::{AppContext as _, TestAppContext};
    use gpui_kit::test::TestWindowExt as _;

    #[gpui::test]
    fn earnings_calendar_scrolls_across_days_and_expands_just_one_group(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            cx.set_global(crate::prefs::AppPrefs::default());
        });
        let (sender, mut commands) = tokio::sync::mpsc::unbounded_channel();
        let store = cx.update(|cx| {
            cx.new(|cx| {
                let mut store = QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap();
                store.live_commands = sender;
                store.session = SessionState::LoggedIn { nickname: String::new() };
                store.finance_calendar_anchor = "2026-12-01".into();
                store
            })
        });
        let view_store = store.clone();
        let (_, cx) = cx.add_window_view(move |window, cx| crate::pages::MarketView::new(view_store, window, cx));
        cx.simulate_resize(gpui::size(gpui::px(1280.), gpui::px(820.)));
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
        };
        draw(cx);
        cx.update(|window, cx| window.click("mkt-subtab-Earnings", cx));
        draw(cx);
        let us = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
            Command::FinanceCalendarWeek(request, MarketFilter::Us, _, _) => Some(request),
            _ => None,
        }).expect("expected the initial US calendar request");

        let entry = |counter_id| serde_json::from_value(serde_json::json!({"counter_id": counter_id})).unwrap();
        cx.update(|window, _| {
            assert_eq!(window.find("mkt-top-Us").checked(), Some(true));
            assert_eq!(window.find("mkt-top-Sh").checked(), Some(false));
        });
        let mut previous_request = us;
        let mut previous_tab = "mkt-top-Us";
        for (tab, market, counter, row) in [
            ("mkt-top-Hk", MarketFilter::Hk, "ST/HK/700", "fc-row-ST/HK/700"),
            ("mkt-top-Sz", MarketFilter::Sz, "ST/SZ/000001", "fc-row-ST/SZ/000001"),
        ] {
            cx.update(|window, cx| window.click(tab, cx));
            draw(cx);
            cx.update(|window, _| {
                assert_eq!(window.find(tab).checked(), Some(true));
                assert_eq!(window.find(previous_tab).checked(), Some(false));
            });
            previous_tab = tab;
            let request = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
                Command::FinanceCalendarWeek(request, requested, _, _) if requested == market => Some(request),
                _ => None,
            }).expect("expected the calendar request for the selected market");
            assert_ne!(request, previous_request);
            previous_request = request;
            let days = vec![CalendarDay { date: "2026-12-01".into(), count: 1, infos: vec![entry(counter)] }];
            cx.update(|_, cx| store.update(cx, |store, cx| {
                store.apply_live_event(Event::FinanceCalendarWeek(request, Some(CalendarWeek { days: days.clone() })), cx);
                store.apply_live_event(Event::FinanceCalendarWeekPreview(request, Some(CalendarWeekPreview { days })), cx);
            }));
            draw(cx);
            assert_eq!(cx.debug_bounds("fc-row-ST/HK/700").is_some(), market == MarketFilter::Hk);
            assert!(cx.debug_bounds(row).is_some());
        }
        cx.update(|window, cx| window.click("mkt-top-Sh", cx));
        draw(cx);
        cx.update(|window, _| {
            assert_eq!(window.find("mkt-top-Sh").checked(), Some(true));
            assert_eq!(window.find(previous_tab).checked(), Some(false));
        });
        assert!(cx.debug_bounds("fc-row-ST/SZ/000001").is_none());
        let sh = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
            Command::FinanceCalendarWeek(request, MarketFilter::Sh, _, _) => Some(request),
            _ => None,
        }).expect("expected the Shanghai calendar request after clicking its tab");
        assert_ne!(previous_request, sh);
        let days = vec![
            CalendarDay { date: "2026-12-01".into(), count: 3, infos: vec![entry("ST/SH/600001"), entry("ST/SH/600011"), entry("ST/SH/600021")] },
            CalendarDay { date: "2026-12-02".into(), count: 2, infos: vec![entry("ST/SH/600002")] },
            CalendarDay { date: "2026-12-03".into(), count: 6, infos: vec![entry("ST/SH/600005"), entry("ST/SH/600006"), entry("ST/SH/600007")] },
            CalendarDay { date: "2026-12-04".into(), count: 1, infos: vec![entry("ST/SH/600009")] },
        ];
        cx.update(|_, cx| store.update(cx, |store, cx| {
            store.apply_live_event(Event::FinanceCalendarWeek(sh, Some(CalendarWeek { days: days.clone() })), cx);
            store.apply_live_event(Event::FinanceCalendarWeekPreview(sh, Some(CalendarWeekPreview { days })), cx);
            store.apply_live_event(Event::FinanceCalendarWeekPreview(us, Some(CalendarWeekPreview::default())), cx);
        }));
        draw(cx);
        assert!(cx.debug_bounds("fc-row-ST/SH/600001").is_some());
        assert!(cx.debug_bounds("fc-row-ST/SH/600002").is_some());

        let date_card = cx.debug_bounds("earnings-grid-2026-12-02").unwrap().center();
        cx.simulate_click(date_card, Default::default());
        draw(cx);
        assert!(cx.debug_bounds("fc-detail-2026-12-02").is_some());
        assert!(cx.debug_bounds("fc-row-ST/SH/600001").is_some());
        assert!(cx.debug_bounds("fc-row-ST/SH/600002").is_some());
        assert!(std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(command,
            Command::FinanceCalendarDay(request, MarketFilter::Sh, date, 2) if request == sh && date == "2026-12-02"
        )));
        cx.update(|_, cx| store.update(cx, |store, cx| {
            let date = "2026-12-02".to_owned();
            store.apply_live_event(Event::FinanceCalendarDay(sh, date.clone(), Some(CalendarDayFull {
                date: date.clone(), entries: vec![
                    serde_json::from_value(serde_json::json!({
                        "counter_id": "ST/SH/600003", "date_type": "盘后", "ext": {"industry": "软件"}
                    })).unwrap(),
                    serde_json::from_value(serde_json::json!({
                        "counter_id": "ST/SH/600004", "date_type": "盘前", "ext": {"industry": "零售"}
                    })).unwrap(),
                ],
            })), cx);
            store.apply_live_event(Event::FinanceCalendarDay(us, date, None), cx);
        }));
        draw(cx);
        assert!(cx.debug_bounds("fc-row-ST/SH/600002").is_none());
        assert!(cx.debug_bounds("fc-row-ST/SH/600003").is_some());
        for (filter, label) in [("fc-industry", "软件"), ("fc-type", "盘后")] {
            cx.update(|window, cx| window.click(filter, cx));
            draw(cx);
            let option = cx.update(|window, _| {
                use gpui_kit::test::TestQueryExt as _;
                window.find_by_label(label).bounds().center()
            });
            cx.simulate_click(option, Default::default());
            draw(cx);
            assert!(cx.debug_bounds("fc-row-ST/SH/600003").is_some());
            assert!(cx.debug_bounds("fc-row-ST/SH/600004").is_none());
            cx.update(|window, cx| window.click(filter, cx));
            draw(cx);
            let all = cx.update(|window, _| {
                use gpui_kit::test::TestQueryExt as _;
                window.find_by_label("全部").bounds().center()
            });
            cx.simulate_click(all, Default::default());
            draw(cx);
            assert!(cx.debug_bounds("fc-row-ST/SH/600004").is_some());
        }

        cx.simulate_resize(gpui::size(gpui::px(1024.), gpui::px(520.)));
        draw(cx);
        let grid_top = cx.debug_bounds("earnings-grid-2026-12-04").unwrap().top();
        let day_before_scroll = cx.debug_bounds("fc-detail-2026-12-04").unwrap().top();
        let list = cx.debug_bounds("fc-week-list").unwrap();
        cx.update(|window, cx| window.scroll("fc-week-list",
            gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-400.))), cx));
        draw(cx);
        let day_after_scroll = cx.debug_bounds("fc-detail-2026-12-04").unwrap().top();
        assert!(day_after_scroll < day_before_scroll && day_after_scroll < list.bottom());
        assert_eq!(cx.debug_bounds("earnings-grid-2026-12-04").unwrap().top(), grid_top);
        cx.update(|window, cx| window.click("fc-more-2026-12-03", cx));
        draw(cx);
        assert!(std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(command,
            Command::FinanceCalendarDay(request, MarketFilter::Sh, date, 6) if request == sh && date == "2026-12-03"
        )));
        cx.update(|_, cx| store.update(cx, |store, cx| {
            let date = "2026-12-03".to_owned();
            let entries = ["ST/SH/600005", "ST/SH/600006", "ST/SH/600007", "ST/SH/600008", "ST/SH/600010", "ST/SH/600012"]
                .into_iter().map(entry).collect();
            store.apply_live_event(Event::FinanceCalendarDay(sh, date.clone(), Some(CalendarDayFull { date, entries })), cx);
        }));
        draw(cx);
        cx.update(|window, cx| window.scroll("fc-week-list",
            gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-400.))), cx));
        draw(cx);
        assert!(cx.debug_bounds("fc-row-ST/SH/600012").is_some());
        cx.update(|window, cx| window.click("fc-more-2026-12-03", cx));
        draw(cx);
        assert!(cx.debug_bounds("fc-row-ST/SH/600012").is_none());
        cx.update(|window, cx| window.scroll("fc-week-list",
            gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(400.))), cx));
        draw(cx);
        let target = cx.debug_bounds("fc-detail-2026-12-04").unwrap();
        assert!(target.top() >= list.bottom());
        let friday = cx.debug_bounds("earnings-grid-2026-12-04").unwrap().center();
        cx.simulate_click(friday, Default::default());
        draw(cx);
        let target = cx.debug_bounds("fc-detail-2026-12-04").unwrap();
        assert!(target.top() < list.bottom() && target.bottom() > list.top());
        cx.simulate_resize(gpui::size(gpui::px(1280.), gpui::px(820.)));
        draw(cx);
        let date_card = cx.debug_bounds("earnings-grid-2026-12-02").unwrap().center();
        cx.simulate_click(date_card, Default::default());
        draw(cx);

        for (button, expected) in [("fc-prev", "2026-11-25"), ("fc-next", "2026-12-02")] {
            cx.update(|window, cx| window.click(button, cx));
            draw(cx);
            assert_eq!(cx.update(|_, cx| store.read(cx).finance_calendar_selected().to_owned()), expected);
        }
        cx.update(|window, cx| window.click("fc-view-month", cx));
        draw(cx);
        assert_eq!(cx.update(|_, cx| store.read(cx).finance_calendar_view()), CalendarView::Month);
        let date_card = cx.debug_bounds("earnings-grid-2026-12-01").unwrap().center();
        cx.simulate_click(date_card, Default::default());
        draw(cx);
        assert_eq!(cx.update(|_, cx| store.read(cx).finance_calendar_view()), CalendarView::Week);
        assert_eq!(cx.update(|_, cx| store.read(cx).finance_calendar_selected().to_owned()), "2026-12-01");
        cx.update(|window, cx| window.click("fc-today", cx));
        draw(cx);
        assert_eq!(cx.update(|_, cx| store.read(cx).finance_calendar_selected().to_owned()), calendar_today());
    }

    #[gpui::test]
    fn filtering_requests_missing_dates_and_retries_failed_days(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let store = cx.new(|cx| QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap());
            store.update(cx, |store, cx| {
                let (sender, mut commands) = tokio::sync::mpsc::unbounded_channel();
                store.live_commands = sender;
                store.session = SessionState::LoggedIn { nickname: String::new() };
                store.finance_calendar_anchor = "2026-12-01".into();
                let truncated = CalendarDay { date: "2026-12-02".into(), count: 5, infos: vec![] };
                store.finance_calendar_week = RemoteData::Ready(CalendarWeek { days: vec![truncated.clone()] });
                store.finance_calendar_preview = RemoteData::Ready(CalendarWeekPreview { days: vec![truncated] });
                store.load_calendar_days();
                assert!(commands.try_recv().is_err());
                store.set_finance_calendar_filtering(true, cx);
                assert!(matches!(commands.try_recv(), Ok(Command::FinanceCalendarDay(0, MarketFilter::Us, date, 5)) if date == "2026-12-02"));
                store.set_finance_calendar_filtering(true, cx);
                assert!(commands.try_recv().is_err());
                store.apply_live_event(Event::FinanceCalendarDay(0, "2026-12-02".into(), None), cx);
                store.retry_finance_calendar(cx);
                assert!(matches!(commands.try_recv(), Ok(Command::FinanceCalendarDay(0, MarketFilter::Us, date, 5)) if date == "2026-12-02"));
            });
        });
    }

    #[gpui::test]
    fn ignores_stale_periods_and_allows_retrying_the_selected_date(cx: &mut TestAppContext) {
        let store = cx.update(|cx| {
            cx.new(|cx| {
                QuoteStoreEntity::new_with_credentials_path(Err("offline test"), cx).unwrap()
            })
        });

        cx.update(|cx| {
            store.update(cx, |store, cx| {
                let (sender, mut commands) = tokio::sync::mpsc::unbounded_channel();
                store.live_commands = sender;
                store.session = SessionState::LoggedIn {
                    nickname: String::new(),
                };
                store.finance_calendar_select("2026-12-01".to_owned(), cx);
                let week_request = store.finance_calendar_request;
                store.set_finance_calendar_view(CalendarView::Month, cx);
                let month_request = store.finance_calendar_request;
                assert_eq!(store.finance_calendar_selected(), "2026-12-01");
                assert_ne!(month_request, week_request);
                for _ in 0..4 {
                    commands.try_recv().unwrap();
                }

                store.apply_live_event(
                    Event::FinanceCalendarWeek(week_request, Some(CalendarWeek::default())),
                    cx,
                );
                assert!(matches!(store.finance_calendar_week(), RemoteData::Loading));
                assert!(commands.try_recv().is_err());

                store.apply_live_event(
                    Event::FinanceCalendarWeek(
                        month_request,
                        Some(CalendarWeek {
                            days: vec![CalendarDay {
                                date: "2026-12-01".into(),
                                count: 17,
                                infos: Vec::new(),
                            }],
                        }),
                    ),
                    cx,
                );
                assert!(matches!(
                    commands.try_recv(),
                    Ok(Command::FinanceCalendarDay(request, MarketFilter::Us, date, 17))
                        if request == month_request && date == "2026-12-01"
                ));

                store.apply_live_event(Event::FinanceCalendarDay(month_request, "2026-12-01".into(), None), cx);
                assert!(matches!(
                    store.finance_calendar_day("2026-12-01"),
                    Some(RemoteData::Failed)
                ));
                store.retry_finance_calendar(cx);
                assert!(matches!(
                    commands.try_recv(),
                    Ok(Command::FinanceCalendarDay(request, MarketFilter::Us, date, 17))
                        if request == month_request && date == "2026-12-01"
                ));
            });
        });
    }
}
