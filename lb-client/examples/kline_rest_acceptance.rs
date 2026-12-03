//! K线 REST 实盘验收：桌面端同款 /v3/quote/kline 接口
//! 验证美股(AAPL/NVDA) + A股(600519) 三市场日K
use lb_client::{Credentials, LbClient};

const DEVICE_ID: &str = "D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251";

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    let bytes = match std::fs::read(".assets-tmp/live-credentials.json") {
        Ok(b) => b,
        Err(e) => {
            eprintln!("凭证读取失败 {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let credentials = match Credentials::from_capture(&bytes) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("凭证解析失败 {e}");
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
    // (counter, 说明) — line_type=1000 日K，400条，前复权
    for (counter, label) in [
        ("ST/US/AAPL", "美股AAPL"),
        ("ST/US/NVDA", "美股NVDA"),
        ("ST/SH/600519", "A股茅台"),
        ("ST/HK/700", "港股腾讯"),
    ] {
        match client
            .klines_proto(counter, 1000, 5, 0, 0, 1)
            .await
        {
            Ok(resp) => {
                let n = resp.klines.len();
                if n > 0 {
                    let last = resp.klines.last().unwrap();
                    println!(
                        "PASS [{label}] {counter} 日K {n} 条: close={} open={} vol={} ts={}",
                        last.close, last.open, last.volume, last.timestamp
                    );
                } else {
                    println!("PASS [{label}] {counter} 日K 0 条（响应合法但为空）");
                    all_pass = false;
                }
            }
            Err(e) => {
                println!("FAIL [{label}] {counter}: {e}");
                all_pass = false;
            }
        }
    }
    if all_pass {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}
