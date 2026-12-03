# lb-client 实现任务书（给 Codex）

## 你的任务
在 `/Volumes/outside/orbstack/长桥/lb-app/lb-client/` 创建一个 Rust crate，实现长桥私有 API 客户端。

**唯一的规格真相源**：`/Volumes/outside/orbstack/长桥/lb-app/CONTRACT.md`
—— 重点读「lb-client 实现规格（给 Codex 的确定性施工图）」整节 + 「v1.1 补充」的 B 节（QuoteStoreHandle 完整接口）。
同时实现 `lb-contract` crate（`../lb-contract/src/lib.rs`）中定义的 `QuoteStoreHandle` trait（引用方式 `lb-contract = { path = "../lb-contract" }`）。

## 验收标准（全部满足才算完成，写完必须自己跑通）
1. `cargo test -p lb-client`：签名单元测试向量逐字节匹配（CONTRACT.md 第 1 节有完整测试向量）
2. 真实请求 `GET /v1/quote/flow/kline?counter_id=ST/SH/600519&count=3` 返回 HTTP 200 + 茅台资金流 JSON
3. WSS `wss://quote.lbkrs.com/?version=2&codec=1&platform=5` 发 AUTH 帧（cmd=2）收到 AuthResponse(status=0)
4. SUBSCRIBE 600519.SH 后 10 秒内收到至少 1 帧 Push（type=3, cmd=101）
5. 实现完整后跑：`cargo build` 无错误无警告（warnings 也清掉）

## 测试凭据（真实有效，已登录会话）
- JWT + refresh_token：`/tmp/lb-mitm/credentials.json` → `data.credentials.token` / `.refresh_token`（JSON 格式，token 是 body 里的字符串）
- 设备 ID（随便稳定 UUID 均可）：`D05C5C2F-19D5-5564-80CA-6BC70E6386FD.251`
- 登录后 API key：`be28a2a8c8c503c266345c95efa5cedd`
- 签名 key（68字符）：`29fe09323c36095976771c2581d64f9895070c3f272858b48ab59f58a23fe284`

## 技术约束
- workspace：把 `lb-client` 加入 `/Volumes/outside/orbstack/长桥/lb-app/Cargo.toml` 的 members
- 禁止拉取任何第三方网络库以外的大依赖；HTTP 用 `reqwest`（rustls 特性），WS 用 `tokio-tungstenite`（rustls），protobuf 用 `prost` + 官方 proto 文件 `~`（proto 源文件在 `/tmp/lb-mitm/proto/openapi-protobufs/`，用 `prost-build` 或手写生成，禁止手抄字段）
- **频率限制**：所有 REST 请求间隔 ≥150ms（服务器限频 10QPS），不要写密集轮询
- 所有错误用 `thiserror` 定义 `LbError`，不允许 `unwrap()` 出现在非测试代码
- Cargo.toml 加 `[profile.dev.package."*"] opt-level = 2` 到 workspace 根（gpui 依赖需要）

## 完成后
把测试输出（cargo test + 验收脚本运行结果）写到 `lb-client/ACCEPTANCE.md`。
