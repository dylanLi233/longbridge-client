use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use qrcode::{Color, QrCode};
use serde::Deserialize;
use serde_json::Value;
use tokio::time::Instant;

use crate::{LbError, Result};

#[derive(Clone, Deserialize)]
pub struct Credentials {
    token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    account_token: Option<String>,
    /// trade token 的 refresh_token（24 小时）。模拟盘 `x-authorization` 只有 5 分钟，
    /// 靠它续；没有它就得重新走 `/member/trade/auth`（随便发密文也 200，模拟盘不校验密码）。
    #[serde(default)]
    trade_refresh_token: Option<String>,
    #[serde(skip)]
    nickname: String,
}

impl Credentials {
    pub fn new(token: String, refresh_token: String, nickname: String) -> Result<Self> {
        let credentials = Self {
            token,
            refresh_token,
            account_token: None,
            trade_refresh_token: None,
            nickname,
        };
        credentials.expiry()?;
        Ok(credentials)
    }

    /// Accepts a scan-login response, its `data` object, or the capture wrapper in .assets-tmp.
    /// The credentials object can include `account_token` for account-scoped portfolio reads.
    pub fn from_capture(bytes: &[u8]) -> Result<Self> {
        let body: Value = serde_json::from_slice(bytes)?;
        let response = match body.get("body").and_then(Value::as_str) {
            Some(raw) => serde_json::from_str(raw)?,
            None => body,
        };
        Self::from_data(response.get("data").unwrap_or(&response))
    }

    pub(crate) fn from_data(data: &Value) -> Result<Self> {
        let credentials = data.get("credentials").unwrap_or(data);
        let mut credentials: Self = serde_json::from_value(credentials.clone())?;
        credentials.nickname = data
            .pointer("/member_info/member/nickname")
            .and_then(Value::as_str)
            .or_else(|| data.get("nickname").and_then(Value::as_str))
            .unwrap_or_default()
            .to_owned();
        credentials.expiry()?;
        Ok(credentials)
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn refresh_token(&self) -> &str {
        &self.refresh_token
    }

    pub fn nickname(&self) -> &str {
        &self.nickname
    }

    /// Builds credentials from an externally provided token set (e.g. the
    /// desktop client database import), preserving the nickname.
    pub fn with_nickname(mut self, nickname: String) -> Self {
        if !nickname.is_empty() {
            self.nickname = nickname;
        }
        self
    }

    /// Encodes the session for an owner-only local credential file.
    pub fn to_persisted_json(&self) -> String {
        serde_json::json!({
            "token": self.token,
            "refresh_token": self.refresh_token,
            "account_token": self.account_token,
            "trade_refresh_token": self.trade_refresh_token,
            "nickname": self.nickname,
        })
        .to_string()
    }

    /// JWT expiration is used solely to schedule renewal.
    pub fn expiry(&self) -> Result<u64> {
        Self::token_expiry(&self.token)
    }

    pub(crate) fn account_token(&self) -> Result<&str> {
        let token = self
            .account_token
            .as_deref()
            .filter(|token| !token.is_empty())
            .ok_or(LbError::AccountAuthorizationRequired)?;
        if Self::token_expiry(token)? <= SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() {
            return Err(LbError::AccountAuthorizationRequired);
        }
        Ok(token)
    }

    fn token_expiry(token: &str) -> Result<u64> {
        #[derive(Deserialize)]
        struct Claims {
            exp: u64,
        }

        let mut parts = token.split('.');
        let (Some(header), Some(payload), Some(signature), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(LbError::Invalid("JWT format"));
        };
        if header.is_empty() || signature.is_empty() {
            return Err(LbError::Invalid("JWT format"));
        }
        let payload = URL_SAFE_NO_PAD
            .decode(payload)
            .map_err(|_| LbError::Invalid("JWT claims"))?;
        let claims: Claims =
            serde_json::from_slice(&payload).map_err(|_| LbError::Invalid("JWT expiration"))?;
        Ok(claims.exp)
    }

    pub(crate) fn renew_soon(&self) -> Result<bool> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        // 剩余 <10 分钟即续期：覆盖保活 tick 的间隔粒度，
        // 避免高频 tick 之间错过短窗口导致会话过期
        let margin = if self.refresh_token.is_empty() {
            0
        } else {
            600
        };
        Ok(self.expiry()? <= now.saturating_add(margin))
    }

    pub(crate) fn refreshed(&self, mut next: Self) -> Self {
        if next.refresh_token.is_empty() {
            next.refresh_token.clone_from(&self.refresh_token);
        }
        if next.nickname.is_empty() {
            next.nickname.clone_from(&self.nickname);
        }
        if next.account_token.is_none() {
            next.account_token.clone_from(&self.account_token);
        }
        if next.trade_refresh_token.is_none() {
            next.trade_refresh_token.clone_from(&self.trade_refresh_token);
        }
        next
    }

    /// 哪些接口需要 trade token（`x-authorization`）。新增接口要在这里登记，
    /// 否则 `ensure_trade_token` 不会换、`for_get` 也不会带。
    pub(crate) fn needs_trade_token(endpoint: &str) -> bool {
        const LIST: &[&str] = &[
            "/v1/portfolio/pnl/latest_dt",
            "/portfolio/asset/GetProfitAnalysisSummary",
            "/v1/orders/trade_analysis",
            "/v1/calc/filter/ai/search",
        ];
        LIST.iter().any(|e| endpoint.starts_with(e))
    }

    pub(crate) fn trade_refresh_token(&self) -> Option<&str> {
        self.trade_refresh_token.as_deref()
    }

    /// `account_token` 是否**缺失或已过期**（需要换新）。
    pub(crate) fn trade_token_stale(&self) -> bool {
        match self.account_token.as_deref().filter(|t| !t.is_empty()) {
            None => true,
            Some(token) => match Self::token_expiry(token) {
                // 留 30 秒缓冲，别拿着马上过期的 token 发请求
                Ok(exp) => exp <= SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) + 30,
                Err(_) => true,
            },
        }
    }

    /// 用 `/member/trade/auth` 或 `/member/trade/refresh_token` 的响应更新 trade token。
    pub(crate) fn with_trade_token(&self, token: &str, refresh: Option<&str>) -> Self {
        let mut next = self.clone();
        next.account_token = Some(token.to_owned());
        if let Some(refresh) = refresh.filter(|r| !r.is_empty()) {
            next.trade_refresh_token = Some(refresh.to_owned());
        }
        next
    }
}

#[derive(Deserialize)]
pub(crate) struct ScanReply {
    pub token: String,
    #[serde(deserialize_with = "crate::rest::number")]
    pub expires_in: u64,
}

pub struct ScanChallenge {
    pub(crate) token: String,
    pub(crate) deadline: Instant,
    pub png: Vec<u8>,
}

impl ScanChallenge {
    pub(crate) fn from_reply(reply: ScanReply) -> Result<Self> {
        let deadline = Instant::now()
            .checked_add(Duration::from_secs(reply.expires_in))
            .ok_or(LbError::Invalid("scan expiration"))?;
        if reply.token.is_empty() || reply.expires_in == 0 {
            return Err(LbError::Invalid("scan response"));
        }
        let png = qr_png(&reply.token)?;
        Ok(Self {
            token: reply.token,
            deadline,
            png,
        })
    }
}

fn qr_png(token: &str) -> Result<Vec<u8>> {
    const SCALE: usize = 5;
    const QUIET: usize = 4;
    let code = QrCode::new(token)?;
    let width = code.width();
    let size = (width + 2 * QUIET) * SCALE;
    let mut pixels = vec![255; size * size];
    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == Color::Dark {
                let column = (x + QUIET) * SCALE;
                let row = (y + QUIET) * SCALE;
                for offset in 0..SCALE {
                    let start = (row + offset) * size + column;
                    pixels[start..start + SCALE].fill(0);
                }
            }
        }
    }
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, size as u32, size as u32);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.write_header()?.write_image_data(&pixels)?;
    Ok(png)
}
