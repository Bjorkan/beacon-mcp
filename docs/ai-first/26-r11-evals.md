# AI-first R11 — Historical implementation record

**Maintainer decision:** Real model evaluation is WAIVED / OUT OF SCOPE. No provider, judge, or model-performance report is required. The removed harness below is historical context only; do not reintroduce a blocking provider gate.
MCP Apps have been withdrawn from scope.

Refs #121, #133, #134, epic #120. Base: `ai-first-fix/10-real-mcp-apps` @ `56a8e39`.
Finding: F12 (eval corpus proves nothing about models; stale mocks/expectations).
Contract: `docs/ai-first/contracts/r11-expectation-contract.md`
(SHA-256 recorded at commit; reproducible via `sha256sum`).

Upstream pin unchanged: `v2.3.0`; no delta adopted.

## What changed

- Mock honesty (`tests/support/eval_mock.rs`, new shared module): strict
  fail-closed (unmatched → explicit 404, never a 200 fallback), production
  shapes per the vendored OpenAPI document (`NodePolling`, `NodePoller`,
  `NodeTelemetry` points, `PacketPage`, `StatsOverview`, observer companions,
  `/info` with the null-minimums quirk, explicit `/poller` reads).
- Corpus re-pins (`fixtures/eval-scenarios.json`, 106 → 119): unknown packet
  and unknown route → `NotFound` (absence, never empty-Complete); single-hash
  `analyze_link` scenarios converted to the documented `beacon_explore`
  `route.search` from/to workaround (genuinely invalid hashes stay
  `INVALID_ARGUMENT`); new seeds for explore describe/list/execute,
  completion (prefix + honest non-enumeration), MRTR collision/missing/unique
  prompts, discover/tools-list/resources kinds, `textAbsent` prose-vs-JSON
  pins, and `equivalent` sequences (`beacon_explore` accepted where honest).
- Runner (`tests/eval_regression.rs`): `kind` dispatch (tool/discover/
  tools-list/resources/completion/prompt), explore envelopes count as
  Complete on clean `resultType: complete`, per-kind zero-upstream assertions,
  `textAbsent` checks; `rest_operation_coverage_is_complete` replaced by
  `public_wire_parity_53_with_filters_and_negatives` — 53/53 through public
  `beacon_explore.execute` with non-default filters/limits/path IDs/windows,
  cursor flow, and negatives (unknown op, traversal/limit/wrong-field args,
  tampered continuation) with zero-upstream rejection.
- `result.rs` honesty fix: unpolled nodes read "polling unassigned" (was
  "polling assigned" whenever the section existed); R-001 pins the wording.
- Real model A/B: WAIVED by maintainer decision (historical harness removed; no provider/judge required, nothing fabricated).
- Conformance (`tests/eval_conformance.rs`, 7 → 12): budgets incl.
  retries/resolution/completion, abort-vs-timeout distinction, 2000-name
  fixed bucket, cross-replica stateless MRTR retry + garbage-state rejection,
  offline extension/protocol matrix (proprietary hosts UNVERIFIED).
- Fixture hygiene: `fixtures_contain_no_live_egress_or_secrets` (no live
  hosts/bodies/credentials in committed fixtures).
- R01 baseline re-pinned (119 seeds, strict-mock marker, public-wire note).
- Docs: `14-evals-gates.md` rewritten, `26-r11-evals.md` (this file).

## Acceptance

- AC1: deterministic corpus honest (real model evaluation WAIVED, nothing fabricated).
- AC2: all 106 original scenarios re-pinned to post-R02–R10 behavior; defect pins corrected.
- AC3: 53/53 on the public wire with filters + negatives.
- AC4: load/security/conformance offline; cross-replica statelessness proven.
- AC5: fixtures synthetic-only; live checks uncommitted by rule + test.

## Preserved / out of scope

Single binary/endpoint, 14 tools order, 53 GETs, read-only, no DB/auth,
budgets (R02), redacted 5xx. Product behavior changes limited to the
`result.rs` assignment-wording fix. Proprietary-host behavior UNVERIFIED.
R12 release untouched. Release readiness uses deterministic technical gates only.

## Gates

`fmt --check`, `clippy -D warnings`, `test --workspace`, release `build`,
`container/run.sh`, `diff-check`, upstream `v2.3.0`.
