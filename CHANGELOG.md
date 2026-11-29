# Changelog

All notable changes to the Beacon MCP Server gateway. Upstream Beacon Server
pins are recorded separately (`vendor/UPSTREAM.md`); gateway releases below
track the gateway's own MCP contract.

## [3.0.0] — AI-first unified release

Breaking major version. The 55-tool surface is replaced by exactly 14 tools
in fixed order; there are no aliases and no compatibility shim layer.

- 14 tools: `beacon_capabilities`, `beacon_search`, `beacon_node_status`,
  `beacon_observer_status`, `beacon_network_status`, `beacon_polling`,
  `beacon_history`, `beacon_analyze_network`, `beacon_analyze_link`,
  `beacon_routes`, `beacon_compare`, `beacon_packets`, `beacon_messages`,
  `beacon_explore`. All 53 public REST GET operations remain reachable
  (unified tools plus validated `beacon_explore` operation keys).
- Common envelope with `status` (`Complete`, `Partial`, `AmbiguousEntity`,
  `NotFound`, `Unsupported`, `Unavailable`); domain absence is a successful
  call, transport failures stay `isError`.
- 10 embedded Agent Skills (`skills/list`, `skills/get`, no directory read)
  and 5 embedded MCP App views (`ui://beacon/v1/*`,
  `text/html;profile=mcp-app`) with tested tool-only fallback.
- `completion/complete` for prompt/resource-template args (≤10 suggestions,
  honest `hasMore`); stateless MRTR `input_required` with form elicitation
  on `2026-07-28`+ peers, ordinary fallback otherwise.
- Ephemeral live subscriptions: `nodeUpdate` → `nodes/{id}` +
  `nodes/{id}/status`, `observerStatus` → `observers/{id}` +
  `observers/{id}/status`, opt-in packet/channel hints; polling, telemetry,
  neighbors, traces, IATAs, regions and the rest stay readable without live
  support. No replay, no persistence, no MCP Events.
- Aggregate-only observability (per-tool calls/errors/latency; no arguments
  or bodies). 119-scenario bilingual eval corpus (strict production-shaped
  mock, public-wire parity) plus conformance gates are part of CI; model
  selection is measured only by the opt-in A/B harness (BLOCKED without
  provider access, never fabricated).
- Upstream pin unchanged: Beacon Server `v2.3.0`
  (`4c391b849ade3e35884315126d61a468d51b24a6`), docs `6660c56b…`.

Known limitations (carried, not fixed here): `beacon_analyze_link`
single-hash mode is removed by contract — `{hash}`-only calls are rejected
pre-upstream (`unknown filter`); use `beacon_explore` `route.search` with
explicit `from`/`to` (eval R-011/012/049/050 prove the workaround).
`beacon_network_status` accepts lax IATA input (validated search is the
strict path). Upstream 500 surfaces as `Unavailable` (never nonexistence),
429 as `RESOURCE_EXHAUSTED`, 503 without `Retry-After` takes one jittered
retry. See `docs/ai-first/14-evals-gates.md` and
`docs/ai-first/15-release-migration.md`.
