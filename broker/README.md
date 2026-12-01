# Beacon OAuth broker — optional account authorization

This opt-in companion implements the browser OAuth bridge with the maintained
`oidc-provider` library (authorization code, mandatory PKCE, dynamic client
registration, resource indicators, opaque access tokens and introspection).
It is a **single-replica implementation**. Production activation requires the
[release and deployment acceptance gate](../docs/authentication-production.md).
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
then `npm start` with the above environment, an absolute `BROKER_DATA_DIR`
and a `BROKER_STORAGE_KEY` as described below. Open the MCP connection in a
client, use the browser's Beacon session and approve the displayed client.
The broker uses an embedded Turso libSQL database (`@libsql/client`, no cloud
service or remote database needed). OAuth clients, grants, tokens, session
state, the signing key and isolated Beacon credentials survive restarts.
The separate 32-byte storage key derives AES-256-GCM record encryption,
HMAC lookup indexes and stable cookie signing material, bound to the exact
issuer and MCP resource. The database fails closed on a wrong key or changed
deployment identity. Database metadata (record counts and expiration times)
is not encrypted. A compromised running broker can still use its credentials.

Unverified DCR clients occupy a separate 32-record pool for 24 hours; only
verified consent promotes a client into the 512-record registered pool for
90 days. They may need to be registered again after expiration. Grants default to seven days, configurable
from 1–30 days via `BROKER_GRANT_TTL_DAYS`; access tokens expire after 15
minutes. Limits remain 512 grants and a 32 MiB encrypted payload budget,
not a hard on-disk size limit. DCR and global rate limits remain in place.
DCR defaults to open for new client-neutral deployments. Existing explicit
allowlist settings retain restrictive registration. DCR can
still exhaust the pending pool temporarily; use per-client proxy limits.
CIMD supports client-neutral public metadata discovery or exact operator allowlists.
Outbound metadata requests are DNS-pinned, disallow redirects and are size/time bounded. No multi-replica sharing is supported; an exclusive Linux flock prevents a second broker from opening the directory. The host needs a local filesystem supporting flock; non-container execution requires util-linux flock. Consumed refresh tokens have a separate 256 MiB encrypted payload quota (524288 records) and are retained through grant expiry for replay detection. These are logical limits, not disk quotas. Schema version 2 is migrated transactionally at startup.

Revoking either OAuth token ends its entire dedicated grant. Expired or revoked grants are disabled immediately and their dedicated Beacon
session is queued for cleanup. The broker retries logout using only that
session's bearer token, never the user's browser cookie or other devices.
It checks Beacon's 10-app-session limit before creating a new session and
serializes consent per user and durably claims each OAuth interaction before issuing a session. A failed consent must start a new interaction. External apps can still race the slot check;
a crash between upstream token creation and database commit can leave an
orphan session. Users can revoke such sessions in Beacon.

Native app sessions remain broader than MCP scopes. Personal access is limited
by separately consented scopes and the fixed delegated broker interface.

Verified in CI against a simulated Beacon: full DCR, browser consent, PKCE,
refresh, introspection and revocation. The upstream v2.3.4 account and app-code
contracts were reviewed. Release verification uses upstream source review and automated integration tests,
including database restart, dependency audit, DCR, signed CIMD, refresh and
revocation with simulated Beacon. Live Beacon and ChatGPT interoperability are
not independently verified; operators should validate their deployment's TLS,
account configuration and client connection before making it available to users. The companion container is built and smoke-tested by the repository CI on
pull requests and main/tag pushes. After all Rust and broker gates pass, the
existing release workflow publishes both matching SHA-tagged images on main or
version-tag pushes; pull requests do not publish. No production login is implied.

## Client registration policy

New Beacon-backed OAuth deployments default to client-neutral **open**
registration: automatic CIMD discovery and DCR, with exact client-registered
HTTPS callbacks and native loopback HTTP callbacks (including dynamic ports
for native clients). No provider names or callback allowlists are required.
Existing explicit allowlists/restricted DCR configurations retain restrictive
behavior. Open registration is not anonymous Beacon access: user allowlist,
PKCE S256, explicit consent, per-client grants, scope policy and native
session isolation remain mandatory.

To opt in explicitly to the new policy, remove old callback/metadata/JWKS
allowlists and configure:

```dotenv
BROKER_CLIENT_POLICY=open
BROKER_DCR_MODE=open
BROKER_CIMD_ENABLED=true
```

DCR accepts public clients and supported shared-secret methods; it rejects
remote keys and other remote request destinations. CIMD supports none and
private_key_jwt (preferred when advertised), as defined by the pinned
oidc-provider draft-03 implementation. Consent labels DCR clients unverified
and CIMD names self-declared; a metadata hostname is not proof of a brand.
Registered redirect matching is enforced by the provider and rechecked at
both login and consent. The native loopback port exception does not permit
host/path/query changes. Non-loopback HTTP and custom URI schemes are excluded.

For a restrictive deployment set BROKER_CLIENT_POLICY=allowlist, configure
exact comma-separated BROKER_ALLOWED_CALLBACKS, BROKER_CIMD_URLS and
BROKER_CIMD_JWKS_URLS as appropriate, and set BROKER_DCR_MODE=restricted,
protected or disabled. Protected registration requires a random initial
access token supported by the client. BROKER_CIMD_ENABLED=false disables
CIMD (keep a DCR mode enabled). Explicit allowlists are not silently ignored.

All outbound metadata/JWKS requests, even in allowlist mode, use canonical
public DNS HTTPS on port 443, no credentials or redirects, a bounded DNS
resolution and a TLS connection pinned to a checked public address. Private,
loopback, link-local, special-use, mixed public/private DNS answers and
the deployment's own origins are rejected. Only GET is supported; no caller
headers or cookies are sent. Responses are capped at 32 KiB, eight concurrent
fetches and 120 attempts/minute per broker. Maintain network egress controls
as defense in depth, including blocking internal routes to globally numbered
addresses. Public DCR still has 30 registrations/minute and bounded pending
and promoted client pools; deploy proxy rate limits. A malicious registered
client can still ask a user to grant its own access; review consent.

Real third-party clients vary in protocol version, OAuth flow and requested
scopes. The registration policy is vendor-neutral; interoperability is not a
claim that every client or redirect scheme is supported. CI uses offline
fixtures only.

## Optional container deployment

Once both immutable images have been published, select the same commit SHA
(or the corresponding digests) for `ghcr.io/bjorkan/beacon-mcp` and
`ghcr.io/bjorkan/beacon-mcp-broker`. Set `BEACON_MCP_BROKER_IMAGE` and
`BEACON_MCP_IMAGE` along with the environment above,
then prepare a private data folder owned by the broker's container UID (1000).
Do not put the storage key inside that folder or commit it to Git:

```sh
sudo install -d -m 0700 -o 1000 -g 1000 ./data/broker
# Run once; save the printed key securely in your deployment environment.
node -e 'console.log(require("crypto").randomBytes(32).toString("base64url"))'
```

Set `BROKER_STORAGE_KEY` to that value (do not regenerate on restart). Set
`BROKER_HOST_DATA_DIR` if you want another existing host folder. Docker mounts
it at `/data`, with the database at `/data/broker.db`. Back up the entire
folder with the broker stopped and separately protect the storage key; losing
it makes records unrecoverable. Do not copy the live database alone, because
journal/WAL files may be required. Monitor disk use and use filesystem quotas
if needed. Never share the same folder between replicas. Then explicitly
include the overlay:

```sh
docker compose -f compose.yaml -f compose.oauth.yaml up -d
```

The overlay forces `MCP_AUTH_MODE=oauth`, fails on missing OAuth configuration,
and exposes the separate broker only on host loopback port 3001. Existing
`docker compose up -d` deployments remain unchanged. The broker and gateway
target the same Beacon instance: this overlay sets the Rust upstream URL to
`BROKER_BEACON_ORIGIN`, deliberately overriding any base Compose upstream URL.
External OAuth deployments without the overlay must ensure identity and data
access refer to the same Beacon instance. Do not build on the target host.

Example Nginx routing on the existing Beacon HTTPS virtual host (merge into
its configuration, do not replace the ordinary Beacon routes):

```nginx
location = /mcp-auth/readyz { return 404; }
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

## Operational checks, secrets and recovery

The broker's local `/mcp-auth/readyz` checks encrypted database access,
a write transaction, logical storage budget and minimum free disk space.
The Rust `/healthz` stays liveness-only; in OAuth mode `/readyz` probes the
configured authenticated introspection endpoint using a known invalid token.
Do not publish either readiness endpoint without network access controls.
Neither probe establishes that a particular Beacon account can sign in.

Use either each secret environment value or its `_FILE` alternative, never
both. Mount files read-only into the appropriate containers as Docker Secrets
or private bind mounts, for example `MCP_OAUTH_CLIENT_SECRET_FILE`,
`BROKER_STORAGE_KEY_FILE` and `BROKER_DCR_INITIAL_ACCESS_TOKEN_FILE`. Ensure
UID 1000 can read them and do not expose them in Compose output or logs.

For offline maintenance stop the broker, then use the same Compose files and
configuration with a one-shot container (no port mapping):

```sh
docker compose -f compose.yaml -f compose.oauth.yaml stop beacon-oauth-broker
docker compose -f compose.yaml -f compose.oauth.yaml run --rm --no-deps beacon-oauth-broker node /app/admin.mjs status
```

Status reports only record counts, encrypted bytes and free disk space. After
restoring an older backup, keep the broker and MCP ingress offline and run:

```sh
docker compose -f compose.yaml -f compose.oauth.yaml run --rm --no-deps beacon-oauth-broker node /app/admin.mjs invalidate-authorizations --confirm
```

This invalidates clients, OAuth tokens, interactions and sessions in the restored
copy before serving traffic, preserving the broker's own encrypted Beacon
credentials only for cleanup. Users must reconnect/re-register. Revoke any
orphaned upstream sessions not represented in the backup directly in Beacon.
Do not restore an old snapshot into a live broker. Transparent storage-key
rotation is not implemented: for a suspected compromised key, revoke all
broker-issued Beacon sessions, retire the old directory and backups securely,
and initialize a fresh private directory and newly generated key. Changing the
key against an existing database fails closed.

## Authenticated subscriptions (Phase 2)

The broker contract is unchanged. The gateway may explicitly opt in via
`MCP_OAUTH_SUBSCRIPTIONS_ENABLED=true` together with enabled Beacon subscriptions.
Every open POST SSE response is subject to bounded, periodically revalidated
authorization and is closed on revocation, identity change or broker failure.
See [Phase 2](../docs/authentication-phase-2.md). Public mode and broker storage
are unchanged; personal Atlas and Alerts are separate opt-in features.

## Delegated personal access (opt-in)

Set `MCP_OAUTH_PERSONAL_ENABLED=true` on both broker and gateway to advertise
and grant explicit `beacon:atlas:read` and `beacon:alerts:read` resource scopes.
Existing grants cannot gain them silently; reconnect and consent. The fixed
broker POST /mcp-auth/delegated requires gateway Basic credentials AND a
current OAuth access token with the relevant scope. The native session stays
in the encrypted vault and is used only for the explicitly authorized fixed
account operations.
See [delegated account access](../docs/authentication-personal.md). Optional
`MCP_OAUTH_PERSONAL_WRITE_ENABLED=true` adds separately consented read/write
scope pairs for the four fixed account mutations. The gateway must enable the
same flag. No user selectors, device management or general HTTP forwarding.

The delegated route has a dedicated global 240-attempt/minute bucket and
at most eight concurrent authorization/account operations, in addition to
existing listener and gateway limits. The bucket does not depend on forwarded
IP headers or user-controlled identifiers. Rate-limited requests return 429.
Restrict this route at the TLS proxy to the gateway where possible.

The [Phase 4 integration gate](../docs/authentication-phase-4.md) runs all six
account tools through the real gateway and broker over verified loopback TLS,
with a stateful simulated Beacon. It includes read-back and Atlas conflicts.
