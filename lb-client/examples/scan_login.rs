//! 终端扫码登录：生成二维码 PNG 并轮询扫码结果，成功后写凭证文件。
//!
//! 用途：官方客户端把 refresh_token 轮换链推进后，库里的旧节点全部失效
//! （403201 SIGNATURE INVALID，抓包里官方自己也会遇到），唯一出路是扫码。
//! 这个 example 不依赖 GUI，SSH 场景也能用：二维码写到文件，哥用手机扫。
//!
//! 用法：
//!   cargo run -p lb-client --example scan_login -- [输出PNG路径]
//!   # 默认输出 /tmp/lb_scan_qr.png，扫码成功后写入 ~/.lb-ui-credentials.json

use std::path::PathBuf;

use lb_client::LbClient;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let qr_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "/tmp/lb_scan_qr.png".to_owned());
    let cred_path = std::env::var_os("LB_CREDENTIALS_FILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var("HOME").expect("HOME")).join(".lb-ui-credentials.json")
        });

    let client = LbClient::new("lb-scan-login", None)?;
    let challenge = client.request_scan().await?;

    std::fs::write(&qr_path, &challenge.png)?;
    println!("二维码已写入 {qr_path}（用长桥 App 扫码）");
    println!("可直接打开：open {}", qr_path);

    println!("等待扫码确认…");
    match client.complete_scan(&challenge).await {
        Ok(credentials) => {
            let payload = credentials.to_persisted_json();
            std::fs::write(&cred_path, &payload)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&cred_path, std::fs::Permissions::from_mode(0o600))?;
            }
            println!("登录成功，凭证已写入 {}", cred_path.display());
        }
        Err(error) => {
            println!("扫码未完成：{error}");
            std::process::exit(1);
        }
    }

    Ok(())
}
