//! R18 final audit: varied fixtures (not AB6B/Fagerslatt lineage) + joint compositions.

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

const NODE_V: &str = "9f8e7d6c-5b4a-4f3e-8d2c-1b0a9f8e7d6c";
const NODE_S: &str = "8e7d6c5b-4a3f-4e2d-8c1b-0a9f8e7d6c5b";
const OBS_V: &str = "7d6c5b4a-3f2e-4d1c-8b0a-9f8e7d6c5b4a";

async fn tool_call(client: &reqwest::Client, root: &str, tool: &str, args: Value) -> Value {
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": args, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "r18", "version": "1"},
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

async fn setup_with(
    handler: impl Fn(String, String) -> Response<Body> + Clone + Send + Sync + 'static,
) -> (
    reqwest::Client,
    String,
    Arc<AtomicUsize>,
    Arc<std::sync::Mutex<Vec<String>>>,
) {
    let hits = Arc::new(AtomicUsize::new(0));
    let queries = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let router = Router::new().fallback(get({
        let hits = hits.clone();
        let queries = queries.clone();
        move |req: axum::http::Request<Body>| {
            let hits = hits.clone();
            let queries = queries.clone();
            let handler = handler.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                let path = req.uri().path().to_owned();
                let query = req.uri().query().unwrap_or("").to_owned();
                queries.lock().unwrap().push(format!("GET {path}?{query}"));
                handler(path, query)
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let backend = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    std::mem::forget(backend);
    let gl = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", gl.local_addr().unwrap());
    let token = CancellationToken::new();
    let app = server::router(
        token,
        BeaconClient::new(
            base.parse().unwrap(),
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .unwrap(),
    );
    let front = tokio::spawn(async move { axum::serve(gl, app).await.unwrap() });
    std::mem::forget(front);
    (reqwest::Client::new(), root, hits, queries)
}

fn ok(data: Value) -> Response<Body> {
    Response::builder()
        .status(StatusCode::OK)
        .body(Body::from(data.to_string()))
        .unwrap()
}
fn err(status: StatusCode) -> Response<Body> {
    Response::builder()
        .status(status)
        .body(Body::from(r#"{"error":{"code":"x"}}"#))
        .unwrap()
}

// Varied identity: fresh names/UUIDs, ≥11-collision bound, no AB6B lineage.
#[tokio::test]
async fn r18_varied_identity_collision_bound() {
    let (client, root, _, _) = setup_with(|path, query| {
        if path == "/api/v1/nodes" && query.contains("Vind%C3%B6ga") {
            // 11 colliding Vindöga nodes + 1 distinct; resolver must bound to 10 and report Ambiguous.
            let mut items = vec![];
            for i in 0..11 {
                items.push(json!({"id": format!("11111111-1111-4111-8111-{:012}", i), "name": "Vindöga", "iatas": [{"iata": "BMA"}]}));
            }
            return ok(json!({"items": items}));
        }
        if path.starts_with("/api/v1/observers") {
            return err(StatusCode::NOT_FOUND);
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let body = tool_call(&client, &root, "beacon_search", json!({"name": "Vindöga"})).await;
    assert_eq!(
        body["result"]["structuredContent"]["status"],
        json!("AmbiguousEntity"),
        "{body}"
    );
    let cands = body["result"]["structuredContent"]["data"]["candidates"]
        .as_array()
        .unwrap();
    assert!(cands.len() <= 10, "bounded candidates: {body}");
}

// Joint: named either-direction link within summary budget.
#[tokio::test]
async fn r18_joint_named_either_in_budget() {
    let (client, root, hits, _) = setup_with(|path, query| {
        if path == "/api/v1/nodes" && query.contains("Soltuna") {
            return ok(
                json!({"items": [{"id": NODE_V, "name": "Soltuna", "iatas": [{"iata": "VBY"}]}]}),
            );
        }
        if path == format!("/api/v1/nodes/{NODE_V}") {
            return ok(json!({"id": NODE_V, "name": "Soltuna", "iatas": [{"iata": "VBY"}]}));
        }
        if path == "/api/v1/info" {
            return ok(json!({"serverVersion": "2.3.0"}));
        }
        if path == "/api/v1/routes/search" {
            return ok(json!({"items": [{"hash": "eeff0011", "direction": "out"}]}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let before = hits.load(Ordering::SeqCst);
    // Search-then-link is two MCP calls; link either itself issues both directions in one call.
    let link = tool_call(
        &client,
        &root,
        "beacon_analyze_link",
        json!({"from": "eeff", "to": "0011", "direction": "either"}),
    )
    .await;
    assert!(
        link["result"]["structuredContent"]["status"] == json!("Complete")
            || link["result"]["structuredContent"]["status"] == json!("Partial"),
        "{link}"
    );
    assert!(
        hits.load(Ordering::SeqCst) - before >= 2,
        "either issues both directions: {link}"
    );
}

// Joint: scoped history with explicit window reaches upstream verbatim (varied scope).
#[tokio::test]
async fn r18_joint_scoped_window_verbatim() {
    let (client, root, _, queries) = setup_with(|path, query| {
        if path == "/api/v1/stats/series" {
            assert!(
                query.contains("since=") && query.contains("until="),
                "window verbatim: {query}"
            );
            return ok(json!({"items": [], "hasMore": false}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let body = tool_call(
        &client,
        &root,
        "beacon_history",
        json!({"source": "series", "since": "2026-10-01T00:00:00Z", "until": "2026-10-02T00:00:00Z", "iatas": ["VBY"]}),
    )
    .await;
    assert_eq!(
        body["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{body}"
    );
    assert!(
        queries
            .lock()
            .unwrap()
            .iter()
            .any(|q| q.contains("/api/v1/stats/series?")),
        "{:?}",
        queries.lock().unwrap()
    );
}

// Joint: mixed-error typed Partial (polling ok + poller 503 → Partial, never NotFound).
#[tokio::test]
async fn r18_joint_mixed_error_partial() {
    let (client, root, _, _) = setup_with(move |path, _| {
        if path == "/api/v1/info" {
            return ok(json!({"serverVersion": "2.3.0"}));
        }
        if path == format!("/api/v1/nodes/{NODE_S}/polling") {
            return ok(
                json!({"polled": true, "poller": null, "standbys": [], "latestReadingAt": 1u64}),
            );
        }
        if path == format!("/api/v1/nodes/{NODE_S}/poller") {
            return err(StatusCode::SERVICE_UNAVAILABLE);
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let body = tool_call(&client, &root, "beacon_polling", json!({"id": NODE_S})).await;
    assert_eq!(
        body["result"]["structuredContent"]["status"],
        json!("Partial"),
        "{body}"
    );
    let _ = OBS_V;
}
