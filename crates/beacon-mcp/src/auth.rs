//! Optional OAuth resource-server boundary. Token issuance and Beacon account
//! linking belong to a separately deployed authorization server.
use axum::{
    Json, Router,
    extract::{Request, State},
    http::{
        HeaderMap, HeaderValue, Method, StatusCode,
        header::{AUTHORIZATION, CACHE_CONTROL, HOST, ORIGIN, WWW_AUTHENTICATE},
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
const METADATA: &str = "/.well-known/oauth-protected-resource";
const MAX_TOKEN: usize = 8192;
const MAX_RESPONSE: usize = 16 * 1024;
const MAX_USERS: usize = 4096;
const GLOBAL_PER_MINUTE: u32 = 600;
const USER_PER_MINUTE: u32 = 120;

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
    client_id: String,
    client_secret: String,
    allow_all: bool,
    allowed: HashSet<Uuid>,
    http: reqwest::Client,
    permits: Semaphore,
    rates: Mutex<RateWindow>,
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
        Self::parse(|name| match name {
            "MCP_AUTH_MODE" => mode.clone(),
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
        https_url(&issuer, "MCP_OAUTH_ISSUER")?;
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
        let challenge = |error: &str| {
            HeaderValue::from_str(&format!(
                "Bearer {error}resource_metadata=\"{resource}{METADATA}\", scope=\"{SCOPE}\""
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
            client_id,
            client_secret,
            allow_all,
            allowed,
            http,
            permits: Semaphore::new(32),
            rates: Mutex::new(RateWindow::new()),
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

    async fn verify(&self, token: &str) -> Result<Uuid, Denial> {
        let claims = self.introspect(token).await?;
        self.check(claims, chrono::Utc::now().timestamp())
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
            "scopes_supported": [SCOPE],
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
    match auth.verify(token).await {
        Ok(user) => {
            if !auth.admit(Some(user)) {
                return auth.rate_limited();
            }
            // Keep the credential out of rmcp and all public Beacon API requests.
            request.headers_mut().remove(AUTHORIZATION);
            request.extensions_mut().insert(user);
            // Phase 1 has no authenticated long-lived streams. POST JSON-RPC is
            // still supported; the authenticated router does not attach Live.
            if request.method() == Method::GET {
                return auth.response(StatusCode::METHOD_NOT_ALLOWED, None);
            }
            let mut response = next.run(request).await;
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
        let app = crate::server::router_with_auth(shutdown.clone(), client, None, Some(auth));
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
