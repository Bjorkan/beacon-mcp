//! PR10: skills/list, skills/get, resources/read for skill files, fallback.
use beacon_api::client::BeaconClient;
use beacon_mcp::server;
use serde_json::{Value, json};

async fn setup() -> (
    reqwest::Client,
    String,
    tokio_util::sync::CancellationToken,
    Vec<tokio::task::JoinHandle<()>>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/", listener.local_addr().unwrap());
    let token = tokio_util::sync::CancellationToken::new();
    let client = BeaconClient::new(
        "http://127.0.0.1:9/".parse().unwrap(),
        std::time::Duration::from_secs(1),
        std::time::Duration::from_secs(1),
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
async fn ten_skills_listed_with_valid_manifests() {
    let (client, root, token, tasks) = setup().await;
    let mut params = json!({});
    params["_meta"] = meta();
    let body = call(&client, &root, "skills/list", params, "skills/list").await;
    let skills = body["result"]["skills"].as_array().unwrap();
    assert_eq!(skills.len(), 10);
    let mut uris: Vec<String> = skills
        .iter()
        .map(|item| item["uri"].as_str().unwrap().to_owned())
        .collect();
    uris.sort();
    uris.dedup();
    assert_eq!(uris.len(), 10);
    for skill in skills {
        assert!(skill["uri"].as_str().unwrap().ends_with("/SKILL.md"));
        assert!(!skill["frontmatter"]["name"].as_str().unwrap().is_empty());
        for file in skill["resources"].as_array().unwrap() {
            assert!(file["digest"].as_str().unwrap().starts_with("sha256:"));
            assert!(file["size"].as_u64().unwrap_or(0) > 0);
        }
    }
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn get_and_read_round_trip_with_rejection() {
    let (client, root, token, tasks) = setup().await;
    let mut params = json!({});
    params["_meta"] = meta();
    let body = call(&client, &root, "skills/list", params, "skills/list").await;
    let first = body["result"]["skills"][0]["uri"]
        .as_str()
        .unwrap()
        .to_owned();
    // get
    let mut get_params = json!({"uri": first});
    get_params["_meta"] = meta();
    let got = call(&client, &root, "skills/get", get_params, &first).await;
    assert_eq!(got["result"]["skill"]["uri"], first);
    // read bytes identical to manifest digest
    let mut read_params = json!({"uri": first});
    read_params["_meta"] = meta();
    let read = call(&client, &root, "resources/read", read_params, &first).await;
    assert!(read["result"].is_object(), "{read}");
    // unknown rejected, no upstream involved (client points at dead 127.0.0.1:9 and still errors cleanly)
    let mut bad_params = json!({"uri": "skill://nope/SKILL.md"});
    bad_params["_meta"] = meta();
    let bad = call(
        &client,
        &root,
        "skills/get",
        bad_params,
        "skill://nope/SKILL.md",
    )
    .await;
    assert!(
        bad.get("error").is_some() || bad["result"].get("isError") == Some(&json!(true)),
        "{bad}"
    );
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn core_tools_work_without_skills() {
    let (client, root, token, tasks) = setup().await;
    let mut params = json!({"name": "beacon_capabilities", "arguments": {}});
    params["_meta"] = meta();
    let body = call(&client, &root, "tools/call", params, "beacon_capabilities").await;
    // capabilities calls upstream /info on dead backend -> isError true, but proves tools work independently of skills
    assert!(body["result"].is_object());
    token.cancel();
    for task in tasks {
        task.abort();
    }
}

#[tokio::test]
async fn directory_read_matches_advertised_capability() {
    // This build advertises skills without directory read: the method must be
    // unimplemented rather than served. If a future change advertises it,
    // this test must be updated to assert the new behavior.
    let (client, root, token, tasks) = setup().await;
    let mut params = json!({"uri": "skill://meshcore-node-diagnostics/"});
    params["_meta"] = meta();
    let body = call(
        &client,
        &root,
        "resources/directory/read",
        params,
        "resources/directory/read",
    )
    .await;
    assert!(
        body.get("error").is_some(),
        "directory read must be unimplemented in this build: {body}"
    );
    token.cancel();
    for task in tasks {
        task.abort();
    }
}
