# AI-first 09 — Resources, links, and prompts

Refs #129, epic #120. Base: `ai-first/08-discovery` @ `cdafb5c`.
Status: additive; 14-tool catalog unchanged.

Upstream re-verified 2026-11-28: latest published release still `v2.3.0`
(tag `7370576c…` → `4c391b84…`, docs `6660c56b…`); no delta adopted.

## Resource catalog

Base 7 types preserved with identical URIs/ID rules: `nodes`, `observers`,
`packets`, `channels`, `traces`, `iatas`, `regions`.

New dynamic sub-resources (fresh live reads, never snapshots):
`nodes/{id}/status|polling|telemetry|neighbors` (→ Node/Polling/Telemetry/
Neighbors reads), `observers/{id}/status` (→ Observer), `iatas/{id}/network`
(→ IATA detail), `server/capabilities` (→ ServerInfo). Strict URI validation
(length, allowlists, canonicalization, no traversal/encoding/extra/query).

Static versioned docs: `beacon://docs/v1/{overview,tools,metrics,polling,
telemetry,routing,coverage,examples,operations}` via `resources/list`
(deterministic, immutable URIs, ~24h-safe). Live reads uncached.

`resources/list` serves the 9 static docs; `resources/templates/list` serves
14 templates (7 base + 7 new); `resources/read` fetches fresh per call
(budget/timeout/`Retry-After`/redaction reused; `INVALID_ARGUMENT` pre-upstream,
unknown well-formed IDs → `NOT_FOUND`).

## Links and embedded content

Unified tool results embed upstream data verbatim (embedded content) plus a
`data.links` array of canonical URIs (server/capabilities, docs, and per-call
entity sub-resources), all validated by `parse_uri`. Tool-only clients ignore
links and still receive full facts in text + structured data.

## Prompts

8 task prompts (`diagnose_node`, `diagnose_observer`, `investigate_polling`,
`analyze_battery`, `analyze_network`, `compare_regions`, `investigate_link`,
`review_route`) with optional human-readable selectors resolved at call time via
`beacon_search`; plus 3 legacy aliases (`beacon_node_diagnostics`,
`beacon_region_comparison`, `beacon_route_review`) referencing only current tools.
External text is untrusted data, never interpolated as instructions. All prompts
reference the 14-tool catalog; no removed tool names remain.
