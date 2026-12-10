//! Longbridge private REST and quote socket client, with the shared `QuoteStoreHandle` adapter.

mod auth;
mod cache;
mod error;
pub mod frame;
pub mod http_sign;
mod market;
mod orders;
mod rest;
mod socket;
mod store;

pub use auth::{Credentials, ScanChallenge};
pub use error::{LbError, Result};
pub use lb_contract::{
    CONTRACT_VERSION, Candle, ChangeAlert, Depth, FlowDetail, Period, PriceLevel, Quote,
    QuoteStoreHandle, SessionState, SourceKind, StoreEvent,
};
pub use market::desktop_counter_id;
pub use orders::{GridOrder, GridOrderBatch, OrderBatch, OrderQuery, ReadOnlyOrder, order_symbol};
pub use rest::{LbClient, OrderReader, RecentTrade, RestResponse};
pub use socket::{PRIVATE_QUOTE_URL, PushFrame, QuoteSocket};
pub use store::{QuoteStore, QuoteStoreOptions};

pub mod proto {
    pub mod control {
        include!(concat!(env!("OUT_DIR"), "/longbridge.control.v1.rs"));
    }

    pub mod quote {
        include!(concat!(env!("OUT_DIR"), "/longbridge.quote.v1.rs"));
    }

    /// 桌面端私有 gateway 消息（REST /v3/quote/kline 等）
    pub mod gateway {
        include!(concat!(env!("OUT_DIR"), "/lb.quote.gateway.rs"));
    }
}

#[cfg(test)]
mod tests;
