//! Live checks for CONTRACT.md. Run from the workspace root.
use std::{path::PathBuf, time::Duration};

use lb_client::{
    Credentials, LbClient, LbError, PRIVATE_QUOTE_URL, QuoteSocket, Result, proto::quote,
};
use tokio::time::{Instant, timeout_at};

const DEVICE_ID: &str = "D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251";
const SYMBOL: &str = "600519.SH";
const COUNTER: &str = "ST/SH/600519";

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    match run().await {
        Ok(true) => std::process::ExitCode::SUCCESS,
        Ok(false) => std::process::ExitCode::FAILURE,
        Err(error) => {
            eprintln!("验收初始化失败 {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<bool> {
    let path = std::env::args_os().nth(1).map_or_else(
        || PathBuf::from(".assets-tmp/credentials.json"),
        PathBuf::from,
    );
    let credentials = Credentials::from_capture(&std::fs::read(path)?)?;
    let client = LbClient::new(DEVICE_ID, Some(credentials))?;

    let flow = match client.flow_kline(COUNTER, 3).await {
        Ok(response) => match response
            .data
            .get("flowklines")
            .and_then(serde_json::Value::as_array)
        {
            Some(rows)
                if !rows.is_empty()
                    && rows
                        .iter()
                        .all(|row| row["timestamp"].is_string() && row["inflow"].is_string()) =>
            {
                println!(
                    "PASS GET /v1/quote/flow/kline?counter_id={COUNTER}&count=3 HTTP {}，\
                    flowklines {} 条，最新记录 {}",
                    response.status.as_u16(),
                    rows.len(),
                    rows.last().ok_or(LbError::Invalid("flow kline records"))?
                );
                true
            }
            _ => {
                println!("FAIL 茅台资金流响应缺少有效记录");
                false
            }
        },
        Err(error) => {
            println!("FAIL REST {error}");
            false
        }
    };

    let socket = match verify_quote(&client).await {
        Ok(()) => true,
        Err(error) => {
            println!("FAIL WSS {error}");
            false
        }
    };
    Ok(flow && socket)
}

async fn verify_quote(client: &LbClient) -> Result<()> {
    let (mut socket, auth) = QuoteSocket::connect(client).await?;
    println!(
        "PASS {PRIVATE_QUOTE_URL} AUTH cmd=2 status=0，limit={} online={}",
        auth.online, auth.extra
    );
    let started = Instant::now();
    let deadline = started + Duration::from_secs(10);
    timeout_at(deadline, async {
        socket.subscribe(vec![SYMBOL.to_owned()]).await?;
        loop {
            let push = socket.next_push().await?;
            if push.command != quote::Command::PushQuoteData as u8 {
                continue;
            }
            match push.quote() {
                Ok(Some(quote)) if quote.symbol == SYMBOL => {
                    println!(
                        "PASS SUBSCRIBE {SYMBOL} 后 {}ms 收到 type=3 cmd=101，last_done={}",
                        started.elapsed().as_millis(),
                        quote.last_done
                    );
                    return Ok(());
                }
                _ => {}
            }
        }
    })
    .await
    .map_err(|_| LbError::Timeout("600519.SH PushQuoteData"))?
}
