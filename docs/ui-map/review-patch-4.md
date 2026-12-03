# UI 地图 Review 补丁 · 第四轮（表格列配置 + 订单接口实据）

> 2026-11-26 第四轮复查。方法：换角度——从**客户端 kvstore 用户态配置**与**当日运行日志**反向验证地图。
> 本轮发现 2 项此前所有地图都缺失的**确定性数据**：官方表格列配置（22 列订单表/16 列持仓表/18 列期权链）与订单系 REST 接口全表。这是能直接喂给 UI 组的"列定义真值"。

---

## ⭐ 一、官方表格列配置真值（kvstore 实测，直接可用）

以下列定义为官方客户端**实际渲染的表格列**（含列顺序），不是猜的。
kvstore 键模式：`main:{page}:{table_name}:table:columns`——官方每个页面 × 每张表独立记忆列配置。

### 1. 订单表（todays_order / past_order，22 列——两表结构相同）

```
action 操作 | symbol 代码 | stock_name 名称 | status 状态 | direction 方向 |
type 订单类型 | quantity 数量 | limit_price 限价 | trigger_price 触发价 |
currency 币种 | time 时间 | scheduled_time 定时(定时单) | avg_price 成交均价 |
executed_quantity 已成交 | turnover 成交额 | pendding_quantity 待成交 |
failed_quantity 失败量 | validity 有效期 | session 交易时段 |
trigger_status 触发状态 | id 订单号 | msg 消息(拒绝原因等)
```

### 2. 网格单表（grid_order，13 列）

```
action | symbol | name | status | base_price 基准价 | total_profit 总利润 |
trigger_times 触发次数 | total_qty 总数量 | price_range 价格区间 |
buy_condition 买入条件 | sell_condition 卖出条件 | position_range 仓位区间 | order_id
```

### 3. 持仓表（asset_holding_all_view 全部视图，16 列）

```
action | code | name | today_pl 当日盈亏 | today_pl_percent |
finally_unrealized_pl 最终未实现盈亏 | finally_unrealized_pl_percent |
market_value 市值 | quantity | last_done 最新价 | cost_price 成本价 |
available_quantity 可用数量 | currency | hold_ratio 持仓占比 |
other_finally_unrealized_pl / other_today_pl（其他市场盈亏）
```
（hold_view 持有视图为同构子集）

### 4. 期权链 T 型表（option_chain，18 列——希腊字母全上）

```
last_done | bid | ask | change_percent | change | volume | turnover |
open_interest 未平仓 | iv 隐含波动率 | premium 权利金 |
delta | gamma | vega | theta | rho | high | low | open
```

### 5. 自选分组结构（watchlist 实测）

```json
{"all": [
  {"id":-1, "name":"all",      "show_name":"全部标的", "counter_ids":[], "index":1},
  {"id":-6, "name":"holdings", "show_name":"持仓",     "counter_ids":[], "index":2},
  ...自定义分组同构（kind/hash_uuid/hidden/relevant_info）
]}
```
内置两个特殊分组：**全部标的(id=-1)** 与 **持仓(id=-6)**（持仓自动入组）。

### 6. 其他用户态配置真值

| 键 | 值/说明 |
|---|---|
| `ai:thinking_level_prefs` | AI 思考深度：`{"chatbot":"low"}`（低/中/高） |
| `heatmap:display_settings` | 热力图默认：size_by=market_cap, color_scheme=classic, color_by=price |
| `chart:indicators` | 主图 MA(2) / 副图(24) |
| `news:read_ids` | 资讯已读记录（资讯页签要标记已读） |
| `user:guide_fold_granted` | 引导折叠状态 |
| `history` | 最近打开标的（`open_counter` 事件流，含时间戳）——最近浏览列表 |
| `main:portfolio:*` 订单表在 3 个入口复用 | stocks 页/stock_detail 页/trade 页同构配置——**订单表是共享组件** |

## ⭐ 二、订单/风险系 REST 接口全表（2026-11-26 当日日志实测）

官方客户端当日实际调用（次数 = 调用频率），**全部走 REST 签名，lb-client 可直接加方法**：

| 接口 | 次数 | 用途 |
|---|---|---|
| `POST /v1/portfolio/rms_gateway/get_account_risk_info` | 81 | 风控信息（margin_call 等来源） |
| `GET /v5/portfolio/cash_info` | 81 | 现金信息（cash_details 卡数据源） |
| `GET /v2/app/risk/account_finance/query` | 81 | 账户财务风险 |
| `GET /v2/orders/history_trades?counter_id=X&line_num=1000&line_type=1` | 63 | **个股历史成交**（详情页成交明细 tab；counter 级查询！） |
| `GET /v3/orders/history` | 9 | 历史订单（past_order 表数据源） |
| `GET /v6/orders/today` | 6 | 今日订单（todays_order 表数据源） |
| `GET /v1/orders/estimate_buy_limit` | 3 | 买入力估算 |
| `GET /v5/orders/info` | 2 | 订单详情 |
| `GET /v1/orders/trade_analysis` | 2 | 交易分析 |
| `POST /v2/risk/batch_account_stock_margin_ratio/query` | 1 | 个股保证金率 |
| `GET /v1/portfolio/pnl/latest_dt` | 1 | 盈亏最新日期 |

配合 mock_responses.json 已有：`/v6/portfolio/detail`（持仓）、`/v5/portfolio/cash`、`/v2/portfolio/asset/distribution`、`/v1/portfolio/fund`。

> **重要语义**：`v2/orders/history_trades` 是**按标的查询**（counter_id 参数）——个股详情页的"成交明细"标签用它；`v3/orders/history` / `v6/orders/today` 是**账户级全量**——交易页订单表用。两套不要混。

## 三、本轮修正的地图

| 地图 | 修正 |
|---|---|
| assets.md | 持仓表 16 列真值、现金接口 cash_info、风控接口 rms_gateway |
| trade.md | 订单表 22 列真值、v6/orders/today + v3/orders/history 数据源、网格单 13 列、价格保护/免责触发时机 |
| quote-detail.md | 成交明细 tab 数据源 = v2/orders/history_trades（counter 级）、期权链 18 列真值（希腊字母全列） |
| screener.md | （无修正——dock 补遗 v2 已覆盖） |
| **新增** | 本文件：官方表格列配置总表 + 自选分组结构 |

## 四、对 UI 组的立即行动项

1. **assets.rs 还在用 MockPosition**（茅台/宁德/腾讯/阿里写死）→ 接 `/v6/portfolio/detail`（lb-client `portfolio()` 已封装），列按官方 16 列对齐
2. **quant.rs 回测还是 `run_mock_backtest`** → 接 `/v1/quote/quant/backtestes`
3. 订单表（22 列）依赖订单 API（v6/orders/today 等未封装）→ **交易二期**，但表格组件可先按 22 列结构搭好骨架
4. 自选分组要内置"全部标的"+"持仓"两个系统组（官方 id=-1/-6 约定）

---
*生成：逆向组 2026-11-26 第四轮；数据源：客户端 kvstore（37 键全量）+ gpui.2026-11-26.log 当日全量请求*
