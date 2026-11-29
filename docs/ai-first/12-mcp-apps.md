# AI-first 12 — Embedded MCP Apps

Refs #132, epic #120. Base: `ai-first/11-completion-mrtr` @ `b6b032e`.
Status: additive; 14-tool catalog unchanged.

Upstream re-verified 2026-11-29: latest published release still `v2.3.0`
(tag `7370576c…` → `4c391b84…`, docs `6660c56b…`); no delta adopted.

## What shipped

Five static views embedded in the binary via `include_str!`, served as
versioned immutable `ui://beacon/v1/*` resources with
`text/html;profile=mcp-app`. No separate deployment, no extra image.

| View | URI | Primary tool | Host allowlist |
|---|---|---|---|
| Node Dashboard | `ui://beacon/v1/node-dashboard` | `beacon_node_status` | status, search, capabilities |
| Telemetry Explorer | `ui://beacon/v1/telemetry-explorer` | `beacon_history` | history, search, capabilities |
| Network Topology | `ui://beacon/v1/network-topology` | `beacon_network_status` | network_status, search, capabilities |
| Route Inspector | `ui://beacon/v1/route-inspector` | `beacon_routes` | routes, search, capabilities |
| Polling Overview | `ui://beacon/v1/polling-overview` | `beacon_polling` | polling, search, capabilities |

Design follows beacon-web (`MeshCore-Beacon/beacon-web@dev`, cloned to
`/tmp/beacon-web` during implementation): dark-first dense desktop tokens
(`--palette-bg-base #09090B`, surface `#111114`, raised `#1A1A1F`, border
`#27272A`, primary `#3B82F6`, green `#22C55E`, warn `#EAB308`, danger
`#EF4444`), 13px system type with 12px mono tables, sticky uppercase
headers, sortable/selectable rows with left-border selection, FilterBar-like
toolbar (search + bounded selects + Apply/Clear), DetailPanel key/value
grid, EmptyState/Skeleton/error states, IATA chips, live badge, beacon-ring
logo pulse (disabled under `prefers-reduced-motion`). Formatting mirrors
`lib/formatters.ts`: uppercase 8-hex, local + UTC timestamps, SNR
good/mid/bad, compact k/M/B counts, radio `915 MHz · SF11 · 250 kHz`,
per-day rates. No framework, no external fonts — system stacks only, so
the CSP can stay `default-src 'none'`.

## Official metadata (verified `rmcp 3.10.0`)

- Server advertises `extensions: {"io.modelcontextprotocol/ui": {}}`
  (generic `ExtensionCapabilities` map; `enable_extensions_with` before the
  feature toggles per typestate; SEP-1865 `ext-apps` stable `2026-01-26`).
  Verified against `model/capabilities.rs` server/client examples.
- Clients negotiate `ui` with `mimeTypes: ["text/html;profile=mcp-app"]`;
  clients without it get the ordinary tool fallback (documented, tested).
- Association (R10, SEP-1865): resources carry `_meta`
  (`ui: {csp, permissions, domain, prefersBorder}`) on each `ui://` listing;
  tools that render a view carry `_meta`
  (`ui: {resourceUri, visibility: ["model", "app"]}`). No invented wire
  shapes. Host behavior is verified with a spec-conformant mock host
  (headless Chromium harness, `remediation_r10.rs`); proprietary-host
  behavior stays `UNVERIFIED` until executed.

## Security

Per-bundle static scan (tested): strict CSP
(`default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline';
img-src 'none'; connect-src 'none'; base-uri 'none'; form-action 'none'`),
zero `http://`/`https://`, no `fetch(`/`XMLHttpRequest`/`WebSocket`, no
`innerHTML` (all rendering via `textContent`), no `cdn`/`analytics`, no
`password`/`secret`/`token` strings. Host interaction only via
spec-conformant JSON-RPC 2.0 over `postMessage` (`ui/initialize`,
`tools/call`, `resources/read` outbound; `ui/notifications/tool-result`,
`tool-input`, `tool-cancelled` inbound; hand-rolled `BeaconBridge`, no SDK)
with an in-bundle `ALLOWED_TOOLS` check (read-only tools only) and
`toolCallId` stale-drop. Malicious names render as inert text. No fixtures
in production bundles; initial feed badge is honest `WAITING`, never `LIVE`.

## States and honesty

Each view ships loading skeletons, empty, error, and partial states with
`role="status"`/`aria-live` and accessible labels. Uncertainty is explicit:
units (mV, C), windows (`[since,until)` vs inclusive-`until` traces),
gaps-as-gaps, short-hash collisions, advert direction vs reachability,
neighbor lists are not reachability, assignment vs live claim,
polled-means-stored-reading. Non-UI text + structured results unchanged;
tool-only clients complete every task.

## Tests

`crates/beacon-mcp/tests/mcp_apps.rs` (7): listing shape (5 URIs, MIME,
spec `_meta` csp/permissions/domain/prefersBorder, no legacy tool/version),
tool `_meta` (`ui: {resourceUri, visibility}`), read round-trip
byte-identical + unknown rejected, CSP/primitive scan (bridge tokens,
no `FIXTURE`/ad-hoc dialect/hard `LIVE`/`ARN`, `WAITING` initial),
allowlist audit, malicious-name inertness, extension advertised + tool
fallback. `crates/beacon-mcp/tests/remediation_r10.rs` (3): shared-bridge
byte-identity + no-fixture protocol tokens, spec metadata + fixed 14-tool
order, headless-Chromium mock-host roundtrip per view (handshake, two
distinct envelopes, stale drop, hostile inert, Apply path; skips cleanly
with no browser binary). `resources_prompts.rs` discovery counts updated
as reviewed contract change (14 resources: 9 docs + 5 views; 15 templates).
