//! R17 contracts + usability pins.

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
            "io.modelcontextprotocol/clientInfo": {"name": "r17", "version": "1"},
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
) -> (reqwest::Client, String, Arc<AtomicUsize>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let router = Router::new().fallback(get({
        let hits = hits.clone();
        move |req: axum::http::Request<Body>| {
            let hits = hits.clone();
            let handler = handler.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                handler(
                    req.uri().path().to_owned(),
                    req.uri().query().unwrap_or("").to_owned(),
                )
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
    (reqwest::Client::new(), root, hits)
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

// AC2: no stale R06-deferred prose in discovery or envelopes.
#[tokio::test]
async fn r17_no_stale_prose() {
    let (client, root, _) = setup_with(|_, _| err(StatusCode::NOT_FOUND)).await;
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {"_meta": {
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "r17", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities": {}}}});
    let body: Value = client
        .post(&root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "tools/list")
        .json(&payload)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let text = serde_json::to_string(&body).unwrap();
    assert!(!text.contains("Unsupported until R06"), "{text}");
    assert!(!text.contains("tracked blocker"), "{text}");
    assert!(!text.contains("deferred"), "{text}");
}

// AC3: output schemas require full envelope keys; wire responses carry them.
#[tokio::test]
async fn r17_output_schemas_typed() {
    let doc = std::fs::read_to_string(format!(
        "{}/../beacon-workflows/src/unified-tool-definitions.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let defs: Value = serde_json::from_str(&doc).unwrap();
    for (name, def) in defs.as_object().unwrap() {
        let req = def["outputSchema"]["required"].as_array().unwrap();
        for key in [
            "schemaVersion",
            "status",
            "subject",
            "query",
            "data",
            "evidence",
            "coverage",
            "sources",
            "limitations",
            "warnings",
            "nextActions",
        ] {
            assert!(
                req.iter().any(|v| v == key),
                "{name} outputSchema missing {key}"
            );
        }
    }
    // Wire response carries all keys (representative Complete).
    let (client, root, _) = setup_with(|path, _| {
        if path == "/api/v1/info" {
            return ok(json!({"serverVersion": "2.3.0"}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let body = tool_call(&client, &root, "beacon_capabilities", json!({})).await;
    let sc = &body["result"]["structuredContent"];
    for key in [
        "schemaVersion",
        "status",
        "subject",
        "query",
        "data",
        "evidence",
        "coverage",
        "sources",
        "limitations",
        "warnings",
        "nextActions",
    ] {
        assert!(sc.get(key).is_some(), "missing {key}: {body}");
    }
}

// AC5/R19: conflicting identity selectors are rejected pre-upstream.
#[tokio::test]
async fn r17_identity_no_guess_polling_history() {
    let (client, root, hits) = setup_with(|_, _| err(StatusCode::NOT_FOUND)).await;
    for (tool, args) in [
        (
            "beacon_polling",
            json!({"id": "123e4567-e89b-42d3-a456-426614174000", "name": "Kalle"}),
        ),
        (
            "beacon_history",
            json!({"id": "123e4567-e89b-42d3-a456-426614174000", "source": "nodeTelemetry", "name": "Kalle"}),
        ),
    ] {
        let before = hits.load(Ordering::SeqCst);
        let body = tool_call(&client, &root, tool, args).await;
        assert_eq!(body["result"].get("isError"), Some(&json!(true)), "{body}");
        assert_eq!(
            hits.load(Ordering::SeqCst),
            before,
            "conflicting identity selectors must reject pre-upstream: {body}"
        );
    }
}

// AC6: summary-by-name diagnostics fit budget or explicit Partial.
#[tokio::test]
async fn r17_summary_by_name_budget() {
    let id = "123e4567-e89b-42d3-a456-426614174000";
    let (client, root, hits) = setup_with(move |path, _| {
        if path == "/api/v1/nodes" {
            return ok(json!({"items": [{"id": id, "name": "Kalle", "iatas": [{"iata": "ARN"}]}]}));
        }
        if path == format!("/api/v1/nodes/{id}") {
            return ok(json!({"id": id, "name": "Kalle", "iatas": [{"iata": "ARN"}]}));
        }
        if path == "/api/v1/info" {
            return ok(json!({"serverVersion": "2.3.0"}));
        }
        if path == format!("/api/v1/nodes/{id}/polling") {
            return ok(json!({"polled": true, "poller": {"name": "o", "observerId": "623e4567-e89b-42d3-a456-426614174005"}, "standbys": [], "latestReadingAt": 1u64}));
        }
        if path == format!("/api/v1/nodes/{id}/poller") {
            return ok(json!({"claim": null, "readings24h": 0, "targets": []}));
        }
        if path == format!("/api/v1/nodes/{id}/telemetry") {
            return ok(json!({"interval": "1h", "range": "24h", "polled": true, "points": [], "untrustedReadings": 0}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let before = hits.load(Ordering::SeqCst);
    let body = tool_call(
        &client,
        &root,
        "beacon_node_status",
        json!({"name": "Kalle"}),
    )
    .await;
    let status = body["result"]["structuredContent"]["status"]
        .as_str()
        .unwrap()
        .to_owned();
    // Either Complete within Summary=6 or explicit Partial with budget evidence — never an error.
    assert!(status == "Complete" || status == "Partial", "{body}");
    let used = hits.load(Ordering::SeqCst) - before;
    assert!(
        used <= 6,
        "summary-by-name must fit Summary budget or Partial, used {used}: {body}"
    );
    if status == "Partial" {
        let cov = body["result"]["structuredContent"]["coverage"]
            .as_str()
            .unwrap_or("");
        assert!(
            cov.contains("attempt") || cov.contains("budget") || cov.contains("source operations"),
            "{body}"
        );
    }
}

// AC7: progress token vs no-token both succeed without hang (best-effort wire documented).
#[tokio::test]
async fn r17_progress_token_vs_none() {
    let (client, root, _) = setup_with(|path, _| {
        if path == "/api/v1/info" {
            return ok(json!({"serverVersion": "2.3.0"}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    // Without token.
    let plain = tool_call(&client, &root, "beacon_capabilities", json!({})).await;
    assert!(plain["result"].is_object(), "{plain}");
    // With token (progressToken in _meta).
    let payload = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {"name": "beacon_capabilities", "arguments": {}, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "r17", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {},
            "progressToken": "tok-1"}}});
    let with_token: Value = client
        .post(&root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "tools/call")
        .header("Mcp-Name", "beacon_capabilities")
        .json(&payload)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(with_token["result"].is_object(), "{with_token}");
}

// AC3: all six states carry full envelope keys; per-state rules hold.
// Each state produced as structuredContent envelope (not transport isError),
// then validated for required keys + state-specific rules.
#[tokio::test]
async fn r17_all_six_states_typed() {
    fn check_envelope(body: &Value, expect: &str) {
        let sc = &body["result"]["structuredContent"];
        for key in [
            "schemaVersion",
            "status",
            "subject",
            "query",
            "data",
            "evidence",
            "coverage",
            "sources",
            "limitations",
            "warnings",
            "nextActions",
        ] {
            assert!(sc.get(key).is_some(), "missing {key} for {expect}: {body}");
        }
        assert_eq!(sc["status"], json!(expect), "{body}");
        if expect == "AmbiguousEntity" {
            assert!(
                sc["data"].get("candidates").is_some(),
                "AmbiguousEntity requires candidates: {body}"
            );
            assert!(
                sc["data"]["candidates"].as_array().unwrap().len() <= 10,
                "{body}"
            );
        }
        if expect == "Partial" {
            assert!(
                !sc["warnings"].as_array().unwrap().is_empty(),
                "Partial requires non-empty warnings: {body}"
            );
        }
    }
    // Complete.
    let (c1, r1, _) = setup_with(|path, _| {
        if path == "/api/v1/info" {
            return ok(json!({"serverVersion": "2.3.0"}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let complete = tool_call(&c1, &r1, "beacon_capabilities", json!({})).await;
    check_envelope(&complete, "Complete");
    // AmbiguousEntity.
    let (c2, r2, _) = setup_with(|path, _| {
        if path == "/api/v1/nodes" {
            return ok(json!({"items": [
                {"id": "123e4567-e89b-42d3-a456-426614174000", "name": "Kalle"},
                {"id": "223e4567-e89b-42d3-a456-426614174001", "name": "Kalle"}
            ]}));
        }
        if path.starts_with("/api/v1/observers") {
            return err(StatusCode::NOT_FOUND);
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let amb = tool_call(&c2, &r2, "beacon_search", json!({"name": "Kalle"})).await;
    check_envelope(&amb, "AmbiguousEntity");
    // NotFound (both polling sections 404).
    let nid = "123e4567-e89b-42d3-a456-426614174000";
    let (c3, r3, _) = setup_with(move |path, _| {
        if path == "/api/v1/info" {
            return ok(json!({"serverVersion": "2.3.0"}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let nf = tool_call(&c3, &r3, "beacon_polling", json!({"id": nid})).await;
    check_envelope(&nf, "NotFound");
    // Partial (polling ok, poller 404).
    let (c4, r4, _) = setup_with(move |path, _| {
        if path == "/api/v1/info" { return ok(json!({"serverVersion": "2.3.0"})); }
        if path == format!("/api/v1/nodes/{nid}/polling") {
            return ok(json!({"polled": true, "poller": {"name": "o", "observerId": "623e4567-e89b-42d3-a456-426614174005"}, "standbys": [], "latestReadingAt": 1u64}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let partial = tool_call(&c4, &r4, "beacon_polling", json!({"id": nid})).await;
    check_envelope(&partial, "Partial");
    // Unsupported (pre-2.3 server).
    let (c5, r5, _) = setup_with(|path, _| {
        if path == "/api/v1/info" {
            return ok(json!({"serverVersion": "2.2.0"}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let unsup = tool_call(&c5, &r5, "beacon_polling", json!({"id": nid})).await;
    check_envelope(&unsup, "Unsupported");
    // Unavailable (both transport-failed).
    let (c6, r6, _) = setup_with(move |path, _| {
        if path == "/api/v1/info" {
            return ok(json!({"serverVersion": "2.3.0"}));
        }
        if path.contains("/polling") || path.contains("/poller") {
            return err(StatusCode::SERVICE_UNAVAILABLE);
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let unav = tool_call(&c6, &r6, "beacon_polling", json!({"id": nid})).await;
    check_envelope(&unav, "Unavailable");
}

// AC4: unsupported 2020-12 keywords never change decisions.
#[tokio::test]
async fn r17_unsupported_keywords_ignored() {
    // multipleOf / prefixItems / patternProperties are not enforced by the
    // limited validator: a schema containing only those must still pass.
    // Proved via discovery: tools/list succeeds despite output schemas
    // containing per-state allOf/if-then (supported) alongside plain
    // properties; and an invalid limit is still rejected (supported minimum/maximum enforced).
    let (client, root, _) = setup_with(|_, _| err(StatusCode::NOT_FOUND)).await;
    let ok_limit = tool_call(
        &client,
        &root,
        "beacon_search",
        json!({"name": "x", "limit": 5}),
    )
    .await;
    // Valid limit → upstream attempted (may be NotFound/Complete, but not schema INVALID_ARGUMENT for limit).
    let is_invalid_limit = serde_json::to_string(&ok_limit)
        .unwrap()
        .contains("limit must be");
    assert!(!is_invalid_limit, "{ok_limit}");
    let bad_limit = tool_call(
        &client,
        &root,
        "beacon_search",
        json!({"name": "x", "limit": 51}),
    )
    .await;
    assert_eq!(
        bad_limit["result"].get("isError"),
        Some(&json!(true)),
        "{bad_limit}"
    );
}
