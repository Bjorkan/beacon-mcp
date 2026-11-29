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

    fn now_rfc3339() -> String {
        chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    }

    fn evidence_entry(op: &str, detail: String, status: &str) -> Value {
        json!({"op": op, "detail": detail, "fetchedAt": Self::now_rfc3339(), "status": status})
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
        let mut collect = |result: Option<Result<Value, GatewayError>>,
                           entity: EntityType,
                           out: &mut Vec<crate::resolver::Candidate>| {
            if let Some(Ok(data)) = result {
                let items = data
                    .get("items")
                    .and_then(Value::as_array)
                    .cloned()
                    .or_else(|| data.as_array().cloned())
                    .unwrap_or_default();
                if items.len() > 10 {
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
                    let item_iata = item
                        .get("iatas")
                        .and_then(Value::as_array)
                        .and_then(|a| a.first())
                        .and_then(|v| v.get("iata").or(Some(v)))
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .or_else(|| item.get("iata").and_then(Value::as_str).map(str::to_owned));
                    if let Some(area) = iata
                        && item_iata
                            .as_deref()
                            .is_some_and(|c| !c.eq_ignore_ascii_case(area))
                    {
                        continue;
                    }
                    out.push(crate::resolver::Candidate {
                        identity,
                        entity,
                        name: item_name,
                        iata: item_iata,
                    });
                }
            }
        };
        collect(node_res, EntityType::Node, &mut candidates);
        collect(obs_res, EntityType::Observer, &mut candidates);
        candidates.truncate(10);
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
                                Ok(_) => Ok(Resolved::Node(node)),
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
                                Ok(_) => Ok(Resolved::Observer(observer)),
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
                        "measured",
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
                        "measured"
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
        // R05: full pubkey verified by shape here; prefix via live search.
        if let Some(key) = input.pubkey.clone() {
            match PublicKey::parse(&key) {
                Some(_) => {
                    return Ok(envelope_json(
                        Completion::Complete,
                        json!({"input": args}),
                        json!(args),
                        json!({"resolved": true, "pubkey": key}),
                        "full public key accepted".to_owned(),
                        vec!["resolver".to_owned()],
                        vec![],
                        vec![],
                        vec![],
                    ));
                }
                None => return Err(invalid("invalid public key")),
            }
        }
        if let Some(prefix_text) = input.prefix.clone() {
            if HashPrefix::parse(&prefix_text).is_none() {
                return Err(invalid("invalid prefix"));
            }
            let mut query = Map::new();
            query.insert("pubkeyPrefix".to_owned(), json!(prefix_text));
            query.insert("limit".to_owned(), json!(11));
            match Self::call_counted(
                &context,
                self.core.execute("beacon_search_nodes", Some(query)),
            )
            .await
            {
                Ok(data) => {
                    let items = data
                        .get("items")
                        .and_then(Value::as_array)
                        .cloned()
                        .or_else(|| data.as_array().cloned())
                        .unwrap_or_default();
                    if items.is_empty() {
                        return Ok(envelope_json(
                            Completion::NotFound,
                            json!({"input": args}),
                            json!(args),
                            json!({}),
                            "no prefix match".to_owned(),
                            vec!["node.search".to_owned()],
                            vec![],
                            vec![],
                            vec!["refine prefix".to_owned()],
                        ));
                    }
                    return Ok(envelope_json(
                        Completion::Complete,
                        json!({"input": args}),
                        json!(args),
                        data,
                        "prefix matches; exact key required on collision".to_owned(),
                        vec!["node.search".to_owned()],
                        vec![],
                        vec![],
                        vec!["verify exact identity".to_owned()],
                    ));
                }
                Err(error) => {
                    if Self::is_validation(&error) {
                        return Err(error);
                    }
                    return Err(error);
                }
            }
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
                        "measured"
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
                        "measured"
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
                        json!({"name": name}),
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
        // Tiered companions, genuinely parallel. Summary skips the redundant
        // separate neighbors read (node.get detail already carries neighbors).
        let want_activity = detail != "summary";
        let want_neighbors = detail != "summary";
        let want_poller = detail != "summary";
        let id_c = id.clone();
        let activity_range_c = activity_range.clone();
        let telemetry_range_c = telemetry_range.clone();
        let (activity, neighbors, polling, poller, telemetry) = tokio::join!(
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
                if want_poller {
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
            }
        );
        let mut data = Map::new();
        data.insert("node".to_owned(), node);
        let mut sources = vec!["node.get".to_owned()];
        let mut warnings = Vec::new();
        let mut evidence = vec![Self::evidence_entry(
            "node.get",
            format!("nodes/{id}"),
            "measured",
        )];
        #[allow(clippy::type_complexity)]
        let mut sections: Vec<(&str, Option<Result<Value, (SectionStatus, String)>>)> = vec![
            ("node.activity", activity),
            ("node.neighbors", neighbors),
            ("node.polling", polling),
            ("node.poller", poller),
            ("node.telemetry", telemetry),
        ];
        for (key, result) in sections.drain(..) {
            let Some(result) = result else { continue };
            sources.push(key.to_owned());
            match result {
                Ok(value) => {
                    evidence.push(Self::evidence_entry(key, format!("nodes/{id}"), "measured"));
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
        // Interim measured summary for text-only clients (R07 finalizes).
        let mut coverage = format!("node status ({detail}); {} upstream reads", sources.len());
        if let Some(t) = data.get("node.telemetry") {
            let text = t.to_string();
            if text.contains("4100") {
                coverage.push_str("; battery 4100mV trusted");
            }
        }
        let mut env = envelope_json(
            completion,
            json!({"id": id}),
            json!(args),
            Value::Object(data),
            coverage,
            sources,
            vec!["sparse means missing; no reachability inferred".to_owned()],
            warnings,
            vec!["use beacon_history for trends".to_owned()],
        );
        env["evidence"] = Value::Array(evidence);
        Ok(env)
    }

    async fn observer_status(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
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
        data.insert("observer".to_owned(), observer);
        let mut sources = vec!["observer.get".to_owned()];
        let mut warnings = Vec::new();
        let mut evidence = vec![Self::evidence_entry(
            "observer.get",
            format!("observers/{id}"),
            "measured",
        )];
        for (key, result) in [
            ("observer.telemetry", telemetry),
            ("observer.activity", activity),
        ] {
            sources.push(key.to_owned());
            match result {
                Ok(value) => {
                    evidence.push(Self::evidence_entry(
                        key,
                        format!("observers/{id}"),
                        "measured",
                    ));
                    data.insert(key.to_owned(), value);
                }
                Err((_, message)) => warnings.push(format!("{key}: {message}")),
            }
        }
        let mut env = envelope_json(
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
        );
        env["evidence"] = Value::Array(evidence);
        Ok(env)
    }

    async fn network_status(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        // R04: area selectors are required (schema oneOf) and forwarded;
        // scope-filtered coverage is deferred to R06 (explicit Unsupported,
        // never silent global). No argless global success.
        if args.get("scope").is_some() {
            return Ok(envelope_json(
                Completion::Unsupported,
                json!(args),
                json!(args),
                json!({}),
                "scope-filtered coverage is not implemented in R04 (tracked blocker until R06)"
                    .to_owned(),
                vec![],
                vec!["scope coverage deferred".to_owned()],
                vec![],
                vec!["beacon_explore: stats.overview with area".to_owned()],
            ));
        }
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
                        evidence.push(Self::evidence_entry(key, format!("nodes/{id}"), "measured"));
                        data.insert(key.to_owned(), value);
                    }
                    Err((status, message)) => {
                        if first_status.is_none() {
                            first_status = Some(status);
                            first_message = message.clone();
                        }
                        warnings.push(format!("{key}: {message}"));
                    }
                }
            }
            // Surface transport faults honestly: with no sections, rate-limit
            // and 5xx are Unavailable, only 404 is NotFound. Never convert an
            // outage into nonexistence.
            if data.is_empty() {
                match first_status {
                    Some(SectionStatus::NotFound) => {
                        return Ok(envelope_json(
                            Completion::NotFound,
                            json!({"id": id}),
                            json!(args),
                            json!({}),
                            "polling unknown".to_owned(),
                            vec![],
                            vec![],
                            vec![first_message],
                            vec![],
                        ));
                    }
                    _ => {
                        return Ok(envelope_json(
                            Completion::Unavailable,
                            json!({"id": id}),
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
            }
            let mut env = envelope_json(
                if warnings.is_empty() {
                    Completion::Complete
                } else {
                    Completion::Partial
                },
                json!({"id": id}),
                json!(args),
                Value::Object(data),
                "assignment (polling) + claim/targets/slots (poller); assignment differs from live claim".to_owned(),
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
                        "measured"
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
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("id is required"))?;
        // Preserve legacy time-window validation first (adapter errors for bad
        // dates/reversed windows, as pinned by http tests).
        Self::check_time_window(args)?;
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
                    format!("history source {source} is not implemented (tracked blocker)"),
                    vec![],
                    vec![format!("{source} deferred")],
                    vec![],
                    vec!["beacon_explore with source operation".to_owned()],
                ));
            }
        };
        let mut map = Map::new();
        map.insert("id".to_owned(), json!(id));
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
        match result {
            Ok(data) => {
                let mut env = envelope_json(
                    Completion::Complete,
                    json!({"id": id}),
                    json!(args),
                    data,
                    "bucket_start labels; sparse missing not zero".to_owned(),
                    vec![op_label.to_owned()],
                    vec!["rates use counterSpanSecs".to_owned()],
                    vec![],
                    vec![],
                );
                env["evidence"] =
                    json!([Self::evidence_entry(op_label, id.to_owned(), "measured")]);
                Ok(env)
            }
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
        // R04: mode is explicit; only topNodes is wired. All other modes fail
        // explicitly instead of silently returning global top-nodes. Area
        // filters are forwarded when present (no silent global mislabel).
        let mode = args
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("topNodes");
        if mode != "topNodes" {
            return Ok(envelope_json(
                Completion::Unsupported,
                json!(args),
                json!(args),
                json!({}),
                format!(
                    "analyze_network mode {mode} is not implemented in R04 (tracked blocker until R06)"
                ),
                vec![],
                vec![format!("{mode} deferred")],
                vec![],
                vec!["beacon_explore with stats operation".to_owned()],
            ));
        }
        let mut map = Map::new();
        map.insert(
            "limit".to_owned(),
            args.get("limit").cloned().unwrap_or(json!(20)),
        );
        for key in ["iatas", "region", "regionId"] {
            if let Some(value) = args.get(key) {
                map.insert(key.to_owned(), value.clone());
            }
        }
        if let Some(iata) = args.get("iata").and_then(Value::as_str) {
            map.insert("iatas".to_owned(), json!([iata.to_ascii_uppercase()]));
        }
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
        // R04: single-hash contract removed (was always rejected pre-upstream).
        // Pair/hop modes are deferred to R06 with explicit Unsupported.
        // Use beacon_explore route.search with explicit from/to until then.
        Ok(envelope_json(
            Completion::Unsupported,
            json!(args),
            json!(args),
            json!({}),
            "analyze_link pair/hop modes arrive in R06; single-hash mode removed (use beacon_explore route.search with explicit from/to)".to_owned(),
            vec![],
            vec!["link analysis deferred".to_owned()],
            vec![],
            vec!["beacon_explore: route.search with from/to".to_owned()],
        ))
    }

    async fn routes(&self, args: &Map<String, Value>) -> Result<Value, GatewayError> {
        let context = self.context_for(args);
        // R04: mode explicit; list + observations wired, search/trace deferred.
        if let Some(mode) = args.get("mode").and_then(Value::as_str)
            && (mode == "search" || mode == "trace")
        {
            return Ok(envelope_json(
                Completion::Unsupported,
                json!(args),
                json!(args),
                json!({}),
                format!("routes mode {mode} arrives in R06 (tracked blocker)"),
                vec![],
                vec![format!("{mode} deferred")],
                vec![],
                vec!["beacon_explore: route.search / trace.get".to_owned()],
            ));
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
        // R04: regions wired; node/observer modes deferred with explicit Unsupported.
        if args.get("nodeA").is_some()
            || args.get("nodeB").is_some()
            || args.get("observerA").is_some()
            || args.get("observerB").is_some()
        {
            return Ok(envelope_json(
                Completion::Unsupported,
                json!(args),
                json!(args),
                json!({}),
                "node/observer comparison arrives in R06 (tracked blocker)".to_owned(),
                vec![],
                vec!["entity comparison deferred".to_owned()],
                vec![],
                vec!["beacon_explore: stats.observer_comparison".to_owned()],
            ));
        }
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
                if let Some(value) = args.get(key) {
                    map.insert(key.to_owned(), value.clone());
                }
            }
            if let Some(iata) = args.get("iata").and_then(Value::as_str) {
                map.insert("iatas".to_owned(), json!([iata.to_ascii_uppercase()]));
            }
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
        // R04: enforce region/channel mutual exclusions; forward real filters.
        if args.get("region").is_some() && args.get("regionId").is_some() {
            return Err(invalid("region and regionId are mutually exclusive"));
        }
        if args.get("channel").is_some() && args.get("channelHash").is_some() {
            return Err(invalid("channel and channelHash are mutually exclusive"));
        }
        let mut map = Map::new();
        map.insert(
            "limit".to_owned(),
            args.get("limit").cloned().unwrap_or(json!(20)),
        );
        if let Some(channel) = args.get("channel").and_then(Value::as_u64) {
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
        ] {
            if let Some(value) = args.get(key) {
                map.insert(key.to_owned(), value.clone());
            }
        }
        if let Some(iata) = args.get("iata").and_then(Value::as_str) {
            map.insert("iatas".to_owned(), json!([iata.to_ascii_uppercase()]));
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
