//! 拉官方 /market/indexes 看指数全集（官方大盘指数区 tab 顺序与命名）。
use lb_client::{Credentials, LbClient};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let raw = std::fs::read(
        std::path::Path::new(&std::env::var("HOME").unwrap()).join(".lb-ui-credentials.json"),
    )
    .unwrap();
    let c = Credentials::from_capture(&raw).unwrap();
    let client = LbClient::new("D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251", Some(c)).unwrap();
    match client.market_indexes().await {
        Ok(response) => {
            let indexes = response.data["indexes"].as_array().cloned().unwrap_or_default();
            println!("指数总数: {}", indexes.len());
            for ix in &indexes {
                let id = ix["counter_id"].as_str().unwrap_or("");
                let name = ix["name"].as_str().unwrap_or("");
                let market = ix["market"].as_str().unwrap_or("");
                println!("  {id:<18} {market:<4} {name}");
            }
        }
        Err(e) => println!("ERR {e}"),
    }
}
