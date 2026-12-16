# Changelog

All notable changes to the Beacon MCP Server gateway. Upstream Beacon Server
pins are recorded separately (`vendor/UPSTREAM.md`); gateway releases below
track the gateway's own MCP contract.

## [Unreleased]

- Integrate v2.3.5 historical reach, directional carriers and crossings into task tools; preserve partial outcomes, version support and explicit analysis budgets. Add broker signal-stripping diagnostics and reach comparison without increasing the tool catalog.

- Synchronize with Beacon Server v2.3.5; 57 allowlisted public reads, same 14 MCP tools. Expert operations node.reach, route.carriers, route.crossings; add v3 documentation while retaining immutable v1/v2. Preserve new polling and broker metadata.

- Return structured JSON and text without automatic MCP `resource_link`
  attachments, avoiding separate file-materialization prompts in ChatGPT.
  Preserve canonical `data.links`, explicit resource discovery and reads,
  subscriptions and all 14 tool definitions. No configuration change required.

## [3.1.0] — Beacon Server 2.3.4 synchronization

- Pin the latest published server release `v2.3.4` at `d67ab0c7a9d9b8e7c41375a41cc0a4fd0cbc23af`; vendor exact Swagger.
- 54 public GET operations (new `broker.sources`), same 14-tool catalog and 10 Skills.
- Per-channel sensor metric/ID filtering in `beacon_history`; preserve channel identity, missing values, IAQ accuracy and upstream-derived power. No backfill or fabricated measurements.
- Distinguish managed assignment, foreign claims, claimless local pollers, signing and read provenance. Preserve all new polling/packet DTO fields.
- Expose tri-state sensor support from live `/info`; update embedded skills, prompts and versioned docs (v1 retained, v2 advertised).
- No auth, writes, Apps or model-provider evaluation. Existing deterministic regression and security gates preserved.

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
  with tool-only fallback. MCP Apps are excluded from the release.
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
  mock, public-wire parity) plus conformance gates are part of CI; real
  model evaluation is WAIVED by maintainer decision (no provider or judge
  required, never fabricated).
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
