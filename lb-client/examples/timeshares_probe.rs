//! 探测官方分时线接口 /v1/quote/stock/sampletimeshares 的参数与响应结构。
//!
//! 我们此前用的 /v1/quote/price_line 在官方二进制里紧跟 `portfolio/asset/`，
//! 实际是「持仓资产分时线」，对个股/指数一律返回空 prices —— 这才是
//! 「分时线响应无法解析」的根因。官方看盘用的是 sampletimeshares。
//!
//! 用法：
//!   cargo run -p lb-client --example timeshares_probe -- IX/SH/000001
//!   cargo run -p lb-client --example timeshares_probe -- ST/SH/600519

use std::path::PathBuf;

use lb_client::{Credentials, LbClient};

fn credentials_path() -> PathBuf {
    match std::env::var_os("LB_CREDENTIALS_FILE") {
        Some(path) if !path.is_empty() => PathBuf::from(path),
        _ => PathBuf::from(std::env::var("HOME").expect("HOME")).join(".lb-ui-credentials.json"),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let counter_id = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "IX/SH/000001".to_owned());

    let raw = std::fs::read(credentials_path())?;
    let credentials = Credentials::from_capture(&raw)?;
    let client = LbClient::new("D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251", Some(credentials))?;

    println!("== counter_id = {counter_id} ==");
    // 参数组合逐个试，找出后端真正认的那一个
    let candidate_params: [&[(&str, &str)]; 3] = [
        &[("counter_id", counter_id.as_str())],
        &[("counter_id", counter_id.as_str()), ("trade_session", "0")],
        &[("counter_id", counter_id.as_str()), ("trade_session", "1")],
    ];

    for params in candidate_params {
        let label: Vec<String> = params
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        let label = label.join("&");
        match client
            .get_raw("/v5/quote/stock/timeshares", params)
            .await
        {
            Ok(response) => {
                println!("--- {label} → status {}", response.status.as_u16());
                print_shape("  data", &response.data, 0);
            }
            Err(error) => println!("--- {label} → 请求失败：{error}"),
        }
    }
    Ok(())
}

fn print_shape(label: &str, value: &serde_json::Value, depth: usize) {
    if depth > 4 {
        return;
    }
    match value {
        serde_json::Value::Object(map) => {
            let keys: Vec<&str> = map.keys().map(String::as_str).collect();
            println!("{label}: object keys = {keys:?}");
            for (key, inner) in map {
                print_shape(&format!("{label}.{key}"), inner, depth + 1);
            }
        }
        serde_json::Value::Array(items) => {
            println!("{label}: array len = {}", items.len());
            if let Some(first) = items.first() {
                print_shape(&format!("{label}[0]"), first, depth + 1);
            }
        }
        serde_json::Value::String(text) => println!("{label}: string = {text:?}"),
        serde_json::Value::Number(number) => println!("{label}: number = {number}"),
        serde_json::Value::Bool(flag) => println!("{label}: bool = {flag}"),
        serde_json::Value::Null => println!("{label}: null"),
    }
}
