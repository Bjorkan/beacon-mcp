//! R19 regression tests for previously ignored arguments and named reads.
//! Asserts on actual upstream query params observed by the mock, never only echoed args.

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

async fn tool_call(client: &reqwest::Client, root: &str, tool: &str, args: Value) -> Value {
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": args, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "r19", "version": "1"},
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

struct Harness {
    client: reqwest::Client,
    root: String,
    hits: Arc<AtomicUsize>,
    queries: Arc<std::sync::Mutex<Vec<String>>>,
}

async fn setup_with(
    handler: impl Fn(
        String,
        String,
        Arc<AtomicUsize>,
        Arc<std::sync::Mutex<Vec<String>>>,
    ) -> Response<Body>
    + Clone
    + Send
    + Sync
    + 'static,
) -> (Harness, Vec<tokio::task::JoinHandle<()>>) {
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
                handler(path, query, hits, queries)
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let backend = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let gl = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", gl.local_addr().unwrap());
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
    let front = tokio::spawn(async move { axum::serve(gl, app).await.unwrap() });
    (
        Harness {
            client: reqwest::Client::new(),
            root,
            hits,
            queries,
        },
        vec![backend, front],
    )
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

const NODE: &str = "123e4567-e89b-42d3-a456-426614174000";
const OBSERVER: &str = "623e4567-e89b-42d3-a456-426614174005";

#[tokio::test]
async fn unsupported_parameters_do_not_contact_upstream() {
    let (h, _tasks) = setup_with(|_, _, _, _| err(StatusCode::NOT_FOUND)).await;
    for (tool, args) in [
        (
            "beacon_history",
            json!({"id":OBSERVER,"source":"observerTelemetry","since":"2026-10-01T00:00:00Z","until":"2026-10-02T00:00:00Z"}),
        ),
        (
            "beacon_history",
            json!({"id":NODE,"source":"nodeActivity","until":"2026-10-02T00:00:00Z"}),
        ),
        (
            "beacon_history",
            json!({"id":OBSERVER,"source":"observerActivity","since":"2026-10-01T00:00:00Z"}),
        ),
        (
            "beacon_history",
            json!({"source":"series","since":"2026-10-01T00:00:00Z","until":"2026-10-02T00:00:00Z","range":"24h"}),
        ),
        (
            "beacon_analyze_network",
            json!({"mode":"topNodes","iata":"JKG","range":"24h"}),
        ),
        ("beacon_polling", json!({"id":NODE,"iata":"JKG"})),
        ("beacon_polling", json!({"id":NODE,"scope":"se-jkp"})),
        ("beacon_polling", json!({"id":NODE,"limit":1})),
        (
            "beacon_compare",
            json!({"iataA":"JKG","iataB":"ARN","range":"24h"}),
        ),
        (
            "beacon_packets",
            json!({"hash":"abcdef12","scope":"se-jkp"}),
        ),
    ] {
        let response = tool_call(&h.client, &h.root, tool, args).await;
        assert_eq!(response["result"]["isError"], true, "{response}");
    }
    assert_eq!(h.hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn names_resolve_to_correct_entity_and_upstream_id() {
    let (h, _tasks) = setup_with(|path, _, _, _| {
        if path == "/api/v1/info" {
            return ok(json!({"serverVersion":"2.3.0","features":{"polling":true}}));
        }
        if path == "/api/v1/nodes" {
            return ok(json!({"items":[{"id":NODE,"name":"R19 repeater","iatas":[{"iata":"JKG"}]}],"hasMore":false}));
        }
        if path == "/api/v1/observers" {
            return ok(json!({"items":[{"id":OBSERVER,"name":"R19 observer","iata":"JKG"}],"hasMore":false}));
        }
        if path == format!("/api/v1/nodes/{NODE}") {
            return ok(json!({"id":NODE,"name":"R19 repeater","iatas":[{"iata":"JKG"}]}));
        }
        if path == format!("/api/v1/observers/{OBSERVER}") {
            return ok(json!({"id":OBSERVER,"name":"R19 observer","iata":"JKG"}));
        }
        if path == format!("/api/v1/nodes/{NODE}/polling") {
            return ok(json!({"polled":true,"poller":null,"standbys":[],"latestReadingAt":42}));
        }
        if path == format!("/api/v1/nodes/{NODE}/poller") {
            return ok(json!({"claim":null,"targets":[],"readings24h":0}));
        }
        if path == format!("/api/v1/observers/{OBSERVER}/telemetry") {
            return ok(json!({"points":[{"t":42,"batteryMv":3720}],"interval":"1h","range":"24h"}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let polling = tool_call(
        &h.client,
        &h.root,
        "beacon_polling",
        json!({"name":"R19 repeater","iata":"JKG"}),
    )
    .await;
    assert_eq!(
        polling["result"]["structuredContent"]["status"], "Complete",
        "{polling}"
    );
    assert_eq!(
        polling["result"]["structuredContent"]["subject"]["id"],
        NODE
    );
    assert!(h.hits.load(Ordering::SeqCst) <= 6);
    let history = tool_call(
        &h.client,
        &h.root,
        "beacon_history",
        json!({"name":"R19 observer","source":"observerTelemetry","range":"24h","iata":"JKG"}),
    )
    .await;
    assert_eq!(
        history["result"]["structuredContent"]["status"], "Complete",
        "{history}"
    );
    assert_eq!(
        history["result"]["structuredContent"]["subject"]["id"],
        OBSERVER
    );
    assert_eq!(
        history["result"]["structuredContent"]["data"]["points"][0]["batteryMv"],
        3720
    );
    let queries = h.queries.lock().unwrap();
    assert!(
        queries
            .iter()
            .any(|q| q.contains(&format!("/nodes/{NODE}/polling?")))
    );
    assert!(queries.iter().any(
        |q| q.contains(&format!("/observers/{OBSERVER}/telemetry?")) && q.contains("range=24h")
    ));
}

#[tokio::test]
async fn ambiguous_names_never_read_an_arbitrary_entity() {
    let (h, _tasks) = setup_with(|path, _, _, _| {
        if path == "/api/v1/info" {
            return ok(json!({"serverVersion":"2.3.0","features":{"polling":true}}));
        }
        if path == "/api/v1/nodes" {
            return ok(json!({"items":[
                {"id":NODE,"name":"Duplicate"},
                {"id":OBSERVER,"name":"Duplicate"}
            ],"hasMore":false}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    for tool in ["beacon_polling", "beacon_history"] {
        let response = tool_call(&h.client, &h.root, tool, json!({"name":"Duplicate"})).await;
        assert_eq!(
            response["result"]["structuredContent"]["status"], "AmbiguousEntity",
            "{response}"
        );
        assert_eq!(
            response["result"]["structuredContent"]["data"]["candidates"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
    let queries = h.queries.lock().unwrap();
    assert!(
        queries
            .iter()
            .all(|q| q.contains("/api/v1/nodes?") || q.contains("/api/v1/info?"))
    );
}
