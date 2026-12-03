//! lb-contract — 逆向组与 UI 组的唯一契约（CONTRACT.md 的机器可读版）
//!
//! 规则：
//! - 只有纯数据类型 + serde，不依赖 gpui/tokio/reqwest 任何业务库
//! - 逆向组实现它，UI 组消费它
//! - 新字段一律 Option<T>，向后兼容

use serde::{Deserialize, Serialize};

/// 合约版本，CI 校验用
pub const CONTRACT_VERSION: u32 = 2;

/// 实时报价快照（数值字符串原样透传，格式化归 UI）
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Quote {
    pub symbol: String,
    pub name: String,
    pub last_done: String,
    pub prev_close: String,
    pub open: String,
    pub high: String,
    pub low: String,
    pub volume: u64,
    pub turnover: f64,
    pub change: String,
    pub change_percent: String,
    pub timestamp: i64,
    pub trade_status: u32,
}

/// K 线单根
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Candle {
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: u64,
    pub turnover: f64,
}

/// K 线周期
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Period {
    Min1,
    Min5,
    Min15,
    Min30,
    Min60,
    Day,
    Week,
    Month,
}

/// 盘口五档/十档
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Depth {
    pub bids: Vec<PriceLevel>,
    pub asks: Vec<PriceLevel>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceLevel {
    pub price: String,
    pub volume: i64,
}

/// 资金流（大中小单）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowDetail {
    pub timestamp: i64,
    pub inflow_large: String,
    pub inflow_medium: String,
    pub inflow_small: String,
    pub outflow_large: String,
    pub outflow_medium: String,
    pub outflow_small: String,
    pub next_pull_secs: u64,
}

/// 异动提醒
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeAlert {
    pub symbol: String,
    pub name: String,
    pub alert_type: u32,
    pub alert_name: String,
    pub timestamp: i64,
    pub values: Vec<String>,
}

/// 登录态（UI 据此切页面）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SessionState {
    LoggedIn { nickname: String },
    NeedsScan, // UI 显示二维码（二维码本身由 store.login_scan() 返回）
    Expired,
}

/// UI 消费的唯一事件流（Store 已合批 ≥50ms、已切主线程）
#[derive(Debug, Clone)]
pub enum StoreEvent {
    QuoteUpdated(Quote),
    CandleAppended { symbol: String, candle: Candle },
    CandleReplaced { symbol: String, period: Period, candles: std::sync::Arc<Vec<Candle>> },
    DepthUpdated { symbol: String, depth: std::sync::Arc<Depth> },
    FlowUpdated(FlowDetail),
    AlertsBatch(Vec<ChangeAlert>),
    SessionState(SessionState),
}

/// UI 调用 Store 的操作（lb-ui 通过 trait 对象持有，UI 永不发网络请求）
pub trait QuoteStoreHandle: Send + Sync {
    fn watch(&self, symbols: Vec<String>);
    fn unwatch(&self, symbols: Vec<String>);
    /// 异步加载历史K线，完成后经 StoreEvent::CandleReplaced 投递
    fn load_candles(&self, symbol: String, period: Period);
    fn set_source(&self, source: SourceKind);
    /// v1.1: 发起扫码登录，返回二维码 PNG bytes；扫码结果经 StoreEvent::SessionState 投递
    fn login_scan(&self) -> Vec<u8>;
    /// v1.1: UI 订阅事件流（Store 内部 mpsc；UI 在 gpui executor 中 poll Receiver）
    fn subscribe(&self) -> std::sync::mpsc::Receiver<StoreEvent>;
}

/// 数据源选择（复刻主源 / 官方 OpenAPI 备源）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceKind {
    Private,
    OpenApi,
}
