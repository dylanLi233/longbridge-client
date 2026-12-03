use reqwest::StatusCode;

#[derive(Debug, thiserror::Error)]
pub enum LbError {
    #[error("HTTP transport failed")]
    Http(#[source] reqwest::Error),
    #[error("{endpoint}: HTTP {status}, API code {code:?}")]
    Rest {
        endpoint: String,
        status: StatusCode,
        code: Option<i64>,
    },
    #[error("HTTP response JSON is invalid")]
    Json(#[from] serde_json::Error),
    #[error("invalid {0}")]
    Invalid(&'static str),
    #[error("system clock is before the Unix epoch")]
    Clock(#[from] std::time::SystemTimeError),
    #[error("I/O failure")]
    Io(#[from] std::io::Error),
    #[error("no authenticated session")]
    NoSession,
    #[error("portfolio account authorization is missing or expired")]
    AccountAuthorizationRequired,
    /// 服务端 402 / 业务码 402001：账户需要付费（或未开通）才能读持仓 / 盈亏。
    /// 和 `AccountAuthorizationRequired`（本地没 account_token）区分开：
    /// 这个是**有**授权但服务端拒绝，UI 文案不同。
    #[error("此账户需要开通交易账户后才能查看资产数据（402001）")]
    AccountPaymentRequired,
    #[error("session expired or was rejected by the server")]
    SessionExpired,
    #[error("session renewal rejected: {0}")]
    SessionRenewal(#[source] Box<LbError>),
    #[error("{request}; renewal failed: {renewal}")]
    Reauthentication {
        request: Box<LbError>,
        #[source]
        renewal: Box<LbError>,
    },
    #[error("scan token expired")]
    ScanExpired,
    #[error("QR code generation failed")]
    Qr(#[from] qrcode::types::QrError),
    #[error("PNG encoding failed")]
    Png(#[from] png::EncodingError),
    #[error("WebSocket transport failed: {0}")]
    WebSocket(#[source] Box<tokio_tungstenite::tungstenite::Error>),
    #[error("WebSocket {0} timed out")]
    Timeout(&'static str),
    #[error("WebSocket closed")]
    Closed,
    #[error("WebSocket command {command} failed with status {status}")]
    SocketStatus { command: u8, status: u8 },
    #[error("invalid WebSocket frame: {0}")]
    Frame(&'static str),
    #[error("invalid protobuf message")]
    Protobuf(#[from] prost::DecodeError),
    #[error("SQLite candle cache error: {0}")]
    Cache(#[from] rusqlite::Error),
}

pub type Result<T> = std::result::Result<T, LbError>;

impl From<reqwest::Error> for LbError {
    fn from(error: reqwest::Error) -> Self {
        Self::Http(error.without_url())
    }
}

impl From<tokio_tungstenite::tungstenite::Error> for LbError {
    fn from(error: tokio_tungstenite::tungstenite::Error) -> Self {
        Self::WebSocket(Box::new(error))
    }
}

impl LbError {
    pub(crate) fn auth_rejected(&self) -> bool {
        matches!(
            self,
            Self::Rest {
                status: StatusCode::UNAUTHORIZED,
                ..
            } | Self::Rest {
                code: Some(401000..=401999),
                ..
            }
        )
    }

    pub(crate) fn terminal_session(&self) -> bool {
        match self {
            Self::NoSession | Self::SessionExpired | Self::SessionRenewal(_) => true,
            Self::Reauthentication { renewal, .. } => renewal.terminal_session(),
            _ => false,
        }
    }
}
