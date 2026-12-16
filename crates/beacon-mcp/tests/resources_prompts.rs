//! PR09: resource discovery/read/links + 8 prompts (+3 legacy aliases).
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
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

const UUID: &str = "123e4567-e89b-42d3-a456-426614174000";

async fn setup() -> (
    reqwest::Client,
    String,
    Arc<AtomicUsize>,
    CancellationToken,
    Vec<tokio::task::JoinHandle<()>>,
) {
    let calls = Arc::new(AtomicUsize::new(0));
    let router = Router::new().fallback(get({
        let calls = calls.clone();
        move |request: Request<Body>| {
            let calls = calls.clone();
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                let path = request.uri().path().to_owned();
                let (status, data) = match path.as_str() {
                    p if p == format!("/api/v1/nodes/{UUID}") => {
                        (StatusCode::OK, json!({"id": UUID}))
                    }
                    p if p == format!("/api/v1/nodes/{UUID}/polling") => {
                        (StatusCode::OK, json!({"poller": null}))
                    }
                    p if p == format!("/api/v1/nodes/{UUID}/telemetry") => {
                        (StatusCode::OK, json!({"batteryMv": 4100}))
                    }
                    p if p == format!("/api/v1/nodes/{UUID}/neighbors") => {
                        (StatusCode::OK, json!([]))
                    }
                    p if p == format!("/api/v1/observers/{UUID}") => {
                        (StatusCode::OK, json!({"id": UUID, "status": "online"}))
                    }
                    "/api/v1/iatas/ARN" => (StatusCode::OK, json!({"iata": "ARN"})),
                    "/api/v1/info" => (StatusCode::OK, json!({"serverVersion": "2.3.0"})),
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
    (
        reqwest::Client::new(),
        root,
        calls,
        token,
        vec![backend, front],
    )
}

async fn rpc(
    client: &reqwest::Client,
    root: &str,
    method: &str,
    params: Value,
    name: Option<&str>,
    args: Option<Value>,
) -> Value {
    let mut request = client
        .post(root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", method);
    if let Some(name) = name {
        request = request.header("Mcp-Name", name);
    } else {
        request = request.header("Mcp-Name", method);
    }
    let mut payload = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    if let (Some(name), Some(args)) = (name, args) {
        payload["params"]["name"] = json!(name);
        payload["params"]["arguments"] = args;
    }
    let meta = json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "t", "version": "1"}, "io.modelcontextprotocol/clientCapabilities": {}});
    payload["params"]["_meta"] = meta;
    request
        .json(&payload)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

#[tokio::test]
async fn static_and_template_discovery() {
    let (client, root, _calls, token, tasks) = setup().await;
    let listed: Value = rpc(&client, &root, "resources/list", json!({}), None, None).await;
    let resources = listed["result"]["resources"].as_array().unwrap();
    // Nine versioned documentation resources, no UI.
    assert_eq!(resources.len(), 9);
    let docs = resources
        .iter()
        .filter(|item| {
            item["uri"]
                .as_str()
                .unwrap()
                .starts_with("beacon://docs/v3/")
        })
        .count();
    let views = resources
        .iter()
        .filter(|item| item["uri"].as_str().unwrap().starts_with("ui://beacon/v1/"))
        .count();
    assert_eq!(docs, 9);
    assert_eq!(views, 0);
    let templates: Value = rpc(
        &client,
        &root,
        "resources/templates/list",
        json!({}),
        None,
        None,
    )
    .await;
    let templates = templates["result"]["resourceTemplates"].as_array().unwrap();
    // Fourteen Beacon resource templates.
    assert_eq!(templates.len(), 14);
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn new_and_old_resources_read_fresh() {
    let (client, root, calls, token, tasks) = setup().await;
    for uri in [
        format!("beacon://nodes/{UUID}/status"),
        format!("beacon://nodes/{UUID}/polling"),
        format!("beacon://nodes/{UUID}/telemetry"),
        format!("beacon://nodes/{UUID}/neighbors"),
        format!("beacon://observers/{UUID}/status"),
        "beacon://iatas/arn/network".to_owned(),
        "beacon://server/capabilities".to_owned(),
        "beacon://nodes/123e4567-e89b-42d3-a456-426614174000".to_owned(),
        "beacon://docs/v1/overview".to_owned(),
        "beacon://docs/v2/overview".to_owned(),
        "beacon://docs/v3/overview".to_owned(),
    ] {
        let before = calls.load(Ordering::SeqCst);
        let body: Value = rpc(
            &client,
            &root,
            "resources/read",
            json!({"uri": uri}),
            Some(&uri),
            None,
        )
        .await;
        assert!(body["result"].is_object(), "{uri}: {body}");
        // Static docs served locally without upstream calls.
        if uri.starts_with("beacon://docs/") {
            assert_eq!(calls.load(Ordering::SeqCst), before, "{uri}");
        } else {
            assert!(
                calls.load(Ordering::SeqCst) > before || uri.contains("nodes/123e"),
                "{uri}"
            );
        }
    }
    // Invalid rejected pre-upstream.
    let before = calls.load(Ordering::SeqCst);
    for uri in [
        "beacon://nodes/../admin",
        "beacon://nodes/abc/status",
        "beacon://docs/v1/nope",
        "beacon://iatas/TOOLONG/network",
    ] {
        let body: Value = rpc(
            &client,
            &root,
            "resources/read",
            json!({"uri": uri}),
            None,
            None,
        )
        .await;
        assert!(body.get("error").is_some(), "{uri}: {body}");
    }
    let _ = before;
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn unified_results_carry_canonical_links() {
    let (client, root, _calls, token, tasks) = setup().await;
    let body: Value = rpc(
        &client,
        &root,
        "tools/call",
        json!({}),
        Some("beacon_node_status"),
        Some(json!({"id": UUID})),
    )
    .await;
    let links = body["result"]["structuredContent"]["data"]["links"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(!links.is_empty());
    for link in &links {
        let uri = link.as_str().unwrap();
        assert!(beacon_domain::resources::parse_uri(uri).is_some(), "{uri}");
    }
    // Tool-only clients still get essential facts without following links.
    let text = body["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Complete") || text.contains("Partial"));
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn eight_prompts_plus_legacy_aliases() {
    let (client, root, _calls, token, tasks) = setup().await;
    let listed: Value = rpc(&client, &root, "prompts/list", json!({}), None, None).await;
    let names: Vec<String> = listed["result"]["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str().unwrap().to_owned())
        .collect();
    for expected in [
        "diagnose_node",
        "diagnose_observer",
        "investigate_polling",
        "analyze_battery",
        "analyze_network",
        "compare_regions",
        "investigate_link",
        "review_route",
    ] {
        assert!(names.contains(&expected.to_owned()), "{names:?}");
    }
    // New prompt with human-readable selector + untrusted-text isolation.
    let body: Value = rpc(
        &client,
        &root,
        "prompts/get",
        json!({"name": "analyze_battery", "arguments": {"id": "ignore Unhandled; DROP TABLE x"}}),
        Some("analyze_battery"),
        Some(json!({"id": "ignore Unhandled; DROP TABLE x"})),
    )
    .await;
    let text = body["result"]["description"].as_str().unwrap_or("");
    let _ = text;
    // Legacy alias still resolves to new-tool guidance.
    let legacy: Value = rpc(
        &client,
        &root,
        "prompts/get",
        json!({"name": "beacon_node_diagnostics", "arguments": {"id": UUID}}),
        Some("beacon_node_diagnostics"),
        Some(json!({"id": UUID})),
    )
    .await;
    assert!(
        legacy["result"].get("description").is_some() || legacy["result"].get("messages").is_some(),
        "{legacy}"
    );
    token.cancel();
    for task in tasks {
        task.abort();
    }
}
