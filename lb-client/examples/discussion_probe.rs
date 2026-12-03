//! 讨论接口探针：打印 `/v2/social/comments` 与 `/v2/social/topics` 的真实响应形状。
//!
//! 背景：discussion 面板用 `counter_id` / `topic_id` / `symbol` 三种参数
//! 都拿到 HTTP 200 + `total: 0`。从官方客户端二进制里捞到真正的参数对是
//! `target_type` + `target_id`（挨着 `/social/likes/toggle` 与
//! `/v2/social/comments` 出现），所以这里试这组。
//!
//! 用法：
//!   cargo run -p lb-client --example discussion_probe -- 600519.SH

use std::path::PathBuf;

use lb_client::{Credentials, LbClient};

fn credentials_path() -> PathBuf {
    match std::env::var_os("LB_CREDENTIALS_FILE") {
        Some(path) if !path.is_empty() => PathBuf::from(path),
        _ => PathBuf::from(std::env::var("HOME").expect("HOME")).join(".lb-ui-credentials.json"),
    }
}

fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        text.to_owned()
    } else {
        text.chars().take(width).collect::<String>() + "…"
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let symbol = std::env::args().nth(1).unwrap_or_else(|| "600519.SH".into());
    let counter_id = lb_client::desktop_counter_id(&symbol);
    println!("symbol={symbol} counter_id={counter_id}\n");

    let raw = std::fs::read(credentials_path())?;
    let credentials = Credentials::from_capture(&raw)?;
    let client = LbClient::new("lb-discussion-probe", Some(credentials))?;

    // --- comments：官方参数是 target_type + target_id ---
    println!("### /v2/social/comments");
    let target_types = ["stock", "counter", "security", "topic", "post", "article"];
    for tt in target_types {
        let query = [
            ("target_type", tt),
            ("target_id", counter_id.as_str()),
            ("offset", "0"),
            ("limit", "20"),
        ];
        match client.social_comments(&query).await {
            Ok(response) => println!(
                "  target_type={tt:<9} HTTP {}  {}",
                response.status.as_u16(),
                truncate(&response.data.to_string(), 320)
            ),
            Err(error) => println!("  target_type={tt:<9} ERROR {error}"),
        }
    }

    // --- topics：官方同样带 target_type/target_id/counter_id ---
    println!("\n### /v2/social/topics");
    let variants: Vec<(&str, Vec<(&str, &str)>)> = vec![
        (
            "target+type",
            vec![
                ("target_type", "stock"),
                ("target_id", counter_id.as_str()),
                ("size", "5"),
            ],
        ),
        (
            "counter_id",
            vec![("counter_id", counter_id.as_str()), ("size", "5")],
        ),
        ("size only", vec![("size", "5")]),
    ];
    for (label, query) in variants {
        match client.social_topics(&query).await {
            Ok(response) => println!(
                "  {label:<12} HTTP {}  {}",
                response.status.as_u16(),
                truncate(&response.data.to_string(), 320)
            ),
            Err(error) => println!("  {label:<12} ERROR {error}"),
        }
    }

    Ok(())
}
