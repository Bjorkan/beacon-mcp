//! Versioned static documentation resources (immutable `beacon://docs/v1/{name}`).
//! Deterministic content; long-TTL safe. Live Beacon data is never here.

pub const DOC_VERSION: &str = "v1";

pub fn doc_names() -> Vec<&'static str> {
    vec![
        "overview",
        "tools",
        "metrics",
        "polling",
        "telemetry",
        "routing",
        "coverage",
        "examples",
        "operations",
    ]
}

pub fn doc_title(name: &str) -> &'static str {
    match name {
        "overview" => "Beacon overview",
        "tools" => "Tool catalog",
        "metrics" => "Metrics reference",
        "polling" => "Polling guide",
        "telemetry" => "Telemetry guide",
        "routing" => "Routing guide",
        "coverage" => "Coverage model",
        "examples" => "Worked examples",
        "operations" => "Operation registry",
        _ => "Beacon document",
    }
}

pub fn doc_content(name: &str) -> Option<&'static str> {
    Some(match name {
        "overview" => {
            "Beacon MCP is a read-only gateway over public MeshCore Beacon REST data. Use the 14 task tools; beacon_explore covers all 53 public reads. No writes, auth, or persistence. Sparse telemetry means missing, never zero."
        }
        "tools" => {
            "Fixed 14-tool catalog in order: beacon_capabilities, beacon_search, beacon_node_status, beacon_observer_status, beacon_network_status, beacon_polling, beacon_history, beacon_analyze_network, beacon_analyze_link, beacon_routes, beacon_compare, beacon_packets, beacon_messages, beacon_explore."
        }
        "metrics" => {
            "Canonical metrics: batteryMv (mV, polled), temperatureC (C, polled), uptimeSeconds max, counters with counterSpanSecs rates, repeater lastRssiDb/lastSnrDb (not observer-received), signed clockDriftSeconds. No SOC or health scores."
        }
        "polling" => {
            "Assignment (poller/standbys/rank) differs from live claim (receivedAt/slots/state). polled means a stored reading exists. latestReadingAt is the newest trusted reading; regional sampledAt is the later of battery/temperature timestamps."
        }
        "telemetry" => {
            "Bucket-start UTC timestamps plus raw epoch-ms. Missing buckets are sparse, not zero. Untrusted readings excluded unless requested. Rates divide by counterSpanSecs, never wall-clock width."
        }
        "routing" => {
            "Route search returns segments trimmed to span, never full routes. Hop hashes 2/4/6 hex collide; packet prefixes 4-16 hex. TRACE widths excluded. No present-reachability claims from retained evidence."
        }
        "coverage" => {
            "Coverage is per-window completeness: rolledUntil/rawFrom gaps are uncovered, not quiet. generatedAt is computation time, not coverage proof. Observer status online is as-reported, not live."
        }
        "examples" => {
            "Node status: beacon_search then beacon_node_status with the resolved UUID in one call. Region compare: beacon_compare with iataA/iataB. History: beacon_history with id and range 24h."
        }
        "operations" => {
            "53 public GET reads plus internal ws-ticket (never listed). Limits default 20 max 50. Cursors: numeric, opaque, compound; reuse exact nextCursor. Truncated arrays report hasMore:false with explicit truncated flag."
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{doc_content, doc_names};

    #[test]
    fn static_docs_deterministic_and_versioned() {
        let names = doc_names();
        assert_eq!(names.len(), 9);
        for name in names {
            let content = doc_content(name).unwrap();
            assert!(!content.is_empty());
            assert_eq!(doc_content(name).unwrap(), content);
        }
        assert!(doc_content("unknown").is_none());
    }
}
