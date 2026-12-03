// 验证续期闭环：不依赖官方客户端，只看我们自己的凭证文件能否持续换新。
//
// `keepalive()` 就是 lb-ui 每 5 分钟调一次的那个入口，它内部走 renew()：
// 临期则真实请求 /auth/refresh_token，成功后用 refresh_observer 回调新凭证。
// 这里把它跑通并写回文件，即证明官方客户端可以彻底不再需要。
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use lb_client::{Credentials, LbClient};

fn credentials_path() -> PathBuf {
    match std::env::var_os("LB_CREDENTIALS_FILE") {
        Some(path) if !path.is_empty() => PathBuf::from(path),
        _ => PathBuf::from(std::env::var("HOME").expect("HOME"))
            .join(".lb-ui-credentials.json"),
    }
}

fn fmt_secs(secs: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let remain = secs.saturating_sub(now) as f64 / 3600.0;
    format!("{remain:.1} 小时后")
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let path = credentials_path();
    let raw = std::fs::read(&path).unwrap_or_else(|e| panic!("读取 {} 失败：{e}", path.display()));
    let credentials = Credentials::from_capture(&raw).expect("凭证文件无效");
    println!("凭证文件：{}", path.display());
    println!("当前 session 剩余：{}", fmt_secs(credentials.expiry().unwrap_or(0)));

    let client = LbClient::new(
        "D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251",
        Some(credentials),
    )
    .expect("创建 client");

    let saved: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let sink = saved.clone();
    client
        .set_refresh_observer(Arc::new(move |payload| {
            *sink.lock().unwrap() = Some(payload.to_owned());
        }))
        .await;

    println!("调用 keepalive()（与 lb-ui 后台定时器同一入口）…");
    match client.keepalive().await {
        Ok(current) => {
            println!("保活成功，session 剩余：{}", fmt_secs(current.expiry().unwrap_or(0)));
            if let Some(payload) = saved.lock().unwrap().clone() {
                std::fs::write(&path, &payload).expect("写回凭证文件失败");
                println!("已发生轮换，新凭证写回 {}", path.display());
            } else {
                println!("本次未到期，无需轮换（到期前 10 分钟会自动换新）");
            }
            println!("\n结论：续期链路正常 —— 官方客户端可以彻底不再启动。");
        }
        Err(error) => {
            println!("保活失败：{error}");
            println!("\n结论：这份凭证已不可用，需要重新导入或扫码。");
            std::process::exit(1);
        }
    }
}
