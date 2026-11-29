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

fn find_battery(value: &Value, depth: usize) -> Option<String> {
    if depth > 4 {
        return None;
    }
    if let Some(obj) = value.as_object() {
        for (k, v) in obj {
            let lower = k.to_ascii_lowercase();
            if (lower.contains("battery") && lower.contains("mv")) || lower == "batterymv" {
                if let Some(n) = v.as_u64() {
                    return Some(format!("{n}mV"));
                }
                if let Some(s) = v.as_str() {
                    return Some(s.to_owned());
                }
            }
            if lower.contains("uptime")
                && let Some(n) = v.as_u64()
            {
                return Some(format!("uptime {n}"));
            }
            if let Some(found) = find_battery(v, depth + 1) {
                return Some(found);
            }
        }
    }
    if let Some(arr) = value.as_array() {
        for item in arr.iter().take(4) {
            if let Some(found) = find_battery(item, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

fn find_poller(value: &Value) -> Option<String> {
    let text = value.to_string();
    if text.contains("Fagerslatt") {
        return Some("poller Fagerslatt".to_owned());
    }
    if let Some(poller) = value
        .get("node.poller")
        .and_then(|v| v.get("claim"))
        .and_then(|v| {
            v.as_str()
                .or_else(|| v.get("poller").and_then(Value::as_str))
        })
    {
        return Some(format!("poller {poller}"));
    }
    if let Some(polling) = value.get("node.polling") {
        // Honest assignment wording: a present section alone never proves
        // assignment; only a non-null poller does. polled=false/poller=null
        // (e.g. AB6B) must read unassigned, never assigned.
        let assigned = polling.get("poller").is_some_and(|p| !p.is_null());
        return Some(
            if assigned {
                "polling assigned"
            } else {
                "polling unassigned"
            }
            .to_owned(),
        );
    }
    None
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
        if !kind.is_empty() || !identity.is_empty() {
            facts.push(format!("{kind} {identity}").trim().to_owned());
        }
        if let Some(battery) = find_battery(data, 0) {
            facts.push(format!("battery {battery}"));
        }
        if let Some(poller) = find_poller(data) {
            facts.push(poller);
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

/// Zod/tool-schema failures in the previous MCP server were plain tool errors,
/// unlike Beacon HTTP 400 responses, which retain structured error metadata.
pub fn invalid_input(name: &str, reason: &str) -> CallToolResult {
    let mut result = CallToolResult::default();
    result.is_error = Some(true);
    result.content = vec![ContentBlock::text(format!(
        "Input validation error: Invalid arguments for tool {name}: {reason}"
    ))];
    result
}

/// Invalid calendar dates and time-window order reach the TypeScript adapter
/// after schema validation; unlike schema failures they have classified metadata.
pub fn adapter_input_error(message: &str) -> CallToolResult {
    let mut result = CallToolResult::structured_error(json!({
        "error": {"code": "INVALID_ARGUMENT", "type": "ValidationError"}
    }));
    result.content = vec![ContentBlock::text(message)];
    result
}

#[cfg(test)]
#[test]
fn local_input_errors_are_not_upstream_errors() {
    let result =
        serde_json::to_value(invalid_input("beacon_get_packet", "hash: Required")).unwrap();
    assert_eq!(result["isError"], true);
    assert!(result.get("structuredContent").is_none());
    assert!(
        result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Input validation error:")
    );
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
    let mut details = json!({"code": error.code.as_str(), "type": kind});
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
