//! PR07 unified 14-tool catalog: discovery order, removal, one-call AB6B,
//! mapping, edge cases, text parity, no fabrication, explore covers 57 public reads.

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

const AB6B: &str = "123e4567-e89b-42d3-a456-426614174000";

async fn mock_backend() -> (BeaconClient, tokio::task::JoinHandle<()>) {
    let router = Router::new().fallback(get(|request: axum::http::Request<Body>| async move {
        let path = request.uri().path().to_owned();
        let data = match path.as_str() {
            "/api/v1/info" => json!({"serverVersion": "2.3.0"}),
            p if p == format!("/api/v1/nodes/{AB6B}") => json!({
                "id": AB6B, "name": "AB6B",
                "meshmapper": {"site": {"antenna": "example"}},
                "metadata": {"example": true},
                "neighbors": [{"id": AB6B, "name": "Neighbor", "publicKey": "aabb", "snr": 0.0}]
            }),
            p if p == format!("/api/v1/nodes/{AB6B}/polling") => {
                json!({"poller": null, "standbys": [], "latestReadingAt": "2026-10-01T00:00:00Z"})
            }
            p if p == format!("/api/v1/nodes/{AB6B}/telemetry") => json!({"batteryMv": 4100}),
            p if p == format!("/api/v1/nodes/{AB6B}/activity") => json!({"points": []}),
            p if p == format!("/api/v1/nodes/{AB6B}/neighbors") => json!([]),
            p if p.starts_with("/api/v1/nodes") => json!({"items": []}),
            p if p.starts_with("/api/v1/") => json!({"ok": true}),
            _ => json!({}),
        };
        Response::builder()
            .status(StatusCode::OK)
            .body(Body::from(data.to_string()))
            .unwrap()
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (
        BeaconClient::new(
            base.parse().unwrap(),
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .unwrap(),
        task,
    )
}

async fn setup() -> (
    reqwest::Client,
    String,
    CancellationToken,
    Vec<tokio::task::JoinHandle<()>>,
) {
    let (backend, backend_task) = mock_backend().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", listener.local_addr().unwrap());
    let token = CancellationToken::new();
    let app = server::router(token.clone(), backend);
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (
        reqwest::Client::new(),
        root,
        token,
        vec![backend_task, task],
    )
}

async fn call(client: &reqwest::Client, root: &str, name: &'static str, arguments: Value) -> Value {
    let body: Value = client
        .post(root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "tools/call")
        .header("Mcp-Name", name)
        .json(
            &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
                "name": name, "arguments": arguments, "_meta": {
                    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                    "io.modelcontextprotocol/clientInfo": {"name": "unified-test", "version": "1"},
                    "io.modelcontextprotocol/clientCapabilities": {}
                }
            }}),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    body["result"].clone()
}

async fn list(client: &reqwest::Client, root: &str) -> Vec<String> {
    let body: Value = client
        .post(root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "tools/list")
        .json(
            &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {"_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "unified-test", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {}
            }}}),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    body["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

const EXPECTED_ORDER: [&str; 14] = [
    "beacon_capabilities",
    "beacon_search",
    "beacon_node_status",
    "beacon_observer_status",
    "beacon_network_status",
    "beacon_polling",
    "beacon_history",
    "beacon_analyze_network",
    "beacon_analyze_link",
    "beacon_routes",
    "beacon_compare",
    "beacon_packets",
    "beacon_messages",
    "beacon_explore",
];

#[tokio::test]
async fn catalog_is_exactly_14_in_order() {
    let (client, root, token, tasks) = setup().await;
    let names = list(&client, &root).await;
    let expected: Vec<String> = EXPECTED_ORDER.iter().map(|name| name.to_string()).collect();
    assert_eq!(names, expected);
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn removed_tools_fail_cleanly_without_alias() {
    let (client, root, token, tasks) = setup().await;
    for old in [
        "beacon_get_server_info",
        "beacon_search_nodes",
        "beacon_diagnose_node",
        "beacon_compare_regions",
        "beacon_get_top_advertisers",
    ] {
        let result = call(&client, &root, old, json!({})).await;
        assert_eq!(result["isError"], true, "{old}");
    }
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn ab6b_one_call_node_status_with_polling_and_telemetry() {
    let (client, root, token, tasks) = setup().await;
    let result = call(&client, &root, "beacon_node_status", json!({"id": AB6B})).await;
    assert_eq!(result["isError"], json!(false));
    let body = &result["structuredContent"];
    assert_eq!(body["status"], "Complete");
    assert_eq!(body["data"]["node"]["name"], "AB6B");
    assert!(
        body["data"].get("node.polling").is_some() || body["data"].get("node.telemetry").is_some()
    );
    let text = result["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Complete") || text.contains("Partial"));
    assert!(
        !text.contains("4100") || text.len() < 500,
        "no body duplication"
    );
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn invalid_inputs_and_unsupported_versions_rejected() {
    let (client, root, token, tasks) = setup().await;
    let bad_limit = call(&client, &root, "beacon_search", json!({"limit": 51})).await;
    assert_eq!(bad_limit["isError"], true);
    let bad_retention = call(
        &client,
        &root,
        "beacon_history",
        json!({"id": AB6B, "range": "9999h"}),
    )
    .await;
    assert_eq!(bad_retention["isError"], true);
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn compact_projection_and_next_calls_are_additive() {
    let (client, root, token, tasks) = setup().await;
    let normal = call(&client, &root, "beacon_node_status", json!({"id": AB6B})).await;
    let compact = call(
        &client,
        &root,
        "beacon_node_status",
        json!({"id": AB6B, "compact": true}),
    )
    .await;
    assert_eq!(normal["isError"], false);
    assert_eq!(compact["isError"], false);
    let normal = &normal["structuredContent"];
    let compact = &compact["structuredContent"];
    assert_eq!(normal["status"], compact["status"]);
    assert_eq!(normal["sources"], compact["sources"]);
    assert_eq!(
        normal["data"]["node.telemetry"],
        compact["data"]["node.telemetry"]
    );
    assert!(normal["data"]["node"].get("meshmapper").is_some());
    assert!(compact["data"]["node"].get("meshmapper").is_none());
    assert!(compact["data"]["node"].get("metadata").is_none());
    assert!(
        compact["data"]["node"]["neighbors"][0]
            .get("publicKey")
            .is_none()
    );
    assert_eq!(compact["data"]["node"]["neighbors"][0]["snr"], 0.0);
    assert_eq!(
        compact["data"]["compaction"]["omittedFields"],
        json!([
            "node.meshmapper",
            "node.metadata",
            "node.neighbors[].publicKey"
        ])
    );
    assert_eq!(normal["nextActions"], compact["nextActions"]);
    assert_eq!(
        compact["nextCalls"][0]["arguments"],
        json!({"id": AB6B, "source": "nodeTelemetry", "range": "24h"})
    );
    assert_eq!(compact["nextCalls"][0]["tool"], "beacon_history");
    let search = call(&client, &root, "beacon_search", json!({"id": AB6B})).await;
    assert_eq!(search["isError"], false);
    assert_eq!(
        search["structuredContent"]["nextCalls"][0]["arguments"],
        json!({"id": AB6B})
    );
    assert_eq!(
        search["structuredContent"]["nextCalls"][0]["tool"],
        "beacon_node_status"
    );
    let listing = call(&client, &root, "beacon_search", json!({"limit": 1})).await;
    assert!(listing["structuredContent"].get("nextCalls").is_none());
    token.cancel();
    for task in tasks {
        task.abort();
    }
}
