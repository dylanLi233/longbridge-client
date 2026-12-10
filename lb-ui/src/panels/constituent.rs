//! 个股右侧栏「成分股」面板（官方面板名 `constituent`）。
//!
//! 数据源 `/v2/discovery/index-constituents`，返回成分股列表 + 涨跌家数统计。
//! 仅在具有成分股的指数或板块上显示。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::Button,
    dock::{Panel, PanelControl},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::*;

use crate::{
    prefs::{change_color, up_down_colors},
    store::{QuoteStoreEntity, QuoteStoreUiEvent, RemoteData},
};

pub struct ConstituentPanel {
    store: Entity<QuoteStoreEntity>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for ConstituentPanel {}

impl Focusable for ConstituentPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl gpui_kit::base::dock::Panel for ConstituentPanel {
    fn panel_name(&self) -> &'static str {
        "constituent"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn visible(&self, cx: &App) -> bool {
        self.store.read(cx).selected_supports_constituents()
    }
}

impl Panel for ConstituentPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("成分股".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "成分股"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Menu)
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl ConstituentPanel {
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
                QuoteStoreUiEvent::SidePanelsChanged | QuoteStoreUiEvent::SelectionChanged => {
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

impl Render for ConstituentPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let symbol = self.store.read(cx).selected_symbol().to_string();
        let state = self.store.read(cx).constituents().clone();
        let mono = cx.theme().mono_font_family.clone();
        let (up_color, down_color) = up_down_colors(&symbol, cx);

        let body = match &state {
            RemoteData::Idle | RemoteData::Loading => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("正在加载成分股…"),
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
                        .child("登录后可查看成分股"),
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
                            .child("成分股加载失败"),
                    )
                    .child(
                        Button::new("constituent-retry")
                            .xsmall()
                            .outline()
                            .label("重试")
                            .on_click(move |_, _, cx| {
                                store.update(cx, |store, cx| store.retry_constituents(cx));
                            }),
                    )
                    .into_any_element()
            }
            RemoteData::Ready(parsed) => {
                if parsed.stocks.is_empty() {
                    v_flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("当前标的没有成分股数据"),
                        )
                        .into_any_element()
                } else {
                    let store = self.store.clone();
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        // 涨跌家数统计条
                        .child(
                            h_flex()
                                .w_full()
                                .px_2()
                                .py_1()
                                .gap_3()
                                .border_b_1()
                                .border_color(cx.theme().border)
                                .text_xs()
                                .font_family(mono.clone())
                                .child(
                                    div()
                                        .text_color(up_color)
                                        .child(format!("涨 {}", parsed.rise)),
                                )
                                .child(
                                    div()
                                        .text_color(down_color)
                                        .child(format!("跌 {}", parsed.fall)),
                                )
                                .child(
                                    div()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("平 {}", parsed.flat)),
                                )
                                .child(
                                    div()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("共 {}", parsed.total)),
                                ),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scrollbar()
                                .children(parsed.stocks.iter().map(|stock| {
                                    let color = stock.change_percent.map_or(
                                        cx.theme().muted_foreground,
                                        |pct| change_color(pct, &stock.symbol, cx),
                                    );
                                    let target = stock.symbol.clone();
                                    let store = store.clone();
                                    h_flex()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "constituent-{}",
                                            stock.symbol
                                        ))))
                                        .w_full()
                                        .px_2()
                                        .py_1()
                                        .justify_between()
                                        .items_center()
                                        .gap_2()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(cx.theme().list_hover))
                                        .on_click(move |_, _, cx| {
                                            store.update(cx, |store, cx| {
                                                store.select_symbol(target.clone(), cx);
                                            });
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_xs()
                                                .text_color(cx.theme().foreground)
                                                .truncate()
                                                .child(stock.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_xs()
                                                .font_family(mono.clone())
                                                .text_color(cx.theme().muted_foreground)
                                                .child(stock.last_done.clone()),
                                        )
                                        .child(
                                            div()
                                                .w(px(56.))
                                                .flex_shrink_0()
                                                .text_right()
                                                .text_xs()
                                                .font_family(mono.clone())
                                                .text_color(color)
                                                .child(
                                                    stock
                                                        .change_percent
                                                        .map(|pct| format!("{pct:+.2}%"))
                                                        .unwrap_or_else(|| "—".into()),
                                                ),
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
