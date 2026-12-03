use lb_client::{Credentials, LbClient};
use serde_json::{json, Value};
#[tokio::main(flavor = "current_thread")]
async fn main() {
    let raw = std::fs::read("/tmp/b-cred.json").unwrap();
    let c = Credentials::from_capture(&raw).unwrap();
    let client = LbClient::new("D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251", Some(c)).unwrap();
    let body = json!({"page":0,"size":3,"market":"HK","tags":[],"industries":[],"returns":["filter_prevclose","filter_roe"],"sort_by":1,"sort_order":1,"filters":[{"key":"filter_roe","min":"10"}]});
    match client.screener_search(body).await {
        Ok(r) => { let v: Value = r.data; println!("search: HTTP {} total={} first={:?}", r.status.as_u16(), v["data"]["total"], v["data"]["items"][0]["name"]); }
        Err(e) => println!("search: ERR {e}"),
    }
}
