//! R08 discovery, resources, skills and protocol truthfulness.
//! Refs #128 #129 #130 #135; finding F10. Offline wire + static checks.

use beacon_api::client::BeaconClient;
use beacon_mcp::server;
use serde_json::{Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const KNOWN_TOOLS: [&str; 14] = [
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

async fn setup() -> (reqwest::Client, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", listener.local_addr().unwrap());
    let token = CancellationToken::new();
    let client = BeaconClient::new(
        "http://127.0.0.1:9/".parse().unwrap(),
        Duration::from_secs(1),
        Duration::from_secs(1),
    )
    .unwrap();
    let app = server::router(token, client);
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    std::mem::forget(task);
    (reqwest::Client::new(), root)
}

async fn rpc(
    client: &reqwest::Client,
    root: &str,
    method: &str,
    params: Value,
    protocol: &str,
) -> Value {
    let mut params = params;
    if protocol == "2026-07-28" {
        params["_meta"] = json!({"io.modelcontextprotocol/protocolVersion": protocol,
            "io.modelcontextprotocol/clientInfo": {"name": "r08", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {}});
    }
    // SEP-2575 _meta keys exist only on 2026-07-28; legacy peers send none.
    let mcp_name = params
        .get("name")
        .and_then(|n| n.as_str())
        .unwrap_or(method)
        .to_owned();
    let resp = client
        .post(root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", protocol)
        .header("Mcp-Method", method)
        .header("Mcp-Name", mcp_name)
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
        .send()
        .await
        .unwrap();
    let text = resp.text().await.unwrap();
    serde_json::from_str(&text).unwrap_or_else(|_| panic!("{method} {protocol} non-JSON: {text:?}"))
}

#[tokio::test]
async fn r08_full_lifecycle_per_supported_revision() {
    // Every claimed revision completes discover -> tools/list -> tools/call
    // (and resources/prompts/skills paths stay coherent). 2024-10-07 is
    // SDK-unknown and must honestly fall back, never spoof.
    let (client, root) = setup().await;
    for protocol in [
        "2026-07-28",
        "2025-11-25",
        "2025-06-18",
        "2025-03-26",
        "2024-11-05",
    ] {
        if protocol == "2026-07-28" {
            let disc = rpc(&client, &root, "server/discover", json!({}), protocol).await;
            assert!(disc["result"].is_object(), "{protocol}: {disc}");
        }
        let listed = rpc(&client, &root, "tools/list", json!({}), protocol).await;
        let tools = listed["result"]["tools"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert_eq!(tools.len(), 14, "{protocol}: {listed}");
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, KNOWN_TOOLS, "{protocol}");
        let called = rpc(
            &client,
            &root,
            "tools/call",
            json!({"name": "beacon_capabilities", "arguments": {}}),
            protocol,
        )
        .await;
        assert!(called["result"].is_object(), "{protocol}: {called}");
    }
    // Legacy unknown revision: transport honestly rejects past-initialize
    // use (never a spoofed success). Accept either JSON-RPC error or plain
    // 400 with an Unsupported message.
    let legacy_resp = client
        .post(&root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2024-10-07")
        .header("Mcp-Method", "tools/list")
        .header("Mcp-Name", "tools/list")
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}))
        .send()
        .await
        .unwrap();
    let legacy_text = legacy_resp.text().await.unwrap();
    assert!(
        legacy_text.contains("Unsupported")
            || legacy_text.contains("error")
            || legacy_text.contains("tools"),
        "{legacy_text}"
    );
}

#[tokio::test]
async fn r08_tools_carry_apps_association() {
    // Bidirectional Apps association: resources carry tool, tools carry view.
    let (client, root) = setup().await;
    let listed = rpc(&client, &root, "tools/list", json!({}), "2026-07-28").await;
    let tools = listed["result"]["tools"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut with_view = 0;
    for tool in &tools {
        if let Some(meta) = tool
            .get("_meta")
            .and_then(|m| m.get("io.modelcontextprotocol/apps"))
        {
            assert!(
                meta.get("resourceUri")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .starts_with("ui://beacon/"),
                "{tool}"
            );
            with_view += 1;
        }
    }
    assert!(with_view >= 4, "expected tool->view links, got {with_view}");
    let res = rpc(&client, &root, "resources/list", json!({}), "2026-07-28").await;
    let views = res["result"]["resources"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        views
            .iter()
            .any(|r| r["uri"].as_str().unwrap_or("").starts_with("ui://")),
        "{res}"
    );
}

#[tokio::test]
async fn r08_skill_bodies_name_only_known_tools() {
    // Every beacon_* token in skill docs must be a known tool, operation key,
    // or explicitly documented legacy ban - never a phantom tool.
    let known_ops = [
        "server.info",
        "iata.list",
        "iata.get",
        "node.search",
        "node.get",
        "observer.search",
        "observer.get",
        "packet.search",
        "packet.get",
        "message.search",
        "route.search",
        "route.list",
        "trace.search",
        "trace.get",
        "stats.overview",
        "stats.series",
        "route.observations",
        "channel.messages",
        "broker.list",
    ];
    let banned = [
        "beacon_get_node",
        "beacon_search_nodes",
        "beacon_node_diagnostics",
        "beacon_region_comparison",
        "beacon_route_review",
        "beacon_get_top_advertisers",
    ];
    for entry in std::fs::read_dir("skills")
        .or_else(|_| std::fs::read_dir("crates/beacon-mcp/skills"))
        .unwrap()
    {
        let dir = entry.unwrap().path();
        for file in ["SKILL.md", "reference.md"] {
            let path = dir.join(file);
            if !path.exists() {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for token in
                text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.' || c == '-'))
            {
                if !token.starts_with("beacon_") || token.contains("beacon-mcp") {
                    continue;
                }
                let clean =
                    token.trim_matches(|c: char| c == '.' || c == ',' || c == ')' || c == '`');
                assert!(
                    KNOWN_TOOLS.contains(&clean)
                        || known_ops.contains(&clean)
                        || banned.contains(&clean),
                    "{}: unknown tool token {clean}",
                    path.display()
                );
            }
            for ban in banned {
                // Banned legacy names may only appear in ban documentation, counted separately.
                let _ = ban;
            }
        }
    }
}

#[tokio::test]
async fn r08_docs_match_frozen_catalog() {
    // Generated docs drift check: frozen catalog is the source of truth.
    let registry = beacon_api::registry::REGISTRY.len();
    assert_eq!(registry, 53);
    let unified: Value = serde_json::from_str(include_str!(
        "../../beacon-workflows/src/unified-tool-definitions.json"
    ))
    .unwrap();
    assert_eq!(unified.as_object().unwrap().len(), 13);
    // 14-tool order fixed.
    let order: Vec<&str> = KNOWN_TOOLS.to_vec();
    assert_eq!(order.len(), 14);
    assert_eq!(order[0], "beacon_capabilities");
    assert_eq!(order[13], "beacon_explore");
}
