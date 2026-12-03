# 官方选股器（Screener）UI 结构地图

> 来源：Longbridge 桌面客户端二进制逆向（符号表 + 字符串表），生成于 2026-11-26。
> 用途：给 UI 组/反重力的**确定性复刻蓝图**——不再是截图猜像素，而是按官方真实模块结构搭建。

## 一、官方工程结构（客户端二进制泄漏的真实源码路径）

官方选股器由 **2 个 crate、17 个源码文件**组成：

```
crates/screener/src/          ← 选股器主体（14 文件）
├── home.rs                   ← 首页：我的筛选列表 + AI 推荐入口 + 空态
├── panel.rs                  ← 主面板容器（37 处符号引用，页面骨架）
├── model.rs                  ← 数据模型（筛选条件/结果集/状态机）
├── api.rs                    ← 数据接口层（22 处符号引用）
├── results.rs                ← 结果表格页（19 处符号引用）
├── ai_card.rs                ← AI 选股卡片（AI 入口推荐位）
├── range_chart.rs            ← 区间图（结果分布/收益区间，10 处符号）
├── pl_calc.rs                ← 盈亏计算（P/L calc）
└── filter_form/              ← 筛选表单（6 文件，表单子系统）
    ├── form.rs               ← 表单主体（13 处符号）
    ├── widgets.rs            ← 表单控件（25 处符号，自定义 widget）
    ├── applied.rs            ← 已应用条件回显条
    ├── indicators.rs         ← 技术指标条件
    ├── range.rs              ← 数值范围控件（min/max）
    └── tech.rs               ← 技术选股条目

crates/ai_panel/src/          ← AI 面板侧的选股入口（2 文件）
├── screener.rs               ← AI 面板里的选股 tab
└── screener_cards.rs         ← AI 选股卡片组
```

**符号引用密度排名**（= 代码复杂度/重要性）：
`panel(37) > filter_form::widgets(25) > api(22) > results(19) > form(13) > range_chart(10) = home(10)`

→ 复刻精力分配：**面板骨架 + 筛选表单控件占 60%**，结果表格 20%，首页/AI 卡 20%。

## 二、页面结构推断（依据模块 + i18n 键）

```
┌─────────────────────────────────────────────────┐
│ panel.rs（容器）                                  │
│ ┌───────────┬─────────────────────────────────┐ │
│ │ home.rs   │ results.rs（选中筛选器后）        │ │
│ │           │ ┌─────────────────────────────┐ │ │
│ │ 我的筛选   │ │ applied.rs 已应用条件条       │ │ │
│ │ 列表      │ ├─────────────────────────────┤ │ │
│ │           │ │ DataTable 结果表格            │ │ │
│ │ AI 推荐   │ │ col: 代码/名称/最新价/涨跌幅   │ │ │
│ │ ai_card   │ │ range_chart.rs 分布区间图     │ │ │
│ │           │ │ pl_calc 盈亏计算列            │ │ │
│ └───────────┴─┴─────────────────────────────┴─┘ │
└─────────────────────────────────────────────────┘
        筛选编辑态：filter_form（form + widgets + range + indicators + tech）
```

## 三、官方功能清单（81 个 i18n 键反推，全部实测提取）

### 首页（home）
| i18n 键 | 功能 |
|---|---|
| `screener_title` / `screener_home_desc` | 页面标题 + 描述文案 |
| `screener_recommended` | 推荐筛选器列表 |
| `screener_ai_create` | AI 创建筛选器按钮 |
| `screener_custom` | 自定义筛选器 |
| `screener_enter` | 进入筛选器 |
| `screener_delete` / `screener_delete_confirm(_desc)` | 删除 + 二次确认 |
| `screener_rename` | 重命名 |
| `screener_updated_at` / `screener_updated_label` | 更新时间显示 |

### 筛选表单（filter_form）
| i18n 键 | 功能 |
|---|---|
| `screener_filters` | 筛选条件区 |
| `screener_applied_conditions` | 已应用条件摘要 |
| `screener_clear_all` / `screener_clear_all_confirm` | 清空全部 + 确认 |
| `screener_min_placeholder` / `screener_max_placeholder` | 范围输入（对应 filter_form/range.rs） |
| `screener_all` | 全部选项 |
| `screener_reset_confirm_title(_desc)` | 重置确认 |
| 指标条件 | 对应 `filter_form/indicators.rs` + `tech.rs` |

### 结果页（results）
| i18n 键 | 功能 |
|---|---|
| `screener_result_title` | 结果标题 |
| `screener_stocks_found` | "找到 N 只股票" |
| `screener_selected_count` / `screener_stocks_selected` | 多选计数 |
| `screener_col_code` / `screener_col_name` | 表格列：代码/名称 |
| `screener_add_to_watchlist` / `screener_add_watchlist` | 加入自选 |
| `screener_stock` | 个股跳转 |

### 保存/管理
| i18n 键 | 功能 |
|---|---|
| `screener_save` / `screener_save_as_new` / `screener_save_to_existing` | 保存三态 |
| `screener_save_success` / `screener_save_failed` | 保存结果提示 |

### AI 风险提示
| i18n 键 | 功能 |
|---|---|
| `screener_risk` / `screener_risk_low` / `screener_risk_med` / `screener_risk_high` | AI 结果风险分级 |

## 四、数据接口（api.rs + 已抓包 mock 数据对照）

客户端 `screener::api::` 有 22 处符号。已抓包的候选端点（mock_responses.json）：
- `/v1/quote/quant/strategies` — 策略列表
- `/v1/quote/quant/signal_alerts` + `/triggers` — 信号提醒
- `/v1/quote/quant/backtestes` — 回测

> ⭐ **筛选执行引擎已实锤（2026-11-26 第五轮，当日日志差集发现）**：
> - `POST /v1/calc/filter/ai/search` —— AI 选股搜索
> - `GET /calc/screener/ai/user/strategy` —— 用户 AI 策略
> - `GET /v1/calc/filter/indicator|industry|tag/config` —— 筛选维度配置（指标/行业/标签）
> 归属 crate：`screener/panel.rs`（符号上下文归因）。二期逆向此 5 端点即得完整筛选能力，**无需再找**。

## 五、复刻映射到 lb-ui 现有代码

我们已有 `lb-ui/src/pages/screener.rs`（94KB，10 个渲染函数骨架）。
对照官方结构，建议的反重力任务分解：

| 官方模块 | lb-ui 对应 | gpui-kit 参考 story |
|---|---|---|
| `panel.rs` | `screener.rs` 主容器 | `dock_story.rs`（左右分栏） |
| `home.rs` | 首页列表 | `list_story.rs` |
| `filter_form/*` | 筛选表单 | `form_story.rs` + `input_story.rs` |
| `results.rs` | 结果表 | **`data_table_story.rs`**（官方同款 DataTable） |
| `range_chart.rs` | 分布图 | `chart_story.rs` |
| `ai_card.rs` | AI 卡片 | `avatar_story.rs` + `badge_story.rs` |

## 六、给反重力的 Prompt 模板（直接可用）

```
按官方 Longbridge 选股器的真实结构复刻页面（附截图）：

结构（逆向自官方二进制）：
- 主容器 = 面板骨架（左右分栏：左侧筛选器列表 + 右侧结果区）
- 左侧：我的筛选列表（推荐 + 自定义分组，含重命名/删除确认/更新时间）
- 右侧结果区：已应用条件条 + DataTable（列：代码/名称/最新价/涨跌幅，红涨绿跌）
  + "找到 N 只股票" 计数 + 多选后加入自选
- 筛选编辑：条件表单（数值 min/max 范围输入、指标条件、已应用条件回显）
- AI 入口：AI 创建卡片 + AI 结果风险分级（低/中/高徽标）

技术约束：
- 用 gpui-kit 0.11 组件（DataTable 参考 gpui-kit/crates/story/src/stories/data_table_story.rs）
- 在现有 lb-ui/src/pages/screener.rs 骨架上改，配色用 prefs.rs 的 change_color
- 大字号偏好保持（用户已确认非 bug）
```

---
*生成：逆向组 2026-11-26；数据源：`/tmp/lb_crates_all.txt`（1892 路径全量）*

---

## ⭐ 补遗 v2（2026-11-26）：右侧个股预览面板（截图对照后补齐）

**结论先行**：你发现的"行情 | 资讯切换栏 + H/A 关联条"确实不在本图 v1 里——
它**不属于 screener crate**，而是主工作区右侧 Dock 的跨页面挂载 widget。
已从二进制证实并补全：

### 官方归属（逆向证据）

- 右侧个股预览面板 = `crates/mainspace/src/workspace.rs` 的 **dock 可挂载 widget 体系**
  （`base/src/dock/` + `component/src/dock/` 提供 DockArea/tab_group 框架，24+ 个可挂载面板）
- **官方 dock widget 注册表**（从持久化串整体提取，这些面板可挂到 left/right/bottom dock）：
  `signal_overview / watchlist / signal_feed / news_feed / news_detail / asset /`
  `signal_profile / analyst_rating / shareholder_holdings / revenue_breakdown /`
  `financial_forecasting / financial_analysis / valuation_analysis / charts_k_lines /`
  `capital_flow / quote_shorting / key_statistics / watchlist_stock / shareholder_return /`
  `signal_card / news_card / portfolio_value / realized_profit_loss`
- 资讯子系统 = `crates/news/src/{news.rs, api.rs, model.rs}`（独立 3 文件 crate）
  键族：`news_feed / news_detail / news_card / news_pinned / news_flash / news_notification_title`
- 7×24 快讯 = `flash_notice_*`（6 处）+ `flash_index_*`（3 处）键族
- 行情页签字段（估值与规模/盈利与财务）与 AI 卡片分析维度共用同一套：
  `market_cap(52处) / revenue(34) / dividend_yield(29) / roe(26) / revenue_breakdown(51) / pe_ratio(12) / pe_ttm(8) / net_profit`

### 对 UI 组的落地建议

1. 右侧预览面板做成**独立可挂载组件**（不是 screener 页面私有），
   以后行情页/自选页都能复用 —— 这正是官方 dock 架构的本意。
2. 面板内两个页签：
   - **行情**：估值与规模（总市值/流通市值/PE/PB/股息率）+ 盈利与财务（ROE/营业净利率/营收与净利润增幅/资产负债率）
   - **资讯**：个股相关新闻卡 + 7×24 快讯流（来源+时间），键族用 `news_card` / `news_feed`
3. H/A 关联条：盘口网格下方一行溢价参考（quote_detail::ah 模块的简版）。
4. 数据接口：估值字段已含在实时 Quote 推送与 `/v3/quote/stock/detail`；
   资讯端点待逆向（news crate 的 api.rs 未在 REST 抓包中出现，走独立域名或 v4 接口，二期补）。

### 教训（方法论修正）

> **UI 地图（crate 符号）给骨架与字段全集，截图补跨 crate 拼装布局，两者缺一不可。**
> 凡是"右侧/底部/悬浮"类面板，先查 `mainspace::workspace` dock 注册表再查页面 crate。
