//! 个股右侧栏「讨论」面板（官方面板名 `discussion`）。
//!
//! 数据源 `/v2/social/comments`，但实测对个股恒返回 `total: 0`
//! （详见 `store::discussion` 头部的探测记录）。面板不拿资讯文章
//! 冒充讨论，空态会写清是哪一层拿不到数据。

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

pub struct DiscussionPanel {
    store: Entity<QuoteStoreEntity>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for DiscussionPanel {}

impl Focusable for DiscussionPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl gpui_kit::base::dock::Panel for DiscussionPanel {
    fn panel_name(&self) -> &'static str {
        "discussion"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for DiscussionPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("讨论".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "讨论"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Menu)
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl DiscussionPanel {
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
                QuoteStoreUiEvent::StockDetailsChanged | QuoteStoreUiEvent::SelectionChanged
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

impl Render for DiscussionPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        if !store.logged_in() {
            return crate::pages::data_login(cx).into_any_element();
        }
        if matches!(store.discussion(), RemoteData::Idle | RemoteData::LoginRequired) {
            let store = self.store.clone();
            cx.defer(move |cx| store.update(cx, |store, cx| store.load_discussion(cx)));
        }
        let state = self.store.read(cx).discussion();
        let mono = cx.theme().mono_font_family.clone();

        let body = match state {
            RemoteData::Idle | RemoteData::Loading => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("正在加载讨论…"),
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
                        .child("登录后可参与讨论"),
                )
                .into_any_element(),
            RemoteData::Failed => {
                let store = self.store.clone();
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("讨论加载失败"),
                    )
                    .child(
                        Button::new("discussion-retry")
                            .xsmall()
                            .outline()
                            .label("重试")
                            .on_click(move |_, _, cx| {
                                store.update(cx, |store, cx| store.load_discussion(cx));
                            }),
                    )
                    .into_any_element()
            }
            RemoteData::Ready(comments) => {
                if comments.is_empty() {
                    v_flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .px_6()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("该标的暂无讨论"),
                        )
                        .child(
                            // 接口对个股恒返回 total:0，这里说清楚是接口层面拿不到，
                            // 不是「股民没聊过」，免得看的人误判成数据已加载完。
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground.opacity(0.7))
                                .child("个股讨论接口当前无数据返回"),
                        )
                        .into_any_element()
                } else {
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scrollbar()
                        .children(comments.iter().enumerate().map(|(ix, comment)| {
                            v_flex()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "discussion-{ix}"
                                ))))
                                .w_full()
                                .px_3()
                                .py_2()
                                .gap_1()
                                .border_b_1()
                                .border_color(cx.theme().border.opacity(0.5))
                                .child(
                                    h_flex()
                                        .w_full()
                                        .justify_between()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(cx.theme().foreground)
                                                .truncate()
                                                .child(
                                                    comment
                                                        .nickname()
                                                        .unwrap_or("匿名用户")
                                                        .to_owned(),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_xs()
                                                .font_family(mono.clone())
                                                .text_color(
                                                    cx.theme().muted_foreground.opacity(0.8),
                                                )
                                                .child(
                                                    comment.created_at.clone().unwrap_or_default(),
                                                ),
                                        ),
                                )
                                .when_some(comment.content().map(str::to_owned), |card, text| {
                                    card.child(
                                        div()
                                            .w_full()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(text),
                                    )
                                })
                                .when(comment.like_count.unwrap_or(0) > 0, |card| {
                                    card.child(
                                        div()
                                            .text_xs()
                                            .font_family(mono.clone())
                                            .text_color(cx.theme().muted_foreground.opacity(0.8))
                                            .child(format!(
                                                "赞 {}",
                                                comment.like_count.unwrap_or(0)
                                            )),
                                    )
                                })
                        }))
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
