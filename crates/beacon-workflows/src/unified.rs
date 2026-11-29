//! Unified 13 task tools + beacon_explore = 14-tool catalog (PR07 breaking cutover).
//! Wrappers over tested legacy handlers with budgets, domain semantics, envelope.

use beacon_api::client::{BeaconClient, ErrorCode, GatewayError};
use rmcp::model::{JsonObject, Tool};
use serde_json::{Map, Value, json};

use crate::{
    analytics_tools::AnalyticsTools,
    composite_tools::CompositeTools,
    context::{Capabilities, RequestContext, Tier},
    envelope::{Completion, SectionStatus},
    explore::ExploreTools,
    extra_tools::ExtraTools,
    packet_tools::PacketTools,
    resolver::{EntityType, ResolveInput, Resolved, resolve},
    routing_tools::RoutingTools,
    tools::CoreTools,
};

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
            Capabilities {
                server_version: "2.3.0".to_owned(),
                activity_v22: true,
                polling_v23: true,
            },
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

    /// Canonical resource links for tool results. Only validated canonical
    /// URIs are emitted; tool-only clients ignore them safely.
    fn links_for(args: &Map<String, Value>) -> Vec<String> {
        use beacon_domain::resources::parse_uri;
        let mut candidates = Vec::new();
        if let Some(id) = args.get("id").and_then(Value::as_str) {
            for suffix in ["status", "polling", "telemetry", "neighbors"] {
                candidates.push(format!("beacon://nodes/{id}/{suffix}"));
            }
            candidates.push(format!("beacon://observers/{id}/status"));
        }
        if let Some(iata) = args.get("iata").and_then(Value::as_str) {
            candidates.push(format!("beacon://iatas/{iata}/network"));
        }
        if let Some(hash) = args.get("hash").and_then(Value::as_str) {
            candidates.push(format!("beacon://packets/{hash}"));
        }
        if let Some(tag) = args.get("tag").and_then(Value::as_str) {
            candidates.push(format!("beacon://traces/{tag}"));
        }
        candidates.push("beacon://server/capabilities".to_owned());
        candidates.push("beacon://docs/v1/overview".to_owned());
        candidates
            .into_iter()
            .filter(|uri| parse_uri(uri).is_some())
            .take(8)
            .collect()
    }

    fn with_links(mut envelope: Value, args: &Map<String, Value>) -> Value {
        let links = Self::links_for(args);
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
        let result = match name {
            "beacon_capabilities" => self.capabilities(&map).await,
            "beacon_search" => self.search(&map).await,
            "beacon_node_status" => self.node_status(&map).await,
            "beacon_observer_status" => self.observer_status(&map).await,
            "beacon_network_status" => self.network_status(&map).await,
            "beacon_polling" => self.polling(&map).await,
            "beacon_history" => self.history(&map).await,
            "beacon_analyze_network" => self.analyze_network(&map).await,
            "beacon_analyze_link" => self.analyze_link(&map).await,
            "beacon_routes" => self.routes(&map).await,
            "beacon_compare" => self.compare(&map).await,
            "beacon_packets" => self.packets(&map).await,
            "beacon_messages" => self.messages(&map).await,
            _ => Err(invalid("unknown Beacon tool")),
        };
        result.map(|envelope| Self::with_links(envelope, &map))
    }

    async fn capabilities(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        let info = Self::call_counted(
            &context,
            self.core
                .execute("beacon_get_server_info", Some(Map::new())),
        )
        .await?;
        Ok(envelope_json(
            Completion::Complete,
            json!({"server": "beacon-mcp"}),
            json!({}),
            json!({
                "tools": UNIFIED_ORDER,
                "protocol": ["2026-07-28","2025-11-25","2025-06-18","2025-03-26","2024-11-05","2024-10-07"],
                "limits": {"default": 20, "max": 50},
                "retention": {"activity": "1h-720h", "telemetry": "24/72/168/720h", "series": "~90d"},
                "server": info,
            }),
            "14 tools; read-only allowlist; stateless".to_owned(),
            vec!["registry".to_owned(), "server.info".to_owned()],
            vec!["no live reachability inferred; sparse means missing".to_owned()],
            vec![],
            vec!["use beacon_search to resolve entities".to_owned()],
        ))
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
        let has_identifier = input.name.is_some()
            || input.id.is_some()
            || input.pubkey.is_some()
            || input.prefix.is_some();
        if !has_identifier {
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
        // Resolve without upstream when UUID/pubkey given; otherwise bounded upstream search.
        match resolve(&input, &[], &[]) {
            Resolved::Node(_) | Resolved::Observer(_) | Resolved::Key(_) => Ok(envelope_json(
                Completion::Complete,
                json!({"input": args}),
                json!(args),
                json!({"resolved": true}),
                "resolved without upstream".to_owned(),
                vec!["resolver".to_owned()],
                vec![],
                vec![],
                vec![],
            )),
            Resolved::Invalid(message) => Err(invalid(message)),
            _ => {
                // Fall back to upstream node search for names (bounded).
                let mut query = Map::new();
                for key in [
                    "name",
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
                match Self::call_counted(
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
                        let __status = Self::section_status(&error);
                        let __message = error.message;
                        Ok(envelope_json(
                            if __status == SectionStatus::NotFound {
                                Completion::NotFound
                            } else {
                                Completion::Unavailable
                            },
                            json!({"input": args}),
                            json!(args),
                            json!({}),
                            "search failed".to_owned(),
                            vec![],
                            vec![],
                            vec![__message],
                            vec!["refine query".to_owned()],
                        ))
                    }
                }
            }
        }
    }

    async fn node_status(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("id is required"))?;
        let _ = EntityType::Node;
        // Role-aware fan-out with per-section partial results; no redundant neighbor reads.
        let node_id = id.to_owned();
        let node_call = Self::call_counted(
            &context,
            self.core.execute(
                "beacon_get_node",
                Some({
                    let mut map = Map::new();
                    map.insert("id".to_owned(), json!(node_id));
                    map
                }),
            ),
        )
        .await;
        let node = match node_call {
            Ok(data) => data,
            Err(error) => {
                if Self::is_validation(&error) {
                    return Err(error);
                }
                if error.code != ErrorCode::NotFound {
                    return Err(error);
                }
                let message = error.message;
                return Ok(envelope_json(
                    Completion::NotFound,
                    json!({"id": id}),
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
        // Best-effort companion sections; failures stay partial, never fail-fast.
        type SectionOutcome = Result<Value, (SectionStatus, String)>;
        let mut sections: Vec<(&str, SectionOutcome)> = Vec::new();
        {
            let mut map = Map::new();
            map.insert("id".to_owned(), json!(id));
            map.insert("range".to_owned(), json!("24h"));
            sections.push((
                "node.activity",
                Self::call_mapped(
                    &context,
                    self.extra.execute("beacon_get_node_activity", Some(map)),
                )
                .await,
            ));
        }
        {
            let mut map = Map::new();
            map.insert("id".to_owned(), json!(id));
            map.insert("limit".to_owned(), json!(5));
            sections.push((
                "node.neighbors",
                Self::call_mapped(
                    &context,
                    self.extra.execute("beacon_get_node_neighbors", Some(map)),
                )
                .await,
            ));
        }
        {
            let mut map = Map::new();
            map.insert("id".to_owned(), json!(id));
            sections.push((
                "node.polling",
                Self::call_mapped(
                    &context,
                    self.extra.execute("beacon_get_node_polling", Some(map)),
                )
                .await,
            ));
        }
        {
            let mut map = Map::new();
            map.insert("id".to_owned(), json!(id));
            map.insert("range".to_owned(), json!("24h"));
            sections.push((
                "node.telemetry",
                Self::call_mapped(
                    &context,
                    self.extra.execute("beacon_get_node_telemetry", Some(map)),
                )
                .await,
            ));
        }
        let mut data = Map::new();
        data.insert("node".to_owned(), node);
        let mut ok = 1;
        let mut sources = vec!["node.get".to_owned()];
        let mut warnings = Vec::new();
        for (key, result) in sections {
            sources.push(key.to_owned());
            match result {
                Ok(value) => {
                    ok += 1;
                    data.insert(key.to_owned(), value);
                }
                Err((_, message)) => warnings.push(format!("{key}: {message}")),
            }
        }
        let completion = if warnings.is_empty() {
            Completion::Complete
        } else {
            Completion::Partial
        };
        let _ = ok;
        Ok(envelope_json(
            completion,
            json!({"id": id}),
            json!(args),
            Value::Object(data),
            format!("node status; {} upstream reads", sources.len()),
            sources,
            vec!["sparse means missing; no reachability inferred".to_owned()],
            warnings,
            vec!["use beacon_history for trends".to_owned()],
        ))
    }

    async fn observer_status(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("id is required"))?;
        let observer = match Self::call_counted(
            &context,
            self.core.execute(
                "beacon_get_observer",
                Some({
                    let mut map = Map::new();
                    map.insert("id".to_owned(), json!(id));
                    map
                }),
            ),
        )
        .await
        {
            Ok(data) => data,
            Err(error) => {
                if Self::is_validation(&error) {
                    return Err(error);
                }
                if error.code != ErrorCode::NotFound {
                    return Err(error);
                }
                let message = error.message;
                return Ok(envelope_json(
                    Completion::NotFound,
                    json!({"id": id}),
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
        let mut data = Map::new();
        data.insert("observer".to_owned(), observer);
        let mut sources = vec!["observer.get".to_owned()];
        let mut warnings = Vec::new();
        {
            let mut map = Map::new();
            map.insert("id".to_owned(), json!(id));
            match Self::call_counted(
                &context,
                self.extra
                    .execute("beacon_get_observer_telemetry", Some(map)),
            )
            .await
            {
                Ok(value) => {
                    data.insert("observer.telemetry".to_owned(), value);
                    sources.push("observer.telemetry".to_owned());
                }
                Err(error) => warnings.push(format!("observer.telemetry: {error}")),
            }
        }
        Ok(envelope_json(
            if warnings.is_empty() {
                Completion::Complete
            } else {
                Completion::Partial
            },
            json!({"id": id}),
            json!(args),
            Value::Object(data),
            "observer status".to_owned(),
            sources,
            vec!["online is as-reported, not liveness proof".to_owned()],
            warnings,
            vec![],
        ))
    }

    async fn network_status(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        let overview = Self::call_counted(
            &context,
            self.analytics
                .execute("beacon_get_network_overview", Some(Map::new())),
        )
        .await;
        match overview {
            Ok(data) => Ok(envelope_json(
                Completion::Complete,
                json!({}),
                json!(args),
                data,
                "most recent rolled 24h; not synchronized across regions".to_owned(),
                vec!["stats.overview".to_owned()],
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
        // R02: honest capability gating. `/info` is read in-budget (counted
        // like every other upstream fetch) and shared only within this request.
        // Pre-2.3 servers do not expose node polling v23: report Unsupported
        // with zero further upstream hits instead of guessing.
        let info = Self::call_counted(
            &context,
            self.core
                .execute("beacon_get_server_info", Some(Map::new())),
        )
        .await;
        if let Ok(info_value) = info {
            let caps = crate::context::capabilities_from_info(&info_value);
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
        if let Some(id) = args.get("id").and_then(Value::as_str) {
            let mut map = Map::new();
            map.insert("id".to_owned(), json!(id));
            match Self::call_counted(
                &context,
                self.extra.execute("beacon_get_node_polling", Some(map)),
            )
            .await
            {
                Ok(data) => Ok(envelope_json(
                    Completion::Complete,
                    json!({"id": id}),
                    json!(args),
                    data,
                    "polled = stored reading, not assignment".to_owned(),
                    vec!["node.polling".to_owned()],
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
                        Completion::NotFound,
                        json!({"id": id}),
                        json!(args),
                        json!({}),
                        "polling unknown".to_owned(),
                        vec![],
                        vec![],
                        vec![__message],
                        vec![],
                    ))
                }
            }
        } else {
            // Directory-level polling overview via observer directory.
            let mut map = Map::new();
            map.insert("limit".to_owned(), json!(20));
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
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("id is required"))?;
        Self::check_time_window(args)?;
        let mut map = Map::new();
        map.insert("id".to_owned(), json!(id));
        map.insert(
            "range".to_owned(),
            args.get("range").cloned().unwrap_or(json!("24h")),
        );
        match Self::call_counted(
            &context,
            self.extra.execute("beacon_get_node_telemetry", Some(map)),
        )
        .await
        {
            Ok(data) => Ok(envelope_json(
                Completion::Complete,
                json!({"id": id}),
                json!(args),
                data,
                "bucket_start labels; sparse missing not zero".to_owned(),
                vec!["node.telemetry".to_owned()],
                vec!["rates use counterSpanSecs".to_owned()],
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
        let mut map = Map::new();
        map.insert(
            "limit".to_owned(),
            args.get("limit").cloned().unwrap_or(json!(20)),
        );
        match Self::call_counted(
            &context,
            self.extra.execute("beacon_get_top_nodes", Some(map)),
        )
        .await
        {
            Ok(data) => Ok(envelope_json(
                Completion::Complete,
                json!({}),
                json!(args),
                data,
                "ranked by observation count (counts != observations)".to_owned(),
                vec!["stats.top_nodes".to_owned()],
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
        let context = self.context_for(args);
        let hash = args.get("hash").and_then(Value::as_str).unwrap_or("");
        if hash.is_empty() {
            return Err(invalid("hash is required"));
        }
        let mut map = Map::new();
        map.insert("hash".to_owned(), json!(hash));
        // Use route search for hop evidence (segments, collisions ambiguous).
        match Self::call_counted(
            &context,
            self.routing.execute(
                "beacon_search_routes",
                Some({
                    let mut inner = Map::new();
                    inner.insert("hash".to_owned(), json!(hash));
                    inner
                }),
            ),
        )
        .await
        {
            Ok(data) => Ok(envelope_json(
                Completion::Complete,
                json!({"hash": hash}),
                json!(args),
                data,
                "segments trimmed to span; collisions ambiguous".to_owned(),
                vec!["route.search".to_owned()],
                vec!["advert does not prove bidirectional link".to_owned()],
                vec![],
                vec![],
            )),
            Err(error) => {
                if Self::is_validation(&error) {
                    return Err(error);
                }
                let __message = error.message;
                Ok(envelope_json(
                    Completion::NotFound,
                    json!({"hash": hash}),
                    json!(args),
                    json!({}),
                    "no evidence".to_owned(),
                    vec![],
                    vec![],
                    vec![__message],
                    vec![],
                ))
            }
        }
    }

    async fn routes(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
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
                    let __message = error.message;
                    Ok(envelope_json(
                        Completion::NotFound,
                        json!({"iata": iata}),
                        json!(args),
                        json!({}),
                        "route unknown".to_owned(),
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
        // Preserve both old composites: region comparison (overview x2) and observer comparison.
        if let (Some(a), Some(b)) = (
            args.get("iataA").and_then(Value::as_str),
            args.get("iataB").and_then(Value::as_str),
        ) {
            let _ = (a, b);
            match Self::call_counted(
                &context,
                self.composite
                    .execute("beacon_compare_regions", Some(args.clone())),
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

    fn check_time_window(args: &Map<String, Value>) -> Result<(), GatewayError> {
        if let (Some(since), Some(until)) = (
            args.get("since").and_then(Value::as_str),
            args.get("until").and_then(Value::as_str),
        ) {
            crate::packet_tools::timestamp(since)
                .map_err(|_| invalid("invalid UTC calendar date"))?;
            crate::packet_tools::timestamp(until)
                .map_err(|_| invalid("invalid UTC calendar date"))?;
            if since > until {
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
        if let Some(hash) = args.get("hash").and_then(Value::as_str) {
            let mut map = Map::new();
            map.insert("hash".to_owned(), json!(hash));
            match Self::call_counted(
                &context,
                self.packet.execute("beacon_get_packet", Some(map)),
            )
            .await
            {
                Ok(data) => Ok(envelope_json(
                    Completion::Complete,
                    json!({"hash": hash}),
                    json!(args),
                    data,
                    "server times vs observer heardAt".to_owned(),
                    vec!["packet.get".to_owned()],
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
                        Completion::NotFound,
                        json!({"hash": hash}),
                        json!(args),
                        json!({}),
                        "packet unknown".to_owned(),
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
            match Self::call_counted(
                &context,
                self.packet.execute("beacon_search_packets", Some(map)),
            )
            .await
            {
                Ok(data) => Ok(envelope_json(
                    Completion::Complete,
                    json!({}),
                    json!(args),
                    data,
                    "prefer opaque pageCursor".to_owned(),
                    vec!["packet.search".to_owned()],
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
        let mut map = Map::new();
        map.insert(
            "limit".to_owned(),
            args.get("limit").cloned().unwrap_or(json!(20)),
        );
        if let Some(channel) = args.get("channel") {
            map.insert("channel".to_owned(), channel.clone());
        }
        match Self::call_counted(
            &context,
            self.packet.execute("beacon_search_messages", Some(map)),
        )
        .await
        {
            Ok(data) => Ok(envelope_json(
                Completion::Complete,
                json!({}),
                json!(args),
                data,
                "channelHash only; collisions exist".to_owned(),
                vec!["message.search".to_owned()],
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
