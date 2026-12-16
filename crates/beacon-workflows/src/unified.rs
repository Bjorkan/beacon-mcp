//! Unified 13 task tools + beacon_explore = 14-tool catalog (PR07 breaking cutover).
//! Wrappers over tested legacy handlers with budgets, domain semantics, envelope.

use beacon_api::client::{BeaconClient, ErrorCode, GatewayError};
use rmcp::model::{JsonObject, Tool};
use serde_json::{Map, Value, json};

use crate::{
    analytics_tools::AnalyticsTools,
    composite_tools::CompositeTools,
    context::{Capabilities, RequestContext, Tier, historical_analysis_support},
    envelope::{Completion, SectionStatus},
    explore::ExploreTools,
    extra_tools::{ExtraTools, analysis_number, analysis_sides},
    packet_tools::PacketTools,
    resolver::{EntityType, ResolveInput, Resolved, resolve},
    routing_tools::RoutingTools,
    tools::CoreTools,
};
use beacon_domain::identities::{HashPrefix, NodeId, ObserverId, PublicKey};

pub const UNIFIED_ORDER: [&str; 14] = [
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
];

fn invalid(message: impl Into<String>) -> GatewayError {
    GatewayError::new(ErrorCode::InvalidArgument, message)
}

fn tier_for(args: &Map<String, Value>) -> Tier {
    match args.get("detail").and_then(Value::as_str) {
        Some("full") => Tier::Full,
        Some("standard") => Tier::Standard,
        _ => Tier::Summary,
    }
}

/// Uniform identity-selector rule for status/history/polling paths:
/// pure listing (no identifier) is only valid where documented; otherwise
/// exactly one of id/name is required. pubkey/prefix must be resolved via
/// beacon_search first and are rejected here pre-upstream. Returns the
/// single selector kind or a validation error.
fn single_identity<'a>(
    args: &'a Map<String, Value>,
    tool: &str,
) -> Result<Option<&'a str>, GatewayError> {
    let has_id = args.get("id").and_then(Value::as_str).is_some();
    let has_name = args.get("name").and_then(Value::as_str).is_some();
    let has_key = args.get("pubkey").and_then(Value::as_str).is_some()
        || args.get("prefix").and_then(Value::as_str).is_some();
    if has_key {
        return Err(invalid(format!(
            "{tool} requires a UUID or exact name; resolve public keys via beacon_search first"
        )));
    }
    match (has_id, has_name) {
        (true, true) => Err(invalid("provide exactly one identity selector")),
        (true, false) => Ok(Some("id")),
        (false, true) => Ok(Some("name")),
        (false, false) => Ok(None),
    }
}

#[allow(clippy::too_many_arguments)]
fn envelope_json(
    status: Completion,
    subject: Value,
    query: Value,
    data: Value,
    coverage: String,
    sources: Vec<String>,
    limitations: Vec<String>,
    warnings: Vec<String>,
    next_actions: Vec<String>,
) -> Value {
    let status_str = match status {
        Completion::Complete => "Complete",
        Completion::Partial => "Partial",
        Completion::AmbiguousEntity => "AmbiguousEntity",
        Completion::NotFound => "NotFound",
        Completion::Unsupported => "Unsupported",
        Completion::Unavailable => "Unavailable",
    };
    json!({
        "schemaVersion": "1.0",
        "status": status_str,
        "subject": subject,
        "query": query,
        "data": data,
        "evidence": [],
        "coverage": coverage,
        "sources": sources,
        "limitations": limitations,
        "warnings": warnings,
        "nextActions": next_actions,
    })
}

const REACH_LIMITATION: &str = "Only uniquely attributable first-hop flood packets, seeded through nearby areas (300 km), at most 5000 newest packets before hop filtering; see upstream notes. Since is hour-rounded; no usable hashes or missing observer coverage can mean no attributable evidence. Straight-line observer distances are not direct RF range or present reachability.";
const CARRIER_LIMITATION: &str = "Directional located-sender flood adverts only (nearest recorded area determines sender side); up to 5000 newest adverts and 60000 paths. Even truncated=false is not proof of completeness. Exact, likely and ambiguous relay matches differ; no failover inference.";
const CROSSING_LIMITATION: &str = "Sampled packets heard on both sides (up to 2000 newest; upstream may read fewer; see notes). Direction may be unclear, hops only partially resolved, shareOf defines separate denominators; map lines are not radio paths.";

struct AnalysisRead {
    label: &'static str,
    operation: &'static str,
    args: Map<String, Value>,
}

fn reject_other_fields(args: &Map<String, Value>, allowed: &[&str]) -> Result<(), GatewayError> {
    if let Some(key) = args.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(invalid(format!(
            "unsupported filter for analysis mode: {key}"
        )));
    }
    Ok(())
}

fn reject_fields(args: &Map<String, Value>, fields: &[&str]) -> Result<(), GatewayError> {
    if let Some(key) = fields.iter().find(|key| args.contains_key(**key)) {
        return Err(invalid(format!(
            "{key} requires the corresponding analysis mode"
        )));
    }
    Ok(())
}

fn reach_filters(args: &Map<String, Value>) -> Result<Map<String, Value>, GatewayError> {
    let hours = args
        .get("reachHours")
        .map_or(Ok(24), |v| analysis_number(v, 72))?;
    let mut filters = Map::from_iter([("hours".to_owned(), json!(hours))]);
    if let Some(value) = args.get("maxHops") {
        filters.insert("maxHops".to_owned(), json!(analysis_number(value, 63)?));
    }
    Ok(filters)
}

fn reach_read(label: &'static str, id: &str, filters: &Map<String, Value>) -> AnalysisRead {
    let mut args = filters.clone();
    args.insert("id".to_owned(), json!(id));
    AnalysisRead {
        label,
        operation: "node.reach",
        args,
    }
}

fn area_reads(mode: &str, args: &Map<String, Value>) -> Result<Vec<AnalysisRead>, GatewayError> {
    let (a, b, max, allowed): (&str, &str, usize, &[&str]) = match mode {
        "carriers" => (
            "fromIata",
            "toIata",
            10,
            &["mode", "detail", "fromIata", "toIata", "hours", "limit"],
        ),
        "crossings" => (
            "sideA",
            "sideB",
            20,
            &["mode", "detail", "sideA", "sideB", "hours"],
        ),
        "interArea" => (
            "sideA",
            "sideB",
            10,
            &["mode", "detail", "sideA", "sideB", "hours", "limit"],
        ),
        _ => return Err(invalid("unknown area analysis mode")),
    };
    reject_other_fields(args, allowed)?;
    let (left, right) = analysis_sides(
        args.get(a).ok_or_else(|| invalid(format!("missing {a}")))?,
        args.get(b).ok_or_else(|| invalid(format!("missing {b}")))?,
        max,
    )?;
    let hours = args
        .get("hours")
        .map_or(Ok(24), |v| analysis_number(v, 72))?;
    let limit = args
        .get("limit")
        .map_or(Ok(15), |v| analysis_number(v, 30))?;
    let carriers = |label, from: &[String], to: &[String]| AnalysisRead {
        label,
        operation: "route.carriers",
        args: Map::from_iter([
            ("fromIata".to_owned(), json!(from)),
            ("toIata".to_owned(), json!(to)),
            ("hours".to_owned(), json!(hours)),
            ("limit".to_owned(), json!(limit)),
        ]),
    };
    let crossings = || AnalysisRead {
        label: "route.crossings",
        operation: "route.crossings",
        args: Map::from_iter([
            ("sideA".to_owned(), json!(&left)),
            ("sideB".to_owned(), json!(&right)),
            ("hours".to_owned(), json!(hours)),
        ]),
    };
    Ok(match mode {
        "carriers" => vec![carriers("route.carriers", &left, &right)],
        "crossings" => vec![crossings()],
        _ => vec![
            crossings(),
            carriers("carriersAToB", &left, &right),
            carriers("carriersBToA", &right, &left),
        ],
    })
}

/// Distinguish broker observations from any inference about RF quality.
fn observer_signal_evidence(observer: &Value) -> Option<Value> {
    let brokers = observer.get("brokers")?.as_array()?;
    let mut stripping = 0;
    let mut not_stripping = 0;
    let mut unknown = 0;
    for broker in brokers {
        match broker.get("stripsSignal").and_then(Value::as_bool) {
            Some(true) => stripping += 1,
            Some(false) => not_stripping += 1,
            None => unknown += 1,
        }
    }
    Some(json!({
        "brokerCount": brokers.len(),
        "reportedStripping": stripping,
        "reportedNotStripping": not_stripping,
        "unknown": unknown,
    }))
}

#[derive(Clone)]
pub struct UnifiedTools {
    core: CoreTools,
    packet: PacketTools,
    routing: RoutingTools,
    analytics: AnalyticsTools,
    extra: ExtraTools,
    composite: CompositeTools,
    explore: ExploreTools,
}

impl UnifiedTools {
    pub fn new(client: BeaconClient) -> Self {
        Self {
            core: CoreTools::new(client.clone()),
            packet: PacketTools::new(client.clone()),
            routing: RoutingTools::new(client.clone()),
            analytics: AnalyticsTools::new(client.clone()),
            extra: ExtraTools::new(client.clone()),
            composite: CompositeTools::new(client.clone()),
            explore: ExploreTools::new(client),
        }
    }

    pub fn list(&self) -> Vec<Tool> {
        let document = include_str!("unified-tool-definitions.json");
        let definitions: Value = serde_json::from_str(document).unwrap_or(Value::Null);
        let mut tools = Vec::new();
        for name in UNIFIED_ORDER.iter().take(13) {
            if let Some(definition) = definitions.get(*name)
                && let Ok(tool) = serde_json::from_value::<Tool>(definition.clone())
            {
                tools.push(tool);
            }
        }
        tools
    }

    pub fn definition(&self, name: &str) -> Option<Tool> {
        if name == "beacon_explore" {
            return self.explore.definition(name);
        }
        let document = include_str!("unified-tool-definitions.json");
        let definitions: Value = serde_json::from_str(document).ok()?;
        serde_json::from_value(definitions.get(name)?.clone()).ok()
    }

    fn context_for(&self, args: &Map<String, Value>) -> RequestContext {
        RequestContext::new(
            tier_for(args),
            tokio_util::sync::CancellationToken::new(),
            Capabilities::default(),
        )
    }

    async fn call_counted(
        context: &RequestContext,
        call: impl std::future::Future<Output = Result<Value, GatewayError>>,
    ) -> Result<Value, GatewayError> {
        // R02: admission only (cancel/deadline). Physical attempts are counted
        // exactly once at the HTTP boundary via budget::check_attempt inside
        // BeaconClient, including retries. Logical pre-increment would double
        // count and blow honest budgets.
        if context.cancel.is_cancelled() {
            return Err(GatewayError::new(
                ErrorCode::DeadlineExceeded,
                "request cancelled",
            ));
        }
        if let Some(remaining) = beacon_api::budget::deadline_remaining() {
            if remaining.is_zero() {
                return Err(GatewayError::new(
                    ErrorCode::DeadlineExceeded,
                    "request deadline exceeded",
                ));
            }
        } else if std::time::Instant::now() >= context.deadline {
            return Err(GatewayError::new(
                ErrorCode::DeadlineExceeded,
                "request deadline exceeded",
            ));
        }
        call.await
    }

    /// Request-local `/info` with sharing: at most one upstream fetch per
    /// MCP call. Cached success is reused for capability gating; failures
    /// are never cached and never imply "disabled".
    async fn server_info_cached(
        context: &RequestContext,
        core: &CoreTools,
    ) -> Result<Value, GatewayError> {
        if let Some(cached) = beacon_api::budget::cached_info() {
            return Ok(cached);
        }
        let info = Self::call_counted(
            context,
            core.execute("beacon_get_server_info", Some(Map::new())),
        )
        .await?;
        beacon_api::budget::store_info(&info);
        Ok(info)
    }

    fn is_validation(error: &GatewayError) -> bool {
        error.code == ErrorCode::InvalidArgument && error.status.is_none()
    }

    fn section_status(error: &GatewayError) -> SectionStatus {
        match error.code {
            ErrorCode::NotFound => SectionStatus::NotFound,
            ErrorCode::InvalidArgument => SectionStatus::Unknown,
            ErrorCode::DeadlineExceeded => SectionStatus::Timeout,
            ErrorCode::ResourceExhausted => SectionStatus::Unavailable,
            ErrorCode::ResponseTooLarge => SectionStatus::Unavailable,
            ErrorCode::Unavailable => SectionStatus::Unavailable,
        }
    }

    /// Best-effort companion call: counted, mapped to section outcome, never fatal.
    async fn call_mapped(
        context: &RequestContext,
        call: impl std::future::Future<Output = Result<Value, GatewayError>>,
    ) -> Result<Value, (SectionStatus, String)> {
        let result = Self::call_counted(context, call).await;
        result.map_err(|error| (Self::section_status(&error), error.message))
    }

    /// One shared typed adapter for each analysis; validate minimum result shape
    /// so an arbitrary success object or array cannot become zero observations.
    async fn analysis_read(
        &self,
        context: &RequestContext,
        read: AnalysisRead,
    ) -> Result<Value, (SectionStatus, String)> {
        let tool = crate::explore::tool_for_key(read.operation).ok_or_else(|| {
            (
                SectionStatus::Unavailable,
                "missing analysis adapter".to_owned(),
            )
        })?;
        let expected_id = read
            .args
            .get("id")
            .and_then(Value::as_str)
            .and_then(NodeId::parse);
        let data = Self::call_mapped(context, self.extra.execute(tool, Some(read.args))).await?;
        if let Some(expected) = expected_id
            && data
                .pointer("/node/id")
                .and_then(Value::as_str)
                .and_then(NodeId::parse)
                .is_none_or(|actual| actual.as_uuid() != expected.as_uuid())
        {
            return Err((
                SectionStatus::Unavailable,
                "upstream reach identity missing or mismatched".to_owned(),
            ));
        }
        let count = match read.operation {
            "node.reach" | "route.carriers" => "packets",
            _ => "crossingPackets",
        };
        if data.get(count).and_then(Value::as_u64).is_none() {
            return Err((
                SectionStatus::Unavailable,
                "invalid upstream analysis shape".to_owned(),
            ));
        }
        Ok(data)
    }

    async fn analysis_workflow(
        &self,
        args: &Map<String, Value>,
        reads: Vec<AnalysisRead>,
        limitations: Vec<String>,
    ) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        let info = Self::server_info_cached(&context, &self.core).await;
        let support = info.as_ref().ok().and_then(historical_analysis_support);
        if support == Some(false) {
            let mut env = envelope_json(
                Completion::Unsupported,
                json!({}),
                json!(args),
                json!({}),
                "historical analysis requires Beacon v2.3.5 or later".to_owned(),
                vec!["server.info".to_owned()],
                limitations,
                vec![],
                vec![],
            );
            env["evidence"] = json!(
                reads
                    .iter()
                    .map(|read| Self::evidence_entry(
                        read.operation,
                        "upstream version is older than 2.3.5".to_owned(),
                        "unsupported"
                    ))
                    .collect::<Vec<_>>()
            );
            return Ok(env);
        }
        let total = reads.len();
        // Keep individual directions and populations separate. All futures
        // share the request-scoped attempt/concurrency/deadline budget.
        let results = futures_util::future::join_all(reads.into_iter().map(|read| async {
            let label = read.label;
            let operation = read.operation;
            let outcome = self.analysis_read(&context, read).await;
            (label, operation, outcome)
        }))
        .await;
        let mut data = Map::new();
        let mut sources = vec!["server.info".to_owned()];
        let mut warnings = Vec::new();
        let mut evidence = Vec::new();
        let mut truncated = false;
        for (label, operation, outcome) in results {
            if !sources.iter().any(|source| source == operation) {
                sources.push(operation.to_owned());
            }
            match outcome {
                Ok(value) => {
                    let is_truncated =
                        value.get("truncated").and_then(Value::as_bool) == Some(true);
                    truncated |= is_truncated;
                    evidence.push(Self::evidence_entry(
                        operation,
                        label.to_owned(),
                        if is_truncated { "truncated" } else { "ok" },
                    ));
                    data.insert(label.to_owned(), value);
                }
                Err((status, message)) => {
                    evidence.push(Self::evidence_full(
                        operation,
                        label.to_owned(),
                        Self::section_outcome(status),
                        None,
                        None,
                        Some(message.clone()),
                    ));
                    warnings.push(format!("{label}: {message}"));
                }
            }
        }
        let status = match data.len() {
            0 => Completion::Unavailable,
            n if n == total => Completion::Complete,
            _ => Completion::Partial,
        };
        let mut coverage = format!(
            "{} of {total} historical analyses returned; independent trailing windows; observed traffic only",
            data.len()
        );
        if truncated {
            coverage.push_str("; upstream reports truncated coverage");
        }
        if support.is_none() {
            coverage.push_str("; upstream version unverified");
        }
        let mut env = envelope_json(
            status,
            if args.get("metric").and_then(Value::as_str) == Some("reach") {
                json!({"kind":"reachComparison","nodeA":args["nodeA"],"nodeB":args["nodeB"]})
            } else {
                json!({"kind":"areaAnalysis","mode":args["mode"]})
            },
            json!(args),
            Value::Object(data),
            coverage,
            sources,
            limitations,
            warnings,
            vec![],
        );
        env["evidence"] = Value::Array(evidence);
        Ok(env)
    }

    /// Canonical resource links for tool results. Only validated canonical
    /// URIs are emitted; tool-only clients ignore them safely.
    fn links_for(name: &str, args: &Map<String, Value>) -> Vec<String> {
        use beacon_domain::resources::parse_uri;
        let mut candidates = Vec::new();
        // R07: id-based links are NOT built from raw args (a node UUID must
        // never propose observer URLs and vice versa). Verified subject kinds
        // are linked in with_links() from the envelope subject instead.
        if let Some(iata) = args.get("iata").and_then(Value::as_str) {
            candidates.push(format!("beacon://iatas/{iata}/network"));
        }
        if let Some(hash) = args.get("hash").and_then(Value::as_str) {
            candidates.push(format!("beacon://packets/{hash}"));
        }
        if let Some(tag) = args.get("tag").and_then(Value::as_str) {
            candidates.push(format!("beacon://traces/{tag}"));
        }
        // Static/discovery resources belong on capability discovery, not
        // every task response. Links are URI strings in structured data only;
        // clients can discover and read resources explicitly.
        if name == "beacon_capabilities" {
            candidates.push("beacon://server/capabilities".to_owned());
            candidates.push("beacon://docs/v3/overview".to_owned());
        }
        candidates
            .into_iter()
            .filter(|uri| parse_uri(uri).is_some())
            .take(8)
            .collect()
    }

    fn with_links(name: &str, mut envelope: Value, args: &Map<String, Value>) -> Value {
        let mut links = Self::links_for(name, args);
        // Verified typed identity links from the envelope subject (never from
        // unverified args): node UUIDs link only node resources, observer
        // UUIDs only observer resources.
        if let Some(subject) = envelope.get("subject") {
            let kind = subject
                .get("kind")
                .and_then(Value::as_str)
                .or_else(|| subject.get("entity").and_then(Value::as_str));
            let id = subject
                .get("id")
                .and_then(Value::as_str)
                .or_else(|| args.get("id").and_then(Value::as_str));
            if let Some(id) = id {
                if kind == Some("node") {
                    for suffix in ["status", "polling", "telemetry", "neighbors"] {
                        links.insert(0, format!("beacon://nodes/{id}/{suffix}"));
                    }
                } else if kind == Some("observer") {
                    links.insert(0, format!("beacon://observers/{id}/status"));
                }
            }
        }
        if let Some(data) = envelope.get_mut("data").and_then(Value::as_object_mut) {
            data.insert("links".to_owned(), json!(links));
        }
        envelope
    }

    pub async fn execute(
        &self,
        name: &str,
        arguments: Option<JsonObject>,
    ) -> Result<Value, GatewayError> {
        let args = arguments.unwrap_or_default();
        let map = args.clone();
        // Box each dispatch branch onto the heap: the 13 tool futures differ
        // greatly in size (status/history joins hold several buffered reads)
        // and the combined `match` future otherwise exceeds the default test
        // stack in unoptimized builds. Awaiting only the small boxed handle
        // keeps `tools/call` stack-safe.
        let result = match name {
            "beacon_capabilities" => Box::pin(self.capabilities(&map)).await,
            "beacon_search" => Box::pin(self.search(&map)).await,
            "beacon_node_status" => Box::pin(self.node_status(&map)).await,
            "beacon_observer_status" => Box::pin(self.observer_status(&map)).await,
            "beacon_network_status" => Box::pin(self.network_status(&map)).await,
            "beacon_polling" => Box::pin(self.polling(&map)).await,
            "beacon_history" => Box::pin(self.history(&map)).await,
            "beacon_analyze_network" => Box::pin(self.analyze_network(&map)).await,
            "beacon_analyze_link" => Box::pin(self.analyze_link(&map)).await,
            "beacon_routes" => Box::pin(self.routes(&map)).await,
            "beacon_compare" => Box::pin(self.compare(&map)).await,
            "beacon_packets" => Box::pin(self.packets(&map)).await,
            "beacon_messages" => Box::pin(self.messages(&map)).await,
            _ => Err(invalid("unknown Beacon tool")),
        };
        result.map(|envelope| {
            let mut envelope = Self::with_links(name, envelope, &map);
            Self::attach_next_calls(name, &mut envelope);
            envelope
        })
    }

    // Runnable hints are additive: old clients keep the human-readable
    // nextActions array. Never select one of several candidates or infer an ID
    // from a free-form name, key, or broad search result.
    fn attach_next_calls(tool: &str, envelope: &mut Value) {
        let status = envelope.get("status").and_then(Value::as_str);
        if !matches!(status, Some("Complete" | "Partial")) {
            return;
        }
        // A continuation is bound to the original arguments. Return the
        // complete executable next request, not just a token that requires
        // the client to reconstruct those arguments from memory.
        if envelope
            .pointer("/data/pagination/hasMore")
            .and_then(Value::as_bool)
            == Some(true)
            && let Some(token) = envelope
                .pointer("/data/continuation")
                .and_then(Value::as_str)
            && let Some(mut arguments) = envelope.get("query").and_then(Value::as_object).cloned()
        {
            arguments.insert("continuation".to_owned(), json!(token));
            envelope["nextCalls"] = json!([{
                "tool": tool,
                "reason": "Fetch the next page using the original filters",
                "arguments": arguments
            }]);
            return;
        }
        let hint = match tool {
            "beacon_search" if status == Some("Complete") => {
                let Some(id) = envelope.pointer("/data/identity").and_then(Value::as_str) else {
                    return;
                };
                let entity = envelope.pointer("/data/entity").and_then(Value::as_str);
                let detail = match entity {
                    Some("node") => envelope.pointer("/data/node"),
                    Some("observer") => envelope.pointer("/data/observer"),
                    _ => return,
                };
                if detail.is_some_and(|value| value.get("id").and_then(Value::as_str) != Some(id)) {
                    return;
                }
                match entity {
                    Some("node") if NodeId::parse(id).is_some() => json!({
                        "tool": "beacon_node_status",
                        "reason": "Inspect the resolved node",
                        "arguments": {"id": id}
                    }),
                    Some("observer") if ObserverId::parse(id).is_some() => json!({
                        "tool": "beacon_observer_status",
                        "reason": "Inspect the resolved observer",
                        "arguments": {"id": id}
                    }),
                    _ => return,
                }
            }
            "beacon_node_status" | "beacon_observer_status" => {
                let Some(id) = envelope.pointer("/subject/id").and_then(Value::as_str) else {
                    return;
                };
                let source = if tool == "beacon_node_status"
                    && NodeId::parse(id).is_some()
                    && envelope.pointer("/data/node/id").and_then(Value::as_str) == Some(id)
                    && envelope
                        .pointer("/data/node.telemetry")
                        .is_some_and(Value::is_object)
                {
                    "nodeTelemetry"
                } else if tool == "beacon_observer_status"
                    && ObserverId::parse(id).is_some()
                    && envelope
                        .pointer("/data/observer/id")
                        .and_then(Value::as_str)
                        == Some(id)
                    && envelope
                        .pointer("/data/observer.telemetry")
                        .is_some_and(Value::is_object)
                {
                    "observerTelemetry"
                } else {
                    return;
                };
                let range = envelope
                    .pointer("/query/telemetryRange")
                    .and_then(Value::as_str)
                    .unwrap_or("24h");
                if !matches!(range, "24h" | "72h" | "168h" | "720h") {
                    return;
                }
                json!({
                    "tool": "beacon_history",
                    "reason": "Inspect telemetry trends in the requested range",
                    "arguments": {"id": id, "source": source, "range": range}
                })
            }
            _ => return,
        };
        envelope["nextCalls"] = json!([hint]);
    }

    /// Compact only the optional presentation metadata, after all workflow
    /// decisions. Retain identity, SNR, counts, time, telemetry and evidence.
    fn compact_node_metadata(node: &mut Value) -> Vec<&'static str> {
        let mut omitted = Vec::new();
        if let Some(fields) = node.as_object_mut() {
            if fields.remove("meshmapper").is_some() {
                omitted.push("node.meshmapper");
            }
            if fields.remove("metadata").is_some() {
                omitted.push("node.metadata");
            }
            if let Some(neighbors) = fields.get_mut("neighbors").and_then(Value::as_array_mut) {
                let mut removed = false;
                for neighbor in neighbors {
                    if let Some(fields) = neighbor.as_object_mut() {
                        removed |= fields.remove("publicKey").is_some();
                    }
                }
                if removed {
                    omitted.push("node.neighbors[].publicKey");
                }
            }
        }
        omitted
    }

    async fn capabilities(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        let info = Self::server_info_cached(&context, &self.core).await?;
        Ok(envelope_json(
            Completion::Complete,
            json!({"server": "beacon-mcp"}),
            json!({}),
            json!({
                "tools": UNIFIED_ORDER,
                "protocol": ["2026-07-28","2025-11-25","2025-06-18","2025-03-26","2024-11-05"],
                "limits": {"default": 20, "max": 50},
                "retention": {"activity": "1h-720h", "telemetry": "24/72/168/720h", "series": "~90d"},
                "featureSupport": {
                    "sensors": info.pointer("/features/sensors").and_then(Value::as_bool),
                    "polling": info.pointer("/features/polling").and_then(Value::as_bool),
                    "historicalReach": historical_analysis_support(&info),
                    "areaCarriers": historical_analysis_support(&info),
                    "areaCrossings": historical_analysis_support(&info),
                },
                "server": info,
            }),
            "14 tools; read-only allowlist; stateless".to_owned(),
            vec!["registry".to_owned(), "server.info".to_owned()],
            vec!["no live reachability inferred; sparse means missing".to_owned(), "historical analysis support is inferred from serverVersion; unknown version is null, not an endpoint probe".to_owned()],
            vec![],
            vec!["use beacon_search to resolve entities".to_owned()],
        ))
    }

    /// R05 live bounded resolver: every identifier is verified against
    /// upstream; syntax alone never proves existence or type.
    async fn verify_node(&self, context: &RequestContext, id: &str) -> Result<Value, GatewayError> {
        let mut map = Map::new();
        map.insert("id".to_owned(), json!(id));
        Self::call_counted(context, self.core.execute("beacon_get_node", Some(map))).await
    }

    async fn verify_observer(
        &self,
        context: &RequestContext,
        id: &str,
    ) -> Result<Value, GatewayError> {
        let mut map = Map::new();
        map.insert("id".to_owned(), json!(id));
        Self::call_counted(context, self.core.execute("beacon_get_observer", Some(map))).await
    }

    /// R07 typed evidence: every entry names its section, per-section outcome
    /// status (ok|missing|unknown|disabled|unsupported|unavailable|error|
    /// truncated|derived), source operation, effective query actually sent,
    /// applicable time window, fetch time (gateway clock), measured value time
    /// where upstream provides one, units where known, provenance, and error
    /// detail for failures. Zero stays zero; gaps stay missing; nothing is
    /// inferred from a shared sampledAt.
    fn evidence_entry(op: &str, detail: String, status: &str) -> Value {
        Self::evidence_full(op, detail, status, None, None, None)
    }

    fn evidence_full(
        op: &str,
        detail: String,
        status: &str,
        time_window: Option<Value>,
        units: Option<&str>,
        error: Option<String>,
    ) -> Value {
        let mut entry = json!({
            "section": op,
            "status": status,
            "sourceOp": op,
            "effectiveQuery": null,
            "fetchedAt": null,
            "provenance": "section_outcome",
            "op": op,
            "detail": detail,
        });
        if let Some(window) = time_window {
            entry["timeWindow"] = window;
        }
        if let Some(units) = units {
            entry["units"] = json!(units);
        }
        if let Some(message) = error {
            entry["error"] = json!({"message": message});
        }
        entry
    }

    fn section_outcome(status: SectionStatus) -> &'static str {
        match status {
            SectionStatus::Ok => "ok",
            SectionStatus::Unsupported => "unsupported",
            SectionStatus::Disabled => "disabled",
            SectionStatus::Unavailable => "unavailable",
            SectionStatus::Unknown => "unknown",
            SectionStatus::NotFound => "not_found",
            SectionStatus::Timeout => "unavailable",
            SectionStatus::BudgetExhausted => "unavailable",
        }
    }

    /// Exact-name live resolution against node.search + observer.search.
    /// Returns verified candidates (existence confirmed by get); never guesses.
    async fn resolve_name_live(
        &self,
        context: &RequestContext,
        name: &str,
        entity: Option<EntityType>,
        iata: Option<&str>,
    ) -> Result<Resolved, GatewayError> {
        let normalized = name.trim().to_owned();
        if normalized.is_empty() || normalized.len() > 256 {
            return Err(invalid("invalid name"));
        }
        let mut query = Map::new();
        query.insert("name".to_owned(), json!(normalized));
        query.insert("limit".to_owned(), json!(11));
        if let Some(area) = iata {
            query.insert("iata".to_owned(), json!(area.to_ascii_uppercase()));
        }
        let want_node = entity.is_none_or(|e| e == EntityType::Node);
        let want_observer = entity.is_none_or(|e| e == EntityType::Observer);
        let (node_res, obs_res) = tokio::join!(
            async {
                if want_node {
                    Some(
                        Self::call_counted(
                            context,
                            self.core
                                .execute("beacon_search_nodes", Some(query.clone())),
                        )
                        .await,
                    )
                } else {
                    None
                }
            },
            async {
                if want_observer {
                    Some(
                        Self::call_counted(
                            context,
                            self.core
                                .execute("beacon_search_observers", Some(query.clone())),
                        )
                        .await,
                    )
                } else {
                    None
                }
            }
        );
        let mut candidates: Vec<crate::resolver::Candidate> = Vec::new();
        let mut truncated = false;
        // Whole-list IATA match: an item matches the area filter iff ANY of
        // its advertised IATA codes equals the filter (case-insensitive).
        // Missing area info never matches when a filter is given.
        fn item_iatas(item: &Value) -> Vec<String> {
            let mut out = Vec::new();
            if let Some(arr) = item.get("iatas").and_then(Value::as_array) {
                for entry in arr {
                    if let Some(code) = entry.get("iata").or(Some(entry)).and_then(Value::as_str) {
                        out.push(code.to_ascii_uppercase());
                    }
                }
            }
            if let Some(code) = item.get("iata").and_then(Value::as_str) {
                out.push(code.to_ascii_uppercase());
            }
            out.sort();
            out.dedup();
            out
        }
        let mut collect = |result: Option<Result<Value, GatewayError>>,
                           entity: EntityType,
                           out: &mut Vec<crate::resolver::Candidate>|
         -> Result<(), GatewayError> {
            if let Some(result) = result {
                // A missing search endpoint (404) means no candidates of that
                // entity type, not a failed resolution. Validation, deadline,
                // exhaustion and transport errors still propagate.
                let data = match result {
                    Ok(data) => data,
                    Err(e) if e.code == ErrorCode::NotFound => return Ok(()),
                    Err(e) => return Err(e),
                };
                // Unexpected page shape is never silent empty/NotFound.
                // Valid shapes: {"items": [...]} or bare [...]. Anything else
                // (e.g. 200 with {unexpected:true}) is an honest upstream
                // error, not proof of absence.
                let items = if let Some(arr) = data.get("items").and_then(Value::as_array) {
                    arr.clone()
                } else if let Some(arr) = data.as_array() {
                    arr.clone()
                } else {
                    return Err(GatewayError::new(
                        ErrorCode::Unavailable,
                        "invalid search page shape",
                    ));
                };
                if items.len() > 10
                    || data["pagination"]["hasMore"].as_bool() == Some(true)
                    || data["pagination"]["truncated"].as_bool() == Some(true)
                {
                    truncated = true;
                }
                for item in items.into_iter().take(10) {
                    let Some(identity) = item.get("id").and_then(Value::as_str).map(str::to_owned)
                    else {
                        continue;
                    };
                    let item_name = item.get("name").and_then(Value::as_str).map(str::to_owned);
                    if item_name
                        .as_deref()
                        .is_none_or(|n| !n.eq_ignore_ascii_case(&normalized))
                    {
                        continue;
                    }
                    // Whole-list area check: match iff ANY advertised code
                    // equals the filter. No advertised area + active filter
                    // never matches (conservative, no guessing).
                    let codes = item_iatas(&item);
                    let first_code = codes.first().cloned();
                    if let Some(area) = iata {
                        let want = area.to_ascii_uppercase();
                        if !codes.iter().any(|c| c == &want) {
                            continue;
                        }
                    }
                    out.push(crate::resolver::Candidate {
                        identity,
                        entity,
                        name: item_name,
                        iata: first_code,
                    });
                }
            }
            Ok(())
        };
        collect(node_res, EntityType::Node, &mut candidates)?;
        collect(obs_res, EntityType::Observer, &mut candidates)?;
        candidates.truncate(10);
        if truncated {
            return Ok(Resolved::Ambiguous {
                candidates,
                coverage: "incomplete search page; uniqueness cannot be established".to_owned(),
            });
        }
        match candidates.len() {
            0 => Ok(Resolved::NotFound),
            1 => {
                let Some(only) = candidates.pop() else {
                    return Ok(Resolved::NotFound);
                };
                match only.entity {
                    EntityType::Node => {
                        if let Some(node) = NodeId::parse(&only.identity) {
                            match self.verify_node(context, &only.identity).await {
                                Ok(detail) => {
                                    // Verified identity must match the
                                    // requested UUID and, for name paths, the
                                    // normalized name. Wrong identity never
                                    // becomes Complete.
                                    let id_ok = detail
                                        .get("id")
                                        .and_then(Value::as_str)
                                        .is_some_and(|id| id == only.identity);
                                    let name_ok = detail
                                        .get("name")
                                        .and_then(Value::as_str)
                                        .is_none_or(|n| n.eq_ignore_ascii_case(&normalized));
                                    if id_ok && name_ok {
                                        Ok(Resolved::Node(node))
                                    } else {
                                        Ok(Resolved::NotFound)
                                    }
                                }
                                Err(e) if e.code == ErrorCode::NotFound => Ok(Resolved::NotFound),
                                Err(e) => Err(e),
                            }
                        } else {
                            Ok(Resolved::NotFound)
                        }
                    }
                    EntityType::Observer => {
                        if let Some(observer) = ObserverId::parse(&only.identity) {
                            match self.verify_observer(context, &only.identity).await {
                                Ok(detail) => {
                                    let id_ok = detail
                                        .get("id")
                                        .and_then(Value::as_str)
                                        .is_some_and(|id| id == only.identity);
                                    let name_ok = detail
                                        .get("name")
                                        .and_then(Value::as_str)
                                        .is_none_or(|n| n.eq_ignore_ascii_case(&normalized));
                                    if id_ok && name_ok {
                                        Ok(Resolved::Observer(observer))
                                    } else {
                                        Ok(Resolved::NotFound)
                                    }
                                }
                                Err(e) if e.code == ErrorCode::NotFound => Ok(Resolved::NotFound),
                                Err(e) => Err(e),
                            }
                        } else {
                            Ok(Resolved::NotFound)
                        }
                    }
                }
            }
            _ => Ok(Resolved::Ambiguous {
                candidates,
                coverage: if truncated {
                    "name collides; matches truncated at 10, UUID required".to_owned()
                } else {
                    "name collides; UUID required".to_owned()
                },
            }),
        }
    }

    /// Resolve an exact human-readable name before reading entity-specific data.
    /// The caller validates mode-specific arguments before invoking this helper.
    async fn resolve_read_identity(
        &self,
        context: &RequestContext,
        args: &Map<String, Value>,
        entity: EntityType,
    ) -> Result<Result<String, Value>, GatewayError> {
        match single_identity(args, "entity read")? {
            Some("id") => {
                let id = args["id"].as_str().ok_or_else(|| invalid("invalid id"))?;
                let valid = match entity {
                    EntityType::Node => NodeId::parse(id).is_some(),
                    EntityType::Observer => ObserverId::parse(id).is_some(),
                };
                if !valid {
                    return Err(invalid("invalid entity UUID"));
                }
                Ok(Ok(id.to_owned()))
            }
            Some("name") => {
                let name = args["name"]
                    .as_str()
                    .ok_or_else(|| invalid("invalid name"))?;
                let kind = match entity {
                    EntityType::Node => "node",
                    EntityType::Observer => "observer",
                };
                let source = format!("{kind}.search");
                let resolved = self
                    .resolve_name_live(
                        context,
                        name,
                        Some(entity),
                        args.get("iata").and_then(Value::as_str),
                    )
                    .await?;
                match resolved {
                    Resolved::Node(id) if entity == EntityType::Node => {
                        Ok(Ok(id.as_uuid().to_string()))
                    }
                    Resolved::Observer(id) if entity == EntityType::Observer => {
                        Ok(Ok(id.as_uuid().to_string()))
                    }
                    Resolved::Ambiguous {
                        candidates,
                        coverage,
                    } => Ok(Err(envelope_json(
                        Completion::AmbiguousEntity,
                        json!({"kind": kind, "name": name}),
                        json!(args),
                        json!({"candidates": candidates.iter().map(|candidate| json!({
                            "identity": candidate.identity,
                            "name": candidate.name,
                            "iata": candidate.iata
                        })).collect::<Vec<_>>()}),
                        coverage,
                        vec![source],
                        vec!["name resolution requires a unique verified match".to_owned()],
                        vec![],
                        vec!["retry with a canonical UUID".to_owned()],
                    ))),
                    Resolved::NotFound => Ok(Err(envelope_json(
                        Completion::NotFound,
                        json!({"kind": kind, "name": name}),
                        json!(args),
                        json!({}),
                        "no verified exact name match".to_owned(),
                        vec![source],
                        vec![],
                        vec![],
                        vec!["verify name or resolve via beacon_search".to_owned()],
                    ))),
                    Resolved::Invalid(message) => Err(invalid(message)),
                    _ => Err(invalid("entity type mismatch")),
                }
            }
            _ => Err(invalid("id or exact name is required")),
        }
    }

    async fn search(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        let input = ResolveInput {
            name: args.get("name").and_then(Value::as_str).map(str::to_owned),
            id: args.get("id").and_then(Value::as_str).map(str::to_owned),
            pubkey: args
                .get("pubkey")
                .and_then(Value::as_str)
                .map(str::to_owned),
            prefix: args
                .get("prefix")
                .and_then(Value::as_str)
                .map(str::to_owned),
            entity: None,
            iata: args.get("iata").and_then(Value::as_str).map(str::to_owned),
        };
        // Validate area filters before any upstream call (strict 3-alnum, no trim tolerance).
        fn strict_iata(text: &str) -> bool {
            text.len() == 3 && text.bytes().all(|byte| byte.is_ascii_alphanumeric())
        }
        if let Some(iata) = args.get("iata").and_then(Value::as_str)
            && !strict_iata(iata)
        {
            return Err(invalid("invalid IATA"));
        }
        if let Some(iatas) = args.get("iatas").and_then(Value::as_array) {
            for iata in iatas.iter().filter_map(Value::as_str) {
                if !strict_iata(iata) {
                    return Err(invalid("invalid IATA"));
                }
            }
        }
        // Broad listing when no identifier given; otherwise resolve first.
        let selector_count = [
            input.name.is_some(),
            input.id.is_some(),
            input.pubkey.is_some(),
            input.prefix.is_some(),
        ]
        .into_iter()
        .filter(|present| *present)
        .count();
        if selector_count > 1 {
            return Err(invalid("provide exactly one identity selector"));
        }
        let has_identifier = selector_count == 1;
        if !has_identifier {
            // R15: broad listing pagination uses cursor/pageCursor directly;
            // opaque continuation is not supported for node search (use
            // cursor/pageCursor). Rejected pre-upstream, never silently dropped.
            if args.get("continuation").is_some() {
                return Err(invalid(
                    "beacon_search does not support continuation; use cursor/pageCursor for broad listing",
                ));
            }
            let mut query = Map::new();
            for key in [
                "limit",
                "iata",
                "iatas",
                "region",
                "regionId",
                "scope",
                "sort",
                "order",
                "cursor",
                "pageCursor",
            ] {
                if let Some(value) = args.get(key) {
                    query.insert(key.to_owned(), value.clone());
                }
            }
            if !query.contains_key("limit") {
                query.insert("limit".to_owned(), json!(10));
            }
            return match Self::call_counted(
                &context,
                self.core.execute("beacon_search_nodes", Some(query)),
            )
            .await
            {
                Ok(data) => Ok(envelope_json(
                    Completion::Complete,
                    json!({"input": args}),
                    json!(args),
                    data,
                    "upstream search".to_owned(),
                    vec!["node.search".to_owned()],
                    vec![],
                    vec![],
                    vec!["verify UUID before status calls".to_owned()],
                )),
                Err(error) => {
                    if Self::is_validation(&error) {
                        return Err(error);
                    }
                    Err(error)
                }
            };
        }
        // R15: identifier search returns a single verified entity; pagination
        // args are meaningless here. Rejected pre-upstream, never ignored.
        if has_identifier {
            for key in ["cursor", "pageCursor", "continuation", "sort", "order"] {
                if args.get(key).is_some() {
                    return Err(invalid(format!(
                        "beacon_search with an identifier does not take {key}"
                    )));
                }
            }
        }
        // R05: verify UUID existence + type upstream; syntax alone proves nothing.
        if let Some(id) = input.id.clone() {
            if NodeId::parse(&id).is_none() && ObserverId::parse(&id).is_none() {
                let _ = resolve(&input, &[], &[]);
                return Err(invalid("invalid UUID"));
            }
            match self.verify_node(&context, &id).await {
                Ok(node) => {
                    let mut evidence = vec![Self::evidence_entry(
                        "node.get",
                        format!("nodes/{id}"),
                        "ok",
                    )];
                    let mut env = envelope_json(
                        Completion::Complete,
                        json!({"input": args, "identity": id, "entity": "node"}),
                        json!(args),
                        json!({"identity": id, "entity": "node", "node": node}),
                        "verified node identity".to_owned(),
                        vec!["node.get".to_owned()],
                        vec![],
                        vec![],
                        vec![],
                    );
                    env["evidence"] = Value::Array(std::mem::take(&mut evidence));
                    return Ok(env);
                }
                Err(e) if e.code == ErrorCode::NotFound => {}
                Err(e) => return Err(e),
            }
            match self.verify_observer(&context, &id).await {
                Ok(observer) => {
                    let mut env = envelope_json(
                        Completion::Complete,
                        json!({"input": args, "identity": id, "entity": "observer"}),
                        json!(args),
                        json!({"identity": id, "entity": "observer", "observer": observer}),
                        "verified observer identity".to_owned(),
                        vec!["observer.get".to_owned()],
                        vec![],
                        vec![],
                        vec![],
                    );
                    env["evidence"] = json!([Self::evidence_entry(
                        "observer.get",
                        format!("observers/{id}"),
                        "ok"
                    )]);
                    return Ok(env);
                }
                Err(e) if e.code == ErrorCode::NotFound => {
                    return Ok(envelope_json(
                        Completion::NotFound,
                        json!({"input": args, "identity": id}),
                        json!(args),
                        json!({}),
                        "unknown identity".to_owned(),
                        vec![],
                        vec![],
                        vec![e.message],
                        vec!["verify identifier".to_owned()],
                    ));
                }
                Err(e) => return Err(e),
            }
        }
        // Exact keys and prefixes are public node-search filters, not proof
        // of a node's existence. Verify a unique complete-page match by UUID.
        if let Some(key) = input.pubkey.as_ref().or(input.prefix.as_ref()) {
            let exact = input.pubkey.is_some();
            if (exact && PublicKey::parse(key).is_none())
                || (!exact && HashPrefix::parse(key).is_none())
            {
                return Err(invalid("invalid public key or prefix"));
            }
            let mut query = Map::new();
            query.insert(
                if exact { "pubkey" } else { "pubkeyPrefix" }.to_owned(),
                json!(key),
            );
            query.insert("limit".to_owned(), json!(11));
            for field in ["iata", "iatas", "region", "regionId", "scope"] {
                if let Some(value) = args.get(field) {
                    query.insert(field.to_owned(), value.clone());
                }
            }
            let page = Self::call_counted(
                &context,
                self.core.execute("beacon_search_nodes", Some(query)),
            )
            .await?;
            let items = page.get("items").and_then(Value::as_array).ok_or_else(|| {
                GatewayError::new(ErrorCode::Unavailable, "invalid node search page")
            })?;
            let truncated = items.len() > 10
                || page["pagination"]["hasMore"].as_bool() == Some(true)
                || page["pagination"]["truncated"].as_bool() == Some(true);
            let normalized = key.to_ascii_lowercase();
            let matches_key = |node: &Value| {
                node.get("publicKey")
                    .and_then(Value::as_str)
                    .is_some_and(|candidate| {
                        let candidate = candidate.to_ascii_lowercase();
                        if exact {
                            candidate == normalized
                        } else {
                            candidate.starts_with(&normalized)
                        }
                    })
            };
            // A malformed or inconsistent upstream page must not become
            // NotFound or a supposedly verified identity.
            if items.iter().any(|item| !matches_key(item)) {
                return Err(GatewayError::new(
                    ErrorCode::Unavailable,
                    "node search returned an unverified public-key match",
                ));
            }
            if truncated || items.len() > 1 {
                return Ok(envelope_json(
                    Completion::AmbiguousEntity,
                    json!({"input": args}),
                    json!(args),
                    json!({"candidates": items.iter().take(10).collect::<Vec<_>>(),
                           "truncated": truncated, "resolved": false}),
                    "multiple or incomplete key matches; canonical identity required".to_owned(),
                    vec!["node.search".to_owned()],
                    vec![
                        "prefix collisions and incomplete pages do not establish identity"
                            .to_owned(),
                    ],
                    vec![],
                    vec!["retry with a canonical UUID".to_owned()],
                ));
            }
            let Some(candidate) = items.first() else {
                return Ok(envelope_json(
                    Completion::NotFound,
                    json!({"input": args}),
                    json!(args),
                    json!({"resolved": false}),
                    "no key match in the complete returned search page".to_owned(),
                    vec!["node.search".to_owned()],
                    vec![],
                    vec![],
                    vec![],
                ));
            };
            let id = candidate
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| NodeId::parse(id).is_some())
                .ok_or_else(|| {
                    GatewayError::new(ErrorCode::Unavailable, "invalid node identity in search")
                })?;
            let node = self.verify_node(&context, id).await?;
            if !matches_key(&node) || node.get("id").and_then(Value::as_str) != Some(id) {
                return Err(GatewayError::new(
                    ErrorCode::Unavailable,
                    "node identity changed or did not match the key",
                ));
            }
            return Ok(envelope_json(
                Completion::Complete,
                json!({"kind":"node", "id":id}),
                json!(args),
                json!({"identity": id, "entity":"node", "resolved":true, "node":node}),
                "node identity verified by search and detail".to_owned(),
                vec!["node.search".to_owned(), "node.get".to_owned()],
                vec![],
                vec![],
                vec![],
            ));
        }
        // R05: exact-name live resolution with verification.
        if let Some(name) = input.name.clone() {
            match self
                .resolve_name_live(&context, &name, None, input.iata.as_deref())
                .await?
            {
                Resolved::Node(node) => {
                    let identity = node.as_uuid().to_string();
                    let mut env = envelope_json(
                        Completion::Complete,
                        json!({"input": args, "identity": identity, "entity": "node"}),
                        json!(args),
                        json!({"identity": identity, "entity": "node"}),
                        "verified node identity".to_owned(),
                        vec!["node.search".to_owned(), "node.get".to_owned()],
                        vec![],
                        vec![],
                        vec![],
                    );
                    env["evidence"] = json!([Self::evidence_entry(
                        "node.get",
                        format!("nodes/{identity}"),
                        "ok"
                    )]);
                    return Ok(env);
                }
                Resolved::Observer(observer) => {
                    let identity = observer.as_uuid().to_string();
                    let mut env = envelope_json(
                        Completion::Complete,
                        json!({"input": args, "identity": identity, "entity": "observer"}),
                        json!(args),
                        json!({"identity": identity, "entity": "observer"}),
                        "verified observer identity".to_owned(),
                        vec!["observer.search".to_owned(), "observer.get".to_owned()],
                        vec![],
                        vec![],
                        vec![],
                    );
                    env["evidence"] = json!([Self::evidence_entry(
                        "observer.get",
                        format!("observers/{identity}"),
                        "ok"
                    )]);
                    return Ok(env);
                }
                Resolved::Ambiguous {
                    candidates,
                    coverage,
                } => {
                    return Ok(envelope_json(
                        Completion::AmbiguousEntity,
                        json!({"input": args}),
                        json!(args),
                        json!({"candidates": candidates
                            .iter()
                            .map(|c| json!({"identity": c.identity, "entity": format!("{:?}", c.entity), "name": c.name, "iata": c.iata}))
                            .collect::<Vec<_>>()}),
                        coverage,
                        vec!["node.search".to_owned(), "observer.search".to_owned()],
                        vec!["truncated candidate set possible".to_owned()],
                        vec![],
                        vec!["retry with canonical UUID".to_owned()],
                    ));
                }
                Resolved::NotFound => {
                    return Ok(envelope_json(
                        Completion::NotFound,
                        json!({"input": args}),
                        json!(args),
                        json!({}),
                        "no exact match".to_owned(),
                        vec!["node.search".to_owned(), "observer.search".to_owned()],
                        vec![],
                        vec![],
                        vec!["refine name".to_owned()],
                    ));
                }
                Resolved::Invalid(message) => return Err(invalid(message)),
                Resolved::Key(_) => {}
            }
        }
        Err(invalid("no resolvable field"))
    }

    async fn node_status(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        let want_reach = args.get("includeReach").and_then(Value::as_bool) == Some(true);
        let reach_args = if want_reach {
            Some(reach_filters(args)?)
        } else {
            reject_fields(args, &["reachHours", "maxHops"])?;
            None
        };
        // Uniform selector rule: exactly one of id/name; pubkey/prefix must
        // go via beacon_search. Rejected pre-upstream with zero calls.
        single_identity(args, "beacon_node_status")?;
        // R05: id OR exact name. Names resolve live (verified, bounded).
        let mut owned_id: Option<String> =
            args.get("id").and_then(Value::as_str).map(str::to_owned);
        if owned_id.is_none()
            && let Some(name) = args.get("name").and_then(Value::as_str)
        {
            match self
                .resolve_name_live(
                    &context,
                    name,
                    Some(EntityType::Node),
                    args.get("iata").and_then(Value::as_str),
                )
                .await?
            {
                Resolved::Node(node) => owned_id = Some(node.as_uuid().to_string()),
                Resolved::Observer(_) => {
                    return Err(invalid(
                        "entity type mismatch: observer identity passed to node status",
                    ));
                }
                Resolved::Ambiguous {
                    candidates,
                    coverage,
                } => {
                    return Ok(envelope_json(
                        Completion::AmbiguousEntity,
                        json!({"name": name}),
                        json!(args),
                        json!({"candidates": candidates.iter().map(|c| json!({"identity": c.identity, "name": c.name, "iata": c.iata})).collect::<Vec<_>>()}),
                        coverage,
                        vec!["node.search".to_owned()],
                        vec!["truncated candidate set possible".to_owned()],
                        vec![],
                        vec!["retry with canonical UUID".to_owned()],
                    ));
                }
                Resolved::NotFound => {
                    return Ok(envelope_json(
                        Completion::NotFound,
                        json!({"kind": "node", "name": name}),
                        json!(args),
                        json!({}),
                        "no exact match".to_owned(),
                        vec!["node.search".to_owned()],
                        vec![],
                        vec![],
                        vec!["verify name".to_owned()],
                    ));
                }
                Resolved::Invalid(message) => return Err(invalid(message)),
                Resolved::Key(_) => return Err(invalid("public key is not a node identity")),
            }
        }
        let id = owned_id.ok_or_else(|| invalid("id or exact name is required"))?;
        if NodeId::parse(&id).is_none() {
            return Err(invalid("invalid node UUID"));
        }
        // R05: default summary gives essential status within the Summary budget;
        // standard/full add companions. Resolution costs are part of the budget.
        let detail = args
            .get("detail")
            .and_then(Value::as_str)
            .unwrap_or("summary");
        let activity_range = args
            .get("activityRange")
            .and_then(Value::as_str)
            .unwrap_or("24h")
            .to_owned();
        let telemetry_range = args
            .get("telemetryRange")
            .and_then(Value::as_str)
            .unwrap_or("24h")
            .to_owned();
        let neighbor_limit: usize = args
            .get("neighborLimit")
            .and_then(Value::as_u64)
            .unwrap_or(5) as usize;
        // Verify node exists; on 404 probe observer to distinguish
        // cross-type misuse (observer UUID) from genuine absence.
        let node = match self.verify_node(&context, &id).await {
            Ok(data) => data,
            Err(error) => {
                if Self::is_validation(&error) {
                    return Err(error);
                }
                if error.code != ErrorCode::NotFound {
                    return Err(error);
                }
                if self.verify_observer(&context, &id).await.is_ok() {
                    return Err(invalid(
                        "entity type mismatch: observer UUID passed to node status",
                    ));
                }
                let message = error.message;
                return Ok(envelope_json(
                    Completion::NotFound,
                    json!({"kind": "node", "id": id}),
                    json!(args),
                    json!({}),
                    "node not found".to_owned(),
                    vec!["node.get".to_owned()],
                    vec![],
                    vec![message],
                    vec!["verify UUID".to_owned()],
                ));
            }
        };
        // The advertised feature flag is authoritative when present. An
        // unknown/unavailable info endpoint does not prove that polling is disabled.
        // Shared request-local: at most one upstream /info per MCP call.
        let info = Self::server_info_cached(&context, &self.core).await;
        let polling_skip = match &info {
            Ok(value)
                if value.pointer("/features/polling").and_then(Value::as_bool) == Some(false) =>
            {
                Some(("disabled", "polling explicitly disabled by server"))
            }
            Ok(value)
                if !crate::context::capabilities_from_info(value).polling_v23
                    && value.get("serverVersion").and_then(Value::as_str).is_some() =>
            {
                Some((
                    "unsupported",
                    "polling requires a compatible upstream version",
                ))
            }
            _ => None,
        };
        // Tiered companions, genuinely parallel. Summary skips the redundant
        // separate neighbors read (node.get detail already carries neighbors).
        let want_activity = detail != "summary";
        let want_neighbors = detail != "summary";
        let want_poller = detail != "summary"
            || ["isPoller", "isForeignPoller", "isLocalPoller"]
                .iter()
                .any(|flag| node.get(*flag).and_then(Value::as_bool) == Some(true));
        let id_c = id.clone();
        let activity_range_c = activity_range.clone();
        let telemetry_range_c = telemetry_range.clone();
        let reach_unsupported =
            want_reach && info.as_ref().ok().and_then(historical_analysis_support) == Some(false);
        let (activity, neighbors, polling, poller, telemetry, reach) = tokio::join!(
            async {
                if want_activity {
                    let mut map = Map::new();
                    map.insert("id".to_owned(), json!(id_c));
                    map.insert("range".to_owned(), json!(activity_range_c));
                    Some(
                        Self::call_mapped(
                            &context,
                            self.extra.execute("beacon_get_node_activity", Some(map)),
                        )
                        .await,
                    )
                } else {
                    None
                }
            },
            async {
                if want_neighbors {
                    let mut map = Map::new();
                    map.insert("id".to_owned(), json!(id));
                    map.insert("limit".to_owned(), json!(neighbor_limit));
                    Some(
                        Self::call_mapped(
                            &context,
                            self.extra.execute("beacon_get_node_neighbors", Some(map)),
                        )
                        .await,
                    )
                } else {
                    None
                }
            },
            async {
                if polling_skip.is_some() {
                    return None;
                }
                let mut map = Map::new();
                map.insert("id".to_owned(), json!(id));
                Some(
                    Self::call_mapped(
                        &context,
                        self.extra.execute("beacon_get_node_polling", Some(map)),
                    )
                    .await,
                )
            },
            async {
                if want_poller && polling_skip.is_none() {
                    let mut map = Map::new();
                    map.insert("id".to_owned(), json!(id));
                    Some(
                        Self::call_mapped(
                            &context,
                            self.extra.execute("beacon_get_node_poller", Some(map)),
                        )
                        .await,
                    )
                } else {
                    None
                }
            },
            async {
                if polling_skip.is_some() {
                    return None;
                }
                let mut map = Map::new();
                map.insert("id".to_owned(), json!(id));
                map.insert("range".to_owned(), json!(telemetry_range_c));
                Some(
                    Self::call_mapped(
                        &context,
                        self.extra.execute("beacon_get_node_telemetry", Some(map)),
                    )
                    .await,
                )
            },
            async {
                if reach_unsupported {
                    return None;
                }
                if let Some(filters) = &reach_args {
                    Some(
                        Box::pin(
                            self.analysis_read(&context, reach_read("node.reach", &id, filters)),
                        )
                        .await,
                    )
                } else {
                    None
                }
            }
        );
        let mut data = Map::new();
        let mut node = node;
        // The node detail endpoint embeds its own unpaged neighbor array.
        // Apply the same requested output bound to that projection in every
        // tier, independently of whether a separate neighbors read was made.
        // Preserve the reported knownNeighborCount and distinguish the number
        // in this upstream response from the total known population.
        if let Some(items) = node.get_mut("neighbors").and_then(Value::as_array_mut) {
            let available = items.len();
            items.truncate(neighbor_limit);
            data.insert(
                "embeddedNeighborProjection".to_owned(),
                json!({
                    "requestedLimit": neighbor_limit,
                    "availableInNodeResponse": available,
                    "returnedCount": items.len(),
                    "truncated": available > items.len()
                }),
            );
        }
        if args.get("compact").and_then(Value::as_bool) == Some(true) {
            let omitted = Self::compact_node_metadata(&mut node);
            data.insert("compaction".to_owned(), json!({"omittedFields": omitted}));
        }
        data.insert("node".to_owned(), node);
        let mut sources = vec!["node.get".to_owned()];
        let mut warnings = Vec::new();
        let mut evidence = vec![Self::evidence_entry(
            "node.get",
            format!("nodes/{id}"),
            "ok",
        )];
        #[allow(clippy::type_complexity)]
        let mut sections: Vec<(&str, Option<Result<Value, (SectionStatus, String)>>)> = vec![
            ("node.activity", activity),
            ("node.neighbors", neighbors),
            ("node.polling", polling),
            ("node.poller", poller),
            ("node.telemetry", telemetry),
            ("node.reach", reach),
        ];
        for (key, result) in sections.drain(..) {
            let Some(result) = result else { continue };
            sources.push(key.to_owned());
            match result {
                Ok(value) => {
                    evidence.push(Self::evidence_entry(key, format!("nodes/{id}"), "ok"));
                    data.insert(key.to_owned(), value);
                }
                Err((status, message)) => {
                    evidence.push(Self::evidence_full(
                        key,
                        format!("nodes/{id}"),
                        Self::section_outcome(status),
                        None,
                        None,
                        Some(message.clone()),
                    ));
                    warnings.push(format!("{key}: {message}"));
                }
            }
        }
        // C7: skipped companions stay visible (never silent). Summary tier
        // omits redundant reads; polling_skip omits capability-gated reads.
        // Suppressed sections carry evidence with reason, not data.
        if !want_activity {
            evidence.push(Self::evidence_entry(
                "node.activity",
                "summary tier omits activity read".to_owned(),
                "suppressed",
            ));
        }
        if !want_neighbors {
            evidence.push(Self::evidence_entry(
                "node.neighbors",
                "summary tier omits redundant neighbors read (detail carries neighbors)".to_owned(),
                "suppressed",
            ));
        }
        if !want_poller {
            evidence.push(Self::evidence_entry(
                "node.poller",
                "summary tier omits redundant poller read".to_owned(),
                "suppressed",
            ));
        }
        if reach_unsupported {
            evidence.push(Self::evidence_entry(
                "node.reach",
                "upstream version is older than 2.3.5".to_owned(),
                "unsupported",
            ));
            warnings.push("node.reach requires Beacon v2.3.5 or later".to_owned());
        }
        // C6: failed /info alone never flips Complete→Partial. Completion
        // derives from section warnings only; /info incapability is carried
        // in coverage text, not in completion.
        let completion = if warnings.is_empty() {
            Completion::Complete
        } else {
            Completion::Partial
        };
        sources.push("server.info".to_owned());
        if let Some((status, reason)) = polling_skip {
            // Capability-gated reads share one visible skip reason.
            // node.poller is included when it was wanted but gated off;
            // otherwise its summary-suppressed evidence above applies.
            let mut gated = vec!["node.polling", "node.telemetry"];
            if want_poller {
                gated.push("node.poller");
            }
            for op in gated {
                evidence.push(Self::evidence_entry(op, reason.to_owned(), status));
            }
        }
        let mut coverage = format!(
            "node status ({detail}); {} source operations",
            sources.len()
        );
        if let Some((_, reason)) = polling_skip {
            coverage.push_str("; ");
            coverage.push_str(reason);
        } else if info.is_err() {
            coverage.push_str("; server capabilities unavailable, endpoint results as reported");
        }
        if args.get("compact").and_then(Value::as_bool) == Some(true) {
            coverage.push_str("; compact node metadata projection; see compaction.omittedFields");
        }
        if let Some(telemetry) = data.get("node.telemetry") {
            if telemetry
                .get("points")
                .and_then(Value::as_array)
                .is_some_and(|points| {
                    points.iter().any(|point| {
                        point
                            .get("readings")
                            .and_then(Value::as_u64)
                            .is_some_and(|n| n > 0)
                    })
                })
            {
                coverage.push_str("; trusted telemetry readings present in requested range");
            } else {
                coverage.push_str("; no verified trusted reading in returned buckets");
            }
        }
        let mut limitations = vec!["sparse means missing; no reachability inferred".to_owned()];
        if want_reach {
            limitations.push(REACH_LIMITATION.to_owned());
        }
        let mut env = envelope_json(
            completion,
            json!({"kind": "node", "id": id}),
            json!(args),
            Value::Object(data),
            coverage,
            sources,
            limitations,
            warnings,
            vec!["use beacon_history for trends".to_owned()],
        );
        env["evidence"] = Value::Array(evidence);
        Ok(env)
    }

    async fn observer_status(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        single_identity(args, "beacon_observer_status")?;
        // R05: id OR exact name (verified live against observer.search).
        let mut owned_id: Option<String> =
            args.get("id").and_then(Value::as_str).map(str::to_owned);
        if owned_id.is_none()
            && let Some(name) = args.get("name").and_then(Value::as_str)
        {
            match self
                .resolve_name_live(
                    &context,
                    name,
                    Some(EntityType::Observer),
                    args.get("iata").and_then(Value::as_str),
                )
                .await?
            {
                Resolved::Observer(observer) => owned_id = Some(observer.as_uuid().to_string()),
                Resolved::Node(_) => {
                    return Err(invalid(
                        "entity type mismatch: node identity passed to observer status",
                    ));
                }
                Resolved::Ambiguous {
                    candidates,
                    coverage,
                } => {
                    return Ok(envelope_json(
                        Completion::AmbiguousEntity,
                        json!({"name": name}),
                        json!(args),
                        json!({"candidates": candidates.iter().map(|c| json!({"identity": c.identity, "name": c.name, "iata": c.iata})).collect::<Vec<_>>()}),
                        coverage,
                        vec!["observer.search".to_owned()],
                        vec!["truncated candidate set possible".to_owned()],
                        vec![],
                        vec!["retry with canonical UUID".to_owned()],
                    ));
                }
                Resolved::NotFound => {
                    return Ok(envelope_json(
                        Completion::NotFound,
                        json!({"name": name}),
                        json!(args),
                        json!({}),
                        "no exact match".to_owned(),
                        vec!["observer.search".to_owned()],
                        vec![],
                        vec![],
                        vec!["verify name".to_owned()],
                    ));
                }
                Resolved::Invalid(message) => return Err(invalid(message)),
                Resolved::Key(_) => return Err(invalid("public key is not an observer identity")),
            }
        }
        let id = owned_id.ok_or_else(|| invalid("id or exact name is required"))?;
        if ObserverId::parse(&id).is_none() {
            return Err(invalid("invalid observer UUID"));
        }
        let telemetry_range = args
            .get("telemetryRange")
            .and_then(Value::as_str)
            .unwrap_or("24h")
            .to_owned();
        let observer = match self.verify_observer(&context, &id).await {
            Ok(data) => data,
            Err(error) => {
                if Self::is_validation(&error) {
                    return Err(error);
                }
                if error.code != ErrorCode::NotFound {
                    return Err(error);
                }
                if self.verify_node(&context, &id).await.is_ok() {
                    return Err(invalid(
                        "entity type mismatch: node UUID passed to observer status",
                    ));
                }
                let message = error.message;
                return Ok(envelope_json(
                    Completion::NotFound,
                    json!({"kind": "observer", "id": id}),
                    json!(args),
                    json!({}),
                    "observer not found".to_owned(),
                    vec!["observer.get".to_owned()],
                    vec![],
                    vec![message],
                    vec!["verify UUID".to_owned()],
                ));
            }
        };
        // Telemetry + activity in parallel; observer role has no poller path.
        let (telemetry, activity) = tokio::join!(
            async {
                let mut map = Map::new();
                map.insert("id".to_owned(), json!(id));
                map.insert("range".to_owned(), json!(telemetry_range));
                Self::call_mapped(
                    &context,
                    self.extra
                        .execute("beacon_get_observer_telemetry", Some(map)),
                )
                .await
            },
            async {
                let mut map = Map::new();
                map.insert("id".to_owned(), json!(id));
                Self::call_mapped(
                    &context,
                    self.core.execute("beacon_get_observer_activity", Some(map)),
                )
                .await
            }
        );
        let mut data = Map::new();
        if let Some(signal) = observer_signal_evidence(&observer) {
            data.insert("signalEvidence".to_owned(), signal);
        }
        data.insert("observer".to_owned(), observer);
        let mut sources = vec!["observer.get".to_owned()];
        let mut warnings = Vec::new();
        let mut evidence = vec![Self::evidence_entry(
            "observer.get",
            format!("observers/{id}"),
            "ok",
        )];
        for (key, result) in [
            ("observer.telemetry", telemetry),
            ("observer.activity", activity),
        ] {
            sources.push(key.to_owned());
            match result {
                Ok(value) => {
                    evidence.push(Self::evidence_entry(key, format!("observers/{id}"), "ok"));
                    data.insert(key.to_owned(), value);
                }
                Err((status, message)) => {
                    evidence.push(Self::evidence_full(
                        key,
                        format!("observers/{id}"),
                        Self::section_outcome(status),
                        None,
                        None,
                        Some(message.clone()),
                    ));
                    warnings.push(format!("{key}: {message}"));
                }
            }
        }
        let mut env = envelope_json(
            if warnings.is_empty() {
                Completion::Complete
            } else {
                Completion::Partial
            },
            json!({"kind": "observer", "id": id}),
            json!(args),
            Value::Object(data),
            "observer status".to_owned(),
            sources,
            vec!["online is as-reported, not liveness proof".to_owned(), "broker signal-stripping reports explain missing RSSI/SNR; missing flags are unknown, not zero signal or proof of good reception".to_owned()],
            warnings,
            vec![],
        );
        env["evidence"] = Value::Array(evidence);
        Ok(env)
    }

    async fn network_status(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        // R06: area selectors are required (schema oneOf) and forwarded.
        // A scope filter joins overview with scope stats; both reads are
        // explicit, never a silent global. No argless global success.
        let scope = args.get("scope").cloned();
        let mut map = Map::new();
        if let Some(iata) = args.get("iata").and_then(Value::as_str) {
            map.insert("iatas".to_owned(), json!([iata.to_ascii_uppercase()]));
        }
        if let Some(iatas) = args.get("iatas") {
            map.insert("iatas".to_owned(), iatas.clone());
        }
        if let Some(region) = args.get("region") {
            map.insert("region".to_owned(), region.clone());
        }
        if let Some(region_id) = args.get("regionId") {
            map.insert("regionId".to_owned(), region_id.clone());
        }
        if map.is_empty() {
            return Err(invalid(
                "area selector is required: one of iata, iatas, region, regionId",
            ));
        }
        let overview = Self::call_counted(
            &context,
            self.analytics
                .execute("beacon_get_network_overview", Some(map)),
        )
        .await;
        // Optional scope join: second explicit read, merged with provenance.
        #[allow(clippy::type_complexity)]
        let scoped: Option<(String, Result<Value, (SectionStatus, String)>)> =
            if let Some(scope_value) = scope.clone() {
                let Some(scope_name) = scope_value.as_str().map(str::to_owned) else {
                    return Err(invalid("invalid scope"));
                };
                let mut smap = Map::new();
                for key in ["iatas", "region", "regionId", "iata"] {
                    if let Some(value) = args.get(key) {
                        smap.insert(key.to_owned(), value.clone());
                    }
                }
                Some((
                    scope_name,
                    Self::call_mapped(
                        &context,
                        self.extra.execute("beacon_get_scope_stats", Some(smap)),
                    )
                    .await,
                ))
            } else {
                None
            };
        match overview {
            Ok(data) => {
                let mut sources = vec!["stats.overview".to_owned()];
                let mut warnings = Vec::new();
                let mut doc = match data {
                    Value::Object(m) => m,
                    other => {
                        let mut m = Map::new();
                        m.insert("overview".to_owned(), other);
                        m
                    }
                };
                let mut evidence = vec![Self::evidence_entry(
                    "stats.overview",
                    "stats/overview".to_owned(),
                    "ok",
                )];
                if let Some((scope_name, result)) = scoped {
                    // In a scoped request, the overview is still an AREA
                    // aggregate, not a scope aggregate. Keep it in its own
                    // named section even if scope isolation fails.
                    doc = Map::from_iter([("areaStats".to_owned(), Value::Object(doc))]);
                    sources.push("stats.scope_stats".to_owned());
                    match result {
                        Ok(value) => {
                            // R16: isolate the requested scope by exact
                            // case-sensitive match. Upstream has no `scope`
                            // query param; the full array is filtered locally.
                            // Missing (absent from complete array) vs zero
                            // (present with zero counts) vs truncated/empty
                            // (cannot tell) stay distinct.
                            let items = value
                                .get("items")
                                .and_then(Value::as_array)
                                .cloned()
                                .or_else(|| value.as_array().cloned())
                                .unwrap_or_default();
                            let truncated = value
                                .get("pagination")
                                .and_then(|p| p.get("truncated"))
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            let found = items.iter().find(|item| {
                                item.get("scope")
                                    .or_else(|| item.get("name"))
                                    .and_then(Value::as_str)
                                    .is_some_and(|n| n == scope_name)
                            });
                            match found {
                                Some(item) => {
                                    evidence.push(Self::evidence_entry(
                                        "stats.scope_stats",
                                        format!("stats/scope:{scope_name}"),
                                        "ok",
                                    ));
                                    doc.insert(
                                        "scopeStats".to_owned(),
                                        json!({"scope": scope_name, "stats": item, "isolated": true}),
                                    );
                                }
                                None if truncated || items.is_empty() => {
                                    evidence.push(Self::evidence_full(
                                        "stats.scope_stats",
                                        format!("stats/scope:{scope_name}"),
                                        "unknown",
                                        None,
                                        None,
                                        Some("scope not in returned set; array truncated or empty region — cannot establish absence".to_owned()),
                                    ));
                                    warnings.push(format!(
                                        "scope {scope_name} not in returned set; truncated or empty region — absence not established"
                                    ));
                                    doc.insert(
                                        "scopeStats".to_owned(),
                                        json!({"scope": scope_name, "stats": null, "isolated": false}),
                                    );
                                }
                                None => {
                                    evidence.push(Self::evidence_entry(
                                        "stats.scope_stats",
                                        format!("stats/scope:{scope_name}"),
                                        "missing",
                                    ));
                                    warnings.push(format!(
                                        "scope {scope_name} absent from complete scope list (missing, not zero)"
                                    ));
                                    doc.insert(
                                        "scopeStats".to_owned(),
                                        json!({"scope": scope_name, "stats": null, "isolated": false}),
                                    );
                                }
                            }
                        }
                        Err((status, message)) => {
                            evidence.push(Self::evidence_full(
                                "stats.scope_stats",
                                format!("stats/scope:{scope_name}"),
                                Self::section_outcome(status),
                                None,
                                None,
                                Some(message.clone()),
                            ));
                            warnings.push(format!("scopeStats: {message}"));
                            doc.insert(
                                "scopeStats".to_owned(),
                                json!({"scope": scope_name, "stats": null, "isolated": false}),
                            );
                        }
                    }
                }
                let mut env = envelope_json(
                    if warnings.is_empty() {
                        Completion::Complete
                    } else {
                        Completion::Partial
                    },
                    json!({}),
                    json!(args),
                    Value::Object(doc),
                    if scope.is_some() {
                        "areaStats is the regional overview (most recent rolled 24h); scopeStats is a separate exact scope selection, never substituted with regional totals".to_owned()
                    } else {
                        "most recent rolled 24h; not synchronized across regions; scope names case-sensitive".to_owned()
                    },
                    sources,
                    vec![],
                    warnings,
                    vec![],
                );
                env["evidence"] = Value::Array(evidence);
                Ok(env)
            }
            Err(error) => {
                if Self::is_validation(&error) {
                    return Err(error);
                }
                let __message = error.message;
                Ok(envelope_json(
                    Completion::Unavailable,
                    json!({}),
                    json!(args),
                    json!({}),
                    "overview unavailable".to_owned(),
                    vec![],
                    vec![],
                    vec![__message],
                    vec!["retry later".to_owned()],
                ))
            }
        }
    }

    async fn polling(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        // R15: polling has no opaque continuation (directory uses limit;
        // id reads are single-entity). Rejected pre-upstream, never ignored.
        if args.get("continuation").is_some() {
            return Err(invalid("beacon_polling does not support continuation"));
        }
        let selector = single_identity(args, "beacon_polling")?;
        if selector.is_some() {
            for key in ["iatas", "region", "regionId", "scope", "limit"] {
                if args.contains_key(key) {
                    return Err(invalid(format!(
                        "entity-specific polling does not support {key}; use directory mode"
                    )));
                }
            }
            if selector == Some("id") && args.contains_key("iata") {
                return Err(invalid(
                    "polling by UUID does not take iata; use name resolution",
                ));
            }
            if selector == Some("id") && args["id"].as_str().and_then(NodeId::parse).is_none() {
                return Err(invalid("invalid node UUID"));
            }
        }
        // R02: honest capability gating. `/info` is read in-budget (counted
        // like every other upstream fetch) and shared only within this request.
        // Pre-2.3 servers do not expose node polling v23: report Unsupported
        // with zero further upstream hits instead of guessing.
        let info = Self::server_info_cached(&context, &self.core).await;
        let info_value = info?;
        {
            let caps = crate::context::capabilities_from_info(&info_value);
            if info_value
                .pointer("/features/polling")
                .and_then(Value::as_bool)
                == Some(false)
            {
                return Ok(envelope_json(
                    Completion::Unsupported,
                    json!(args),
                    json!(args),
                    json!({}),
                    "polling explicitly disabled by Beacon server".to_owned(),
                    vec!["server.info".to_owned()],
                    vec!["feature disabled; no polling reads attempted".to_owned()],
                    vec![],
                    vec![],
                ));
            }
            if !caps.polling_v23 {
                return Ok(envelope_json(
                    Completion::Unsupported,
                    json!(args),
                    json!(args),
                    json!({}),
                    format!(
                        "node polling requires Beacon v2.3+ (server {})",
                        caps.server_version
                    ),
                    vec![],
                    vec!["polling v23 unavailable on this server".to_owned()],
                    vec![],
                    vec![],
                ));
            }
        }
        if selector.is_some() {
            let identity = match self
                .resolve_read_identity(&context, args, EntityType::Node)
                .await?
            {
                Ok(id) => id,
                Err(envelope) => return Ok(envelope),
            };
            let id = identity.as_str();
            // R05: assignment (polling) + claim/targets/slots (poller) in
            // parallel; distinct statuses for 404 vs rate-limit vs 5xx.
            let (polling, poller) = tokio::join!(
                async {
                    let mut map = Map::new();
                    map.insert("id".to_owned(), json!(id));
                    Self::call_mapped(
                        &context,
                        self.extra.execute("beacon_get_node_polling", Some(map)),
                    )
                    .await
                },
                async {
                    let mut map = Map::new();
                    map.insert("id".to_owned(), json!(id));
                    Self::call_mapped(
                        &context,
                        self.extra.execute("beacon_get_node_poller", Some(map)),
                    )
                    .await
                }
            );
            let mut data = Map::new();
            let mut sources = Vec::new();
            let mut warnings = Vec::new();
            let mut evidence = Vec::new();
            let mut first_status: Option<SectionStatus> = None;
            let mut first_message = String::new();
            for (key, result) in [("node.polling", polling), ("node.poller", poller)] {
                sources.push(key.to_owned());
                match result {
                    Ok(value) => {
                        evidence.push(Self::evidence_entry(key, format!("nodes/{id}"), "ok"));
                        data.insert(key.to_owned(), value);
                    }
                    Err((status, message)) => {
                        if first_status.is_none() {
                            first_status = Some(status);
                            first_message = message.clone();
                        }
                        evidence.push(Self::evidence_full(
                            key,
                            format!("nodes/{id}"),
                            Self::section_outcome(status),
                            None,
                            None,
                            Some(message.clone()),
                        ));
                        warnings.push(format!("{key}: {message}"));
                    }
                }
            }
            // Surface transport faults honestly: with no sections, NotFound
            // only if EVERY failure is NotFound. Any Timeout/Unavailable/
            // BudgetExhausted among sections blocks NotFound (a transport
            // fault plus an absence is not proven nonexistence). Usable
            // partials stay Partial with per-section evidence.
            if data.is_empty() {
                let mut saw_notfound = false;
                let mut saw_transport = false;
                // Re-derive from evidence outcomes (first-section-wins removed).
                for entry in evidence.iter() {
                    match entry.get("status").and_then(Value::as_str) {
                        Some("not_found") => saw_notfound = true,
                        Some("unavailable") | Some("error") | Some("truncated")
                        | Some("unknown") => {
                            // `unknown` here covers mapped transport faults;
                            // treat conservatively as blocking NotFound.
                            saw_transport = true;
                        }
                        _ => {}
                    }
                }
                // Fallback to first_status when evidence is unexpectedly empty.
                if !saw_notfound && !saw_transport {
                    if matches!(first_status, Some(SectionStatus::NotFound)) {
                        saw_notfound = true;
                    } else if first_status.is_some() {
                        saw_transport = true;
                    }
                }
                if saw_notfound && !saw_transport {
                    return Ok(envelope_json(
                        Completion::NotFound,
                        json!({"kind": "node", "id": id}),
                        json!(args),
                        json!({}),
                        "polling unknown".to_owned(),
                        vec![],
                        vec![],
                        vec![first_message],
                        vec![],
                    ));
                } else {
                    return Ok(envelope_json(
                        Completion::Unavailable,
                        json!({"kind": "node", "id": id}),
                        json!(args),
                        json!({}),
                        "polling unavailable".to_owned(),
                        vec![],
                        vec![],
                        warnings,
                        vec!["retry later".to_owned()],
                    ));
                }
            }
            let mut env = envelope_json(
                if warnings.is_empty() {
                    Completion::Complete
                } else {
                    Completion::Partial
                },
                json!({"kind": "node", "id": id}),
                json!(args),
                Value::Object(data),
                "assignment (polling) + claim/targets/slots (poller); foreign and claimless local pollers may deliver readings without assignment".to_owned(),
                sources,
                vec![],
                warnings,
                vec![],
            );
            env["evidence"] = Value::Array(evidence);
            Ok(env)
        } else {
            // Directory-level polling overview via observer directory.
            // R05: forward advertised area/limit filters (directory membership
            // is still not equated with poller assignment; see coverage).
            let mut map = Map::new();
            map.insert(
                "limit".to_owned(),
                args.get("limit").cloned().unwrap_or(json!(20)),
            );
            for key in ["iata", "iatas", "region", "regionId", "scope"] {
                if let Some(value) = args.get(key) {
                    map.insert(key.to_owned(), value.clone());
                }
            }
            match Self::call_counted(
                &context,
                self.extra
                    .execute("beacon_list_observer_directory", Some(map)),
            )
            .await
            {
                Ok(data) => Ok(envelope_json(
                    Completion::Complete,
                    json!({}),
                    json!(args),
                    data,
                    "directory overview".to_owned(),
                    vec!["observer.directory".to_owned()],
                    vec![],
                    vec![],
                    vec![],
                )),
                Err(error) => {
                    if Self::is_validation(&error) {
                        return Err(error);
                    }
                    let __message = error.message;
                    Ok(envelope_json(
                        Completion::Unavailable,
                        json!({}),
                        json!(args),
                        json!({}),
                        "directory unavailable".to_owned(),
                        vec![],
                        vec![],
                        vec![__message],
                        vec![],
                    ))
                }
            }
        }
    }

    async fn history(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        // R05: dispatch to node/observer telemetry, node/observer activity or
        // network series as appropriate. Units, aggregation, retention and
        // ranges are explicit; unsupported explicit ranges rejected, never widened.
        // R15: every advertised arg is applied/normalized/rejected (matrix
        // docs/ai-first/param-matrix.md). `detail` is consumed as budget tier
        // via context_for; area filters on id-based reads, and id/metric/limit/
        // scope on series, are rejected pre-upstream (never silently dropped).
        let source = args
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("nodeTelemetry");
        // Series needs an area + explicit window, not a node id.
        if source == "series" {
            Self::check_time_window(args)?;
            let since = args.get("since").and_then(Value::as_str);
            let until = args.get("until").and_then(Value::as_str);
            if since.is_none() || until.is_none() {
                return Err(invalid(
                    "series requires explicit since + until (UTC, since < until)",
                ));
            }
            for key in [
                "id",
                "name",
                "metric",
                "limit",
                "scope",
                "range",
                "interval",
                "sensorChannel",
            ] {
                if args.get(key).is_some() {
                    return Err(invalid(format!(
                        "series does not support {key}; remove it or use an id-based source"
                    )));
                }
            }
            let mut map = Map::new();
            for key in ["iatas", "region", "regionId", "since", "until"] {
                if let Some(value) = args.get(key) {
                    map.insert(key.to_owned(), value.clone());
                }
            }
            if let Some(iata) = args.get("iata").and_then(Value::as_str) {
                map.insert("iatas".to_owned(), json!([iata.to_ascii_uppercase()]));
            }
            return match Self::call_counted(
                &context,
                self.analytics
                    .execute("beacon_get_network_series", Some(map)),
            )
            .await
            {
                Ok(data) => {
                    let mut env = envelope_json(
                        Completion::Complete,
                        json!(args),
                        json!(args),
                        data,
                        "series uses whole-hour buckets; ~90d retention".to_owned(),
                        vec!["stats.series".to_owned()],
                        vec![],
                        vec![],
                        vec![],
                    );
                    env["evidence"] = json!([Self::evidence_entry(
                        "stats.series",
                        "stats/series".to_owned(),
                        "ok"
                    )]);
                    Ok(env)
                }
                Err(error) => {
                    if Self::is_validation(&error) {
                        return Err(error);
                    }
                    let __message = error.message;
                    Ok(envelope_json(
                        Completion::Unavailable,
                        json!(args),
                        json!(args),
                        json!({}),
                        "history unavailable".to_owned(),
                        vec![],
                        vec![],
                        vec![__message],
                        vec![],
                    ))
                }
            };
        }
        let selector = single_identity(args, "beacon_history")?
            .ok_or_else(|| invalid("id or exact name is required"))?;
        // Preserve legacy time-window validation first (adapter errors for bad
        // dates/reversed windows, as pinned by http tests).
        Self::check_time_window(args)?;
        if args.contains_key("since")
            || (source != "observerActivity" && args.contains_key("until"))
        {
            return Err(invalid(format!(
                "{source} uses a trailing range; explicit since/until is unsupported (observerActivity supports until only)"
            )));
        }
        if source == "nodeActivity" && args.contains_key("interval") {
            return Err(invalid(
                "nodeActivity uses hourly buckets; interval is unsupported",
            ));
        }
        let (tool, op_label) = match source {
            "nodeTelemetry" => {
                if args.get("since").is_some() || args.get("until").is_some() {
                    return Err(invalid(
                        "nodeTelemetry uses range, not since/until; series source carries explicit windows",
                    ));
                }
                ("beacon_get_node_telemetry", "node.telemetry")
            }
            "observerTelemetry" => ("beacon_get_observer_telemetry", "observer.telemetry"),
            "nodeActivity" => ("beacon_get_node_activity", "node.activity"),
            "observerActivity" => ("beacon_get_observer_activity", "observer.activity"),
            _ => {
                return Ok(envelope_json(
                    Completion::Unsupported,
                    json!(args),
                    json!(args),
                    json!({}),
                    format!("history source {source} is not supported"),
                    vec![],
                    vec![format!("{source} unsupported")],
                    vec![],
                    vec!["beacon_explore with source operation".to_owned()],
                ));
            }
        };
        // Entity-specific history supports IATA only as a name-resolution filter.
        for key in ["iatas", "region", "regionId", "scope"] {
            if args.get(key).is_some() {
                return Err(invalid(format!(
                    "id-based history does not take {key}; remove it or use series"
                )));
            }
        }
        if selector == "id" && args.contains_key("iata") {
            return Err(invalid(
                "history by UUID does not take iata; use name resolution",
            ));
        }
        // R15: metric selection is applied locally (filter points), never
        // silently ignored. Unknown metrics rejected pre-upstream.
        let metric = args
            .get("metric")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let sensor_field = metric
            .as_deref()
            .and_then(beacon_domain::telemetry::sensor_metric);
        let sensor_channel = match args.get("sensorChannel") {
            Some(value) => Some(
                value
                    .as_u64()
                    .filter(|n| *n > 0 && *n <= u32::MAX as u64)
                    .ok_or_else(|| invalid("sensorChannel must be a positive integer"))?,
            ),
            None => None,
        };
        let sensor_projection = sensor_field.is_some()
            || metric.as_deref() == Some("sensors")
            || sensor_channel.is_some();
        if sensor_projection && source != "nodeTelemetry" {
            return Err(invalid("sensor selection requires nodeTelemetry"));
        }
        if sensor_channel.is_some()
            && metric.is_some()
            && sensor_field.is_none()
            && metric.as_deref() != Some("sensors")
        {
            return Err(invalid("sensorChannel requires sensors or a sensor metric"));
        }
        if let Some(m) = metric.as_deref() {
            // Corpus R-047/R-048 use `counts` for counter semantics
            // (readings + counterSpanSecs). Accepted as that alias.
            const KNOWN: [&str; 10] = [
                "batteryMv",
                "temperatureC",
                "uptimeSeconds",
                "lastRssiDb",
                "lastSnrDb",
                "noiseFloorDb",
                "queueLength",
                "heard",
                "readings",
                "counts",
            ];
            if !KNOWN.contains(&m) && sensor_field.is_none() && m != "sensors" {
                return Err(invalid(format!(
                    "unknown metric {m}; expected batteryMv/temperatureC/uptimeSeconds/lastRssiDb/lastSnrDb/noiseFloorDb/queueLength/heard/readings/counts or sensors/sensor.<field>"
                )));
            }
            if source == "observerActivity" && m != "heard" {
                return Err(invalid(format!(
                    "metric {m} not supported for observerActivity (only heard)"
                )));
            }
        }
        let entity = if source.starts_with("observer") {
            EntityType::Observer
        } else {
            EntityType::Node
        };
        let identity = match self.resolve_read_identity(&context, args, entity).await? {
            Ok(id) => id,
            Err(envelope) => return Ok(envelope),
        };
        let id = identity.as_str();
        let mut map = Map::new();
        map.insert("id".to_owned(), json!(id));
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .map(|n| n as usize);
        if source == "observerActivity" {
            if let Some(range) = args.get("range") {
                map.insert("range".to_owned(), range.clone());
            }
            if let Some(interval) = args.get("interval") {
                map.insert("interval".to_owned(), interval.clone());
            }
            if let Some(until) = args.get("until") {
                map.insert("until".to_owned(), until.clone());
            }
        } else {
            map.insert(
                "range".to_owned(),
                args.get("range").cloned().unwrap_or(json!("24h")),
            );
            if let Some(interval) = args.get("interval") {
                map.insert("interval".to_owned(), interval.clone());
            }
        }
        let result = if tool == "beacon_get_observer_activity" {
            Self::call_counted(&context, self.core.execute(tool, Some(map))).await
        } else {
            Self::call_counted(&context, self.extra.execute(tool, Some(map))).await
        };
        // R07: subject kind follows the history source (observer sources
        // must never link node resources).
        let kind = if source.starts_with("observer") {
            "observer"
        } else {
            "node"
        };
        // Effective window recorded on the evidence (range or explicit since/until).
        let mut window = json!({"range": args.get("range").cloned().unwrap_or(json!("24h"))});
        if let Some(until) = args.get("until") {
            window["until"] = until.clone();
        }
        if let Some(interval) = args.get("interval") {
            window["interval"] = interval.clone();
        }
        match result {
            Ok(mut data) => {
                let mut coverage = "bucket_start labels; sparse missing not zero".to_owned();
                // R15: apply metric selection + limit locally (upstream has no
                // such args). Never silently ignore advertised params.
                if sensor_projection {
                    if let Some(points) = data.get_mut("points").and_then(Value::as_array_mut) {
                        for point in points {
                            beacon_domain::telemetry::project_sensors(
                                point,
                                sensor_field,
                                sensor_channel,
                            );
                        }
                    }
                    coverage.push_str(
                        "; sensor channels projected locally; absent values remain missing",
                    );
                } else if let Some(m) = metric.as_deref()
                    && let Some(points) = data.get_mut("points").and_then(Value::as_array_mut)
                {
                    for point in points.iter_mut() {
                        if let Some(obj) = point.as_object_mut() {
                            let keep_t = obj.remove("t");
                            let keep_readings = obj.remove("readings");
                            let keep_counter = obj.remove("counterSpanSecs");
                            // `counts` is the corpus alias for counter semantics
                            // (readings + counterSpanSecs, no per-metric field).
                            let keep_metric = if m == "counts" { None } else { obj.remove(m) };
                            obj.clear();
                            if let Some(t) = keep_t {
                                obj.insert("t".to_owned(), t);
                            }
                            if m != "counts" {
                                if let Some(v) = keep_metric {
                                    obj.insert(m.to_owned(), v);
                                } else {
                                    // Missing measurement stays missing (never zero).
                                    obj.insert(m.to_owned(), Value::Null);
                                }
                            }
                            if let Some(v) = keep_readings {
                                obj.insert("readings".to_owned(), v);
                            }
                            if let Some(v) = keep_counter {
                                obj.insert("counterSpanSecs".to_owned(), v);
                            }
                        }
                    }
                    coverage.push_str(&format!("; metric {m} selected"));
                }
                if let Some(n) = limit
                    && let Some(points) = data.get("points").and_then(Value::as_array)
                    && points.len() > n
                {
                    if let Some(arr) = data.get_mut("points").and_then(Value::as_array_mut) {
                        arr.truncate(n);
                    }
                    coverage.push_str(&format!("; truncated to limit {n}"));
                }
                let mut env = envelope_json(
                    Completion::Complete,
                    json!({"kind": kind, "id": id}),
                    json!(args),
                    data,
                    coverage,
                    vec![op_label.to_owned()],
                    vec!["rates use counterSpanSecs; readings count applies to entire bucket, not individual metrics or sensors; sensors have no pre-upgrade backfill".to_owned()],
                    vec![],
                    vec![],
                );
                env["evidence"] = json!([Self::evidence_full(
                    op_label,
                    id.to_owned(),
                    "ok",
                    Some(window),
                    None,
                    None
                )]);
                Ok(env)
            }
            Err(error) => {
                if Self::is_validation(&error) {
                    return Err(error);
                }
                // R07 frozen taxonomy: unknown identity is absence.
                if error.code == ErrorCode::NotFound {
                    let __message = error.message;
                    return Ok(envelope_json(
                        Completion::NotFound,
                        json!({"kind": kind, "id": id}),
                        json!(args),
                        json!({}),
                        "history unknown".to_owned(),
                        vec![],
                        vec![],
                        vec![__message],
                        vec![],
                    ));
                }
                if error.code == ErrorCode::ResourceExhausted
                    || error.code == ErrorCode::DeadlineExceeded
                {
                    return Err(error);
                }
                let __message = error.message;
                Ok(envelope_json(
                    Completion::Unavailable,
                    json!({"id": id}),
                    json!(args),
                    json!({}),
                    "history unavailable".to_owned(),
                    vec![],
                    vec![],
                    vec![__message],
                    vec![],
                ))
            }
        }
    }

    async fn analyze_network(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        // R06: every advertised mode is wired to its legacy adapter; area and
        // windows are forwarded, never silently widened. Series uses explicit
        // whole-hour windows with ~90d retention (surfaced in coverage).
        let mode = args
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("topNodes");
        if mode == "interArea" {
            return Box::pin(self.analysis_workflow(args, area_reads(mode, args)?, vec![
                CROSSING_LIMITATION.to_owned(), CARRIER_LIMITATION.to_owned(),
                "Carrier advert counts and crossing packet counts use different populations; never sum or compare as delivery rates.".to_owned(),
            ])).await;
        }
        reject_fields(args, &["sideA", "sideB", "hours"])?;
        let (tool, op_label, coverage) = match mode {
            "topNodes" => (
                "beacon_get_top_nodes",
                "stats.top_nodes",
                "ranked by observation count (counts != observations)",
            ),
            "topObservers" => (
                "beacon_get_top_observers",
                "stats.top_observers",
                "ranked observers by observation count",
            ),
            "topTalkers" => (
                "beacon_get_top_talkers",
                "stats.top_talkers",
                "ranked talkers; payload type share, not identity",
            ),
            "series" => (
                "beacon_get_network_series",
                "stats.series",
                "whole-hour buckets; ~90d retention; partial hours never filled",
            ),
            "signal" => (
                "beacon_get_signal_stats",
                "stats.signal",
                "signal distribution; observer-clock spans",
            ),
            "path" => (
                "beacon_get_path_stats",
                "stats.path",
                "path statistics; segments, not full routes",
            ),
            "scopeStats" => (
                "beacon_get_scope_stats",
                "stats.scope_stats",
                "per-scope counts; scope names case-sensitive",
            ),
            "payload" => (
                "beacon_get_payload_breakdown",
                "stats.payload",
                "payload-type breakdown; type shares, not delivery",
            ),
            _ => {
                return Ok(envelope_json(
                    Completion::Unsupported,
                    json!(args),
                    json!(args),
                    json!({}),
                    format!("analyze_network mode {mode} is not a supported mode"),
                    vec![],
                    vec![format!("{mode} unknown")],
                    vec![],
                    vec!["beacon_explore with stats operation".to_owned()],
                ));
            }
        };
        Self::check_time_window(args)?;
        // Upstream stats endpoints accept absolute timestamps, not relative
        // ranges or caller-selected buckets. Reject rather than discard them.
        for key in ["range", "interval"] {
            if args.contains_key(key) {
                return Err(invalid(format!(
                    "network analysis does not support {key}; use since/until where supported"
                )));
            }
        }
        let bounded_array = matches!(
            mode,
            "topNodes" | "topObservers" | "topTalkers" | "scopeStats" | "payload"
        );
        if !bounded_array && args.contains_key("limit") {
            return Err(invalid(format!(
                "network analysis mode {mode} does not support limit"
            )));
        }
        if bounded_array && args.contains_key("until") {
            return Err(invalid(format!(
                "network analysis mode {mode} does not support until"
            )));
        }
        let mut map = Map::new();
        if bounded_array {
            map.insert(
                "limit".to_owned(),
                args.get("limit").cloned().unwrap_or(json!(20)),
            );
        }
        for key in ["iatas", "region", "regionId", "since", "until"] {
            if let Some(value) = args.get(key) {
                map.insert(key.to_owned(), value.clone());
            }
        }
        if let Some(iata) = args.get("iata").and_then(Value::as_str) {
            map.insert("iatas".to_owned(), json!([iata.to_ascii_uppercase()]));
        }
        let result = if tool == "beacon_get_network_series" {
            Self::call_counted(&context, self.analytics.execute(tool, Some(map))).await
        } else {
            Self::call_counted(&context, self.extra.execute(tool, Some(map))).await
        };
        match result {
            Ok(data) => {
                let mut env = envelope_json(
                    Completion::Complete,
                    json!({}),
                    json!(args),
                    data,
                    coverage.to_owned(),
                    vec![op_label.to_owned()],
                    vec![],
                    vec![],
                    vec![],
                );
                env["evidence"] = json!([Self::evidence_entry(op_label, "stats".to_owned(), "ok")]);
                Ok(env)
            }
            Err(error) => {
                if Self::is_validation(&error) {
                    return Err(error);
                }
                let __message = error.message;
                Ok(envelope_json(
                    Completion::Unavailable,
                    json!({}),
                    json!(args),
                    json!({}),
                    "analysis unavailable".to_owned(),
                    vec![],
                    vec![],
                    vec![__message],
                    vec![],
                ))
            }
        }
    }

    async fn analyze_link(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        // R06: explicit from/to hop hashes (exact stored widths 2/4/6 hex chars,
        // collisions ambiguous). Direction reverses the pair observably; no
        // invented endpoints. Segments are trimmed to the span, never full
        // routes; an advert never proves a bidirectional link.
        let context = self.context_for(args);
        if args.contains_key("hashes") {
            return Err(invalid("use from/to; hashes is unsupported"));
        }
        let from = args.get("from").and_then(Value::as_str);
        let to = args.get("to").and_then(Value::as_str);
        let (Some(from), Some(to)) = (from, to) else {
            return Err(invalid(
                "from and to hop hashes are required (single-hash mode removed)",
            ));
        };
        fn hop(text: &str) -> bool {
            (text.len() == 2 || text.len() == 4 || text.len() == 6)
                && text.bytes().all(|b| b.is_ascii_hexdigit())
        }
        if !hop(from) || !hop(to) {
            return Err(invalid(
                "hop hash must be 1-3 bytes of hex (2, 4 or 6 chars)",
            ));
        }
        let direction = args
            .get("direction")
            .and_then(Value::as_str)
            .unwrap_or("either");
        if !["out", "in", "either"].contains(&direction) {
            return Err(invalid("invalid direction"));
        }
        // R16: directional reads are distinct upstream operations.
        // out = A→B only; in = B→A only; either = BOTH (two reads, separate
        // evidence, Partial when exactly one fails). Segments are never
        // bidirectional/reachability proof (uncertainty preserved).
        if direction == "either" {
            let build = |f: &str, t: &str| {
                let mut m = Map::new();
                m.insert("from".to_owned(), json!(f.to_ascii_lowercase()));
                m.insert("to".to_owned(), json!(t.to_ascii_lowercase()));
                m.insert(
                    "limit".to_owned(),
                    args.get("limit").cloned().unwrap_or(json!(20)),
                );
                for key in ["iata", "iatas"] {
                    if let Some(value) = args.get(key) {
                        m.insert(key.to_owned(), value.clone());
                    }
                }
                m
            };
            let (fwd, rev) = tokio::join!(
                Self::call_mapped(
                    &context,
                    self.routing
                        .execute("beacon_search_routes", Some(build(from, to))),
                ),
                Self::call_mapped(
                    &context,
                    self.routing
                        .execute("beacon_search_routes", Some(build(to, from))),
                ),
            );
            let mut data = Map::new();
            let mut evidence = Vec::new();
            let mut warnings = Vec::new();
            let mut ok_count = 0;
            let mut notfound_count = 0;
            for (label, query, result) in [
                ("out", format!("routes/search from={from} to={to}"), fwd),
                ("in", format!("routes/search from={to} to={from}"), rev),
            ] {
                match result {
                    Ok(value) => {
                        ok_count += 1;
                        evidence.push(Self::evidence_entry(
                            &format!("route.search.{label}"),
                            query,
                            "ok",
                        ));
                        data.insert(label.to_owned(), value);
                    }
                    Err((status, message)) => {
                        if status == crate::envelope::SectionStatus::NotFound {
                            notfound_count += 1;
                        }
                        evidence.push(Self::evidence_full(
                            &format!("route.search.{label}"),
                            query,
                            Self::section_outcome(status),
                            None,
                            None,
                            Some(message.clone()),
                        ));
                        warnings.push(format!("route.search.{label}: {message}"));
                    }
                }
            }
            if ok_count == 2 {
                let mut env = envelope_json(
                    Completion::Complete,
                    json!({"from": from, "to": to, "direction": direction}),
                    json!(args),
                    Value::Object(data),
                    "segments trimmed to span per direction; collisions ambiguous; advert does not prove bidirectional link".to_owned(),
                    vec!["route.search".to_owned()],
                    vec!["short hashes collide".to_owned()],
                    vec![],
                    vec![],
                );
                env["evidence"] = Value::Array(evidence);
                return Ok(env);
            }
            if ok_count == 1 {
                let mut env = envelope_json(
                    Completion::Partial,
                    json!({"from": from, "to": to, "direction": direction}),
                    json!(args),
                    Value::Object(data),
                    "one direction usable; segments trimmed per direction; collisions ambiguous"
                        .to_owned(),
                    vec!["route.search".to_owned()],
                    vec!["short hashes collide".to_owned()],
                    warnings,
                    vec!["retry failed direction".to_owned()],
                );
                env["evidence"] = Value::Array(evidence);
                return Ok(env);
            }
            // Both failed: absence only if both NotFound; else transport.
            if notfound_count == 2 {
                return Ok(envelope_json(
                    Completion::NotFound,
                    json!({"from": from, "to": to, "direction": direction}),
                    json!(args),
                    json!({}),
                    "no evidence either direction".to_owned(),
                    vec![],
                    vec![],
                    warnings,
                    vec![],
                ));
            }
            // Mixed or transport failures are never proven absence.
            if warnings
                .iter()
                .any(|w| w.contains("rate") || w.contains("Rate"))
            {
                return Err(GatewayError::new(
                    ErrorCode::ResourceExhausted,
                    warnings.join("; "),
                ));
            }
            return Ok(envelope_json(
                Completion::Unavailable,
                json!({"from": from, "to": to, "direction": direction}),
                json!(args),
                json!({}),
                "link analysis unavailable".to_owned(),
                vec![],
                vec![],
                warnings,
                vec!["retry later".to_owned()],
            ));
        }
        // Direction "in" observes the reversed pair; the effective query keeps
        // both spellings so reversed evidence is distinguishable.
        let (eff_from, eff_to) = if direction == "in" {
            (to, from)
        } else {
            (from, to)
        };
        let mut map = Map::new();
        map.insert("from".to_owned(), json!(eff_from.to_ascii_lowercase()));
        map.insert("to".to_owned(), json!(eff_to.to_ascii_lowercase()));
        map.insert(
            "limit".to_owned(),
            args.get("limit").cloned().unwrap_or(json!(20)),
        );
        for key in ["iata", "iatas"] {
            if let Some(value) = args.get(key) {
                map.insert(key.to_owned(), value.clone());
            }
        }
        match Self::call_counted(
            &context,
            self.routing.execute("beacon_search_routes", Some(map)),
        )
        .await
        {
            Ok(data) => {
                let mut env = envelope_json(
                    Completion::Complete,
                    json!({"from": from, "to": to, "direction": direction}),
                    json!(args),
                    data,
                    "segments trimmed to from->to span; collisions ambiguous; advert does not prove bidirectional link".to_owned(),
                    vec!["route.search".to_owned()],
                    vec!["short hashes collide".to_owned()],
                    vec![],
                    vec![],
                );
                env["evidence"] = json!([Self::evidence_entry(
                    "route.search",
                    format!("routes/search from={eff_from} to={eff_to}"),
                    "ok"
                )]);
                Ok(env)
            }
            Err(error) => {
                if Self::is_validation(&error) {
                    return Err(error);
                }
                // R07 frozen taxonomy: unknown pair is absence; transport
                // faults are never nonexistence.
                if error.code == ErrorCode::NotFound {
                    let __message = error.message;
                    return Ok(envelope_json(
                        Completion::NotFound,
                        json!({"from": from, "to": to, "direction": direction}),
                        json!(args),
                        json!({}),
                        "no evidence".to_owned(),
                        vec![],
                        vec![],
                        vec![__message],
                        vec![],
                    ));
                }
                if error.code == ErrorCode::ResourceExhausted
                    || error.code == ErrorCode::DeadlineExceeded
                {
                    return Err(error);
                }
                let __message = error.message;
                Ok(envelope_json(
                    Completion::Unavailable,
                    json!({"from": from, "to": to, "direction": direction}),
                    json!(args),
                    json!({}),
                    "link analysis unavailable".to_owned(),
                    vec![],
                    vec![],
                    vec![__message],
                    vec!["retry later".to_owned()],
                ))
            }
        }
    }

    async fn routes(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        let mode = args.get("mode").and_then(Value::as_str);
        if let Some(mode @ ("carriers" | "crossings")) = mode {
            let limitation = if mode == "carriers" {
                CARRIER_LIMITATION
            } else {
                CROSSING_LIMITATION
            };
            return Box::pin(self.analysis_workflow(
                args,
                area_reads(mode, args)?,
                vec![limitation.to_owned()],
            ))
            .await;
        }
        reject_fields(args, &["fromIata", "toIata", "sideA", "sideB", "hours"])?;
        // R15: routes has no opaque continuation in this catalog (use limit +
        // explicit filters per mode). Rejected pre-upstream, never ignored.
        if args.get("continuation").is_some() {
            return Err(invalid("beacon_routes does not support continuation"));
        }
        // R06: list/search/trace/observations all wired. Search needs explicit
        // from+to; trace needs an 8-hex tag; observations need the composite
        // iata:pathKey identity with the exact cursor reused verbatim.
        if args.get("mode").and_then(Value::as_str) == Some("search")
            || (args.get("mode").is_none()
                && args.get("from").is_some()
                && args.get("to").is_some())
        {
            let mut map = Map::new();
            for key in ["from", "to", "iata", "iatas", "limit"] {
                if let Some(value) = args.get(key) {
                    map.insert(key.to_owned(), value.clone());
                }
            }
            if !map.contains_key("limit") {
                map.insert("limit".to_owned(), json!(20));
            }
            return match Self::call_counted(
                &context,
                self.routing.execute("beacon_search_routes", Some(map)),
            )
            .await
            {
                Ok(data) => {
                    let mut env = envelope_json(
                        Completion::Complete,
                        json!(args),
                        json!(args),
                        data,
                        "segments trimmed to span; collisions ambiguous".to_owned(),
                        vec!["route.search".to_owned()],
                        vec![],
                        vec![],
                        vec![],
                    );
                    env["evidence"] = json!([Self::evidence_entry(
                        "route.search",
                        "routes/search".to_owned(),
                        "ok"
                    )]);
                    Ok(env)
                }
                Err(error) => {
                    if Self::is_validation(&error) {
                        return Err(error);
                    }
                    let __message = error.message;
                    Ok(envelope_json(
                        Completion::Unavailable,
                        json!(args),
                        json!(args),
                        json!({}),
                        "routes unavailable".to_owned(),
                        vec![],
                        vec![],
                        vec![__message],
                        vec![],
                    ))
                }
            };
        }
        if args.get("mode").and_then(Value::as_str) == Some("trace")
            || (args.get("mode").is_none() && args.get("tag").is_some())
        {
            let Some(tag) = args.get("tag").and_then(Value::as_str) else {
                return Err(invalid("tag is required for trace mode"));
            };
            let mut map = Map::new();
            map.insert("tag".to_owned(), json!(tag));
            return match Self::call_counted(
                &context,
                self.routing.execute("beacon_get_trace", Some(map)),
            )
            .await
            {
                Ok(data) => {
                    if !data.is_object() {
                        return Ok(envelope_json(
                            Completion::Unavailable,
                            json!({"tag": tag}),
                            json!(args),
                            json!({}),
                            "invalid upstream trace shape".to_owned(),
                            vec![],
                            vec![],
                            vec!["unexpected trace shape".to_owned()],
                            vec![],
                        ));
                    }
                    let mut env = envelope_json(
                        Completion::Complete,
                        json!({"tag": tag}),
                        json!(args),
                        data,
                        "trace retained evidence; byte-match is not delivery".to_owned(),
                        vec!["trace.get".to_owned()],
                        vec![],
                        vec![],
                        vec![],
                    );
                    env["evidence"] = json!([Self::evidence_entry(
                        "trace.get",
                        format!("traces/{tag}"),
                        "ok"
                    )]);
                    Ok(env)
                }
                Err(error) => {
                    if Self::is_validation(&error) {
                        return Err(error);
                    }
                    if error.code == ErrorCode::NotFound {
                        let __message = error.message;
                        return Ok(envelope_json(
                            Completion::NotFound,
                            json!({"tag": tag}),
                            json!(args),
                            json!({}),
                            "trace unknown".to_owned(),
                            vec![],
                            vec![],
                            vec![__message],
                            vec![],
                        ));
                    }
                    let __message = error.message;
                    Ok(envelope_json(
                        Completion::Unavailable,
                        json!({"tag": tag}),
                        json!(args),
                        json!({}),
                        "trace unavailable".to_owned(),
                        vec![],
                        vec![],
                        vec![__message],
                        vec![],
                    ))
                }
            };
        }
        if let (Some(iata), Some(path_key)) = (
            args.get("iata").and_then(Value::as_str),
            args.get("pathKey").and_then(Value::as_str),
        ) {
            let _ = (iata, path_key);
            match Self::call_counted(
                &context,
                self.extra
                    .execute("beacon_get_route_observations", Some(args.clone())),
            )
            .await
            {
                Ok(data) => Ok(envelope_json(
                    Completion::Complete,
                    json!({"iata": iata}),
                    json!(args),
                    data,
                    "retained evidence; no present-reachability claim".to_owned(),
                    vec!["route.observations".to_owned()],
                    vec![],
                    vec![],
                    vec![],
                )),
                Err(error) => {
                    if Self::is_validation(&error) {
                        return Err(error);
                    }
                    if error.code == ErrorCode::NotFound {
                        let __message = error.message;
                        return Ok(envelope_json(
                            Completion::NotFound,
                            json!({"iata": iata}),
                            json!(args),
                            json!({}),
                            "route unknown".to_owned(),
                            vec![],
                            vec![],
                            vec![__message],
                            vec![],
                        ));
                    }
                    let __message = error.message;
                    Ok(envelope_json(
                        Completion::Unavailable,
                        json!({"iata": iata}),
                        json!(args),
                        json!({}),
                        "route observations unavailable".to_owned(),
                        vec![],
                        vec![],
                        vec![__message],
                        vec![],
                    ))
                }
            }
        } else {
            let mut map = Map::new();
            map.insert(
                "limit".to_owned(),
                args.get("limit").cloned().unwrap_or(json!(20)),
            );
            // The upstream route-list endpoint accepts a single IATA.
            // Preserve it through the typed routing handler (which validates
            // and uppercases the code); never substitute a global listing.
            if let Some(iata) = args.get("iata") {
                map.insert("iata".to_owned(), iata.clone());
            }
            match Self::call_counted(
                &context,
                self.routing.execute("beacon_list_routes", Some(map)),
            )
            .await
            {
                Ok(data) => Ok(envelope_json(
                    Completion::Complete,
                    json!({}),
                    json!(args),
                    data,
                    "compound cursor; reuse exact nextCursor".to_owned(),
                    vec!["route.list".to_owned()],
                    vec![],
                    vec![],
                    vec![],
                )),
                Err(error) => {
                    if Self::is_validation(&error) {
                        return Err(error);
                    }
                    let __message = error.message;
                    Ok(envelope_json(
                        Completion::Unavailable,
                        json!({}),
                        json!(args),
                        json!({}),
                        "routes unavailable".to_owned(),
                        vec![],
                        vec![],
                        vec![__message],
                        vec![],
                    ))
                }
            }
        }
    }

    async fn compare(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        if args.get("metric").and_then(Value::as_str) == Some("reach") {
            reject_other_fields(
                args,
                &[
                    "metric",
                    "nodeA",
                    "nodeB",
                    "reachHours",
                    "maxHops",
                    "detail",
                ],
            )?;
            let a = args
                .get("nodeA")
                .and_then(Value::as_str)
                .filter(|id| NodeId::parse(id).is_some())
                .ok_or_else(|| invalid("nodeA must be a node UUID"))?;
            let b = args
                .get("nodeB")
                .and_then(Value::as_str)
                .filter(|id| NodeId::parse(id).is_some())
                .ok_or_else(|| invalid("nodeB must be a node UUID"))?;
            let filters = reach_filters(args)?;
            return Box::pin(self.analysis_workflow(args, vec![reach_read("reachA", a, &filters), reach_read("reachB", b, &filters)], vec![
                REACH_LIMITATION.to_owned(),
                "Compare matching hours and hop caps, actual since/until, hashSizesUsed, and observation coverage; no automatic ranking or coverage prediction.".to_owned(),
            ])).await;
        }
        reject_fields(args, &["metric", "reachHours", "maxHops"])?;
        // R06: regions compare independent snapshots; observers use the
        // comparable [since,until) observer-comparison endpoint when a window
        // is given, else dual telemetry; nodes compare dual telemetry
        // side-by-side with explicit windows. No cross-type substitution.
        // R15: exactly one comparison mode; no silent mode shadowing.
        // since/until are only honored by observer_comparison; node/observer
        // dual-telemetry paths take range. Unsupported/single-sided windows
        // are rejected pre-upstream, never widened or dropped.
        Self::check_time_window(args)?;
        let has_node = args.get("nodeA").is_some() || args.get("nodeB").is_some();
        let has_obs = args.get("observerA").is_some() || args.get("observerB").is_some();
        let has_iata = args.get("iataA").is_some() || args.get("iataB").is_some();
        let modes = [has_node, has_obs, has_iata]
            .into_iter()
            .filter(|m| *m)
            .count();
        if modes > 1 {
            return Err(invalid(
                "provide exactly one comparison mode: nodeA/nodeB, observerA/observerB, or iataA/iataB",
            ));
        }
        if has_node && (args.get("since").is_some() || args.get("until").is_some()) {
            return Err(invalid(
                "node comparison uses range, not since/until; remove the window or use observer comparison",
            ));
        }
        if has_iata
            && ["range", "since", "until"]
                .iter()
                .any(|key| args.contains_key(*key))
        {
            return Err(invalid(
                "IATA comparison uses fixed snapshots; time filters are unsupported",
            ));
        }
        if has_obs {
            let has_since = args.get("since").is_some();
            let has_until = args.get("until").is_some();
            // Both present → observer_comparison below; neither → dual
            // telemetry with range; exactly one → invalid single-sided.
            if has_since && has_until && args.contains_key("range") {
                return Err(invalid(
                    "observer comparison cannot combine range with since/until",
                ));
            }
            if has_since != has_until {
                return Err(invalid(
                    "observer comparison needs both since and until, or neither (range)",
                ));
            }
        }
        if has_node && (args.get("nodeA").is_none() || args.get("nodeB").is_none()) {
            return Err(invalid("nodeA and nodeB are both required"));
        }
        if has_obs && (args.get("observerA").is_none() || args.get("observerB").is_none()) {
            return Err(invalid("observerA and observerB are both required"));
        }
        if has_iata && (args.get("iataA").is_none() || args.get("iataB").is_none()) {
            return Err(invalid("iataA and iataB are both required"));
        }
        if let (Some(node_a), Some(node_b)) = (
            args.get("nodeA").and_then(Value::as_str),
            args.get("nodeB").and_then(Value::as_str),
        ) {
            if NodeId::parse(node_a).is_none() || NodeId::parse(node_b).is_none() {
                return Err(invalid("invalid node UUID"));
            }
            let range = args.get("range").cloned().unwrap_or(json!("24h"));
            let build = |id: &str| {
                let mut map = Map::new();
                map.insert("id".to_owned(), json!(id));
                map.insert("range".to_owned(), range.clone());
                map
            };
            let (left, right) = tokio::join!(
                Self::call_mapped(
                    &context,
                    self.extra
                        .execute("beacon_get_node_telemetry", Some(build(node_a)))
                ),
                Self::call_mapped(
                    &context,
                    self.extra
                        .execute("beacon_get_node_telemetry", Some(build(node_b)))
                ),
            );
            let mut data = Map::new();
            let mut warnings = Vec::new();
            let mut evidence = Vec::new();
            for (label, id, result) in [("nodeA", node_a, left), ("nodeB", node_b, right)] {
                match result {
                    Ok(value) => {
                        evidence.push(Self::evidence_entry(
                            "node.telemetry",
                            format!("nodes/{id}"),
                            "ok",
                        ));
                        data.insert(label.to_owned(), value);
                    }
                    Err((_, message)) => warnings.push(format!("{label}: {message}")),
                }
            }
            if data.is_empty() {
                let mut env = envelope_json(
                    Completion::Unavailable,
                    json!({"nodeA": node_a, "nodeB": node_b}),
                    json!(args),
                    json!({}),
                    "comparison unavailable".to_owned(),
                    vec!["node.telemetry".to_owned()],
                    vec!["comparable windows required".to_owned()],
                    warnings,
                    vec![],
                );
                env["evidence"] = Value::Array(evidence);
                return Ok(env);
            }
            let mut env = envelope_json(
                if warnings.is_empty() {
                    Completion::Complete
                } else {
                    Completion::Partial
                },
                json!({"nodeA": node_a, "nodeB": node_b}),
                json!(args),
                Value::Object(data),
                "side-by-side telemetry; independent snapshots, compare explicit windows only"
                    .to_owned(),
                vec!["node.telemetry".to_owned()],
                vec!["counterSpanSecs spans differ; do not subtract across nodes".to_owned()],
                warnings,
                vec![],
            );
            env["evidence"] = Value::Array(evidence);
            return Ok(env);
        }
        if let (Some(obs_a), Some(obs_b)) = (
            args.get("observerA").and_then(Value::as_str),
            args.get("observerB").and_then(Value::as_str),
        ) {
            if ObserverId::parse(obs_a).is_none() || ObserverId::parse(obs_b).is_none() {
                return Err(invalid("invalid observer UUID"));
            }
            if args.get("since").is_some() && args.get("until").is_some() {
                let mut map = Map::new();
                for key in ["since", "until", "iatas", "region", "regionId", "iata"] {
                    if let Some(value) = args.get(key) {
                        map.insert(key.to_owned(), value.clone());
                    }
                }
                map.insert("observerA".to_owned(), json!(obs_a));
                map.insert("observerB".to_owned(), json!(obs_b));
                return match Self::call_counted(
                    &context,
                    self.analytics
                        .execute("beacon_compare_observers", Some(map)),
                )
                .await
                {
                    Ok(data) => {
                        let mut env = envelope_json(
                            Completion::Complete,
                            json!({"observerA": obs_a, "observerB": obs_b}),
                            json!(args),
                            data,
                            "comparable [since,until) windows; union of observations".to_owned(),
                            vec!["stats.observer_comparison".to_owned()],
                            vec![],
                            vec![],
                            vec![],
                        );
                        env["evidence"] = json!([Self::evidence_entry(
                            "stats.observer_comparison",
                            "stats/observer-comparison".to_owned(),
                            "ok"
                        )]);
                        Ok(env)
                    }
                    Err(error) => {
                        if Self::is_validation(&error) {
                            return Err(error);
                        }
                        let __message = error.message;
                        Ok(envelope_json(
                            Completion::Unavailable,
                            json!({"observerA": obs_a, "observerB": obs_b}),
                            json!(args),
                            json!({}),
                            "comparison unavailable".to_owned(),
                            vec![],
                            vec![],
                            vec![__message],
                            vec![],
                        ))
                    }
                };
            }
            let range = args.get("range").cloned().unwrap_or(json!("24h"));
            let build = |id: &str| {
                let mut map = Map::new();
                map.insert("id".to_owned(), json!(id));
                map.insert("range".to_owned(), range.clone());
                map
            };
            let (left, right) = tokio::join!(
                Self::call_mapped(
                    &context,
                    self.extra
                        .execute("beacon_get_observer_telemetry", Some(build(obs_a)))
                ),
                Self::call_mapped(
                    &context,
                    self.extra
                        .execute("beacon_get_observer_telemetry", Some(build(obs_b)))
                ),
            );
            let mut data = Map::new();
            let mut warnings = Vec::new();
            let mut evidence = Vec::new();
            for (label, id, result) in [("observerA", obs_a, left), ("observerB", obs_b, right)] {
                match result {
                    Ok(value) => {
                        evidence.push(Self::evidence_entry(
                            "observer.telemetry",
                            format!("observers/{id}"),
                            "ok",
                        ));
                        data.insert(label.to_owned(), value);
                    }
                    Err((_, message)) => warnings.push(format!("{label}: {message}")),
                }
            }
            if data.is_empty() {
                return Ok(envelope_json(
                    Completion::Unavailable,
                    json!({"observerA": obs_a, "observerB": obs_b}),
                    json!(args),
                    json!({}),
                    "comparison unavailable".to_owned(),
                    vec!["observer.telemetry".to_owned()],
                    vec!["comparable windows required".to_owned()],
                    warnings,
                    vec![],
                ));
            }
            let mut env = envelope_json(
                if warnings.is_empty() {
                    Completion::Complete
                } else {
                    Completion::Partial
                },
                json!({"observerA": obs_a, "observerB": obs_b}),
                json!(args),
                Value::Object(data),
                "side-by-side telemetry; explicit windows only".to_owned(),
                vec!["observer.telemetry".to_owned()],
                vec![],
                warnings,
                vec![],
            );
            env["evidence"] = Value::Array(evidence);
            return Ok(env);
        }
        // Preserve both old composites: region comparison (overview x2) and observer comparison.
        if let (Some(a), Some(b)) = (
            args.get("iataA").and_then(Value::as_str),
            args.get("iataB").and_then(Value::as_str),
        ) {
            // The composite handler accepts only its own domain arguments.
            // Unified presentation options must not be forwarded to it.
            let map = Map::from_iter([
                ("iataA".to_owned(), json!(a)),
                ("iataB".to_owned(), json!(b)),
            ]);
            match Self::call_counted(
                &context,
                self.composite.execute("beacon_compare_regions", Some(map)),
            )
            .await
            {
                Ok(data) => Ok(envelope_json(
                    Completion::Complete,
                    json!({"iataA": a, "iataB": b}),
                    json!(args),
                    data,
                    "independent snapshots; not synchronized".to_owned(),
                    vec!["workflow.compare_regions".to_owned()],
                    vec![],
                    vec![],
                    vec![],
                )),
                Err(error) => {
                    if Self::is_validation(&error) {
                        return Err(error);
                    }
                    let __message = error.message;
                    Ok(envelope_json(
                        Completion::Unavailable,
                        json!({}),
                        json!(args),
                        json!({}),
                        "comparison unavailable".to_owned(),
                        vec![],
                        vec![],
                        vec![__message],
                        vec![],
                    ))
                }
            }
        } else {
            Err(invalid("iataA and iataB, or observerA/observerB, required"))
        }
    }

    /// R06: parse bounds to instants and compare the instants, never the raw
    /// strings. Equal bounds are rejected (windows are half-open `[since,until)`
    /// or exclusive on at least one end per endpoint; a zero-width window is
    /// never widened silently.
    fn check_time_window(args: &Map<String, Value>) -> Result<(), GatewayError> {
        if let (Some(since), Some(until)) = (
            args.get("since").and_then(Value::as_str),
            args.get("until").and_then(Value::as_str),
        ) {
            let start = crate::packet_tools::timestamp(since)
                .map_err(|_| invalid("invalid UTC calendar date"))?;
            let end = crate::packet_tools::timestamp(until)
                .map_err(|_| invalid("invalid UTC calendar date"))?;
            if start >= end {
                return Err(invalid("since must be before until"));
            }
        } else {
            for key in ["since", "until"] {
                if let Some(text) = args.get(key).and_then(Value::as_str) {
                    crate::packet_tools::timestamp(text)
                        .map_err(|_| invalid("invalid UTC calendar date"))?;
                }
            }
        }
        Ok(())
    }

    async fn packets(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        Self::check_time_window(args)?;
        let context = self.context_for(args);
        // R15: region vs regionId mutually exclusive everywhere (packets mirrors messages).
        if args.get("region").is_some() && args.get("regionId").is_some() {
            return Err(invalid("region and regionId are mutually exclusive"));
        }
        if let Some(hash) = args.get("hash").and_then(Value::as_str) {
            // Single-packet get: pagination/window args are meaningless here.
            // Rejected pre-upstream, never silently dropped (hash-mode precedence documented).
            for key in [
                "continuation",
                "limit",
                "since",
                "until",
                "iata",
                "iatas",
                "region",
                "regionId",
                "scope",
                "payloadType",
                "routeType",
            ] {
                if args.get(key).is_some() {
                    return Err(invalid(format!(
                        "packet hash lookup does not take {key}; remove it or use search mode"
                    )));
                }
            }
            let mut map = Map::new();
            map.insert("hash".to_owned(), json!(hash));
            match Self::call_counted(
                &context,
                self.packet.execute("beacon_get_packet", Some(map)),
            )
            .await
            {
                Ok(data) => {
                    if !data.is_object() {
                        return Ok(envelope_json(
                            Completion::Unavailable,
                            json!({"hash": hash}),
                            json!(args),
                            json!({}),
                            "invalid upstream packet shape".to_owned(),
                            vec![],
                            vec![],
                            vec!["unexpected packet shape".to_owned()],
                            vec![],
                        ));
                    }
                    let mut env = envelope_json(
                        Completion::Complete,
                        json!({"hash": hash}),
                        json!(args),
                        data,
                        "server times vs observer heardAt; brokers are MQTT arrival sources".to_owned(),
                        vec!["packet.get".to_owned()],
                        vec!["broker names are not RF hops or proof of active connections; older packets may have no broker history".to_owned()],
                        vec![],
                        vec![],
                    );
                    env["evidence"] = json!([Self::evidence_entry(
                        "packet.get",
                        format!("packets/{hash}"),
                        "ok"
                    )]);
                    Ok(env)
                }
                Err(error) => {
                    if Self::is_validation(&error) {
                        return Err(error);
                    }
                    // R06: 404 is absence; rate-limit/5xx are transport states,
                    // never nonexistence. Valid empty searches stay successful.
                    if error.code == ErrorCode::NotFound {
                        let __message = error.message;
                        return Ok(envelope_json(
                            Completion::NotFound,
                            json!({"hash": hash}),
                            json!(args),
                            json!({}),
                            "packet unknown".to_owned(),
                            vec![],
                            vec![],
                            vec![__message],
                            vec![],
                        ));
                    }
                    if error.code == ErrorCode::ResourceExhausted
                        || error.code == ErrorCode::DeadlineExceeded
                    {
                        return Err(error);
                    }
                    let __message = error.message;
                    Ok(envelope_json(
                        Completion::Unavailable,
                        json!({"hash": hash}),
                        json!(args),
                        json!({}),
                        "packet unavailable".to_owned(),
                        vec![],
                        vec![],
                        vec![__message],
                        vec!["retry later".to_owned()],
                    ))
                }
            }
        } else {
            // R15: continuation replay via shared codec (same as explore).
            // Decode op-bound token, verify exact filter/window match, inject
            // upstream cursor fields. Wrong-op, changed-filter, tampered and
            // oversized tokens rejected pre-upstream with zero hits.
            let mut effective_args = args.clone();
            let mut injected_cursor: Option<String> = None;
            let mut injected_page_cursor: Option<String> = None;
            if let Some(token) = args.get("continuation").and_then(Value::as_str) {
                let mut expected_filters = Map::new();
                for (k, v) in args.iter() {
                    if k != "continuation" {
                        expected_filters.insert(k.clone(), v.clone());
                    }
                }
                let decoded = beacon_api::continuation::decode(token, "packet.search")?;
                if decoded.filters != Value::Object(expected_filters) {
                    return Err(invalid("continuation filter mismatch"));
                }
                injected_cursor = decoded.cursor;
                injected_page_cursor = decoded.page_cursor;
                effective_args.remove("continuation");
            }
            let mut map = Map::new();
            map.insert(
                "limit".to_owned(),
                effective_args.get("limit").cloned().unwrap_or(json!(20)),
            );
            // R04: forward search filters instead of silently dropping them.
            for key in [
                "iatas",
                "region",
                "regionId",
                "scope",
                "since",
                "until",
                "payloadType",
                "routeType",
            ] {
                if let Some(value) = effective_args.get(key) {
                    map.insert(key.to_owned(), value.clone());
                }
            }
            if let Some(iata) = effective_args.get("iata").and_then(Value::as_str) {
                map.insert("iatas".to_owned(), json!([iata.to_ascii_uppercase()]));
            }
            if let Some(cursor) = injected_cursor {
                // Numeric cursor objects serialize as string in the token.
                if let Ok(n) = cursor.parse::<u64>() {
                    map.insert("cursor".to_owned(), json!(n));
                } else if !cursor.is_empty() {
                    map.insert("cursor".to_owned(), json!(cursor));
                }
            }
            if let Some(page_cursor) = injected_page_cursor {
                map.insert("pageCursor".to_owned(), json!(page_cursor));
            }
            match Self::call_counted(
                &context,
                self.packet.execute("beacon_search_packets", Some(map)),
            )
            .await
            {
                Ok(mut data) => {
                    // Mint next opaque token from returned pagination, bound
                    // to op + exact filters. Non-pageable truncations never
                    // mint (hasMore:false + truncated, no cursor).
                    if let Some(pagination) = data.get("pagination")
                        && pagination
                            .get("hasMore")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                        && let Some(next) = pagination.get("nextCursor")
                    {
                        let cursor = next.get("cursor").and_then(|v| {
                            v.as_str()
                                .map(str::to_owned)
                                .or_else(|| v.as_u64().map(|n| n.to_string()))
                        });
                        let page_cursor = next
                            .get("pageCursor")
                            .and_then(Value::as_str)
                            .map(str::to_owned);
                        if cursor.is_some() || page_cursor.is_some() {
                            let mut filters = Map::new();
                            for (k, v) in args.iter() {
                                if k != "continuation" {
                                    filters.insert(k.clone(), v.clone());
                                }
                            }
                            if let Ok(token) = beacon_api::continuation::encode(
                                "packet.search",
                                cursor.as_deref(),
                                page_cursor.as_deref(),
                                None,
                                &Value::Object(filters),
                                None,
                                None,
                                args.get("since").and_then(Value::as_str),
                                args.get("until").and_then(Value::as_str),
                            ) && let Some(obj) = data.as_object_mut()
                            {
                                obj.insert("continuation".to_owned(), json!(token));
                            }
                        }
                    }
                    Ok(envelope_json(
                        Completion::Complete,
                        json!({}),
                        json!(args),
                        data,
                        "prefer opaque pageCursor".to_owned(),
                        vec!["packet.search".to_owned()],
                        vec![],
                        vec![],
                        vec![],
                    ))
                }
                Err(error) => {
                    if Self::is_validation(&error) {
                        return Err(error);
                    }
                    let __message = error.message;
                    Ok(envelope_json(
                        Completion::Unavailable,
                        json!({}),
                        json!(args),
                        json!({}),
                        "search unavailable".to_owned(),
                        vec![],
                        vec![],
                        vec![__message],
                        vec![],
                    ))
                }
            }
        }
    }

    async fn messages(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        Self::check_time_window(args)?;
        let context = self.context_for(args);
        // R04: enforce region/channel mutual exclusions; forward real filters.
        if args.get("region").is_some() && args.get("regionId").is_some() {
            return Err(invalid("region and regionId are mutually exclusive"));
        }
        if args.get("channel").is_some() && args.get("channelHash").is_some() {
            return Err(invalid("channel and channelHash are mutually exclusive"));
        }
        // R15: backfill cursor (afterId) and opaque continuation are mutually
        // exclusive. Backfill-style ops never mint tokens.
        if args.get("afterId").is_some() && args.get("continuation").is_some() {
            return Err(invalid("afterId and continuation are mutually exclusive"));
        }
        let mut effective_args = args.clone();
        let mut injected_cursor: Option<String> = None;
        let mut injected_page_cursor: Option<String> = None;
        if let Some(token) = args.get("continuation").and_then(Value::as_str) {
            let mut expected_filters = Map::new();
            for (k, v) in args.iter() {
                if k != "continuation" {
                    expected_filters.insert(k.clone(), v.clone());
                }
            }
            let decoded = beacon_api::continuation::decode(token, "message.search")?;
            if decoded.filters != Value::Object(expected_filters) {
                return Err(invalid("continuation filter mismatch"));
            }
            injected_cursor = decoded.cursor;
            injected_page_cursor = decoded.page_cursor;
            effective_args.remove("continuation");
        }
        let mut map = Map::new();
        map.insert(
            "limit".to_owned(),
            effective_args.get("limit").cloned().unwrap_or(json!(20)),
        );
        if let Some(channel) = effective_args.get("channel").and_then(Value::as_u64) {
            map.insert("channelId".to_owned(), json!(channel));
        }
        for key in [
            "channelHash",
            "iatas",
            "region",
            "regionId",
            "scope",
            "since",
            "until",
            "afterId",
        ] {
            if let Some(value) = effective_args.get(key) {
                map.insert(key.to_owned(), value.clone());
            }
        }
        if let Some(iata) = effective_args.get("iata").and_then(Value::as_str) {
            map.insert("iatas".to_owned(), json!([iata.to_ascii_uppercase()]));
        }
        if let Some(cursor) = injected_cursor {
            if let Ok(n) = cursor.parse::<u64>() {
                map.insert("cursor".to_owned(), json!(n));
            } else if !cursor.is_empty() {
                map.insert("cursor".to_owned(), json!(cursor));
            }
        }
        if let Some(page_cursor) = injected_page_cursor {
            map.insert("pageCursor".to_owned(), json!(page_cursor));
        }
        // R06: backfill cursor (afterId) routes to messages/backfill; plain
        // search stays on message.search. sentAt >= since per endpoint.
        // Backfill never mints continuation tokens (afterId is the cursor).
        let tool = if effective_args.get("afterId").is_some() {
            "beacon_backfill_messages"
        } else {
            "beacon_search_messages"
        };
        let op_label = if tool == "beacon_backfill_messages" {
            "message.backfill"
        } else {
            "message.search"
        };
        let result = if tool == "beacon_backfill_messages" {
            Self::call_counted(&context, self.extra.execute(tool, Some(map))).await
        } else {
            Self::call_counted(&context, self.packet.execute(tool, Some(map))).await
        };
        match result {
            Ok(mut data) => {
                // Mint opaque token only for message.search (never backfill).
                if tool == "beacon_search_messages"
                    && let Some(pagination) = data.get("pagination")
                    && pagination
                        .get("hasMore")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    && let Some(next) = pagination.get("nextCursor")
                {
                    let cursor = next.get("cursor").and_then(|v| {
                        v.as_str()
                            .map(str::to_owned)
                            .or_else(|| v.as_u64().map(|n| n.to_string()))
                    });
                    let page_cursor = next
                        .get("pageCursor")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    if cursor.is_some() || page_cursor.is_some() {
                        let mut filters = Map::new();
                        for (k, v) in args.iter() {
                            if k != "continuation" {
                                filters.insert(k.clone(), v.clone());
                            }
                        }
                        if let Ok(token) = beacon_api::continuation::encode(
                            "message.search",
                            cursor.as_deref(),
                            page_cursor.as_deref(),
                            None,
                            &Value::Object(filters),
                            None,
                            None,
                            args.get("since").and_then(Value::as_str),
                            args.get("until").and_then(Value::as_str),
                        ) && let Some(obj) = data.as_object_mut()
                        {
                            obj.insert("continuation".to_owned(), json!(token));
                        }
                    }
                }
                let mut env = envelope_json(
                    Completion::Complete,
                    json!({}),
                    json!(args),
                    data,
                    "channelHash only; collisions exist; sentAt >= since".to_owned(),
                    vec![op_label.to_owned()],
                    vec![],
                    vec![],
                    vec![],
                );
                env["evidence"] =
                    json!([Self::evidence_entry(op_label, "messages".to_owned(), "ok")]);
                Ok(env)
            }
            Err(error) => {
                if Self::is_validation(&error) {
                    return Err(error);
                }
                let __message = error.message;
                Ok(envelope_json(
                    Completion::Unavailable,
                    json!({}),
                    json!(args),
                    json!({}),
                    "messages unavailable".to_owned(),
                    vec![],
                    vec![],
                    vec![__message],
                    vec![],
                ))
            }
        }
    }
}
