# Optional OAuth authentication

Public behavior is unchanged by default (`MCP_AUTH_MODE=none`). The 14 public tools and
54 public upstream GET operations are unchanged. Optional separately scoped
personal reads are documented in [delegated account access](authentication-personal.md).
Personal mutations require separate write opt-in and explicit write scopes.
Public/network writes remain unavailable.

## Deployment and prerequisites

The gateway is an OAuth resource server, not an authorization server. A Beacon-backed companion is included in [broker](../broker/README.md). See the [production deployment runbook](authentication-production.md).
A separate trusted OAuth server must be deployed and integrated with Beacon
accounts before end-to-end Beacon sign-in works. The companion is not yet
production-verified. Do not deploy in OAuth mode expecting Beacon
v2.3.4 alone to be a compatible issuer. Native Beacon app/session tokens are not
MCP access tokens; never paste them into an MCP client.

Example environment:

```dotenv
MCP_AUTH_MODE=oauth
MCP_PUBLIC_URL=https://mcp.example.org
MCP_OAUTH_ISSUER=https://auth.example.org
MCP_OAUTH_INTROSPECTION_URL=https://auth.example.org/introspect
MCP_OAUTH_CLIENT_ID=beacon-mcp
MCP_OAUTH_CLIENT_SECRET=<securely injected secret>
MCP_AUTH_ALLOWED_USERS=123e4567-e89b-42d3-a456-426614174000
MCP_AUTH_ALLOW_ALL_USERS=false
```

All OAuth URLs require HTTPS. The public URL must be a dedicated origin; the
canonical OAuth resource/audience omits the trailing slash. The issuer is compared
exactly as configured. Require an explicit nonempty UUID allowlist or explicitly
set allow-all true with an empty list. Allow-all means every identity accepted by
the trusted issuer; if Beacon registration is open this may be effectively public.

Terminate TLS at the proxy, preserve the public Host, restrict direct access to
the container and redact Authorization in all logs. The gateway rejects foreign
Origin values (server-side clients without Origin are supported). Liveness and protected resource metadata are public; restrict readiness at the proxy.
In OAuth mode `/readyz` verifies the introspection endpoint using an invalid token; do not expose additional proxy
bypasses. OAuth mode disables the shared live subscription bridge by default. Phase 2
adds explicit opt-in authenticated POST subscriptions; standalone GET streams
remain rejected. Public mode and normal MCP POST tools remain unchanged.
See [Phase 2](authentication-phase-2.md) for lease and verification semantics.

## External broker contract and experimental companion

Use a maintained OAuth authorization server with authorization code + PKCE S256,
RFC 8414 metadata, MCP-compatible client registration (CIMD and/or DCR), consent,
RFC 8707 resource indicators and RFC 7662 introspection. It must issue distinct
MCP access tokens restricted to the exact resource above. It must not accept
refresh tokens, Beacon session tokens or tokens issued to other resources as
active MCP access tokens. The introspection endpoint authenticates this gateway
using client_secret_basic. It must return inactive for revoked grants, disabled
Beacon accounts and expired/revoked linked Beacon sessions.

A successful introspection response must include active=true, iss, sub (the
stable Beacon user UUID for the configured Beacon instance), aud (string or
array), scope (space-separated), token_type (Bearer), and exp (Unix seconds), optionally nbf.
Inactive responses may contain only active=false. The gateway verifies all
required claims on every request without caching. Requests are bounded by a
five-second timeout, 32 concurrent introspections and a 16 KiB response limit; fixed-window limits
are 600 attempts/minute globally and 120 authenticated requests/minute per user
per replica (429 on exhaustion); the audience must be the sole MCP resource;
redirects are forbidden. Missing/invalid tokens receive 401 with RFC 9728
resource metadata; missing scope or disallowed UUID receives 403; introspection
errors receive 503. No bearer credentials are forwarded to public Beacon data
operations.

Beacon v2.3.4 supports /api/v1/me bearer/cookie validation and local/portal
accounts, but its app-code flow uses the fixed meshcorebeacon://auth redirect
and is not a generic OAuth authorization server. The companion provides a same-origin identity adapter. The v2.3.4 pinned
account DTOs, /me middleware, and app-code/token contract were checked against
v2.3.0; those relevant contracts are unchanged. Prove the browser
identity handoff, consent, session binding, revocation and refresh with both
account modes before claiming compatibility. Do not collect Beacon passwords in
MCP or forward session cookies between origins. The broker isolates dedicated sessions per grant in a local encrypted Turso/libSQL database mounted at /data. The Rust gateway remains stateless. Atlas and alerts use separate delegated scopes and a narrowly allowlisted broker
interface when explicitly enabled. The write milestone adds only Atlas
replacement, alert rule upsert/delete and notification channel updates through
that same fixed interface. No device management or public writes.

## Verification

Run the repository's existing quality checks and container suite. New unit
tests exercise configuration, claim policy and the actual MCP router using a mock
introspection server. The broker tests exercise DCR, consent, PKCE exchange,
refresh and revoked sessions using the real OAuth library and simulated Beacon.
Before release verify actual Beacon local/portal accounts and real MCP client
login, reverse-proxy TLS and protected subscription lifecycle. No production credentials are needed for offline CI. The companion database and restart tests use temporary directories and throwaway encryption keys; see the [broker deployment guide](../broker/README.md).

References: [MCP authorization](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization),
[RFC 7662](https://www.rfc-editor.org/rfc/rfc7662), [RFC 9728](https://www.rfc-editor.org/rfc/rfc9728).

See [Phase 3](authentication-phase-3.md) and [Phase 4](authentication-phase-4.md)
for the offline cross-service and personal account release gates.
