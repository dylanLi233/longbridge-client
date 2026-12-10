# 官方交易域（Trade）UI 结构地图 · 二期蓝图

> 来源：Longbridge 桌面客户端二进制逆向，2026-11-26。
> **定位**：全客户端最大业务域（65 文件，158 个 trade_order i18n 键）。
> 当前复刻 MVP **不含交易**（paper trading 数据源已通，下单链路未逆向），本图供二期立项用。
> ⚠️ 下单涉及真实资金，协议层（下单 API/签名/风控字段）**尚未逆向**，本图仅为 UI 结构。

## 个股订单查询

个股底部的「当日订单」「历史订单」「网格交易」使用长桥 OpenAPI，按当前美股或港股标的查询。历史订单默认查询最近 90 天，也可以切换到最近 7 天或 30 天。网格订单按页查看。

「交易」打开官方客户端。「持仓」使用资产页的持仓数据，按当前标的筛选。

启动时将 `LB_ORDER_TOKEN_FILE` 指向权限为 `0600` 的本地文件，文件内容为带 `trade.read` 权限的 OAuth access token。更新文件后可在订单面板点击「刷新」。行情登录和订单授权分别配置。[长桥 OpenAPI OAuth 授权说明](https://open.longbridge.com/docs/getting-started)

## 一、官方工程结构（65 文件，11 个子系统）

```
crates/trade/src/
├── panel.rs (+load/new/panel_render/readonly)   ← 交易面板容器（readonly 模式=只读账户）
├── ty.rs                                        ← 类型定义
│
├── form/                    ★ 下单表单（16 文件，全域最重）
│   ├── form_render.rs / form_events.rs / form_inputs.rs / dynamic.rs
│   ├── order_type.rs + order_type_config.rs    ← 订单类型（15 种，见 §二）
│   ├── entrust_type.rs                         ← 委托方式
│   ├── price.rs + price_selector.rs            ← 价格输入（含盘口选价）
│   ├── quantity.rs                             ← 数量（quantity 362 处引用，全域最高频字段）
│   ├── limit_depth_level.rs                    ← 限价档位
│   ├── session.rs + session_option.rs          ← 交易时段（intraday/pre/post/overnight）
│   ├── validity_calendar.rs                    ← 有效期日历（DAY/GTC/GTD）
│   ├── fractional_shares.rs                    ← 碎股（23 键）
│   └── odd_lot.rs                              ← 碎股/暗盘（11 键）
│
├── submit/                  ★ 提交流程（11 文件）
│   ├── flow.rs / confirm.rs / preview.rs / notification.rs
│   ├── price_protection.rs                     ← 价格保护（12 键：买价>现价提醒等）
│   └── disclaimer/                             ← 免责声明×10 场景
│       (attached_order / fractional_shares / hk_short_sell / options_night /
│        options_short_sell / options / short_sell / stock_night / us_short_sell / warrant)
│
├── attached/                ★ 附带单（5 文件：data/events/render/template_select/template_replace）
├── estimate/                ← 估算（4 文件：estimate_info/margin 保证金估算/discount_cards 优惠卡）
├── mleg/                    ← 多腿单（4 文件：mode/submit/pnl_chart/table）
│   确认键实测: mleg_confirm_max_loss / max_profit / unlimited(无限风险单确认)
│   mleg_direction_toggle / option_strategy_break_even(盈亏平衡点)
├── scheduled/               ← 定时单（2 文件）
├── profit_loss/             ← 止盈止损（4 文件：dropdown/form_data/helper）
├── [关联域] crates/grid_trade/（14 文件，513处引用/153专属键）——网格交易完整页面
│   实测键: grid_trade_base_price/min_price/max_price/min_position/multiple/
│           if_fall/if_rise/trailing_buy/trailing_sell/trigger(_condition/_spread/_note)
│   生命周期: trigger_orders 触发单历史 / suspend_reason 暂停原因 / replace 改单
│   → 二期与 trade 域合并立项
├── api/                     ← 6 文件：order(下单)/cards(优惠)/estimate/margin/misc/mleg
└── widgets/                 ← components + portfolio_info（面板内持仓速览）
```

**订单形态全景**（实测枚举串，8 种图表形态）：
`regular 普通单 / conditional 条件单 / attached 附带单 / conditional_attached 条件附带 / ladder 梯度单×4变体`

## 二、订单类型全集（15 种，i18n 键实测）

| 键 | 类型 |
|---|---|
| `order_type_market` | 市价单 |
| `order_type_limit` | 限价单 |
| `order_type_enhanced_limit` | 增强限价单（港股特有） |
| `order_type_auction` / `auction_limit` | 竞价 / 竞价限价（港股开收盘竞价） |
| `order_type_stop` / `stop_limit` | 止损 / 止损限价 |
| `order_type_market_if_touched` / `limit_if_touched` | 触发市价 / 触发限价 |
| `order_type_buy_if_touched` / `sell_if_touched` | 买触 / 卖触 |
| `order_type_trailing_amount` / `trailing_percent` | 移动止盈（金额/百分比） |
| `order_type_trailing_buy` / `trailing_sell` | 移动买入 / 移动卖出 |
| `order_type_market_on_close` | 收盘市价 |
| `order_type_odd_lot` | 碎股单 |

**交易时段**：`session_intraday / pre 盘前 / post 盘后 / overnight 夜盘`
**有效期**：`DAY / GTC / GTD（validity_date 日历选择）`

## 三、提交流程（submit/ 官方状态链）

```
表单填写 → preview 预览 → confirm 确认
   ├─→ price_protection 检查（买价高于 last_done/ask 时提醒，12 个键）
   ├─→ disclaimer 免责（10 场景按标的/订单类型动态弹出）
   └─→ notification 下单回执
```

## 四、复刻映射（二期）

| 官方模块 | gpui-kit 参考 | 逆向前置条件 |
|---|---|---|
| panel 容器 | `dock_story.rs` | — |
| form 全套 | `form_story.rs` + `input_story.rs` + `calendar_story.rs`(有效期) | **下单 API 逆向**（POST /v5/orders/infogrid 等，抓包已见端点未逆向 body） |
| submit 流程 | `dialog_story.rs` + `alert_dialog_story.rs` | 同上 + 风控字段 |
| estimate 估算 | `description_list_story.rs` | margin_api 逆向 |
| attached/mleg/scheduled | — | 对应 API 全未逆向 |
| profit_loss 止盈止损 | `form_story.rs` | 条件单 API |

## 五、MVP 建议

1. **一期只做只读**：交易面板容器 + widgets/portfolio_info（持仓速览）+ readonly 模式——零风险展示。
2. **下单能力分期**：先逆向 `order_api.rs` 对应的 POST 端点与 body 结构（抓包形态已知：`/v5/orders/...`），再实现市价+限价两种最简单；增强限价/竞价/梯度/多腿逐期解锁。
3. 免责声明 10 场景、价格保护、碎股等按市场逐步启用。

---
*生成：逆向组 2026-11-26；数据源：`/tmp/lb_crates_all.txt` + `/tmp/lb_strings_full.txt`*
