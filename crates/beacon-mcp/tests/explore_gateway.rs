//! PR06 gateway tests: list/describe/execute, rejections with zero upstream calls.
//! Offline; mock upstream counts fetches to prove pre-network rejection.

use axum::{
    Router,
    body::Body,
    http::{Response, StatusCode},
    routing::get,
};
use beacon_api::client::BeaconClient;
use beacon_mcp::server;
use beacon_workflows::explore;
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

const UUID: &str = "123e4567-e89b-42d3-a456-426614174000";

async fn mock_backend() -> (BeaconClient, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let router = Router::new().fallback(get({
        let calls = calls.clone();
        move |request: axum::http::Request<Body>| {
            let calls = calls.clone();
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                let path = request.uri().path().to_owned();
                // Realistic minimal shapes so legacy typed handlers succeed:
                // array_page endpoints need top-level arrays, page() accepts
                // arrays, object endpoints accept objects.
                let data = if path.contains("/ws-ticket") {
                    json!({"ticket": "x"})
                } else if path.contains("telemetry/latest") {
                    json!({"items": [], "generatedAt": "2026-01-01T00:00:00Z"})
                } else if path.contains("neighbors")
                    || path.contains("observations")
                    || path.contains("directory")
                    || path.contains("adverts")
                    || path.contains("backfill")
                    || path.contains("/messages")
                    || path.contains("routes/search")
                    || path.contains("routes/cross")
                    || path == "/api/v1/traces"
                    || path == "/api/v1/iatas"
                    || path == "/api/v1/regions"
                    || path == "/api/v1/brokers"
                    || path == "/api/v1/brokers/sources"
                    || path == "/api/v1/scopes"
                    || path == "/api/v1/nodes"
                    || path == "/api/v1/observers"
                    || path == "/api/v1/packets"
                    || path == "/api/v1/messages"
                    || path == "/api/v1/channels"
                    || path == "/api/v1/routes"
                    || path == "/api/v1/traces"
                    || path.contains("top-")
                    || path.contains("clock-drift")
                    || path.contains("node-types")
                    || path.contains("radio-presets")
                    || path.contains("payload-breakdown")
                    || path.contains("observation-stats")
                    || path.contains("scope-stats")
                    || (path.contains("/stats/")
                        && !(path.contains("overview")
                            || path.contains("series")
                            || path.contains("comparison")
                            || path.contains("signal")
                            || path.contains("path")))
                {
                    json!([])
                } else {
                    json!({"ok": true, "path": path})
                };
                Response::builder()
                    .status(StatusCode::OK)
                    .body(Body::from(data.to_string()))
                    .unwrap()
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (
        BeaconClient::new(
            base.parse().unwrap(),
            Duration::from_secs(2),
            Duration::from_secs(2),
        )
        .unwrap(),
        calls,
        task,
    )
}

fn args_for(key: &str) -> Value {
    match key {
        "server.info" | "broker.list" | "broker.sources" => json!({}),
        "iata.get" | "iata.border" => json!({"iata": "ARN"}),
        "region.get" => json!({"regionId": 3}),
        "scope.get" => json!({"scope": "public"}),
        "node.get" => json!({"id": UUID}),
        "node.activity" => json!({"id": UUID, "range": "24h"}),
        "node.neighbors" => json!({"id": UUID}),
        "node.reach" => json!({"id": UUID, "hours": 24}),
        "route.carriers" => json!({"fromIata": ["ARN"], "toIata": ["GOT"]}),
        "route.crossings" => json!({"sideA": ["ARN"], "sideB": ["GOT"]}),
        "node.observations" => json!({"id": UUID}),
        "node.poller" => json!({"id": UUID}),
        "node.polling" => json!({"id": UUID}),
        "node.telemetry" => json!({"id": UUID}),
        "node.telemetry_latest" => json!({}),
        "observer.get" => json!({"id": UUID}),
        "observer.activity" => json!({"id": UUID}),
        "observer.adverts" => json!({"id": UUID}),
        "observer.telemetry" => json!({"id": UUID}),
        "observer.directory" => json!({"limit": 2}),
        "packet.get" => json!({"hash": "aabbccddeeff0011"}),
        "packet.backfill" => json!({"afterObservationId": 1, "limit": 2}),
        "message.backfill" => json!({"afterId": 1, "limit": 2}),
        "trace.get" => json!({"tag": "abcdef01"}),
        "channel.get" => json!({"id": 25}),
        "channel.messages" => json!({"id": 25}),
        "route.observations" => {
            json!({"iata": "ARN", "pathKey": "0123456789abcdef0123456789abcdef"})
        }
        "route.search" => json!({"from": "aabb", "to": "ccdd"}),
        "route.cross" => json!({"fromHash": "aabb", "toHash": "ccdd"}),
        "stats.overview" => json!({}),
        "stats.top_advertisers" => json!({"sort": "flood", "limit": 2}),
        "stats.series" => json!({"since": "2026-10-01T00:00:00Z", "until": "2026-10-02T00:00:00Z"}),
        "stats.observer_comparison" => {
            json!({"observerA": UUID, "observerB": "623e4567-e89b-42d3-a456-426614174005", "since": "2026-10-01T00:00:00Z", "until": "2026-10-02T00:00:00Z"})
        }
        "stats.path_stats" => {
            json!({"since": "2026-10-01T00:00:00Z", "until": "2026-10-02T00:00:00Z"})
        }
        "stats.signal" => json!({"since": "2026-10-01T00:00:00Z", "until": "2026-10-02T00:00:00Z"}),
        _ => json!({"limit": 2}),
    }
}

#[tokio::test]
async fn all_57_reads_reachable_through_execute() {
    let (client, calls, task) = mock_backend().await;
    let mut reached = 0;
    for entry in beacon_api::registry::REGISTRY {
        let result = explore::execute(&client, entry.key, args_for(entry.key)).await;
        assert!(result.is_ok(), "{}: {:?}", entry.key, result.err());
        let value = result.unwrap();
        assert_eq!(value["key"], entry.key);
        assert!(value.get("data").is_some(), "{} missing data", entry.key);
        reached += 1;
    }
    assert_eq!(reached, 57);
    assert!(calls.load(Ordering::SeqCst) >= 57);
    task.abort();
}

#[tokio::test]
async fn published_expert_examples_execute_through_typed_handlers() {
    let (client, calls, task) = mock_backend().await;
    for entry in beacon_api::registry::REGISTRY {
        let description = explore::describe(entry.key).unwrap();
        let args = serde_json::from_str(description["example"].as_str().unwrap()).unwrap();
        let result = explore::execute(&client, entry.key, args).await;
        assert!(result.is_ok(), "{}: {:?}", entry.key, result.err());
    }
    assert!(calls.load(Ordering::SeqCst) >= 57);
    task.abort();
}

#[tokio::test]
async fn rejections_happen_before_network() {
    let (client, calls, task) = mock_backend().await;
    let before = calls.load(Ordering::SeqCst);
    assert!(
        explore::execute(&client, "no.such", json!({}))
            .await
            .is_err()
    );
    assert!(
        explore::execute(&client, "node.get", json!({"id": "../admin"}))
            .await
            .is_err()
    );
    // Prohibited: WsTicket never listable/describable/executable (not in registry).
    assert!(beacon_api::registry::find_by_key("ws.ticket").is_none());
    assert!(explore::describe("ws.ticket").is_err());
    for operation in ["iata.get", "iata.border", "scope.get", "region.get"] {
        assert!(
            explore::execute(&client, operation, json!({"id": "ARN"}))
                .await
                .is_err()
        );
    }
    for operation in ["channel.get", "channel.messages"] {
        assert!(
            explore::execute(&client, operation, json!({"id": 25, "channelID": 26}))
                .await
                .is_err()
        );
    }
    assert!(explore::list(None, 51, None).is_err());
    assert_eq!(calls.load(Ordering::SeqCst), before);
    task.abort();
}

#[tokio::test]
async fn gateway_serves_through_mcp_with_legacy_catalog_retained() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", listener.local_addr().unwrap());
    let token = CancellationToken::new();
    let (client, _, backend_task) = mock_backend().await;
    let app = server::router(token.clone(), client);
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let http = reqwest::Client::new();
    let call = |name: &'static str, arguments: Value| {
        let http = http.clone();
        let root = root.clone();
        async move {
            let body: Value = http
                .post(&root)
                .header("Accept", "application/json, text/event-stream")
                .header("MCP-Protocol-Version", "2026-07-28")
                .header("Mcp-Method", "tools/call")
                .header("Mcp-Name", name)
                .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
                    "name": name, "arguments": arguments, "_meta": {
                        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                        "io.modelcontextprotocol/clientInfo": {"name": "explore-test", "version": "1"},
                        "io.modelcontextprotocol/clientCapabilities": {}
                    }
                }}))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            body["result"].clone()
        }
    };
    // No-prerequisite direct execute first.
    let direct = call(
        "beacon_explore",
        json!({"mode": "execute", "operation": "server.info", "args": {}}),
    )
    .await;
    assert_eq!(direct["isError"], json!(false));
    // PR07: legacy 55 removed; new unified tool serves the same upstream.
    let legacy = call("beacon_get_server_info", json!({})).await;
    assert_eq!(legacy["isError"], true);
    let unified = call("beacon_capabilities", json!({})).await;
    assert_eq!(unified["isError"], json!(false));
    token.cancel();
    task.abort();
    backend_task.abort();
}

#[tokio::test]
async fn explore_continuation_preserves_numeric_and_compound_cursors() {
    let upstream = Router::new().fallback(get(|request: axum::http::Request<Body>| async move {
        let uri = request.uri();
        let query = uri.query().unwrap_or_default();
        let data = match uri.path() {
            "/api/v1/nodes" if !query.contains("cursor=") => {
                json!({"items": [{"id": UUID}], "hasMore": true, "nextCursor": 42})
            }
            "/api/v1/nodes" if query.contains("cursor=42") => {
                json!({"items": [], "hasMore": false})
            }
            "/api/v1/routes" if !query.contains("cursor=") => {
                json!([{"id": 7, "lastSeen": 42}])
            }
            "/api/v1/routes" if query.contains("cursor=42") && query.contains("cursorId=7") => {
                json!([])
            }
            "/api/v1/traces" if !query.contains("cursor=") => {
                json!([{"traceTag": "abcdef01", "lastHeardAt": 42}])
            }
            "/api/v1/traces"
                if query.contains("cursor=42") && query.contains("cursorTag=abcdef01") =>
            {
                json!([])
            }
            _ => {
                return Response::builder()
                    .status(StatusCode::BAD_REQUEST)
                    .body(Body::empty())
                    .unwrap();
            }
        };
        Response::builder()
            .status(StatusCode::OK)
            .body(Body::from(data.to_string()))
            .unwrap()
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let backend = tokio::spawn(async move { axum::serve(listener, upstream).await.unwrap() });
    let client = BeaconClient::new(
        base.parse().unwrap(),
        Duration::from_secs(2),
        Duration::from_secs(2),
    )
    .unwrap();
    let tools = explore::ExploreTools::new(client);
    for operation in ["node.search", "route.list", "trace.search"] {
        let first = tools
            .execute(
                "beacon_explore",
                Some(
                    json!({"mode": "execute", "operation": operation, "args": {"limit": 1}})
                        .as_object()
                        .unwrap()
                        .clone(),
                ),
            )
            .await
            .unwrap();
        let continuation = first["continuation"].as_str().expect(operation);
        let replay = tools
            .execute(
                "beacon_explore",
                Some(json!({"mode": "execute", "operation": operation, "args": {"limit": 1}, "continuation": continuation})
                    .as_object().unwrap().clone()),
            )
            .await
            .unwrap();
        assert_eq!(replay["data"]["items"], json!([]), "{operation}: {replay}");
        assert!(replay.get("continuation").is_none());
    }
    backend.abort();
}

#[tokio::test]
async fn discovery_rejects_unknown_categories_without_upstream_reads() {
    let (client, calls, task) = mock_backend().await;
    let tools = explore::ExploreTools::new(client);
    for category in ["messages", "not-a-category"] {
        let error = tools
            .execute(
                "beacon_explore",
                Some(
                    json!({"mode": "list", "category": category})
                        .as_object()
                        .unwrap()
                        .clone(),
                ),
            )
            .await
            .unwrap_err();
        assert!(error.message.contains("unknown discovery category"));
        assert!(error.message.contains("message"));
    }
    for category in explore::categories() {
        let result = explore::list(Some(category), 50, None).unwrap();
        assert!(result["count"].as_u64().unwrap() > 0, "{category}");
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    task.abort();
}
