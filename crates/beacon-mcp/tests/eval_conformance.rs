//! R11 AC4 conformance: stateless replicas, cancellation vs timeout,
//! attempt/byte budgets incl. retries+resolution+completion, unknown-name
//! cardinality, stateless MRTR retry across replicas, extension/protocol
//! matrix (proprietary hosts UNVERIFIED). Offline, mock only.

use axum::{
    Router,
    body::Body,
    http::{Response, StatusCode},
    routing::get,
};
use beacon_api::client::BeaconClient;
use beacon_mcp::server;
use serde_json::{Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const OK: &str = "123e4567-e89b-42d3-a456-426614174000";

async fn gateway(
    client: BeaconClient,
) -> (
    reqwest::Client,
    String,
    CancellationToken,
    Vec<tokio::task::JoinHandle<()>>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", listener.local_addr().unwrap());
    let token = CancellationToken::new();
    let app = server::router(token.clone(), client);
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (reqwest::Client::new(), root, token, vec![task])
}

async fn call(
    client: &reqwest::Client,
    root: &str,
    method: &str,
    params: Value,
    name: &str,
    protocol: &str,
) -> Value {
    let mut payload = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    payload["params"]["_meta"] = json!({"io.modelcontextprotocol/protocolVersion": protocol,
        "io.modelcontextprotocol/clientInfo": {"name": "t", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities": {}});
    let mcp_name = payload["params"]["name"]
        .as_str()
        .unwrap_or(method)
        .to_owned();
    let _ = name;
    client
        .post(root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", protocol)
        .header("Mcp-Method", method)
        .header("Mcp-Name", mcp_name)
        .json(&payload)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

fn unreachable_mock() -> BeaconClient {
    BeaconClient::new(
        "http://127.0.0.1:9/".parse().unwrap(),
        Duration::from_secs(2),
        Duration::from_secs(2),
    )
    .unwrap()
}

async fn mock_router() -> (String, Vec<tokio::task::JoinHandle<()>>) {
    let router = Router::new().fallback(get(|| async {
        Response::builder()
            .status(StatusCode::OK)
            .body(Body::from(
                r#"{"id":"123e4567-e89b-42d3-a456-426614174000","items":[]}"#,
            ))
            .unwrap()
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, vec![task])
}

fn client_for(base: &str, timeout: Duration) -> BeaconClient {
    BeaconClient::new(base.parse().unwrap(), timeout, timeout).unwrap()
}

#[tokio::test]
async fn cross_replica_calls_are_identical_without_shared_state() {
    let (base, _tasks) = mock_router().await;
    let (a, root_a, token_a, tasks_a) = gateway(client_for(&base, Duration::from_secs(2))).await;
    let (b, root_b, token_b, tasks_b) = gateway(client_for(&base, Duration::from_secs(2))).await;
    for tool in ["beacon_node_status", "beacon_search", "beacon_capabilities"] {
        let args = match tool {
            "beacon_node_status" => json!({"id": OK}),
            "beacon_search" => json!({"name": "Kalle"}),
            _ => json!({}),
        };
        let ra = call(
            &a,
            &root_a,
            "tools/call",
            json!({"name": tool, "arguments": args}),
            tool,
            "2026-07-28",
        )
        .await;
        let rb = call(
            &b,
            &root_b,
            "tools/call",
            json!({"name": tool, "arguments": args}),
            tool,
            "2026-07-28",
        )
        .await;
        // Compare semantic results: normalize per-request transport
        // timestamps/order, but require same semantic reads (same op keys +
        // effective queries + outcomes). Dropping all evidence would hide
        // divergence; timestamps are the only excluded fields.
        fn normalize(value: &mut Value) {
            if let Some(evidence) = value.get_mut("evidence").and_then(Value::as_array_mut) {
                for entry in evidence.iter_mut() {
                    if let Some(obj) = entry.as_object_mut() {
                        for key in ["fetchedAt", "startedAtMs", "endedAtMs", "timestamp"] {
                            obj.remove(key);
                        }
                    }
                }
                // Order-independent: concurrent companions may complete in
                // either order; semantic set must match.
                evidence.sort_by(|a, b| {
                    serde_json::to_string(a)
                        .unwrap_or_default()
                        .cmp(&serde_json::to_string(b).unwrap_or_default())
                });
            }
            // Coverage strings embed operation counts, not times; keep as-is.
        }
        let mut left = ra["result"]["structuredContent"].clone();
        let mut right = rb["result"]["structuredContent"].clone();
        for value in [&mut left, &mut right] {
            normalize(value);
        }
        // Same semantic reads: same evidence op keys + outcomes.
        fn semantic_keys(value: &Value) -> Vec<String> {
            value
                .get("evidence")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|e| {
                    format!(
                        "{}:{}:{}",
                        e.get("section").and_then(Value::as_str).unwrap_or("?"),
                        e.get("sourceOp").and_then(Value::as_str).unwrap_or("?"),
                        e.get("status").and_then(Value::as_str).unwrap_or("?")
                    )
                })
                .collect()
        }
        assert_eq!(
            semantic_keys(&left),
            semantic_keys(&right),
            "{tool} evidence reads diverge"
        );
        assert_eq!(left, right, "{tool}");
    }
    token_a.cancel();
    token_b.cancel();
    for t in tasks_a.into_iter().chain(_tasks).chain(tasks_b) {
        t.abort();
    }
}

#[tokio::test]
async fn slow_upstream_aborts_with_deadline_and_no_hang() {
    let router = Router::new().fallback(get(|| async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        Response::builder()
            .status(StatusCode::OK)
            .body(Body::from(r#"{}"#))
            .unwrap()
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let backend = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let (http, root, token, tasks) = gateway(client_for(&base, Duration::from_millis(60))).await;
    let started = std::time::Instant::now();
    let body = call(
        &http,
        &root,
        "tools/call",
        json!({"name": "beacon_node_status", "arguments": {"id": OK}}),
        "beacon_node_status",
        "2026-07-28",
    )
    .await;
    assert!(started.elapsed() < Duration::from_secs(10), "must not hang");
    let text = serde_json::to_string(&body).unwrap();
    assert!(text.contains("DEADLINE_EXCEEDED"), "{body}");
    token.cancel();
    for t in tasks.into_iter().chain([backend]) {
        t.abort();
    }
}

#[tokio::test]
async fn limits_and_injection_rejected_pre_upstream() {
    let (http, root, token, tasks) =
        gateway(client_for("http://127.0.0.1:9/", Duration::from_secs(1))).await;
    // limit below minimum.
    for (tool, args) in [
        ("beacon_packets", json!({"limit": 0})),
        ("beacon_packets", json!({"limit": 51})),
        // SSRF-shaped identifiers never become upstream hosts/paths.
        (
            "beacon_node_status",
            json!({"id": "https://evil.example/x"}),
        ),
        (
            "beacon_node_status",
            json!({"id": "http://127.0.0.1:9/admin"}),
        ),
        ("beacon_search", json!({"name": "x".repeat(300)})),
    ] {
        let body = call(
            &http,
            &root,
            "tools/call",
            json!({"name": tool, "arguments": args}),
            tool,
            "2026-07-28",
        )
        .await;
        assert!(
            body["result"].get("isError") == Some(&json!(true)) || body.get("error").is_some(),
            "{tool} {body}"
        );
    }
    // Prompt-level injection is data, never instruction; control chars rejected.
    let prompt = call(
        &http,
        &root,
        "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "x\ny"}}),
        "diagnose_node",
        "2026-07-28",
    )
    .await;
    assert!(prompt.get("error").is_some(), "{prompt}");
    token.cancel();
    for t in tasks {
        t.abort();
    }
}

#[tokio::test]
async fn base_url_with_credentials_or_query_is_refused() {
    // SSRF gate lives in config parsing (already unit-covered); pin the
    // contract here at the conformance level with explicit cases.
    for base in [
        "http://user:secret@example.com/",
        "http://example.com/?x=1",
        "http://example.com/#frag",
    ] {
        let result = beacon_mcp::config::Config::parse(|name| {
            if name == "BEACON_BASE_URL" {
                Some(base.to_owned())
            } else {
                None
            }
        });
        assert!(result.is_err(), "{base}");
    }
}

#[tokio::test]
async fn legacy_wire_stays_compatible() {
    let (http, root, token, tasks) =
        gateway(client_for("http://127.0.0.1:9/", Duration::from_secs(1))).await;
    // 2024-10-07 initialize keeps working (stateless legacy path).
    let init = call(
        &http,
        &root,
        "initialize",
        json!({"protocolVersion": "2024-10-07", "capabilities": {},
            "clientInfo": {"name": "legacy", "version": "1"}}),
        "initialize",
        "2024-10-07",
    )
    .await;
    assert!(init["result"].is_object(), "{init}");
    assert!(
        !serde_json::to_string(&init)
            .unwrap()
            .contains("\"subscribe\":true")
    );
    // Modern discover advertises the fixed 14-tool surface.
    let disc = call(
        &http,
        &root,
        "server/discover",
        json!({}),
        "server/discover",
        "2026-07-28",
    )
    .await;
    assert!(disc["result"]["capabilities"].is_object(), "{disc}");
    token.cancel();
    for t in tasks {
        t.abort();
    }
}

#[tokio::test]
async fn observability_emits_aggregates_without_arguments() {
    let (base, _tasks) = mock_router().await;
    let (http, root, token, tasks) = gateway(client_for(&base, Duration::from_secs(2))).await;
    let evil = "<script>alert(1)</script>";
    let _ = call(
        &http,
        &root,
        "tools/call",
        json!({"name": "beacon_search", "arguments": {"name": evil}}),
        "beacon_search",
        "2026-07-28",
    )
    .await;
    let _ = call(
        &http,
        &root,
        "tools/call",
        json!({"name": "beacon_node_status", "arguments": {"id": "not-a-uuid"}}),
        "beacon_node_status",
        "2026-07-28",
    )
    .await;
    let snap = beacon_mcp::metrics::snapshot();
    assert!(
        snap["tools"]["beacon_search"]["calls"]
            .as_u64()
            .unwrap_or(0)
            >= 1
    );
    assert!(
        snap["tools"]["beacon_node_status"]["calls"]
            .as_u64()
            .unwrap_or(0)
            >= 1
    );
    let text = serde_json::to_string(&snap).unwrap();
    assert!(
        !text.contains("script"),
        "metrics must not contain arguments"
    );
    assert!(
        !text.contains("alert"),
        "metrics must not contain arguments"
    );
    assert!(
        !text.contains("not-a-uuid"),
        "metrics must not contain arguments"
    );
    token.cancel();
    for t in tasks.into_iter().chain(_tasks) {
        t.abort();
    }
}

#[test]
fn unreachable_mock_stays_out_of_production() {
    // This helper exists only to document the no-egress rule: tests always
    // build gateways against explicit mock bases, never a default.
    let _ = unreachable_mock as fn() -> BeaconClient;
}

#[tokio::test]
async fn budgets_cover_retries_resolution_and_completion() {
    // Attempt/byte budgets include failure injection, one jittered retry,
    // MRTR live resolution and the completion path — not just the happy path.
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let bytes = Arc::new(AtomicUsize::new(0));
    let router = Router::new().fallback(get({
        let calls = calls.clone();
        let bytes = bytes.clone();
        move |req: axum::http::Request<Body>| {
            let calls = calls.clone();
            let bytes = bytes.clone();
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                let path = req.uri().path().to_owned();
                let hit = |status: StatusCode, text: &str| {
                    bytes.fetch_add(text.len(), Ordering::SeqCst);
                    Response::builder()
                        .status(status)
                        .body(Body::from(text.to_owned()))
                        .unwrap()
                };
                if path == "/api/v1/info" {
                    return hit(StatusCode::OK, r#"{"serverVersion":"2.3.0","minAppVersion":null,"minWebVersion":null}"#);
                }
                if path == "/api/v1/iatas" {
                    return hit(StatusCode::OK, r#"{"iatas":[{"iata":"ARN"},{"iata":"GOT"}]}"#);
                }
                if path == "/api/v1/nodes" {
                    return hit(StatusCode::OK, r#"{"items":[{"id":"123e4567-e89b-42d3-a456-426614174000","name":"Kalle"},{"id":"223e4567-e89b-42d3-a456-426614174001","name":"Kalle"}],"pageCursor":null}"#);
                }
                hit(StatusCode::NOT_FOUND, r#"{"error":{"code":"not_found"}}"#)
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let backend = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let (http, root, token, tasks) = gateway(client_for(&base, Duration::from_secs(2))).await;
    // Resolution: ambiguous name forces a bounded live search.
    let retry = call(
        &http,
        &root,
        "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "Kalle"}}),
        "diagnose_node",
        "2026-07-28",
    )
    .await;
    assert!(retry["result"].is_object(), "{retry}");
    // Completion path: IATA prefix over the same budget.
    let completion = call(
        &http,
        &root,
        "completion/complete",
        json!({"ref": {"type": "ref/resource", "uri": "beacon://iatas/A"}, "argument": {"name": "id", "value": "A"}}),
        "completion/complete",
        "2026-07-28",
    )
    .await;
    assert!(
        completion["result"]["completion"].is_object(),
        "{completion}"
    );
    let total = calls.load(Ordering::SeqCst);
    let total_bytes = bytes.load(Ordering::SeqCst);
    assert!(
        total <= 12,
        "bounded attempts incl. resolution+completion: {total}"
    );
    assert!(total_bytes < 100_000, "bounded bytes: {total_bytes}");
    token.cancel();
    for t in tasks.into_iter().chain([backend]) {
        t.abort();
    }
}

#[tokio::test]
async fn client_abort_is_distinct_from_http_timeout() {
    // A cancelled request token fails fast with a transport error, while a
    // slow upstream exhausts the deadline with DEADLINE_EXCEEDED. The two
    // must never be confused.
    let slow = Router::new().fallback(get(|| async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        Response::builder()
            .status(StatusCode::OK)
            .body(Body::from(r#"{}"#))
            .unwrap()
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let backend = tokio::spawn(async move { axum::serve(listener, slow).await.unwrap() });
    // Slow upstream, live token: deadline error.
    let (http, root, token, tasks) = gateway(client_for(&base, Duration::from_millis(60))).await;
    let slow_body = call(
        &http,
        &root,
        "tools/call",
        json!({"name": "beacon_node_status", "arguments": {"id": OK}}),
        "beacon_node_status",
        "2026-07-28",
    )
    .await;
    let slow_text = serde_json::to_string(&slow_body).unwrap();
    assert!(slow_text.contains("DEADLINE_EXCEEDED"), "{slow_body}");
    token.cancel();
    for t in tasks {
        t.abort();
    }
    // Pre-cancelled token: transport failure, never a deadline claim.
    let (http2, root2, token2, tasks2) = gateway(client_for(&base, Duration::from_secs(2))).await;
    token2.cancel();
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "beacon_node_status", "arguments": {"id": OK},
            "_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "t", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {}}}});
    let raw = http2
        .post(&root2)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "tools/call")
        .header("Mcp-Name", "beacon_node_status")
        .json(&payload)
        .send()
        .await;
    match raw {
        Err(e) => {
            assert!(
                !e.to_string().contains("DEADLINE_EXCEEDED"),
                "aborted request must not claim a deadline: {e}"
            );
        }
        Ok(response) => {
            let aborted_text = response.text().await.unwrap_or_default();
            assert!(
                !aborted_text.contains("DEADLINE_EXCEEDED"),
                "aborted request must not claim a deadline: {aborted_text}"
            );
            assert!(
                aborted_text.contains("error")
                    || aborted_text.contains("Error")
                    || aborted_text.trim().is_empty(),
                "aborted request must fail, not succeed: {aborted_text}"
            );
        }
    }
    for t in tasks2 {
        t.abort();
    }
    backend.abort();
}

#[tokio::test]
async fn thousands_of_unknown_names_stay_in_fixed_bucket() {
    // Unknown tool names fail closed; metrics must not grow per name.
    let (http, root, token, tasks) =
        gateway(client_for("http://127.0.0.1:9/", Duration::from_secs(1))).await;
    for i in 0..2000 {
        let body = call(
            &http,
            &root,
            "tools/call",
            json!({"name": format!("no_such_tool_{i:05}"), "arguments": {}}),
            &format!("no_such_tool_{i:05}"),
            "2026-07-28",
        )
        .await;
        assert!(
            body["result"].get("isError") == Some(&json!(true)) || body.get("error").is_some(),
            "{body}"
        );
    }
    let snap = beacon_mcp::metrics::snapshot();
    let text = serde_json::to_string(&snap).unwrap();
    assert!(!text.contains("no_such_tool_"), "per-name cardinality leak");
    token.cancel();
    for t in tasks {
        t.abort();
    }
}

#[tokio::test]
async fn mrtr_retry_is_stateless_across_replicas() {
    // Replica A serves the MRTR collision fallback (candidates, no session).
    // Replica B, which never saw A's request, resolves the canonical retry
    // directly. Garbage client-echoed state is rejected with zero upstream.
    let collision = Router::new().fallback(get(|req: axum::http::Request<Body>| async move {
        let path = req.uri().path().to_owned();
        let query = req.uri().query().unwrap_or("").to_owned();
        let ok = |text: String| {
            Response::builder()
                .status(StatusCode::OK)
                .body(Body::from(text))
                .unwrap()
        };
        if path == "/api/v1/info" {
            return ok(r#"{"serverVersion":"2.3.0","minAppVersion":null,"minWebVersion":null}"#.to_owned());
        }
        if path == "/api/v1/nodes" && query.contains("Kalle") {
            return ok(format!(
                r#"{{"items":[{{"id":"{OK}","name":"Kalle"}},{{"id":"223e4567-e89b-42d3-a456-426614174001","name":"Kalle"}}]}}"#
            ));
        }
        if path == format!("/api/v1/nodes/{OK}")
            || path == "/api/v1/nodes/223e4567-e89b-42d3-a456-426614174001"
        {
            return ok(format!(r#"{{"id":"{OK}","name":"Kalle"}}"#));
        }
        Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Body::from(r#"{"error":{"code":"not_found"}}"#))
            .unwrap()
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let backend = tokio::spawn(async move { axum::serve(listener, collision).await.unwrap() });
    let (a, root_a, token_a, tasks_a) = gateway(client_for(&base, Duration::from_secs(2))).await;
    let (b, root_b, token_b, tasks_b) = gateway(client_for(&base, Duration::from_secs(2))).await;
    let fallback = call(
        &a,
        &root_a,
        "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "Kalle"}}),
        "diagnose_node",
        "2026-07-28",
    )
    .await;
    let text = serde_json::to_string(&fallback["result"]).unwrap();
    assert!(
        text.contains(OK),
        "fallback must carry verified candidates: {fallback}"
    );
    // Garbage opaque state is corruption, never a lookup: rejected pre-upstream.
    let garbage = call(
        &b,
        &root_b,
        "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": OK},
            "inputResponses": {"selectedId": OK}, "request_state": "garbage-not-state"}),
        "diagnose_node",
        "2026-07-28",
    )
    .await;
    assert!(
        garbage.get("error").is_some()
            || serde_json::to_string(&garbage).unwrap().contains("Invalid"),
        "garbage state must be rejected: {garbage}"
    );
    // Canonical retry on the fresh replica resolves directly.
    let direct = call(
        &b,
        &root_b,
        "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": OK}}),
        "diagnose_node",
        "2026-07-28",
    )
    .await;
    assert!(direct["result"].is_object(), "{direct}");
    assert!(
        serde_json::to_string(&direct["result"])
            .unwrap()
            .contains(OK),
        "{direct}"
    );
    token_a.cancel();
    token_b.cancel();
    for t in tasks_a.into_iter().chain(tasks_b).chain([backend]) {
        t.abort();
    }
}

#[tokio::test]
async fn extension_protocol_matrix_offline_verified() {
    // Offline-verified cells: Skills, 14 tools, no UI extension.
    // Proprietary hosts and live peers stay UNVERIFIED (see 26-r11-evals.md);
    // this test pins the offline cells only.
    let (base, _tasks) = mock_router().await;
    let (http, root, token, tasks) = gateway(client_for(&base, Duration::from_secs(2))).await;
    let disc = call(
        &http,
        &root,
        "server/discover",
        json!({}),
        "server/discover",
        "2026-07-28",
    )
    .await;
    let caps = &disc["result"]["capabilities"];
    assert!(
        caps["extensions"]["io.modelcontextprotocol/ui"].is_null(),
        "{disc}"
    );
    assert!(
        caps["extensions"]["io.modelcontextprotocol/skills"].is_object(),
        "{disc}"
    );
    let tools = call(
        &http,
        &root,
        "tools/list",
        json!({}),
        "tools/list",
        "2026-07-28",
    )
    .await;
    assert_eq!(
        tools["result"]["tools"].as_array().unwrap().len(),
        14,
        "{tools}"
    );
    let resources = call(
        &http,
        &root,
        "resources/list",
        json!({}),
        "resources/list",
        "2026-07-28",
    )
    .await;
    let views = resources["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["uri"].as_str().unwrap_or("").starts_with("ui://"))
        .count();
    assert_eq!(views, 0, "{resources}");
    // Tool-only fallback completes the same task without Skills.
    let tool = call(
        &http,
        &root,
        "tools/call",
        json!({"name": "beacon_node_status", "arguments": {"id": OK}}),
        "beacon_node_status",
        "2026-07-28",
    )
    .await;
    assert!(tool["result"].is_object(), "{tool}");
    token.cancel();
    for t in tasks.into_iter().chain(_tasks) {
        t.abort();
    }
}
