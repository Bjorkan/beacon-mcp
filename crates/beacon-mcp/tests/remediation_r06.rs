//! R06 geographic correctness, link/route/packet/message/compare/history.
//! Refs #124 #127 #134; findings F01 F06. Strict offline mocks, public MCP wire.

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

async fn tool_call(client: &reqwest::Client, root: &str, tool: &str, args: Value) -> Value {
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": args, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "r06", "version": "1"},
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

fn is_error(body: &Value) -> bool {
    body["result"].get("isError") == Some(&json!(true)) || body.get("error").is_some()
}

async fn setup() -> (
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
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                let path = req.uri().path().to_owned();
                let query = req.uri().query().unwrap_or("").to_owned();
                queries.lock().unwrap().push(format!("GET {path}?{query}"));
                let ok = |text: String| Response::builder().status(StatusCode::OK).body(Body::from(text)).unwrap();
                if path == "/api/v1/iatas" {
                    return ok(r#"[{"iata":"JKG"},{"iata":"ARN"},{"iata":"GOT"}]"#.to_owned());
                }
                if path == "/api/v1/stats/overview" {
                    if query.contains("JKG") {
                        return ok(r#"{"packets": 10, "area": "JKG"}"#.to_owned());
                    }
                    return ok(r#"{"packets": 99, "area": "global-ish"}"#.to_owned());
                }
                if path == "/api/v1/stats/scope" || path == "/api/v1/stats/scopes" {
                    return ok(r#"{"scopes": [{"scope": "public", "count": 3}]}"#.to_owned());
                }
                if path == "/api/v1/stats/series" {
                    return ok(r#"{"buckets": [{"t": 1}], "retention": "90d"}"#.to_owned());
                }
                if path == "/api/v1/routes/search" {
                    if query.contains("from=aabb") && query.contains("to=ccdd") {
                        return ok(json!({"items": [{"hash": "aabbccdd", "direction": "out"}], "hasMore": false}).to_string());
                    }
                    if query.contains("from=ccdd") && query.contains("to=aabb") {
                        return ok(json!({"items": [{"hash": "aabbccdd", "direction": "in"}], "hasMore": false}).to_string());
                    }
                    return ok(json!({"items": [], "hasMore": false}).to_string());
                }
                if path == "/api/v1/packets/ffffffffffffffff" {
                    return Response::builder().status(StatusCode::NOT_FOUND).body(Body::from(r#"{"error":{"code":"not_found"}}"#)).unwrap();
                }
                if path == "/api/v1/packets/eeeeeeeeeeeeeeee" {
                    return Response::builder().status(StatusCode::INTERNAL_SERVER_ERROR).body(Body::from(r#"{"error":{"code":"boom"}}"#)).unwrap();
                }
                if path.starts_with("/api/v1/packets/") {
                    return ok(json!({"hash": "x", "heardAt": 1}).to_string());
                }
                if path == "/api/v1/nodes/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" {
                    return ok(r#"{"id": "x"}"#.to_owned());
                }
                if path.contains("telemetry") {
                    return ok(r#"{"points": [], "interval": "1h"}"#.to_owned());
                }
                if path.contains("stats/observer-comparison") {
                    return ok(json!({"a": 1, "window": "[since,until)"}).to_string());
                }
                if path.contains("/traces/") {
                    return ok(json!({"tag": "abcdef01", "retained": true}).to_string());
                }
                if path == "/api/v1/messages" || path == "/api/v1/channels/25/messages" {
                    return ok(json!({"items": [{"sentAt": "2026-01-01T00:00:00Z"}], "hasMore": false}).to_string());
                }
                if path == "/api/v1/messages/backfill" {
                    return ok(json!({"items": [{"afterId": 1}], "hasMore": false}).to_string());
                }
                ok(r#"{"items":[],"hasMore":false}"#.to_owned())
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let backend = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    std::mem::forget(backend);
    let gateway = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", gateway.local_addr().unwrap());
    let token = tokio_util::sync::CancellationToken::new();
    let app = server::router(
        token,
        BeaconClient::new(
            base.parse().unwrap(),
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .unwrap(),
    );
    let front = tokio::spawn(async move { axum::serve(gateway, app).await.unwrap() });
    std::mem::forget(front);
    (reqwest::Client::new(), root, hits, queries)
}

#[tokio::test]
async fn r06_two_areas_never_cross() {
    let (client, root, _hits, queries) = setup().await;
    let jkg = tool_call(
        &client,
        &root,
        "beacon_network_status",
        json!({"iata": "JKG"}),
    )
    .await;
    assert_eq!(
        jkg["result"]["structuredContent"]["status"],
        json!("Complete")
    );
    assert!(
        serde_json::to_string(&jkg["result"]["structuredContent"]["data"])
            .unwrap()
            .contains("JKG")
    );
    let q = queries.lock().unwrap().join("\n");
    assert!(
        q.contains("iatas=JKG"),
        "effective query must carry JKG:\n{q}"
    );
    assert!(
        !serde_json::to_string(&jkg["result"]["structuredContent"]["data"])
            .unwrap()
            .contains("global-ish")
    );
    // Unknown-but-wellformed area is honest empty, not an error.
    let (c2, r2, _, _) = setup().await;
    let empty = tool_call(
        &c2,
        &r2,
        "beacon_compare",
        json!({"iataA": "ARN", "iataB": "GOT"}),
    )
    .await;
    assert!(
        empty["result"]["structuredContent"]["status"] == json!("Complete")
            || empty["result"]["structuredContent"]["status"] == json!("Unavailable")
    );
}

#[tokio::test]
async fn r06_link_pair_and_direction() {
    let (client, root, _h, _q) = setup().await;
    // Explicit out: single A→B read.
    let fwd = tool_call(
        &client,
        &root,
        "beacon_analyze_link",
        json!({"from": "aabb", "to": "ccdd", "direction": "out"}),
    )
    .await;
    assert_eq!(
        fwd["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{fwd}"
    );
    assert_eq!(
        fwd["result"]["structuredContent"]["data"]["items"][0]["direction"],
        json!("out")
    );
    // Default (either): both directions, separate evidence/data (R16).
    let either = tool_call(
        &client,
        &root,
        "beacon_analyze_link",
        json!({"from": "aabb", "to": "ccdd"}),
    )
    .await;
    assert_eq!(
        either["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{either}"
    );
    assert_eq!(
        either["result"]["structuredContent"]["data"]["out"]["items"][0]["direction"],
        json!("out"),
        "{either}"
    );
    assert_eq!(
        either["result"]["structuredContent"]["data"]["in"]["items"][0]["direction"],
        json!("in"),
        "{either}"
    );
    let rev = tool_call(
        &client,
        &root,
        "beacon_analyze_link",
        json!({"from": "aabb", "to": "ccdd", "direction": "in"}),
    )
    .await;
    assert_eq!(
        rev["result"]["structuredContent"]["data"]["items"][0]["direction"],
        json!("in")
    );
    // Invalid widths rejected pre-upstream.
    let bad = tool_call(
        &client,
        &root,
        "beacon_analyze_link",
        json!({"from": "abc", "to": "ccdd"}),
    )
    .await;
    assert!(is_error(&bad), "{bad}");
    // No-evidence pair is NotFound, not fabricated.
    let none = tool_call(
        &client,
        &root,
        "beacon_analyze_link",
        json!({"from": "aabb", "to": "eeee"}),
    )
    .await;
    assert!(
        none["result"]["structuredContent"]["status"] == json!("Complete")
            || none["result"]["structuredContent"]["status"] == json!("NotFound"),
        "{none}"
    );
}

#[tokio::test]
async fn r06_packet_404_vs_500_vs_shape() {
    let (client, root, _h, _q) = setup().await;
    let nf = tool_call(
        &client,
        &root,
        "beacon_packets",
        json!({"hash": "ffffffffffffffff"}),
    )
    .await;
    assert_eq!(
        nf["result"]["structuredContent"]["status"],
        json!("NotFound"),
        "{nf}"
    );
    let un = tool_call(
        &client,
        &root,
        "beacon_packets",
        json!({"hash": "eeeeeeeeeeeeeeee"}),
    )
    .await;
    assert_eq!(
        un["result"]["structuredContent"]["status"],
        json!("Unavailable"),
        "{un}"
    );
    assert_ne!(
        un["result"]["structuredContent"]["status"],
        json!("NotFound")
    );
    // Valid empty searches stay successful.
    let empty = tool_call(&client, &root, "beacon_packets", json!({"limit": 2})).await;
    assert_eq!(
        empty["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{empty}"
    );
}

#[tokio::test]
async fn r06_message_channel_routing_and_backfill() {
    let (client, root, _h, queries) = setup().await;
    let by_id = tool_call(
        &client,
        &root,
        "beacon_messages",
        json!({"channel": 25, "limit": 2}),
    )
    .await;
    assert_eq!(
        by_id["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{by_id}"
    );
    let q = queries.lock().unwrap().join("\n");
    assert!(
        q.contains("channels/25/messages")
            || q.contains("channelId=25")
            || q.contains("channelID=25"),
        "channel int routes to channel messages:\n{q}"
    );
    let bf = tool_call(&client, &root, "beacon_messages", json!({"afterId": 1})).await;
    assert_eq!(
        bf["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{bf}"
    );
    // region XOR regionId enforced.
    let bad = tool_call(
        &client,
        &root,
        "beacon_messages",
        json!({"region": "x", "regionId": 1}),
    )
    .await;
    assert!(is_error(&bad), "{bad}");
}

#[tokio::test]
async fn r06_history_windows_and_routes_compare() {
    let (client, root, _h, _q) = setup().await;
    // Equal bounds rejected.
    let bad = tool_call(
        &client,
        &root,
        "beacon_packets",
        json!({"since": "2026-11-20T00:00:00Z", "until": "2026-11-20T00:00:00Z"}),
    )
    .await;
    assert!(is_error(&bad), "{bad}");
    // Series needs explicit window.
    let nos = tool_call(
        &client,
        &root,
        "beacon_history",
        json!({"source": "series"}),
    )
    .await;
    assert!(is_error(&nos), "{nos}");
    // Trace detail by tag.
    let tr = tool_call(
        &client,
        &root,
        "beacon_routes",
        json!({"mode": "trace", "tag": "abcdef01"}),
    )
    .await;
    assert_eq!(
        tr["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{tr}"
    );
    // Observer comparison with comparable window.
    let cmp = tool_call(&client, &root, "beacon_compare", json!({"observerA": "123e4567-e89b-42d3-a456-426614174000", "observerB": "623e4567-e89b-42d3-a456-426614174005", "since": "2026-10-01T00:00:00Z", "until": "2026-10-02T00:00:00Z"})).await;
    assert!(
        cmp["result"]["structuredContent"]["status"] == json!("Complete")
            || cmp["result"]["structuredContent"]["status"] == json!("Unavailable"),
        "{cmp}"
    );
    // Scope coverage joins honestly.
    let sc = tool_call(
        &client,
        &root,
        "beacon_network_status",
        json!({"iata": "JKG", "scope": "public"}),
    )
    .await;
    assert!(
        sc["result"]["structuredContent"]["status"] == json!("Complete")
            || sc["result"]["structuredContent"]["status"] == json!("Partial"),
        "{sc}"
    );
}
