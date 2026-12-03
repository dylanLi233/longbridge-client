//! 命令逐个探活：AUTH 后对每个业务命令发探测请求，看哪些命令有响应
//! 目的：确认是"特定命令被服务端忽略"还是"AUTH 后所有业务查询都被忽略"
use lb_client::{Credentials, LbClient, QuoteSocket, Result};
use lb_client::proto::{control, quote};
use prost::Message;

const DEVICE_ID: &str = "D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251";

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    match run().await {
        Ok(true) => std::process::ExitCode::SUCCESS,
        _ => std::process::ExitCode::FAILURE,
    }
}

async fn probe(socket: &mut QuoteSocket, cmd: quote::Command, name: &str, body: Vec<u8>) {
    // 用底层帧直接发，避免 request() 的超时包装吞掉行为差异
    let result = socket.probe_command(cmd as u8, body).await;
    match result {
        Ok(Some(resp)) => println!("cmd={:3} {:30} → 有响应 {} 字节", cmd as u8, name, resp.len()),
        Ok(None) => println!("cmd={:3} {:30} → 超时无响应", cmd as u8, name),
        Err(e) => println!("cmd={:3} {:30} → 错误 {e}", cmd as u8, name),
    }
}

async fn run() -> Result<bool> {
    let bytes = std::fs::read(".assets-tmp/live-credentials.json")?;
    let credentials = Credentials::from_capture(&bytes)?;
    let client = LbClient::new(DEVICE_ID, Some(credentials))?;
    let (mut socket, _auth) = QuoteSocket::connect(&client).await?;

    // 1. 心跳
    let hb = control::Heartbeat {
        timestamp: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs() as i64,
        heartbeat_id: None,
    };
    probe(&mut socket, quote::Command::HeartBeat, "HEART_BEAT", hb.encode_to_vec()).await;

    // 2. 用户行情权限
    let profile = quote::UserQuoteProfileRequest {
        language: "zh-CN".to_string(),
    };
    probe(&mut socket, quote::Command::QueryUserQuoteProfile, "QueryUserQuoteProfile", profile.encode_to_vec()).await;

    // 3. 已订阅列表
    let sub = quote::SubscriptionRequest {};
    probe(&mut socket, quote::Command::Subscription, "Subscription(已订阅)", sub.encode_to_vec()).await;

    // 4. 交易日
    let trade_day = quote::MarketTradeDayRequest {
        market: "US".to_string(),
        beg_day: "2026-11-25".to_string(),
        end_day: "2026-11-26".to_string(),
    };
    probe(&mut socket, quote::Command::QueryMarketTradeDay, "QueryMarketTradeDay", trade_day.encode_to_vec()).await;

    // 5. 静态信息（A股对照）
    let static_req = quote::MultiSecurityRequest {
        symbol: vec!["600519.SH".to_string()],
    };
    probe(&mut socket, quote::Command::QuerySecurityStaticInfo, "QuerySecurityStaticInfo", static_req.encode_to_vec()).await;

    // 6. 实时行情（A股对照）
    probe(&mut socket, quote::Command::QuerySecurityQuote, "QuerySecurityQuote", static_req.encode_to_vec()).await;

    // 7. K线（A股对照）——打印原始hex+完整解码
    let candle = quote::SecurityCandlestickRequest {
        symbol: "600519.SH".to_string(),
        period: quote::Period::Day as i32,
        count: 5,
        adjust_type: quote::AdjustType::ForwardAdjust as i32,
        trade_session: 0,
    };
    if let Ok(Some(body)) = socket.probe_command(quote::Command::QueryCandlestick as u8, candle.encode_to_vec()).await {
        println!("candle raw hex: {}", body.iter().map(|b| format!("{b:02x}")).collect::<String>());
        match quote::SecurityCandlestickResponse::decode(body.as_slice()) {
            Ok(resp) => {
                println!("decoded symbol={:?} candlesticks={}", resp.symbol, resp.candlesticks.len());
                for c in &resp.candlesticks {
                    println!("  close={} open={} ts={}", c.close, c.open, c.timestamp);
                }
            }
            Err(e) => println!("decode as SecurityCandlestickResponse FAIL: {e}"),
        }
    }

    // 8. 美股 NVDA 日K
    let candle_us = quote::SecurityCandlestickRequest {
        symbol: "NVDA.US".to_string(),
        period: quote::Period::Day as i32,
        count: 5,
        adjust_type: quote::AdjustType::ForwardAdjust as i32,
        trade_session: 0,
    };
    if let Ok(Some(body)) = socket.probe_command(quote::Command::QueryCandlestick as u8, candle_us.encode_to_vec()).await {
        println!("NVDA raw hex: {}", body.iter().map(|b| format!("{b:02x}")).collect::<String>());
        match quote::SecurityCandlestickResponse::decode(body.as_slice()) {
            Ok(resp) => {
                println!("NVDA decoded symbol={:?} candlesticks={}", resp.symbol, resp.candlesticks.len());
                for c in &resp.candlesticks {
                    println!("  close={} open={} ts={}", c.close, c.open, c.timestamp);
                }
            }
            Err(e) => println!("NVDA decode FAIL: {e}"),
        }
    }

    Ok(true)
}
