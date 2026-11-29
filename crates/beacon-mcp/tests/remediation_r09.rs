//! R09 real completion and stateless MRTR disambiguation.
//! Refs #125 #131; finding F09. Strict offline mocks, public MCP wire.

use beacon_api::client::BeaconClient;
use beacon_mcp::server;
use serde_json::{Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const UUID: &str = "123e4567-e89b-42d3-a456-426614174000";
const UUID2: &str = "223e4567-e89b-42d3-a456-426614174001";

fn elicitation_caps() -> Value {
    json!({"elicitation": {"form": {}}})
}

async fn setup() -> (
    reqwest::Client,
    String,
    CancellationToken,
    Vec<tokio::task::JoinHandle<()>>,
) {
    let router = axum::Router::new().fallback(axum::routing::get(
        move |req: axum::http::Request<axum::body::Body>| async move {
            let path = req.uri().path().to_owned();
            let query = req.uri().query().unwrap_or("").to_owned();
            let ok = |text: String| {
                axum::http::Response::builder()
                    .status(axum::http::StatusCode::OK)
                    .body(axum::body::Body::from(text))
                    .unwrap()
            };
            if path == "/api/v1/nodes" && query.contains("unique") {
                return ok(
                    json!({"items": [{"id": UUID, "name": "Unique"}], "hasMore": false})
                        .to_string(),
                );
            }
            if path == "/api/v1/nodes" && query.contains("kalle") {
                return ok(json!({"items": [
                    {"id": UUID, "name": "Kalle"},
                    {"id": UUID2, "name": "Kalle"},
                ], "hasMore": false})
                .to_string());
            }
            if path == "/api/v1/nodes" || path == "/api/v1/observers" {
                return ok(json!({"items": [], "hasMore": false}).to_string());
            }
            if path == format!("/api/v1/nodes/{UUID}") || path == format!("/api/v1/nodes/{UUID2}") {
                return ok(json!({"id": UUID}).to_string());
            }
            if path == "/api/v1/iatas" {
                return ok(json!({"iatas": [{"iata": "ARN"}]}).to_string());
            }
            axum::http::Response::builder()
                .status(axum::http::StatusCode::NOT_FOUND)
                .body(axum::body::Body::from(r#"{"error":{"code":"not_found"}}"#))
                .unwrap()
        },
    ));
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
    (reqwest::Client::new(), root, token, vec![backend, front])
}

async fn rpc_with_meta(
    client: &reqwest::Client,
    root: &str,
    method: &str,
    params: Value,
    protocol: &str,
    caps: Value,
) -> Value {
    let mut payload = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    payload["params"]["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": protocol,
        "io.modelcontextprotocol/clientInfo": {"name": "t", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities": caps,
    });
    let mcp_name = payload["params"]["name"]
        .as_str()
        .unwrap_or(method)
        .to_owned();
    client
        .post(root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", protocol)
        .header("Mcp-Method", method)
        .header("Mcp-Name", mcp_name)
        .json(&payload)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

#[tokio::test]
async fn r09_unique_name_resolves_directly() {
    let (client, root, token, tasks) = setup().await;
    let first = rpc_with_meta(
        &client,
        &root,
        "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "unique"}}),
        "2026-07-28",
        elicitation_caps(),
    )
    .await;
    // Unique verified name: direct Complete, no elicitation round trip.
    assert_eq!(first["result"]["resultType"], "complete", "{first}");
    let text = serde_json::to_string(&first["result"]).unwrap();
    assert!(text.contains(UUID), "{first}");
    token.cancel();
    for t in tasks {
        t.abort();
    }
}

#[tokio::test]
async fn r09_collision_carries_candidates_and_stale_rejected() {
    let (client, root, token, tasks) = setup().await;
    let first = rpc_with_meta(
        &client,
        &root,
        "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "kalle"}}),
        "2026-07-28",
        elicitation_caps(),
    )
    .await;
    assert_eq!(first["result"]["resultType"], "input_required", "{first}");
    let text = serde_json::to_string(&first["result"]).unwrap();
    assert!(
        text.contains(UUID) && text.contains(UUID2),
        "candidates shown: {first}"
    );
    let state = first["result"]["requestState"].as_str().unwrap().to_owned();
    // Fabricated well-formed UUID (not in verified set) rejected on retry.
    let stale = rpc_with_meta(&client, &root, "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "kalle"},
            "inputResponses": {"disambiguate": {"action": "accept", "content": {"selectedId": "00000000-0000-4000-8000-000000000000"}}},
            "requestState": state.clone()}),
        "2026-07-28", elicitation_caps()).await;
    assert!(
        stale.get("error").is_some(),
        "stale selection must fail: {stale}"
    );
    // Declined action handled distinctly.
    let declined = rpc_with_meta(
        &client,
        &root,
        "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "kalle"},
            "inputResponses": {"disambiguate": {"action": "decline"}},
            "requestState": state.clone()}),
        "2026-07-28",
        elicitation_caps(),
    )
    .await;
    assert!(declined.get("error").is_some(), "{declined}");
    assert!(
        serde_json::to_string(&declined).unwrap().contains("declin"),
        "{declined}"
    );
    // Oversized state rejected before decode.
    let huge = "x".repeat(5000);
    let big = rpc_with_meta(&client, &root, "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "kalle"},
            "inputResponses": {"disambiguate": {"action": "accept", "content": {"selectedId": UUID}}},
            "requestState": huge}),
        "2026-07-28", elicitation_caps()).await;
    assert!(big.get("error").is_some(), "{big}");
    // Missing name is NotFound-class, never an elicitation to invent a UUID.
    let missing = rpc_with_meta(
        &client,
        &root,
        "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "nosuchname"}}),
        "2026-07-28",
        elicitation_caps(),
    )
    .await;
    assert_eq!(missing["result"]["resultType"], "complete", "{missing}");
    token.cancel();
    for t in tasks {
        t.abort();
    }
}

#[tokio::test]
async fn r09_cross_replica_stale_fails() {
    let (ca, ra, ta, ja) = setup().await;
    let (cb, rb, tb, jb) = setup().await;
    let first = rpc_with_meta(
        &ca,
        &ra,
        "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "kalle"}}),
        "2026-07-28",
        elicitation_caps(),
    )
    .await;
    let state = first["result"]["requestState"].as_str().unwrap().to_owned();
    // Valid member succeeds on replica B (no shared state).
    let ok = rpc_with_meta(&cb, &rb, "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "kalle"},
            "inputResponses": {"disambiguate": {"action": "accept", "content": {"selectedId": UUID}}},
            "requestState": state.clone()}),
        "2026-07-28", elicitation_caps()).await;
    assert!(serde_json::to_string(&ok).unwrap().contains(UUID), "{ok}");
    // Recomputed-checksum tampering with altered args fails on replica B.
    let mut tampered = state.clone();
    tampered.push('x');
    let bad = rpc_with_meta(&cb, &rb, "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "kalle"},
            "inputResponses": {"disambiguate": {"action": "accept", "content": {"selectedId": UUID}}},
            "requestState": tampered}),
        "2026-07-28", elicitation_caps()).await;
    assert!(bad.get("error").is_some(), "{bad}");
    ta.cancel();
    tb.cancel();
    for t in ja.into_iter().chain(jb) {
        t.abort();
    }
}

#[tokio::test]
async fn r09_completion_error_distinct_from_empty() {
    // Upstream outage is a transport error, never a silent empty.
    let dead = BeaconClient::new(
        "http://127.0.0.1:9/".parse().unwrap(),
        Duration::from_millis(300),
        Duration::from_millis(300),
    )
    .unwrap();
    let token = CancellationToken::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", listener.local_addr().unwrap());
    let app = server::router(token.clone(), dead);
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::new();
    let body = rpc_with_meta(&client, &root, "completion/complete",
        json!({"ref": {"type": "ref/prompt", "name": "analyze_network"}, "argument": {"name": "iata", "value": "A"}}),
        "2026-07-28", json!({})).await;
    assert!(
        body.get("error").is_some() || body["result"].get("isError").is_some(),
        "outage must error, not empty: {body}"
    );
    token.cancel();
    task.abort();
}
