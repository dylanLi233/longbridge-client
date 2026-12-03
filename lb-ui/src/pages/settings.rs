use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, Theme, ThemeMode,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::prefs::{launch_at_login_enabled, set_launch_at_login, AppPrefs, ColorScheme, TrayMode};

#[derive(Clone, Copy)]
enum FontScale {
    Compact,
    Standard,
    Large,
}

impl FontScale {
    fn label(self) -> &'static str {
        match self {
            Self::Compact => "紧凑 (14px)",
            Self::Standard => "标准 (15px)",
            Self::Large => "大字号 (16px)",
        }
    }

    fn rem_px(self) -> Pixels {
        match self {
            Self::Compact => px(14.0),
            Self::Standard => px(15.0),
            Self::Large => px(16.0),
        }
    }
}

/// 主题色快照。`general_group` 里的闭包会可变借 `Context`，之后不能再读 `cx.theme()`，
/// 所以先把要用的颜色取出来传下去。
#[derive(Clone, Copy)]
struct CardSkin {
    background: Hsla,
    foreground: Hsla,
    muted_foreground: Hsla,
    border: Hsla,
    secondary: Hsla,
    radius: Pixels,
    radius_lg: Pixels,
}

impl CardSkin {
    fn from_app(cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            background: theme.background,
            foreground: theme.foreground,
            muted_foreground: theme.muted_foreground,
            border: theme.border,
            secondary: theme.secondary,
            radius: theme.radius,
            radius_lg: theme.radius_lg,
        }
    }
}

pub struct SettingsView;

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active_scheme = AppPrefs::global(cx).color_scheme();
        let is_dark = cx.theme().mode.is_dark();
        let mono = cx.theme().mono_font_family.clone();
        let skin = CardSkin::from_app(cx);

        // 官方设置结构：setting/page.rs → group.rs → item.rs → fields/{bool,dropdown,...}
        // 四组：通用 / 行情 / 声音 / 开发者。卡片撑满，不再 max_w_128 左对齐右半边空。
        let general = general_group(active_scheme, is_dark, &skin, cx);

        v_flex()
            .id("settings-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .bg(skin.background)
            .p_6()
            .gap_5()
            .child(settings_header(&skin))
            // ─── 通用（官方 General：主题 / 关闭到托盘 / 系统标题栏 / 软件更新）───
            .child(group_card("通用", general, &skin))
            // ─── 行情（官方 Quotes：行情推送模式）───
            .child(group_card(
                "行情",
                v_flex().gap_2p5().child(setting_row(
                    "行情推送",
                    "官方可选高频 / 省电；lb-ui 固定走 WSS 实时推送",
                    Button::new("set-push-mode")
                        .small()
                        .outline()
                        .disabled(true)
                        .label("实时推送")
                        .into_any_element(),
                    &skin,
                )),
                &skin,
            ))
            // ─── 声音（官方 Sound：股价预警 / 交易提醒）───
            .child(group_card(
                "声音",
                v_flex()
                    .gap_2p5()
                    .child(
                        Checkbox::new("set-sound-price")
                            .small()
                            .label("股价预警与量化信号触发提示音")
                            .disabled(true)
                            .tooltip("即将推出"),
                    )
                    .child(
                        Checkbox::new("set-sound-order")
                            .small()
                            .label("委托成交与撤单提示音")
                            .disabled(true)
                            .tooltip("即将推出"),
                    ),
                &skin,
            ))
            // ─── 开发者（官方 Developer：CLI / SDK / MCP / AI Skill / 模拟盘 / 开放平台）───
            .child(developer_group(mono, &skin))
    }
}

fn settings_header(skin: &CardSkin) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(skin.foreground)
                .child("设置"),
        )
        .child(
            div()
                .text_xs()
                .text_color(skin.muted_foreground)
                .child("通用偏好、行情显示、声音提醒及开发者生态"),
        )
}

/// 通用组：主题 / 字号 / 涨跌配色 / 关闭到托盘 / 菜单栏图标 / 开机自启 / 自动更新
fn general_group(
    active_scheme: ColorScheme,
    is_dark: bool,
    skin: &CardSkin,
    cx: &mut Context<SettingsView>,
) -> impl IntoElement {
    v_flex()
        .gap_2p5()
        .child(setting_row(
            "主题",
            "切换后全窗口即时生效",
            h_flex()
                .gap_2()
                .child(
                    Button::new("set-theme-light")
                        .small()
                        .when(!is_dark, |b| b.primary())
                        .when(is_dark, |b| b.outline())
                        .label("浅色")
                        .on_click(cx.listener(|_, _, window, cx| {
                            Theme::change(ThemeMode::Light, Some(window), cx);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("set-theme-dark")
                        .small()
                        .when(is_dark, |b| b.primary())
                        .when(!is_dark, |b| b.outline())
                        .label("深色")
                        .on_click(cx.listener(|_, _, window, cx| {
                            Theme::change(ThemeMode::Dark, Some(window), cx);
                            cx.notify();
                        })),
                )
                .into_any_element(),
            skin,
        ))
        .child(row_divider(skin))
        .child(setting_row(
            "字号",
            "全局字号缩放（默认保持大字号偏好）",
            h_flex()
                .gap_2()
                .children(
                    [FontScale::Compact, FontScale::Standard, FontScale::Large]
                        .into_iter()
                        .enumerate()
                        .map(|(ix, scale)| {
                            let selected = cx.theme().font_size == scale.rem_px();
                            Button::new(("set-font-scale", ix))
                                .small()
                                .when(selected, |b| b.primary())
                                .when(!selected, |b| b.outline())
                                .label(scale.label())
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    Theme::update(cx, |theme| {
                                        theme.font_size = scale.rem_px();
                                    });
                                    cx.notify();
                                }))
                        }),
                )
                .into_any_element(),
            skin,
        ))
        .child(row_divider(skin))
        .child(setting_row(
            "涨跌配色",
            "默认红涨绿跌（A股 / 港股惯例），⌘⇧C 可随时切换",
            h_flex()
                .gap_2()
                .children(
                    [
                        ColorScheme::RedUpGreenDown,
                        ColorScheme::GreenUpRedDown,
                        ColorScheme::FollowMarket,
                    ]
                    .into_iter()
                    .map(|scheme| {
                        let selected = active_scheme == scheme;
                        Button::new(ElementId::Name(SharedString::from(format!(
                            "set-scheme-{scheme:?}",
                        ))))
                        .small()
                        .when(selected, |b| b.primary())
                        .when(!selected, |b| b.outline())
                        .label(scheme.label())
                        .on_click(cx.listener(move |_, _, _, cx| {
                            AppPrefs::set_color_scheme(scheme, cx);
                            cx.notify();
                        }))
                    }),
                )
                .into_any_element(),
            skin,
        ))
        .child(row_divider(skin))
        .child(setting_row(
            "关闭主窗口时最小化到系统托盘",
            "长桥是单会话：关窗后继续在后台保活，从菜单栏图标唤回",
            Checkbox::new("set-tray-close")
                .debug_selector(|| "set-tray-close".into())
                .small()
                .checked(AppPrefs::global(cx).close_to_tray())
                .on_click(cx.listener(|_, checked, _, cx| {
                    AppPrefs::set_close_to_tray(*checked, cx);
                }))
                .into_any_element(),
            skin,
        ))
        .child(setting_row(
            "菜单栏图标",
            "更改后重启生效",
            h_flex()
                .gap_1()
                .children(TrayMode::ALL.into_iter().map(|mode| {
                    let active = AppPrefs::global(cx).tray_mode() == mode;
                    Button::new(ElementId::Name(SharedString::from(format!(
                        "set-tray-mode-{mode:?}"
                    ))))
                    .xsmall()
                    .when(active, |b| b.primary())
                    .when(!active, |b| b.ghost())
                    .label(mode.label())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        AppPrefs::set_tray_mode(mode, cx);
                    }))
                }))
                .into_any_element(),
            skin,
        ))
        .child(setting_row(
            "登录时自动启动长桥",
            "保活需要 lb-ui 一直在跑；开机自启避免忘记手动启动",
            Checkbox::new("set-launch-at-login")
                .debug_selector(|| "set-launch-at-login".into())
                .small()
                .checked(launch_at_login_enabled())
                .on_click(cx.listener(|_, checked, _, cx| {
                    match set_launch_at_login(*checked) {
                        Ok(()) => cx.notify(),
                        Err(error) => eprintln!("设置开机自启失败：{error}"),
                    }
                }))
                .into_any_element(),
            skin,
        ))
        .child(setting_row(
            "启动时自动检查更新",
            "",
            Checkbox::new("set-auto-update")
                .small()
                .disabled(true)
                .into_any_element(),
            skin,
        ))
}

/// 开发者组（官方 Developer）
fn developer_group(mono: SharedString, skin: &CardSkin) -> impl IntoElement {
    group_card(
        "开发者",
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .children(
                        [
                            ("CLI", "AI-native 终端工具"),
                            ("SDK", "lb-client Rust"),
                            ("MCP", "即将推出"),
                            ("AI Skill", "即将推出"),
                            ("Paper Trading", "即将推出"),
                            ("OpenPlatform", "longbridge.com"),
                        ]
                        .into_iter()
                        .map(|(name, desc)| {
                            h_flex()
                                .px_2p5()
                                .py_1p5()
                                .gap_2()
                                .rounded(skin.radius)
                                .border_1()
                                .border_color(skin.border)
                                .text_xs()
                                .child(div().font_weight(FontWeight::MEDIUM).child(name))
                                .child(div().text_color(skin.muted_foreground).child(desc))
                        }),
                    ),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap_2()
                    .children(
                        [
                            ("OpenAPI SDK", "lb-client (Rust / REST+WSS)"),
                            ("行情合约", "lb-contract v0.1"),
                            ("UI 引擎", "gpui-kit 0.11"),
                            ("会话保护", "单会话防互踢模式"),
                        ]
                        .into_iter()
                        .map(|(k, v)| {
                            h_flex()
                                .px_2p5()
                                .py_1p5()
                                .justify_between()
                                .rounded(skin.radius)
                                .bg(skin.secondary)
                                .text_xs()
                                .child(div().text_color(skin.muted_foreground).child(k))
                                .child(div().font_family(mono.clone()).child(v))
                        }),
                    ),
            ),
        skin,
    )
}

/// 官方 `setting/group.rs`：分组卡片，标题 + 若干行项
fn group_card(title: &'static str, body: impl IntoElement, skin: &CardSkin) -> impl IntoElement {
    v_flex()
        .w_full()
        .p_4()
        .gap_3()
        .rounded(skin.radius_lg)
        .border_1()
        .border_color(skin.border)
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(skin.foreground)
                .child(title),
        )
        .child(body)
}

/// 官方 `setting/item.rs`：左标签（+ 说明）右控件的表单行
fn setting_row(label: &str, desc: &str, control: AnyElement, skin: &CardSkin) -> impl IntoElement {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_4()
        .py_1p5()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().text_sm().child(label.to_owned()))
                .when(!desc.is_empty(), |col| {
                    col.child(
                        div()
                            .text_xs()
                            .text_color(skin.muted_foreground)
                            .child(desc.to_owned()),
                    )
                }),
        )
        .child(div().flex_shrink_0().child(control))
}

fn row_divider(skin: &CardSkin) -> impl IntoElement {
    div().h_0().w_full().border_t_1().border_color(skin.border)
}
