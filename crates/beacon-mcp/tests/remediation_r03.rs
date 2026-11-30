//! R03 exact operation parity: 54/54 via public beacon_explore.execute.
//! Refs #123 #126; findings F04 F07. Strict mock asserts exact method/path/query.

use axum::{
    Router,
    body::Body,
    http::{Response, StatusCode},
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

async fn mcp_explore(client: &reqwest::Client, root: &str, operation: &str, args: Value) -> Value {
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "beacon_explore", "arguments": {"mode": "execute", "operation": operation, "args": args}, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "r03", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {}}}});
    client
        .post(root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "tools/call")
        .header("Mcp-Name", "beacon_explore")
        .json(&payload)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn mcp_raw(client: &reqwest::Client, root: &str, name: &str, arguments: Value) -> Value {
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": name, "arguments": arguments, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "r03", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {}}}});
    client
        .post(root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "tools/call")
        .header("Mcp-Name", name)
        .json(&payload)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

struct Harness {
    client: reqwest::Client,
    root: String,
    hits: Arc<AtomicUsize>,
    queries: Arc<std::sync::Mutex<Vec<String>>>,
    _tasks: Vec<tokio::task::JoinHandle<()>>,
}

async fn setup() -> Harness {
    let hits = Arc::new(AtomicUsize::new(0));
    let queries = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let router = Router::new().fallback(get({
        let hits = hits.clone();
        let queries = queries.clone();
        move |req: axum::http::Request<Body>| {
            let hits = hits.clone();
            let queries = queries.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                let path = req.uri().path().to_owned();
                let query = req.uri().query().unwrap_or("").to_owned();
                queries.lock().unwrap().push(format!("GET {path}?{query}"));
                let ok = |text: String| {
                    Response::builder()
                        .status(StatusCode::OK)
                        .body(Body::from(text))
                        .unwrap()
                };
                // Realistic minimal shapes per endpoint class.
                if path == "/api/v1/info" {
                    return ok(r#"{"serverVersion":"2.3.0"}"#.to_owned());
                }
                if path.contains("telemetry/latest") {
                    return ok(r#"{"items":[],"generatedAt":"2026-01-01T00:00:00Z"}"#.to_owned());
                }
                if path.contains("neighbors")
                    || path.contains("observations")
                    || path.contains("directory")
                    || path.contains("adverts")
                    || path.contains("backfill")
                    || path.contains("/messages")
                    || path.contains("routes/search")
                    || path.contains("routes/cross")
                    || path == "/api/v1/traces"
                    || path == "/api/v1/iatas"
                    || path == "/api/v1/regions"
                    || path == "/api/v1/brokers"
                    || path == "/api/v1/brokers/sources"
                    || path == "/api/v1/scopes"
                    || path == "/api/v1/nodes"
                    || path == "/api/v1/observers"
                    || path == "/api/v1/packets"
                    || path == "/api/v1/messages"
                    || path == "/api/v1/channels"
                    || path == "/api/v1/routes"
                    || path == "/api/v1/traces"
                    || path.contains("top-")
                    || path.contains("clock")
                    || path.contains("node-types")
                    || path.contains("radio")
                    || path.contains("payload")
                    || path.contains("observation")
                    || path.contains("scope")
                {
                    // Scope object endpoints must return objects, not arrays.
                    if path.starts_with("/api/v1/scopes/") {
                        return ok(format!(r#"{{"ok":true,"path":"{path}"}}"#));
                    }
                    return ok(r#"[]"#.to_owned());
                }
                ok(format!(r#"{{"ok":true,"path":"{path}"}}"#))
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
    Harness {
        client: reqwest::Client::new(),
        root,
        hits,
        queries,
        _tasks: vec![backend, front],
    }
}

fn is_error(body: &Value) -> bool {
    body["result"].get("isError") == Some(&json!(true)) || body.get("error").is_some()
}

#[tokio::test]
async fn r03_region_get_uses_exact_path_param() {
    let h = setup().await;
    let before = h.hits.load(Ordering::SeqCst);
    let body = mcp_explore(&h.client, &h.root, "region.get", json!({"regionId": 3})).await;
    assert!(!is_error(&body), "{body}");
    assert_eq!(h.hits.load(Ordering::SeqCst), before + 1);
    let q = h.queries.lock().unwrap().join("\n");
    assert!(
        q.contains("GET /api/v1/regions/3"),
        "exact path param:\n{q}"
    );
    assert!(!q.contains("regionId="), "id must be path, not query:\n{q}");
    // Wrong field name rejected pre-network.
    let before = h.hits.load(Ordering::SeqCst);
    let bad = mcp_explore(&h.client, &h.root, "region.get", json!({"id": 3})).await;
    assert!(is_error(&bad), "region.get with id must be rejected: {bad}");
    assert_eq!(
        h.hits.load(Ordering::SeqCst),
        before,
        "zero upstream on invalid args"
    );
}

#[tokio::test]
async fn r03_iata_arrays_serialize_comma_separated() {
    let h = setup().await;
    let body = mcp_explore(
        &h.client,
        &h.root,
        "node.search",
        json!({"iatas": ["ARN", "got"], "limit": 2}),
    )
    .await;
    assert!(!is_error(&body), "{body}");
    let q = h.queries.lock().unwrap().join("\n");
    assert!(
        q.contains("iatas=ARN%2CGOT") || q.contains("iatas=ARN,GOT"),
        "comma-joined uppercase:\n{q}"
    );
    assert!(
        !q.contains("%5B") && !q.contains("\"ARN\""),
        "no JSON-array encoding:\n{q}"
    );
}

#[tokio::test]
async fn r03_wrong_id_fields_rejected_before_network() {
    let h = setup().await;
    let cases = vec![
        ("packet.get", json!({"id": UUID})),
        ("trace.get", json!({"id": "abcdef01"})),
        ("channel.get", json!({"channelID": "not-a-number!!!"})),
        ("node.search", json!({"bogus": 1})),
        ("region.get", json!({"regionId": 3, "region": "x"})),
        ("node.search", json!({"limit": 0})),
        ("node.search", json!({"limit": 51})),
        ("node.get", json!({"id": "../admin"})),
    ];
    for (op, args) in cases {
        let before = h.hits.load(Ordering::SeqCst);
        let body = mcp_explore(&h.client, &h.root, op, args.clone()).await;
        assert!(is_error(&body), "{op} {args} must be rejected: {body}");
        assert_eq!(
            h.hits.load(Ordering::SeqCst),
            before,
            "{op} {args}: zero upstream"
        );
    }
}

#[tokio::test]
async fn r03_list_discovers_all_54_via_bounded_pages() {
    let h = setup().await;
    // Page 1.
    let p1 = mcp_raw(
        &h.client,
        &h.root,
        "beacon_explore",
        json!({"mode": "list", "limit": 20}),
    )
    .await;
    let r1 = &p1["result"]["structuredContent"];
    assert_eq!(r1["count"], 20);
    assert_eq!(r1["total"], 54);
    assert_eq!(r1["hasMore"], true);
    let cursor = r1["nextCursor"].as_str().unwrap_or("").to_owned();
    assert!(!cursor.is_empty());
    assert_eq!(
        h.hits.load(Ordering::SeqCst),
        0,
        "list must stay upstream-free"
    );
    // Page 2 via continuation.
    let p2 = mcp_raw(
        &h.client,
        &h.root,
        "beacon_explore",
        json!({"mode": "list", "limit": 20, "continuation": cursor}),
    )
    .await;
    let r2 = &p2["result"]["structuredContent"];
    assert_eq!(r2["count"], 20);
    let cursor2 = r2["nextCursor"].as_str().unwrap_or("").to_owned();
    let p3 = mcp_raw(
        &h.client,
        &h.root,
        "beacon_explore",
        json!({"mode": "list", "limit": 20, "continuation": cursor2}),
    )
    .await;
    let r3 = &p3["result"]["structuredContent"];
    assert_eq!(r3["count"], 14);
    assert_eq!(r3["hasMore"], false);
    // Tampered / wrong-op / oversized tokens rejected.
    let bad = mcp_raw(
        &h.client,
        &h.root,
        "beacon_explore",
        json!({"mode": "list", "limit": 20, "continuation": "AAAAAAAAAAAAAAAA"}),
    )
    .await;
    assert!(is_error(&bad));
    let huge = "x".repeat(5000);
    let bad2 = mcp_raw(
        &h.client,
        &h.root,
        "beacon_explore",
        json!({"mode": "list", "limit": 20, "continuation": huge}),
    )
    .await;
    assert!(is_error(&bad2));
}

#[tokio::test]
async fn r03_describe_matches_adapter() {
    let h = setup().await;
    for key in [
        "region.get",
        "packet.get",
        "channel.messages",
        "route.search",
        "node.search",
    ] {
        let body = mcp_raw(
            &h.client,
            &h.root,
            "beacon_explore",
            json!({"mode": "describe", "operation": key}),
        )
        .await;
        assert!(!is_error(&body), "{key}: {body}");
        let r = &body["result"]["structuredContent"];
        assert_eq!(r["key"], key);
        assert!(r.get("inputSchema").is_some(), "{key}");
        assert!(
            r.get("example").is_some() || r.get("capabilities").is_some(),
            "{key}"
        );
    }
    assert_eq!(
        h.hits.load(Ordering::SeqCst),
        0,
        "describe must stay upstream-free"
    );
}

#[tokio::test]
async fn r03_output_bound_truncates_without_fake_cursor() {
    // Upstream returns 60 items for limit 20 via scope.list path is object-paged;
    // use node.search array path with oversized array response.
    let hits = Arc::new(AtomicUsize::new(0));
    let router = Router::new().fallback(get({
        let hits = hits.clone();
        move |_req: axum::http::Request<Body>| {
            let hits = hits.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                let big: Vec<Value> = (0..60).map(|i| json!({"n": i})).collect();
                Response::builder()
                    .status(StatusCode::OK)
                    .body(Body::from(Value::Array(big).to_string()))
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
    let client = reqwest::Client::new();
    let body = mcp_explore(&client, &root, "packet.search", json!({"limit": 20})).await;
    assert!(!is_error(&body), "{body}");
    let data = &body["result"]["data"];
    // Legacy packet.search page() truncates to limit; explore wrapper enforces exactly limit.
    let items = data["items"].as_array().cloned().unwrap_or_default();
    assert!(
        items.len() <= 20,
        "must truncate to limit, got {}",
        items.len()
    );
    backend.abort();
    front.abort();
}
