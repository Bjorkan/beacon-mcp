//! PR08: discover/instructions/metadata/cache wire tests (offline, no upstream).
use beacon_api::client::BeaconClient;
use beacon_mcp::{
    native_mcp::NativeMcp,
    server::{self, SERVER_INSTRUCTIONS},
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

async fn setup() -> (
    reqwest::Client,
    String,
    CancellationToken,
    Vec<tokio::task::JoinHandle<()>>,
) {
    setup_with_native(None).await
}

async fn setup_with_native(
    native: Option<Arc<NativeMcp>>,
) -> (
    reqwest::Client,
    String,
    CancellationToken,
    Vec<tokio::task::JoinHandle<()>>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", listener.local_addr().unwrap());
    let token = CancellationToken::new();
    let client = BeaconClient::new(
        "http://127.0.0.1:9/".parse().unwrap(),
        Duration::from_secs(1),
        Duration::from_secs(1),
    )
    .unwrap();
    let app = server::router_with_native_mcp(token.clone(), client, None, native);
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (reqwest::Client::new(), root, token, vec![task])
}

async fn discover(client: &reqwest::Client, root: &str) -> Value {
    client
        .post(root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "server/discover")
        .json(
            &json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": {"_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "discovery-test", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {}
            }}}),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

fn assert_deprecation_notice(instructions: &str) {
    for expected in [
        "DEPRECATION NOTICE:",
        "official native MCP server",
        "no longer developed or maintained",
        "will continue to work with Beacon Server 2.3.5",
        "compatibility updates for newer Beacon versions",
        "compatibility beyond 2.3.5 is not guaranteed",
        "https://github.com/MeshCore-Beacon/beacon-docs/blob/dev/docs/mcp.md",
        "When first using this gateway in a conversation",
        "Then continue with the requested task",
    ] {
        assert!(instructions.contains(expected), "missing {expected}");
    }
}

#[tokio::test]
async fn discover_carries_instructions_ttl_scope_and_identity() {
    let (client, root, token, tasks) = setup().await;
    let body = discover(&client, &root).await;
    let result = &body["result"];
    let instructions = result["instructions"].as_str().unwrap_or("");
    assert_deprecation_notice(instructions);
    assert_eq!(instructions, SERVER_INSTRUCTIONS);
    for keyword in [
        "task",
        "ambigu",
        "missing",
        "evidence",
        "polling",
        "read-only",
        "untrusted",
    ] {
        assert!(
            instructions.to_lowercase().contains(keyword),
            "missing {keyword}"
        );
    }
    assert!(result["ttlMs"].as_u64().unwrap_or(0) >= 290_000);
    assert_eq!(result["cacheScope"], json!("public"));
    let info = &result["_meta"]["io.modelcontextprotocol/serverInfo"];
    assert_eq!(info["name"], "beacon-mcp");
    assert!(
        info["description"]
            .as_str()
            .map(|text| !text.is_empty())
            .unwrap_or(false)
    );
    assert!(
        info["description"]
            .as_str()
            .unwrap_or_default()
            .contains("Deprecated unofficial")
    );
    assert_eq!(info["websiteUrl"], "https://github.com/Bjorkan/beacon-mcp");
    let icons = info["icons"].as_array().cloned().unwrap_or_default();
    assert!(!icons.is_empty());
    assert!(["image/png", "image/jpeg"].contains(&icons[0]["mimeType"].as_str().unwrap_or("")));
    // Deterministic: second call byte-identical.
    let again = discover(&client, &root).await;
    assert_eq!(body, again);
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn instructions_identical_across_protocol_versions() {
    let (client, root, token, tasks) = setup().await;
    let mut first: Option<Value> = None;
    for version in [
        "2026-07-28",
        "2025-11-25",
        "2025-06-18",
        "2025-03-26",
        "2024-11-05",
        "2024-10-07",
    ] {
        let body: Value = client
            .post(&root)
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", version)
            .json(
                &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                    "protocolVersion": version, "capabilities": {},
                    "clientInfo": {"name": "t", "version": "1"}
                }}),
            )
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let instructions = body["result"]["instructions"].clone();
        assert_deprecation_notice(instructions.as_str().unwrap());
        assert!(
            instructions
                .as_str()
                .map(|text| text.contains("read-only"))
                .unwrap_or(false),
            "{version}"
        );
        if let Some(previous) = first.replace(instructions.clone()) {
            assert_eq!(previous, instructions, "instructions differ at {version}");
        }
    }
    assert_eq!(first.unwrap().as_str().unwrap(), SERVER_INSTRUCTIONS);
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn tools_list_titles_annotations_meta_and_client_independence() {
    let (client, root, token, tasks) = setup().await;
    let mut previous: Option<Value> = None;
    for agent in ["alpha/1", "beta/2"] {
        let body: Value = client
            .post(&root)
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2026-07-28")
            .header("Mcp-Method", "tools/list")
            .header("User-Agent", agent)
            .json(
                &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {"_meta": {
                    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                    "io.modelcontextprotocol/clientInfo": {"name": agent, "version": "1"},
                    "io.modelcontextprotocol/clientCapabilities": {}
                }}}),
            )
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let tools = body["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 14);
        for tool in tools {
            assert!(
                tool["title"]
                    .as_str()
                    .map(|text| !text.is_empty())
                    .unwrap_or(false),
                "{tool:?}"
            );
            assert!(
                tool["description"]
                    .as_str()
                    .map(|text| text.len() > 20)
                    .unwrap_or(false),
                "{tool:?}"
            );
            assert_eq!(tool["annotations"]["readOnlyHint"], true);
            assert_eq!(tool["annotations"]["idempotentHint"], true);
            assert_eq!(tool["annotations"]["destructiveHint"], false);
            assert_eq!(tool["annotations"]["openWorldHint"], true);
            assert!(tool["_meta"]["category"].is_string(), "{tool:?}");
        }
        if let Some(previous) = previous.replace(body.clone()) {
            assert_eq!(previous, body, "catalog differs per client");
        }
    }
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn native_mcp_migration_target_is_advertised_only_after_verified_probe() {
    use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::post};
    use std::sync::atomic::{AtomicU8, Ordering};

    let mode = Arc::new(AtomicU8::new(0));
    let handler_mode = mode.clone();
    let upstream = Router::new().route(
        "/mcp",
        post(move |Json(request): Json<Value>| {
            let handler_mode = handler_mode.clone();
            async move {
                assert_eq!(
                    request,
                    json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}})
                );
                match handler_mode.load(Ordering::Relaxed) {
                    0 => StatusCode::NOT_FOUND.into_response(),
                    1 => Json(json!({
                        "jsonrpc": "2.0", "id": 1, "result": {"tools": [
                            {"name": "beacon_get_node"},
                            {"name": "beacon_get_server_info"}
                        ]}
                    }))
                    .into_response(),
                    2 => axum::response::Html("<html>Beacon web app</html>").into_response(),
                    3 => StatusCode::UNAUTHORIZED.into_response(),
                    4 => Json(json!({
                        "jsonrpc": "2.0", "id": 1, "result": {"tools": [
                            {"name": "beacon_node_status"}
                        ]}
                    }))
                    .into_response(),
                    5 => axum::response::Redirect::temporary("/elsewhere").into_response(),
                    _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base: url::Url = format!("http://{}/prefix/", listener.local_addr().unwrap())
        .parse()
        .unwrap();
    let endpoint = base.join("/mcp").unwrap();
    let upstream_task = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });
    let native = Arc::new(NativeMcp::new(&base));
    let (client, root, token, tasks) = setup_with_native(Some(native.clone())).await;

    let initial = discover(&client, &root).await;
    assert_eq!(initial["result"]["instructions"], SERVER_INSTRUCTIONS);
    native.refresh().await;
    assert!(native.verified_endpoint().is_none());

    mode.store(1, Ordering::Relaxed);
    native.refresh().await;
    assert_eq!(native.verified_endpoint(), Some(&endpoint));
    let available = discover(&client, &root).await;
    let instructions = available["result"]["instructions"].as_str().unwrap();
    assert_deprecation_notice(instructions);
    assert!(instructions.contains("NATIVE BEACON MCP AVAILABLE:"));
    assert!(instructions.contains(endpoint.as_str()));
    let legacy: Value = client
        .post(&root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2024-11-05")
        .json(
            &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2024-11-05", "capabilities": {},
                "clientInfo": {"name": "t", "version": "1"}
            }}),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(legacy["result"]["instructions"], instructions);

    // Every failed probe clears a previously verified recommendation.
    for failure in [0, 2, 3, 4, 5, 6] {
        mode.store(1, Ordering::Relaxed);
        native.refresh().await;
        assert!(native.verified_endpoint().is_some());
        mode.store(failure, Ordering::Relaxed);
        native.refresh().await;
        assert!(native.verified_endpoint().is_none(), "mode {failure}");
        let unavailable = discover(&client, &root).await;
        assert_eq!(unavailable["result"]["instructions"], SERVER_INSTRUCTIONS);
    }
    token.cancel();
    for task in tasks {
        task.abort();
    }
    upstream_task.abort();
}
