//! PR07: analytics coverage via new unified catalog (baseline JSON retained on disk).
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
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

async fn setup() -> (
    reqwest::Client,
    String,
    Arc<Mutex<Vec<String>>>,
    CancellationToken,
    Vec<tokio::task::JoinHandle<()>>,
) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let upstream = Router::new().fallback(get({
        let seen = seen.clone();
        move |request: Request<Body>| {
            let seen = seen.clone();
            async move {
                seen.lock().unwrap().push(request.uri().to_string());
                let (status, data) = match request.uri().path() {
                    "/api/v1/stats/top-nodes" => {
                        (StatusCode::OK, json!([{"id": "n1", "count": 5}]))
                    }
                    "/api/v1/iatas" => (StatusCode::OK, json!([{"iata": "ARN"}])),
                    "/api/v1/stats/overview" => (StatusCode::OK, json!({"totalPackets": 10})),
                    _ => (
                        StatusCode::NOT_FOUND,
                        json!({"error": {"code": "not_found"}}),
                    ),
                };
                Response::builder()
                    .status(status)
                    .body(Body::from(data.to_string()))
                    .unwrap()
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let backend = format!("http://{}/", listener.local_addr().unwrap());
    let backend_task = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });
    let gateway_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", gateway_listener.local_addr().unwrap());
    let token = CancellationToken::new();
    let app = server::router(
        token.clone(),
        BeaconClient::new(
            backend.parse().unwrap(),
            Duration::from_secs(1),
            Duration::from_secs(1),
        )
        .expect("HTTP client configuration"),
    );
    let gateway_task =
        tokio::spawn(async move { axum::serve(gateway_listener, app).await.unwrap() });
    (
        reqwest::Client::new(),
        root,
        seen,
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
async fn analytics_covered_by_unified_tools() {
    let (client, root, seen, token, tasks) = setup().await;
    let listed = rpc(&client, &root, "tools/list", None, json!({})).await;
    let names: Vec<String> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names.len(), 14);
    assert!(names.contains(&"beacon_analyze_network".to_owned()));
    assert!(names.contains(&"beacon_network_status".to_owned()));
    // beacon_analyze_network delegates to top-nodes upstream.
    let result = rpc(
        &client,
        &root,
        "tools/call",
        Some("beacon_analyze_network"),
        json!({"limit": 1}),
    )
    .await;
    assert_eq!(result["result"]["isError"], false, "{result}");
    assert_eq!(result["result"]["structuredContent"]["status"], "Complete");
    // beacon_network_status delegates to overview upstream (area required, forwarded).
    let overview = rpc(
        &client,
        &root,
        "tools/call",
        Some("beacon_network_status"),
        json!({"iata": "ARN"}),
    )
    .await;
    assert_eq!(overview["result"]["isError"], false);
    assert_eq!(
        overview["result"]["structuredContent"]["data"]["totalPackets"],
        10
    );
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|uri| uri.contains("top-nodes"))
    );
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|uri| uri.contains("stats/overview"))
    );
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn unified_validation_fails_before_network() {
    let (client, root, seen, token, tasks) = setup().await;
    for (name, args) in [
        ("beacon_analyze_network", json!({"limit": 51})),
        ("beacon_network_status", json!({"limit": 0})),
        ("beacon_compare", json!({})),
    ] {
        let response = rpc(&client, &root, "tools/call", Some(name), args).await;
        assert_eq!(response["result"]["isError"], true, "{name}: {response}");
    }
    assert!(
        seen.lock().unwrap().is_empty(),
        "validation must precede upstream"
    );
    token.cancel();
    for task in tasks {
        task.abort();
    }
}
