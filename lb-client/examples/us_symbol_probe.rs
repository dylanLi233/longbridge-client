//! 美股 symbol 格式探针：遍历所有候选格式，看服务端对 US 标的的回显
use lb_client::{Credentials, LbClient, QuoteSocket, Result};
use lb_contract::Period;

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

    let candidates = ["NVDA.US", "ST/US/NVDA", "US.NVDA", "NVDA"];
    let mut any_data = false;
    for candidate in candidates {
        // 日K：盘后也有历史数据，适合验证
        match socket.candles_lenient(candidate, Period::Day, 5).await {
            Ok((echo, candles)) => {
                println!("请求={candidate:?} → 回显={echo:?}，日K {} 条", candles.len());
                if !candles.is_empty() {
                    any_data = true;
                    if let Some(last) = candles.last() {
                        println!("  └─ 最新日K close={} vol={}", last.close, last.volume);
                    }
                }
            }
            Err(e) => println!("请求={candidate:?} → 错误 {e}"),
        }
    }
    // 对照：A股日K
    match socket.candles_lenient("600519.SH", Period::Day, 5).await {
        Ok((echo, candles)) => {
            println!("对照 600519.SH → 回显={echo:?}，日K {} 条", candles.len());
            if let Some(last) = candles.last() {
                println!("  └─ 最新日K close={} vol={}", last.close, last.volume);
            }
        }
        Err(e) => println!("对照 600519.SH → 错误 {e}"),
    }
    Ok(any_data)
}
