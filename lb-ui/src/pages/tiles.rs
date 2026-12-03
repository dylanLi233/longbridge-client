//! 自定义工作台及其报价网格与可编辑画布。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    dock::{DockAreaState, PanelInfo, PanelState},
    grid_layout::{GridArea, GridItem, GridLayoutEvent, GridLayoutState, grid_layout},
    h_flex,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{
    layout_store::LayoutPage,
    prefs::{
        avatar_color, change_color, format_change_percent, market_badge, parse_change_percent,
    },
    store::{QuoteStoreEntity, QuoteStoreUiEvent},
};

#[derive(Debug, Clone)]
pub enum TilesViewEvent {
    OpenStock(String),
    LayoutChanged,
}

const DEFAULT_COLUMNS: usize = 4;
const COLUMN_OPTIONS: [usize; 3] = [2, 3, 4];
const CANVAS_COLUMNS: usize = 8;
const MAX_CANVAS_CARDS: usize = 16;

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
enum LayoutMode {
    Quotes,
    Canvas,
}

impl LayoutMode {
    fn title(self) -> &'static str {
        match self {
            Self::Quotes => "多股同列",
            Self::Canvas => "自由画布",
        }
    }
}

pub struct TilesView {
    store: Entity<QuoteStoreEntity>,
    mode: Option<LayoutMode>,
    active: bool,
    columns: usize,
    canvas: Entity<GridLayoutState>,
    symbol_input: Entity<InputState>,
    canvas_error: Option<&'static str>,
    _subscriptions: Vec<Subscription>,
}

fn canvas_symbol(value: &str) -> Option<String> {
    let symbol = value.trim().to_ascii_uppercase();
    let (ticker, market) = symbol.rsplit_once('.')?;
    (!ticker.is_empty()
        && ticker.len() <= 24
        && ticker
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
        && matches!(market, "US" | "HK" | "SH" | "SZ" | "SG"))
    .then_some(symbol)
}

impl EventEmitter<TilesViewEvent> for TilesView {}

impl TilesView {
    pub fn new(
        store: Entity<QuoteStoreEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.subscribe_in(&store, window, |_, _, ev: &QuoteStoreUiEvent, _, cx| {
            if matches!(
                ev,
                QuoteStoreUiEvent::QuotesUpdated | QuoteStoreUiEvent::SessionChanged
            ) {
                cx.notify();
            }
        });
        let canvas = cx.new(|cx| {
            GridLayoutState::new(cx)
                .cols(CANVAS_COLUMNS)
                .compaction(None)
        });
        let symbol_input = cx.new(|cx| InputState::new(window, cx).placeholder("如 AAPL.US"));
        let canvas_subscription = cx.subscribe(&canvas, |_, _, event: &GridLayoutEvent, cx| {
            if matches!(event, GridLayoutEvent::Change(_)) {
                cx.emit(TilesViewEvent::LayoutChanged);
            }
        });
        let input_subscription = cx.subscribe_in(
            &symbol_input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.add_canvas_card(window, cx),
                InputEvent::Change if this.canvas_error.take().is_some() => cx.notify(),
                _ => {}
            },
        );
        Self {
            store,
            mode: None,
            active: false,
            columns: DEFAULT_COLUMNS,
            canvas,
            symbol_input,
            canvas_error: None,
            _subscriptions: vec![sub, canvas_subscription, input_subscription],
        }
    }

    pub(crate) fn restore_layout(&mut self, layout: DockAreaState, cx: &mut Context<Self>) {
        let Some(panel) = layout
            .center
            .children
            .first()
            .and_then(|tabs| tabs.children.first())
        else {
            return;
        };
        let PanelInfo::Panel(info) = &panel.info else {
            return;
        };
        if panel.panel_name != "Tiles" {
            return;
        }
        let columns = info.get("columns").and_then(serde_json::Value::as_u64);
        self.columns = columns
            .and_then(|value| usize::try_from(value).ok())
            .filter(|columns| COLUMN_OPTIONS.contains(columns))
            .unwrap_or(DEFAULT_COLUMNS);
        self.mode = match info.get("mode") {
            Some(mode) => serde_json::from_value(mode.clone()).ok(),
            None => columns.map(|_| LayoutMode::Quotes),
        };
        let mut seen = std::collections::HashSet::new();
        let areas = info
            .get("canvas")
            .and_then(|value| serde_json::from_value::<Vec<GridArea>>(value.clone()).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|area| canvas_symbol(&area.id).as_deref() == Some(area.id.as_ref()))
            .filter(|area| seen.insert(lb_client::desktop_counter_id(&area.id)))
            .take(MAX_CANVAS_CARDS)
            .map(|area| {
                Self::canvas_area(area.id, area.col.min(CANVAS_COLUMNS - 3), area.row.min(256))
                    .col_span(area.col_span.clamp(3, CANVAS_COLUMNS))
                    .row_span(area.row_span.clamp(3, 12))
            })
            .collect();
        self.replace_canvas(areas, cx);
    }

    pub(crate) fn layout_state(&self, window: &Window, cx: &App) -> DockAreaState {
        let mut tiles = PanelState::new("Tiles");
        tiles.info = PanelInfo::panel(serde_json::json!({
            "metas": [], "columns": self.columns, "mode": self.mode,
            "canvas": self.canvas.read(cx).areas(),
        }));
        DockAreaState {
            version: Some(LayoutPage::Tiles.version()),
            center: PanelState {
                panel_name: "StackPanel".into(),
                children: vec![PanelState {
                    panel_name: "TabPanel".into(),
                    children: vec![tiles],
                    info: PanelInfo::tabs(0),
                }],
                info: PanelInfo::stack(vec![window.viewport_size().width], Axis::Horizontal),
            },
            ..Default::default()
        }
    }

    fn set_columns(&mut self, columns: usize, cx: &mut Context<Self>) {
        if self.columns != columns {
            self.columns = columns;
            cx.emit(TilesViewEvent::LayoutChanged);
            cx.notify();
        }
    }

    fn open_stock(&self, symbol: &str, cx: &mut Context<Self>) {
        cx.emit(TilesViewEvent::OpenStock(symbol.to_owned()));
    }

    fn select_mode(&mut self, mode: LayoutMode, cx: &mut Context<Self>) {
        self.mode = Some(mode);
        self.sync_canvas_subscriptions(cx);
        cx.emit(TilesViewEvent::LayoutChanged);
        cx.notify();
    }

    pub(crate) fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active != active {
            self.active = active;
            self.sync_canvas_subscriptions(cx);
        }
    }

    fn canvas_area(symbol: impl Into<SharedString>, col: usize, row: usize) -> GridArea {
        GridArea::new(symbol)
            .col(col)
            .row(row)
            .col_span(4)
            .row_span(3)
            .min_span(3, 3)
            .max_span(CANVAS_COLUMNS, 12)
    }

    fn replace_canvas(&mut self, areas: Vec<GridArea>, cx: &mut Context<Self>) {
        self.canvas
            .update(cx, |canvas, cx| canvas.set_areas(areas, cx));
        self.sync_canvas_subscriptions(cx);
    }

    fn sync_canvas_subscriptions(&self, cx: &mut Context<Self>) {
        let symbols = if self.active && matches!(self.mode, Some(LayoutMode::Canvas)) {
            self.canvas
                .read(cx)
                .areas()
                .iter()
                .map(|area| area.id.to_string())
                .collect()
        } else {
            Default::default()
        };
        self.store
            .update(cx, |store, _| store.set_canvas_symbols(symbols));
    }

    fn add_canvas_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.symbol_input.read(cx).value();
        let mut areas = self.canvas.read(cx).areas().to_vec();
        let Some(symbol) = canvas_symbol(&input) else {
            self.canvas_error = Some("请输入带市场后缀的标的代码，例如 AAPL.US。");
            cx.notify();
            return;
        };
        let counter_id = lb_client::desktop_counter_id(&symbol);
        if areas
            .iter()
            .any(|area| lb_client::desktop_counter_id(&area.id) == counter_id)
        {
            self.canvas_error = Some("画布已有该标的。");
        } else if areas.len() >= MAX_CANVAS_CARDS {
            self.canvas_error = Some("画布最多容纳 16 张报价卡。");
        } else {
            let row = areas
                .iter()
                .map(|area| area.row + area.row_span)
                .max()
                .unwrap_or(0);
            areas.push(Self::canvas_area(symbol, 0, row));
            self.replace_canvas(areas, cx);
            self.canvas_error = None;
            self.symbol_input
                .update(cx, |input, cx| input.set_value("", window, cx));
            cx.emit(TilesViewEvent::LayoutChanged);
        }
        cx.notify();
    }

    fn remove_canvas_card(&mut self, symbol: &str, cx: &mut Context<Self>) {
        let areas = self
            .canvas
            .read(cx)
            .areas()
            .iter()
            .filter(|area| area.id.as_ref() != symbol)
            .cloned()
            .collect();
        self.replace_canvas(areas, cx);
        cx.emit(TilesViewEvent::LayoutChanged);
        cx.notify();
    }

    fn render_templates(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let columns = if window.viewport_size().width / window.rem_size() >= 48. {
            2
        } else {
            1
        };
        v_flex()
            .id("tiles-templates")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .p_6()
                    .gap_4()
                    .child(div().text_lg().font_semibold().child("选择工作台布局"))
                    .child(
                        div().grid().grid_cols(columns).gap_4().children(
                            [
                                (
                                    LayoutMode::Quotes,
                                    "workbench-template-quotes",
                                    "并排浏览已订阅标的，支持 2、3 或 4 列。",
                                ),
                                (
                                    LayoutMode::Canvas,
                                    "workbench-template-canvas",
                                    "添加指定标的，拖动报价卡并调整大小。",
                                ),
                            ]
                            .into_iter()
                            .map(|(mode, id, description)| {
                                v_flex()
                                    .min_w_0()
                                    .p_4()
                                    .gap_3()
                                    .rounded(cx.theme().radius_lg)
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .bg(cx.theme().secondary)
                                    .child(div().text_base().font_semibold().child(mode.title()))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(description),
                                    )
                                    .child(
                                        Button::new(id)
                                            .debug_selector(move || id.to_owned())
                                            .outline()
                                            .label(format!("使用{}", mode.title()))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.select_mode(mode, cx)
                                            })),
                                    )
                            }),
                        ),
                    ),
            )
    }

    fn render_canvas(&self, cx: &Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let areas = self.canvas.read(cx).areas();
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .flex_wrap()
                    .p_3()
                    .gap_2()
                    .child(
                        Input::new(&self.symbol_input)
                            .id("tiles-symbol")
                            .aria_label("标的代码")
                            .small()
                            .w_40(),
                    )
                    .child(
                        Button::new("tiles-add-card")
                            .debug_selector(|| "tiles-add-card".to_owned())
                            .small()
                            .label("添加报价卡")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.add_canvas_card(window, cx)),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("拖动卡片调整位置，拖动右下角调整大小。选中后也可用方向键和 Shift＋方向键。"),
                    ),
            )
            .when_some(self.canvas_error, |view, error| {
                view.child(
                    div()
                        .px_3()
                        .pb_2()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(error),
                )
            })
            .child(
                div()
                    .id("tiles-canvas-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_3()
                    .child(if areas.is_empty() {
                        div()
                            .p_4()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("输入标的代码，添加第一张报价卡。")
                            .into_any_element()
                    } else {
                        grid_layout("tiles-canvas", &self.canvas, cx)
                            .w_full()
                            .row_height(rems(3.))
                            .accessibility_label("报价卡画布")
                            .items(areas.iter().map(|area| {
                                let symbol = area.id.clone();
                                let quote = store.quote(&symbol).filter(|_| store.logged_in());
                                let open_symbol = symbol.clone();
                                let remove_symbol = symbol.clone();
                                GridItem::new(symbol.clone())
                                    .accessibility_label(symbol.clone())
                                    .child(
                                        v_flex()
                                            .size_full()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .p_3()
                                            .gap_2()
                                            .rounded(cx.theme().radius_lg)
                                            .border_1()
                                            .border_color(cx.theme().border)
                                            .bg(cx.theme().background)
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .truncate()
                                                    .debug_selector({
                                                        let symbol = symbol.clone();
                                                        move || format!("tiles-card-{symbol}")
                                                    })
                                                    .child(symbol.clone()),
                                            )
                                            .child(div().text_sm().truncate().child(match quote {
                                                Some(quote) => format!(
                                                    "{}  {}  {}",
                                                    quote.name,
                                                    quote.last_done,
                                                    format_change_percent(&quote.change_percent)
                                                ),
                                                None if store.logged_in() => "暂无报价".to_owned(),
                                                None => "登录后查看报价".to_owned(),
                                            }))
                                            .child(
                                                h_flex()
                                                    .gap_1()
                                                    .child(
                                                        Button::new(SharedString::from(format!(
                                                            "tiles-open-{symbol}"
                                                        )))
                                                        .small()
                                                        .ghost()
                                                        .label("查看个股")
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.open_stock(&open_symbol, cx)
                                                            },
                                                        )),
                                                    )
                                                    .child(
                                                        Button::new(SharedString::from(format!(
                                                            "tiles-remove-{symbol}"
                                                        )))
                                                        .small()
                                                        .ghost()
                                                        .label("移出画布")
                                                        .debug_selector({
                                                            let symbol = symbol.clone();
                                                            move || format!("tiles-remove-{symbol}")
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.remove_canvas_card(
                                                                    &remove_symbol,
                                                                    cx,
                                                                )
                                                            },
                                                        )),
                                                    ),
                                            ),
                                    )
                            }))
                            .into_any_element()
                    }),
            )
    }

    fn render_quotes(&self, cx: &Context<Self>) -> impl IntoElement {
        let columns = self.columns;
        let store = self.store.read(cx);
        let mono = cx.theme().mono_font_family.clone();
        let accent_fg = cx.theme().primary_foreground;

        // 全部订阅标的按订阅顺序排进宫格（官方 Tiles 的 metas 也是用户摆进去的顺序）
        let quotes: Vec<_> = store.quotes().cloned().collect();

        let mut grid = v_flex().id("tiles-grid").w_full().gap_2();
        for row in quotes.chunks(columns) {
            let mut line = h_flex().w_full().gap_2();
            for quote in row {
                let symbol = quote.symbol.clone();
                let pct = parse_change_percent(&quote.change_percent);
                let color = change_color(pct, &symbol, cx);
                let ch = quote
                    .name
                    .chars()
                    .next()
                    .map(|c| c.to_string())
                    .unwrap_or_default();
                line = line.child(
                    v_flex()
                        .id(ElementId::Name(SharedString::from(format!(
                            "tiles-{symbol}"
                        ))))
                        .flex_1()
                        .min_w_0()
                        .p_3()
                        .gap_1p5()
                        .rounded_lg()
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().secondary.opacity(0.35))
                        .cursor_pointer()
                        .hover(|s| s.border_color(cx.theme().primary))
                        .on_click({
                            let symbol = symbol.clone();
                            cx.listener(move |this, _, _, cx| {
                                this.open_stock(&symbol, cx);
                            })
                        })
                        .child(
                            h_flex()
                                .w_full()
                                .gap_2()
                                .items_center()
                                .child(
                                    div()
                                        .size_6()
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(avatar_color(&symbol))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(accent_fg)
                                        .child(ch),
                                )
                                .child(
                                    v_flex()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(cx.theme().foreground)
                                                .truncate()
                                                .child(quote.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_family(mono.clone())
                                                .text_color(cx.theme().muted_foreground)
                                                .child(format!(
                                                    "{} {}",
                                                    market_badge(&symbol),
                                                    symbol
                                                )),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .text_lg()
                                .font_family(mono.clone())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color)
                                .child(quote.last_done.clone()),
                        )
                        .child(
                            div()
                                .w_full()
                                .text_xs()
                                .font_family(mono.clone())
                                .text_color(color)
                                .child(format_change_percent(&quote.change_percent)),
                        ),
                );
            }
            // 不满一行时补空格子占位，保持列对齐
            for _ in row.len()..columns {
                line = line.child(div().flex_1());
            }
            grid = grid.child(line);
        }

        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .justify_end()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .gap_1()
                            .children(COLUMN_OPTIONS.into_iter().map(|count| {
                                Button::new(("tiles-columns", count))
                                    .small()
                                    .label(format!("{count} 列"))
                                    .debug_selector(move || {
                                        if count == columns {
                                            format!("tiles-columns-selected-{count}")
                                        } else {
                                            format!("tiles-columns-{count}")
                                        }
                                    })
                                    .when(count == columns, |button| button.primary())
                                    .when(count != columns, |button| button.ghost())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_columns(count, cx)
                                    }))
                            })),
                    ),
            )
            .child(if !store.logged_in() {
                super::data_login(cx).into_any_element()
            } else if quotes.is_empty() {
                super::data_empty("暂无多股报价", cx).into_any_element()
            } else {
                div()
                    .id("tiles-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .p_3()
                    .child(grid)
                    .into_any_element()
            })
    }
}

impl Render for TilesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .overflow_hidden()
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(self.mode.map(LayoutMode::title).unwrap_or("自定义工作台")),
                    )
                    .when(self.mode.is_some(), |header| {
                        header.child(
                            Button::new("tiles-choose-layout")
                                .debug_selector(|| "tiles-choose-layout".to_owned())
                                .small()
                                .ghost()
                                .label("布局模板")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.mode = None;
                                    this.sync_canvas_subscriptions(cx);
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(match self.mode {
                None => self.render_templates(window, cx).into_any_element(),
                Some(LayoutMode::Quotes) => self.render_quotes(cx).into_any_element(),
                Some(LayoutMode::Canvas) => self.render_canvas(cx).into_any_element(),
            })
    }
}
