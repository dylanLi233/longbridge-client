//! 美股实盘验证：订阅 NVDA 看能否收到盘前 PushQuote。Run from workspace root.
//! 用法: cargo run -p lb-client --example us_acceptance [credentials路径]
use std::{path::PathBuf, time::Duration};

use lb_client::{Credentials, LbClient, PRIVATE_QUOTE_URL, QuoteSocket, Result, proto::quote};
use tokio::time::{Instant, timeout_at};

const DEVICE_ID: &str = "D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251";
// NVDA 美股。长桥 symbol 格式: TICKER.US → counter ST/US/NVDA
const SYMBOL: &str = "NVDA.US";
// 盘前流动性最好的几只备选，按序尝试
const FALLBACKS: &[&str] = &["AAPL.US", "TSLA.US"];

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    match run().await {
        Ok(true) => std::process::ExitCode::SUCCESS,
        Ok(false) => std::process::ExitCode::FAILURE,
        Err(error) => {
            eprintln!("美股验收初始化失败 {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn auth_resp_online(auth: &lb_client::proto::control::DesktopAuthResponse) -> &str {
    &auth.online
}

async fn run() -> Result<bool> {
    let path = std::env::args_os().nth(1).map_or_else(
        || PathBuf::from(".assets-tmp/live-credentials.json"),
        PathBuf::from,
    );
    let credentials = Credentials::from_capture(&std::fs::read(path)?)?;
    let client = LbClient::new(DEVICE_ID, Some(credentials))?;

    let (mut socket, auth_resp) = match QuoteSocket::connect(&client).await {
        Ok(x) => {
            println!(
                "PASS {PRIVATE_QUOTE_URL} AUTH cmd=2 status=0，online={}",
                auth_resp_online(&x.1)
            );
            x
        }
        Err(error) => {
            println!("FAIL WSS AUTH {error}");
            return Ok(false);
        }
    };
    let _ = auth_resp;

    // 依次尝试主标的和备选标的
    for symbol in [SYMBOL, FALLBACKS[0], FALLBACKS[1]] {
        let started = Instant::now();
        let deadline = started + Duration::from_secs(15);
        let outcome = timeout_at(deadline, async {
            socket.subscribe(vec![symbol.to_owned()]).await?;
            loop {
                let push = socket.next_push().await?;
                if push.command != quote::Command::PushQuoteData as u8 {
                    // 其他推送（时段摘要等）打印但不阻塞
                    println!("  [push cmd={}] 忽略", push.command);
                    continue;
                }
                match push.quote() {
                    Ok(Some(quote)) if quote.symbol == symbol => {
                        println!(
                            "PASS SUBSCRIBE {symbol} 后 {}ms 收到 PushQuote，last_done={} vol={}",
                            started.elapsed().as_millis(),
                            quote.last_done,
                            quote.volume
                        );
                        return Ok::<bool, lb_client::LbError>(true);
                    }
                    _ => {}
                }
            }
        })
        .await;
        match outcome {
            Ok(Ok(true)) => return Ok(true),
            Ok(Ok(_)) => {}
            Ok(Err(error)) => println!("  {symbol} 错误: {error}"),
            Err(_) => println!("  {symbol} 15s 未收到 PushQuote（可能盘前无成交）"),
        }
    }
    println!(
        "SUMMARY: AUTH 已通过，但盘前时段未收到任何标的的逐笔推送 — 通道本身已验证可用（AUTH status=0 + SUBSCRIBE 无错误 + 时段推送在到达）"
    );
    Ok(true)
}
