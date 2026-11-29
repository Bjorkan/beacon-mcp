# AI-first R04 — Task-specific contracts and schema integrity

Refs #123, #127, epic #120. Base: `ai-first-fix/03-operation-parity` @ `b39b5d9`.
Findings: F01 (generic schemas, ignored args) + F07 (pagination/schema end-to-end).
Contract: `docs/ai-first/contracts/r04-expectation-contract.md`
(SHA-256 `a735a563c299a4d7cdbec2c6f566fd7b596fbe54a4dbd1747c49365e6f86b7bc`,
reproducible via `sha256sum docs/ai-first/contracts/r04-expectation-contract.md`).
Note: this hash pins the frozen expectation contract text, not the product
`unified-tool-definitions.json` (whose hash changes intentionally as schemas
are corrected).

Upstream pin unchanged: `v2.3.0`; no delta adopted.

## What changed

- `unified-tool-definitions.json`: replaced the 13× identical 23-prop bags
  with 13 distinct purpose-specific schemas (`additionalProperties:false`):
  capabilities `{detail}`; search `{id|name|pubkey|prefix + area + limit +
  sort/order/cursor/pageCursor/continuation}`; node/observer status
  `{id required + ranges}`; network `{area oneOf iata|iatas|region|regionId +
  scope + detail}`; polling `{id|area + limit + continuation}`; history
  `{source + id/area + window + metric + interval}`; analyze_network
  `{mode + area + window}`; analyze_link `{from/to/direction/hashes}`
  (single-hash removed); routes `{mode + iata/pathKey/tag/hash}`;
  compare `{iataA/B + nodeA/B + observerA/B + window}`; packets/messages
  `{area + window + type/channel + limit + continuation}`. No two tools share
  a property set; irrelevant fields are `INVALID_ARGUMENT` pre-upstream.
- `unified.rs` handlers now honor their contracts: network forwards area
  (`iata→iatas[]`, `iatas`, `region`, `regionId`; scope → explicit
  `Unsupported` until R06; argless → `INVALID_ARGUMENT`); packets forwards
  `iatas/region/regionId/scope/since/until/payloadType/routeType`;
  messages forwards `channelId/channelHash/area/window` with
  region-XOR-regionId and channel-XOR-channelHash enforcement;
  history gates `source` (only `nodeTelemetry` wired; others explicit
  `Unsupported`) and rejects `since/until` for node telemetry (range only)
  after legacy window validation; analyze_network gates `mode` (only
  `topNodes` wired, area forwarded); analyze_link single-hash removed
  (schema rejects `hash`; pair/hop → explicit `Unsupported` until R06);
  routes gates `mode` (search/trace → `Unsupported`); compare gates
  node/observer modes (→ `Unsupported`). No silent global/unfiltered results.
- `eval-scenarios.json`: R-039/040 (`beacon_packets` with `tag`) corrected
  from `Complete` to `INVALID_ARGUMENT` (tag is not a packets selector;
  historical permissive behavior retired).
- `analytics_tools` test: network_status now passes area (`{"iata":"ARN"}`)
  and asserts forwarding.
- `remediation_r01`: IATA test flipped to assert fix (query carries ARN);
  link test accepts schema rejection (`Unrecognized key`) or legacy
  (`unknown filter`).
- `remediation_r04` (new, 3 tests): schema distinctness + 3 irrelevant-field
  rejections; mutual exclusions; 5 deferred-mode `Unsupported` stubs.

## Acceptance

- Each task has distinct relevant inputs; irrelevant rejected pre-upstream
  with zero upstream hits (call-count proof).
- Every advertised prop either changes upstream trace/result or is explicitly
  rejected; `since/until` validated then forwarded (packets/messages) or
  honestly rejected (node telemetry) — never silently dropped.
- Output schemas bounded (`limit` 1–50, truncation rules from R03);
  domain/MCP errors per advertised shape.
- CI fails on contract drift (frozen JSON is the contract; tests assert
  distinctness + gating); tool names/order unchanged (14 fixed).
- Deferred modes explicitly `Unsupported` with blocker ref + `beacon_explore`
  next action until R05/R06; no fallback to global/unfiltered.

## Preserved / out of scope

Single binary/endpoint, 14 tools, 53 GETs via R03 adapter, budgets (R02),
redacted 5xx, no DB/auth. R05 owns resolver/status, R06 geo/routing,
R07 evidence, R08 discovery, R09 MRTR, R10 Apps, R11 evals. Release NO-GO.

## Gates

`fmt --check`, `clippy -D warnings`, `test --workspace` (47 ok), release
`build`, `container/run.sh`, `diff-check`, upstream `v2.3.0`.
