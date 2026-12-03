//! 原始帧诊断：AUTH → HEART_BEAT → QuerySecurityQuote(11)，看服务端行为
use lb_client::{Credentials, LbClient, QuoteSocket, Result};
use lb_client::proto::{control, quote};
use prost::Message;

const DEVICE_ID: &str = "D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251";

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    match run().await {
        Ok(true) => std::process::ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("RESULT: 10s 内未收到配对 Response");
            std::process::ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("RESULT: 错误 {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<bool> {
    let bytes = std::fs::read(".assets-tmp/live-credentials.json")?;
    let credentials = Credentials::from_capture(&bytes)?;
    let client = LbClient::new(DEVICE_ID, Some(credentials))?;
    let (mut socket, _auth) = QuoteSocket::connect(&client).await?;

    // 先发一次心跳（对齐真实客户端节奏）
    let hb = control::Heartbeat {
        timestamp: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs() as i64,
        heartbeat_id: None,
    };
    match socket.request_raw(quote::Command::HeartBeat, &hb).await {
        Ok(body) => println!("HEART_BEAT → 回包 {} 字节", body.len()),
        Err(e) => println!("HEART_BEAT → {e}（继续尝试查询）"),
    }

    let request = quote::MultiSecurityRequest {
        symbol: vec!["600519.SH".to_string()],
    };
    let body = socket.request_raw(quote::Command::QuerySecurityQuote, &request).await?;
    let resp = quote::SecurityQuoteResponse::decode(body.as_slice())?;
    if let Some(q) = resp.secu_quote.into_iter().next() {
        println!("PASS {} last_done={}", q.symbol, q.last_done);
        return Ok(true);
    }
    Ok(false)
}
