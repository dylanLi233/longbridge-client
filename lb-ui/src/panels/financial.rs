//! 个股右侧栏「财务中心」面板（官方面板名 `financial-hub`）。
//!
//! 数据源 `store::financial`（stock-info 接口族，2026-11-30 实测全 200）。
//! 分块展示：评级 / 最新财报速览 / 行业排名 / 股东回报，某块缺失不影响
//! 其它块 —— 接口各自独立，官方也是分块加载。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::Button,
    dock::{Panel, PanelControl},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::*;

use serde_json::Value;

use crate::store::{FinancialHub, QuoteStoreEntity, QuoteStoreUiEvent, RemoteData};

pub struct FinancialHubPanel {
    store: Entity<QuoteStoreEntity>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for FinancialHubPanel {}

impl Focusable for FinancialHubPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl gpui_kit::base::dock::Panel for FinancialHubPanel {
    fn panel_name(&self) -> &'static str {
        "financial-hub"
    }
}

impl Panel for FinancialHubPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("财务".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "财务"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Menu)
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl FinancialHubPanel {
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

        // 首帧发请求，不等用户点开 tab
        store.update(cx, |store, cx| store.load_financial_hub(cx));

        Self {
            store,
            focus_handle,
            _subscriptions: vec![sub],
        }
    }

}

/// 数值格式化：大数转「亿 / 万」，小数原样。
fn fmt_cn_number(raw: &str) -> String {
    if let Ok(value) = raw.parse::<f64>() {
        let abs = value.abs();
        if abs >= 1e12 {
            return format!("{:.2} 万亿", value / 1e12);
        }
        if abs >= 1e8 {
            return format!("{:.1} 亿", value / 1e8);
        }
        if abs >= 1e4 {
            return format!("{:.1} 万", value / 1e4);
        }
        return format!("{value:.2}");
    }
    raw.to_owned()
}

impl Render for FinancialHubPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 先取走 owned 快照，释放 store 读锁，后面才能用 &mut cx 渲染
        let state = self.store.read(cx).financial_hub_snapshot();
        let mono = cx.theme().mono_font_family.clone();
        let muted = cx.theme().muted_foreground;

        let body = match &state {
            RemoteData::Idle | RemoteData::Loading => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(div().text_xs().text_color(muted).child("正在加载财务数据…"))
                .into_any_element(),
            RemoteData::LoginRequired => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(div().text_xs().text_color(muted).child("登录后查看财务数据"))
                .into_any_element(),
            RemoteData::Failed => {
                let store = self.store.clone();
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(div().text_xs().text_color(muted).child("财务数据加载失败"))
                    .child(
                        Button::new("finhub-retry")
                            .xsmall()
                            .outline()
                            .label("重试")
                            .on_click(move |_, _, cx| {
                                store.update(cx, |store, cx| store.retry_financial_hub(cx));
                            }),
                    )
                    .into_any_element()
            }
            RemoteData::Ready(hub) => {
                let sections = render_hub(hub, &mono, cx);
                if sections.is_empty() {
                    v_flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .child(div().text_xs().text_color(muted).child("暂无财务数据"))
                        .into_any_element()
                } else {
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scrollbar()
                        .children(sections)
                        .into_any_element()
                }
            }
        };

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .overflow_hidden()
            .child(body)
    }
}

fn section_header(title: &str, cx: &App) -> Div {
    div()
        .w_full()
        .px_3()
        .pt_2()
        .pb_1()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(title.to_owned())
}

fn kv_row(key: &str, value: &str, mono: &SharedString, cx: &App) -> Div {
    h_flex()
        .w_full()
        .px_3()
        .py_0p5()
        .justify_between()
        .text_xs()
        .child(div().text_color(cx.theme().muted_foreground).child(key.to_owned()))
        .child(
            div()
                .font_family(mono.clone())
                .text_color(cx.theme().foreground)
                .child(value.to_owned()),
        )
}

fn render_hub(hub: &FinancialHub, mono: &SharedString, cx: &mut Context<FinancialHubPanel>) -> Vec<AnyElement> {
    let mut sections = Vec::new();

    // ---- 综合评级 ----
    if let Some(ratings) = &hub.ratings {
        let mut card = v_flex().w_full().border_b_1().border_color(cx.theme().border);
        card = card.child(section_header("综合评级", cx));
        if let Some(letter) = &ratings.multi_letter
            && !letter.is_empty()
        {
            let score = ratings
                .multi_score
                .as_ref()
                .and_then(Value::as_f64)
                .map(|v| format!("{v:.2}"))
                .unwrap_or_else(|| "—".into());
            card = card.child(kv_row("综合评级", letter, mono, cx));
            card = card.child(kv_row("综合得分", &score, mono, cx));
        }
        if let (Some(rank), Some(total)) = (ratings.industry_rank, ratings.industry_total) {
            card = card.child(kv_row(
                "评级行业排位",
                &format!("{rank}/{total}"),
                mono,
                cx,
            ));
        }
        if let Some(style) = &ratings.invest_style_description
            && !style.is_empty()
        {
            card = card.child(kv_row("投资风格", style, mono, cx));
        }
        sections.push(card.into_any_element());
    }

    // ---- 最新财报速览 ----
    if let Some(fin) = &hub.latest_fin {
        let mut card = v_flex().w_full().border_b_1().border_color(cx.theme().border);
        let title = fin
            .report_title
            .clone()
            .unwrap_or_else(|| "最新财报".to_owned());
        card = card.child(section_header(&title, cx));

        for (label, metric) in [("营业收入", fin.revenue.as_ref()), ("每股收益", fin.eps.as_ref())]
        {
            let Some(metric) = metric else { continue };
            let actual = metric
                .actual
                .as_deref()
                .map(fmt_cn_number)
                .unwrap_or_else(|| "—".into());
            let yoy = metric
                .actual_yoy
                .as_deref()
                .map(|v| format!("同比 {v:+}%"))
                .unwrap_or_default();
            let beat = metric.beat();
            let color = match beat {
                Some(true) => crate::prefs::up_down_colors("600519.SH", cx).0,
                Some(false) => crate::prefs::up_down_colors("600519.SH", cx).1,
                None => cx.theme().foreground,
            };
            card = card.child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_0p5()
                    .justify_between()
                    .text_xs()
                    .child(div().text_color(cx.theme().muted_foreground).child(label))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_color(color)
                                    .child(actual),
                            )
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_color(color)
                                    .child(yoy),
                            ),
                    ),
            );
        }

        if let Some(desc) = &fin.report_desc
            && !desc.is_empty()
        {
            card = card.child(
                div()
                    .w_full()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(desc.clone()),
            );
        }
        if let Some(upcoming) = fin.upcoming_text() {
            card = card.child(kv_row(&upcoming, "", mono, cx));
        }
        sections.push(card.into_any_element());
    }

    // ---- 行业排名 ----
    if let Some(ranking) = &hub.ranking
        && !ranking.indicators.is_empty()
    {
        let mut card = v_flex().w_full().border_b_1().border_color(cx.theme().border);
        let header = format!(
            "行业排名（{} 家）",
            ranking.total.map(|t| t.to_string()).unwrap_or_default()
        );
        card = card.child(section_header(&header, cx));
        for indicator in &ranking.indicators {
            let name = indicator.name.clone().unwrap_or_default();
            let rank = indicator
                .ranking
                .map(|r| format!("第 {r} 名"))
                .unwrap_or_else(|| "—".into());
            card = card.child(kv_row(&name, &rank, mono, cx));
        }
        sections.push(card.into_any_element());
    }

    // ---- 股东回报 ----
    if let Some(ret) = &hub.shareholder_return {
        let mut card = v_flex().w_full().border_b_1().border_color(cx.theme().border);
        card = card.child(section_header("股东回报", cx));
        if let Some(total) = ret.total_yield() {
            card = card.child(kv_row("总回报率", total, mono, cx));
        }
        if let Some(dividend) = ret.dividend_yield() {
            card = card.child(kv_row("股息率", dividend, mono, cx));
        }
        let history = ret.history();
        if !history.is_empty() {
            card = card.child(section_header("历年总回报", cx));
            for (year, total) in history.iter().rev().take(5) {
                card = card.child(kv_row(year, total, mono, cx));
            }
        }
        sections.push(card.into_any_element());
    }

    // ---- 公司简介 ----
    if let Some(panorama) = &hub.panorama
        && let Some(intro) = panorama.intro()
    {
        let mut card = v_flex().w_full();
        card = card.child(section_header("公司简介", cx));
        card = card.child(
            div()
                .w_full()
                .px_3()
                .pb_2()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(intro.chars().take(120).collect::<String>() + "…"),
        );
        if let Some(industry) = panorama.industry_rank_text() {
            card = card.child(kv_row("所属行业", &industry, mono, cx));
        }
        sections.push(card.into_any_element());
    }

    sections
}
