//! 只打印 topics 里每条帖子的元数据字段（不打印正文），用来判断
//! 「个股讨论」与「资讯文章」能不能靠字段区分。
//!
//! 用法：
//!   cargo run -p lb-client --example topics_field_probe -- 600519.SH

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
    let symbol = std::env::args().nth(1).unwrap_or_else(|| "600519.SH".into());
    let counter_id = lb_client::desktop_counter_id(&symbol);
    println!("symbol={symbol} counter_id={counter_id}\n");

    let raw = std::fs::read(credentials_path())?;
    let credentials = Credentials::from_capture(&raw)?;
    let client = LbClient::new("lb-topics-probe", Some(credentials))?;

    let response = client
        .social_topics(&[("counter_id", counter_id.as_str()), ("size", "20")])
        .await?;

    let topics = response
        .data
        .get("topics")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    println!("topics 条数 = {}", topics.len());

    for (index, topic) in topics.iter().enumerate() {
        let body_len = topic
            .get("body")
            .and_then(|value| value.as_str())
            .map(str::chars)
            .map(Iterator::count)
            .unwrap_or(0);
        let description = topic
            .get("description")
            .and_then(|value| value.as_str())
            .unwrap_or("")
            .chars()
            .take(28)
            .collect::<String>();
        let counter_ids = topic
            .get("counter_ids")
            .map(|value| value.to_string())
            .unwrap_or_else(|| "-".into());
        let hashtags = topic
            .get("hashtags")
            .map(|value| value.to_string())
            .unwrap_or_else(|| "-".into());
        let comments = topic
            .get("comments")
            .and_then(|value| value.as_array())
            .map(Vec::len)
            .unwrap_or(0);
        println!(
            "\n[{index}] body_len={body_len} comments_count={} comments={comments}\n     counter_ids={counter_ids}\n     hashtags={hashtags}\n     detail_url={}\n     group_id={:?}\n     choice={:?}\n     desc={description}",
            topic
                .get("comments_count")
                .and_then(|value| value.as_u64())
                .unwrap_or(0),
            topic
                .get("detail_url")
                .and_then(|value| value.as_str())
                .unwrap_or("-"),
            topic.get("group_id"),
            topic.get("choice"),
        );
    }

    Ok(())
}
