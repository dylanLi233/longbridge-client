# lb-contract — 逆向组与 UI 组的唯一契约

> 本文件是**唯一的接口真相源**。逆向组（阿布）改协议时更新本文件并 bump `CONTRACT_VERSION`；
> UI 组只依赖本文件描述的类型和语义，永远不看抓包文件。

CONTRACT_VERSION = 2

版本 2 移除 Store 的 Mock 回放源。可选数据源为 `Private` 和 `OpenApi`。

## 数据模型（lb-client 导出，UI 消费）

```rust
// 所有数值都是字符串原样透传（服务端就是这么给的），格式化归 UI 层
pub struct Quote {
    pub symbol:      String,      // "600519.SH" / "00700.HK"
    pub name:        String,      // "贵州茅台"
    pub last_done:   String,      // 最新价 "1700.50"
    pub prev_close:  String,
    pub open:        String,
    pub high:        String,
    pub low:         String,
    pub volume:      u64,
    pub turnover:    f64,
    pub change:      String,      // 涨跌额
    pub change_percent: String,   // 涨跌幅 "0.0252"（小数形式）
    pub timestamp:   i64,         // unix 秒
    pub trade_status: u32,        // 服务端原值，UI 查表转文字
}

pub struct Candle {              // K 线
    pub time:    i64,             // unix 秒（bar 开始时间）
    pub open:    f64,
    pub high:    f64,
    pub low:     f64,
    pub close:   f64,
    pub volume:  u64,
    pub turnover: f64,
}

pub enum Period { Min1, Min5, Min15, Min30, Min60, Day, Week, Month }

pub struct Depth {               // 盘口
    pub bids: Vec<(String, i64)>,  // (价格, 量) 按价降序
    pub asks: Vec<(String, i64)>,
}

pub struct FlowDetail {          // 资金流（大中小单）
    pub timestamp: i64,
    pub inflow_large:  String,
    pub inflow_medium: String,
    pub inflow_small:  String,
    pub outflow_large: String,
    pub outflow_medium: String,
    pub outflow_small: String,
    pub next_pull_secs: u64,       // 建议轮询间隔
}

pub struct ChangeAlert {         // 异动
    pub symbol: String,
    pub name: String,
    pub alert_type: u32,           // 8=52周新低 5=大笔买入 ...（对照表见下）
    pub alert_name: String,        // 服务端已给文案
    pub timestamp: i64,
    pub values: Vec<String>,
}
```

## UI 侧唯一入口：QuoteStore 事件流

```rust
// UI 永远只订阅这个 enum，永远不发网络请求
pub enum StoreEvent {
    QuoteUpdated(Quote),               // 单标的报价快照变化
    CandleAppended { symbol: String, candle: Candle },  // K线新bar
    CandleReplaced { symbol: String, period: Period, candles: Arc<Vec<Candle>> }, // 历史重放
    DepthUpdated { symbol: String, depth: Arc<Depth> },
    FlowUpdated(FlowDetail),
    AlertsBatch(Vec<ChangeAlert>),     // 已按 Store 节流合批（50ms）
    SessionState(SessionState),        // 登录态变化（UI 据此切登录页/主界面）
}

pub enum SessionState { LoggedIn(String /*昵称*/), NeedsScan(QrCodeImage), Expired }
```

## Store 行为契约（UI 可以假设的）

| 保证 | 说明 |
|---|---|
| 合批 | Push 类事件至少 50ms 间隔，UI 不会被高频帧打满 |
| 线程 | 所有事件在 GPUI 主线程投递（Store 内部做完跳线程） |
| 缓存 | K 线历史命中本地 SQLite，切换标的 <5ms 返回（无网络） |
| 幂等 | QuoteUpdated 同一 symbol 乱序到达时 Store 保证最后写入者赢 |
| 断线 | 网络断开 UI 无感知，Store 自动重连+重订阅，恢复后补发 QuoteUpdated |

## UI 调用 Store 的方法（全部非阻塞）

```rust
impl QuoteStore {
    pub fn watch(&self, symbols: &[&str]);                    // 自选列表订阅
    pub fn unwatch(&self, symbols: &[&str]);
    pub fn load_candles(&self, symbol: &str, period: Period); // 异步，完成后发 CandleReplaced
    pub fn login_scan(&self) -> QrCodeImage;                  // 返回二维码，扫码后事件通知
    pub fn set_source(&self, source: SourceKind);             // Private | OpenApi
}
```

## 逆向组承诺（lb-client 内部实现细节，UI 不关心）

- 签名：`HMAC-SHA256(key, "{m}|{path}|{ts}|token={jwt}")`，key 已提取（见 signature_algo.json）
- 续期：refresh_token 静默续 JWT，UI 只在收到 `SessionState::NeedsScan` 时才显示登录页
- WSS：OTP 获取 + 订阅 + 断线重连全部内部处理

## 变更流程

逆向组发现协议变化 → 改 lb-client 内部适配 → **数据模型不变则不通知 UI 组**；
模型必变时：本文件加版本记录 + 新字段一律 `Option<T>`（旧 UI 不改也能编译）。

---

## v1.1 补充（2026-11-25 晚，回应 UI 组问题）

### A. trade_status 状态码对照表（服务端原值 → 文案）

| 值 | 中文 | 英文 |
|---|---|---|
| 1004 | 竞价中 | Auction |
| 1005 | 竞价未匹配 | Auction No Match |
| 1010 | 竞价匹配 | Auction Match |
| 108 | 交易中 | Trading |
| 200 | 已收盘 | Closed |
| 201 | 盘前 | Pre-Market |
| 202 | 盘后 | Post-Market |
| 205 | 收盘中 | Closed (Mid-Day Break) |
| 206 | 尾盘竞价 | Closing Auction |
| 210 | 盘中停牌 | Suspended |
| 301 | 已退市 | Delisted |
| 303 | 待上市 | Wait Listing |
| other | 未知 | Unknown |

（来源：抓包 `/v1/quote/market/status` + `/v1/quote/change/list` 实际值；未穷举值一律显示 `--`）

### B. QuoteStoreHandle v1.1 完整接口（以 lib.rs 为准，本节为语义说明）

```rust
pub trait QuoteStoreHandle: Send + Sync {
    fn watch(&self, symbols: Vec<String>);
    fn unwatch(&self, symbols: Vec<String>);
    fn load_candles(&self, symbol: String, period: Period);
    fn set_source(&self, source: SourceKind);
    /// v1.1 新增：登录流程（返回二维码 PNG bytes，扫码结果走 StoreEvent::SessionState）
    fn login_scan(&self) -> Vec<u8>;
    /// v1.1 新增：UI 订阅事件流（Store 内部 mpsc，UI 持 Receiver 在 gpui executor 里 poll）
    fn subscribe(&self) -> std::sync::mpsc::Receiver<StoreEvent>;
}
```

- `SessionState::NeedsScan` 保持 unit variant；二维码通过 `login_scan()` 返回值传递（避免事件携带大块图像数据）
- UI 组**不需要**自建事件 channel 适配器，`subscribe()` 就是官方入口

### C. 涨跌配色

**默认红涨绿跌（A股/港股惯例），设置页提供「涨跌配色」三选项**：红涨绿跌 / 绿涨红跌 / 跟随市场（美股页面自动切换）。
实现建议：`Quote` 增加 `change_percent: f64` 数值字段（v1.2 计划，当前字符串 UI 自行 parse），颜色判断 UI 层做，配置存 gpui GlobalState。

### D. 测试样例

`lb-app/mock-data/mock_responses.json` 保存了 2026-11-25 抓取的 60 个接口响应，供 UI 单测按路径读取。

### E. MVP 分期（建议采纳分期方案）

- **M1（先行）**：Dock 框架 + 自选表 + K 线（CandlestickChart+成交量）+ Mock 回放
- **M2**：盘口 + 资金流 + 异动流 + 模拟扫码登录弹窗
- **M3**：接真数据（lb-client Private 源）+ 设置页（配色切换）

### F. gpui-kit 依赖方式

`gpui-kit = { path = "../../gpui-kit/crates/kit" }` **正确**。注意两点：
1. `lb-app/Cargo.toml` 需加 `[profile.dev.package."*"] opt-level = 2`（gpui-pre debug 不优化会卡）
2. gpui-kit workspace 用 edition 2024 + rustc 1.100，本机已验证编译通过

---

## lb-client 实现规格（给 Codex 的确定性施工图，逆向组已全部验证）

> Codex 只需照本节写 Rust，所有数值/格式均已实测验证，无需任何猜测。
> 验收标准在文末，跑通即为完成。

### 1. 签名模块（http_sign）

```rust
const SIGN_KEY: &str = "29fe09323c36095976771c2581d64f9895070c3f272858b48ab59f58a23fe284"; // 68字符

fn sign(method_lower: &str, path_with_query: &str, ts: &str, jwt: &str) -> String {
    let msg = format!("{method_lower}|{path_with_query}|{ts}|token={jwt}");
    let mac = hmac_sha256(SIGN_KEY.as_bytes(), msg.as_bytes());
    base64_std(mac) // 标准 base64
}
// ts 格式: "1795604337284.645" = 毫秒.毫秒后3位（即 f64 秒格式化 %d.%03d）
```

测试向量（真实抓包，必须逐字节匹配）：
- key = 上面的 68 字符
- msg = `get|/v6/portfolio/detail|1795601054772.298|token=<JWT>`（JWT 用 credentials.json 里的）
- 期望 sig = `6F6x0MiX7RudZZM/Li/yDcLeM4t+Qpzp/QUC7NypFZs=`

### 2. 请求头模板

```
authorization: <JWT, 455字符>
x-api-key: be28a2a8c8c503c266345c95efa5cedd        (登录后; 登录前用 41fc6d99c85b024dd0bf4c3266e506c1)
x-api-signature: <上面算的>
x-timestamp: <同签名用的 ts>
x-device-id: <任意稳定 UUID，如 D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251>
user-agent: macos/aarch64(26.6.2) engine/v0.12.4 longbridge-gpui/1.2.0
x-app-id: longbridge                                (部分接口需要)
```

### 3. 登录流程

```
POST https://api.lbkrs.com/v1/auth/request_scan_login   → {"data":{"token":"<scan_token>","expires_in":"120"}}
  → 用 scan_token 内容生成二维码（内容格式未验证，直接把 token 串成字符串渲染即可）
用户手机扫码确认后:
POST https://api.lbkrs.com/v1/auth/scan_login  body={"token":"<scan_token>"}   (轮询 2s)
  → 未扫码: {"data":{"credentials":null,...}}
  → 已确认: {"data":{"credentials":{"token":"<JWT>","refresh_token":"<RT>"},"member_info":{...}}}
续期: POST https://api.lbkrs.com/auth/refresh_token (JWT 过期前调，refresh_token 30天有效)
```

### 4. WSS 行情通道（已 100% 验证）

```
URL: wss://quote.lbkrs.com/?version=2&codec=1&platform=5
OTP: GET https://api.lbkrs.com/v2/websocket/otp (带签名头) → {"data":{"otp":"<68字符>"}}

帧格式 v2 (BigEndian):
  [1B: type低4位|verify<<4|gzip<<5|reserve<<6]   type: 1=Request 2=Response 3=Push
  [1B: cmd_code]                                  AUTH=2 SUBSCRIBE=6 PUSH_QUOTE=101
  [4B: request_id BE]
  [2B: timeout_ms BE]                             (Request 才有)
  [2B: metadata_len BE]                           (v2 新增！不能漏)
  [3B: body_len BE]
  [metadata bytes][body protobuf]

AUTH: cmd=2, body=AuthRequest{ token: <OTP全文(68字符，非JWT!)> }   ← protobuf control.proto
  → Response status=0, body=AuthResponse{session_id, expires, limit, online}
SUBSCRIBE: cmd=6, body=SubscribeRequest{ symbol:["600519.SH"], sub_type:[1=QUOTE,2=DEPTH], is_first_push:true }
  → 推送: type=3, cmd=101, body=PushQuoteData
proto 文件: /tmp/lb-mitm/proto/openapi-protobufs/ (control/ 和 quote/)
```

Python 参考实现（已跑通全链路，翻译成 Rust 即可）：见工作区记忆 2026-11-25.md 或问逆向组要 PoC 源码。

### 5. REST 接口清单（A/港股优先，响应结构见 mock_responses.json）

| 路径 | 数据 |
|---|---|
| /v1/quote/flow/kline?counter_id=ST/SH/600519 | 资金流日K |
| /v1/quote/flow/minutes | 资金流分时 |
| /v1/quote/flow/detail | 大中小单 |
| /v1/quote/change/list | 异动流 |
| /v1/quote/brokers | 港股经纪席位 |
| /newmarket/show_industry | 板块行情 |
| /market/concept_stocks | 概念股 |
| /v7/watchlist/groups/all | 自选分组 |
| /v6/portfolio/detail | 持仓 |

### 6. 验收标准（全部通过 = lb-client 完成）

1. `cargo test`：签名测试向量匹配
2. 真实请求 `/v1/quote/flow/kline` 返回 200 + 茅台资金流 JSON
3. WSS AUTH 收到 AuthResponse(status=0)
4. SUBSCRIBE 后 10 秒内收到 ≥1 帧 PushQuoteData
5. Token 刷新逻辑：JWT 过期自动用 refresh_token 续（30 天免扫码）
```

### 7. 关键资产位置

- 测试凭据: /tmp/lb-mitm/credentials.json（含可用 JWT+refresh_token）
- 签名验证样本: /tmp/lb-mitm/sig_pairs.json (962组)
- 官方 proto: /tmp/lb-poc/proto/ 已编译的 Python 版可对照
- Mock 数据: lb-app/mock-data/mock_responses.json (60接口)
