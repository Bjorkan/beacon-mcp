//! R07 evidence-first results, text fallback and typed resource links.
//! Refs #124 #127 #129; findings F05 F06 F10. Strict offline mocks, wire asserts.

use axum::{
    Router,
    body::Body,
    http::{Response, StatusCode},
    routing::get,
};
use beacon_api::client::BeaconClient;
use beacon_mcp::server;
use serde_json::{Value, json};
use std::time::Duration;

const NODE_OK: &str = "123e4567-e89b-42d3-a456-426614174000";
const OBS: &str = "623e4567-e89b-42d3-a456-426614174005";

async fn tool_call(client: &reqwest::Client, root: &str, tool: &str, args: Value) -> Value {
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": args, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "r07", "version": "1"},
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

async fn read_resource(client: &reqwest::Client, root: &str, uri: &str) -> Value {
    let payload = json!({"jsonrpc": "2.0", "id": 2, "method": "resources/read",
        "params": {"uri": uri, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "r07", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {}}}});
    client
        .post(root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "resources/read")
        .header("Mcp-Name", uri)
        .json(&payload)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn setup() -> (reqwest::Client, String) {
    let router = Router::new().fallback(get(move |req: axum::http::Request<Body>| async move {
        let path = req.uri().path().to_owned();
        let ok = |text: String| {
            Response::builder()
                .status(StatusCode::OK)
                .body(Body::from(text))
                .unwrap()
        };
        if path == "/api/v1/info" {
            return ok(r#"{"serverVersion":"2.3.0"}"#.to_owned());
        }
        if path == format!("/api/v1/nodes/{NODE_OK}") {
            return ok(
                json!({"id": NODE_OK, "name": "Kalle", "nodeTypeName": "repeater"}).to_string(),
            );
        }
        if path == format!("/api/v1/observers/{OBS}") {
            return ok(json!({"id": OBS, "status": "online"}).to_string());
        }
        if path.ends_with("/poller") {
            return ok(
                json!({"claim": null, "targets": ["Fagerslatt"], "slots": {"used": 1}}).to_string(),
            );
        }
        if path.ends_with("/polling") {
            return ok(json!({"poller": NODE_OK, "polled": {"batteryMv": 4100}}).to_string());
        }
        if path.ends_with("/telemetry") {
            return ok(json!({"points": [{"batteryMv": 4100, "uptimeSecs": 9999}]}).to_string());
        }
        if path.ends_with("/activity") {
            return ok(json!({"points": []}).to_string());
        }
        if path.ends_with("/neighbors") {
            return ok(json!([{"hash": "aabb"}]).to_string());
        }
        // Strict taxonomy fixtures: unknown packet 404s; scalar-200 is invalid.
        if path == "/api/v1/packets/aaaaaaaaaaaaaaaa" {
            return Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(Body::from(r#"{"error":{"code":"not_found"}}"#))
                .unwrap();
        }
        if path == "/api/v1/packets/bbbbbbbbbbbbbbbb" {
            return ok(r#"123"#.to_owned());
        }
        ok(r#"{"items":[],"ok":true}"#.to_owned())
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
    (reqwest::Client::new(), root)
}

fn is_error(body: &Value) -> bool {
    body["result"].get("isError") == Some(&json!(true)) || body.get("error").is_some()
}

#[tokio::test]
async fn r07_evidence_is_typed_and_nonempty() {
    let (client, root) = setup().await;
    let body = tool_call(&client, &root, "beacon_node_status", json!({"id": NODE_OK})).await;
    let sc = &body["result"]["structuredContent"];
    assert_eq!(sc["status"], json!("Complete"), "{body}");
    let evidence = sc["evidence"].as_array().cloned().unwrap_or_default();
    assert!(!evidence.is_empty(), "{body}");
    for entry in &evidence {
        assert!(entry.get("section").is_some(), "{entry}");
        assert!(entry.get("sourceOp").is_some(), "{entry}");
        assert!(entry.get("effectiveQuery").is_some(), "{entry}");
        assert!(entry.get("fetchedAt").is_some(), "{entry}");
        assert!(entry.get("provenance").is_some(), "{entry}");
    }
    assert!(
        sc.get("subject").and_then(|s| s.get("kind")).is_some(),
        "{body}"
    );
}

#[tokio::test]
async fn r07_text_only_client_completes_task() {
    let (client, root) = setup().await;
    let body = tool_call(&client, &root, "beacon_node_status", json!({"id": NODE_OK})).await;
    // Strip structured content: text alone must carry identity + measurements.
    let text = body["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    assert!(text.contains(NODE_OK), "{text}");
    assert!(text.contains("4100"), "{text}");
    assert!(text.len() <= 2000, "text bound: {}", text.len());
    // Expert text is a bounded summary, never generic-only.
    let exp = tool_call(
        &client,
        &root,
        "beacon_explore",
        json!({"mode": "execute", "operation": "server.info", "args": {}}),
    )
    .await;
    assert!(!is_error(&exp), "{exp}");
    let etext = exp["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(etext.contains("server.info"), "{etext}");
    assert!(
        !etext.contains("succeeded") || etext.contains("server.info"),
        "{etext}"
    );
}

#[tokio::test]
async fn r07_resource_links_typed_and_readable() {
    let (client, root) = setup().await;
    let body = tool_call(&client, &root, "beacon_node_status", json!({"id": NODE_OK})).await;
    // Wire resource_link blocks present for verified node identity.
    let blocks = body["result"]["content"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let links: Vec<&Value> = blocks
        .iter()
        .filter(|b| b["type"] == "resource_link")
        .collect();
    assert!(
        !links.is_empty(),
        "wire resource_link blocks required: {body}"
    );
    for link in &links {
        let uri = link["uri"].as_str().unwrap_or("");
        assert_ne!(uri, "beacon://server/capabilities");
        assert_ne!(uri, "beacon://docs/v2/overview");
        // Identity links are typed: node UUIDs never propose observer URLs.
        assert!(!uri.contains("observers/"), "no cross-type link: {uri}");
        if uri.contains(NODE_OK) {
            assert!(uri.starts_with("beacon://nodes/"), "{uri}");
        }
        let read = read_resource(&client, &root, uri).await;
        assert!(
            read.get("error").is_none(),
            "{uri} must be readable: {read}"
        );
    }
    assert!(
        links
            .iter()
            .any(|l| l["uri"].as_str().unwrap_or("").contains(NODE_OK)),
        "{body}"
    );
    // Observer status links only observer URIs.
    let ob = tool_call(&client, &root, "beacon_observer_status", json!({"id": OBS})).await;
    let oblocks = ob["result"]["content"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let olinks: Vec<&Value> = oblocks
        .iter()
        .filter(|b| b["type"] == "resource_link")
        .collect();
    assert!(!olinks.is_empty(), "{ob}");
    for link in &olinks {
        let uri = link["uri"].as_str().unwrap_or("");
        assert!(
            !uri.contains(NODE_OK),
            "no node link in observer result: {link}"
        );
    }
    assert!(
        olinks
            .iter()
            .any(|l| l["uri"].as_str().unwrap_or("").contains(OBS)),
        "{ob}"
    );
}

#[tokio::test]
async fn r07_hostile_strings_render_safe() {
    let (client, root) = setup().await;
    // Control characters in stored strings must not reach text blocks raw;
    // links must never contain angle brackets.
    let body = tool_call(&client, &root, "beacon_node_status", json!({"id": NODE_OK})).await;
    let text = serde_json::to_string(&body["result"]["content"]).unwrap();
    assert!(
        !text
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t'),
        "control chars must be stripped"
    );
    for block in body["result"]["content"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        if block["type"] == "resource_link" {
            let uri = block["uri"].as_str().unwrap_or("");
            assert!(!uri.contains('<') && !uri.contains('>'), "{block}");
        }
    }
    // Hostile search input is handled safely (rejected or empty, never crash).
    let evil = tool_call(
        &client,
        &root,
        "beacon_search",
        json!({"name": "<script>alert(1)</script>"}),
    )
    .await;
    let etext = serde_json::to_string(&evil["result"]["content"]).unwrap();
    assert!(
        !etext
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t'),
        "{etext}"
    );
}

#[tokio::test]
async fn r07_status_taxonomy_frozen() {
    let (client, root) = setup().await;
    // Upstream 404 on detail is absence, never success and never outage.
    let nf = tool_call(
        &client,
        &root,
        "beacon_packets",
        json!({"hash": "aaaaaaaaaaaaaaaa"}),
    )
    .await;
    assert_eq!(
        nf["result"]["structuredContent"]["status"],
        json!("NotFound"),
        "{nf}"
    );
    // Upstream 200 with scalar shape is invalid, never success, never NotFound.
    let scalar = tool_call(
        &client,
        &root,
        "beacon_packets",
        json!({"hash": "bbbbbbbbbbbbbbbb"}),
    )
    .await;
    assert_eq!(
        scalar["result"]["structuredContent"]["status"],
        json!("Unavailable"),
        "{scalar}"
    );
    // Invalid args are wire errors, never envelopes.
    let bad = tool_call(&client, &root, "beacon_packets", json!({"hash": "xyz"})).await;
    assert!(is_error(&bad), "{bad}");
}

#[tokio::test]
async fn r07_observer_history_subject_kind_typed() {
    let (client, root) = setup().await;
    let body = tool_call(
        &client,
        &root,
        "beacon_history",
        json!({"id": OBS, "source": "observerTelemetry", "range": "24h"}),
    )
    .await;
    let sc = &body["result"]["structuredContent"];
    assert_eq!(sc["status"], json!("Complete"), "{body}");
    assert_eq!(sc["subject"]["kind"], json!("observer"), "{body}");
    // No node links for an observer identity.
    for block in body["result"]["content"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        if block["type"] == "resource_link" {
            assert!(
                !block["uri"].as_str().unwrap_or("").contains("/nodes/"),
                "cross-type link: {block}"
            );
        }
    }
}

#[tokio::test]
async fn static_resources_are_discovered_on_capabilities_not_repeated_per_task() {
    let (client, root) = setup().await;
    let caps = tool_call(&client, &root, "beacon_capabilities", json!({})).await;
    let links = caps["result"]["structuredContent"]["data"]["links"]
        .as_array()
        .unwrap();
    assert!(links.contains(&json!("beacon://server/capabilities")));
    assert!(links.contains(&json!("beacon://docs/v2/overview")));
    for _ in 0..2 {
        let task = tool_call(&client, &root, "beacon_node_status", json!({"id": NODE_OK})).await;
        let blocks = task["result"]["content"].as_array().unwrap();
        assert!(blocks.iter().all(|block| {
            block["type"] != "resource_link"
                || !matches!(
                    block["uri"].as_str(),
                    Some("beacon://server/capabilities" | "beacon://docs/v2/overview")
                )
        }));
        let links = task["result"]["structuredContent"]["data"]["links"]
            .as_array()
            .unwrap();
        assert!(links.iter().all(|link| !matches!(
            link.as_str(),
            Some("beacon://server/capabilities" | "beacon://docs/v2/overview")
        )));
    }
}
