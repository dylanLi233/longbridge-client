use std::time::Duration;

use gpui_kit::component::{
    ActiveTheme as _,
    dock::{Panel, PanelControl},
    h_flex, v_flex,
};
use gpui_kit::*;

use crate::{
    prefs::{change_color, format_compact_cn, up_down_colors},
    store::{QuoteStoreEntity, QuoteStoreUiEvent},
};

pub struct FlowPanel {
    store: Entity<QuoteStoreEntity>,
    focus_handle: FocusHandle,
    symbol: String,
    flow: Option<Result<lb_contract::FlowDetail, String>>,
    task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for FlowPanel {}

impl Focusable for FlowPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl gpui_kit::base::dock::Panel for FlowPanel {
    fn panel_name(&self) -> &'static str {
        "FlowPanel"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        if !active {
            self.clear(cx);
        }
    }

    fn on_removed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.clear(cx);
    }
}

impl Panel for FlowPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("资金流向".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "资金流向"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Menu)
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl FlowPanel {
    pub fn new(
        store: Entity<QuoteStoreEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let sub = cx.subscribe_in(
            &store,
            window,
            |this, store, ev: &QuoteStoreUiEvent, _, cx| match ev {
                QuoteStoreUiEvent::SelectionChanged
                    if this.symbol != store.read(cx).selected_symbol() =>
                {
                    this.clear(cx)
                }
                QuoteStoreUiEvent::SessionChanged => this.clear(cx),
                _ => {}
            },
        );

        Self {
            store,
            focus_handle,
            symbol: String::new(),
            flow: None,
            task: None,
            _subscriptions: vec![sub],
        }
    }

    pub(crate) fn has_response(&self, symbol: &str) -> bool {
        self.symbol == symbol && self.flow.is_some()
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.symbol.clear();
        self.flow = None;
        self.task = None;
        cx.notify();
    }

    fn load(&mut self, symbol: String, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        if !store.logged_in() || store.selected_symbol() != symbol || self.symbol == symbol {
            return;
        }
        self.symbol.clone_from(&symbol);
        let executor = cx.background_executor().clone();
        self.task = Some(cx.spawn(async move |panel, cx| {
            loop {
                let Ok(request) = panel.update(cx, |panel, cx| {
                    panel.store.read(cx).request_stock_flow(symbol.clone())
                }) else {
                    break;
                };
                let result = match request {
                    Ok(receiver) => receiver
                        .await
                        .map_err(|_| "行情连接已断开".to_owned())
                        .and_then(|result| result.map_err(|error| error.to_string())),
                    Err(error) => Err(error.to_owned()),
                };
                let delay = result
                    .as_ref()
                    .map_or(60, |flow| flow.next_pull_secs.clamp(5, 86_400));
                if panel
                    .update(cx, |panel, cx| {
                        if panel.symbol == symbol {
                            panel.flow = Some(result);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                executor.timer(Duration::from_secs(delay)).await;
            }
        }));
    }
}

fn parse_amount(raw: &str) -> f64 {
    raw.trim().parse::<f64>().unwrap_or(0.0).max(0.0)
}

fn render_tier_row(
    label: &'static str,
    inflow: f64,
    outflow: f64,
    max_val: f64,
    symbol: &str,
    cx: &App,
) -> impl IntoElement {
    let mono = cx.theme().mono_font_family.clone();
    let (up_color, down_color) = up_down_colors(symbol, cx);
    let net = inflow - outflow;
    let net_color = change_color(net, symbol, cx);
    let in_ratio = if max_val > 0.0 {
        (inflow / max_val).clamp(0.04, 1.0) as f32
    } else {
        0.0
    };
    let out_ratio = if max_val > 0.0 {
        (outflow / max_val).clamp(0.04, 1.0) as f32
    } else {
        0.0
    };
    let net_sign = if net > 0.0 { "+" } else { "" };

    v_flex()
        .w_full()
        .gap_1()
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .text_xs()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(cx.theme().foreground)
                        .child(label),
                )
                .child(
                    div()
                        .font_family(mono.clone())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(net_color)
                        .child(format!("净 {net_sign}{}", format_compact_cn(net))),
                ),
        )
        .child(
            // 流入条
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .w_8()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("流入"),
                )
                .child(
                    div()
                        .flex_1()
                        .h_2()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().muted)
                        .overflow_hidden()
                        .child(div().h_full().w(relative(in_ratio)).bg(up_color)),
                )
                .child(
                    div()
                        .w_16()
                        .text_right()
                        .text_xs()
                        .font_family(mono.clone())
                        .text_color(up_color)
                        .child(format_compact_cn(inflow)),
                ),
        )
        .child(
            // 流出条
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .w_8()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("流出"),
                )
                .child(
                    div()
                        .flex_1()
                        .h_2()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().muted)
                        .overflow_hidden()
                        .child(div().h_full().w(relative(out_ratio)).bg(down_color)),
                )
                .child(
                    div()
                        .w_16()
                        .text_right()
                        .text_xs()
                        .font_family(mono)
                        .text_color(down_color)
                        .child(format_compact_cn(outflow)),
                ),
        )
}

impl Render for FlowPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let symbol = store.selected_symbol().to_owned();
        if !store.logged_in() {
            return crate::pages::data_login(cx).into_any_element();
        }
        if symbol.is_empty() || store.selected_supports_constituents() {
            return crate::pages::data_empty("暂无资金流向数据", cx).into_any_element();
        }
        if self.symbol != symbol {
            let panel = cx.entity().downgrade();
            let target = symbol.clone();
            cx.defer(move |cx| {
                let _ = panel.update(cx, |panel, cx| panel.load(target, cx));
            });
        }
        let flow = match self.flow.as_ref().filter(|_| self.symbol == symbol) {
            Some(Ok(flow)) => flow,
            Some(Err(error)) => {
                return v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .p_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().danger)
                            .child(format!("资金流向加载失败：{error}")),
                    )
                    .into_any_element();
            }
            None => return crate::pages::data_empty("正在加载资金流向…", cx).into_any_element(),
        };
        let mono = cx.theme().mono_font_family.clone();
        let (up_color, down_color) = up_down_colors(&symbol, cx);

        let in_l = parse_amount(&flow.inflow_large);
        let in_m = parse_amount(&flow.inflow_medium);
        let in_s = parse_amount(&flow.inflow_small);
        let out_l = parse_amount(&flow.outflow_large);
        let out_m = parse_amount(&flow.outflow_medium);
        let out_s = parse_amount(&flow.outflow_small);

        let total_in = in_l + in_m + in_s;
        let total_out = out_l + out_m + out_s;
        let net_total = total_in - total_out;
        let net_color = change_color(net_total, &symbol, cx);
        let max_val = [in_l, in_m, in_s, out_l, out_m, out_s]
            .into_iter()
            .fold(1.0_f64, f64::max);

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(
                // 净流入总览条
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .justify_between()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(summary_col(
                        "总流入",
                        format_compact_cn(total_in),
                        up_color,
                        mono.clone(),
                        cx,
                    ))
                    .child(summary_col(
                        "总流出",
                        format_compact_cn(total_out),
                        down_color,
                        mono.clone(),
                        cx,
                    ))
                    .child(summary_col(
                        "净流入",
                        format!(
                            "{}{}",
                            if net_total > 0.0 { "+" } else { "" },
                            format_compact_cn(net_total)
                        ),
                        net_color,
                        mono.clone(),
                        cx,
                    )),
            )
            .child(
                // 大单 / 中单 / 小单 对比
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_3()
                    .child(render_tier_row("大单", in_l, out_l, max_val, &symbol, cx))
                    .child(render_tier_row("中单", in_m, out_m, max_val, &symbol, cx))
                    .child(render_tier_row("小单", in_s, out_s, max_val, &symbol, cx)),
            )
            .into_any_element()
    }
}

fn summary_col(
    label: &'static str,
    value: String,
    value_color: Hsla,
    mono: SharedString,
    cx: &App,
) -> impl IntoElement {
    v_flex()
        .gap_0p5()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(
            div()
                .text_xs()
                .font_family(mono)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(value_color)
                .child(value),
        )
}
