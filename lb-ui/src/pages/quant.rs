use super::{data_empty, data_login};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

use anyhow::Context as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, IndexPath, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Editor, EditorState, Input, InputEvent, InputState},
    menu::DropdownMenu as _,
    scroll::ScrollableElement as _,
    searchable_list::SearchableListItem,
    select::{Select, SelectEvent, SelectState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde::{Deserialize, Serialize};

use crate::{
    prefs::{brand_accent, change_color},
    store::{
        QuoteStoreEntity, QuoteStoreUiEvent, RemoteData,
        quant::{
            Alert as RemoteAlert, Backtest as RemoteBacktest, Strategy as RemoteStrategy,
            alert_counter_label, date_label,
        },
    },
};

actions!(lb_quant, [NewIndicatorAction, NewStrategyAction]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuantMode {
    Editor,
    Backtest,
    Alerts,
}

impl QuantMode {
    fn label(self) -> &'static str {
        match self {
            Self::Editor => "编辑器",
            Self::Backtest => "回测",
            Self::Alerts => "信号提醒",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum ScriptKind {
    Indicator,
    Strategy,
}

impl ScriptKind {
    fn label(self) -> &'static str {
        match self {
            Self::Indicator => "指标",
            Self::Strategy => "策略",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum ApplyType {
    MainChart,
    SubChart,
}

impl ApplyType {
    fn label(self) -> &'static str {
        match self {
            Self::MainChart => "主图",
            Self::SubChart => "副图",
        }
    }

    fn is_overlay(self) -> bool {
        matches!(self, Self::MainChart)
    }
}

impl SearchableListItem for ApplyType {
    type Value = Self;

    fn title(&self) -> SharedString {
        self.label().into()
    }

    fn value(&self) -> &Self {
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightDrawerTab {
    ApiRef,
    Diagnostics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReportTab {
    Summary,
    Performance,
    Trades,
    Info,
}

impl ReportTab {
    fn label(self) -> &'static str {
        match self {
            Self::Summary => "摘要",
            Self::Performance => "绩效指标",
            Self::Trades => "交易明细",
            Self::Info => "策略信息",
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SignalDirection {
    OpenLong,
    OpenShort,
    CloseLong,
    CloseShort,
}

impl SignalDirection {
    fn label(self) -> &'static str {
        match self {
            Self::OpenLong => "开多",
            Self::OpenShort => "开空",
            Self::CloseLong => "平多",
            Self::CloseShort => "平空",
        }
    }

    fn is_bullish(self) -> bool {
        matches!(self, Self::OpenLong | Self::CloseShort)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AlertFilter {
    All,
    Enabled,
    Disabled,
}

impl AlertFilter {
    fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Enabled => "已启用",
            Self::Disabled => "已停用",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct ScriptDoc {
    #[serde(skip)]
    builtin: bool,
    #[serde(skip)]
    remote_uuid: Option<String>,
    kind: ScriptKind,
    name: String,
    short_name: String,
    apply_type: ApplyType,
    initial_cash: String,
    slippage: String,
    position_size: String,
    description: String,
    code: String,
}

#[derive(Clone)]
struct BacktestTrade {
    time: String,
    symbol: String,
    direction: SignalDirection,
    price: f64,
    qty: u64,
    pnl: Option<f64>,
}

#[derive(Clone)]
struct BacktestRun {
    id: String,
    strategy_name: String,
    symbol: String,
    range_label: String,
    created_at: String,
    strategy_return: f64,
    annualized_return: f64,
    benchmark_return: f64,
    excess_return: f64,
    max_drawdown: f64,
    trade_count: u32,
    win_count: u32,
    profit_loss_ratio: Option<f64>,
    sharpe_ratio: Option<f64>,
    sortino_ratio: Option<f64>,
    daily_pnl: Vec<f64>,
    trades: Vec<BacktestTrade>,
    assumptions: String,
}

#[path = "quant_backtest.rs"]
mod backtest;

#[derive(Clone)]
struct SignalAlert {
    id: usize,
    strategy_name: String,
    counters: Vec<String>,
}

struct BuiltinTemplate {
    short_name: &'static str,
    name: &'static str,
    apply_type: ApplyType,
    code: &'static str,
}

const BOLL_CODE: &str = r#"@title {
    "en" = "BOLL",
    "zh-CN" = "布林线指标",
    "zh-HK" = "布林線指標"
}
meta {
    title = @title,
    overlay = true
}

@title_sd {
    "en" = "Calculation cycle",
    "zh-CN" = "计算周期",
    "zh-HK" = "計算週期"
}
@title_width {
    "en" = "Stock chara. param.",
    "zh-CN" = "股票特性参数",
    "zh-HK" = "股票特性參數"
}
param {
    @meta(title = @title_sd, range = 5..100)
    SD = 20,

    @meta(title = @title_width, range = 1..10)
    WIDTH = 2
}

mid = ma(close, SD)
std_val = stdev(close, SD)
upper = mid + WIDTH * std_val
lower = mid - WIDTH * std_val
plot(mid, title = "MID")
plot(upper, title = "UPPER")
plot(lower, title = "LOWER")"#;

const MA_CROSS_CODE: &str = r#"meta {
    title = "MA 交叉策略",
    type = "strategy",
    category = "low_freq"
}

param {
    FAST = 10,
    SLOW = 30
}

fast_ma = ma(close, FAST)
slow_ma = ma(close, SLOW)

if crossover(fast_ma, slow_ma) {
    open_long(qty = position_pct(50))
}
if crossunder(fast_ma, slow_ma) {
    close_long()
}"#;

const SUPERTREND_CODE: &str = r#"meta {
    title = "SuperTrend 趋势策略",
    type = "strategy",
    category = "low_freq"
}

param {
    ATR_LEN = 10,
    FACTOR = 3.0
}

st = supertrend(ATR_LEN, FACTOR)
if close > st {
    open_long(qty = position_pct(60))
} else {
    close_long()
}"#;

const API_REFERENCES: &[(&str, &str)] = &[
    ("ma(series, len)", "计算简单移动平均线（SMA）"),
    ("ema(series, len)", "计算指数移动平均线（EMA）"),
    ("stdev(series, len)", "计算指定周期的标准差"),
    ("supertrend(len, mult)", "计算 SuperTrend 趋势通道值"),
    ("crossover(a, b)", "判断序列 a 上穿序列 b"),
    ("crossunder(a, b)", "判断序列 a 下穿序列 b"),
    ("plot(val, title)", "在主图或副图绘制指标曲线"),
    ("open_long(qty)", "发出开多信号并按仓位下单"),
    ("close_long()", "平掉当前多头持仓"),
    ("open_short(qty)", "发出开空信号"),
];

const BUILTIN_TEMPLATES: &[BuiltinTemplate] = &[
    BuiltinTemplate {
        short_name: "BBI",
        name: "BBI 多空指数",
        apply_type: ApplyType::MainChart,
        code: "meta {\n    title = \"BBI 多空指数\",\n    overlay = true\n}\n\nparam {\n    N1 = 3,\n    N2 = 6,\n    N3 = 12,\n    N4 = 24\n}\n\nbbi = (ma(close, N1) + ma(close, N2) + ma(close, N3) + ma(close, N4)) / 4\nplot(bbi, title = \"BBI\")",
    },
    BuiltinTemplate {
        short_name: "EMA",
        name: "EMA 指数平均数",
        apply_type: ApplyType::MainChart,
        code: "meta {\n    title = \"EMA 指数平均数\",\n    overlay = true\n}\n\nparam {\n    N1 = 12,\n    N2 = 26\n}\n\nplot(ema(close, N1), title = \"EMA12\")\nplot(ema(close, N2), title = \"EMA26\")",
    },
    BuiltinTemplate {
        short_name: "MA",
        name: "MA 价格移动平均指标",
        apply_type: ApplyType::MainChart,
        code: "meta {\n    title = \"MA 价格移动平均指标\",\n    overlay = true\n}\n\nparam {\n    M1 = 5,\n    M2 = 10,\n    M3 = 20\n}\n\nplot(ma(close, M1), title = \"MA5\")\nplot(ma(close, M2), title = \"MA10\")\nplot(ma(close, M3), title = \"MA20\")",
    },
    BuiltinTemplate {
        short_name: "SAR",
        name: "SAR 停损点转向指标",
        apply_type: ApplyType::MainChart,
        code: "meta {\n    title = \"SAR 停损点转向指标\",\n    overlay = true\n}\n\nparam {\n    STEP = 0.02,\n    MAX_STEP = 0.2\n}\n\nplot(sar(STEP, MAX_STEP), title = \"SAR\")",
    },
    BuiltinTemplate {
        short_name: "VWAP",
        name: "VWAP 成交量加权平均价",
        apply_type: ApplyType::MainChart,
        code: "meta {\n    title = \"VWAP 成交量加权平均价\",\n    overlay = true\n}\n\ntypical = (high + low + close) / 3\nvwap_val = cumsum(typical * volume) / cumsum(volume)\nplot(vwap_val, title = \"VWAP\")",
    },
    BuiltinTemplate {
        short_name: "NINE",
        name: "NINE 神奇九转",
        apply_type: ApplyType::MainChart,
        code: "meta {\n    title = \"NINE 神奇九转\",\n    overlay = true\n}\n\nparam {\n    LOOKBACK = 4\n}\n\nup_seq = close > close[LOOKBACK]\ndown_seq = close < close[LOOKBACK]\nplot(up_seq, title = \"UP\")\nplot(down_seq, title = \"DOWN\")",
    },
    BuiltinTemplate {
        short_name: "DDI",
        name: "DDI 方向标准离差指数",
        apply_type: ApplyType::SubChart,
        code: "meta {\n    title = \"DDI 方向标准离差指数\",\n    overlay = false\n}\n\nparam {\n    N = 13\n}\n\nplot(ddi(N), title = \"DDI\")",
    },
    BuiltinTemplate {
        short_name: "DMA",
        name: "DMA 平行线差指标",
        apply_type: ApplyType::SubChart,
        code: "meta {\n    title = \"DMA 平行线差指标\",\n    overlay = false\n}\n\nparam {\n    SHORT = 10,\n    LONG = 50,\n    M = 10\n}\n\nddd = ma(close, SHORT) - ma(close, LONG)\nama = ma(ddd, M)\nplot(ddd, title = \"DDD\")\nplot(ama, title = \"AMA\")",
    },
    BuiltinTemplate {
        short_name: "DMI",
        name: "DMI 动向指数",
        apply_type: ApplyType::SubChart,
        code: "meta {\n    title = \"DMI 动向指数\",\n    overlay = false\n}\n\nparam {\n    N = 14,\n    M = 6\n}\n\nplot(pdi(N), title = \"PDI\")\nplot(mdi(N), title = \"MDI\")\nplot(adx(N, M), title = \"ADX\")",
    },
    BuiltinTemplate {
        short_name: "EMV",
        name: "EMV 简易波动指标",
        apply_type: ApplyType::SubChart,
        code: "meta {\n    title = \"EMV 简易波动指标\",\n    overlay = false\n}\n\nparam {\n    N = 14,\n    M = 9\n}\n\nplot(emv(N), title = \"EMV\")\nplot(ma(emv(N), M), title = \"MAEMV\")",
    },
    BuiltinTemplate {
        short_name: "MACD",
        name: "MACD 指数平滑移动平均线",
        apply_type: ApplyType::SubChart,
        code: "meta {\n    title = \"MACD 指数平滑移动平均线\",\n    overlay = false\n}\n\nparam {\n    SHORT = 12,\n    LONG = 26,\n    MID = 9\n}\n\ndif = ema(close, SHORT) - ema(close, LONG)\ndea = ema(dif, MID)\nmacd = (dif - dea) * 2\nplot(dif, title = \"DIF\")\nplot(dea, title = \"DEA\")\nplot(macd, title = \"MACD\")",
    },
    BuiltinTemplate {
        short_name: "PRICEOSC",
        name: "PRICEOSC 价格震荡量指标",
        apply_type: ApplyType::SubChart,
        code: "meta {\n    title = \"PRICEOSC 价格震荡量指标\",\n    overlay = false\n}\n\nparam {\n    SHORT = 12,\n    LONG = 26\n}\n\nosc = (ma(close, SHORT) - ma(close, LONG)) / ma(close, SHORT) * 100\nplot(osc, title = \"PRICEOSC\")",
    },
];

fn alert_counters(raw: &str) -> Result<Vec<String>, String> {
    let counters: Vec<_> = raw
        .split(|ch: char| ch == ',' || ch == '，' || ch.is_whitespace())
        .filter(|symbol| !symbol.is_empty())
        .map(str::to_ascii_uppercase)
        .collect();
    if counters.is_empty() {
        return Err("请输入至少一只标的".to_owned());
    }
    if counters.len() > 20 {
        return Err("最多 20 只".to_owned());
    }
    for symbol in &counters {
        let valid_format = symbol.rsplit_once('.').is_some_and(|(code, market)| {
            !code.is_empty()
                && code
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                && matches!(market, "SH" | "SZ" | "HK" | "US")
        });
        if !valid_format {
            return Err(format!("标的格式无效：{symbol}（如 00700.HK）"));
        }
    }
    Ok(counters)
}

fn scripts_path() -> anyhow::Result<PathBuf> {
    let home = std::env::var_os("HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(std::env::home_dir)
        .context("找不到用户目录")?;
    let config = if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        home.join(".config")
    };
    Ok(config.join("lb-ui").join("quant_scripts.json"))
}

fn load_scripts(path: Option<&Path>) -> Vec<ScriptDoc> {
    let mut docs = vec![
        ScriptDoc {
            builtin: true,
            remote_uuid: None,
            kind: ScriptKind::Indicator,
            name: "布林带 BOLL".to_owned(),
            short_name: "布林带 BOLL".to_owned(),
            apply_type: ApplyType::MainChart,
            initial_cash: "100000".to_owned(),
            slippage: "0.05".to_owned(),
            position_size: "50".to_owned(),
            description: String::new(),
            code: BOLL_CODE.to_owned(),
        },
        ScriptDoc {
            builtin: true,
            remote_uuid: None,
            kind: ScriptKind::Strategy,
            name: "MA 交叉策略".to_owned(),
            short_name: "MA_CROSS".to_owned(),
            apply_type: ApplyType::MainChart,
            initial_cash: "100000".to_owned(),
            slippage: "0.05".to_owned(),
            position_size: "50".to_owned(),
            description: "经典低频双均线交叉趋势策略".to_owned(),
            code: MA_CROSS_CODE.to_owned(),
        },
        ScriptDoc {
            builtin: true,
            remote_uuid: None,
            kind: ScriptKind::Strategy,
            name: "SuperTrend 趋势策略".to_owned(),
            short_name: "SUPERTREND".to_owned(),
            apply_type: ApplyType::MainChart,
            initial_cash: "100000".to_owned(),
            slippage: "0.05".to_owned(),
            position_size: "60".to_owned(),
            description: "基于 ATR 波动通道的低频趋势跟踪策略".to_owned(),
            code: SUPERTREND_CODE.to_owned(),
        },
    ];

    if let Some(path) = path
        && let Ok(bytes) = fs::read(path)
        && let Ok(saved) = serde_json::from_slice::<Vec<ScriptDoc>>(&bytes)
    {
        docs.extend(saved);
    }
    docs
}

fn save_scripts(path: &Path, docs: &[ScriptDoc]) -> anyhow::Result<()> {
    let directory = path.parent().context("找不到脚本目录")?;
    fs::create_dir_all(directory)?;

    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.lock()?;

    let user_docs: Vec<_> = docs.iter().filter(|doc| !doc.builtin).collect();
    let json = serde_json::to_vec_pretty(&user_docs)?;
    let temporary_path = path.with_extension("tmp");
    fs::write(&temporary_path, json)?;
    fs::rename(&temporary_path, path)?;
    Ok(())
}

pub struct QuantView {
    store: Entity<QuoteStoreEntity>,
    mode: QuantMode,
    docs: Vec<ScriptDoc>,
    scripts_path: anyhow::Result<PathBuf>,
    open_tabs: Vec<usize>,
    active_doc: usize,
    left_pane_open: bool,
    indicators_expanded: bool,
    strategies_expanded: bool,
    settings_expanded: bool,
    template_picker_open: bool,
    right_drawer: Option<RightDrawerTab>,
    // 回测模式状态
    backtests: Vec<BacktestRun>,
    active_backtest: Option<String>,
    report_tab: ReportTab,
    bt_symbol_input: Entity<InputState>,
    bt_range_index: usize,
    bt_task: Option<Task<()>>,
    bt_error: Option<String>,
    // 信号提醒模式状态
    alerts: Vec<SignalAlert>,
    alert_filter: AlertFilter,
    next_alert_id: usize,
    new_alert_error: Option<String>,
    // 编辑器与表单状态
    status_feedback: Option<String>,
    code_editor: Entity<EditorState>,
    name_input: Entity<InputState>,
    short_input: Entity<InputState>,
    desc_input: Entity<InputState>,
    cash_input: Entity<InputState>,
    slippage_input: Entity<InputState>,
    position_input: Entity<InputState>,
    apply_select: Entity<SelectState<Vec<ApplyType>>>,
    template_search: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl QuantView {
    pub fn new(
        store: Entity<QuoteStoreEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let scripts_path = scripts_path();
        let docs = load_scripts(scripts_path.as_deref().ok());

        let code_editor = cx.new(|cx| EditorState::new(window, cx).default_value(BOLL_CODE));
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("布林带 BOLL")
                .placeholder("名称")
        });
        let short_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("布林带 BOLL")
                .placeholder("指标缩写")
        });
        let desc_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("说明该指标或策略的用途与信号含义"));
        let cash_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("100000")
                .placeholder("初始资金")
        });
        let slippage_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("0.05")
                .placeholder("滑点 %")
        });
        let position_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("50")
                .placeholder("仓位 %")
        });
        let apply_select = cx.new(|cx| {
            SelectState::new(
                vec![ApplyType::MainChart, ApplyType::SubChart],
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let template_search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索..."));
        let bt_symbol_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("00700.HK")
                .placeholder("回测标的，如 00700.HK")
        });

        let subscriptions = vec![
            cx.subscribe(&store, |_, _, event: &QuoteStoreUiEvent, cx| {
                if matches!(event, QuoteStoreUiEvent::QuantChanged) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &code_editor,
                window,
                |this, editor, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let text = editor.read(cx).value().to_string();
                        if let Some(doc) = this.docs.get_mut(this.active_doc) {
                            doc.code = text;
                        }
                        this.status_feedback = None;
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &name_input,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = input.read(cx).value().to_string();
                        if let Some(doc) = this.docs.get_mut(this.active_doc) {
                            doc.name = value;
                        }
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &desc_input,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = input.read(cx).value().to_string();
                        if let Some(doc) = this.docs.get_mut(this.active_doc) {
                            doc.description = value;
                        }
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &cash_input,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = input.read(cx).value().to_string();
                        if let Some(doc) = this.docs.get_mut(this.active_doc) {
                            doc.initial_cash = value;
                        }
                    }
                },
            ),
            cx.subscribe_in(
                &slippage_input,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = input.read(cx).value().to_string();
                        if let Some(doc) = this.docs.get_mut(this.active_doc) {
                            doc.slippage = value;
                        }
                    }
                },
            ),
            cx.subscribe_in(
                &position_input,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = input.read(cx).value().to_string();
                        if let Some(doc) = this.docs.get_mut(this.active_doc) {
                            doc.position_size = value;
                        }
                    }
                },
            ),
            cx.subscribe_in(
                &apply_select,
                window,
                |this, _, event: &SelectEvent<Vec<ApplyType>>, _, cx| {
                    if let SelectEvent::Confirm(Some(apply_type)) = event {
                        if let Some(doc) = this.docs.get_mut(this.active_doc) {
                            doc.apply_type = *apply_type;
                        }
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &template_search,
                window,
                |_, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                },
            ),
        ];

        Self {
            store,
            mode: QuantMode::Editor,
            docs,
            scripts_path,
            open_tabs: Vec::new(),
            active_doc: 0,
            left_pane_open: true,
            indicators_expanded: true,
            strategies_expanded: true,
            settings_expanded: true,
            template_picker_open: false,
            right_drawer: None,
            backtests: Vec::new(),
            active_backtest: None,
            report_tab: ReportTab::Summary,
            bt_symbol_input,
            bt_range_index: 1,
            bt_task: None,
            bt_error: None,
            alerts: Vec::new(),
            alert_filter: AlertFilter::All,
            next_alert_id: 1,
            new_alert_error: None,
            status_feedback: None,
            code_editor,
            name_input,
            short_input,
            desc_input,
            cash_input,
            slippage_input,
            position_input,
            apply_select,
            template_search,
            _subscriptions: subscriptions,
        }
    }

    fn sync_inputs_from_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(self.active_doc).cloned() else {
            return;
        };
        self.code_editor.update(cx, |editor, cx| {
            editor.set_value(doc.code.clone(), window, cx);
        });
        self.name_input.update(cx, |input, cx| {
            input.set_value(doc.name.clone(), window, cx);
        });
        self.short_input.update(cx, |input, cx| {
            input.set_value(doc.short_name.clone(), window, cx);
        });
        self.desc_input.update(cx, |input, cx| {
            input.set_value(doc.description.clone(), window, cx);
        });
        self.cash_input.update(cx, |input, cx| {
            input.set_value(doc.initial_cash.clone(), window, cx);
        });
        self.slippage_input.update(cx, |input, cx| {
            input.set_value(doc.slippage.clone(), window, cx);
        });
        self.position_input.update(cx, |input, cx| {
            input.set_value(doc.position_size.clone(), window, cx);
        });
        self.apply_select.update(cx, |select, cx| {
            select.set_selected_value(&doc.apply_type, window, cx);
        });
        cx.notify();
    }

    fn select_doc(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.docs.len() {
            return;
        }
        if !self.open_tabs.contains(&index) {
            self.open_tabs.push(index);
        }
        self.active_doc = index;
        self.mode = QuantMode::Editor;
        self.status_feedback = None;
        self.sync_inputs_from_active(window, cx);
    }

    fn open_template(
        &mut self,
        template: &BuiltinTemplate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(existing) = self
            .docs
            .iter()
            .position(|doc| doc.short_name == template.short_name)
        {
            self.template_picker_open = false;
            self.select_doc(existing, window, cx);
            return;
        }
        let idx = self.docs.len();
        self.docs.push(ScriptDoc {
            builtin: false,
            remote_uuid: None,
            kind: ScriptKind::Indicator,
            name: template.name.to_owned(),
            short_name: template.short_name.to_owned(),
            apply_type: template.apply_type,
            initial_cash: "100000".to_owned(),
            slippage: "0.05".to_owned(),
            position_size: "50".to_owned(),
            description: String::new(),
            code: template.code.to_owned(),
        });
        self.template_picker_open = false;
        self.select_doc(idx, window, cx);
    }

    fn create_blank_doc(&mut self, kind: ScriptKind, window: &mut Window, cx: &mut Context<Self>) {
        let num = self.docs.len() + 1;
        let idx = self.docs.len();
        let (name, short_name, code) = match kind {
            ScriptKind::Indicator => (
                format!("自定义指标 {num}"),
                format!("IND_{num}"),
                format!(
                    "meta {{\n    title = \"自定义指标 {num}\",\n    overlay = true\n}}\n\nparam {{\n    N = 14\n}}\n\nval = ma(close, N)\nplot(val, title = \"MA\")"
                ),
            ),
            ScriptKind::Strategy => (
                format!("自定义策略 {num}"),
                format!("STRAT_{num}"),
                format!(
                    "meta {{\n    title = \"自定义策略 {num}\",\n    type = \"strategy\"\n}}\n\nparam {{\n    FAST = 5,\n    SLOW = 20\n}}\n\nif crossover(ma(close, FAST), ma(close, SLOW)) {{\n    open_long(qty = position_pct(50))\n}}\nif crossunder(ma(close, FAST), ma(close, SLOW)) {{\n    close_long()\n}}"
                ),
            ),
        };
        self.docs.push(ScriptDoc {
            builtin: false,
            remote_uuid: None,
            kind,
            name,
            short_name,
            apply_type: ApplyType::MainChart,
            initial_cash: "100000".to_owned(),
            slippage: "0.05".to_owned(),
            position_size: "50".to_owned(),
            description: String::new(),
            code,
        });
        self.select_doc(idx, window, cx);
    }

    fn close_tab(&mut self, doc_index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.open_tabs.retain(|&idx| idx != doc_index);
        if self.active_doc == doc_index && let Some(&next) = self.open_tabs.last() {
            self.select_doc(next, window, cx);
        }
        if self.open_tabs.is_empty() {
            self.right_drawer = None;
            self.template_picker_open = false;
        }
        cx.notify();
    }

    fn current_backtest_script(&self) -> Option<&ScriptDoc> {
        self.docs.get(self.active_doc).filter(|doc| {
            doc.kind == ScriptKind::Strategy && self.open_tabs.contains(&self.active_doc)
        })
    }

    fn start_backtest(&mut self, cx: &mut Context<Self>) {
        if self.bt_task.is_some() {
            return;
        }
        self.mode = QuantMode::Backtest;
        self.bt_error = self.backtest_request(cx).err();
        cx.notify();
    }

    fn backtest_request(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let symbol = self.bt_symbol_input.read(cx).value().trim().to_ascii_uppercase();
        let valid = symbol.rsplit_once('.').is_some_and(|(ticker, market)| {
            !ticker.is_empty()
                && ticker.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
                && matches!(market, "HK" | "US" | "SH" | "SZ" | "SG")
        });
        if !valid {
            return Err("请输入带市场后缀的股票代码，例如 AAPL.US 或 00700.HK".into());
        }
        let number = |input: &Entity<InputState>| input.read(cx).value().trim().parse::<f64>().ok().filter(|v| v.is_finite());
        let (strategy, initial_cash, slippage, position) = if let Some(doc) = self.current_backtest_script() {
            let strategy = backtest::MovingAverageCross::parse(&doc.code)?;
            let percent = if doc.builtin {
                number(&self.position_input).filter(|v| *v > 0. && *v <= 100.).ok_or("仓位须大于 0% 且不超过 100%")?
            } else {
                strategy.position_percent
            };
            (
                strategy,
                number(&self.cash_input).filter(|v| *v > 0.).ok_or("初始资金须大于 0")?,
                number(&self.slippage_input).filter(|v| (0. ..100.).contains(v)).ok_or("滑点须大于等于 0% 且小于 100%")? / 100.,
                percent / 100.,
            )
        } else {
            (backtest::MovingAverageCross::default(), 100_000., 0.0005, 0.5)
        };
        let history = self.store.read(cx).quant_daily_history(symbol.clone())?;
        let request = backtest::Request {
            strategy,
            id: format!("local-bt-{}", self.backtests.len() + 1),
            symbol,
            months: [3, 12, 36][self.bt_range_index],
            initial_cash,
            slippage,
            position,
            as_of: chrono::Utc::now(),
        };
        self.bt_task = Some(cx.spawn(async move |view, cx| {
            let result = match history.await {
                Ok(Ok(candles)) => request.run(candles),
                Ok(Err(error)) => Err(format!("历史日线加载失败：{error}")),
                Err(_) => Err("历史行情连接已断开".into()),
            };
            let _ = view.update(cx, |this, cx| {
                this.bt_task = None;
                match result {
                    Ok(run) => {
                        this.active_backtest = Some(run.id.clone());
                        this.backtests.insert(0, run);
                        this.report_tab = ReportTab::Summary;
                    }
                    Err(error) => this.bt_error = Some(error),
                }
                cx.notify();
            });
        }));
        Ok(())
    }

    fn open_remote_strategy(
        &mut self,
        strategy: RemoteStrategy,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let doc = ScriptDoc {
            builtin: true,
            remote_uuid: Some(strategy.uuid),
            kind: ScriptKind::Strategy,
            name: strategy.name,
            short_name: String::new(),
            apply_type: ApplyType::MainChart,
            initial_cash: String::new(),
            slippage: String::new(),
            position_size: String::new(),
            description: strategy.remark.unwrap_or_default(),
            code: strategy.script,
        };
        let ix = if let Some(ix) = self
            .docs
            .iter()
            .position(|existing| existing.remote_uuid == doc.remote_uuid)
        {
            self.docs[ix] = doc;
            ix
        } else {
            let ix = self.docs.len();
            self.docs.push(doc);
            ix
        };
        self.select_doc(ix, window, cx);
    }

    fn open_new_alert_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_alert_error = None;
        let view = cx.entity().downgrade();
        let active_name = self.docs[self.active_doc].name.clone();
        let counters_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("00700.HK, 09988.HK")
                .placeholder("输入个股代码，逗号分隔（最多 20 只）")
        });
        let strategy_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(active_name)
                .placeholder("策略名称")
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let error = view
                .upgrade()
                .and_then(|view| view.read(cx).new_alert_error.clone());
            let view = view.clone();
            let strategy_for_save = strategy_input.clone();
            let counters_for_save = counters_input.clone();
            dialog.title("新建提醒草稿").width(px(420.)).child(
                v_flex()
                    .gap_3()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("关联策略 / 指标"),
                            )
                            .child(
                                Input::new(&strategy_input)
                                    .id("quant-alert-strategy")
                                    .small()
                                    .w_full(),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("监控标的池（仅个股，上限 20 只）"),
                            )
                            .child(
                                Input::new(&counters_input)
                                    .id("quant-alert-counters")
                                    .small()
                                    .w_full(),
                            ),
                    )
                    .when_some(error, |body, error| {
                        body.child(div().text_xs().text_color(cx.theme().danger).child(error))
                    })
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("quant-alert-cancel")
                                    .label("取消")
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("quant-alert-ok")
                                    .primary()
                                    .label("保存草稿")
                                    .on_click(move |_, window, cx| {
                                        let strategy_name =
                                            strategy_for_save.read(cx).value().trim().to_owned();
                                        let raw_counters = counters_for_save.read(cx).value();
                                        let created = view
                                            .update(cx, |this, cx| {
                                                if strategy_name.is_empty()
                                                    || !this
                                                        .docs
                                                        .iter()
                                                        .any(|doc| doc.name == strategy_name)
                                                {
                                                    this.new_alert_error =
                                                        Some("找不到该策略或指标".to_owned());
                                                    return false;
                                                }
                                                let counters = match alert_counters(&raw_counters) {
                                                    Ok(counters) => counters,
                                                    Err(error) => {
                                                        this.new_alert_error = Some(error);
                                                        return false;
                                                    }
                                                };
                                                let id = this.next_alert_id;
                                                this.next_alert_id += 1;
                                                this.alerts.insert(
                                                    0,
                                                    SignalAlert {
                                                        id,
                                                        strategy_name,
                                                        counters,
                                                    },
                                                );
                                                this.mode = QuantMode::Alerts;
                                                cx.notify();
                                                true
                                            })
                                            .unwrap_or(false);
                                        if created {
                                            window.close_dialog(cx);
                                        } else {
                                            window.refresh();
                                        }
                                    }),
                            ),
                    ),
            )
        });
    }

    fn check_syntax(code: &str) -> Result<(), &'static str> {
        if code.trim().is_empty() {
            return Err("脚本内容为空");
        }
        let mut braces = 0i32;
        let mut parens = 0i32;
        let mut in_string = false;
        let mut escaped = false;
        for ch in code.chars() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            match ch {
                '"' => in_string = true,
                '{' => braces += 1,
                '}' => {
                    braces -= 1;
                    if braces < 0 {
                        return Err("存在多余的 '}'");
                    }
                }
                '(' => parens += 1,
                ')' => {
                    parens -= 1;
                    if parens < 0 {
                        return Err("存在多余的 ')'");
                    }
                }
                _ => {}
            }
        }
        if in_string {
            return Err("字符串引号未闭合");
        }
        if braces != 0 {
            return Err("大括号 '{' 未闭合");
        }
        if parens != 0 {
            return Err("圆括号 '(' 未闭合");
        }
        Ok(())
    }

    fn render_stage_nav(&self, cx: &Context<Self>) -> impl IntoElement {
        h_flex()
            .flex_shrink_0()
            .justify_between()
            .items_center()
            .px_3()
            .py_1p5()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .when(self.mode == QuantMode::Editor, |row| {
                        row.child(
                            Button::new("quant-toggle-left")
                                .xsmall()
                                .ghost()
                                .icon(if self.left_pane_open {
                                    IconName::PanelLeftClose
                                } else {
                                    IconName::PanelLeftOpen
                                })
                                .tooltip(if self.left_pane_open {
                                    "收起指标/策略列表"
                                } else {
                                    "展开指标/策略列表"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.left_pane_open = !this.left_pane_open;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        h_flex().items_center().gap_1().children(
                            [QuantMode::Editor, QuantMode::Backtest, QuantMode::Alerts]
                                .into_iter()
                                .enumerate()
                                .map(|(ix, mode)| {
                                    Button::new(("quant-stage-mode", ix))
                                        .debug_selector(move || format!("quant-stage-mode-{ix}"))
                                        .xsmall()
                                        .label(mode.label())
                                        .when(self.mode == mode, |b| b.primary())
                                        .when(self.mode != mode, |b| b.ghost())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.mode = mode;
                                            cx.notify();
                                        }))
                                }),
                        ),
                    )
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .when(self.mode == QuantMode::Editor, |bar| {
                        bar.child(
                            Button::new("quant-drawer-api")
                                .xsmall()
                                .when(self.right_drawer == Some(RightDrawerTab::ApiRef), |b| {
                                    b.outline()
                                })
                                .when(self.right_drawer != Some(RightDrawerTab::ApiRef), |b| {
                                    b.ghost()
                                })
                                .icon(IconName::BookOpen)
                                .label("API 参考")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.right_drawer =
                                        if this.right_drawer == Some(RightDrawerTab::ApiRef) {
                                            None
                                        } else {
                                            Some(RightDrawerTab::ApiRef)
                                        };
                                    cx.notify();
                                })),
                        )
                    })
                    .when(self.mode == QuantMode::Backtest, |bar| {
                        bar.child(
                            Button::new("quant-back-editor")
                                .xsmall()
                                .outline()
                                .icon(IconName::ChevronLeft)
                                .label("返回编辑器")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.mode = QuantMode::Editor;
                                    cx.notify();
                                })),
                        )
                    })
                    .when(self.mode == QuantMode::Alerts, |bar| {
                        bar.child(
                            Button::new("quant-alerts-new-top")
                                .xsmall()
                                .primary()
                                .icon(IconName::Plus)
                                .label("新建草稿")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_new_alert_dialog(window, cx);
                                })),
                        )
                    }),
            )
    }

    fn render_left_pane(&self, cx: &Context<Self>) -> impl IntoElement {
        let accent = brand_accent(cx);
        let indicators: Vec<(usize, &ScriptDoc)> = self
            .docs
            .iter()
            .enumerate()
            .filter(|(_, d)| d.kind == ScriptKind::Indicator)
            .collect();
        let quant = self.store.read(cx).quant();
        let remote_strategies = quant
            .strategies
            .value()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let remote_alerts = quant.alerts.value().map(Vec::as_slice).unwrap_or_default();
        let strategies: Vec<(usize, &ScriptDoc)> = self
            .docs
            .iter()
            .enumerate()
            .filter(|(_, d)| d.kind == ScriptKind::Strategy && !d.builtin)
            .collect();

        v_flex()
            .w_64()
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .flex_shrink_0()
                    .justify_between()
                    .items_center()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("指标/策略"),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("quant-new-menu")
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::Plus)
                                    .tooltip("新建指标或策略")
                                    .dropdown_menu(|menu, _, _| {
                                        menu.menu("新建指标", Box::new(NewIndicatorAction))
                                            .menu("新建策略", Box::new(NewStrategyAction))
                                    })
                                    .anchor(Anchor::TopRight),
                            )
                            .child(
                                Button::new("quant-open-templates-left")
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::Ellipsis)
                                    .tooltip("内置指标模板")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.template_picker_open = !this.template_picker_open;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .id("quant-left-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_2()
                    .gap_2p5()
                    .child(
                        // 指标分组
                        v_flex()
                            .gap_1()
                            .child(
                                h_flex()
                                    .id("quant-toggle-ind-group")
                                    .px_1p5()
                                    .py_1()
                                    .justify_between()
                                    .items_center()
                                    .rounded(cx.theme().radius)
                                    .hover(|s| s.bg(cx.theme().list_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.indicators_expanded = !this.indicators_expanded;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!("指标 ({})", indicators.len())),
                                    )
                                    .child(
                                        Icon::new(if self.indicators_expanded {
                                            IconName::ChevronUp
                                        } else {
                                            IconName::ChevronDown
                                        })
                                        .xsmall()
                                        .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                            .when(self.indicators_expanded, |col| {
                                col.children(indicators.into_iter().map(|(ix, doc)| {
                                    let selected = !self.open_tabs.is_empty() && ix == self.active_doc;
                                    h_flex()
                                        .id(("quant-doc-ind", ix))
                                        .w_full()
                                        .px_2()
                                        .py_1p5()
                                        .justify_between()
                                        .items_center()
                                        .gap_1p5()
                                        .rounded(cx.theme().radius)
                                        .when(selected, |row| row.bg(cx.theme().list_active))
                                        .hover(|s| s.bg(cx.theme().list_hover))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.select_doc(ix, window, cx);
                                        }))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(if selected {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .truncate()
                                                .child(doc.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .px_1()
                                                .rounded(px(3.))
                                                .bg(if doc.apply_type.is_overlay() {
                                                    cx.theme().accent
                                                } else {
                                                    cx.theme().secondary
                                                })
                                                .text_xs()
                                                .text_color(if doc.apply_type.is_overlay() {
                                                    accent
                                                } else {
                                                    cx.theme().muted_foreground
                                                })
                                                .child(doc.apply_type.label()),
                                        )
                                }))
                            }),
                    )
                    .child(
                        // 策略分组
                        v_flex()
                            .pt_2()
                            .border_t_1()
                            .border_color(cx.theme().border.opacity(0.6))
                            .gap_1()
                            .child(
                                h_flex()
                                    .id("quant-toggle-strat-group")
                                    .px_1p5()
                                    .py_1()
                                    .justify_between()
                                    .items_center()
                                    .rounded(cx.theme().radius)
                                    .hover(|s| s.bg(cx.theme().list_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.strategies_expanded = !this.strategies_expanded;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!(
                                                "策略 ({})",
                                                strategies.len() + remote_strategies.len()
                                            )),
                                    )
                                    .child(
                                        Icon::new(if self.strategies_expanded {
                                            IconName::ChevronUp
                                        } else {
                                            IconName::ChevronDown
                                        })
                                        .xsmall()
                                        .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                            .when(self.strategies_expanded, |col| {
                                col.when(matches!(quant.strategies, RemoteData::LoginRequired), |col| {
                                    col.child(data_login(cx))
                                })
                                .when(matches!(quant.strategies, RemoteData::Failed), |col| {
                                    col.child(self.remote_error("quant-strategies-retry", "策略加载失败", QuoteStoreEntity::load_quant_strategies, cx))
                                })
                                .when(quant.strategies.is_loading(), |col| {
                                    col.child(data_empty("正在加载策略…", cx))
                                })
                                .when(quant.strategies.value().is_some_and(Vec::is_empty) && strategies.is_empty(), |col| {
                                    col.child(data_empty("暂无策略", cx))
                                })
                                .children(remote_strategies.iter().map(|strategy| {
                                    let selected =
                                        self.docs[self.active_doc].remote_uuid.as_deref()
                                            == Some(&strategy.uuid);
                                    let strategy = strategy.clone();
                                    h_flex()
                                        .id(SharedString::from(strategy.uuid.clone()))
                                        .px_2()
                                        .py_1p5()
                                        .rounded(cx.theme().radius)
                                        .text_xs()
                                        .when(selected, |row| row.bg(cx.theme().list_active))
                                        .hover(|row| row.bg(cx.theme().list_hover))
                                        .child(div().truncate().child(strategy.name.clone()))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_remote_strategy(strategy.clone(), window, cx);
                                        }))
                                }))
                                .children(
                                    strategies.into_iter().map(|(ix, doc)| {
                                        let selected = !self.open_tabs.is_empty() && ix == self.active_doc;
                                        h_flex()
                                            .id(("quant-doc-strat", ix))
                                            .w_full()
                                            .px_2()
                                            .py_1p5()
                                            .justify_between()
                                            .items_center()
                                            .gap_1p5()
                                            .rounded(cx.theme().radius)
                                            .when(selected, |row| row.bg(cx.theme().list_active))
                                            .hover(|s| s.bg(cx.theme().list_hover))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.select_doc(ix, window, cx);
                                            }))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(if selected {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::NORMAL
                                                    })
                                                    .truncate()
                                                    .child(doc.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px_1()
                                                    .rounded(px(3.))
                                                    .bg(cx.theme().secondary)
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("低频"),
                                            )
                                    }),
                                )
                            }),
                    )
                    .child(
                        // 信号预警快捷区（点击总览直达信号提醒模式）
                        v_flex()
                            .pt_2()
                            .border_t_1()
                            .border_color(cx.theme().border.opacity(0.6))
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .px_1p5()
                                    .justify_between()
                                    .items_center()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                Icon::new(IconName::Bell)
                                                    .xsmall()
                                                    .text_color(cx.theme().muted_foreground),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child("信号预警"),
                                            ),
                                    )
                                    .child(
                                        Button::new("quant-goto-alerts")
                                            .xsmall()
                                            .ghost()
                                            .label("总览 ›")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.mode = QuantMode::Alerts;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .children(remote_alerts.iter().take(3).map(|alert| {
                                Button::new(SharedString::from(alert.uuid.clone()))
                                    .xsmall()
                                    .ghost()
                                    .label(remote_alert_name(alert, remote_strategies).to_owned())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.mode = QuantMode::Alerts;
                                        cx.notify();
                                    }))
                            }))
                            .when(matches!(quant.alerts, RemoteData::Failed), |col| {
                                col.child(self.remote_error("quant-alerts-side-retry", "信号提醒加载失败", QuoteStoreEntity::load_quant_alerts, cx))
                            })
                            .child(
                                Button::new("quant-new-alert-left")
                                    .xsmall()
                                    .outline()
                                    .w_full()
                                    .label("新建提醒草稿")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_new_alert_dialog(window, cx);
                                    })),
                            ),
                    ),
            )
    }

    fn render_template_picker(&self, cx: &Context<Self>) -> impl IntoElement {
        let query = self
            .template_search
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        let filtered: Vec<&BuiltinTemplate> = BUILTIN_TEMPLATES
            .iter()
            .filter(|tpl| {
                query.is_empty()
                    || tpl.name.to_ascii_lowercase().contains(&query)
                    || tpl.short_name.to_ascii_lowercase().contains(&query)
            })
            .collect();

        v_flex()
            .absolute()
            .top_2()
            .right_3()
            .w_64()
            .max_h(px(360.))
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .shadow_md()
            .p_2()
            .gap_1p5()
            .child(
                Input::new(&self.template_search)
                    .id("quant-tpl-search")
                    .small()
                    .w_full(),
            )
            .child(
                div()
                    .px_1p5()
                    .pt_0p5()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("趋势指标"),
            )
            .child(
                v_flex()
                    .id("quant-tpl-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .gap_0p5()
                    .children(filtered.into_iter().enumerate().map(|(ix, tpl)| {
                        h_flex()
                            .id(("quant-tpl-row", ix))
                            .w_full()
                            .px_2()
                            .py_1()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .rounded(cx.theme().radius)
                            .hover(|s| s.bg(cx.theme().secondary.opacity(0.7)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_template(tpl, window, cx);
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(tpl.name),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px_1()
                                    .rounded(px(3.))
                                    .bg(cx.theme().secondary)
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(tpl.apply_type.label()),
                            )
                    })),
            )
    }

    fn render_right_drawer(
        &self,
        tab: RightDrawerTab,
        syntax_result: Result<(), &'static str>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let mono = cx.theme().mono_font_family.clone();
        let accent = brand_accent(cx);
        v_flex()
            .w_64()
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .flex_shrink_0()
                    .justify_between()
                    .items_center()
                    .px_2p5()
                    .py_1p5()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("quant-drw-api")
                                    .xsmall()
                                    .label("API 参考")
                                    .when(tab == RightDrawerTab::ApiRef, |b| b.primary())
                                    .when(tab != RightDrawerTab::ApiRef, |b| b.ghost())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.right_drawer = Some(RightDrawerTab::ApiRef);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("quant-drw-diag")
                                    .xsmall()
                                    .label("编译诊断")
                                    .when(tab == RightDrawerTab::Diagnostics, |b| b.primary())
                                    .when(tab != RightDrawerTab::Diagnostics, |b| b.ghost())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.right_drawer = Some(RightDrawerTab::Diagnostics);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        Button::new("quant-drw-close")
                            .xsmall()
                            .ghost()
                            .icon(IconName::Close)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.right_drawer = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                v_flex()
                    .id("quant-drawer-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_2p5()
                    .gap_2()
                    .when(tab == RightDrawerTab::ApiRef, |col| {
                        col.children(API_REFERENCES.iter().map(|(sig, desc)| {
                            v_flex()
                                .p_2()
                                .gap_0p5()
                                .rounded(cx.theme().radius)
                                .bg(cx.theme().secondary.opacity(0.3))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(mono.clone())
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(accent)
                                        .child(*sig),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(*desc),
                                )
                        }))
                    })
                    .when(tab == RightDrawerTab::Diagnostics, |col| {
                        col.child(match syntax_result {
                            Ok(()) => h_flex()
                                .p_2p5()
                                .gap_1p5()
                                .items_center()
                                .rounded(cx.theme().radius)
                                .bg(cx.theme().success.opacity(0.12))
                                .text_xs()
                                .text_color(cx.theme().success)
                                .child(Icon::new(IconName::CircleCheck).xsmall())
                                .child("未发现语法或括号匹配错误"),
                            Err(err) => h_flex()
                                .p_2p5()
                                .gap_1p5()
                                .items_center()
                                .rounded(cx.theme().radius)
                                .bg(cx.theme().danger.opacity(0.12))
                                .text_xs()
                                .text_color(cx.theme().danger)
                                .child(Icon::new(IconName::CircleAlert).xsmall())
                                .child(err),
                        })
                    }),
            )
    }

    fn render_settings_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        let is_strategy = self
            .docs
            .get(self.active_doc)
            .is_some_and(|d| d.kind == ScriptKind::Strategy);

        let builtin = self.docs[self.active_doc].builtin;

        v_flex()
            .flex_shrink_0()
            .border_t_1()
            .border_color(cx.theme().border)
            .px_4()
            .py_2p5()
            .gap_2p5()
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if is_strategy {
                        "策略设置"
                    } else {
                        "指标设置"
                    }),
            )
            .when(!is_strategy, |panel| {
                panel
                    .child(
                        div()
                            .w_full()
                            .grid()
                            .grid_cols(2)
                            .gap_3()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("名称"),
                                    )
                                    .child(
                                        Input::new(&self.name_input)
                                            .id("quant-ind-name")
                                            .disabled(builtin)
                                            .small()
                                            .w_full(),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("指标缩写"),
                                    )
                                    .child(
                                        Input::new(&self.short_input)
                                            .id("quant-ind-short")
                                            .small()
                                            .disabled(true)
                                            .w_full(),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("保存后不可修改"),
                                    ),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("应用类型"),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Select::new(&self.apply_select)
                                            .id("quant-apply-type")
                                            .disabled(builtin)
                                            .small()
                                            .w_48(),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("调整立即在图表生效"),
                                    ),
                            ),
                    )
            })
            .when(is_strategy, |panel| {
                panel.child(
                    div()
                        .w_full()
                        .grid()
                        .grid_cols(4)
                        .gap_2p5()
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("策略名称"),
                                )
                                .child(
                                    Input::new(&self.name_input)
                                        .id("quant-strat-name")
                                        .disabled(builtin)
                                        .small()
                                        .w_full(),
                                ),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("初始资金"),
                                )
                                .child(
                                    Input::new(&self.cash_input)
                                        .id("quant-strat-cash")
                                        .disabled(builtin)
                                        .small()
                                        .w_full(),
                                ),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("滑点 (%)"),
                                )
                                .child(
                                    Input::new(&self.slippage_input)
                                        .id("quant-strat-slip")
                                        .disabled(builtin)
                                        .small()
                                        .w_full(),
                                ),
                        )
                        .when(builtin, |row| row.child(
                            v_flex()
                                .gap_1()
                                .child(div().text_xs().text_color(cx.theme().muted_foreground).child("单次仓位 (%)"))
                                .child(Input::new(&self.position_input).id("quant-strat-pos").disabled(true).small().w_full()),
                        )),
                )
                .when(!builtin, |section| section.child(
                    div().text_xs().text_color(cx.theme().muted_foreground)
                        .child("本地回测仓位取自脚本中的 position_pct。"),
                ))
            })
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("描述"),
                    )
                    .child(
                        Input::new(&self.desc_input)
                            .id("quant-ind-desc")
                            .disabled(builtin)
                            .small()
                            .w_full(),
                    ),
            )
            .child(if is_strategy {
                Button::new("quant-run-bt-btn")
                    .small()
                    .primary()
                    .w_full()
                    .label("配置历史回测")
                    .tooltip("本地回测支持双均线交叉策略脚本")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.mode = QuantMode::Backtest;
                        this.bt_error = None;
                        this.store.update(cx, QuoteStoreEntity::load_quant_backtests);
                        cx.notify();
                    }))
            } else {
                Button::new("quant-preview-btn")
                    .small()
                    .primary()
                    .w_full()
                    .label("预览")
                    .disabled(true)
                    .tooltip("预览开发中")
            })
    }

    fn render_editor_start(&self, cx: &Context<Self>) -> impl IntoElement {
        h_flex()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .when(self.left_pane_open, |row| row.child(self.render_left_pane(cx)))
            .child(
                v_flex()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex().flex_shrink_0().px_3().py_2().border_b_1()
                            .border_color(cx.theme().border)
                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child("指标／策略编写")),
                    )
                    .child(
                        v_flex().id("quant-editor-start").flex_1().min_h_0().overflow_y_scrollbar()
                            .p_4().gap_4()
                            .child(h_flex().gap_2()
                                .child(Button::new("quant-start-new").small().outline()
                                    .label("新建指标或策略…")
                                    .dropdown_menu(|menu, _, _| {
                                        menu.menu("新建指标", Box::new(NewIndicatorAction))
                                            .menu("新建策略", Box::new(NewStrategyAction))
                                    })))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("指标模板"))
                            .children(BUILTIN_TEMPLATES[..4].chunks(2).map(|templates| {
                                h_flex().gap_2().children(templates.iter().map(|template| {
                                    let id = format!("quant-start-template-{}", template.short_name);
                                    div().flex_1().min_w_0()
                                        .debug_selector({ let id = id.clone(); move || id.clone() })
                                        .child(Button::new(SharedString::from(id)).w_full().outline()
                                            .label(template.name)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_template(template, window, cx);
                                            })))
                                }))
                            })),
                    )
                    .when(self.template_picker_open, |panel| panel.child(self.render_template_picker(cx))),
            )
    }

    fn render_editor_mode(&self, cx: &Context<Self>) -> impl IntoElement {
        let active_doc = self.docs.get(self.active_doc);
        let builtin = active_doc.is_some_and(|doc| doc.builtin);
        let active_name = active_doc
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "未命名脚本".to_owned());
        let active_kind = active_doc.map(|d| d.kind).unwrap_or(ScriptKind::Indicator);
        let active_code = self.code_editor.read(cx).value().to_string();
        let syntax_result = Self::check_syntax(&active_code);
        let cursor = self.code_editor.read(cx).cursor_position();
        let line_no = cursor.line + 1;
        let col_no = cursor.character + 1;
        let accent = brand_accent(cx);
        let mono = cx.theme().mono_font_family.clone();

        h_flex()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .when(self.left_pane_open, |row| {
                row.child(self.render_left_pane(cx))
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        // 编辑器页签与右侧工具图标栏
                        h_flex()
                            .flex_shrink_0()
                            .px_3()
                            .py_1()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().secondary.opacity(0.2))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .overflow_hidden()
                                    .children(self.open_tabs.iter().copied().map(|doc_ix| {
                                        let selected = doc_ix == self.active_doc;
                                        let tab_name = self
                                            .docs
                                            .get(doc_ix)
                                            .map(|d| d.name.clone())
                                            .unwrap_or_default();
                                        h_flex()
                                            .id(("quant-tab", doc_ix))
                                            .px_2()
                                            .py_0p5()
                                            .gap_1p5()
                                            .items_center()
                                            .rounded(cx.theme().radius)
                                            .when(selected, |tab| {
                                                tab.bg(cx.theme().background)
                                                    .border_1()
                                                    .border_color(cx.theme().border)
                                            })
                                            .when(!selected, |tab| {
                                                tab.hover(|style| style.bg(cx.theme().list_hover))
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.select_doc(doc_ix, window, cx);
                                            }))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(if selected {
                                                        FontWeight::MEDIUM
                                                    } else {
                                                        FontWeight::NORMAL
                                                    })
                                                    .child(tab_name),
                                            )
                                            .child(
                                                div()
                                                    .debug_selector(|| "quant-tab-close".into())
                                                    .child(Button::new(("quant-tab-close", doc_ix))
                                                        .xsmall()
                                                        .ghost()
                                                        .icon(IconName::Close)
                                                        .accessibility_label("关闭脚本标签")
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                cx.stop_propagation();
                                                                this.close_tab(doc_ix, window, cx);
                                                            },
                                                        ))),
                                            )
                                    }))
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded(cx.theme().radius)
                                            .bg(cx.theme().secondary)
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!(
                                                "{active_name} · {}{}",
                                                active_kind.label(),
                                                if active_doc
                                                    .is_some_and(|doc| doc.remote_uuid.is_some())
                                                {
                                                    " · 远端只读"
                                                } else if builtin {
                                                    " · 内置只读"
                                                } else {
                                                    ""
                                                },
                                            )),
                                    )
                                    .when_some(self.status_feedback.clone(), |bar, msg| {
                                        bar.child(div().text_xs().text_color(accent).child(msg))
                                    }),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        Button::new("quant-save")
                                            .xsmall()
                                            .ghost()
                                            .icon(IconName::FileText)
                                            .tooltip("保存脚本")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let result = match &this.scripts_path {
                                                    Ok(path) => save_scripts(path, &this.docs),
                                                    Err(error) => Err(anyhow::anyhow!("{error}")),
                                                };
                                                this.status_feedback = Some(match result {
                                                    Ok(()) => "已保存".to_owned(),
                                                    Err(error) => format!("保存失败: {error}"),
                                                });
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("quant-templates-btn")
                                            .xsmall()
                                            .when(self.template_picker_open, |b| b.outline())
                                            .when(!self.template_picker_open, |b| b.ghost())
                                            .icon(IconName::LayoutDashboard)
                                            .tooltip("内置趋势指标模板")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.template_picker_open =
                                                    !this.template_picker_open;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("quant-help")
                                            .xsmall()
                                            .ghost()
                                            .icon(IconName::Info)
                                            .tooltip("查看 Navi Stream API 参考")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.right_drawer = Some(RightDrawerTab::ApiRef);
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .child(
                                Editor::new(&self.code_editor)
                                    .disabled(builtin)
                                    .appearance(false)
                                    .bordered(false)
                                    .h_full(),
                            )
                            .when(self.template_picker_open, |container| {
                                container.child(self.render_template_picker(cx))
                            }),
                    )
                    .when(self.settings_expanded, |col| {
                        col.child(self.render_settings_panel(cx))
                    })
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .justify_between()
                            .items_center()
                            .px_3()
                            .py_1()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().secondary.opacity(0.25))
                            .child(
                                h_flex()
                                    .id("quant-status-diag")
                                    .items_center()
                                    .gap_1()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.right_drawer = Some(RightDrawerTab::Diagnostics);
                                        cx.notify();
                                    }))
                                    .child(match syntax_result {
                                        Ok(()) => h_flex()
                                            .items_center()
                                            .gap_1()
                                            .text_xs()
                                            .text_color(accent)
                                            .child(Icon::new(IconName::CircleCheck).xsmall())
                                            .child("无语法错误"),
                                        Err(err) => h_flex()
                                            .items_center()
                                            .gap_1()
                                            .text_xs()
                                            .text_color(cx.theme().danger)
                                            .child(Icon::new(IconName::CircleAlert).xsmall())
                                            .child(err),
                                    }),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_3()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Navi Stream")
                                    .child(
                                        div()
                                            .font_family(mono)
                                            .child(format!("行 {line_no}, 列 {col_no}")),
                                    )
                                    .child(
                                        Button::new("quant-toggle-settings")
                                            .xsmall()
                                            .ghost()
                                            .icon(if self.settings_expanded {
                                                IconName::ChevronDown
                                            } else {
                                                IconName::ChevronUp
                                            })
                                            .tooltip(if self.settings_expanded {
                                                "收起设置面板"
                                            } else {
                                                "展开设置面板"
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.settings_expanded = !this.settings_expanded;
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    ),
            )
            .when_some(self.right_drawer, |row, tab| {
                row.child(self.render_right_drawer(tab, syntax_result, cx))
            })
    }

    fn render_backtest_mode(&self, cx: &Context<Self>) -> impl IntoElement {
        let accent = brand_accent(cx);
        let mono = cx.theme().mono_font_family.clone();
        let backtests = &self.store.read(cx).quant().backtests;
        let local = self.backtests.iter();
        let remote = backtests.value().map(Vec::as_slice).unwrap_or_default();
        let selected_id = self
            .active_backtest
            .as_deref()
            .filter(|id| {
                local.clone().any(|run| run.id == *id)
                    || remote.iter().any(|run| run.backtest_uuid == *id)
            })
            .or_else(|| local.clone().next().map(|run| run.id.as_str()))
            .or_else(|| remote.first().map(|run| run.backtest_uuid.as_str()));
        let active_run = local
            .clone()
            .find(|run| selected_id == Some(run.id.as_str()));
        let active_remote = remote
            .iter()
            .find(|run| selected_id == Some(run.backtest_uuid.as_str()));
        let history = local
            .map(|run| BacktestHistoryRow {
                id: &run.id,
                name: &run.strategy_name,
                symbol: run.symbol.clone(),
                created: run.created_at.clone(),
                local: true,
            })
            .chain(remote.iter().map(|run| BacktestHistoryRow {
                id: &run.backtest_uuid,
                name: &run.strategy_name,
                symbol: run.symbol(),
                created: date_label(run.created_at.as_ref(), "%m/%d %H:%M"),
                local: false,
            }));
        let range_labels = ["近 3 个月", "近 1 年", "近 3 年"];

        h_flex()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .child(
                // 左侧：回测配置 + 历史回测列表
                v_flex()
                    .w_72()
                    .h_full()
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(cx.theme().border)
                    .child(
                        v_flex()
                            .flex_shrink_0()
                            .p_3()
                            .gap_2()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().secondary.opacity(0.14))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("回测配置"),
                            )
                            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                                self.current_backtest_script().map_or_else(
                                    || backtest::MovingAverageCross::default().label(),
                                    |doc| match backtest::MovingAverageCross::parse(&doc.code) {
                                        Ok(strategy) if !doc.builtin => format!("{} · 脚本仓位 {}%", strategy.label(), strategy.position_percent),
                                        Ok(strategy) => strategy.label(),
                                        Err(_) => doc.name.clone(),
                                    },
                                ),
                            ))
                            .child(
                                Input::new(&self.bt_symbol_input)
                                    .id("quant-bt-symbol")
                                    .small()
                                    .w_full(),
                            )
                            .child(h_flex().gap_1().children(
                                range_labels.into_iter().enumerate().map(|(ix, label)| {
                                    Button::new(("quant-bt-range", ix))
                                        .xsmall()
                                        .label(label)
                                        .when(self.bt_range_index == ix, |b| b.primary())
                                        .when(self.bt_range_index != ix, |b| b.outline())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.bt_range_index = ix;
                                            cx.notify();
                                        }))
                                }),
                            ))
                            .child(
                                Button::new("quant-bt-start")
                                    .small()
                                    .primary()
                                    .w_full()
                                    .label(if self.bt_task.is_some() { "正在加载历史日线…" } else { "运行双均线回测" })
                                    .disabled(self.bt_task.is_some())
                                    .debug_selector(|| "quant-bt-start".into())
                                    .on_click(cx.listener(|this, _, _, cx| this.start_backtest(cx))),
                            )
                            .when_some(self.bt_error.clone(), |panel, error| {
                                panel.child(div().debug_selector(|| "quant-bt-error".into())
                                    .text_xs().text_color(cx.theme().danger).child(error))
                            }),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .justify_between()
                            .items_center()
                            .px_3()
                            .py_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("历史回测"),
                            ),
                    )
                    .child(
                        v_flex()
                            .id("quant-bt-history")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .px_2()
                            .pb_2()
                            .gap_1p5()
                            .when(matches!(backtests, RemoteData::LoginRequired), |col| {
                                col.child(data_login(cx))
                            })
                            .when(matches!(backtests, RemoteData::Failed), |col| {
                                col.child(self.remote_error("quant-backtests-retry", "远端回测加载失败", QuoteStoreEntity::load_quant_backtests, cx))
                            })
                            .when(backtests.is_loading(), |col| {
                                col.child(data_empty("正在加载回测…", cx))
                            })
                            .when(backtests.value().is_some_and(Vec::is_empty) && selected_id.is_none(), |col| {
                                col.child(data_empty("暂无回测", cx))
                            })
                            .children(history.map(|run| {
                                let selected = selected_id == Some(run.id);
                                let id = run.id.to_owned();
                                v_flex()
                                    .id(SharedString::from(format!("quant-bt-item-{}", run.id)))
                                    .p_2p5()
                                    .gap_1()
                                    .rounded(cx.theme().radius)
                                    .border_1()
                                    .border_color(if selected {
                                        cx.theme().list_active_border
                                    } else {
                                        cx.theme().border
                                    })
                                    .when(selected, |c| c.bg(cx.theme().list_active))
                                    .hover(|s| s.bg(cx.theme().list_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.active_backtest = Some(id.clone());
                                        cx.notify();
                                    }))
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .truncate()
                                                    .child(run.name.to_owned()),
                                            )
                                            .when(run.local, |header| {
                                                let color = accent;
                                                header.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .px_1p5()
                                                        .py_0p5()
                                                        .rounded(px(3.))
                                                        .bg(color.opacity(0.14))
                                                        .text_xs()
                                                        .text_color(color)
                                                        .child("历史日线"),
                                                )
                                            }),
                                    )
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(
                                                div()
                                                    .font_family(mono.clone())
                                                    .child(run.symbol.clone()),
                                            )
                                            .child(run.created),
                                    )
                            })),
                    ),
            )
            .child(
                // 右侧：回测报告（摘要 / 绩效指标 / 交易明细 / 策略信息）
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .when_some(active_remote, |panel, run| panel.child(remote_backtest_summary(run, cx)))
                    .when_some(active_run, |panel, run| {
                        let ratio = |value: Option<f64>| value.map_or_else(|| "—".into(), |v| format!("{v:.2}"));
                        let win_rate = if run.trade_count > 0 {
                            let rate = f64::from(run.win_count) / f64::from(run.trade_count) * 100.;
                            format!("{rate:.1}%")
                        } else {
                            "—".into()
                        };
                        let sym = run.symbol.as_str();
                        let ret_color = change_color(run.strategy_return / 100.0, sym, cx);
                        let ann_color = change_color(run.annualized_return / 100.0, sym, cx);
                        let dd_color = change_color(run.max_drawdown / 100.0, sym, cx);

                        panel
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .justify_between()
                                    .items_center()
                                    .px_4()
                                    .py_2()
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(format!(
                                                        "{} · {}",
                                                        run.strategy_name, run.symbol
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_family(mono.clone())
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(run.range_label.clone()),
                                            )
                                            .child(div().text_xs().text_color(accent).child("历史日线")),
                                    )
                                    .child(div().debug_selector(|| "quant-bt-assumptions".into())
                                        .text_xs().text_color(cx.theme().muted_foreground).child(run.assumptions.clone()))
                                    .child(h_flex().gap_1().children(
                                        [
                                            ReportTab::Summary,
                                            ReportTab::Performance,
                                            ReportTab::Trades,
                                            ReportTab::Info,
                                        ]
                                        .into_iter()
                                        .enumerate()
                                        .map(|(ix, tab)| {
                                            Button::new(("quant-rep-tab", ix))
                                                .xsmall()
                                                .label(tab.label())
                                                .when(self.report_tab == tab, |b| b.primary())
                                                .when(self.report_tab != tab, |b| b.ghost())
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.report_tab = tab;
                                                    cx.notify();
                                                }))
                                        }),
                                    )),
                            )
                            .child(
                                v_flex()
                                    .id("quant-bt-report-body")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scrollbar()
                                    .p_4()
                                    .gap_4()
                                    .when(
                                        self.report_tab == ReportTab::Summary,
                                        |body| {
                                            let kpis = [
                                                (
                                                    "策略收益率",
                                                    format!("{:+.2}%", run.strategy_return),
                                                    ret_color,
                                                ),
                                                (
                                                    "年化收益",
                                                    format!("{:+.2}%", run.annualized_return),
                                                    ann_color,
                                                ),
                                                (
                                                    "最大回撤",
                                                    format!("{:.2}%", run.max_drawdown),
                                                    dd_color,
                                                ),
                                                (
                                                    "夏普比率",
                                                    ratio(run.sharpe_ratio),
                                                    cx.theme().foreground,
                                                ),
                                            ];
                                            let segment_size = run.daily_pnl.len().div_ceil(40).max(1);
                                            let segment_returns = run.daily_pnl.chunks(segment_size).map(|days| {
                                                (days.iter().fold(1., |equity, change| equity * (1. + change / 100.)) - 1.) * 100.
                                            }).collect::<Vec<_>>();
                                            let max_abs = segment_returns.iter().fold(0.01_f64, |acc, v| acc.max(v.abs()));
                                            body.child(
                                                div().grid().grid_cols(4).gap_3().children(
                                                    kpis.into_iter().map(|(label, val, color)| {
                                                        v_flex()
                                                            .p_3()
                                                            .gap_1()
                                                            .rounded(cx.theme().radius)
                                                            .border_1()
                                                            .border_color(cx.theme().border)
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(
                                                                        cx.theme().muted_foreground,
                                                                    )
                                                                    .child(label),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_lg()
                                                                    .font_family(mono.clone())
                                                                    .font_weight(FontWeight::BOLD)
                                                                    .text_color(color)
                                                                    .child(val),
                                                            )
                                                    }),
                                                ),
                                            )
                                            .child(
                                                // 每日盈亏分布条形图
                                                v_flex()
                                                    .p_3()
                                                    .gap_2()
                                                    .rounded(cx.theme().radius)
                                                    .border_1()
                                                    .border_color(cx.theme().border)
                                                    .child(
                                                        h_flex()
                                                            .justify_between()
                                                            .items_center()
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .font_weight(
                                                                        FontWeight::SEMIBOLD,
                                                                    )
                                                                    .child(if segment_size == 1 { "每日收益率" } else { "分段收益率" }),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .font_family(mono.clone())
                                                                    .text_color(
                                                                        cx.theme().muted_foreground,
                                                                    )
                                                                    .child(format!(
                                                                        "超额收益 {:+.2}%",
                                                                        run.excess_return
                                                                    )),
                                                            ),
                                                    )
                                                    .child(
                                                        h_flex()
                                                            .w_full()
                                                            .h_24()
                                                            .gap_x_0p5()
                                                            .children(segment_returns.into_iter().map(|value| {
                                                                let height = relative((value.abs() / max_abs) as f32);
                                                                let color = change_color(value / 100., sym, cx);
                                                                v_flex().flex_1().h_full()
                                                                    .child(v_flex().h(relative(0.5)).justify_end().border_b_1()
                                                                        .border_color(cx.theme().border)
                                                                        .when(value > 0., |half| half.child(div().h(height).bg(color))))
                                                                    .child(div().h(relative(0.5))
                                                                        .when(value < 0., |half| half.child(div().h(height).bg(color))))
                                                            })),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .grid()
                                                    .grid_cols(3)
                                                    .gap_2p5()
                                                    .children(
                                                        [
                                                            (
                                                                "基准收益",
                                                                format!(
                                                                    "{:+.2}%",
                                                                    run.benchmark_return
                                                                ),
                                                            ),
                                                            (
                                                                "超额收益",
                                                                format!(
                                                                    "{:+.2}%",
                                                                    run.excess_return
                                                                ),
                                                            ),
                                                            (
                                                                "交易数 / 胜数",
                                                                format!(
                                                                    "{} / {}",
                                                                    run.trade_count, run.win_count
                                                                ),
                                                            ),
                                                            ("胜率", win_rate.clone()),
                                                            (
                                                                "盈亏比",
                                                                ratio(run.profit_loss_ratio),
                                                            ),
                                                            (
                                                                "索提诺比率",
                                                                ratio(run.sortino_ratio),
                                                            ),
                                                        ]
                                                        .into_iter()
                                                        .map(|(k, v)| {
                                                            h_flex()
                                                                .px_3()
                                                                .py_2()
                                                                .justify_between()
                                                                .rounded(cx.theme().radius)
                                                                .bg(cx.theme().secondary.opacity(0.3))
                                                                .text_xs()
                                                                .child(
                                                                    div()
                                                                        .text_color(
                                                                            cx.theme()
                                                                                .muted_foreground,
                                                                        )
                                                                        .child(k),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .font_family(mono.clone())
                                                                        .font_weight(
                                                                            FontWeight::MEDIUM,
                                                                        )
                                                                        .child(v),
                                                                )
                                                        }),
                                                    ),
                                            )
                                        },
                                    )
                                    .when(
                                        self.report_tab == ReportTab::Performance,
                                        |body| {
                                            let perf_rows = [
                                                (
                                                    "策略收益率",
                                                    format!("{:+.2}%", run.strategy_return),
                                                ),
                                                (
                                                    "年化收益率",
                                                    format!("{:+.2}%", run.annualized_return),
                                                ),
                                                (
                                                    "基准收益率",
                                                    format!("{:+.2}%", run.benchmark_return),
                                                ),
                                                (
                                                    "超额收益率",
                                                    format!("{:+.2}%", run.excess_return),
                                                ),
                                                ("最大回撤", format!("{:.2}%", run.max_drawdown)),
                                                ("总交易次数", format!("{}", run.trade_count)),
                                                ("盈利次数", format!("{}", run.win_count)),
                                                ("胜率", win_rate.clone()),
                                                ("盈亏比", ratio(run.profit_loss_ratio)),
                                                ("夏普比率", ratio(run.sharpe_ratio)),
                                                ("索提诺比率", ratio(run.sortino_ratio)),
                                            ];
                                            body.child(
                                                v_flex()
                                                    .rounded(cx.theme().radius)
                                                    .border_1()
                                                    .border_color(cx.theme().border)
                                                    .children(perf_rows.into_iter().map(
                                                        |(label, val)| {
                                                            h_flex()
                                                                .px_3()
                                                                .py_2()
                                                                .justify_between()
                                                                .border_b_1()
                                                                .border_color(
                                                                    cx.theme().border.opacity(0.45),
                                                                )
                                                                .text_xs()
                                                                .child(
                                                                    div()
                                                                        .text_color(
                                                                            cx.theme()
                                                                                .muted_foreground,
                                                                        )
                                                                        .child(label),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .font_family(mono.clone())
                                                                        .font_weight(
                                                                            FontWeight::MEDIUM,
                                                                        )
                                                                        .child(val),
                                                                )
                                                        },
                                                    )),
                                            )
                                        },
                                    )
                                    .when(
                                        self.report_tab == ReportTab::Trades,
                                        |body| {
                                            body.child(
                                                v_flex()
                                                    .rounded(cx.theme().radius)
                                                    .border_1()
                                                    .border_color(cx.theme().border)
                                                    .child(
                                                        h_flex()
                                                            .px_3()
                                                            .py_1p5()
                                                            .gap_2()
                                                            .bg(cx.theme().secondary.opacity(0.35))
                                                            .border_b_1()
                                                            .border_color(cx.theme().border)
                                                            .text_xs()
                                                            .text_color(cx.theme().muted_foreground)
                                                            .child(div().w_32().child("时间"))
                                                            .child(div().w_24().child("代码"))
                                                            .child(div().w_16().child("方向"))
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .text_right()
                                                                    .child("价格"),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .text_right()
                                                                    .child("数量"),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .text_right()
                                                                    .child("成交额"),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .text_right()
                                                                    .child("盈亏"),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .text_right()
                                                                    .child("手续费"),
                                                            ),
                                                    )
                                                    .children(run.trades.iter().map(|t| {
                                                        let turnover = t.price * t.qty as f64;
                                                        let dir_color = change_color(
                                                            if t.direction.is_bullish() {
                                                                0.01
                                                            } else {
                                                                -0.01
                                                            },
                                                            &t.symbol,
                                                            cx,
                                                        );
                                                        let pnl_color =
                                                            change_color(t.pnl.unwrap_or(0.), &t.symbol, cx);
                                                        h_flex()
                                                            .px_3()
                                                            .py_1p5()
                                                            .gap_2()
                                                            .items_center()
                                                            .border_b_1()
                                                            .border_color(
                                                                cx.theme().border.opacity(0.4),
                                                            )
                                                            .text_xs()
                                                            .child(
                                                                div()
                                                                    .w_32()
                                                                    .font_family(mono.clone())
                                                                    .text_color(
                                                                        cx.theme().muted_foreground,
                                                                    )
                                                                    .child(t.time.clone()),
                                                            )
                                                            .child(
                                                                div()
                                                                    .w_24()
                                                                    .font_family(mono.clone())
                                                                    .child(t.symbol.clone()),
                                                            )
                                                            .child(
                                                                div()
                                                                    .w_16()
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(dir_color)
                                                                    .child(t.direction.label()),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .text_right()
                                                                    .font_family(mono.clone())
                                                                    .child(format!(
                                                                        "{:.2}",
                                                                        t.price
                                                                    )),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .text_right()
                                                                    .font_family(mono.clone())
                                                                    .child(format!("{}", t.qty)),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .text_right()
                                                                    .font_family(mono.clone())
                                                                    .child(format!(
                                                                        "{:.2}",
                                                                        turnover
                                                                    )),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .text_right()
                                                                    .font_family(mono.clone())
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(pnl_color)
                                                                    .child(t.pnl.map_or_else(|| "—".into(), |pnl| format!("{pnl:+.2}"))),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .text_right()
                                                                    .font_family(mono.clone())
                                                                    .text_color(
                                                                        cx.theme().muted_foreground,
                                                                    )
                                                                    .child("未计入"),
                                                            )
                                                    })),
                                            )
                                        },
                                    )
                                    .when(self.report_tab == ReportTab::Info, |body| {
                                        let info_rows = [
                                            ("回测 ID", run.id.clone()),
                                            ("策略名称", run.strategy_name.clone()),
                                            ("回测标的", run.symbol.clone()),
                                            ("回测区间", run.range_label.clone()),
                                            ("运行状态", "历史日线".to_owned()),
                                            ("创建时间", run.created_at.clone()),
                                        ];
                                        body.child(
                                            v_flex()
                                                .rounded(cx.theme().radius)
                                                .border_1()
                                                .border_color(cx.theme().border)
                                                .children(info_rows.into_iter().map(|(k, v)| {
                                                    h_flex()
                                                        .px_3()
                                                        .py_2()
                                                        .justify_between()
                                                        .border_b_1()
                                                        .border_color(
                                                            cx.theme().border.opacity(0.45),
                                                        )
                                                        .text_xs()
                                                        .child(
                                                            div()
                                                                .text_color(
                                                                    cx.theme().muted_foreground,
                                                                )
                                                                .child(k),
                                                        )
                                                        .child(
                                                            div()
                                                                .font_family(mono.clone())
                                                                .child(v),
                                                        )
                                                })),
                                        )
                                    }),
                            )
                    }),
            )
    }

    fn render_remote_alerts(&self, alerts: &[RemoteAlert], cx: &Context<Self>) -> impl IntoElement {
        let strategies = self
            .store
            .read(cx)
            .quant()
            .strategies
            .value()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let visible: Vec<_> = alerts
            .iter()
            .filter(|alert| match self.alert_filter {
                AlertFilter::All => true,
                AlertFilter::Enabled => alert.enabled(),
                AlertFilter::Disabled => !alert.enabled(),
            })
            .collect();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .px_4()
                    .py_2()
                    .justify_between()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex().gap_1().children(
                            [
                                AlertFilter::All,
                                AlertFilter::Enabled,
                                AlertFilter::Disabled,
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(ix, filter)| {
                                Button::new(("quant-remote-filter", ix))
                                    .xsmall()
                                    .label(filter.label())
                                    .when(self.alert_filter == filter, |button| button.primary())
                                    .when(self.alert_filter != filter, |button| button.ghost())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.alert_filter = filter;
                                        cx.notify();
                                    }))
                            }),
                        ),
                    )
                    .child(
                        Button::new("quant-remote-alert-refresh")
                            .xsmall()
                            .ghost()
                            .icon(IconName::RefreshCw)
                            .label("刷新")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store
                                    .update(cx, |store, cx| store.load_quant_alerts(cx));
                            })),
                    ),
            )
            .child(
                v_flex()
                    .id("quant-remote-alerts")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_4()
                    .gap_2()
                    .when(visible.is_empty(), |list| {
                        list.child(data_empty("暂无匹配提醒", cx))
                    })
                    .children(visible.into_iter().map(|alert| {
                        v_flex()
                            .id(SharedString::from(alert.uuid.clone()))
                            .gap_2()
                            .p_3()
                            .rounded(cx.theme().radius)
                            .border_1()
                            .border_color(cx.theme().border)
                            .text_xs()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(remote_alert_name(alert, strategies).to_owned()),
                                    )
                                    .child(if alert.enabled() {
                                        "已启用"
                                    } else {
                                        "已停用"
                                    }),
                            )
                            .child(h_flex().flex_wrap().gap_2().children(
                                alert.counter_ids.iter().map(|counter| {
                                    div()
                                        .px_1()
                                        .rounded(px(3.))
                                        .bg(cx.theme().secondary)
                                        .child(alert_counter_label(counter))
                                }),
                            ))
                            .child(
                                div()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(date_label(alert.created_at.as_ref(), "%Y/%m/%d %H:%M")),
                            )
                    })),
            )
    }

    fn render_alerts_mode(&self, cx: &Context<Self>) -> impl IntoElement {
        let alerts = &self.store.read(cx).quant().alerts;
        v_flex()
            .flex_1()
            .min_h_0()
            .child(match alerts {
                RemoteData::Ready(alerts) if !alerts.is_empty() => {
                    self.render_remote_alerts(alerts, cx).into_any_element()
                }
                RemoteData::Ready(_) => data_empty("暂无提醒", cx).into_any_element(),
                RemoteData::LoginRequired => data_login(cx).into_any_element(),
                RemoteData::Failed => self.remote_error(
                    "quant-alerts-retry",
                    "信号提醒加载失败",
                    QuoteStoreEntity::load_quant_alerts,
                    cx,
                ).into_any_element(),
                _ => data_empty("正在加载提醒…", cx).into_any_element(),
            })
            .when(!self.alerts.is_empty(), |panel| {
                panel.child(
                    v_flex()
                        .id("quant-alert-drafts")
                        .max_h_40()
                        .overflow_y_scrollbar()
                        .p_3()
                        .gap_2()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("本地草稿"))
                        .children(self.alerts.iter().map(|alert| {
                            let id = alert.id;
                            h_flex()
                                .gap_2()
                                .items_center()
                                .text_xs()
                                .child(div().flex_1().truncate().child(alert.strategy_name.clone()))
                                .child(div().text_color(cx.theme().muted_foreground).child(alert.counters.join(", ")))
                                .child(Button::new(("quant-remove-alert-draft", alert.id))
                                    .xsmall()
                                    .ghost()
                                    .label("删除")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.alerts.retain(|draft| draft.id != id);
                                        cx.notify();
                                    })))
                        })),
                )
            })
    }

    fn remote_error(
        &self,
        id: &'static str,
        label: &'static str,
        retry: fn(&mut QuoteStoreEntity, &mut Context<QuoteStoreEntity>),
        cx: &Context<Self>,
    ) -> Div {
        data_empty(label, cx).child(
            Button::new(id)
                .xsmall()
                .outline()
                .label("重试")
                .on_click(cx.listener(move |this, _, _, cx| this.store.update(cx, retry))),
        )
    }

}

struct BacktestHistoryRow<'a> {
    id: &'a str,
    name: &'a str,
    symbol: String,
    created: String,
    local: bool,
}

fn remote_alert_name<'a>(alert: &'a RemoteAlert, strategies: &'a [RemoteStrategy]) -> &'a str {
    alert
        .strategy
        .as_ref()
        .map(|strategy| strategy.name.as_str())
        .or_else(|| {
            strategies
                .iter()
                .find(|strategy| strategy.uuid == alert.strategy_uuid)
                .map(|strategy| strategy.name.as_str())
        })
        .unwrap_or(&alert.strategy_uuid)
}

fn remote_backtest_summary(run: &RemoteBacktest, cx: &App) -> Div {
    let range = format!(
        "{} – {}",
        date_label(run.start_time.as_ref(), "%Y/%m/%d"),
        date_label(run.end_time.as_ref(), "%Y/%m/%d"),
    );
    let rows = [
        ("策略名称", run.strategy_name.clone()),
        ("回测标的", run.symbol()),
        ("回测区间", range),
        (
            "创建时间",
            date_label(run.created_at.as_ref(), "%Y/%m/%d %H:%M"),
        ),
        ("策略收益率", run.return_label()),
        ("回测 ID", run.backtest_uuid.clone()),
    ];
    v_flex()
        .p_4()
        .gap_3()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child("回测摘要"),
        )
        .child(
            v_flex()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().border)
                .children(rows.into_iter().map(|(label, value)| {
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .text_xs()
                        .child(div().text_color(cx.theme().muted_foreground).child(label))
                        .child(value)
                })),
        )
}

impl Render for QuantView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("quant-page")
            .on_action(cx.listener(|this, _: &NewIndicatorAction, window, cx| {
                this.create_blank_doc(ScriptKind::Indicator, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewStrategyAction, window, cx| {
                this.create_blank_doc(ScriptKind::Strategy, window, cx);
            }))
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_stage_nav(cx))
            .child(match self.mode {
                QuantMode::Editor if self.open_tabs.is_empty() => self.render_editor_start(cx).into_any_element(),
                QuantMode::Editor => self.render_editor_mode(cx).into_any_element(),
                QuantMode::Backtest => self.render_backtest_mode(cx).into_any_element(),
                QuantMode::Alerts => self.render_alerts_mode(cx).into_any_element(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::alert_counters;

    #[test]
    fn alert_rejects_empty_malformed_and_oversized_pools() {
        assert!(alert_counters(" , ， ").is_err());
        assert!(alert_counters("00700").is_err());
        assert!(alert_counters("00700.INVALID").is_err());
        let oversized = "00700.HK,".repeat(21);
        assert_eq!(alert_counters(&oversized), Err("最多 20 只".to_owned()));
        assert_eq!(
            alert_counters("00700.hk，NVDA.US").unwrap(),
            ["00700.HK", "NVDA.US"]
        );
    }
}
