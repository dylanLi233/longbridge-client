//! 个股右侧栏「资讯」面板（官方面板名 `news`）。
//!
//! 数据源是 `/v2/social/topics` —— 官方独立的 news 接口
//! (`/social/security/articles`) 实测恒返回 400，而 topics 的响应本身
//! 就带 `body`(HTML 正文)、`cover`、`detail_url`，是资讯文章形态。
//!
//! 面板只做纯文本渲染，不解析 HTML（正文在数据层就剥好标签了）。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::Button,
    dock::{Panel, PanelControl},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::store::{QuoteStoreEntity, QuoteStoreUiEvent, RemoteData};

pub struct NewsPanel {
    store: Entity<QuoteStoreEntity>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for NewsPanel {}

impl Focusable for NewsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl gpui_kit::base::dock::Panel for NewsPanel {
    fn panel_name(&self) -> &'static str {
        "news"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for NewsPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("资讯".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "资讯"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Menu)
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl NewsPanel {
    pub fn new(
        store: Entity<QuoteStoreEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let sub = cx.subscribe_in(
            &store,
            window,
            |_, _, ev: &QuoteStoreUiEvent, _, cx| match ev {
                QuoteStoreUiEvent::SidePanelsChanged | QuoteStoreUiEvent::SelectionChanged
                | QuoteStoreUiEvent::SessionChanged => {
                    cx.notify();
                }
                _ => {}
            },
        );
        Self {
            store,
            focus_handle,
            _subscriptions: vec![sub],
        }
    }
}

/// 秒级时间戳 → `MM-DD HH:MM`（官方资讯列表用相对/短时间）。
fn short_time(seconds: Option<i64>) -> String {
    let Some(seconds) = seconds else {
        return String::new();
    };
    let Some(time) = chrono::DateTime::from_timestamp(seconds, 0) else {
        return String::new();
    };
    let offset = chrono::FixedOffset::east_opt(8 * 3600);
    match offset {
        Some(offset) => time
            .naive_utc()
            .checked_add_offset(offset)
            .map(|local| local.format("%m-%d %H:%M").to_string())
            .unwrap_or_default(),
        None => String::new(),
    }
}

/// 用系统默认浏览器打开链接。
///
/// gpui-kit 没有提供打开外链的接口，这里直接调系统命令：
/// macOS 用 `open`，Linux 用 `xdg-open`，Windows 用 `cmd /C start`。
fn open_in_browser(url: &str) {
    let url = url.to_owned();
    std::thread::spawn(move || {
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(&url).status();
        #[cfg(target_os = "windows")]
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", &url])
            .status();
        #[cfg(all(unix, not(target_os = "macos")))]
        let _ = std::process::Command::new("xdg-open").arg(&url).status();
    });
}

impl Render for NewsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let symbol = store.selected_symbol().to_owned();
        if !store.logged_in() {
            return crate::pages::data_login(cx).into_any_element();
        }
        if matches!(store.topics(), RemoteData::Idle | RemoteData::LoginRequired) && !symbol.is_empty() {
            let store = self.store.clone();
            cx.defer(move |cx| store.update(cx, |store, cx| store.load_stock_topics(false, cx)));
        }
        let mono = cx.theme().mono_font_family.clone();

        let body = match self.store.read(cx).topics() {
            RemoteData::Idle | RemoteData::Loading => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("正在加载资讯…"),
                )
                .into_any_element(),
            RemoteData::LoginRequired => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("登录后可查看资讯"),
                )
                .into_any_element(),
            state @ (RemoteData::Failed | RemoteData::Ready(Err(_))) => {
                let error = match state {
                    RemoteData::Ready(Err(error)) => error.as_str(),
                    _ => "资讯连接已断开",
                };
                let store = self.store.clone();
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .px_3()
                            .whitespace_normal()
                            .text_color(cx.theme().danger)
                            .child(format!("资讯加载失败：{error}")),
                    )
                    .child(
                        Button::new("news-retry")
                            .xsmall()
                            .outline()
                            .label("重试")
                            .on_click(move |_, _, cx| {
                                store.update(cx, |store, cx| store.load_stock_topics(true, cx));
                            }),
                    )
                    .into_any_element()
            }
            RemoteData::Ready(Ok(parsed)) => {
                if parsed.items.is_empty() {
                    v_flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("暂无与该标的关联的社区资讯"),
                        )
                        .into_any_element()
                } else {
                    let total = parsed.total;
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(
                            // 顶部统计条：官方资讯页也会给出「共 N 篇」的规模感
                            h_flex()
                                .w_full()
                                .flex_shrink_0()
                                .px_3()
                                .py_1p5()
                                .justify_between()
                                .items_center()
                                .border_b_1()
                                .border_color(cx.theme().border)
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("社区资讯"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(mono.clone())
                                        .text_color(cx.theme().muted_foreground.opacity(0.8))
                                        .child(format!("共 {total} 篇")),
                                ),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .overflow_y_scrollbar()
                                .children(parsed.items.iter().enumerate().map(|(ix, topic)| {
                                    let summary = if topic.body_len > 110 {
                                        format!(
                                            "{}…",
                                            topic.text.chars().take(110).collect::<String>()
                                        )
                                    } else {
                                        topic.text.clone()
                                    };
                                    // 关联标的直接取 counter_id 的末段，官方也是这么显示的
                                    let symbols: Vec<String> = topic
                                        .counter_ids
                                        .iter()
                                        .take(3)
                                        .map(|id| {
                                            id.rsplit('/').next().unwrap_or(id).to_owned()
                                        })
                                        .collect();
                                    let url = topic.detail_url.clone();
                                    v_flex()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "news-{symbol}-{ix}"
                                        ))))
                                        .debug_selector(|| "stock-news-item".into())
                                        .w_full()
                                        .px_3()
                                        .py_2()
                                        .gap_1()
                                        .border_b_1()
                                        .border_color(cx.theme().border.opacity(0.5))
                                        .when(url.is_some(), |card| {
                                            card.cursor_pointer()
                                                .hover(|style| {
                                                    style.bg(cx.theme().secondary.opacity(0.4))
                                                })
                                                .on_click(move |_, _, _| {
                                                    if let Some(url) = url.as_deref() {
                                                        open_in_browser(url);
                                                    }
                                                })
                                        })
                                        .when_some(topic.title.clone(), |card, title| {
                                            card.child(
                                                div()
                                                    .w_full()
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(cx.theme().foreground)
                                                    .child(title),
                                            )
                                        })
                                        .when(!summary.is_empty(), |card| {
                                            card.child(
                                                div()
                                                    .w_full()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(summary),
                                            )
                                        })
                                        .when(!symbols.is_empty(), |card| {
                                            card.child(
                                                h_flex()
                                                    .w_full()
                                                    .gap_1()
                                                    .flex_wrap()
                                                    .children(symbols.into_iter().map(|sym| {
                                                        div()
                                                            .px_1p5()
                                                            .rounded(cx.theme().radius)
                                                            .bg(cx
                                                                .theme()
                                                                .secondary
                                                                .opacity(0.6))
                                                            .text_xs()
                                                            .font_family(mono.clone())
                                                            .text_color(cx.theme().primary)
                                                            .child(sym)
                                                    })),
                                            )
                                        })
                                        .when_some(
                                            topic
                                                .hashtags
                                                .first()
                                                .map(|tag| {
                                                    tag.label
                                                        .clone()
                                                        .unwrap_or_else(|| tag.name.clone())
                                                }),
                                            |card, tag| {
                                                card.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(
                                                            cx.theme().muted_foreground.opacity(0.7),
                                                        )
                                                        .child(format!("# {tag}")),
                                                )
                                            },
                                        )
                                        .child(
                                            h_flex()
                                                .w_full()
                                                .gap_2()
                                                .items_center()
                                                .text_xs()
                                                .font_family(mono.clone())
                                                .text_color(cx.theme().muted_foreground.opacity(0.8))
                                                .child(short_time(topic.created_at))
                                                .when(topic.comments_count > 0, |row| {
                                                    row.child(format!(
                                                        "{} 条评论",
                                                        topic.comments_count
                                                    ))
                                                }),
                                        )
                                })),
                        )
                        .into_any_element()
                }
            }
        };

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .overflow_hidden()
            .child(body)
            .into_any_element()
    }
}
