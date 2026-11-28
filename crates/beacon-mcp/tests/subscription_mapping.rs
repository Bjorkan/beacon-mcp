//! PR13: audited event-to-resource mapping, honest filter, no payload leak.
use beacon_api::client::BeaconClient;
use beacon_mcp::{server, subscriptions::Live};
use serde_json::{Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const NODE: &str = "123e4567-e89b-42d3-a456-426614174000";
const OBSERVER: &str = "123e4567-e89b-42d3-a456-426614174001";

fn live() -> (
    std::sync::Arc<Live>,
    tokio::sync::broadcast::Receiver<String>,
) {
    let live = Live::new(8, Duration::ZERO, CancellationToken::new());
    let events = live.subscribe();
    (live, events)
}

async fn drain(events: &mut tokio::sync::broadcast::Receiver<String>, n: usize) -> Vec<String> {
    let mut out = Vec::new();
    for _ in 0..n {
        out.push(
            tokio::time::timeout(Duration::from_secs(2), events.recv())
                .await
                .unwrap()
                .unwrap(),
        );
    }
    out.sort();
    out
}

#[tokio::test]
async fn node_update_fans_out_to_node_and_status_only() {
    // Upstream shape: side_effects.go nodeUpdateEvent {NodeID, Name, Radio, IATAs...}.
    let (live, mut events) = live();
    live.received("nodeUpdate", &json!({"nodeId": NODE, "Name": "Kalle"}));
    assert_eq!(
        drain(&mut events, 2).await,
        [
            format!("beacon://nodes/{NODE}"),
            format!("beacon://nodes/{NODE}/status")
        ]
        .into_iter()
        .collect::<Vec<_>>()
        .tap_sorted()
    );
    // No polling/telemetry derivation: those sub-resources never notify.
    assert!(
        tokio::time::timeout(Duration::from_millis(30), events.recv())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn observer_status_fans_out_to_observer_and_status_only() {
    // Upstream shape: status.go statusEvent {ObserverID, DisplayName, Online...}.
    let (live, mut events) = live();
    live.received(
        "observerStatus",
        &json!({"observerId": OBSERVER, "Online": true}),
    );
    assert_eq!(
        drain(&mut events, 2).await,
        [
            format!("beacon://observers/{OBSERVER}"),
            format!("beacon://observers/{OBSERVER}/status")
        ]
        .into_iter()
        .collect::<Vec<_>>()
        .tap_sorted()
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(30), events.recv())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn malformed_events_emit_nothing() {
    let (live, mut events) = live();
    for (event, data) in [
        ("nodeUpdate", json!({})),
        ("nodeUpdate", json!({"nodeId": "../admin"})),
        ("nodeUpdate", json!({"nodeId": "not-a-uuid"})),
        ("observerStatus", json!({})),
        ("observerStatus", json!({"observerId": "0"})),
        ("telemetry", json!({"nodeId": NODE})),
        ("nodePolling", json!({"nodeId": NODE})),
        ("unknown", json!({"nodeId": NODE})),
    ] {
        live.received(event, &data);
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(50), events.recv())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn payload_bytes_never_reach_the_bus() {
    let (live, mut events) = live();
    live.received(
        "nodeUpdate",
        &json!({"nodeId": NODE, "Name": "<script>Kalle</script>", "extra": "s3cret-body"}),
    );
    for uri in drain(&mut events, 2).await {
        assert!(!uri.contains("Kalle"));
        assert!(!uri.contains("script"));
        assert!(uri.starts_with("beacon://"));
    }
}

#[tokio::test]
async fn unsupported_kinds_unsubscribable_but_readable() {
    // Filter honesty: polling/telemetry/neighbors/traces/iatas/regions/
    // server/docs/ui are rejected as subscriptions yet readable via
    // resources/read (which serves docs/ui locally and Beacon REST fresh).
    let shutdown = CancellationToken::new();
    let live = Live::new(8, Duration::ZERO, shutdown.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", listener.local_addr().unwrap());
    let client = BeaconClient::new(
        "http://127.0.0.1:9/".parse().unwrap(),
        Duration::from_secs(1),
        Duration::from_secs(1),
    )
    .unwrap();
    let app = server::router_with_live(shutdown.clone(), client, Some(live));
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let http = reqwest::Client::new();
    async fn listen_once(http: &reqwest::Client, root: &str, uri: &str) -> String {
        let mut text = String::new();
        let mut stream = http
            .post(root)
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2026-07-28")
            .header("Mcp-Method", "subscriptions/listen")
            .json(
                &json!({"jsonrpc":"2.0","id":1,"method":"subscriptions/listen","params":{
                    "notifications":{"resourceSubscriptions":[uri]},"_meta":{
                        "io.modelcontextprotocol/protocolVersion":"2026-07-28",
                        "io.modelcontextprotocol/clientInfo":{"name":"t","version":"1"},
                        "io.modelcontextprotocol/clientCapabilities":{}}
                }}),
            )
            .send()
            .await
            .unwrap()
            .bytes_stream();
        tokio::time::timeout(Duration::from_secs(3), async {
            use futures_util::StreamExt;
            while !text.contains("acknowledged") {
                let chunk = stream.next().await.expect("SSE ended").unwrap();
                text.push_str(std::str::from_utf8(&chunk).unwrap());
            }
        })
        .await
        .unwrap();
        text
    }
    // Subscribable kinds are accepted verbatim.
    for uri in [
        format!("beacon://nodes/{NODE}"),
        format!("beacon://nodes/{NODE}/status"),
        format!("beacon://observers/{OBSERVER}"),
        format!("beacon://observers/{OBSERVER}/status"),
    ] {
        let ack = listen_once(&http, &root, &uri).await;
        assert!(ack.contains(&uri), "{uri}: {ack}");
    }
    // Unsupported kinds are NOT accepted (ack omits them), yet docs/ui
    // resources still read locally without upstream.
    for uri in [
        format!("beacon://nodes/{NODE}/polling"),
        format!("beacon://nodes/{NODE}/telemetry"),
        format!("beacon://nodes/{NODE}/neighbors"),
        "beacon://traces/abcdef01".to_owned(),
        "beacon://iatas/ARN".to_owned(),
        "beacon://server/capabilities".to_owned(),
        "ui://beacon/v1/node-dashboard".to_owned(),
    ] {
        let ack = listen_once(&http, &root, &uri).await;
        assert!(!ack.contains(&uri), "{uri} must not be accepted: {ack}");
    }
    let read: Value = http
        .post(&root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "resources/read")
        .header("Mcp-Name", "beacon://docs/v1/overview")
        .json(&json!({"jsonrpc":"2.0","id":2,"method":"resources/read",
            "params":{"uri":"beacon://docs/v1/overview","_meta":{
                "io.modelcontextprotocol/protocolVersion":"2026-07-28",
                "io.modelcontextprotocol/clientInfo":{"name":"t","version":"1"},
                "io.modelcontextprotocol/clientCapabilities":{}}}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(read["result"].is_object(), "{read}");
    shutdown.cancel();
    task.abort();
}

trait TapSorted {
    fn tap_sorted(self) -> Self;
}

impl TapSorted for Vec<String> {
    fn tap_sorted(mut self) -> Self {
        self.sort();
        self
    }
}
