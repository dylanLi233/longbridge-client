//! 探测个股右侧栏三个官方面板的数据接口：
//! `quote-detail`(已有 quote) / `constituent`(成分股) / `news` / `discussion`。
//!
//! 官方面板名来自 `mainspace_tabs` 的 DockAreaState，接口路径来自二进制字符串表：
//!   constituent → `/v2/discovery/index-constituents`
//!   discussion  → `/v2/social/topics`
//!
//! 用法：
//!   cargo run -p lb-client --example side_panel_probe
//!   cargo run -p lb-client --example side_panel_probe -- IX/SH/000001

use std::path::PathBuf;

use lb_client::{Credentials, LbClient, desktop_counter_id};

fn credentials_path() -> PathBuf {
    match std::env::var_os("LB_CREDENTIALS_FILE") {
        Some(path) if !path.is_empty() => PathBuf::from(path),
        _ => PathBuf::from(std::env::var("HOME").expect("HOME")).join(".lb-ui-credentials.json"),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let symbol = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "IX/SH/000001".to_owned());
    let counter = desktop_counter_id(&symbol);

    let raw = std::fs::read(credentials_path())?;
    let credentials = Credentials::from_capture(&raw)?;
    let client = LbClient::new("D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251", Some(credentials))?;

    println!("symbol  = {symbol}");
    println!("counter = {counter}\n");

    // --- 成分股：/v2/discovery/index-constituents ---
    println!("### constituent (index-constituents)");
    for (label, query) in [
        (
            "counter_id",
            vec![("counter_id", counter.as_str()), ("market", "CN")],
        ),
        ("index", vec![("symbol", counter.as_str())]),
        (
            "counter_id+page",
            vec![("counter_id", counter.as_str()), ("page", "1"), ("size", "10")],
        ),
    ] {
        let query: Vec<(&str, &str)> = query;
        match client
            .get_raw("/v2/discovery/index-constituents", &query)
            .await
        {
            Ok(r) => {
                println!("  [{label}] status {}", r.status.as_u16());
                shape("    ", &r.data, 0);
            }
            Err(e) => println!("  [{label}] 失败：{e}"),
        }
    }

    // --- 讨论：/v2/social/topics ---
    println!("\n### discussion (social/topics)");
    for (label, query) in [
        (
            "counter_id",
            vec![("counter_id", counter.as_str()), ("size", "5")],
        ),
        (
            "counter+type",
            vec![
                ("counter_id", counter.as_str()),
                ("article_type", "0"),
                ("size", "5"),
            ],
        ),
    ] {
        let query: Vec<(&str, &str)> = query;
        match client.social_topics(&query).await {
            Ok(r) => {
                println!("  [{label}] status {}", r.status.as_u16());
                shape("    ", &r.data, 0);
            }
            Err(e) => println!("  [{label}] 失败：{e}"),
        }
    }

    // --- 新闻：/social/security/articles，参数组合逐个试 ---
    println!("\n### news (social/security/articles)");
    let attempts: Vec<(&str, Vec<(&str, &str)>)> = vec![
        ("symbol+size", vec![("symbol", counter.as_str()), ("size", "5")]),
        ("symbol+type", vec![("symbol", counter.as_str()), ("type", "0"), ("size", "5")]),
        ("symbol+max_id", vec![("symbol", counter.as_str()), ("max_id", "0"), ("size", "5")]),
        (
            "symbol+follow_type",
            vec![("symbol", counter.as_str()), ("follow_type", "0"), ("size", "5")],
        ),
        (
            "counter_id+symbol+size",
            vec![("counter_id", counter.as_str()), ("symbol", counter.as_str()), ("size", "5")],
        ),
        ("symbol only", vec![("symbol", counter.as_str())]),
    ];
    for (label, query) in attempts {
        match client.get_raw("/social/security/articles", &query).await {
            Ok(r) => {
                println!("  [{label}] status {}", r.status.as_u16());
                shape("    ", &r.data, 0);
            }
            Err(e) => println!(
                "  [{label}] → {}",
                e.to_string().split('\n').next().unwrap_or("失败")
            ),
        }
    }
    Ok(())
}

fn shape(indent: &str, value: &serde_json::Value, depth: usize) {
    if depth > 3 {
        return;
    }
    match value {
        serde_json::Value::Object(map) => {
            let keys: Vec<&str> = map.keys().map(String::as_str).take(12).collect();
            println!("{indent}obj keys={keys:?}");
            for (k, v) in map.iter().take(4) {
                println!("{indent}  .{k}:");
                shape(&format!("{indent}    "), v, depth + 1);
            }
        }
        serde_json::Value::Array(items) => {
            println!("{indent}array len={}", items.len());
            if let Some(first) = items.first() {
                shape(&format!("{indent}  [0] "), first, depth + 1);
            }
        }
        serde_json::Value::String(s) => println!("{indent}str={s:?}"),
        serde_json::Value::Number(n) => println!("{indent}num={n}"),
        serde_json::Value::Bool(b) => println!("{indent}bool={b}"),
        serde_json::Value::Null => println!("{indent}null"),
    }
}
