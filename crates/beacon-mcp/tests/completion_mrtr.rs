//! PR11: completion/complete + stateless MRTR elicitation.
use beacon_api::client::BeaconClient;
use beacon_mcp::server;
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const UUID: &str = "123e4567-e89b-42d3-a456-426614174000";
const UUID2: &str = "223e4567-e89b-42d3-a456-426614174001";

async fn setup() -> (
    reqwest::Client,
    String,
    Arc<AtomicUsize>,
    CancellationToken,
    Vec<tokio::task::JoinHandle<()>>,
) {
    let calls = Arc::new(AtomicUsize::new(0));
    let router = {
        let calls = calls.clone();
        axum::Router::new().fallback(axum::routing::get({
            let calls = calls.clone();
            move |request: axum::http::Request<axum::body::Body>| {
                let calls = calls.clone();
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    let path = request.uri().path().to_owned();
                    let query = request.uri().query().unwrap_or("").to_owned();
                    // Query-aware search fixtures for live MRTR resolution.
                    if path == "/api/v1/nodes" && query.contains("unique") {
                        let data =
                            json!({"items": [{"id": UUID, "name": "Unique"}], "hasMore": false});
                        return axum::response::Response::builder()
                            .status(axum::http::StatusCode::OK)
                            .body(axum::body::Body::from(data.to_string()))
                            .unwrap();
                    }
                    if path == "/api/v1/nodes" && query.contains("kalle") {
                        let data = json!({"items": [
                            {"id": UUID, "name": "Kalle"},
                            {"id": UUID2, "name": "Kalle"},
                        ], "hasMore": false});
                        return axum::response::Response::builder()
                            .status(axum::http::StatusCode::OK)
                            .body(axum::body::Body::from(data.to_string()))
                            .unwrap();
                    }
                    if path == "/api/v1/nodes" || path == "/api/v1/observers" {
                        let data = json!({"items": [], "hasMore": false});
                        return axum::response::Response::builder()
                            .status(axum::http::StatusCode::OK)
                            .body(axum::body::Body::from(data.to_string()))
                            .unwrap();
                    }
                    let (status, data) = match path.as_str() {
                        "/api/v1/iatas" => (
                            axum::http::StatusCode::OK,
                            json!({"iatas": [
                                {"iata": "ARN"}, {"iata": "ARL"}, {"iata": "BMA"},
                                {"iata": "GOT"}, {"iata": "MMX"}, {"iata": "OSL"},
                                {"iata": "CPH"}, {"iata": "HEL"}, {"iata": "AES"},
                                {"iata": "BGO"}, {"iata": "TRD"}, {"iata": "SVG"},
                            ]}),
                        ),
                        "/api/v1/regions" => (
                            axum::http::StatusCode::OK,
                            json!({"regions": [{"id": "1"}, {"id": "2"}]}),
                        ),
                        p if p == format!("/api/v1/nodes/{UUID}") => {
                            (axum::http::StatusCode::OK, json!({"id": UUID}))
                        }
                        _ => (
                            axum::http::StatusCode::NOT_FOUND,
                            json!({"error": {"code": "not_found"}}),
                        ),
                    };
                    axum::response::Response::builder()
                        .status(status)
                        .body(axum::body::Body::from(data.to_string()))
                        .unwrap()
                }
            }
        }))
    };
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

async fn rpc_with_meta(
    client: &reqwest::Client,
    root: &str,
    method: &str,
    params: Value,
    protocol: &str,
    capabilities: Value,
) -> Value {
    let mut payload = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    payload["params"]["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": protocol,
        "io.modelcontextprotocol/clientInfo": {"name": "t", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities": capabilities,
    });
    // SEP-2243: Mcp-Name must match the entity name (prompt name for
    // prompts/get, method otherwise).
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

fn elicitation_caps() -> Value {
    json!({"elicitation": {"form": {}}})
}

#[tokio::test]
async fn prompt_iata_completion_returns_bounded_values() {
    let (client, root, _calls, token, tasks) = setup().await;
    let body: Value = rpc_with_meta(
        &client,
        &root,
        "completion/complete",
        json!({"ref": {"type": "ref/prompt", "name": "analyze_network"}, "argument": {"name": "iata", "value": "A"}}),
        "2026-07-28",
        json!({}),
    )
    .await;
    let completion = &body["result"]["completion"];
    assert!(completion.is_object(), "{body}");
    let values = completion["values"].as_array().unwrap();
    assert!(!values.is_empty() && values.len() <= 10, "{body}");
    for value in values {
        assert!(value.as_str().unwrap().starts_with('A'), "{body}");
    }
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn truncation_sets_has_more_honestly() {
    let (client, root, _calls, token, tasks) = setup().await;
    // Empty prefix matches all 12 mocked IATAs -> capped at 10 with hasMore:true.
    let body: Value = rpc_with_meta(
        &client,
        &root,
        "completion/complete",
        json!({"ref": {"type": "ref/prompt", "name": "analyze_network"}, "argument": {"name": "iata", "value": ""}}),
        "2026-07-28",
        json!({}),
    )
    .await;
    let completion = &body["result"]["completion"];
    assert_eq!(completion["values"].as_array().unwrap().len(), 10, "{body}");
    assert_eq!(completion["hasMore"], true, "{body}");
    assert_eq!(completion["total"], 12, "{body}");
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn invalid_refs_rejected_pre_upstream() {
    let (client, root, calls, token, tasks) = setup().await;
    let before = calls.load(Ordering::SeqCst);
    // Unknown prompt.
    let body: Value = rpc_with_meta(
        &client,
        &root,
        "completion/complete",
        json!({"ref": {"type": "ref/prompt", "name": "nope"}, "argument": {"name": "id", "value": "x"}}),
        "2026-07-28",
        json!({}),
    )
    .await;
    assert!(body.get("error").is_some(), "{body}");
    // Unknown arg.
    let body: Value = rpc_with_meta(
        &client,
        &root,
        "completion/complete",
        json!({"ref": {"type": "ref/prompt", "name": "analyze_network"}, "argument": {"name": "id", "value": "x"}}),
        "2026-07-28",
        json!({}),
    )
    .await;
    assert!(body.get("error").is_some(), "{body}");
    // Arbitrary URL template.
    let body: Value = rpc_with_meta(
        &client,
        &root,
        "completion/complete",
        json!({"ref": {"type": "ref/resource", "uri": "https://example.com/x"}, "argument": {"name": "id", "value": "x"}}),
        "2026-07-28",
        json!({}),
    )
    .await;
    assert!(body.get("error").is_some(), "{body}");
    // Traversal value rejected.
    let body: Value = rpc_with_meta(
        &client,
        &root,
        "completion/complete",
        json!({"ref": {"type": "ref/prompt", "name": "analyze_network"}, "argument": {"name": "iata", "value": "../admin"}}),
        "2026-07-28",
        json!({}),
    )
    .await;
    assert!(body.get("error").is_some(), "{body}");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        before,
        "no upstream on invalid refs"
    );
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn node_id_not_enumerated_honestly() {
    let (client, root, calls, token, tasks) = setup().await;
    let before = calls.load(Ordering::SeqCst);
    let body: Value = rpc_with_meta(
        &client,
        &root,
        "completion/complete",
        json!({"ref": {"type": "ref/prompt", "name": "diagnose_node"}, "argument": {"name": "id", "value": "123e"}}),
        "2026-07-28",
        json!({}),
    )
    .await;
    let completion = &body["result"]["completion"];
    assert_eq!(completion["values"].as_array().unwrap().len(), 0, "{body}");
    assert_eq!(completion["hasMore"], false, "{body}");
    assert_eq!(calls.load(Ordering::SeqCst), before, "no unbounded scan");
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn mrtr_round_trip_stateless_with_tamper_rejection() {
    let (client, root, _calls, token, tasks) = setup().await;
    // First contact with ambiguous name on elicitation peer -> input_required.
    let first: Value = rpc_with_meta(
        &client,
        &root,
        "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "kalle"}}),
        "2026-07-28",
        elicitation_caps(),
    )
    .await;
    assert_eq!(first["result"]["resultType"], "input_required", "{first}");
    assert!(
        first["result"]["inputRequests"]["disambiguate"].is_object(),
        "{first}"
    );
    let state = first["result"]["requestState"].as_str().unwrap().to_owned();
    assert!(!state.is_empty());
    // No secrets in the elicitation schema.
    let schema_text = serde_json::to_string(&first["result"]["inputRequests"]).unwrap();
    assert!(
        !schema_text.to_ascii_lowercase().contains("secret"),
        "{schema_text}"
    );
    assert!(
        !schema_text.to_ascii_lowercase().contains("password"),
        "{schema_text}"
    );

    // Valid retry completes with the canonical UUID.
    let retry: Value = rpc_with_meta(
        &client,
        &root,
        "prompts/get",
        json!({
            "name": "diagnose_node",
            "arguments": {"id": "kalle"},
            "inputResponses": {"disambiguate": {"action": "accept", "content": {"selectedId": UUID}}},
            "requestState": state,
        }),
        "2026-07-28",
        elicitation_caps(),
    )
    .await;
    let text = retry["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap_or("");
    assert!(text.contains(UUID), "{retry}");

    // Tampered state rejected.
    let mut bad_state = state.clone();
    bad_state.push('x');
    let tampered: Value = rpc_with_meta(
        &client,
        &root,
        "prompts/get",
        json!({
            "name": "diagnose_node",
            "arguments": {"id": "kalle"},
            "inputResponses": {"disambiguate": {"action": "accept", "content": {"selectedId": UUID}}},
            "requestState": bad_state,
        }),
        "2026-07-28",
        elicitation_caps(),
    )
    .await;
    assert!(tampered.get("error").is_some(), "{tampered}");

    // Tampered selection rejected.
    let bad_id: Value = rpc_with_meta(
        &client,
        &root,
        "prompts/get",
        json!({
            "name": "diagnose_node",
            "arguments": {"id": "kalle"},
            "inputResponses": {"disambiguate": {"action": "accept", "content": {"selectedId": "not-a-uuid"}}},
            "requestState": state,
        }),
        "2026-07-28",
        elicitation_caps(),
    )
    .await;
    assert!(bad_id.get("error").is_some(), "{bad_id}");
    let _ = UUID2;
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn mrtr_retry_works_on_second_replica() {
    // Replica A issues the challenge; replica B (fresh server, same binary)
    // accepts the retry with no shared state.
    let (client_a, root_a, _c, token_a, tasks_a) = setup().await;
    let (client_b, root_b, _c2, token_b, tasks_b) = setup().await;
    let first: Value = rpc_with_meta(
        &client_a,
        &root_a,
        "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "kalle"}}),
        "2026-07-28",
        elicitation_caps(),
    )
    .await;
    let state = first["result"]["requestState"].as_str().unwrap().to_owned();
    let retry: Value = rpc_with_meta(
        &client_b,
        &root_b,
        "prompts/get",
        json!({
            "name": "diagnose_node",
            "arguments": {"id": "kalle"},
            "inputResponses": {"disambiguate": {"content": {"selectedId": UUID}}},
            "requestState": state,
        }),
        "2026-07-28",
        elicitation_caps(),
    )
    .await;
    let text = retry["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap_or("");
    assert!(text.contains(UUID), "{retry}");
    token_a.cancel();
    token_b.cancel();
    for task in tasks_a.into_iter().chain(tasks_b) {
        task.abort();
    }
}

#[tokio::test]
async fn legacy_fallback_resolves_via_ordinary_calls() {
    let (client, root, _calls, token, tasks) = setup().await;
    // No elicitation capability -> ordinary Complete with retry instructions.
    let body: Value = rpc_with_meta(
        &client,
        &root,
        "prompts/get",
        json!({"name": "diagnose_node", "arguments": {"id": "kalle"}}),
        "2026-07-28",
        json!({}),
    )
    .await;
    assert!(
        body["result"]["messages"].is_object() || body["result"]["messages"].is_array(),
        "{body}"
    );
    let text = body["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap_or("");
    assert!(text.contains("Ambiguous"), "{body}");
    assert!(text.contains("beacon_search"), "{body}");
    // Same task completes via ordinary tool call with canonical ID.
    let mut payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "beacon_search", "arguments": {"id": UUID}}});
    payload["params"]["_meta"] = json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "t", "version": "1"}, "io.modelcontextprotocol/clientCapabilities": {}});
    let tool: Value = client
        .post(&root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "tools/call")
        .header("Mcp-Name", "beacon_search")
        .json(&payload)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(tool["result"].is_object(), "{tool}");
    token.cancel();
    for task in tasks {
        task.abort();
    }
}
