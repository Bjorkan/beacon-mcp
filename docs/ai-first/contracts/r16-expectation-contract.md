# Expectation Contract — R16 (directional analysis, scope filtering and failure taxonomy)

PR: Bjorkan/beacon-mcp#TBD (`ai-first-fix/16-analysis-semantics`)
Base branch: `ai-first-fix/15-parameter-pagination`
Base SHA: d3c1f8c3e189a381ec6120fa1356514ca676e993 (PR #165 head, approved PASS + green CI 46310746538)
Head SHA (candidate): TBD — R16 PR head to be recorded at gate validation; all ACs bind that exact SHA
Issues: #124 #125 #127 (directional/scoped-analysis semantics) + #134 (failure classification); epic #120 context. All left open, never closed by this PR
Upstream: MeshCore-Beacon/beacon-server v2.3.0 pinned (tag `7370576c2dbae965883556dbbf0f6c9fb1b56403` → commit `4c391b849ade3e3588431526d61a468d51b24a6`, docs `6660c56b2dbae965883556dbbf0f6c9fb1b56440`, published 2026-11-28)
Spec: MCP 2026-07-28 (legacy served back through 2024-11-05; 2024-10-07 honest negotiation only)
Gateway: 3.0.0 (AI-first unified catalog; upstream pin unchanged)

## Purpose

Land R16 as the analysis-semantics remediation on top of d3c1f8c without
reopening decided scope (Apps removed, real-model WAIVED, 14 tools fixed,
53 public GETs via allowlisted expert gateway). The PR must prove: (a)
`beacon_analyze_link` treats `out`/`in`/`either` as three distinct modes —
`out` = A→B, `in` = B→A, `either` = both upstream reads with per-direction
evidence; (b) `beacon_network_status` with a `scope` isolates the requested
scope when upstream data permits and otherwise reports an honest limitation —
never a broader area overview presented as scope-specific; (c)
`beacon_polling` (id path) evaluates all section outcomes before choosing a
top-level status — a 404+transport mix never establishes nonexistence, and
rate-limit/deadline/cancel/unavailable stay distinguishable. PR stays Draft;
no merge/tag/publish/deploy.

## Scope (in scope)

- `beacon_analyze_link` directional fix (`unified.rs::analyze_link`):
  `out` queries `route.search from=A to=B`; `in` queries `from=B to=A`;
  `either` issues BOTH upstream reads (bounded budget, two counted calls),
  keeps evidence entries separate per direction
  (`routes/search from=A to=B` + `routes/search from=B to=A`), returns
  per-direction data (never merged into one ambiguous list), Partial when
  exactly one direction fails, preserves hash-collision and route-coverage
  uncertainty in coverage/limitations.
- `beacon_network_status` scope isolation (`unified.rs::network_status` +
  `extra_tools.rs::beacon_get_scope_stats`): verify upstream `/stats/scopes`
  semantics from the vendored contract (no `scope` query param; area filters
  only; filtered-out scopes listed with zero counts; empty region → empty
  array); filter the returned array locally to the requested scope name with
  exact case-sensitive match; missing scope vs zero-count scope distinct;
  truncated scope arrays honest (`truncated:true`, no fake cursor);
  limitation text when isolation is impossible; never present the area
  overview as scope-specific.
- `beacon_polling` failure taxonomy (id path, `unified.rs::polling` +
  `envelope.rs::SectionStatus` + `section_status`/`call_mapped` mapping):
  evaluate BOTH section outcomes (`node.polling` + `node.poller`); any
  transport-side outcome (Timeout/Unavailable/BudgetExhausted, i.e.
  429/503-with-or-without-Retry-After/cancel/deadline/5xx) alongside a 404
  forces Partial-with-usable-data or Unavailable — never NotFound; preserve
  usable partials with per-section evidence; keep
  unsupported/disabled/temporary distinct (explicitly-disabled polling,
  pre-2.3 → Unsupported; rate-limit → RESOURCE_EXHAUSTED surfaced, never
  silently retried on Retry-After; deadline/cancel → DEADLINE_EXCEEDED).
- Regression tests that fail on base d3c1f8c (at least one per area, new
  `remediation_r16.rs` or extensions): asymmetric-route 3-mode test, scope
  multi-scope/missing/truncation tests, exhaustive mixed-error matrix test.
  Tests assert on upstream queries received by the mock (hit counters +
  query strings) and on envelope `status`/`evidence`/`coverage`/`limitations`.
- Transversal: failure taxonomy, security (allowlist, bounds, no secret/body
  logging), deterministic evals green, docs/protocol/upstream coherence.

## Explicit non-goals (must NOT happen in this PR)

- No implementation by the planner; this file is a frozen contract only.
- No architecture rewrite: no new server type/endpoint/binary/image, no new
  persistence/session/DB/cache layer, no Events webhooks/replay/outbox,
  no Tasks/Sampling/Roots.
- No re-introduction of MCP Apps, UI extension, ui:// resources, mcp-app mime,
  host harness, or `_meta`-carried UI state.
- No real-model evaluation: no provider/judge/temperature/trial harness,
  no 95% bar, no committed secrets, no score fabrication, no PASS claim
  (WAIVED stays WAIVED).
- No merge, no ready-for-review, no tag, no publish, no deploy, no auto-merge;
  PR stays Draft on a partial stack.
- No history rewrite of the stacked branches; base stays d3c1f8c.
- No upstream adoption: pin stays v2.3.0; latest-release resolve-tag→commit +
  handler/DTO compare is read-only evidence, never a silent vendored-document
  overwrite.
- No closing of epic #120 or issues #124 #125 #127 #134 from this PR.
- No new persistent state, auth, DB, arbitrary-host proxy, or Beacon changes.

## Frozen architecture (regression floor, do not renegotiate)

One server type/endpoint/binary/image; exactly 14 MCP tools in fixed order
(`beacon_capabilities`, `beacon_search`, `beacon_node_status`,
`beacon_observer_status`, `beacon_network_status`, `beacon_polling`,
`beacon_history`, `beacon_analyze_network`, `beacon_routes`,
`beacon_compare`, `beacon_packets`, `beacon_messages`, `beacon_explore`);
53 public REST GETs reachable (ws-ticket internal only); 10 skills with
tool-only fallback (`crates/beacon-mcp/skills/*`, `skills/list`+`skills/get`,
no directory read); no Tasks/Events/Sampling/Roots/webhooks/replay/auth/
persistence; stateless read-only GET allowlist
(`crates/beacon-api/src/client.rs` `Operation` enum only); lists default 20,
reject above 50; one jittered retry only for transient/502/503/504 without
`Retry-After`; 5xx messages redacted; no packet/message bodies, auth headers,
upstream bodies, stack traces, or env values in logs or metrics; access log
carries method/tool/status/latency only; toolchain 1.99.1.

## Deficiencies (base d3c1f8c → to-fix in R16; observed vs hypothesis marked)

D1 `either` is the same operation as `out`. Observed on base
(`unified.rs:2310-2326`): only `"in"` swaps the pair
(`(eff_from, eff_to) = if direction == "in" { (to, from) } else { (from, to) }`);
`"either"` falls into the `else` arm identical to `"out"`. A single counted
call follows (`2336-2340` `route.search`), with a single evidence entry
(`2354-2358` `routes/search from={eff_from} to={eff_to}`). Hypothesis on
user-visible harm (unexecuted, near-certain by code read): an asymmetric
route pair (A→B segments exist, B→A empty) returns identical data for
`direction:either` and `direction:out`, silently dropping the reverse
direction. No current test pins 3-mode distinctness (R06
`r06_link_pair_and_direction` pins out vs in only, never `either`).

D2 No per-direction evidence or partial for `either`. Observed on base
(`unified.rs:2342-2399`): one `data` blob, one `Complete` envelope, one error
branch. A 404 on the single read yields `NotFound`; a transport fault yields
`Unavailable`; there is no state representing "A→B ok, B→A timed out".
Hypothesis (unexecuted): a one-direction outage on an `either` call is
reported as total absence or total outage, discarding the usable direction.
Fix must keep two evidence entries, per-direction data keys, and Partial when
exactly one direction fails — while preserving the frozen uncertainties
(hash collisions ambiguous, segments ≠ full routes, advert ≠ bidirectional
proof, `2348`/`1094`).

D3 `scope` is joined but not isolated. Observed on base
(`unified.rs:1559-1610`): the scope join builds `smap` from
`["iatas","region","regionId","iata"]` only (`1564-1569`) — the requested
scope name is never sent (correctly: upstream `/stats/scopes` has no `scope`
query param, only `iatas`/`iata`/`regionId`/`region`/`since`; verified
`vendor/beacon-openapi.yaml:7901-7935`). The full returned array is then
stored verbatim as `doc["scopeStats"]` (`1607`) with no local filtering to
the requested name, no case-sensitivity handling, no missing-vs-zero
distinction, and no truncation flag (scope stats is an unpaged `Shape::Array`
via `extra_tools.rs:342-355`, which does truncate — but `network_status`
ignores that pagination signal). Observed consequence: a caller asking for
`scope:"#bc"` receives the whole scope array (or the whole area's scopes)
presented as the answer. Upstream semantics the implementation must pin
(read-only, from the vendored contract `7903-7911`): with area filters, only
manually-configured/imported matching scopes are listed and remain listed
with zero counts; an empty region returns an empty array. Missing (name
absent from a complete array) vs zero (name present with zero counts) vs
truncated/empty-region (cannot tell) must stay distinct. Scope names are
case-sensitive (`1621` coverage already states this; the filter must not
normalize case). The `beacon_network_status` description in
`unified-tool-definitions.json:511` still calls scope-filtering "a deferred
mode (Unsupported until R06)" while the code performs the join — stale prose
that R16 must reconcile (either description or behavior, matrixed).

D4 `beacon_polling` id-path status is first-section-wins. Observed on base
(`unified.rs:1726-1783`): `first_status`/`first_message` record only the
first failing section (`1736-1739`, iteration order polling-then-poller);
when `data` is empty the envelope is `NotFound` iff `first_status ==
NotFound` (`1756-1769`), else `Unavailable`. A combined 404 (polling) + 503
(poller) therefore returns `NotFound` — the confirmed defect: a transport
fault plus an absence is reported as proven nonexistence. Observed mapping
gap (`unified.rs:220-229` `section_status`): `ResourceExhausted → Unavailable`
(rate-limit collapses into generic unavailable),
`InvalidArgument → Unknown`, `ResponseTooLarge → Unavailable`; only
`NotFound`/`Timeout` survive distinctly, and `call_counted` cancel/deadline
(`175-194`) surface as `DeadlineExceeded → Timeout`. There is no exhaustive
evaluation of both sections and no unsupported/disabled/temporary split on
the id path (the directory path has none either). Hypothesis (unexecuted):
429+404, timeout+404, and cancel+404 mixes all collapse to `NotFound` on base
whenever the 404 section is evaluated first. R16 must evaluate all section
outcomes: any Timeout/Unavailable/BudgetExhausted among sections blocks
`NotFound`; usable partials stay `Partial` with per-section evidence
(`1740-1748` pattern extended); explicit-disable/pre-2.3 stays `Unsupported`;
rate-limit/deadline/cancel propagate as errors (`RESOURCE_EXHAUSTED` /
`DEADLINE_EXHAUSTED`), never as absence.

D5 Residual R06/R15 test gaps (observed by grep over
`crates/beacon-mcp/tests/`): no `either`-issues-two-reads test; no
multi-scope fixture (R06 mock returns a single `{"scopes":[...]}` object at
`remediation_r06.rs:72-74`, not the real array shape); no 404+503 mixed
polling test; no scope case-sensitivity or missing-vs-zero test. R16 must add
them; at least one must demonstrably fail on base d3c1f8c (prior-failure
proof).

## Acceptance criteria (all must hold on exact R16 head SHA; TBD at validation)

AC1 Three modes differ on asymmetric routes. With a mock serving A→B
segments non-empty and B→A empty (then the reverse), `direction:out`
returns only the A→B evidence/query, `direction:in` only the B→A
evidence/query, and `direction:either` issues BOTH upstream
`routes/search` reads in one MCP call (mock asserts `from=A&to=B` AND
`from=B&to=A` hit counters ≥1) with two separate evidence entries and
per-direction data. Failure path: `either` equals `out` data, single
upstream hit, or merged evidence → FAIL.

AC2 Partial when one direction fails. `either` with one direction ok and the
other 404/429/503/timeout returns `Partial` (never `NotFound` on a transport
mix, never `Complete` hiding the failure), keeps the usable direction's data
+ `ok` evidence, and records the failed direction with its outcome, query,
and message. Both directions 404 → `NotFound`; both transport-failed →
`Unavailable` (or propagated rate-limit/deadline error per taxonomy).
Failure path: usable direction discarded, or 404+503 → `NotFound` → FAIL.

AC3 No segment/bidirectional overclaim. Coverage/limitations on every
`analyze_link` envelope still state: segments trimmed to span (never full
routes), short-hash collisions ambiguous, advert ≠ bidirectional-link and ≠
current reachability. `either` with results in one direction only must not
claim a bidirectional link. Failure path: bidirectional claim from
single-direction evidence, or uncertainty text removed → FAIL.

AC4 Scope isolated when data permits. With a mock `/stats/scopes` array
containing ≥2 scopes with distinct counts, `beacon_network_status`
`{area + scope:"#name"}` returns only the requested scope's entry (exact
case-sensitive match) under a scope-specific key, with evidence pointing at
`stats/scope:{name}` (or equivalent per-direction entry) and sources naming
both `stats.overview` and `stats.scope_stats`. The area overview is never
presented as the scope value. Failure path: whole array echoed as the scope
answer, or area overview standing in for scope → FAIL.

AC5 Missing vs zero vs unknown honest. Requested scope absent from a complete
(non-truncated) array → explicit missing-scope outcome (limitation text, no
zero fabrication; `NotFound` or `Partial`-with-limitation per the frozen
taxonomy, matrixed — but never `Complete` with invented zeros). Requested
scope present with zero counts → reported as zero with that evidence (never
"missing"). Truncated array or empty-region array → limitation stating
isolation is unverifiable (never a definitive missing claim). Scope case
variants (`#BC` vs `#bc`) do not match. Failure path: missing reported as
zero, zero reported as missing, case-insensitive match, or truncated array
reported as definitive → FAIL.

AC6 Exhaustive mixed-error matrix on polling. A matrix test covers at minimum
{404, 429, 503-with-Retry-After, 503-without, timeout, cancel} ×
{404, ok} across the two sections (`node.polling`, `node.poller`): any case
with ≥1 transport-side outcome (429/503/timeout/cancel/5xx) and no usable
section data → NOT `NotFound` (`Unavailable`, or propagated
`RESOURCE_EXHAUSTED`/`DEADLINE_EXHAUSTED` for rate-limit/deadline/cancel per
existing propagation rules); any case with one section ok → `Partial` with
both evidence entries and the usable data preserved; both-404 → `NotFound`;
explicitly-disabled/pre-2.3 → `Unsupported` with zero polling reads intact.
Failure path: any 404+transport mix → `NotFound`, usable section dropped, or
retry on `Retry-After` → FAIL.

AC7 No temporary-as-absence anywhere in R16 paths. Unknown well-formed
ids/pairs remain `NotFound` only when every attempted read returned 404 (or
empty-search success per R06); 429 → `RESOURCE_EXHAUSTED`, 503 with
`Retry-After` → `DEADLINE_EXHAUSTED` without immediate retry, other 5xx
redacted → `Unavailable`; outage → tool error (`isError`), gateway stays
healthy, no runaway retry. Unsupported (unknown mode/source) vs Disabled
(explicitly-disabled polling) vs temporary stay distinct in status +
evidence. Failure path: conflation, retry on `Retry-After`, redacted-message
leak, or outage-unhealthy gateway → FAIL.

AC8 All specialist operations stay accessible. 53/53 public-wire parity via
`beacon_explore.execute` with filters/limits/cursors/path-ids and error
negatives stays green (`public_wire_parity_53_with_filters_and_negatives`
or its R16 successor); frozen discovery JSONs still match served
`tools/list` on both protocol versions (any R16 description change is
mirrored in served output); old-55-names rejection and no-public-ws-ticket
hold. Failure path: any op reachable only via direct client, any ignored
explore filter, any old-name alias → FAIL.

AC9 Deterministic evals green (R01–R15 re-check). 119-scenario corpus passes
bounded-cost on the strict fail-closed mock; 12/12 conformance green;
R14/R15 pins green (incl. continuation two-page-distinct, window pins, param
matrix); no live egress or secrets in fixtures; every prior R keeps at least
one pinned regression test green. Failure path: any scenario red, any mock
fallback-200, any live egress → FAIL.

AC10 Docs / protocol / upstream coherence. AGENTS.md, README index, docs
14/15/26/27, R15/R16 contracts consistently state: Apps removed, model
WAIVED, 119 strict-mock corpus, 53/53 parity, 12-test conformance, gateway
3.0.0, upstream v2.3.0 triple (tag→commit→docs), proprietary hosts
UNVERIFIED; 2024-10-07 gets honest negotiation, never a spoofed handshake;
2024-11-05 oldest served; 10 skills listed with zero ui://, tool-only
fallback green; `beacon_network_status` scope prose reconciled with behavior
(D3); upstream latest-release resolve-tag→commit + handler/DTO compare
recorded as read-only evidence (this contract header), no adoption. Failure
path: stale prose, version drift (Cargo vs Dockerfile label vs User-Agent
`beacon-mcp/3.0.0` vs serverInfo vs footer), silent vendored-doc overwrite
→ FAIL.

AC11 Full gates on exact SHA. On a clean detached worktree at the recorded
R16 head SHA with this frozen contract: `cargo +1.99.1 fmt --all -- --check`,
`cargo +1.99.1 clippy --workspace --all-targets --locked -- -D warnings`,
`cargo +1.99.1 test --workspace --locked`,
`cargo +1.99.1 build --workspace --release --locked`,
`tests/container/run.sh`, `git diff --check`, plus `gh pr checks` green for
the exact head SHA. Any red gate → FAIL; any gate not run on the exact SHA
→ BLOCKED (not PASS).

## Required tests (pinned toolchain 1.99.1, exact R16 head SHA TBD)

```sh
cargo +1.99.1 fmt --all -- --check
cargo +1.99.1 clippy --workspace --all-targets --locked -- -D warnings
cargo +1.99.1 test --workspace --locked
cargo +1.99.1 build --workspace --release --locked
tests/container/run.sh
git diff --check
```

Targeted evidence (re-run in gate validation; names illustrative — R16 must
provide at least one regression test per AC1/AC2/AC4/AC5/AC6, new or extended):

```sh
cargo +1.99.1 test -p beacon-mcp --test eval_regression --locked
cargo +1.99.1 test -p beacon-mcp --test eval_conformance --locked
cargo +1.99.1 test -p beacon-mcp --test release_gates --locked
cargo +1.99.1 test -p beacon-mcp --test agent_skills --locked
cargo +1.99.1 test -p beacon-mcp --test resources --locked
cargo +1.99.1 test -p beacon-mcp --test remediation_r16 --locked   # NEW: direction + scope + taxonomy pins
cargo +1.99.1 test -p beacon-mcp --test parity --locked            # 53-op + truncation
cargo +1.99.1 test -p beacon-mcp --test explore_gateway --locked  # expert gateway
```

Fixtures: `crates/beacon-mcp/tests/fixtures/eval-scenarios.json`
(119 scenarios incl. R-011/012/049/050 route.search from/to workaround) plus
R16 additions: asymmetric route pair (A→B non-empty / B→A empty and reverse)
with per-leg hit counters; `either` one-leg-404 and one-leg-503 fixtures;
multi-scope `/stats/scopes` array (≥2 scopes, distinct counts, one zero-count
scope) + missing-scope + truncated-array + case-variant fixtures; polling
mixed-error matrix fixtures (404×{429, 503±Retry-After, timeout, cancel},
ok×{404, 503}, both-404, disabled/pre-2.3) with hit-counter + upstream-query
assertions. Expected: all listed targets green, zero upstream calls on every
pre-upstream rejection, bounded `maxUpstreamCalls` per scenario, mock asserts
on received upstream queries (both `from/to` legs for `either`; no scope
query param sent; exact scope-name filter applied locally).

## PASS / FAIL / BLOCKED definitions

- PASS: every AC1–AC11 holds with observed command output on the exact
  recorded R16 head SHA in an isolated worktree; this contract frozen
  (SHA-256 below) before any implementation; no requirement lowered.
- FAIL: any AC observably violated (red test, residue grep hit, wrong
  count/string in discover/tools/resources/skills output, `either` single
  upstream hit, whole-array scope echo, 404+503 → `NotFound`, usable section
  dropped, temporary-as-absence, insecure behavior, doc incoherence).
- BLOCKED: any mandatory gate not executed on the exact head SHA, upstream
  compare not recorded, live/proprietary evidence requested but
  unauthorized, or a real contract error found (see below) — verdict stays
  NO-GO; PR stays Draft.

## Negative controls (must fail on unfixed/base trees)

- Base d3c1f8c: new `either`-issues-two-reads test fails (`either` data
  equals `out`, only one `routes/search` upstream hit) — required
  prior-failure proof for AC1.
- `either` one-leg-fails test fails on base (single call → total `NotFound`
  or `Unavailable`, usable direction lost) but is `Partial` after R16.
- Scope isolation test fails on base (whole scope array echoed as the scope
  answer, no per-name filtering) but returns only the requested scope after
  R16; case-variant `#BC` test matches nothing on a correct tree.
- Polling 404+503 (and 404+429 / 404+timeout / 404+cancel) test returns
  `NotFound` on base but must not after R16 — required prior-failure proof
  for AC6.
- Any tree restoring `eval_model_ab`/`eval-model-ab.py`/model CI job or Apps
  serving paths (`ui://`, mcp-app mime, `io.modelcontextprotocol/ui`)
  fails AC10 residue greps (PR163 D3/D4 controls carried).
- Any tree with a generic-200 fallback mock (unmatched route → 200) fails
  the strict-fixture tests; any tree retrying immediately on `Retry-After`
  fails AC7.
- R-011/012/049/050 single-hash workaround (`beacon_explore route.search`
  explicit from/to) stays green; `{hash}`-only `beacon_analyze_link`
  stays rejected pre-upstream.
- Bidirectional claim from single-direction evidence fails AC3 on any tree.

## Contract errors found

None blocking at freeze. Two notes that do NOT require a revised contract:
(1) Upstream `/stats/scopes` genuinely has no `scope` query parameter, so
isolation must be a local exact-match filter — the implementation must record
this in code + limitation text rather than sending a `scope=` query that
upstream ignores. (2) `section_status` collapsing `ResourceExhausted` and
`ResponseTooLarge` into `Unavailable` is the current taxonomy floor; R16 must
extend the matrix without breaking the frozen wire codes
(`RESOURCE_EXHAUSTED`/`DEADLINE_EXHAUSTED` propagation stays). If validation
uncovers a further real error in THIS contract, freeze a revised contract
file and re-record its SHA-256 — do not silently edit.

## Contract SHA-256

Contract-SHA256: 285691da9002ba169a1056685ea8f373534977a78e7c99fd107db43886840e99
(Frozen body = every line of this file except the `Contract-SHA256:` line above.
Freeze procedure: replace PENDING-FREEZE with the hex digest of
`grep -v '^Contract-SHA256:' docs/ai-first/contracts/r16-expectation-contract.md | sha256sum`,
then do not edit the file. Verification re-runs that pipeline and must print
the recorded digest. Do not lower requirements to pass.)
