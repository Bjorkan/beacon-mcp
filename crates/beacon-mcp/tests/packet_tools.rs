//! PR07: packet/message coverage via new unified catalog (baseline JSON retained on disk).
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
        move |req: Request<Body>| {
            let seen = seen.clone();
            async move {
                assert_eq!(req.method(), "GET");
                seen.lock().unwrap().push(req.uri().to_string());
                let (status, body) = match req.uri().path() {
                    "/api/v1/packets" => (StatusCode::OK, json!({"items": [{"hash": "aabbccddeeff0011"}], "hasMore": true, "nextPageCursor": "v1:opaque", "nextCursor": 42})),
                    "/api/v1/packets/aabbccddeeff0011" => (StatusCode::OK, json!({"hash": "aabbccddeeff0011"})),
                    "/api/v1/messages" => (StatusCode::OK, json!({"items": [{"text": "hello"}]})),
                    "/api/v1/channels" => (StatusCode::OK, json!({"items": [{"id": 7}]})),
                    "/api/v1/channels/7/messages" => (StatusCode::OK, json!({"items": []})),
                    _ => (StatusCode::NOT_FOUND, json!({"error": {"code": "not_found"}})),
                };
                Response::builder().status(status).body(Body::from(body.to_string())).unwrap()
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let upstream_task = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });
    let gateway_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", gateway_listener.local_addr().unwrap());
    let token = CancellationToken::new();
    let app = server::router(
        token.clone(),
        BeaconClient::new(
            url.parse().unwrap(),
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
        vec![upstream_task, gateway_task],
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
async fn packets_and_messages_via_unified_tools() {
    let (client, root, seen, token, tasks) = setup().await;
    let packet = rpc(
        &client,
        &root,
        "beacon_packets",
        json!({"hash": "aabbccddeeff0011"}),
    )
    .await;
    assert_eq!(packet["isError"], false, "{packet}");
    assert_eq!(
        packet["structuredContent"]["data"]["hash"],
        "aabbccddeeff0011"
    );
    let search = rpc(&client, &root, "beacon_packets", json!({})).await;
    assert_eq!(search["isError"], false);
    let messages = rpc(&client, &root, "beacon_messages", json!({})).await;
    assert_eq!(messages["isError"], false, "{messages}");
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|uri| uri.contains("/api/v1/packets/aabbccddeeff0011"))
    );
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn unified_packet_validation_before_upstream() {
    let (client, root, seen, token, tasks) = setup().await;
    for (name, args) in [
        ("beacon_packets", json!({"hash": "../admin"})),
        ("beacon_packets", json!({"limit": 99})),
        ("beacon_messages", json!({"limit": 0})),
    ] {
        let result = rpc(&client, &root, name, args).await;
        assert_eq!(result["isError"], true, "{name}: {result}");
    }
    assert!(seen.lock().unwrap().is_empty());
    token.cancel();
    for task in tasks {
        task.abort();
    }
}
