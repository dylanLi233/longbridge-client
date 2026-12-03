# lb-client 验收记录

2026-11-25，macOS arm64，Rust 1.100.0。验收依据为 [CODEX_TASK.md](../CODEX_TASK.md) 和 [CONTRACT.md](../CONTRACT.md)。

| 验收项 | 结果 | 证据 |
| --- | --- | --- |
| `cargo test -p lb-client` 签名向量逐字节匹配 | 通过 | 7 项测试通过，含 `contract_test_vector` |
| 茅台资金流实网请求 | 通过 | 按指定路径和查询参数发出请求。HTTP 200，API code 0，返回 20 条资金流记录 |
| 实网 WSS AUTH `cmd=2`，响应 `status=0` | 受阻 | REST OTP 返回 HTTP 401 / 401005，续期返回 HTTP 403 / 403201。未获得 OTP |
| 实网订阅 `600519.SH` 后 10 秒内收到 `type=3, cmd=101` | 受阻 | 依赖 WSS AUTH。本地 WebSocket 测试已验证订阅和提前到达的推送 |
| JWT 自动续期 | 本地通过，实网受阻 | 本地过期 JWT 触发一次续期，并发请求共用新 JWT，保留服务端轮换的 refresh token。实网续期响应为 `SIGNATURE INVALID` |
| `cargo build` | 通过 | 工作区构建退出码 0，零警告 |

## 命令输出

```text
$ cargo test -p lb-client
running 7 tests
test frame::tests::request_matches_v2_layout ... ok
test frame::tests::response_status_and_push_metadata_are_independent ... ok
test http_sign::tests::contract_test_vector ... ok
test tests::quote_socket_authenticates_subscribes_and_keeps_early_push ... ok
test tests::store_delivers_cached_and_mock_candles_through_contract_channel ... ok
test tests::expired_session_is_renewed_once_for_concurrent_rest_requests ... ok
test tests::scan_returns_png_and_polls_at_two_second_intervals ... ok

test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 4.01s
```

```text
$ cargo test
lb-client: 7 passed, 0 failed
lb-contract: 0 tests
lb-ui: 4 passed, 0 failed

$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.59s

$ cargo fmt -p lb-client -- --check
[退出码 0]

$ cargo clippy -p lb-client --all-targets -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 3.20s
```

```text
$ cargo run -p lb-client --example acceptance
PASS GET /v1/quote/flow/kline?counter_id=ST/SH/600519&count=3 HTTP 200，flowklines 20 条，最新记录 {"close":"","inflow":"75258.45","prev_close":"","timestamp":"1795536000"}
FAIL WSS /v2/websocket/otp: HTTP 401 Unauthorized, API code Some(401005); renewal failed: session renewal rejected: /auth/refresh_token: HTTP 403 Forbidden, API code Some(403201)
[退出码 1]
```

接口收到查询参数 `count=3` 后实际返回 20 条，脚本保留服务端的条数。OTP 接口对测试会话返回「您的账号已在其他地方登录。您已被登出，请重新登录。」扫码请求在本地服务上验证了 PNG 和 2 秒轮询周期。按契约用登录前 API key 发起实网扫码的探测也返回 `403201`，手机扫码确认仍待实测。

## 复跑与接入

签名测试默认读取 `.assets-tmp/credentials.json` 中与原始测试向量对应的 JWT。实网脚本接受单独的凭据文件路径。取得仍在线的会话后，在工作区根目录运行以下命令。

```sh
cargo run -p lb-client --example acceptance -- .assets-tmp/live-credentials.json
```

- `LbClient` 提供签名 REST、扫码和 JWT 续期。所有 REST 请求共享 150ms 发送间隔。
- `QuoteSocket` 通过 OTP 鉴权，处理 v2 帧、心跳、订阅和推送。请求、响应、推送分别使用对应的 v2 帧头，响应状态位于帧头中。protobuf 定义来自指定版本的官方快照，由 `prost-build` 生成。 [官方 protobuf](https://github.com/longportapp/openapi-protobufs/tree/c3c1a3e1dbc08155d150d0a6ee549f2f391de5fb)
- `QuoteStore::new` 接收 `LbClient` 和 `QuoteStoreOptions`，实现 `QuoteStoreHandle`。K 线缓存按数据源、标的和周期索引，推送每 50ms 合批，UI 在 GPUI executor 消费 `subscribe()` 返回的接收器。行情连接恢复时重新订阅并补发快照。
- `login_scan()` 首次调用可能返回空字节并排队创建二维码。收到二维码就绪的 `SessionState::NeedsScan` 后再次调用即可取得 PNG。
- OpenAPI 源使用 `QuoteStoreOptions::open_api_token` 传入 OAuth access token。 [OpenAPI 鉴权说明](https://open.longbridge.com/docs/getting-started) [OpenAPI OTP](https://open.longbridge.com/docs/socket-token-api)
