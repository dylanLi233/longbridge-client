# 官方量化页面（Quant）UI 结构地图

> 来源：Longbridge 桌面客户端二进制逆向（符号表 + 字符串表），生成于 2026-11-26。
> 关联：数据层已抓包验证 —— `/v1/quote/quant/strategies`、`/v1/quote/quant/signal_alerts`、`/v1/quote/quant/signal_alert/triggers`、`/v1/quote/quant/backtestes`（见 `mock-data/mock_responses.json`），**lb-client 已有对应 REST 封装**。

## 一、官方工程结构（29 个源码文件）

```
crates/quant/src/
├── stage.rs                  ← 页面阶段/模式容器（editor / backtest / alerts 三模式切换）
├── nav.rs                    ← 顶部导航
├── model.rs                  ← 数据模型（51 处符号引用，全页最重）
│
├── 【编辑器模式】quant_mode_editor
├── script_editor.rs          ← 策略脚本编辑器（9 处符号）
├── editor_empty.rs           ← 编辑器空态（无脚本时的引导）
├── editor_status_bar.rs      ← 编辑器底部状态栏（行号/语言/检查状态）
├── script_list.rs            ← 脚本列表（左栏）
├── script_save.rs            ← 脚本保存（版本管理）
├── script_info_modal.rs      ← 脚本信息弹窗
├── reference_list.rs         ← API 参考文档列表（9 处符号）
├── diagnostic_list.rs        ← 编译诊断/错误列表（9 处符号）
├── indicator_settings.rs     ← 指标参数设置（6 处符号）
├── strategy_settings.rs      ← 策略参数设置（初始资金/滑点/仓位）
│
├── 【回测模式】quant_mode_backtest
├── backtest_log.rs           ← 回测运行日志（排队/运行/成功/失败/超时状态机）
├── backtest_report.rs        ← 回测报告容器
│   ├── summary.rs            ← 摘要（关键指标卡）
│   ├── nav_charts.rs         ← 净值曲线（NAV charts）
│   ├── performance.rs        ← 绩效指标表
│   ├── trades.rs             ← 交易明细表（15 处符号，报告内最重）
│   └── info.rs               ← 策略信息
├── quant_chart.rs            ← 图表组件（6 处符号）
│
├── 【信号提醒模式】quant_alerts
├── signal_alert/
│   ├── view.rs               ← 主视图（18 处符号）
│   ├── create_dialog.rs      ← 新建提醒弹窗（25 处符号，表单最重）
│   ├── overview.rs           ← 总览（信号统计/平均涨幅）
│   ├── model.rs              ← 提醒数据模型
│   ├── api.rs                ← 提醒接口层
│   └── actions.rs            ← 启用/禁用/删除/刷新动作
└── api.rs + api/backtest.rs  ← 数据接口层
```

**符号密度排名**：`model(51) > create_dialog(25) > signal_view(18) > backtest_trades(15) > script_editor/reference/diagnostic(各9)`

→ 复刻精力分配：**信号提醒子系统 40%（create_dialog 是表单核心）+ 回测报告 30% + 脚本编辑器 30%**

## 二、三大模式（stage.rs 切换）

| 模式 | i18n 键 | 内容 |
|---|---|---|
| 编辑器 | `quant_mode_editor` | 写策略脚本（支持指标+策略两类：`quant_new_indicator` / `quant_new_strategy`） |
| 回测 | `quant_mode_backtest` | 配置参数 → 运行 → 看报告 |
| 信号提醒 | `quant_alerts` | 订阅策略信号 → 实时推送提醒 |

## 三、功能清单（325 个 i18n 键，全部实测提取）

### 脚本编辑器
| i18n 键 | 功能 |
|---|---|
| `quant_editor_empty_title(_indicator/_desc)` | 空态引导（新建指标/策略） |
| `quant_new_script` / `quant_new_with_ai` | 新建 / **AI 生成脚本** |
| `quant_ai_write_title` / `quant_ai_assistant` | AI 写策略助手 |
| `quant_script_checking` / `quant_script_error_disabled` | 编译检查 → 出错禁用 |
| `quant_script_empty_disabled` | 空脚本禁用态 |
| `quant_template_section(editor)` | 模板选择 |
| `quant_editor_status_bar` | 状态栏（对应 editor_status_bar.rs） |
| `quant_back_to_editor` | 回测页返回编辑器 |

### 策略/指标
| i18n 键 | 功能 |
|---|---|
| `quant_new_strategy` / `quant_new_indicator` | 两类脚本 |
| `quant_strategy_name` / `quant_indicator_name` | 命名 |
| `quant_strategy_settings` | 策略参数（初始资金 `quant_initial_cash`、滑点、仓位 `quant_position_size`） |
| `quant_indicator_settings` | 指标参数（`quant_indicator_abbr` 缩写） |
| `quant_ref_strategy_ma_cross` | 内置参考策略（MA交叉） |
| `quant_recommend_desc_supertrend` / `quant_cat_low_freq` | 推荐策略（SuperTrend，低频分类） |

### 回测
| i18n 键 | 功能 |
|---|---|
| `quant_backtest_config` | 回测配置（标的 `quant_backtest_counter`、区间 `quant_backtest_range`、line_type） |
| `quant_backtest_status` 状态机 | `pending → running → success / failed / timeout`（对应 backtest_log.rs） |
| `quant_history_backtests` | 历史回测列表 |
| `quant_records_keep_hint` | 记录保留提示 |

### 回测报告（9 项核心指标 —— 官方报告页字段全集）
| i18n 键 | 指标 |
|---|---|
| `quant_return_curve` | 收益曲线 |
| `quant_daily_pnl` | 每日盈亏 |
| `quant_strategy_return` | 策略收益率 |
| `quant_annualized_return` | 年化收益 |
| `quant_benchmark_return` / `quant_excess_return` | 基准收益 / 超额收益 |
| `quant_max_drawdown` | 最大回撤 |
| `quant_trade_count` / `quant_win_count` / `quant_win_rate` | 交易数 / 胜数 / 胜率 |
| `quant_profit_loss_ratio` | 盈亏比 |
| `quant_sharpe_ratio` / `quant_sortino_ratio` | 夏普 / 索提诺 |

报告页签结构：`summary（摘要卡）+ nav_charts（净值曲线）+ performance（绩效表）+ trades（交易明细）+ info（策略信息）`

### 交易明细列（trades 表）
`symbol / price / qty / turnover / pnl / commission`（quant_trade_* 键）+ 信号方向 `open_long / open_short / close_long / close_short`

### 信号提醒（41 键，最大子系统）
| i18n 键 | 功能 |
|---|---|
| `quant_alert_create` / `quant_alert_new` | 新建提醒（create_dialog.rs） |
| `quant_alert_pick_strategy` | 选策略 |
| `quant_alert_counters` / `quant_alert_add_counter` | 标的池（`stock_only` 仅个股；`counter_limit` 有数量上限） |
| `quant_alert_signal_count(_recent)` | 信号计数 / 近期信号 |
| `quant_alert_signal_summary` / `quant_signal_avg_after_open` | 信号摘要 / 开仓后平均涨幅 |
| `quant_signal_time / price / change` | 信号字段 |
| `quant_signal_ask_ai(_prompt)` | 信号页问 AI |
| `quant_alert_enable / disable / enabled / disabled` | 启停开关 |
| `quant_alert_refresh` / `quant_alert_waiting_first` | 刷新 / 等待首次信号 |
| `quant_alert_filter_all / empty` / `quant_alert_no_match / no_counter / no_strategy` | 过滤与空态全家桶 |
| `quant_alert_saved_version_hint` | 保存版本提示 |
| `quant_all_signals` | 全部信号页 |

## 四、数据接口（已抓包 + lb-client 已封装 ✅）

| 端点 | 用途 | lb-client |
|---|---|---|
| `/v1/quote/quant/strategies` | 策略列表 | 已有 |
| `/v1/quote/quant/signal_alerts` | 提醒列表 | 已有 |
| `/v1/quote/quant/signal_alert/triggers` | 信号触发记录 | 已有（poll_extras 轮询中） |
| `/v1/quote/quant/backtestes` | 回测列表/提交 | 已有 |

> ⭐ **量化端点全景已锁定**（strings + 当日日志双重验证）：
> - 列表：`GET /v1/quote/quant/strategies`（2 次/日）、`/signal_alerts`（34 次/日）、`/signal_alert/triggers`（34 次/日）、`/backtestes`（18 次/日，参数 backtest_uuid/page_size/has_trade）
> - **回测执行**：`/v1/quote/quant/backtest`（提交）+ `/backtest/run`（运行）+ `/backtest/report`（报告）+ `/backtest/navs`（净值曲线）+ `/signal_alert/strategy_triggers`（策略触发）+ `/signal_alert/status`（状态）
> → 二期逆向这些端点的请求体即可获得完整回测能力，**目标已锁定无需寻找**。
> MVP 只读展示照常：列表三件套 lb-client 已封装。

## 五、复刻映射到 gpui-kit / lb-ui

| 官方模块 | gpui-kit 参考 story | 说明 |
|---|---|---|
| `stage.rs` 三模式 | `tab_story.rs` / `dock_story.rs` | 顶部 tab 切换 |
| `script_editor.rs` | `editor_story.rs`（code editor） | gpui-kit 自带代码编辑器组件 |
| `diagnostic_list.rs` | `list_story.rs` | 错误列表 |
| `script_list.rs` | `searchable_list` | 官方同款（客户端 247 处 searchable_list 符号） |
| `signal_alert/view.rs` | **`data_table_story.rs`** | 信号表 |
| `create_dialog.rs` | `form_story.rs` + `dialog_story.rs` | 新建提醒表单弹窗 |
| `nav_charts.rs` | `chart_story.rs` | 净值曲线 |
| `backtest_report/performance.rs` | `data_table_story.rs` + `description_list_story.rs` | 指标表 |
| `quant_chart.rs` | `chart_story.rs` | 通用图 |

## 六、给反重力的 Prompt 模板（直接可用）

```
按官方 Longbridge 量化页真实结构复刻（附截图）。页面分三个模式 tab：

1) 信号提醒（默认）：
   - 策略提醒列表（名称/标的池/信号计数/近30日信号/创建时间/启停开关）
   - 新建提醒弹窗：选策略（下拉）+ 标的池（仅个股，有上限提示）+ 保存版本提示
   - 信号明细表：时间/标的/方向(开多/开空/平多/平空)/价格/涨跌幅；"开仓后平均涨幅"统计
   - 空态：无提醒/无匹配/等待首次信号 分别的引导文案
2) 回测：
   - 历史回测列表（状态机：排队/运行中/成功/失败/超时，彩色徽标）
   - 报告页签=摘要卡+净值曲线+绩效表(年化/基准/超额/最大回撤/胜率/盈亏比/夏普/索提诺)+交易明细(symbol/price/qty/turnover/pnl/commission)
3) 策略编辑器（可后置）：
   - 代码编辑器 + 底部状态栏 + 左栏脚本列表 + 右侧 API 参考/编译诊断
   - 新建可选"指标"或"策略"，支持 AI 生成脚本入口
   - 策略参数：初始资金/滑点/仓位；指标参数：缩写+参数组

技术约束：
- gpui-kit 0.11：编辑器用 editor_story 模式，表格用 data_table_story，弹窗表单用 form_story+dialog_story
- 数据走 lb-client 已有接口（strategies/signal_alerts/triggers/backtestes），红涨绿跌用 prefs::change_color
- 在现有 lb-ui 基础上新增 quant 模块；保持大字号偏好
```

---
*生成：逆向组 2026-11-26；数据源：`/tmp/lb_crates_all.txt` + `/tmp/quant_i18n.txt`（325 键）*
