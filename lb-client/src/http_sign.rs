use std::time::{SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::STANDARD};
use ring::hmac;

use crate::Result;

const SIGN_KEY: &str = "29fe09323c36095976771c2581d64f9895070c3f272858b48ab59f58a23fe284";

/// Signs exactly the serialized path and query that will be sent.
///
/// POST 多一段：`|base64(flatten(body))`。2026-12-01 从 `ENGINE_LOG=trace` 的
/// `string to sign:` 逆出来，22 条真实样本验证（`tools/verify_post_sign.py`）。
/// `flatten` 规则见 [`flatten_body`]。GET 传 `None`。
pub fn sign(
    method: &str,
    path_with_query: &str,
    timestamp: &str,
    token: &str,
    body: Option<&serde_json::Value>,
) -> String {
    let method = method.to_ascii_lowercase();
    let mut message = format!("{method}|{path_with_query}|{timestamp}|token={token}");
    if let Some(body) = body {
        message.push('|');
        message.push_str(&STANDARD.encode(flatten_body(body)));
    }
    let key = hmac::Key::new(hmac::HMAC_SHA256, SIGN_KEY.as_bytes());
    STANDARD.encode(hmac::sign(&key, message.as_bytes()))
}

/// 官方 POST body 展平（签名单独一段，base64 后拼在 token= 后面）：
/// - 顶层 key 按字母序
/// - 数组 → `key[0]=v`、`key[1]=v`…；**所有片段最后按 key 字符串序排**（`[10]` 排在 `[2]` 前）
/// - 数组里的对象 → `key[0][sub]=v`；顶层对象 → `key.sub=v`
/// - 空数组 / 空对象 → 省略
/// - 值原样，不 URL 编码（`/` `+` 都保留）
pub fn flatten_body(body: &serde_json::Value) -> String {
    let mut parts = Vec::new();
    if let serde_json::Value::Object(map) = body {
        for (k, v) in map {
            flatten_pair(k, v, &mut parts);
        }
    }
    parts.sort_by(|a, b| a.split('=').next().cmp(&b.split('=').next()));
    parts.join("&")
}

fn scalar(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => String::new(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => s.clone(),
        _ => String::new(),
    }
}

fn flatten_pair(key: &str, v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::Array(items) if !items.is_empty() => {
            for (i, item) in items.iter().enumerate() {
                match item {
                    serde_json::Value::Object(map) => {
                        let mut keys: Vec<&String> = map.keys().collect();
                        keys.sort();
                        for kk in keys {
                            let nested = format!("{key}[{i}][{kk}]");
                            flatten_pair(&nested, &map[kk], out);
                        }
                    }
                    _ => {
                        let nested = format!("{key}[{i}]");
                        flatten_pair(&nested, item, out);
                    }
                }
            }
        }
        serde_json::Value::Object(map) if !map.is_empty() => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for kk in keys {
                let nested = if key.is_empty() { kk.clone() } else { format!("{key}.{kk}") };
                flatten_pair(&nested, &map[kk], out);
            }
        }
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => {}
        _ => out.push(format!("{key}={}", scalar(v))),
    }
}

pub(crate) fn timestamp() -> Result<String> {
    let micros = SystemTime::now().duration_since(UNIX_EPOCH)?.as_micros();
    Ok(format!("{}.{:03}", micros / 1000, micros % 1000))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn flatten_matches_official_trace_log() {
        // 2026-12-01 官方客户端 ENGINE_LOG=trace 的 `string to sign:` 第 5 段 base64 解码原文
        assert_eq!(
            flatten_body(&json!({"trade_password": "ssT7pi", "type": "trade"})),
            "trade_password=ssT7pi&type=trade"
        );
        // 数组 → key[i]=v；空数组省略；按 key 字符串序（market < page < returns < size < sort_by < sort_order）
        assert_eq!(
            flatten_body(&json!({
                "page": 0, "size": 50, "market": "US", "tags": [], "industries": [],
                "returns": ["filter_prevclose", "filter_prevchg", "filter_industry"],
                "sort_by": 1, "sort_order": 1, "filters": []
            })),
            "market=US&page=0&returns[0]=filter_prevclose&returns[1]=filter_prevchg&returns[2]=filter_industry&size=50&sort_by=1&sort_order=1"
        );
        // ≥10 个元素：[10] 排在 [2] 前（字符串序）
        let keys: Vec<String> = (0..12).map(|i| format!("k{i}")).collect();
        let flat = flatten_body(&json!({ "keys": keys }));
        let head: String = flat.chars().take(48).collect();
        assert!(head.starts_with("keys[0]=k0&keys[10]=k10&keys[11]=k11&keys[1]=k1"), "{head}");
        // 数组里的对象 → key[0][sub]=v（官方 securities[0][counter_id]）
        assert_eq!(
            flatten_body(&json!({ "fields": [111], "securities": [{"counter_id": "ST/US/AAPL", "index": 0}] })),
            "fields[0]=111&securities[0][counter_id]=ST/US/AAPL&securities[0][index]=0"
        );
        // 值不 URL 编码（/ 和 + 保留）
        assert_eq!(flatten_body(&json!({"p": "a/b+c"})), "p=a/b+c");
        // 布尔 / null
        assert_eq!(flatten_body(&json!({"a": true, "b": null})), "a=true&b=");
    }

    #[test]
    fn post_signature_appends_base64_body() {
        let body = json!({"type": "trade", "trade_password": "x"});
        let with = sign("post", "/member/trade/auth", "1.000", "tok", Some(&body));
        let without = sign("post", "/member/trade/auth", "1.000", "tok", None);
        assert_ne!(with, without, "POST 带 body 必须和 GET 式签名不同");
        // 手算：message = post|path|ts|token=tok|<b64(flat)>
        use base64::Engine as _;
        let expected_msg = format!(
            "post|/member/trade/auth|1.000|token=tok|{}",
            base64::engine::general_purpose::STANDARD.encode("trade_password=x&type=trade")
        );
        let key = hmac::Key::new(hmac::HMAC_SHA256, SIGN_KEY.as_bytes());
        assert_eq!(with, STANDARD.encode(hmac::sign(&key, expected_msg.as_bytes())));
    }

    #[test]
    fn contract_test_vector() {
        let asset = std::env::var_os("LB_SIGNATURE_FIXTURE").map_or_else(
            || {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../.assets-tmp/credentials.json")
            },
            std::path::PathBuf::from,
        );
        let fixture = std::fs::read(asset)
            .expect("CONTRACT.md signature vector requires the local credentials fixture");
        let credentials =
            crate::Credentials::from_capture(&fixture).expect("read signature vector JWT");
        let actual = sign(
            "get",
            "/v6/portfolio/detail",
            "1795601054772.298",
            credentials.token(),
            None,
        );
        assert_eq!(actual, "6F6x0MiX7RudZZM/Li/yDcLeM4t+Qpzp/QUC7NypFZs=");
    }
}
