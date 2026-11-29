# AI-first 14 — Evals, conformance, and regression gates

Refs #134, epic #120. Base: `ai-first/13-subscriptions` @ `ffa46dc`.
Status: additive; 14-tool catalog and 53-operation registry unchanged
(frozen JSON untouched; counts asserted, not edited).

Upstream re-verified 2026-11-29: latest published release still `v2.3.0`
(tag `7370576c…` → `4c391b84…`, docs `6660c56b…`); no delta adopted.

## Corpus: 106 SV/EN scenarios, fixed mock upstream

Fixture: `crates/beacon-mcp/tests/fixtures/eval-scenarios.json` (106 entries,
each `R-001…R-106` with lang, phenomenon, prompt, tool, args, expectation,
`maxUpstreamCalls`). Runner: `tests/eval_regression.rs` drives every scenario
through the real MCP surface (`tools/call` over HTTP against the real router
with a fixed axum mock), so schema validation, domain validation, envelope
semantics, and error mapping are all exercised — never the workflow layer
alone. Deterministic offline: no network, no bodies printed, fixed fixtures.

Phenomenon coverage (SV+EN pairs unless noted):

| Phenomenon | n | What is scored |
|---|---|---|
| ab6b-polling | 6 | Polling omission stays explicit (`assigned: null`), telemetry present, unknown node → NotFound |
| ambiguous | 10 | Name search lists candidates, never invents UUIDs; retest with same cursor works statelessly |
| uuid-mismatch | 8 | Node↔observer conflation refused; malformed/traversal IDs → INVALID_ARGUMENT, zero upstream |
| stale-live | 6 | Status honest; online is as-reported; unknown hash → empty Complete, no guessing |
| partial-failure | 10 | 500/429/503 shapes; single retry then answer; validation vs envelope errors |
| counters-gaps | 8 | Missing ≠ 0; sparse buckets; counterSpanSecs; no SOC/health scores |
| directional | 6 | Advert direction only; neighbors ≠ reachability (see known defect below) |
| routes | 6 | Segments not paths; invalid pathKey rejected; compare honesty |
| pagination | 12 | limit bounds (0/51 rejected pre-upstream); truncation honest; same-cursor retest |
| malicious | 10 | Script/traversal/oversize/control/odd-hash inputs rejected or safely encoded |
| flags-detail | 6 | detail levels, scope/date validation, polling overview |
| unsupported-client | 6 | Same tasks complete via plain tools (no skills/apps/MRTR needed) |
| one-call | 4 | Unambiguous status in one MCP call |
| iata-region | 8 | Network/analyze/messages/capabilities across areas |

Scoring: primary tool + complete answer when data exists; equivalent tool
sequences accepted (assertions are on envelope status/fields, never on trace).
No fabricated measurements, pollers, SOC scores, or reachability claims —
`absent` assertions pin the forbidden strings per scenario.

## Conformance (`tests/eval_conformance.rs`, 7 tests)

- Cross-replica determinism: identical `structuredContent` on two independent
  gateways (no shared state) for node status, search, capabilities.
- Cancellation: 400 ms upstream with 60 ms budget → DEADLINE_EXCEEDED, no hang.
- Limits/injection/SSRF: limit 0/51, absolute-URL IDs, oversized names,
  control-char prompt args rejected pre-upstream; scope traversal safely
  URL-encoded; credential/query/fragment base URLs refused at config parse.
- Legacy wire: SDK-unknown `2024-10-07` honestly falls back to a supported revision (no spoofed handshake), no `subscribe:true`; modern
  discover advertises the fixed surface.
- Observability without leakage: `metrics::snapshot()` carries per-tool
  calls/errors/latency only; asserted free of argument substrings.

## Observability

`crates/beacon-mcp/src/metrics.rs`: process-local aggregate counters
(calls, errors by canonical code, latency sum/max per tool), recorded in
`server::call_tool` for validation rejections and tool outcomes. By
construction it receives only the tool name, a duration, and an optional
canonical code — arguments, bodies, headers, and query strings cannot enter.
No export endpoint, no persistence; snapshots are for tests and local
diagnosis.

## Cost and reduction report (enforced by the runner, not printed)

- Per scenario: ≤ stated `maxUpstreamCalls` (1–7 depending on fan-out;
  `beacon_node_status` reads 5 upstream sources).
- Whole corpus: total upstream calls < 6×106, total upstream bytes < 10 MB,
  wall < 120 s — asserted every run.
- Catalog reduction: 53 public REST operations (frozen registry, 100%
  exercised by `rest_operation_coverage_is_complete`) served through 14 MCP
  tools (plus 2 composite helpers); operation reach intact.

## Model-dependent eval (separate from offline CI)

Offline Rust CI is the required gate and is fully deterministic. Any
model-judged run is informational: record model name/version, settings
(temperature, top-p, max tokens), trial count ≥ 3 with seeds, per-scenario
pass/fail sheet, and variance. Not run in this PR; no model output is
committed as a CI requirement.

## Known failures and uncertainties (calibrated, not hidden)

1. **`beacon_analyze_link` single-hash path is broken in this tree.**
   Unified passes `{hash}` but `beacon_search_routes` allows only
   `iata/iatas/from/to/limit` (`routing_tools.rs: fields`), so every call
   fails with `INVALID_ARGUMENT: unknown filter` before any upstream fetch.
   R-011/012/049/050 pin this behavior. Link analysis remains available via
   `beacon_explore` `route.search` with explicit `from`/`to`. Fix is out of
   scope for PR14; a fix PR must update these four scenarios.
2. `beacon_packets` with unknown 16-hex hash returns `Complete` with empty
   data (not `NotFound`) — R-029/030 pin this; missing is shown as empty.
3. `beacon_network_status` does not strictly validate IATA (XX → Complete
   via stats overview) — R-069/070 use `beacon_search` for the strict path.
4. `beacon_search` passes `scope` through as an encoded query (no traversal
   possible) — R-075/076 pin safe passthrough, not rejection.
5. Upstream 500 on `beacon_polling` surfaces as a `NotFound` envelope with
   the message preserved, while `beacon_node_status` surfaces 500 as an
   `UNAVAILABLE` tool error — both pinned (R-031/032 vs R-037/038).
6. Sparse-activity windows, non-monotonic observation IDs, and reconnect
   loss remain inherent upstream uncertainties (see PR13 docs).

## Results

`eval_regression`: 106/106 deterministic preselected-call scenarios pass
(integration only — runner drives stored `tool`/`args`, never model
selection; see R01 honest baseline `16-r01-honest-gates.md`). This is **not**
a model tool-choice or answer-completeness score and must not be reported as
one. `rest_operation_coverage_is_complete` exercises 53/53 operations via
direct `BeaconClient::request` (allowlist reachability), **not** via public
MCP `beacon_explore.execute` — full public parity remains unverified until
R03. `eval_conformance`: 7/7. Full workspace suite: 191 test cases across 34
files (not "191 suites"). Seed baseline `01-eval-baseline.md` EVAL-01..06
unchanged and referenced, not rewritten. Release: **NO-GO** — findings
F01–F12 remain open (R01 ledger); intermediate merges must not be read as
stable 3.0.0 approval.
