//! R16 directional analysis, scope filtering, failure taxonomy.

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
            "io.modelcontextprotocol/clientInfo": {"name": "r16", "version": "1"},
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
    handler: impl Fn(String, String) -> Response<Body> + Clone + Send + Sync + 'static,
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
                handler(path, query)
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

// AC1: three modes differ; either issues both upstream reads.
#[tokio::test]
async fn r16_three_modes_differ() {
    let (h, _t) = setup_with(|path, query| {
        if path == "/api/v1/routes/search" {
            // Asymmetric: A->B has segments, B->A empty.
            if query.contains("from=aabb") && query.contains("to=ccdd") {
                return ok(json!({"items": [{"hash": "aabbccdd", "direction": "out"}]}));
            }
            return ok(json!({"items": []}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let out = tool_call(
        &h.client,
        &h.root,
        "beacon_analyze_link",
        json!({"from": "aabb", "to": "ccdd", "direction": "out"}),
    )
    .await;
    assert_eq!(
        out["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{out}"
    );
    let inn = tool_call(
        &h.client,
        &h.root,
        "beacon_analyze_link",
        json!({"from": "aabb", "to": "ccdd", "direction": "in"}),
    )
    .await;
    assert_eq!(
        inn["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{inn}"
    );
    let before = h.hits.load(Ordering::SeqCst);
    let either = tool_call(
        &h.client,
        &h.root,
        "beacon_analyze_link",
        json!({"from": "aabb", "to": "ccdd", "direction": "either"}),
    )
    .await;
    assert_eq!(
        either["result"]["structuredContent"]["status"],
        json!("Complete"),
        "{either}"
    );
    // Both directions hit upstream in one MCP call.
    let new_hits = h.hits.load(Ordering::SeqCst) - before;
    assert!(
        new_hits >= 2,
        "either must issue both reads, got {new_hits}: {either}"
    );
    let qs = h.queries.lock().unwrap().join("\n");
    assert!(qs.contains("from=aabb") && qs.contains("to=ccdd"), "{qs}");
    assert!(qs.contains("from=ccdd") && qs.contains("to=aabb"), "{qs}");
    // Data kept per direction, not merged.
    let data = &either["result"]["structuredContent"]["data"];
    assert!(
        data.get("out").is_some() && data.get("in").is_some(),
        "{either}"
    );
    // out vs in vs either differ on asymmetric fixture.
    assert_ne!(
        serde_json::to_string(&out["result"]["structuredContent"]["data"]).unwrap(),
        serde_json::to_string(&inn["result"]["structuredContent"]["data"]).unwrap()
    );
}

// AC2: either with one direction failing → Partial, usable kept.
#[tokio::test]
async fn r16_either_partial_on_one_failure() {
    let (h, _t) = setup_with(|path, query| {
        if path == "/api/v1/routes/search" {
            if query.contains("from=aabb") {
                return ok(json!({"items": [{"hash": "aabbccdd"}]}));
            }
            return err(StatusCode::NOT_FOUND);
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let either = tool_call(
        &h.client,
        &h.root,
        "beacon_analyze_link",
        json!({"from": "aabb", "to": "ccdd", "direction": "either"}),
    )
    .await;
    assert_eq!(
        either["result"]["structuredContent"]["status"],
        json!("Partial"),
        "one direction usable must be Partial, not NotFound/Complete: {either}"
    );
    assert!(
        either["result"]["structuredContent"]["data"]
            .get("out")
            .is_some(),
        "{either}"
    );
}

// AC4/AC5: scope isolated, case-sensitive, missing vs zero vs truncated.
#[tokio::test]
async fn r16_scope_isolated_honest() {
    let (h, _t) = setup_with(|path, _| {
        if path == "/api/v1/stats/overview" {
            return ok(json!({"activeIatas": 1, "activeObservers": 1,
                "since": 1u64, "totalObservations": 10, "totalPackets": 5,
                "until": 2u64, "windowHours": 24}));
        }
        if path == "/api/v1/stats/scopes" {
            return ok(json!([
                {"name": "#bc", "packetCount": 5},
                {"name": "#BC", "packetCount": 0},
                {"name": "#other", "packetCount": 3}
            ]));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    // Exact case-sensitive match: #bc isolated (count 5), not whole array, not #BC.
    let body = tool_call(
        &h.client,
        &h.root,
        "beacon_network_status",
        json!({"iatas": ["ARN"], "scope": "#bc"}),
    )
    .await;
    let data = &body["result"]["structuredContent"]["data"];
    assert_eq!(data["areaStats"]["totalPackets"], 5);
    assert!(data.get("totalPackets").is_none());
    assert_eq!(data["scopeStats"]["stats"]["packetCount"], 5);
    assert_eq!(data["scopeStats"]["isolated"], true);
    let sc = serde_json::to_string(&data["scopeStats"]).unwrap();
    assert!(sc.contains("#bc"), "{body}");
    assert!(
        !sc.contains("#other"),
        "area overview must not leak as scope value: {body}"
    );
    // Uppercase variant matches the zero-count entry, reported as zero (not missing).
    let zero = tool_call(
        &h.client,
        &h.root,
        "beacon_network_status",
        json!({"iatas": ["ARN"], "scope": "#BC"}),
    )
    .await;
    let data = &zero["result"]["structuredContent"]["data"];
    assert_eq!(data["scopeStats"]["stats"]["packetCount"], 0);
    assert_eq!(data["scopeStats"]["isolated"], true);
    assert_eq!(data["areaStats"]["totalPackets"], 5);
    assert!(data.get("totalPackets").is_none());
    // Absent name on complete array → missing (not zero), with warning.
    let missing = tool_call(
        &h.client,
        &h.root,
        "beacon_network_status",
        json!({"iatas": ["ARN"], "scope": "#missing"}),
    )
    .await;
    let data = &missing["result"]["structuredContent"]["data"];
    assert_eq!(data["scopeStats"]["stats"], Value::Null);
    assert_eq!(data["scopeStats"]["isolated"], false);
    assert_eq!(data["areaStats"]["totalPackets"], 5);
    assert!(data.get("totalPackets").is_none());
    let mtext = serde_json::to_string(&missing).unwrap();
    assert!(
        mtext.contains("missing") || mtext.contains("absent"),
        "{missing}"
    );
    assert!(
        !mtext.contains("\"count\": 5"),
        "missing must not present other scope counts: {missing}"
    );
}

// AC6: polling 404 + 503 mix is never NotFound.
#[tokio::test]
async fn r16_polling_mixed_errors_never_notfound() {
    let id = "123e4567-e89b-42d3-a456-426614174000";
    let (h, _t) = setup_with(move |path, _| {
        if path == "/api/v1/info" {
            return ok(json!({"serverVersion": "2.3.0"}));
        }
        if path == format!("/api/v1/nodes/{id}/polling") {
            return err(StatusCode::NOT_FOUND);
        }
        if path == format!("/api/v1/nodes/{id}/poller") {
            return err(StatusCode::SERVICE_UNAVAILABLE);
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let body = tool_call(&h.client, &h.root, "beacon_polling", json!({"id": id})).await;
    assert_ne!(
        body["result"]["structuredContent"]["status"],
        json!("NotFound"),
        "404+503 mix must not be proven absence: {body}"
    );
    // Both 404 → NotFound is still honest.
    let (h2, _t2) = setup_with(move |path, _| {
        if path == "/api/v1/info" {
            return ok(json!({"serverVersion": "2.3.0"}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let both404 = tool_call(&h2.client, &h2.root, "beacon_polling", json!({"id": id})).await;
    assert_eq!(
        both404["result"]["structuredContent"]["status"],
        json!("NotFound"),
        "{both404}"
    );
}

#[tokio::test]
async fn explicit_message_summary_omits_only_content() {
    let (h, _t) = setup_with(|path, _| {
        let row = json!({"id": 123, "packetHash": "abcdef0123456789", "channelHash": "11",
            "senderName": "example", "sentAt": 1793121731000u64, "content": "test message",
            "observationCount": 2, "scope": null, "scopeStatus": "unknown"});
        match path.as_str() {
            "/api/v1/messages" => ok(json!({"items": [row], "hasMore": false})),
            "/api/v1/messages/backfill" => ok(json!([row])),
            _ => err(StatusCode::NOT_FOUND),
        }
    })
    .await;
    for backfill in [false, true] {
        let mut args = if backfill {
            json!({"afterId": 10})
        } else {
            json!({})
        };
        let default = tool_call(&h.client, &h.root, "beacon_messages", args.clone()).await;
        assert_eq!(
            default["result"]["structuredContent"]["data"]["items"][0]["content"], "test message",
            "{default}"
        );
        for detail in ["summary", "standard", "full"] {
            args["detail"] = json!(detail);
            let result = tool_call(&h.client, &h.root, "beacon_messages", args.clone()).await;
            let data = &result["result"]["structuredContent"]["data"];
            assert_eq!(data["items"][0]["id"], 123, "{result}");
            assert_eq!(data["items"][0]["packetHash"], "abcdef0123456789");
            if detail == "summary" {
                assert!(data["items"][0].get("content").is_none());
                assert_eq!(data["projection"]["omittedFields"], json!(["content"]));
            } else {
                assert_eq!(data["items"][0]["content"], "test message");
            }
        }
    }
}

#[tokio::test]
async fn regional_comparison_detail_does_not_pollute_domain_arguments() {
    let (h, _t) = setup_with(|path, _| {
        if path == "/api/v1/stats/overview" {
            return ok(json!({"activeIatas": 1, "totalPackets": 5}));
        }
        err(StatusCode::NOT_FOUND)
    })
    .await;
    let valid = tool_call(
        &h.client,
        &h.root,
        "beacon_compare",
        json!({"iataA": "ARN", "iataB": "JKG", "detail": "summary"}),
    )
    .await;
    assert_eq!(
        valid["result"]["structuredContent"]["status"], "Complete",
        "{valid}"
    );
    let before = h.hits.load(Ordering::SeqCst);
    let same = tool_call(
        &h.client,
        &h.root,
        "beacon_compare",
        json!({"iataA": "ARN", "iataB": "arn", "detail": "summary"}),
    )
    .await;
    assert!(
        same.to_string()
            .contains("iataA and iataB must be different"),
        "{same}"
    );
    assert_eq!(h.hits.load(Ordering::SeqCst), before);
}
