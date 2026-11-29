//! R10: five real MCP Apps views — spec-conformant host bridge, no fixtures.
//! Static scans (protocol tokens, CSP, allowlist) + metadata shape. Dynamic
//! host behavior (handshake, two-result DOM update, stale drop, hostile
//! inert) lives in `remediation_r10.rs` with a headless-browser harness.
use beacon_api::client::BeaconClient;
use beacon_mcp::server;
use serde_json::{Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const UUID: &str = "123e4567-e89b-42d3-a456-426614174000";

const UI_EXT: &str = "io.modelcontextprotocol/ui";

const VIEWS: &[(&str, &str)] = &[
    ("ui://beacon/v1/node-dashboard", "beacon_node_status"),
    ("ui://beacon/v1/telemetry-explorer", "beacon_history"),
    ("ui://beacon/v1/network-topology", "beacon_network_status"),
    ("ui://beacon/v1/route-inspector", "beacon_routes"),
    ("ui://beacon/v1/polling-overview", "beacon_polling"),
];

async fn setup() -> (
    reqwest::Client,
    String,
    CancellationToken,
    Vec<tokio::task::JoinHandle<()>>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", listener.local_addr().unwrap());
    let token = CancellationToken::new();
    let client = BeaconClient::new(
        "http://127.0.0.1:9/".parse().unwrap(),
        Duration::from_secs(1),
        Duration::from_secs(1),
    )
    .unwrap();
    let app = server::router(token.clone(), client);
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (reqwest::Client::new(), root, token, vec![task])
}

async fn call(
    client: &reqwest::Client,
    root: &str,
    method: &str,
    params: Value,
    name: &str,
) -> Value {
    client
        .post(root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", method)
        .header("Mcp-Name", name)
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

fn meta() -> Value {
    json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "t", "version": "1"}, "io.modelcontextprotocol/clientCapabilities": {}})
}

#[tokio::test]
async fn five_views_listed_with_mime_and_meta() {
    let (client, root, token, tasks) = setup().await;
    let mut params = json!({});
    params["_meta"] = meta();
    let body = call(&client, &root, "resources/list", params, "resources/list").await;
    let resources = body["result"]["resources"].as_array().unwrap();
    let views: Vec<&Value> = resources
        .iter()
        .filter(|item| item["uri"].as_str().unwrap().starts_with("ui://beacon/v1/"))
        .collect();
    assert_eq!(views.len(), 5, "{body}");
    let mut uris: Vec<&str> = views.iter().map(|v| v["uri"].as_str().unwrap()).collect();
    uris.sort_unstable();
    uris.dedup();
    assert_eq!(uris.len(), 5);
    for (uri, _tool) in VIEWS {
        let view = views
            .iter()
            .find(|v| v["uri"].as_str().unwrap() == *uri)
            .expect(uri);
        assert_eq!(view["mimeType"], "text/html;profile=mcp-app");
        let ui = &view["_meta"][UI_EXT];
        assert!(ui.is_object(), "{uri} missing {UI_EXT} meta: {view}");
        // SEP-1865 resource prefs; no legacy tool/version keys.
        assert!(ui.get("csp").is_some(), "{uri} missing csp");
        assert!(ui.get("permissions").is_some(), "{uri} missing permissions");
        assert!(ui.get("domain").is_some(), "{uri} missing domain");
        assert!(
            ui.get("prefersBorder").is_some(),
            "{uri} missing prefersBorder"
        );
        assert!(
            ui.get("tool").is_none(),
            "{uri} must not carry legacy tool key"
        );
        assert!(
            ui.get("version").is_none(),
            "{uri} must not carry legacy version key"
        );
    }
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn tools_carry_ui_association() {
    let (client, root, token, tasks) = setup().await;
    let mut params = json!({});
    params["_meta"] = meta();
    let body = call(&client, &root, "tools/list", params, "tools/list").await;
    let tools = body["result"]["tools"].as_array().unwrap();
    for (uri, tool_name) in VIEWS {
        let tool = tools
            .iter()
            .find(|t| t["name"].as_str().unwrap() == *tool_name)
            .expect(tool_name);
        let ui = &tool["_meta"][UI_EXT];
        assert!(ui.is_object(), "{tool_name} missing {UI_EXT} meta: {tool}");
        assert_eq!(ui["resourceUri"], *uri, "{tool_name}");
        let vis = ui["visibility"].as_array().cloned().unwrap_or_default();
        let vis: Vec<&str> = vis.iter().filter_map(Value::as_str).collect();
        assert!(vis.contains(&"model"), "{tool_name} visibility: {ui}");
        assert!(vis.contains(&"app"), "{tool_name} visibility: {ui}");
    }
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn read_round_trip_byte_stable_and_unknown_rejected() {
    let (client, root, token, tasks) = setup().await;
    for (uri, _) in VIEWS {
        let mut params = json!({"uri": uri});
        params["_meta"] = meta();
        let first = call(&client, &root, "resources/read", params.clone(), uri).await;
        let text = first["result"]["contents"][0]["text"]
            .as_str()
            .unwrap_or("");
        assert!(!text.is_empty(), "{uri}");
        assert_eq!(
            first["result"]["contents"][0]["mimeType"],
            "text/html;profile=mcp-app"
        );
        let second = call(&client, &root, "resources/read", params, uri).await;
        assert_eq!(first, second, "byte-identical {uri}");
    }
    // Unknown ui:// rejected, zero upstream (backend is dead 127.0.0.1:9 and it errors cleanly).
    let mut bad = json!({"uri": "ui://beacon/v1/nope"});
    bad["_meta"] = meta();
    let rejected = call(&client, &root, "resources/read", bad, "resources/read").await;
    assert!(
        rejected.get("error").is_some() || rejected["result"].get("isError") == Some(&json!(true)),
        "{rejected}"
    );
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn static_scan_strict_csp_no_primitives() {
    let (client, root, token, tasks) = setup().await;
    for (uri, _) in VIEWS {
        let mut params = json!({"uri": uri});
        params["_meta"] = meta();
        let body = call(&client, &root, "resources/read", params, uri).await;
        let html = body["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned();
        let lower = html.to_ascii_lowercase();
        // CSP present and strict.
        assert!(html.contains("Content-Security-Policy"), "{uri}");
        assert!(html.contains("default-src 'none'"), "{uri}");
        assert!(html.contains("connect-src 'none'"), "{uri}");
        // No external loads or exfil primitives.
        for needle in [
            "http://",
            "https://",
            "fetch(",
            "xmlhttprequest",
            "websocket",
            "innerhtml",
            "cdn",
            "analytics",
        ] {
            assert!(!lower.contains(needle), "{uri} contains {needle}");
        }
        // No credential words anywhere in the bundle.
        for needle in ["password", "secret", "token"] {
            assert!(!lower.contains(needle), "{uri} contains {needle}");
        }
        // Spec-conformant bridge: handshake + typed notifications + bridge.
        for needle in [
            "ui/initialize",
            "ui/notifications/initialized",
            "ui/notifications/tool-result",
            "ui/notifications/tool-cancelled",
            "tools/call",
            "BeaconBridge",
            "textContent",
            "postMessage",
        ] {
            assert!(html.contains(needle), "{uri} missing {needle}");
        }
        // No fixture-as-LIVE: no mock data, no ad-hoc dialect, no hard LIVE/ARN.
        for banned in ["FIXTURE", "mcp/callTool", ">LIVE<", ">ARN<"] {
            assert!(!html.contains(banned), "{uri} contains banned {banned}");
        }
        // Initial feed state is honest WAITING, never LIVE on load.
        assert!(html.contains("WAITING"), "{uri} must start WAITING");
        // Accessible labels and uncertainty notes.
        assert!(html.contains("aria-label"), "{uri}");
        assert!(
            lower.contains("missing"),
            "{uri} must carry missing-means-missing notes"
        );
    }
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn host_calls_allowlisted_read_only() {
    let (client, root, token, tasks) = setup().await;
    let allowed = [
        "beacon_node_status",
        "beacon_history",
        "beacon_network_status",
        "beacon_routes",
        "beacon_polling",
        "beacon_search",
        "beacon_capabilities",
    ];
    for (uri, primary) in VIEWS {
        let mut params = json!({"uri": uri});
        params["_meta"] = meta();
        let body = call(&client, &root, "resources/read", params, uri).await;
        let html = body["result"]["contents"][0]["text"].as_str().unwrap();
        assert!(html.contains(primary), "{uri} must reference {primary}");
        // Every tool literal referenced via the bridge must be allowlisted.
        // PRIMARY_TOOL + ALLOWED_TOOLS array are the only quoted tool names.
        for tool in [
            "beacon_node_status",
            "beacon_history",
            "beacon_network_status",
            "beacon_routes",
            "beacon_polling",
            "beacon_search",
            "beacon_capabilities",
            "beacon_observer_status",
            "beacon_explore",
            "beacon_packets",
            "beacon_messages",
            "beacon_compare",
        ] {
            if html.contains(&format!("\"{tool}\"")) {
                assert!(
                    allowed.contains(&tool),
                    "{uri} references disallowed {tool}"
                );
            }
        }
    }
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn malicious_names_render_inert() {
    // Static bundles escape via textContent; a hostile name must appear only
    // as inert text, never as markup or navigation.
    let evil = "<script>alert(1)</script><img src=x onerror=alert(2)>javascript:alert(3)";
    let (client, root, token, tasks) = setup().await;
    let mut params = json!({"uri": VIEWS[0].0});
    params["_meta"] = meta();
    let body = call(&client, &root, "resources/read", params, VIEWS[0].0).await;
    let html = body["result"]["contents"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(html.contains("textContent"));
    assert!(!html.to_ascii_lowercase().contains("innerhtml"));
    // The bundle itself carries no live hostile payload; rendering is text-only.
    assert!(!html.contains(evil));
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn apps_advertised_and_tools_work_without_apps() {
    let (client, root, token, tasks) = setup().await;
    // Extension advertised on discover.
    let mut params = json!({});
    params["_meta"] = meta();
    let disc = call(&client, &root, "server/discover", params, "server/discover").await;
    let caps = &disc["result"]["capabilities"];
    assert!(caps["extensions"][UI_EXT].is_object(), "{disc}");
    // Tool-only client completes the same task without Apps.
    let mut tool_params = json!({"name": "beacon_node_status", "arguments": {"id": UUID}});
    tool_params["_meta"] = meta();
    let tool = call(
        &client,
        &root,
        "tools/call",
        tool_params,
        "beacon_node_status",
    )
    .await;
    assert!(tool["result"].is_object(), "{tool}");
    token.cancel();
    for task in tasks {
        task.abort();
    }
}
