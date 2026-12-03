// 验证「彻底不用官方客户端」是否成立：
// 1. 从官方库导入一次最新凭证，写入我们自己的凭证文件
// 2. 用 lb-client 走真实接口，触发它的自动续期链路
// 3. 续期成功后由 refresh_observer 写回我们的文件 —— 这一步成功，
//    就说明此后不再依赖官方客户端
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use lb_client::{Credentials, LbClient};

fn desktop_db_path() -> PathBuf {
    let home = std::env::var("HOME").expect("HOME");
    PathBuf::from(home).join("Library/Application Support/Longbridge/db.sqlite3")
}

fn load_official_credentials() -> Credentials {
    let path = desktop_db_path();
    let db = rusqlite::Connection::open_with_flags(
        &path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .expect("打开官方库");

    let read = |name: &str| -> Option<String> {
        db.query_row("SELECT value FROM kvstore WHERE name = ?1", [name], |row| {
            row.get::<_, String>(0)
        })
        .ok()
    };

    let token = read("token").expect("官方库缺少 token");
    let refresh = read("refresh_token").expect("官方库缺少 refresh_token");

    // 官方存的是裸 JWT 或 JSON 包装，两种情况都兜住
    fn unwrap_jwt(raw: &str) -> String {
        let trimmed = raw.trim();
        if trimmed.starts_with('{')
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
        {
            for key in ["token", "refresh_token", "value"] {
                if let Some(found) = value.get(key).and_then(|v| v.as_str()) {
                    return found.to_string();
                }
            }
        }
        trimmed.trim_matches('"').to_string()
    }

    Credentials::new(unwrap_jwt(&token), unwrap_jwt(&refresh), "desktop".into())
        .expect("官方凭证无效")
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let credentials = load_official_credentials();
    println!("1) 已从官方库读取最新凭证");

    let saved: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let saved_clone = saved.clone();

    let client = LbClient::new(
        "D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251",
        Some(credentials),
    )
    .expect("创建 client");

    client
        .set_refresh_observer(Arc::new(move |payload| {
            println!("3) 续期成功，新凭证已回调（{} 字节）", payload.len());
            *saved_clone.lock().unwrap() = Some(payload.to_owned());
        }))
        .await;

    println!("2) 调用真实接口，触发自动续期链路...");
    match client
        .change_list(&[("category", "0"), ("size", "5"), ("market", "CN")])
        .await
    {
        Ok(response) => {
            println!("   接口返回 {}", response.status.as_u16());
            let payload = saved.lock().unwrap().clone();
            match payload {
                Some(json) => {
                    let path = PathBuf::from(std::env::var("HOME").unwrap())
                        .join(".lb-ui-credentials.json");
                    std::fs::write(&path, &json).expect("写入凭证文件失败");
                    println!("4) 新凭证已写入 {}", path.display());
                    println!("\n结论：续期闭环成立 —— 之后不再需要官方客户端。");
                }
                None => {
                    println!("   接口成功但未触发续期（当前 token 仍有效，无需换新）");
                    println!("\n结论：token 本身可用，续期会在临近过期时自动发生。");
                }
            }
        }
        Err(error) => {
            println!("   接口失败：{error}");
            println!("\n结论：这份凭证无法使用，需要重新导入或扫码。");
        }
    }
}
