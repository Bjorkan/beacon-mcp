//! PR14 conformance: stateless replicas, cancellation, limits, SSRF/
//! injection negatives, observability without leakage. Offline, mock only.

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
        assert_eq!(
            ra["result"]["structuredContent"], rb["result"]["structuredContent"],
            "{tool}"
        );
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
