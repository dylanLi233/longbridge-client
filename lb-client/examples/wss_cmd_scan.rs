//! WSS 命令空间扫描：对未知命令发送空body请求，看哪些有响应
//! 桌面端命令枚举名: Close Heartbeat Authenticate Reconnect SetMetaData
//!   QuerySubMarketQuote SubscribeQuote QuoteList QuoteDetail QuoteKline QuoteMinute
//!   QuoteDepth QuoteSample MinuteQuoteOptionDetail QuoteOptionDetail QuoteOptionList
//!   QuoteTrade QuoteWarrantDetail QuoteOrderBook PushSubMarketClear PushSubMarketTime
//!   PushPrice PushListPrice PushDepth PushBroker PushOptionPrice PushOptionListPrice
//!   PushTrade PushOrderBook PushOrderBookBrief SubmitOrder ReplaceOrder WithdrawOrder
//!   PushError PushNormal PushQuoteChange PushMarketTime
use lb_client::{Credentials, LbClient, QuoteSocket, Result};

const DEVICE_ID: &str = "D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251";

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    match run().await {
        Ok(true) => std::process::ExitCode::SUCCESS,
        _ => std::process::ExitCode::FAILURE,
    }
}

async fn run() -> Result<bool> {
    let bytes = std::fs::read(".assets-tmp/live-credentials.json")?;
    let credentials = Credentials::from_capture(&bytes)?;
    let client = LbClient::new(DEVICE_ID, Some(credentials))?;
    let (mut socket, _auth) = QuoteSocket::connect(&client).await?;

    let names = [
        "Close", "Heartbeat", "Authenticate", "Reconnect", "SetMetaData",
        "QuerySubMarketQuote", "SubscribeQuote", "QuoteList", "QuoteDetail", "QuoteKline",
        "QuoteMinute", "QuoteDepth", "QuoteSample", "MinuteQuoteOptionDetail",
        "QuoteOptionDetail", "QuoteOptionList", "QuoteTrade", "QuoteWarrantDetail",
        "QuoteOrderBook", "PushSubMarketClear", "PushSubMarketTime", "PushPrice",
        "PushListPrice", "PushDepth", "PushBroker", "PushOptionPrice", "PushOptionListPrice",
        "PushTrade", "PushOrderBook", "PushOrderBookBrief", "SubmitOrder", "ReplaceOrder",
        "WithdrawOrder", "PushError", "PushNormal", "PushQuoteChange", "PushMarketTime",
    ];
    println!("扫描 cmd=0..=64 (共{}个枚举名对齐):", names.len());
    println!("cmd  {:24} result", "name");
    let mut found = 0;
    for cmd in 0u8..=64 {
        let name = names.get(cmd as usize).copied().unwrap_or("?");
        // 空 body 探测：避免错误proto导致误导。QuoteKline等可能需要body，但空body也能区分超时/错误
        match socket.probe_command(cmd, vec![]).await {
            Ok(Some(body)) => {
                println!("{:3} {:24} → RESP {} 字节", cmd, name, body.len());
                found += 1;
            }
            Ok(None) => println!("{:3} {:24} → timeout", cmd, name),
            Err(e) => {
                let s = e.to_string();
                if s.contains("status") {
                    // 有响应但状态非0——说明命令存在
                    println!("{:3} {:24} → STATUS-RESP ({s})", cmd, name);
                    found += 1;
                } else {
                    println!("{:3} {:24} → {s}", cmd, name);
                }
            }
        }
    }
    println!("有响应的命令数: {found}");
    Ok(found > 0)
}
