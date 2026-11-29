# AI-first R01 — Honest baseline, defect register and release gates

Refs #121, #134, #135, epic #120. Base: `ai-first/15-release` @ `d20a5666968a14052e682a9ab8516b2a33d659b0`.
Finding: F12 (with reproduction pointers for F01, F02, F05, F06, F08, F11).
Contract SHA-256: `caa510d8b9385713521f6d993b55c78a6685cfce9d0101ab1db677a6b7e130a4` (`/tmp/opencode/r01/contract.md`).
Status: **NO-GO for production 3.0.0.** This stage corrects reporting only; product defects remain open.

Upstream re-verified 2026-11-29: latest published release still `v2.3.0`
(tag `7370576c…` → `4c391b84…`, docs `6660c56b…`); no delta adopted in R01.

## 1. What was corrected in R01

- `docs/ai-first/14-evals-gates.md` Results section now states explicitly:
  deterministic offline integration (106 preselected `tool`/`args` calls),
  **not** a model selection/answer eval; `rest_operation_coverage_is_complete`
  is a direct-`BeaconClient` allowlist check, **not** 53/53 public
  `beacon_explore.execute` parity; "191 suites" corrected to 191 test cases
  across 34 files.
- Historical 106 scenarios preserved unchanged as regression seeds.
  New `crates/beacon-mcp/tests/remediation_r01.rs` documents current buggy
  behavior as BLOCKED and proves a strict fail-closed fixture rejects what
  the old permissive fallback accepted.
- No production workflow fixed in R01. All P0 findings stay open and block
  release (see ledger below).

## 2. Coverage matrix (tool → mode → args → operation → fixture → assertion)

| MCP tool | Mode / args in tree | Upstream op(s) actually hit | Fixture | Assertion today | Honest status |
|---|---|---|---|---|---|
| `beacon_capabilities` | `{}` | `GET /api/v1/info`, `GET /api/v1/iatas` (partial) | eval mock generic | Complete | IMPROVE (R08: real caps) |
| `beacon_search` | `query/name/iata/prefix` (untyped) | `GET /api/v1/nodes`, observers | eval mock `Kalle` | candidates, no guessing | IMPROVE (R04/R05: typed selectors) |
| `beacon_node_status` | `id: UUID` only | `nodes/{id}`, `polling`, `telemetry`, neighbors | OK/AB6B/E500 | Complete, `evidence:[]` | FAIL F02/F05 (R05/R07) |
| `beacon_observer_status` | `id: UUID` | `observers/{id}`, telemetry | OBS | Complete | IMPROVE (R05) |
| `beacon_network_status` | `iata/region` advertised, **ignored** (`unified.rs:647-651` passes `Map::new()`) | `GET network overview` (global) | generic `ok:true` | Complete (wrong-area risk) | FAIL F01 (R06) |
| `beacon_polling` | `id` or directory | `nodes/{id}/polling`, `observers/directory` | E500→500 | 500→`NotFound` envelope | FAIL F06 (R05/R07) |
| `beacon_history` | node telemetry only | `nodes/{id}/telemetry` | `batteryMv` top-level (non-Beacon shape) | Complete | FAIL F02 (R06) |
| `beacon_analyze_network` | top-nodes only | `nodes` list | generic | Complete | FAIL F01 (R06) |
| `beacon_analyze_link` | `{hash}` only | none pre-upstream (`unknown filter`) | R-011/012/049/050 pin `INVALID_ARGUMENT` | error (broken) | FAIL F06 (R06) |
| `beacon_routes` | list only | `routes`, `traces` | `[]` | Complete | IMPROVE (R06) |
| `beacon_compare` | regions only | stats/overview | generic | Complete | FAIL F01 (R06) |
| `beacon_packets` | `hash`→`packet.get`, else search (limit only) | `packet.get/search` | unknown `ffffffffffffffff`→generic 200→`Complete` empty | Complete empty (should be `NotFound`) | FAIL F06 (R06/R07) |
| `beacon_messages` | limit+channel | `messages` search | generic | Complete | IMPROVE (R06) |
| `beacon_explore` | `list/describe/execute` generic raw adapter | any allowlisted GET (raw query build, guessed IDs) | `explore_gateway.rs` generic `ok:true` | `{data,key}` (not unified envelope) | FAIL F04/F07 (R03) |

53-operation registry: 53 keys exist and are reachable via direct client
(`rest_operation_coverage_is_complete`), but **not** proven via public
`beacon_explore.execute` with non-default filters/limits/cursors and
negative cases. Claim remains **UNVERIFIED** until R03.

106-scenario corpus: `eval-scenarios.json` holds 106 entries (R-001…R-106);
runner `eval_regression.rs:195-265` reads preselected `tool`/`args` and
checks substring `contains`/`absent`. This is deterministic integration,
**not** model tool-selection or answer-completeness. Model A/B (≥100
scenarios, SV/EN, ≥3 trials, blind scoring, ≥95% bars) remains **BLOCKED**
until R11.

Test counts (measured): `cargo test -- --list | grep -c ": test$"` = **191
test cases** across **34 files** in `crates/beacon-mcp/tests/`
(7 `eval_conformance` + 3 `eval_regression` included). Prior "191 suites"
wording was wrong.

## 3. Defect reproductions (all on Base SHA, preserved as BLOCKED)

| ID | Repro command / fixture | Observed (buggy) | Required (R-stage) |
|---|---|---|---|
| F01 ignored IATA | `remediation_r01::r01_ignored_iata_documents_global_query` — MCP `beacon_network_status {"iata":"ARN"}` vs capturing mock | upstream query has no `ARN` | R06: query must contain `ARN`, else fail |
| F02 named status | `eval_regression.rs:331-345` uses known `id: OK`, never `SE-JKG-UGORptr-AB6B`; `unified.rs:271-433` UUID returns `resolved:true` without lookup | name not resolved in one call | R05: name→verified node+telemetry+poller in one MCP call |
| F05 empty evidence | `remediation_r01::r01_empty_evidence_documents_placeholder` — `beacon_node_status {"id":OK}` | `evidence:[]` (`unified.rs:50-82`) | R07: nonempty typed evidence |
| F06 polling 500 | `remediation_r01::r01_polling_500_documents_false_notfound` — `beacon_polling {"id":E500}` | `NotFound` envelope | R05/R07: `Unavailable`/`isError` |
| F06 unknown packet | `remediation_r01::r01_unknown_packet_documents_empty_complete` — `beacon_packets {"hash":"ffffffffffffffff"}` | `Complete` empty (permissive mock generic 200) | R06/R07: `NotFound` on real 404 |
| F06 broken link | `remediation_r01::r01_broken_link_documents_unknown_filter` — `beacon_analyze_link {"hash":"aabbccdd"}` | `INVALID_ARGUMENT: unknown filter` pre-upstream | R06: from/to segment evidence or explicit unsupported |
| F08 fake Apps | `remediation_r01::r01_apps_render_fixture_as_live` — read 5× `ui://beacon/v1/*` | HTML contains `FIXTURE` + `LIVE` on load | R10: no fixtures, real `tools/call` render only |
| F11 metrics | `remediation_r01::r01_metrics_cardinality_documents_growth` — 2000 distinct unknown names | one key per name in `BTreeMap` (`server.rs:810-872`, `metrics.rs:18-42`) | R02: fixed `unknown_tool` bucket |
| F04/F07 expert | `explore_gateway.rs:25-98` generic `ok:true`; `rest_operation_coverage` direct-client only | raw `{data,key}`, no unified envelope | R03: single canonical adapter, 53/53 via public MCP |
| F12 eval | runner ignores `prompt`, `batteryMv` top-level, `assigned.poller` shape, fallback 200 | 106/106 pinned incl. known defects | R11: real model A/B BLOCKED until then |

Negative controls (must fail on unfixed tree, pass after fix) are encoded in
`remediation_r01.rs` as documenting assertions today; R02–R11 flip each into
a required passing test. Strict fail-closed mock proof:
`r01_strict_mock_rejects_unmatched` — unmatched path/method/query returns
fail-closed 500 and fails the test if accepted (old fallback `:144-145`
returned 200 `ok:true`).

## 4. Release blocker ledger (R01 exit: all open → NO-GO)

| Finding | Severity | Owner stage | Status in R01 |
|---|---|---|---|
| F01 generic schemas / ignored args | P0 | R04 (+R06) | BLOCKED |
| F02 resolver / role-aware status | P0 | R05 | BLOCKED |
| F03 budgets/caps/cancellation off-path | P0 | R02 | BLOCKED |
| F04 expert not validated parity | P0 | R03 | BLOCKED |
| F05 evidence/coverage placeholders | P0 | R07 | BLOCKED |
| F06 routing/status mapping | P0 | R06/R07 | BLOCKED |
| F07 pagination/schema not end-to-end | P0 | R03/R04 | BLOCKED |
| F08 Apps fixture as LIVE | P0 | R10 | BLOCKED |
| F09 MRTR/completion no candidates | P1 | R09 | BLOCKED |
| F10 resources/discovery/protocol | P1 | R08 | BLOCKED |
| F11 metrics cardinality | P0 | R02 | BLOCKED |
| F12 eval/test quality | P0 gate | R11 (R01 scaffolds) | BLOCKED |

Release rule: `remediation_r01::r01_release_is_not_ready_while_blockers_open`
asserts this ledger is non-empty and therefore the tree is **NOT releasable
as 3.0.0**. Normal `cargo test` stays green; this explicit gate reports
NO-GO until every P0 (and agreed P1) row is closed by its owner stage with
independent PASS on exact SHA.

## 5. CI / release automation verified

- `.github/workflows/ci.yml`: `test` (fmt, check, clippy `-D warnings`,
  `cargo test --all-features`, release build) + `container`
  (`tests/container/run.sh`) run on every PR. `publish-image` runs **only**
  on `push` to `main` or `v*` tags (`if: push && (main || v*)`), needs
  `container`. Intermediate `ai-first-fix/*` branches do **not** publish;
  no automatic merge/tag/deploy in this runbook. Maintainer must keep
  production on last immutable image until final R12 aggregate gate passes.
  R01 preserves ordinary gates and adds no auto-publish path.

## 6. Preserved invariants / out of scope for R01

Single binary/endpoint, fixed 14 tools in fixed order, no aliases; 53 public
GETs reachable; no auth/DB/persistence/Events/webhooks/Tasks/Sampling/Roots;
WS ticket internal; read-only GET allowlist; redacted errors; no payload
logging; no Beacon changes; 10 skills / 5 views retained in count; 106
prompts preserved as seeds; upstream pin `v2.3.0` unchanged in R01.
