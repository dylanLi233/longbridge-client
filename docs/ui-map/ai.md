# 官方 AI 助手域（AI Panel / Chat / Agent）UI 结构地图 · 二期蓝图

> 来源：Longbridge 桌面客户端二进制逆向，2026-11-26 第三轮复查补齐。
> **这是官方客户端最大的差异化卖点**：176 文件（chat_widgets 75 + agent 63 + chat_view 15 + ai_panel 9 + chat_composer 8 + chat 6），1053 个 `ai_*` i18n 键。
> 内置完整的**金融图表可视化引擎**（chart_scene，14 种图表族，SVG 输出）——AI 回复里直接渲染专业图表。

## 一、工程结构（6 crate）

```
crates/ai_panel/src/（9）      ← 右侧 Dock 的 AI 面板
├── ai_panel.rs / dock_panel.rs      ← 面板容器（dock 注册表挂载）
├── chat_row.rs / chats_sidebar.rs   ← 会话列表（历史会话侧栏）
├── recent_list.rs / search_view.rs  ← 最近会话 / 搜索
├── screener.rs / screener_cards.rs  ← AI 选股卡（screener.md 已交叉引用）
└── quant_welcome.rs                 ← 量化欢迎页

crates/chat/src/（6）           ← 会话核心逻辑
crates/chat_view/src/（15）     ← 消息视图层
├── view.rs / message_view.rs / message_skin.rs / layout.rs
├── attachment_file.rs 附件 / suggestion_chip.rs 建议 chips
├── hitl_panel.rs            ← Human-in-the-loop 确认面板（AI 操作需人工确认）
├── share_card.rs 分享卡 / user_fold.rs 消息折叠 / openapi_reauth.rs 重鉴权

crates/chat_composer/src/（8）  ← 输入框（@提及/slash命令/附件上传）

crates/chat_widgets/src/（75）  ★ AI 回复卡片组件库
├── 【行情卡】quote_card / stock_card / stock_list_card / stock_mention /
│            stock_quote / stock_navigation / quote_chart
├── 【交易卡】trade_order_card/(backend/draft/order/text) /
│            trade_plan_card/(backend/card/live/view) / trade_plan_entry /
│            signal_card / signal_actions / scheduled_task_card
├── 【资产卡】asset_breakdown_card（AI 资产分析：总数/市值/占比/盈亏列）
├── 【图表卡】vis_chart_card / vis_chart_table / vis_chart_actions /
│            comparison_card / comparison_chart / scene_plot/(frame/legend/paint)
├── 【内容卡】insight_card / catalyst_card / ipo_list_card / navi_code_card /
│            html_live_card / html_sandbox / svg_inline_card / document_surface /
│            fin_table_view（财务表格）/ math 数学公式 / citation 引用
├── 【交互态】reasoning_card + reasoning_headline（思维链展示）/ hitl_card /
│            message_outcome / loading_comet 加载动画 / number_roll 数字滚动 /
│            agreement / archive / branch_nav / sources_popover / mention_token
└── 【安全】securities_auth / html_sandbox（HTML 沙箱渲染）

crates/agent/src/（63）         ★ Agent 引擎（最重）
├── 【可视化引擎】chart_scene/（31 文件）
│   ├── family/ 14 种图表族: line / area_group / bar / stacked / histogram /
│   │   / scatter / pie / dual / funnel / boxplot / radar / sankey /
│   │   / mind_map / treemap / waterfall
│   ├── frame/cartesian 坐标系 / legend 图例 / ticks 刻度 / xlabels 轴标签
│   ├── style / color / hit 命中 / svg → **输出 SVG 内联渲染**
├── 【输出解析】artifact(_parser/_live/_window) 产物 / widget_parser /
│   ├── html(_live) / svg_inline / table_svg / visual / vis_chart(/binning/boxplot/mind_map)
├── 【金融专用】fin_table / asset_breakdown/(format/payload/tag) /
│   ├── financial 相关（revenue_breakdown 等卡片数据源）
├── 【对话基建】message / sse 流式 / flow_layout / citation_parser / doc_reference /
│   ├── mention(_compose/_parser) @提及 / slash_compose 斜杠命令 /
│   ├── compliance 合规 / speech 语音 / thinking_symbols 思维链符号
├── 【交易执行】trade_order/(check/order/submit) —— AI 直接下订单（含校验）！
│   ├── trade_plan / trade_plan_card 联动
└── openapi_auth / ipo / signal
```

## 二、能力全景（从结构反推的官方 AI 功能清单）

| 能力 | 证据 | 复刻建议 |
|---|---|---|
| 流式对话 + 思维链展示 | sse / reasoning_card / thinking_symbols | MVP |
| @标的提及（自动补报价） | mention_parser / stock_mention / quote_card | MVP |
| AI 生成行情卡/股票列表卡 | quote_card / stock_card / stock_list_card | MVP |
| AI 生成 14 种图表 | chart_scene family 全集 + vis_chart_card | 核心卖点 |
| AI 资产分析卡（vs 大盘/超越/落后判定） | asset_breakdown_card（verdict_beat/trail/versus 键） | MVP |
| 财务表格/研报引用/文档引用 | fin_table / fin_table_view / citation / doc_reference | 二期 |
| HTML 沙箱产物（live 预览） | html_sandbox / html_live_card / artifact_live | 二期 |
| **AI 下单**（含确认 HITL） | trade_order/(check/order/submit) + hitl_panel | 交易二期后 |
| AI 选股卡 | screener_cards（已在 screener.md 引用） | MVP |
| 语音输入 | speech | 远期 |
| 会话管理（历史/搜索/分享） | chats_sidebar / recent_list / share_card | MVP |
| 建议提问 chips | suggestion_chip | MVP |
| 合规审查 | compliance | 对接官方合规文案 |

## 三、与其他页面的联动关系（已在各地图交叉引用）

- **screener**：ai_panel/screener_cards → AI 选股入口；`screener_ai_create` 键
- **quant**：ai_panel/quant_welcome → AI 量化欢迎页；`quant_ai_write_title`（AI 写策略）
- **quote-detail**：dock 注册表 `analyst_rating / valuation_analysis / financial_analysis` 等 AI 分析卡
- **trade**：agent/trade_order → AI 下单（HITL 确认）
- **assets**：asset_breakdown_card → AI 资产解读

## 四、复刻映射（lb-ui / gpui-kit）

| 官方 | lb-ui | 参考 |
|---|---|---|
| ai_panel（Dock 右栏） | 待建 | `dock_story.rs` |
| chat_view 消息流 | 待建 | `bubble_story.rs`（聊天气泡） |
| chat_composer 输入框 | 待建 | `input_story.rs` + `attachment_story.rs` |
| quote/stock 卡 | **已有雏形**（chat_widgets 同名） | 照官方卡片结构 |
| chart_scene 图表 | 待建（**后端出数据，前端 SVG**） | treemap 官方有现成算法（family/treemap.rs 结构可反推） |
| reasoning/HITL | 待建 | `alert_dialog_story.rs` |

## 五、数据/接口现状

- 对话后端：官方走自有 LLM 网关（`/v1/portai/intro/recommend/questions`）；**会话列表接口实锤 `/v1/babbage/chats`**（babbage = 官方 AI 服务代号，归因 ai_panel/search_view.rs）
- **我们的替代**：lb-ui 的 AI 面板可接任一 LLM（用户有现成 API 池），行情卡片数据走 lb-client
- trade_order submit 接口未逆向 → AI 下单功能依赖交易二期

## 六、给反重力的 Prompt 模板（AI 面板 MVP）

```
复刻官方 Longbridge AI 助手右侧面板（附截图）：

结构：右侧 Dock 面板（可折叠），含会话列表侧栏（历史/最近/搜索）+ 消息流 + 输入框
消息流特性：
1. 流式输出 + 思维链折叠卡（reasoning，默认收起）
2. @标的提及（输入@触发标的搜索，发送后自动附报价卡）
3. 行情卡：个股卡（名称/最新价/涨跌幅红涨绿跌）、股票列表卡、迷你走势图
4. AI 资产解读卡：总资产/市值/占比/盈亏列 + 判定语（超越大盘/落后大盘）
5. AI 选股卡：筛选条件 → 结果股票表（复用选股器结果表样式）
6. 图表卡：AI 回复内直接渲染折线/柱状/饼图等（数据由 AI 生成结构化 JSON，前端 SVG 渲染）
7. 建议提问 chips（输入框上方横滚）
8. HITL 确认卡：涉及下单等敏感操作时弹确认（按钮组）
输入框：多行 + 附件 + @提及 + 斜杠命令
会话管理：新建/历史列表/重命名/删除

技术约束：
- 右栏做成 Dock 面板组件（可全局挂载，不要绑定在单一页面）
- 卡片组件独立文件（照官方 chat_widgets 拆分粒度），行情数据走 lb-client
- LLM 接口走可配置后端；流式渲染 SSE；红涨绿跌 prefs::change_color
- HTML 类产物一律走沙箱 iframe/webview 渲染（安全边界，官方即 html_sandbox 架构）
```

---
*生成：逆向组 2026-11-26 第三轮复查；数据源：`/tmp/lb_crates_all.txt` + `/tmp/lb_strings_full.txt`*
