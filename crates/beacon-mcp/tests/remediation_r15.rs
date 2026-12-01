//! R15 pagination + parameter contract pins.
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
            "io.modelcontextprotocol/clientInfo": {"name": "r15", "version": "1"},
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

// Two consecutive packet pages are distinct; token preserves filters/windows.
#[tokio::test]
async fn r15_packets_two_pages_distinct() {
    let (h, _t) = setup_with(|path, query, _, _| {
        if path == "/api/v1/packets" {
            // Page 1 (no cursor): two items + top-level nextCursor. Page 2 (cursor=1): distinct item, exhausted.
            // Shape matches what tools::page() reads: top-level items/hasMore/nextCursor.
            if query.contains("cursor=1") {
                return ok(
                    json!({"items": [{"packetHash": "cccccccccccccccc", "firstHeardAt": 3u64}],
                    "hasMore": false}),
                );
            }
            return ok(json!({"items": [
                    {"packetHash": "aaaaaaaaaaaaaaaa", "firstHeardAt": 1u64},
                    {"packetHash": "bbbbbbbbbbbbbbbb", "firstHeardAt": 2u64}],
                "hasMore": true, "nextCursor": 1}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let page1 = tool_call(&h.client, &h.root, "beacon_packets", json!({"limit": 2})).await;
    assert_eq!(
        page1["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{page1}"
    );
    let token = page1["result"]["structuredContent"]["data"]["continuation"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    assert!(!token.is_empty(), "page 1 must mint continuation: {page1}");
    // Upstream page 1 had no cursor param.
    assert!(
        h.queries
            .lock()
            .unwrap()
            .iter()
            .any(|q| q.contains("/api/v1/packets?") && !q.contains("cursor")),
        "{:?}",
        h.queries.lock().unwrap()
    );
    let page2 = tool_call(
        &h.client,
        &h.root,
        "beacon_packets",
        json!({"limit": 2, "continuation": token}),
    )
    .await;
    assert_eq!(
        page2["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{page2}"
    );
    let t1 = serde_json::to_string(&page1["result"]["structuredContent"]["data"]).unwrap();
    let t2 = serde_json::to_string(&page2["result"]["structuredContent"]["data"]).unwrap();
    assert!(t2.contains("cccccccccccccccc"), "{page2}");
    assert!(
        !t1.contains("cccccccccccccccc"),
        "pages must differ: {t1} vs {t2}"
    );
    // Upstream page 2 carried cursor=1 (actual query param, not echoed arg).
    assert!(
        h.queries
            .lock()
            .unwrap()
            .iter()
            .any(|q| q.contains("cursor=1")),
        "{:?}",
        h.queries.lock().unwrap()
    );
}

// Mismatched / tampered continuation rejected pre-upstream with zero hits.
#[tokio::test]
async fn r15_mismatched_token_zero_hits() {
    let (h, _t) = setup_with(|path, _, _, _| {
        if path == "/api/v1/packets" {
            return ok(
                json!({"items": [{"packetHash": "aaaaaaaaaaaaaaaa", "firstHeardAt": 1u64}],
                "hasMore": true, "nextCursor": 1}),
            );
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let page1 = tool_call(&h.client, &h.root, "beacon_packets", json!({"limit": 1})).await;
    let token = page1["result"]["structuredContent"]["data"]["continuation"]
        .as_str()
        .expect("page 1 must mint continuation")
        .to_owned();
    let before = h.hits.load(Ordering::SeqCst);
    // Changed filter with same token → INVALID_ARGUMENT, zero upstream.
    let bad = tool_call(
        &h.client,
        &h.root,
        "beacon_packets",
        json!({"limit": 1, "iatas": ["GOT"], "continuation": token}),
    )
    .await;
    assert_eq!(bad["result"].get("isError"), Some(&json!(true)), "{bad}");
    assert_eq!(
        h.hits.load(Ordering::SeqCst),
        before,
        "mismatched token must not hit upstream"
    );
    // Tampered token → rejected, zero hits.
    let tampered = format!("{token}X");
    let bad2 = tool_call(
        &h.client,
        &h.root,
        "beacon_packets",
        json!({"limit": 1, "continuation": tampered}),
    )
    .await;
    assert_eq!(bad2["result"].get("isError"), Some(&json!(true)), "{bad2}");
    assert_eq!(
        h.hits.load(Ordering::SeqCst),
        before,
        "tampered token must not hit upstream"
    );
}

// History: metric/limit applied, area filters rejected, series guards enforced.
#[tokio::test]
async fn r15_history_params_honest() {
    let (h, _t) = setup_with(|path, _, _, _| {
        if path == "/api/v1/nodes/123e4567-e89b-42d3-a456-426614174000/telemetry" {
            return ok(json!({"interval": "1h", "range": "24h", "polled": true,
                "points": [
                    {"t": 1, "batteryMv": 3600, "temperatureC": 20.0, "readings": 5},
                    {"t": 2, "batteryMv": 3700, "temperatureC": 21.0, "readings": 7},
                    {"t": 3, "batteryMv": 3800, "temperatureC": 22.0, "readings": 9}],
                "untrustedReadings": 0}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let id = "123e4567-e89b-42d3-a456-426614174000";
    // Metric selection filters points to requested field.
    let m = tool_call(
        &h.client,
        &h.root,
        "beacon_history",
        json!({"id": id, "source": "nodeTelemetry", "metric": "batteryMv"}),
    )
    .await;
    let pts = m["result"]["structuredContent"]["data"]["points"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(pts.len(), 3);
    assert!(
        pts[0].get("batteryMv").is_some() && pts[0].get("temperatureC").is_none(),
        "{m}"
    );
    // Limit truncates with coverage note.
    let l = tool_call(
        &h.client,
        &h.root,
        "beacon_history",
        json!({"id": id, "source": "nodeTelemetry", "limit": 2}),
    )
    .await;
    assert_eq!(
        l["result"]["structuredContent"]["data"]["points"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "{l}"
    );
    assert!(
        l["result"]["structuredContent"]["coverage"]
            .as_str()
            .unwrap()
            .contains("truncated to limit 2"),
        "{l}"
    );
    // Area filter on id-based history → rejected pre-upstream.
    let before = h.hits.load(Ordering::SeqCst);
    for args in [
        json!({"id": id, "source": "nodeTelemetry", "iata": "ARN"}),
        json!({"id": id, "source": "nodeTelemetry", "metric": "nope"}),
        json!({"source": "series", "since": "2026-10-01T00:00:00Z", "until": "2026-10-02T00:00:00Z", "scope": "public"}),
    ] {
        let b = tool_call(&h.client, &h.root, "beacon_history", args).await;
        assert_eq!(b["result"].get("isError"), Some(&json!(true)), "{b}");
    }
    assert_eq!(
        h.hits.load(Ordering::SeqCst),
        before,
        "3 rejections must be pre-upstream with zero hits"
    );
}

// Compare: mode mutex + single-sided/unsupported windows rejected.
#[tokio::test]
async fn r15_compare_modes_honest() {
    let (h, _t) = setup_with(|_, _, _, _| err(StatusCode::NOT_FOUND)).await;
    let before = h.hits.load(Ordering::SeqCst);
    // Multiple modes → rejected.
    let both = tool_call(
        &h.client,
        &h.root,
        "beacon_compare",
        json!({"nodeA": "123e4567-e89b-42d3-a456-426614174000", "nodeB": "223e4567-e89b-42d3-a456-426614174001",
            "iataA": "ARN", "iataB": "GOT"}),
    )
    .await;
    assert_eq!(both["result"].get("isError"), Some(&json!(true)), "{both}");
    // Node mode with since/until → rejected (uses range).
    let win = tool_call(
        &h.client,
        &h.root,
        "beacon_compare",
        json!({"nodeA": "123e4567-e89b-42d3-a456-426614174000", "nodeB": "223e4567-e89b-42d3-a456-426614174001",
            "since": "2026-10-01T00:00:00Z", "until": "2026-10-02T00:00:00Z"}),
    )
    .await;
    assert_eq!(win["result"].get("isError"), Some(&json!(true)), "{win}");
    // Single-sided observer window → rejected.
    let single = tool_call(
        &h.client,
        &h.root,
        "beacon_compare",
        json!({"observerA": "623e4567-e89b-42d3-a456-426614174005", "observerB": "723e4567-e89b-42d3-a456-426614174006",
            "since": "2026-10-01T00:00:00Z"}),
    )
    .await;
    assert_eq!(
        single["result"].get("isError"),
        Some(&json!(true)),
        "{single}"
    );
    assert_eq!(
        h.hits.load(Ordering::SeqCst),
        before,
        "mode/window rejections pre-upstream"
    );
}

// Messages: two consecutive pages distinct via continuation; upstream cursor observed.
#[tokio::test]
async fn r15_messages_two_pages_distinct() {
    let (h, _t) = setup_with(|path, query, _, _| {
        if path == "/api/v1/messages" {
            if query.contains("cursor=5") {
                return ok(json!({"items": [{"id": 3}], "hasMore": false}));
            }
            return ok(json!({"items": [{"id": 1}, {"id": 2}], "hasMore": true, "nextCursor": 5}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let page1 = tool_call(&h.client, &h.root, "beacon_messages", json!({"limit": 2})).await;
    assert_eq!(
        page1["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{page1}"
    );
    let token = page1["result"]["structuredContent"]["data"]["continuation"]
        .as_str()
        .expect("page 1 must mint continuation")
        .to_owned();
    assert!(
        h.queries
            .lock()
            .unwrap()
            .iter()
            .any(|q| q.contains("/api/v1/messages?") && !q.contains("cursor")),
        "{:?}",
        h.queries.lock().unwrap()
    );
    let page2 = tool_call(
        &h.client,
        &h.root,
        "beacon_messages",
        json!({"limit": 2, "continuation": token}),
    )
    .await;
    assert_eq!(
        page2["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{page2}"
    );
    let t2 = serde_json::to_string(&page2["result"]["structuredContent"]["data"]).unwrap();
    assert!(t2.contains("\"id\":3"), "{page2}");
    assert!(
        h.queries
            .lock()
            .unwrap()
            .iter()
            .any(|q| q.contains("cursor=5")),
        "{:?}",
        h.queries.lock().unwrap()
    );
}

// History series + observer comparison: explicit windows reach upstream verbatim.
#[tokio::test]
async fn r15_windows_reach_upstream_verbatim() {
    let (h, _t) = setup_with(|path, _query, _, _| {
        if path == "/api/v1/stats/series" {
            return ok(json!({"items": [], "hasMore": false}));
        }
        if path == "/api/v1/stats/observer-comparison" {
            return ok(json!({"a": 1}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let since = "2026-10-01T00:00:00Z";
    let until = "2026-10-02T00:00:00Z";
    let s = tool_call(
        &h.client,
        &h.root,
        "beacon_history",
        json!({"source": "series", "since": since, "until": until, "iatas": ["ARN"]}),
    )
    .await;
    assert_eq!(
        s["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{s}"
    );
    assert!(
        h.queries
            .lock()
            .unwrap()
            .iter()
            .any(|q| q.contains("/api/v1/stats/series?")
                && q.contains("since=")
                && q.contains("until=")),
        "{:?}",
        h.queries.lock().unwrap()
    );
    let obs_a = "623e4567-e89b-42d3-a456-426614174005";
    let obs_b = "723e4567-e89b-42d3-a456-426614174006";
    let c = tool_call(
        &h.client,
        &h.root,
        "beacon_compare",
        json!({"observerA": obs_a, "observerB": obs_b, "since": since, "until": until}),
    )
    .await;
    assert_eq!(
        c["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{c}"
    );
    assert!(
        h.queries
            .lock()
            .unwrap()
            .iter()
            .any(|q| q.contains("/api/v1/stats/observer-comparison?")
                && q.contains("since=")
                && q.contains("until=")),
        "{:?}",
        h.queries.lock().unwrap()
    );
}

#[tokio::test]
async fn next_call_replays_exact_filters_without_client_reconstruction() {
    let (h, _t) = setup_with(|path, query, _, _| {
        if path != "/api/v1/messages" || !query.contains("iatas=JKG") {
            return err(StatusCode::BAD_REQUEST);
        }
        if query.contains("cursor=5") {
            return ok(json!({"items": [{"id": 3}], "hasMore": false}));
        }
        ok(json!({"items": [{"id": 1}, {"id": 2}], "hasMore": true, "nextCursor": 5}))
    })
    .await;
    let page = tool_call(
        &h.client,
        &h.root,
        "beacon_messages",
        json!({"iata": "JKG", "limit": 2, "detail": "summary"}),
    )
    .await;
    let content = &page["result"]["structuredContent"];
    let next = &content["nextCalls"][0];
    assert_eq!(next["tool"], "beacon_messages");
    assert_eq!(next["arguments"]["iata"], "JKG");
    assert_eq!(next["arguments"]["limit"], 2);
    assert_eq!(next["arguments"]["detail"], "summary");
    assert_eq!(
        next["arguments"]["continuation"],
        content["data"]["continuation"]
    );
    let second = tool_call(
        &h.client,
        &h.root,
        next["tool"].as_str().unwrap(),
        next["arguments"].clone(),
    )
    .await;
    let second = &second["result"]["structuredContent"];
    assert_eq!(second["data"]["items"], json!([{"id": 3}]));
    assert!(second.get("nextCalls").is_none());
}

#[tokio::test]
async fn presentation_detail_does_not_change_pagination_identity() {
    let (h, _t) = setup_with(|path, query, _, _| {
        if path != "/api/v1/messages" || !query.contains("iatas=JKG") {
            return err(StatusCode::BAD_REQUEST);
        }
        if query.contains("cursor=5") {
            return ok(json!({"items": [{"id": 3}], "hasMore": false}));
        }
        ok(json!({"items": [{"id": 1}, {"id": 2}], "hasMore": true, "nextCursor": 5}))
    })
    .await;
    let page = tool_call(
        &h.client,
        &h.root,
        "beacon_messages",
        json!({"iata": "JKG", "limit": 2, "detail": "summary"}),
    )
    .await;
    let token = page["result"]["structuredContent"]["data"]["continuation"]
        .as_str()
        .unwrap();
    let decoded = beacon_api::continuation::decode(token, "message.search").unwrap();
    assert!(decoded.filters.get("detail").is_none());
    // Old v1 tokens bound the presentation tier. They must also replay.
    let old = beacon_api::continuation::encode(
        "message.search",
        Some("5"),
        None,
        None,
        &json!({"iata": "JKG", "limit": 2, "detail": "summary"}),
        None,
        None,
        None,
        None,
    )
    .unwrap();
    for token in [token, old.as_str()] {
        let next = tool_call(
            &h.client,
            &h.root,
            "beacon_messages",
            json!({"iata": "JKG", "limit": 2, "detail": "full", "continuation": token}),
        )
        .await;
        assert_eq!(
            next["result"]["structuredContent"]["data"]["items"],
            json!([{"id": 3}])
        );
        let before = h.hits.load(Ordering::SeqCst);
        let bad = tool_call(
            &h.client,
            &h.root,
            "beacon_messages",
            json!({"iata": "ARN", "limit": 2, "detail": "full", "continuation": token}),
        )
        .await;
        assert_eq!(bad["result"]["isError"], true, "{bad}");
        assert_eq!(h.hits.load(Ordering::SeqCst), before);
    }
}
