//! PR15 release gates: 14-tool order (modern + legacy), old-55 rejection,
//! skills fallback; no Apps, version coherence, no unsupported extensions.

use beacon_api::client::BeaconClient;
use beacon_mcp::server;
use serde_json::{Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const EXPECTED_ORDER: [&str; 14] = [
    "beacon_capabilities",
    "beacon_search",
    "beacon_node_status",
    "beacon_observer_status",
    "beacon_network_status",
    "beacon_polling",
    "beacon_history",
    "beacon_analyze_network",
    "beacon_analyze_link",
    "beacon_routes",
    "beacon_compare",
    "beacon_packets",
    "beacon_messages",
    "beacon_explore",
];

const OLD_NAMES: &str = include_str!("../../../tests/fixtures/tool-names.json");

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
    protocol: &str,
) -> Value {
    let mut params = params;
    // SEP-2575 `_meta` keys exist only on 2026-07-28; legacy peers send none.
    if protocol == "2026-07-28" {
        params["_meta"] = json!({"io.modelcontextprotocol/protocolVersion": protocol,
            "io.modelcontextprotocol/clientInfo": {"name": "t", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {}});
    }
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let mcp_name = payload["params"]["name"]
        .as_str()
        .unwrap_or(name)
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
async fn fourteen_tools_in_fixed_order_modern_and_legacy() {
    let (client, root, token, tasks) = setup().await;
    // Fixed order across the full transport-supported range. 2024-10-07 is
    // SDK-unknown and honestly negotiates to a supported revision (never a
    // spoofed handshake); 2024-11-05 is the oldest fully served revision.
    for protocol in ["2026-07-28", "2024-11-05"] {
        let body = call(
            &client,
            &root,
            "tools/list",
            json!({}),
            "tools/list",
            protocol,
        )
        .await;
        let tools = body["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 14, "{protocol}: {body}");
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, EXPECTED_ORDER, "{protocol}");
    }
    // Legacy 2024-10-07 is SDK-unknown: honest negotiation falls back to a
    // supported revision instead of a rewritten fake-success handshake (R08).
    let init: Value = client
        .post(&root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2024-10-07")
        .json(
            &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2024-10-07", "capabilities": {},
            "clientInfo": {"name": "t", "version": "1"}}}),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_ne!(
        init["result"]["protocolVersion"], "2024-10-07",
        "no spoofed handshake: {init}"
    );
    assert_eq!(init["result"]["serverInfo"]["version"], "3.0.0", "{init}");
    assert!(
        init["result"]["capabilities"].to_string().contains("tools"),
        "{init}"
    );
    token.cancel();
    for t in tasks {
        t.abort();
    }
}

#[tokio::test]
async fn old_fifty_five_names_rejected_without_alias() {
    let old: Vec<String> = serde_json::from_str(OLD_NAMES).unwrap();
    assert_eq!(old.len(), 55);
    let (client, root, token, tasks) = setup().await;
    let listed = call(
        &client,
        &root,
        "tools/list",
        json!({}),
        "tools/list",
        "2026-07-28",
    )
    .await;
    let current: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for name in &old {
        if EXPECTED_ORDER.contains(&name.as_str()) {
            continue;
        }
        assert!(
            !current.contains(&name.as_str()),
            "old name still advertised: {name}"
        );
        let body = call(
            &client,
            &root,
            "tools/call",
            json!({"name": name, "arguments": {}}),
            name,
            "2026-07-28",
        )
        .await;
        assert!(
            body["result"].get("isError") == Some(&json!(true)) || body.get("error").is_some(),
            "{name}: {body}"
        );
    }
    token.cancel();
    for t in tasks {
        t.abort();
    }
}

#[tokio::test]
async fn skills_listed_without_ui_with_tool_only_fallback() {
    let (client, root, token, tasks) = setup().await;
    let skills = call(
        &client,
        &root,
        "skills/list",
        json!({}),
        "skills/list",
        "2026-07-28",
    )
    .await;
    assert_eq!(skills["result"]["skills"].as_array().unwrap().len(), 10);
    let resources = call(
        &client,
        &root,
        "resources/list",
        json!({}),
        "resources/list",
        "2026-07-28",
    )
    .await;
    let views = resources["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["uri"].as_str().unwrap().starts_with("ui://"))
        .count();
    assert_eq!(views, 0);
    // Same task completes tool-only without extensions.
    let tool = call(
        &client,
        &root,
        "tools/call",
        json!({"name": "beacon_capabilities", "arguments": {}}),
        "beacon_capabilities",
        "2026-07-28",
    )
    .await;
    assert!(tool["result"].is_object(), "{tool}");
    token.cancel();
    for t in tasks {
        t.abort();
    }
}

#[tokio::test]
async fn version_and_extensions_coherent() {
    let (client, root, token, tasks) = setup().await;
    let disc = call(
        &client,
        &root,
        "server/discover",
        json!({}),
        "server/discover",
        "2026-07-28",
    )
    .await;
    assert_eq!(
        disc["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["version"], "3.0.0",
        "{disc}"
    );
    let caps = &disc["result"]["capabilities"];
    assert!(
        caps["extensions"]["io.modelcontextprotocol/ui"].is_null()
            && caps["extensions"]["io.modelcontextprotocol/apps"].is_null(),
        "{caps}"
    );
    assert!(
        caps["extensions"]["io.modelcontextprotocol/skills"].is_object(),
        "{caps}"
    );
    let text = serde_json::to_string(caps).unwrap();
    for banned in ["tasks", "sampling", "roots", "event"] {
        assert!(
            !text.contains(&format!("\"{banned}\"")),
            "unsupported extension advertised: {banned}"
        );
    }
    token.cancel();
    for t in tasks {
        t.abort();
    }
}
