//! Additional fixed public Beacon v2.3 REST reads.
//! No caller-supplied URL, HTTP method, credentials or administrative paths.
use crate::{packet_tools::timestamp, tools::page};
use beacon_api::client::{BeaconClient, ErrorCode, GatewayError, Operation};
use rmcp::model::{JsonObject, Tool};
use serde_json::{Value, json};

const NAMES: [&str; 34] = [
    "beacon_get_node_reach",
    "beacon_get_area_carriers",
    "beacon_get_route_crossings",
    "beacon_list_brokers",
    "beacon_list_broker_sources",
    "beacon_get_channel",
    "beacon_get_iata",
    "beacon_get_iata_border",
    "beacon_backfill_messages",
    "beacon_get_node_activity",
    "beacon_get_node_neighbors",
    "beacon_get_node_observations",
    "beacon_get_node_poller",
    "beacon_get_node_polling",
    "beacon_get_node_telemetry",
    "beacon_list_latest_node_telemetry",
    "beacon_get_observer_adverts",
    "beacon_get_observer_telemetry",
    "beacon_list_observer_directory",
    "beacon_backfill_packets",
    "beacon_get_region",
    "beacon_get_route_observations",
    "beacon_get_scope",
    "beacon_get_clock_drift",
    "beacon_get_node_types",
    "beacon_get_observation_stats",
    "beacon_get_path_stats",
    "beacon_get_payload_breakdown",
    "beacon_get_radio_presets",
    "beacon_get_scope_stats",
    "beacon_get_signal_stats",
    "beacon_get_top_nodes",
    "beacon_get_top_observers",
    "beacon_get_top_talkers",
];

#[derive(Clone)]
pub struct ExtraTools {
    client: BeaconClient,
}

#[derive(Clone, Copy)]
enum Shape {
    Object,
    Page,
    Array,
}

fn invalid(message: impl Into<String>) -> GatewayError {
    GatewayError::new(ErrorCode::InvalidArgument, message)
}

fn operation(name: &str) -> Option<(Operation, Shape)> {
    use Operation::*;
    use Shape::*;
    Some(match name {
        "beacon_get_node_reach" => (NodeReach, Object),
        "beacon_get_area_carriers" => (AreaCarriers, Object),
        "beacon_get_route_crossings" => (RouteCrossings, Object),
        "beacon_list_brokers" => (Brokers, Array),
        "beacon_list_broker_sources" => (BrokerSources, Array),
        "beacon_get_channel" => (ChannelDetail, Object),
        "beacon_get_iata" => (IataDetail, Object),
        "beacon_get_iata_border" => (IataBorder, Object),
        "beacon_backfill_messages" => (MessagesBackfill, Array),
        "beacon_get_node_activity" => (NodeActivity, Object),
        "beacon_get_node_neighbors" => (NodeNeighbors, Array),
        "beacon_get_node_observations" => (NodeObservations, Page),
        "beacon_get_node_poller" => (NodePoller, Object),
        "beacon_get_node_polling" => (NodePolling, Object),
        "beacon_get_node_telemetry" => (NodeTelemetry, Object),
        "beacon_list_latest_node_telemetry" => (NodeLatestTelemetry, Object),
        "beacon_get_observer_adverts" => (ObserverAdverts, Page),
        "beacon_get_observer_telemetry" => (ObserverTelemetry, Object),
        "beacon_list_observer_directory" => (ObserverDirectory, Page),
        "beacon_backfill_packets" => (PacketsBackfill, Array),
        "beacon_get_region" => (RegionDetail, Object),
        "beacon_get_route_observations" => (RouteObservations, Object),
        "beacon_get_scope" => (ScopeDetail, Object),
        "beacon_get_clock_drift" => (ClockDrift, Array),
        "beacon_get_node_types" => (NodeTypes, Array),
        "beacon_get_observation_stats" => (ObservationStats, Array),
        "beacon_get_path_stats" => (PathStats, Object),
        "beacon_get_payload_breakdown" => (PayloadBreakdown, Array),
        "beacon_get_radio_presets" => (RadioPresets, Array),
        "beacon_get_scope_stats" => (ScopeStats, Array),
        "beacon_get_signal_stats" => (SignalStats, Object),
        "beacon_get_top_nodes" => (TopNodes, Array),
        "beacon_get_top_observers" => (TopObservers, Array),
        "beacon_get_top_talkers" => (TopTalkers, Array),
        _ => return None,
    })
}

fn duration(value: &str) -> Result<u32, GatewayError> {
    if !value.is_ascii() {
        return Err(invalid("invalid duration"));
    }
    let (amount, unit) = value.split_at(value.len().saturating_sub(1));
    let amount: u32 = amount.parse().map_err(|_| invalid("invalid duration"))?;
    let minutes = match unit {
        "m" => amount,
        "h" => amount
            .checked_mul(60)
            .ok_or_else(|| invalid("invalid duration"))?,
        _ => return Err(invalid("duration must use whole minutes or hours")),
    };
    if minutes == 0 || minutes > 43_200 {
        return Err(invalid("range must be between 1 minute and 720 hours"));
    }
    Ok(minutes)
}

fn iata(value: &str) -> Result<String, GatewayError> {
    let value = value.trim();
    if value.len() != 3 || !value.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(invalid("invalid IATA code"));
    }
    Ok(value.to_ascii_uppercase())
}

pub(crate) fn analysis_areas(value: &Value, max: usize) -> Result<Vec<String>, GatewayError> {
    let codes = value
        .as_array()
        .filter(|codes| !codes.is_empty() && codes.len() <= max)
        .ok_or_else(|| invalid("invalid analysis area list"))?;
    let mut result = Vec::new();
    for code in codes {
        let code = iata(code.as_str().ok_or_else(|| invalid("invalid IATA"))?)?;
        if !result.contains(&code) {
            result.push(code);
        }
    }
    Ok(result)
}

/// Shared preflight for both the expert and composite analysis paths.
pub(crate) fn analysis_sides(
    first: &Value,
    second: &Value,
    max: usize,
) -> Result<(Vec<String>, Vec<String>), GatewayError> {
    let first = analysis_areas(first, max)?;
    let second = analysis_areas(second, max)?;
    if first.iter().any(|code| second.contains(code)) {
        return Err(invalid("an area cannot be on both sides"));
    }
    Ok((first, second))
}

pub(crate) fn analysis_number(value: &Value, maximum: u64) -> Result<u64, GatewayError> {
    value
        .as_u64()
        .filter(|n| (1..=maximum).contains(n))
        .ok_or_else(|| invalid("invalid analysis range"))
}

impl ExtraTools {
    pub fn new(client: BeaconClient) -> Self {
        Self { client }
    }

    pub fn list(&self) -> Vec<Tool> {
        NAMES
            .iter()
            .filter_map(|name| self.definition(name))
            .collect()
    }

    pub fn definition(&self, name: &str) -> Option<Tool> {
        operation(name)?;
        crate::tools::tool_definition(include_str!("extra-tool-definitions.json"), name)
    }

    pub async fn execute(
        &self,
        name: &str,
        arguments: Option<JsonObject>,
    ) -> Result<Value, GatewayError> {
        let (op, shape) = operation(name).ok_or_else(|| invalid("unknown Beacon tool"))?;
        let definition = self
            .definition(name)
            .ok_or_else(|| invalid("unknown Beacon tool"))?;
        let raw = arguments.unwrap_or_default();
        let properties = definition.input_schema["properties"]
            .as_object()
            .ok_or_else(|| invalid("invalid tool contract"))?;
        if raw.keys().any(|key| !properties.contains_key(key)) {
            return Err(invalid("unknown filter"));
        }
        for required in definition
            .input_schema
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(key) = required.as_str()
                && !raw.contains_key(key)
            {
                return Err(invalid(format!("missing {key}")));
            }
        }
        if raw.contains_key("region") && raw.contains_key("regionId")
            || raw.contains_key("iata") && raw.contains_key("iatas")
        {
            return Err(invalid("mutually exclusive location filters"));
        }
        if name == "beacon_get_route_observations"
            && (raw.contains_key("range")
                && (raw.contains_key("since")
                    || raw.contains_key("until")
                    || raw.contains_key("pageCursor"))
                || raw.contains_key("since") != raw.contains_key("until"))
        {
            return Err(invalid(
                "range is exclusive with the explicit window and cursor; since and until must be paired",
            ));
        }
        let limit = match raw.get("limit") {
            Some(value) => value.as_u64().ok_or_else(|| invalid("invalid limit"))?,
            None if op == Operation::AreaCarriers => 15,
            None => 20,
        };
        if !(1..=50).contains(&limit) {
            return Err(invalid("limit must be from 1 to 50"));
        }

        if op == Operation::AreaCarriers && limit > 30 {
            return Err(invalid("carrier limit must be from 1 to 30"));
        }
        let sides = match op {
            Operation::AreaCarriers => Some(("fromIata", "toIata", 10)),
            Operation::RouteCrossings => Some(("sideA", "sideB", 20)),
            _ => None,
        };
        if let Some((a, b, max)) = sides {
            analysis_sides(&raw[a], &raw[b], max)?;
        }

        let identifier = match op {
            Operation::ChannelDetail
            | Operation::RegionDetail
            | Operation::IataDetail
            | Operation::IataBorder
            | Operation::NodeActivity
            | Operation::NodeNeighbors
            | Operation::NodeReach
            | Operation::NodeObservations
            | Operation::NodePoller
            | Operation::NodePolling
            | Operation::NodeTelemetry
            | Operation::ObserverAdverts
            | Operation::ObserverTelemetry
            | Operation::ScopeDetail => Some(
                raw.get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid("id must be a string"))?
                    .to_owned(),
            ),
            Operation::RouteObservations => {
                let code = iata(
                    raw.get("iata")
                        .and_then(Value::as_str)
                        .ok_or_else(|| invalid("missing route IATA"))?,
                )?;
                let hash = raw
                    .get("pathKey")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid("missing pathKey"))?;
                Some(format!("{code}:{hash}"))
            }
            _ => None,
        };
        let mut query: Vec<(&str, String)> = Vec::new();
        let mut start = None;
        let mut end = None;
        for (key, value) in &raw {
            if key == "id"
                || key == "pathKey"
                || key == "limit"
                || key == "iata" && name == "beacon_get_route_observations"
            {
                continue;
            }
            let converted = match key.as_str() {
                "fromIata" | "toIata" | "sideA" | "sideB" => {
                    let max = if op == Operation::AreaCarriers {
                        10
                    } else {
                        20
                    };
                    analysis_areas(value, max)?.join(",")
                }
                "hours" | "maxHops" => {
                    let maximum = if key == "hours" { 72 } else { 63 };
                    let number = analysis_number(value, maximum)?;
                    number.to_string()
                }
                "iatas" => {
                    let codes = value.as_array().ok_or_else(|| invalid("invalid iatas"))?;
                    if codes.is_empty() || codes.len() > 20 {
                        return Err(invalid("iatas must contain 1-20 values"));
                    }
                    codes
                        .iter()
                        .map(|code| iata(code.as_str().ok_or_else(|| invalid("invalid IATA"))?))
                        .collect::<Result<Vec<_>, _>>()?
                        .join(",")
                }
                "iata" => iata(value.as_str().ok_or_else(|| invalid("invalid iata"))?)?,
                "since" | "until" => {
                    let ms =
                        timestamp(value.as_str().ok_or_else(|| invalid("invalid timestamp"))?)?;
                    if key == "since" {
                        start = Some(ms);
                    } else {
                        end = Some(ms);
                    }
                    ms.to_string()
                }
                "range" => {
                    let text = value.as_str().ok_or_else(|| invalid("invalid duration"))?;
                    let minutes = duration(text)?;
                    if op == Operation::NodeActivity && minutes < 60 {
                        return Err(invalid("node activity range must be at least 1h"));
                    }
                    if op == Operation::NodeTelemetry
                        && !["24h", "72h", "168h", "720h"].contains(&text)
                    {
                        return Err(invalid("invalid node telemetry range"));
                    }
                    text.to_owned()
                }
                "cursor" | "afterId" | "afterObservationId" | "regionId" | "payloadType"
                | "routeType" => {
                    let number = value.as_u64().ok_or_else(|| invalid("invalid integer"))?;
                    if number > 9_007_199_254_740_991
                        || key == "regionId" && (number == 0 || number > i32::MAX as u64)
                        || key == "payloadType" && number > 32767
                        || key == "routeType" && number > 3
                    {
                        return Err(invalid("integer outside supported range"));
                    }
                    number.to_string()
                }
                "interval" if op == Operation::NodeTelemetry => {
                    let text = value.as_str().ok_or_else(|| invalid("invalid interval"))?;
                    if !["1h", "6h", "24h"].contains(&text) {
                        return Err(invalid("invalid node telemetry interval"));
                    }
                    text.to_owned()
                }
                "include" if op == Operation::NodeTelemetry => {
                    if value.as_str() != Some("untrusted") {
                        return Err(invalid("invalid node telemetry include"));
                    }
                    "untrusted".to_owned()
                }
                "keyKnown" => value
                    .as_bool()
                    .ok_or_else(|| invalid("invalid boolean"))?
                    .to_string(),
                _ => {
                    let text = value
                        .as_str()
                        .ok_or_else(|| invalid("invalid text filter"))?;
                    if text.trim().is_empty()
                        || text.len() > 512
                        || text.chars().any(char::is_control)
                    {
                        return Err(invalid("invalid text filter"));
                    }
                    if key == "sort" && !["traffic", "name"].contains(&text)
                        || key == "status" && !["online", "offline"].contains(&text)
                    {
                        return Err(invalid("unsupported sort or status"));
                    }
                    text.to_owned()
                }
            };
            query.push((key.as_str(), converted));
        }
        if start.zip(end).is_some_and(|(since, until)| since >= until) {
            return Err(invalid("since must be before until"));
        }
        // The Beacon server applies a hard page cap, but this gateway is stricter.
        if properties.contains_key("limit")
            && !matches!(
                op,
                Operation::Brokers
                    | Operation::BrokerSources
                    | Operation::NodeNeighbors
                    | Operation::NodeLatestTelemetry
                    | Operation::NodeTypes
                    | Operation::ObservationStats
                    | Operation::PayloadBreakdown
                    | Operation::RadioPresets
                    | Operation::ScopeStats
            )
        {
            query.push(("limit", limit.to_string()));
        }
        // Unpaged public APIs can return large arrays: stop downloading after
        // one extra item rather than buffering and parsing the full response.
        if matches!(shape, Shape::Array) {
            let result = self
                .client
                .array_page_with_id(op, identifier.as_deref(), &query, limit as usize + 1)
                .await?;
            let truncated = !result.complete || result.items.len() > limit as usize;
            let mut pagination = json!({"hasMore": false});
            if truncated {
                pagination["truncated"] = json!(true);
            }
            return Ok(json!({
                "items": result.items.into_iter().take(limit as usize).collect::<Vec<_>>(),
                "pagination": pagination
            }));
        }
        let response = self
            .client
            .request(op, identifier.as_deref(), &query)
            .await?;
        if op == Operation::NodeLatestTelemetry {
            let items = response["items"].as_array().ok_or_else(|| {
                GatewayError::new(
                    ErrorCode::Unavailable,
                    "Beacon returned invalid telemetry list",
                )
            })?;
            let truncated = items.len() > limit as usize;
            let mut pagination = json!({"hasMore": false});
            if truncated {
                pagination["truncated"] = json!(true);
            }
            return Ok(json!({
                "items": items.iter().take(limit as usize).collect::<Vec<_>>(),
                "generatedAt": response["generatedAt"],
                "pagination": pagination
            }));
        }
        match shape {
            Shape::Page => {
                let mut result = page(response.clone(), limit as usize, false)?;
                if name == "beacon_list_observer_directory" {
                    for key in [
                        "windowStart",
                        "windowEnd",
                        "coverage",
                        "sort",
                        "effectiveSort",
                        "generatedAt",
                        "maxObservationCount",
                        "observerTypes",
                    ] {
                        if let Some(value) = response.get(key) {
                            result[key] = value.clone();
                        }
                    }
                }
                Ok(result)
            }
            Shape::Array => Err(GatewayError::new(
                ErrorCode::Unavailable,
                "Unexpected array response path",
            )),
            Shape::Object => {
                if response.is_null() {
                    Ok(json!({"available": false}))
                } else if response.is_object() {
                    Ok(response)
                } else if let Some(items) = response.as_array() {
                    // A few aggregation endpoints legitimately return arrays.
                    Ok(json!({"items":items}))
                } else {
                    Err(GatewayError::new(
                        ErrorCode::Unavailable,
                        "Beacon returned an invalid result",
                    ))
                }
            }
        }
    }
}
