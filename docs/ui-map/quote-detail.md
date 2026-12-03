# 官方个股详情页（Quote Detail）UI 结构地图

> 来源：Longbridge 桌面客户端二进制逆向（符号表 + 字符串表），生成于 2026-11-26。
> 这是用户停留时间最长的页面：图表 + 报价 + 盘口 + 财务/股东/期权/社区多页签。

## 一、官方工程结构

### 主页容器：quote_detail（16 文件）

```
crates/quote_detail/src/
├── quote_detail.rs           ← 页面容器
├── view.rs                   ← 主视图（页签框架）
├── quote_changes.rs          ← 涨跌区（17 处符号，页内最重：价格大字+涨跌幅+涨跌家数）
├── pinned_board.rs           ← 置顶板块条（7 处符号）
├── fields.rs                 ← 报价字段定义
├── helper.rs                 ← 工具
├── api.rs                    ← 数据接口
├── like_button.rs            ← 点赞按钮
├── company_schedule.rs       ← 公司日程（财报日/分红日）
├── price_comparison.rs       ← 价格对比（多市场比价）
├── dual_securities.rs        ← 双柜台证券（港股人民币/港币柜台切换）
├── underlying_stock.rs       ← 正股跳转（轮证/期权 → 正股）
├── ah.rs                     ← A/H 溢价对照
└── adr/                      ← ADR 子模块（美国存托凭证）
    ├── adr.rs / details.rs / conversion.rs
```

### 页签子系统（相邻 crate，同一页面框架内）

| crate | 文件数 | 内容 |
|---|---|---|
| `chart` | 38 | K线图主体（指标/画线/洞察条/成交分布 cyq/分时回放/手势缩放/子图联动） |
| `financial` | 24 | 财务：财报(earnings+趋势图)、关键指标(key_indicators+key_chart)、营收构成(4图表2表)、股东回报 |
| `shareholder` | 12+ | 股东：主要股东/机构/内部人(insiders+holdings+trades)/股东图表 |
| `option_chain` | 15 | 期权链：日期条/ T 型报价表(cross+delegate)/策略计算(strategy/calc)/设置 |
| `discussion` | 22 | 社区讨论：卡片/评论/作者/热榜 |
| `wiki` | 12 | 公司概况：简介/管理层/相关证券/ETF文档 |

## 二、页面结构推断

```
┌──────────────────────────────────────────────────────┐
│ pinned_board（置顶自选板块条）                          │
├──────────────────────────────────────────────────────┤
│ quote_changes（价格区 17符号）                         │
│  ┌────────────┬──────────────────────────────┐      │
│  │ 最新价大字   │ 涨跌幅/涨跌额/五分钟涨速        │      │
│  │ 买卖盘价    │ 十日/廿日/年内各周期涨跌对照      │      │
│  └────────────┴──────────────────────────────┘      │
├──────────────────────────────────────────────────────┤
│ chart（K线图区，默认显示；官方默认配置已提取↓）          │
│  主图指标: MA (kLineMainIndicators=["2"])             │
│  副图指标: kLineDeputyIndicators=["24"]               │
├──────────────────────────────────────────────────────┤
│ 页签: 图表 | 财务 | 股东 | 期权链 | 讨论 | 公司概况      │
│ （company_schedule 公司日程贴在报价区附近）              │
└──────────────────────────────────────────────────────┘
```

## 三、报价字段全集（二进制 StockDetail 结构串，79 字段实测提取）

**核心行情区**：`last_done 最新价 / prev_close 昨收 / pretrade_close 盘前收 / open high low / market_high market_low / highest lowest / volume turnover / turnover_rate 换手 / volume_rate 量比 / market_cap 总市值`

**涨跌对照族**（quote_changes 卡）：`five_minutes_rise 五分钟涨速 / ten_day / twenty_day / one_week / one_month / six_month / one_year / three_year / prev_year_close`（各周期涨跌幅）

**估值族**：`eps / eps_ttm / eps_forecast / bps / dps / dividend_yield 股息率 / pe(计算)`

**股本族**：`total_shares / circulating_shares 流通股 / hk_shares 港股股本 / ipo_price`

**特色字段**：`ah_premium AH溢价 / limit_down 跌停 / period_backward_adj_factor 后复权因子 / ticker_size 最小价位 / stock_derivatives 衍生品标记 / first_kline_timestamp`

**盘口族**：`bid_depths / ask_depths / bid_brokers / ask_brokers（经纪队列）`

**状态族**：`trade_status 交易状态(查表转文字) / sub_status / delay_status 延时行情标记 / support_overnight 夜盘支持 / has_pre_post 美股盘前盘后`

## 四、图表区细节（chart crate，38 文件——复刻重点）

- **指标体系**：主图指标（MA等）+ 副图指标（官方默认 ID：主图"2"、副图"24"）
- **cyq.rs** = 筹码分布（成本分布图）
- **insight/** = 洞察条（marks 标记 + ruler 标尺 + popover 弹出 + strip 贴条）
- **drawing/** = 画线工具（浮动工具栏、锁定、趋势线等）
- **gesture + axis_zoom + sub_chart_resize** = 手势缩放/十字轴/主副图联动
- **history_timeshare** = 历史分时回放
- **activity / blink_point / markers / overlay / interval_statistics** = 成交活跃点/闪烁点/标记/叠加层/区间统计

> ⭐ **完整图表设置面板 40+ 配置项已提取**（review-patch-5.md §一）：主/副/分时指标、复权、
> 小数位、柱宽、涨跌样式、订单点/持仓成本线/筹码分布(CYQ)/历史分时入口/盘前盘后夜盘K线、
> 完整色板（crossline/lastPrice/prevClose/timeShare 全家/蓝绿紫黄青）、市场分时样式
> （marketCNTimeLineStyle vs marketOtherTimeLineStyle——A股分时与港美渲染不同）。
> **画线云同步端点** `/watchlist/draw_shapes`、**活跃度K线** `/v2/stock/activity/klines`、
> **自定义指标上报** `/v1/indicator/update_user_indicator` 端点名已锁。

## 五、数据接口（lb-client 全部已就绪 ✅）

| 数据 | 接口 | 状态 |
|---|---|---|
| K线 | `/v3/quote/kline`（REST proto，桌面端同款） | ✅ 今晚已通，三市场 PASS |
| 实时报价/盘口 | WSS Subscribe（PushQuote/PushDepth cmd=101/102） | ✅ |
| 经纪队列 | `/v1/quote/brokers` | ✅ |
| 资金流 | `/v1/quote/flow/detail + minutes + kline` | ✅ |
| 分时 | `/v5/quote/stock/timeshares?counter_id=IX/SH/000001&trade_session=0` | 已抓包，待封装 |
| 成交明细 | WSS QueryTrade(17)/PushTrade(104) | 命令已探活 |
| 公司日程/财务 | 官方走独立端点（financial crate api.rs），MVP 可后置 | 待逆向 |

## 六、复刻映射（gpui-kit / lb-ui 现状）

| 官方模块 | lb-ui 现状 | gpui-kit 参考 |
|---|---|---|
| quote_changes 价格区 | workspace 底栏已有 change_color | `chart_story.rs` |
| chart K线区 | `panels/chart.rs`（75KB，已有骨架） | `chart_story/` 目录 |
| 盘口 | `panels/depth.rs`（已有） | — |
| 财务页签 | `pages/earnings.rs`（已有骨架） | `description_list_story.rs` |
| 股东/期权链/讨论/概况 | **无** | `data_table_story.rs` / `tab_story.rs` |
| **估值卡** valuation(8文件): current/historical_valuation 现值+历史估值 / industry_comparison 行业对比 / peer_comparison 同业对比(动态文案) | 无 | 二期页签 |
| **分析师评级** ratings(6文件): rating_view / performance(评级表现表) + analysis crate: analyst_forecast(评级预测/历史评级) | 无 | 二期页签 |
| **分析聚合** analysis(7文件) | 无 | 二期页签 |
| **资金流历史** capital_flow widget | **数据已有**(flow_*) | 二期页签 |
| **关键统计/做空** key_statistics/quote_shorting | 无 | 二期页签 |
| 相关产品 related_product(5)/期权异动 option_unusual_activity(5)/轮证 warrant(5) | 无 | 二期 |
| 期权链日期端点 `/v4/gemini/optionchain-date-list`（option_analysis 域） | 无 | 二期（端点名已锁） |
| **全景盘口** depth/total_view(8文件): bbo_line/total_view_chart/market/order/gear档位 | 无 | 二期（现 depth 面板已有基础十档） |
| **自定义指标** indicators(6文件): custom_indicators 自定义指标/introduce 介绍/modal/settings | 无 | 二期（图表指标库，官方 kvstore 默认 MA+24 已知） |
| **做空图表** quote_chart/short_sell(4文件): 做空比率/持仓比/列表 + distribution/flow_history/flow_real_time | 无 | 二期（资金流数据 lb-client 已有） |

## 七、给反重力的 Prompt 模板（直接可用）

```
按官方 Longbridge 个股详情页复刻（附截图）：

顶部结构（单页，非路由跳转）：
1. 置顶板块条：自选分组横向滚动
2. 价格区：最新价大字（红涨绿跌）+ 涨跌幅/涨跌额 + 五分钟涨速；
   右侧折叠卡：各周期涨跌对照（5分/10日/20日/周/月/半年/年/3年）
3. K线图：主图MA + 副图成交量/MACD，周期切换(1m/5m/15m/30m/60h/日/周/月)，
   十字光标 + OHLC 浮层；数据走 lb-client klines_proto
4. 报价信息表（两列网格）：昨收/今开/最高/最低/换手/量比/市值/EPS/股息率/52周高低/AH溢价...
5. 盘口十档 + 经纪队列（港股）
6. 底部页签：财务 | 股东 | 期权链 | 讨论 | 概况（MVP 先做财务+概况，其余占位）

技术约束：
- gpui-kit 0.11 组件；图表在现有 panels/chart.rs 上扩展（勿重写）
- 实时价走 QuoteStoreHandle 订阅事件流；K线走 klines_proto；盘口走 depth 事件
- 延时行情标记(delay_status)、交易状态(trade_status 查表转文字)必须显示
- 红涨绿跌 prefs::change_color；大字号偏好保持
```

---
*生成：逆向组 2026-11-26；数据源：`/tmp/lb_crates_all.txt` + `/tmp/lb_strings_full.txt`（31.6万行全量字符串）*
