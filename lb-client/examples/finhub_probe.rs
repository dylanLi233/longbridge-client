//! 探测 financial-hub / wiki 两个官方面板的数据接口。
//!
//! 官方面板子模块（二进制字符串表）：
//!   financial_hub: StockRating / KeyIndicators / RevenueBreakdown /
//!                  ShareholderReturn / Earnings / Statement
//!   wiki:          analysis / valuation / shareholder / chart /
//!                  etf-composition / etf-dividends / etf-ratings / panorama
//!
//! 候选接口（挨着 `counter_id` 参数名出现的 stock-info 族）：
//!   /v2/stock-info/latest-fin-view
//!   /v2/stock-info/security-ratings
//!   /v5/stock-info/financial-reports
//!   /v2/stock-info/financial-consensus
//!   /v1/stock-info/panorama
//!   /v1/stock-info/ranking-in-industry
//!   /v1/stock-info/get_company_dividends_info
//!   /v1/stock-info/get_shareholder_return_overview
//!
//! 用法：
//!   cargo run -p lb-client --example finhub_probe -- 600519.SH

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
    let client = LbClient::new("lb-finhub-probe", Some(credentials))?;

    // --- wiki 面板候选接口（ETF 三件套 / 估值 / 公司行动 / 股息流）---
    println!("\n### wiki 候选接口");
    let wiki_endpoints: Vec<(&str, &str, Vec<(&str, &str)>)> = vec![
        (
            "etf-composition",
            "/v2/stock-info/asset-allocation",
            vec![("counter_id", counter_id.as_str())],
        ),
        (
            "etf-info(ratings)",
            "/v1/stock-info/etf-info",
            vec![("counter_id", counter_id.as_str())],
        ),
        (
            "etf-dividend",
            "/v1/stockfeed/dividend",
            vec![("counter_id", counter_id.as_str())],
        ),
        (
            "valuation-detail",
            "/stock-info/valuation-detail",
            vec![
                ("counter_id", counter_id.as_str()),
                ("indicator", "pe_ttm"),
            ],
        ),
        (
            "companyact",
            "/v2/stock-info/companyact",
            vec![("counter_id", counter_id.as_str())],
        ),
    ];
    for (label, path, query) in wiki_endpoints {
        match client.get_raw(path, &query).await {
            Ok(response) => println!(
                "{label:<18} HTTP {}  {}",
                response.status.as_u16(),
                truncate(&response.data.to_string(), 12000)
            ),
            Err(error) => println!("{label:<18} ERROR {error}"),
        }
    }

    let endpoints: Vec<(&str, Vec<(&str, &str)>)> = vec![
        ("latest-fin-view", vec![("counter_id", counter_id.as_str())]),
        ("security-ratings", vec![("counter_id", counter_id.as_str())]),
        (
            "financial-reports",
            vec![("counter_id", counter_id.as_str()), ("period_type", "annual")],
        ),
        (
            "financial-consensus",
            vec![("counter_id", counter_id.as_str())],
        ),
        ("panorama", vec![("counter_id", counter_id.as_str())]),
        ("ranking-in-industry", vec![("counter_id", counter_id.as_str())]),
        (
            "dividends-info",
            vec![("counter_id", counter_id.as_str())],
        ),
        (
            "shareholder-return",
            vec![("counter_id", counter_id.as_str())],
        ),
    ];

    for (label, query) in endpoints {
        let query_ref: Vec<(&str, &str)> = query.clone();
        match client.get_raw(label_endpoint(label), &query_ref).await {
            Ok(response) => println!(
                "{label:<22} HTTP {}  {}",
                response.status.as_u16(),
                truncate(&response.data.to_string(), 12000)
            ),
            Err(error) => println!("{label:<22} ERROR {error}"),
        }
    }

    Ok(())
}

/// label → 官方路径
fn label_endpoint(label: &str) -> &'static str {
    match label {
        "latest-fin-view" => "/v2/stock-info/latest-fin-view",
        "security-ratings" => "/v2/stock-info/security-ratings",
        "financial-reports" => "/v5/stock-info/financial-reports",
        "financial-consensus" => "/v2/stock-info/financial-consensus",
        "panorama" => "/v1/stock-info/panorama",
        "ranking-in-industry" => "/v1/stock-info/ranking-in-industry",
        "dividends-info" => "/v1/stock-info/get_company_dividends_info",
        "shareholder-return" => "/v1/stock-info/get_shareholder_return_overview",
        _ => unreachable!(),
    }
}
