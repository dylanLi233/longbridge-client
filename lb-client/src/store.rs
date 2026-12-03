use std::{
    collections::{BTreeSet, HashMap, HashSet},
    future::pending,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc as std_mpsc},
    thread,
    time::Duration,
};

use tokio::{
    runtime::Builder,
    sync::{mpsc, watch},
    task::{JoinHandle, JoinSet},
    time::{Instant, sleep_until},
};

use crate::{
    Candle, ChangeAlert, Credentials, LbClient, LbError, Period, Quote, QuoteStoreHandle, Result,
    SessionState, SourceKind, StoreEvent,
    cache::CandleCache,
    market::{self, HistoryRequest, MarketSource, MarketUpdate},
    rest::{OpenApi, decode_alerts},
};

const BATCH_INTERVAL: Duration = Duration::from_millis(50);

pub struct QuoteStoreOptions {
    pub cache_path: PathBuf,
    pub open_api_token: Option<String>,
}

impl QuoteStoreOptions {
    pub fn new(cache_path: impl Into<PathBuf>) -> Self {
        Self {
            cache_path: cache_path.into(),
            open_api_token: None,
        }
    }
}

/// The worker owns the transport and cache. UI code drains the receiver on its GPUI executor.
pub struct QuoteStore {
    commands: mpsc::UnboundedSender<Command>,
    shared: Arc<Mutex<Shared>>,
}

impl QuoteStore {
    pub fn new(client: LbClient, options: QuoteStoreOptions) -> Result<Self> {
        let runtime = Builder::new_current_thread().enable_all().build()?;
        let cache = CandleCache::open(&options.cache_path)?;
        let open_api = options.open_api_token.map(OpenApi::new).transpose()?;
        let (commands, input) = mpsc::unbounded_channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let worker_shared = Arc::clone(&shared);
        thread::Builder::new()
            .name("lb-quote-store".to_owned())
            .spawn(move || {
                runtime.block_on(Worker::new(client, cache, open_api, worker_shared).run(input));
            })?;
        Ok(Self { commands, shared })
    }

    fn send(&self, command: Command) {
        if self.commands.send(command).is_err() {
            log::warn!("quote store worker stopped");
        }
    }
}

impl QuoteStoreHandle for QuoteStore {
    fn watch(&self, symbols: Vec<String>) {
        self.send(Command::Watch(symbols));
    }

    fn unwatch(&self, symbols: Vec<String>) {
        self.send(Command::Unwatch(symbols));
    }

    fn load_candles(&self, symbol: String, period: Period) {
        self.send(Command::History(HistoryRequest { symbol, period }));
    }

    fn set_source(&self, source: SourceKind) {
        self.send(Command::Source(source));
    }

    fn login_scan(&self) -> Vec<u8> {
        let png = self.shared.lock().ok().and_then(|shared| {
            shared
                .qr
                .as_ref()
                .filter(|qr| qr.deadline > Instant::now())
                .map(|qr| qr.png.clone())
        });
        if let Some(png) = png {
            return png;
        }
        self.send(Command::Scan);
        Vec::new()
    }

    fn subscribe(&self) -> std_mpsc::Receiver<StoreEvent> {
        let (sender, receiver) = std_mpsc::channel();
        if let Ok(mut shared) = self.shared.lock() {
            if let Some(state) = &shared.session {
                let _ = sender.send(StoreEvent::SessionState(state.clone()));
            }
            shared.listeners.push(sender);
        }
        receiver
    }
}

#[derive(Default)]
struct Shared {
    session: Option<SessionState>,
    qr: Option<RenderedQr>,
    listeners: Vec<std_mpsc::Sender<StoreEvent>>,
}

struct RenderedQr {
    deadline: Instant,
    png: Vec<u8>,
}

impl Shared {
    fn publish(&mut self, events: &[StoreEvent]) {
        self.listeners.retain(|listener| {
            events
                .iter()
                .all(|event| listener.send(event.clone()).is_ok())
        });
    }

    fn set_session(&mut self, state: SessionState) {
        self.session = Some(state.clone());
        self.publish(&[StoreEvent::SessionState(state)]);
    }
}

enum Command {
    Watch(Vec<String>),
    Unwatch(Vec<String>),
    Source(SourceKind),
    History(HistoryRequest),
    Scan,
}

enum ScanUpdate {
    Ready(RenderedQr),
    Finished(Result<Credentials>),
}

struct MarketWorker {
    desired: watch::Sender<BTreeSet<String>>,
    history: mpsc::UnboundedSender<HistoryRequest>,
    updates: mpsc::UnboundedReceiver<MarketUpdate>,
    task: JoinHandle<()>,
}

impl Drop for MarketWorker {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Worker {
    client: LbClient,
    private_state: SessionState,
    open_api: Option<OpenApi>,
    source: SourceKind,
    symbols: BTreeSet<String>,
    market: Option<MarketWorker>,
    history_in_flight: Vec<HistoryRequest>,
    desktop_history: JoinSet<(HistoryRequest, Result<Vec<Candle>>)>,
    cache: CandleCache,
    shared: Arc<Mutex<Shared>>,
    quotes: HashMap<String, Quote>,
    depths: HashMap<String, Arc<crate::Depth>>,
    flow: Option<crate::FlowDetail>,
    alerts: Vec<ChangeAlert>,
    extras: Option<(String, JoinHandle<()>, mpsc::UnboundedReceiver<StoreEvent>)>,
    scan: Option<(JoinHandle<()>, mpsc::UnboundedReceiver<ScanUpdate>)>,
}

impl Worker {
    fn new(
        client: LbClient,
        cache: CandleCache,
        open_api: Option<OpenApi>,
        shared: Arc<Mutex<Shared>>,
    ) -> Self {
        Self {
            client,
            private_state: SessionState::NeedsScan,
            open_api,
            source: SourceKind::Private,
            symbols: BTreeSet::new(),
            market: None,
            history_in_flight: Vec::new(),
            desktop_history: JoinSet::new(),
            cache,
            shared,
            quotes: HashMap::new(),
            depths: HashMap::new(),
            flow: None,
            alerts: Vec::new(),
            extras: None,
            scan: None,
        }
    }

    async fn run(mut self, mut input: mpsc::UnboundedReceiver<Command>) {
        if let Some(credentials) = self.client.credentials().await {
            self.private_state = SessionState::LoggedIn {
                nickname: credentials.nickname().to_owned(),
            };
            self.start_market();
        } else {
            self.start_scan();
        }
        self.publish_session(self.private_state.clone());

        let mut next_flush = Instant::now() + BATCH_INTERVAL;
        loop {
            tokio::select! {
                command = input.recv() => {
                    let Some(command) = command else { break; };
                    match command {
                        Command::Watch(symbols) => {
                            self.symbols.extend(symbols.into_iter().filter(|symbol| !symbol.is_empty()));
                            self.update_watch();
                        }
                        Command::Unwatch(symbols) => {
                            for symbol in symbols {
                                self.symbols.remove(&symbol);
                                self.quotes.remove(&symbol);
                                self.depths.remove(&symbol);
                            }
                            self.update_watch();
                        }
                        Command::Source(source) if self.source != source => self.switch(source),
                        Command::Source(_) => {}
                        Command::History(job) => self.load_history(job),
                        Command::Scan if self.source == SourceKind::Private => self.start_scan(),
                        Command::Scan => {}
                    }
                }
                update = receive(self.market.as_mut().map(|market| &mut market.updates)) => {
                    match update {
                        Some(MarketUpdate::SessionExpired) => self.session_expired(),
                        Some(MarketUpdate::Push(event)) => self.queue(event),
                        Some(MarketUpdate::History(job, result)) => self.finish_history(job, result),
                        None => {
                            self.market = None;
                            if self.source == SourceKind::OpenApi {
                                self.history_in_flight.clear();
                            }
                        }
                    }
                }
                history = self.desktop_history.join_next(), if !self.desktop_history.is_empty() => {
                    if let Some(Ok((job, result))) = history {
                        self.finish_history(job, result);
                    }
                }
                event = receive(self.extras.as_mut().map(|(_, _, receiver)| receiver)) => {
                    if let Some(event) = event { self.queue(event); } else { self.stop_extras(); }
                }
                scan = receive(self.scan.as_mut().map(|(_, receiver)| receiver)) => {
                    self.receive_scan(scan);
                }
                _ = sleep_until(next_flush) => {
                    self.flush();
                    next_flush = Instant::now() + BATCH_INTERVAL;
                }
            }
        }
        self.stop_extras();
        if let Some((task, _)) = self.scan {
            task.abort();
        }
    }

    fn switch(&mut self, source: SourceKind) {
        self.source = source;
        self.market = None;
        self.cancel_history();
        self.quotes.clear();
        self.depths.clear();
        self.alerts.clear();
        self.stop_extras();
        let state = match source {
            SourceKind::Private => self.private_state.clone(),
            SourceKind::OpenApi if self.open_api.is_none() => SessionState::Expired,
            SourceKind::OpenApi => SessionState::LoggedIn {
                nickname: "OpenAPI".to_owned(),
            },
        };
        self.start_market();
        self.update_watch();
        self.publish_session(state);
    }

    fn start_market(&mut self) {
        let source = match self.source {
            SourceKind::Private if matches!(self.private_state, SessionState::LoggedIn { .. }) => {
                Some(MarketSource::Private(self.client.clone()))
            }
            SourceKind::OpenApi => self.open_api.clone().map(MarketSource::OpenApi),
            SourceKind::Private => None,
        };
        if let Some(source) = source {
            let (desired, target) = watch::channel(self.symbols.clone());
            let (history, jobs) = mpsc::unbounded_channel();
            let (output, updates) = mpsc::unbounded_channel();
            let task = tokio::spawn(market::run(source, target, jobs, output));
            self.market = Some(MarketWorker {
                desired,
                history,
                updates,
                task,
            });
        }
    }

    fn update_watch(&mut self) {
        if let Some(market) = &self.market {
            market.desired.send_if_modified(|desired| {
                if desired == &self.symbols {
                    return false;
                }
                desired.clone_from(&self.symbols);
                true
            });
        }
        self.update_extras();
    }

    fn update_extras(&mut self) {
        let symbol = self.symbols.first().filter(|_| {
            self.source == SourceKind::Private
                && matches!(self.private_state, SessionState::LoggedIn { .. })
        });
        let target = symbol.and_then(|symbol| counter_id(symbol));
        if self.extras.as_ref().map(|(current, _, _)| current) == target.as_ref() {
            return;
        }
        self.stop_extras();
        if let Some(target) = target {
            let (output, receiver) = mpsc::unbounded_channel();
            let task = tokio::spawn(poll_extras(self.client.clone(), target.clone(), output));
            self.extras = Some((target, task, receiver));
        }
    }

    fn stop_extras(&mut self) {
        if let Some((_, task, _)) = self.extras.take() {
            task.abort();
        }
        self.flow = None;
        self.alerts.clear();
    }

    fn load_history(&mut self, job: HistoryRequest) {
        match self.cache.load(self.source, &job) {
            Ok(Some(candles)) if !candles.is_empty() => {
                self.publish_history(job, candles);
                return;
            }
            Ok(_) => {}
            Err(error) => log::warn!("reading candle cache failed: {error}"),
        }
        if self.history_in_flight.contains(&job) {
            return;
        }
        match self.source {
            SourceKind::Private if matches!(self.private_state, SessionState::LoggedIn { .. }) => {
                let client = self.client.clone();
                let request = job.clone();
                self.desktop_history.spawn(async move {
                    let result = market::desktop_history(&client, &request).await;
                    (request, result)
                });
            }
            SourceKind::OpenApi => {
                if !self
                    .market
                    .as_ref()
                    .is_some_and(|market| market.history.send(job.clone()).is_ok())
                {
                    return;
                }
            }
            SourceKind::Private => return,
        }
        self.history_in_flight.push(job);
    }

    fn cancel_history(&mut self) {
        self.desktop_history = JoinSet::new();
        self.history_in_flight.clear();
    }

    fn finish_history(&mut self, job: HistoryRequest, result: Result<Vec<Candle>>) {
        self.history_in_flight.retain(|pending| pending != &job);
        match result {
            Ok(candles) => {
                if !candles.is_empty()
                    && let Err(error) = self.cache.save(self.source, &job, &candles)
                {
                    log::warn!("writing candle cache failed: {error}");
                }
                self.publish_history(job, candles);
            }
            Err(error) => log::warn!("candlestick request failed: {error}"),
        }
    }

    fn publish_history(&self, job: HistoryRequest, candles: Vec<Candle>) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.publish(&[StoreEvent::CandleReplaced {
                symbol: job.symbol,
                period: job.period,
                candles: Arc::new(candles),
            }]);
        }
    }

    fn start_scan(&mut self) {
        if self.scan.is_some() {
            return;
        }
        let client = self.client.clone();
        let (output, updates) = mpsc::unbounded_channel();
        let task = tokio::spawn(async move {
            let result = match client.request_scan().await {
                Ok(challenge) => {
                    if output
                        .send(ScanUpdate::Ready(RenderedQr {
                            deadline: challenge.deadline,
                            png: challenge.png.clone(),
                        }))
                        .is_err()
                    {
                        return;
                    }
                    client.complete_scan(&challenge).await
                }
                Err(error) => Err(error),
            };
            let _ = output.send(ScanUpdate::Finished(result));
        });
        self.scan = Some((task, updates));
    }

    fn receive_scan(&mut self, update: Option<ScanUpdate>) {
        if let Some(ScanUpdate::Ready(qr)) = update {
            if let Ok(mut shared) = self.shared.lock() {
                shared.qr = Some(qr);
                if self.source == SourceKind::Private {
                    shared.set_session(SessionState::NeedsScan);
                }
            }
            return;
        }
        self.scan = None;
        if let Ok(mut shared) = self.shared.lock() {
            shared.qr = None;
        }
        match update {
            Some(ScanUpdate::Finished(Ok(credentials))) => {
                self.private_state = SessionState::LoggedIn {
                    nickname: credentials.nickname().to_owned(),
                };
                if self.source == SourceKind::Private {
                    self.market = None;
                    self.cancel_history();
                    self.start_market();
                    self.update_extras();
                    self.publish_session(self.private_state.clone());
                }
            }
            Some(ScanUpdate::Finished(Err(error))) => {
                log::warn!("scan login unavailable: {error}");
                if self.source == SourceKind::Private {
                    let state = match self.private_state {
                        SessionState::Expired if matches!(error, LbError::ScanExpired) => {
                            SessionState::NeedsScan
                        }
                        _ => self.private_state.clone(),
                    };
                    self.publish_session(state);
                }
            }
            _ => {}
        }
    }

    fn session_expired(&mut self) {
        self.market = None;
        self.cancel_history();
        self.stop_extras();
        match self.source {
            SourceKind::Private => {
                self.private_state = SessionState::Expired;
                self.publish_session(SessionState::Expired);
                self.start_scan();
            }
            SourceKind::OpenApi => self.publish_session(SessionState::Expired),
        }
    }

    fn publish_session(&self, state: SessionState) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.set_session(state);
        }
    }

    fn queue(&mut self, event: StoreEvent) {
        match event {
            StoreEvent::QuoteUpdated(quote) if self.symbols.contains(&quote.symbol) => {
                self.quotes.insert(quote.symbol.clone(), quote);
            }
            StoreEvent::DepthUpdated { symbol, depth } if self.symbols.contains(&symbol) => {
                self.depths.insert(symbol, depth);
            }
            StoreEvent::FlowUpdated(flow) => self.flow = Some(flow),
            StoreEvent::AlertsBatch(alerts) => self.alerts.extend(alerts),
            _ => {}
        }
    }

    fn flush(&mut self) {
        let mut events: Vec<_> = self
            .quotes
            .drain()
            .map(|(_, quote)| StoreEvent::QuoteUpdated(quote))
            .collect();
        events.extend(
            self.depths
                .drain()
                .map(|(symbol, depth)| StoreEvent::DepthUpdated { symbol, depth }),
        );
        if let Some(flow) = self.flow.take() {
            events.push(StoreEvent::FlowUpdated(flow));
        }
        if !self.alerts.is_empty() {
            events.push(StoreEvent::AlertsBatch(std::mem::take(&mut self.alerts)));
        }
        if !events.is_empty()
            && let Ok(mut shared) = self.shared.lock()
        {
            shared.publish(&events);
        }
    }
}

async fn receive<T>(receiver: Option<&mut mpsc::UnboundedReceiver<T>>) -> Option<T> {
    match receiver {
        Some(receiver) => receiver.recv().await,
        None => pending().await,
    }
}

/// WSS 订阅用的 counter_id。
///
/// 与 `market::desktop_counter_id` 保持**完全一致**：任何一处符号映射漂移
/// 都会表现为「订阅成功但报价永远不到」这种极难排查的空数据。
fn counter_id(symbol: &str) -> Option<String> {
    if symbol.starts_with("IX/") || symbol.starts_with("ST/") || symbol.starts_with("BK/") {
        return Some(symbol.to_owned());
    }
    if symbol.starts_with("US/") {
        return Some(format!("ST/{symbol}"));
    }
    let (ticker, market) = symbol.rsplit_once('.')?;
    Some(match market {
        "HK" => {
            // 与 desktop_counter_id 同步：00700 → 700
            let trimmed = ticker.trim_start_matches('0');
            let trimmed = if trimmed.is_empty() { ticker } else { trimmed };
            format!("ST/HK/{trimmed}")
        }
        "SH" | "SZ" | "SG" => format!("ST/{market}/{ticker}"),
        other if !other.is_empty() => format!("ST/{other}/{ticker}"),
        _ => format!("ST/US/{ticker}"),
    })
}

async fn poll_extras(client: LbClient, symbol: String, output: mpsc::UnboundedSender<StoreEvent>) {
    let mut next_flow = Instant::now();
    let mut next_alerts = next_flow;
    let mut seen = HashSet::new();
    loop {
        let next = next_flow.min(next_alerts);
        sleep_until(next).await;
        if next == next_flow {
            let delay = match client.flow_detail(&symbol).await {
                Ok(flow) => {
                    let delay = Duration::from_secs(flow.next_pull_secs.max(5));
                    if output.send(StoreEvent::FlowUpdated(flow)).is_err() {
                        return;
                    }
                    delay
                }
                Err(error) if error.terminal_session() => return,
                Err(error) => {
                    log::debug!("flow detail unavailable: {error}");
                    Duration::from_secs(60)
                }
            };
            next_flow = Instant::now() + delay.min(Duration::from_secs(86_400));
        } else {
            match client
                .change_list(&[("counter_id", &symbol)])
                .await
                .and_then(|response| decode_alerts(response.data))
            {
                Ok(alerts) => {
                    let mut old = std::mem::take(&mut seen);
                    let mut batch = Vec::new();
                    for (id, alert) in alerts {
                        let was_seen = old.remove(&id);
                        if seen.insert(id) && !was_seen {
                            batch.push(alert);
                        }
                    }
                    if !batch.is_empty() && output.send(StoreEvent::AlertsBatch(batch)).is_err() {
                        return;
                    }
                }
                Err(error) if error.terminal_session() => return,
                Err(error) => log::debug!("change alerts unavailable: {error}"),
            }
            next_alerts = Instant::now() + Duration::from_secs(60);
        }
    }
}
