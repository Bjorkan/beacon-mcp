//! Bounded argument completion for prompt args and resource-template args.
//! No generic tool-argument completion. No upstream fan-out, no body reads.
//!
//! Sources:
//! - IATA slugs: live `/iatas` list, prefix-filtered, capped at 10.
//! - Region IDs: live `/regions` list, prefix-filtered, capped at 10.
//! - Node/observer UUID, names, pubkey prefixes, packet/trace hashes,
//!   channel numbers, pathKey: NOT enumerated (would require unbounded
//!   cross-IATA scan); return empty honestly with `hasMore:false`.
//!
//! Invalid refs, unknown args, malformed values, traversal/encoding and
//! arbitrary URLs are rejected pre-upstream with `INVALID_ARGUMENT`.

use beacon_api::client::{BeaconClient, Operation};
use rmcp::{
    ErrorData as McpError,
    model::{CompleteRequestParams, CompletionInfo, Reference},
};
use serde_json::Value;
use std::time::Duration;

pub const MAX_COMPLETION_VALUES: usize = 10;
const MAX_VALUE_LEN: usize = 128;

/// (prompt name, allowed arg names)
const PROMPT_ARGS: &[(&str, &[&str])] = &[
    ("diagnose_node", &["id"]),
    ("diagnose_observer", &["id"]),
    ("investigate_polling", &["id"]),
    ("analyze_battery", &["id"]),
    ("analyze_network", &["iata"]),
    ("compare_regions", &["iataA", "iataB"]),
    ("investigate_link", &["hash"]),
    ("review_route", &["iata", "pathKey"]),
    ("beacon_node_diagnostics", &["id"]),
    ("beacon_region_comparison", &["iataA", "iataB"]),
    ("beacon_route_review", &["iata", "pathKey"]),
];

/// Known resource templates that accept `{id}` completion.
const TEMPLATE_KINDS: &[&str] = &[
    "beacon://nodes/{id}",
    "beacon://observers/{id}",
    "beacon://packets/{id}",
    "beacon://channels/{id}",
    "beacon://traces/{id}",
    "beacon://iatas/{id}",
    "beacon://regions/{id}",
    "beacon://nodes/{id}/status",
    "beacon://nodes/{id}/polling",
    "beacon://nodes/{id}/telemetry",
    "beacon://nodes/{id}/neighbors",
    "beacon://observers/{id}/status",
    "beacon://iatas/{id}/network",
    "beacon://server/capabilities",
];

fn prompt_args(name: &str) -> Option<&[&str]> {
    PROMPT_ARGS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, a)| *a)
}

fn is_iata_arg(arg: &str) -> bool {
    matches!(arg, "iata" | "iataA" | "iataB")
}

fn reject(reason: &str) -> McpError {
    McpError::invalid_params(reason.to_owned(), None)
}

fn rejects_value(value: &str) -> Option<McpError> {
    if value.len() > MAX_VALUE_LEN || value.chars().any(char::is_control) {
        return Some(reject("Invalid completion value"));
    }
    for bad in ["..", "%", "?", "#", "&", "\\", "\"", "'"] {
        if value.contains(bad) {
            return Some(reject("Invalid completion value"));
        }
    }
    if value.contains('/') || value.contains(' ') && value.contains("://") {
        return Some(reject("Invalid completion value"));
    }
    None
}

#[allow(clippy::unwrap_used, clippy::expect_used)]
fn empty_completion() -> CompletionInfo {
    CompletionInfo::with_all_values(Vec::new()).expect("empty completion builds")
}

#[allow(clippy::unwrap_used, clippy::expect_used)]
fn capped(values: Vec<String>, total: usize) -> CompletionInfo {
    let taken: Vec<String> = values.into_iter().take(MAX_COMPLETION_VALUES).collect();
    let truncated = total > taken.len();
    CompletionInfo::with_pagination(taken, Some(total as u32), truncated)
        .expect("capped completion builds")
}

/// Resolve a resource-template ref to (template, is_iata_like, is_region_like).
fn template_class(uri: &str) -> Option<(&'static str, bool, bool)> {
    if uri.len() > 128
        || uri.chars().any(char::is_control)
        || uri.contains("..")
        || uri.contains('%')
        || uri.contains('?')
        || uri.contains('#')
    {
        return None;
    }
    // Direct template match.
    if TEMPLATE_KINDS.contains(&uri) {
        let iata_like = uri.starts_with("beacon://iatas/");
        let region_like = uri.starts_with("beacon://regions/");
        return Some(("template", iata_like, region_like));
    }
    // Concrete beacon:// URI: treat as template-arg completion for its {id}
    // slot when the URI prefix is a known kind (e.g. "beacon://iatas/AR").
    if let Some(rest) = uri.strip_prefix("beacon://") {
        for kind in [
            "iatas",
            "regions",
            "nodes",
            "observers",
            "packets",
            "channels",
            "traces",
        ] {
            if rest == kind || rest.starts_with(&format!("{kind}/")) {
                let iata_like = kind == "iatas";
                let region_like = kind == "regions";
                return Some(("concrete", iata_like, region_like));
            }
        }
    }
    None
}

/// Entry point for `completion/complete`. Returns `Err(INVALID_ARGUMENT)`
/// for unknown refs/args and malformed values; `Ok(empty)` for honest
/// non-enumerating args and for no-match prefixes.
pub async fn complete(
    client: &BeaconClient,
    request: &CompleteRequestParams,
) -> Result<CompletionInfo, McpError> {
    let arg_name = request.argument.name.as_str();
    let arg_value = request.argument.value.as_str();
    if let Some(err) = rejects_value(arg_value) {
        return Err(err);
    }
    match &request.r#ref {
        Reference::Prompt(prompt_ref) => {
            let allowed = prompt_args(prompt_ref.name.as_str())
                .ok_or_else(|| reject("Unknown prompt for completion"))?;
            if !allowed.contains(&arg_name) {
                return Err(reject("Unknown argument for completion"));
            }
            if is_iata_arg(arg_name) {
                return complete_iata(client, arg_value).await;
            }
            // Node/observer id, hash, pathKey: not enumerated to avoid
            // unbounded cross-IATA scans; honest empty.
            Ok(empty_completion())
        }
        Reference::Resource(tpl) => {
            let (_kind, iata_like, region_like) = template_class(tpl.uri.as_str())
                .ok_or_else(|| reject("Unknown resource template"))?;
            if arg_name != "id" {
                return Err(reject("Unknown argument for completion"));
            }
            if tpl.uri.as_str() == "beacon://server/capabilities" {
                return Err(reject("Resource does not take arguments"));
            }
            if iata_like {
                // Strip to the id slot: "beacon://iatas/AR" -> prefix "AR".
                let prefix = tpl
                    .uri
                    .as_str()
                    .strip_prefix("beacon://iatas/")
                    .unwrap_or(arg_value);
                let prefix = if prefix.contains('{') || prefix.contains('/') {
                    arg_value
                } else {
                    prefix
                };
                // If client sent a concrete partial URI, prefer arg value
                // when it is non-empty; otherwise use the URI suffix.
                let _ = prefix;
                return complete_iata(client, arg_value).await;
            }
            if region_like {
                return complete_regions(client, arg_value).await;
            }
            Ok(empty_completion())
        }
        _ => Err(reject("Unknown reference for completion")),
    }
}

async fn complete_iata(client: &BeaconClient, prefix: &str) -> Result<CompletionInfo, McpError> {
    if !prefix.is_empty()
        && (prefix.len() > 3 || !prefix.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        // IATA slugs are exactly 3 alnum; longer/mixed prefixes match nothing.
        if prefix.len() > MAX_VALUE_LEN {
            return Err(reject("Invalid completion value"));
        }
        return Ok(empty_completion());
    }
    let upper = prefix.to_ascii_uppercase();
    // Bounded fetch inside the request budget. Upstream timeout/failure is a
    // transport error (distinct from zero matches), never a silent empty.
    let data = match tokio::time::timeout(
        Duration::from_secs(2),
        client.request(Operation::Iatas, None, &[]),
    )
    .await
    {
        Ok(Ok(value)) => value,
        Ok(Err(e)) => {
            return Err(McpError::internal_error(
                format!("upstream temporarily unavailable: {}", e.code.as_str()),
                None,
            ));
        }
        Err(_) => {
            return Err(McpError::internal_error(
                "upstream completion timed out",
                None,
            ));
        }
    };
    let mut all: Vec<String> = Vec::new();
    if let Some(items) = data
        .get("iatas")
        .and_then(Value::as_array)
        .or_else(|| data.as_array())
    {
        for item in items {
            let code = item
                .get("iata")
                .and_then(Value::as_str)
                .or_else(|| item.get("code").and_then(Value::as_str))
                .or_else(|| item.as_str())
                .unwrap_or("");
            if code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphanumeric()) {
                all.push(code.to_ascii_uppercase());
            }
        }
    } else if let Some(obj) = data.as_object() {
        for key in obj.keys() {
            if key.len() == 3 && key.bytes().all(|b| b.is_ascii_alphanumeric()) {
                all.push(key.to_ascii_uppercase());
            }
        }
    }
    all.sort();
    all.dedup();
    let filtered: Vec<String> = all.into_iter().filter(|c| c.starts_with(&upper)).collect();
    let total = filtered.len();
    Ok(capped(filtered, total))
}

async fn complete_regions(client: &BeaconClient, prefix: &str) -> Result<CompletionInfo, McpError> {
    if prefix.len() > 12
        || (!prefix.is_empty() && !prefix.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return Ok(empty_completion());
    }
    let data = match tokio::time::timeout(
        Duration::from_secs(2),
        client.request(Operation::Regions, None, &[]),
    )
    .await
    {
        Ok(Ok(value)) => value,
        Ok(Err(e)) => {
            return Err(McpError::internal_error(
                format!("upstream temporarily unavailable: {}", e.code.as_str()),
                None,
            ));
        }
        Err(_) => {
            return Err(McpError::internal_error(
                "upstream completion timed out",
                None,
            ));
        }
    };
    let mut all: Vec<String> = Vec::new();
    let push = |all: &mut Vec<String>, v: &Value| {
        if let Some(s) = v
            .get("id")
            .and_then(Value::as_str)
            .or_else(|| v.get("slug").and_then(Value::as_str))
            .or_else(|| v.get("name").and_then(Value::as_str))
            .or_else(|| v.as_str())
        {
            if !s.is_empty() && s.len() <= 32 {
                all.push(s.to_owned());
            }
        } else if let Some(n) = v
            .get("id")
            .and_then(Value::as_u64)
            .or_else(|| v.get("regionId").and_then(Value::as_u64))
        {
            all.push(n.to_string());
        }
    };
    if let Some(items) = data
        .get("regions")
        .and_then(Value::as_array)
        .or_else(|| data.as_array())
    {
        for item in items {
            push(&mut all, item);
        }
    }
    all.sort();
    all.dedup();
    let upper = prefix.to_ascii_uppercase();
    let filtered: Vec<String> = all
        .into_iter()
        .filter(|c| c.to_ascii_uppercase().starts_with(&upper))
        .collect();
    let total = filtered.len();
    Ok(capped(filtered, total))
}

#[cfg(test)]
mod tests {
    use super::template_class;

    #[test]
    fn rejects_arbitrary_templates() {
        assert!(template_class("https://example.com/x").is_none());
        assert!(template_class("beacon://nodes/../../admin").is_none());
        assert!(template_class("beacon://unknown/{id}").is_none());
    }

    #[test]
    fn accepts_known_templates_and_concrete() {
        assert!(template_class("beacon://nodes/{id}").is_some());
        assert!(template_class("beacon://iatas/AR").is_some());
        assert!(template_class("beacon://server/capabilities").is_some());
    }
}
