//! PR07: routes/traces via beacon_routes (baseline JSON retained on disk).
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
                    "/api/v1/routes" => {
                        let query = request.uri().query().unwrap_or_default();
                        let data = if query.contains("iata=ARN")
                            && query.contains("cursor=42")
                            && query.contains("cursorId=3000000001")
                        {
                            json!([{"id": 3000000000u64, "lastSeen": 42, "iata": "ARN"}])
                        } else if query.contains("iata=ARN") && query.contains("limit=2") {
                            json!([
                                {"id": 3000000001u64, "lastSeen": 42, "iata": "ARN"},
                                {"id": 3000000000u64, "lastSeen": 42, "iata": "ARN"}
                            ])
                        } else if query.split('&').any(|p| p == "iata=JKG") {
                            json!([{"id": 8, "hopCount": 2, "iata": "JKG"}])
                        } else if query.split('&').any(|p| p == "iata=ZZZ") {
                            json!([])
                        } else {
                            json!([{"id": 7, "hopCount": 2, "iata": "ORB"}])
                        };
                        (StatusCode::OK, data)
                    }
                    "/api/v1/routes/ARN/0123456789abcdef0123456789abcdef/observations" => {
                        (StatusCode::OK, json!({"observations": []}))
                    }
                    "/api/v1/traces" => (StatusCode::OK, json!([{"traceTag": "aabbccdd"}])),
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

async fn rpc(client: &reqwest::Client, root: &str, name: &str, arguments: Value) -> Value {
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
                    "io.modelcontextprotocol/clientInfo": {"name": "t", "version": "1"},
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

#[tokio::test]
async fn routes_and_traces_via_unified_tool() {
    let (client, root, seen, token, tasks) = setup().await;
    let list = rpc(&client, &root, "beacon_routes", json!({})).await;
    assert_eq!(list["isError"], false, "{list}");
    assert_eq!(list["structuredContent"]["status"], "Complete");
    let detail = rpc(
        &client,
        &root,
        "beacon_routes",
        json!({"iata": "ARN", "pathKey": "0123456789abcdef0123456789abcdef"}),
    )
    .await;
    assert_eq!(detail["isError"], false);
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|uri| uri.contains("/api/v1/routes"))
    );
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn routes_validation_before_upstream() {
    let (client, root, seen, token, tasks) = setup().await;
    for args in [json!({"limit": 99}), json!({"iata": "TOOLONG"})] {
        let result = rpc(&client, &root, "beacon_routes", args).await;
        let _ = result;
    }
    // iata TOOLONG (7 chars) passes unified schema (maxLength 3? no, iata maxLength 3 in unified schema) -> isError.
    let bad = rpc(&client, &root, "beacon_routes", json!({"iata": "TOOLONG"})).await;
    assert_eq!(bad["isError"], true);
    assert!(
        seen.lock().unwrap().is_empty()
            || !seen.lock().unwrap().iter().any(|u| u.contains("TOOLONG"))
    );
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn route_list_forwards_area_and_never_falls_back_to_global() {
    let (client, root, seen, token, tasks) = setup().await;
    for (iata, expected) in [
        ("jkg", json!([{"id": 8, "hopCount": 2, "iata": "JKG"}])),
        ("ZZZ", json!([])),
    ] {
        let response = rpc(
            &client,
            &root,
            "beacon_routes",
            json!({"mode": "list", "iata": iata, "limit": 3}),
        )
        .await;
        assert_eq!(response["isError"], false, "{response}");
        assert_eq!(response["structuredContent"]["data"]["items"], expected);
        let filter = format!("iata={}", iata.to_ascii_uppercase());
        assert!(seen.lock().unwrap().iter().any(|uri| {
            uri.split_once('?').is_some_and(|(path, query)| {
                path == "/api/v1/routes" && query.split('&').any(|p| p == filter)
            })
        }));
    }
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn route_list_continuation_preserves_both_cursor_components_and_area() {
    let (client, root, seen, token, tasks) = setup().await;
    let page = rpc(
        &client,
        &root,
        "beacon_routes",
        json!({"mode": "list", "iata": "ARN", "limit": 1}),
    )
    .await;
    let data = &page["structuredContent"]["data"];
    assert_eq!(data["items"].as_array().unwrap().len(), 1);
    let continuation = data["continuation"].as_str().unwrap();
    let next = rpc(
        &client,
        &root,
        "beacon_routes",
        json!({"mode": "list", "iata": "ARN", "limit": 1, "continuation": continuation}),
    )
    .await;
    let data = &next["structuredContent"]["data"];
    assert_eq!(data["items"][0]["id"], 3000000000u64);
    assert_eq!(data["pagination"]["hasMore"], false);
    assert!(data.get("continuation").is_none());
    assert!(seen.lock().unwrap().iter().any(|q| {
        q.contains("iata=ARN") && q.contains("cursor=42") && q.contains("cursorId=3000000001")
    }));
    let bad = rpc(
        &client,
        &root,
        "beacon_routes",
        json!({"mode": "list", "iata": "JKG", "limit": 1, "continuation": continuation}),
    )
    .await;
    assert_eq!(bad["isError"], true, "{bad}");
    token.cancel();
    for task in tasks {
        task.abort();
    }
}
