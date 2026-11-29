//! Safe aggregate tool-level observability. Process-local only.
//!
//! Records per-tool call counts, error counts by canonical code, and latency
//! aggregates (sum/max in microseconds). By construction it can never leak
//! arguments, bodies, headers, or query strings: [`record`] accepts only a
//! tool name, a latency, and an optional canonical error code. No persistence,
//! no export endpoint; snapshots are for tests and local diagnosis.

use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Mutex, OnceLock},
    time::Duration,
};

#[derive(Default)]
struct ToolStats {
    calls: u64,
    errors: BTreeMap<String, u64>,
    latency_sum_micros: u64,
    latency_max_micros: u64,
}

#[derive(Default)]
struct Metrics {
    tools: BTreeMap<String, ToolStats>,
}

fn registry() -> &'static Mutex<Metrics> {
    static REGISTRY: OnceLock<Mutex<Metrics>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Metrics::default()))
}

/// Record one completed tool call. `error` is a canonical code such as
/// `INVALID_ARGUMENT` (see `ErrorCode::as_str`), never a message or argument.
/// Unknown tool names are bucketed to fixed `unknown_tool` so anonymous
/// clients cannot grow metric cardinality; unknown codes map to `INTERNAL`.
pub fn record(tool: &str, latency: Duration, error: Option<&str>) {
    let key = canonical_tool(tool);
    let code = error.map(canonical_code);
    let Ok(mut metrics) = registry().lock() else {
        return;
    };
    let stats = metrics.tools.entry(key.to_owned()).or_default();
    stats.calls += 1;
    if let Some(code) = code {
        *stats.errors.entry(code.to_owned()).or_default() += 1;
    }
    let micros = latency.as_micros().min(u64::MAX as u128) as u64;
    stats.latency_sum_micros = stats.latency_sum_micros.saturating_add(micros);
    stats.latency_max_micros = stats.latency_max_micros.max(micros);
}

pub const KNOWN_TOOLS: [&str; 15] = [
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
    "unknown_tool",
];

const KNOWN_CODES: [&str; 7] = [
    "INVALID_ARGUMENT",
    "NOT_FOUND",
    "DEADLINE_EXCEEDED",
    "RESPONSE_TOO_LARGE",
    "RESOURCE_EXHAUSTED",
    "UNAVAILABLE",
    "INTERNAL",
];

pub fn canonical_tool(tool: &str) -> &str {
    if KNOWN_TOOLS.contains(&tool) {
        tool
    } else {
        "unknown_tool"
    }
}

pub fn canonical_code(code: &str) -> &str {
    if KNOWN_CODES.contains(&code) {
        code
    } else {
        "INTERNAL"
    }
}

/// Snapshot aggregate counters as JSON. Contains counts and latencies only.
pub fn snapshot() -> Value {
    let Ok(metrics) = registry().lock() else {
        return json!({"tools": {}});
    };
    let tools: serde_json::Map<String, Value> = metrics
        .tools
        .iter()
        .map(|(name, stats)| {
            (
                name.clone(),
                json!({
                    "calls": stats.calls,
                    "errors": stats.errors,
                    "latencySumMicros": stats.latency_sum_micros,
                    "latencyMaxMicros": stats.latency_max_micros,
                }),
            )
        })
        .collect();
    json!({"tools": tools})
}

#[cfg(test)]
mod tests {
    use super::{record, snapshot};
    use std::time::Duration;

    #[test]
    fn aggregates_counts_and_latency_without_payloads() {
        let before = snapshot();
        let before_calls = before["tools"]["beacon_capabilities"]["calls"]
            .as_u64()
            .unwrap_or(0);
        record("beacon_capabilities", Duration::from_micros(150), None);
        record(
            "beacon_capabilities",
            Duration::from_micros(50),
            Some("NOT_FOUND"),
        );
        let after = snapshot();
        assert_eq!(
            after["tools"]["beacon_capabilities"]["calls"]
                .as_u64()
                .unwrap_or(0),
            before_calls + 2
        );
        assert_eq!(
            after["tools"]["beacon_capabilities"]["errors"]["NOT_FOUND"]
                .as_u64()
                .unwrap_or(0),
            1
        );
        // Snapshot carries counts and latencies only — no arguments or bodies
        // can exist because record() never receives them.
        let text = serde_json::to_string(&after).unwrap();
        assert!(!text.contains("Kalle"));
        assert!(
            after["tools"]["beacon_capabilities"]["latencySumMicros"]
                .as_u64()
                .unwrap()
                >= 200
        );
    }

    #[test]
    fn unknown_names_bucket_to_fixed_key() {
        for i in 0..50 {
            record(
                &format!("definitely_unknown_{i}"),
                Duration::from_micros(1),
                Some("BOGUS"),
            );
        }
        let after = snapshot();
        let keys = after["tools"].as_object().unwrap();
        for k in keys.keys() {
            assert!(
                super::KNOWN_TOOLS.contains(&k.as_str()),
                "unbounded metric key retained: {k}"
            );
        }
        assert!(keys.contains_key("unknown_tool"));
    }
}
