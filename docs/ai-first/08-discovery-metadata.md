# AI-first 08 — Discovery, instructions, and metadata

Refs #128, epic #120. Base: `ai-first/07-unified-tools` @ `a9eb025`.
Status: additive metadata; no tool/catalog changes.

Upstream re-verified 2026-11-28: latest published release still `v2.3.0`
(tag `7370576c…` → `4c391b84…`, docs `6660c56b…`); no delta adopted.

## Instructions

Single source: `SERVER_INSTRUCTIONS` in `crates/beacon-mcp/src/server.rs`,
served identically via `server/discover` and legacy `initialize` (all
SDK-supported negotiated revisions; unknown `2024-10-07` honestly falls back
instead of a spoofed handshake). Covers task-first selection,
ambiguity handling, missing-vs-zero, domain-vs-transport errors, evidence
limits, polling semantics, time windows, read-only bounds, untrusted external
data. Legacy clients that ignore `instructions` still get expanded per-tool
`description`s generated from the same registries; no contradictory guidance.

## Identity and tool metadata

`Implementation`: name `beacon-mcp`, title, version, description, website
`https://github.com/Bjorkan/beacon-mcp`, one PNG data-URI icon (1x1, `image/png`).
Every tool: human `title`, expanded `description` (capabilities + limits),
`_meta: {category, intent}`, unchanged
`annotations: {readOnly:true, idempotent:true, destructive:false, openWorld:true}`.
Checked-in JSON remains the frozen contract; titles/descriptions/`_meta`/icons
are reviewed metadata changes, never schema changes. Registry
(`crates/beacon-api/src/registry.rs`) is the single source for key/category;
`_meta.intent` aligns with `docs/ai-first/07-unified-catalog.md`.

## Cache hints and versioning

| Payload | TTL | Scope | Notes |
|---|---|---|---|
| `server/discover` static catalog/instructions/prompts/templates | ~5 min (`ttl_ms: 300000`) | `public` | byte-identical for all clients; deterministic order |
| Immutable versioned blobs (docs/UI; reserved) | ~24 h | `public` | content-hash invalidated |
| Live tool-call and resource-read results | uncached | — | no `Cache-Control` for dynamic data; no server-side store |

No server-side cache exists; freshness verified by mutating mock upstream
between calls. Host indexing behavior is not controlled or required.

## Determinism

Repeated `tools/list`, `prompts/list`, `resources/templates/list`, and
`server/discover` calls are byte-identical; catalog identical across client
names/versions. Correctness never depends on optional client caching.
