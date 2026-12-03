use super::{data_empty, data_login};
use gpui_kit::base::InteractiveElementExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, Size,
    button::{Button, ButtonVariants as _},
    chart::AreaChart,
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    resizable::{ResizableState, resizable_panel, v_resizable},
    scroll::{ScrollableElement as _, ScrollbarAxis},
    skeleton::Skeleton,
    table::{Column, ColumnFixed, ColumnSort, DataTable, TableDelegate, TableEvent, TableState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use lb_contract::{ChangeAlert, Quote};
use std::{collections::{HashMap, HashSet}, ops::Range, sync::Arc};

use crate::{
    prefs::{
        MarketFilter, alert_direction, avatar_color, brand_accent, change_color,
        format_change_percent,
        format_compact_cn, format_hms, format_signed_change, market_badge, parse_change_percent,
        trade_status_label, up_down_colors,
    },
    store::{
        CalendarEntry, CalendarView, HEATMAP_CN_CONNECT, HeatmapData, HeatmapStock, HeatmapMetric, MarketQuoteFields, QuoteStoreEntity,
        QuoteStoreUiEvent, RemoteData, SectorDataset, SectorQuote, SectorReturnPeriod, SectorRow, US_POPULAR_SYMBOLS,
    },
};

actions!(lb_market, [OpenSelectedQuote]);

#[derive(Debug, Clone)]
pub enum MarketViewEvent {
    OpenStock(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum MarketTab {
    #[default]
    Overview,
    Sectors,
    Heatmap,
    Earnings,
    Alerts,
}

impl MarketTab {
    fn label(self) -> &'static str {
        match self {
            MarketTab::Overview => "市场",
            MarketTab::Sectors => "板块",
            MarketTab::Heatmap => "热力图",
            MarketTab::Earnings => "财报日历",
            MarketTab::Alerts => "异动",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum QuoteBoardFilter {
    #[default]
    All,
    MainBoard,
    TechGrowth,
    Indexes,
}

impl QuoteBoardFilter {
    fn available_in(self, market: MarketFilter) -> bool {
        matches!(self, Self::All | Self::Indexes)
            || matches!(market, MarketFilter::Hk | MarketFilter::Sh | MarketFilter::Sz)
    }

    fn label(self, market: MarketFilter) -> &'static str {
        match (self, market) {
            (QuoteBoardFilter::All, MarketFilter::Us) => "全部美股",
            (QuoteBoardFilter::All, _) => "全部",
            // 官方港股用「主板 / GEM」，不是「蓝筹 / 科技互联网」
            (QuoteBoardFilter::MainBoard, MarketFilter::Hk) => "主板",
            (QuoteBoardFilter::MainBoard, MarketFilter::Sh) => "沪市主板",
            (QuoteBoardFilter::MainBoard, MarketFilter::Sz) => "深市主板",
            (QuoteBoardFilter::MainBoard, _) => "沪深主板",
            (QuoteBoardFilter::TechGrowth, MarketFilter::Hk) => "GEM",
            (QuoteBoardFilter::TechGrowth, MarketFilter::Sh) => "科创板",
            (QuoteBoardFilter::TechGrowth, MarketFilter::Sz) => "创业板",
            (QuoteBoardFilter::TechGrowth, _) => "创业板",
            (QuoteBoardFilter::Indexes, _) => "指数",
        }
    }

    fn matches(self, symbol: &str, market: MarketFilter) -> bool {
        match self {
            Self::All => true,
            Self::Indexes => symbol.starts_with("IX/"),
            Self::MainBoard | Self::TechGrowth => {
                let code = if let Some(counter) = symbol.strip_prefix("ST/") {
                    let Some((_, code)) = counter.split_once('/') else { return false };
                    code
                } else if let Some((code, _)) = symbol.rsplit_once('.') {
                    code
                } else {
                    return false;
                };
                let tech_growth = match market {
                    MarketFilter::Hk => code.parse::<u32>().is_ok_and(|code| (8000..9000).contains(&code)),
                    MarketFilter::Sh => code.starts_with("688") || code.starts_with("689"),
                    MarketFilter::Sz => code.starts_with("300") || code.starts_with("301"),
                    _ => return false,
                };
                match (self, market) {
                    (Self::TechGrowth, _) => tech_growth,
                    (Self::MainBoard, MarketFilter::Sh) => code.starts_with("60"),
                    (Self::MainBoard, MarketFilter::Sz) => code.starts_with("00"),
                    (Self::MainBoard, _) => !tech_growth,
                    _ => false,
                }
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct IndexPoint {
    pub(crate) timestamp_ms: i64,
    pub(crate) value: f64,
    pub(crate) position: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum SectorKind {
    #[default]
    Industry,
    Concept,
}

impl SectorKind {
    fn dataset(self, market: MarketFilter) -> SectorDataset {
        match self {
            Self::Industry => SectorDataset::Directory(market.into()),
            Self::Concept => SectorDataset::Concepts(market.into()),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Industry => "行业板块",
            Self::Concept => "概念板块",
        }
    }
}

/// 板块行情表。
struct SectorTableDelegate {
    rows: Vec<SectorRow>,
    columns: Vec<Column>,
    owner: WeakEntity<MarketView>,
    sort_col: Option<usize>,
    sort_dir: ColumnSort,
}

impl SectorTableDelegate {
    fn new(owner: WeakEntity<MarketView>) -> Self {
        Self {
            rows: Vec::new(),
            owner,
            columns: vec![
                Column::new("ix", "序号").width(48.).fixed(ColumnFixed::Left),
                Column::new("code", "代码")
                    .width(95.)
                    .fixed(ColumnFixed::Left)
                    .resizable(true),
                Column::new("name", "名称")
                    .width(150.)
                    .fixed(ColumnFixed::Left)
                    .resizable(true),
                Column::new("last", "最新价").width(88.).sortable().text_right(),
                Column::new("chg", "涨跌幅").width(88.).sortable().text_right(),
                Column::new("change", "涨跌额").width(88.).sortable().text_right(),
                Column::new("rise_num", "上涨家数").width(86.).sortable().text_right(),
                Column::new("fall_num", "下跌家数").width(86.).sortable().text_right(),
                Column::new("volume", "成交量").width(98.).sortable().text_right(),
                Column::new("turnover", "成交额").width(98.).sortable().text_right(),
                Column::new("amplitude", "振幅").width(86.).sortable().text_right(),
                Column::new("market_cap", "市值").width(106.).sortable().text_right(),
                Column::new("return_5d", "5 日涨幅").width(90.).sortable().text_right(),
                Column::new("return_10d", "10 日涨幅").width(94.).sortable().text_right(),
                Column::new("return_20d", "20 日涨幅").width(94.).sortable().text_right(),
                Column::new("return_ytd", "年初至今").width(94.).sortable().text_right(),
                Column::new("return_6m", "半年涨跌幅").width(100.).sortable().text_right(),
                Column::new("leading", "领涨股").width(120.).resizable(true),
                Column::new("leading_chg", "领涨涨幅").width(100.).sortable().text_right(),
            ],
            sort_col: None,
            sort_dir: ColumnSort::Default,
        }
    }

    fn set_rows(&mut self, rows: Vec<SectorRow>) {
        self.rows = rows;
        self.apply_sort();
    }

    fn apply_sort(&mut self) {
        let Some(col_ix) = self.sort_col else {
            return;
        };
        if matches!(self.sort_dir, ColumnSort::Default) {
            return;
        }
        let asc = matches!(self.sort_dir, ColumnSort::Ascending);
        self.rows.sort_by(|a, b| {
            let value = |row: &SectorRow| Self::numeric_value(row, col_ix);
            match (value(a), value(b)) {
                (Some(a), Some(b)) if asc => a.total_cmp(&b),
                (Some(a), Some(b)) => b.total_cmp(&a),
                (a, b) => b.is_some().cmp(&a.is_some()),
            }
        });
    }
}

impl SectorTableDelegate {
    fn numeric_value(row: &SectorRow, column: usize) -> Option<f64> {
        match column {
            3 => row.quote.as_ref()?.last(),
            4 => row.chg,
            5 => row.quote.as_ref()?.change(),
            6 => Some(f64::from(row.rise_num)),
            7 => Some(f64::from(row.fall_num)),
            8 => row.quote.as_ref()?.volume(),
            9 => row.quote.as_ref()?.turnover(),
            10 => row.quote.as_ref()?.amplitude(),
            11 => row.quote.as_ref()?.market_cap(),
            12..=16 => row.quote.as_ref()?.period_return([
                SectorReturnPeriod::FiveDays,
                SectorReturnPeriod::TenDays,
                SectorReturnPeriod::TwentyDays,
                SectorReturnPeriod::YearToDate,
                SectorReturnPeriod::SixMonths,
            ][column - 12]),
            18 => row.leading_chg,
            _ => None,
        }
    }
}

impl TableDelegate for SectorTableDelegate {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        self.columns[col_ix].clone()
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        self.sort_col = Some(col_ix);
        self.sort_dir = sort;
        self.apply_sort();
        let owner = self.owner.clone();
        cx.defer(move |cx| {
            let _ = owner.update(cx, |view, cx| {
                if sort == ColumnSort::Default {
                    view.refresh_sectors(cx);
                } else {
                    view.sync_sector_selection(true, cx);
                }
            });
        });
        cx.notify();
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .w_full()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(self.columns[col_ix].name.clone())
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let id = self
            .rows
            .get(row_ix)
            .map(|r| ElementId::Name(SharedString::from(format!("sector-row-{}", r.code))))
            .unwrap_or_else(|| ElementId::from(("sector-row", row_ix)));
        div().id(id).debug_selector({
            let code = self.rows.get(row_ix).map(|row| row.code.clone()).unwrap_or_default();
            move || format!("market-sector-row-{code}").into()
        })
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(row) = self.rows.get(row_ix) else {
            return div().into_any_element();
        };
        let mono = cx.theme().mono_font_family.clone();
        let sym_hint = sector_color_symbol(&row.market);
        let number = Self::numeric_value(row, col_ix);

        match col_ix {
            0 => div()
                .text_xs()
                .font_family(mono)
                .text_color(cx.theme().muted_foreground)
                .child(format!("{:02}", row_ix + 1))
                .into_any_element(),
            1 => h_flex()
                .gap_1()
                .items_center()
                .child(
                    div()
                        .px_1()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().muted)
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(market_badge(sym_hint)),
                )
                .child(
                    div()
                        .text_xs()
                        .font_family(mono)
                        .text_color(cx.theme().foreground)
                        .child(counter_ticker(&row.code).to_owned()),
                )
                .into_any_element(),
            2 => div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(cx.theme().foreground)
                .truncate()
                .child(row.name.clone())
                .into_any_element(),
            17 => div()
                .text_xs()
                .text_color(cx.theme().foreground)
                .truncate()
                .child(row.leading_name.clone())
                .into_any_element(),
            _ => {
                let (text, color) = match col_ix {
                    4 | 12..=16 | 18 => sector_change_display(number, sym_hint, cx),
                    3 | 5 => (sector_number(number, |value| format!("{value:.3}")), cx.theme().foreground),
                    6 | 7 => (sector_number(number, |value| format!("{value:.0}")), cx.theme().foreground),
                    8 | 9 | 11 => (sector_number(number, format_compact_cn), cx.theme().foreground),
                    10 => (sector_number(number, |value| format!("{value:.2}%")), cx.theme().foreground),
                    _ => (sector_number(number, |value| format!("{value:.2}")), cx.theme().foreground),
                };
                div().w_full().text_right().text_xs().font_family(mono).text_color(color).child(text).into_any_element()
            },
        }
    }
}

struct MarketQuoteRow {
    counter_id: String,
    quote: Quote,
    live: bool,
    snapshot: Option<MarketSnapshotMetrics>,
    fields: Option<Arc<MarketQuoteFields>>,
}

struct MarketSnapshotMetrics {
    market_cap: Option<f64>,
    turnover_rate: Option<f64>,
    amplitude: Option<f64>,
    volume_rate: Option<f64>,
    year_change: Option<f64>,
    industry: Arc<str>,
}

fn quote_number(value: &str) -> Option<f64> {
    value.trim().parse::<f64>().ok().filter(|number| number.is_finite())
}

impl MarketQuoteRow {
    fn number(&self, column: usize) -> Option<f64> {
        let quote = &self.quote;
        let extra = self.fields.as_deref();
        let snapshot = self.snapshot.as_ref();
        let price = || quote_number(&quote.last_done).filter(|value| *value > 0.);
        let share_count = |shares: Option<&str>| quote_number(shares?).filter(|value| *value > 0.);
        let return_from = |reference: Option<&str>| {
            let reference = quote_number(reference?).filter(|value| *value > 0.)?;
            Some((price()? / reference - 1.) * 100.)
        };
        match column {
            3 => price(),
            4 => quote_number(&quote.change_percent).map(|value| value * 100.),
            5 => quote_number(&quote.change),
            6 => if self.live { Some(quote.volume as f64) } else { quote_number(extra?.amount.as_deref()?) },
            7 => if self.live { Some(quote.turnover) } else { quote_number(extra?.balance.as_deref()?) },
            8 => Some(extra?.financing_margin? * 100.),
            9 => Some(extra?.short_margin? * 100.),
            10 => Some(extra?.short_interest? * 100.),
            11 => Some(quote_number(extra?.five_minutes_rise.as_deref()?)? * 100.),
            12 => Some(snapshot?.turnover_rate? * 100.),
            13 => snapshot.and_then(|metrics| metrics.amplitude.map(|value| value * 100.)).or_else(|| {
                let previous = quote_number(&quote.prev_close).filter(|price| *price > 0.)?;
                let high = self.number(28)?;
                let low = self.number(29)?;
                Some((high - low) / previous * 100.)
            }),
            14 => snapshot?.volume_rate,
            15 => quote_number(extra?.depth_rate.as_deref()?),
            16 => {
                let earnings = quote_number(extra?.eps_ttm.as_deref()?).filter(|value| *value != 0.)?;
                Some(price()? / earnings)
            }
            17 => snapshot.and_then(|metrics| metrics.market_cap).or_else(|| Some(price()? * self.number(19)?)),
            18 => Some(price()? * self.number(20)?),
            19 => share_count(extra?.total_shares.as_deref()),
            20 => share_count(extra?.circulating_shares.as_deref()),
            21 => return_from(extra?.one_week_prev_close.as_deref()),
            22 => return_from(extra?.ten_day_prev_close.as_deref()),
            23 => return_from(extra?.twenty_day_prev_close.as_deref()),
            24 => snapshot.and_then(|metrics| metrics.year_change.map(|value| value * 100.))
                .or_else(|| return_from(extra?.prev_year_close.as_deref())),
            25 => return_from(extra?.six_month_prev_close.as_deref()),
            27 => quote_number(&quote.open).or_else(|| quote_number(extra?.open.as_deref()?)),
            28 => quote_number(&quote.high).or_else(|| quote_number(extra?.high.as_deref()?)),
            29 => quote_number(&quote.low).or_else(|| quote_number(extra?.low.as_deref()?)),
            _ => None,
        }
    }
}

/// 市场概览底部的虚拟化行情表。
struct MarketQuoteTableDelegate {
    rows: Vec<MarketQuoteRow>,
    columns: Vec<Column>,
    owner: WeakEntity<MarketView>,
    sort_col: Option<usize>,
    sort_dir: ColumnSort,
}

impl MarketQuoteTableDelegate {
    fn new(owner: WeakEntity<MarketView>) -> Self {
        Self {
            rows: Vec::new(),
            owner,
            columns: vec![
                Column::new("ix", "序号").width(48.).fixed(ColumnFixed::Left),
                Column::new("symbol", "代码")
                    .width(126.)
                    .fixed(ColumnFixed::Left)
                    .resizable(true),
                Column::new("name", "名称")
                    .width(150.)
                    .fixed(ColumnFixed::Left)
                    .resizable(true),
                Column::new("last_done", "最新价")
                    .width(96.)
                    .sortable()
                    .text_right(),
                Column::new("change_percent", "涨跌幅")
                    .width(96.)
                    .sortable()
                    .text_right(),
                Column::new("change", "涨跌额")
                    .width(88.)
                    .sortable()
                    .text_right(),
                Column::new("volume", "成交量")
                    .width(104.)
                    .sortable()
                    .text_right(),
                Column::new("turnover", "成交额")
                    .width(104.)
                    .sortable()
                    .text_right(),
                Column::new("financing_margin", "融资保证金率").width(108.).text_right(),
                Column::new("short_margin", "融券保证金率").width(108.).text_right(),
                Column::new("short_interest", "卖空参考券息").width(108.).text_right(),
                Column::new("five_min_chg", "5 分钟涨跌幅").width(112.).text_right(),
                Column::new("turnover_rate", "换手率").width(88.).sortable().text_right(),
                Column::new("amplitude", "振幅").width(82.).sortable().text_right(),
                Column::new("volume_rate", "量比").width(76.).sortable().text_right(),
                Column::new("depth_rate", "委比").width(84.).text_right(),
                Column::new("pe_ttm", "市盈率 TTM").width(104.).text_right(),
                Column::new("market_cap", "市值").width(104.).sortable().text_right(),
                Column::new("circulating_market_cap", "流通市值").width(104.).text_right(),
                Column::new("total_shares", "总股本").width(104.).text_right(),
                Column::new("circulating_shares", "流通股本").width(104.).text_right(),
                Column::new("five_day_chg", "5 日涨幅").width(96.).text_right(),
                Column::new("ten_day_chg", "10 日涨幅").width(96.).text_right(),
                Column::new("twenty_day_chg", "20 日涨幅").width(100.).text_right(),
                Column::new("this_year_chg", "年初至今").width(100.).sortable().text_right(),
                Column::new("half_year_chg", "半年涨跌幅").width(112.).text_right(),
                Column::new("industry", "行业").width(144.).resizable(true),
                Column::new("open", "今开").width(86.).text_right(),
                Column::new("high", "最高").width(86.).text_right(),
                Column::new("low", "最低").width(86.).text_right(),
                Column::new("status", "状态").width(76.).text_right(),
            ],
            sort_col: None,
            sort_dir: ColumnSort::Default,
        }
    }

    fn set_rows(&mut self, rows: Vec<MarketQuoteRow>) {
        self.rows = rows;
        self.apply_sort();
    }

    fn symbol_at(&self, row_ix: usize) -> Option<String> {
        self.rows.get(row_ix).map(|row| row.quote.symbol.clone())
    }

    fn apply_sort(&mut self) {
        let Some(col_ix) = self.sort_col else {
            return;
        };
        if matches!(self.sort_dir, ColumnSort::Default) {
            return;
        }
        let asc = matches!(self.sort_dir, ColumnSort::Ascending);
        self.rows.sort_by(|a, b| {
            let left = a.number(col_ix);
            let right = b.number(col_ix);
            match (left, right) {
                (Some(left), Some(right)) if asc => left.total_cmp(&right),
                (Some(left), Some(right)) => right.total_cmp(&left),
                _ => right.is_some().cmp(&left.is_some()),
            }
        });
    }
}

impl TableDelegate for MarketQuoteTableDelegate {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        self.columns[col_ix].clone()
    }

    fn row_label(&self, row_ix: usize, _: &App) -> Option<SharedString> {
        let row = self.rows.get(row_ix)?;
        Some(format!("{} {}", row.quote.name, counter_ticker(&row.counter_id)).into())
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _: &App) -> Option<SharedString> {
        let row = self.rows.get(row_ix)?;
        match col_ix {
            1 => Some(counter_ticker(&row.counter_id).to_owned().into()),
            2 => Some(row.quote.name.clone().into()),
            8..=10 => Some(sector_number(row.number(col_ix), percent_with_two_decimals).into()),
            _ => None,
        }
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        self.sort_col = Some(col_ix);
        self.sort_dir = sort;
        if sort == ColumnSort::Default {
            let owner = self.owner.clone();
            cx.defer(move |cx| {
                let _ = owner.update(cx, |view, cx| view.refresh_quotes(cx));
            });
        } else {
            self.apply_sort();
            let owner = self.owner.clone();
            cx.defer(move |cx| {
                let _ = owner.update(cx, |view, cx| view.sync_quote_selection(cx));
            });
        }
        cx.notify();
    }

    fn visible_rows_changed(&mut self, range: Range<usize>, _: &mut Window, cx: &mut Context<TableState<Self>>) {
        let owner = self.owner.clone();
        cx.defer(move |cx| {
            let _ = owner.update(cx, |view, cx| view.load_visible_quote_fields(range, cx));
        });
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .w_full()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .debug_selector(move || format!("mkt-quote-column-{col_ix}"))
            .child(self.columns[col_ix].name.clone())
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let id = self.symbol_at(row_ix)
            .map(|symbol| ElementId::Name(SharedString::from(format!("mkt-row-{symbol}"))))
            .unwrap_or_else(|| ElementId::from(("mkt-row", row_ix)));
        let symbol = self.symbol_at(row_ix).unwrap_or_default();
        div().id(id).debug_selector(move || format!("mkt-row-{symbol}"))
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(row) = self.rows.get(row_ix) else {
            return div().into_any_element();
        };
        let q = &row.quote;
        let mono = cx.theme().mono_font_family.clone();
        let pct = parse_change_percent(&q.change_percent);
        let color = change_color(pct, &q.symbol, cx);
        let first_char = q
            .name
            .chars()
            .next()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "•".to_string());

        match col_ix {
            0 => div()
                .text_xs()
                .font_family(mono)
                .text_color(cx.theme().muted_foreground)
                .child(format!("{:02}", row_ix + 1))
                .into_any_element(),
            1 => h_flex()
                .gap_1()
                .items_center()
                .child(
                    div()
                        .px_1()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().muted)
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(market_badge(&q.symbol)),
                )
                .child(
                    div()
                        .text_xs()
                        .font_family(mono)
                        .text_color(cx.theme().foreground)
                        .child(counter_ticker(&q.symbol).rsplit_once('.').filter(|(_, market)| {
                            matches!(*market, "HK" | "SH" | "SZ" | "SG" | "US")
                        }).map_or_else(|| counter_ticker(&q.symbol).to_owned(), |(ticker, _)| ticker.to_owned())),
                )
                .into_any_element(),
            2 => h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .size_5()
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(avatar_color(&q.symbol))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(cx.theme().primary)
                        .child(first_char),
                )
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(cx.theme().foreground)
                        .truncate()
                        .child(q.name.clone()),
                )
                .into_any_element(),
            3 => div()
                .w_full()
                .text_right()
                .text_xs()
                .font_family(mono)
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .child(q.last_done.clone())
                .into_any_element(),
            4 => div()
                .w_full()
                .text_right()
                .text_xs()
                .font_family(mono)
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .child(if q.change_percent.is_empty() { "—".into() } else { format_change_percent(&q.change_percent) })
                .into_any_element(),
            5 => div()
                .w_full()
                .text_right()
                .text_xs()
                .font_family(mono)
                .text_color(color)
                .child(if q.change.is_empty() { "—".into() } else { format_signed_change(&q.change) })
                .into_any_element(),
            26 => div().w_full().truncate().text_xs()
                .child(row.snapshot.as_ref().map_or("—", |snapshot| snapshot.industry.as_ref()).to_owned())
                .into_any_element(),
            30 => div().w_full().text_right().text_xs().text_color(cx.theme().muted_foreground)
                .child(trade_status_label(if row.live { q.trade_status } else {
                    row.fields.as_ref().and_then(|fields| fields.trade_status).unwrap_or(0)
                })).into_any_element(),
            _ => {
                let value = row.number(col_ix).filter(|value| value.is_finite());
                let signed = matches!(col_ix, 11 | 21..=25);
                let text = sector_number(value, |value| match col_ix {
                    6 | 7 | 17..=20 if value == 0. => "0".to_owned(),
                    6 | 7 | 17..=20 => format_compact_cn(value),
                    16 if value < 0. => "亏损".into(),
                    8..=10 | 12 | 13 | 15 => percent_with_two_decimals(value),
                    _ if signed && value != 0. => format!("{value:+.2}%"),
                    _ if signed => "0.00%".into(),
                    27..=29 => value.to_string(),
                    _ => format!("{value:.2}"),
                });
                let color = if signed && let Some(value) = value {
                    change_color(value, &q.symbol, cx)
                } else if value.is_none() {
                    cx.theme().muted_foreground
                } else {
                    cx.theme().foreground
                };
                div().w_full().text_right().text_xs().font_family(mono).text_color(color)
                    .child(text).into_any_element()
            }
        }
    }
}

pub struct MarketView {
    store: Entity<QuoteStoreEntity>,
    market: MarketFilter,
    tab: MarketTab,
    sector_kind: SectorKind,
    selected_sector: Option<String>,
    sector_detail_visible: bool,
    sector_detail_expanded: bool,
    board_filter: QuoteBoardFilter,
    selected_index: Option<String>,
    calendar_industry: Option<String>,
    calendar_type: Option<String>,
    calendar_scroll: ScrollHandle,
    calendar_expanded_days: HashSet<String>,
    calendar_scroll_to_selected: bool,
    /// 热力图着色维度（官方 heatmap:display_settings.value）
    heatmap_metric: HeatmapMetric,
    heatmap_grouped: bool,
    heatmap_connect_only: bool,
    heatmap_size: gpui_kit::Size<Pixels>,
    overview_split: Entity<ResizableState>,
    hot_sectors_scroll: ScrollHandle,
    alerts_watched_only: bool,
    sector_table: Entity<TableState<SectorTableDelegate>>,
    quote_table: Entity<TableState<MarketQuoteTableDelegate>>,
    selected_quote: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<MarketViewEvent> for MarketView {}

impl MarketView {
    pub fn new(
        store: Entity<QuoteStoreEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // 顶栏默认选中官方 `USHKSHSZSG` 的首位（美股）
        let market = MarketFilter::default_tab();
        let owner = cx.weak_entity();
        let sector_table = cx.new(|cx| {
            TableState::new(SectorTableDelegate::new(owner.clone()), window, cx)
                .sortable(true)
                .col_resizable(true)
                .col_movable(false)
                .row_selectable(true)
        });

        let mut quote_delegate = MarketQuoteTableDelegate::new(owner);
        quote_delegate.set_rows(market_quote_rows(store.read(cx), market, QuoteBoardFilter::All));
        let quote_table = cx.new(|cx| {
            TableState::new(quote_delegate, window, cx)
                .sortable(true)
                .col_resizable(true)
                .col_movable(false)
                .row_selectable(true)
        });

        let mut subscriptions = Vec::new();
        let sub_store = cx.subscribe_in(
            &store,
            window,
            |this, _, ev: &QuoteStoreUiEvent, _, cx| match ev {
                QuoteStoreUiEvent::QuotesUpdated | QuoteStoreUiEvent::HeatmapChanged
                | QuoteStoreUiEvent::MarketQuoteFieldsChanged => {
                    if this.tab == MarketTab::Overview {
                        this.refresh_quotes(cx);
                    }
                    cx.notify();
                }
                QuoteStoreUiEvent::MarketIndexesChanged
                | QuoteStoreUiEvent::MarketOverviewChanged => cx.notify(),
                QuoteStoreUiEvent::IndexTimelineChanged => cx.notify(),
                QuoteStoreUiEvent::FinanceCalendarChanged => cx.notify(),
                QuoteStoreUiEvent::MarketSectorsChanged => {
                    this.refresh_sectors(cx);
                    cx.notify();
                }
                QuoteStoreUiEvent::SidePanelsChanged | QuoteStoreUiEvent::WatchlistChanged => cx.notify(),
                QuoteStoreUiEvent::SessionChanged => {
                    this.refresh_quotes(cx);
                    this.ensure_active_sectors(cx);
                    this.ensure_finance_calendar(cx);
                    this.ensure_heatmap(cx);
                    this.ensure_selected_sector(cx);
                    cx.notify();
                }
                _ => {}
            },
        );
        subscriptions.push(sub_store);

        let sub_quote_table = cx.subscribe_in(
            &quote_table,
            window,
            |this, table, ev: &TableEvent, _, cx| match ev {
                TableEvent::SelectRow(row_ix) => {
                    this.selected_quote = table.read(cx).delegate().rows.get(*row_ix)
                        .map(|row| row.counter_id.clone());
                }
                TableEvent::ClearSelection => this.selected_quote = None,
                TableEvent::DoubleClickedRow(row_ix) => this.open_quote(*row_ix, cx),
                _ => {}
            },
        );
        subscriptions.push(sub_quote_table);
        subscriptions.push(cx.subscribe_in(
            &sector_table,
            window,
            |this, table, event: &TableEvent, _, cx| match event {
                TableEvent::SelectRow(row) => {
                    if let Some(sector) = table.read(cx).delegate().rows.get(*row) {
                        this.select_sector(sector.code.clone(), cx);
                    }
                }
                TableEvent::DoubleClickedRow(row) => {
                    if let Some(sector) = table.read(cx).delegate().rows.get(*row) {
                        this.sector_detail_visible = true;
                        this.select_sector(sector.code.clone(), cx);
                        this.ensure_selected_sector(cx);
                        cx.notify();
                    }
                }
                _ => {}
            },
        ));

        Self {
            store,
            market,
            tab: MarketTab::Overview,
            sector_kind: SectorKind::Industry,
            selected_sector: None,
            sector_detail_visible: false,
            sector_detail_expanded: false,
            board_filter: QuoteBoardFilter::All,
            selected_index: None,
            calendar_industry: None,
            calendar_type: None,
            calendar_scroll: ScrollHandle::new(),
            calendar_expanded_days: HashSet::new(),
            calendar_scroll_to_selected: false,
            heatmap_metric: HeatmapMetric::default(),
            heatmap_grouped: true,
            heatmap_connect_only: true,
            heatmap_size: size(px(0.), px(0.)),
            overview_split: cx.new(|_| ResizableState::default()),
            hot_sectors_scroll: ScrollHandle::new(),
            alerts_watched_only: false,
            sector_table,
            quote_table,
            selected_quote: None,
            _subscriptions: subscriptions,
        }
    }

    fn set_market(&mut self, market: MarketFilter, cx: &mut Context<Self>) {
        if self.market == market {
            return;
        }
        if SectorDataset::Overview(self.market.into()) != SectorDataset::Overview(market.into()) {
            self.hot_sectors_scroll.set_offset(point(px(0.), px(0.)));
        }
        self.market = market;
        self.reset_calendar_list();
        if !crate::store::SectorMarket::from(market).has_concepts() {
            self.sector_kind = SectorKind::Industry;
        }
        self.selected_index = None;
        self.selected_sector = None;
        self.board_filter = QuoteBoardFilter::All;
        self.refresh_sectors(cx);
        self.refresh_quotes(cx);
        self.ensure_active_sectors(cx);
        self.ensure_heatmap(cx);
        self.ensure_finance_calendar(cx);
        cx.notify();
    }

    fn set_tab(&mut self, tab: MarketTab, cx: &mut Context<Self>) {
        self.tab = tab;
        if tab == MarketTab::Overview {
            self.refresh_quotes(cx);
        }
        self.ensure_active_sectors(cx);
        self.ensure_heatmap(cx);
        self.ensure_finance_calendar(cx);
        self.ensure_selected_sector(cx);
        cx.notify();
    }

    fn set_sector_kind(&mut self, kind: SectorKind, cx: &mut Context<Self>) {
        if self.sector_kind == kind {
            return;
        }
        self.sector_kind = kind;
        self.selected_sector = None;
        self.sector_detail_visible = false;
        self.sector_detail_expanded = false;
        self.refresh_sectors(cx);
        self.sector_table.update(cx, |table, cx| table.scroll_to_row(0, cx));
        self.ensure_active_sectors(cx);
        cx.notify();
    }

    fn select_sector(&mut self, code: String, cx: &mut Context<Self>) {
        if self.selected_sector.as_deref() == Some(&code) {
            return;
        }
        self.selected_sector = Some(code);
        self.sync_sector_selection(true, cx);
        self.ensure_selected_sector(cx);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn highlighted_sector(&self, cx: &App) -> Option<String> {
        let table = self.sector_table.read(cx);
        table.selected_row().and_then(|row| {
            table.delegate().rows.get(row).map(|sector| sector.code.clone())
        })
    }

    #[cfg(test)]
    pub(crate) fn active_heatmap_metric(&self) -> HeatmapMetric {
        self.heatmap_metric
    }

    fn ensure_selected_sector(&self, cx: &mut Context<Self>) {
        if self.tab == MarketTab::Sectors && self.sector_detail_visible && let Some(code) = &self.selected_sector {
            let store = self.store.read(cx);
            if !store.logged_in() {
                return;
            }
            let load_stocks = matches!(store.constituents_for(code), RemoteData::Idle | RemoteData::LoginRequired);
            let load_quote = matches!(store.sector_quote(code), RemoteData::Idle | RemoteData::LoginRequired);
            if load_stocks || load_quote {
                self.store.update(cx, |store, cx| {
                    if load_stocks { store.load_constituents_for(code, cx); }
                    if load_quote { store.load_sector_quote(code, cx); }
                });
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn active_tab_name(&self) -> &'static str {
        self.tab.label()
    }

    /// 行情列表当前行数（快照工具 / 测试用）
    pub fn quote_table_rows(&self, cx: &App) -> usize {
        self.quote_table.read(cx).delegate().rows.len()
    }

    /// Counts the loaded rates on visible stock rows for the desktop snapshot checks.
    pub fn visible_quote_rate_counts(&self, cx: &App) -> [usize; 3] {
        let table = self.quote_table.read(cx);
        let visible = table.visible_range().rows().clone();
        let mut counts = [0; 3];
        for row in table.delegate().rows.iter().skip(visible.start).take(visible.len()) {
            for (column, count) in (8..=10).zip(&mut counts) {
                *count += usize::from(row.number(column).is_some());
            }
        }
        counts
    }

    /// 工作区进入市场页时请求当前子页的数据。
    pub fn ensure_sectors_loaded(&self, cx: &mut Context<Self>) {
        self.ensure_active_sectors(cx);
        self.ensure_heatmap(cx);
    }

    /// 测试 / 快照用：切到指定市场的总览。
    pub fn debug_show_overview(&mut self, market: MarketFilter, cx: &mut Context<Self>) {
        self.set_market(market, cx);
        self.set_tab(MarketTab::Overview, cx);
    }

    /// 测试 / 快照用：切到财报日历 tab
    pub fn debug_show_earnings(&mut self, cx: &mut Context<Self>) {
        self.set_tab(MarketTab::Earnings, cx);
    }

    /// 测试 / 快照用：切到指定市场的板块页。
    pub fn debug_show_sectors(&mut self, market: MarketFilter, concepts: bool, cx: &mut Context<Self>) {
        self.set_market(market, cx);
        self.set_sector_kind(if concepts { SectorKind::Concept } else { SectorKind::Industry }, cx);
        self.set_tab(MarketTab::Sectors, cx);
    }

    /// 测试 / 快照用：直接切到某市场的热力图 tab
    pub fn debug_show_heatmap(&mut self, market: MarketFilter, cx: &mut Context<Self>) {
        self.set_market(market, cx);
        self.set_tab(MarketTab::Heatmap, cx);
    }

    fn ensure_finance_calendar(&self, cx: &mut Context<Self>) {
        if self.tab != MarketTab::Earnings {
            return;
        }
        let market = self.market;
        let store = self.store.read(cx);
        if store.finance_calendar_market() != market {
            self.store.update(cx, |store, cx| store.set_finance_calendar_market(market, cx));
        } else if store.logged_in()
            && (matches!(store.finance_calendar_week(), RemoteData::Idle | RemoteData::LoginRequired)
                || matches!(store.finance_calendar_preview(), RemoteData::Idle | RemoteData::LoginRequired))
        {
            self.store.update(cx, |store, cx| store.load_finance_calendar(cx));
        }
    }

    fn heatmap_dataset(&self) -> &'static str {
        let market = heatmap_market_param(self.market);
        if self.tab == MarketTab::Heatmap && market == "CN" && self.heatmap_connect_only {
            HEATMAP_CN_CONNECT
        } else {
            market
        }
    }

    /// 总览行情始终读取全市场快照，热力图可独立切换范围。
    fn ensure_heatmap(&self, cx: &mut Context<Self>) {
        if !matches!(self.tab, MarketTab::Overview | MarketTab::Heatmap) {
            return;
        }
        let market = self.heatmap_dataset();
        let store = self.store.read(cx);
        if store.logged_in()
            && matches!(
                store.heatmap(market),
                RemoteData::Idle | RemoteData::LoginRequired
            )
        {
            self.store
                .update(cx, |store, cx| store.load_heatmap(market.to_owned(), cx));
        }
    }

    fn ensure_active_sectors(&self, cx: &mut Context<Self>) {
        let market = self.market.into();
        let dataset = match self.tab {
            MarketTab::Overview => SectorDataset::Overview(market),
            MarketTab::Sectors => self.sector_kind.dataset(self.market),
            _ => return,
        };
        let store = self.store.read(cx);
        if store.logged_in()
            && matches!(store.market_sectors(dataset), RemoteData::Idle | RemoteData::LoginRequired)
        {
            self.store
                .update(cx, |store, cx| store.load_market_sectors(dataset, cx));
        }
    }

    fn set_board_filter(&mut self, filter: QuoteBoardFilter, cx: &mut Context<Self>) {
        if self.board_filter == filter {
            return;
        }
        self.board_filter = filter;
        self.refresh_quotes(cx);
        cx.notify();
    }

    fn refresh_sectors(&self, cx: &mut Context<Self>) {
        let dataset = self.sector_kind.dataset(self.market);
        let rows = self.store.read(cx).market_sectors(dataset).value().cloned().unwrap_or_default();
        let reveal = self.selected_sector.is_some() && self.sector_table.read(cx).selected_row().is_none();
        self.sector_table.update(cx, |table, cx| {
            table.delegate_mut().set_rows(rows);
            cx.notify();
        });
        self.sync_sector_selection(reveal, cx);
    }

    fn sync_sector_selection(&self, reveal: bool, cx: &mut Context<Self>) {
        self.sector_table.update(cx, |table, cx| {
            let row = self.selected_sector.as_deref().and_then(|code| {
                table.delegate().rows.iter().position(|sector| sector.code == code)
            });
            match row {
                Some(row) if table.selected_row() != Some(row) => {
                    table.set_selected_row(row, cx);
                    if reveal {
                        table.scroll_to_row(row, cx);
                    }
                }
                None if table.selected_row().is_some() => table.clear_selection(cx),
                _ => {}
            }
        });
    }

    fn sector_status(&self, dataset: SectorDataset, retry_id: &'static str, cx: &Context<Self>) -> Div {
        let label = match dataset {
            SectorDataset::Concepts(_) => "概念板块",
            SectorDataset::Directory(_) => "行业板块",
            SectorDataset::Overview(_) => "热门板块",
        };
        match self.store.read(cx).market_sectors(dataset) {
            RemoteData::Ready(_) => super::data_empty_text(format!("暂无{label}"), cx),
            RemoteData::LoginRequired => data_login(cx),
            RemoteData::Failed => super::data_empty_text(format!("{label}加载失败"), cx).child(
                div().debug_selector(move || retry_id.to_owned()).child(
                    Button::new(retry_id).xsmall().outline().label("重试")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.store.update(cx, |store, cx| store.load_market_sectors(dataset, cx));
                        })),
                ),
            ),
            RemoteData::Idle | RemoteData::Loading => super::data_empty_text(format!("正在加载{label}…"), cx),
        }
    }

    pub(crate) fn bind_keys(cx: &mut App) {
        cx.bind_keys([KeyBinding::new("enter", OpenSelectedQuote, Some("MarketQuotes"))]);
    }

    fn open_quote(&self, row_ix: usize, cx: &mut Context<Self>) {
        if let Some(symbol) = self.quote_table.read(cx).delegate().symbol_at(row_ix) {
            cx.emit(MarketViewEvent::OpenStock(symbol));
        }
    }

    fn sync_quote_selection(&self, cx: &mut Context<Self>) {
        let Some(symbol) = self.selected_quote.as_deref() else {
            return;
        };
        self.quote_table.update(cx, |table, cx| {
            let selected = table.delegate().rows.iter().position(|row| row.counter_id == symbol);
            match (selected, table.selected_row()) {
                (Some(row), previous) if previous != Some(row) => table.set_selected_row(row, cx),
                (None, Some(_)) => table.clear_selection(cx),
                _ => {}
            }
        });
    }

    fn refresh_quotes(&self, cx: &mut Context<Self>) {
        let rows = market_quote_rows(self.store.read(cx), self.market, self.board_filter);
        self.quote_table.update(cx, |table, cx| {
            table.delegate_mut().set_rows(rows);
            cx.notify();
        });
        self.sync_quote_selection(cx);
        let range = self.quote_table.read(cx).visible_range().rows().clone();
        self.load_visible_quote_fields(range, cx);
    }

    fn load_visible_quote_fields(&self, range: Range<usize>, cx: &mut Context<Self>) {
        if self.tab != MarketTab::Overview || self.board_filter == QuoteBoardFilter::Indexes || range.is_empty() {
            return;
        }
        let rows = &self.quote_table.read(cx).delegate().rows;
        let start = range.start.saturating_sub(8);
        let symbols = rows.iter().skip(start).take((range.end + 8 - start).min(100))
            .filter(|row| row.counter_id.starts_with("ST/"))
            .map(|row| row.counter_id.clone())
            .collect();
        self.store.update(cx, |store, _| store.load_market_quote_fields(symbols));
    }

    fn render_index_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.store.read(cx).market_indexes();
        let live = data.value();
        // 收集为owned数据，避免借用贯穿后续 store.update 与元素构建
        let choices: Vec<_> = live
            .into_iter()
            .flat_map(|live| &live.indexes)
            .map(|index| {
                (
                    index.counter_id.clone(),
                    index.name.clone(),
                    index.market.clone(),
                )
            })
            .collect();
        // 指数市场归属按 counter_id 前缀判（接口的 market 字段是笼统的 "CN"，
        // 分不出沪/深 —— 选沪市时必须只出 IX/SH/*，选深市只出 IX/SZ/*）
        let index_matches = |symbol: &str, market: &str| -> bool {
            match self.market {
                MarketFilter::Sh => symbol.starts_with("IX/SH/"),
                MarketFilter::Sz => symbol.starts_with("IX/SZ/"),
                _ => self.market.matches_market(market),
            }
        };
        let selected = self
            .selected_index
            .as_deref()
            .and_then(|symbol| choices.iter().find(|(id, ..)| id == symbol))
            .or_else(|| {
                choices
                    .iter()
                    .find(|(id, _, market)| index_matches(id, market))
            });
        let (symbol, name) = selected.map_or(("".to_owned(), "".to_owned()), |(symbol, name, _)| {
            (symbol.clone(), name.clone())
        });
        let quote = live.and_then(|live| live.quote(symbol.as_str()));
        let waiting = data.is_loading()
            || (selected.is_some() && quote.is_none() && live.is_some_and(|live| live.waiting()));
        let last = quote.map(|quote| quote.last);
        let change = quote.and_then(|quote| quote.change);
        let change_pct = quote.and_then(|quote| quote.change_percent);
        let empty = live.is_some() && selected.is_none();
        let login_required = matches!(data, RemoteData::LoginRequired);
        let color = change_pct.map_or(cx.theme().muted_foreground, |rate| {
            change_color(rate, &symbol, cx)
        });
        let push_points = quote
            .map(|quote| {
                quote.samples.iter()
                    .map(|sample| (sample.timestamp * 1_000, sample.point))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let timeline_symbol = symbol.clone();
        let timeline_name = name.clone();

        // 借用结束后再触发分时线惰性加载（Idle 时发一次请求）。
        if !symbol.is_empty() && last.is_some() {
            let symbol_for_probe = symbol.clone();
            self.store.update(cx, |store, cx| {
                store.load_index_timeline(symbol_for_probe, cx);
            });
        }
        let (timeline, timeline_error) = self.store.read(cx).index_timeline();
        let timeline_data = timeline.value().filter(|timeline| timeline.symbol == symbol);
        let rest_points = timeline_data.map_or(&[][..], |timeline| timeline.points.as_slice());
        let (points, uses_rest) = index_session_points(&symbol, rest_points, &push_points);
        let timeline_prev_close = timeline_data.filter(|_| uses_rest).and_then(|timeline| timeline.prev_close);
        let timeline_failed = matches!(timeline, RemoteData::Failed);
        let timeline_login = matches!(timeline, RemoteData::LoginRequired);
        let timeline_error = timeline_error.map(str::to_owned);
        let view = cx.entity().downgrade();
        let more: Vec<_> = choices
            .iter()
            .filter(|(_, _, market)| !self.market.matches_market(market))
            .map(|(sym, label, market)| {
                (sym.clone(), format!("{market} · {label}"), *sym == symbol)
            })
            .collect();
        let detail_symbol = symbol.clone();

        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .px_4()
            .py_3()
            .gap_1p5()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("大盘指数"),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .when(!more.is_empty(), |row| {
                                row.child(
                                    Button::new("mkt-index-more")
                                        .xsmall()
                                        .ghost()
                                        .label("更多指数")
                                        .dropdown_menu(move |menu, _, _| {
                                            more.iter().fold(
                                                menu,
                                                |menu, (symbol, label, active)| {
                                                    let view = view.clone();
                                                    let symbol = symbol.clone();
                                                    menu.item(
                                                        PopupMenuItem::new(label.clone())
                                                            .checked(*active)
                                                            .on_click(move |_, _, cx| {
                                                                let _ =
                                                                    view.update(cx, |this, cx| {
                                                                        this.selected_index =
                                                                            Some(symbol.clone());
                                                                        cx.notify();
                                                                    });
                                                            }),
                                                    )
                                                },
                                            )
                                        }),
                                )
                            })
                            .when(!symbol.is_empty(), |row| {
                                row.child(
                                    Button::new("mkt-index-detail")
                                        .xsmall()
                                        .ghost()
                                        .label("详情 >")
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(MarketViewEvent::OpenStock(
                                                detail_symbol.clone(),
                                            ));
                                        })),
                                )
                            }),
                    ),
            )
            .child(
                h_flex().flex_wrap().gap_1().children(
                    choices
                        .into_iter()
                        .filter(|(sym, _, market)| {
                            index_matches(sym, market) || *sym == symbol
                        })
                        .map(|(sym, label, _)| {
                            let active = sym == symbol;
                            let sym = sym.to_owned();
                            Button::new(SharedString::from(format!("mkt-idx-{sym}")))
                                .xsmall()
                                .when(active, |b| b.primary())
                                .when(!active, |b| b.ghost())
                                .label(label.to_owned())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.selected_index = Some(sym.clone());
                                    cx.notify();
                                }))
                        }),
                ),
            )
            .when(waiting, |card| card.child(Skeleton::new().w_40().h_6()))
            .when(empty, |card| card.child(data_empty("暂无指数", cx)))
            .when(login_required, |card| card.child(data_login(cx)))
            .when(!login_required && !empty && !waiting && last.is_none(), |card| {
                card.child(data_empty("行情暂不可用", cx).child(
                    Button::new("market-indexes-retry")
                        .xsmall()
                        .outline()
                        .label("重试")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |store, cx| store.retry_market_indexes(cx));
                        })),
                ))
            })
            .when_some(last, |card, last| {
                let change = match (change, change_pct) {
                    (Some(change), Some(rate)) => format!("{change:+.2}  {:+.2}%", rate * 100.0),
                    _ => "—".into(),
                };
                card.child(market_quote_line(format!("{last:.2}"), change, color, cx))
            })
            .when(!symbol.is_empty() && last.is_some(), |card| {
                card.child(self.render_index_timeline(
                    &timeline_symbol,
                    &timeline_name,
                    points,
                    timeline_prev_close,
                    timeline_error,
                    timeline_failed,
                    timeline_login,
                    color,
                    cx,
                ))
            })
    }

    /// 大盘指数当日分时面积图。REST 历史与更新的实时分钟共用固定横轴。
    #[allow(clippy::too_many_arguments)]
    fn render_index_timeline(
        &self,
        symbol: &str,
        name: &str,
        points: Vec<IndexPoint>,
        prev_close: Option<f64>,
        timeline_error: Option<String>,
        timeline_failed: bool,
        timeline_login: bool,
        color: Hsla,
        cx: &mut Context<Self>,
    ) -> Div {
        if points.len() >= 2 {
            return self.timeline_chart(points, prev_close, symbol, name, color);
        }
        if timeline_login {
            return data_login(cx);
        }
        if timeline_failed {
            let reason = timeline_error.unwrap_or_else(|| "分时线加载失败".to_owned());
            return data_empty("分时线加载失败", cx)
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child(reason),
                )
                .child(
                    Button::new("index-timeline-retry")
                        .xsmall()
                        .outline()
                        .label("重试")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store
                                .update(cx, |store, cx| store.retry_index_timeline(cx));
                        })),
                );
        }
        data_empty("正在加载分时线…", cx)
    }

    fn timeline_chart(
        &self,
        points: Vec<IndexPoint>,
        prev_close: Option<f64>,
        symbol: &str,
        name: &str,
        color: Hsla,
    ) -> Div {
        let name = SharedString::from(name.to_owned());
        // gpui-kit 的 AreaChart 默认把 0 并进 y 轴范围（适合柱状图），分时图
        // 基数大（道指 5 万点、波动 ±100）会被压成贴顶直线、面积填满整个画布。
        // 这里按数据实际范围 + 昨收基准线定 y 轴，上下各留 10% 呼吸空间。
        let y_domain = timeline_y_domain(&points, prev_close);
        let chart = AreaChart::new(points)
            .id(SharedString::from(format!("mkt-area-{symbol}")))
            .x(|p| format_index_minute(p.timestamp_ms))
            .x_position(|p| p.position)
            .y(|p| p.value)
            .linear()
            .stroke(color)
            .fill(color.opacity(0.16))
            .grid(true)
            .x_axis(false)
            .tooltip_title(move |p| format!("{name} {}", format_index_minute(p.timestamp_ms)).into())
            .tooltip_value(|_, _, v| SharedString::from(format!("{v:.2}")));
        let chart = match y_domain {
            // 官方分时图带昨收基准虚线
            Some((min, max)) => {
                let chart = chart.y_domain(min, max);
                if let Some(close) = prev_close {
                    chart.reference_line(close)
                } else {
                    chart
                }
            }
            None => chart,
        };
        div().flex_1().min_h_0().w_full().child(chart)
    }

    fn render_popular_stocks(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        v_flex()
            .w_full()
            .flex_shrink_0()
            .px_4()
            .py_3()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("热门标的"))
            .child(h_flex().w_full().gap_2().children(US_POPULAR_SYMBOLS.iter().map(|&symbol| {
                let ticker = symbol.trim_start_matches("US/");
                let quote = store.quote(symbol);
                let price = quote
                    .map(|q| q.last_done.as_str())
                    .filter(|price| !price.is_empty())
                    .unwrap_or("—");
                let rate = quote
                    .and_then(|q| q.change_percent.parse::<f64>().ok())
                    .filter(|rate| rate.is_finite());
                let change = rate.map_or_else(
                    || "—".to_owned(),
                    |rate| format!("{:+.2}%", rate * 100.0),
                );
                let color = rate.map_or(cx.theme().muted_foreground, |rate| {
                    change_color(rate, symbol, cx)
                });
                Button::new(symbol)
                    .outline()
                    .accessibility_label(ticker)
                    .flex_1()
                    .min_w_0()
                    .h_auto()
                    .px_3()
                    .py_2()
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(ticker))
                            .child(market_quote_line(price.to_owned(), change, color, cx)),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(MarketViewEvent::OpenStock(symbol.to_owned()));
                    }))
            })))
    }

    fn reload_market_overview(&self, cx: &mut Context<Self>) {
        self.store
            .update(cx, QuoteStoreEntity::load_market_overview);
    }

    fn market_alert_scope(&self) -> &'static str {
        match self.market {
            MarketFilter::Sh | MarketFilter::Sz | MarketFilter::Cn => "沪深",
            market => market.label(),
        }
    }

    fn market_alerts(&self, cx: &App) -> Vec<ChangeAlert> {
        let store = self.store.read(cx);
        let alerts = store.market_overview().value()
            .and_then(|overview| overview.alerts(self.market))
            .unwrap_or_default();
        if self.alerts_watched_only {
            let watched = store.watched_counter_ids();
            alerts.iter().filter(|alert| watched.contains(&lb_client::desktop_counter_id(&alert.symbol)))
                .cloned().collect()
        } else {
            alerts.to_vec()
        }
    }

    fn empty_market_alerts(&self, cx: &mut Context<Self>) -> Div {
        match self.store.read(cx).market_overview() {
            RemoteData::Idle | RemoteData::Loading => data_empty("正在加载市场异动…", cx),
            RemoteData::LoginRequired => data_login(cx),
            RemoteData::Ready(overview) if overview.alerts(self.market).is_some() => {
                data_empty(if self.alerts_watched_only { "暂无自选异动" } else { "暂无市场异动" }, cx)
            }
            _ => data_empty("市场异动加载失败", cx).child(
                Button::new("market-alerts-retry")
                    .xsmall()
                    .outline()
                    .label("重试")
                    .on_click(cx.listener(|this, _, _, cx| this.reload_market_overview(cx))),
            ),
        }
    }

    fn render_alerts_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mono = cx.theme().mono_font_family.clone();
        let alerts = self.market_alerts(cx);
        let empty = alerts.is_empty();

        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .px_4()
            .py_3()
            .gap_1p5()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground)
                            .child("市场异动"),
                    )
                    .child(
                        Button::new("mkt-alerts-more")
                            .xsmall()
                            .ghost()
                            .label("查看全部")
                            .debug_selector(|| "mkt-alerts-more".into())
                            .on_click(cx.listener(|this, _, _, cx| this.set_tab(MarketTab::Alerts, cx))),
                    ),
            )
            .child(h_flex().gap_1().children([
                ("mkt-alerts-market", self.market_alert_scope(), false),
                ("mkt-alerts-watchlist", "自选", true),
            ].into_iter().map(|(id, label, watched)| {
                let active = self.alerts_watched_only == watched;
                Button::new(id).xsmall().label(label)
                    .when(active, |button| button.outline())
                    .when(!active, |button| button.ghost())
                    .toggled(active)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.alerts_watched_only = watched;
                        cx.notify();
                    }))
            })))
            .child(
                v_flex()
                    .id("mkt-overview-alerts")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .when(empty, |content| content.child(self.empty_market_alerts(cx)))
                    .children(alerts.into_iter().enumerate().map(|(ix, alert)| {
                        let dir = alert_direction(alert.alert_type, &alert.alert_name);
                        let color = change_color(dir, &alert.symbol, cx);
                        let arrow = if dir > 0.0 { "▲" } else if dir < 0.0 { "▼" } else { "·" };
                        let sym = alert.symbol.clone();
                        let row_id = format!("mkt-ov-alert-{sym}-{}-{ix}", alert.timestamp);
                        h_flex()
                            .id(SharedString::from(row_id.clone()))
                            .debug_selector(move || row_id.clone())
                            .w_full()
                            .flex_shrink_0()
                            .px_1()
                            .gap_1p5()
                            .items_center()
                            .rounded(cx.theme().radius)
                            .hover(|s| s.bg(cx.theme().list_hover))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(MarketViewEvent::OpenStock(sym.clone()));
                            }))
                            .child(div().text_xs().text_color(color).child(arrow))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .font_family(mono.clone())
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format_hms(alert.timestamp)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(cx.theme().foreground)
                                    .truncate()
                                    .child(alert.name),
                            )
                            .child(
                                div()
                                    .w(relative(0.29))
                                    .min_w_0()
                                    .text_right()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(alert.alert_name),
                            )
                            .child(
                                div()
                                    .w(relative(0.25))
                                    .min_w_0()
                                    .text_right()
                                    .truncate()
                                    .text_xs()
                                    .font_family(mono.clone())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color)
                                    .child(alert.values.join(" ")),
                            )
                    })),
            )
    }

    fn render_distribution_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.store.read(cx).market_overview();
        let content = if let Some(distribution) =
            data.value().and_then(|data| data.distribution(self.market))
        {
            let symbol = match self.market {
                MarketFilter::Us => sector_color_symbol("US"),
                MarketFilter::Hk => sector_color_symbol("HK"),
                MarketFilter::Sg => sector_color_symbol("SG"),
                _ => sector_color_symbol("SH"),
            };
            let (up, down) = up_down_colors(symbol, cx);
            let muted = cx.theme().muted_foreground;
            let neutral = cx.theme().border;
            let bars = [
                ("<−7", distribution.falls[3], down),
                ("−7~−5", distribution.falls[2], down),
                ("−5~−3", distribution.falls[1], down),
                ("−3~0", distribution.falls[0], down),
                ("0", distribution.flat, neutral),
                ("0~3", distribution.rises[0], up),
                ("3~5", distribution.rises[1], up),
                ("5~7", distribution.rises[2], up),
                (">7", distribution.rises[3], up),
            ];
            let max_count = bars.iter().map(|(_, count, _)| *count).max().unwrap_or(0).max(1);
            let (rises, falls) = distribution.totals();
            let total = (rises + falls + distribution.flat).max(1) as f32;
            let updated = distribution.timestamp.and_then(|seconds| {
                let date = chrono::DateTime::from_timestamp(seconds, 0)?;
                let offset = chrono::FixedOffset::east_opt(8 * 3600)?;
                Some(date.with_timezone(&offset).format("%m/%d %H:%M 更新").to_string())
            });

            v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .gap_1()
                .text_xs()
                .child(h_flex().justify_between().gap_1().text_color(muted)
                    .child(format!("{} · %", self.market_alert_scope()))
                    .when_some(updated, |row, time| row.child(div().truncate().child(time))))
                .child(h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .pt_3()
                    .children(bars.into_iter().enumerate().map(|(index, (label, count, color))| {
                        let ratio = count as f32 / max_count as f32;
                        v_flex().flex_1().min_w_0().items_center()
                            .child(v_flex().flex_1().min_h_0().w_full().items_center().justify_end()
                                .child(div().relative()
                                    .w(relative(0.38)).max_w_4()
                                    .h(relative(ratio)).min_h(px(if count > 0 { 1. } else { 0. }))
                                    .flex_shrink_0().bg(color)
                                    .debug_selector(move || format!("mkt-dist-bar-{index}"))
                                    .child(div().absolute().bottom(relative(1.))
                                        .left(px(-14.)).right(px(-14.)).text_center()
                                        .text_size(px(9.)).whitespace_nowrap().text_color(muted)
                                        .child(count.to_string()))))
                            .child(div().w_full().text_center().truncate().text_size(px(9.))
                                .text_color(muted).child(label))
                    })))
                .child(h_flex().w_full().h_1().overflow_hidden().rounded_full()
                    .bg(neutral)
                    .children([(falls, down), (distribution.flat, neutral), (rises, up)]
                        .into_iter().map(|(count, color)| {
                            div().h_full().flex_shrink_0().w(relative(count as f32 / total)).bg(color)
                        })))
                .child(h_flex().w_full().justify_between().gap_1().text_size(px(10.))
                    .debug_selector(|| "mkt-dist-summary".into())
                    .child(div().text_color(down).child(format!("下跌 {falls}")))
                    .child(div().text_color(muted).child(format!("平盘 {}", distribution.flat)))
                    .child(div().text_color(up).child(format!("上涨 {rises}"))))
                .when(distribution.falls[4] > 0 || distribution.rises[4] > 0, |chart| {
                    chart.child(h_flex().justify_between().text_color(muted).text_size(px(10.))
                        .child(format!("跌停 {}", distribution.falls[4]))
                        .child(format!("涨停 {}", distribution.rises[4])))
                })
        } else {
            match data {
                RemoteData::Idle | RemoteData::Loading => data_empty("正在加载涨跌分布…", cx),
                RemoteData::LoginRequired => data_login(cx),
                _ => data_empty("涨跌分布加载失败", cx).child(
                    Button::new("market-distribution-retry")
                        .xsmall()
                        .outline()
                        .label("重试")
                        .on_click(cx.listener(|this, _, _, cx| this.reload_market_overview(cx))),
                ),
            }
        };

        // 官方布局里 trend_distribution 是顶行第三栏（373.24 / 1328 ≈ 28%），
        // 不是固定窄卡，所以这里跟随父容器弹性铺满。
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .px_4()
            .py_3()
            .gap_2()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("涨跌分布"))
            .child(content)
    }

    /// 行情列表区（官方 quote_list 面板）：顶部筛选条 + 虚拟化表格。
    fn render_quote_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let market = heatmap_market_param(self.market);
        let snapshot = self.store.read(cx).heatmap(market);
        let rows = self.quote_table_rows(cx);
        let status = if self.board_filter == QuoteBoardFilter::Indexes {
            format!("{rows} 个指数")
        } else {
            match snapshot {
                RemoteData::Ready(_) => format!("行情快照 · {rows} 条"),
                RemoteData::Loading | RemoteData::Idle => "正在加载市场行情…".into(),
                RemoteData::Failed => format!("市场行情加载失败 · 本地 {rows} 条"),
                RemoteData::LoginRequired => "".into(),
            }
        };
        let refreshing = matches!(snapshot, RemoteData::Loading);
        // 根用 size_full 而非 flex_1：外层三区已经是 flex 分配好的容器，
        // 内层再 flex_1 会形成嵌套 flex-basis:0 链，DataTable 的 size_full 算出 0 高
        // （自选面板同样是 size_full 根 → 能显示行）
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .justify_between()
                    .items_center()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().foreground)
                                    .child("行情列表"),
                            )
                            .children(
                                [
                                    QuoteBoardFilter::All,
                                    QuoteBoardFilter::MainBoard,
                                    QuoteBoardFilter::TechGrowth,
                                    QuoteBoardFilter::Indexes,
                                ]
                                .into_iter()
                                .filter(|filter| filter.available_in(self.market))
                                .map(|f| {
                                    let active = self.board_filter == f;
                                    Button::new(ElementId::Name(SharedString::from(format!(
                                        "mkt-board-{:?}",
                                        f
                                    ))))
                                    .xsmall()
                                    .when(active, |b| b.primary())
                                    .when(!active, |b| b.ghost())
                                    .label(f.label(self.market))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_board_filter(f, cx);
                                    }))
                                }),
                            ),
                    )
                    .child(h_flex().gap_2().min_w_0()
                        .child(div().truncate().text_xs().text_color(cx.theme().muted_foreground).child(status))
                        .when(self.board_filter != QuoteBoardFilter::Indexes && self.store.read(cx).logged_in(), |tools| {
                            tools.child(Button::new("mkt-quote-refresh").xsmall().ghost()
                                .label("刷新").disabled(refreshing)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.update(cx, |store, cx| {
                                        store.refresh_market_quote_fields();
                                        store.retry_heatmap(market, cx);
                                    });
                                })))
                        })),
            )
            .child(
                if !self.store.read(cx).logged_in() {
                    data_login(cx).into_any_element()
                } else if self.quote_table_rows(cx) == 0 {
                    data_empty("暂无符合条件的行情", cx).into_any_element()
                } else {
                    div().flex_1().min_h_0().w_full()
                        .key_context("MarketQuotes")
                        .on_action(cx.listener(|this, _: &OpenSelectedQuote, window, cx| {
                            let table = this.quote_table.read(cx);
                            if table.focus_handle(cx).is_focused(window)
                                && let Some(row) = table.selected_row()
                            {
                                this.open_quote(row, cx);
                            }
                        }))
                        .child(DataTable::new(&self.quote_table)
                            .accessibility_label("行情列表")
                            .with_size(Size::Small).stripe(true).bordered(false))
                        .into_any_element()
                },
            )
    }

    /// 行业趋势区（官方 industry_trend 面板）：复用热门板块带，作为独立面板占位。
    /// 美股市场下额外挂上官方「热门股票」条。
    fn render_industry_trend(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .when(self.market == MarketFilter::Us, |band| {
                band.child(
                    div()
                        .flex_shrink_0()
                        .child(self.render_popular_stocks(cx)),
                )
            })
            .child(self.render_hot_sectors_band(cx))
    }

    /// 大盘指数区（官方 market_indices 面板）。
    fn render_market_indices(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(self.render_index_card(cx))
    }

    /// 市场异动区（官方 market_monitor 面板）。
    fn render_market_monitor(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(self.render_alerts_card(cx))
    }

    /// 涨跌分布区（官方 trend_distribution 面板）。
    fn render_trend_distribution(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(self.render_distribution_card(cx))
    }

    /// 官方市场页 Overview 布局（源自官方 DockAreaState 落库数据）：
    ///
    /// ```text
    /// <上下> 421.45 : 278.51 : 206.04  →  46.5% : 30.7% : 22.7%
    ///   <左右> 492.51 : 462.25 : 373.24  →  37.1% : 34.8% : 28.1%
    ///     market_indices | market_monitor | trend_distribution
    ///   industry_trend
    ///   quote_list
    /// ```
    fn render_overview(&self, cx: &mut Context<Self>) -> AnyElement {
        const TOP_BAND: f32 = 0.4652;
        const MID_BAND: f32 = 0.3074;
        const INDICES_COL: f32 = 0.3709;
        const MONITOR_COL: f32 = 0.3481;

        let top = h_flex()
            .size_full()
            .items_stretch()
            .overflow_hidden()
            .debug_selector(|| "mkt-overview-top".into())
            .child(
                div().flex_basis(relative(INDICES_COL)).flex_shrink_1().min_w_0().h_full()
                    .child(self.render_market_indices(cx)),
            )
            .child(
                div().flex_basis(relative(MONITOR_COL)).flex_shrink_1().min_w_0().h_full()
                    .child(self.render_market_monitor(cx)),
            )
            .child(
                div().flex_1().min_w_0().h_full().child(self.render_trend_distribution(cx)),
            );
        let industry = v_flex().size_full().overflow_hidden()
            .debug_selector(|| "mkt-overview-industry".into())
            .child(self.render_industry_trend(cx));
        let quotes = div().size_full().overflow_hidden()
            .debug_selector(|| "mkt-overview-quotes".into())
            .child(self.render_quote_list(cx));

        div().flex_1().min_h_0().w_full().overflow_hidden().child(
            v_resizable("mkt-overview")
                .with_state(&self.overview_split)
                .child(resizable_panel().flex_basis(relative(TOP_BAND))
                    .size_range(px(146.)..Pixels::MAX).child(top))
                .child(resizable_panel().flex_basis(relative(MID_BAND))
                    .size_range(px(84.)..Pixels::MAX).child(industry))
                .child(resizable_panel().flex_basis(relative(1.0 - TOP_BAND - MID_BAND))
                    .size_range(px(110.)..Pixels::MAX).child(quotes)),
        ).into_any_element()
    }

    fn render_sector_page(&self, cx: &Context<Self>) -> AnyElement {
        let dataset = self.sector_kind.dataset(self.market);
        let store = self.store.read(cx);
        let visible = self.sector_detail_visible;
        let expanded = visible && self.sector_detail_expanded;
        let view = cx.weak_entity();
        let selected = self.selected_sector.clone();
        let toolbar = h_flex().w_full().flex_shrink_0().gap_2().px_3().py_2().border_b_1()
            .border_color(cx.theme().border)
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("板块行情"))
            .children([SectorKind::Industry, SectorKind::Concept].into_iter()
                .filter(|kind| *kind == SectorKind::Industry || crate::store::SectorMarket::from(self.market).has_concepts())
                .map(|kind| {
                    let active = self.sector_kind == kind;
                    Button::new(match kind {
                        SectorKind::Industry => "mkt-sector-industry",
                        SectorKind::Concept => "mkt-sector-concept",
                    })
                    .xsmall().label(kind.label()).toggled(active)
                    .when(active, |button| button.primary())
                    .when(!active, |button| button.ghost())
                    .on_click(cx.listener(move |this, _, _, cx| this.set_sector_kind(kind, cx)))
                }))
            .when_some(store.market_sectors(dataset).value(), |bar, rows| {
                bar.child(div().text_xs().text_color(cx.theme().muted_foreground)
                    .child(format!("{} 个板块", rows.len())))
            })
            .child(div().flex_1())
            .child(Button::new("market-sectors-refresh").xsmall().ghost().icon(IconName::RefreshCw)
                .tooltip("刷新板块行情").debug_selector(|| "market-sectors-refresh".into())
                .disabled(!store.logged_in() || matches!(store.market_sectors(dataset), RemoteData::Loading))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store.update(cx, |store, cx| {
                        store.load_market_sectors(dataset, cx);
                        if let Some(code) = this.selected_sector.as_deref().filter(|_| this.sector_detail_visible) {
                            store.load_sector_quote(code, cx);
                        }
                    });
                })))
            .child(Button::new("market-sectors-toggle").xsmall().ghost()
                .icon(if visible { IconName::PanelRightClose } else { IconName::PanelRightOpen })
                .tooltip(if visible { "隐藏板块详情" } else { "显示板块详情" })
                .debug_selector(|| "market-sectors-toggle".into())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.sector_detail_visible = !this.sector_detail_visible;
                    this.ensure_selected_sector(cx);
                    cx.notify();
                })))
            .child(Button::new("market-sectors-menu").xsmall().ghost().icon(IconName::Ellipsis)
                .tooltip("板块列表操作").disabled(selected.is_none())
                .dropdown_menu(move |menu, _, _| {
                    let Some(code) = &selected else { return menu };
                    let code = counter_ticker(code).to_owned();
                    let view = view.clone();
                    menu.item(PopupMenuItem::new("复制板块代码").on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                    })).item(PopupMenuItem::new(if expanded { "恢复列表宽度" } else { "展开报价详情" })
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.sector_detail_visible = true;
                                this.sector_detail_expanded = !expanded;
                                cx.notify();
                            });
                        }))
                }).anchor(Anchor::TopRight));
        let table = if self.sector_table.read(cx).delegate().rows.is_empty() {
            self.sector_status(dataset, "sectors-retry", cx).into_any_element()
        } else {
            DataTable::new(&self.sector_table).with_size(Size::Small).stripe(true).bordered(false).into_any_element()
        };
        v_flex().flex_1().min_h_0().w_full().child(toolbar).child(
            h_flex().flex_1().min_h_0().w_full().overflow_hidden()
                .child(div().min_w_0().h_full().overflow_hidden().debug_selector(|| "market-sectors-list".into())
                    .when(expanded, |pane| pane.w(relative(0.30)).max_w(px(300.)).min_w(px(210.)).flex_shrink_0())
                    .when(!expanded, |pane| pane.flex_1()).child(table))
                .when(visible, |body| body.child(
                    div().h_full().min_w_0().overflow_hidden().border_l_1().border_color(cx.theme().border)
                        .debug_selector(|| "market-sector-detail".into())
                        .when(expanded, |pane| pane.flex_1())
                        .when(!expanded, |pane| pane.w(relative(0.42)).min_w(px(320.)).flex_shrink_0())
                        .child(self.render_sector_detail(cx))
                ))
        ).into_any_element()
    }

    fn render_sector_detail(&self, cx: &Context<Self>) -> AnyElement {
        let table = self.sector_table.read(cx);
        let Some(sector) = table.delegate().rows.iter().find(|row| self.selected_sector.as_ref() == Some(&row.code)) else {
            return data_empty("选择板块查看成分股", cx).into_any_element();
        };
        v_flex().size_full().min_h_0()
            .child(self.render_sector_quote(sector, cx))
            .child(self.render_sector_components(sector, cx))
            .into_any_element()
    }

    fn render_sector_quote(&self, sector: &SectorRow, cx: &Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let state = store.sector_quote(&sector.code);
        let fallback = SectorQuote::default();
        let quote = state.value().or(sector.quote.as_ref()).unwrap_or(&fallback);
        let (change, color) = sector_change_display(sector.chg, sector_color_symbol(&sector.market), cx);
        let watched = store.is_watched(&sector.code);
        let code = sector.code.clone();
        let view = cx.weak_entity();
        let expanded = self.sector_detail_expanded;
        let prices = |value| sector_number(value, |value| format!("{value:.2}"));
        let date = quote.timestamp().and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
            .map(|time| time.with_timezone(&chrono::FixedOffset::east_opt(8 * 3600).unwrap())
                .format("%m-%d %H:%M:%S").to_string());
        let metrics = [
            ("今开", prices(quote.open())), ("最高", prices(quote.high())),
            ("最低", prices(quote.low())), ("昨收", prices(quote.previous())),
            ("成交量", sector_number(quote.volume(), format_compact_cn)),
            ("成交额", sector_number(quote.turnover(), format_compact_cn)),
            ("振幅", sector_number(quote.amplitude(), |v| format!("{v:.2}%"))),
            ("换手率", sector_number(quote.turnover_rate(), |v| format!("{v:.2}%"))),
            ("52 周最高", prices(quote.year_high())), ("52 周最低", prices(quote.year_low())),
            ("总市值", sector_number(quote.market_cap(), format_compact_cn)),
            ("货币", quote.currency().unwrap_or("—").to_owned()),
        ];
        let flat = store.constituents_for(&sector.code).value().map(|data| data.flat);
        v_flex().w_full().gap_2().px_3().py_2().border_b_1().border_color(cx.theme().border)
            .child(h_flex().w_full().gap_2().items_center()
                .child(div().min_w_0().truncate().text_sm().font_weight(FontWeight::SEMIBOLD).child(sector.name.clone()))
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(counter_ticker(&sector.code).to_owned()))
                .child(div().flex_1())
                .child(Button::new("market-sector-detail-menu").xsmall().ghost().icon(IconName::Ellipsis)
                    .tooltip("板块详情操作").debug_selector(|| "market-sector-detail-menu".into())
                    .dropdown_menu(move |menu, _, _| {
                        let (open, watch, layout) = (view.clone(), view.clone(), view.clone());
                        let (open_code, watch_code) = (code.clone(), code.clone());
                        menu.item(PopupMenuItem::new("查看板块详情").on_click(move |_, _, cx| {
                            let _ = open.update(cx, |_, cx| cx.emit(MarketViewEvent::OpenStock(open_code.clone())));
                        })).item(PopupMenuItem::new(if watched { "移出自选" } else { "添加自选" }).on_click(move |_, _, cx| {
                            let _ = watch.update(cx, |this, cx| {
                                this.store.update(cx, |store, cx| {
                                    store.set_watchlist_membership(std::slice::from_ref(&watch_code), !watched, cx);
                                });
                            });
                        })).item(PopupMenuItem::new(if expanded { "恢复面板宽度" } else { "放大详情" }).on_click(move |_, _, cx| {
                            let _ = layout.update(cx, |this, cx| {
                                this.sector_detail_expanded = !expanded;
                                cx.notify();
                            });
                        }))
                    }).anchor(Anchor::TopRight)))
            .child(h_flex().gap_3().items_center().text_color(color)
                .child(div().text_xl().font_weight(FontWeight::BOLD).child(prices(quote.last())))
                .child(div().text_sm().child(sector_number(quote.change(), |v| format!("{v:+.2}"))))
                .child(div().text_sm().child(change)))
            .child(h_flex().gap_3().flex_wrap().text_xs().text_color(cx.theme().muted_foreground)
                .when_some(date, |row, date| row.child(format!("行情时间 {date}")))
                .child(format!("上涨 {}  下跌 {}  平盘 {}", sector.rise_num, sector.fall_num,
                    flat.map_or_else(|| "—".to_owned(), |v| v.to_string()))))
            .child(h_flex().w_full().gap_1().flex_wrap().children(metrics.into_iter().map(|(label, value)| {
                h_flex().w(if expanded { relative(0.31) } else { relative(0.47) }).gap_2().justify_between().text_xs()
                    .child(div().text_color(cx.theme().muted_foreground).child(label))
                    .child(div().font_family(cx.theme().mono_font_family.clone()).truncate().child(value))
            })))
            .when(matches!(state, RemoteData::Failed), |body| {
                let code = sector.code.clone();
                body.child(Button::new("market-sector-quote-retry").xsmall().outline().label("重试报价")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.store.update(cx, |store, cx| store.load_sector_quote(&code, cx));
                    })))
            })
    }

    fn render_sector_components(&self, sector: &SectorRow, cx: &Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let state = store.constituents_for(&sector.code);
        let code = sector.code.clone();
        let cell = |index: usize, text: String, color: Hsla| {
            let width = [84., 118., 72., 80., 78., 108., 96.][index];
            div().w(px(width)).flex_shrink_0().px_2().truncate().text_xs().text_color(color)
                .when(index >= 2, |cell| cell.text_right()).child(text)
        };
        let body = match state {
            _ if !store.logged_in() => data_login(cx).into_any_element(),
            RemoteData::Ready(data) if data.stocks.is_empty() => data_empty("暂无成分股数据", cx).into_any_element(),
            RemoteData::Ready(data) => div().id(SharedString::from(format!("market-sector-components-{}", sector.code)))
                .debug_selector(|| "market-sector-components".into())
                .flex_1().min_h_0().w_full().overflow_x_scrollbar()
                .child(v_flex().h_full().min_h_0().min_w(px(636.)).w_full()
                    .child(h_flex().flex_shrink_0().py_1().bg(cx.theme().secondary).children(
                        ["代码", "名称", "最新价", "涨跌幅", "涨跌额", "资金流向", "成交额"]
                            .into_iter().enumerate().map(|(i, label)| cell(i, label.to_owned(), cx.theme().muted_foreground))
                    ))
                    .child(v_flex().id("market-sector-stock-rows").flex_1().min_h_0().overflow_y_scrollbar()
                        .children(data.stocks.iter().map(|stock| {
                            let symbol = stock.symbol.clone();
                            let change = stock.change_percent;
                            let color = |value: Option<f64>| value.map_or(cx.theme().muted_foreground, |v| change_color(v, &symbol, cx));
                            let neutral = cx.theme().foreground;
                            let row = [
                                (format!("{} {}", symbol.split('/').nth(1).unwrap_or(""), counter_ticker(&symbol)), neutral),
                                (stock.name.clone(), neutral),
                                (if stock.last_done.is_empty() { "—".to_owned() } else { stock.last_done.clone() }, neutral),
                                (sector_number(change, |v| format!("{v:+.2}%")), color(change)),
                                (sector_number(stock.change, |v| format!("{v:+.2}")), color(stock.change)),
                                (sector_number(stock.inflow, format_compact_cn), color(stock.inflow)),
                                (sector_number(stock.turnover, format_compact_cn), neutral),
                            ];
                            h_flex().id(SharedString::from(format!("sector-stock-{symbol}")))
                                .debug_selector({ let symbol = symbol.clone(); move || format!("sector-stock-{symbol}") })
                                .w_full().py_1().border_b_1().border_color(cx.theme().border)
                                .hover(|row| row.bg(cx.theme().list_hover))
                                .children(row.into_iter().enumerate().map(|(i, (text, color))| cell(i, text, color)))
                                .on_click(cx.listener(move |_, _, _, cx| cx.emit(MarketViewEvent::OpenStock(symbol.clone()))))
                        }))))
                .into_any_element(),
            RemoteData::Failed => data_empty("成分股加载失败，请刷新重试", cx).into_any_element(),
            _ => data_empty("正在加载成分股…", cx).into_any_element(),
        };
        v_flex().w_full().flex_1().min_h_0().child(h_flex().w_full().flex_shrink_0().gap_2().px_3().py_1()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("成分股"))
            .when_some(state.value(), |row, data| row.child(div().text_xs().text_color(cx.theme().muted_foreground)
                .child(format!("共 {} 只", data.total))))
            .child(div().flex_1())
            .child(Button::new("market-sector-components-refresh").xsmall().ghost().icon(IconName::RefreshCw)
                .tooltip("刷新成分股").debug_selector(|| "market-sector-components-refresh".into())
                .disabled(!store.logged_in() || matches!(state, RemoteData::Loading))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.store.update(cx, |store, cx| store.load_constituents_for(&code, cx));
                }))))
            .child(body)
    }

    fn render_hot_sectors_band(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dataset = SectorDataset::Overview(self.market.into());
        let sectors = self.store.read(cx).market_sectors(dataset).value().cloned().unwrap_or_default();
        let empty = sectors.is_empty();
        let mono = cx.theme().mono_font_family.clone();
        const COLUMN_WIDTH: f32 = 9.;
        const COLUMN_GAP: f32 = 0.75;
        let width = rems(sectors.len() as f32 * COLUMN_WIDTH
            + sectors.len().saturating_sub(1) as f32 * COLUMN_GAP);

        v_flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .px_4()
            .py_3()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground)
                            .child("热门板块"),
                    )
                    .child(
                        Button::new("hot-sectors-all")
                            .xsmall()
                            .ghost()
                            .label("全部板块 >")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_sector_kind(SectorKind::Industry, cx);
                                this.set_tab(MarketTab::Sectors, cx);
                            })),
                    ),
            )
            .when(empty, |band| band.child(self.sector_status(dataset, "hot-sectors-retry", cx)))
            .when(!empty, |band| {
                let columns = h_flex()
                    .items_stretch()
                    .h_full()
                    .w(width)
                    .min_w_full()
                    .gap(rems(COLUMN_GAP))
                    .pb_2()
                    .children(sectors.into_iter().map(|sector| {
                        let sym_hint = sector_color_symbol(&sector.market);
                        let (change, sec_color) = sector_change_display(sector.chg, sym_hint, cx);
                        let code = sector.code.clone();
                        let sec_id = ElementId::Name(SharedString::from(format!("hot-sec-{code}")));

                        v_flex()
                            .id(sec_id)
                            .debug_selector({ let code = code.clone(); move || format!("hot-sec-{code}") })
                            .hover(|card| card.bg(cx.theme().list_hover))
                            .flex_1()
                            .min_w(rems(COLUMN_WIDTH))
                            .min_h_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .truncate()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(cx.theme().foreground)
                                    .child(sector.name.clone()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_sm()
                                    .font_family(mono.clone())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(sec_color)
                                    .child(change),
                            )
                            .child(div().flex_shrink_0().w_full().h_0p5().rounded_full().bg(sec_color))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_h_0()
                                    .gap_0p5()
                                    .when(sector.constituents.is_empty(), |list| {
                                        list.child(
                                            h_flex()
                                                .gap_2()
                                                .text_xs()
                                                .child(div().flex_1().min_w_0().truncate().child(sector.leading_name.clone()))
                                                .when_some(sector.leading_chg, |row, change| {
                                                    row.child(div()
                                                        .flex_shrink_0()
                                                        .text_color(change_color(change, sym_hint, cx))
                                                        .child(format!("{:+.2}%", change * 100.0)))
                                                }),
                                        )
                                    })
                                    .children(sector.constituents.iter().map(|(name, change)| {
                                        let selector = format!("hot-sec-member-{}-{name}", sector.code);
                                        h_flex()
                                            .debug_selector(move || selector.clone())
                                            .justify_between()
                                            .gap_2()
                                            .text_xs()
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .text_color(cx.theme().foreground)
                                                    .truncate()
                                                    .child(name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .font_family(mono.clone())
                                                    .flex_shrink_0()
                                                    .text_color(change_color(*change, sym_hint, cx))
                                                    .child(format!("{:+.2}%", change * 100.0)),
                                            )
                                    }))
                                    .overflow_y_scrollbar()
                                    .id(SharedString::from(format!("hot-sec-scroll-{}", sector.code)))
                                    .scroll_bounce(false),
                            )
                    }));
                band.child(
                    div().relative().flex_1().min_h_0().min_w_0().w_full().overflow_hidden()
                        .child(div().id("hot-sectors-strip")
                            .debug_selector(|| "hot-sectors-strip".into())
                            .size_full()
                            .overflow_x_scroll()
                            .lock_scroll_axis()
                            .track_scroll(&self.hot_sectors_scroll)
                            .child(columns))
                        .horizontal_scrollbar(&self.hot_sectors_scroll),
                )
            })
    }

    fn render_full_alerts(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mono = cx.theme().mono_font_family.clone();
        let alerts = self.market_alerts(cx);
        let empty = alerts.is_empty();

        let list = v_flex()
            .id("mkt-full-alerts")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .px_4()
            .py_2()
            .when(empty, |content| content.child(self.empty_market_alerts(cx)))
            .children(alerts.into_iter().enumerate().map(|(ix, alert)| {
                let dir = alert_direction(alert.alert_type, &alert.alert_name);
                let color = change_color(dir, &alert.symbol, cx);
                let arrow = if dir > 0.0 { "▲" } else { "▼" };
                let sym = alert.symbol.clone();
                let row_id = format!("mkt-full-alert-{}-{ix}", alert.timestamp);
                h_flex()
                    .id(SharedString::from(row_id.clone()))
                    .debug_selector(move || row_id.clone())
                    .w_full()
                    .px_3()
                    .py_1p5()
                    .gap_4()
                    .items_center()
                    .border_b_1()
                    .border_color(cx.theme().border.opacity(0.4))
                    .hover(|s| s.bg(cx.theme().list_hover))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(MarketViewEvent::OpenStock(sym.clone()));
                    }))
                    .child(div().w_4().text_xs().text_color(color).child(arrow))
                    .child(
                        div()
                            .w_20()
                            .text_xs()
                            .font_family(mono.clone())
                            .text_color(cx.theme().muted_foreground)
                            .child(format_hms(alert.timestamp)),
                    )
                    .child(
                        div()
                            .w_24()
                            .text_xs()
                            .font_family(mono.clone())
                            .text_color(cx.theme().muted_foreground)
                            .child(alert.symbol),
                    )
                    .child(
                        div()
                            .w_24()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(cx.theme().foreground)
                            .child(alert.name),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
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
                            .child(alert.values.join(" ")),
                    )
            }));

        v_flex().flex_1().min_h_0().child(
            h_flex().gap_3().px_4().py_2().border_b_1().border_color(cx.theme().border)
                .child(Button::new("mkt-alerts-back").xsmall().ghost().label("返回市场总览")
                    .debug_selector(|| "mkt-alerts-back".into())
                    .on_click(cx.listener(|this, _, _, cx| this.set_tab(MarketTab::Overview, cx))))
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("市场异动"))
                .when(self.alerts_watched_only, |bar| {
                    bar.child(div().text_xs().text_color(cx.theme().muted_foreground).child("自选"))
                }),
        ).child(list)
    }
}

impl Render for MarketView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = brand_accent(cx);
        let accent_fg = cx.theme().primary_foreground;

        v_flex()
            .id("lb-market-view")
            .size_full()
            .bg(cx.theme().background)
            .child(
                v_flex()
                    .w_full()
                    .px_4()
                    .pt_2()
                    .pb_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex().gap_3().items_center().children(
                            MarketFilter::SELECTABLE
                                .into_iter()
                                .map(|m| {
                                    let active = self.market == m;
                                    Button::new(ElementId::Name(SharedString::from(format!(
                                        "mkt-top-{:?}",
                                        m
                                    ))))
                                    .small()
                                    .when(active, |button| button.primary().font_weight(FontWeight::BOLD))
                                    .when(!active, |button| button.ghost())
                                    .toggled(active)
                                    .label(m.label())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_market(m, cx);
                                    }))
                                }),
                        ),
                    )
                    .child(
                        h_flex().gap_1p5().items_center().children(
                            [
                                MarketTab::Overview,
                                MarketTab::Sectors,
                                MarketTab::Heatmap,
                                MarketTab::Earnings,
                            ]
                            .into_iter()
                            .map(|tab| {
                                let active = self.tab == tab || (self.tab == MarketTab::Alerts && tab == MarketTab::Overview);
                                let id = SharedString::from(format!("mkt-subtab-{tab:?}"));
                                div().debug_selector({
                                    let id = id.clone();
                                    move || id.to_string()
                                }).child(
                                    Button::new(id)
                                        .xsmall()
                                        .ghost()
                                        .when(active, |button| button.bg(accent).text_color(accent_fg))
                                        .label(tab.label())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_tab(tab, cx);
                                        })),
                                )
                            }),
                        ),
                    ),
            )
            .child(match self.tab {
                MarketTab::Overview => self.render_overview(cx),
                MarketTab::Sectors => self.render_sector_page(cx),
                MarketTab::Heatmap => self.render_heatmap(window.rem_size(), cx),
                MarketTab::Earnings => self.render_finance_calendar(cx).into_any_element(),
                MarketTab::Alerts => self.render_full_alerts(cx).into_any_element(),
            })
    }
}

fn market_quote_rows(store: &QuoteStoreEntity, market: MarketFilter, board: QuoteBoardFilter) -> Vec<MarketQuoteRow> {
    let matches = |symbol: &str| market.matches_symbol(symbol) && board.matches(symbol, market);
    let mut live: HashMap<_, _> = store.quotes().filter(|quote| matches(&quote.symbol))
        .map(|quote| (lb_client::desktop_counter_id(&quote.symbol), quote)).collect();
    let mut rows = Vec::new();
    if board != QuoteBoardFilter::Indexes && let Some(snapshot) = store.heatmap(heatmap_market_param(market)).value() {
        let mut seen = std::collections::HashSet::new();
        for industry in &snapshot.industries {
            let name: Arc<str> = industry.name.as_str().into();
            for stock in &industry.stocks {
                let symbol = &stock.counter_id;
                if !symbol.starts_with("ST/") || !matches(symbol) || !seen.insert(symbol) {
                    continue;
                }
                let live_quote = live.remove(symbol);
                let quote = live_quote.filter(|quote| quote_number(&quote.last_done).is_some()).cloned()
                    .unwrap_or_else(|| Quote {
                        symbol: symbol.clone(),
                        name: stock.name.clone(),
                        last_done: stock.last_done.map_or_else(|| "—".to_owned(), |price| price.to_string()),
                        prev_close: stock.prev_close.map_or_else(String::new, |price| price.to_string()),
                        change: stock.last_done.zip(stock.prev_close).map_or_else(String::new, |(last, previous)| (last - previous).to_string()),
                        change_percent: stock.chg.map_or_else(String::new, |change| change.to_string()),
                        ..Quote::default()
                    });
                rows.push(MarketQuoteRow {
                    counter_id: symbol.clone(),
                    quote,
                    live: live_quote.is_some_and(|quote| quote_number(&quote.last_done).is_some()),
                    snapshot: Some(MarketSnapshotMetrics {
                        market_cap: stock.market_cap,
                        turnover_rate: stock.turnover_rate,
                        amplitude: stock.amplitude,
                        volume_rate: stock.volume_rate,
                        year_change: stock.this_year_chg,
                        industry: name.clone(),
                    }),
                    fields: store.market_quote_fields(symbol).cloned(),
                });
            }
        }
        rows.sort_by(|a, b| match (a.number(4), b.number(4)) {
            (Some(a), Some(b)) => b.total_cmp(&a),
            (a, b) => b.is_some().cmp(&a.is_some()),
        });
    }
    for quote in store.quotes().filter(|quote| matches(&quote.symbol)) {
        let counter_id = lb_client::desktop_counter_id(&quote.symbol);
        if let Some(quote) = live.remove(&counter_id) {
            let fields = store.market_quote_fields(&counter_id).cloned();
            rows.push(MarketQuoteRow {
                counter_id,
                quote: quote.clone(),
                live: true,
                snapshot: None,
                fields,
            });
        }
    }
    rows
}

fn counter_ticker(counter: &str) -> &str {
    counter.rsplit('/').next().unwrap_or(counter)
}

fn percent_with_two_decimals(value: f64) -> String {
    format!("{value:.2}%")
}

fn sector_number(value: Option<f64>, format: impl FnOnce(f64) -> String) -> String {
    value.map_or_else(|| "—".to_owned(), format)
}

/// 各市场的「涨跌色参考标的」。
///
/// 取值照官方热力图 `treemaps_utils` 的指数配置：
/// 港股 `IX/HK/HSI`、美股 `IX/US/.IXIC`（纳斯达克综合）、A 股用沪深代表标的。
fn sector_color_symbol(market: &str) -> &'static str {
    match market {
        "US" => "IX/US/.IXIC",
        "HK" => "IX/HK/HSI",
        "SG" => "IX/SG/STI",
        _ => "600519.SH",
    }
}

fn sector_change_display(change: Option<f64>, symbol: &str, cx: &App) -> (String, Hsla) {
    change.map_or_else(
        || ("—".to_owned(), cx.theme().muted_foreground),
        |value| (format!("{:+.2}%", value * 100.0), change_color(value, symbol, cx)),
    )
}

fn market_quote_line(price: String, change: String, color: Hsla, cx: &App) -> Div {
    let mono = cx.theme().mono_font_family.clone();
    h_flex()
        .items_baseline()
        .gap_2()
        .font_family(mono)
        .text_color(color)
        .child(div().text_lg().font_weight(FontWeight::BOLD).child(price))
        .child(div().text_xs().child(change))
}

/// 当前市场对应的 industry_chart market 参数（接口按 CN/US/HK/SG 分片）。
const WEEKDAYS: [&str; 7] = ["日", "一", "二", "三", "四", "五", "六"];

fn when_color(when: &str, cx: &App) -> Hsla {
    match when {
        "盘后" => crate::theme::palette(cx).rise(),
        "盘前" => crate::theme::palette(cx).fall(),
        _ => cx.theme().muted_foreground,
    }
}

fn heatmap_market_param(market: MarketFilter) -> &'static str {
    match market {
        MarketFilter::Hk => "HK",
        MarketFilter::Sh | MarketFilter::Sz | MarketFilter::Cn => "CN",
        MarketFilter::Sg => "SG",
        _ => "US",
    }
}

fn heatmap_metric_color(metric: HeatmapMetric, value: f64, red_up: bool, cx: &App) -> Hsla {
    let palette = crate::theme::palette(cx);
    let signed = metric.is_signed();
    if value == 0.0 {
        return palette.heatmap_neutral();
    }
    let scaled = if metric == HeatmapMetric::VolumeRate { value / 100.0 } else { value };
    let level = heatmap_level(scaled, signed);
    if !signed || (value > 0.0) == red_up {
        palette.heatmap_rise(level)
    } else {
        palette.heatmap_fall(level)
    }
}

fn heatmap_legend(metric: HeatmapMetric, red_up: bool, cx: &App) -> impl IntoElement {
    let entries: &[(f64, &str)] = match metric {
        HeatmapMetric::VolumeRate => &[(0.0, "0×"), (0.2, "<0.3×"), (0.5, "0.3×"),
            (2.0, "1×"), (4.0, "3×"), (10.0, "10×")],
        _ if metric.is_signed() => &[(-0.04, "<-3%"), (-0.03, "-3%"), (-0.02, "-2%"),
            (-0.01, "-1%"), (0.0, "0%"), (0.01, "+1%"), (0.02, "+2%"),
            (0.03, "+3%"), (0.04, ">+3%")],
        _ => &[(0.0, "0%"), (0.002, "<0.3%"), (0.005, "0.3%"), (0.02, "1%"),
            (0.05, "3%"), (0.10, "10%")],
    };
    h_flex().id("hm-legend").gap_0p5().items_center().flex_shrink_0()
        .children(entries.iter().map(|&(value, label)| {
            let color = heatmap_metric_color(metric, value, red_up, cx);
            div().rounded_sm().px_1().text_xs().bg(color)
                .text_color(heatmap_text_color(color)).child(label)
        }))
}

pub(crate) fn index_session_points(
    symbol: &str,
    rest: &[(i64, f64)],
    push: &[(i64, f64)],
) -> (Vec<IndexPoint>, bool) {
    const US: &[(i16, i16)] = &[(9 * 60 + 30, 16 * 60)];
    const HK: &[(i16, i16)] = &[(9 * 60 + 30, 12 * 60), (13 * 60, 16 * 60)];
    const CN: &[(i16, i16)] = &[(9 * 60 + 30, 11 * 60 + 30), (13 * 60, 15 * 60)];
    const SG: &[(i16, i16)] = &[(9 * 60, 12 * 60), (13 * 60, 17 * 60)];
    let schedule = match symbol.split('/').nth(1) {
        Some("US") => Some(("America/New_York", US)),
        Some("HK") => Some(("Asia/Hong_Kong", HK)),
        Some("SH" | "SZ") => Some(("Asia/Shanghai", CN)),
        Some("SG") => Some(("Asia/Singapore", SG)),
        _ => None,
    };
    let Some((zone, sessions)) = schedule.and_then(|(name, sessions)| {
        Some((jiff::tz::TimeZone::get(name).ok()?, sessions))
    }) else {
        let source = if rest.len() >= 2 { rest } else { push };
        let intervals = source.len().saturating_sub(1).max(1) as f32;
        return (source.iter().enumerate().map(|(index, &(timestamp_ms, value))| {
            IndexPoint { timestamp_ms, value, position: index as f32 / intervals }
        }).collect(), rest.len() >= 2);
    };

    let session_minutes: i16 = sessions.iter().map(|(open, close)| close - open).sum();
    let project = |&(timestamp_ms, value): &(i64, f64)| {
        let time = zone.to_datetime(jiff::Timestamp::from_millisecond(timestamp_ms).ok()?);
        let minute = i16::from(time.hour()) * 60 + i16::from(time.minute());
        let mut elapsed = 0;
        for &(open, close) in sessions {
            if (open..=close).contains(&minute) {
                let position = f32::from(elapsed + minute - open) / f32::from(session_minutes);
                return Some((time.date(), IndexPoint { timestamp_ms, value, position }));
            }
            elapsed += close - open;
        }
        None
    };
    let rest: Vec<_> = rest.iter().filter_map(project).collect();
    let push: Vec<_> = push.iter().filter_map(project).collect();
    let Some(day) = rest.iter().chain(&push).map(|(date, _)| *date).max() else {
        return (Vec::new(), false);
    };
    let mut points: Vec<_> = rest.into_iter().filter(|(date, _)| *date == day)
        .map(|(_, point)| point).collect();
    let minute_key = |point: &IndexPoint| point.timestamp_ms.div_euclid(60_000);
    let last_rest_minute = points.iter().map(minute_key).max();
    points.extend(push.into_iter().filter(|(date, point)| {
        *date == day && last_rest_minute.is_none_or(|last| minute_key(point) > last)
    }).map(|(_, point)| point));
    points.sort_by_key(|point| point.timestamp_ms);
    points.dedup_by_key(|point| minute_key(point));
    (points, last_rest_minute.is_some())
}

/// 分时图 y 轴范围（纯函数，可测）：数据 min/max 并上昨收基准线，上下各留 10%。
/// 所有点相同（单点 / 停牌 / 数据未动）时以该值 ±0.5% 撑开，避免退化成零高。
/// 无有效数据返回 None（交给 AreaChart 默认范围）。
pub(crate) fn timeline_y_domain(points: &[IndexPoint], prev_close: Option<f64>) -> Option<(f64, f64)> {
    let values = points.iter().map(|p| p.value).chain(prev_close).filter(|v| v.is_finite());
    let (mut lo, mut hi) = values.fold(None::<(f64, f64)>, |acc, v| {
        Some(match acc {
            Some((lo, hi)) => (lo.min(v), hi.max(v)),
            None => (v, v),
        })
    })?;
    if (hi - lo).abs() < f64::EPSILON {
        let pad = lo.abs() * 0.005;
        lo -= pad;
        hi += pad;
    }
    let pad = (hi - lo) * 0.1;
    Some((lo - pad, hi + pad))
}

/// 色阶分档（纯函数，可测）：返回 0..=4（lightest → darkest）。
///
/// 涨跌以 1%、2%、3% 为界，零值单独着色。其他量纲沿用五级区间。
fn heatmap_level(value: f64, symmetric: bool) -> usize {
    if symmetric {
        return match value.abs() {
            magnitude if magnitude <= 0.01 => 0,
            magnitude if magnitude <= 0.02 => 1,
            magnitude if magnitude <= 0.03 => 2,
            _ => 4,
        };
    }
    [0.003, 0.01, 0.03, 0.10].iter().filter(|&&threshold| value >= threshold).count()
}

fn heatmap_text_color(background: Hsla) -> Hsla {
    let rgb = Rgba::from(background);
    let linear = |value: f32| {
        if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    };
    let luminance = 0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b);
    if luminance > 0.179 { black() } else { white() }
}

fn heatmap_tile_detail(width_in_rem: f64, height_in_rem: f64) -> u8 {
    match (width_in_rem, height_in_rem) {
        (w, h) if w >= 4.5 && h >= 3.5 => 3,
        (w, h) if w >= 3.5 && h >= 2.5 => 2,
        (w, h) if w >= 1.35 && h >= 1.35 => 1,
        _ => 0,
    }
}

impl MarketView {
    fn reset_calendar_list(&mut self) {
        self.calendar_scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
        self.calendar_expanded_days.clear();
        self.calendar_scroll_to_selected = false;
    }

    fn select_calendar_date(&mut self, date: String, cx: &mut Context<Self>) {
        if self.store.read(cx).finance_calendar_range() != CalendarView::Week.range(&date) {
            self.reset_calendar_list();
        }
        self.calendar_scroll_to_selected = true;
        self.store.update(cx, |store, cx| store.finance_calendar_select(date, cx));
    }

    fn render_finance_calendar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_finance_calendar(cx);
        let store = self.store.read(cx);
        let view = store.finance_calendar_view();
        let (start, end) = store.finance_calendar_range();
        let selected = store.finance_calendar_selected().to_owned();
        let week = store.finance_calendar_week().clone();
        let preview = store.finance_calendar_preview().clone();
        let filtering = self.calendar_industry.is_some() || self.calendar_type.is_some();
        let logged_in = store.logged_in();
        let today = crate::store::calendar_today();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let visible_entries = preview.value().into_iter().flat_map(|p| &p.days)
            .flat_map(|d| &d.infos)
            .chain(week.value().into_iter().flat_map(|period| &period.days)
                .filter_map(|day| store.finance_calendar_day(&day.date).and_then(RemoteData::value))
                .flat_map(|day| &day.entries));
        let mut filter_loading = false;
        let mut filter_failed = false;
        if filtering {
            for day in week.value().into_iter().flat_map(|period| &period.days) {
                let shown = preview.value().and_then(|p| p.days.iter().find(|item| item.date == day.date));
                if day.count == 0 || shown.is_some_and(|item| item.infos.len() >= day.count) {
                    continue;
                }
                match store.finance_calendar_day(&day.date) {
                    Some(RemoteData::Ready(_)) => {}
                    Some(RemoteData::Failed) => filter_failed = true,
                    _ => filter_loading = true,
                }
            }
        }
        let industries = visible_entries.clone().filter_map(|e| e.ext.as_ref().map(|x| x.industry.as_str()))
            .chain(store.finance_calendar_industries().value().into_iter().flatten().map(|i| i.industry_name.as_str()))
            .filter(|s| !s.is_empty()).collect();
        let types = visible_entries.map(|e| e.date_type.as_str()).collect();
        let industry_filter = self.fc_filter("fc-industry", "行业", &self.calendar_industry, industries, |view| &mut view.calendar_industry, cx);
        let type_filter = self.fc_filter("fc-type", "类型", &self.calendar_type, types, |view| &mut view.calendar_type, cx);
        let range_label = match view {
            CalendarView::Week => {
                format!("{} - {}", start.replace('-', "/"), end.replace('-', "/"))
            }
            CalendarView::Month => start[..7].replace('-', "/"),
        };

        let arrow = |id: &'static str, glyph: &'static str, delta| {
            Button::new(id)
                .xsmall()
                .ghost()
                .label(glyph)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.reset_calendar_list();
                    this.store
                        .update(cx, |s, cx| s.finance_calendar_shift(delta, cx));
                }))
        };
        let toolbar = h_flex()
            .w_full()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("fc-today")
                            .xsmall()
                            .outline()
                            .label("今天")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reset_calendar_list();
                                this.calendar_scroll_to_selected = true;
                                this.store
                                    .update(cx, |s, cx| s.finance_calendar_go_today(cx));
                            })),
                    )
                    .child(arrow("fc-prev", "‹", -1))
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(range_label))
                    .child(arrow("fc-next", "›", 1)),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_xs().text_color(muted).child("当前时区: GMT+08:00"))
                    .child(
                        h_flex()
                            .gap_1()
                            .p_1()
                            .rounded_md()
                            .bg(cx.theme().secondary)
                            .children([CalendarView::Week, CalendarView::Month].map(|option| {
                                let id = match option {
                                    CalendarView::Week => "fc-view-week",
                                    CalendarView::Month => "fc-view-month",
                                };
                                div().debug_selector(move || id.into()).child(
                                    Button::new(id)
                                        .xsmall()
                                        .when(view == option, |b| b.outline())
                                        .when(view != option, |b| b.ghost())
                                        .label(option.label())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.store.read(cx).finance_calendar_view() != option {
                                                this.reset_calendar_list();
                                            }
                                            this.store.update(cx, |store, cx| {
                                                store.set_finance_calendar_view(option, cx);
                                            });
                                        })),
                                )
                            })),
                    )
                    .child(industry_filter)
                    .child(type_filter),
            );

        let weekday_header =
            h_flex()
                .w_full()
                .px_4()
                .gap_1p5()
                .flex_shrink_0()
                .children(WEEKDAYS.map(|day| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .py_1()
                        .text_center()
                        .text_xs()
                        .text_color(muted)
                        .child(day)
                }));

        let mut first_day = crate::store::calendar_add_days(
            &start,
            -(crate::store::calendar_weekday(&start) as i64),
        );
        let mut grid = v_flex().w_full().gap_1p5();
        while first_day <= end {
            let row = h_flex().w_full().gap_1p5().children((0..7).map(|offset| {
                let date = crate::store::calendar_add_days(&first_day, offset);
                let in_range = date >= start && date <= end;
                let summary = in_range
                    .then(|| {
                        week.value()
                            .and_then(|week| week.days.iter().find(|d| d.date == date))
                    })
                    .flatten();
                let entries = in_range
                    .then(|| {
                        preview
                            .value()
                            .and_then(|p| p.days.iter().find(|d| d.date == date))
                    })
                    .flatten()
                    .or(summary);
                let count = summary.or(entries).map_or(0, |day| day.count);
                let full = filtering.then(|| store.finance_calendar_day(&date)).flatten()
                    .and_then(RemoteData::value);
                let display_entries = full.map(|day| day.entries.as_slice())
                    .or_else(|| entries.map(|day| day.infos.as_slice()));
                let is_today = date == today;
                let is_selected = date == selected;
                let number = date[8..].to_owned();
                let accent = brand_accent(cx);

                let mut card = v_flex()
                    .id(ElementId::Name(SharedString::from(format!(
                        "earnings-grid-{date}"
                    ))))
                    .debug_selector({
                        let date = date.clone();
                        move || format!("earnings-grid-{date}")
                    })
                    .flex_1()
                    .min_w_0()
                    .min_h(px(118.))
                    .overflow_hidden()
                    .p_2()
                    .gap_0p5()
                    .rounded_md()
                    .border_1()
                    .border_color(if is_selected { accent } else { border })
                    .when(is_selected, |card| card.bg(accent.opacity(0.08)))
                    .cursor_pointer()
                    .hover(|card| card.bg(cx.theme().secondary))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_calendar_date(date.clone(), cx);
                    }))
                    .child(
                        h_flex().justify_between().items_center().child(
                            div()
                                .text_sm()
                                .font_weight(if is_today {
                                    FontWeight::BOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if is_today {
                                    accent
                                } else if in_range {
                                    cx.theme().foreground
                                } else {
                                    muted
                                })
                                .child(number),
                        ),
                    );
                if let Some(entries) = display_entries {
                    let mut matching = entries.iter().filter(|entry| self.fc_matches(entry));
                    for entry in matching.by_ref().take(3) {
                        card = card.child(self.fc_company_line(entry, cx));
                    }
                    let remaining = if filtering {
                        matching.count()
                    } else {
                        count.saturating_sub(entries.len().min(3))
                    };
                    if remaining > 0 {
                        card = card.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("+{remaining}")),
                        );
                    }
                }
                card
            }));
            grid = grid.child(row);
            first_day = crate::store::calendar_add_days(&first_day, 7);
        }

        let grid = v_flex().id("fc-grid").w_full().px_4().pb_2().child(grid);
        let grid = match view {
            CalendarView::Week => grid.flex_shrink_0().into_any_element(),
            CalendarView::Month => grid
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .into_any_element(),
        };
        let detail = self.fc_detail(&selected, logged_in, &week, &preview, cx);
        let preview_failed = matches!(preview, RemoteData::Failed) && week.value().is_some();

        v_flex()
            .flex_1()
            .w_full()
            .min_h_0()
            .overflow_hidden()
            .child(toolbar)
            .when(filter_loading, |layout| {
                layout.child(div().px_4().py_1().text_xs().text_color(muted)
                    .child("正在补齐筛选所需财报，当前仅显示已加载的结果"))
            })
            .when(filter_failed, |layout| {
                layout.child(h_flex().px_4().gap_2().items_center()
                    .child(div().text_xs().text_color(muted).child("部分财报加载失败，筛选结果可能不完整"))
                    .child(self.fc_retry("fc-retry-filter", cx)))
            })
            .when(view == CalendarView::Month && !logged_in, |layout| {
                layout.child(h_flex().flex_shrink_0().px_4().py_1().gap_2()
                    .child(div().text_xs().text_color(muted).child("登录后查看财报"))
                    .child(Button::new("fc-month-login").xsmall().outline().label("扫码登录")
                        .on_click(|_, window, cx| crate::workspace::request_login(window, cx))))
            })
            .child(weekday_header)
            .child(grid)
            .when(preview_failed, |layout| {
                layout.child(
                    h_flex()
                        .px_4()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child("部分日历摘要加载失败"),
                        )
                        .child(self.fc_retry("fc-retry-preview", cx)),
                )
            })
            .when(view == CalendarView::Week || matches!(week, RemoteData::Failed), |layout| {
                layout.child(v_flex().flex_1().min_h_0().w_full().border_t_1().border_color(border).child(detail))
            })
            .into_any_element()
    }

    fn fc_retry(&self, id: &'static str, cx: &Context<Self>) -> Button {
        Button::new(id)
            .xsmall()
            .outline()
            .label("重试")
            .on_click(cx.listener(|this, _, _, cx| {
                this.store.update(cx, |s, cx| s.retry_finance_calendar(cx));
            }))
    }

    fn fc_detail(
        &mut self,
        selected: &str,
        logged_in: bool,
        period: &RemoteData<crate::store::CalendarWeek>,
        preview: &RemoteData<crate::store::CalendarWeekPreview>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !logged_in {
            return data_login(cx).into_any_element();
        }
        let mut dates = std::collections::BTreeSet::new();
        dates.extend(period.value().into_iter().flat_map(|week| &week.days)
            .filter(|day| day.count > 0).map(|day| day.date.as_str()));
        dates.extend(preview.value().into_iter().flat_map(|week| &week.days)
            .filter(|day| !day.infos.is_empty()).map(|day| day.date.as_str()));
        let mut groups = Vec::new();
        let mut target = None;
        for date in dates {
            let count = period.value().map_or(0, |week| week.count_of(date));
            let summary = preview.value().and_then(|week| week.days.iter().find(|day| day.date == date));
            if let Some(group) = self.fc_day_group(date, count, summary, date == selected, cx) {
                if date >= selected && target.is_none() {
                    target = Some(groups.len());
                }
                groups.push(group);
            }
        }
        if self.calendar_scroll_to_selected && !groups.is_empty() {
            self.calendar_scroll.scroll_to_item(target.unwrap_or(groups.len() - 1));
            self.calendar_scroll_to_selected = false;
        }
        if matches!(period, RemoteData::Failed) {
            groups.push(data_empty("财报日期加载失败", cx)
                .child(self.fc_retry("fc-retry-week", cx)).into_any_element());
        } else if groups.is_empty() {
            let message = match preview {
                RemoteData::Ready(_) => "本周暂无符合条件的财报",
                RemoteData::Failed => "财报摘要加载失败",
                _ => "正在加载本周财报…",
            };
            groups.push(data_empty(message, cx).into_any_element());
        }
        let columns = h_flex()
            .w_full()
            .px_4()
            .py_1p5()
            .gap_3()
            .flex_shrink_0()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .bg(cx.theme().secondary)
            .child(div().flex_1().child("公司 / 财报"))
            .child(div().w_20().text_right().child("实际营收"))
            .child(div().w_20().text_right().child("预估营收"))
            .child(div().w_16().text_right().child("实际 EPS"))
            .child(div().w_16().text_right().child("预估 EPS"));
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(columns)
            .child(
                div().relative().flex_1().min_h_0().w_full().overflow_hidden()
                    .child(v_flex().id("fc-week-list")
                        .debug_selector(|| "fc-week-list".into())
                        .size_full().overflow_y_scroll().track_scroll(&self.calendar_scroll)
                        .test_support()
                        .children(groups))
                    .scrollbar(&self.calendar_scroll, ScrollbarAxis::Vertical),
            )
            .into_any_element()
    }

    fn fc_day_group(
        &self,
        date: &str,
        count: usize,
        summary: Option<&crate::store::CalendarDay>,
        selected: bool,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let expanded = self.calendar_expanded_days.contains(date);
        let filtering = self.calendar_industry.is_some() || self.calendar_type.is_some();
        let day = self.store.read(cx).finance_calendar_day(date);
        let full = day.and_then(RemoteData::value);
        let entries = full.map(|day| day.entries.as_slice())
            .or_else(|| summary.map(|day| day.infos.as_slice())).unwrap_or_default();
        let matching: Vec<_> = entries.iter().filter(|entry| self.fc_matches(entry)).collect();
        let pending_filter = filtering && full.is_none() && entries.len() < count;
        if matching.is_empty() && count <= entries.len() && !pending_filter {
            return None;
        }
        let has_more = matching.len() > 3 || full.is_none() && count > entries.len();
        let waiting = full.is_none() && day.is_some_and(RemoteData::is_loading);
        let failed = matches!(day, Some(RemoteData::Failed));
        let limit = if expanded { matching.len() } else { 3 };
        let mono = cx.theme().mono_font_family.clone();
        let heading = format!("{date} 星期{}", WEEKDAYS[crate::store::calendar_weekday(date)]);
        let date_id = format!("fc-detail-{date}");
        let day_key = date.to_owned();
        let more_id = SharedString::from(format!("fc-more-{date}"));
        Some(v_flex()
            .id(SharedString::from(date_id.clone()))
            .debug_selector(move || date_id.clone())
            .w_full().flex_shrink_0()
            .child(div().px_4().py_1().text_xs().bg(cx.theme().secondary)
                .text_color(if selected { cx.theme().foreground } else { cx.theme().muted_foreground })
                .child(heading))
            .children(matching.into_iter().take(limit).map(|entry| self.fc_table_row(entry, &mono, cx)))
            .when(expanded && waiting, |group| {
                group.child(div().px_4().py_1().text_xs().child("正在加载该日财报…"))
            })
            .when(!expanded && entries.is_empty() && !failed, |group| {
                group.child(div().px_4().py_1().text_xs().text_color(cx.theme().muted_foreground)
                    .child(if waiting { "正在加载该日财报…" } else { "财报明细待加载" }))
            })
            .when(expanded || has_more, |group| {
                group.child(h_flex().justify_center().py_0p5().child(
                    Button::new(more_id).xsmall().ghost()
                        .label(if expanded { "收起" } else { "更多" })
                        .icon(if expanded { IconName::ChevronUp } else { IconName::ChevronDown })
                        .accessibility_label(format!("{date} {}", if expanded { "收起财报" } else { "更多财报" }))
                        .aria_expanded(expanded)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if !view.calendar_expanded_days.remove(&day_key) {
                                view.calendar_expanded_days.insert(day_key.clone());
                                view.store.update(cx, |store, cx| store.load_finance_calendar_day(&day_key, cx));
                            }
                            cx.notify();
                        })),
                ))
            })
            .when(expanded && failed, |group| {
                let date = date.to_owned();
                group.child(h_flex().justify_center().gap_2().py_1().text_xs()
                    .child("该日财报加载失败")
                    .child(Button::new(SharedString::from(format!("fc-retry-{date}")))
                        .xsmall().outline().label("重试")
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.store.update(cx, |store, cx| store.load_finance_calendar_day(&date, cx));
                        }))))
            })
            .into_any_element())
    }

    fn fc_matches(&self, entry: &CalendarEntry) -> bool {
        self.calendar_type.as_ref().is_none_or(|kind| &entry.date_type == kind)
            && self.calendar_industry.as_ref().is_none_or(|industry| {
                entry.ext.as_ref().is_some_and(|ext| &ext.industry == industry)
            })
    }

    fn fc_filter(
        &self,
        id: &'static str,
        label: &'static str,
        selected: &Option<String>,
        options: std::collections::BTreeSet<&str>,
        set_filter: fn(&mut Self) -> &mut Option<String>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        let choices: Vec<_> = std::iter::once(None)
            .chain(options.into_iter().map(|value| Some(value.to_owned())))
            .map(|choice| {
                let name = match choice.as_deref() {
                    None => "全部",
                    Some("") => "未标注",
                    Some(text) => text,
                }
                .to_owned();
                let checked = selected == &choice;
                (choice, name, checked)
            })
            .collect();
        let caption = match selected.as_deref() {
            None => label.to_owned(),
            Some("") => format!("{label} · 未标注"),
            Some(value) => format!("{label} · {value}"),
        };
        Button::new(id)
            .xsmall()
            .outline()
            .label(caption)
            .dropdown_menu(move |menu, _, _| {
                choices.iter().fold(menu, |menu, (choice, name, checked)| {
                    let view = view.clone();
                    let choice = choice.clone();
                    menu.item(PopupMenuItem::new(name.clone()).checked(*checked).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |view, cx| {
                                *set_filter(view) = choice.clone();
                                let filtering = view.calendar_industry.is_some() || view.calendar_type.is_some();
                                view.store.update(cx, |store, cx| store.set_finance_calendar_filtering(filtering, cx));
                                cx.notify();
                            });
                        },
                    ))
                })
            })
    }

    /// 周卡片里的一行公司（官方：头像 + 名字）
    fn fc_company_line(&self, entry: &CalendarEntry, cx: &App) -> impl IntoElement {
        h_flex()
            .w_full()
            .items_center()
            .gap_1p5()
            .child(self.fc_avatar(entry, true, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .truncate()
                    .child(entry.counter_name.clone()),
            )
    }

    /// 头像：有 icon 用图，没有用首字母圆（官方每个公司固定色，走 prefs 头像色阶）
    fn fc_avatar(&self, entry: &CalendarEntry, small: bool, cx: &App) -> impl IntoElement {
        div()
            .flex_shrink_0()
            .when(small, |d| d.w_4().h_4().text_xs())
            .when(!small, |d| d.w_7().h_7().text_sm())
            .rounded_full()
            .bg(avatar_color(&entry.counter_id))
            .items_center()
            .justify_center()
            .text_color(cx.theme().primary_foreground)
            .child(entry.initial().to_string())
    }

    /// 展开表的一行
    fn fc_table_row(
        &self,
        entry: &CalendarEntry,
        mono: &str,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let sym = entry.symbol();
        let name = entry.counter_name.clone();
        let ticker = entry.ticker().to_owned();
        let zone = entry
            .ext
            .as_ref()
            .map(|e| e.date_zone.clone())
            .unwrap_or_default();
        let when = entry.date_type.clone();
        let content = entry.content.clone();
        let (ar, er, ae, ee) = (
            entry.actual_revenue().to_owned(),
            entry.estimate_revenue().to_owned(),
            entry.actual_eps().to_owned(),
            entry.estimate_eps().to_owned(),
        );
        let row_id = format!("fc-row-{}", entry.counter_id);
        h_flex()
            .id(SharedString::from(row_id.clone()))
            .debug_selector(move || row_id.clone())
            .w_full()
            .px_4()
            .py_2()
            .gap_3()
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border.opacity(0.4))
            .hover(|s| s.bg(cx.theme().list_hover))
            .cursor_pointer()
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(MarketViewEvent::OpenStock(sym.clone()));
            }))
            // 公司
            .child(self.fc_avatar(entry, false, cx))
            .child(
                v_flex()
                    .w(px(144.))
                    .flex_shrink_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(name),
                            )
                            .when(!when.is_empty(), |h| {
                                h.child(
                                    div()
                                        .text_xs()
                                        .px_1()
                                        .rounded_sm()
                                        .text_color(when_color(&when, cx))
                                        .bg(when_color(&when, cx).opacity(0.12))
                                        .child(when),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(ticker),
                            )
                            .when(!zone.is_empty(), |h| {
                                h.child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(zone),
                                )
                            }),
                    ),
            )
            // 财报名称
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(content),
            )
            // 四列数字
            .child(
                div()
                    .w_20()
                    .flex_shrink_0()
                    .text_right()
                    .text_sm()
                    .font_family(mono.to_owned())
                    .child(ar),
            )
            .child(
                div()
                    .w_20()
                    .flex_shrink_0()
                    .text_right()
                    .text_sm()
                    .font_family(mono.to_owned())
                    .child(er),
            )
            .child(
                div()
                    .w_16()
                    .flex_shrink_0()
                    .text_right()
                    .text_sm()
                    .font_family(mono.to_owned())
                    .child(ae),
            )
            .child(
                div()
                    .w_16()
                    .flex_shrink_0()
                    .text_right()
                    .text_sm()
                    .font_family(mono.to_owned())
                    .child(ee),
            )
    }

    /// 热力图子页：块大小是市值，颜色取决于着色维度。
    fn render_heatmap(&mut self, rem: Pixels, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_heatmap(cx);
        let dataset = self.heatmap_dataset();
        let state = self.store.read(cx).heatmap(dataset);
        let metric = self.heatmap_metric;
        let grouped = self.heatmap_grouped;
        let red_up = crate::prefs::AppPrefs::global(cx).color_scheme()
            .is_red_up(if self.market == MarketFilter::Us { "IX/US/.SPX" } else { "" });
        let metric_view = cx.entity().downgrade();
        let group_view = metric_view.clone();

        let toolbar = h_flex()
            .w_full()
            .flex_shrink_0()
            .flex_wrap()
            .px_2()
            .py_1()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .when(heatmap_market_param(self.market) == "CN", |bar| {
                bar.children([(true, "hm-scope-connect", "A 股通"), (false, "hm-scope-all", "全部沪深")]
                    .map(|(connect_only, id, label)| {
                        let active = connect_only == self.heatmap_connect_only;
                        Button::new(id).xsmall().label(label).toggled(active)
                            .when(active, |button| button.secondary())
                            .when(!active, |button| button.ghost())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.heatmap_connect_only = connect_only;
                                view.ensure_heatmap(cx);
                                cx.notify();
                            }))
                    }))
            })
            .child(div().flex_1())
            .child(div().text_xs().px_1().text_color(cx.theme().muted_foreground).child("面积按市值"))
            .child(Button::new("hm-metric-menu").xsmall().outline().label(metric.label())
                .icon(IconName::ChevronDown)
                .dropdown_menu(move |menu, _, _| {
                    HeatmapMetric::ALL.into_iter().fold(menu, |menu, choice| {
                        let view = metric_view.clone();
                        menu.item(PopupMenuItem::new(choice.label()).checked(metric == choice)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    view.heatmap_metric = choice;
                                    cx.notify();
                                });
                            }))
                    })
                }))
            .child(Button::new("hm-group-menu").xsmall().outline()
                .label(if grouped { "按行业" } else { "不分组" }).icon(IconName::ChevronDown)
                .dropdown_menu(move |menu, _, _| {
                    [(true, "按行业"), (false, "不分组")].into_iter().fold(menu, |menu, (group, label)| {
                        let view = group_view.clone();
                        menu.item(PopupMenuItem::new(label).checked(grouped == group)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    view.heatmap_grouped = group;
                                    cx.notify();
                                });
                            }))
                    })
                }))
            .child(heatmap_legend(metric, red_up, cx))
            .child(Button::new("hm-refresh").xsmall().ghost().icon(IconName::RefreshCw)
                .label("刷新").tooltip("刷新热力图")
                .disabled(!self.store.read(cx).logged_in() || state.is_loading())
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.store.update(cx, |store, cx| store.retry_heatmap(dataset, cx));
                })));

        let body: AnyElement = match state {
            RemoteData::Idle | RemoteData::Loading => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child("正在加载热力图…"))
                .into_any_element(),
            RemoteData::LoginRequired => data_login(cx).into_any_element(),
            RemoteData::Failed => {
                let store = self.store.clone();
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child("热力图加载失败"))
                    .child(
                        Button::new("heatmap-retry")
                            .xsmall()
                            .outline()
                            .label("重试")
                            .on_click(move |_, _, cx| {
                                store.update(cx, |store, cx| store.retry_heatmap(dataset, cx));
                            }),
                    )
                    .into_any_element()
            }
            RemoteData::Ready(data) => render_heatmap_canvas(
                data, metric, grouped, red_up, self.heatmap_size, rem, cx,
            ),
        };

        v_flex()
            .flex_1()
            .w_full()
            .min_h_0()
            .overflow_hidden()
            .child(toolbar)
            .child(body)
            .into_any_element()
    }
}

/// treemap 画布：行业块嵌个股块。只用两层 —— 行业块带边框 + 标题条，
/// 内部个股块直接铺。块大小 = 市值。
fn render_heatmap_canvas(
    data: &HeatmapData,
    metric: HeatmapMetric,
    grouped: bool,
    red_up: bool,
    measured: gpui_kit::Size<Pixels>,
    rem: Pixels,
    cx: &Context<MarketView>,
) -> AnyElement {
    use crate::pages::treemap::{Rect, TreemapItem, squarify_groups, squarify_with_min};
    let weak = cx.entity().downgrade();
    let mut canvas = div()
        .id("heatmap-canvas")
        .debug_selector(|| "heatmap-canvas".into())
        .flex_1()
        .min_h_0()
        .w_full()
        .relative()
        .overflow_hidden()
        .child(gpui_kit::canvas(move |bounds, window, cx| {
            if bounds.size != measured {
                window.defer(cx, move |_, cx| {
                    let _ = weak.update(cx, |view, cx| {
                        view.heatmap_size = bounds.size;
                        cx.notify();
                    });
                });
            }
        }, |_, _, _, _| {}).absolute().size_full());
    let width = f64::from(f32::from(measured.width));
    let height = f64::from(f32::from(measured.height));
    let rem = f64::from(f32::from(rem));
    if width <= 0. || height <= 0. {
        return canvas.into_any_element();
    }

    let industry_layout = if grouped {
        let items: Vec<_> = data.industries.iter().map(|industry| TreemapItem {
            payload: Some(industry),
            weight: industry.market_cap.filter(|cap| *cap > 0.0)
                .unwrap_or_else(|| industry.stocks.iter().map(HeatmapStock::weight).sum()),
        }).collect();
        squarify_groups(&items, width, height, 8.0)
    } else {
        vec![(None, Rect { x: 0.0, y: 0.0, w: width, h: height })]
    };
    if industry_layout.is_empty() || (!grouped && !data.industries.iter()
        .flat_map(|industry| &industry.stocks).any(|stock| stock.weight() > 0.0)) {
        return data_empty("暂无可绘制的市值数据", cx).into_any_element();
    }

    let divider = cx.theme().background;
    let header_height = 1.15 * rem;
    let neutral = crate::theme::palette(cx).heatmap_neutral();
    for (industry, rect) in industry_layout {
        let industry_color = industry.and_then(|industry| industry.header_change())
            .map_or(neutral, |value| heatmap_metric_color(HeatmapMetric::Price, value, red_up, cx));
        let header = industry.filter(|_| rect.w >= 3.5 * rem && rect.h >= 2.5 * rem);
        let inner_height = rect.h - if header.is_some() { header_height } else { 0.0 };
        let stock_items: Vec<_> = industry.map_or(data.industries.as_slice(), std::slice::from_ref)
            .iter().flat_map(|industry| &industry.stocks)
            .map(|stock| TreemapItem { payload: stock, weight: stock.weight() }).collect();
        let stock_layout = squarify_with_min(&stock_items, rect.w, inner_height, 8.0);
        let mut industry_div = v_flex()
            .absolute()
            .left(px(rect.x as f32))
            .top(px(rect.y as f32))
            .w(px(rect.w as f32))
            .h(px(rect.h as f32))
            .overflow_hidden();
        if let Some(industry) = header {
            industry_div = industry_div.child(
                h_flex()
                    .id(SharedString::from(format!("hm-industry-{}", industry.name)))
                    .debug_selector(|| "hm-industry-header".into())
                    .w_full()
                    .flex_shrink_0()
                    .h(rems(1.15))
                    .px_1()
                    .border_r_1()
                    .border_b_1()
                    .border_color(divider)
                    .bg(industry_color)
                    .text_xs()
                    .text_color(heatmap_text_color(industry_color))
                    .child(div().flex_1().min_w_0().truncate().child(industry.name.clone())),
            );
        }

        if stock_layout.is_empty() {
            // 无个股数据：整块显示行业
            industry_div = industry_div.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .bg(industry_color),
            );
        } else {
            let mut inner = div().flex_1().min_h_0().w_full().relative().overflow_hidden();
            for (stock, tile) in &stock_layout {
                let value = stock.metric_value(metric);
                let color = value.map_or(neutral, |value| heatmap_metric_color(metric, value, red_up, cx));
                let label = value.map_or_else(|| "—".to_owned(), |value| metric.format_value(value));
                let symbol = stock.counter_id.clone();
                let tooltip = format!("{} · {} {}", stock.name, metric.label(), label);
                let width = tile.w / rem;
                let height = tile.h / rem;
                let detail = heatmap_tile_detail(width, height);
                let name_units = stock.name.chars().map(|ch| if ch.is_ascii() { 0.56 } else { 1.0 }).sum::<f64>();
                let name_size = (width.min(height) * 0.15).clamp(0.75, 1.45)
                    .min((width - 0.5) / name_units.max(1.0));
                let show_name = detail >= 2 && name_size >= 0.65;
                let badge_size = if detail >= 2 { 1.35 } else { (width.min(height) - 0.2).min(1.05) };
                let block = v_flex()
                    .id(SharedString::from(format!("hm-stock-{symbol}")))
                    .debug_selector({ let symbol = symbol.clone(); move || format!("hm-stock-{symbol}") })
                    .absolute()
                    .left(px(tile.x as f32))
                    .top(px(tile.y as f32))
                    .w(px(tile.w as f32))
                    .h(px(tile.h as f32))
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .bg(color)
                    .text_color(heatmap_text_color(color))
                    .text_xs()
                    .when(tile.w >= 4. && tile.h >= 4., |tile| {
                        tile.border_r_1().border_b_1().border_color(divider)
                    })
                    .when(detail >= 1, |block| {
                        let mark = stock.name.chars().find(|ch| ch.is_alphanumeric()).unwrap_or('·');
                        let badge = avatar_color(&symbol);
                        block.child(h_flex().size(rems(badge_size as f32)).flex_shrink_0()
                            .justify_center().items_center().rounded_full().bg(badge)
                            .text_size(rems((badge_size * 0.55) as f32))
                            .text_color(heatmap_text_color(badge)).child(mark.to_string()))
                    })
                    .when(show_name, |block| {
                        block.child(div().w_full().px_0p5().pt_0p5().text_center().truncate()
                            .debug_selector({ let symbol = symbol.clone(); move || format!("hm-name-{symbol}") })
                            .text_size(rems(name_size as f32)).font_weight(FontWeight::SEMIBOLD)
                            .child(stock.name.clone()))
                    })
                    .when(detail >= 3 && show_name, |block| {
                        block.child(div().text_size(rems((name_size * 0.76).clamp(0.65, 1.0) as f32)).child(label))
                    })
                    .when(!symbol.is_empty(), |block| {
                        block.hover(|style| style.border_color(cx.theme().foreground))
                            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx))
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(MarketViewEvent::OpenStock(symbol.clone()))))
                    });
                inner = inner.child(block);
            }
            industry_div = industry_div.child(inner);
        }
        canvas = canvas.child(industry_div);
    }
    canvas.into_any_element()
}

fn format_index_minute(timestamp_ms: i64) -> String {
    format_hms(timestamp_ms.div_euclid(1_000))
}

#[cfg(test)]
mod timeline_domain_tests {
    use super::{format_index_minute, index_session_points, timeline_y_domain, IndexPoint};

    fn sample(time: &str, value: f64) -> (i64, f64) {
        (chrono::DateTime::parse_from_rfc3339(time).unwrap().timestamp_millis(), value)
    }

    #[test]
    fn us_index_uses_the_full_session_with_missing_minutes_and_new_ticks() {
        for offset in ["-05:00", "-04:00"] {
            let day = if offset == "-05:00" { "2026-12-02" } else { "2026-06-02" };
            let point = |minute, price| sample(&format!("{day}T{minute}{offset}"), price);
            let rest = [point("09:30:00", 100.), point("09:45:00", 105.), point("10:30:00", 101.)];
            let (early, _) = index_session_points("IX/US/.DJI", &rest, &[]);
            assert_eq!(early.iter().map(|point| point.position).collect::<Vec<_>>(),
                vec![0., 15. / 390., 60. / 390.]);

            let push = [point("10:20:00", 95.), point("10:31:27", 110.), point("16:01:00", 99.)];
            let (live, uses_rest) = index_session_points("IX/US/.DJI", &rest, &push);
            assert!(uses_rest);
            assert_eq!(live.len(), 4);
            assert_eq!(live[2].position, early[2].position);
            assert_eq!(live[3].position, 61. / 390.);
            assert_eq!(live[3].value, 110.);
        }
    }

    #[test]
    fn mainland_index_keeps_the_lunch_break_at_the_same_position() {
        let rest = [sample("2026-12-02T11:30:00+08:00", 100.), sample("2026-12-02T12:30:00+08:00", 104.),
            sample("2026-12-02T13:00:00+08:00", 103.), sample("2026-12-02T15:00:00+08:00", 101.)];
        let (points, _) = index_session_points("IX/SH/000001", &rest, &[]);
        assert_eq!(points.iter().map(|point| point.position).collect::<Vec<_>>(), [0.5, 0.5, 1.]);
    }

    #[test]
    fn rest_index_minute_displays_china_time_without_treating_millis_as_seconds() {
        let at = chrono::DateTime::parse_from_rfc3339("2026-12-02T10:44:00+08:00").unwrap();
        assert_eq!(format_index_minute(at.timestamp_millis()), "10:44:00");
        assert_eq!(format_index_minute(at.timestamp_millis() + 125), "10:44:00");
    }

    fn pt(v: f64) -> IndexPoint {
        IndexPoint { timestamp_ms: 0, value: v, position: 0. }
    }

    /// 道指 5 万点、波动 ±100：范围必须贴数据，绝不能把 0 并进来
    #[test]
    fn large_base_small_swing_stays_tight() {
        let points = vec![pt(50800.0), pt(50900.0), pt(50850.0)];
        let (lo, hi) = timeline_y_domain(&points, Some(50820.0)).unwrap();
        assert!(lo > 50_000.0, "lo 不该掉到 0 附近：{lo}");
        assert!(lo < 50800.0 && hi > 50900.0, "上下各留 10%：{lo}..{hi}");
    }

    /// 昨收基准线必须在画布内（否则虚线画不出来）
    #[test]
    fn prev_close_outside_data_range_is_included() {
        let points = vec![pt(100.0), pt(102.0)];
        let (lo, hi) = timeline_y_domain(&points, Some(98.0)).unwrap();
        assert!(lo < 98.0 && hi > 102.0);
    }

    /// 所有点相同（停牌 / 单点）不能退化成零高
    #[test]
    fn flat_series_gets_spread() {
        let (lo, hi) = timeline_y_domain(&[pt(300.0)], None).unwrap();
        assert!(hi > lo);
        assert!((lo - 300.0).abs() < 2.0 && (hi - 300.0).abs() < 2.0);
    }

    #[test]
    fn empty_returns_none() {
        assert!(timeline_y_domain(&[], None).is_none());
    }
}

#[cfg(test)]
mod market_filter_tests {
    use super::{MarketFilter, MarketQuoteRow, MarketSnapshotMetrics, Quote, QuoteBoardFilter};

    #[test]
    fn extended_market_columns_use_the_correct_units_and_preserve_missing_values() {
        let mut fields: super::MarketQuoteFields = serde_json::from_value(serde_json::json!({
            "eps_ttm": "-1.0071731049", "circulating_shares": "607576150", "depth_rate": "100.00",
            "five_minutes_rise": "0.0000", "one_week_prev_close": "5.44"
        })).unwrap();
        fields.financing_margin = Some(1.);
        fields.short_margin = Some(1.35);
        let row = MarketQuoteRow {
            counter_id: "ST/SH/688001".into(),
            quote: Quote { last_done: "7.19".into(), ..Quote::default() },
            live: false,
            snapshot: Some(MarketSnapshotMetrics {
                market_cap: Some(4_368_000_000.), turnover_rate: Some(0.1757),
                amplitude: Some(0.1402), volume_rate: Some(0.), year_change: None, industry: "IT咨询".into(),
            }),
            fields: Some(std::sync::Arc::new(fields)),
        };
        assert_eq!(row.number(8), Some(100.));
        assert_eq!(row.number(9), Some(135.));
        assert_eq!(row.number(10), None);
        assert_eq!(row.number(11), Some(0.));
        assert_eq!(row.number(12), Some(17.57));
        assert_eq!(row.number(14), Some(0.));
        assert_eq!(row.number(15), Some(100.));
        assert!(row.number(16).unwrap() < 0.);
        assert_eq!(row.number(17), Some(4_368_000_000.));
        assert!((row.number(18).unwrap() - 7.19 * 607_576_150.).abs() < 0.01);
        assert_eq!(format!("{:.2}", row.number(21).unwrap()), "32.17");
    }

    #[test]
    fn board_filters_handle_display_symbols_and_counter_ids() {
        for (market, main_board, tech_board) in [
            (MarketFilter::Hk, "00700.HK", "ST/HK/8123"),
            (MarketFilter::Sh, "ST/SH/600519", "688001.SH"),
            (MarketFilter::Sz, "000001.SZ", "ST/SZ/301001"),
        ] {
            for (board, expected) in [(QuoteBoardFilter::MainBoard, main_board), (QuoteBoardFilter::TechGrowth, tech_board)] {
                let result: Vec<_> = [main_board, tech_board].into_iter()
                    .filter(|symbol| market.matches_symbol(symbol) && board.matches(symbol, market))
                    .collect();
                assert_eq!(result, [expected]);
            }
        }
        assert!(!QuoteBoardFilter::MainBoard.matches("IX/HK/HSI", MarketFilter::Hk));
        assert!(!QuoteBoardFilter::MainBoard.available_in(MarketFilter::Sg));
    }
}

#[cfg(test)]
mod heatmap_tests {
    use super::heatmap_level;

    #[test]
    fn symmetric_levels_follow_percentage_bands() {
        assert_eq!(heatmap_level(0.0, true), 0);
        assert_eq!(heatmap_level(0.009, true), 0);
        assert_eq!(heatmap_level(0.01, true), 0);
        assert_eq!(heatmap_level(0.0101, true), 1);
        assert_eq!(heatmap_level(-0.025, true), 2);
        assert_eq!(heatmap_level(0.03, true), 2);
        assert_eq!(heatmap_level(0.0301, true), 4);
        assert_eq!(heatmap_level(0.05, true), 4);
        assert_eq!(heatmap_level(-0.2, true), 4);
    }

    #[test]
    fn asymmetric_levels_follow_magnitude_bands() {
        assert_eq!(heatmap_level(0.002, false), 0);
        assert_eq!(heatmap_level(0.005, false), 1);
        assert_eq!(heatmap_level(0.02, false), 2);
        assert_eq!(heatmap_level(0.05, false), 3);
        assert_eq!(heatmap_level(0.5, false), 4);
        // 非对称维度负值按 0 处理（不会出现，防御）
        assert_eq!(heatmap_level(-0.5, false), 0);
    }
}
