//! 验证多市场标的（CN / HK / SG / US）在行情接口上是否真的返回数据。
//!
//! 起因：市场页切到「美股」时列表是空的 —— 根因不在筛选逻辑，
//! 而是初始订阅清单里压根没有美股（也没有 SG）。
//! 这个探针确认这些标的格式服务端认不认，避免又靠猜。
//!
//! 用法：
//!   cargo run -p lb-client --example market_quote_probe
//!   cargo run -p lb-client --example market_quote_probe -- D05.SG

use std::path::PathBuf;

use lb_client::{Credentials, LbClient, desktop_counter_id};

fn credentials_path() -> PathBuf {
    match std::env::var_os("LB_CREDENTIALS_FILE") {
        Some(path) if !path.is_empty() => PathBuf::from(path),
        _ => PathBuf::from(std::env::var("HOME").expect("HOME")).join(".lb-ui-credentials.json"),
    }
}

const DEFAULT_SYMBOLS: &[&str] = &[
    // 沪深
    "600519.SH", "000858.SZ",
    // 港股
    "00700.HK",
    // 新加坡（候选格式，逐个试）
    "D05.SG", "SG/D05", "ST/SG/D05",
    // 美股
    "US/AAPL", "ST/US/AAPL", "AAPL.US",
];

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let symbols: Vec<String> = if std::env::args().len() > 1 {
        std::env::args().skip(1).collect()
    } else {
        DEFAULT_SYMBOLS.iter().map(|s| (*s).to_owned()).collect()
    };

    let raw = std::fs::read(credentials_path())?;
    let credentials = Credentials::from_capture(&raw)?;
    let client = LbClient::new("D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251", Some(credentials))?;

    // change_list 的 category=0 是「自选」，用 symbol 逐个查更直接：
    // 走 /v1/quote/change/list 按 market 拉，看每个市场返回的条数。
    for market in ["CN", "HK", "SG", "US"] {
        match client
            .get_raw(
                "/v1/quote/change/list",
                &[("category", "0"), ("size", "5"), ("market", market)],
            )
            .await
        {
            Ok(response) => {
                let data = &response.data;
                let count = data
                    .get("changes")
                    .or_else(|| data.get("list"))
                    .and_then(|v| v.as_array())
                    .map(|a| a.len());
                println!("市场 {market:<3} → status {}  条目数 {:?}", response.status.as_u16(), count);
                if let Some(items) = data
                    .get("changes")
                    .or_else(|| data.get("list"))
                    .and_then(|v| v.as_array())
                {
                    for item in items.iter().take(3) {
                        let sym = item
                            .get("symbol")
                            .or_else(|| item.get("counter_id"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("?");
                        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        println!("      {sym:<16} {name}");
                    }
                }
            }
            Err(error) => println!("市场 {market:<3} → 失败：{error}"),
        }
    }

    println!("\n== 逐个标的探测（先按 UI symbol 转 counter_id，再查分时线）==");
    for symbol in &symbols {
        // 关键：业务代码传的是 UI symbol（US/AAPL、D05.SG），
        // 必须先过 desktop_counter_id 才能查，否则一律空数据。
        let counter = desktop_counter_id(symbol);
        match client.timeshares(&counter).await {
            Ok(response) => {
                let minutes = response
                    .data
                    .get("timeshares")
                    .and_then(|v| v.as_array())
                    .map(|segments| {
                        segments
                            .iter()
                            .filter_map(|s| s.get("minutes").and_then(|m| m.as_array()))
                            .map(Vec::len)
                            .sum::<usize>()
                    })
                    .unwrap_or(0);
                let base = response
                    .data
                    .get("base_price")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                println!("{symbol:<16} → {counter:<16} 分钟点 {minutes:>4}  base_price={base:?}");
            }
            Err(error) => println!("{symbol:<16} → 失败：{error}"),
        }
    }
    Ok(())
}
