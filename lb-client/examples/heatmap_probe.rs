//! 探测官方热力图接口 /v2/newmarket/global/industry_chart。
//! 官方 IndustryHeatmap 结构：title/value/color_scheme/size_by +
//! amplitude/this_year_chg/turnover_rate/volume_rate（TreeStock 10 字段）。
use lb_client::{Credentials, LbClient};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let raw = std::fs::read(
        std::path::Path::new(&std::env::var("HOME").unwrap()).join(".lb-ui-credentials.json"),
    )
    .unwrap();
    let c = Credentials::from_capture(&raw).unwrap();
    let client = LbClient::new("D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251", Some(c)).unwrap();

    for (label, path, query) in [
        (
            "industry_chart",
            "/v2/newmarket/global/industry_chart",
            vec![("market", "CN")],
        ),
        (
            "industry_chart-CN-size",
            "/v2/newmarket/global/industry_chart",
            vec![("market", "CN"), ("size_by", "market_cap")],
        ),
    ] {
        match client.get_raw(&path, &query).await {
            Ok(response) => println!(
                "{label:<22} HTTP {} {}",
                response.status.as_u16(),
                &response.data.to_string().chars().take(800).collect::<String>()
            ),
            Err(error) => println!("{label:<22} ERROR {error}"),
        }
    }
}
