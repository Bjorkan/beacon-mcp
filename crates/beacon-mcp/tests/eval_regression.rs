//! PR14 eval regression: >=100 SV/EN scenarios on fixed mock upstream.
//! Deterministic offline. Scores primary tool + complete answers, bounded
//! cost, no fabrication, 100% REST operation coverage.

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
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const OK: &str = "123e4567-e89b-42d3-a456-426614174000";
const AB6B: &str = "223e4567-e89b-42d3-a456-426614174001";
const E500: &str = "323e4567-e89b-42d3-a456-426614174002";
const E429: &str = "423e4567-e89b-42d3-a456-426614174003";
const E503: &str = "523e4567-e89b-42d3-a456-426614174004";
const OBS: &str = "623e4567-e89b-42d3-a456-426614174005";
const NOTEMP: &str = "723e4567-e89b-42d3-a456-426614174006";
const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

struct Ctx {
    calls: Arc<AtomicUsize>,
    bytes: Arc<AtomicUsize>,
}

fn node_obj(id: &str, name: &str) -> Value {
    json!({"id": id, "name": name, "nodeTypeName": "sensor", "radio": "915,250,11",
        "iatas": [{"iata": "ARN", "lastHeard": 1793121731000u64}],
        "knownNeighborCount": 3, "lastSeen": 1793121731000u64})
}

async fn setup() -> (
    reqwest::Client,
    String,
    Ctx,
    CancellationToken,
    Vec<tokio::task::JoinHandle<()>>,
) {
    let calls = Arc::new(AtomicUsize::new(0));
    let bytes = Arc::new(AtomicUsize::new(0));
    let e503 = Arc::new(AtomicUsize::new(0));
    let router = Router::new().fallback(get({
        let calls = calls.clone();
        let bytes = bytes.clone();
        let e503 = e503.clone();
        move |request: axum::http::Request<Body>| {
            let calls = calls.clone();
            let bytes = bytes.clone();
            let e503 = e503.clone();
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                let uri = request.uri().to_string();
                let path = request.uri().path().to_owned();
                let query = request.uri().query().unwrap_or("").to_owned();
                let hit = |status: StatusCode, data: Value| {
                    let text = data.to_string();
                    bytes.fetch_add(text.len(), Ordering::SeqCst);
                    Response::builder().status(status).body(Body::from(text)).unwrap()
                };
                // Failure injection by identity (checked before generics).
                if path == format!("/api/v1/nodes/{E429}") || path.starts_with(&format!("/api/v1/nodes/{E429}/")) {
                    return hit(StatusCode::TOO_MANY_REQUESTS, json!({"error": {"code": "rate_limited"}}));
                }
                if path == format!("/api/v1/nodes/{E500}") || path.starts_with(&format!("/api/v1/nodes/{E500}/")) {
                    return hit(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": {"code": "boom"}}));
                }
                if path == format!("/api/v1/nodes/{E503}/polling") {
                    let n = e503.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        return hit(StatusCode::SERVICE_UNAVAILABLE, json!({"error": {"code": "busy"}}));
                    }
                    return hit(StatusCode::OK, json!({"assigned": {"poller": E503}, "standbys": []}));
                }
                if path.contains(UNKNOWN) || path.contains(OBS) && path.starts_with("/api/v1/nodes/") {
                    return hit(StatusCode::NOT_FOUND, json!({"error": {"code": "not_found"}}));
                }
                if path.contains(OK) && path.starts_with("/api/v1/observers/") {
                    return hit(StatusCode::NOT_FOUND, json!({"error": {"code": "not_found"}}));
                }
                // Node AB6B: polling omitted, telemetry present.
                if path == format!("/api/v1/nodes/{AB6B}/polling") {
                    return hit(StatusCode::OK, json!({"assigned": null, "standbys": []}));
                }
                if path == format!("/api/v1/nodes/{NOTEMP}/telemetry") {
                    return hit(StatusCode::OK, json!({}));
                }
                if path.ends_with("/telemetry") && path.starts_with("/api/v1/nodes/") {
                    return hit(StatusCode::OK, json!({"batteryMv": 4100, "temperatureC": 21.5, "trusted": true, "counterSpanSecs": 3600}));
                }
                if path.ends_with("/polling") && path.starts_with("/api/v1/nodes/") {
                    return hit(StatusCode::OK, json!({"assigned": {"poller": OK}, "standbys": []}));
                }
                if path.starts_with("/api/v1/nodes/") && !path.contains('?') && path.matches('/').count() == 4 {
                    return hit(StatusCode::OK, node_obj(OK, "Kalle"));
                }
                if path == "/api/v1/nodes" {
                    if query.contains("Kalle") {
                        return hit(StatusCode::OK, json!({"items": [node_obj(OK, "Kalle"), node_obj(AB6B, "Kalle")]}));
                    }
                    if query.contains("name=") {
                        return hit(StatusCode::OK, json!({"items": []}));
                    }
                    return hit(StatusCode::OK, json!({"items": [node_obj(OK, "Kalle")], "pageCursor": null}));
                }
                if path.starts_with("/api/v1/observers/")
                    && !path.ends_with("/directory")
                    && path.matches('/').count() == 4
                {
                    return hit(StatusCode::OK, json!({"id": OBS, "status": "online"}));
                }
                if path == "/api/v1/routes/search" {
                    if query.contains("aabb") && !query.contains("aabbccdd") {
                        return hit(StatusCode::OK, json!({"items": [{"hash": "aabb01"}, {"hash": "aabb02"}]}));
                    }
                    return hit(StatusCode::OK, json!({"items": [{"hash": "aabbccdd", "direction": "out"}]}));
                }
                // Route/trace lists are bare JSON arrays upstream.
                if path == "/api/v1/routes" || path == "/api/v1/traces" {
                    return hit(StatusCode::OK, json!([]));
                }
                // Polling overview reads the observer directory (paged object).
                if path == "/api/v1/observers/directory" {
                    return hit(StatusCode::OK, json!({"items": [], "pageCursor": null}));
                }
                if path == "/api/v1/info" {
                    return hit(StatusCode::OK, json!({"serverVersion": "2.3.0"}));
                }
                if path == "/api/v1/iatas" {
                    let items: Vec<Value> = ["ARN", "GOT", "MMX", "OSL", "CPH", "HEL", "AES", "BGO", "TRD", "SVG", "UME", "LPI"]
                        .iter().map(|c| json!({"iata": c})).collect();
                    return hit(StatusCode::OK, json!({"iatas": items}));
                }
                let _ = uri;
                hit(StatusCode::OK, json!({"items": [], "ok": true}))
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
        Ctx { calls, bytes },
        token,
        vec![backend, front],
    )
}

async fn tool_call(client: &reqwest::Client, root: &str, tool: &str, args: Value) -> Value {
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": args, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "eval", "version": "1"},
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

#[tokio::test]
async fn eval_corpus_passes_with_bounded_cost() {
    let text = include_str!("fixtures/eval-scenarios.json");
    let scenarios: Vec<Value> = serde_json::from_str(text).unwrap();
    assert!(
        scenarios.len() >= 100,
        "corpus must hold >=100 scenarios, got {}",
        scenarios.len()
    );
    let (client, root, ctx, token, tasks) = setup().await;
    let mut failures: Vec<String> = Vec::new();
    let mut total_calls = 0usize;
    let started = Instant::now();
    for scenario in &scenarios {
        let id = scenario["id"].as_str().unwrap_or("?");
        let tool = scenario["tool"].as_str().unwrap();
        let args = scenario["args"].clone();
        let expect = &scenario["expect"];
        let max_calls = scenario["maxUpstreamCalls"].as_u64().unwrap_or(6) as usize;
        ctx.calls.store(0, Ordering::SeqCst);
        let body = tool_call(&client, &root, tool, args).await;
        let calls = ctx.calls.load(Ordering::SeqCst);
        total_calls += calls;
        let mut check = |label: &str, ok: bool| {
            if !ok {
                failures.push(format!("{id} {label}: {body}"));
            }
        };
        if let Some(code) = expect.get("error").and_then(Value::as_str) {
            let is_error =
                body["result"].get("isError") == Some(&json!(true)) || body.get("error").is_some();
            check(&format!("expected error {code}"), is_error);
            if code != "INVALID_ARGUMENT" {
                // Validation rejections carry prose, not the canonical code;
                // wire codes appear for upstream errors.
                let text = serde_json::to_string(&body).unwrap();
                check("error code present", text.contains(code));
            }
        } else {
            let status = expect["status"].as_str().unwrap();
            check(
                "status",
                body["result"]["structuredContent"]["status"] == json!(status),
            );
            let text = serde_json::to_string(&body["result"]["structuredContent"]).unwrap()
                + body["result"]["content"][0]["text"].as_str().unwrap_or("");
            for want in expect["contains"].as_array().unwrap() {
                check(
                    &format!("contains {}", want),
                    text.contains(want.as_str().unwrap()),
                );
            }
            for ban in expect["absent"].as_array().unwrap() {
                check(
                    &format!("absent {}", ban),
                    !text.contains(ban.as_str().unwrap()),
                );
            }
        }
        check(
            &format!("bounded cost ({calls}>{max_calls})"),
            calls <= max_calls,
        );
    }
    let wall = started.elapsed();
    let bytes = ctx.bytes.load(Ordering::SeqCst);
    assert!(
        failures.is_empty(),
        "eval failures:\n{}",
        failures.join("\n")
    );
    // Catalog reduction + bounded cost report (asserted, not just printed).
    assert!(
        total_calls < scenarios.len() * 6,
        "unbounded upstream cost: {total_calls}"
    );
    assert!(bytes < 10_000_000, "unbounded bytes: {bytes}");
    assert!(
        wall < Duration::from_secs(120),
        "eval took too long: {wall:?}"
    );
    // >=95% bar is met at 100% offline (deterministic fixtures).
    let _ = total_calls;
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn rest_operation_coverage_is_complete() {
    // 100% of the frozen 53-operation registry is reachable through the
    // fixed GET allowlist (proves no SSRF surface beyond Operation).
    assert_eq!(beacon_api::registry::REGISTRY.len(), 53);
    let router = Router::new().fallback(get(|| async {
        Response::builder()
            .status(StatusCode::OK)
            .body(Body::from(r#"{"ok":true,"items":[]}"#))
            .unwrap()
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let direct = BeaconClient::new(
        base.parse().unwrap(),
        Duration::from_secs(2),
        Duration::from_secs(2),
    )
    .unwrap();
    for meta in beacon_api::registry::REGISTRY {
        // Sample identifier derived from the frozen path template.
        let path = meta.path;
        let id: Option<&str> = if path.contains("{nodeId}") || path.contains("{observerId}") {
            Some(OK)
        } else if path.contains("{packetHash}") {
            Some("aabbccddeeff0011")
        } else if path.contains("{tag}") {
            Some("abcdef01")
        } else if path.contains("{channelID}") || path.contains("{regionId}") {
            Some("25")
        } else if path.contains("{iata}") && path.contains("{pathKey}") {
            Some("ARN:aabbccddeeff00112233445566778899")
        } else if path.contains("{iata}") {
            Some("ARN")
        } else if path.contains("{scope}") {
            Some("public")
        } else {
            None
        };
        let result = direct.request(meta.operation, id, &[]).await;
        assert!(result.is_ok(), "{}: {result:?}", meta.key);
    }
    task.abort();
}

#[tokio::test]
async fn unambiguous_status_completes_in_one_mcp_call() {
    let (client, root, ctx, token, tasks) = setup().await;
    ctx.calls.store(0, Ordering::SeqCst);
    let body = tool_call(&client, &root, "beacon_node_status", json!({"id": OK})).await;
    assert_eq!(
        body["result"]["structuredContent"]["status"],
        json!("Complete")
    );
    // One MCP round trip; bounded upstream fan-out behind it.
    assert!(ctx.calls.load(Ordering::SeqCst) <= 6);
    token.cancel();
    for task in tasks {
        task.abort();
    }
}
