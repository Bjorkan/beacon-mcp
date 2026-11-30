//! R04 typed tool contracts: distinct schemas, irrelevant-field rejection,
//! forwarded filters, explicit Unsupported stubs. Refs #123 #127; F01 F07.

use beacon_api::client::BeaconClient;
use beacon_mcp::server;
use serde_json::{Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

async fn tool_call(client: &reqwest::Client, root: &str, tool: &str, args: Value) -> Value {
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": args, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "r04", "version": "1"},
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

async fn setup() -> (reqwest::Client, String, Vec<tokio::task::JoinHandle<()>>) {
    let router = axum::Router::new().fallback(axum::routing::get(|| async {
        axum::http::Response::builder()
            .status(axum::http::StatusCode::OK)
            .body(axum::body::Body::from(r#"{"items":[],"ok":true}"#))
            .unwrap()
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
            Duration::from_secs(1),
            Duration::from_secs(1),
        )
        .unwrap(),
    );
    let front = tokio::spawn(async move { axum::serve(gateway, app).await.unwrap() });
    (reqwest::Client::new(), root, vec![backend, front])
}

fn is_error(body: &Value) -> bool {
    body["result"].get("isError") == Some(&json!(true)) || body.get("error").is_some()
}

#[tokio::test]
async fn r04_schemas_are_distinct_and_irrelevant_rejected() {
    // No two tools share the same property set; hash->network rejected.
    let doc: Value = serde_json::from_str(include_str!(
        "../../beacon-workflows/src/unified-tool-definitions.json"
    ))
    .unwrap();
    let mut sets = std::collections::HashSet::new();
    for (tool, def) in doc.as_object().unwrap() {
        let mut props: Vec<String> = def["inputSchema"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        props.sort();
        assert!(sets.insert(props.join(",")), "duplicate schema for {tool}");
    }
    let (client, root, _tasks) = setup().await;
    // hash is not a network_status field.
    let bad = tool_call(
        &client,
        &root,
        "beacon_network_status",
        json!({"iata": "ARN", "hash": "aabb"}),
    )
    .await;
    assert!(is_error(&bad), "irrelevant field must be rejected: {bad}");
    // channel is not a routes field.
    let bad2 = tool_call(
        &client,
        &root,
        "beacon_routes",
        json!({"limit": 5, "channel": 1}),
    )
    .await;
    assert!(is_error(&bad2), "{bad2}");
    // tag is not a packets field (R-039/040 oracle).
    let bad3 = tool_call(&client, &root, "beacon_packets", json!({"tag": "ffffffff"})).await;
    assert!(is_error(&bad3), "{bad3}");
}

#[tokio::test]
async fn r04_mutual_exclusions_rejected() {
    let (client, root, _tasks) = setup().await;
    let bad = tool_call(
        &client,
        &root,
        "beacon_messages",
        json!({"region": "x", "regionId": 3}),
    )
    .await;
    assert!(is_error(&bad), "{bad}");
    let bad2 = tool_call(
        &client,
        &root,
        "beacon_messages",
        json!({"channel": 1, "channelHash": "ab"}),
    )
    .await;
    assert!(is_error(&bad2), "{bad2}");
}

#[tokio::test]
async fn r04_deferred_modes_are_explicit_unsupported() {
    let (client, root, _tasks) = setup().await;
    // analyze_link pair mode wired in R06 (was Unsupported stub in R04).
    let body = tool_call(
        &client,
        &root,
        "beacon_analyze_link",
        json!({"from": "aabb", "to": "ccdd"}),
    )
    .await;
    assert!(
        body["result"]["structuredContent"]["status"] == json!("Complete")
            || body["result"]["structuredContent"]["status"] == json!("NotFound"),
        "{body}"
    );
    // history sources wired in R05 (was Unsupported stub in R04).
    let body2 = tool_call(
        &client,
        &root,
        "beacon_history",
        json!({"id": "123e4567-e89b-42d3-a456-426614174000", "source": "nodeActivity", "range": "24h"}),
    )
    .await;
    assert_eq!(
        body2["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{body2}"
    );
    // routes search wired in R06 (was Unsupported stub in R04).
    let body3 = tool_call(
        &client,
        &root,
        "beacon_routes",
        json!({"mode": "search", "from": "aabb", "to": "ccdd"}),
    )
    .await;
    assert!(
        body3["result"]["structuredContent"]["status"] == json!("Complete")
            || body3["result"]["structuredContent"]["status"] == json!("Unavailable"),
        "{body3}"
    );
    // compare node mode wired in R06 (was Unsupported stub in R04).
    let body4 = tool_call(
        &client,
        &root,
        "beacon_compare",
        json!({"nodeA": "123e4567-e89b-42d3-a456-426614174000", "nodeB": "223e4567-e89b-42d3-a456-426614174001", "range": "24h"}),
    )
    .await;
    assert!(
        body4["result"]["structuredContent"]["status"] == json!("Complete")
            || body4["result"]["structuredContent"]["status"] == json!("Partial")
            || body4["result"]["structuredContent"]["status"] == json!("Unavailable"),
        "{body4}"
    );
    // network scope wired in R06 (was Unsupported stub in R04).
    let body5 = tool_call(
        &client,
        &root,
        "beacon_network_status",
        json!({"iata": "ARN", "scope": "public"}),
    )
    .await;
    assert!(
        body5["result"]["structuredContent"]["status"] == json!("Complete")
            || body5["result"]["structuredContent"]["status"] == json!("Partial")
            || body5["result"]["structuredContent"]["status"] == json!("Unavailable"),
        "{body5}"
    );
}
