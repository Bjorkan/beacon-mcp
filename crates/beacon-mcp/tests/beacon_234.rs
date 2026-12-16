//! Beacon 2.3.4 production-shaped wire regression tests.
//! Asserts on actual upstream query params observed by the mock, never only echoed args.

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
            "io.modelcontextprotocol/clientInfo": {"name": "sync-234", "version": "1"},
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

struct Harness {
    client: reqwest::Client,
    root: String,
    hits: Arc<AtomicUsize>,
    queries: Arc<std::sync::Mutex<Vec<String>>>,
}

async fn setup_with(
    handler: impl Fn(
        String,
        String,
        Arc<AtomicUsize>,
        Arc<std::sync::Mutex<Vec<String>>>,
    ) -> Response<Body>
    + Clone
    + Send
    + Sync
    + 'static,
) -> (Harness, Vec<tokio::task::JoinHandle<()>>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let queries = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let router = Router::new().fallback(get({
        let hits = hits.clone();
        let queries = queries.clone();
        move |req: axum::http::Request<Body>| {
            let hits = hits.clone();
            let queries = queries.clone();
            let handler = handler.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                let path = req.uri().path().to_owned();
                let query = req.uri().query().unwrap_or("").to_owned();
                queries.lock().unwrap().push(format!("GET {path}?{query}"));
                handler(path, query, hits, queries)
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let backend = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let gl = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", gl.local_addr().unwrap());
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
    let front = tokio::spawn(async move { axum::serve(gl, app).await.unwrap() });
    (
        Harness {
            client: reqwest::Client::new(),
            root,
            hits,
            queries,
        },
        vec![backend, front],
    )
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

const NODE: &str = "123e4567-e89b-42d3-a456-426614174000";

#[tokio::test]
async fn source_brokers_are_bounded_without_upstream_limit_or_fake_cursor() {
    let (h, _tasks) = setup_with(|path, query, _, _| {
        if path == "/api/v1/brokers/sources" && query.is_empty() {
            ok(json!([{"name":"origin-a"},{"name":"origin-b"},{"name":"origin-c"}]))
        } else {
            err(StatusCode::NOT_FOUND)
        }
    })
    .await;
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_explore",
        json!({"mode":"execute","operation":"broker.sources","args":{"limit":2}}),
    )
    .await;
    let out = &body["result"]["structuredContent"];
    assert_eq!(body["result"]["isError"], false, "{body}");
    assert_eq!(out["key"], "broker.sources");
    assert_eq!(
        out["data"]["items"],
        json!([{"name":"origin-a"},{"name":"origin-b"}])
    );
    assert_eq!(out["data"]["pagination"]["truncated"], true);
    assert_eq!(out["data"]["pagination"]["hasMore"], false);
    assert!(out["data"]["pagination"]["nextCursor"].is_null());
    let before = h.hits.load(Ordering::SeqCst);
    assert_eq!(before, 1);
    for args in [
        json!({"limit":51}),
        json!({"iata":"JKG"}),
        json!({"continuation":"bogus"}),
        json!({"url":"https://elsewhere.invalid"}),
    ] {
        let rejected = tool_call(
            &h.client,
            &h.root,
            "beacon_explore",
            json!({"mode":"execute","operation":"broker.sources","args":args}),
        )
        .await;
        assert_eq!(rejected["result"]["isError"], true, "{rejected}");
    }
    let hidden = tool_call(&h.client, &h.root, "beacon_list_broker_sources", json!({})).await;
    assert_eq!(hidden["result"]["isError"], true);
    assert_eq!(h.hits.load(Ordering::SeqCst), before);
    assert_eq!(
        h.queries.lock().unwrap().as_slice(),
        ["GET /api/v1/brokers/sources?"]
    );
}

#[tokio::test]
async fn sensor_channels_are_projected_without_flattening_or_inventing_values() {
    let (h, _tasks) = setup_with(|path, _, _, _| {
        if path == format!("/api/v1/nodes/{NODE}/telemetry") {
            ok(json!({"range":"24h","interval":"1h","polled":true,"foreign":"some","untrustedReadings":1,
                "points":[{"t":100,"readings":3,"temperatureC":30.0,"sensors":[
                    {"channel":1,"temperatureC":31.0},{"channel":2,"temperatureC":18.0,"humidityPct":0.0,"iaq":70.0,"iaqAccuracy":2},
                    {"channel":3,"humidityPct":41.0}]},{"t":200,"readings":1,"temperatureC":32.0}]}))
        } else {
            err(StatusCode::NOT_FOUND)
        }
    }).await;
    for (metric, expected) in [
        ("humidityPct", json!([{"channel":2,"humidityPct":0.0}])),
        (
            "sensor.temperatureC",
            json!([{"channel":2,"temperatureC":18.0}]),
        ),
        (
            "sensor.iaq",
            json!([{"channel":2,"iaq":70.0,"iaqAccuracy":2}]),
        ),
    ] {
        let body = tool_call(
            &h.client,
            &h.root,
            "beacon_history",
            json!({"id":NODE,"metric":metric,"sensorChannel":2,"range":"24h"}),
        )
        .await;
        assert_eq!(body["result"]["isError"], false, "{body}");
        let d = &body["result"]["structuredContent"]["data"];
        assert_eq!(d["foreign"], "some");
        assert_eq!(d["points"][0]["sensors"], expected);
        assert!(d["points"][0].get("temperatureC").is_none());
        assert_eq!(d["points"][0]["readings"], 3);
        assert!(d["points"][1].get("sensors").is_none());
    }
    let board = tool_call(
        &h.client,
        &h.root,
        "beacon_history",
        json!({"id":NODE,"metric":"temperatureC"}),
    )
    .await;
    assert_eq!(
        board["result"]["structuredContent"]["data"]["points"][0]["temperatureC"],
        30.0
    );
    assert!(
        board["result"]["structuredContent"]["data"]["points"][0]
            .get("sensors")
            .is_none()
    );
    let all = tool_call(&h.client, &h.root, "beacon_history", json!({"id":NODE})).await;
    assert_eq!(
        all["result"]["structuredContent"]["data"]["points"][0]["sensors"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let channel = tool_call(
        &h.client,
        &h.root,
        "beacon_history",
        json!({"id":NODE,"sensorChannel":3}),
    )
    .await;
    assert_eq!(
        channel["result"]["structuredContent"]["data"]["points"][0]["sensors"],
        json!([{"channel":3,"humidityPct":41.0}])
    );
    let before = h.hits.load(Ordering::SeqCst);
    for args in [
        json!({"id":NODE,"source":"observerTelemetry","metric":"sensor.humidityPct"}),
        json!({"id":NODE,"metric":"batteryMv","sensorChannel":2}),
        json!({"id":NODE,"metric":"sensor.position"}),
        json!({"id":NODE,"sensorChannel":0}),
        json!({"id":NODE,"source":"nodeActivity","sensorChannel":1}),
    ] {
        let body = tool_call(&h.client, &h.root, "beacon_history", args).await;
        assert_eq!(body["result"]["isError"], true, "{body}");
    }
    assert_eq!(h.hits.load(Ordering::SeqCst), before);
    assert!(
        h.queries
            .lock()
            .unwrap()
            .iter()
            .all(|q| q.contains("range=24h")
                && !q.contains("sensorChannel=")
                && !q.contains("metric="))
    );
}

#[tokio::test]
async fn foreign_local_and_signed_polling_are_not_assignments() {
    let (h, _tasks) = setup_with(|path, _, _, _| {
        if path == "/api/v1/info" {
            ok(json!({"serverVersion":"2.3.4","features":{"polling":true,"sensors":true}}))
        } else if path == format!("/api/v1/nodes/{NODE}/polling") {
            ok(json!({"polled":true,"latestReadingAt":42,"poller":null,"standbys":[],
                "foreign":[{"observerId":NODE,"name":"Remote observer","pollHost":"https://foreign.invalid","signed":true,"claimed":true,"local":false,"latestReadingAt":45},
                {"observerId":NODE,"name":"Local observer","pollHost":null,"signed":false,"claimed":false,"local":true,"latestReadingAt":41}]}))
        } else if path == format!("/api/v1/nodes/{NODE}/poller") {
            ok(json!({"claim":null,"readings24h":4,"foreignReadings24h":4,"targets":[
                {"nodeId":NODE,"publicKey":"aa","role":"unassigned","rank":null,"latestReadingRssi":-108,"latestReadingSigned":true}]}))
        } else {
            err(StatusCode::NOT_FOUND)
        }
    }).await;
    let body = tool_call(&h.client, &h.root, "beacon_polling", json!({"id":NODE})).await;
    assert_eq!(body["result"]["isError"], false, "{body}");
    let d = &body["result"]["structuredContent"]["data"];
    assert!(d["node.polling"]["poller"].is_null());
    assert_eq!(d["node.polling"]["foreign"][0]["signed"], true);
    assert_eq!(d["node.poller"]["targets"][0]["latestReadingRssi"], -108);
    assert_eq!(d["node.poller"]["foreignReadings24h"], 4);
    let text = body["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("unassigned by this server"), "{text}");
    assert!(text.contains("claimless local observer"), "{text}");
    assert!(text.contains("latest trusted reading 42"), "{text}");
    assert!(text.contains("no stored poller claim"), "{text}");
    assert_eq!(h.hits.load(Ordering::SeqCst), 3);
    let caps = tool_call(&h.client, &h.root, "beacon_capabilities", json!({})).await;
    assert_eq!(
        caps["result"]["structuredContent"]["data"]["featureSupport"]["sensors"],
        true
    );
}

#[tokio::test]
async fn older_server_missing_sensor_fields_is_unknown_not_zero() {
    let (h, _tasks) = setup_with(|path, _, _, _| {
        if path == "/api/v1/info" {
            ok(json!({"serverVersion":"2.3.0","features":{"polling":true}}))
        } else if path == format!("/api/v1/nodes/{NODE}/telemetry") {
            ok(json!({"range":"24h","interval":"1h","polled":true,"untrustedReadings":0,"points":[{"t":100,"readings":1,"batteryMv":3800}]}))
        } else {
            err(StatusCode::NOT_FOUND)
        }
    }).await;
    let caps = tool_call(&h.client, &h.root, "beacon_capabilities", json!({})).await;
    assert!(caps["result"]["structuredContent"]["data"]["featureSupport"]["sensors"].is_null());
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_history",
        json!({"id":NODE,"metric":"sensor.humidityPct"}),
    )
    .await;
    let d = &body["result"]["structuredContent"]["data"];
    assert_eq!(d["points"][0]["readings"], 1);
    assert!(d["points"][0].get("sensors").is_none());
    assert!(d.get("foreign").is_none());
    let old = tool_call(
        &h.client,
        &h.root,
        "beacon_explore",
        json!({"mode":"execute","operation":"broker.sources","args":{}}),
    )
    .await;
    assert_eq!(old["result"]["isError"], true, "{old}");
}

#[tokio::test]
async fn packet_broker_origins_and_signed_foreign_claim_are_preserved() {
    let (h, _tasks) = setup_with(|path, _, _, _| {
        if path == "/api/v1/info" {
            ok(json!({"serverVersion":"2.3.4","features":{"polling":true,"sensors":false}}))
        } else if path == "/api/v1/packets/aabbccddeeff0011" {
            ok(json!({"hash":"aabbccddeeff0011","brokers":["origin-a","origin-b"],"observations":[]}))
        } else if path == format!("/api/v1/nodes/{NODE}/polling") {
            ok(json!({"polled":true,"latestReadingAt":42,"poller":null,"standbys":[],"foreign":[]}))
        } else if path == format!("/api/v1/nodes/{NODE}/poller") {
            ok(json!({"claim":{"live":true,"foreign":true,"signed":true,"pollHost":"foreign.invalid",
                "pollIntervalMinutes":15,"receivedAt":50,"acceptsRequests":false,
                "slots":{"max":32,"used":2,"own":2,"requested":0,"free":0}},
                "readings24h":4,"foreignReadings24h":4,"targets":[]}))
        } else {
            err(StatusCode::NOT_FOUND)
        }
    })
    .await;
    let packet = tool_call(
        &h.client,
        &h.root,
        "beacon_packets",
        json!({"hash":"aabbccddeeff0011"}),
    )
    .await;
    assert_eq!(
        packet["result"]["structuredContent"]["data"]["brokers"],
        json!(["origin-a", "origin-b"])
    );
    let polling = tool_call(&h.client, &h.root, "beacon_polling", json!({"id":NODE})).await;
    let claim = &polling["result"]["structuredContent"]["data"]["node.poller"]["claim"];
    assert_eq!(claim["slots"]["max"], 32);
    assert_eq!(claim["slots"]["free"], 0);
    assert_eq!(claim["foreign"], true);
    assert_eq!(claim["signed"], true);
    assert_eq!(claim["pollIntervalMinutes"], 15);
    let text = polling["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("poller claim foreign: true"), "{text}");
    assert!(text.contains("poller claim signed: true"), "{text}");
    assert!(text.contains("reported poll interval: 15 min"), "{text}");
    let caps = tool_call(&h.client, &h.root, "beacon_capabilities", json!({})).await;
    assert_eq!(
        caps["result"]["structuredContent"]["data"]["featureSupport"]["sensors"],
        false
    );
}

// v2.3.5 fields are additive; older v2.3.4 fixtures above remain unchanged.
#[tokio::test]
async fn v235_polling_evidence_preserves_requested_and_key_verification() {
    let (h, _tasks) = setup_with(|path, _, _, _| {
        if path == "/api/v1/info" {
            ok(json!({"serverVersion":"2.3.5","features":{"polling":true}}))
        } else if path == format!("/api/v1/nodes/{NODE}/polling") {
            ok(json!({"polled":true,"latestReadingAt":42,"standbys":[],
                "poller":{"observerId":NODE,"name":"Poller","rank":1,
                    "pollKey":"ab".repeat(32),"pollKeyVerified":true,
                    "access":"read_only","keyMode":"own"}}))
        } else if path == format!("/api/v1/nodes/{NODE}/poller") {
            ok(json!({"claim":null,"readings24h":2,"foreignReadings24h":0,
                "pollKey":"ab".repeat(32),"pollKeyVerified":true,
                "signalMissing":true,"strippingBrokers":["broker-a"],
                "targets":[{"nodeId":NODE,"publicKey":"aa","role":"poller","rank":1,
                    "latestReadingRequested":false,"latestReadingSigned":true,
                    "access":"read_only","keyMode":"own"},
                    {"nodeId":null,"publicKey":"bb","role":"unassigned","rank":null,
                    "latestReadingRequested":null}]}))
        } else {
            err(StatusCode::NOT_FOUND)
        }
    })
    .await;
    let body = tool_call(&h.client, &h.root, "beacon_polling", json!({"id":NODE})).await;
    assert_eq!(body["result"]["isError"], false, "{body}");
    let data = &body["result"]["structuredContent"]["data"];
    assert_eq!(data["node.polling"]["poller"]["pollKeyVerified"], true);
    assert_eq!(data["node.polling"]["poller"]["access"], "read_only");
    assert_eq!(data["node.poller"]["signalMissing"], true);
    assert_eq!(data["node.poller"]["strippingBrokers"], json!(["broker-a"]));
    assert_eq!(
        data["node.poller"]["targets"][0]["latestReadingRequested"],
        false
    );
    assert!(data["node.poller"]["targets"][1]["latestReadingRequested"].is_null());
    assert_eq!(h.hits.load(Ordering::SeqCst), 3);
}
