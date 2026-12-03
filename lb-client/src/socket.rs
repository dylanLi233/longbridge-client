use std::{
    collections::VecDeque,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use futures_util::{SinkExt, StreamExt};
use prost::Message;
use tokio::{net::TcpStream, time::timeout};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message as WsMessage,
};

use crate::{
    Candle, LbClient, LbError, Period, Result,
    frame::{Frame, Kind},
    proto::{control, quote},
};
use quote::Command;

pub const PRIVATE_QUOTE_URL: &str = "wss://quote.lbkrs.com/?version=2&codec=1&platform=5";

const TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT_MS: u16 = 8000;
const MAX_PENDING_PUSHES: usize = 2048;
const CLOSE: u8 = 0;
const HEARTBEAT: u8 = 1;

pub struct QuoteSocket {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    sequence: u32,
    pending: VecDeque<PushFrame>,
}

pub struct PushFrame {
    pub command: u8,
    pub body: Vec<u8>,
}

impl PushFrame {
    pub fn quote(&self) -> Result<Option<quote::PushQuote>> {
        if self.command != Command::PushQuoteData as u8 {
            return Ok(None);
        }
        // 服务器会先广播市场摘要等非 PushQuote 负载，解码失败时返回 None 让调用方
        // 继续等下一条（实测 2026-11-25：600519.SH 的 PushQuote 在摘要帧之后到达）
        match quote::PushQuote::decode(self.body.as_slice()) {
            Ok(q) if !q.symbol.is_empty() && !q.last_done.is_empty() => Ok(Some(q)),
            _ => Ok(None),
        }
    }

    pub fn depth(&self) -> Result<Option<quote::PushDepth>> {
        if self.command != Command::PushDepthData as u8 {
            return Ok(None);
        }
        let depth = quote::PushDepth::decode(self.body.as_slice())?;
        if depth.symbol.is_empty() {
            return Err(LbError::Invalid("PushDepthData"));
        }
        Ok(Some(depth))
    }
}

fn decode_recent_trades(body: &[u8], symbol: &str) -> Result<Vec<quote::Trade>> {
    if body.is_empty() {
        return Ok(Vec::new());
    }
    let response = quote::SecurityTradeResponse::decode(body)?;
    if response.symbol.is_empty() || (response.symbol != symbol
        && crate::desktop_counter_id(&response.symbol) != crate::desktop_counter_id(symbol))
    {
        return Err(LbError::Invalid("trade response symbol"));
    }
    let mut trades = response.trades;
    if trades.iter().any(|trade| trade.timestamp <= 0 || trade.volume <= 0
        || !crate::market::decimal(&trade.price).is_ok_and(|price| price > 0.))
    {
        return Err(LbError::Invalid("trade response data"));
    }
    trades.sort_by_key(|trade| std::cmp::Reverse(trade.timestamp));
    Ok(trades)
}

#[cfg(test)]
mod trade_tests {
    use super::*;

    #[test]
    fn recent_trades_require_the_requested_symbol_and_preserve_empty_results() {
        let trade = |timestamp| quote::Trade {
            price: "12.450".into(), volume: 7, timestamp, ..Default::default()
        };
        let payload = |symbol: &str, trades| quote::SecurityTradeResponse {
            symbol: symbol.to_owned(), trades,
        }.encode_to_vec();
        let valid = payload("700.HK", vec![trade(1), trade(2)]);
        assert_eq!(decode_recent_trades(&valid, "00700.HK").unwrap(), vec![trade(2), trade(1)]);
        assert!(decode_recent_trades(&valid, "AAPL.US").is_err());
        assert!(decode_recent_trades(&[], "US/AAPL").unwrap().is_empty());
        assert!(decode_recent_trades(&payload("AAPL.US", vec![]), "AAPL.US").unwrap().is_empty());
        assert!(decode_recent_trades(&payload("AAPL.US", vec![trade(0)]), "AAPL.US").is_err());
    }
}

impl QuoteSocket {
    pub async fn connect(client: &LbClient) -> Result<(Self, control::DesktopAuthResponse)> {
        let otp = client.websocket_otp().await?;
        Self::connect_with_otp(PRIVATE_QUOTE_URL, otp).await
    }

    pub(crate) async fn connect_with_otp(
        url: &str,
        otp: String,
    ) -> Result<(Self, control::DesktopAuthResponse)> {
        let (socket, _) = timeout(TIMEOUT, connect_async(url))
            .await
            .map_err(|_| LbError::Timeout("connect"))??;
        let mut quote_socket = Self {
            socket,
            sequence: 0,
            pending: VecDeque::new(),
        };
        let auth = control::AuthRequest {
            token: otp,
            metadata: Default::default(),
        };
        let response = quote_socket.request(Command::Auth, &auth).await?;
        let auth = control::DesktopAuthResponse::decode(response.as_slice())?;
        if auth.session_id.is_empty() {
            return Err(LbError::Invalid("WebSocket session ID"));
        }
        Ok((quote_socket, auth))
    }

    pub async fn subscribe(&mut self, symbols: Vec<String>) -> Result<()> {
        if !symbols.is_empty() {
            let request = quote::SubscribeRequest {
                symbol: symbols,
                sub_type: subscription_types(),
                is_first_push: true,
            };
            // 实测（2026-11-25）：服务端对 Subscribe 不回 Response 帧，而是直接推
            // type=3 PushQuoteData（is_first_push=true）。等待配对响应会超时，
            // 因此这里 fire-and-forget，推送由 next_push() 消费。
            self.sequence = self.sequence.wrapping_add(1);
            let id = self.sequence;
            let packet = Frame::request(Command::Subscribe as u8, id, REQUEST_TIMEOUT_MS, &request.encode_to_vec())?;
            self.socket.send(WsMessage::Binary(packet.into())).await?;
        }
        Ok(())
    }

    pub async fn unsubscribe(&mut self, symbols: Vec<String>) -> Result<()> {
        if !symbols.is_empty() {
            let request = quote::UnsubscribeRequest {
                symbol: symbols,
                sub_type: subscription_types(),
                unsub_all: false,
            };
            self.request(Command::Unsubscribe, &request).await?;
        }
        Ok(())
    }

    pub async fn recent_trades(&mut self, symbol: &str, count: i32) -> Result<Vec<quote::Trade>> {
        let request = quote::SecurityTradeRequest { symbol: symbol.to_owned(), count };
        let body = self.request(Command::QueryTrade, &request).await?;
        decode_recent_trades(&body, symbol)
    }

    pub async fn candles(
        &mut self,
        symbol: &str,
        period: Period,
        count: i32,
    ) -> Result<Vec<Candle>> {
        let request = quote::SecurityCandlestickRequest {
            symbol: symbol.to_owned(),
            period: wire_period(period) as i32,
            count,
            adjust_type: quote::AdjustType::ForwardAdjust as i32,
            trade_session: 0,
        };
        let response = self.request(Command::QueryCandlestick, &request).await?;
        let response = quote::SecurityCandlestickResponse::decode(response.as_slice())?;
        if response.symbol != symbol {
            return Err(LbError::Invalid("candlestick response symbol"));
        }
        let mut candles = response
            .candlesticks
            .into_iter()
            .map(|candle| {
                Ok(Candle {
                    time: candle.timestamp,
                    open: crate::market::decimal(&candle.open)?,
                    high: crate::market::decimal(&candle.high)?,
                    low: crate::market::decimal(&candle.low)?,
                    close: crate::market::decimal(&candle.close)?,
                    volume: u64::try_from(candle.volume)
                        .map_err(|_| LbError::Invalid("candlestick volume"))?,
                    turnover: crate::market::decimal(&candle.turnover)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        candles.sort_by_key(|candle| candle.time);
        Ok(candles)
    }

    /// 美股 candle 查询：服务端对 US 标的回显的 symbol 与请求格式不一致
    /// （实测 `NVDA.US` 请求回显为其他形式），因此不做严格回显校验。
    /// 返回 (回显的原始 symbol, K线)。
    pub async fn candles_lenient(
        &mut self,
        symbol: &str,
        period: Period,
        count: i32,
    ) -> Result<(String, Vec<Candle>)> {
        let request = quote::SecurityCandlestickRequest {
            symbol: symbol.to_owned(),
            period: wire_period(period) as i32,
            count,
            adjust_type: quote::AdjustType::ForwardAdjust as i32,
            trade_session: 0,
        };
        let response = self.request(Command::QueryCandlestick, &request).await?;
        let response = quote::SecurityCandlestickResponse::decode(response.as_slice())?;
        let echo = response.symbol.clone();
        let mut candles = response
            .candlesticks
            .into_iter()
            .map(|candle| {
                Ok(Candle {
                    time: candle.timestamp,
                    open: crate::market::decimal(&candle.open)?,
                    high: crate::market::decimal(&candle.high)?,
                    low: crate::market::decimal(&candle.low)?,
                    close: crate::market::decimal(&candle.close)?,
                    volume: u64::try_from(candle.volume)
                        .map_err(|_| LbError::Invalid("candlestick volume"))?,
                    turnover: crate::market::decimal(&candle.turnover)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        candles.sort_by_key(|candle| candle.time);
        Ok((echo, candles))
    }

    /// 查询标的快照（静态信息+实时行情）。已实测支持 A股/港股，美股待验证。
    pub async fn snapshots(
        &mut self,
        symbols: Vec<String>,
    ) -> Result<Vec<(quote::SecurityQuote, String)>> {
        let request = quote::MultiSecurityRequest { symbol: symbols };
        let body = self
            .request(Command::QuerySecurityStaticInfo, &request)
            .await?;
        let static_info = quote::SecurityStaticInfoResponse::decode(body.as_slice())?;
        let mut names: std::collections::HashMap<_, _> = static_info
            .secu_static_info
            .into_iter()
            .map(|info| {
                let name = if info.name_cn.is_empty() {
                    info.name_en
                } else {
                    info.name_cn
                };
                (info.symbol, name)
            })
            .collect();

        let body = self.request(Command::QuerySecurityQuote, &request).await?;
        let quotes = quote::SecurityQuoteResponse::decode(body.as_slice())?;
        Ok(quotes
            .secu_quote
            .into_iter()
            .map(|quote| {
                let name = names.remove(&quote.symbol).unwrap_or_default();
                (quote, name)
            })
            .collect())
    }

    pub(crate) async fn heartbeat(&mut self) -> Result<()> {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
        self.request(
            Command::HeartBeat,
            &control::Heartbeat {
                timestamp,
                heartbeat_id: None,
            },
        )
        .await?;
        Ok(())
    }

    pub async fn next_push(&mut self) -> Result<PushFrame> {
        if let Some(push) = self.pending.pop_front() {
            return Ok(push);
        }
        loop {
            let packet = self.receive().await?;
            let frame = Frame::decode(&packet)?;
            if frame.kind == Kind::Push && !matches!(frame.command, HEARTBEAT | CLOSE) {
                return Ok(PushFrame {
                    command: frame.command,
                    body: frame.body.into_owned(),
                });
            }
            self.control(frame).await?;
        }
    }

    /// 底层 request 的公开封装，供探针/扩展命令使用
    pub async fn request_raw(
        &mut self,
        command: quote::Command,
        message: &impl prost::Message,
    ) -> Result<Vec<u8>> {
        self.request(command, message).await
    }

    /// 诊断探针：发送原始命令，区分"超时无响应"与"有响应"
    pub async fn probe_command(&mut self, command: u8, body: Vec<u8>) -> Result<Option<Vec<u8>>> {
        self.sequence = self.sequence.wrapping_add(1);
        let id = self.sequence;
        timeout(TIMEOUT, async {
            let packet = Frame::request(command, id, REQUEST_TIMEOUT_MS, &body)?;
            self.socket.send(WsMessage::Binary(packet.into())).await?;
            loop {
                let packet = self.receive().await?;
                let frame = Frame::decode(&packet)?;
                match frame.kind {
                    Kind::Response {
                        id: received,
                        status,
                    } if received == id => {
                        if status != 0 {
                            return Err(LbError::SocketStatus { command, status });
                        }
                        return Ok(Some(frame.body.into_owned()));
                    }
                    Kind::Push if frame.command != CLOSE && frame.command != HEARTBEAT => {
                        if self.pending.len() >= MAX_PENDING_PUSHES {
                            return Err(LbError::Frame("too many pending pushes"));
                        }
                        self.pending.push_back(PushFrame {
                            command: frame.command,
                            body: frame.body.into_owned(),
                        });
                    }
                    _ => self.control(frame).await?,
                }
            }
        })
        .await
        .map_err(|_| LbError::Timeout("probe"))?
    }

    async fn request(&mut self, command: Command, message: &impl Message) -> Result<Vec<u8>> {
        let command = command as u8;
        self.sequence = self.sequence.wrapping_add(1);
        let id = self.sequence;
        timeout(TIMEOUT, async {
            let packet = Frame::request(command, id, REQUEST_TIMEOUT_MS, &message.encode_to_vec())?;
            self.socket.send(WsMessage::Binary(packet.into())).await?;
            loop {
                let packet = self.receive().await?;
                let frame = Frame::decode(&packet)?;
                match frame.kind {
                    Kind::Response {
                        id: received,
                        status,
                    } if received == id => {
                        if frame.command != command {
                            return Err(LbError::Frame("response command differs from request"));
                        }
                        if status != 0 {
                            return Err(LbError::SocketStatus { command, status });
                        }
                        return Ok(frame.body.into_owned());
                    }
                    Kind::Push if frame.command != CLOSE && frame.command != HEARTBEAT => {
                        if self.pending.len() >= MAX_PENDING_PUSHES {
                            return Err(LbError::Frame("too many pending pushes"));
                        }
                        self.pending.push_back(PushFrame {
                            command: frame.command,
                            body: frame.body.into_owned(),
                        });
                    }
                    _ => self.control(frame).await?,
                }
            }
        })
        .await
        .map_err(|_| LbError::Timeout("request"))?
    }

    async fn receive(&mut self) -> Result<tokio_tungstenite::tungstenite::Bytes> {
        loop {
            match self.socket.next().await.ok_or(LbError::Closed)?? {
                WsMessage::Binary(packet) => return Ok(packet),
                WsMessage::Close(_) => return Err(LbError::Closed),
                WsMessage::Ping(_) => self.socket.flush().await?,
                _ => {}
            }
        }
    }

    async fn control(&mut self, frame: Frame<'_>) -> Result<()> {
        match (frame.kind, frame.command) {
            (Kind::Push | Kind::Request { .. }, CLOSE) => return Err(LbError::Closed),
            (Kind::Request { id }, HEARTBEAT) => {
                let packet = Frame::response(HEARTBEAT, id, &frame.body)?;
                self.socket.send(WsMessage::Binary(packet.into())).await?;
            }
            _ => {}
        }
        Ok(())
    }
}

fn subscription_types() -> Vec<i32> {
    vec![quote::SubType::Quote as i32, quote::SubType::Depth as i32]
}

pub(crate) fn wire_period(period: Period) -> quote::Period {
    match period {
        Period::Min1 => quote::Period::OneMinute,
        Period::Min5 => quote::Period::FiveMinute,
        Period::Min15 => quote::Period::FifteenMinute,
        Period::Min30 => quote::Period::ThirtyMinute,
        Period::Min60 => quote::Period::SixtyMinute,
        Period::Day => quote::Period::Day,
        Period::Week => quote::Period::Week,
        Period::Month => quote::Period::Month,
    }
}
