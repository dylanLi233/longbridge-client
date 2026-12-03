# 官方市场页（Market）UI 结构地图

> 来源：Longbridge 桌面客户端二进制逆向（符号表 + 字符串表），2026-11-26。
> 页面定位：行情首页——指数概览 + 热力图 + 涨跌分布 + 行业趋势 + 自选监测 + 当日统计 + 资讯/讨论。
> **页面本身也是 Dock widget 架构**（7 个 widget 拼装，注册串实测提取）。

## 一、官方工程结构（14 文件）

```
crates/market/src/
├── market.rs                 ← 页面容器
├── tabs.rs                   ← 市场切换（selected_region: CN/HK/US/SG，kvstore 实测）
├── indices/
│   ├── indices.rs            ← 指数区（8 符号）
│   └── market_indices.rs     ← 指数列表（6 符号；indices_fields_* 55 个字段键、274 处 indices 引用）
├── heatmap/                  ← 热力图（17+9+7 符号，页面视觉中心）
│   ├── heatmap.rs / display.rs / treemap.rs（树图算法）
│   ├── color.rs              ← 热力配色（对接主题 heatmap_* 渐变族）
│   ├── helper.rs / api.rs
├── industry_trend/
│   ├── industry_trend.rs     ← 行业趋势（10 符号）
│   └── api.rs
├── market_monitor/
│   ├── market_monitor.rs     ← 自选监测列表（24 符号，页面最重组件）
│   └── api.rs
└── trend_distribution.rs     ← 涨跌分布（riseandfall_index_*）
```

## 二、页面 = 7 个 widget 的拼装（官方注册串实测）

```
widget_market_monitor | widget_trend_distribution | widget_heatmap |
widget_today_statistics | widget_market_indices | widget_industry_trend |
widget_news | widget_discussion
```

→ **与右侧 Dock 注册表同一架构**：市场页是 widget 网格（可增删/拖拽），不是写死布局。
复刻时 lb-ui 应做成"widget 面板流"，默认顺序按官方：指数 → 热力图 → 涨跌分布 → 自选监测 → 行业趋势 → 当日统计 → 资讯 → 讨论。

## 三、各 widget 细节

### 1. market_indices 指数区
- 索引键 `indices_index_*`（19）+ 字段键 `indices_fields_*`（**55 个字段**，官方指数支持字段极全）
- 市场徽标：`market_au/ca/de/hk/jp/my/osl/sg/sh/sz/uk/us`（13 市场，MVP 取 sh/sz/hk/us）
- 数据：mock 已有 `IX/SH/000001、IX/SZ/399001/399006、IX/HK/HSI/HSTECH、IX/US/.DJI/.IXIC/.SPX、IX/SG/STI`

### 2. heatmap 热力图（treemap 布局）
完整设置项（官方用户可调维度，全部实测）：

| 维度 | 官方选项 |
|---|---|
| `heatmap_size_by` 面积 | `market_cap 总市值` / `mono 等分` |
| `heatmap_title` 标签 | `symbol 代码` / `name 名称` / `none` |
| `heatmap_value` 数值 | `price 现价` / `none` |
| `heatmap_color_by` 颜色 | `change 涨跌幅` / `ytd 年初至今` |
| `heatmap_group_by` 分组 | `sector 行业` / `none` |
| `heatmap_scheme` 配色方案 | `classic` / `color_blind 色盲友好` / `monochrome 单色` |

数据端点（已抓包）：`/market/concept`（6836 次调用，最高频接口）、`/newmarket/revision/rank/pc/list`（670）、`/v2/newmarket/global/industry`（255）、`/newmarket/show`（594）
配色：`heatmap_rise/fall × 4 档渐变 + neutral`（主题 token 见 README §一）

### 3. trend_distribution 涨跌分布
- 键族 `riseandfall_index_*`；涨跌家数柱状/条形分布
- 配色同 rise/fall token

### 4. market_monitor 自选监测（24 符号，最重）
- 自选标的实时监测表（复用 QuoteStore 推送 + data_table）
- 键 `market_monitor_index_*`（12 个列配置键）

### 5. industry_trend 行业趋势
- 子模块键：`industry_overview / industry_comparison(15) / industry_ranking(9) / industry_median / industry_rank`
- 行业字段含完整报价族（industry_counter_id/name + last_done 族 + market_cap…）
- 端点：`/v2/newmarket/global/industry`

### 6. today_statistics 当日统计（跨域共享 widget，资产页也用）
- 实测字段串：`today_pl 当日盈亏 / today_pl_percent / today_orders 今日订单 / today_count`
- 持仓明细族：`cost_price 成本价 / finally_unrealized_pl 最终未实现盈亏(+percent) / position_side / hold_ratio 持仓占比 / market_ratio`
- 键 `today_statisticsfooterbar_timezone_*`（时区标注）

### 7. news / discussion widget
- 见 screener.md v2 补遗（news crate 3 文件 + flash 键族）；discussion crate 22 文件

## 四、数据接口对照（lb-client 现状）

| 数据 | 端点 | 状态 |
|---|---|---|
| 指数区 | `GET /market/indexes`（**当日实调 36 次，市场页指数数据源**） | ❌ 待封装 |
| 板块 logo | `GET /newmarket/aggregate/logo`（35 次，板块图标聚合） | ❌ 待封装 |
| 概念成分 | `GET /market/concept_stocks`（30 次） | ✅ lb-client 已封装 concept_stocks |
| 概念列表 | `GET /market/concept`（昨日 6836 次，最高频） | ❌ 待封装 |
| 涨跌榜 | `GET /newmarket/revision/rank/pc/list`（4 次） | ❌ 待封装 |
| 行业 | `GET /newmarket/show_industry`（3 次）+ `/v2/newmarket/global/industry` | ✅ show_industry 已封装 industry() |
| 行业筛选配置 | `GET /v1/calc/filter/industry/config` | ❌ 待封装 |
| 涨跌列表 | `/v1/quote/change/list` | ✅ 已封装 change_list |
| 指数实时 | WSS 订阅 IX/* | ✅ subscribe 已通 |

> 端点频次为 2026-11-25/26 两日日志实测，频率即重要性——`market/indexes` 与 `concept` 是市场页首选接入对象。

## 五、复刻映射

| 官方 widget | lb-ui 现状 | gpui-kit 参考 |
|---|---|---|
| market_indices | workspace 底栏已有指数跑马灯（雏形） | `chart_story.rs` |
| heatmap/treemap | **无** | 无现成 treemap → 需自绘（gpui 画矩形递归切分，官方 treemap.rs 同思路） |
| trend_distribution | 无 | `chart_story.rs` 柱状 |
| market_monitor | ✅ panels/watchlist.rs 近似 | `data_table_story.rs` |
| industry_trend | 无 | `data_table_story.rs` |
| today_statistics | 无（资产页可共用） | `description_list_story.rs` |
| news/discussion | 无 | 占位 |

**MVP 建议顺序**：market_indices（已有雏形）→ market_monitor（复用 watchlist 表）→ trend_distribution → heatmap（treemap 自绘是唯一难点，可二期）→ today_statistics（资产页共用）→ news/discussion 占位。

## 六、给反重力的 Prompt 模板

```
按官方 Longbridge 行情页复刻（附截图）。页面为 widget 网格拼装（可增删面板），默认含：

1. 指数区：沪深(上证000001/深成399001/创业板399006)+港股(恒指/恒生科技)+美股(道指/纳指/标普)，
   每指数卡片显示 名称/点位/涨跌幅(红涨绿跌#FF3A75/#76BA53)，点击跳详情
2. 涨跌分布：当前市场涨/跌家数分布柱状图
3. 自选监测表：用户自选标的实时表（代码/名称/最新价/涨跌幅/换手/市值），实时推送更新
4. 行业趋势：行业列表(名称/涨跌幅/领涨股)，可展开行业对比(median/排名)
5. 当日统计卡：当日盈亏/今日订单数/持仓占比（与资产页共用组件）
6. 热力图（可二期）：treemap 布局，面积=市值/等分，颜色=涨跌/YTD，
   分组=行业/无，配色方案=经典/色盲/单色（设置面板六维度）
7. 资讯/讨论：占位空态

技术约束：
- 页面用 widget 面板流架构（可挂载/增删），不要写死布局——官方即 dock widget 体系
- 表格用 data_table_story，实时数据走 QuoteStoreHandle 订阅
- 指数/涨跌数据: lb-client change_list + WSS 订阅；热力图成分走 /market/concept（待封装）
- 红涨绿跌 prefs::change_color；市场区域切换 CN/HK/US 沿用 selected_region 概念
```

---
*生成：逆向组 2026-11-26；数据源：`/tmp/lb_crates_all.txt` + `/tmp/lb_strings_full.txt`*
