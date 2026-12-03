//! 官方视觉层。
//!
//! 色值全部来自官方桌面客户端（Tauri/GPUI 构建）内嵌的 `themes/default.json`，
//! 主题名 `Longbridge Pro`。客户端把业务色放在 `app` 扩展段里，而
//! `gpui-kit` 的 `ThemeConfigColors` 不认识这些键，serde 会静默丢弃，
//! 因此这里单独解析一份，供涨跌色 / 热力图 / 市场标识等业务语义取用。
//!
//! 原则：不手搓近似色。凡是官方色板有的，一律从本模块取。
//! 若主题文件解析失败，直接 panic —— 宁可启动失败，也不要静默套一层
//! 不准的颜色，让人误以为已经对齐。

use std::collections::HashMap;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Hsla};
use serde::Deserialize;

/// 官方主题文件原文，构建期嵌入。
const OFFICIAL_THEME_JSON: &str = include_str!("../assets/themes/longbridge-pro.json");

/// 官方扩展色段：`themes[].app`。
///
/// 这一段不全是 `"键": "#RRGGBB"`，还有形如 `chart.indicator_colors`
/// 的字符串数组，所以按 `serde_json::Value` 收，取值时再按类型判断。
type AppColors = HashMap<String, serde_json::Value>;

#[derive(Debug, Deserialize)]
struct RawThemeFile {
    themes: Vec<RawTheme>,
}

#[derive(Debug, Deserialize)]
struct RawTheme {
    name: String,
    mode: String,
    #[serde(default)]
    app: AppColors,
}

/// 一套模式下的官方业务色。
///
/// 这里刻意把官方 `app` 段的色键成套暴露出来：业务页面按语义取色即可，
/// 不要去 `cx.theme()` 之外自造数值。部分取色方法暂时还没有调用方
/// （热力图、风险等级等页面还在迁移中），保留它们是为了让后来的人
/// 有唯一入口可走，而不是又去写一遍裸色值。
#[derive(Debug, Clone, Default)]
pub struct OfficialPalette {
    /// 主题名，如 `Longbridge Dark`。排错时一眼能看出套的是哪套。
    pub name: String,
    colors: AppColors,
}

// 完整色板 API，部分页面尚未迁移调用，先留着作为唯一取色入口。
#[allow(dead_code, reason = "官方色板入口，页面迁移期尚未全部接上")]
impl OfficialPalette {
    fn get(&self, key: &str) -> Hsla {
        let raw = self
            .colors
            .get(key)
            .unwrap_or_else(|| panic!("官方主题缺少色键 `{key}`，主题文件可能不完整"));
        let value = raw.as_str().unwrap_or_else(|| {
            panic!("官方主题色键 `{key}` 不是单色值而是数组，请用对应的色彩序列接口")
        });
        parse_hex(value)
            .unwrap_or_else(|| panic!("官方主题色键 `{key}` 的值 `{value}` 不是合法颜色"))
    }

    /// 取一组颜色序列，如 K 线指标的调色板 `chart.indicator_colors`。
    fn get_list(&self, key: &str) -> Vec<Hsla> {
        let raw = self
            .colors
            .get(key)
            .unwrap_or_else(|| panic!("官方主题缺少色彩序列 `{key}`"));
        raw.as_array()
            .unwrap_or_else(|| panic!("官方主题 `{key}` 应为颜色数组"))
            .iter()
            .filter_map(|v| v.as_str().and_then(parse_hex))
            .collect()
    }

    /// 上涨主色（`#FF3A75`）
    pub fn rise(&self) -> Hsla {
        self.get("rise.background")
    }
    /// 上涨前景色（用于涨色底上的文字）
    pub fn rise_foreground(&self) -> Hsla {
        self.get("rise.foreground")
    }
    /// 上涨浅底 12% 透明度
    pub fn rise_100(&self) -> Hsla {
        self.get("rise.100")
    }
    /// 上涨浅底 24% 透明度
    pub fn rise_200(&self) -> Hsla {
        self.get("rise.200")
    }
    /// 上涨深色（暗调文字场景）
    pub fn rise_700(&self) -> Hsla {
        self.get("rise.700")
    }

    /// 下跌主色（`#00ADA2`）
    pub fn fall(&self) -> Hsla {
        self.get("fall.background")
    }
    pub fn fall_foreground(&self) -> Hsla {
        self.get("fall.foreground")
    }
    pub fn fall_100(&self) -> Hsla {
        self.get("fall.100")
    }
    pub fn fall_200(&self) -> Hsla {
        self.get("fall.200")
    }
    pub fn fall_700(&self) -> Hsla {
        self.get("fall.700")
    }

    /// 热力图梯度，`level` 取 0..=4（浅到深）。上涨方向。
    pub fn heatmap_rise(&self, level: usize) -> Hsla {
        let key = match level {
            0 => "heatmap.rise_lightest",
            1 => "heatmap.rise_lighter",
            2 => "heatmap.rise",
            3 => "heatmap.rise_darker",
            _ => "heatmap.rise_darkest",
        };
        self.get(key)
    }

    /// 热力图梯度，`level` 取 0..=4（浅到深）。下跌方向。
    pub fn heatmap_fall(&self, level: usize) -> Hsla {
        let key = match level {
            0 => "heatmap.fall_lightest",
            1 => "heatmap.fall_lighter",
            2 => "heatmap.fall",
            3 => "heatmap.fall_darker",
            _ => "heatmap.fall_darkest",
        };
        self.get(key)
    }

    /// 热力图平盘中性色
    pub fn heatmap_neutral(&self) -> Hsla {
        self.get("heatmap.neutral")
    }

    /// 市场标识色，如 `hk` / `us` / `sh` / `sz`。
    pub fn market(&self, market: &str) -> Hsla {
        self.get(&format!("market.{}", market.to_lowercase()))
    }

    /// 图表均价线
    pub fn chart_avg_price(&self) -> Hsla {
        self.get("chart.avg_price")
    }
    /// 图表十字光标线
    pub fn chart_cross_line(&self) -> Hsla {
        self.get("chart.cross_line")
    }
    /// 图表盘前价线
    pub fn chart_pre_market_price(&self) -> Hsla {
        self.get("chart.pre_market_price")
    }

    /// K 线主色：上涨
    pub fn chart_bullish(&self) -> Hsla {
        self.rise()
    }
    /// K 线主色：下跌
    pub fn chart_bearish(&self) -> Hsla {
        self.fall()
    }

    /// 风险等级色，`level` 为 `safe` / `medium_low` / `medium` / `medium_high` / `warning` / `danger`
    pub fn risk(&self, level: &str) -> Hsla {
        self.get(&format!("risk.{}", level))
    }

    /// 指标线配色序列（`chart.indicator_colors`，10 色）
    pub fn indicator_colors(&self) -> Vec<Hsla> {
        self.get_list("chart.indicator_colors")
    }

    /// 堆叠图配色序列（`chart.stack_colors`，7 色）
    pub fn stack_colors(&self) -> Vec<Hsla> {
        self.get_list("chart.stack_colors")
    }
}

fn parse_hex(value: &str) -> Option<Hsla> {
    let hex = value.strip_prefix('#')?;
    let parse = |s: &str| u8::from_str_radix(s, 16).ok();
    let (r, g, b, a) = match hex.len() {
        6 => (
            parse(&hex[0..2])?,
            parse(&hex[2..4])?,
            parse(&hex[4..6])?,
            255,
        ),
        8 => (
            parse(&hex[0..2])?,
            parse(&hex[2..4])?,
            parse(&hex[4..6])?,
            parse(&hex[6..8])?,
        ),
        _ => return None,
    };
    let packed = ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | (a as u32);
    Some(gpui_kit::rgba(packed).into())
}

/// 官方浅色 / 暗色两套业务色。
#[derive(Debug, Clone)]
pub struct OfficialThemes {
    light: OfficialPalette,
    dark: OfficialPalette,
}

impl OfficialThemes {
    fn load() -> Self {
        let file: RawThemeFile = serde_json::from_str(OFFICIAL_THEME_JSON)
            .expect("官方主题文件 longbridge-pro.json 解析失败");
        let mut light = None;
        let mut dark = None;
        for theme in file.themes {
            let palette = OfficialPalette {
                name: theme.name.clone(),
                colors: theme.app,
            };
            match theme.mode.as_str() {
                "light" => light = Some(palette),
                "dark" => dark = Some(palette),
                other => panic!("官方主题出现未知模式 `{other}`"),
            }
        }
        Self {
            light: light.expect("官方主题缺少 light 模式"),
            dark: dark.expect("官方主题缺少 dark 模式"),
        }
    }

    /// 当前窗口模式对应的业务色。
    pub fn current(&self, dark: bool) -> &OfficialPalette {
        if dark { &self.dark } else { &self.light }
    }
}

impl gpui_kit::Global for OfficialThemes {}

/// 读当前业务色。UI 里统一走这个入口。
pub fn palette(cx: &App) -> &OfficialPalette {
    let dark = cx.theme().mode.is_dark();
    cx.global::<OfficialThemes>().current(dark)
}

/// 启动期调用：注册官方主题并切换过去。
///
/// 必须在 `gpui_kit::init(cx)` 之后执行。注册失败直接 panic —— 静默回落到
/// 默认主题会让人以为「已经和官方一致」，而实际差着一整套色板。
pub fn init(cx: &mut App) {
    gpui_kit::component::ThemeRegistry::global_mut(cx)
        .load_themes_from_str(OFFICIAL_THEME_JSON)
        .expect("注册官方主题 Longbridge Pro 失败，主题 JSON 与 gpui-kit schema 不兼容");

    // 注册是「同名不覆盖」的，所以主题名故意叫 `Longbridge Light/Dark`
    // 而不是 `Default Light/Dark` —— 后者会被 gpui-kit 内置的 shadcn 主题
    // 占位，注册静默跳过，颜色仍是通用灰阶。这里回读确认拿到的就是官方那份。
    {
        let registry = gpui_kit::component::ThemeRegistry::global(cx);
        for name in ["Longbridge Light", "Longbridge Dark"] {
            let cfg = registry
                .themes()
                .get(name)
                .unwrap_or_else(|| panic!("官方主题 `{name}` 未注册"));
            assert!(
                cfg.colors.primary.as_deref() == Some("#00B8B8"),
                "官方主题 `{name}` 的 primary 应为 #00B8B8，实际是 {:?}；\
                 多半是同名冲突导致注册被跳过",
                cfg.colors.primary
            );
        }
    }

    cx.set_global(OfficialThemes::load());

    // 官方客户端默认暗色，首屏就按暗色起，和官方对齐。
    adopt_mode(cx, gpui_kit::component::ThemeMode::Dark);
}

/// 切到官方主题的指定模式。
///
/// 官方客户端默认是暗色，而 `gpui-kit::init` 会把主题硬编码成浅色，
/// 所以启动时显式切到暗色，与官方首屏观感一致。
pub fn adopt_mode(cx: &mut App, mode: gpui_kit::component::ThemeMode) {
    let target = if mode.is_dark() {
        "Longbridge Dark"
    } else {
        "Longbridge Light"
    };
    // safe: init 阶段已注册，取不到就是注册逻辑出错，需要立刻暴露
    let config = ctx_theme(cx, target);

    // 顺序很关键，两步缺一不可：
    // 1. `apply_config` 把配置装进 `dark_theme` / `light_theme`；
    // 2. `change(mode)` 走的是 `edit(.., reload_mode = true)`，才会把该模式的
    //    配置真正投影到当前生效的 `colors` 上。
    // 只做第 1 步（或改用 `update`，它传的是 reload_mode = false），
    // 主题名是官方的、颜色还是 gpui-kit 默认那套 —— 这种"看起来改好了
    // 其实没生效"的状态最难查，所以这里两步都做，并打印实际值验证。
    gpui_kit::component::Theme::update(cx, |theme| theme.apply_config(&config));
    gpui_kit::component::Theme::change(mode, None, cx);
    cx.refresh_windows();

    // 启动时把真正生效的值打出来，方便对照官方客户端排查色差，
    // 也避免"以为对齐了其实没生效"这种无从查证的状态。
    let o = palette(cx);
    println!(
        "[theme] 已套用官方主题 `{}`，业务色来自 `{}`\n  \
         background={:?}\n  primary={:?}\n  rise={:?}\n  fall={:?}",
        target,
        o.name,
        cx.theme().background,
        cx.theme().primary,
        o.rise(),
        o.fall(),
    );
}

fn ctx_theme(cx: &App, name: &str) -> std::rc::Rc<gpui_kit::component::ThemeConfig> {
    gpui_kit::component::ThemeRegistry::global(cx)
        .themes()
        .get(name)
        .cloned()
        .unwrap_or_else(|| panic!("官方主题 `{name}` 未注册成功"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_theme_parses_and_has_both_modes() {
        let file: RawThemeFile =
            serde_json::from_str(OFFICIAL_THEME_JSON).expect("官方主题应能解析");
        assert_eq!(file.themes.len(), 2, "应恰好包含 light / dark 两套");
    }

    #[test]
    fn rise_and_fall_match_official_client() {
        let themes = OfficialThemes::load();
        for dark in [false, true] {
            let p = themes.current(dark);
            // 官方 rise.background / fall.background 的原文值
            assert_eq!(
                p.colors.get("rise.background").and_then(|v| v.as_str()),
                Some("#FF3A75"),
                "上涨色必须与官方一致"
            );
            assert_eq!(
                p.colors.get("fall.background").and_then(|v| v.as_str()),
                Some("#00ADA2"),
                "下跌色必须与官方一致"
            );
            // 取色接口可用，且与原文一致
            assert!((p.rise().a - 1.0).abs() < 1e-6);
            assert!((p.fall().a - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn color_sequences_are_parsed_as_lists() {
        let themes = OfficialThemes::load();
        let p = themes.current(true);
        assert_eq!(p.indicator_colors().len(), 10, "指标色应有 10 档");
        assert_eq!(p.stack_colors().len(), 7, "堆叠色应有 7 档");
        // 浅底透明度应显著低于主色
        assert!(p.rise_200().a < p.rise().a);
    }

    #[test]
    fn hex_parses_alpha_and_opaque() {
        let opaque = parse_hex("#FF3A75").expect("6 位应能解析");
        assert!((opaque.a - 1.0).abs() < 1e-6);
        let translucent = parse_hex("#FF3A7512").expect("8 位应能解析");
        assert!(translucent.a < 0.1, "12/255 应是很低的透明度");
    }

    #[test]
    fn market_colors_exist_for_all_supported_markets() {
        let themes = OfficialThemes::load();
        let p = themes.current(true);
        for market in ["hk", "us", "sh", "sz", "sg", "jp", "uk", "de", "au", "ca"] {
            let _ = p.market(market);
        }
    }

    /// 主题名不能与 gpui-kit 内置的 `Default Light/Dark` 撞名。
    ///
    /// 注册表对同名主题是「跳过」而不是「覆盖」，撞名会让官方主题静默
    /// 注册失败，颜色退回通用灰阶 —— 界面看着正常，就是"不像官方"。
    #[test]
    fn official_theme_names_do_not_collide_with_builtin() {
        let file: RawThemeFile = serde_json::from_str(OFFICIAL_THEME_JSON).unwrap();
        assert_eq!(file.themes.len(), 2);
        for theme in &file.themes {
            assert!(
                !theme.name.starts_with("Default "),
                "主题名 `{}` 与 gpui-kit 内置主题冲突，注册会被静默跳过",
                theme.name
            );
        }
    }
}
