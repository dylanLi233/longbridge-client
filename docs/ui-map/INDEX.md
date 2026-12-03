# 📐 UI 施工速查卡（INDEX）

> **UI 组/反重力唯一入口**。11 份地图 1435 行，全部字段/端点/色值均有二进制或抓包实证。
> 最后更新：2026-11-26 第六轮。遇字段疑问：先查本索引 → 对应地图 → `/tmp/lb_strings_full.txt` grep → 都没有再提逆向需求。

## 🗺️ 页面地图（按 MVP 施工顺序）

| 顺序 | 地图 | 页面 | 状态 | 一句话要点 |
|---|---|---|---|---|
| 1 | [market.md](market.md) | 行情首页 | 数据就绪 | 7-widget 拼装；`market/indexes`(36次/日) 首选接入 |
| 2 | [quote-detail.md](quote-detail.md) | 个股详情 | K线已通 | 79 字段报价卡 + 40+ 图表配置项 + 6 页签（二期清单在内） |
| 3 | [assets.md](assets.md) | 资产页 | **assets.rs 还在 Mock，待接 portfolio()** | 持仓 16 列真值 + 融资三保证金 + 收益率双加权 |
| 4 | [screener.md](screener.md) | 选股器 | 骨架已有 | v2 含右侧预览面板补遗；筛选引擎端点已锁 `calc/filter/*` |
| 5 | [quant.md](quant.md) | 量化 | 回测在 Mock | 三模式架构；回测执行端点全景已锁定 |
| 6 | [trade.md](trade.md) | 交易 | **二期** | 15 订单类型/22 列订单表/免责×10；下单 API 未逆向 |
| 7 | [ai.md](ai.md) | AI 助手 | **二期** | 176 文件/14 种 AI 图表/AI 下单 HITL |

## 📋 台账（复查历史，新人可不读）

| 文件 | 轮次 | 价值 |
|---|---|---|
| [README.md](README.md) | 总纲 | **主题色 token（涨#FF3A75/跌#76BA53）+ workspace 命令表 + 复刻范围对照** |
| [review-patch.md](review-patch.md) | 二轮 | grid_trade/消息中心定级 |
| [review-patch-4.md](review-patch-4.md) | 四轮 | **表格列真值**（订单22列/持仓16列/期权链18列）+ 订单接口全表 |
| [review-patch-5.md](review-patch-5.md) | 五轮 | **图表设置 40+ 项全集** + 端点 100% 归类 |
| [review-final.md](review-final.md) | 终验 | **用户功能 46 项全清单核对**（设置页/托盘/AI widget 六大类收尾） |

## 🎨 全局约定（所有页面统一）

- **涨跌色**：`#FF3A75` 涨 / `#76BA53` 跌 / 青绿变体 `#00B8B8`；四档渐变 `rise|fall × darkest/foreground/lighter/lightest`
- **主色**：`#232631`（主文字）；次级底 `#272B37/#181A22/#2B2F39`
- **组件**：gpui-kit 0.11（DataTable/combobox/editor 与官方同源）；story 参考 `gpui-kit/crates/story/src/stories/`（87 个）
- **字号**：用户偏好大字号（已确认非 bug）
- **分时图**：A股 `marketCNTimeLineStyle` 四段式 ≠ 港美连续式，渲染分开

## 🔌 数据通道（lb-client）

| 已封装 ✅ | 待封装 ❌（端点已锁） |
|---|---|
| portfolio / watchlist / change_list / flow_* / concept_stocks / industry / **klines_proto**（K线三市场）/ quant 四件套 | market/indexes、concept、rank、cash_info、orders(today/history/history_trades)、rms_gateway、calc/filter 族、stock_news、babbage/chats |

## ⚠️ 三条红线

1. 官方客户端与本复刻客户端**单会话互踢**——不能同时在线
2. 凭证唯一稳定来源：`~/Library/Application Support/Longbridge/db.sqlite3` 的 `accounts:prod`（客户端刷新后重新读）
3. AI 面板 HTML 产物必须走沙箱渲染（官方 html_sandbox 架构）

## ➕ 终验补录 3 项（第七轮）

| 项 | 说明 | 优先级 |
|---|---|---|
| 设置页 | 59 键：主题/标题栏/托盘/自动更新/声音提醒/**开发者区**（AI Skill/CLI/**MCP**/SDK/OpenPlatform/PaperTrading/LLM Ready——与我们技术栈天然契合，直接照抄） | MVP 做主题+配色+字号 |
| 系统托盘 | icon_only/hidden 两模式 | 后置 |
| AI widget 六大类 | `widget_category_{stock,market,trade,portfolio,news,general}` → mainspace/widget.rs（AI 面板卡片组织依据，ai.md 已引用） | 随 AI 面板 |

## 📌 当前施工欠账（数据接真）

- [ ] `assets.rs`：MockPosition → `portfolio()`（已封装）
- [ ] `quant.rs`：run_mock_backtest → `/v1/quote/quant/backtestes`（已封装）
- [ ] `market.rs`：指数区 → `market/indexes`（待封装，半小时）
- [ ] 明早 09:30 A股开盘：600519 实时推送验收
