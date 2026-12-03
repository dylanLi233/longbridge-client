# UI 结构地图总览 + 全局补遗（Review 报告）

> 生成：2026-11-26。对 `screener.md / quant.md / quote-detail.md` 三张地图做全覆盖 review 后的总表。
> 本次 review 新增发现 5 项全局性遗漏，全部补齐如下。

---

## ⭐ Review 结论：三张地图的漏项清单（已全部修复）

| # | 漏项 | 影响 | 状态 |
|---|---|---|---|
| 1 | **右侧 Dock widget 注册表**（24+ 可挂载面板） | screener 右侧个股预览（行情\|资讯 + H/A 条）不在 screener crate | ✅ 已补进 screener.md v2 |
| 2 | **资讯子系统** `crates/news/`（3 文件） | 行情\|资讯页签的资讯流/7×24 快讯无官方结构依据 | ✅ 已补进 screener.md v2 |
| 3 | **官方主题色 token**（本文件新增 §一） | 三张地图都没给配色依据，UI 组自己在猜色值 | ✅ 本文件 §一 |
| 4 | **交易域** `crates/trade/`（65 文件，全客户端最大业务域） | 我们导航还没有"交易"入口；地图一篇未出 | 📌 列入待出地图（见 §三） |
| 5 | **跨页面共用小组件**（action_bar / status_bar / title_bar / tabs / quote_change 等） | 页面骨架缺失底部栏/顶栏的官方依据 | ✅ 本文件 §二 |

---

## 一、官方主题 Token（从二进制提取的色值，UI 组直接用）

### 涨跌色（官方红涨绿跌 + 中间渐变，与 prefs.rs 约定一致）

| token | 值 | 用途 |
|---|---|---|
| `rise_*`（涨） | `#FF3A75`（强红） | A股/港股涨 |
| `fall_*`（跌） | `#76BA53`（绿）/ `#00B8B8`（青绿变体） | 跌 |
| 渐变族 | `rise/fall × {darkest, foreground, lighter, lightest}` | 热力图/图表深浅梯度 |
| 热力图 | `heatmap_rise(_darker/_darkest/_lighter/_lightest)` + `heatmap_fall_*` + `heatmap_neutral` | 市场热力图 |
| 风险 | `risk_danger / risk_medium_low / risk_medium / risk_safe / risk_warning` | 风险分级徽标（量化页 AI 风险用） |
| 预 market | `chart_pre_market_price / chart_avg_price / chart_indicator_colors / chart_stack_colors` | 图表专用色 |

### 中性色（高频 Top）

`#232631`（主文字/深底，532 处——**官方主色**）· `#272B37` · `#181A22` · `#2B2F39` · `#333845`（次级底）· `#9E9E9E`（次要文字）· `#F8FAFC`（浅底）· `#1A1C23`

### 市场标签

`market_au / ca / de / ha(沪?) / hk / jp / my / osl / sg / sh / sz / uk / us` —— 官方按 13 个市场区分行情规则，我们 MVP 只需 `sh / sz / hk / us`，但字段结构按官方留扩展位。

### 字号

`font_size` 单 token —— 官方有统一字号刻度（配合用户"大字号偏好"）。

---

## 二、跨页面共用组件（每个页面地图都默认包含，不再单独立图）

| crate | 文件数 | 内容 | 复刻建议 |
|---|---|---|---|
| `action_bar` | 8+ | 底部操作条：行情/交易/社区按钮、用户栏（user_bar）、布局升级提示 | lb-ui workspace 底栏对齐官方 |
| `status_bar` | — | 顶部状态条 | 已有 |
| `title_bar` | — | 窗口标题栏 | gpui-kit 自带 |
| `command_palette` | — | ⌘K 命令面板 | gpui-kit `command_story.rs` 直接可用 |
| `counter_search` | — | 标的搜索下拉 | gpui-kit `combobox`（客户端 230 处 select 符号同源） |
| `tabs` / `table_settings` / `outline` | — | 页签/表格列设置/大纲 | DataTable 配套 |
| `quote_change` / `quote_list` / `quote_level` | 1+4+2 | 涨跌家数/报价列表/行情等级 | 市场页用 |
| `depth` | 8 | 盘口组件（跨页面复用） | 已有 panels/depth.rs |
| `timeshare_chart` | 1 | 分时图组件 | 二期 |
| `news` | 3 | 资讯/快讯 | screener.md v2 已述 |

## 三、复刻范围对照（官方页面域 vs 我们导航 + 地图覆盖）

| 官方域 | 文件数 | 我们 | 地图 |
|---|---|---|---|
| screener | 14 | ✅ pages/screener.rs | ✅ screener.md（v2 含 dock 补遗） |
| quant | 29 | ✅ pages/quant.rs | ✅ quant.md |
| quote_detail + chart + financial + shareholder + option_chain + discussion + wiki | 16+38+24+13+15+22+12 | 部分（earnings.rs + chart/depth 面板） | ✅ quote-detail.md |
| **market** | 14 | ✅ pages/market.rs | ✅ market.md |
| **trade** | **65** | ❌ 无交易入口 | ✅ trade.md（二期蓝图：15种订单类型/10场景免责/8种订单形态，下单API待逆向） |
| assets 系 | 28 | ✅ pages/assets.rs（57KB） | ✅ assets.md |
| earnings_calendar | 5 | pages/earnings.rs（骨架） | 可并入资产域 |
| watchlist（+multi_charts 看板） | 8 | ✅ panels/watchlist.rs | 二期（multi_charts 多图看板是亮点） |
| grid_trade | 14 | ❌ 网格交易 | 二期 |
| option_analysis / option_calculator / option_strategy / option_unusual_activity | 3+?+?+3 | ❌ 期权分析 | 二期 |
| valuation / analysis / ratings | 8+7+6 | ❌ 估值/分析/评级卡 | 个股详情页签二期 |
| warrant | 5 | ❌ 轮证 | 二期 |
| fund_details | ? | ❌ 基金 | 二期 |
| login | 28 | ✅ 扫码流程 | 不需要 UI 地图（已通） |

> **结论（2026-11-26 13:13 更新）：四张页面地图已全部出齐 —— market.md / assets.md / trade.md（二期蓝图）已加入。
> 当前地图库：README(总纲) + screener + quant + quote-detail + market + assets + trade = 7 份，覆盖官方全部主要页面域。**

## 四、全局信息补遗（所有 UI 组成员都该知道的）

1. **右侧 Dock 是插件式架构**：24+ 可挂载面板（注册表见 screener.md v2），任何页面右侧都能挂
   个股预览/资讯/信号/资产卡。lb-ui 应把右侧栏做成独立组件 + 面板注册表，而非每页各写一份。
2. **workspace 命令全表**（mainspace 泄漏）：`ActivateMainTab / ActivateTab / CleanWidgets / CloseOthers /
   ResetLayout / ResetAllLayout / ChangeTheme / OpenDeposit / OpenSetTradePassword / CounterInNewTab ...`
   —— 复刻工作区行为时照此清单实现命令。
3. **官方默认配置**（kvstore 实测）：
   - 图表指标：主图 `MA(2)`，副图 `24`，分时副图空
   - 涨跌配色：用户已设 `green_up`（注意：官方默认红涨绿跌，用户改过绿涨——prefs 三选项设计正确）
   - 默认市场区域：`CN`
4. **资讯端点未抓到**：news crate 的 api 走独立域名/接口，MVP 资讯页签可先用空态+占位，
   二期抓包补数据源。
5. **strings 全量缓存**：`/tmp/lb_strings_full.txt`（31.6 万行）+ `/tmp/lb_crates_all.txt`（1892 路径），
   后续任何字段疑问先 grep 这两个文件。

---
*生成：逆向组 2026-11-26；本文件是三张地图的 review 总纲，UI 组入口读这份*

## 五、三轮复查台账

| 轮次 | 方法 | 结果 |
|---|---|---|
| 第一轮 | 三地图交叉对照 | 5 项全局漏项（dock 注册表/news/主题色/trade 缺口/共用组件）→ README+补遗 v2 |
| 第二轮 | 142 crate 逐个核对 | 8 项漏项（P1: grid_trade/message_center；P2: 估值/评级等 10 项并入 quote-detail）→ review-patch.md |
| 第三轮 | AI 域深挖 + P3 文件级确认 | **ai.md 出图**（176 文件）；depth/total_view、indicators/custom、quote_chart/short_sell 等文件级细节回填 quote-detail/trade |

**终态：142 crate 全部定级完毕，页面级漏项清零。**
