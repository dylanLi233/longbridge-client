//! 个股右侧栏「wiki 全景」面板（官方面板名 `wiki`）。
//!
//! 与财务中心的分界：financial-hub 讲「这家公司财务怎么样」，
//! wiki 讲「它在行业里处于什么位置 + 历史派息 + 未来一致预期」。
//! 数据源 `store::wiki`（2026-11-30 实测见文件头注释）。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::Button,
    dock::{Panel, PanelControl},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::*;

use crate::store::{QuoteStoreEntity, QuoteStoreUiEvent, RemoteData, StockWiki};

pub struct WikiPanel {
    store: Entity<QuoteStoreEntity>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for WikiPanel {}

impl Focusable for WikiPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl gpui_kit::base::dock::Panel for WikiPanel {
    fn panel_name(&self) -> &'static str {
        "wiki"
    }
}

impl Panel for WikiPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("全景".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "全景"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Menu)
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl WikiPanel {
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

        store.update(cx, |store, cx| store.load_wiki(cx));

        Self {
            store,
            focus_handle,
            _subscriptions: vec![sub],
        }
    }

}

/// 大数转「亿 / 万」
fn fmt_yi(raw: &str) -> String {
    raw.parse::<f64>()
        .map(|value| {
            if value.abs() >= 1e8 {
                format!("{:.0} 亿", value / 1e8)
            } else if value.abs() >= 1e4 {
                format!("{:.0} 万", value / 1e4)
            } else {
                format!("{value:.0}")
            }
        })
        .unwrap_or_else(|_| raw.to_owned())
}

impl Render for WikiPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // owned 快照：先取走数据与选中标的，释放 store 读锁，避免与 &mut cx 冲突
        let (state, selected_symbol) = {
            let store = self.store.read(cx);
            (store.wiki_snapshot(), store.selected_symbol().to_string())
        };
        let mono = cx.theme().mono_font_family.clone();
        let muted = cx.theme().muted_foreground;

        let body = match &state {
            RemoteData::Idle | RemoteData::Loading => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(div().text_xs().text_color(muted).child("正在加载全景数据…"))
                .into_any_element(),
            RemoteData::LoginRequired => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(div().text_xs().text_color(muted).child("登录后查看全景数据"))
                .into_any_element(),
            RemoteData::Failed => {
                let store = self.store.clone();
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(div().text_xs().text_color(muted).child("全景数据加载失败"))
                    .child(
                        Button::new("wiki-retry")
                            .xsmall()
                            .outline()
                            .label("重试")
                            .on_click(move |_, _, cx| {
                                store.update(cx, |store, cx| store.retry_wiki(cx));
                            }),
                    )
                    .into_any_element()
            }
            RemoteData::Ready(wiki) => {
                let sections = render_wiki(wiki, &selected_symbol, &mono, cx);
                if sections.is_empty() {
                    v_flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .child(div().text_xs().text_color(muted).child("暂无全景数据"))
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

fn render_wiki(
    wiki: &StockWiki,
    selected_symbol: &str,
    mono: &SharedString,
    cx: &mut Context<WikiPanel>,
) -> Vec<AnyElement> {
    let muted = cx.theme().muted_foreground;
    let mut sections = Vec::new();

    // ---- 一致预期（未来几个季度）----
    if !wiki.consensus.is_empty() {
        let mut card = v_flex().w_full().border_b_1().border_color(cx.theme().border);
        card = card.child(section_header("一致预期（营收）", cx));
        for period in wiki.consensus.iter().take(6) {
            let Some(period_text) = &period.period_text else { continue };
            // 已发布期显示实际值，未发布期显示预估值
            let released = period.released("revenue");
            let value = if released {
                period.actual("revenue").or_else(|| period.estimate("revenue"))
            } else {
                period.estimate("revenue")
            }
            .map(fmt_yi)
            .unwrap_or_else(|| "—".into());
            let color = if released {
                cx.theme().foreground
            } else {
                cx.theme().muted_foreground
            };
            let label = format!("{}{}", period_text, if released { " 实际" } else { " 预期" });
            card = card.child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_0p5()
                    .justify_between()
                    .text_xs()
                    .child(div().text_color(muted).child(label))
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_color(color)
                            .child(value),
                    ),
            );
        }
        sections.push(card.into_any_element());
    }

    // ---- 行业市值对比（当前标的排位 + 前 5 名）----
    if let Some(peers) = &wiki.industry_peers {
        let counter_now = lb_client::desktop_counter_id(selected_symbol);
        let mut card = v_flex().w_full().border_b_1().border_color(cx.theme().border);
        card = card.child(section_header("行业市值对比", cx));

        let total = peers.stocks.len();
        let rank = peers
            .stocks
            .iter()
            .position(|row| row.counter_id == counter_now)
            .map(|ix| ix + 1);
        if let Some(rank) = rank {
            card = card.child(kv_row(
                "本公司排位",
                &format!("第 {rank}/{total}"),
                mono,
                cx,
            ));
        }
        for (ix, row) in peers.stocks.iter().take(5).enumerate() {
            let cap = row
                .market_cap
                .as_deref()
                .map(fmt_yi)
                .unwrap_or_else(|| "—".into());
            let is_self = row.counter_id == counter_now;
            let name = if is_self {
                format!("▶ {}", row.name)
            } else {
                row.name.clone()
            };
            card = card.child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_0p5()
                    .justify_between()
                    .text_xs()
                    .child(
                        div()
                            .text_color(if is_self {
                                cx.theme().foreground
                            } else {
                                muted_color(cx)
                            })
                            .child(format!("{}. {}", ix + 1, name)),
                    )
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_color(if is_self {
                                cx.theme().foreground
                            } else {
                                muted_color(cx)
                            })
                            .child(cap),
                    ),
            );
        }
        sections.push(card.into_any_element());
    }

    // ---- 历史派息 ----
    if !wiki.dividends.is_empty() {
        let mut card = v_flex().w_full().border_b_1().border_color(cx.theme().border);
        card = card.child(section_header("历史派息", cx));
        for record in wiki.dividends.iter().take(6) {
            let desc = record.desc.clone().unwrap_or_default();
            let ex_date = record.ex_date.clone().unwrap_or_default();
            card = card.child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_0p5()
                    .justify_between()
                    .text_xs()
                    .child(div().text_color(muted).child(ex_date))
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_color(cx.theme().foreground)
                            .child(desc),
                    ),
            );
        }
        sections.push(card.into_any_element());
    }

    sections
}

fn muted_color(cx: &App) -> Hsla {
    cx.theme().muted_foreground
}
