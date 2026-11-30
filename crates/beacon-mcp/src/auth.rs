//! Optional OAuth resource-server boundary. Token issuance and Beacon account
//! linking belong to a separately deployed authorization server.
use axum::{
    Json, Router,
    body::{Body, BodyDataStream},
    extract::{Request, State},
    http::{
        HeaderMap, HeaderValue, Method, StatusCode,
        header::{
            AUTHORIZATION, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE, HOST, ORIGIN,
            WWW_AUTHENTICATE,
        },
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;
use url::Url;
use uuid::Uuid;

const SCOPE: &str = "beacon:read";
const ATLAS_SCOPE: &str = "beacon:atlas:read";
const ALERTS_SCOPE: &str = "beacon:alerts:read";
const ATLAS_WRITE_SCOPE: &str = "beacon:atlas:write";
const ALERTS_WRITE_SCOPE: &str = "beacon:alerts:write";
const MAX_PERSONAL_RESPONSE: usize = 1024 * 1024;
const METADATA: &str = "/.well-known/oauth-protected-resource";
const MAX_TOKEN: usize = 8192;
const MAX_RESPONSE: usize = 16 * 1024;
const MAX_USERS: usize = 4096;
const GLOBAL_PER_MINUTE: u32 = 600;
const USER_PER_MINUTE: u32 = 120;
// Separate, deliberately small authenticated stream budget. Renewals share
// ordinary introspection rate/concurrency limits; never spawn a per-user task.
const MAX_AUTH_STREAMS: usize = 16;
const MAX_USER_STREAMS: usize = 2;
const STREAM_RECHECK: Duration = Duration::from_secs(30);
const STREAM_LIFETIME: Duration = Duration::from_secs(300);

struct RateWindow {
    since: Instant,
    total: u32,
    users: HashMap<Uuid, u32>,
}

impl RateWindow {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            total: 0,
            users: HashMap::new(),
        }
    }

    fn take(&mut self, user: Option<Uuid>) -> bool {
        if self.since.elapsed() >= Duration::from_secs(60) {
            *self = Self::new();
        }
        if let Some(user) = user {
            if !self.users.contains_key(&user) && self.users.len() >= MAX_USERS {
                return false;
            }
            let count = self.users.entry(user).or_default();
            if *count >= USER_PER_MINUTE {
                return false;
            }
            *count += 1;
        } else {
            if self.total >= GLOBAL_PER_MINUTE {
                return false;
            }
            self.total += 1;
        }
        true
    }
}

// Deliberately no Debug implementation: this contains a client secret.
pub struct Auth {
    resource: String,
    issuer: String,
    host: String,
    introspection: Url,
    personal: Option<Url>,
    personal_write: bool,
    client_id: String,
    client_secret: String,
    allow_all: bool,
    allowed: HashSet<Uuid>,
    http: reqwest::Client,
    permits: Semaphore,
    rates: Mutex<RateWindow>,
    subscriptions: bool,
    streams: Mutex<HashMap<Uuid, usize>>,
    stream_recheck: Duration,
    stream_lifetime: Duration,
    challenge: HeaderValue,
    invalid: HeaderValue,
    insufficient: HeaderValue,
}

#[derive(Deserialize)]
struct Claims {
    active: bool,
    iss: Option<String>,
    sub: Option<String>,
    aud: Option<Audience>,
    scope: Option<String>,
    exp: Option<i64>,
    token_type: Option<String>,
    nbf: Option<i64>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Denial {
    Invalid,
    Scope,
    Forbidden,
    Unavailable,
}

fn https_url(value: &str, name: &str) -> Result<Url, String> {
    let url = Url::parse(value).map_err(|_| format!("invalid {name}"))?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(format!(
            "{name} must be an HTTPS URL without credentials, query or fragment"
        ));
    }
    Ok(url)
}

impl Auth {
    pub fn from_env() -> Result<Option<Arc<Self>>, String> {
        // A non-UTF8 mode is an invalid configuration, not an absent opt-in.
        let mode = match std::env::var("MCP_AUTH_MODE") {
            Ok(value) => Some(value),
            Err(std::env::VarError::NotPresent) => None,
            Err(_) => return Err("invalid MCP_AUTH_MODE".into()),
        };
        let secret = if mode.as_deref() == Some("oauth") {
            let env_secret = std::env::var("MCP_OAUTH_CLIENT_SECRET").ok();
            let file =
                std::env::var_os("MCP_OAUTH_CLIENT_SECRET_FILE").filter(|value| !value.is_empty());
            if let Some(path) = file {
                if env_secret.as_ref().is_some_and(|value| !value.is_empty()) {
                    return Err("set only one MCP OAuth client secret source".into());
                }
                let mut value = String::new();
                std::fs::File::open(path)
                    .and_then(|file| file.take(2051).read_to_string(&mut value))
                    .map_err(|_| "cannot read MCP OAuth client secret file")?;
                Some(value.trim_end_matches(['\r', '\n']).to_owned())
            } else {
                env_secret
            }
        } else {
            None
        };
        let subscriptions = match std::env::var("MCP_OAUTH_SUBSCRIPTIONS_ENABLED") {
            Ok(value) => Some(value),
            Err(std::env::VarError::NotPresent) => None,
            Err(_) => return Err("invalid MCP_OAUTH_SUBSCRIPTIONS_ENABLED".into()),
        };
        let personal = match std::env::var("MCP_OAUTH_PERSONAL_ENABLED") {
            Ok(value) => Some(value),
            Err(std::env::VarError::NotPresent) => None,
            Err(_) => return Err("invalid MCP_OAUTH_PERSONAL_ENABLED".into()),
        };
        let personal_write = match std::env::var("MCP_OAUTH_PERSONAL_WRITE_ENABLED") {
            Ok(value) => Some(value),
            Err(std::env::VarError::NotPresent) => None,
            Err(_) => return Err("invalid MCP_OAUTH_PERSONAL_WRITE_ENABLED".into()),
        };
        Self::parse(|name| match name {
            "MCP_AUTH_MODE" => mode.clone(),
            "MCP_OAUTH_SUBSCRIPTIONS_ENABLED" => subscriptions.clone(),
            "MCP_OAUTH_PERSONAL_ENABLED" => personal.clone(),
            "MCP_OAUTH_PERSONAL_WRITE_ENABLED" => personal_write.clone(),
            "MCP_OAUTH_CLIENT_SECRET" => secret.clone(),
            _ => std::env::var(name).ok(),
        })
    }

    fn parse(mut get: impl FnMut(&str) -> Option<String>) -> Result<Option<Arc<Self>>, String> {
        match get("MCP_AUTH_MODE").as_deref() {
            None | Some("none") => return Ok(None),
            Some("oauth") => {}
            _ => return Err("MCP_AUTH_MODE must be none or oauth".into()),
        }
        let subscriptions = match get("MCP_OAUTH_SUBSCRIPTIONS_ENABLED").as_deref() {
            None | Some("false") => false,
            Some("true") => true,
            _ => return Err("MCP_OAUTH_SUBSCRIPTIONS_ENABLED must be true or false".into()),
        };
        let personal_enabled = match get("MCP_OAUTH_PERSONAL_ENABLED").as_deref() {
            None | Some("false") => false,
            Some("true") => true,
            _ => return Err("MCP_OAUTH_PERSONAL_ENABLED must be true or false".into()),
        };
        let personal_write = match get("MCP_OAUTH_PERSONAL_WRITE_ENABLED").as_deref() {
            None | Some("false") => false,
            Some("true") if personal_enabled => true,
            _ => return Err("personal writes require explicit personal access opt-in".into()),
        };
        let mut required = |name: &str| {
            get(name)
                .filter(|value| !value.is_empty() && value.len() <= 2048)
                .ok_or_else(|| format!("{name} is required in OAuth mode (max 2048 bytes)"))
        };
        let public = https_url(&required("MCP_PUBLIC_URL")?, "MCP_PUBLIC_URL")?;
        if public.path() != "/" {
            return Err("MCP_PUBLIC_URL must identify the dedicated MCP origin".into());
        }
        let resource = public.origin().ascii_serialization();
        let host = match public.port() {
            Some(port) => format!("{}:{port}", public.host_str().unwrap_or_default()),
            None => public.host_str().unwrap_or_default().to_owned(),
        };
        let issuer = required("MCP_OAUTH_ISSUER")?;
        let issuer_url = https_url(&issuer, "MCP_OAUTH_ISSUER")?;
        let personal = if personal_enabled {
            if issuer_url.path() != "/mcp-auth" || issuer_url.as_str() != issuer {
                return Err("personal access requires the Beacon broker issuer /mcp-auth".into());
            }
            Some(https_url(
                &format!("{issuer}/delegated"),
                "delegated broker URL",
            )?)
        } else {
            None
        };
        let introspection = https_url(
            &required("MCP_OAUTH_INTROSPECTION_URL")?,
            "MCP_OAUTH_INTROSPECTION_URL",
        )?;
        let client_id = required("MCP_OAUTH_CLIENT_ID")?;
        let client_secret = required("MCP_OAUTH_CLIENT_SECRET")?;
        let allow_all = match get("MCP_AUTH_ALLOW_ALL_USERS").as_deref() {
            None | Some("false") => false,
            Some("true") => true,
            _ => return Err("MCP_AUTH_ALLOW_ALL_USERS must be true or false".into()),
        };
        let users = get("MCP_AUTH_ALLOWED_USERS").unwrap_or_default();
        let allowed = users
            .split(',')
            .filter(|value| !value.trim().is_empty())
            .map(|value| {
                Uuid::parse_str(value.trim())
                    .map_err(|_| "MCP_AUTH_ALLOWED_USERS must contain UUIDs".to_owned())
            })
            .collect::<Result<HashSet<_>, _>>()?;
        if allow_all == !allowed.is_empty() {
            return Err(
                "OAuth mode requires either an explicit user allowlist or allow-all, not both"
                    .into(),
            );
        }
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| "cannot initialize OAuth introspection client")?;
        let requested_scope = if personal_write {
            format!("{SCOPE} {ATLAS_SCOPE} {ALERTS_SCOPE} {ATLAS_WRITE_SCOPE} {ALERTS_WRITE_SCOPE}")
        } else if personal.is_some() {
            format!("{SCOPE} {ATLAS_SCOPE} {ALERTS_SCOPE}")
        } else {
            SCOPE.to_owned()
        };
        let challenge = |error: &str| {
            HeaderValue::from_str(&format!(
                "Bearer {error}resource_metadata=\"{resource}{METADATA}\", scope=\"{requested_scope}\""
            ))
            .map_err(|_| "invalid OAuth challenge")
        };
        let missing = challenge("")?;
        let invalid = challenge("error=\"invalid_token\", ")?;
        let insufficient = challenge("error=\"insufficient_scope\", ")?;
        Ok(Some(Arc::new(Self {
            resource,
            issuer,
            host,
            introspection,
            personal,
            personal_write,
            client_id,
            client_secret,
            allow_all,
            allowed,
            http,
            permits: Semaphore::new(32),
            rates: Mutex::new(RateWindow::new()),
            subscriptions,
            streams: Mutex::new(HashMap::new()),
            stream_recheck: STREAM_RECHECK,
            stream_lifetime: STREAM_LIFETIME,
            challenge: missing,
            invalid,
            insufficient,
        })))
    }

    fn check(&self, claims: Claims, now: i64) -> Result<Uuid, Denial> {
        let audience = match claims.aud {
            Some(Audience::One(aud)) => aud == self.resource,
            Some(Audience::Many(aud)) => aud.len() == 1 && aud[0] == self.resource,
            None => false,
        };
        if !claims.active
            || claims.iss.as_deref() != Some(self.issuer.as_str())
            || !audience
            || !claims
                .token_type
                .as_deref()
                .is_some_and(|kind| kind.eq_ignore_ascii_case("Bearer"))
            || !claims.exp.is_some_and(|exp| exp > now)
            || claims.nbf.is_some_and(|nbf| nbf > now)
        {
            return Err(Denial::Invalid);
        }
        let user = claims
            .sub
            .as_deref()
            .and_then(|sub| Uuid::parse_str(sub).ok())
            .ok_or(Denial::Invalid)?;
        if !claims
            .scope
            .as_deref()
            .is_some_and(|scope| scope.split_ascii_whitespace().any(|s| s == SCOPE))
        {
            return Err(Denial::Scope);
        }
        if !self.allow_all && !self.allowed.contains(&user) {
            return Err(Denial::Forbidden);
        }
        Ok(user)
    }

    async fn introspect(&self, token: &str) -> Result<Claims, Denial> {
        let _permit = self
            .permits
            .try_acquire()
            .map_err(|_| Denial::Unavailable)?;
        // RFC 6749 client_secret_basic encodes each credential before Basic auth.
        let encode = |value: &str| {
            url::form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>()
        };
        let body = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("token", token)
            .append_pair("token_type_hint", "access_token")
            .finish();
        let response = self
            .http
            .post(self.introspection.clone())
            .basic_auth(encode(&self.client_id), Some(encode(&self.client_secret)))
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Accept", "application/json")
            .body(body)
            .send()
            .await
            .map_err(|_| Denial::Unavailable)?;
        if response.status() != StatusCode::OK {
            return Err(Denial::Unavailable);
        }
        let mut stream = response.bytes_stream();
        let mut body = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| Denial::Unavailable)?;
            if body.len().saturating_add(chunk.len()) > MAX_RESPONSE {
                return Err(Denial::Unavailable);
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice::<Claims>(&body).map_err(|_| Denial::Unavailable)
    }

    async fn verify(&self, token: &str) -> Result<(Uuid, i64, String), Denial> {
        let claims = self.introspect(token).await?;
        let expires = claims.exp.ok_or(Denial::Invalid)?;
        let scopes = claims.scope.clone().unwrap_or_default();
        let user = self.check(claims, chrono::Utc::now().timestamp())?;
        Ok((user, expires, scopes))
    }

    pub fn subscriptions_enabled(&self) -> bool {
        self.subscriptions
    }

    fn reserve_stream(self: &Arc<Self>, user: Uuid) -> Option<StreamPermit> {
        let mut streams = self.streams.lock().ok()?;
        if streams.values().sum::<usize>() >= MAX_AUTH_STREAMS
            || streams.get(&user).copied().unwrap_or_default() >= MAX_USER_STREAMS
        {
            return None;
        }
        *streams.entry(user).or_default() += 1;
        Some(StreamPermit {
            auth: self.clone(),
            user,
        })
    }

    pub async fn ready(&self) -> StatusCode {
        // A synthetic invalid token checks the configured introspection URL,
        // credentials and response contract without creating a Beacon session.
        // This is not a real-user /me check or a liveness probe.
        match self.introspect("beacon-mcp-readiness-probe-invalid").await {
            Ok(claims) if !claims.active => StatusCode::OK,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    fn admit(&self, user: Option<Uuid>) -> bool {
        self.rates.lock().is_ok_and(|mut rates| rates.take(user))
    }

    fn rate_limited(&self) -> Response {
        let mut response = self.response(StatusCode::TOO_MANY_REQUESTS, None);
        response
            .headers_mut()
            .insert("retry-after", HeaderValue::from_static("60"));
        response
    }

    fn metadata(&self) -> Value {
        json!({
            "resource": self.resource,
            "authorization_servers": [self.issuer],
            "scopes_supported": if self.personal_write {
                vec![SCOPE, ATLAS_SCOPE, ALERTS_SCOPE, ATLAS_WRITE_SCOPE, ALERTS_WRITE_SCOPE]
            } else if self.personal.is_some() {
                vec![SCOPE, ATLAS_SCOPE, ALERTS_SCOPE]
            } else { vec![SCOPE] },
            "bearer_methods_supported": ["header"],
        })
    }

    fn response(&self, status: StatusCode, challenge: Option<&HeaderValue>) -> Response {
        let mut response = status.into_response();
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if let Some(challenge) = challenge {
            response
                .headers_mut()
                .insert(WWW_AUTHENTICATE, challenge.clone());
        }
        response
    }
}

// The permit lives with the HTTP response body, not the SDK handler or a
// detached renewal task. Dropping the body frees the slot and token.
struct StreamPermit {
    auth: Arc<Auth>,
    user: Uuid,
}

impl Drop for StreamPermit {
    fn drop(&mut self) {
        if let Ok(mut streams) = self.auth.streams.lock()
            && let Some(count) = streams.get_mut(&self.user)
        {
            *count -= 1;
            if *count == 0 {
                streams.remove(&self.user);
            }
        }
    }
}

struct StreamLease {
    permit: StreamPermit,
    token: String,
    body: BodyDataStream,
    pending: Option<Result<bytes::Bytes, axum::Error>>,
    expires: i64,
    deadline: tokio::time::Instant,
    recheck: tokio::time::Instant,
}

impl StreamLease {
    fn new(
        permit: StreamPermit,
        token: String,
        expires: i64,
        checked_at: tokio::time::Instant,
        body: Body,
    ) -> Self {
        let now = tokio::time::Instant::now();
        let auth = &permit.auth;
        let lifetime = Duration::from_secs(
            expires
                .saturating_sub(chrono::Utc::now().timestamp())
                .max(0) as u64,
        )
        .min(auth.stream_lifetime);
        // SDK response preparation must not grant an extra authorization window.
        let deadline = (now + lifetime).min(checked_at + auth.stream_lifetime);
        let recheck = checked_at + auth.stream_recheck;
        Self {
            permit,
            token,
            body: body.into_data_stream(),
            pending: None,
            expires,
            deadline,
            recheck,
        }
    }

    async fn next(mut self) -> Option<(Result<bytes::Bytes, axum::Error>, Self)> {
        loop {
            let now = tokio::time::Instant::now();
            if now >= self.deadline || chrono::Utc::now().timestamp() >= self.expires {
                return None;
            }
            if now >= self.recheck {
                let checked_at = now;
                let auth = &self.permit.auth;
                // Fail closed on rate exhaustion, upstream failure, expiration,
                // revoked scope or a changed identity. Do not retry.
                if !auth.admit(None) || !auth.admit(Some(self.permit.user)) {
                    return None;
                }
                let (user, expires, _) =
                    tokio::time::timeout_at(self.deadline, auth.verify(&self.token))
                        .await
                        .ok()?
                        .ok()?;
                if user != self.permit.user {
                    return None;
                }
                self.expires = self.expires.min(expires);
                let now = tokio::time::Instant::now();
                let remaining = Duration::from_secs(
                    self.expires
                        .saturating_sub(chrono::Utc::now().timestamp())
                        .max(0) as u64,
                );
                self.deadline = self.deadline.min(now + remaining.min(auth.stream_lifetime));
                // Schedule from the start of introspection, not its completion.
                self.recheck = checked_at + auth.stream_recheck;
                continue;
            }
            if let Some(item) = self.pending.take() {
                return Some((item, self));
            }
            // Timers are preferred over queued data when simultaneously ready.
            // Backpressure cannot bypass a recheck on the next body poll.
            tokio::select! {
                biased;
                _ = tokio::time::sleep_until(self.deadline) => return None,
                _ = tokio::time::sleep_until(self.recheck) => continue,
                item = self.body.next() => {
                    // Re-enter the authorization checks before forwarding even
                    // if a timer became due while the inner body was polled.
                    self.pending = Some(item?);
                }
            }
        }
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let mut values = headers.get_all(AUTHORIZATION).iter();
    let value = values.next()?.to_str().ok()?;
    if values.next().is_some() {
        return None;
    }
    let (scheme, token) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("Bearer") || token.is_empty() || token.len() > MAX_TOKEN {
        return None;
    }
    let token = token.trim_start_matches(' ');
    let core = token.trim_end_matches('=');
    if core.is_empty()
        || !core.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'+' | b'/')
        })
    {
        return None;
    }
    Some(token)
}

async fn require_auth(State(auth): State<Arc<Auth>>, mut request: Request, next: Next) -> Response {
    // Do not trust forwarded headers; the TLS proxy must preserve the public Host.
    let mut hosts = request.headers().get_all(HOST).iter();
    let host = hosts.next().and_then(|value| value.to_str().ok());
    let authority = request.uri().authority().map(|value| value.as_str());
    if hosts.next().is_some()
        || !host
            .or(authority)
            .is_some_and(|h| h.eq_ignore_ascii_case(&auth.host))
        || authority.is_some_and(|h| !h.eq_ignore_ascii_case(&auth.host))
    {
        return auth.response(StatusCode::FORBIDDEN, None);
    }
    let mut origins = request.headers().get_all(ORIGIN).iter();
    if origins
        .next()
        .is_some_and(|origin| origin.as_bytes() != auth.resource.as_bytes())
        || origins.next().is_some()
    {
        return auth.response(StatusCode::FORBIDDEN, None);
    }
    let Some(token) = bearer(request.headers()) else {
        return auth.response(StatusCode::UNAUTHORIZED, Some(&auth.challenge));
    };
    if !auth.admit(None) {
        return auth.rate_limited();
    }
    let checked_at = tokio::time::Instant::now();
    match auth.verify(token).await {
        Ok((user, expires, scopes)) => {
            if !auth.admit(Some(user)) {
                return auth.rate_limited();
            }
            // Standalone GET streams remain unsupported. Modern listen is a
            // POST SSE response. Keep credentials out of rmcp and upstream GETs.
            if request.method() == Method::GET {
                return auth.response(StatusCode::METHOD_NOT_ALLOWED, None);
            }
            let stream_token = auth.subscriptions.then(|| token.to_owned());
            // Personal context is request-local and never serialized; its Debug
            // representation omits credentials. Only the dedicated tool handler
            // consumes it, never public REST or subscription code.
            if auth.personal.is_some() {
                let personal = PersonalContext {
                    auth: auth.clone(),
                    token: token.to_owned(),
                    scopes,
                };
                request.extensions_mut().insert(personal);
            }
            request.headers_mut().remove(AUTHORIZATION);
            request.extensions_mut().insert(user);
            let mut response = next.run(request).await;
            if let Some(token) = stream_token
                && response
                    .headers()
                    .get(CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| {
                        v.split(';').next().is_some_and(|kind| {
                            kind.trim().eq_ignore_ascii_case("text/event-stream")
                        })
                    })
            {
                let Some(permit) = auth.reserve_stream(user) else {
                    return auth.rate_limited();
                };
                let (mut parts, body) = response.into_parts();
                parts.headers.remove(CONTENT_LENGTH);
                // Advisory for nginx; operators must also disable proxy buffering.
                parts
                    .headers
                    .insert("x-accel-buffering", HeaderValue::from_static("no"));
                let lease = StreamLease::new(permit, token, expires, checked_at, body);
                response = Response::from_parts(
                    parts,
                    Body::from_stream(futures_util::stream::unfold(lease, StreamLease::next)),
                );
            }
            response
                .headers_mut()
                .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Err(Denial::Invalid) => auth.response(StatusCode::UNAUTHORIZED, Some(&auth.invalid)),
        Err(Denial::Scope) => auth.response(StatusCode::FORBIDDEN, Some(&auth.insufficient)),
        Err(Denial::Forbidden) => auth.response(StatusCode::FORBIDDEN, None),
        Err(Denial::Unavailable) => auth.response(StatusCode::SERVICE_UNAVAILABLE, None),
    }
}

// Personal tools are independently scope-gated at discovery and invocation.
// The broker verifies the access token and grant again before any account read.
#[derive(Clone)]
pub(crate) struct PersonalContext {
    auth: Arc<Auth>,
    token: String,
    scopes: String,
}

impl std::fmt::Debug for PersonalContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PersonalContext([redacted])")
    }
}

impl PersonalContext {
    pub(crate) fn from_request(
        context: &rmcp::service::RequestContext<rmcp::service::RoleServer>,
    ) -> Option<&Self> {
        context
            .extensions
            .get::<axum::http::request::Parts>()?
            .extensions
            .get::<Self>()
    }

    pub(crate) fn allows(&self, operation: &str) -> bool {
        let has = |scope| {
            self.scopes
                .split_ascii_whitespace()
                .any(|value| value == scope)
        };
        match operation {
            "atlas" => has(ATLAS_SCOPE),
            "alerts" => has(ALERTS_SCOPE),
            "atlas_replace" => {
                self.auth.personal_write && has(ATLAS_SCOPE) && has(ATLAS_WRITE_SCOPE)
            }
            "alert_upsert" | "alert_delete" | "alert_channels" => {
                self.auth.personal_write && has(ALERTS_SCOPE) && has(ALERTS_WRITE_SCOPE)
            }
            _ => false,
        }
    }

    pub(crate) async fn read(&self, operation: &str) -> Result<Value, &'static str> {
        self.execute(operation, None).await
    }

    pub(crate) async fn execute(
        &self,
        operation: &str,
        arguments: Option<Value>,
    ) -> Result<Value, &'static str> {
        let writing = arguments.is_some();
        let unavailable = if writing {
            "WRITE_OUTCOME_UNKNOWN"
        } else {
            "UNAVAILABLE"
        };
        if !self.allows(operation) {
            return Err("INSUFFICIENT_SCOPE");
        }
        let url = self.auth.personal.clone().ok_or("UNAVAILABLE")?;
        let _permit = self.auth.permits.try_acquire().map_err(|_| "UNAVAILABLE")?;
        let mut body = json!({"operation": operation, "token": self.token});
        if let Some(arguments) = arguments {
            body["arguments"] = arguments;
        }
        let response = self
            .auth
            .http
            .post(url)
            .timeout(Duration::from_secs(if operation == "atlas_replace" {
                20
            } else {
                12
            }))
            .basic_auth(&self.auth.client_id, Some(&self.auth.client_secret))
            .json(&body)
            .send()
            .await
            .map_err(|_| unavailable)?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::UNAUTHORIZED => return Err("INVALID_TOKEN"),
            StatusCode::FORBIDDEN => return Err("INSUFFICIENT_SCOPE"),
            StatusCode::NOT_FOUND => return Err("UNSUPPORTED"),
            StatusCode::CONFLICT if writing => return Err("CONFLICT"),
            StatusCode::PRECONDITION_FAILED if operation == "atlas_replace" => {
                return Err("ATLAS_REMOVAL_MISMATCH");
            }
            StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY if writing => {
                return Err("INVALID_ARGUMENT");
            }
            StatusCode::TOO_MANY_REQUESTS if writing => return Err("RESOURCE_EXHAUSTED"),
            _ => return Err(unavailable),
        }
        let mut stream = response.bytes_stream();
        let mut body = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| unavailable)?;
            if body.len().saturating_add(chunk.len()) > MAX_PERSONAL_RESPONSE {
                return Err(if writing {
                    unavailable
                } else {
                    "RESPONSE_TOO_LARGE"
                });
            }
            body.extend_from_slice(&chunk);
        }
        let value: Value = serde_json::from_slice(&body).map_err(|_| unavailable)?;
        value
            .get("data")
            .filter(|data| data.is_object())
            .cloned()
            .ok_or(unavailable)
    }
}

// Layer only the existing MCP fallback, not public health/discovery routes.
pub fn protect(router: Router, auth: Arc<Auth>) -> Router {
    let metadata = auth.clone();
    router
        .layer(middleware::from_fn_with_state(auth, require_auth))
        .route(
            METADATA,
            get(move || {
                let metadata = metadata.clone();
                async move { Json(metadata.metadata()) }
            }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, routing::post};
    use std::collections::HashMap;

    const USER: &str = "123e4567-e89b-42d3-a456-426614174000";

    fn config() -> HashMap<&'static str, &'static str> {
        HashMap::from([
            ("MCP_AUTH_MODE", "oauth"),
            ("MCP_PUBLIC_URL", "https://mcp.example.org"),
            ("MCP_OAUTH_ISSUER", "https://auth.example.org"),
            (
                "MCP_OAUTH_INTROSPECTION_URL",
                "https://auth.example.org/introspect",
            ),
            ("MCP_OAUTH_CLIENT_ID", "gateway"),
            ("MCP_OAUTH_CLIENT_SECRET", "test-secret"),
            ("MCP_AUTH_ALLOWED_USERS", USER),
        ])
    }

    fn parse(values: &HashMap<&str, &str>) -> Result<Option<Arc<Auth>>, String> {
        Auth::parse(|name| values.get(name).map(|value| (*value).to_owned()))
    }

    #[test]
    fn disabled_by_default_and_enabled_fail_closed() {
        assert!(parse(&HashMap::new()).unwrap().is_none());
        let mut values = config();
        assert!(parse(&values).unwrap().is_some());
        values.remove("MCP_AUTH_ALLOWED_USERS");
        assert!(parse(&values).is_err());
        values.insert("MCP_AUTH_ALLOW_ALL_USERS", "true");
        assert!(parse(&values).unwrap().is_some());
        values.insert(
            "MCP_OAUTH_INTROSPECTION_URL",
            "http://auth.example.org/introspect",
        );
        assert!(parse(&values).is_err());
    }

    fn active() -> Value {
        json!({
            "active": true,
            "iss": "https://auth.example.org",
            "aud": "https://mcp.example.org",
            "sub": USER,
            "scope": SCOPE,
            "token_type": "Bearer",
            "exp": chrono::Utc::now().timestamp() + 600,
        })
    }

    #[test]
    fn subscription_opt_in_and_per_user_global_quota() {
        let mut values = config();
        assert!(!parse(&values).unwrap().unwrap().subscriptions_enabled());
        values.insert("MCP_OAUTH_SUBSCRIPTIONS_ENABLED", "yes");
        assert!(parse(&values).is_err());
        values.insert("MCP_OAUTH_SUBSCRIPTIONS_ENABLED", "true");
        let auth = parse(&values).unwrap().unwrap();
        assert!(auth.subscriptions_enabled());
        let user = Uuid::parse_str(USER).unwrap();
        let first = auth.reserve_stream(user).unwrap();
        let second = auth.reserve_stream(user).unwrap();
        assert!(auth.reserve_stream(user).is_none());
        drop(first);
        let replacement = auth.reserve_stream(user).unwrap();
        drop(second);
        drop(replacement);
        assert!(auth.streams.lock().unwrap().is_empty());
        let permits: Vec<_> = (0..MAX_AUTH_STREAMS)
            .map(|n| auth.reserve_stream(Uuid::from_u128(n as u128 + 1)).unwrap())
            .collect();
        assert!(auth.reserve_stream(user).is_none());
        drop(permits);
        assert!(auth.streams.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn stream_deadlines_include_response_preparation_and_release_permits() {
        let mut auth = parse(&config()).unwrap().unwrap();
        let settings = Arc::get_mut(&mut auth).unwrap();
        settings.stream_lifetime = Duration::from_millis(50);
        settings.stream_recheck = Duration::from_secs(60);
        let user = Uuid::parse_str(USER).unwrap();
        let expires = chrono::Utc::now().timestamp() + 60;
        let checked_at = tokio::time::Instant::now();
        let expired = StreamLease::new(
            auth.reserve_stream(user).unwrap(),
            "valid".into(),
            expires,
            checked_at - Duration::from_secs(1),
            Body::from("must not be forwarded"),
        );
        assert!(expired.next().await.is_none());
        let expired_token = StreamLease::new(
            auth.reserve_stream(user).unwrap(),
            "valid".into(),
            chrono::Utc::now().timestamp(),
            tokio::time::Instant::now(),
            Body::from("must not be forwarded"),
        );
        assert!(expired_token.next().await.is_none());
        let idle = StreamLease::new(
            auth.reserve_stream(user).unwrap(),
            "valid".into(),
            expires,
            tokio::time::Instant::now(),
            Body::from_stream(futures_util::stream::pending::<
                Result<bytes::Bytes, axum::Error>,
            >()),
        );
        assert!(
            tokio::time::timeout(Duration::from_secs(2), idle.next())
                .await
                .unwrap()
                .is_none()
        );
        assert!(auth.streams.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn authenticated_listen_rechecks_and_closes_on_denial() {
        use crate::subscriptions::Live;
        use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
        use tokio_util::sync::CancellationToken;

        // Test the actual MCP HTTP router and SSE body, not a surrogate stream.
        // 0=active, 1=revoked, 2=issuer unavailable, 3=changed subject,
        // 4=missing scope. The credential never enters the upstream bridge.
        let mode = Arc::new(AtomicU8::new(0));
        let checks = Arc::new(AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mock = tokio::spawn({
            let mode = mode.clone();
            let checks = checks.clone();
            async move {
                axum::serve(
                    listener,
                    Router::new().route(
                        "/",
                        post(move |body: String| {
                            let mode = mode.clone();
                            let checks = checks.clone();
                            async move {
                                if !body.contains("token=valid&") {
                                    return Json(json!({"active": false})).into_response();
                                }
                                checks.fetch_add(1, Ordering::SeqCst);
                                let mut claims = active();
                                match mode.load(Ordering::SeqCst) {
                                    1 => return Json(json!({"active": false})).into_response(),
                                    2 => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
                                    3 => {
                                        claims["sub"] =
                                            json!("123e4567-e89b-42d3-a456-426614174001")
                                    }
                                    4 => claims["scope"] = json!("other"),
                                    5 => claims["exp"] = json!(chrono::Utc::now().timestamp()),
                                    6 => claims["aud"] = json!("https://other.example.org"),
                                    _ => {}
                                }
                                Json(claims).into_response()
                            }
                        }),
                    ),
                )
                .await
                .unwrap();
            }
        });
        let mut values = config();
        values.insert("MCP_OAUTH_SUBSCRIPTIONS_ENABLED", "true");
        // Both identities are individually authorized; switching identity on
        // an existing stream must nevertheless end that stream.
        values.remove("MCP_AUTH_ALLOWED_USERS");
        values.insert("MCP_AUTH_ALLOW_ALL_USERS", "true");
        let mut auth = parse(&values).unwrap().unwrap();
        let config = Arc::get_mut(&mut auth).unwrap();
        config.introspection = format!("http://{addr}/").parse().unwrap();
        config.stream_recheck = Duration::from_millis(100);
        config.stream_lifetime = Duration::from_secs(10);
        let shutdown = CancellationToken::new();
        let live = Live::new(4, Duration::ZERO, shutdown.clone());
        let client = beacon_api::client::BeaconClient::new(
            "http://127.0.0.1:9/".parse().unwrap(),
            Duration::from_secs(1),
            Duration::from_secs(1),
        )
        .unwrap();
        let app = crate::server::router_with_auth(
            shutdown.clone(),
            client,
            Some(live.clone()),
            Some(auth.clone()),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let root = format!("http://{}/", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let http = reqwest::Client::new();
        let listen = |token: Option<&str>| {
            let request = http.post(&root)
            .header(HOST, "mcp.example.org")
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2026-07-28")
            .header("Mcp-Method", "subscriptions/listen")
            .json(&json!({"jsonrpc":"2.0","id":1,"method":"subscriptions/listen","params":{
                "notifications":{"resourceSubscriptions":[format!("beacon://nodes/{USER}")]},
                "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28",
                "io.modelcontextprotocol/clientInfo":{"name":"oauth-test","version":"1"},
                "io.modelcontextprotocol/clientCapabilities":{}}
            }}));
            match token {
                Some(token) => request.bearer_auth(token),
                None => request,
            }
        };
        assert_eq!(listen(None).send().await.unwrap().status(), 401);
        assert_eq!(listen(Some("invalid")).send().await.unwrap().status(), 401);
        assert!(auth.streams.lock().unwrap().is_empty());
        for denial in [1, 2, 3, 4, 5, 6] {
            mode.store(0, Ordering::SeqCst);
            let response = listen(Some("valid")).send().await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
            assert_eq!(response.headers()["x-accel-buffering"], "no");
            let mut stream = response.bytes_stream();
            let mut text = String::new();
            tokio::time::timeout(Duration::from_secs(2), async {
                while !text.contains("acknowledged") {
                    let bytes = stream.next().await.unwrap().unwrap();
                    text.push_str(std::str::from_utf8(&bytes).unwrap());
                }
            })
            .await
            .unwrap();
            live.received("nodeUpdate", &json!({"nodeId": USER}));
            tokio::time::timeout(Duration::from_secs(2), async {
                while !text.contains("notifications/resources/updated") {
                    let bytes = stream.next().await.unwrap().unwrap();
                    text.push_str(std::str::from_utf8(&bytes).unwrap());
                }
            })
            .await
            .unwrap();
            let before = checks.load(Ordering::SeqCst);
            mode.store(denial, Ordering::SeqCst);
            tokio::time::timeout(Duration::from_secs(2), async {
                while stream.next().await.is_some() {}
            })
            .await
            .expect("denied stream must close");
            assert!(checks.load(Ordering::SeqCst) > before);
            drop(stream);
            tokio::time::timeout(Duration::from_secs(2), async {
                while live.permits.available_permits() != 4
                    || !auth.streams.lock().unwrap().is_empty()
                {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
        }
        // A valid caller cannot occupy more than two streams. Ordinary JSON
        // requests still work at the stream quota; disconnect frees capacity.
        mode.store(0, Ordering::SeqCst);
        let first = listen(Some("valid")).send().await.unwrap();
        let second = listen(Some("valid")).send().await.unwrap();
        assert_eq!(first.status(), 200);
        assert_eq!(second.status(), 200);
        let overflow = listen(Some("valid")).send().await.unwrap();
        assert_eq!(overflow.status(), 429);
        assert_eq!(overflow.headers()["retry-after"], "60");
        let listed = http
            .post(&root)
            .header(HOST, "mcp.example.org")
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2024-11-05")
            .bearer_auth("valid")
            .json(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}))
            .send()
            .await
            .unwrap();
        assert_eq!(listed.status(), 200);
        let payload: Value = listed.json().await.unwrap();
        assert_eq!(payload["result"]["tools"].as_array().unwrap().len(), 14);
        drop(first);
        drop(second);
        tokio::time::timeout(Duration::from_secs(3), async {
            while live.permits.available_permits() != 4 || !auth.streams.lock().unwrap().is_empty()
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let reconnected = listen(Some("valid")).send().await.unwrap();
        assert_eq!(reconnected.status(), 200);
        drop(reconnected);
        shutdown.cancel();
        task.abort();
        mock.abort();
    }

    #[test]
    fn validates_issuer_audience_expiry_scope_and_user() {
        let auth = parse(&config()).unwrap().unwrap();
        let now = chrono::Utc::now().timestamp();
        let check = |value: Value| auth.check(serde_json::from_value(value).unwrap(), now);
        assert!(check(active()).is_ok());
        for (key, value, expected) in [
            ("active", json!(false), Denial::Invalid),
            ("iss", json!("https://other.example.org"), Denial::Invalid),
            ("aud", json!("https://other.example.org"), Denial::Invalid),
            ("exp", json!(now), Denial::Invalid),
            ("nbf", json!(now + 60), Denial::Invalid),
            ("scope", json!("beacon:read-other"), Denial::Scope),
            ("token_type", json!(null), Denial::Invalid),
            (
                "aud",
                json!(["https://mcp.example.org", "https://other.example.org"]),
                Denial::Invalid,
            ),
            ("sub", json!("not-a-uuid"), Denial::Invalid),
            (
                "sub",
                json!("123e4567-e89b-42d3-a456-426614174001"),
                Denial::Forbidden,
            ),
        ] {
            let mut claims = active();
            claims[key] = value;
            assert_eq!(check(claims), Err(expected), "{key}");
        }
    }

    #[test]
    fn rate_windows_bound_global_and_user_requests() {
        let mut window = RateWindow::new();
        let user = Uuid::parse_str(USER).unwrap();
        for _ in 0..USER_PER_MINUTE {
            assert!(window.take(Some(user)));
        }
        assert!(!window.take(Some(user)));
        for _ in 0..GLOBAL_PER_MINUTE {
            assert!(window.take(None));
        }
        assert!(!window.take(None));
        window.since -= Duration::from_secs(60);
        assert!(window.take(None));
        assert!(window.take(Some(user)));
    }

    #[tokio::test]
    async fn personal_tools_are_request_scoped_on_real_mcp_router() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let reads = Arc::new(AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let upstream_reads = reads.clone();
        let mock = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new()
                    .route(
                        "/introspect",
                        post(|body: String| async move {
                            let mut claims = active();
                            claims["iss"] = json!("https://auth.example.org/mcp-auth");
                            claims["scope"] = if body.contains("token=atlas&") {
                                json!("beacon:read beacon:atlas:read")
                            } else if body.contains("token=alerts&") {
                                json!("beacon:read beacon:alerts:read")
                            } else if body.contains("token=writer&") {
                                json!("beacon:read beacon:atlas:read beacon:atlas:write")
                            } else {
                                json!("beacon:read")
                            };
                            Json(claims)
                        }),
                    )
                    .route(
                        "/delegated",
                        post(move |headers: HeaderMap, Json(body): Json<Value>| {
                            let reads = upstream_reads.clone();
                            async move {
                                assert!(headers.get(AUTHORIZATION).is_some());
                                reads.fetch_add(1, Ordering::SeqCst);
                                match (body["token"].as_str(), body["operation"].as_str()) {
                                    (Some("atlas"), Some("atlas")) => {
                                        Json(json!({"data":{"revision":7,"pins":[]}}))
                                    }
                                    (Some("alerts"), Some("alerts")) => {
                                        Json(json!({"data":{"targets":[]}}))
                                    }
                                    (Some("writer"), Some("atlas_replace")) => {
                                        assert_eq!(body["arguments"]["confirm"], true);
                                        assert_eq!(body["arguments"]["baseRevision"], 7);
                                        Json(json!({"data":{"applied":true}}))
                                    }
                                    _ => panic!("unexpected delegated operation"),
                                }
                            }
                        }),
                    ),
            )
            .await
            .unwrap();
        });
        let mut values = config();
        values.insert("MCP_OAUTH_ISSUER", "https://auth.example.org/mcp-auth");
        values.insert("MCP_OAUTH_PERSONAL_ENABLED", "true");
        values.insert("MCP_OAUTH_PERSONAL_WRITE_ENABLED", "true");
        let mut auth = parse(&values).unwrap().unwrap();
        let settings = Arc::get_mut(&mut auth).unwrap();
        settings.introspection = format!("http://{addr}/introspect").parse().unwrap();
        settings.personal = Some(format!("http://{addr}/delegated").parse().unwrap());
        assert_eq!(
            auth.metadata()["scopes_supported"],
            json!([
                SCOPE,
                ATLAS_SCOPE,
                ALERTS_SCOPE,
                ATLAS_WRITE_SCOPE,
                ALERTS_WRITE_SCOPE
            ])
        );
        let shutdown = tokio_util::sync::CancellationToken::new();
        let client = beacon_api::client::BeaconClient::new(
            "http://127.0.0.1:9/".parse().unwrap(),
            Duration::from_secs(1),
            Duration::from_secs(1),
        )
        .unwrap();
        let app = crate::server::router_with_auth(shutdown.clone(), client, None, Some(auth));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let root = format!("http://{}/", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let http = reqwest::Client::new();
        let rpc = |token: &str, method: &str, params: Value| {
            http.post(&root)
                .header(HOST, "mcp.example.org")
                .header("Accept", "application/json, text/event-stream")
                .header("MCP-Protocol-Version", "2024-11-05")
                .bearer_auth(token)
                .json(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}))
        };
        for (token, tool, other) in [
            ("atlas", "beacon_atlas", "beacon_alerts"),
            ("alerts", "beacon_alerts", "beacon_atlas"),
            ("public", "", "beacon_atlas"),
        ] {
            let response = rpc(token, "tools/list", json!({})).send().await.unwrap();
            assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
            let list: Value = response.json().await.unwrap();
            let names: Vec<_> = list["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|tool| tool["name"].as_str())
                .collect();
            assert_eq!(names.len(), if tool.is_empty() { 14 } else { 15 });
            assert!(!names.contains(&other));
            if !tool.is_empty() {
                assert!(names.contains(&tool));
                let response: Value = rpc(token, "tools/call", json!({"name":tool,"arguments":{}}))
                    .send()
                    .await
                    .unwrap()
                    .json()
                    .await
                    .unwrap();
                assert_eq!(response["result"]["isError"], false, "{response}");
                assert!(response["result"]["structuredContent"]["data"].is_object());
                let text = response["result"]["content"][0]["text"].as_str().unwrap();
                assert_eq!(
                    serde_json::from_str::<Value>(text).unwrap(),
                    response["result"]["structuredContent"]
                );
            }
            let denied: Value = rpc(token, "tools/call", json!({"name":other,"arguments":{}}))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(denied["result"]["isError"], true, "{denied}");
            let injection: Value = rpc(
                token,
                "tools/call",
                json!({"name":"beacon_atlas","arguments":{"userId":USER}}),
            )
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
            assert_eq!(injection["result"]["isError"], true, "{injection}");
        }
        let list: Value = rpc("writer", "tools/list", json!({}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 16);
        assert!(
            tools
                .iter()
                .any(|tool| tool["name"] == "beacon_atlas_replace"
                    && tool["annotations"]["destructiveHint"] == true)
        );
        let args = json!({"confirm":true,"baseRevision":7,"range":"24h","pins":[]});
        for (token, tool, args, allowed) in [
            ("atlas", "beacon_atlas_replace", args.clone(), false),
            (
                "writer",
                "beacon_alert_channels",
                json!({"confirm":true,"push":false}),
                false,
            ),
            (
                "writer",
                "beacon_atlas_replace",
                json!({"confirm":false,"baseRevision":7,"range":"24h","pins":[]}),
                false,
            ),
            ("writer", "beacon_atlas_replace", args, true),
        ] {
            let response: Value = rpc(token, "tools/call", json!({"name":tool,"arguments":args}))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(response["result"]["isError"], !allowed, "{response}");
            if allowed {
                let text = response["result"]["content"][0]["text"].as_str().unwrap();
                assert_eq!(
                    serde_json::from_str::<Value>(text).unwrap(),
                    response["result"]["structuredContent"]
                );
            }
        }
        assert_eq!(reads.load(Ordering::SeqCst), 3);
        shutdown.cancel();
        task.abort();
        mock.abort();
    }

    #[tokio::test]
    async fn protected_fallback_and_public_metadata() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream = listener.local_addr().unwrap();
        let mock = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new().route(
                    "/",
                    post(|headers: HeaderMap, body: String| async move {
                        assert!(headers.get(AUTHORIZATION).is_some());
                        if body.contains("token=valid&") {
                            Json(active()).into_response()
                        } else {
                            Json(json!({"active": false})).into_response()
                        }
                    }),
                ),
            )
            .await
            .unwrap();
        });
        let mut auth = parse(&config()).unwrap().unwrap();
        Arc::get_mut(&mut auth).unwrap().introspection =
            format!("http://{upstream}/").parse().unwrap();
        let shutdown = tokio_util::sync::CancellationToken::new();
        let client = beacon_api::client::BeaconClient::new(
            "http://127.0.0.1:9/".parse().unwrap(),
            Duration::from_secs(1),
            Duration::from_secs(1),
        )
        .unwrap();
        // Supplying a live bridge must not accidentally enable OAuth streams
        // when the explicit Phase 2 opt-in is absent.
        let live = crate::subscriptions::Live::new(1, Duration::ZERO, shutdown.clone());
        let app = crate::server::router_with_auth(
            shutdown.clone(),
            client,
            Some(live.clone()),
            Some(auth),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let root = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let http = reqwest::Client::new();
        for path in ["/healthz", "/readyz", METADATA] {
            assert_eq!(
                http.get(format!("{root}{path}"))
                    .send()
                    .await
                    .unwrap()
                    .status(),
                200
            );
        }
        let request = || {
            http.post(format!("{root}/"))
                .header(HOST, "mcp.example.org")
                .header("Accept", "application/json, text/event-stream")
                .header("MCP-Protocol-Version", "2024-11-05")
                .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}))
        };
        let missing = request().send().await.unwrap();
        assert_eq!(missing.status(), 401);
        assert!(
            missing.headers()[WWW_AUTHENTICATE]
                .to_str()
                .unwrap()
                .contains(METADATA)
        );
        assert_eq!(
            request()
                .bearer_auth("invalid")
                .send()
                .await
                .unwrap()
                .status(),
            401
        );
        let valid = request().bearer_auth("valid").send().await.unwrap();
        assert_eq!(valid.status(), 200);
        let payload: Value = valid.json().await.unwrap();
        assert!(
            payload["result"]["tools"]
                .as_array()
                .is_some_and(|tools| tools.len() >= 14)
        );
        for path in ["/mcp", "/other", "/healthz/"] {
            let response = http
                .post(format!("{root}{path}"))
                .header(HOST, "mcp.example.org")
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 401, "{path}");
        }
        let stream = http
            .get(format!("{root}/"))
            .header(HOST, "mcp.example.org")
            .bearer_auth("valid")
            .send()
            .await
            .unwrap();
        assert_eq!(stream.status(), 405);
        let disabled = http
            .post(format!("{root}/"))
            .header(HOST, "mcp.example.org")
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2026-07-28")
            .header("Mcp-Method", "subscriptions/listen")
            .bearer_auth("valid")
            .json(
                &json!({"jsonrpc":"2.0","id":3,"method":"subscriptions/listen","params":{
                    "notifications":{"resourceSubscriptions":[format!("beacon://nodes/{USER}")]},
                    "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28",
                    "io.modelcontextprotocol/clientInfo":{"name":"oauth-test","version":"1"},
                    "io.modelcontextprotocol/clientCapabilities":{}}
                }}),
            )
            .send()
            .await
            .unwrap();
        let disabled = tokio::time::timeout(Duration::from_secs(2), disabled.text())
            .await
            .unwrap()
            .unwrap();
        assert!(!disabled.contains("notifications/subscriptions/acknowledged"));
        assert_eq!(live.permits.available_permits(), 1);
        assert_eq!(
            request()
                .bearer_auth("valid")
                .header(ORIGIN, "https://evil.example")
                .send()
                .await
                .unwrap()
                .status(),
            403
        );
        mock.abort();
        assert_eq!(
            http.get(format!("{root}/readyz"))
                .send()
                .await
                .unwrap()
                .status(),
            503
        );
        assert_eq!(
            http.get(format!("{root}/healthz"))
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
        assert_eq!(
            request()
                .bearer_auth("valid")
                .send()
                .await
                .unwrap()
                .status(),
            503
        );
        shutdown.cancel();
        task.abort();
    }
}
