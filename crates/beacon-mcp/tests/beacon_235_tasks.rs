//! Beacon 2.3.5 task workflow integration; production-shaped mock responses.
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
            "io.modelcontextprotocol/clientInfo": {"name": "sync-235-tasks", "version": "1"},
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

const OTHER: &str = "623e4567-e89b-42d3-a456-426614174005";

fn reach_data(id: &str) -> Value {
    json!({"node":{"id":id,"name":"Relay"},"since":1000,"until":2000,
        "packets":4,"hearings":7,"hashSizesUsed":[2,3],"farthestKm":18.5,
        "areas":[{"iata":"JKG","packets":4,"minHops":1,"medianHops":2,"km":18.5}],
        "directions":[],"observers":[],"hopHistogram":[]})
}

fn structured(body: &Value) -> &Value {
    assert_eq!(body["result"]["isError"], false, "{body}");
    &body["result"]["structuredContent"]
}

fn query_pairs(wire: &str) -> std::collections::BTreeMap<String, String> {
    let (_, query) = wire.split_once('?').unwrap();
    url::form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect()
}

#[tokio::test]
async fn node_reach_is_opt_in_and_uses_verified_identity_and_exact_filters() {
    let (h, _tasks) = setup_with(|path, _, _, _| {
        if path == "/api/v1/info" {
            ok(json!({"serverVersion":"2.3.5","features":{"polling":false}}))
        } else if path == format!("/api/v1/nodes/{NODE}") {
            ok(json!({"id":NODE,"name":"Relay","nodeTypeName":"repeater"}))
        } else if path == format!("/api/v1/nodes/{NODE}/reach") {
            ok(reach_data(NODE))
        } else {
            err(StatusCode::NOT_FOUND)
        }
    })
    .await;
    let ordinary = tool_call(&h.client, &h.root, "beacon_node_status", json!({"id":NODE})).await;
    assert_eq!(structured(&ordinary)["status"], "Complete");
    assert_eq!(h.hits.load(Ordering::SeqCst), 2);
    assert!(structured(&ordinary)["data"].get("node.reach").is_none());
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_node_status",
        json!({"id":NODE,"includeReach":true,"reachHours":6,"maxHops":3}),
    )
    .await;
    let data = structured(&body);
    assert_eq!(data["status"], "Complete");
    assert_eq!(data["data"]["node.reach"]["packets"], 4);
    assert_eq!(data["data"]["node.reach"]["hashSizesUsed"], json!([2, 3]));
    assert_eq!(h.hits.load(Ordering::SeqCst), 5);
    let queries = h.queries.lock().unwrap();
    let wire = queries
        .iter()
        .find(|q| q.starts_with(&format!("GET /api/v1/nodes/{NODE}/reach?")))
        .unwrap();
    assert_eq!(
        query_pairs(wire),
        std::collections::BTreeMap::from([
            ("hours".to_owned(), "6".to_owned()),
            ("maxHops".to_owned(), "3".to_owned())
        ])
    );
}

#[tokio::test]
async fn known_old_server_skips_analysis_and_preserves_ordinary_status() {
    let (h, _tasks) = setup_with(|path, _, _, _| {
        if path == "/api/v1/info" {
            ok(json!({"serverVersion":"2.3.4","features":{"polling":false}}))
        } else if path == format!("/api/v1/nodes/{NODE}") {
            ok(json!({"id":NODE,"name":"Relay"}))
        } else {
            err(StatusCode::NOT_FOUND)
        }
    })
    .await;
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_node_status",
        json!({"id":NODE,"includeReach":true}),
    )
    .await;
    let data = structured(&body);
    assert_eq!(data["status"], "Partial");
    assert_eq!(data["data"]["node"]["id"], NODE);
    assert!(data["data"].get("node.reach").is_none());
    assert_eq!(h.hits.load(Ordering::SeqCst), 2);
    let routes = tool_call(
        &h.client,
        &h.root,
        "beacon_routes",
        json!({"mode":"crossings","sideA":["JKG"],"sideB":["GOT"]}),
    )
    .await;
    assert_eq!(structured(&routes)["status"], "Unsupported");
    assert_eq!(h.hits.load(Ordering::SeqCst), 3);
    assert!(
        h.queries
            .lock()
            .unwrap()
            .iter()
            .all(|q| !q.contains("/reach") && !q.contains("/crossings"))
    );
}

#[tokio::test]
async fn carriers_and_crossings_preserve_distinct_population_and_limits() {
    let (h, _tasks) = setup_with(|path, _, _, _| {
        match path.as_str() {
            "/api/v1/info" => ok(json!({"serverVersion":"2.3.5"})),
            "/api/v1/routes/carriers" => ok(json!({"packets":12,"senders":4,"hours":8,
                "truncated":true,"carriers":[{"match":"ambiguous","hashes":["aa"],"packets":6,"share":0.5}]})),
            "/api/v1/routes/crossings" => ok(json!({"crossingPackets":21,"aToB":8,"bToA":7,
                "unclearDirection":6,"hopsRead":20,"hopsMatched":5,"hopsMatchedShare":0.25,
                "since":1000,"until":2000,"shareOf":{"repeaters":"crossingPackets"}})),
            _ => err(StatusCode::NOT_FOUND),
        }
    }).await;
    let carrier = tool_call(&h.client, &h.root, "beacon_routes",
        json!({"mode":"carriers","fromIata":["jkg","JKG","arn"],"toIata":["got"],"hours":8,"limit":5})).await;
    let c = structured(&carrier);
    assert_eq!(c["status"], "Complete");
    assert_eq!(c["data"]["route.carriers"]["truncated"], true);
    assert_eq!(
        c["data"]["route.carriers"]["carriers"][0]["match"],
        "ambiguous"
    );
    assert!(c["coverage"].as_str().unwrap().contains("truncated"));
    let cross = tool_call(
        &h.client,
        &h.root,
        "beacon_routes",
        json!({"mode":"crossings","sideA":["jkg"],"sideB":["got"],"hours":8}),
    )
    .await;
    let c = structured(&cross);
    assert_eq!(c["data"]["route.crossings"]["unclearDirection"], 6);
    assert_eq!(c["data"]["route.crossings"]["hopsMatchedShare"], 0.25);
    assert_eq!(h.hits.load(Ordering::SeqCst), 4);
    let queries = h.queries.lock().unwrap();
    let carrier = query_pairs(
        queries
            .iter()
            .find(|q| q.contains("/routes/carriers?"))
            .unwrap(),
    );
    assert_eq!(carrier.get("fromIata").map(String::as_str), Some("JKG,ARN"));
    assert_eq!(carrier.get("toIata").map(String::as_str), Some("GOT"));
    assert_eq!(carrier.get("limit").map(String::as_str), Some("5"));
    assert_eq!(carrier.get("hours").map(String::as_str), Some("8"));
    assert_eq!(carrier.len(), 4);
    let crossing = query_pairs(
        queries
            .iter()
            .find(|q| q.contains("/routes/crossings?"))
            .unwrap(),
    );
    assert_eq!(crossing.get("sideA").map(String::as_str), Some("JKG"));
    assert_eq!(crossing.get("sideB").map(String::as_str), Some("GOT"));
    assert_eq!(crossing.get("hours").map(String::as_str), Some("8"));
    assert_eq!(crossing.len(), 3);
}

#[tokio::test]
async fn inter_area_returns_partial_when_reverse_direction_unavailable() {
    let (h, _tasks) = setup_with(|path, query, _, _| match path.as_str() {
        "/api/v1/info" => ok(json!({"serverVersion":"2.3.5"})),
        "/api/v1/routes/crossings" => ok(json!({"crossingPackets":19,"aToB":10,"bToA":5,
                "unclearDirection":4,"hopsRead":12,"hopsMatched":4,"since":1000,"until":2000})),
        "/api/v1/routes/carriers" if query.contains("fromIata=JKG") => {
            ok(json!({"packets":7,"senders":3,"hours":24,"truncated":false,"carriers":[]}))
        }
        "/api/v1/routes/carriers" => err(StatusCode::UNPROCESSABLE_ENTITY),
        _ => err(StatusCode::NOT_FOUND),
    })
    .await;
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_analyze_network",
        json!({"mode":"interArea","sideA":["JKG"],"sideB":["GOT"],"hours":24}),
    )
    .await;
    let d = structured(&body);
    assert_eq!(d["status"], "Partial", "{body}");
    assert_eq!(d["data"]["route.crossings"]["crossingPackets"], 19);
    assert_eq!(d["data"]["carriersAToB"]["packets"], 7);
    assert!(d["data"].get("carriersBToA").is_none());
    assert!(
        d["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["httpStatus"] == 422)
    );
    assert_eq!(h.hits.load(Ordering::SeqCst), 4);
    let queries = h.queries.lock().unwrap();
    assert!(
        queries
            .iter()
            .any(|q| q.contains("fromIata=GOT") && q.contains("toIata=JKG"))
    );
    assert!(
        queries
            .iter()
            .any(|q| q.contains("fromIata=JKG") && q.contains("toIata=GOT"))
    );
}

#[tokio::test]
async fn reach_comparison_is_two_reads_not_a_telemetry_comparison() {
    let (h, _tasks) = setup_with(|path, _, _, _| {
        if path == "/api/v1/info" {
            ok(json!({"serverVersion":"2.3.5"}))
        } else if path == format!("/api/v1/nodes/{NODE}/reach") {
            ok(reach_data(NODE))
        } else if path == format!("/api/v1/nodes/{OTHER}/reach") {
            ok(
                json!({"node":{"id":OTHER},"packets":0,"hearings":0,"since":1001,"until":2001,
                "hashSizesUsed":[1],"areas":[],"observers":[]}),
            )
        } else {
            err(StatusCode::NOT_FOUND)
        }
    })
    .await;
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_compare",
        json!({"metric":"reach","nodeA":NODE,"nodeB":OTHER,"reachHours":12,"maxHops":2}),
    )
    .await;
    let d = structured(&body);
    assert_eq!(d["status"], "Complete");
    assert_eq!(d["data"]["reachA"]["node"]["id"], NODE);
    assert_eq!(d["data"]["reachB"]["node"]["id"], OTHER);
    assert_eq!(d["data"]["reachB"]["packets"], 0);
    assert!(d["data"]["reachB"].get("farthestKm").is_none());
    assert_eq!(h.hits.load(Ordering::SeqCst), 3);
    assert!(
        h.queries
            .lock()
            .unwrap()
            .iter()
            .filter(|q| q.contains("/reach?"))
            .all(|q| q.contains("hours=12") && q.contains("maxHops=2"))
    );
}

#[tokio::test]
async fn analysis_input_errors_do_not_contact_upstream() {
    let (h, _tasks) = setup_with(|_, _, _, _| err(StatusCode::NOT_FOUND)).await;
    for (tool, args) in [
        ("beacon_node_status", json!({"id":NODE,"reachHours":12})),
        (
            "beacon_node_status",
            json!({"id":NODE,"includeReach":true,"maxHops":64}),
        ),
        (
            "beacon_routes",
            json!({"mode":"carriers","fromIata":["arn"],"toIata":["ARN"]}),
        ),
        (
            "beacon_routes",
            json!({"mode":"carriers","fromIata":["ARN"],"toIata":["GOT"],"limit":31}),
        ),
        (
            "beacon_routes",
            json!({"mode":"crossings","sideA":["ARN"],"sideB":["GOT"],"limit":2}),
        ),
        ("beacon_routes", json!({"mode":"list","hours":8})),
        (
            "beacon_analyze_network",
            json!({"mode":"interArea","sideA":["ARN"],"sideB":["GOT"],"since":"2026-10-01T00:00:00Z"}),
        ),
        (
            "beacon_compare",
            json!({"metric":"reach","nodeA":NODE,"nodeB":OTHER,"range":"24h"}),
        ),
    ] {
        let body = tool_call(&h.client, &h.root, tool, args).await;
        assert_eq!(body["result"]["isError"], true, "{tool}: {body}");
    }
    assert_eq!(h.hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn capability_tri_state_and_observer_signal_evidence() {
    for (version, expected) in [
        ("2.3.4", json!(false)),
        ("2.3.5", json!(true)),
        ("dev", Value::Null),
    ] {
        let (h, _tasks) = setup_with(move |path, _, _, _| {
            if path == "/api/v1/info" {
                ok(json!({"serverVersion":version}))
            } else {
                err(StatusCode::NOT_FOUND)
            }
        })
        .await;
        let body = tool_call(&h.client, &h.root, "beacon_capabilities", json!({})).await;
        let d = structured(&body);
        for field in ["historicalReach", "areaCarriers", "areaCrossings"] {
            assert_eq!(d["data"]["featureSupport"][field], expected);
        }
        assert_eq!(h.hits.load(Ordering::SeqCst), 1);
    }
    let (h, _tasks) = setup_with(|path, _, _, _| {
        if path == format!("/api/v1/observers/{NODE}") {
            ok(json!({"id":NODE,"displayName":"Observer","brokers":[
                {"name":"a","stripsSignal":true},{"name":"b","stripsSignal":false},{"name":"c"}]}))
        } else if path.starts_with(&format!("/api/v1/observers/{NODE}/")) {
            ok(json!({"points":[]}))
        } else {
            err(StatusCode::NOT_FOUND)
        }
    })
    .await;
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_observer_status",
        json!({"id":NODE}),
    )
    .await;
    assert_eq!(
        structured(&body)["data"]["signalEvidence"],
        json!({"brokerCount":3,"reportedStripping":1,"reportedNotStripping":1,"unknown":1})
    );
    assert!(
        body["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("stripping RSSI/SNR")
    );
}

#[tokio::test]
async fn unknown_version_probes_and_bad_analysis_shape_is_not_zero() {
    let (h, _tasks) = setup_with(|path, _, _, _| match path.as_str() {
        "/api/v1/info" => ok(json!({"serverVersion":"dev"})),
        "/api/v1/routes/crossings" => ok(json!({"crossingPackets":0,"hopsRead":0,"hopsMatched":0})),
        "/api/v1/routes/carriers" => ok(json!({"unexpected":true})),
        _ => err(StatusCode::NOT_FOUND),
    })
    .await;
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_routes",
        json!({"mode":"crossings","sideA":["JKG"],"sideB":["GOT"]}),
    )
    .await;
    assert_eq!(
        structured(&body)["data"]["route.crossings"]["crossingPackets"],
        0
    );
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_routes",
        json!({"mode":"carriers","fromIata":["JKG"],"toIata":["GOT"]}),
    )
    .await;
    assert_eq!(structured(&body)["status"], "Unavailable");
    assert!(structured(&body)["data"].get("route.carriers").is_none());
    assert_eq!(h.hits.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn shared_hashes_are_not_no_traffic_and_wrong_identity_is_unavailable() {
    let (h, _tasks) = setup_with(|path, _, _, _| {
        if path == "/api/v1/info" {
            ok(json!({"serverVersion":"2.3.5"}))
        } else if path == format!("/api/v1/nodes/{NODE}/reach") {
            ok(json!({"node":{"id":NODE},"packets":0,"hearings":0,"hashSizesUsed":[],"notes":["Shared hashes; nothing was counted."]}))
        } else if path == format!("/api/v1/nodes/{OTHER}/reach") {
            ok(reach_data(NODE))
        } else {
            err(StatusCode::NOT_FOUND)
        }
    }).await;
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_compare",
        json!({"metric":"reach","nodeA":NODE,"nodeB":OTHER}),
    )
    .await;
    let d = structured(&body);
    assert_eq!(d["status"], "Partial", "{body}");
    assert_eq!(d["data"]["reachA"]["hashSizesUsed"], json!([]));
    assert!(d["data"].get("reachB").is_none());
    assert!(
        body["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("cannot attribute packets")
    );
    assert_eq!(h.hits.load(Ordering::SeqCst), 3);
}
