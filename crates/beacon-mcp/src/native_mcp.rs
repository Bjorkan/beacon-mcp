//! Best-effort detection of the native Beacon MCP migration target.
//! This fixed, read-only protocol probe is separate from the public REST tools.
use serde_json::{Value, json};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio_util::sync::CancellationToken;
use url::Url;

const PROBE_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_RESPONSE_BYTES: usize = 128 * 1024;

pub struct NativeMcp {
    endpoint: Url,
    available: AtomicBool,
}

impl NativeMcp {
    pub fn new(base: &Url) -> Self {
        // Beacon serves native MCP on the origin's /mcp, like its /ws route.
        let mut endpoint = base.clone();
        endpoint.set_path("/mcp");
        endpoint.set_query(None);
        endpoint.set_fragment(None);
        Self {
            endpoint,
            available: AtomicBool::new(false),
        }
    }

    /// The URL is advertised only after a successful unauthenticated probe.
    pub fn verified_endpoint(&self) -> Option<&Url> {
        self.available
            .load(Ordering::Relaxed)
            .then_some(&self.endpoint)
    }

    pub async fn refresh(&self) {
        self.available
            .store(self.probe().await.is_some(), Ordering::Relaxed);
    }

    /// One immediate check, then at most one check per interval per process.
    /// No client requests, health checks or ordinary tools wait for the probe.
    pub async fn run(&self, shutdown: CancellationToken) {
        let mut interval = tokio::time::interval(PROBE_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => break,
                _ = interval.tick() => {
                    tokio::select! {
                        _ = shutdown.cancelled() => break,
                        _ = self.refresh() => {}
                    }
                }
            }
        }
    }

    async fn probe(&self) -> Option<()> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(PROBE_TIMEOUT)
            .build()
            .ok()?;
        let mut response = http
            .post(self.endpoint.clone())
            .header(
                reqwest::header::ACCEPT,
                "application/json, text/event-stream",
            )
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/list",
                "params": {}
            }))
            .send()
            .await
            .ok()?;
        if response.status() != reqwest::StatusCode::OK
            || response
                .content_length()
                .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
        {
            return None;
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if chunk.len() > MAX_RESPONSE_BYTES - body.len() {
                return None;
            }
            body.extend_from_slice(&chunk);
        }
        let value: Value = serde_json::from_slice(&body).ok()?;
        if value["jsonrpc"] != "2.0" || value["id"] != 1 || value.get("error").is_some() {
            return None;
        }
        let tools = value["result"]["tools"].as_array()?;
        // These native Beacon v2.3.5 tools distinguish it from the standalone
        // gateway and generic MCP servers. Never forward upstream tool text.
        for name in ["beacon_get_node", "beacon_get_server_info"] {
            if !tools.iter().any(|tool| tool["name"] == name) {
                return None;
            }
        }
        Some(())
    }
}
