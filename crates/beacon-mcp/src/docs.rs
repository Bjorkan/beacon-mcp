//! Versioned static documentation resources (immutable `beacon://docs/v1/{name}` and `beacon://docs/v2/{name}`).
//! Deterministic content; long-TTL safe. Live Beacon data is never here.

pub const DOC_VERSION: &str = "v3";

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

pub fn legacy_doc_content(name: &str) -> Option<&'static str> {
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

/// New immutable documentation revision; v1 remains byte-identical.
pub fn v2_doc_content(name: &str) -> Option<&'static str> {
    Some(match name {
        "overview" => {
            "Beacon MCP 3.1.0: 14 task tools, 54 public GET operations for Beacon 2.3.4; no writes, auth, persistence or Apps. Discover live features with beacon_capabilities."
        }
        "metrics" => {
            "Node telemetry bucket means except uptime max, counter increments and counterSpanSecs. Sensor channels are distinct: channel 1 board, 2+ added sensors. temperatureC (°C), humidityPct (%), pressureHpa (hPa), gasOhms (Ω), iaq (0–500), iaqAccuracy (minimum 0–3), voltageV (V), currentA (A), powerW (W), distanceM (m), percent (%), luminosityLux (lux). Missing fields omitted. Do not derive SOC or health scores."
        }
        "polling" => {
            "Server-assigned poller/standbys differ from claims and readings. Foreign observers are never assigned here; local polling has no stored claim but may have targets. isForeignPoller/isLocalPoller distinguish modes. latestReadingAt is newest trusted reading; polled means any stored reading ever. Foreign is origin, not trust; empty foreign list may mean checking is off. Claims report signed, pollHost, pollIntervalMinutes and slots (default max 8, ceiling 32). Use reported slots.free. Target latestReadingRssi is poller-received, distinct from repeater lastRssiDb."
        }
        "telemetry" => {
            "UTC bucket starts, sparse means missing, not zero. Sensor averages per channel, no historical backfill; readings counts the whole bucket. IAQ accuracy uses minimum. Power is derived from voltage and current upstream per reading, not product of bucket means. Use beacon_history metric=sensors or sensor.<field> and optional sensorChannel. Untrusted excluded unless requested through node.telemetry expert read. foreign none/some/all is provenance, not trust status."
        }
        "operations" => {
            "54 public GET reads plus internal ws-ticket. broker.list is connection status; broker.sources lists original broker names (30-day observer history), not radio hops. Packet detail brokers may be empty for older packets. Limits 20 default/50 maximum. Truncated unpaged arrays have hasMore:false and no continuation."
        }
        "examples" => {
            "Node status: beacon_node_status by exact name or UUID. Sensor humidity: beacon_history source=nodeTelemetry, metric=sensor.humidityPct, sensorChannel=2, range=24h. List original MQTT brokers: beacon_explore mode=execute, operation=broker.sources, args={}."
        }
        _ => return legacy_doc_content(name),
    })
}

/// v3 adds the released v2.3.5 API; v1 and v2 remain immutable.
pub fn doc_content(name: &str) -> Option<&'static str> {
    Some(match name {
        "overview" => {
            "Beacon MCP: 14 task tools, 57 public GET operations for Beacon 2.3.5. No writes, auth, persistence or Apps. Discover live features with beacon_capabilities."
        }
        "operations" => {
            "57 public GET reads plus internal ws-ticket. New task analysis: beacon_node_status includeReach, beacon_routes carriers/crossings, beacon_analyze_network interArea, beacon_compare metric=reach. Expert operations node.reach, route.carriers, route.crossings remain available. Bounded historical windows; no continuation. Authenticated advanced statistics are excluded. List and describe through beacon_explore."
        }
        "routing" => {
            "Route search returns segments, not full routes. Use beacon_node_status includeReach for uniquely attributable first-hop flood packets, beacon_routes carriers/crossings for historical area analysis, beacon_analyze_network interArea for separate directional and sampled evidence. Partial hash resolution and straight-line map links are not proof of radio reachability."
        }
        "polling" => {
            "Assignment, claims and reading trust differ. Beacon 2.3.5 pollKeyVerified reports proof of holding the public polling key, not reading freshness or trust. Access and keyMode describe the last answered login; latestReadingRequested is true, false or null (unknown). signalMissing and strippingBrokers explain absent RSSI/SNR; never substitute zero. Foreign is provenance, not trust."
        }
        "examples" => {
            "Node status: beacon_node_status by exact name or UUID. Sensor humidity: beacon_history source=nodeTelemetry, metric=sensor.humidityPct, sensorChannel=2, range=24h. Historical reach: beacon_node_status id=UUID includeReach=true reachHours=24. Area analysis: beacon_analyze_network mode=interArea sideA/sideB hours=24. Reach comparison: beacon_compare metric=reach nodeA/nodeB reachHours=24."
        }
        _ => return v2_doc_content(name),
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
