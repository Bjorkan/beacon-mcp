# Beacon OAuth broker — experimental Phase 1 integration

This opt-in companion implements the browser OAuth bridge with the maintained
`oidc-provider` library (authorization code, mandatory PKCE, dynamic client
registration, resource indicators, opaque access tokens and introspection).
It is a **single-replica proof of concept**, not a production-ready deployment.
The normal Rust image and Compose remain unchanged; public deployments do not
run Node or the broker. The separate optional Compose overlay and broker image
recipe are intended for validation and subsequent immutable image publication. No password collection or administrator key is used.

The broker must be served on the **same HTTPS origin as Beacon**, at
`/mcp-auth/*` plus the RFC 8414 discovery path
`/.well-known/oauth-authorization-server/mcp-auth`. A reverse proxy must route
only those paths to 127.0.0.1:3001, preserve the public Host, and not log query
strings, cookies, authorization headers or bodies. Keep the listener private.
Apply proxy rate limits to registration, authorization and introspection.
Do not install this on a third-party Beacon instance without operator consent.

The browser uses the existing Beacon sign-in; the broker extracts only
`beacon_session` and verifies it against the fixed Beacon origin. On explicit
consent it obtains a dedicated Beacon app session via the existing PKCE
app/code and app/token endpoints. The fixed native redirect is not followed:
the server exchanges its own code directly. Each grant has an isolated token.
Every MCP introspection and token exchange checks that session via /me.
A revoked or disabled account fails closed. Beacon credentials never appear
in OAuth tokens or MCP responses. Users can revoke the dedicated session in
Beacon's account session settings.

Example (same policy and introspection credentials in both services):

```dotenv
BROKER_BEACON_ORIGIN=https://beacon.example.org
MCP_PUBLIC_URL=https://mcp.example.org
MCP_OAUTH_CLIENT_ID=beacon-mcp
MCP_OAUTH_CLIENT_SECRET=<at-least-32-random-url-safe-characters>
MCP_AUTH_ALLOWED_USERS=<beacon-user-uuid>
MCP_AUTH_ALLOW_ALL_USERS=false
```

Set Rust MCP configuration additionally to
`MCP_AUTH_MODE=oauth`,
`MCP_OAUTH_ISSUER=https://beacon.example.org/mcp-auth` and
`MCP_OAUTH_INTROSPECTION_URL=https://beacon.example.org/mcp-auth/token/introspection`.
Use the introspection URL advertised by discovery if the library route changes.

Development with Node >=22.12: `npm ci --ignore-scripts`, `npm test`,
then `npm start` with the above environment. Open the MCP connection in a
client, use the browser's Beacon session and approve the displayed client.
The broker's grant vault is memory-only, bounded to 512 grants and 24 hours,
and the bounded OAuth adapter state is ephemeral (32 MiB aggregate serialized
payload budget, plus per-model record limits). Public registration cannot
fetch remote client metadata; CIMD is disabled pending a safe allowlist policy.
The broker also bounds total requests to 1200/minute and DCR to 30/minute per
process; use reverse-proxy per-client limits as well. Restart requires reconnecting; dedicated
Beacon app sessions may remain listed until manually revoked. No persistence,
replication or production deployment is claimed. Native app sessions remain
broader than MCP scopes; Phase 1 exposes only public MCP tools.

Verified in CI against a simulated Beacon: full DCR, browser consent, PKCE,
refresh, introspection and revocation. The upstream v2.3.4 account and app-code
contracts were reviewed. Before production: audit the pinned npm lockfile and test full real
browser/client flow (local and portal), redirects, DCR, refresh, revocation,
account switching, proxy TLS, concurrency and failure cases. The companion container is built and smoke-tested in PR CI. Image publication
still requires explicit approval after all repository quality gates pass.

## Optional container deployment

Once an immutable broker image has been published, set its SHA/digest in
`BEACON_MCP_BROKER_IMAGE` along with the normal MCP image and environment above,
then explicitly include the overlay:

```sh
docker compose -f compose.yaml -f compose.oauth.yaml up -d
```

The overlay forces `MCP_AUTH_MODE=oauth`, fails on missing OAuth configuration,
and exposes the separate broker only on host loopback port 3001. Existing
`docker compose up -d` deployments remain unchanged. The broker and gateway
must target the same Beacon instance (an internal REST URL is acceptable for
MCP if it resolves to the same instance). Do not build on the target host.

Example Nginx routing on the existing Beacon HTTPS virtual host (merge into
its configuration, do not replace the ordinary Beacon routes):

```nginx
location ^~ /mcp-auth/ {
    access_log off;
    proxy_pass http://127.0.0.1:3001;
    proxy_set_header Host $http_host;
}
location = /.well-known/oauth-authorization-server/mcp-auth {
    access_log off;
    proxy_pass http://127.0.0.1:3001;
    proxy_set_header Host $http_host;
}
```

Preserve the Beacon host and original request path. Apply per-client rate
limits and ensure proxy error/debug logs do not contain sensitive URLs or
headers. The MCP reverse proxy must separately preserve the MCP public Host
and forward Authorization. Configure HTTPS at both public origins.
