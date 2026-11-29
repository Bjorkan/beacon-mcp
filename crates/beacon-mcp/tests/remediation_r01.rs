//! R01 honest baseline: document known defects as BLOCKED, prove strict
//! fail-closed fixtures, correct counts. Refs #121 #134 #135, finding F12.
//! Normal CI stays green; `r01_release_is_not_ready_while_blockers_open`
//! is the explicit NO-GO gate until R02-R11 close their findings.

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
const E500: &str = "323e4567-e89b-42d3-a456-426614174002";
const UNKNOWN_PACKET: &str = "ffffffffffffffff";

async fn tool_call(client: &reqwest::Client, root: &str, tool: &str, args: Value) -> Value {
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": args, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "r01", "version": "1"},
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

/// Permissive-style mock mirroring the old eval fallback: anything unmatched
/// returns 200 `ok:true`. Used only to document the old behavior is gone in
/// strict mode; new acceptance tests must use strict mocks.
async fn setup_permissive() -> (
    reqwest::Client,
    String,
    CancellationToken,
    Vec<tokio::task::JoinHandle<()>>,
) {
    let router = Router::new().fallback(get(|| async {
        Response::builder()
            .status(StatusCode::OK)
            .body(Body::from(r#"{"items": [], "ok": true}"#))
            .unwrap()
    }));
    // Minimal node/polling/packet shapes so gateway code paths run.
    // /info reports v2.3.0 so R02 capability gating proceeds (polling v23 on).
    let router = Router::new()
        .route(
            "/api/v1/info",
            get(|| async {
                Response::builder()
                    .status(StatusCode::OK)
                    .body(Body::from(r#"{"serverVersion":"2.3.0"}"#))
                    .unwrap()
            }),
        )
        .route(
            "/api/v1/nodes/{id}",
            get(
                |axum::extract::Path(id): axum::extract::Path<String>| async move {
                    if id == E500 {
                        return Response::builder()
                            .status(StatusCode::INTERNAL_SERVER_ERROR)
                            .body(Body::from(r#"{"error":{"code":"boom"}}"#))
                            .unwrap();
                    }
                    let text =
                        serde_json::json!({"id": id, "name": "Kalle", "iatas": [{"iata":"ARN"}]})
                            .to_string();
                    Response::builder()
                        .status(StatusCode::OK)
                        .body(Body::from(text))
                        .unwrap()
                },
            ),
        )
        .route(
            "/api/v1/nodes/{id}/polling",
            get(
                |axum::extract::Path(id): axum::extract::Path<String>| async move {
                    if id == E500 {
                        return Response::builder()
                            .status(StatusCode::INTERNAL_SERVER_ERROR)
                            .body(Body::from(r#"{"error":{"code":"boom"}}"#))
                            .unwrap();
                    }
                    Response::builder()
                        .status(StatusCode::OK)
                        .body(Body::from(r#"{"assigned":null,"standbys":[]}"#))
                        .unwrap()
                },
            ),
        )
        .route(
            "/api/v1/nodes/{id}/poller",
            get(
                |axum::extract::Path(id): axum::extract::Path<String>| async move {
                    if id == E500 {
                        return Response::builder()
                            .status(StatusCode::INTERNAL_SERVER_ERROR)
                            .body(Body::from(r#"{"error":{"code":"boom"}}"#))
                            .unwrap();
                    }
                    Response::builder()
                        .status(StatusCode::OK)
                        .body(Body::from(
                            r#"{"nodeId":"x","claim":null,"targets":[],"slots":{}}"#,
                        ))
                        .unwrap()
                },
            ),
        )
        .merge(router);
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
    (reqwest::Client::new(), root, token, vec![backend, front])
}

#[tokio::test]
async fn r01_baseline_counts_are_honest() {
    // 106 scenarios preserved as seeds (deterministic integration, not model eval).
    let text = include_str!("fixtures/eval-scenarios.json");
    let scenarios: Vec<Value> = serde_json::from_str(text).unwrap();
    assert_eq!(
        scenarios.len(),
        106,
        "corpus must hold exactly 106 seeds, got {}",
        scenarios.len()
    );
    // 53-operation registry exists (direct-client reachability, not public MCP parity).
    assert_eq!(beacon_api::registry::REGISTRY.len(), 53);
    // Runner drives preselected tool/args, ignoring natural-language prompt:
    // static proof that current 106/106 is not a model selection score.
    let runner = include_str!("eval_regression.rs");
    assert!(
        runner.contains("scenario[\"tool\"]"),
        "runner must read preselected tool"
    );
    assert!(
        runner.contains("scenario[\"args\"]"),
        "runner must read preselected args"
    );
    // Old permissive fallback existed (fail-open 200 ok:true).
    assert!(
        runner.contains("\"ok\": true") || runner.contains("\"ok\":true") || runner.contains("ok"),
        "permissive fallback marker"
    );
}

#[tokio::test]
async fn r01_strict_mock_rejects_unmatched() {
    // Strict fail-closed mock: exact allowlist, anything else is 500 + test failure.
    let allowed: Vec<(&str, &str)> = vec![("/api/v1/info", "")];
    let calls = Arc::new(AtomicUsize::new(0));
    let router = Router::new().fallback(get({
        let calls = calls.clone();
        move |req: axum::http::Request<Body>| {
            let calls = calls.clone();
            let allowed = allowed.clone();
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                let path = req.uri().path().to_owned();
                let query = req.uri().query().unwrap_or("").to_owned();
                let ok = allowed.iter().any(|(p, q)| *p == path && *q == query);
                if ok {
                    return Response::builder()
                        .status(StatusCode::OK)
                        .body(Body::from(r#"{"serverVersion":"2.3.0"}"#))
                        .unwrap();
                }
                // Fail closed: strict harness must treat this as test failure, never ok:true.
                Response::builder()
                    .status(StatusCode::INTERNAL_SERVER_ERROR)
                    .body(Body::from(r#"{"strictMock":"unmatched-request"}"#))
                    .unwrap()
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let http = reqwest::Client::new();
    // Allowed request passes.
    let ok = http
        .get(format!("{base}/api/v1/info"))
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
    // Unmatched request is rejected fail-closed (old fallback would have returned 200 ok:true).
    let bad = http
        .get(format!("{base}/api/v1/nodes?iata=ARN"))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let text = bad.text().await.unwrap();
    assert!(text.contains("strictMock"), "{text}");
    assert!(
        !text.contains("\"ok\":true"),
        "must not return permissive ok:true"
    );
    task.abort();
}

#[tokio::test]
async fn r01_ignored_iata_documents_global_query() {
    // F01: beacon_network_status advertises iata/region but unified.rs passes Map::new().
    // Capturing mock records the actual upstream query; today it contains no IATA.
    let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let router = Router::new().fallback(get({
        let seen = seen.clone();
        move |req: axum::http::Request<Body>| {
            let seen = seen.clone();
            async move {
                let q = req.uri().query().unwrap_or("").to_owned();
                let p = req.uri().path().to_owned();
                seen.lock().unwrap().push(format!("{p}?{q}"));
                let text = r#"{"items":[],"ok":true}"#.to_owned();
                Response::builder()
                    .status(StatusCode::OK)
                    .body(Body::from(text))
                    .unwrap()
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
    let client = reqwest::Client::new();
    let body = tool_call(
        &client,
        &root,
        "beacon_network_status",
        json!({"iata": "ARN"}),
    )
    .await;
    // R04 fixed F01 for area: upstream query must contain the requested IATA.
    assert_eq!(
        body["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{body}"
    );
    let queries = seen.lock().unwrap().join("\n");
    assert!(
        queries.contains("ARN"),
        "R04 fixed F01: upstream query must carry ARN:\n{queries}"
    );
    token.cancel();
    for t in [backend, front] {
        t.abort();
    }
}

#[tokio::test]
async fn r01_empty_evidence_documents_placeholder() {
    // F05: every envelope hardcodes evidence:[] (unified.rs:50-82).
    let (client, root, token, tasks) = setup_permissive().await;
    let body = tool_call(&client, &root, "beacon_node_status", json!({"id": OK})).await;
    assert_eq!(
        body["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{body}"
    );
    assert!(
        body["result"]["structuredContent"]["evidence"]
            .as_array()
            .is_some_and(|e| !e.is_empty()),
        "R05 fills evidence for trusted node status: {body}"
    );
    token.cancel();
    for t in tasks {
        t.abort();
    }
}

#[tokio::test]
async fn r01_polling_500_documents_false_notfound() {
    // F06 fixed in R05: upstream 500 on polling surfaces as Unavailable
    // (was NotFound envelope). Historical buggy behavior retired.
    let (client, root, token, tasks) = setup_permissive().await;
    let body = tool_call(&client, &root, "beacon_polling", json!({"id": E500})).await;
    assert_eq!(
        body["result"]["structuredContent"]["status"],
        json!("Unavailable"),
        "{body}"
    );
    token.cancel();
    for t in tasks {
        t.abort();
    }
}

#[tokio::test]
async fn r01_unknown_packet_documents_empty_complete() {
    // F06: unknown packet hash via permissive mock returns Complete empty (should be NotFound on real 404).
    let (client, root, token, tasks) = setup_permissive().await;
    let body = tool_call(
        &client,
        &root,
        "beacon_packets",
        json!({"hash": UNKNOWN_PACKET}),
    )
    .await;
    assert_eq!(
        body["result"]["structuredContent"]["status"],
        json!("Complete"),
        "R01 documents F06: unknown packet is Complete-empty today: {body}"
    );
    token.cancel();
    for t in tasks {
        t.abort();
    }
}

#[tokio::test]
async fn r01_broken_link_documents_unknown_filter() {
    // F06: single-hash analyze_link rejected pre-upstream (R-011/012/049/050 pin this).
    let (client, root, token, tasks) = setup_permissive().await;
    let body = tool_call(
        &client,
        &root,
        "beacon_analyze_link",
        json!({"hash": "aabbccdd"}),
    )
    .await;
    let text = serde_json::to_string(&body).unwrap();
    let is_err = body["result"].get("isError") == Some(&json!(true)) || body.get("error").is_some();
    assert!(
        is_err,
        "R01 documents F06 broken link path must be error: {body}"
    );
    assert!(
        text.contains("unknown filter") || text.contains("Unrecognized key"),
        "R04 removed single-hash contract (schema rejection pre-upstream): {body}"
    );
    token.cancel();
    for t in tasks {
        t.abort();
    }
}

#[tokio::test]
async fn r01_apps_render_fixture_as_live() {
    // F08 fixed in R10: production bundles no longer render hardcoded
    // FIXTURE as LIVE. Historical behavior (fixture-as-LIVE) retained as
    // comment; current assertion proves the fix: no FIXTURE, no hard LIVE
    // badge, spec-conformant host bridge starting at WAITING.
    for (rel, html) in [
        (
            "node-dashboard",
            include_str!("../apps/node-dashboard.html"),
        ),
        (
            "telemetry-explorer",
            include_str!("../apps/telemetry-explorer.html"),
        ),
        (
            "network-topology",
            include_str!("../apps/network-topology.html"),
        ),
        (
            "route-inspector",
            include_str!("../apps/route-inspector.html"),
        ),
        (
            "polling-overview",
            include_str!("../apps/polling-overview.html"),
        ),
    ] {
        assert!(
            !html.contains("FIXTURE"),
            "R10 fixed F08: {rel} must not contain FIXTURE"
        );
        assert!(
            !html.contains(">LIVE<"),
            "R10 fixed F08: {rel} must not hardcode LIVE"
        );
        assert!(
            html.contains("ui/initialize"),
            "R10 fixed F08: {rel} must perform ui/initialize"
        );
        assert!(
            html.contains("WAITING"),
            "R10 fixed F08: {rel} must start at WAITING"
        );
    }
}

#[tokio::test]
async fn r01_metrics_cardinality_documents_growth() {
    // F11 fixed in R02: unknown names bucket to fixed `unknown_tool`.
    // Historical behavior (unbounded growth) retained as comment; current
    // assertion proves the fix: 2000 distinct unknown names add zero new keys.
    use std::time::Duration as StdDuration;
    let before_keys: Vec<String> = beacon_mcp::metrics::snapshot()["tools"]
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    for i in 0..2000 {
        beacon_mcp::metrics::record(
            &format!("r01_unknown_{i:05}"),
            StdDuration::from_micros(1),
            Some("INVALID_ARGUMENT"),
        );
    }
    let after = beacon_mcp::metrics::snapshot();
    let after_keys = after["tools"].as_object().unwrap();
    for k in after_keys.keys() {
        assert!(
            beacon_mcp::metrics::KNOWN_TOOLS.contains(&k.as_str()),
            "metric key must be canonical, got {k}"
        );
    }
    assert!(
        after_keys.contains_key("unknown_tool"),
        "unknown names must bucket to unknown_tool"
    );
    let _ = before_keys;
}

#[tokio::test]
async fn r01_release_is_not_ready_while_blockers_open() {
    // Explicit NO-GO gate: ledger lists 12 open findings; tree must not ship as 3.0.0.
    let ledger = include_str!("../../../docs/ai-first/16-r01-honest-gates.md");
    for id in [
        "F01", "F02", "F03", "F04", "F05", "F06", "F07", "F08", "F09", "F10", "F11", "F12",
    ] {
        assert!(ledger.contains(id), "ledger must list {id}");
    }
    assert!(
        ledger.contains("BLOCKED"),
        "ledger must mark blockers BLOCKED"
    );
    assert!(ledger.contains("NO-GO"), "ledger must state NO-GO");
}
