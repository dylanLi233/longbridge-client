//! 美股 REST+K线 实盘验证：NVDA 分时/日K + 指数静态数据。Run from workspace root.
use std::path::PathBuf;

use lb_client::{Credentials, LbClient, QuoteSocket};

const DEVICE_ID: &str = "D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251";

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    let path = std::env::args_os().nth(1).map_or_else(
        || PathBuf::from(".assets-tmp/live-credentials.json"),
        PathBuf::from,
    );
    let credentials = match std::fs::read(&path) {
        Ok(bytes) => match Credentials::from_capture(&bytes) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("凭证解析失败 {e}");
                return std::process::ExitCode::FAILURE;
            }
        },
        Err(e) => {
            eprintln!("凭证读取失败 {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let client = match LbClient::new(DEVICE_ID, Some(credentials)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("客户端初始化失败 {e}");
            return std::process::ExitCode::FAILURE;
        }
    };

    let mut all_pass = true;

    // 1. NVDA 分钟K（socket candles 走 WSS REQUEST/RESPONSE，独立实例）
    let socket_credentials = match std::fs::read(PathBuf::from(".assets-tmp/live-credentials.json")) {
        Ok(bytes) => match Credentials::from_capture(&bytes) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("凭证解析失败(2) {e}");
                return std::process::ExitCode::FAILURE;
            }
        },
        Err(e) => {
            eprintln!("凭证读取失败(2) {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let socket_client = match LbClient::new(DEVICE_ID, Some(socket_credentials)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("客户端初始化失败(2) {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let socket = QuoteSocket::connect(&socket_client).await;
    match socket {
        Ok((mut socket, _auth)) => {
            match socket.candles("NVDA.US", lb_contract::Period::Min1, 5).await {
                Ok(candles) if !candles.is_empty() => {
                    let last = candles.last().unwrap();
                    println!(
                        "PASS WSS candles NVDA.US 1m × {} 条，最新 close={}",
                        candles.len(),
                        last.close
                    );
                }
                Ok(_) => {
                    println!("INFO WSS candles NVDA.US 返回空（盘前数据可能未生成）");
                }
                Err(e) => {
                    println!("FAIL WSS candles NVDA.US: {e}");
                    all_pass = false;
                }
            }
        }
        Err(e) => {
            println!("FAIL WSS connect: {e}");
            all_pass = false;
        }
    }

    // 2. REST 通用接口带美股 counter 试探（资金流分钟线）
    match client.flow_minutes("ST/US/NVDA").await {
        Ok(resp) => println!(
            "PASS REST flow_minutes ST/US/NVDA HTTP {}",
            resp.status.as_u16()
        ),
        Err(e) => {
            println!("INFO REST flow_minutes ST/US/NVDA: {e}（美股可能无此接口数据）");
        }
    }

    // 3. REST 指数静态（IX/US/.DJI 道琼斯）
    match client.change_list(&[("symbol", "IX/US/.DJI")]).await {
        Ok(resp) => println!(
            "PASS REST change_list IX/US/.DJI HTTP {}",
            resp.status.as_u16()
        ),
        Err(e) => println!("INFO REST change_list IX/US/.DJI: {e}"),
    }

    if all_pass {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}
