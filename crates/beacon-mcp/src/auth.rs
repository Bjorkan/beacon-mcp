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
use std::{collections::HashSet, sync::Arc, time::Duration};
use tokio::sync::Semaphore;
use url::Url;
use uuid::Uuid;

const SCOPE: &str = "beacon:read";
const METADATA: &str = "/.well-known/oauth-protected-resource";
const MAX_TOKEN: usize = 8192;
const MAX_RESPONSE: usize = 16 * 1024;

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
        Self::parse(|name| std::env::var(name).ok())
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
            challenge: missing,
            invalid,
            insufficient,
        })))
    }

    fn check(&self, claims: Claims, now: i64) -> Result<Uuid, Denial> {
        let audience = match claims.aud {
            Some(Audience::One(aud)) => aud == self.resource,
            Some(Audience::Many(aud)) => aud.iter().any(|aud| aud == &self.resource),
            None => false,
        };
        if !claims.active
            || claims.iss.as_deref() != Some(self.issuer.as_str())
            || !audience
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

    async fn verify(&self, token: &str) -> Result<Uuid, Denial> {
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
        let claims = serde_json::from_slice::<Claims>(&body).map_err(|_| Denial::Unavailable)?;
        self.check(claims, chrono::Utc::now().timestamp())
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
    match auth.verify(token).await {
        Ok(user) => {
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
        let app = protect(
            Router::new().fallback(|headers: HeaderMap| async move {
                assert!(!headers.contains_key(AUTHORIZATION));
                StatusCode::OK
            }),
            auth,
        )
        .route("/healthz", get(|| async { StatusCode::OK }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let root = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let http = reqwest::Client::new();
        for path in ["/healthz", METADATA] {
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
        assert_eq!(
            request()
                .bearer_auth("valid")
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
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
            request()
                .bearer_auth("valid")
                .send()
                .await
                .unwrap()
                .status(),
            503
        );
        task.abort();
    }
}
