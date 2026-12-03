//! QuoteKline(cmd=9) 请求体探索：对多种 counter_id/line_type 组合探测
use lb_client::{Credentials, LbClient, QuoteSocket, Result};

const DEVICE_ID: &str = "D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251";

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    match run().await {
        Ok(true) => std::process::ExitCode::SUCCESS,
        _ => std::process::ExitCode::FAILURE,
    }
}

fn varint(n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    let mut n = n;
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n > 0 {
            out.push(b | 0x80);
        } else {
            out.push(b);
            break;
        }
    }
    out
}

fn field_varint(num: u64, val: u64) -> Vec<u8> {
    let mut out = varint(num << 3);
    out.extend(varint(val));
    out
}

fn field_string(num: u64, s: &str) -> Vec<u8> {
    let mut out = varint((num << 3) | 2);
    let bytes = s.as_bytes();
    out.extend(varint(bytes.len() as u64));
    out.extend_from_slice(bytes);
    out
}

async fn probe_cmd9(socket: &mut QuoteSocket, label: &str, body: Vec<u8>) -> Result<()> {
    match socket.probe_command(9, body).await {
        Ok(Some(resp)) => {
            let hex: String = resp.iter().map(|b| format!("{b:02x}")).collect();
            println!("PASS [{label}] RESP {}字节: {hex}", resp.len());
            Ok(())
        }
        Ok(None) => {
            println!("     [{label}] timeout");
            Ok(())
        }
        Err(e) => {
            println!("     [{label}] {e}");
            Ok(())
        }
    }
}

async fn run() -> Result<bool> {
    let bytes = std::fs::read(".assets-tmp/live-credentials.json")?;
    let credentials = Credentials::from_capture(&bytes)?;
    let client = LbClient::new(DEVICE_ID, Some(credentials))?;
    let (mut socket, _auth) = QuoteSocket::connect(&client).await?;

    // 组合1: counter_id field1="600519.SH" + line_type field2=1000 + line_num field3=5
    let mut b1 = field_string(1, "600519.SH");
    b1.extend(field_varint(2, 1000));
    b1.extend(field_varint(3, 5));
    probe_cmd9(&mut socket, "600519.SH + lt1000 + n5", b1).await?;

    // 组合2: counter_id="ST/SH/600519"
    let mut b2 = field_string(1, "ST/SH/600519");
    b2.extend(field_varint(2, 1000));
    b2.extend(field_varint(3, 5));
    probe_cmd9(&mut socket, "ST/SH/600519 + lt1000 + n5", b2).await?;

    // 组合3: 字段可能从0开始？counter_id=field0不存在，试 line_type 在 field1
    let mut b3 = field_string(1, "600519.SH");
    b3.extend(field_varint(2, 1));
    b3.extend(field_varint(3, 5));
    probe_cmd9(&mut socket, "600519.SH + lt1(1m) + n5", b3).await?;

    // 组合4: line_type 更小的值 5(5分钟)
    let mut b4 = field_string(1, "600519.SH");
    b4.extend(field_varint(2, 5));
    b4.extend(field_varint(3, 5));
    probe_cmd9(&mut socket, "600519.SH + lt5(5m) + n5", b4).await?;

    Ok(true)
}
