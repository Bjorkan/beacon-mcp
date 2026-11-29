//! R10: real MCP Apps — no fixtures, spec-conformant host bridge.
//!
//! Static contract (always enforced): shared byte-identical bridge, protocol
//! tokens, honest WAITING feed, no FIXTURE/ad-hoc dialect, spec metadata.
//! Dynamic contract (headless Chromium when available, skipped otherwise):
//! handshake + two distinct envelopes update the DOM, stale dropped, hostile
//! inert, Apply path uses returned data. See
//! `tests/fixtures/r10_host_harness.mjs`.
use beacon_api::client::BeaconClient;
use beacon_mcp::server;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const UI_EXT: &str = "io.modelcontextprotocol/ui";

const VIEWS: &[(&str, &str)] = &[
    ("ui://beacon/v1/node-dashboard", "node-dashboard"),
    ("ui://beacon/v1/telemetry-explorer", "telemetry-explorer"),
    ("ui://beacon/v1/network-topology", "network-topology"),
    ("ui://beacon/v1/route-inspector", "route-inspector"),
    ("ui://beacon/v1/polling-overview", "polling-overview"),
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

async fn call(client: &reqwest::Client, root: &str, method: &str, params: Value) -> Value {
    call_named(client, root, method, params, method).await
}

async fn call_named(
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

async fn read_view(client: &reqwest::Client, root: &str, uri: &str) -> String {
    let mut params = json!({"uri": uri});
    params["_meta"] = meta();
    let body = call_named(client, root, "resources/read", params, uri).await;
    body["result"]["contents"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn bridge_of(html: &str) -> String {
    let start = html
        .find("/*BEACON-BRIDGE-START*/")
        .expect("bridge start marker");
    let end = html
        .find("/*BEACON-BRIDGE-END*/")
        .expect("bridge end marker");
    assert!(end > start);
    html[start..end + "/*BEACON-BRIDGE-END*/".len()].to_owned()
}

#[tokio::test]
async fn r10_bridge_byte_identical_no_fixtures() {
    let (client, root, token, tasks) = setup().await;
    let mut bridges = Vec::new();
    for (uri, name) in VIEWS {
        let html = read_view(&client, &root, uri).await;
        assert!(!html.contains("FIXTURE"), "{name} carries fixtures");
        assert!(!html.contains("mcp/callTool"), "{name} uses ad-hoc dialect");
        assert!(!html.contains(">LIVE<"), "{name} hardcodes LIVE");
        assert!(!html.contains(">ARN<"), "{name} hardcodes ARN");
        for needle in [
            "ui/initialize",
            "ui/notifications/initialized",
            "ui/notifications/tool-result",
            "ui/notifications/tool-cancelled",
            "tools/call",
            "BeaconBridge",
        ] {
            assert!(html.contains(needle), "{name} missing {needle}");
        }
        assert!(html.contains("WAITING"), "{name} must start WAITING");
        assert!(html.contains("textContent"), "{name}");
        assert!(
            !html.to_ascii_lowercase().contains("innerhtml"),
            "{name} must not use innerHTML"
        );
        bridges.push(bridge_of(&html));
    }
    for b in &bridges[1..] {
        assert_eq!(*b, bridges[0], "bridge drift between views");
    }
    token.cancel();
    for t in tasks {
        t.abort();
    }
}

#[tokio::test]
async fn r10_metadata_spec_conformant() {
    let (client, root, token, tasks) = setup().await;
    let mut params = json!({});
    params["_meta"] = meta();
    let listed = call(&client, &root, "resources/list", params.clone()).await;
    let resources = listed["result"]["resources"].as_array().unwrap();
    for (uri, name) in VIEWS {
        let view = resources
            .iter()
            .find(|r| r["uri"].as_str().unwrap() == *uri)
            .expect(uri);
        let ui = &view["_meta"][UI_EXT];
        assert!(ui.is_object(), "{name} missing {UI_EXT}");
        assert!(ui.get("csp").is_some(), "{name} csp");
        assert!(ui.get("permissions").is_some(), "{name} permissions");
        assert!(ui.get("domain").is_some(), "{name} domain");
        assert!(ui.get("prefersBorder").is_some(), "{name} prefersBorder");
        assert!(ui.get("tool").is_none(), "{name} legacy tool key");
    }
    let tools = call(&client, &root, "tools/list", params).await;
    let tools = tools["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 14, "fixed 14-tool catalog");
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(
        names,
        vec![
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
        ]
    );
    token.cancel();
    for t in tasks {
        t.abort();
    }
}

fn chrome_available() -> bool {
    if let Ok(p) = std::env::var("CHROME_PATH")
        && std::path::Path::new(&p).exists()
    {
        return true;
    }
    if let Ok(home) = std::env::var("HOME") {
        for d in ["chromium-1255", "chromium-1243", "chromium-1234"] {
            for sub in ["chrome-linux64/chrome", "chrome-linux/chrome"] {
                if std::path::Path::new(&format!("{home}/.cache/ms-playwright/{d}/{sub}")).exists()
                {
                    return true;
                }
            }
        }
        for d in [
            "chromium_headless_shell-1255",
            "chromium_headless_shell-1243",
            "chromium_headless_shell-1234",
        ] {
            if std::path::Path::new(&format!(
                "{home}/.cache/ms-playwright/{d}/chrome-headless-shell-linux64/chrome-headless-shell"
            ))
            .exists()
            {
                return true;
            }
        }
    }
    for p in [
        "/usr/bin/chromium",
        "/usr/bin/google-chrome",
        "/usr/bin/chromium-browser",
    ] {
        if std::path::Path::new(p).exists() {
            return true;
        }
    }
    false
}

#[tokio::test]
async fn r10_browser_host_roundtrip() {
    if !chrome_available() {
        eprintln!("SKIP r10_browser_host_roundtrip: no chrome binary");
        return;
    }
    let harness =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/r10_host_harness.mjs");
    assert!(harness.exists(), "harness missing");
    for (uri, name) in VIEWS {
        // Resolve the embedded HTML bytes to a temp file via resources/read.
        let (client, root, token, tasks) = setup().await;
        let html = read_view(&client, &root, uri).await;
        token.cancel();
        for t in tasks {
            t.abort();
        }
        let dir = std::env::temp_dir().join(format!("r10-{name}"));
        std::fs::create_dir_all(&dir).unwrap();
        let view_path = dir.join("view.html");
        std::fs::write(&view_path, html.as_bytes()).unwrap();
        let out = std::process::Command::new("node")
            .arg(harness.clone())
            .arg(&view_path)
            .arg(name)
            .env(
                "NODE_PATH",
                "/home/linuxbrew/.linuxbrew/lib/node_modules:/usr/lib/node_modules:/usr/local/lib/node_modules",
            )
            .output()
            .expect("spawn node harness");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        if out.status.code() == Some(77) {
            eprintln!("SKIP {name}: {stderr}");
            continue;
        }
        assert!(
            out.status.success(),
            "{name} harness failed: stdout={stdout} stderr={stderr}"
        );
        assert!(
            stdout.contains(&format!("PASS[{name}]")),
            "{name}: {stdout}"
        );
    }
}
