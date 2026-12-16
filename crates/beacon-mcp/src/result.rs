use beacon_api::client::{ErrorCode, GatewayError};
use rmcp::model::{CallToolResult, ContentBlock};
use serde_json::{Value, json};

/// R07 text fallback: structured results contain the data; the text block
/// carries the essential facts (status, subject identity, key measurements,
/// coverage, limitations, next actions) so a text-only client can complete
/// the task. Hard bound: single text block, ≤2000 chars, no packet/message
/// body dumps. Hostile network strings are sanitized (control chars stripped).
fn sanitize(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect()
}

fn first_str(value: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(s) = value.get(*key).and_then(Value::as_str) {
            return Some(s.to_owned());
        }
    }
    None
}

/// Only explicitly identified telemetry responses may supply measurements.
/// Never recursively scan arbitrary JSON, names, targets, or message bodies.
fn telemetry_points<'a>(data: &'a Value, sources: &Value) -> Option<&'a Vec<Value>> {
    let source = sources.as_array()?;
    for (operation, section) in [
        ("node.telemetry", "node.telemetry"),
        ("observer.telemetry", "observer.telemetry"),
    ] {
        if let Some(points) = data.get(section).and_then(|v| v.get("points")) {
            return points.as_array();
        }
        if source.iter().any(|v| v.as_str() == Some(operation))
            && let Some(points) = data.get("points")
        {
            return points.as_array();
        }
    }
    None
}

fn telemetry_facts(data: &Value, sources: &Value) -> Vec<String> {
    let Some(points) = telemetry_points(data, sources) else {
        return Vec::new();
    };
    let mut facts = Vec::new();
    for (field, label, unit) in [
        ("batteryMv", "battery", "mV"),
        ("uptimeSeconds", "reported uptime", "s"),
        ("temperatureC", "temperature", "°C"),
        ("lastRssiDb", "reported last RSSI", "dBm"),
        ("lastSnrDb", "reported last SNR", "dB"),
        ("noiseFloorDb", "noise floor", "dBm"),
        ("queueLength", "queue length", "packets"),
    ] {
        // Select the latest bucket containing this particular metric. A bucket
        // timestamp is not an individual sample timestamp.
        if let Some(point) = points
            .iter()
            .filter(|p| p.get(field).is_some_and(Value::is_number))
            .max_by_key(|p| p.get("t").and_then(Value::as_i64))
        {
            let suffix = point
                .get("t")
                .and_then(Value::as_i64)
                .map(|t| format!(" (bucket start {t} ms UTC)"))
                .unwrap_or_else(|| " (bucket time unknown)".to_owned());
            facts.push(format!("{label} {} {unit}{suffix}", point[field]));
        }
    }
    // Sensor facts are independent of top-level board metrics. Bound the text
    // fallback to the newest sensor-bearing bucket and at most six facts.
    if let Some(point) = points
        .iter()
        .filter(|p| {
            p.get("sensors")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty())
        })
        .max_by_key(|p| p.get("t").and_then(Value::as_i64))
        && let Some(sensors) = point.get("sensors").and_then(Value::as_array)
    {
        let suffix = point
            .get("t")
            .and_then(Value::as_i64)
            .map(|t| format!(" (bucket start {t} ms UTC)"))
            .unwrap_or_else(|| " (bucket time unknown)".to_owned());
        let mut count = 0;
        'channels: for sensor in sensors {
            let Some(channel) = sensor.get("channel").and_then(Value::as_u64) else {
                continue;
            };
            for &(field, unit) in beacon_domain::telemetry::SENSOR_METRICS {
                if let Some(value) = sensor.get(field).filter(|v| v.is_number()) {
                    facts.push(format!(
                        "sensor channel {channel} {field} {value} {unit}{suffix}"
                    ));
                    count += 1;
                    if count >= 6 {
                        break 'channels;
                    }
                }
            }
        }
    }
    let telemetry = data.get("node.telemetry").unwrap_or(data);
    if let Some(share @ ("none" | "some" | "all")) =
        telemetry.get("foreign").and_then(Value::as_str)
    {
        facts.push(format!(
            "foreign telemetry share: {share} (not trust status)"
        ));
    }
    facts
}

fn polling_facts(data: &Value) -> Vec<String> {
    let mut facts = Vec::new();
    if data
        .pointer("/node/isForeignPoller")
        .and_then(Value::as_bool)
        == Some(true)
    {
        facts.push("node reports foreign poller flag".to_owned());
    }
    if data.pointer("/node/isLocalPoller").and_then(Value::as_bool) == Some(true) {
        facts.push("node reports local poller flag".to_owned());
    }
    if let Some(polling) = data.get("node.polling") {
        match polling.get("poller") {
            Some(Value::Null) => facts
                .push("polling unassigned by this server (readings may still arrive)".to_owned()),
            Some(poller) if poller.is_object() => {
                if let Some(name) = first_str(poller, &["name", "observerId"]) {
                    facts.push(format!("assigned poller {}", json!(name)));
                } else {
                    facts.push("polling assignment reported; identity unknown".to_owned());
                }
                if let Some(verified) = poller.get("pollKeyVerified").and_then(Value::as_bool) {
                    facts.push(format!(
                        "assigned poller's public key verified: {verified} (not reading trust)"
                    ));
                }
                if let Some(access @ ("guest" | "read_only" | "read_write")) =
                    poller.get("access").and_then(Value::as_str)
                {
                    facts.push(format!("last answered login access: {access}"));
                }
                if let Some(mode @ ("own" | "password")) =
                    poller.get("keyMode").and_then(Value::as_str)
                {
                    facts.push(format!("last answered login key mode: {mode}"));
                }
            }
            // Unexpected payload shape is not proof of an assignment.
            _ => facts.push("polling assignment unknown".to_owned()),
        }
        if let Some(foreign) = polling.get("foreign").and_then(Value::as_array) {
            if foreign.is_empty() {
                facts.push(
                    "no foreign observers reported (foreign-claim checking may be off)".to_owned(),
                );
            } else {
                facts.push(format!(
                    "{} foreign/local observers reported",
                    foreign.len()
                ));
                for observer in foreign.iter().take(3) {
                    if let Some(name) = first_str(observer, &["name", "observerId"]) {
                        let mode = if observer.get("local").and_then(Value::as_bool) == Some(true) {
                            "claimless local"
                        } else {
                            "foreign"
                        };
                        facts.push(format!("{mode} observer {}", json!(name)));
                    }
                }
            }
        }
        if let Some(timestamp) = polling.get("latestReadingAt").and_then(Value::as_i64) {
            facts.push(format!("latest trusted reading {timestamp} ms UTC"));
        }
    }
    if let Some(poller) = data.get("node.poller") {
        if let Some(claim) = poller.get("claim") {
            if claim.is_null() {
                facts.push("no stored poller claim; local targets may exist".to_owned());
            } else {
                for (field, label) in [
                    ("live", "live"),
                    ("foreign", "foreign"),
                    ("signed", "signed"),
                ] {
                    if let Some(flag) = claim.get(field).and_then(Value::as_bool) {
                        facts.push(format!("poller claim {label}: {flag}"));
                    }
                }
                if let Some(minutes) = claim.get("pollIntervalMinutes").and_then(Value::as_u64) {
                    facts.push(format!("reported poll interval: {minutes} min"));
                }
            }
        }
        if poller.get("signalMissing").and_then(Value::as_bool) == Some(true) {
            facts.push("poller signal missing: reporting brokers stripped RSSI/SNR".to_owned());
        }
        if let Some(verified) = poller.get("pollKeyVerified").and_then(Value::as_bool) {
            facts.push(format!(
                "public polling key verified: {verified} (not reading trust)"
            ));
        }
        if let Some(targets) = poller.get("targets").and_then(Value::as_array)
            && targets
                .iter()
                .any(|target| target.get("latestReadingRequested").is_some())
        {
            let requested = targets
                .iter()
                .filter(|target| {
                    target
                        .get("latestReadingRequested")
                        .and_then(Value::as_bool)
                        == Some(true)
                })
                .count();
            let own = targets
                .iter()
                .filter(|target| {
                    target
                        .get("latestReadingRequested")
                        .and_then(Value::as_bool)
                        == Some(false)
                })
                .count();
            facts.push(format!(
                "target latest readings: {requested} requested, {own} own, {} unknown",
                targets.len() - requested - own
            ));
        }
        if let Some(count) = poller.get("foreignReadings24h").and_then(Value::as_u64) {
            facts.push(format!("foreign readings in 24h: {count}"));
        }
    }
    facts
}

/// MCP structured results contain the data; the text block is only a short
/// confirmation, never a second copy of packet or message bodies.
/// For unified envelopes, text carries the essential facts (status, subject,
/// coverage, limitations, next actions) for text-only clients.
pub fn success(value: Value) -> CallToolResult {
    let text = if value.get("schemaVersion").is_some() {
        let status = value
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("Done");
        let subject = value.get("subject");
        let identity = subject
            .and_then(|s| first_str(s, &["id", "name", "identity", "hash", "tag"]))
            .unwrap_or_default();
        let kind = subject
            .and_then(|s| first_str(s, &["kind", "entity"]))
            .unwrap_or_default();
        let coverage = value.get("coverage").and_then(Value::as_str).unwrap_or("");
        let data = value.get("data").unwrap_or(&Value::Null);
        let mut facts: Vec<String> = Vec::new();
        if let Some(name) = data.pointer("/node/name").and_then(Value::as_str) {
            facts.push(format!("node name {}", json!(name)));
        }
        if !kind.is_empty() || !identity.is_empty() {
            facts.push(format!("{kind} {identity}").trim().to_owned());
        }
        facts.extend(telemetry_facts(
            data,
            value.get("sources").unwrap_or(&Value::Null),
        ));
        facts.extend(polling_facts(data));
        if let Some(count) = data
            .pointer("/signalEvidence/reportedStripping")
            .and_then(Value::as_u64)
            && count > 0
        {
            facts.push(format!(
                "{count} observer brokers report stripping RSSI/SNR; not weak signal"
            ));
        }
        for label in [
            "node.reach",
            "reachA",
            "reachB",
            "route.carriers",
            "carriersAToB",
            "carriersBToA",
            "route.crossings",
        ] {
            if let Some(analysis) = data.get(label) {
                let count = if label == "route.crossings" {
                    "crossingPackets"
                } else {
                    "packets"
                };
                let no_usable_hashes = matches!(label, "node.reach" | "reachA" | "reachB")
                    && analysis
                        .get("hashSizesUsed")
                        .and_then(Value::as_array)
                        .is_some_and(Vec::is_empty);
                if no_usable_hashes {
                    facts.push(format!("{label}: no usable hash sizes, cannot attribute packets; zero is not proof of no traffic"));
                } else if let Some(packets) = analysis.get(count).and_then(Value::as_u64) {
                    let population = match label {
                        "route.carriers" | "carriersAToB" | "carriersBToA" => {
                            "observed crossing adverts"
                        }
                        "route.crossings" => "sampled crossing packets",
                        _ => "observed first-hop flood packets",
                    };
                    facts.push(format!("{label}: {packets} {population}"));
                }
                if label == "route.crossings"
                    && analysis
                        .get("hopsRead")
                        .and_then(Value::as_u64)
                        .is_some_and(|count| count > 0)
                    && let Some(share) = analysis
                        .get("hopsMatchedShare")
                        .and_then(Value::as_f64)
                        .filter(|share| (0.0..=1.0).contains(share))
                {
                    facts.push(format!("crossing hops matched: {:.1}%", share * 100.0));
                }
                if let Some(km) = analysis.get("farthestKm").and_then(Value::as_f64) {
                    facts.push(format!(
                        "{label}: farthest placed observer {km} km (straight-line)"
                    ));
                }
            }
        }
        for (field, label) in [
            ("disc", "direct discovery"),
            ("firstHop", "first-hop wardriving"),
        ] {
            if let Some(range) = data.pointer(&format!("/node/meshmapper/range/{field}"))
                && let Some(n) = range.get("n").and_then(Value::as_u64).filter(|n| *n > 0)
                && let Some(km) = range
                    .get("p95Km")
                    .and_then(Value::as_f64)
                    .filter(|km| *km >= 0.0)
            {
                facts.push(format!(
                    "MeshMapper {label} sample p95 {km} km (n={n}); not predicted coverage"
                ));
            }
        }
        let warnings = value
            .get("warnings")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .take(2)
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .unwrap_or_default();
        let limitations = value
            .get("limitations")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .take(2)
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .unwrap_or_default();
        let next = value
            .get("nextActions")
            .and_then(Value::as_array)
            .and_then(|items| {
                items.first().and_then(|v| {
                    v.as_str().map(str::to_owned).or_else(|| {
                        v.get("tool").and_then(Value::as_str).map(|t| {
                            format!(
                                "{t} {}",
                                v.get("arguments")
                                    .map(|a| a.to_string())
                                    .unwrap_or_default()
                            )
                        })
                    })
                })
            })
            .unwrap_or_default();
        let mut parts = vec![format!("{status}.")];
        if !facts.is_empty() {
            parts.push(facts.join("; ") + ".");
        }
        if !coverage.is_empty() {
            parts.push(coverage.to_owned());
        }
        if !warnings.is_empty() {
            parts.push(format!("Warnings: {warnings}."));
        }
        if !limitations.is_empty() {
            parts.push(format!("Limitations: {limitations}."));
        }
        if !next.is_empty() {
            parts.push(format!("Next: {next}."));
        }
        sanitize(&parts.join(" "))
            .chars()
            .take(2000)
            .collect::<String>()
    } else {
        let key = value.get("key").and_then(Value::as_str).unwrap_or("");
        let data = value.get("data").unwrap_or(&Value::Null);
        let count = data
            .get("items")
            .and_then(Value::as_array)
            .map(Vec::len)
            .or_else(|| data.as_array().map(Vec::len));
        let mut firsts = String::new();
        if let Some(items) = data
            .get("items")
            .and_then(Value::as_array)
            .or_else(|| data.as_array())
        {
            let names: Vec<String> = items
                .iter()
                .take(3)
                .filter_map(|item| {
                    item.get("name")
                        .or_else(|| item.get("id"))
                        .and_then(|v| v.as_str().map(str::to_owned))
                })
                .collect();
            if !names.is_empty() {
                firsts = format!(
                    " First: {}.",
                    sanitize(&names.join(", "))
                        .chars()
                        .take(200)
                        .collect::<String>()
                );
            }
        }
        match count {
            Some(count) => sanitize(&format!("{key}: {count} item(s).{firsts}"))
                .chars()
                .take(2000)
                .collect(),
            None => sanitize(&format!("{key}: request succeeded.{firsts}"))
                .chars()
                .take(2000)
                .collect(),
        }
    };
    let mut result = CallToolResult::structured(value);
    result.content = vec![ContentBlock::text(text)];
    result
}

/// All local input validation failures share a machine-readable contract,
/// while retaining the existing human-readable text for older clients.
fn local_validation_error(message: &str) -> CallToolResult {
    let mut result = CallToolResult::structured_error(json!({
        "error": {
            "code": "INVALID_ARGUMENT",
            "type": "ValidationError",
            "origin": "gateway_validation",
            "message": message
        }
    }));
    result.content = vec![ContentBlock::text(message)];
    result
}

pub fn invalid_input(name: &str, reason: &str) -> CallToolResult {
    local_validation_error(&format!(
        "Input validation error: Invalid arguments for tool {name}: {reason}"
    ))
}

pub fn adapter_input_error(message: &str) -> CallToolResult {
    local_validation_error(message)
}

#[cfg(test)]
#[test]
fn local_input_errors_are_not_upstream_errors() {
    for result in [
        invalid_input("beacon_get_packet", "hash: Required"),
        adapter_input_error("since must be earlier than until"),
    ] {
        let wire = serde_json::to_value(result).unwrap();
        assert_eq!(wire["isError"], true);
        let error = &wire["structuredContent"]["error"];
        assert_eq!(error["code"], "INVALID_ARGUMENT");
        assert_eq!(error["type"], "ValidationError");
        assert_eq!(error["origin"], "gateway_validation");
        assert_eq!(error["message"], wire["content"][0]["text"]);
        assert!(error.get("status").is_none());
    }
}

pub fn error(error: GatewayError) -> CallToolResult {
    let kind = match (error.code, error.status.is_some()) {
        (ErrorCode::InvalidArgument, false) => "BeaconInputError",
        (ErrorCode::InvalidArgument, true) => "BeaconValidationError",
        (ErrorCode::NotFound, _) => "BeaconNotFoundError",
        (ErrorCode::DeadlineExceeded, _) => "BeaconTimeoutError",
        (ErrorCode::ResponseTooLarge, _) => "BeaconResponseTooLargeError",
        (ErrorCode::ResourceExhausted, _) => "BeaconRateLimitError",
        (ErrorCode::Unavailable, _) => "BeaconUpstreamError",
    };
    let mut details = json!({
        "code": error.code.as_str(),
        "type": kind,
        "message": error.message,
        "origin": if error.status.is_some() { "upstream_http" } else { "gateway" }
    });
    if let Some(status) = error.status {
        details["status"] = json!(status.as_u16());
    }
    if let Some(code) = error.upstream_code {
        details["upstreamCode"] = json!(code);
    }
    if let Some(retry_after) = error.retry_after {
        details["retryAfter"] = json!(retry_after);
    }
    let mut result = CallToolResult::structured_error(json!({"error": details}));
    result.content = vec![ContentBlock::text(error.message)];
    result
}

/// Attach actual completed HTTP-attempt evidence, not guessed fetch metadata.
/// Called while the request-scoped budget is still alive. The records contain
/// only the allowlisted operation, validated query, times and response outcome;
/// no packet/message bodies, headers, upstream host or persistent state.
pub fn attach_read_evidence(mut value: Value, reads: Vec<Value>) -> Value {
    let Some(object) = value.as_object_mut() else {
        return value;
    };
    let evidence = object
        .entry("evidence".to_owned())
        .or_insert_with(|| json!([]));
    if let Some(entries) = evidence.as_array_mut() {
        for entry in entries.iter_mut() {
            // Section entries describe interpretation, not measurements.
            // Their exact HTTP provenance appears in the attempt records below.
            if let Some(section) = entry.as_object_mut() {
                section.insert("effectiveQuery".to_owned(), Value::Null);
                section.insert("fetchedAt".to_owned(), Value::Null);
                section.insert("provenance".to_owned(), json!("section_outcome"));
                if let Some(error) = section.get_mut("error").and_then(Value::as_object_mut) {
                    error.remove("retryable");
                }
            }
        }
        entries.extend(reads);
    }
    value
}

#[cfg(test)]
mod semantic_text_tests {
    use super::*;

    fn render(data: Value) -> String {
        let wire = serde_json::to_value(success(json!({
            "schemaVersion": "1.0",
            "status": "Complete",
            "subject": {"kind":"node", "id":"a"},
            "data": data,
            "sources": ["node.get", "node.polling", "node.telemetry"]
        })))
        .unwrap();
        wire["content"][0]["text"].as_str().unwrap().to_owned()
    }

    #[test]
    fn unrelated_names_cannot_create_a_polling_assignment() {
        let text = render(json!({
            "node": {"name":"Other", "neighbors":[{"name":"Fagerslatt"}]},
            "node.poller": {"targets":["Fagerslatt"],"claim":null},
            "node.polling": {"poller":null}
        }));
        assert!(text.contains("polling unassigned"));
        assert!(!text.contains("assigned poller"));
        assert!(!text.contains("Fagerslatt"));
    }

    #[test]
    fn actual_assignment_and_distinct_metrics_are_reported() {
        let text = render(json!({
            "node.polling":{"poller":{"name":"A completely different poller"},"latestReadingAt":42},
            "node.telemetry":{"points":[
                {"t":100,"batteryMv":3650,"uptimeSeconds":12},
                {"t":200,"batteryMv":3701.5,"uptimeSeconds":24}
            ]}
        }));
        assert!(text.contains("A completely different poller"));
        assert!(text.contains("battery 3701.5 mV"));
        assert!(text.contains("reported uptime 24 s"));
        assert!(!text.contains("battery 3650"));
    }

    #[test]
    fn uptime_and_arbitrary_metadata_never_become_battery() {
        let text = render(json!({
            "node":{"batteryMv":9999},
            "node.telemetry":{"points":[{"t":100,"uptimeSeconds":42}]}
        }));
        assert!(text.contains("reported uptime 42 s"));
        assert!(!text.contains("battery"));
    }
}

#[cfg(test)]
#[test]
fn gateway_error_has_structured_message_and_origin() {
    let result = error(GatewayError::new(
        ErrorCode::Unavailable,
        "upstream unavailable",
    ));
    let wire = serde_json::to_value(result).unwrap();
    let error = &wire["structuredContent"]["error"];
    assert_eq!(error["code"], "UNAVAILABLE");
    assert_eq!(error["origin"], "gateway");
    assert_eq!(error["message"], wire["content"][0]["text"]);
}
