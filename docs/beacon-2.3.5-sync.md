# Beacon Server v2.3.5 synchronization

Target: [v2.3.5](https://github.com/MeshCore-Beacon/beacon-server/releases/tag/v2.3.5), published 2026-12-16T00:15:45Z. Annotated tag 36f6374e3a6667cb5ef53490d24abb2831f53948 resolves to d4d5d3b327f399ef2fc76b318d249c697ea8168f. Previous pin d67ab0c7a9d9b8e7c41375a41cc0a4fd0cbc23af. Vendored Swagger copied from the immutable commit (blob e4b4c44fd4a2272de44875a529c247f0d3f4858c).

- 57 public read operations, unchanged 14 public MCP tools. Three new reads are exposed through beacon_explore list/describe/execute. Existing GET query schemas unchanged. Advanced statistics authorization routes are excluded, as are all accounts, admin and writes.
- node.reach: UUID id, hours 1–72, optional maxHops 1–63. Only uniquely attributable first-hop flood packets; straight-line observer distances, not present reachability.
- route.carriers: fromIata/toIata arrays of 1–10 IATA codes per side, hours 1–72, limit 1–30 (default 15); ranks relays on observed flood adverts. No failover inference.
- route.crossings: sideA/sideB arrays of 1–20 IATA codes, hours 1–72; sampled traffic and partially resolved paths, not all radio paths. Both area operations require disjoint sides, normalize uppercase and serialize comma-separated codes. No continuation for these unpaged objects.
- Upstream polling additions: pollKey, pollKeyVerified, signalMissing, strippingBrokers, access, keyMode, latestReadingRequested; observer brokers add stripsSignal, MeshMapper repeater adds range. Preserve sparse fields, distinguish verified key from trust and requested readings from assignment. The polling workflow preserves upstream objects; regression tests cover true, false and unknown requested/verified states. Output schemas document the new fields. Review live behavior before release.

## Verification

Draft only. CI must pass formatting, Clippy, workspace tests and container checks. No release, deploy, or real-model claim. Versioned documentation v3 is advertised; v1 and v2 remain immutable. The gateway release number remains unchanged until a separate release decision.

Expensive expert analysis has a 25-second MCP deadline, at most two upstream attempts and one concurrent attempt; the configurable upstream stats timeout still applies. Wire tests exercise exact GET paths and normalized query parameters, pre-network validation and HTTP 422 preservation.

## Task-oriented integration

- beacon_node_status: explicit includeReach with reachHours/maxHops, alongside ordinary diagnostics. Older server yields visible unsupported section; no default fan-out change.
- beacon_routes: carriers (fromIata/toIata) and crossings (sideA/sideB), each separately bounded. beacon_analyze_network interArea uses disjoint sideA/sideB (1–10 each), the crossings read plus A→B and B→A carrier reads, preserves separate populations and partial failures. No implicit summing, failover or RF range inference.
- beacon_compare metric=reach: two UUIDs, identical trailing hours/hop cap, independent actual windows, no forced telemetry or ranking. Existing compare modes unchanged. beacon_analyze_link remains a hop-pair query, not overloaded with first-hop geographic reach.
- beacon_capabilities reports tri-state analysis support derived from serverVersion; unknown version allows actual reads. Older releases skip unsupported task analyses. beacon_observer_status reports broker stripping/non-stripping/unknown counts, and polling text distinguishes key verification, requested vs own vs unknown and missing RSSI/SNR. MeshMapper range stays separate from Beacon reach.
- Explicit task analyses: 30s/8 attempts/3 concurrent; includeReach companion: 30s/8,14,20 attempts by detail, 4 concurrent. Existing global caps, per-request physical attempt evidence, cancellation, stats timeout and direct expert path remain in force.

### Upstream implementation details

The released `db/node_reach.go` reads whole hours (since rounded down) and seeds at most 5000 newest packets through areas near the node; all shared hash widths are excluded. Notes report sample truncation or unavailable attribution. The farthest-observer list is limited to 100 placed, non-mobile observers. Missing hash widths or observer positions are not proof of absent traffic. `db/route_carriers.go` filters located senders by nearest area, reads at most 5000 adverts/60000 paths, and its truncated flag reflects the path cap, so false is not completeness. `db/route_crossings.go` reads at most 2000 newest both-side packets, may reduce the sample further, and reports distinct share denominators. Preserve notes, actual windows, hash sizes, truncation and ambiguity rather than infer delivery or RF range. MeshMapper direct discovery and first-hop wardriving sample percentiles are separate measured datasets; neither is Beacon's historical reach endpoint.
