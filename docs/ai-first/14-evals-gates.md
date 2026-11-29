# AI-first 14 — Evals, conformance, and regression gates (R11)

Refs #121, #133, #134, epic #120. Base: `ai-first-fix/10-real-mcp-apps` @ `56a8e39`.
Status: corpus re-pinned to post-R02–R10 behavior; real model evaluation WAIVED by maintainer decision (no provider/judge, out of scope).

Upstream re-verified 2026-11-29: latest published release still `v2.3.0`
(tag `7370576c…` → `4c391b84…`, docs `6660c56b…`); no delta adopted.

## Corpus: 119 SV/EN scenarios, strict production-shaped mock

Fixture: `crates/beacon-mcp/tests/fixtures/eval-scenarios.json` (119 entries:
106 original + 13 R11 harness/completion/prompt/explore seeds, each with lang,
phenomenon, prompt, tool, args, expectation, `maxUpstreamCalls`; `kind` selects
the runner path: `tool` (default), `discover`, `tools-list`, `resources`,
`completion`, `prompt`). Runner: `tests/eval_regression.rs` drives every
scenario through the real MCP surface (`tools/call`, `server/discover`,
`tools/list`, `resources/list`, `completion/complete`, `prompts/get` over HTTP
against the real router with a strict fail-closed axum mock), so schema
validation, domain validation, envelope semantics, and error mapping are all
exercised — never the workflow layer alone. Deterministic offline: no network,
no bodies printed, fixed fixtures. The mock serves only production-shaped
payloads per the vendored v2.3.0 OpenAPI document (`NodePolling`
`{polled,poller,standbys,latestReadingAt}`, `NodePoller`
`{claim,readings24h,targets}`, `NodeTelemetry` `{interval,points:[…]}`,
`PacketPage`, `StatsOverview`, `ObserverActivity/Telemetry`, top-nodes array,
`/info` with null minimums); unmatched path/method/query is an explicit 404,
never a 200 fallback.

R11 re-pins (all verified against corrected contracts, never celebrated bugs):
unknown packet hash → `NotFound` "packet unknown" (R-029/030); unknown route
key → `NotFound` "route unknown" (R-055/056); single-hash `analyze_link`
scenarios converted to the documented `beacon_explore` `route.search`
from/to workaround (R-011/012/049/050); genuinely invalid hashes stay
`INVALID_ARGUMENT` (R-053/054). New seeds cover `beacon_explore` describe/
list/execute, completion (IATA prefix + honest non-enumeration), MRTR
collision/missing/unique prompts, discover/tools-list/resources kinds, and
text-parity pins (`textAbsent`: prose summaries must not smuggle raw JSON keys).
Equivalent sequences accepted via optional `equivalent` arrays
(`beacon_explore` for polling/history/packets/network reads).

## Conformance (`tests/eval_conformance.rs`, 12 tests)

- Cross-replica determinism: identical `structuredContent` on two independent
  gateways (no shared state) for node status, search, capabilities.
- Cancellation: 400 ms upstream with 60 ms budget → DEADLINE_EXCEEDED, no hang.
- Client abort distinct from HTTP timeout: pre-cancelled token fails as a
  transport error, never a deadline claim.
- Budgets cover retries, MRTR resolution and completion (≤12 attempts,
  <100 KB incl. `/info` + search + completion paths).
- Unknown-name cardinality: 2000 distinct unknown tool names stay in the
  fixed bucket, zero per-name metric growth.
- Stateless MRTR retry across replicas: collision fallback from replica A
  carries verified candidates; fresh replica B resolves the canonical retry
  directly; garbage client-echoed state is rejected pre-upstream.
- Extension/protocol matrix (offline cells): `ui` + `skills` extensions,
  14 tools, 5 `ui://` views, tool-only fallback. Proprietary hosts and live
  peers stay UNVERIFIED.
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

- Per scenario: ≤ stated `maxUpstreamCalls` (0–7 depending on fan-out and
  kind; zero-upstream kinds assert zero calls).
- Whole corpus: total upstream calls < 6×119, total upstream bytes < 10 MB,
  wall < 120 s — asserted every run.
- Catalog reduction: 53 public REST operations (frozen registry, 100%
  exercised through public `beacon_explore.execute` with non-default
  filters/limits/path IDs/windows by `public_wire_parity_53_with_filters_and_negatives`,
  plus error/negative cases with zero-upstream rejection) served through 14
  MCP tools (plus 2 composite helpers); operation reach intact.

## Real model evaluation (WAIVED — maintainer decision, out of scope)

Real model A/B evaluation is **WAIVED / OUT OF SCOPE** by explicit maintainer decision. No provider, judge, model-performance report, or 95% bar is required for release. Nothing is fabricated and no PASS is claimed. The deterministic 119-scenario corpus, 53/53 public-wire parity, and 12-test conformance are the release gates. Historical harness files (`scripts/eval-model-ab.py`, `tests/eval_model_ab.rs`, `28-real-model-gate.md`) have been removed; do not reintroduce a blocking provider gate. See `docs/ai-first/release-evidence.json`.

## Known failures and uncertainties (calibrated, not hidden)

1. **`beacon_analyze_link` single-hash mode is removed by contract.**
   `{hash}`-only calls fail `INVALID_ARGUMENT: unknown filter` pre-upstream;
   R-011/012/049/050 now pin the documented `beacon_explore`
   `route.search` from/to workaround (which returns segment evidence).
   Genuinely invalid hashes stay rejected (R-053/054).
2. `beacon_network_status` does not strictly validate IATA (XX → Complete
   via stats overview) — R-069/070 use `beacon_search` for the strict path.
3. `beacon_search` passes `scope` through as an encoded query (no traversal
   possible) — R-075/076 pin safe passthrough, not rejection.
4. Upstream 500 on `beacon_polling` surfaces `Unavailable`, while
   `beacon_node_status` surfaces 500 as `UNAVAILABLE` tool error — both pinned
   (R-031/032 vs R-037/038) per the R07 taxonomy.
5. R11 fixed an honest-wording bug: `result.rs` reported "polling assigned"
   whenever the polling section existed, including unpolled nodes (AB6B now
   reads "polling unassigned").
6. Sparse-activity windows, non-monotonic observation IDs, and reconnect
   loss remain inherent upstream uncertainties.
7. Real model evaluation: WAIVED by maintainer decision (out of scope); proprietary-host behavior UNVERIFIED.

## Results

`eval_regression`: 119/119 deterministic scenarios pass (integration only —
tool kinds drive stored `tool`/`args`, never model selection; see R01 honest
baseline `16-r01-honest-gates.md`). This
is **not** a model tool-choice or answer-completeness score and must not be
reported as one. `public_wire_parity_53_with_filters_and_negatives` exercises
53/53 operations via public MCP `beacon_explore.execute` with non-default
filters plus negatives. `eval_conformance`: 12/12. Full workspace suite green. Seed baseline
`01-eval-baseline.md` EVAL-01..06 unchanged and referenced, not rewritten.
Release readiness is determined by deterministic technical gates only (real model evaluation WAIVED); intermediate
merges must not be read as stable 3.0.0 approval until those gates pass.
