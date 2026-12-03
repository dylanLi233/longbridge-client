use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Global, Hsla};
use lb_contract::Period;

/// 涨跌配色模式（GlobalState）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ColorScheme {
    /// 红涨绿跌（A股/港股默认）
    #[default]
    RedUpGreenDown,
    /// 绿涨红跌（美股/国际惯例）
    GreenUpRedDown,
    /// 跟随市场（沪深/港股红涨绿跌，美股绿涨红跌）
    FollowMarket,
}

impl ColorScheme {
    pub fn label(self) -> &'static str {
        match self {
            ColorScheme::RedUpGreenDown => "红涨绿跌",
            ColorScheme::GreenUpRedDown => "绿涨红跌",
            ColorScheme::FollowMarket => "跟随市场",
        }
    }

    pub fn next(self) -> Self {
        match self {
            ColorScheme::RedUpGreenDown => ColorScheme::GreenUpRedDown,
            ColorScheme::GreenUpRedDown => ColorScheme::FollowMarket,
            ColorScheme::FollowMarket => ColorScheme::RedUpGreenDown,
        }
    }

    pub fn is_red_up(self, symbol: &str) -> bool {
        match self {
            ColorScheme::RedUpGreenDown => true,
            ColorScheme::GreenUpRedDown => false,
            ColorScheme::FollowMarket => !is_us_symbol(symbol),
        }
    }
}

/// 市场筛选。
///
/// 维度照官方字符串表里的 **`USHKSHSZSG`** —— 官方把沪（SH）和深（SZ）**分开**，
/// 不是笼统的「A 股 / 沪深」。顶栏就按这个顺序排五个市场。
///
/// `Cn` 是内部的「业务市场」口径（对应官方选股器的 `screener_market_cn`，
/// 覆盖 SH+SZ+BJ），只在需要合并沪深的地方用，**不出现在顶栏**。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum MarketFilter {
    #[default]
    All,
    /// 沪深合并（内部业务口径，对应官方 `screener_market_cn`）
    Cn,
    /// 沪市（官方交易所枚举 `SHSE`）
    Sh,
    /// 深市（官方交易所枚举 `SZSE`）
    Sz,
    /// 港股（`HKEX`）
    Hk,
    /// 新加坡（`SGX`）
    Sg,
    /// 美股（`NASDAQ` / `NYSE`）
    Us,
}

impl MarketFilter {
    pub fn label(self) -> &'static str {
        match self {
            MarketFilter::All => "全部",
            MarketFilter::Cn => "沪深",
            MarketFilter::Sh => "沪市",
            MarketFilter::Sz => "深市",
            MarketFilter::Hk => "港股",
            MarketFilter::Sg => "新加坡",
            MarketFilter::Us => "美股",
        }
    }

    /// 市场页顶栏的市场顺序，**直接照官方 `USHKSHSZSG`**：
    /// 美股 / 港股 / 沪市 / 深市 / 新加坡。
    ///
    /// 不含 `Cn`（沪深合并是内部口径）和 `All`（不筛）。
    pub const SELECTABLE: [MarketFilter; 5] = [
        MarketFilter::Us,
        MarketFilter::Hk,
        MarketFilter::Sh,
        MarketFilter::Sz,
        MarketFilter::Sg,
    ];

    /// 顶栏默认选中：官方维度首位是美股。
    pub const fn default_tab() -> Self {
        MarketFilter::Us
    }

    pub fn matches_symbol(self, symbol: &str) -> bool {
        match self {
            MarketFilter::All => true,
            // 业务口径的 CN = 沪 + 深 + 北
            MarketFilter::Cn => is_cn_symbol(symbol),
            MarketFilter::Sh => is_sh_symbol(symbol),
            MarketFilter::Sz => is_sz_symbol(symbol),
            MarketFilter::Hk => is_hk_symbol(symbol),
            MarketFilter::Sg => is_sg_symbol(symbol),
            MarketFilter::Us => is_us_symbol(symbol),
        }
    }

    pub fn matches_market(self, market: &str) -> bool {
        match self {
            Self::All => true,
            Self::Cn => matches!(market, "CN" | "SH" | "SZ" | "BJ"),
            Self::Sh => matches!(market, "SH" | "CN"),
            Self::Sz => matches!(market, "SZ" | "CN"),
            Self::Hk => market == "HK",
            Self::Sg => market == "SG",
            Self::Us => market == "US",
        }
    }
}

/// 托盘显示模式（官方 `status_bar_mode`，三态）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayMode {
    /// 菜单栏显示图标 + 文字（官方 `full`）
    Full,
    /// 只显示图标（官方 `icon_only`）
    #[default]
    IconOnly,
    /// 不显示托盘图标（官方 `hidden`）
    Hidden,
}

impl TrayMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Full => "菜单栏",
            Self::IconOnly => "仅图标",
            Self::Hidden => "隐藏",
        }
    }
    pub const ALL: [Self; 3] = [Self::Full, Self::IconOnly, Self::Hidden];
}

/// 全局 UI 偏好设置。托盘两项按官方 `tray::TraySettings` 持久化：
/// 长桥是单会话，关窗必须能驻后台继续保活，否则停机跨过 token 过期点
/// 会被服务端清掉 sid（403201）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AppPrefs {
    color_scheme: ColorScheme,
    /// 官方 `close_to_tray`：关闭主窗口时最小化到托盘而不是退出
    pub close_to_tray: bool,
    /// 官方 `status_bar_mode`
    pub tray_mode: TrayMode,
}

impl Default for AppPrefs {
    fn default() -> Self {
        Self {
            color_scheme: ColorScheme::default(),
            // 默认开启：否则用户随手关窗就把保活断了
            close_to_tray: true,
            tray_mode: TrayMode::IconOnly,
        }
    }
}

impl Global for AppPrefs {}

impl AppPrefs {
    pub fn init(cx: &mut App) {
        let prefs = Self::load().unwrap_or_default();
        cx.set_global(prefs);
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    pub(crate) fn path() -> Option<std::path::PathBuf> {
        let home = std::env::home_dir()?;
        let config = if cfg!(target_os = "macos") {
            home.join("Library/Application Support")
        } else {
            home.join(".config")
        };
        Some(config.join("lb-ui").join("prefs.json"))
    }

    fn load() -> Option<Self> {
        let path = Self::path()?;
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    /// 原子写盘；失败只打印，不影响运行
    fn persist(&self) {
        let Some(path) = Self::path() else { return };
        if let Some(parent) = path.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            eprintln!("无法创建偏好目录 {}：{error}", parent.display());
            return;
        }
        match serde_json::to_vec_pretty(self) {
            Ok(bytes) => {
                if let Err(error) = std::fs::write(&path, bytes) {
                    eprintln!("无法保存偏好 {}：{error}", path.display());
                }
            }
            Err(error) => eprintln!("偏好序列化失败：{error}"),
        }
    }

    pub fn color_scheme(&self) -> ColorScheme {
        self.color_scheme
    }

    pub fn close_to_tray(&self) -> bool {
        self.close_to_tray
    }

    pub fn tray_mode(&self) -> TrayMode {
        self.tray_mode
    }

    pub fn set_color_scheme(scheme: ColorScheme, cx: &mut App) {
        cx.global_mut::<Self>().color_scheme = scheme;
    }

    pub fn cycle_color_scheme(cx: &mut App) -> ColorScheme {
        let next = cx.global::<Self>().color_scheme.next();
        cx.global_mut::<Self>().color_scheme = next;
        next
    }

    pub fn set_close_to_tray(enabled: bool, cx: &mut App) {
        let prefs = cx.global_mut::<Self>();
        prefs.close_to_tray = enabled;
        prefs.persist();
    }

    pub fn set_tray_mode(mode: TrayMode, cx: &mut App) {
        let prefs = cx.global_mut::<Self>();
        prefs.tray_mode = mode;
        prefs.persist();
    }
}

// ─── 开机自启（macOS LaunchAgent）──────────────────────────────────────────

const LAUNCH_AGENT_LABEL: &str = "com.ebupt.lb-ui";

fn launch_agent_path() -> Option<std::path::PathBuf> {
    let home = std::env::home_dir()?;
    Some(home.join("Library/LaunchAgents").join(format!("{LAUNCH_AGENT_LABEL}.plist")))
}

pub fn launch_at_login_enabled() -> bool {
    launch_agent_path()
        .is_some_and(|path| std::fs::metadata(path).is_ok())
}

/// 写入 / 移除 LaunchAgent plist。不调 launchctl 注册，登录时 launchd 自己会加载。
pub fn set_launch_at_login(enabled: bool) -> std::io::Result<()> {
    let path = launch_agent_path()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "找不到用户目录"))?;
    if !enabled {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        };
    }
    let exe = std::env::current_exe()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // KeepAlive=false + RunAtLoad=true：登录时拉起一次；崩了不无限重启
    // （崩了由用户或下次登录再拉，避免和单实例锁打架）
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LAUNCH_AGENT_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
    <key>ProcessType</key>
    <string>Interactive</string>
    <key>StandardErrorPath</key>
    <string>/tmp/lb-ui-launchagent.log</string>
</dict>
</plist>
"#,
        exe = exe.display(),
    );
    std::fs::write(&path, plist)
}

pub fn is_cn_symbol(symbol: &str) -> bool {
    is_sh_symbol(symbol) || is_sz_symbol(symbol) || symbol.ends_with(".BJ")
}

/// 沪市（官方交易所枚举 `SHSE`）。
pub fn is_sh_symbol(symbol: &str) -> bool {
    symbol.ends_with(".SH") || symbol.starts_with("ST/SH/") || symbol.starts_with("IX/SH/") || symbol.starts_with("BK/SH/")
}

/// 深市（官方交易所枚举 `SZSE`）。
pub fn is_sz_symbol(symbol: &str) -> bool {
    symbol.ends_with(".SZ") || symbol.starts_with("ST/SZ/") || symbol.starts_with("IX/SZ/") || symbol.starts_with("BK/SZ/")
}

pub fn is_hk_symbol(symbol: &str) -> bool {
    symbol.ends_with(".HK") || symbol.starts_with("ST/HK/") || symbol.starts_with("IX/HK/") || symbol.starts_with("BK/HK/")
}

/// 新加坡市场。官方选股器有 `SG` 维度，热力图也有 `market_sg` 标签图，
/// 但 counter 前缀沿用 `ST/SG/` 风格；指数为 `IX/SG/`。
pub fn is_sg_symbol(symbol: &str) -> bool {
    symbol.ends_with(".SG")
        || symbol.starts_with("SG/")
        || symbol.starts_with("ST/SG/")
        || symbol.starts_with("IX/SG/")
        || symbol.starts_with("BK/SG/")
}

pub fn is_us_symbol(symbol: &str) -> bool {
    symbol.ends_with(".US")
        || symbol.starts_with("US/")
        || symbol.starts_with("ST/US/")
        || symbol.starts_with("IX/US/")
        || symbol.starts_with("BK/US/")
}

pub fn market_badge(symbol: &str) -> &'static str {
    if is_cn_symbol(symbol) {
        "CN"
    } else if is_hk_symbol(symbol) {
        "HK"
    } else if is_sg_symbol(symbol) {
        "SG"
    } else if is_us_symbol(symbol) {
        "US"
    } else {
        "--"
    }
}

/// 标的圆形徽标品牌色板（官方色板未覆盖，保留自有取值）
struct AvatarPalette;

impl AvatarPalette {
    // 标的圆形徽标品牌色板（对齐长桥客户端彩色首字徽标）
    const AVATARS: &[u32] = &[
        0x00B8B8, // 官方 primary 青
        0xF97316, // 橙
        0x2A99FE, // 官方 base.blue
        0x8B5CF6, // 紫
        0x00CC92, // 官方 success
        0xFF3A9D, // 官方 market.hk
    ];
}

/// 长桥品牌强调色（用于财报日历今日高亮、选中胶囊等）。
///
/// 取官方主题 `primary.background`（暗色 `#00B8B8`），不再手搓近似青绿。
pub fn brand_accent(cx: &App) -> Hsla {
    cx.theme().primary
}

/// 标的圆形首字徽标颜色（按代码稳定映射）
pub fn avatar_color(symbol: &str) -> Hsla {
    let mut h: usize = 0;
    for b in symbol.bytes() {
        h = h.wrapping_mul(31).wrapping_add(b as usize);
    }
    let hex = AvatarPalette::AVATARS[h % AvatarPalette::AVATARS.len()];
    gpui_kit::rgb(hex).into()
}

/// 解析标的所属市场与涨跌主色。
///
/// 颜色取自官方主题 `rise.background` / `fall.background`，与长桥客户端
/// 一致：涨 `#FF3A75`、跌 `#00ADA2`。红涨绿跌的取向由用户偏好决定，
/// 但两套色本身始终是官方那两套，不做自造近似色。
pub fn up_down_colors(symbol: &str, cx: &App) -> (Hsla, Hsla) {
    let red_up = AppPrefs::global(cx).color_scheme().is_red_up(symbol);
    let p = crate::theme::palette(cx);
    let rise = p.rise();
    let fall = p.fall();
    if red_up { (rise, fall) } else { (fall, rise) }
}

/// 涨跌主色的官方浅底版（`rise_200` / `fall_200`），给柱状图、面积图等
/// 需要「淡一点的涨跌色」的地方用。铁律：禁止对主色 `opacity()` 手调。
pub fn up_down_colors_soft(symbol: &str, cx: &App) -> (Hsla, Hsla) {
    let red_up = AppPrefs::global(cx).color_scheme().is_red_up(symbol);
    let p = crate::theme::palette(cx);
    let rise = p.rise_200();
    let fall = p.fall_200();
    if red_up { (rise, fall) } else { (fall, rise) }
}

pub fn change_color(change: f64, symbol: &str, cx: &App) -> Hsla {
    let (up, down) = up_down_colors(symbol, cx);
    if change > 1e-9 {
        up
    } else if change < -1e-9 {
        down
    } else {
        cx.theme().muted_foreground
    }
}

/// CONTRACT.md v1.1 trade_status 对照表
pub fn trade_status_label(status: u32) -> &'static str {
    match status {
        1004 => "竞价中",
        1005 => "竞价未匹配",
        1010 => "竞价匹配",
        108 => "交易中",
        200 => "已收盘",
        201 => "盘前",
        202 => "盘后",
        205 => "午间休市",
        206 => "尾盘竞价",
        210 => "盘中停牌",
        301 => "已退市",
        303 => "待上市",
        _ => "--",
    }
}

pub fn period_label(period: Period) -> &'static str {
    match period {
        Period::Min1 => "1分",
        Period::Min5 => "5分",
        Period::Min15 => "15分",
        Period::Min30 => "30分",
        Period::Min60 => "60分",
        Period::Day => "日K",
        Period::Week => "周K",
        Period::Month => "月K",
    }
}

pub const ALL_PERIODS: &[Period] = &[
    Period::Min1,
    Period::Min5,
    Period::Min15,
    Period::Min30,
    Period::Min60,
    Period::Day,
    Period::Week,
    Period::Month,
];

/// 解析小数形式的涨跌幅字符串（如 "0.0252" -> 2.52%）
pub fn parse_change_percent(raw: &str) -> f64 {
    raw.trim().parse::<f64>().unwrap_or(0.0)
}

pub fn format_change_percent(raw: &str) -> String {
    let v = parse_change_percent(raw) * 100.0;
    if v > 1e-9 {
        format!("+{v:.2}%")
    } else if v < -1e-9 {
        format!("{v:.2}%")
    } else {
        "0.00%".to_string()
    }
}

pub fn format_signed_change(raw: &str) -> String {
    let v = raw.trim().parse::<f64>().unwrap_or(0.0);
    if v > 1e-9 {
        format!("+{v:.2}")
    } else if v < -1e-9 {
        format!("{v:.2}")
    } else {
        "0.00".to_string()
    }
}

/// 中文紧凑数值格式化（万 / 亿 / 万亿），对齐长桥桌面端
pub fn format_compact_cn(val: f64) -> String {
    let abs = val.abs();
    if abs >= 1e12 {
        format!("{:.2}万亿", val / 1e12)
    } else if abs >= 1e8 {
        format!("{:.2}亿", val / 1e8)
    } else if abs >= 1e4 {
        format!("{:.2}万", val / 1e4)
    } else if abs >= 1.0 {
        format!("{val:.0}")
    } else {
        "--".to_string()
    }
}

/// 将 unix 秒格式化为 HH:MM:SS（UTC+8）
pub fn format_hms(ts: i64) -> String {
    let local_secs = ts + 8 * 3600;
    let sec_of_day = local_secs.rem_euclid(86400);
    let hour = sec_of_day / 3600;
    let minute = (sec_of_day % 3600) / 60;
    let second = sec_of_day % 60;
    format!("{hour:02}:{minute:02}:{second:02}")
}

/// 异动方向（正=偏多/买入，负=偏空/卖出）
pub fn alert_direction(alert_type: u32, alert_name: &str) -> f64 {
    match alert_type {
        1 | 3 | 5 | 7 | 9 | 11 => 1.0,
        2 | 4 | 6 | 8 | 10 | 12 => -1.0,
        _ => {
            if alert_name.contains("买")
                || alert_name.contains("涨")
                || alert_name.contains("拉升")
                || alert_name.contains("新高")
                || alert_name.contains("buy")
            {
                1.0
            } else if alert_name.contains("卖")
                || alert_name.contains("跌")
                || alert_name.contains("新低")
                || alert_name.contains("sell")
            {
                -1.0
            } else {
                0.0
            }
        }
    }
}

/// 将 unix 秒格式化为简短 K 线时间轴标签（UTC+8）
pub fn format_candle_time(ts: i64, period: Period) -> String {
    let local_secs = ts + 8 * 3600;
    let days = local_secs.div_euclid(86400);
    let sec_of_day = local_secs.rem_euclid(86400);
    let hour = sec_of_day / 3600;
    let minute = (sec_of_day % 3600) / 60;
    let (year, month, day) = civil_from_days(days);

    match period {
        Period::Min1 | Period::Min5 | Period::Min15 | Period::Min30 | Period::Min60 => {
            format!("{month:02}-{day:02} {hour:02}:{minute:02}")
        }
        Period::Day | Period::Week => format!("{year}-{month:02}-{day:02}"),
        Period::Month => format!("{year}-{month:02}"),
    }
}

/// Howard Hinnant civil-from-days algorithm (days since 1970-01-01)
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_compact_cn() {
        assert_eq!(format_compact_cn(123_456_789.0), "1.23亿");
        assert_eq!(format_compact_cn(689_800.0), "68.98万");
        assert_eq!(format_compact_cn(500.0), "500");
    }

    #[test]
    fn test_trade_status_table() {
        assert_eq!(trade_status_label(108), "交易中");
        assert_eq!(trade_status_label(200), "已收盘");
        assert_eq!(trade_status_label(205), "午间休市");
        assert_eq!(trade_status_label(99999), "--");
    }

    #[test]
    fn test_color_scheme_follow_market() {
        assert!(ColorScheme::FollowMarket.is_red_up("600519.SH"));
        assert!(ColorScheme::FollowMarket.is_red_up("00700.HK"));
        assert!(!ColorScheme::FollowMarket.is_red_up("AAPL.US"));
    }

    #[test]
    fn daily_and_weekly_candle_labels_distinguish_years() {
        for period in [Period::Day, Period::Week] {
            assert_eq!(format_candle_time(1_767_225_600, period), "2026-01-01");
            assert_eq!(format_candle_time(1_798_761_600, period), "2027-01-01");
        }
    }

    /// 官方市场维度是 `USHKSHSZSG` —— 沪深是分开的。
    /// 这里锁住「沪/深各自独立」与「CN 覆盖两者」两种口径。
    #[test]
    fn shanghai_and_shenzhen_are_separate_markets() {
        assert!(MarketFilter::Sh.matches_symbol("600519.SH"));
        assert!(!MarketFilter::Sh.matches_symbol("000858.SZ"));
        assert!(MarketFilter::Sz.matches_symbol("000858.SZ"));
        assert!(!MarketFilter::Sz.matches_symbol("600519.SH"));

        // 业务口径的 CN 要覆盖沪深两边
        for symbol in ["600519.SH", "000858.SZ", "300750.SZ"] {
            assert!(MarketFilter::Cn.matches_symbol(symbol), "{symbol} 应属于沪深");
        }

        // 沪市指数归沪，深市指数归深
        assert!(MarketFilter::Sh.matches_symbol("IX/SH/000001"));
        assert!(MarketFilter::Sz.matches_symbol("IX/SZ/399001"));
    }

    /// SG 是老版本缺失的市场，且 `SG/XXX` 与 `XXX.SG` 两种写法都要认得。
    #[test]
    fn singapore_market_is_recognised() {
        for symbol in ["D05.SG", "ST/SG/D05", "IX/SG/STI"] {
            assert!(MarketFilter::Sg.matches_symbol(symbol), "{symbol} 应属于新加坡");
            // 关键回归：不能被判成美股
            assert!(!MarketFilter::Us.matches_symbol(symbol), "{symbol} 不该算美股");
        }
        assert_eq!(market_badge("D05.SG"), "SG");
    }

    /// 顶栏顺序直接照官方维度串 `USHKSHSZSG`：美股 / 港股 / 沪市 / 深市 / 新加坡。
    /// `Cn`（沪深合并）是内部业务口径，不该出现在顶栏。
    #[test]
    fn market_tabs_follow_the_official_ushkshszsg_order() {
        assert_eq!(
            MarketFilter::SELECTABLE,
            [
                MarketFilter::Us,
                MarketFilter::Hk,
                MarketFilter::Sh,
                MarketFilter::Sz,
                MarketFilter::Sg,
            ],
            "顶栏必须与官方 `USHKSHSZSG` 同序"
        );
        assert!(
            !MarketFilter::SELECTABLE.contains(&MarketFilter::Cn),
            "沪深合并口径不该出现在顶栏"
        );
        assert!(
            !MarketFilter::SELECTABLE.contains(&MarketFilter::All),
            "`All` 不参与顶栏选择"
        );
    }

    /// 顶栏默认选中官方维度首位（美股）。
    #[test]
    fn market_tab_defaults_to_the_first_official_market() {
        assert_eq!(MarketFilter::default_tab(), MarketFilter::Us);
        assert_eq!(
            MarketFilter::SELECTABLE[0],
            MarketFilter::default_tab(),
            "默认选中项应与顶栏首位一致"
        );
    }
}
