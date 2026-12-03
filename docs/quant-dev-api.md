# lb-ui 数据接口参考（量化二次开发版）

> 生成时间：2026-11-28 00:30 ｜ 基于 commits c577c02 / 4c834a4 / c687c13
> 所有数据结构已接真数据，可直接用于量化策略开发

## 1. 数据结构速查

### SectorRow（板块行情）`lb-ui/src/store/market_sectors.rs:14`
```rust
pub struct SectorRow {
    pub code: String,           // 板块ID，如 "BK/SG/IN30165"、"BK/US/IN00257"
    pub name: String,           // 板块名：医疗器械/生物技术/鞋类…
    pub market: String,         // "SG" | "US" | "CN" | "HK"
    pub chg: f64,               // 等权涨跌幅（成分股聚合）
    pub rise_num: u32,          // 上涨家数
    pub fall_num: u32,          // 下跌家数
    pub leading_name: String,   // 领涨股名
    pub leading_chg: Option<f64>,
}
```

### 概念清单常量 `lb-ui/src/store/market_sectors.rs:25-44`
- SG 概念 8 个：`BK/SG/IN30165`医疗器械 …（IN30165/30177/30179/30188/30199/30200/30202/30208）
- US 概念 6 个：`BK/US/IN00257`鞋类、IN00261生物技术、IN00277药品零售商…

### 热门美股标的 `lb-ui/src/store.rs:73`
```rust
pub const US_POPULAR_SYMBOLS: &[&str] =
    &["US/AAPL", "US/TSLA", "US/NVDA", "US/MSFT", "US/GOOG"];
// 量化扩展点：往这个常量加 symbol 即自动进入 WSS 订阅+行情卡
```

### Quote / Kline / QuoteSocket `lb-client/src/socket.rs`
- `QuoteSocket`：WSS 行情订阅（US/HK/CN 全市场统一 counter 格式）
- K 线：`klines_proto(counter_id, …)` 三市场统一接口
- 资金流：`flow_detail(counter_id)` / `flow_minutes(counter_id)`

## 2. REST 接口全表 `lb-client/src/rest.rs`

| 方法 | 端点 | 用途 | 量化用途 |
|---|---|---|---|
| GET | /v6/portfolio/detail | 持仓+资产 | 仓位管理 |
| GET | /market/concept_stocks?concept_index=BK/US/IN00257 | 概念成分股明细 | 板块轮动因子 |
| GET | /newmarket/show_industry | 行业板块列表 | 行业因子 |
| GET | /market/indexes | 全球指数（DJI/IXIC/SPX/HSI…） | 宏观信号 |
| GET | /v1/quote/change_list | 涨跌榜 | 动量策略 |
| GET | /v5/quote/stock/fields | 标的字段快照 | 基础数据 |
| WSS | QuoteSocket | 实时推送（price/depth/broker/trade） | 实时信号 |

### counter_id 全格式（三市场统一）
```
ST/US/AAPL   美股个股
ST/HK/00700  港股
ST/SH/600901 A股
IX/US/.DJI   美股指数
BK/US/IN00257 美股概念板块
```

## 3. 量化开发建议路径

1. **板块轮动**：轮询 `concept_stocks` 聚合 SectorRow.chg → 动量排序
2. **实时信号**：往 `US_POPULAR_SYMBOLS` 加自选池 → QuoteSocket 推送驱动
3. **回测数据**：`klines_proto` 拉历史 K 线（三市场同格式，直接对齐）
4. **资金流因子**：`flow_detail` 逐标的拉主力净流入

## 4. 测试与构建

```bash
cargo test -p lb-ui    # 21 项全过
cargo clippy -p lb-ui  # 0 警告
cargo build -p lb-ui   # dev 构建
open target/debug/lb-ui
```

## 5. 已知边界

- WSS 逐标的推送实网只验证到市场摘要级别（报价卡片当前来自 REST 快照），实时推送全量验证待做
- 概念清单目前硬编码（SG 8 个 + US 6 个），动态概念列表接口二期接
- 财报日历（earnings）原 Mock 已删，待接口逆向重建
