//! Expert gateway: list / describe / execute over the 54-read registry.
//! Additive in PR06; legacy tools are not publicly advertised. No selectable profiles.

use beacon_api::{
    client::{BeaconClient, ErrorCode, GatewayError, Operation},
    registry::{REGISTRY, find_by_key},
};
use serde_json::{Value, json};

pub const MAX_LIST: usize = 50;
pub const DEFAULT_LIST: usize = 20;

fn invalid(message: impl Into<String>) -> GatewayError {
    GatewayError::new(ErrorCode::InvalidArgument, message)
}

pub fn categories() -> Vec<&'static str> {
    let mut categories = std::collections::BTreeSet::new();
    for entry in REGISTRY {
        if let Some((category, _)) = entry.key.split_once('.') {
            categories.insert(category);
        }
    }
    categories.into_iter().collect()
}

pub fn list(
    category: Option<&str>,
    limit: usize,
    continuation: Option<&str>,
) -> Result<Value, GatewayError> {
    if limit == 0 || limit > MAX_LIST {
        return Err(invalid("limit must be from 1 to 50"));
    }
    // Derive category validation from the same registry used to populate
    // discovery. An unknown category is not an empty valid result.
    let valid_categories = categories();
    if let Some(category) = category
        && !valid_categories.contains(&category)
    {
        return Err(invalid(format!(
            "unknown discovery category '{category}'; valid categories: {}",
            valid_categories.join(", ")
        )));
    }
    // Collect full filtered catalog (cheap, no upstream) then bound with an
    // opaque offset continuation so all 54 keys stay discoverable despite
    // the max-50 per-call bound. Token binds op + category filter.
    let mut all = Vec::new();
    for entry in REGISTRY {
        let entry_category = entry
            .key
            .split_once('.')
            .map(|(category, _)| category)
            .unwrap_or("");
        if category.is_some_and(|wanted| wanted != entry_category) {
            continue;
        }
        all.push(json!({
            "key": entry.key,
            "category": entry_category,
            "path": format!("GET /api/v1/{}", entry.path),
            "summary": format!("{} ({}; min {})", entry.key, if entry.cost == beacon_api::registry::CostClass::Expensive { "expensive" } else { "normal" }, entry.min_version),
        }));
    }
    let total = all.len();
    let offset: usize = match continuation {
        None => 0,
        Some(token) => {
            let decoded = beacon_api::continuation::decode(token, "explore.list")?;
            if decoded.filters != json!({"category": category}) {
                return Err(invalid("continuation filter mismatch"));
            }
            decoded
                .cursor
                .as_deref()
                .unwrap_or("0")
                .parse::<usize>()
                .map_err(|_| invalid("invalid continuation token"))?
        }
    };
    if offset > total {
        return Err(invalid("invalid continuation token"));
    }
    let end = (offset + limit).min(total);
    let items = all[offset..end].to_vec();
    let has_more = end < total;
    let mut out = json!({
        "items": items,
        "count": items.len(),
        "total": total,
        "hasMore": has_more,
        "truncated": false,
        "categories": valid_categories,
    });
    if has_more {
        let token = beacon_api::continuation::encode(
            "explore.list",
            Some(&end.to_string()),
            None,
            None,
            &json!({"category": category}),
            None,
            None,
            None,
            None,
        )?;
        out["nextCursor"] = json!(token);
    }
    Ok(out)
}

fn tool_document(name: &str) -> Option<(&'static str, Value)> {
    macro_rules! load {
        ($file:expr) => {
            serde_json::from_str::<Value>(include_str!($file)).ok()
        };
    }
    for (file, document) in [
        ("core", load!("core-tool-definitions.json")),
        ("packet", load!("packet-tool-definitions.json")),
        ("routing", load!("routing-tool-definitions.json")),
        ("analytics", load!("analytics-tool-definitions.json")),
        ("extra", load!("extra-tool-definitions.json")),
    ]
    .into_iter()
    {
        if let Some(document) = document
            && let Some(tool) = document.get(name)
        {
            let _ = file;
            return Some((file, tool.clone()));
        }
    }
    None
}

pub fn tool_for_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "server.info" => "beacon_get_server_info",
        "iata.list" => "beacon_list_iatas",
        "iata.get" => "beacon_get_iata",
        "iata.border" => "beacon_get_iata_border",
        "region.list" => "beacon_list_regions",
        "region.get" => "beacon_get_region",
        "scope.list" => "beacon_list_scopes",
        "scope.get" => "beacon_get_scope",
        "node.search" => "beacon_search_nodes",
        "node.get" => "beacon_get_node",
        "node.activity" => "beacon_get_node_activity",
        "node.neighbors" => "beacon_get_node_neighbors",
        "node.observations" => "beacon_get_node_observations",
        "node.poller" => "beacon_get_node_poller",
        "node.polling" => "beacon_get_node_polling",
        "node.telemetry" => "beacon_get_node_telemetry",
        "node.telemetry_latest" => "beacon_list_latest_node_telemetry",
        "observer.search" => "beacon_search_observers",
        "observer.get" => "beacon_get_observer",
        "observer.activity" => "beacon_get_observer_activity",
        "observer.adverts" => "beacon_get_observer_adverts",
        "observer.telemetry" => "beacon_get_observer_telemetry",
        "observer.directory" => "beacon_list_observer_directory",
        "packet.search" => "beacon_search_packets",
        "packet.get" => "beacon_get_packet",
        "packet.backfill" => "beacon_backfill_packets",
        "message.search" => "beacon_search_messages",
        "message.backfill" => "beacon_backfill_messages",
        "channel.list" => "beacon_list_channels",
        "channel.get" => "beacon_get_channel",
        "channel.messages" => "beacon_get_channel_messages",
        "route.list" => "beacon_list_routes",
        "route.search" => "beacon_search_routes",
        "route.cross" => "beacon_find_cross_iata_routes",
        "route.observations" => "beacon_get_route_observations",
        "trace.search" => "beacon_search_traces",
        "trace.get" => "beacon_get_trace",
        "stats.top_advertisers" => "beacon_get_top_advertisers",
        "stats.overview" => "beacon_get_network_overview",
        "stats.series" => "beacon_get_network_series",
        "stats.observer_comparison" => "beacon_compare_observers",
        "broker.list" => "beacon_list_brokers",
        "broker.sources" => "beacon_list_broker_sources",
        "stats.clock_drift" => "beacon_get_clock_drift",
        "stats.node_types" => "beacon_get_node_types",
        "stats.observation_stats" => "beacon_get_observation_stats",
        "stats.path_stats" => "beacon_get_path_stats",
        "stats.payload_breakdown" => "beacon_get_payload_breakdown",
        "stats.radio_presets" => "beacon_get_radio_presets",
        "stats.scope_stats" => "beacon_get_scope_stats",
        "stats.signal" => "beacon_get_signal_stats",
        "stats.top_nodes" => "beacon_get_top_nodes",
        "stats.top_observers" => "beacon_get_top_observers",
        "stats.top_talkers" => "beacon_get_top_talkers",
        _ => return None,
    })
}

pub fn describe(key: &str) -> Result<Value, GatewayError> {
    let meta = find_by_key(key).ok_or_else(|| invalid("unknown operation"))?;
    let tool_name = tool_for_key(key).ok_or_else(|| invalid("unknown operation"))?;
    let (_, tool) = tool_document(tool_name).ok_or_else(|| invalid("unknown operation"))?;
    Ok(json!({
        "key": meta.key,
        "tool": tool_name,
        "path": format!("GET /api/v1/{}", meta.path),
        "inputSchema": operation_input_schema(key, tool.get("inputSchema").cloned().unwrap_or(Value::Null))?,
        "outputSchema": tool.get("outputSchema").cloned().unwrap_or(Value::Null),
        "example": meta.example_query,
        "capabilities": {
            "cost": format!("{:?}", meta.cost),
            "minVersion": meta.min_version,
            "pagination": meta.pagination,
            "timeWindow": meta.time_window,
        },
        "limitations": meta.error_recovery,
    }))
}

/// A single mapping for operation-facing identifiers whose public names or
/// representations differ from the internal typed handlers. Both discovery
/// and execution use it; never expose a handler-only parameter as a public
/// operation argument.
#[derive(Clone, Copy)]
enum IdentifierKind {
    Text,
    NumberAsText,
    ChannelAsText,
    ChannelAsNumber,
}

#[derive(Clone, Copy)]
struct IdentifierArgument {
    public: &'static str,
    legacy: &'static str,
    alias: Option<&'static str>,
    kind: IdentifierKind,
}

fn identifier_argument(key: &str) -> Option<IdentifierArgument> {
    use IdentifierKind::*;
    let (public, legacy, alias, kind) = match key {
        "iata.get" | "iata.border" => ("iata", "id", None, Text),
        "region.get" => ("regionId", "id", None, NumberAsText),
        "scope.get" => ("scope", "id", None, Text),
        "channel.get" => ("id", "id", Some("channelID"), ChannelAsText),
        "channel.messages" => ("id", "channelId", Some("channelID"), ChannelAsNumber),
        _ => return None,
    };
    Some(IdentifierArgument {
        public,
        legacy,
        alias,
        kind,
    })
}

fn operation_input_schema(key: &str, mut schema: Value) -> Result<Value, GatewayError> {
    let Some(spec) = identifier_argument(key) else {
        return Ok(schema);
    };
    let schema_error =
        || GatewayError::new(ErrorCode::Unavailable, "Invalid expert operation schema");
    let properties = schema["properties"]
        .as_object_mut()
        .ok_or_else(schema_error)?;
    let legacy = properties.remove(spec.legacy).ok_or_else(schema_error)?;
    let number = json!({"type": "integer", "minimum": 1, "maximum": i32::MAX});
    let property = match spec.kind {
        IdentifierKind::Text => legacy,
        IdentifierKind::NumberAsText => number,
        IdentifierKind::ChannelAsText | IdentifierKind::ChannelAsNumber => json!({
            "anyOf": [
                number,
                {"type": "string", "pattern": "^[0-9]*[1-9][0-9]*$", "maxLength": 10,
                 "description": "Positive decimal channel ID, at most 2147483647."}
            ]
        }),
    };
    properties.insert(spec.public.to_owned(), property.clone());
    if let Some(alias) = spec.alias {
        properties.insert(alias.to_owned(), property);
    }
    let required = schema["required"].as_array_mut().ok_or_else(schema_error)?;
    required.retain(|field| field.as_str() != Some(spec.legacy));
    if let Some(alias) = spec.alias {
        // Exactly one of the canonical name and the supported legacy alias.
        schema["oneOf"] = json!([
            {"required": [spec.public]},
            {"required": [alias]}
        ]);
    } else {
        required.push(json!(spec.public));
    }
    Ok(schema)
}

/// Translate only the identifier mapping; the typed handler owns validation
/// of all remaining filters. Explicit handler-only names cannot bypass the
/// public operation contract.
fn translate_operation_args(
    key: &str,
    object: &serde_json::Map<String, Value>,
) -> Result<rmcp::model::JsonObject, GatewayError> {
    let mut legacy = object.clone();
    legacy.remove("continuation");
    let Some(spec) = identifier_argument(key) else {
        return Ok(legacy);
    };
    if spec.public != spec.legacy && legacy.contains_key(spec.legacy) {
        return Err(invalid(format!("unknown filter: {}", spec.legacy)));
    }
    let primary = legacy.remove(spec.public);
    let alias = spec.alias.and_then(|name| legacy.remove(name));
    if primary.is_some() && alias.is_some() {
        return Err(invalid("provide exactly one identifier"));
    }
    let value = primary
        .or(alias)
        .ok_or_else(|| invalid(format!("missing {}", spec.public)))?;
    let mapped = match spec.kind {
        IdentifierKind::Text => {
            if !value.is_string() {
                return Err(invalid(format!("{} must be a string", spec.public)));
            }
            value
        }
        IdentifierKind::NumberAsText => {
            let number = value
                .as_u64()
                .filter(|n| (1..=i32::MAX as u64).contains(n))
                .ok_or_else(|| invalid(format!("{} must be a positive integer", spec.public)))?;
            json!(number.to_string())
        }
        IdentifierKind::ChannelAsText | IdentifierKind::ChannelAsNumber => {
            let number = value
                .as_u64()
                .or_else(|| {
                    value.as_str().and_then(|s| {
                        if s.len() <= 10 && s.bytes().all(|b| b.is_ascii_digit()) {
                            s.parse::<u64>().ok()
                        } else {
                            None
                        }
                    })
                })
                .filter(|n| (1..=i32::MAX as u64).contains(n))
                .ok_or_else(|| invalid("invalid channel id"))?;
            match spec.kind {
                IdentifierKind::ChannelAsText => json!(number.to_string()),
                _ => json!(number),
            }
        }
    };
    legacy.insert(spec.legacy.to_owned(), mapped);
    Ok(legacy)
}

/// Single canonical execution path (R03): every one of the 54 public reads
/// is dispatched to the proven legacy typed handler for its tool, never to a
/// generic raw query builder. Validation, required path params, mutual
/// exclusions, serialization (IATA uppercase, iatas comma-join, UUID/hex/
#[allow(clippy::too_many_lines)]
pub async fn execute(client: &BeaconClient, key: &str, args: Value) -> Result<Value, GatewayError> {
    let meta = find_by_key(key).ok_or_else(|| invalid("unknown operation"))?;
    if meta.operation == Operation::WsTicket {
        return Err(invalid("prohibited operation"));
    }
    // Args must be a bounded object; `continuation` is the only opaque token
    // accepted, all other fields are validated by the legacy typed handler
    // (unknown fields rejected pre-network with zero upstream calls).
    let object = args
        .as_object()
        .ok_or_else(|| invalid("invalid arguments"))?;
    for (field, value) in object {
        if field != "continuation" && (field.len() > 64 || field.chars().any(char::is_control)) {
            return Err(invalid("invalid argument name"));
        }
        if field == "continuation" {
            let text = value
                .as_str()
                .ok_or_else(|| invalid("invalid continuation token"))?;
            if text.len() > 4096 {
                return Err(invalid("continuation too large"));
            }
        } else if let Some(text) = value.as_str()
            && (text.len() > 8192 || text.contains("..") || text.chars().any(char::is_control))
        {
            return Err(invalid("invalid argument value"));
        }
    }
    // Continuation replay: decode op-bound token, verify operation + filters,
    // inject upstream cursor fields, drop the opaque token before dispatch.
    // Wrong-op, changed-filter, tampered and oversized tokens are rejected
    // pre-network. Backfill-style ops never mint tokens (see below).
    if key == "broker.sources" && object.contains_key("continuation") {
        return Err(invalid(
            "broker.sources is an unpaged array; continuation is unsupported",
        ));
    }
    let mut effective = object.clone();
    if let Some(token) = object.get("continuation").and_then(Value::as_str) {
        let decoded = beacon_api::continuation::decode(token, key)?;
        let mut expected_filters = serde_json::Map::new();
        for (k, v) in object {
            if k != "continuation" {
                expected_filters.insert(k.clone(), v.clone());
            }
        }
        if decoded.filters != Value::Object(expected_filters) {
            return Err(invalid("continuation filter mismatch"));
        }
        effective.remove("continuation");
        if let Some(cursor) = decoded.cursor {
            let cursor = cursor
                .parse::<u64>()
                .map_err(|_| invalid("invalid continuation cursor"))?;
            effective.insert("cursor".to_owned(), Value::from(cursor));
        }
        if let Some(page_cursor) = decoded.page_cursor {
            effective.insert("pageCursor".to_owned(), Value::from(page_cursor));
        }
        if let Some(cursor_id) = decoded.cursor_id {
            if key == "trace.search" {
                effective.insert("cursorTag".to_owned(), Value::from(cursor_id));
            } else {
                let cursor_id = cursor_id
                    .parse::<u64>()
                    .map_err(|_| invalid("invalid continuation cursorId"))?;
                effective.insert("cursorId".to_owned(), Value::from(cursor_id));
            }
        }
    }
    let tool_name = tool_for_key(key).ok_or_else(|| invalid("unknown operation"))?;
    // Canonical args: operation-key names mapped once to legacy tool names.
    // Wrong operation-key fields are rejected here pre-network; the legacy
    // handler then enforces the rest of its exact contract.
    let arguments = translate_operation_args(key, &effective)?;
    // Dispatch to the legacy typed handler that owns this tool. Each handler
    // validates its exact field allowlist and serializes queries exactly as
    // the pinned upstream expects; unknown fields are rejected with zero
    // upstream calls. No guessed IDs, no JSON-string array encoding.
    let result = dispatch_legacy(client, tool_name, arguments).await?;
    // Wrap upstream cursor state in the versioned opaque token bound to
    // op + exact filters + sort/order/window. Nonpageable truncations never
    // mint a token (hasMore:false + truncated, no cursor).
    let mut out =
        json!({"data": result.get("data").cloned().unwrap_or_else(|| result.clone()), "key": key});
    // Legacy handlers return either the bare upstream value or
    // {"items","pagination"}. Extract pagination if present.
    let inner = out.get("data").cloned().unwrap_or(Value::Null);
    if let Some(pagination) = inner.get("pagination")
        && pagination
            .get("hasMore")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        && let Some(next) = pagination.get("nextCursor")
    {
        // The token codec stores cursor components as strings; restore numeric
        // JSON arguments on replay. Preserve compound route/trace tie-breakers.
        let cursor = next
            .get("cursor")
            .and_then(Value::as_u64)
            .map(|n| n.to_string());
        let page_cursor = next.get("pageCursor").and_then(Value::as_str);
        let cursor_id = if key == "trace.search" {
            next.get("cursorTag")
                .and_then(Value::as_str)
                .map(str::to_owned)
        } else {
            next.get("cursorId")
                .and_then(Value::as_u64)
                .map(|n| n.to_string())
        };
        let mut filters = serde_json::Map::new();
        for (k, v) in object {
            if k != "continuation" {
                filters.insert(k.clone(), v.clone());
            }
        }
        let sort = object.get("sort").and_then(Value::as_str);
        let order = object.get("order").and_then(Value::as_str);
        let since = object.get("since").and_then(Value::as_str);
        let until = object.get("until").and_then(Value::as_str);
        if cursor.is_some() || page_cursor.is_some() {
            let token = beacon_api::continuation::encode(
                key,
                cursor.as_deref(),
                page_cursor,
                cursor_id.as_deref(),
                &Value::Object(filters),
                sort,
                order,
                since,
                until,
            )?;
            out["continuation"] = json!(token);
        }
    }
    // Output bound: arrays longer than the requested limit are truncated to
    // exactly limit with hasMore:false + truncated:true and no cursor.
    if let Some(limit) = object.get("limit").and_then(Value::as_u64)
        && let Some(items) = out
            .get_mut("data")
            .and_then(|d| d.get_mut("items"))
            .and_then(Value::as_array_mut)
        && items.len() > limit as usize
    {
        let limit = limit as usize;
        items.truncate(limit);
        out["data"]["pagination"] = json!({"hasMore": false, "truncated": true});
        if let Some(obj) = out.as_object_mut() {
            obj.remove("continuation");
        }
    }
    Ok(out)
}

async fn dispatch_legacy(
    client: &BeaconClient,
    tool_name: &str,
    arguments: rmcp::model::JsonObject,
) -> Result<Value, GatewayError> {
    use crate::{
        analytics_tools::AnalyticsTools, extra_tools::ExtraTools, packet_tools::PacketTools,
        routing_tools::RoutingTools, tools::CoreTools,
    };
    let args = Some(arguments);
    // Owner check first so unknown tools fail fast without network.
    let core = CoreTools::new(client.clone());
    if core.definition(tool_name).is_some() {
        return core
            .execute(tool_name, args)
            .await
            .map(|data| json!({"data": data}));
    }
    let packet = PacketTools::new(client.clone());
    if packet.definition(tool_name).is_some() {
        return packet
            .execute(tool_name, args)
            .await
            .map(|data| json!({"data": data}));
    }
    let routing = RoutingTools::new(client.clone());
    if routing.definition(tool_name).is_some() {
        return routing
            .execute(tool_name, args)
            .await
            .map(|data| json!({"data": data}));
    }
    let analytics = AnalyticsTools::new(client.clone());
    if analytics.definition(tool_name).is_some() {
        return analytics
            .execute(tool_name, args)
            .await
            .map(|data| json!({"data": data}));
    }
    let extra = ExtraTools::new(client.clone());
    if extra.definition(tool_name).is_some() {
        return extra
            .execute(tool_name, args)
            .await
            .map(|data| json!({"data": data}));
    }
    Err(invalid("unknown operation"))
}

#[cfg(test)]
mod tests {
    use super::{describe, list, tool_for_key};
    use beacon_api::registry::REGISTRY;

    #[test]
    fn all_54_keys_have_tool_mapping() {
        assert_eq!(REGISTRY.len(), 54);
        for entry in REGISTRY {
            assert!(tool_for_key(entry.key).is_some(), "{}", entry.key);
            let described = describe(entry.key).unwrap();
            assert!(described.get("inputSchema").is_some());
            assert!(described.get("outputSchema").is_some());
        }
    }

    #[test]
    fn list_bounded_and_ws_ticket_absent() {
        let page = list(None, 20, None).unwrap();
        assert_eq!(page["count"], 20);
        assert_eq!(page["total"], 54);
        assert!(list(None, 51, None).is_err());
        let text = serde_json::to_string(&page).unwrap();
        assert!(!text.contains("ws-ticket"));
        let error = list(Some("no-such-category"), 20, None).unwrap_err();
        assert_eq!(error.code, beacon_api::client::ErrorCode::InvalidArgument);
        assert!(error.message.contains("valid categories"));
        // Full catalog discoverable via bounded pages + continuation.
        let mut seen = 0usize;
        let mut continuation: Option<String> = None;
        for _ in 0..5 {
            let chunk = list(None, 20, continuation.as_deref()).unwrap();
            seen += chunk["count"].as_u64().unwrap_or(0) as usize;
            if chunk["hasMore"].as_bool().unwrap_or(false) {
                continuation = Some(chunk["nextCursor"].as_str().unwrap_or("").to_owned());
                assert!(!continuation.as_deref().unwrap_or("").is_empty());
            } else {
                continuation = None;
                break;
            }
        }
        assert_eq!(seen, 54);
        assert!(continuation.is_none());
    }
}

use rmcp::model::{JsonObject, Tool};

const EXPLORE_NAME: &str = "beacon_explore";

fn explore_definition() -> Option<Tool> {
    let document = include_str!("explore-tool-definitions.json");
    let value: Value = serde_json::from_str(document).ok()?;
    serde_json::from_value(value.get(EXPLORE_NAME)?.clone()).ok()
}

#[derive(Clone)]
pub struct ExploreTools {
    client: BeaconClient,
}

impl ExploreTools {
    pub fn new(client: BeaconClient) -> Self {
        Self { client }
    }

    /// Reuse the canonical expert execution and token codec for task
    /// workflows that expose the same paged operation. Preserve the raw
    /// data projection and move the issued continuation into its envelope.
    pub(crate) async fn execute_paged_task(
        &self,
        key: &str,
        args: JsonObject,
    ) -> Result<Value, GatewayError> {
        let mut result = execute(&self.client, key, Value::Object(args)).await?;
        let token = result.get("continuation").cloned();
        let data = result
            .get_mut("data")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| GatewayError::new(ErrorCode::Unavailable, "Invalid paged response"))?;
        if let Some(token) = token {
            data.insert("continuation".to_owned(), token);
        }
        Ok(Value::Object(std::mem::take(data)))
    }

    pub fn list(&self) -> Vec<Tool> {
        explore_definition().into_iter().collect()
    }

    pub fn definition(&self, name: &str) -> Option<Tool> {
        if name == EXPLORE_NAME {
            explore_definition()
        } else {
            None
        }
    }

    pub async fn execute(
        &self,
        name: &str,
        arguments: Option<JsonObject>,
    ) -> Result<Value, GatewayError> {
        if name != EXPLORE_NAME {
            return Err(invalid("unknown Beacon tool"));
        }
        let args = arguments.unwrap_or_default();
        let mode = args
            .get("mode")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("mode is required"))?;
        match mode {
            "list" => {
                let category = args.get("category").and_then(Value::as_str);
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(DEFAULT_LIST as u64) as usize;
                let continuation = args.get("continuation").and_then(Value::as_str);
                list(category, limit, continuation)
            }
            "describe" => {
                let operation = args
                    .get("operation")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid("operation is required"))?;
                describe(operation)
            }
            "execute" => {
                let operation = args
                    .get("operation")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid("operation is required"))?;
                let mut operation_args = args
                    .get("args")
                    .cloned()
                    .unwrap_or(Value::Object(Default::default()));
                if let Some(continuation) = args.get("continuation") {
                    let object = operation_args
                        .as_object_mut()
                        .ok_or_else(|| invalid("invalid arguments"))?;
                    if object.contains_key("continuation") {
                        return Err(invalid("provide continuation only once"));
                    }
                    object.insert("continuation".to_owned(), continuation.clone());
                }
                execute(&self.client, operation, operation_args).await
            }
            _ => Err(invalid("unknown mode")),
        }
    }
}
