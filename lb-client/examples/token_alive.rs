// 快速检查：旧 access 对已知可用接口是否还能用
use lb_client::{Credentials, LbClient};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let bytes = std::fs::read(".assets-tmp/live-credentials.json").unwrap();
    let c = Credentials::from_capture(&bytes).unwrap();
    let client = LbClient::new("D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251", Some(c)).unwrap();
    match client
        .change_list(&[("category", "0"), ("size", "5"), ("market", "CN")])
        .await
    {
        Ok(r) => println!("change_list: {} OK —— access token 还活着", r.status.as_u16()),
        Err(e) => println!("change_list FAIL: {e} —— token 已被吊销"),
    }
}
