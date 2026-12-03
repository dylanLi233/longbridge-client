//! 美股快照验证：用公开 snapshots 接口测 A股/美股的 symbol 支持
use lb_client::{Credentials, LbClient, QuoteSocket, Result};

const DEVICE_ID: &str = "D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251";

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    match run().await {
        Ok(true) => std::process::ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("RESULT: 无有效快照");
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

    let mut any_pass = false;
    for (label, symbols) in [
        ("A股对照", vec!["600519.SH"]),
        ("美股单查", vec!["NVDA.US"]),
        ("美股counter", vec!["ST/US/NVDA"]),
        ("美股混查", vec!["AAPL.US", "TSLA.US", "600519.SH"]),
    ] {
        let owned: Vec<String> = symbols.iter().map(|s| s.to_string()).collect();
        match socket.snapshots(owned).await {
            Ok(quotes) => {
                for (q, name) in &quotes {
                    println!(
                        "PASS [{label}] {}({}) last_done={} prev_close={}",
                        q.symbol, name, q.last_done, q.prev_close
                    );
                    any_pass = true;
                }
                if quotes.is_empty() {
                    println!("  [{label}] {:?} → 空响应", symbols);
                }
            }
            Err(e) => println!("  [{label}] {:?} → {e}", symbols),
        }
    }
    Ok(any_pass)
}
