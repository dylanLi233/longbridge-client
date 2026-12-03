# UI 地图 Review 补丁 · 第二轮漏项（v3）

> 2026-11-26 第二轮全面复查。方法：142 crate × 逐个核对 7 份地图 → 定级 → 补录。
> 定级标准：**P1 = MVP 页面域/地图已覆盖页面缺的模块；P2 = 个股详情页签级（已在 quote-detail.md 声明"二期"）；P3 = 独立功能页（二期立项）**。
> 本轮新发现 8 项，其中 2 项属于 **P1 级重大遗漏**（此前完全没进地图）。

---

## 🔴 P1-1：网格交易 `crates/grid_trade/`（14 文件，513 处字符串，153 个专属 i18n 键）

**此前状态：7 份地图都没提**。它是独立页面级功能（下单 → 网格参数 → 持仓监控），不是 trade 子模块。

实测功能键（部分）：`grid_trade_submit(_replace) / grid_trade_session / grid_trade_range_to /
grid_trade_base_price / grid_trade_min_price / grid_trade_max_price / grid_trade_min_position /
grid_trade_quantity / grid_trade_multiple / grid_trade_if_fall / grid_trade_if_rise /
grid_trade_trailing_buy / grid_trade_trailing_sell / grid_trade_trigger(_condition/_spread/_note) /
grid_trade_unsupported_stock / grid_trade_sessiontrade / grid-limit-event / grid-sell-choice`

字段串实测：`trigger_orders / history_id / suspend_reason / reason / replace / exceptionable`
→ 有**触发单历史/暂停原因/改单**完整生命周期。

**复刻归属**：二期蓝图，建议并入 trade.md（同属下单体系）。市场标签 `grid-trade-shortsell` 等。

## 🔴 P1-2：消息中心 `crates/message_center/`（6 文件，144 处引用）

**此前状态：没提**。顶栏铃铛 → 消息中心页（全系统通知聚合）。

实测键：`message_center_all / message_center_back / message_center_bell_tooltip`（铃铛 tooltip）
相关：`announcements` crate（2 文件，公告）——消息中心的内容源之一。

**复刻归属**：MVP 可做铃铛图标 + 空态页；数据源走抓包 `/v2/message/get`（已有 mock，100 次调用）。

## 🟡 P2 级补录（并入 quote-detail.md 的"页签二期"清单）

| crate | 文件 | 内容 | 证据 |
|---|---|---|---|
| `valuation` | 8 | 估值分析卡 | dock 注册表 `valuation_analysis` |
| `analysis` | 7 | 分析（AI 分析聚合） | dock 注册表 |
| `ratings` | 6 | 分析师评级 | dock 注册表 `analyst_rating`；`analyst_forecast` |
| `capital_flow` | （widget） | 资金流历史 | dock 注册表 `capital_flow_history`；**注意：lb-client 已有 flow_* 接口** |
| `key_statistics` | （widget） | 关键统计 | dock 注册表 |
| `quote_shorting` | （widget） | 做空数据 | dock 注册表 |
| `warrant` | 5 | 轮证详情 | trading 域关联 |
| `related_product` | 5 | 相关产品（正股↔轮证↔ADR） | quote_detail::underlying_stock 呼应 |
| `option_unusual_activity` | 5 | 期权异动 | `activity_ranking.rs` |
| `option_calculator` / `option_strategy` / `option_analysis` | 1+3+3 | 期权计算器/策略/分析 | option 域补全 |
| `indicators` | 6 | 指标（图表指标库） | chart.md（quote-detail.md 图表节）已含 |
| `dividends/earnings_calendar` | 5+5 | 个股分红/财报日程 | quote-detail 已声明，assets.md 亦有 |

## 🟢 P3 级（跨页面组件，README §二已述，补细节）

| crate | 文件 | 说明 |
|---|---|---|
| `grid` 相关（见上） | — | — |
| `insight_push` | 1 | 图表洞察推送（chart insight 的服务端推送） |
| `stock_reminder` | 1 | 提醒（自选提醒弹窗） |
| `trading_shortcuts` | 5 | 交易快捷键面板 |
| `trade_window` | 2 | 独立交易小窗（从详情页弹出的下单窗） |
| `order` / `order_export` | 10+2 | 订单数据模型 + 订单导出（CSV） |
| `quotes` / `quote_chart` | 2+10 | 报价工具/图表组件（lbcharts 之外的封装层） |
| `table_settings` / `outline` | 1+1 | 表格列设置/大纲 |
| `counter_search` | 3 | 标的搜索（全局 ⌘K 的一部分） |
| `social_im` | 4 | 社区 IM |
| `broker` | 2 | 经纪队列组件（面板已用） |
| `status_bar` / `title_bar` | 3 | 状态/标题栏 |

## ✅ 复查确认无遗漏的大类

- **数据层/非页面 crate**（vm/nsh-*/compiler/parser/proto/base/component/uikit/lbcharts/database/migration/network/feature_flag/tenant/theme/keymap...）：非 UI 地图范畴，无需出图
- **系统功能**（about/audio/auto_update/browser/captcha/collect_log/docgen/lsp/tracker/visitor/audio）：工程基建，跳过
- **chat/agent/ai_panel/chat_widgets/chat_view（197 文件）**：官方 AI 助手域。**建议**：我们 lb-ui 已有 ai_panel 骨架，二期可出 `ai.md`（AI 面板是官方一大卖点，含 artifact_preview/chart_scene 75 文件可视化体系）
- **login（28）**：已通，无需图
- **vm（304）**：ViewModel 层，跨页面共享——字段已分散在各页地图

## 📌 修订后的地图体系（8 份）

```
README.md            总纲（含本轮 P1/P2/P3 漏项表）
screener.md v2       quant.md            quote-detail.md
market.md            assets.md
trade.md             ← 二期蓝图（建议把 grid_trade 并入）
[二期待出] ai.md     ← AI 助手域 197 文件（官方核心卖点，含图表可视化体系）
```

## 给 UI 组的执行优先级（结合漏项定级）

1. **MVP 内**：消息中心铃铛+空态（半天）→ 资讯页签空态 → 按现有 6 张图施工
2. **个股详情二期页签**（P2 全部）：valuation/analysis/ratings/capital_flow/key_statistics（其中 capital_flow 的数据端点 lb-client 已有！）
3. **交易二期**（P1-1 + trade.md）：grid_trade 与 trade 域合并立项，先逆向下单 API
4. **AI 域**（ai.md 待出）：官方差异化卖点，建议排在交易之后

---
*生成：逆向组 2026-11-26 第二轮 review；数据源：`/tmp/lb_crates_all.txt`（142 crate）+ `/tmp/lb_strings_full.txt`（31.6万行）*
