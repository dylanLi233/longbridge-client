pub mod assets;
pub mod market;
pub mod quant;
pub mod screener;
pub mod settings;
pub mod tiles;
pub mod treemap;

pub use assets::{AssetsView, AssetsViewEvent};
pub use market::{MarketView, MarketViewEvent};
pub use quant::QuantView;
pub use screener::{ScreenerView, ScreenerViewEvent};
pub use settings::SettingsView;
pub use tiles::{TilesView, TilesViewEvent};

use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, button::Button, v_flex};
use gpui_kit::{App, Div, ParentElement as _, SharedString, Styled as _, div, px};

pub(crate) fn data_empty(message: &'static str, cx: &App) -> Div {
    data_empty_text(message, cx)
}

/// `data_empty` 的动态文案版（错误原因来自运行时）
pub(crate) fn data_empty_text(message: impl Into<SharedString>, cx: &App) -> Div {
    v_flex()
        .w_full()
        .flex_1()
        .min_h(px(76.))
        .items_center()
        .justify_center()
        .gap_2()
        .p_3()
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(IconName::Inbox).size_5())
        .child(div().text_xs().child(message.into()))
}

/// 已登录但没开通交易账户（402001 / 缺 account_token）：和「未登录」区分开，
/// 不给扫码按钮 —— 用户已经登录了，再去扫码是误导。
pub(crate) fn data_trade_account(cx: &App) -> Div {
    data_empty("需要开通交易账户后查看", cx)
}

pub(crate) fn data_login(cx: &App) -> Div {
    data_empty("登录后查看数据", cx).child(
        Button::new("data-login")
            .xsmall()
            .outline()
            .label("扫码登录")
            .on_click(|_, window, cx| crate::workspace::request_login(window, cx)),
    )
}
