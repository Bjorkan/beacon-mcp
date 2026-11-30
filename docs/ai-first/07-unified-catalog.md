# AI-first 07 — Unified 14-tool catalog (breaking cutover)

Refs #127, epic #120. Base: `ai-first/06-explore` @ `2be3b41`.
Status: BREAKING at tool-contract level; transport compatible.

Upstream re-verified 2026-11-28: latest published release still `v2.3.0`
(tag `7370576c…` → `4c391b84…`, docs `6660c56b…`); no delta adopted.

## Final catalog (exactly 14, fixed order)

`beacon_capabilities`, `beacon_search`, `beacon_node_status`,
`beacon_observer_status`, `beacon_network_status`, `beacon_polling`,
`beacon_history`, `beacon_analyze_network`, `beacon_analyze_link`,
`beacon_routes`, `beacon_compare`, `beacon_packets`, `beacon_messages`,
`beacon_explore`. Same names/shapes for all clients and upstream versions.
No profiles, aliases, or dynamic exposure.

## Old → new mapping (all 53 reads + 2 composites)

| Old tool(s) | New home |
|---|---|
| `beacon_get_server_info` | `beacon_capabilities` (+ live version) |
| `beacon_search_nodes`, `beacon_search_observers` | `beacon_search` (resolver + bounded upstream) |
| `beacon_get_node` + activity/neighbors/polling/telemetry | `beacon_node_status` (one MCP call) |
| `beacon_get_observer` + activity/telemetry | `beacon_observer_status` |
| `beacon_get_network_overview` (+ series/top-*) | `beacon_network_status`, `beacon_analyze_network`, `beacon_history` |
| `beacon_get_node_polling`, `beacon_get_node_poller`, `beacon_list_observer_directory` | `beacon_polling` |
| `beacon_get_node_activity`, `beacon_get_node_telemetry`, `beacon_get_observer_activity/telemetry`, `beacon_get_network_series` | `beacon_history` |
| `beacon_get_top_*`, `beacon_get_clock_drift/node_types/observation_stats/paths/payload_breakdown/radio_presets/scope_stats/signal_stats` | `beacon_analyze_network` |
| `beacon_search_routes`, `beacon_get_route_observations` (+ path stats) | `beacon_analyze_link`, `beacon_routes` |
| `beacon_list_routes`, `beacon_search_traces`, `beacon_get_trace`, `beacon_find_cross_iata_routes` | `beacon_routes` |
| `beacon_compare_observers`, `beacon_compare_regions` | `beacon_compare` |
| `beacon_search_packets`, `beacon_get_packet`, `beacon_backfill_packets`, `beacon_get_node_observations` | `beacon_packets` |
| `beacon_search_messages`, `beacon_backfill_messages`, `beacon_list_channels`, `beacon_get_channel`, `beacon_get_channel_messages` | `beacon_messages` |
| all 53 via validated args | `beacon_explore` (unchanged gateway) |

Old 55 names removed from discovery/dispatch; calling one returns clean
`INVALID_ARGUMENT` ("unknown Beacon tool"), no alias. Old JSON + fixtures stay
on disk as baseline (`baseline_inventory` still asserts 55 across the 6 files).

## Conventions and envelope

Common inputs: entity (`id/name/pubkey/prefix`), area (`iata/iatas`,
`region`/`regionId`, `scope`), time (`since/until/range`, validated, no silent
widening; effective windows returned), `metric`, `detail=summary/standard/full`,
`limit` (default 20, max 50), continuation tokens (max 2048, cross-op/cross-filter
rejected, exact cursor round-trip). Version gating: activity `>=2.2`,
polling/telemetry `>=2.3` → `Unsupported` with zero upstream calls.

Envelope: `schemaVersion`, `status` (Complete/Partial/AmbiguousEntity/NotFound/
Unsupported/Unavailable), `subject`, `query`, `data`, `evidence`, `coverage`,
`sources`, `limitations`, `warnings`, `nextActions`. Domain status separate from
MCP `isError`. Text fallback carries status/coverage/limitations/next action
(bounded 500 chars), never duplicates bodies. Transport errors (unreachable,
timeout, budget) stay `isError`; domain absence (`NotFound`) is a successful
call with explicit status.

## No fabrication

No link quality, reachability, battery SOC, duty-cycle, compliance, or health
scores. Advert ⇏ bidirectional link; neighbor ⇏ reachability; relay ⇏ delivery;
poll ⇏ live assignment; `online` = as-reported. Short hashes ambiguous;
segments ≠ full routes; counts ≠ observations; sparse = missing.

Rollback: previous immutable image (pre-cutover) remains deployable; this PR is
a draft until gates pass.
