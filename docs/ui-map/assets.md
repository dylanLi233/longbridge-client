# 官方资产域（Assets）UI 结构地图

> 来源：Longbridge 桌面客户端二进制逆向，2026-11-26。
> 覆盖：资产总览 / 持仓 / 现金明细 / 当日统计 / 盈亏趋势 / 盈亏排名 / 分红 / 财报日历 —— 8 个子域 28 文件。

## 一、官方工程结构（28 文件，8 crate）

```
crates/portfolio/src/          ← 资产页框架（28 符号）
├── asset_tabs.rs              ← 资产页签（股票/基金/债券…分类tab）
├── currency_select.rs         ← 币种切换（base_currency，实测字段）
├── mask_skeleton.rs           ← 加载骨架屏
├── mask_view.rs               ← 遮罩视图（隐私模式？金额打码）

crates/asset_overview/src/     ← 资产总览（22 符号，6 文件）
├── asset_overview.rs          ← 总览卡
├── total_fortune.rs           ← 总财富（总资产=现金+持仓+在途）
├── overview_detail.rs         ← 总览明细展开
├── fortune_lever.rs           ← 财富杠杆（融资杠杆率）
├── feature_function.rs        ← 功能入口区
└── api.rs

crates/asset_holding/src/      ← 持仓列表（4 文件）
├── asset_holding.rs / row.rs / holding_detail.rs（持仓详情展开）/ build.rs
   字段实测: counter_id / market / adr / holding / average_cost 平均成本 /
   total_quantity / watched_at / price / support_deposit / average_rate /
   base_currency / offer_rate / other_currency（换汇）/
   tied_stocks 关联股票 / stock_notes 股票笔记

crates/cash_details/src/       ← 现金明细（4 文件，15 个 label 实测）
├── cash_detail.rs / cash_details.rs / cash_util.rs / api.rs
   字段实测: total_cash / balance / withdraw_cash 可提 / frozen_buy_cash 冻结 /
   external_amount 外部 / debt_cash 融资欠款 / net_asset 净资产 /
   available_buy_limit / max_buy_limit / init_margin 初始保证金 /
   maintenance_margin 维持保证金 / margin_call 追缴通知

crates/today_statistics/src/   ← 当日统计（3 文件，跨域共享 widget）
├── today_statistics.rs / statistic.rs / api.rs
   字段实测: today_pl / today_pl_percent / today_orders / today_count /
   cost_price / finally_unrealized_pl(_percent) / position_side / hold_ratio

crates/profitloss_trend/src/   ← 盈亏趋势（5 文件）
├── profitloss_trend.rs / total_asset_chart.rs 总资产曲线 /
├── profit_ratio_chart.rs 收益率曲线 / chart_axis.rs / api.rs
   字段实测: earning_yield 收益率 / time_earning_yield 时间加权 /
   simple_earning_yield 简单收益率(累计) / start/current_asset_value /
   current_profit / sum_profit / year_earing_calendar_chart 年度日历图

crates/profitloss_ranking/src/ ← 盈亏排名（3 文件）
├── profitloss_ranking.rs / profit_detail.rs / api.rs
   个股盈亏贡献排名（今日/累计，红绿条）

crates/dividends/src/          ← 分红（5 文件）
├── dividends.rs / dividends_view.rs / dividends_table.rs / dividends_chart.rs / api.rs
   字段实测: dividend_amount / ex_date 除权日 / pay_date 派息日 / freq 频率 /
   dividend_history / detail

crates/earnings_calendar/src/  ← 财报日历（5 文件）
├── panel.rs / grid.rs（日历网格）/ list.rs / stock_popover.rs / api.rs
   字段实测: estimate_eps/revenue 预期 / actual_eps/revenue 实际 /
   event_name / industry / financial_details / empty / load_failed
```

## 二、页面结构推断

```
┌────────────────────────────────────────────────────┐
│ portfolio 框架                                      │
│ ┌──────────────────────────────────────────────┐  │
│ │ asset_overview 总览卡: 总资产大字(币种切换)      │  │
│ │  今日盈亏 / 总盈亏 / 现金 / 冻结 / 在途          │  │
│ │  fortune_lever 杠杆率 · 隐私打码(mask)          │  │
│ ├──────────────────────────────────────────────┤  │
│ │ asset_tabs: [股票] [基金] [债券] [期权]…        │  │
│ ├──────────────────────────────────────────────┤  │
│ │ asset_holding 持仓表:                          │  │
│ │  代码/名称/数量/可卖/成本/现价/市值/盈亏/占比     │  │
│ │  行展开=holding_detail + 现金明细 + 笔记        │  │
│ ├──────────────────────────────────────────────┤  │
│ │ today_statistics 当日统计（跨域共用 widget）     │  │
│ ├──────────────────────────────────────────────┤  │
│ │ profitloss_trend 曲线区: [收益率|总资产] 切换    │  │
│ │  时间加权/简单收益率 + 年度日历图                │  │
│ ├──────────────────────────────────────────────┤  │
│ │ profitloss_ranking 盈亏排名（个股贡献条形）      │  │
│ ├──────────────────────────────────────────────┤  │
│ │ dividends 分红记录(表+图)  | earnings_calendar  │  │
│ └──────────────────────────────────────────────┘  │
└────────────────────────────────────────────────────┘
```

## 三、数据接口对照（全部已抓包 ✅，lb-client 部分已封装）

| 数据 | 端点（实测抓包） | lb-client |
|---|---|---|
| 持仓明细 | `/v6/portfolio/detail`（144 次/日，最高频） | ✅ 已封装 portfolio() |
| 自选分组 | `GET /v7/watchlist/groups/all`（34 次/日） | ✅ 已封装 watchlist() |
| 持仓分组 | `GET /v8/watchlist/groups/holdings`（34 次/日，v8 新接口） | ❌ 待封装 |
| 画线同步 | `GET /watchlist/draw_shapes`（42 次/日——图表画线云同步） | ❌ 二期（画线工具） |
| 资金 | `/v5/portfolio/cash`（133 次） | ❌ 待封装 |
| 资产分布 | `/v2/portfolio/asset/distribution`（134 次） | ❌ 待封装 |
| 现金明细字段 | AssetCashLabelsDetail 等 struct（二进制符号） | — |
| 分红/财报 | 官方独立端点（dividends/earnings_calendar api.rs） | ❌ 二期 |
| 当日统计 | 同 `/v6/portfolio/detail` 数据源 | ✅ |

> 注意字段串 `margin_call / init_margin / maintenance_margin`：官方现金卡含**融资风险区**，
> 我们的 paper trading（lb_papertrading）账户同样适用。

## 四、复刻映射

| 官方模块 | lb-ui 现状 | gpui-kit 参考 |
|---|---|---|
| portfolio 框架 + asset_tabs | ✅ pages/assets.rs（57KB 已有骨架） | `tab_story.rs` |
| asset_overview 总览卡 | assets.rs 内已有 | `description_list_story.rs` |
| mask_skeleton 骨架屏 | ? | gpui skeleton 常见模式 |
| asset_holding 持仓表 | ✅ 已有（对照 79 字段） | `data_table_story.rs` |
| cash_details 现金明细 | 检查 assets.rs 是否含 15 label | `description_list_story.rs` |
| today_statistics | 无（注意 market 页也要用 → 做成共用组件） | `description_list_story.rs` |
| profitloss_trend 曲线 | 无 | `chart_story.rs`（收益率+总资产双曲线+年度日历图） |
| profitloss_ranking | 无 | 条形排名（chart_story 变体） |
| dividends | 无 | `data_table_story.rs` + `chart_story.rs` |
| earnings_calendar | pages/earnings.rs 骨架 | `calendar_story.rs`（官方就是 grid 日历 + popover） |

## 五、给反重力的 Prompt 模板

```
按官方 Longbridge 资产页复刻（附截图）：

1. 总资产卡：总资产大字（支持币种切换 CNY/HKD/USD）+ 今日盈亏 + 隐私打码切换 +
   功能入口（入金/出金/换汇）；融资账户显示杠杆率与保证金区
   （初始保证金/维持保证金/追缴通知 margin_call）
2. 资产分类 tab：股票/基金/债券/期权（MVP 只做股票）
3. 持仓表：代码/名称/数量/平均成本/现价/市值/今日盈亏/持仓盈亏(+%)/占比；
   行展开显示持仓详情（含 stock_notes 笔记、tied_stocks 关联）
   数据: /v6/portfolio/detail（lb-client 已封装）
4. 现金明细卡：总现金/可用/冻结/可提/欠款/净资产/购买力上限
5. 当日统计组件（与市场页共用）：今日盈亏/订单数/各持仓当日贡献
6. 盈亏趋势：收益率曲线（时间加权 vs 简单累计切换）+ 总资产曲线 + 年度盈亏日历图
7. 盈亏排名：个股盈亏贡献条形排名（今日/累计切换，红绿条）
8. 分红记录 + 财报日历（grid 日历 + 点弹个股财报 popover: 预期/实际 EPS与营收）

技术约束：
- 在现有 lb-ui/src/pages/assets.rs 骨架上补齐；骨架屏 mask_skeleton 模式加载
- 曲线用 gpui-kit chart_story；日历用 calendar_story；表格用 data_table_story
- 红涨绿跌 prefs::change_color；大字号偏好保持
- 盈亏字段注意 finally_unrealized_pl（最终未实现）与 today_pl（当日）语义区分
```

---
*生成：逆向组 2026-11-26；数据源：`/tmp/lb_crates_all.txt` + `/tmp/lb_strings_full.txt`*
