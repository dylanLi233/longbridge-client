use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    dock::{Panel, PanelControl},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{
    pages::{data_empty, data_login},
    prefs::{MarketFilter, alert_direction, change_color, format_hms, market_badge},
    store::{QuoteStoreEntity, QuoteStoreUiEvent, RemoteData},
};

pub struct AlertsPanel {
    store: Entity<QuoteStoreEntity>,
    local_filter: MarketFilter,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for AlertsPanel {}

impl Focusable for AlertsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl gpui_kit::base::dock::Panel for AlertsPanel {
    fn panel_name(&self) -> &'static str {
        "AlertsPanel"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for AlertsPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("市场异动".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "市场异动"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Menu)
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl AlertsPanel {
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
                QuoteStoreUiEvent::MarketOverviewChanged | QuoteStoreUiEvent::SelectionChanged => {
                    cx.notify();
                }
                _ => {}
            },
        );

        Self {
            store,
            local_filter: MarketFilter::All,
            focus_handle,
            _subscriptions: vec![sub],
        }
    }
}

impl Render for AlertsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let selected_symbol = store.selected_symbol().to_string();
        let data = store.market_overview();
        let alerts = data
            .value()
            .and_then(|overview| overview.alerts(self.local_filter));
        let empty = match data {
            RemoteData::Idle | RemoteData::Loading => Some(data_empty("正在加载市场异动…", cx)),
            RemoteData::LoginRequired => Some(data_login(cx)),
            _ => match alerts {
                Some([]) => Some(data_empty("暂无市场异动", cx)),
                Some(_) => None,
                None => Some(
                    data_empty("市场异动加载失败", cx).child(
                        Button::new("alerts-retry")
                            .xsmall()
                            .outline()
                            .label("重试")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store
                                    .update(cx, QuoteStoreEntity::load_market_overview);
                            })),
                    ),
                ),
            },
        };
        let alerts = alerts.unwrap_or_default().to_vec();
        let mono = cx.theme().mono_font_family.clone();

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(
                // 顶部筛选条（对齐长桥市场异动栏）
                h_flex()
                    .w_full()
                    .px_3()
                    .py_1p5()
                    .justify_between()
                    .items_center()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex().gap_1().children(
                            [
                                MarketFilter::All,
                                MarketFilter::Cn,
                                MarketFilter::Hk,
                                MarketFilter::Us,
                            ]
                            .into_iter()
                            .map(|filter| {
                                let selected = self.local_filter == filter;
                                let id = ElementId::Name(SharedString::from(format!(
                                    "alerts-filter-{:?}",
                                    filter
                                )));
                                Button::new(id)
                                    .xsmall()
                                    .when(selected, |b| b.primary())
                                    .when(!selected, |b| b.ghost())
                                    .label(filter.label())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.local_filter = filter;
                                        cx.notify();
                                    }))
                            }),
                        ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("实时 {} 条 · 点击行联动主图", alerts.len())),
                    ),
            )
            .child(
                // 异动实时列表
                v_flex()
                    .id("alerts-scroll-list")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .children(empty)
                    .children(alerts.into_iter().enumerate().map(|(ix, alert)| {
                        let dir = alert_direction(alert.alert_type, &alert.alert_name);
                        let color = change_color(dir, &alert.symbol, cx);
                        let arrow = if dir > 0.0 {
                            "▲"
                        } else if dir < 0.0 {
                            "▼"
                        } else {
                            "•"
                        };
                        let val_text = alert.values.join(" ");
                        let is_selected = alert.symbol == selected_symbol;
                        let target_symbol = alert.symbol.clone();
                        let row_id = ElementId::Name(SharedString::from(format!(
                            "alert-{}-{}-{}",
                            alert.symbol, alert.timestamp, ix
                        )));

                        h_flex()
                            .id(row_id)
                            .w_full()
                            .px_3()
                            .py_1()
                            .gap_3()
                            .items_center()
                            .border_b_1()
                            .border_color(cx.theme().border.opacity(0.4))
                            .when(is_selected, |this| this.bg(cx.theme().secondary))
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.store.update(cx, |store, cx| {
                                    store.select_symbol(target_symbol.clone(), cx);
                                });
                            }))
                            .child(div().w_3().text_xs().text_color(color).child(arrow))
                            .child(
                                div()
                                    .w_16()
                                    .text_xs()
                                    .font_family(mono.clone())
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format_hms(alert.timestamp)),
                            )
                            .child(
                                div()
                                    .px_1()
                                    .rounded(cx.theme().radius)
                                    .bg(cx.theme().muted)
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(market_badge(&alert.symbol)),
                            )
                            .child(
                                div()
                                    .w_24()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(cx.theme().foreground)
                                    .truncate()
                                    .child(alert.name),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(alert.alert_name),
                            )
                            .child(
                                div()
                                    .w_24()
                                    .text_right()
                                    .text_xs()
                                    .font_family(mono.clone())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color)
                                    .child(val_text),
                            )
                    })),
            )
    }
}
