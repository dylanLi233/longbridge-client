use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
    time::Duration,
};

use rust_decimal::Decimal;
use tokio::{
    sync::{mpsc, watch},
    task::JoinSet,
    time::{self, Instant, MissedTickBehavior},
};

use crate::{
    Candle, Depth, LbClient, LbError, Period, PriceLevel, PushFrame, Quote, QuoteSocket, Result,
    StoreEvent, proto::quote,
};

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(20);
const HISTORY_COUNT: i32 = 300;

#[derive(Clone)]
pub(crate) enum MarketSource {
    Private(LbClient),
    OpenApi(crate::rest::OpenApi),
}

impl MarketSource {
    async fn connect(&self) -> Result<QuoteSocket> {
        let (socket, _) = match self {
            Self::Private(client) => QuoteSocket::connect(client).await?,
            Self::OpenApi(client) => client.connect().await?,
        };
        Ok(socket)
    }

    async fn heartbeat(&self, socket: &mut QuoteSocket) -> Result<()> {
        if let Self::Private(client) = self {
            client.valid_credentials().await?;
        }
        socket.heartbeat().await
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HistoryRequest {
    pub symbol: String,
    pub period: Period,
}

pub(crate) enum MarketUpdate {
    Push(StoreEvent),
    History(HistoryRequest, Result<Vec<Candle>>),
    SessionExpired,
}

pub(crate) async fn run(
    source: MarketSource,
    mut desired: watch::Receiver<BTreeSet<String>>,
    mut history: mpsc::UnboundedReceiver<HistoryRequest>,
    output: mpsc::UnboundedSender<MarketUpdate>,
) {
    let mut retry_at = Instant::now();
    let mut retry_delay = Duration::from_secs(1);
    loop {
        let mut first_history = None;
        while desired.borrow().is_empty() {
            tokio::select! {
                changed = desired.changed() => {
                    if changed.is_err() { return; }
                }
                job = history.recv() => {
                    let Some(job) = job else { return; };
                    first_history = Some(job);
                    break;
                }
            }
        }
        time::sleep_until(retry_at).await;
        if first_history.is_none() && desired.borrow().is_empty() {
            continue;
        }

        let result = match source.connect().await {
            Ok(mut socket) => {
                retry_delay = Duration::from_secs(1);
                if let Some(job) = first_history {
                    deliver_socket_history(&mut socket, job, &output).await;
                }
                serve(&source, &mut socket, &mut desired, &mut history, &output).await
            }
            Err(error) => {
                if let Some(job) = first_history {
                    let _ = output.send(MarketUpdate::History(job, Err(LbError::Closed)));
                }
                Err(error)
            }
        };
        match result {
            Ok(()) => return,
            Err(error) if error.terminal_session() || error.auth_rejected() => {
                log::warn!("quote session expired: {error}");
                let _ = output.send(MarketUpdate::SessionExpired);
                return;
            }
            Err(error) => {
                log::warn!("quote connection interrupted: {error}");
                retry_at = Instant::now() + retry_delay;
                retry_delay = (retry_delay * 2).min(Duration::from_secs(30));
            }
        }
    }
}

async fn serve(
    source: &MarketSource,
    socket: &mut QuoteSocket,
    desired: &mut watch::Receiver<BTreeSet<String>>,
    history: &mut mpsc::UnboundedReceiver<HistoryRequest>,
    output: &mpsc::UnboundedSender<MarketUpdate>,
) -> Result<()> {
    let mut active = BTreeSet::new();
    let mut quotes = HashMap::new();
    let mut desktop_snapshots = JoinSet::new();
    let mut heartbeat = time::interval_at(Instant::now() + HEARTBEAT_INTERVAL, HEARTBEAT_INTERVAL);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let target = desired.borrow_and_update().clone();
        if active != target {
            socket
                .unsubscribe(active.difference(&target).cloned().collect())
                .await?;
            quotes.retain(|symbol, _| target.contains(symbol));
            let added: Vec<_> = target.difference(&active).cloned().collect();
            socket.subscribe(added.clone()).await?;
            if let MarketSource::Private(client) = source {
                // Desktop snapshots use REST. Waiting for private WSS query responses
                // blocks the push loop when the server only supports subscription pushes.
                for symbol in added {
                    let client = client.clone();
                    desktop_snapshots.spawn(async move {
                        let quote = desktop_snapshot(&client, &symbol).await;
                        (symbol, quote)
                    });
                }
            } else if !added.is_empty() {
                match socket.snapshots(added).await {
                    Ok(snapshots) => {
                        for (snapshot, name) in snapshots {
                            if !target.contains(&snapshot.symbol) {
                                continue;
                            }
                            match snapshot_quote(snapshot, name) {
                                Ok(quote) => {
                                    quotes.insert(
                                        quote.symbol.clone(),
                                        LatestQuote {
                                            quote: quote.clone(),
                                            sequence: None,
                                        },
                                    );
                                    let _ = output
                                        .send(MarketUpdate::Push(StoreEvent::QuoteUpdated(quote)));
                                }
                                Err(error) => log::debug!("invalid quote snapshot: {error}"),
                            }
                        }
                    }
                    Err(
                        error @ (LbError::SocketStatus { .. }
                        | LbError::Protobuf(_)
                        | LbError::Timeout(_)),
                    ) => {
                        log::debug!("quote snapshots unavailable: {error}")
                    }
                    Err(error) => return Err(error),
                }
            }
            active = target;
        }

        tokio::select! {
            changed = desired.changed() => {
                if changed.is_err() { return Ok(()); }
            }
            job = history.recv() => {
                let Some(job) = job else { return Ok(()); };
                deliver_socket_history(socket, job, output).await;
            }
            result = desktop_snapshots.join_next(), if !desktop_snapshots.is_empty() => {
                match result {
                    Some(Ok((symbol, Ok(quote)))) if active.contains(&symbol) => {
                        publish_desktop_snapshot(quote, &mut quotes, output);
                    }
                    Some(Ok((symbol, Err(error)))) => {
                        log::debug!("desktop quote snapshot unavailable for {symbol}: {error}");
                    }
                    _ => {}
                }
            }
            _ = heartbeat.tick() => source.heartbeat(socket).await?,
            push = socket.next_push() => {
                let push = push?;
                match push_event(&push, &active, &mut quotes) {
                    Ok(Some(event)) => { let _ = output.send(MarketUpdate::Push(event)); }
                    Ok(None) => {}
                    Err(error) => log::debug!("discarded invalid quote push cmd={}: {error}", push.command),
                }
            }
        }
    }
}

async fn desktop_snapshot(client: &LbClient, symbol: &str) -> Result<Quote> {
    let detail = client.stock_detail(&desktop_counter_id(symbol)).await?;
    if decimal(&detail.last_done)? <= 0.0 {
        return Err(LbError::Invalid("stock detail last price"));
    }
    let mut quote = Quote {
        symbol: symbol.to_owned(),
        name: detail.name,
        last_done: detail.last_done,
        prev_close: detail.prev_close,
        open: detail.open,
        high: detail.high,
        low: detail.low,
        volume: detail.volume,
        turnover: detail.turnover.as_deref().map(decimal).transpose()?.unwrap_or_default(),
        timestamp: detail.timestamp,
        trade_status: detail.trade_status,
        ..Quote::default()
    };
    set_change(&mut quote);
    Ok(quote)
}

fn publish_desktop_snapshot(
    mut snapshot: Quote,
    quotes: &mut HashMap<String, LatestQuote>,
    output: &mpsc::UnboundedSender<MarketUpdate>,
) {
    let mut sequence = None;
    if let Some(current) = quotes.get(&snapshot.symbol)
        && current.quote.timestamp >= snapshot.timestamp
    {
        let mut live = current.quote.clone();
        if live.name.is_empty() {
            live.name = snapshot.name;
        }
        if live.prev_close.is_empty() {
            live.prev_close = snapshot.prev_close;
            set_change(&mut live);
        }
        snapshot = live;
        sequence = current.sequence;
    }
    quotes.insert(
        snapshot.symbol.clone(),
        LatestQuote {
            quote: snapshot.clone(),
            sequence,
        },
    );
    let _ = output.send(MarketUpdate::Push(StoreEvent::QuoteUpdated(snapshot)));
}

async fn deliver_socket_history(
    socket: &mut QuoteSocket,
    job: HistoryRequest,
    output: &mpsc::UnboundedSender<MarketUpdate>,
) {
    let result = socket.candles(&job.symbol, job.period, HISTORY_COUNT).await;
    let _ = output.send(MarketUpdate::History(job, result));
}

pub(crate) async fn desktop_history(
    client: &LbClient,
    job: &HistoryRequest,
) -> Result<Vec<Candle>> {
    client
        .history_candles(&job.symbol, job.period, HISTORY_COUNT as u32)
        .await
}

impl LbClient {
    /// Fetch desktop history without changing the chart's active symbol or period.
    pub async fn history_candles(
        &self,
        symbol: &str,
        period: Period,
        count: u32,
    ) -> Result<Vec<Candle>> {
        let counter = desktop_counter_id(symbol);
        let response = self
            .klines_proto(&counter, wire_period_line_type(period), count, 0, 0, 1)
            .await?;
        let mut candles = response
            .klines
            .into_iter()
            .map(|k| Candle {
                time: k.timestamp,
                open: decimal(&k.open).unwrap_or(0.0),
                high: decimal(&k.high).unwrap_or(0.0),
                low: decimal(&k.low).unwrap_or(0.0),
                close: decimal(&k.close).unwrap_or(0.0),
                volume: u64::try_from(k.volume).unwrap_or(0),
                turnover: decimal(&k.turnover).unwrap_or(0.0),
            })
            .collect::<Vec<_>>();
        candles.sort_by_key(|candle| candle.time);
        Ok(candles)
    }
}

/// UI symbol → gateway counter。港股 3 位无前导零（00700→700，0700→700 保留真实位数）
///
/// 兜底分支**不能**默认落到 US —— 那样 `D05.SG` 这类没显式列出的市场会被
/// 静默错配成美股（`ST/US/D05`），表现为「标的查不到、报价一直空」。
pub fn desktop_counter_id(symbol: &str) -> String {
    if symbol.starts_with("IX/") || symbol.starts_with("ST/") || symbol.starts_with("BK/") {
        return symbol.to_owned();
    }
    if symbol.starts_with("US/") {
        return format!("ST/{symbol}");
    }
    let (ticker, market) = symbol
        .rsplit_once('.')
        .unwrap_or((symbol, ""));
    match market {
        "HK" => {
            // 00700 → 700；前导零剥离但保留至少1位
            let trimmed = ticker.trim_start_matches('0');
            let trimmed = if trimmed.is_empty() { ticker } else { trimmed };
            format!("ST/HK/{trimmed}")
        }
        "SH" | "SZ" | "SG" => {
            // A股/新加坡代码保留前导零（600519/000001/D05 原样）
            format!("ST/{market}/{ticker}")
        }
        // 未知后缀按原样拼市场段，不猜成美股
        other if !other.is_empty() => format!("ST/{other}/{ticker}"),
        _ => format!("ST/US/{ticker}"),
    }
}

/// Period → gateway line_type（与官方 Period 枚举一致）
fn wire_period_line_type(period: Period) -> u32 {
    match period {
        Period::Min1 => 1,
        Period::Min5 => 5,
        Period::Min15 => 15,
        Period::Min30 => 30,
        Period::Min60 => 60,
        Period::Day => 1000,
        Period::Week => 2000,
        Period::Month => 3000,
    }
}

struct LatestQuote {
    quote: Quote,
    sequence: Option<i64>,
}

fn push_event(
    push: &PushFrame,
    active: &BTreeSet<String>,
    quotes: &mut HashMap<String, LatestQuote>,
) -> Result<Option<StoreEvent>> {
    if let Some(push) = push.quote()? {
        if !active.contains(&push.symbol) {
            return Ok(None);
        }
        let previous = quotes.get(&push.symbol);
        if let Some(previous) = previous
            && (push.timestamp < previous.quote.timestamp
                || (push.timestamp == previous.quote.timestamp
                    && previous
                        .sequence
                        .is_some_and(|sequence| push.sequence < sequence)))
        {
            return Ok(None);
        }
        let sequence = push.sequence;
        let quote = push_quote(push, previous.map(|previous| &previous.quote))?;
        quotes.insert(
            quote.symbol.clone(),
            LatestQuote {
                quote: quote.clone(),
                sequence: Some(sequence),
            },
        );
        return Ok(Some(StoreEvent::QuoteUpdated(quote)));
    }
    if let Some(push) = push.depth()?
        && active.contains(&push.symbol)
    {
        let depth = Depth {
            bids: depth_levels(push.bid, true)?,
            asks: depth_levels(push.ask, false)?,
        };
        return Ok(Some(StoreEvent::DepthUpdated {
            symbol: push.symbol,
            depth: Arc::new(depth),
        }));
    }
    Ok(None)
}

fn push_quote(push: quote::PushQuote, previous: Option<&Quote>) -> Result<Quote> {
    let mut quote = previous.cloned().unwrap_or_default();
    quote.symbol = push.symbol;
    quote.last_done = push.last_done;
    quote.open = push.open;
    quote.high = push.high;
    quote.low = push.low;
    quote.timestamp = push.timestamp;
    quote.volume = u64::try_from(push.volume).map_err(|_| LbError::Invalid("quote volume"))?;
    quote.turnover = decimal(&push.turnover)?;
    quote.trade_status =
        u32::try_from(push.trade_status).map_err(|_| LbError::Invalid("trade status"))?;
    set_change(&mut quote);
    Ok(quote)
}

fn snapshot_quote(wire: quote::SecurityQuote, name: String) -> Result<Quote> {
    let mut quote = Quote {
        symbol: wire.symbol,
        name,
        last_done: wire.last_done,
        prev_close: wire.prev_close,
        open: wire.open,
        high: wire.high,
        low: wire.low,
        timestamp: wire.timestamp,
        volume: u64::try_from(wire.volume).map_err(|_| LbError::Invalid("quote volume"))?,
        turnover: decimal(&wire.turnover)?,
        trade_status: u32::try_from(wire.trade_status)
            .map_err(|_| LbError::Invalid("trade status"))?,
        change: String::new(),
        change_percent: String::new(),
    };
    set_change(&mut quote);
    Ok(quote)
}

fn set_change(quote: &mut Quote) {
    let close = quote.prev_close.parse::<Decimal>().ok();
    let price = quote.last_done.parse::<Decimal>().ok();
    let change = price
        .zip(close)
        .and_then(|(price, close)| price.checked_sub(close));
    let percent = change
        .zip(close)
        .and_then(|(change, close)| change.checked_div(close));
    quote.change = change.map_or_else(String::new, |value| value.to_string());
    quote.change_percent = percent.map_or_else(String::new, |value| value.normalize().to_string());
}

fn depth_levels(levels: Vec<quote::Depth>, descending: bool) -> Result<Vec<PriceLevel>> {
    let mut levels = levels
        .into_iter()
        .filter(|level| !level.price.is_empty())
        .map(|level| {
            let price = level
                .price
                .parse::<Decimal>()
                .map_err(|_| LbError::Invalid("depth price"))?;
            Ok((
                price,
                PriceLevel {
                    price: level.price,
                    volume: level.volume,
                },
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    levels.sort_by(|(left, _), (right, _)| {
        if descending {
            right.cmp(left)
        } else {
            left.cmp(right)
        }
    });
    Ok(levels.into_iter().map(|(_, level)| level).collect())
}

pub(crate) fn decimal(value: &str) -> Result<f64> {
    let parsed = value
        .parse::<f64>()
        .map_err(|_| LbError::Invalid("decimal market data"))?;
    if parsed.is_finite() {
        Ok(parsed)
    } else {
        Err(LbError::Invalid("decimal market data"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_uses_the_desktop_counter_for_us_symbols() {
        for symbol in ["US/AAPL", "AAPL.US", "ST/US/AAPL"] {
            assert_eq!(desktop_counter_id(symbol), "ST/US/AAPL");
        }
    }

    /// SG 必须映射到 `ST/SG/`，不能落进兜底分支被当成美股。
    /// 实测 `ST/US/D05` 查不到任何数据，报价会永远为空且不报错。
    #[test]
    fn singapore_symbols_are_not_misread_as_us() {
        assert_eq!(desktop_counter_id("D05.SG"), "ST/SG/D05");
        assert_eq!(desktop_counter_id("O39.SG"), "ST/SG/O39");
        assert_eq!(desktop_counter_id("ST/SG/U11"), "ST/SG/U11");
        for symbol in ["D05.SG", "O39.SG"] {
            assert!(
                !desktop_counter_id(symbol).starts_with("ST/US/"),
                "{symbol} 被错配成美股"
            );
        }
    }

    /// 沪深保留前导零，港股剥离前导零 —— 两个市场的规则相反，别搅在一起。
    #[test]
    fn cn_keeps_leading_zeros_while_hk_strips_them() {
        assert_eq!(desktop_counter_id("000858.SZ"), "ST/SZ/000858");
        assert_eq!(desktop_counter_id("600519.SH"), "ST/SH/600519");
        assert_eq!(desktop_counter_id("00700.HK"), "ST/HK/700");
        assert_eq!(desktop_counter_id("0700.HK"), "ST/HK/700");
    }

    #[test]
    fn desktop_snapshot_supplies_previous_close_without_replacing_live_price() {
        let (output, _events) = mpsc::unbounded_channel();
        let symbol = "US/AAPL".to_owned();
        let mut quotes = HashMap::from([(
            symbol.clone(),
            LatestQuote {
                quote: Quote {
                    symbol: symbol.clone(),
                    last_done: "102".to_owned(),
                    timestamp: 2,
                    ..Quote::default()
                },
                sequence: Some(6),
            },
        )]);

        publish_desktop_snapshot(
            Quote {
                symbol: symbol.clone(),
                name: "Apple".to_owned(),
                last_done: "101".to_owned(),
                prev_close: "100".to_owned(),
                timestamp: 1,
                ..Quote::default()
            },
            &mut quotes,
            &output,
        );

        let latest = &quotes[&symbol];
        assert_eq!(latest.quote.name, "Apple");
        assert_eq!(latest.quote.last_done, "102");
        assert_eq!(latest.quote.change_percent, "0.02");
        assert_eq!(latest.sequence, Some(6));
    }
}
