# UI 地图 Review 补丁 · 第五轮（稳定性验证 + 图表配置全集）

> 2026-11-26 第五轮。验证目标：**稳定性**——换"当日运行日志"这一新证据源做端点级全量差集，确认地图没有"每次复查都冒新东西"的不稳定问题。
> 结果：**发现 1 项结构性遗漏（图表配置全集）+ 8 个未收录端点**，全部归因入库。此后地图进入稳定态。

---

## ⭐ 一、官方图表设置结构全集（40+ 配置项，今日日志字符串整体提取）

这是官方 K线图**完整设置面板**的字段串（`kLineMainIndicators` 开头的连续结构），此前 quote-detail.md 只写了"主图MA/副图24"两个默认值，**设置面板本身的 40+ 维度漏了**。UI 组做图表设置弹窗照此清单：

### 数据与指标
| 配置项 | 说明 |
|---|---|
| kLineMainIndicators / kLineDeputyIndicators / timeLineDeputyIndicators | 主图/副图/分时副图指标 |
| adjustingType | 复权方式（前复权/后复权/不复权） |
| mainPrecision / deputyPrecision / amountPrecision | 价格/数量小数位 |
| enableLoadPreviousData | 加载历史数据 |
| isNeedAvgLine | 均线 |
| kLineChartItemWidth | K线柱宽 |
| riseFallType | 涨跌样式（蜡烛/柱） |
| klineType | K线类型 |
| isNeedPriceGap | 价格跳空 |
| enableKlinePrepost / enableKlineOvernight | 盘前盘后/夜盘 K线 |

### 显示开关（isNeed*/enable* 族，20+）
`isNeedOpenLastDone 最新价线 / isNeedOpenActivity 活跃度 / isNeedOpenOrderPoint 订单点 /
isNeedOpenHoldCost 持仓成本线 / isNeedShowDrawShape 画线 / enableChartDrag 拖拽 /
enableChartSetting 设置入口 / enableShowBaseLegend 基础图例 / enableKlineCandleEvent 蜡烛事件 /
isHistoryTimeline 历史时间轴 / enableShowHistoryEntry 历史分时入口 / isNeedCYQ 筹码分布 +
CYQType 筹码类型 / enableManageScroll / enableTimeShareTrendColor 分时趋势色 /
isShowAdjustingType 显示复权标记 / isLandscape 横屏 / needChartTrade / enableChartHoldTrade /
enableChartTradeMove 图内交易点移动`

### 布局与轴
`chartWidth/Height / chartInsets / topChartAxisInterval 顶部轴间隔 / paddingPercent /
hideMainYaxisLabel 隐藏主图Y轴标签 / titleFontSize / timeZoneOffsetSeconds 时区偏移`

### 主题与配色（完整色板字段）
`themeType / themeId / backgroundColor / textColor / secondaryTextColor / gridLineColor /
crosslineColor 十字线 / priceNoChangeColor 平盘 / priceRedColor 涨 / priceGreenColor 跌 /
lastPriceColor 最新价 / prevCloseColor 昨收 / timeShare*(AvgPrice/Line/Fill/PricePointBorder/
Separator/OtherLine/OtherFill) 分时全家 / blueColor greenColor purpleColor yellowColor cyanColor`

### 市场样式
`marketCNTimeLineStyle 沪深深分时样式 / marketOtherTimeLineStyle 港美分时样式`（A股四段式 vs 港美连续式——**分时图要按市场区分渲染**）

## 二、当日端点差集：8 个未收录端点（全部归因完毕）

今日客户端调用 69 端点，mock 覆盖 44 个，**25 个未收录**中剔除系统类（/_ping、auth 等）后，8 个业务端点归因如下：

| 端点 | 归属 crate | 地图修正 |
|---|---|---|
| `POST /v1/calc/filter/ai/search` + `GET /calc/screener/ai/user/strategy` + `/v1/calc/filter/{indicator/industry/tag}/config` | **screener/panel.rs** | ⭐ **选股器筛选执行引擎找到了**！screener.md 之前写"筛选大概率在服务端、二期逆向"——现在端点名实锤：`calc/filter` 族即筛选计算服务，AI 选股走 `ai/search`。**二期直接逆向这 5 个端点即可，不用再找** |
| `GET /content/stock_news/posts` | **news/news.rs** | 资讯页签数据源实锤（screener.md v2 写的"待逆向"→已找到端点名） |
| `GET /v4/gemini/optionchain-date-list` | **option_analysis/strike_distribution.rs** | 期权链日期列表端点（v4/gemini 前缀，option_chain 域） |
| `GET /v2/stock/activity/klines` | 图表域（activity.rs 呼应） | 活跃度 K线（chart 配置 isNeedOpenActivity 对应数据源） |
| `GET /v1/indicator/update_user_indicator` | depth/indicators 域 | 用户自定义指标上报 |
| `GET /watchlist/draw_shapes` | 图表画线 | 画线图形云同步端点（画线工具二期） |
| `GET /v1/babbage/chats` | **ai_panel/search_view.rs** | AI 会话列表接口（babbage = 官方 AI 服务代号） |
| `/portfolio/asset` | assets 域 | 资产聚合 |

## 三、稳定性结论

- 端点层：69 个今日端点 100% 归类（44 已有 mock + 25 新收录并归因）
- crate 层：142 个全部定级（前两轮完成）
- 结构层：kvstore 37 键、dock 注册表、订单表列配置均已入库
- **本轮后，新增证据源只剩两类不可预知项**：① 用户开启新功能产生的新 kvstore 键（可增量补）② 二期逆向时的新端点参数细节（已锁端点名，只剩 body）
- **地图进入稳定态：后续施工中遇到字段疑问，先查 9 份地图 + `/tmp/lb_strings_full.txt`，查无再有才需要新逆向。**

## 四、地图库终态（10 份）

```
README.md            总纲+三轮台账+主题token
review-patch.md      二轮漏项台账
review-patch-4.md    四轮：表格列真值+订单接口全表
review-patch-5.md    本文件：图表配置全集+端点差集归因
screener.md v2       quant.md    quote-detail.md
market.md            assets.md   trade.md      ai.md
```

---
*生成：逆向组 2026-11-26 第五轮；证据源：gpui.2026-11-26.log（当日全量请求）× mock_responses.json 差集 × lb_strings_full.txt 归因*
