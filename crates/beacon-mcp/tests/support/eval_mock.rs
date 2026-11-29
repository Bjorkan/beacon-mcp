//! Shared strict production-shaped mock upstream + gateway setup for evals.
//! Used by `eval_regression` (deterministic integration) and `eval_model_ab`
//! (provider replay). Strict fail-closed: unmatched path/method/query -> 404.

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

pub const OK: &str = "123e4567-e89b-42d3-a456-426614174000";
pub const AB6B: &str = "223e4567-e89b-42d3-a456-426614174001";
pub const E500: &str = "323e4567-e89b-42d3-a456-426614174002";
pub const E429: &str = "423e4567-e89b-42d3-a456-426614174003";
pub const E503: &str = "523e4567-e89b-42d3-a456-426614174004";
pub const OBS: &str = "623e4567-e89b-42d3-a456-426614174005";
pub const NOTEMP: &str = "723e4567-e89b-42d3-a456-426614174006";
pub const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

// Shared across test targets; some targets only use setup()'s gateway.
#[allow(dead_code)]
pub struct Ctx {
    pub calls: Arc<AtomicUsize>,
    pub bytes: Arc<AtomicUsize>,
    pub base_url: String,
}

fn node_obj(id: &str, name: &str) -> Value {
    json!({"id": id, "name": name, "publicKey": format!("ab{}", "00".repeat(31)), "nodeTypeName": "sensor", "radio": "915,250,11",
        "iatas": [{"iata": "ARN", "lastHeard": 1793121731000u64}],
        "knownNeighborCount": 3, "lastSeen": 1793121731000u64})
}

pub async fn setup() -> (
    reqwest::Client,
    String,
    Ctx,
    CancellationToken,
    Vec<tokio::task::JoinHandle<()>>,
) {
    let calls = Arc::new(AtomicUsize::new(0));
    let bytes = Arc::new(AtomicUsize::new(0));
    let e503 = Arc::new(AtomicUsize::new(0));
    let router = Router::new().fallback(get({
        let calls = calls.clone();
        let bytes = bytes.clone();
        let e503 = e503.clone();
        move |request: axum::http::Request<Body>| {
            let calls = calls.clone();
            let bytes = bytes.clone();
            let e503 = e503.clone();
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                let uri = request.uri().to_string();
                let path = request.uri().path().to_owned();
                let query = request.uri().query().unwrap_or("").to_owned();
                let hit = |status: StatusCode, data: Value| {
                    let text = data.to_string();
                    bytes.fetch_add(text.len(), Ordering::SeqCst);
                    Response::builder()
                        .status(status)
                        .body(Body::from(text))
                        .unwrap()
                };
                // Failure injection by identity (checked before generics).
                if path == format!("/api/v1/nodes/{E429}")
                    || path.starts_with(&format!("/api/v1/nodes/{E429}/"))
                {
                    return hit(
                        StatusCode::TOO_MANY_REQUESTS,
                        json!({"error": {"code": "rate_limited"}}),
                    );
                }
                if path == format!("/api/v1/nodes/{E500}")
                    || path.starts_with(&format!("/api/v1/nodes/{E500}/"))
                {
                    return hit(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        json!({"error": {"code": "boom"}}),
                    );
                }
                if path == format!("/api/v1/nodes/{E503}/polling") {
                    let n = e503.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        return hit(
                            StatusCode::SERVICE_UNAVAILABLE,
                            json!({"error": {"code": "busy"}}),
                        );
                    }
                    return hit(
                        StatusCode::OK,
                        json!({"polled": true,
                        "poller": {"name": "obs503", "observerId": OBS, "rank": 1},
                        "standbys": [], "latestReadingAt": 1793121731000u64}),
                    );
                }
                if path.contains(UNKNOWN)
                    || path.contains(OBS) && path.starts_with("/api/v1/nodes/")
                {
                    return hit(
                        StatusCode::NOT_FOUND,
                        json!({"error": {"code": "not_found"}}),
                    );
                }
                if path.contains(OK) && path.starts_with("/api/v1/observers/") {
                    return hit(
                        StatusCode::NOT_FOUND,
                        json!({"error": {"code": "not_found"}}),
                    );
                }
                // Node AB6B: unpolled (null claim), telemetry present.
                if path == format!("/api/v1/nodes/{AB6B}/polling") {
                    return hit(
                        StatusCode::OK,
                        json!({"polled": false, "poller": null,
                        "standbys": [], "latestReadingAt": null}),
                    );
                }
                if path == format!("/api/v1/nodes/{AB6B}/poller") {
                    return hit(
                        StatusCode::OK,
                        json!({"claim": null, "readings24h": 0, "targets": []}),
                    );
                }
                if path == format!("/api/v1/nodes/{NOTEMP}/telemetry") {
                    return hit(
                        StatusCode::OK,
                        json!({"interval": "1h", "range": "24h",
                        "polled": false, "points": [], "untrustedReadings": 0}),
                    );
                }
                if path.ends_with("/telemetry") && path.starts_with("/api/v1/nodes/") {
                    return hit(
                        StatusCode::OK,
                        json!({"interval": "1h", "range": "24h", "polled": true,
                        "points": [{"t": 1793121731000u64, "batteryMv": 4100, "temperatureC": 21.5,
                            "readings": 42, "counterSpanSecs": 3600}],
                        "untrustedReadings": 0}),
                    );
                }
                if path.ends_with("/polling") && path.starts_with("/api/v1/nodes/") {
                    return hit(
                        StatusCode::OK,
                        json!({"polled": true,
                        "poller": {"name": "obs", "observerId": OBS, "rank": 1},
                        "standbys": [], "latestReadingAt": 1793121731000u64}),
                    );
                }
                if path.ends_with("/poller") && path.starts_with("/api/v1/nodes/") {
                    return hit(
                        StatusCode::OK,
                        json!({"claim": null, "readings24h": 0, "targets": []}),
                    );
                }
                if path.ends_with("/activity") && path.starts_with("/api/v1/nodes/") {
                    return hit(
                        StatusCode::OK,
                        json!({"range": "24h",
                        "points": [{"t": 1793121731000u64, "heard": 7}]}),
                    );
                }
                if path.ends_with("/neighbors") && path.starts_with("/api/v1/nodes/") {
                    return hit(StatusCode::OK, json!([]));
                }
                if path.starts_with("/api/v1/nodes/")
                    && !path.contains('?')
                    && path.matches('/').count() == 4
                {
                    return hit(StatusCode::OK, node_obj(OK, "Kalle"));
                }
                if path == "/api/v1/nodes" {
                    if query.contains("Kalle") {
                        return hit(
                            StatusCode::OK,
                            json!({"items": [node_obj(OK, "Kalle"), node_obj(AB6B, "Kalle")]}),
                        );
                    }
                    if query.contains("name=") {
                        return hit(StatusCode::OK, json!({"items": []}));
                    }
                    return hit(
                        StatusCode::OK,
                        json!({"items": [node_obj(OK, "Kalle")], "pageCursor": null}),
                    );
                }
                if path.starts_with("/api/v1/observers/")
                    && !path.ends_with("/directory")
                    && path.matches('/').count() == 4
                {
                    return hit(StatusCode::OK, json!({"id": OBS, "status": "online"}));
                }
                if path == "/api/v1/routes/search" {
                    // Explicit from/to segment search (analyze_link workaround).
                    if query.contains("from=") {
                        return hit(
                            StatusCode::OK,
                            json!({"items": [{"hash": "aabbccdd", "direction": "out"}]}),
                        );
                    }
                    if query.contains("aabb") && !query.contains("aabbccdd") {
                        return hit(
                            StatusCode::OK,
                            json!({"items": [{"hash": "aabb01"}, {"hash": "aabb02"}]}),
                        );
                    }
                    return hit(
                        StatusCode::OK,
                        json!({"items": [{"hash": "aabbccdd", "direction": "out"}]}),
                    );
                }
                // Packet search: production page shape (PacketPage).
                if path == "/api/v1/packets" {
                    return hit(
                        StatusCode::OK,
                        json!({"items": [{
                        "packetHash": "aabbccddeeff0011",
                        "firstHeardAt": 1793121731000u64, "lastHeardAt": 1793121731000u64,
                        "observationCount": 3, "payloadType": 2, "payloadTypeName": "advert",
                        "routeType": 1, "routeTypeName": "flood", "scope": "#bc",
                        "summary": "advert Kalle"}], "hasMore": false}),
                    );
                }
                // Message search: production object shape.
                if path == "/api/v1/messages" {
                    return hit(StatusCode::OK, json!({"items": [], "hasMore": false}));
                }
                // Observer companions: production shapes.
                if path.ends_with("/telemetry") && path.starts_with("/api/v1/observers/") {
                    return hit(
                        StatusCode::OK,
                        json!({"interval": "1h", "range": "24h", "points": []}),
                    );
                }
                if path.ends_with("/activity") && path.starts_with("/api/v1/observers/") {
                    return hit(
                        StatusCode::OK,
                        json!({"range": "24h", "interval": "1h",
                        "points": [], "payloadTypes": []}),
                    );
                }
                // Network overview (network_status, compare_regions): StatsOverview.
                if path == "/api/v1/stats/overview" {
                    return hit(
                        StatusCode::OK,
                        json!({"activeIatas": 2, "activeObservers": 1,
                        "since": 1793035331000u64, "totalObservations": 14732, "totalPackets": 128,
                        "until": 1793121731000u64, "windowHours": 24}),
                    );
                }
                // analyze_network default mode topNodes: bare JSON array upstream.
                if path == "/api/v1/stats/top-nodes" {
                    return hit(
                        StatusCode::OK,
                        json!([{"iata": "ARN",
                        "lastHeard": 1793121731000u64, "nodeId": OK, "nodeName": "Kalle",
                        "nodeType": 1, "nodeTypeName": "sensor", "observationCount": 14732}]),
                    );
                }
                // Route/trace lists are bare JSON arrays upstream.
                if path == "/api/v1/routes" || path == "/api/v1/traces" {
                    return hit(StatusCode::OK, json!([]));
                }
                // Polling overview reads the observer directory (paged object).
                if path == "/api/v1/observers/directory" {
                    return hit(StatusCode::OK, json!({"items": [], "pageCursor": null}));
                }
                if path == "/api/v1/info" {
                    // Production shape incl. the null-minimums quirk.
                    return hit(
                        StatusCode::OK,
                        json!({"serverVersion": "2.3.0",
                        "minAppVersion": null, "minWebVersion": null}),
                    );
                }
                if path == "/api/v1/iatas" {
                    let items: Vec<Value> = [
                        "ARN", "GOT", "MMX", "OSL", "CPH", "HEL", "AES", "BGO", "TRD", "SVG",
                        "UME", "LPI",
                    ]
                    .iter()
                    .map(|c| json!({"iata": c}))
                    .collect();
                    return hit(StatusCode::OK, json!({"iatas": items}));
                }
                // Strict fail-closed: every unmatched path/method/query is an
                // explicit 404, never a 200 fallback. Scenarios must only
                // touch explicitly mocked production shapes above (plus the
                // class handlers above); anything else fails loudly here.
                let _ = uri;
                hit(
                    StatusCode::NOT_FOUND,
                    json!({"error": {"code": "not_found"}}),
                )
            }
        }
    }));
    // Test-only reset endpoint on the loopback mock, never on the gateway.
    let router = router.route(
        "/__eval_reset",
        axum::routing::post({
            let calls = calls.clone();
            let bytes = bytes.clone();
            let e503 = e503.clone();
            move || {
                let calls = calls.clone();
                let bytes = bytes.clone();
                let e503 = e503.clone();
                async move {
                    calls.store(0, Ordering::SeqCst);
                    bytes.store(0, Ordering::SeqCst);
                    e503.store(0, Ordering::SeqCst);
                    StatusCode::NO_CONTENT
                }
            }
        }),
    );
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
        Ctx {
            calls,
            bytes,
            base_url: base,
        },
        token,
        vec![backend, front],
    )
}
