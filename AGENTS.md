# Beacon MCP Server: maintainer guide

The end-user introduction is in [README.md](README.md). **Beacon MCP Server**
is an unofficial, standalone, read-only Rust MCP gateway to public MeshCore
Beacon REST data. It is not affiliated with or endorsed by Beacon or MeshCore.

## Architecture and pinned upstream contract

```text
MCP client -> TLS proxy -> Beacon MCP Server (/) -> Beacon /api/v1 public GETs
                                                -> Beacon /ws (optional listen)
```

The MCP endpoint is public and unauthenticated by default. Operators may explicitly
opt in to external OAuth resource-server authentication; see [authentication](docs/authentication.md). No database, persistent cache,
volume, replay queue, admin operation or arbitrary HTTP proxy exists in the Rust
gateway. Only the opt-in personal Atlas/Alerts tools may mutate account state
through the fixed delegated broker interface; public network writes are forbidden. The explicitly enabled OAuth companion is
permitted to use a local Turso/libSQL database in its own mounted data directory
for encrypted OAuth state, credential isolation and cleanup of its own sessions. Every request gets a fresh MCP handler. Resource notifications
use one process-local WebSocket and broadcast bus per replica; listeners must
stay on that replica, and updates may be lost. The gateway never advertises
MCP Events. The gateway forbids local account management and
persistent disk, database or external event storage in the Rust gateway; Events webhooks and
replay/outbox are therefore out of scope. See the
[non-implementation policy](docs/mcp-events-migration.md).

Pinned upstream API/release: `v2.3.4` at
`d67ab0c7a9d9b8e7c41375a41cc0a4fd0cbc23af` (annotated tag; GitHub Release
published 2026-11-30). Gateway release: `3.1.0` (AI-first unified catalog;
Beacon 2.3.4 synchronization). Vendored contract: `vendor/beacon-openapi.yaml`;
docs commit `6660c56b2dbae965836556dbbf0f6c9fb1b06640`.

**Before reviewing or changing API integration**, identify the latest
published `MeshCore-Beacon/beacon-server` GitHub release, resolve the tag to
its full immutable commit, and compare its handlers and request/response types
with the gateway. Do not use `main` or `dev` as the adoption target unless the
task explicitly requests an unreleased branch. Record differences and update
the pin deliberately; never silently overwrite the vendored document.

Relevant upstream quirks: route search returns _segments_ rather than entire
routes. Route hash matching uses exact stored hop hashes (2, 4 or 6 hex
characters exist); packet hash prefixes permit odd lengths of 4–16 hex
characters. Cross-IATA search can build multi-megabyte arrays in memory, so
the gateway stops reading at its result limit and uses the analytics timeout.
Stats series rounds times to whole hours, has a rolling ~90-day retention
window and reports misleading errors for expired windows. Scope names are
case-sensitive; IATA inputs are uppercased. Node list fields differ from node
details: neighbor IDs belong to requested lists, while detail carries full
neighbor objects and multibyte flags. Packet server timestamps differ from
observer-reported `heardAt`; `firstToLastMs` is the observer-clock span.
Packet time bounds vary by IATA filter; traces have inclusive `until`, while
stats hours and observer comparison use `[since,until)`. Message filters use
`sentAt >= since`. Unknown well-formed node/packet/trace IDs return 404.
Upstream `/info` can return null minimum client versions, regardless of its
Swagger nullability. Upstream 503 `deadline_exceeded` with `Retry-After` maps to
`DEADLINE_EXCEEDED`. Beacon 2.3 resolves `region` and `regionId` on ordinary
`/messages` and `/channels/{id}/messages` reads, as well as message backfill.
The gateway exposes these filters; use one region selector at a time.

## Development

The Rust source, lockfile and tests live in the workspace root (`Cargo.toml`/`Cargo.lock`)
with four crates in `crates/`: `beacon-api`, `beacon-domain`, `beacon-workflows`,
`beacon-mcp`. Use the pinned toolchain
from CI (currently 1.99.1):

```sh
cargo +1.99.1 fmt --all -- --check
cargo +1.99.1 clippy --workspace --all-targets --locked -- -D warnings
cargo +1.99.1 test --workspace --locked
cargo +1.99.1 build --workspace --release --locked
tests/container/run.sh
```

For local execution set `BEACON_BASE_URL=https://beacon.example.org`, then
`cargo run --package beacon-mcp --locked`. The root MCP endpoint
supports modern `server/discover`, `tools/list` and `tools/call` and stateless
legacy initialization back through `2024-11-05`. Requests for `2024-10-07`
receive honest version negotiation. Health routes are `/healthz`
and `/readyz`; they do not probe the upstream server. The binary supports
`--healthcheck` for the Docker and Compose health checks.

Only the fixed public GET `Operation` enum in `crates/beacon-api/src/client.rs` may contact
upstream; never accept a caller-controlled host, path, credentials, headers or
admin route. URL and body lengths are bounded. One jittered retry is allowed
only for transient network failures or HTTP 502/503/504 **without**
`Retry-After`; rate limits must not be retried immediately. Error messages
from upstream 5xx must be redacted. Never log packet/message bodies, auth
headers, upstream response bodies, stack traces or environment values.

The public gateway exposes exactly 14 MCP tools in fixed order
(`beacon_capabilities`, `beacon_search`, `beacon_node_status`,
`beacon_observer_status`, `beacon_network_status`, `beacon_polling`,
`beacon_history`, `beacon_analyze_network`, `beacon_analyze_link`,
`beacon_routes`, `beacon_compare`, `beacon_packets`, `beacon_messages`,
`beacon_explore`), freezing discovery in
`crates/beacon-workflows/src/unified-tool-definitions.json` (13) plus
`explore-tool-definitions.json` (1); update them only with a reviewed
contract change, not with a build-time download. All 54 public REST GET
operations remain reachable through the unified tools plus the validated
`beacon_explore` operation keys; the old 55 tool names return clean
`INVALID_ARGUMENT` with no alias. Lists default to 20 and reject limits
above 50; they never return more than requested. Numeric, opaque and
compound cursors vary per endpoint. Upstream-array tools report
`hasMore:false` with an explicit `truncated` flag when the response was cut
short; they have no fake continuation cursor.
Beacon 2.2 adds node-originated hourly activity (`/nodes/{id}/activity`)
over a 1h–720h range in Beacon 2.3; results draw on rollups plus the raw tail, so a
freshly migrated server may initially have sparse historical points while
migrations 062/063 re-roll the last three days. Node-originated observation
pages (`/nodes/{id}/observations`) use an observation-ID cursor but are
ordered by packet first-heard time then observation ID: the IDs are not
globally monotonic across pages. Preserve and reuse the exact nextCursor.

The 14 tools return a common envelope (`schemaVersion`, `status`:
Complete/Partial/AmbiguousEntity/NotFound/Unsupported/Unavailable,
`subject`, `query`, `data`, `evidence`, `coverage`, `sources`,
`limitations`, `warnings`, `nextActions`); text carries only status,
coverage, limitations and next actions. Domain absence is a successful
call, not a transport error. Ten embedded Agent Skills
(`crates/beacon-mcp/skills/*`, `skills/list`+`skills/get`, no directory
read) name only the 14 tools. Every task must work without Skills support.
MCP Apps are explicitly out of scope; do not advertise or implement the UI extension.
`completion/complete` serves prompt/resource-template args only (≤10,
honest `hasMore`); genuine identity ambiguity on a `2026-07-28`+ peer with
form elicitation yields stateless `input_required` with independent
revalidation, otherwise an ordinary ambiguous-entity fallback. Subscriptions
(`subscriptions/listen`) notify canonical URI changes only — `nodeUpdate`
covers `nodes/{id}` + `nodes/{id}/status`, `observerStatus` covers
`observers/{id}` + `observers/{id}/status`, traffic-gated packet/channel
hints optional; polling, telemetry, neighbors, traces, IATAs, regions,
server capabilities, docs and UI views are readable but have no live
support (see `docs/ai-first/13-subscriptions.md`).
The internal ws-ticket operation is used automatically by subscriptions.
Beacon 2.3 adds four public node polling/telemetry reads and a node poller
filter. Latest telemetry is capped locally with an explicit truncation flag;
history uses bounded ranges and trusted readings by default. Account APIs remain excluded from the public upstream allowlist. Explicit
OAuth personal-access opt-in permits two separately scoped account tools
(`beacon_atlas`, `beacon_alerts`) via the trusted broker's fixed delegated
read interface, with no account selector or native credential in Rust.
Explicit personal write opt-in permits only the four Atlas/Alerts mutations via the broker with corresponding read/write scopes and no retries. All other account endpoints, telemetry requests, public writes and admin routes remain excluded. OAuth never sends credentials to public Beacon GETs.
The frozen Swagger parity test checks supported query parameters.
Beacon 2.3.4 adds `broker.sources` (original MQTT broker names from 30-day observer history, unpaged; local limit only). Packet `brokers` is MQTT provenance, not RF hops. Sensor channels are optional averages, no backfill; channel 1 board, 2+ added sensors. `sensor.<field>` or `sensors` with optional `sensorChannel` selects node telemetry; no missing-to-zero conversion. `foreign` provenance is independent of trust. Null server assignment or claim does not exclude external/claimless readings. Use actual claim slots.free (max default 8, ceiling 32). REST polled semantics unchanged; alerts use a distinct 36h threshold and remain out of scope. See docs/beacon-2.3.4-sync.md.
Large server-side arrays without a cursor are truncated to the MCP limit
with pagination.hasMore=false and an explicit truncated flag.

Tool errors use the canonical codes `INVALID_ARGUMENT`, `NOT_FOUND`,
`DEADLINE_EXCEEDED`, `RESPONSE_TOO_LARGE`, `RESOURCE_EXHAUSTED`, `UNAVAILABLE`,
and `INTERNAL`. Public success text is a brief confirmation. Personal account
tools include their bounded, projected JSON envelope in text for MCP clients
without structuredContent support. Atlas replacement requires an exact explicit
removal list checked against a fresh authenticated GET before the PUT; revision
checks remain authoritative upstream.

## Configuration and deployment

`BEACON_BASE_URL` is mandatory (HTTP(S), no credentials/query/fragment).
`HOST` defaults to `0.0.0.0`, `PORT` to `3000`; `LOG_LEVEL` accepts
`fatal|error|warn|info|debug|trace|silent` and defaults to `info`.
At `info`, one structured line is emitted for every HTTP request to the
MCP root (`/`): HTTP method, sanitized MCP method/tool name (when provided
in the `Mcp-Method`/`Mcp-Name` headers), HTTP status and response-header
latency in milliseconds. Health/readiness probes are excluded. Older clients
without MCP headers are reported as `mcp_method=unspecified` rather than
buffering or inspecting their JSON body. Long-lived SSE streams are timed only
until their response headers, not until disconnection. HTTP 200 does not
guarantee tool-level success: an MCP result can carry `isError: true`.
Normal `rmcp` SDK INFO lifecycle chatter is suppressed; WARN/ERROR remains
visible. `LOG_LEVEL=debug` or `trace` explicitly restores verbose SDK logs.
Never include arguments, messages, packet data, user headers or query strings
in access logs.
`BEACON_TIMEOUT_MS` defaults to 10000 (100–120000),
`BEACON_STATS_TIMEOUT_MS` to 20000 (100–300000), and `SHUTDOWN_GRACE_MS`
to 10000 (100–60000). `BEACON_SUBSCRIPTIONS_ENABLED` defaults to true;
`BEACON_WS_URL` is an optional ws/wss URL ending in `/ws`, derived from the
Beacon origin otherwise. Stream limit and debounce defaults are 64 and
500 ms (ranges 1–1024 and 0–5000).

Subscriptions request a fresh `/api/v1/ws-ticket` before each `/ws`
connection; older servers returning 404 use a ticketless socket. The ticket
and socket must reach the same upstream instance when origin checks are
enabled. The listener validates the hello/subscribe handshake, limits frames
to 128 KiB, reconnects, debounces updates and sends URI-filtered MCP SSE
notifications. Legacy `resources/subscribe` is unsupported. Clients must
re-read resources and recreate streams after disruptions.

Build a local image only for development/CI verification; production deployment
must **pull a published image** from `ghcr.io/bjorkan/beacon-mcp`, never build on
the target host. Set `BEACON_MCP_IMAGE` to an immutable published SHA/digest
when using `compose.yaml`. The Dockerfile compiles for amd64, runs as
UID/GID 1000 with no application writes, and contains no development tools.
The Compose example drops capabilities, sets a read-only rootfs, no-new-
privileges, bounded memory/CPU/PIDs, rotates logs and terminates gracefully.
Terminate TLS at the reverse proxy; the gateway does not trust `X-Forwarded-*`.
The optional OAuth broker uses native TypeScript ESM (`.mts`), Node type
stripping and a locked development-only compiler. Run `cd broker && npm ci
--ignore-scripts --no-audit --no-fund && npm run typecheck && npm test`
before changing the broker. Keep the public Rust deployment independent.
Beacon-backed OAuth brokers support automatic CIMD and DCR; manual client
allowlists and registration tokens are not supported. Registered redirect
matching (including native loopback port flexibility), mandatory PKCE S256,
account authorization, user consent, grant isolation and bounded, DNS-pinned
public HTTPS metadata retrieval remain required. Do not fetch client-selected
remote resources except for the provider's metadata and JWKS flow; no
redirects, private-address targets, forwarded credentials or unbounded fetches.
OAuth mode requires the configured public Host, restricts Origin, and disables
long-lived subscriptions by default. Explicit Phase 2 opt-in permits bounded,
periodically revalidated POST SSE streams; standalone GET stays rejected.
Do not buffer subscription SSE streams in public mode.

## Release

Gateway `3.1.0` extends the AI-first major: exactly one server type, endpoint,
binary and image; 14 public tools in fixed order; optional explicitly scoped
personal reads and writes are separate; all 54 public reads preserved;
10 skills with tool-only fallback; no MCP Apps; no Tasks, Events,
Sampling, Roots, webhooks, replay, local accounts, persistence or permanent legacy
mode. Keep `Cargo.toml`, the Dockerfile OCI label, the upstream User-Agent
and `serverInfo.version` on the same version. Record releases in
`CHANGELOG.md`; migration, canary/smoke and rollback live in
`docs/ai-first/15-release-migration.md`. Publish a new immutable image only
after the full gates pass (`fmt`, `clippy -D warnings`, workspace tests
including the 119-scenario eval corpus (strict mock, public-wire parity),
12-test conformance (real model evaluation WAIVED by maintainer decision,
see `docs/ai-first/release-evidence.json`),
release build, `tests/container/run.sh`); production pulls a published
SHA/digest via `BEACON_MCP_IMAGE`, never builds on the host. Keep release
PRs Draft until green; never merge automatically and never release from a
partial stack. Single-hash mode is removed by contract:
`beacon_analyze_link` `{hash}`-only calls are rejected pre-upstream
(`unknown filter`); use `beacon_explore` `route.search` with explicit
`from`/`to` until a follow-up restores the mode (eval R-011/012/049/050
prove the workaround on the public wire).

The offline tests mock upstream REST/WebSocket behavior. Live checks against
`beacon.meshat.se` must remain small and read-only; do not print message or
packet contents or commit production smoke scripts. Keep stacked PRs buildable
and Draft until the complete test, container and CI gates pass; do not merge
automatically. An upstream outage produces a tool error, not an unhealthy
gateway or a runaway retry loop.
