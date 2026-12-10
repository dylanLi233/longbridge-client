//! 个股右侧栏「行情详情」面板（官方面板名 `quote-detail`）。
//!
//! 官方面板只有这一个面板独占右栏上半部分（`sizes: [449.67, 533.33]`），
//! 内容是当前标的的完整报价字段表：最新价、涨跌、今开/昨收、最高/最低、
//! 成交量/成交额、以及按市场不同的补充项。

use gpui_kit::base::ElementExt as _;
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

use crate::{
    prefs::{
        change_color, format_change_percent, format_compact_cn, market_badge, trade_status_label,
    },
    store::{QuoteStoreEntity, QuoteStoreUiEvent, RemoteData, STOCK_QUOTE_DETAIL_REFRESH, ScreenerQuoteDetail},
};

pub struct QuoteDetailPanel {
    store: Entity<QuoteStoreEntity>,
    focus_handle: FocusHandle,
    field_columns: usize,
    refresh_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for QuoteDetailPanel {}

impl Focusable for QuoteDetailPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl gpui_kit::base::dock::Panel for QuoteDetailPanel {
    fn panel_name(&self) -> &'static str {
        "quote-detail"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn set_active(&mut self, active: bool, _: &mut Window, _: &mut Context<Self>) {
        if !active {
            self.refresh_task = None;
        }
    }
}

impl Panel for QuoteDetailPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("行情详情".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "行情详情"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Menu)
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl QuoteDetailPanel {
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
                QuoteStoreUiEvent::QuotesUpdated
                | QuoteStoreUiEvent::SelectionChanged
                | QuoteStoreUiEvent::SessionChanged
                | QuoteStoreUiEvent::SidePanelsChanged => {
                    cx.notify();
                }
                _ => {}
            },
        );
        Self {
            store,
            focus_handle,
            field_columns: 1,
            refresh_task: None,
            _subscriptions: vec![sub],
        }
    }

    fn quote_error(
        &self,
        state: &RemoteData<Result<Box<ScreenerQuoteDetail>, String>>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let error = match state {
            RemoteData::Ready(Err(error)) => error.as_str(),
            RemoteData::Failed => "行情连接已断开",
            _ => return None,
        };
        Some(
            v_flex()
                .px_3()
                .py_1()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .whitespace_normal()
                        .text_color(cx.theme().danger)
                        .child(error.to_owned()),
                )
                .child(
                    Button::new("stock-quote-retry")
                        .xsmall()
                        .outline()
                        .label("重试行情")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store
                                .update(cx, |store, cx| store.load_stock_quote_detail(true, cx));
                        })),
                ),
        )
    }
}

fn detail_row(label: &'static str, value: &str, color: Hsla, cx: &App) -> Div {
    h_flex()
        .w_full()
        .h_5()
        .gap_1()
        .justify_between()
        .text_xs()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_right()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(color)
                .debug_selector(move || format!("stock-quote-value-{label}").into())
                .child(value.to_owned()),
        )
}

fn extended_hours_row(detail: &ScreenerQuoteDetail, symbol: &str, cx: &App) -> Option<Div> {
    let (session, price, timestamp, close) = detail.extended_hours_quote()?;
    let timestamp = jiff::Timestamp::from_second(timestamp).ok()?;
    let ny = jiff::tz::TimeZone::get("America/New_York").ok()?;
    let eastern = ny.to_datetime(timestamp);
    let time = eastern.strftime("%H:%M:%S");
    let change = close.map(|close| price - close);
    let amount_color = change.map_or(cx.theme().foreground, |change| change_color(change, symbol, cx));

    Some(h_flex()
        .gap_2()
        .flex_wrap()
        .items_baseline()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .debug_selector(|| "stock-quote-extended-hours".into())
        .child(session)
        .child(
            h_flex()
                .gap_2()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(amount_color)
                .child(format!("{price:.3}"))
                .when_some(close.zip(change), |row, (close, change)| {
                    row.child(format!("{change:+.3}  {:+.2}%", change / close * 100.))
                }),
        )
        .child(format!("{time} 美东")))
}

fn quote_value(value: &str) -> String {
    if value.is_empty() {
        "—".to_owned()
    } else {
        value.to_owned()
    }
}

fn parse(raw: &str) -> Option<f64> {
    raw.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

impl Render for QuoteDetailPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let symbol = store.selected_symbol().to_string();
        if store.logged_in()
            && !symbol.is_empty()
            && !symbol.starts_with("IX/")
            && matches!(
                store.stock_quote_detail(),
                RemoteData::Idle | RemoteData::LoginRequired
            )
        {
            let store = self.store.clone();
            cx.defer(move |cx| {
                store.update(cx, |store, cx| store.load_stock_quote_detail(false, cx))
            });
        }
        let store = self.store.read(cx);
        let track_extended_hours = store.logged_in() && lb_client::desktop_counter_id(&symbol).starts_with("ST/US/");
        if track_extended_hours && self.refresh_task.is_none() {
            let executor = cx.background_executor().clone();
            self.refresh_task = Some(cx.spawn(async move |panel, cx| {
                loop {
                    executor.timer(STOCK_QUOTE_DETAIL_REFRESH).await;
                    if panel.update(cx, |panel, cx| {
                        panel.store.update(cx, QuoteStoreEntity::refresh_us_stock_quote_detail);
                    }).is_err() {
                        break;
                    }
                }
            }));
        } else if !track_extended_hours {
            self.refresh_task = None;
        }
        let state = store.stock_quote_detail();
        let detail = state.value().and_then(|result| result.as_deref().ok());
        let quote = store.selected_quote().cloned().or_else(|| {
            let detail = detail?;
            let last_done = detail.last_done.clone()?;
            let prev_close = detail.prev_close.clone().unwrap_or_default();
            let change = parse(&last_done)
                .zip(parse(&prev_close))
                .filter(|(_, prev)| *prev > 0.)
                .map(|(price, prev)| (price - prev, price / prev - 1.));
            Some(lb_contract::Quote {
                symbol: symbol.clone(),
                last_done,
                prev_close,
                open: detail.open.clone().unwrap_or_default(),
                high: detail.high.clone().unwrap_or_default(),
                low: detail.low.clone().unwrap_or_default(),
                change: change
                    .map(|(amount, _)| amount.to_string())
                    .unwrap_or_default(),
                change_percent: change
                    .map(|(_, ratio)| ratio.to_string())
                    .unwrap_or_default(),
                ..Default::default()
            })
        });
        let mono = cx.theme().mono_font_family.clone();
        let badge = market_badge(&symbol);
        let panel = v_flex()
            .id("quote-detail-panel")
            .debug_selector(|| "quote-detail-panel".into())
            .size_full()
            .bg(cx.theme().background);

        let Some(quote) = quote else {
            let empty = if store.logged_in() {
                crate::pages::data_empty(
                    if state.is_loading() {
                        "正在加载行情…"
                    } else {
                        "暂无行情数据"
                    },
                    cx,
                )
            } else {
                crate::pages::data_login(cx)
            };
            return panel
                .child(empty)
                .children(self.quote_error(state, cx))
                .into_any_element();
        };

        let change = parse(&quote.change);
        let change_pct = parse(&quote.change_percent);
        let price_color =
            change_pct.map_or(cx.theme().foreground, |pct| change_color(pct, &symbol, cx));
        let prev_close = parse(&quote.prev_close);

        // 涨跌额展示：接口给的是绝对值，前面补正负号
        let change_text = match (change, change_pct) {
            (Some(change), Some(_)) => format!(
                "{change:+.2}   {}",
                format_change_percent(&quote.change_percent)
            ),
            (Some(change), None) => format!("{change:+.2}"),
            _ => "—".to_owned(),
        };
        // 振幅 = (最高 - 最低) / 昨收，官方「行情详情」里也有这一项
        let amplitude = match (parse(&quote.high), parse(&quote.low), prev_close) {
            (Some(high), Some(low), Some(prev)) if prev > 0.0 => Some((high - low) / prev * 100.0),
            _ => None,
        };

        let foreground = cx.theme().foreground;
        let relative_to_close = |value: &str| {
            parse(value)
                .zip(prev_close)
                .map_or(foreground, |(value, prev)| {
                    change_color(value - prev, &symbol, cx)
                })
        };
        let mut prices = vec![
            (
                "今开",
                quote_value(&quote.open),
                relative_to_close(&quote.open),
            ),
            (
                "最高",
                quote_value(&quote.high),
                relative_to_close(&quote.high),
            ),
            (
                "最低",
                quote_value(&quote.low),
                relative_to_close(&quote.low),
            ),
            ("昨收", quote_value(&quote.prev_close), foreground),
        ];
        let metrics = detail.map(|detail| detail.metrics(parse(&quote.last_done)));
        let add_metrics = |labels: &[&str], fields: &mut Vec<_>| {
            if let Some(metrics) = &metrics {
                fields.extend(labels.iter().filter_map(|label| {
                    let &(label, value) = metrics.iter().find(|(name, _)| name == label)?;
                    let value = value?;
                    let text = match label {
                        "总市值" | "流通市值" => format_compact_cn(value),
                        "股息率" | "换手率" => format!("{value:.2}%"),
                        _ => format!("{value:.2}"),
                    };
                    Some((label, text, foreground))
                }));
            }
        };
        add_metrics(&["52 周高", "52 周低"], &mut prices);
        let mut activity = vec![
            ("成交量", format_compact_cn(quote.volume as f64), foreground),
            ("成交额", format_compact_cn(quote.turnover), foreground),
        ];
        add_metrics(&["总市值", "流通市值", "时段均价"], &mut activity);
        let mut valuation = Vec::new();
        add_metrics(&["市盈率 (TTM)", "市净率", "股息率"], &mut valuation);
        if let Some(detail) = detail {
            let [total_shares, circulating_shares, eps, bps] = detail.stock_quote_fundamentals();
            activity.extend([total_shares, circulating_shares].into_iter().filter_map(
                |(label, value)| Some((label, format!("{}股", format_compact_cn(value?)), foreground)),
            ));
            valuation.extend([eps, bps].into_iter().filter_map(
                |(label, value)| Some((label, format!("{:.2}", value?), foreground)),
            ));
        }
        let mut trading = Vec::new();
        add_metrics(&["量比", "换手率"], &mut trading);
        if let Some(amplitude) = amplitude {
            trading.push(("振幅", format!("{amplitude:.2}%"), foreground));
        }
        if let Some(currency) = detail.and_then(|detail| detail.currency.as_ref()) {
            trading.push(("币种", currency.clone(), foreground));
        }
        let groups = [
            prices.as_slice(),
            activity.as_slice(),
            valuation.as_slice(),
            trading.as_slice(),
        ];
        let columns = self.field_columns;
        let column_groups: &[&[usize]] = match columns {
            4 => &[&[0], &[1], &[2], &[3]],
            3 => &[&[0], &[1], &[2, 3]],
            2 => &[&[0, 3], &[1, 2]],
            _ => &[&[0, 1, 2, 3]],
        };
        let ticker = symbol.rsplit('/').next().unwrap_or(&symbol);
        let ticker = ticker.strip_suffix(&format!(".{badge}")).unwrap_or(ticker);
        let weak = cx.entity().downgrade();
        panel
            .overflow_hidden()
            .on_prepaint(move |bounds, window, cx| {
                let width = bounds.size.width / window.rem_size();
                let next = if width >= 40. {
                    4
                } else if width >= 29. {
                    3
                } else if width >= 20. {
                    2
                } else {
                    1
                };
                if next != columns {
                    window.defer(cx, move |_, cx| {
                        let _ = weak.update(cx, |view, cx| {
                            if view.field_columns != next {
                                view.field_columns = next;
                                cx.notify();
                            }
                        });
                    });
                }
            })
            // 头部：名称、代码和价格
            .child(
                v_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().foreground)
                                    .truncate()
                                    .child(if quote.name.is_empty() {
                                        ticker.to_owned()
                                    } else {
                                        quote.name.clone()
                                    }),
                            )
                            .when(!quote.name.is_empty(), |header| {
                                header.child(
                                    div()
                                        .text_xs()
                                        .font_family(mono.clone())
                                        .text_color(cx.theme().muted_foreground)
                                        .child(ticker.to_owned()),
                                )
                            })
                            .child(
                                // 市场徽标：官方每个标的都带交易所标签
                                div()
                                    .px_1()
                                    .rounded(cx.theme().radius)
                                    .bg(cx.theme().secondary)
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(badge),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_baseline()
                            .gap_2()
                            .font_family(mono.clone())
                            .text_color(price_color)
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(FontWeight::BOLD)
                                    .debug_selector(|| "stock-quote-last".into())
                                    .child(quote_value(&quote.last_done)),
                            )
                            .child(div().min_w_0().truncate().text_xs().child(change_text)),
                    )
                    .children(detail.and_then(|detail| extended_hours_row(detail, &symbol, cx)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(
                                detail
                                    .and_then(|detail| detail.status_desc.as_ref())
                                    .map(|status| status.status_desc.clone())
                                    .filter(|status| !status.is_empty())
                                    .unwrap_or_else(|| {
                                        trade_status_label(quote.trade_status).to_owned()
                                    }),
                            ),
                    ),
            )
            // 字段表
            .child(
                v_flex()
                    .id("quote-detail-fields")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(
                        h_flex().items_start().gap_3().px_3().py_2().children(
                            column_groups
                                .iter()
                                .enumerate()
                                .map(|(column, group_indices)| {
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .debug_selector(move || {
                                            format!("stock-quote-column-{column}").into()
                                        })
                                        .children(
                                            group_indices
                                                .iter()
                                                .flat_map(|&group| groups[group])
                                                .map(|(label, value, color)| {
                                                    detail_row(label, value, *color, cx)
                                                }),
                                        )
                                }),
                        ),
                    )
                    .children(self.quote_error(state, cx)),
            )
            .into_any_element()
    }
}
