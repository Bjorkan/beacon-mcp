//! PR07: core coverage via new unified catalog (baseline JSON retained on disk).
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
    response::Response,
    routing::get,
};
use beacon_api::client::BeaconClient;
use beacon_mcp::server;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

const ID: &str = "123e4567-e89b-42d3-a456-426614174000";

async fn setup() -> (
    reqwest::Client,
    String,
    Arc<Mutex<Vec<String>>>,
    CancellationToken,
    Vec<tokio::task::JoinHandle<()>>,
) {
    let paths = Arc::new(Mutex::new(Vec::new()));
    let backend = Router::new().fallback(get({
        let paths = paths.clone();
        move |req: Request<Body>| {
            let paths = paths.clone();
            async move {
                let uri = req.uri().to_string();
                paths.lock().unwrap().push(uri.clone());
                let data = match req.uri().path() {
                    "/api/v1/info" => json!({"serverVersion": "2.3.0"}),
                    "/api/v1/iatas" => json!([{"iata": "ARN"}, {"iata": "MMX"}]),
                    "/api/v1/nodes" => {
                        json!({"items": [{"id": ID, "name": "Kalle"}], "hasMore": false})
                    }
                    "/api/v1/observers" => json!({"items": [{"id": ID}]}),
                    path if path == format!("/api/v1/nodes/{ID}") => {
                        json!({"id": ID, "name": "Kalle"})
                    }
                    _ => {
                        return Response::builder()
                            .status(StatusCode::NOT_FOUND)
                            .body(Body::from(r#"{"error":{"code":"not_found"}}"#))
                            .unwrap();
                    }
                };
                Response::builder()
                    .status(StatusCode::OK)
                    .body(Body::from(data.to_string()))
                    .unwrap()
            }
        }
    }));
    let backend_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", backend_listener.local_addr().unwrap());
    let backend_task =
        tokio::spawn(async move { axum::serve(backend_listener, backend).await.unwrap() });
    let gateway_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gateway = format!("http://{}/", gateway_listener.local_addr().unwrap());
    let token = CancellationToken::new();
    let app = server::router(
        token.clone(),
        BeaconClient::new(
            base.parse().unwrap(),
            Duration::from_secs(1),
            Duration::from_secs(1),
        )
        .expect("HTTP client configuration"),
    );
    let gateway_task =
        tokio::spawn(async move { axum::serve(gateway_listener, app).await.unwrap() });
    (
        reqwest::Client::new(),
        gateway,
        paths,
        token,
        vec![backend_task, gateway_task],
    )
}

async fn rpc(
    client: &reqwest::Client,
    root: &str,
    method: &str,
    name: Option<&str>,
    arguments: Value,
) -> Value {
    let mut request = client
        .post(root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", method);
    if let Some(name) = name {
        request = request.header("Mcp-Name", name);
    }
    let mut params = json!({"_meta": {
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "rust-test", "version": "1.0.0"},
        "io.modelcontextprotocol/clientCapabilities": {}
    }});
    if let Some(name) = name {
        params["name"] = json!(name);
        params["arguments"] = arguments;
    }
    let response = request
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response.json().await.unwrap()
}

#[tokio::test]
async fn unified_core_tools_cover_info_search_and_status() {
    let (client, root, _paths, token, tasks) = setup().await;
    let listed = rpc(&client, &root, "tools/list", None, json!({})).await;
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 14);
    for required in [
        "beacon_capabilities",
        "beacon_search",
        "beacon_node_status",
        "beacon_network_status",
    ] {
        assert!(names.contains(&required), "{names:?}");
    }
    // No legacy names served.
    assert!(!names.contains(&"beacon_get_server_info"));
    assert!(!names.contains(&"beacon_search_nodes"));
    // Capabilities (no upstream), search (upstream nodes), node status (upstream node).
    let capabilities = rpc(
        &client,
        &root,
        "tools/call",
        Some("beacon_capabilities"),
        json!({}),
    )
    .await;
    assert_eq!(
        capabilities["result"]["isError"], false,
        "beacon_capabilities: {capabilities}"
    );
    assert!(!capabilities["result"]["structuredContent"]["data"]["tools"].is_null());
    for (name, args) in [
        ("beacon_search", json!({"name": "Kalle"})),
        ("beacon_node_status", json!({"id": ID})),
    ] {
        let result = rpc(&client, &root, "tools/call", Some(name), args).await;
        assert_eq!(result["result"]["isError"], false, "{name}: {result}");
        assert!(
            !result["result"]["structuredContent"]["data"].is_null(),
            "{name}"
        );
        let text = result["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!text.is_empty() && text.len() < 500, "{name}");
    }
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn unified_validation_rejects_before_upstream() {
    let (client, root, paths, token, tasks) = setup().await;
    for (name, args) in [
        ("beacon_search", json!({"limit": 51})),
        ("beacon_node_status", json!({})),
        ("beacon_node_status", json!({"id": "../admin"})),
        ("no_such_tool", json!({})),
    ] {
        let result = rpc(&client, &root, "tools/call", Some(name), args).await;
        assert_eq!(result["result"]["isError"], true, "{name}: {result}");
    }
    assert!(
        paths.lock().unwrap().is_empty(),
        "validation must precede upstream"
    );
    token.cancel();
    for task in tasks {
        task.abort();
    }
}
