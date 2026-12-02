//! R05 real resolver, role-aware status and polling.
//! Refs #124 #125 #127; findings F02 F05. Strict offline mocks, public MCP wire.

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

const NODE_OK: &str = "123e4567-e89b-42d3-a456-426614174000";
const NODE_AB6B: &str = "223e4567-e89b-42d3-a456-426614174001";
const OBS: &str = "623e4567-e89b-42d3-a456-426614174005";
const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";
const E500: &str = "323e4567-e89b-42d3-a456-426614174002";
const NAME: &str = "SE-JKG-UGORptr-AB6B";

fn node_obj(id: &str, name: &str) -> Value {
    json!({"id": id, "name": name, "publicKey": "ab".repeat(32), "nodeTypeName": "repeater",
        "iatas": [{"iata": "JKG", "lastHeard": 1793121731000u64}],
        "knownNeighborCount": 2, "lastSeen": 1793121731000u64})
}

async fn tool_call(client: &reqwest::Client, root: &str, tool: &str, args: Value) -> Value {
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": args, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "r05", "version": "1"},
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
    #[allow(dead_code)]
    queries: Arc<std::sync::Mutex<Vec<String>>>,
}

async fn setup() -> (Harness, Vec<tokio::task::JoinHandle<()>>) {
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
                let err = |status: StatusCode| Response::builder().status(status).body(Body::from(r#"{"error":{"code":"x"}}"#)).unwrap();
                if path == "/api/v1/info" {
                    return ok(r#"{"serverVersion":"2.3.0"}"#.to_owned());
                }
                if path == "/api/v1/nodes" {
                    if query.contains("pubkey=") && !query.contains(&"ab".repeat(32)) {
                        return ok(r#"{"items":[],"hasMore":false}"#.to_owned());
                    }
                    if query.contains("SE-JKG-UGORptr-AB6B") || query.contains("Kalle") {
                        // Exact-name search hits; observer search empty.
                        return ok(json!({"items": [node_obj(NODE_AB6B, NAME)], "hasMore": false}).to_string());
                    }
                    if query.contains("NoSuch") {
                        return ok(r#"{"items":[],"hasMore":false}"#.to_owned());
                    }
                    if query.contains("Collision") {
                        return ok(json!({"items": [node_obj(NODE_OK, "Collision"), node_obj(NODE_AB6B, "Collision")], "hasMore": false}).to_string());
                    }
                    return ok(json!({"items": [node_obj(NODE_OK, "Kalle")], "hasMore": false}).to_string());
                }
                if path == "/api/v1/observers" {
                    return ok(r#"{"items":[],"hasMore":false}"#.to_owned());
                }
                if path == format!("/api/v1/nodes/{E500}") || path.starts_with(&format!("/api/v1/nodes/{E500}/")) {
                    return err(StatusCode::INTERNAL_SERVER_ERROR);
                }
                if path == format!("/api/v1/nodes/{UNKNOWN}") || path == format!("/api/v1/observers/{UNKNOWN}") {
                    return err(StatusCode::NOT_FOUND);
                }
                if path == format!("/api/v1/nodes/{NODE_OK}") {
                    let mut node = node_obj(NODE_OK, "Kalle");
                    node["knownNeighborCount"] = json!(3);
                    node["neighbors"] = json!([
                        {"id": NODE_AB6B, "snr": 1, "publicKey": "ab".repeat(32)},
                        {"id": OBS, "snr": 2, "publicKey": "cd".repeat(32)},
                        {"id": E500, "snr": 3, "publicKey": "ef".repeat(32)}
                    ]);
                    return ok(node.to_string());
                }
                if path == format!("/api/v1/nodes/{NODE_AB6B}") {
                    return ok(node_obj(NODE_AB6B, NAME).to_string());
                }
                if path == format!("/api/v1/observers/{OBS}") {
                    return ok(json!({"id": OBS, "status": "online"}).to_string());
                }
                if path == format!("/api/v1/nodes/{OBS}") {
                    return err(StatusCode::NOT_FOUND);
                }
                if path == format!("/api/v1/observers/{NODE_OK}") {
                    return err(StatusCode::NOT_FOUND);
                }
                if path.ends_with("/poller") {
                    return ok(json!({"nodeId": NODE_AB6B, "claim": null, "targets": ["Fagerslatt"], "slots": {"used": 1, "total": 4}, "standbys": []}).to_string());
                }
                if path.ends_with("/polling") {
                    return ok(json!({"poller": NODE_AB6B, "polled": {"batteryMv": 4100}, "latestReadingAt": 1793121731000u64}).to_string());
                }
                if path.ends_with("/telemetry") {
                    return ok(json!({"points": [{"batteryMv": 4100, "uptimeSecs": 9999}], "interval": "1h"}).to_string());
                }
                if path.ends_with("/activity") {
                    return ok(json!({"points": [{"t": 1}], "range": "24h"}).to_string());
                }
                if path.ends_with("/neighbors") {
                    return ok(json!([]).to_string());
                }
                if path == "/api/v1/observers/directory" {
                    return ok(json!({"items": [], "hasMore": false}).to_string());
                }
                if path == "/api/v1/stats/series" {
                    return ok(json!({"buckets": []}).to_string());
                }
                ok(r#"{"ok":true}"#.to_owned())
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
        Harness {
            client: reqwest::Client::new(),
            root,
            hits,
            queries,
        },
        vec![backend, front],
    )
}

fn is_error(body: &Value) -> bool {
    body["result"].get("isError") == Some(&json!(true)) || body.get("error").is_some()
}

#[tokio::test]
async fn r05_named_status_one_call() {
    // The motivating use case: exact human name resolves and returns verified
    // node + poller claim/targets + trusted reading + telemetry in one MCP call.
    let (h, _t) = setup().await;
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_node_status",
        json!({"name": NAME, "detail": "standard"}),
    )
    .await;
    let sc = &body["result"]["structuredContent"];
    assert_eq!(sc["status"], json!("Complete"), "{body}");
    assert_eq!(sc["subject"]["id"], json!(NODE_AB6B), "{body}");
    assert!(
        sc["data"].get("node.poller").is_some(),
        "poller claim/targets/slots required: {body}"
    );
    assert!(sc["data"].get("node.polling").is_some(), "{body}");
    assert!(sc["data"].get("node.telemetry").is_some(), "{body}");
    assert!(
        sc["evidence"]
            .as_array()
            .map(|e| !e.is_empty())
            .unwrap_or(false),
        "{body}"
    );
    let text = body["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(
        text.contains("4100") || serde_json::to_string(sc).unwrap().contains("4100"),
        "{body}"
    );
}

#[tokio::test]
async fn r05_uuid_verified_no_ghost() {
    let (h, _t) = setup().await;
    // Well-formed but unknown UUID -> NotFound, never resolved:true.
    let body = tool_call(&h.client, &h.root, "beacon_search", json!({"id": UNKNOWN})).await;
    assert_eq!(
        body["result"]["structuredContent"]["status"],
        json!("NotFound"),
        "{body}"
    );
    // Cross-type: observer UUID into node status -> INVALID_ARGUMENT.
    let body2 = tool_call(&h.client, &h.root, "beacon_node_status", json!({"id": OBS})).await;
    assert!(is_error(&body2), "{body2}");
    // Cross-type: node UUID into observer status -> INVALID_ARGUMENT.
    let body3 = tool_call(
        &h.client,
        &h.root,
        "beacon_observer_status",
        json!({"id": NODE_OK}),
    )
    .await;
    assert!(is_error(&body3), "{body3}");
    // Name collision -> AmbiguousEntity with bounded candidates.
    let body4 = tool_call(
        &h.client,
        &h.root,
        "beacon_search",
        json!({"name": "Collision"}),
    )
    .await;
    assert_eq!(
        body4["result"]["structuredContent"]["status"],
        json!("AmbiguousEntity"),
        "{body4}"
    );
    // No exact match -> NotFound.
    let body5 = tool_call(
        &h.client,
        &h.root,
        "beacon_search",
        json!({"name": "NoSuch"}),
    )
    .await;
    assert_eq!(
        body5["result"]["structuredContent"]["status"],
        json!("NotFound"),
        "{body5}"
    );
}

#[tokio::test]
async fn r05_poller_targets_and_fault_mapping() {
    let (h, _t) = setup().await;
    // Poller targets/slots/claim/standbys reachable via primary polling tool.
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_polling",
        json!({"id": NODE_AB6B}),
    )
    .await;
    let sc = &body["result"]["structuredContent"];
    assert_eq!(sc["status"], json!("Complete"), "{body}");
    assert!(sc["data"].get("node.poller").is_some(), "{body}");
    assert!(
        serde_json::to_string(&sc["data"])
            .unwrap()
            .contains("Fagerslatt"),
        "{body}"
    );
    // 500 is Unavailable, never NotFound.
    let bad = tool_call(&h.client, &h.root, "beacon_polling", json!({"id": E500})).await;
    assert_eq!(
        bad["result"]["structuredContent"]["status"],
        json!("Unavailable"),
        "{bad}"
    );
}

#[tokio::test]
async fn r05_detail_levels_differ_observably() {
    let (h, _t) = setup().await;
    h.hits.store(0, Ordering::SeqCst);
    let summary = tool_call(
        &h.client,
        &h.root,
        "beacon_node_status",
        json!({"id": NODE_OK, "detail": "summary"}),
    )
    .await;
    let s_hits = h.hits.load(Ordering::SeqCst);
    h.hits.store(0, Ordering::SeqCst);
    let full = tool_call(
        &h.client,
        &h.root,
        "beacon_node_status",
        json!({"id": NODE_OK, "detail": "full"}),
    )
    .await;
    let f_hits = h.hits.load(Ordering::SeqCst);
    assert_eq!(
        summary["result"]["structuredContent"]["status"],
        json!("Complete")
    );
    assert_eq!(
        full["result"]["structuredContent"]["status"],
        json!("Complete")
    );
    assert!(
        f_hits > s_hits,
        "full must read more companions than summary ({f_hits} vs {s_hits})"
    );
    assert!(
        full["result"]["structuredContent"]["data"]
            .get("node.poller")
            .is_some(),
        "{full}"
    );
}

#[tokio::test]
async fn r05_observer_role_and_history_sources() {
    let (h, _t) = setup().await;
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_observer_status",
        json!({"id": OBS}),
    )
    .await;
    let sc = &body["result"]["structuredContent"];
    assert_eq!(sc["status"], json!("Complete"), "{body}");
    assert!(sc["data"].get("observer.activity").is_some(), "{body}");
    // Observer telemetry source wired (was Unsupported stub in R04).
    let hist = tool_call(
        &h.client,
        &h.root,
        "beacon_history",
        json!({"id": OBS, "source": "observerTelemetry", "range": "24h"}),
    )
    .await;
    assert_eq!(
        hist["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{hist}"
    );
    // Node activity wired.
    let act = tool_call(
        &h.client,
        &h.root,
        "beacon_history",
        json!({"id": NODE_OK, "source": "nodeActivity", "range": "24h"}),
    )
    .await;
    assert_eq!(
        act["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{act}"
    );
}

#[tokio::test]
async fn exact_public_key_requires_a_real_match() {
    let (h, _t) = setup().await;
    let known = tool_call(
        &h.client,
        &h.root,
        "beacon_search",
        json!({"pubkey":"ab".repeat(32)}),
    )
    .await;
    let sc = &known["result"]["structuredContent"];
    assert_eq!(sc["status"], "Complete", "{known}");
    assert_eq!(sc["data"]["resolved"], true, "{known}");
    let missing = tool_call(
        &h.client,
        &h.root,
        "beacon_search",
        json!({"pubkey":"cd".repeat(32)}),
    )
    .await;
    assert_eq!(
        missing["result"]["structuredContent"]["status"], "NotFound",
        "{missing}"
    );
}

#[tokio::test]
async fn embedded_neighbor_limit_applies_to_every_projection() {
    let (h, _t) = setup().await;
    for detail in ["summary", "standard", "full"] {
        for compact in [false, true] {
            for limit in [1, 2, 5] {
                let body = tool_call(
                    &h.client,
                    &h.root,
                    "beacon_node_status",
                    json!({"id": NODE_OK, "detail": detail, "compact": compact,
                           "neighborLimit": limit}),
                )
                .await;
                let data = &body["result"]["structuredContent"]["data"];
                let items = data["node"]["neighbors"].as_array().unwrap();
                assert_eq!(items.len(), limit.min(3));
                assert_eq!(data["node"]["knownNeighborCount"], 3);
                assert_eq!(
                    data["embeddedNeighborProjection"],
                    json!({
                        "requestedLimit": limit,
                        "availableInNodeResponse": 3,
                        "returnedCount": limit.min(3),
                        "truncated": limit < 3
                    })
                );
                assert_eq!(items[0].get("publicKey").is_none(), compact);
            }
        }
    }
}

#[tokio::test]
async fn batch_status_reuses_one_budget_and_preserves_per_target_outcomes() {
    let (h, _tasks) = setup().await;
    let result = tool_call(
        &h.client,
        &h.root,
        "beacon_node_status",
        json!({"ids": [NODE_OK, UNKNOWN], "detail": "standard"}),
    )
    .await;
    let env = &result["result"]["structuredContent"];
    assert_eq!(env["status"], "Partial", "{result}");
    assert_eq!(env["data"]["requestedCount"], 2);
    let items = env["data"]["items"].as_array().unwrap();
    assert_eq!(items[0]["subject"]["id"], NODE_OK);
    assert_eq!(items[0]["data"]["node"]["id"], NODE_OK);
    assert_eq!(items[1]["subject"]["id"], UNKNOWN);
    assert_eq!(items[1]["status"], "NotFound");
    assert!(h.hits.load(Ordering::SeqCst) <= 12);

    let before = h.hits.load(Ordering::SeqCst);
    for args in [
        json!({"ids": [NODE_OK, "invalid"]}),
        json!({"ids": [NODE_OK, NODE_OK]}),
        json!({"ids": [NODE_OK], "id": NODE_OK}),
    ] {
        let result = tool_call(&h.client, &h.root, "beacon_node_status", args).await;
        assert_eq!(result["result"]["isError"], true, "{result}");
    }
    assert_eq!(h.hits.load(Ordering::SeqCst), before);
}
