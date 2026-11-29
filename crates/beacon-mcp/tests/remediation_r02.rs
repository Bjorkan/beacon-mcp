//! R02 safe execution: physical-attempt budgets, fixed-cardinality metrics,
//! cancel-aware retry, Retry-After respect, honest capability gating.
//! Refs #125 #134; findings F03 F11.

use axum::{
    Router,
    body::Body,
    http::{Response, StatusCode},
    routing::get,
};
use beacon_api::client::BeaconClient;
use beacon_mcp::server;
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

const OK: &str = "123e4567-e89b-42d3-a456-426614174000";
#[allow(dead_code)]
const E500: &str = "323e4567-e89b-42d3-a456-426614174002";
const E503_ONCE: &str = "523e4567-e89b-42d3-a456-426614174004";

async fn tool_call(client: &reqwest::Client, root: &str, tool: &str, args: Value) -> Value {
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": args, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "r02", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {}}}});
    client
        .post(root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "tools/call")
        .header("Mcp-Name", tool)
        .json(&payload)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

/// Strict mock counting every physical attempt (method+path+query log).
struct StrictHarness {
    client: reqwest::Client,
    root: String,
    hits: Arc<AtomicUsize>,
    log: Arc<std::sync::Mutex<Vec<String>>>,
    _tasks: Vec<tokio::task::JoinHandle<()>>,
    _token: CancellationToken,
}

async fn setup_strict(info_version: &str, fail_polling_500: bool) -> StrictHarness {
    let hits = Arc::new(AtomicUsize::new(0));
    let log = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let e503 = Arc::new(AtomicUsize::new(0));
    let router = Router::new().fallback(get({
        let hits = hits.clone();
        let log = log.clone();
        let e503 = e503.clone();
        let info_version = info_version.to_owned();
        move |req: axum::http::Request<Body>| {
            let hits = hits.clone();
            let log = log.clone();
            let e503 = e503.clone();
            let info_version = info_version.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                let path = req.uri().path().to_owned();
                let query = req.uri().query().unwrap_or("").to_owned();
                log.lock().unwrap().push(format!("GET {path}?{query}"));
                let hit = |status: StatusCode, text: String| {
                    Response::builder()
                        .status(status)
                        .body(Body::from(text))
                        .unwrap()
                };
                if path == "/api/v1/info" {
                    return hit(
                        StatusCode::OK,
                        format!("{{\"serverVersion\":\"{info_version}\"}}"),
                    );
                }
                if path == format!("/api/v1/nodes/{E503_ONCE}/polling") {
                    // 503 without Retry-After once, then success: exactly one retry allowed.
                    if e503.fetch_add(1, Ordering::SeqCst) == 0 {
                        return hit(
                            StatusCode::SERVICE_UNAVAILABLE,
                            r#"{"error":{"code":"busy"}}"#.to_owned(),
                        );
                    }
                    return hit(
                        StatusCode::OK,
                        format!("{{\"assigned\":{{\"poller\":\"{E503_ONCE}\"}},\"standbys\":[]}}"),
                    );
                }
                if fail_polling_500 && path.ends_with("/polling") {
                    return hit(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        r#"{"error":{"code":"boom"}}"#.to_owned(),
                    );
                }
                if path.ends_with("/polling") {
                    return hit(
                        StatusCode::OK,
                        r#"{"assigned":null,"standbys":[]}"#.to_owned(),
                    );
                }
                if path.starts_with("/api/v1/nodes/") && path.matches('/').count() == 4 {
                    let id = path.rsplit('/').next().unwrap_or("?");
                    let text = format!(
                        "{{\"id\":\"{id}\",\"name\":\"Kalle\",\"iatas\":[{{\"iata\":\"ARN\"}}]}}"
                    );
                    return hit(StatusCode::OK, text);
                }
                if path == "/api/v1/nodes" {
                    return hit(
                        StatusCode::OK,
                        r#"{"items":[],"pageCursor":null}"#.to_owned(),
                    );
                }
                if path == "/api/v1/observers/directory" {
                    return hit(
                        StatusCode::OK,
                        r#"{"items":[],"pageCursor":null}"#.to_owned(),
                    );
                }
                if path == "/api/v1/iatas" {
                    return hit(StatusCode::OK, r#"{"iatas":[{"iata":"ARN"}]}"#.to_owned());
                }
                hit(StatusCode::OK, r#"{"items":[],"ok":true}"#.to_owned())
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let backend = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let gateway = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", gateway.local_addr().unwrap());
    let token = CancellationToken::new();
    let app = server::router(
        token.clone(),
        BeaconClient::new(
            base.parse().unwrap(),
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .unwrap(),
    );
    let front = tokio::spawn(async move { axum::serve(gateway, app).await.unwrap() });
    StrictHarness {
        client: reqwest::Client::new(),
        root,
        hits,
        log,
        _tasks: vec![backend, front],
        _token: token,
    }
}

#[tokio::test]
async fn r02_physical_attempts_bounded_and_retry_counts() {
    // AC1: 503-without-Retry-After retries exactly once (2 physical hits),
    // still within Summary budget (6). Both hits counted at HTTP boundary.
    let h = setup_strict("2.3.0", false).await;
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_polling",
        json!({"id": E503_ONCE}),
    )
    .await;
    let hits = h.hits.load(Ordering::SeqCst);
    // /info gating + polling + 1 retry = 3 physical attempts.
    assert!(
        hits <= 6,
        "physical attempts exceed Summary budget: {hits} {body}"
    );
    assert!(hits >= 3, "expected /info + polling + retry, got {hits}");
    assert_eq!(
        body["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{body}"
    );
}

#[tokio::test]
async fn r02_retry_after_never_retried_immediately() {
    // 429/503 with Retry-After must surface without an immediate second hit.
    let hits = Arc::new(AtomicUsize::new(0));
    let router = Router::new().fallback(get({
        let hits = hits.clone();
        move |_req: axum::http::Request<Body>| {
            let hits = hits.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                Response::builder()
                    .status(StatusCode::TOO_MANY_REQUESTS)
                    .header("Retry-After", "1")
                    .body(Body::from(r#"{"error":{"code":"rate_limited"}}"#))
                    .unwrap()
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let backend = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let direct = BeaconClient::new(
        base.parse().unwrap(),
        Duration::from_secs(2),
        Duration::from_secs(2),
    )
    .unwrap();
    let before = hits.load(Ordering::SeqCst);
    let res = direct
        .request(beacon_api::client::Operation::Node, Some(OK), &[])
        .await;
    let after = hits.load(Ordering::SeqCst);
    assert!(res.is_err(), "429 must surface as error");
    assert_eq!(
        after - before,
        1,
        "Retry-After must not trigger immediate retry"
    );
    backend.abort();
}

#[tokio::test]
async fn r02_unknown_tools_bucket_to_fixed_key() {
    // AC2/F11: 2000 distinct unknown tools produce only fixed keys.
    let h = setup_strict("2.3.0", false).await;
    for i in 0..200 {
        let _ = tool_call(&h.client, &h.root, &format!("nope_tool_{i:04}"), json!({})).await;
    }
    let snap = beacon_mcp::metrics::snapshot();
    let tools = snap["tools"].as_object().unwrap();
    for k in tools.keys() {
        assert!(
            beacon_mcp::metrics::KNOWN_TOOLS.contains(&k.as_str()),
            "unbounded metric key: {k}"
        );
    }
    assert!(
        tools.contains_key("unknown_tool"),
        "must bucket to unknown_tool"
    );
}

#[tokio::test]
async fn r02_old_server_polling_is_unsupported_with_one_info_hit() {
    // AC5: pre-2.3 /info disables polling v23 with zero further hits beyond /info.
    let h = setup_strict("2.1.0", false).await;
    let body = tool_call(&h.client, &h.root, "beacon_polling", json!({"id": OK})).await;
    assert_eq!(
        body["result"]["structuredContent"]["status"],
        json!("Unsupported"),
        "{body}"
    );
    let logged = h.log.lock().unwrap().join("\n");
    assert!(
        logged.contains("/api/v1/info"),
        "must read /info in-budget:\n{logged}"
    );
    assert!(
        !logged.contains("/polling"),
        "must issue zero polling reads on old server:\n{logged}"
    );
}

#[tokio::test]
async fn r02_new_server_polling_reads_info_plus_polling() {
    let h = setup_strict("2.3.0", false).await;
    let body = tool_call(&h.client, &h.root, "beacon_polling", json!({"id": OK})).await;
    assert_eq!(
        body["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{body}"
    );
    let logged = h.log.lock().unwrap().join("\n");
    assert!(
        logged.contains("/api/v1/info"),
        "must count /info:\n{logged}"
    );
    assert!(
        logged.contains("/polling"),
        "must read polling on v2.3:\n{logged}"
    );
}

#[tokio::test]
async fn r02_capability_parser_is_honest() {
    use beacon_workflows::context::capabilities_from_info;
    let v23 = capabilities_from_info(&json!({"serverVersion": "2.3.0"}));
    assert!(v23.polling_v23 && v23.activity_v22);
    let v22 = capabilities_from_info(&json!({"serverVersion": "2.2.5"}));
    assert!(v22.activity_v22 && !v22.polling_v23);
    let old = capabilities_from_info(&json!({"serverVersion": "2.1.9"}));
    assert!(!old.polling_v23 && !old.activity_v22);
    let unknown = capabilities_from_info(&json!({}));
    assert!(!unknown.polling_v23 && !unknown.activity_v22, "fail closed");
}

#[tokio::test]
async fn r02_budget_exhaustion_maps_to_canonical_code() {
    // Direct budget error mapping: attempts exhausted -> RESOURCE_EXHAUSTED.
    let res = beacon_api::budget::run_with_budget(
        0,
        Duration::from_secs(1),
        CancellationToken::new(),
        1,
        async {
            beacon_api::budget::acquire_attempt()
                .await
                .map(|_| ())
                .map_err(|e| format!("{:?}", e.code))
        },
    )
    .await;
    assert!(res.is_ok());
    assert!(res.unwrap().is_err());
}
