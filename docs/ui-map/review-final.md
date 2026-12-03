# UI 地图 Review 补丁 · 第七轮（终验：用户视角全功能清单核对）

> 2026-11-26 第七轮（终验）。方法：**换到用户视角**——列出"用户在官方客户端能做的一切事"，逐条核对地图覆盖。前四轮是工程视角（crate/端点），本轮是产品视角，两者互补才算闭环。
> 结果：**功能 46 项全部有归属**；新揪出 3 项收尾级补录（设置页/系统托盘/AI widget 六大类），无 P1 级遗漏。

---

## 一、用户功能 46 项 × 地图覆盖核对表（终版）

### 行情类
| 功能 | 地图 |
|---|---|
| 行情首页（指数/热力图/涨跌分布/行业/监测） | market.md ✅ |
| 自选列表+分组（含持仓系统组） | README §二 + review-patch-4 ✅ |
| 个股详情（报价/盘口/经纪队列/成交明细） | quote-detail.md ✅ |
| K线图表（40+ 设置项/指标/画线） | quote-detail.md + patch-5 ✅ |
| 全景盘口 total_view | 第三轮补 ✅ |
| 资金流/关键统计/做空数据 | quote-detail P2 ✅ |
| 市场区域切换（CN/HK/US/SG） | market.md ✅ |

### 个股详情页签类
| 功能 | 地图 |
|---|---|
| 财务/股东/期权链/讨论/概况 | quote-detail.md ✅ |
| 估值/分析师评级/AI 分析 | review-patch P2 ✅ |
| 自定义指标/相关产品/轮证/期权异动 | 第三轮补 ✅ |
| 公司日程/AH 溢价/ADR | quote-detail.md ✅ |

### 选股与量化
| 功能 | 地图 |
|---|---|
| 选股器（含右侧个股预览 行情\|资讯 + H/A 条） | screener.md v2 ✅ |
| AI 选股（`calc/filter/ai/search` 端点已锁） | screener.md + patch-5 ✅ |
| 量化三模式（编辑/回测/信号） | quant.md ✅ |
| 回测执行链端点（run/report/navs） | quant.md（第六轮回填）✅ |

### 资产类
| 功能 | 地图 |
|---|---|
| 资产总览/持仓/现金明细/保证金 | assets.md ✅ |
| 盈亏趋势（双加权）/排名/分红/财报日历 | assets.md ✅ |

### 交易类（二期）
| 功能 | 地图 |
|---|---|
| 下单（15 类型/4 时段/有效期） | trade.md ✅ |
| 网格交易/条件单/附带单/梯度单/多腿单 | trade.md + review-patch ✅ |
| 订单表 22 列/成交明细/订单导出 | review-patch-4 + P3 ✅ |
| 交易快捷键/交易小窗/价格保护/免责×10 | trade.md + P3 ✅ |
| AI 下单（HITL 确认） | ai.md ✅ |

### AI 助手
| 功能 | 地图 |
|---|---|
| 右侧 Dock 面板/会话管理/流式/思维链 | ai.md ✅ |
| @标的/行情卡/资产解读卡/选股卡/图表卡（14 族） | ai.md ✅ |
| AI 思考深度（chatbot low/med/high） | ai.md + kvstore ✅ |

### 系统类（本轮新增 3 项补录 ⭐）
| 功能 | 证据 | 复刻建议 |
|---|---|---|
| **设置页**（59 个 setting_* 键） | 主题/系统标题栏/关闭到托盘/自动更新/声音提醒(股价+交易)/**开发者区**(AI Skill/CLI/MCP/SDK/Open Platform/Paper Trading/LLM Ready) | MVP：主题+涨跌配色+大字号；开发者区直接照抄（我们本来就要接 MCP/LLM） |
| **系统托盘** | `system_tray_display_mode`: icon_only/hidden | MVP 后置 |
| **AI widget 六大类** | `widget_category_{stock,market,trade,portfolio,news,general}`，归属 `mainspace/src/workspace/widget.rs` | ai.md 的卡片分类依据（AI 面板按六类组织 widget） |

---

## 二、结论：地图体系进入"免维护稳定态"

```
覆盖判定（三层互补，全部闭环）：
1. 工程视角：142 crate 定级（一~三轮） ✅
2. 数据视角：69 端点归类 + kvstore 37 键 + 表格列真值（四~五轮） ✅
3. 产品视角：46 项用户功能逐条核对（本轮） ✅
```

**用户在官方客户端能做的每一件事，现在都有：归属地图 → 字段/列真值 → 数据端点 → 复刻优先级。**
"看截图才发现漏"的问题根源（跨 crate 拼装不可见）已由 dock 注册表 + widget 六大类补齐——
本轮产品视角核对零 P1 漏项，即为稳定性的最终证明。

## 三、遗留给 UI 组的唯一开放项

- assets.rs / quant.rs 接真数据（INDEX.md 欠账清单）
- 明早 09:30 开盘验收 600519 推送
- 资讯端点 `/content/stock_news/posts` 已锁，MVP 空态占位即可

---
*生成：逆向组 2026-11-26 终验轮；核对基准：用户功能 46 项全清单（本文件 §一即清单本体）*
