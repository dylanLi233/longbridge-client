mod activity;

use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::Button,
    dock::{Panel, PanelControl},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use lb_contract::{Depth, PriceLevel};

use crate::{
    prefs::{format_compact_cn, up_down_colors},
    store::{QuoteStoreEntity, QuoteStoreUiEvent},
};

pub struct DepthPanel {
    store: Entity<QuoteStoreEntity>,
    focus_handle: FocusHandle,
    trades_only: bool,
    watchlist: bool,
    trade_columns: usize,
    preview_symbol: Option<String>,
    trades_symbol: String,
    trades_pre_market: bool,
    pre_market_refresh: Option<Task<()>>,
    recent_trades: Option<Result<Vec<lb_client::RecentTrade>, String>>,
    recent_trade_task: Option<Task<()>>,
    activity_symbol: String,
    activity: Option<crate::store::quote_activity::QuoteActivity>,
    activity_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<gpui_kit::base::dock::PanelEvent> for DepthPanel {}

impl Focusable for DepthPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl gpui_kit::base::dock::Panel for DepthPanel {
    fn panel_name(&self) -> &'static str {
        "quotes"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        if !active {
            self.pre_market_refresh = None;
            if self.activity_task.is_some() {
                self.clear_activity();
                cx.notify();
            }
        }
    }
}

impl Panel for DepthPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("行情".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "行情"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Menu)
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl DepthPanel {
    pub fn new(
        store: Entity<QuoteStoreEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let sub = cx.subscribe_in(
            &store,
            window,
            |this, _, ev: &QuoteStoreUiEvent, _, cx| match ev {
                QuoteStoreUiEvent::SelectionChanged if !this.trades_only => {
                    let symbol = this.symbol(this.store.read(cx));
                    let trades_changed = this.trades_symbol != symbol;
                    let activity_changed = this.activity_symbol != symbol;
                    if trades_changed {
                        this.pre_market_refresh = None;
                        this.recent_trades = None;
                        this.recent_trade_task = None;
                    }
                    if activity_changed {
                        this.clear_activity();
                    }
                    cx.notify();
                }
                QuoteStoreUiEvent::SessionChanged => {
                    this.clear_activity();
                    this.pre_market_refresh = None;
                    this.recent_trades = None;
                    this.recent_trade_task = None;
                    if this.preview_symbol.is_some() && this.store.read(cx).logged_in() {
                        this.load_recent_trades(cx);
                    }
                    cx.notify();
                }
                QuoteStoreUiEvent::DepthUpdated
                | QuoteStoreUiEvent::QuotesUpdated
                | QuoteStoreUiEvent::SidePanelsChanged => cx.notify(),
                _ => {}
            },
        );

        Self {
            store,
            focus_handle,
            trades_only: false,
            watchlist: false,
            trade_columns: 1,
            preview_symbol: None,
            trades_symbol: String::new(),
            trades_pre_market: false,
            pre_market_refresh: None,
            recent_trades: None,
            recent_trade_task: None,
            activity_symbol: String::new(),
            activity: None,
            activity_task: None,
            _subscriptions: vec![sub],
        }
    }

    pub(crate) fn for_watchlist(mut self) -> Self {
        self.watchlist = true;
        self
    }

    pub(crate) fn for_screener(
        store: Entity<QuoteStoreEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut panel = Self::new(store, window, cx);
        panel.trades_only = true;
        panel
    }

    pub(crate) fn set_preview_symbol(&mut self, symbol: Option<String>, cx: &mut Context<Self>) {
        if self.preview_symbol == symbol {
            return;
        }
        self.preview_symbol = symbol;
        self.recent_trade_task = None;
        self.recent_trades = None;
        if self.preview_symbol.is_some() && self.store.read(cx).logged_in() {
            self.load_recent_trades(cx);
        } else {
            cx.notify();
        }
    }

    fn symbol<'a>(&'a self, store: &'a QuoteStoreEntity) -> &'a str {
        if self.trades_only {
            self.preview_symbol.as_deref().unwrap_or_default()
        } else {
            store.effective_selected_symbol()
        }
    }

    pub(crate) fn recent_trade_count(&self) -> Option<usize> {
        self.recent_trades.as_ref()?.as_ref().ok().map(Vec::len)
    }

    fn load_recent_trades(&mut self, cx: &mut Context<Self>) {
        if self.recent_trade_task.is_some() {
            return;
        }
        let store = self.store.read(cx);
        let symbol = self.symbol(store).to_owned();
        if symbol.is_empty() || !store.logged_in() {
            return;
        }
        let pre_market = self.is_pre_market(store);
        self.trades_symbol = symbol.clone();
        self.trades_pre_market = pre_market;
        match store.recent_trades(symbol.clone(), pre_market) {
            Ok(receiver) => {
                self.recent_trade_task = Some(cx.spawn(async move |view, cx| {
                    let result = receiver
                        .await
                        .map_err(|_| "行情连接已断开".to_owned())
                        .and_then(|result| result.map_err(|error| error.to_string()));
                    let _ = view.update(cx, |this, cx| {
                        this.recent_trade_task = None;
                        let store = this.store.read(cx);
                        if this.symbol(store) == symbol && this.is_pre_market(store) == pre_market {
                            this.recent_trades = Some(result);
                        }
                        cx.notify();
                    });
                }));
            }
            Err(error) => self.recent_trades = Some(Err(error.to_owned())),
        }
        cx.notify();
    }

    fn is_pre_market(&self, store: &QuoteStoreEntity) -> bool {
        !self.trades_only
            && self.symbol(store) == store.selected_symbol()
            && store.stock_quote_detail().value().and_then(|result| result.as_deref().ok())
                .is_some_and(|detail| detail.is_pre_market())
    }

    fn update_pre_market_refresh(&mut self, pre_market: bool, cx: &mut Context<Self>) {
        if !pre_market {
            self.pre_market_refresh = None;
        } else if self.pre_market_refresh.is_none() {
            let executor = cx.background_executor().clone();
            self.pre_market_refresh = Some(cx.spawn(async move |panel, cx| {
                loop {
                    executor.timer(Duration::from_secs(5)).await;
                    let keep_refreshing = panel.update(cx, |panel, cx| {
                        if !panel.is_pre_market(panel.store.read(cx)) {
                            return false;
                        }
                        panel.load_recent_trades(cx);
                        true
                    });
                    if !keep_refreshing.unwrap_or(false) {
                        break;
                    }
                }
            }));
        }
    }

    fn render_recent_trades(&self, symbol: &str, cx: &Context<Self>) -> impl IntoElement {
        let loading = self.recent_trade_task.is_some();
        let label = match (loading, &self.recent_trades) {
            (true, _) => "查询中…",
            (_, Some(Err(_))) => "重试",
            (_, Some(Ok(_))) => "刷新",
            _ => "查询最新 30 笔",
        };
        let session = self.recent_trades.as_ref().and_then(|result| {
            let trades = result.as_ref().ok()?;
            let session = trades.first()?.trade.trade_session;
            trades.iter().all(|row| row.trade.trade_session == session)
                .then_some(session)
        });
        let title = match session {
            Some(0) => "逐笔成交（盘中）",
            Some(1) => "逐笔成交（盘前）",
            Some(2) => "逐笔成交（盘后）",
            Some(3) => "逐笔成交（夜盘）",
            _ if self.trades_pre_market => "逐笔成交（盘前）",
            _ => "逐笔成交",
        };
        v_flex()
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        Button::new("recent-trades-load")
                            .debug_selector(|| "recent-trades-load".into())
                            .xsmall()
                            .outline()
                            .label(label)
                            .disabled(loading || symbol.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.load_recent_trades(cx))),
                    ),
            )
            .when(!loading || matches!(self.recent_trades, Some(Ok(_))), |panel| match &self.recent_trades {
                None => panel,
                Some(Err(error)) => panel.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .debug_selector(|| "recent-trades-error".into())
                        .child(format!("逐笔成交查询失败：{error}")),
                ),
                Some(Ok(trades)) if trades.is_empty() => panel.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .debug_selector(|| "recent-trades-empty".into())
                        .child("暂无逐笔成交数据"),
                ),
                Some(Ok(trades)) => {
                    let show_exchange = trades.iter().any(|row| row.exchange_id.is_some());
                    let eastern = self.trades_pre_market
                        .then(|| jiff::tz::TimeZone::get("America/New_York").ok()).flatten();
                    let time_label = if eastern.is_some() { "美东时间" } else { "本机时间" };
                    let (up, down) = up_down_colors(symbol, cx);
                    let volume = trades.iter().map(|row| row.trade.volume as f64).sum::<f64>();
                    let amount: Option<f64> = trades.iter().map(|row| {
                        let trade = &row.trade;
                        let price = trade.price.parse::<f64>().ok().filter(|price| price.is_finite())?;
                        Some(price * trade.volume as f64)
                    }).sum();
                    let summary = div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .debug_selector(|| "recent-trades-summary".into())
                        .child(format!(
                            "最近 {} 笔 · 成交量 {} · 成交额 {}",
                            trades.len(),
                            format_compact_cn(volume),
                            amount.map_or_else(|| "—".to_owned(), format_compact_cn)
                        ));
                    let columns = self.trade_columns.min(trades.len());
                    let rows = trades.len() / columns;
                    let extra = trades.len() % columns;
                    panel
                        .child(
                            h_flex()
                                .items_start()
                                .gap_1()
                                .text_xs()
                                .children((0..columns).map(|column| {
                                    let start = column * rows + column.min(extra);
                                    let end = start + rows + usize::from(column < extra);
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .debug_selector(move || {
                                            format!("stock-trade-column-{column}").into()
                                        })
                                        .child(
                                            trade_row(
                                                [
                                                    time_label.into(),
                                                    "成交价".into(),
                                                    "成交量".into(),
                                                ],
                                                ("方向", cx.theme().muted_foreground),
                                                show_exchange.then(|| "交易所".to_owned()),
                                                cx,
                                            )
                                            .bg(cx.theme().secondary)
                                            .text_color(cx.theme().muted_foreground),
                                        )
                                        .children(trades[start..end].iter().map(|row| {
                                            let trade = &row.trade;
                                            let time = if trade.timestamp >= 100_000_000_000 {
                                                chrono::DateTime::from_timestamp_millis(
                                                    trade.timestamp,
                                                )
                                            } else {
                                                chrono::DateTime::from_timestamp(trade.timestamp, 0)
                                            }
                                            .map_or_else(
                                                || "—".to_owned(),
                                                |time| match &eastern {
                                                    Some(zone) => jiff::Timestamp::from_second(time.timestamp())
                                                        .map_or_else(|_| "—".to_owned(), |timestamp| {
                                                            zone.to_datetime(timestamp).strftime("%H:%M:%S").to_string()
                                                        }),
                                                    None => time.with_timezone(&chrono::Local).format("%H:%M:%S").to_string(),
                                                },
                                            );
                                            trade_row(
                                                [
                                                    time,
                                                    trade.price.clone(),
                                                    trade.volume.to_string(),
                                                ],
                                                match trade.direction {
                                                    0 => ("◆", cx.theme().muted_foreground),
                                                    1 => ("▼", down),
                                                    2 => ("▲", up),
                                                    _ => ("—", cx.theme().muted_foreground),
                                                },
                                                show_exchange.then(|| row.exchange_name().map_or_else(
                                                    || row.exchange_id.map_or_else(|| "—".to_owned(), |id| format!("#{id}")),
                                                    str::to_owned,
                                                )),
                                                cx,
                                            )
                                        }))
                                })),
                        )
                        .child(summary)
                }
            })
    }
}

fn trade_row(
    values: [String; 3],
    (direction, color): (&'static str, Hsla),
    exchange: Option<String>,
    cx: &App,
) -> Div {
    h_flex()
        .w_full()
        .h_5()
        .gap_0p5()
        .px_1p5()
        .font_family(cx.theme().mono_font_family.clone())
        .children(values.into_iter().zip([3.75, 3.125, 2.625]).enumerate().map(|(ix, (value, width))| {
            div()
                .flex_1()
                .min_w(rems(width))
                .truncate()
                .when(ix > 0, |cell| cell.text_right())
                .child(value)
        }))
        .child(
            div()
                .w(rems(1.625))
                .flex_shrink_0()
                .text_center()
                .text_color(color)
                .child(direction),
        )
        .children(exchange.map(|name| {
            div()
                .w(rems(3.375))
                .flex_shrink_0()
                .truncate()
                .text_right()
                .child(name)
        }))
}

fn render_side_row(
    id: ElementId,
    rank: usize,
    level: Option<&PriceLevel>,
    max_vol: i64,
    (side_color, side_tint): (Hsla, Hsla),
    is_bid: bool,
    cx: &App,
) -> impl IntoElement {
    let mono = cx.theme().mono_font_family.clone();
    let badge_fg = cx.theme().primary_foreground;
    let vol = level.map(|l| l.volume).unwrap_or(0);
    let price = level
        .map(|l| l.price.clone())
        .unwrap_or_else(|| "--".to_string());
    let ratio = if max_vol > 0 && vol > 0 {
        (vol as f32 / max_vol as f32).clamp(0.06, 1.0)
    } else {
        0.0
    };

    div()
        .id(id)
        .relative()
        .w_full()
        .h_5()
        .px_2()
        .flex()
        .items_center()
        .child(
            // 挂单量占比背景条（买盘靠右展开，卖盘靠左展开，对照长桥五档视觉）
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .when(is_bid, |d| d.right_0())
                .when(!is_bid, |d| d.left_0())
                .w(relative(ratio))
                .bg(side_tint),
        )
        .child(
            h_flex()
                .relative()
                .w_full()
                .justify_between()
                .items_center()
                .gap_1()
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(
                            div()
                                .size_3p5()
                                .rounded(cx.theme().radius)
                                .bg(side_color)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .font_family(mono.clone())
                                .text_color(badge_fg)
                                .child(rank.to_string()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_family(mono.clone())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(side_color)
                                .child(price),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .font_family(mono)
                        .text_color(cx.theme().foreground)
                        .child(if vol > 0 {
                            format_compact_cn(vol as f64)
                        } else {
                            "--".to_string()
                        }),
                ),
        )
}

impl Render for DepthPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        if !store.logged_in() {
            return crate::pages::data_login(cx).into_any_element();
        }
        let symbol = self.symbol(store).to_owned();
        if self.trades_only {
            return self.render_recent_trades(&symbol, cx).into_any_element();
        }
        let pre_market = self.is_pre_market(store);
        if self.trades_pre_market != pre_market {
            self.trades_pre_market = pre_market;
            self.recent_trade_task = None;
            self.recent_trades = None;
        }
        self.update_pre_market_refresh(pre_market, cx);
        if !symbol.is_empty() && self.recent_trades.is_none() && self.recent_trade_task.is_none() {
            let panel = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = panel.update(cx, |panel, cx| {
                    if panel.recent_trades.is_none() {
                        panel.load_recent_trades(cx);
                    }
                });
            });
        }
        let counter = lb_client::desktop_counter_id(&symbol);
        let shows_activity = counter.starts_with("ST/") && !symbol.is_empty();
        if shows_activity && self.activity_symbol != symbol {
            let panel = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = panel.update(cx, |view, cx| view.load_activity(cx));
            });
        }
        let store = self.store.read(cx);
        let live = store
            .depth_for(&symbol)
            .filter(|depth| !depth.bids.is_empty() || !depth.asks.is_empty());
        let detail = store.stock_quote_detail().value();
        let snapshot = detail.and_then(|result| result.as_ref().ok());
        let snapshot_depth = snapshot.map(|detail| detail.depth());
        let depth = live.map(AsRef::as_ref).or(snapshot_depth.as_ref());
        let levels = depth.map_or(0, |depth| depth.bids.len().max(depth.asks.len()).min(5));
        let title = if live.is_some() {
            "实时盘口"
        } else {
            snapshot
                .and_then(|detail| detail.depth_label())
                .unwrap_or("盘口")
        };
        let columns = self.trade_columns;
        let show_exchange = self.recent_trades.as_ref().and_then(|result| result.as_ref().ok())
            .is_some_and(|rows| rows.iter().any(|row| row.exchange_id.is_some()));
        let minimum_column_width = if show_exchange { 16. } else { 12. };
        let weak = cx.entity().downgrade();
        v_flex()
            .id("depth-with-trades")
            .test_support()
            .role(Role::Group)
            .aria_label("行情内容")
            .debug_selector(|| "depth-with-trades".into())
            .size_full()
            .min_h_0()
            .on_prepaint(move |bounds, window, cx| {
                let width = bounds.size.width / window.rem_size();
                let next = if width >= minimum_column_width * 3. {
                    3
                } else if width >= minimum_column_width * 2. {
                    2
                } else {
                    1
                };
                if next != columns {
                    window.defer(cx, move |_, cx| {
                        let _ = weak.update(cx, |view, cx| {
                            if view.trade_columns != next {
                                view.trade_columns = next;
                                cx.notify();
                            }
                        });
                    });
                }
            })
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title.to_owned()),
                    )
                    .child(render_depth_levels(&symbol, depth, levels, cx))
                    .when_some(
                        detail
                            .and_then(|result| result.as_ref().err())
                            .filter(|_| live.is_none()),
                        |panel, error| {
                            panel.child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .text_color(cx.theme().danger)
                                    .child(error.clone()),
                            )
                        },
                    ),
            )
            .child(self.render_recent_trades(&symbol, cx))
            .when(shows_activity, |panel| panel.child(self.render_activity(&symbol, &counter, cx)))
            .into_any_element()
    }
}

pub(crate) fn render_depth_levels(
    symbol: &str,
    depth: Option<&Depth>,
    levels: usize,
    cx: &App,
) -> AnyElement {
    let mono = cx.theme().mono_font_family.clone();
    let (up_color, down_color) = up_down_colors(symbol, cx);
    let (up_bg, down_bg) = crate::prefs::up_down_colors_soft(symbol, cx);

    let Some(depth) = depth else {
        return v_flex()
            .w_full()
            .min_h_10()
            .items_center()
            .justify_center()
            .bg(cx.theme().background)
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("暂未收到盘口数据"),
            )
            .into_any_element();
    };

    let bid_sum: i64 = depth.bids.iter().map(|b| b.volume.max(0)).sum();
    let ask_sum: i64 = depth.asks.iter().map(|a| a.volume.max(0)).sum();
    let total = bid_sum + ask_sum;
    if total == 0 {
        return crate::pages::data_empty("暂无买卖挂单", cx).into_any_element();
    }
    let bid_ratio = bid_sum as f32 / total as f32;
    let ask_ratio = ask_sum as f32 / total as f32;
    let max_vol = depth
        .asks
        .iter()
        .chain(depth.bids.iter())
        .map(|l| l.volume)
        .max()
        .unwrap_or(1);

    v_flex()
        .w_full()
        .bg(cx.theme().background)
        .child(
            v_flex()
                .debug_selector(|| "depth-imbalance".into())
                .child(
                    h_flex()
                        .text_xs()
                        .font_family(mono)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px_2()
                                .py_0p5()
                                .bg(up_bg)
                                .text_color(up_color)
                                .truncate()
                                .child(format!("买盘 {:.2}%", bid_ratio * 100.)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px_2()
                                .py_0p5()
                                .bg(down_bg)
                                .text_color(down_color)
                                .text_right()
                                .truncate()
                                .child(format!("卖盘 {:.2}%", ask_ratio * 100.)),
                        ),
                )
                .child(
                    h_flex()
                        .h_0p5()
                        .w_full()
                        .bg(down_color)
                        .child(div().h_full().w(relative(bid_ratio)).bg(up_color)),
                ),
        )
        .child(
            // 左右并排五档：左列 买1~买5 | 右列 卖1~卖5（对照长桥截图）
            h_flex()
                .items_stretch()
                .w_full()
                .py_1()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .border_r_1()
                        .border_color(cx.theme().border.opacity(0.6))
                        .children((0..levels).map(|ix| {
                            render_side_row(
                                ElementId::Name(SharedString::from(format!(
                                    "depth-bid-{symbol}-{ix}"
                                ))),
                                ix + 1,
                                depth.bids.get(ix),
                                max_vol,
                                (up_color, up_bg),
                                true,
                                cx,
                            )
                        })),
                )
                .child(v_flex().flex_1().min_w_0().children((0..levels).map(|ix| {
                    render_side_row(
                        ElementId::Name(SharedString::from(format!("depth-ask-{symbol}-{ix}"))),
                        ix + 1,
                        depth.asks.get(ix),
                        max_vol,
                        (down_color, down_bg),
                        false,
                        cx,
                    )
                }))),
        )
        .into_any_element()
}
