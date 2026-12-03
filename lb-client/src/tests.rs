use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{FutureExt, SinkExt, StreamExt};
use prost::Message;
use reqwest::Url;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::{Instant, timeout},
};
use tokio_tungstenite::{accept_async, tungstenite::Message as WsMessage};

use crate::{
    Candle, Credentials, LbClient, LbError, Period, QuoteSocket, QuoteStore, QuoteStoreHandle,
    QuoteStoreOptions, SourceKind, StoreEvent,
    cache::CandleCache,
    frame::{Frame, Kind},
    http_sign,
    market::HistoryRequest,
    proto::{control, gateway, quote},
};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn synthetic_token(exp: u64) -> String {
    format!(
        "header.{}.test",
        URL_SAFE_NO_PAD.encode(json!({"exp": exp}).to_string())
    )
}

fn local_client(address: SocketAddr, credentials: Option<Credentials>) -> LbClient {
    LbClient::with_origin(
        Url::parse(&format!("http://{address}")).unwrap(),
        "test-device".to_owned(),
        credentials,
        None,
    )
    .unwrap()
}

async fn read_request(listener: &TcpListener) -> (tokio::net::TcpStream, String, Value) {
    let (stream, head, body) = read_request_bytes(listener).await;
    let body = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap()
    };
    (stream, head, body)
}

async fn read_request_bytes(listener: &TcpListener) -> (tokio::net::TcpStream, String, Vec<u8>) {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut raw = Vec::new();
    while !raw.ends_with(b"\r\n\r\n") {
        raw.push(stream.read_u8().await.unwrap());
    }
    let head = String::from_utf8(raw).unwrap();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .map_or(0, |value| value.parse().unwrap());
    let mut bytes = vec![0; length];
    stream.read_exact(&mut bytes).await.unwrap();
    (stream, head, bytes)
}

async fn json_reply(mut stream: tokio::net::TcpStream, body: Value) {
    let body = body.to_string();
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).await.unwrap();
}

#[tokio::test]
async fn social_reads_use_the_session_and_forward_queries() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let token = synthetic_token(now() + 3600);
    let credentials = Credentials::new(token.clone(), String::new(), String::new()).unwrap();
    let client = local_client(listener.local_addr().unwrap(), Some(credentials));
    let server = tokio::spawn(async move {
        for resource in [
            "/v2/social/comments?counter_id=ST/HK/700&offset=0&limit=20",
            "/v2/social/topics?symbol=00700.HK",
            "/v3/social/activities/featured",
        ] {
            let (stream, head, body) = read_request_bytes(&listener).await;
            assert!(head.starts_with(&format!("GET {resource} HTTP/1.1\r\n")));
            assert!(head.contains(&format!("authorization: {token}\r\n")));
            assert!(body.is_empty());
            json_reply(stream, json!({"code": 0, "data": {"list": []}})).await;
        }
    });

    timeout(Duration::from_secs(5), async {
        let query = [
            ("counter_id", "ST/HK/700"),
            ("offset", "0"),
            ("limit", "20"),
        ];
        assert_eq!(
            client.social_comments(&query).await.unwrap().data,
            json!({"list": []})
        );
        client
            .social_topics(&[("symbol", "00700.HK")])
            .await
            .unwrap();
        client.social_activities_featured().await.unwrap();
        server.await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn option_chain_requests_sign_the_date_and_protobuf_snapshots_with_the_session() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let token = synthetic_token(now() + 3600);
    let credentials = Credentials::new(token.clone(), String::new(), String::new()).unwrap();
    let client = local_client(listener.local_addr().unwrap(), Some(credentials));
    let server = tokio::spawn(async move {
        let verify = |head: &str, method, resource| {
            assert!(head.starts_with(&format!("{method} {resource} HTTP/1.1\r\n")));
            assert!(head.contains(&format!("authorization: {token}\r\n")));
            assert!(!head.contains("x-authorization:"));
            let timestamp = head
                .lines()
                .find_map(|line| line.strip_prefix("x-timestamp: "))
                .unwrap();
            let signature = http_sign::sign(method, resource, timestamp, &token, None);
            assert!(head.contains(&format!("x-api-signature: {signature}\r\n")));
        };
        let (stream, head, _) = read_request(&listener).await;
        verify(
            &head,
            "GET",
            "/v4/gemini/optionchain-date-list?underlying_counter_id=ST/US/AAPL",
        );
        json_reply(stream, json!({"code": 0, "data": {"expire_date_list": []}})).await;

        let (mut stream, head, _) = read_request(&listener).await;
        verify(
            &head,
            "GET",
            "/v4/gemini/option-list?underlying_counter_id=ST/US/AAPL&expire_date=2026-12-04&standard_attr=1",
        );
        stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();

        let (mut stream, head, body) = read_request_bytes(&listener).await;
        verify(&head, "POST", "/v2/quote/option/fields");
        assert!(head.contains("content-type: application/proto\r\n"));
        let request = gateway::OptionFieldsRequest::decode(body.as_slice()).unwrap();
        assert_eq!(request.securities[0].counter_id, "COUNTER");
        assert_eq!(request.fields, [2, 4, 8, 204, 208]);
        let payload = gateway::OptionFieldsResponse {
            securities: vec![gateway::OptionSecurity {
                counter_id: Some("COUNTER".into()),
                field: Some(gateway::OptionFields {
                    amount: Some(0),
                    ..Default::default()
                }),
            }],
        };
        let body = gateway::GatewayResponse {
            code: 0,
            data: Some(gateway::GatewayPayload {
                type_url: "type.googleapis.com/lb.quote.gateway.OptionFieldsResponse".into(),
                value: payload.encode_to_vec(),
            }),
        }
        .encode_to_vec();
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/proto\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.write_all(&body).await.unwrap();
    });

    timeout(Duration::from_secs(5), async {
        client.optionchain_date_list("ST/US/AAPL").await.unwrap();
        assert!(matches!(
            client
                .option_list_with_standard_attr("ST/US/AAPL", "2026-12-04", "1")
                .await,
            Err(LbError::Rest {
                status: reqwest::StatusCode::NOT_FOUND,
                ..
            })
        ));
        let quotes = client.option_fields(&["COUNTER"]).await.unwrap();
        let quote = quotes[0].field.as_ref().unwrap();
        assert_eq!(quote.amount, Some(0));
        assert_eq!(quote.last_done, None);
        server.await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn account_scoped_requests_send_the_account_token_with_the_existing_signature() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let token = synthetic_token(now() + 3600);
    let account_token = synthetic_token(now() + 1800);
    let credentials = Credentials::from_capture(
        &serde_json::to_vec(&json!({"token": token, "account_token": account_token})).unwrap(),
    )
    .unwrap();
    let client = local_client(listener.local_addr().unwrap(), Some(credentials));
    let server = tokio::spawn(async move {
        for resource in [
            "/v1/portfolio/pnl/latest_dt",
            "/portfolio/asset/GetProfitAnalysisSummary?currency=CNH&start=1795449600&end=1795622399",
            "/v1/orders/trade_analysis?market=HK",
            "/v6/portfolio/detail",
        ] {
            let (stream, head, _) = read_request(&listener).await;
            assert!(head.starts_with(&format!("GET {resource} HTTP/1.1\r\n")));
            assert!(head.contains(&format!("authorization: {token}\r\n")));
            if resource == "/v6/portfolio/detail" {
                assert!(!head.contains("x-authorization:"));
            } else {
                assert!(head.contains(&format!("x-authorization: {account_token}\r\n")));
            }
            let timestamp = head
                .lines()
                .find_map(|line| line.strip_prefix("x-timestamp: "))
                .unwrap();
            let signature = http_sign::sign("get", resource, timestamp, &token, None);
            assert!(head.contains(&format!("x-api-signature: {signature}\r\n")));
            json_reply(stream, json!({"code": 0, "data": {}})).await;
        }
    });

    timeout(Duration::from_secs(5), async {
        client.pnl_latest_dt().await.unwrap();
        client
            .pnl_profit_summary("CNH", 1795449600, 1795622399)
            .await
            .unwrap();
        client.trade_analysis("HK").await.unwrap();
        client.portfolio().await.unwrap();
        server.await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn account_scoped_requests_reject_missing_or_expired_account_authorization() {
    let token = synthetic_token(now() + 3600);
    for data in [
        json!({"token": token}),
        json!({"token": token, "account_token": synthetic_token(now() - 5)}),
    ] {
        let credentials = Credentials::from_capture(&serde_json::to_vec(&data).unwrap()).unwrap();
        let client = local_client("127.0.0.1:1".parse().unwrap(), Some(credentials));
        assert!(matches!(
            client.pnl_latest_dt().await,
            Err(LbError::AccountAuthorizationRequired)
        ));
        assert!(matches!(
            client.trade_analysis("US").await,
            Err(LbError::AccountAuthorizationRequired)
        ));
    }
}

#[tokio::test]
async fn expired_session_is_renewed_once_for_concurrent_rest_requests() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let expired = synthetic_token(now() - 5);
    let renewed = synthetic_token(now() + 3600);
    let client = local_client(
        listener.local_addr().unwrap(),
        Some(
            Credentials::new(
                expired.clone(),
                "old-refresh".to_owned(),
                "test nickname".to_owned(),
            )
            .unwrap(),
        ),
    );
    let new_token = renewed.clone();

    let server = tokio::spawn(async move {
        let (stream, head, body) = read_request(&listener).await;
        assert!(head.starts_with("POST /auth/refresh_token HTTP/1.1\r\n"));
        assert!(head.contains(&format!("authorization: {expired}\r\n")));
        assert_eq!(body, json!({"refresh_token":"old-refresh"}));
        let mut previous = Instant::now();
        json_reply(
            stream,
            json!({"code":0, "data":{"token":new_token,"refresh_token":"rotated"}}),
        )
        .await;

        for _ in 0..2 {
            let (stream, head, _) = read_request(&listener).await;
            let interval = previous.elapsed();
            previous = Instant::now();
            assert!(
                interval >= Duration::from_millis(145),
                "request interval {interval:?}"
            );
            let resource = "/v1/quote/flow/kline?counter_id=ST/SH/600519&count=3";
            assert!(head.starts_with(&format!("GET {resource} HTTP/1.1\r\n")));
            assert!(head.contains(&format!("authorization: {new_token}\r\n")));
            let timestamp = head
                .lines()
                .find_map(|line| line.strip_prefix("x-timestamp: "))
                .unwrap();
            let signature = http_sign::sign("get", resource, timestamp, &new_token, None);
            assert!(head.contains(&format!("x-api-signature: {signature}\r\n")));
            json_reply(stream, json!({"code":0,"data":{"flowklines":[]}})).await;
        }
    });

    timeout(Duration::from_secs(5), async {
        let (first, second) = tokio::join!(
            client.flow_kline("ST/SH/600519", 3),
            client.flow_kline("ST/SH/600519", 3),
        );
        assert!(first.is_ok(), "{first:?}");
        assert!(second.is_ok(), "{second:?}");
        server.await.unwrap();
    })
    .await
    .unwrap();
    let credentials = client.credentials().await.unwrap();
    assert_eq!(credentials.token(), renewed);
    assert_eq!(credentials.refresh_token(), "rotated");
    assert_eq!(credentials.nickname(), "test nickname");
}

#[tokio::test]
async fn refresh_observer_receives_readable_credentials_after_unlock() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let account_token = synthetic_token(now() + 3600);
    let expired = Credentials::from_data(&json!({
        "token": synthetic_token(now() - 5),
        "refresh_token": "old",
        "account_token": account_token,
        "nickname": "test nickname",
    }))
    .unwrap();
    let client = Arc::new(local_client(listener.local_addr().unwrap(), Some(expired)));
    let weak_client = Arc::downgrade(&client);
    let (observed, observation) = std::sync::mpsc::channel();
    client
        .set_refresh_observer(Arc::new(move |payload| {
            let client = weak_client.upgrade().unwrap();
            let current = tokio::task::unconstrained(client.credentials())
                .now_or_never()
                .expect("session lock must be released before invoking the observer")
                .unwrap();
            let persisted = Credentials::from_capture(payload.as_bytes()).unwrap();
            assert_eq!(persisted.token(), current.token());
            assert_eq!(persisted.refresh_token(), current.refresh_token());
            observed.send(persisted).unwrap();
        }))
        .await;

    let server = tokio::spawn(async move {
        let (stream, _, _) = read_request(&listener).await;
        json_reply(
            stream,
            json!({"code":0, "data":{"token":synthetic_token(now() + 3600),"refresh_token":"rotated"}}),
        )
        .await;
    });
    let renewed = timeout(Duration::from_secs(5), client.keepalive())
        .await
        .unwrap()
        .unwrap();
    server.await.unwrap();
    let restored = observation.try_recv().unwrap();
    assert_eq!(restored.token(), renewed.token());
    assert_eq!(restored.account_token().unwrap(), account_token);
    assert_eq!(restored.nickname(), "test nickname");
}

#[tokio::test]
async fn a_data_request_reports_the_server_code_when_renewal_is_rejected() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let expired = Credentials::new(synthetic_token(now() - 5), "old".into(), "".into()).unwrap();
    let client = local_client(listener.local_addr().unwrap(), Some(expired));
    let (observe, observed) = std::sync::mpsc::channel();
    client
        .set_renewal_rejection_observer(Arc::new(move |error| {
            let LbError::SessionRenewal(cause) = error else {
                panic!("expected a renewal rejection");
            };
            let LbError::Rest { status, code, .. } = cause.as_ref() else {
                panic!("expected a REST error");
            };
            observe.send((status.as_u16(), *code)).unwrap();
        }))
        .await;
    let server = tokio::spawn(async move {
        let (mut stream, head, _) = read_request(&listener).await;
        assert!(head.starts_with("POST /auth/refresh_token HTTP/1.1\r\n"));
        let body = r#"{"code":403201}"#;
        let response = format!(
            "HTTP/1.1 403 Forbidden\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(response.as_bytes()).await.unwrap();
    });

    let result = timeout(Duration::from_secs(5), client.flow_kline("ST/SH/600519", 3))
        .await
        .unwrap();
    assert!(matches!(result, Err(LbError::SessionRenewal(_))));
    assert_eq!(observed.try_recv().unwrap(), (403, Some(403201)));
    assert!(client.credentials().await.is_none());
    server.await.unwrap();
}

#[tokio::test]
async fn scan_returns_png_and_polls_at_two_second_intervals() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = local_client(listener.local_addr().unwrap(), None);
    let token = synthetic_token(now() + 3600);
    let next_token = token.clone();
    let server = tokio::spawn(async move {
        let (stream, head, _) = read_request(&listener).await;
        assert!(head.starts_with("POST /v1/auth/request_scan_login HTTP/1.1\r\n"));
        json_reply(
            stream,
            json!({"code":0,"data":{"token":"scan-fixture","expires_in":"10"}}),
        )
        .await;
        let mut previous = Instant::now();
        for credentials in [
            Value::Null,
            json!({"token":next_token, "refresh_token":"refresh"}),
        ] {
            let (stream, head, body) = read_request(&listener).await;
            assert!(previous.elapsed() >= Duration::from_millis(1990));
            previous = Instant::now();
            assert!(head.starts_with("POST /v1/auth/scan_login HTTP/1.1\r\n"));
            assert_eq!(body, json!({"token":"scan-fixture"}));
            json_reply(stream, json!({"code":0,"data":{"credentials":credentials}})).await;
        }
    });
    let challenge = client.request_scan().await.unwrap();
    assert!(challenge.png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(
        client.complete_scan(&challenge).await.unwrap().token(),
        token
    );
    server.await.unwrap();
}

#[tokio::test]
async fn quote_socket_authenticates_subscribes_and_keeps_early_push() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();

        let request = socket.next().await.unwrap().unwrap().into_data();
        let request = Frame::decode(&request).unwrap();
        assert_eq!(request.kind, Kind::Request { id: 1 });
        assert_eq!(request.command, 2);
        assert_eq!(
            control::AuthRequest::decode(&*request.body).unwrap().token,
            "fixture-otp"
        );
        let body = control::DesktopAuthResponse {
            session_id: "fixture-session".to_owned(),
            expires: 3600,
            online: "1".to_owned(),
            extra: String::new(),
        };
        socket
            .send(WsMessage::Binary(
                Frame::response(2, 1, &body.encode_to_vec()).unwrap().into(),
            ))
            .await
            .unwrap();

        let request = socket.next().await.unwrap().unwrap().into_data();
        let request = Frame::decode(&request).unwrap();
        assert_eq!(request.kind, Kind::Request { id: 2 });
        assert_eq!(request.command, 6);
        let subscription = quote::SubscribeRequest::decode(&*request.body).unwrap();
        assert_eq!(subscription.symbol, ["600519.SH"]);
        assert_eq!(subscription.sub_type, [1, 2]);
        assert!(subscription.is_first_push);

        let body = quote::PushQuote {
            symbol: "600519.SH".to_owned(),
            last_done: "1400.00".to_owned(),
            ..Default::default()
        }
        .encode_to_vec();
        let mut push = vec![3, 101, 0, 0];
        push.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        push.extend_from_slice(&body);
        socket.send(WsMessage::Binary(push.into())).await.unwrap();
        socket
            .send(WsMessage::Binary(
                Frame::response(6, 2, &[]).unwrap().into(),
            ))
            .await
            .unwrap();
    });

    timeout(Duration::from_secs(3), async {
        let (mut socket, auth) = QuoteSocket::connect_with_otp(&url, "fixture-otp".to_owned())
            .await
            .unwrap();
        assert_eq!(auth.session_id, "fixture-session");
        socket
            .subscribe(vec!["600519.SH".to_owned()])
            .await
            .unwrap();
        let push = socket.next_push().await.unwrap();
        assert_eq!(push.command, 101);
        let quote = push.quote().unwrap().unwrap();
        assert_eq!(quote.symbol, "600519.SH");
        assert_eq!(quote.last_done, "1400.00");
        server.await.unwrap();
    })
    .await
    .unwrap();
}

#[test]
fn store_delivers_cached_private_candles_through_contract_channel() {
    let candle = Candle {
        time: 42,
        open: 13.0,
        high: 15.0,
        low: 12.0,
        close: 14.0,
        volume: 2,
        turnover: 26.0,
    };
    let key = HistoryRequest {
        symbol: "600519.SH".to_owned(),
        period: Period::Day,
    };
    let dir = std::env::temp_dir();
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = dir.join(format!(
        "lb-client-cache-{}-{suffix}.sqlite",
        std::process::id()
    ));
    {
        let cache = CandleCache::open(&path).unwrap();
        cache.save(SourceKind::Private, &key, &[candle]).unwrap();
        assert!(cache.load(SourceKind::OpenApi, &key).unwrap().is_none());
    }

    let token = Credentials::new(
        synthetic_token(now() + 3600),
        String::new(),
        "Fixture".to_owned(),
    )
    .unwrap();
    let client = local_client("127.0.0.1:1".parse().unwrap(), Some(token));
    let store = QuoteStore::new(client, QuoteStoreOptions::new(path.clone())).unwrap();
    let receiver = store.subscribe();
    store.load_candles(key.symbol.clone(), key.period);
    loop {
        if let StoreEvent::CandleReplaced {
            symbol,
            period,
            candles,
        } = receiver.recv_timeout(Duration::from_secs(1)).unwrap()
        {
            assert_eq!(symbol, key.symbol);
            assert_eq!(period, key.period);
            assert_eq!(candles.len(), 1);
            assert_eq!(candles[0].close, candle.close);
            break;
        }
    }
    drop(store);
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn private_candles_reach_the_store_without_a_quote_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let credentials = Credentials::new(
        synthetic_token(now() + 3600),
        String::new(),
        "Fixture".into(),
    )
    .unwrap();
    let client = local_client(listener.local_addr().unwrap(), Some(credentials));
    let store = QuoteStore::new(client, QuoteStoreOptions::new(":memory:")).unwrap();
    let events = store.subscribe();
    store.load_candles("600519.SH".into(), Period::Day);

    timeout(Duration::from_secs(5), async {
        let (mut stream, head, _) = read_request_bytes(&listener).await;
        assert!(head.starts_with("GET /v3/quote/kline?counter_id=ST/SH/600519&line_type=1000&"));
        let payload = gateway::KlineResponse {
            klines: vec![gateway::Kline {
                timestamp: 42,
                open: "13".into(),
                high: "15".into(),
                low: "12".into(),
                close: "14".into(),
                volume: 2,
                turnover: "26".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let body = gateway::GatewayResponse {
            code: 0,
            data: Some(gateway::GatewayPayload {
                type_url: "type.googleapis.com/lb.quote.gateway.KlineResponse".into(),
                value: payload.encode_to_vec(),
            }),
        }
        .encode_to_vec();
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/proto\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.write_all(&body).await.unwrap();

        loop {
            if let Ok(StoreEvent::CandleReplaced { symbol, period, candles }) = events.try_recv() {
                assert_eq!(symbol, "600519.SH");
                assert_eq!(period, Period::Day);
                assert_eq!(candles.len(), 1);
                assert_eq!(candles[0].close, 14.0);
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}
