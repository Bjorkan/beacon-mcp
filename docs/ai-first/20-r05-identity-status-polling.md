# AI-first R05 — Real resolver, role-aware status and polling

Refs #124, #125, #127, epic #120. Base: `ai-first-fix/04-typed-tool-contracts` @ `076b307`.
Findings: F02 (no one-call identity/status) + F05 interim (empty evidence).
Contract: `docs/ai-first/contracts/r05-expectation-contract.md`
(SHA-256 recorded at commit; reproducible via `sha256sum`).

Upstream pin unchanged: `v2.3.0`; no delta adopted.

## What changed

- `beacon-domain/src/identities.rs`: `NodeId::as_uuid()` /
  `ObserverId::as_uuid()` accessors (additive; no behavior change).
- `unified.rs` search: live bounded resolver. UUID syntax validated
  pre-upstream; existence + type verified via `node.get` then
  `observer.get` (unknown → `NotFound`, never `resolved:true` ghost).
  Full pubkey accepted by shape; `prefix` validated then searched via
  `pubkeyPrefix`. Exact names resolved against `node.search` +
  `observer.search` in parallel (limit 11 to detect truncation), exact
  case-insensitive match only, area-narrowed, verified by `get`;
  0 → `NotFound`, 2–10 → `AmbiguousEntity` with ≤10 candidates, 11th hit →
  truncation coverage. Suffixes never treated as key prefixes.
- `node_status`: `id` OR exact `name` (+ optional `iata`); names resolve
  live to verified canonical UUID. Detail tiers with observable behavior:
  `summary` (default) = get+polling+telemetry, `standard` adds
  activity+neighbors+poller, `full` honors max ranges/limits; companions
  genuinely parallel; redundant neighbor read removed from summary.
  `activityRange/telemetryRange/neighborLimit` honored. Cross-type UUIDs
  rejected (`INVALID_ARGUMENT`), genuine absence → `NotFound`.
  Interim evidence: per-section `{op,detail,fetchedAt,status}` on every
  success path; coverage carries battery note when trusted reading present.
- `observer_status`: `id` OR exact `name`; companions
  `observer.get` + telemetry + **activity** (new) in parallel; same
  cross-type discipline; interim evidence.
- `polling`: `id` branch reads `node.polling` + `node.poller`
  (claim/targets/slots/standbys, e.g. Fagerslätt) in parallel; fault
  mapping fixed (`404→NotFound`, rate-limit/5xx→`Unavailable`, never
  outage-as-nonexistence); partial preservation. Directory branch forwards
  `limit/area` filters (membership still not equated with assignment).
- `history`: all five sources wired — `nodeTelemetry` (range only),
  `observerTelemetry`, `nodeActivity`, `observerActivity`
  (range/interval/until), `series` (area + explicit since/until) — with
  endpoint-appropriate validation; unknown source → `Unsupported`.
- Schemas: `node_status`/`observer_status` accept `name` (+`iata`);
  `id` no longer solely required (handler enforces id-or-name).
- `eval-scenarios.json`: 12 scenarios corrected to honest statuses —
  Kalle searches → `AmbiguousEntity`, cross-type UUIDs →
  `INVALID_ARGUMENT`, polling-500 → `Unavailable`, script-name search →
  `NotFound`. Max-budget headers kept.
- `remediation_r01`: polling-500 flipped to `Unavailable`, evidence test
  asserts nonempty, poller 500 added to mock.
- `remediation_r04`: history-series stub test flipped (series wired in R05).
- `remediation_r05` (new, 5 tests): named one-call with poller+battery,
  UUID verification + cross-type + ambiguity + no-match, poller
  targets + fault mapping, detail-level observable differences, observer
  role + history sources.

## Acceptance

- `beacon_node_status {"name":"SE-JKG-UGORptr-AB6B","detail":"standard"}`
  returns verified node UUID + type, node object, `node.poller`
  claim/targets, latest trusted reading, telemetry battery + uptime in one
  MCP call; UUID/full-key/`prefix` repeat the same identity.
- Name collision → `AmbiguousEntity` + bounded candidates; truncated sets
  disclosed; wrong-type UUIDs → `INVALID_ARGUMENT`; unsatisfiable
  area+name → `NotFound`; never guessed.
- Repeater/observer/poller fixtures prove path selection; old/disabled
  servers → `Unsupported` via real `/info`; detail/range options differ
  observably; no redundant reads in summary.
- Companion partial failures preserve valid sections (`Partial`); 404 vs
  429 vs 503/500 distinct; physical attempts incl. resolver+`/info` counted.
- Trusted responses carry nonempty evidence + text-usable measurements;
  full typed model lands in R07.

## Preserved / out of scope

Single binary/endpoint, 14 tools order, 53 GETs via R03 adapter, budgets
(R02), redacted 5xx, no DB/auth. R06 owns geo/history correctness, link,
routes, packets, messages, compare; R07 evidence model + text + links; R08
discovery; R09 MRTR; R10 Apps; R11 evals. Release NO-GO.

## Gates

`fmt --check`, `clippy -D warnings`, `test --workspace`, release `build`,
`container/run.sh`, `diff-check`, upstream `v2.3.0`.
