# Expectation Contract — R18 (final regression audit and safe integration preparation)

PR: Bjorkan/beacon-mcp#TBD (`ai-first-fix/18-final-integration`)
Base branch: `ai-first-fix/17-contract-usability`
Base SHA: 240627e7bf1921d68546c5a2faac969ebabe5667 (PR #167 head, approved PASS + green CI 46313635195)
Head SHA (candidate): TBD — R18 PR head to be recorded at gate validation; all ACs bind that exact SHA
Issues: #120 #121 #133 #134 #135. All left open, never closed by this PR
Upstream: MeshCore-Beacon/beacon-server v2.3.0 pinned (tag `7370576c` → commit `4c391b849ade3e35884315126d61a468d51b24a6`, docs `6660c56b2dbae965883556dbbf0f6c9fb1b06640`, published 2026-11-28). Re-verified read-only; no adoption
Spec: MCP 2026-07-28 (legacy served back through 2024-11-05; 2024-10-07 honest negotiation only)
Gateway: 3.0.0 (AI-first unified catalog; upstream pin unchanged)

## Purpose

Land R18 as the final cumulative regression audit on top of 240627e without
reopening decided scope (Apps removed, real-model WAIVED, 14 tools fixed,
53 public GETs via allowlisted expert gateway). The PR must prove, on varied
fixtures and counterexamples rather than prior-PR laurels: (a) the complete
cumulative implementation — all 14 tools, all 53 operations, upstream
compat, deterministic execution, identity, pagination, polling/telemetry,
evidence/coverage, error taxonomy, limits/cancellation, protocol,
Skills/Resources/Prompts/Completion/MRTR, subscriptions,
security/statelessness, docs accuracy — holds as one tree; earlier PR
approvals (pr163 c9527ce8, pr14 6e378f49, r15 c5d655db, r16 285691da,
r17 f86ba264, all PASS) are context, never evidence; (b) the critical
integration/publication risk is neutralized by a prepared, maintainer-gated
final integration strategy that can never publish an intermediate invalid
version (GHA `publish-image` fires on every `main`/tag push after green CI,
and the stack contains intermediate Apps-era/invalid revisions); (c) after
the normal R18 planning/coding/validation loop, one additional independent
audit subagent re-verifies the cumulative tree against this contract with
explicit re-check of the R15–R17 confirmed defects. PR stays Draft; no
merge/tag/publish/deploy (strategy prepared only, never executed).

## Scope (in scope)

- Cumulative re-verification of all 14 tools
  (`crates/beacon-workflows/src/unified-tool-definitions.json` 13 entries +
  `crates/beacon-workflows/src/explore-tool-definitions.json` 1 entry, fixed
  order) and all 53 public REST GET operations via unified tools plus the
  validated `beacon_explore` operation keys, on fixtures and
  counterexamples varied beyond the prior AB6B/Fagerslätt paths (different
  node/observer identities, multi-scope arrays, asymmetric route pairs,
  two-page cursors, mixed-error matrices, budget-boundary name paths).
- Deterministic-execution audit: 119-scenario corpus as strict-mock
  integration evidence (never model-accuracy evidence), 12-test conformance,
  every prior R keeps at least one pinned regression test green; no live
  egress or secrets in fixtures; bounded `maxUpstreamCalls`; zero upstream
  calls on every pre-upstream rejection.
- Explicit re-verification of the R15–R17 confirmed defects with their
  prior-failure proofs intact: R15 packets/messages continuation
  two-page-distinct + window preservation + hash/region guards; R16 either
  two-reads + scope isolation + polling mixed-error matrix; R17 typed
  output contracts + validator subset + identity rule + summary budget +
  progress wire pins.
- Upstream compatibility re-check (read-only): resolve latest published
  `MeshCore-Beacon/beacon-server` release tag→full commit, compare handlers
  and request/response types against the gateway, record differences;
  vendored `vendor/beacon-openapi.yaml` and docs commit untouched.
- Safe final integration strategy, prepared as a reviewed document
  (e.g. `docs/ai-first/15-release-migration.md` addendum or a new
  `docs/ai-first/28-final-integration.md`): single final integration PR
  against `main` carrying only the fully validated cumulative tree (or an
  equivalently safe approach with publication disabled throughout
  intermediate integration), reviewable history, explicit maintainer
  authorization gate, rollback to the previous immutable published image
  (`BEACON_MCP_IMAGE` SHA/digest), never merged/tagged/published/deployed
  by this PR.
- Final independent audit subagent spawned after the R18 validation loop,
  with approved requirements, frozen contracts, and the complete final tree
  as input; it assesses cumulative behavior (not earlier PR approvals) and
  verdicts PASS/FAIL/BLOCKED per this contract.

## Explicit non-goals (must NOT happen in this PR)

- No implementation by the planner; this file is a frozen contract only.
- No architecture rewrite: no new server type/endpoint/binary/image, no new
  persistence/session/DB/cache layer, no Events webhooks/replay/outbox,
  no Tasks/Sampling/Roots.
- No re-introduction of MCP Apps, UI extension, ui:// resources, mcp-app
  mime, host harness, or `_meta`-carried UI state.
- No real-model evaluation: no provider/judge/temperature/trial harness,
  no accuracy bar, no committed secrets, no score fabrication, no PASS
  claim (WAIVED stays WAIVED; the 119-corpus is deterministic integration
  evidence only).
- No merge, no ready-for-review, no tag, no publish, no deploy, no
  auto-merge; PR stays Draft on a partial stack. Integration strategy is
  prepared, documented, and reviewed — never executed.
- No history rewrite of the stacked branches; base stays 240627e.
- No upstream adoption: pin stays v2.3.0; any newer release is read-only
  evidence, never a silent vendored-document overwrite.
- No closing of epic or issues #120 #121 #133 #134 #135.
- No new persistent state, auth, DB, arbitrary-host proxy, or Beacon changes.

## Frozen architecture (regression floor, do not renegotiate)

One server type/endpoint/binary/image; exactly 14 MCP tools in fixed order
(`beacon_capabilities`, `beacon_search`, `beacon_node_status`,
`beacon_observer_status`, `beacon_network_status`, `beacon_polling`,
`beacon_history`, `beacon_analyze_network`, `beacon_analyze_link`,
`beacon_routes`, `beacon_compare`, `beacon_packets`, `beacon_messages`,
`beacon_explore`); 53/53 public REST GETs reachable via the allowlisted
expert gateway (ws-ticket internal only); 10 skills with tool-only fallback
(`crates/beacon-mcp/skills/*`, `skills/list`+`skills/get`, no directory
read); no Tasks/Events/Sampling/Roots/webhooks/replay/auth/persistence;
stateless read-only GET allowlist (`crates/beacon-api/src/client.rs`
`Operation` enum only); lists default 20, reject above 50; one jittered
retry only for transient/502/503/504 without `Retry-After`; 5xx messages
redacted; no packet/message bodies, auth headers, upstream bodies, stack
traces, or env values in logs or metrics; access log carries
method/tool/status/latency only; toolchain 1.99.1; gateway 3.0.0.

## Deficiencies and risks (base 240627e → to re-verify or mitigate in R18; observed vs hypothesis marked)

D1 Cumulative-interaction blind spots (hypothesis, unexecuted).
R15–R17 each pinned its own area, but cross-area interactions were never
jointly exercised on one tree: continuation tokens (R15) × `either`
two-read budget accounting (R16) × summary-budget name resolution (R17);
scope isolation (R16) × history/compare area filters (R15 matrix) ×
identity selectors (R17); polling mixed-error taxonomy (R16) × typed
per-state output contracts (R17). Observed: each remediation file
(`remediation_r15.rs`, `remediation_r16.rs`, `remediation_r17.rs`) mocks
only its own slice. R18 must add joint tests proving the slices compose
(e.g. named-identity `either` call within budget; scoped network status
with continued packet paging; mixed-error polling envelope satisfying the
typed Partial contract).

D2 Fixture monoculture (observed by grep). Prior pins lean on a narrow set
of identities: `remediation_r05.rs` AB6B UUID
`223e4567-e89b-42d3-a456-426614174001` / name `SE-JKG-UGORptr-AB6B` /
target `Fagerslatt`; `unified_catalog.rs` AB6B `123e4567-…` (a different
UUID for the same display name). Hypothesis (unexecuted): behaviors pinned
only against these fixtures (identity resolution, one-call diagnostics,
budget accounting) could be fixture-shaped — e.g. tests that pass because
the mock returns exactly one search hit rather than because ambiguity
bounds, case-sensitivity, or cross-type rejection are correct. R18 must
re-prove each cumulative area on varied fixtures and counterexamples:
distinct UUIDs/names/pubkeys/prefixes, multi-hit collisions (>10 to pin
the bound), cross-type UUID misuse both directions, case-variant scopes,
empty vs zero-count vs truncated scope arrays, asymmetric route pairs in
both orientations, millisecond-tie page boundaries, single-sided windows.

D3 R15–R17 defect regression surface (observed: the defects were real on
their bases). The fixed behaviors must stay fixed on the cumulative tree:
(a) packets/messages `continuation` drives upstream `cursor`/`pageCursor`
(two consecutive pages distinct); (b) `either` issues both `route.search`
reads with per-direction evidence and Partial on one-leg failure;
(c) scope isolation is an exact case-sensitive local filter (upstream
`/stats/scopes` has no `scope` query param); (d) polling 404+transport
mixes never report `NotFound`; (e) output schemas type all six states and
are honored on the wire; (f) validator subset documented and pinned;
(g) identity no-guess rule uniform; (h) summary-by-name budget or explicit
Partial; (i) progress token-gated, monotone, never post-completion.
Any silent drift in these on the cumulative tree is an R18 FAIL.

D4 Publication hazard (observed in `.github/workflows/ci.yml:3-6,52-92`).
`publish-image` runs on every `push` to `main` or `v*` tags once
`test`+`container` pass, pushing `edge`/SHA/semver tags to
`ghcr.io/bjorkan/beacon-mcp`. Observed stack state: `main` is at
`5af1754` while the ai-first stack holds ~186 changed files across
intermediate branches, including the Apps-era revisions and every
pre-remediation invalid tree (R15 D1–D6, R16 D1–D4, R17 D1–D8 as they
stood on their bases). Hypothesis on harm (unexecuted, structural):
merging the stack bottom-up into `main` would push each intermediate
`main` state through CI and publish an image for every invalid revision
— including trees with known-broken pagination, `either`-equals-`out`,
whole-array scope echo, and 404+503→`NotFound`. R18 must prepare (not
execute) a strategy that makes this impossible: one final integration PR
of the fully validated tree against `main` (or equivalently safe means
with publication disabled throughout), maintainer authorization before
any `main` push, and rollback to the previous immutable image digest.

D5 Upstream drift since pin (to record, not to adopt). The pin is
v2.3.0 (tag→`4c391b84`, docs `6660c56b`, published 2026-11-28). R18 must
resolve the latest published upstream release tag→immutable commit and
diff handlers/request/response types against the gateway allowlist, as
read-only evidence in the validation log. Any behavioral delta affecting
the 53-op parity, query params, or error shapes is recorded as a
follow-up note — never applied as a vendored-document change in R18.

D6 Transversal drift risk (observed pattern from R17 D8). Server
Instructions, 10 Skills, Resources, Prompts, Completion/MRTR, and
`docs/ai-first/*` (incl. param-matrix, docs 14/15/26/27 equivalents,
release-evidence) must state the same frozen facts: 14 tools, 53/53
parity, 119 strict-mock corpus, 12-test conformance, gateway 3.0.0,
upstream triple, Apps removed, model WAIVED, validator subset, progress
truth, single-hash rejection with the `route.search` from/to workaround
(R-011/012/049/050). No doc may claim behavior the cumulative tree does
not serve, and no served behavior may lack its doc/test pin.

## Acceptance criteria (all must hold on exact R18 head SHA; TBD at validation)

AC1 Discovery == validation == behavior; exactly 14. Served `tools/list`
on both protocol versions byte-matches the frozen JSONs (13 unified + 1
explore) in the fixed order; every documented required field is enforced
pre-upstream with zero upstream calls on rejection; every documented
default (limit 20, detail summary, ranges) is applied; unknown keys
rejected; old 55 names return clean `INVALID_ARGUMENT` with no alias;
limit > 50 rejected. Failure path: any served/validated/documented
mismatch, ignored filter, or alias → FAIL.

AC2 All 53 specialist operations reachable. 53/53 public-wire parity via
`beacon_explore.execute` with filters/limits/cursors/path-ids and error
negatives stays green; frozen discovery JSONs still match served output;
no-public-ws-ticket holds. Failure path: any op reachable only via direct
client, any ignored explore filter, any old-name alias → FAIL.

AC3 Deterministic execution green (full re-check, not prior-approval
citation). 119-scenario corpus passes bounded-cost on the strict
fail-closed mock; 12/12 conformance green; every prior R (R01–R17) keeps
at least one pinned regression test green on the cumulative tree; no live
egress or secrets in fixtures; no generic-200 fallback mock. The
119-corpus is recorded as integration evidence only — no model-accuracy
claim is drawn from it. Failure path: any scenario red, any mock
fallback-200, any live egress, any accuracy claim → FAIL.

AC4 Varied fixtures and counterexamples. Each cumulative area (identity,
pagination, polling/telemetry, scope, directional analysis, windows,
budgets, taxonomy) is pinned by at least one test using identities and
data distinct from the AB6B/Fagerslätt lineage (new UUIDs/names, pubkey/
prefix paths, collision sets sized to pin the ≤10 bound both sides,
case-variant scopes, both route orientations, tie-boundary pages,
single-sided windows). At least one varied-fixture test per area must
demonstrably FAIL on a deliberately weakened tree (prior-failure proof
extended beyond the original bases). Failure path: any area pinned only
by legacy fixtures, or any varied test that cannot fail → FAIL.

AC5 R15 defects stay fixed. Packets/messages `continuation` round-trips
through `continuation.rs` (two consecutive pages distinct, cursor present
in the upstream query, filters/windows preserved, mismatches rejected
pre-upstream with zero hits); hash-mode shadowing and region mutex
rejected; history/compare windows honored per mode/matrix, never silently
widened; param-matrix covers every advertised property with exactly one
of forwarded/consumed/normalized/rejected. Failure path: page-2 repeat,
changed-filter token honored, silent window substitution, any matrix row
"ignored" → FAIL.

AC6 R16 defects stay fixed. `either` issues both `route.search` reads with
per-direction evidence/data and Partial on one-leg failure (both-404 →
NotFound; both-transport-failed → Unavailable or propagated error);
scope isolation is an exact case-sensitive local filter with
missing-vs-zero-vs-truncated honest; polling evaluates both sections —
any transport-side outcome blocks NotFound, usable partials preserved
with per-section evidence, disabled/pre-2.3 stays Unsupported,
Retry-After never retried immediately. Failure path: `either` single hit,
whole-array scope echo, 404+transport → NotFound, retry on Retry-After
→ FAIL.

AC7 R17 defects stay fixed. Output schemas type all six completion states
and wire tests assert them against real `tools/call` payloads
(Partial requires warnings+evidence; AmbiguousEntity bounded candidates;
NotFound/Unsupported/Unavailable reasoned, no fabricated zeros; missing
vs unsupported distinct); validator subset documented with the exact
supported keyword list verified against code plus the unsupported-keyword
policy, pinned by tests; identity no-guess uniform across task tools;
summary-by-name delivers polling+telemetry in budget or explicit Partial
with budget evidence; progress token-gated, monotone counts, no totals,
no post-completion send, JSON-mode limitation documented. Failure path:
any state served but undescribed, 2020-12 over-claim, arbitrary pick,
silent budget drop, progress totals/sessions → FAIL.

AC8 Cumulative composition. Joint tests prove R15×R16×R17 slices compose:
named-identity directional call within budget accounting; scoped status
alongside continued pagination; mixed-error polling envelope satisfying
the typed Partial contract; telemetry/history windows under the
continuation regime. Failure path: slices green in isolation but red in
combination, or no joint test → FAIL.

AC9 Error taxonomy uniform. Unknown well-formed ids → NotFound only when
every read returned 404/empty-search; 429 → RESOURCE_EXHAUSTED; 503 with
Retry-After → DEADLINE_EXHAUSTED without immediate retry; other 5xx
redacted → Unavailable; outage → tool error (`isError`), gateway stays
healthy, no runaway retry. Unsupported vs Disabled vs temporary distinct
in status + evidence everywhere. Failure path: temporary-as-absence,
Retry-After retry, message leak, outage-unhealthy → FAIL.

AC10 Limits, cancellation, and budgets honored. Lists default 20 / reject
above 50 / never return more than requested; upstream-array truncation
reports `hasMore:false` + explicit `truncated`, no fake cursor;
`BEACON_TIMEOUT_MS`/`BEACON_STATS_TIMEOUT_MS` bound reads; cancellation
and deadlines propagate as `DEADLINE_EXCEEDED`, never as absence or
silence; budget-tier accounting (`context.rs` tiers) matches documented
attempt costs on varied fixtures. Failure path: over-limit return, fake
cursor, deadline presented as Complete/NotFound → FAIL.

AC11 Protocol honesty. 2026-07-28 served; legacy back through 2024-11-05;
2024-10-07 gets honest version negotiation, never a spoofed handshake;
`completion/complete` serves prompt/resource-template args only (≤10,
honest `hasMore`); ambiguity follows the elicitation-or-fallback rule;
canonical-URI subscription notifications only (nodeUpdate /
observerStatus per the frozen map; polling/telemetry/neighbors/traces/
IATAs/regions/capabilities/docs/UI not live); `resources/subscribe`
unsupported; health routes never probe upstream. Failure path: spoofed
handshake, live claim for a readable-only surface, upstream-probing
health → FAIL.

AC12 Skills/Resources/Prompts/Completion/MRTR synchronized. Server
Instructions, all 10 Skills, Resources, Prompts, and Completion/MRTR
surfaces name only the 14 tools with current descriptions/modes;
tool-only tasks complete without Skills support; zero `ui://`, mcp-app
mime, or `_meta` UI-state residue. Failure path: stale tool name/mode,
Skills-required task, any Apps residue → FAIL.

AC13 Subscriptions cumulative. Ticket-before-`/ws` with ticketless
fallback for older servers; ticket and socket reach the same upstream
instance under origin checks; hello/subscribe validated; frames bounded
(128 KiB); reconnect + debounce + URI-filtered SSE; stream limits
honored; no buffering of subscription streams; listeners stay replica-
local with may-be-lost updates documented. Failure path: ticketless
against a ticketing server assumed fine, unbounded frames, cross-replica
delivery claimed, buffered SSE → FAIL.

AC14 Security and statelessness. Only the fixed `Operation` enum reaches
the network; no caller host/path/credentials/headers/admin route; URL and
body lengths bounded; single jittered retry only for transient/502/503/
504 without Retry-After; no packet/message bodies, auth headers, upstream
bodies, stack traces, or env values in logs/metrics; access log carries
method/tool/status/latency only; every request a fresh handler; no DB/
cache/volume/replay/auth/persistence anywhere. Failure path: any
allowlist bypass, secret/body in logs, retry on rate-limit, any
persistent state → FAIL.

AC15 Docs accuracy. AGENTS.md, README index, `docs/ai-first/*` (incl.
param-matrix, release-migration, release-evidence, R15/R16/R17/R18
contracts) consistently state: Apps removed, model WAIVED (119-corpus =
integration evidence), 53/53 parity, 12-test conformance, gateway 3.0.0,
upstream v2.3.0 triple, proprietary hosts UNVERIFIED, validator subset,
progress truth, single-hash rejection + from/to workaround, subscription
map; version strings identical across Cargo/Dockerfile label/User-Agent
`beacon-mcp/3.0.0`/serverInfo/footer; upstream latest-release compare
recorded read-only. Failure path: stale prose, version drift, silent
vendored-doc overwrite → FAIL.

AC16 No Apps, no model eval, no persistence. Tree contains no served Apps
paths, no model harness/job/score, no DB/cache/Events/replay/auth/
persistence; residue greps (Apps strings, model strings, persistence
strings) empty except negative-control tests asserting absence. Failure
path: any served Apps surface, any model gate, any persistence → FAIL.

AC17 Safe final integration prepared, never executed. The PR delivers a
reviewed integration strategy document stating: exactly one final
integration PR against `main` carrying only the fully validated
cumulative tree (or an equivalently safe approach with image publication
disabled throughout all intermediate integration); no bottom-up stack
merge; explicit maintainer authorization required before any `main` push
or tag; rollback to the previous immutable published image digest via
`BEACON_MCP_IMAGE`; production pulls a published SHA/digest, never builds
on the host. No merge/tag/publish/deploy occurs in R18 (verified: `main`
and tags unmoved by this PR; no `edge`/semver image published from it).
Failure path: strategy missing/unreviewed, any intermediate publish path
left open, any `main`/tag movement by R18 → FAIL.

AC18 Full gates on exact SHA. On a clean detached worktree at the recorded
R18 head SHA with this frozen contract: `cargo +1.99.1 fmt --all --
--check`, `cargo +1.99.1 clippy --workspace --all-targets --locked --
-D warnings`, `cargo +1.99.1 test --workspace --locked`, `cargo +1.99.1
build --workspace --release --locked`, `tests/container/run.sh`,
`git diff --check`, plus `gh pr checks` green for the exact head SHA. Any
red gate → FAIL; any gate not run on the exact SHA → BLOCKED (not PASS).

AC19 Final independent audit. After the R18 validation loop, a separate
audit subagent (input: approved requirements, frozen R15–R18 contracts,
complete final tree) delivers its own verdict with explicit re-checks of
every R15–R17 confirmed defect on the cumulative tree plus the varied-
fixture pins; its report records PASS/FAIL/BLOCKED per AC with observed
evidence. A final FAIL or unresolved BLOCKED from that audit blocks any
integration PR. Failure path: audit skipped, scoped to prior approvals
instead of cumulative behavior, or its FAIL/BLOCKED ignored → FAIL.

## Required tests (pinned toolchain 1.99.1, exact R18 head SHA TBD)

```sh
cargo +1.99.1 fmt --all -- --check
cargo +1.99.1 clippy --workspace --all-targets --locked -- -D warnings
cargo +1.99.1 test --workspace --locked
cargo +1.99.1 build --workspace --release --locked
tests/container/run.sh
git diff --check
```

Targeted evidence (re-run in gate validation; R18 must provide varied-
fixture/counterexample pins for every cumulative area, new or extended):

```sh
cargo +1.99.1 test -p beacon-mcp --test eval_regression --locked
cargo +1.99.1 test -p beacon-mcp --test eval_conformance --locked
cargo +1.99.1 test -p beacon-mcp --test release_gates --locked
cargo +1.99.1 test -p beacon-mcp --test agent_skills --locked
cargo +1.99.1 test -p beacon-mcp --test resources_prompts --locked
cargo +1.99.1 test -p beacon-mcp --test remediation_r18 --locked   # NEW: cumulative + varied-fixture + joint pins
cargo +1.99.1 test -p beacon-mcp --test remediation_r15 --locked   # R15 pins stay green
cargo +1.99.1 test -p beacon-mcp --test remediation_r16 --locked   # R16 pins stay green
cargo +1.99.1 test -p beacon-mcp --test remediation_r17 --locked   # R17 pins stay green
cargo +1.99.1 test -p beacon-mcp --test schema_contracts --locked
cargo +1.99.1 test -p beacon-mcp --test unified_catalog --locked   # 14-tool order + one-call status
cargo +1.99.1 test -p beacon-mcp --test parity --locked            # 53-op + truncation
cargo +1.99.1 test -p beacon-mcp --test explore_gateway --locked  # expert gateway
```

Upstream + integration evidence (read-only, recorded in the gate log):

```sh
git log --oneline main -3               # main unmoved by R18
git branch -r --contains HEAD | head    # R18 head on its own branch only
grep -n "publish-image" -A4 .github/workflows/ci.yml  # publish trigger unchanged
```

Fixtures: `crates/beacon-mcp/tests/fixtures/eval-scenarios.json`
(119 scenarios) plus R18 additions using identities/data disjoint from the
AB6B/Fagerslätt lineage — fresh UUIDs, names, pubkeys, prefixes; collision
sets of ≥11 to pin the ≤10 bound (both node and observer sides, plus
cross-type misuse both directions); multi-scope `/stats/scopes` arrays
with zero-count/missing/truncated/case-variant members; asymmetric route
pairs in both orientations with per-leg hit counters; two-page
packet/message searches with tie-boundary items; history/compare explicit
and single-sided windows per mode; summary-budget name paths on poller
and non-poller nodes with hit-counter + upstream-query assertions; all-six-
completion-state envelopes; validator-subset and progress matrices.
Expected: all listed targets green, zero upstream calls on every
pre-upstream rejection, bounded `maxUpstreamCalls` per scenario, mock
asserts on received upstream queries (exact scope/name filters applied
locally; no invented query params; both `from/to` legs for `either`;
cursor fields for continued pages).

## PASS / FAIL / BLOCKED definitions

- PASS: every AC1–AC19 holds with observed command output on the exact
  recorded R18 head SHA in an isolated worktree; this contract frozen
  (SHA-256 below) before any implementation; the final independent audit
  reports PASS with no unresolved BLOCKED; no requirement lowered.
- FAIL: any AC observably violated (red test, residue grep hit, wrong
  count/string in discover/tools/resources/skills output, legacy-fixture-
  only coverage, R15–R17 defect drift, ignored explore filter, alias,
  silent window substitution, arbitrary identity pick, budget exhaustion
  presented as Complete, invented totals/cursors, temporary-as-absence,
  insecure behavior, doc incoherence, intermediate publish path left open,
  final-audit FAIL/BLOCKED ignored).
- BLOCKED: any mandatory gate not executed on the exact head SHA, upstream
  compare not recorded, live/proprietary evidence requested but
  unauthorized, final independent audit not run or inconclusive, or a real
  contract error found (see below) — verdict stays NO-GO; PR stays Draft.

## Negative controls (must fail on unfixed/weakened trees)

- R15 lineage: packets/messages two-page test fails when continuation is
  unwired (page 2 repeats page 1, no cursor upstream); changed-filter
  token honored fails; single-sided compare-observer window accepted
  fails; hash+continuation shadow accepted fails.
- R16 lineage: `either` single upstream hit fails; whole-array scope echo
  fails; case-variant scope match fails; 404+503 (and 404+429 /
  404+timeout / 404+cancel) → NotFound fails.
- R17 lineage: outputSchema without per-state `evidence`/`coverage` fails
  wire tests; full-2020-12 claim with subset enforcement fails;
  `polling {name}` / `history {name}` mishandled fails; summary-by-name
  silent drop fails; progress totals/sessions/post-completion send fails.
- R18 cumulative: each varied-fixture test must fail on a deliberately
  weakened tree (e.g. fixture-swap that reintroduces single-hit search,
  case-folding scope filter, merged either-evidence); a varied test that
  passes on both fixed and weakened trees proves nothing and fails AC4.
- Any tree restoring `eval_model_ab`/`eval-model-ab.py`/model CI job or
  Apps serving paths (`ui://`, mcp-app mime,
  `io.modelcontextprotocol/ui`) fails AC12/AC15/AC16 residue greps (except
  the negative-control assertions themselves).
- Any tree with a generic-200 fallback mock fails the strict-fixture
  tests; any tree retrying immediately on `Retry-After` fails AC9; any
  tree widening an expired/out-of-range window fails AC5.
- R-011/012/049/050 single-hash workaround (`beacon_explore route.search`
  explicit from/to) stays green; `{hash}`-only `beacon_analyze_link`
  stays rejected pre-upstream.
- Any `main` or tag movement attributable to R18, or any image publish
  from an unvalidated intermediate state, fails AC17 on any tree.
- Bidirectional claim from single-direction evidence fails on any tree;
  invented-zero telemetry (missing reported as 0) fails on any tree.

## Contract errors found

None blocking at freeze. Standing notes carried forward (do NOT require a
revised contract): (1) Upstream `/stats/scopes` has no `scope` query
parameter — scope isolation stays a local exact case-sensitive filter
(R16 note). (2) The `section_outcome` collapse
(`ResourceExhausted`/`ResponseTooLarge` → `unavailable`, `Timeout` →
`unavailable`) is the frozen taxonomy floor — output contracts type these
wire outcomes as they are (R17 note). (3) `detail` on
packets/messages/history/compare is consumed as the budget-tier selector
(`tier_for` via `context_for`) — that counts as "applied" in the matrix
(R15 note). If validation uncovers a further real error in THIS contract,
freeze a revised contract file and re-record its SHA-256 — do not
silently edit.

## Contract SHA-256

Contract-SHA256: f136634bb0d9cc76c730aa80e51f413bbdb339d841320570366ad3ac1acdfdb0
(Frozen body = every line of this file except the `Contract-SHA256:` line above.
Freeze procedure: replace PENDING-FREEZE with the hex digest of
`grep -v '^Contract-SHA256:' docs/ai-first/contracts/r18-expectation-contract.md | sha256sum`,
then do not edit the file. Verification re-runs that pipeline and must print
the recorded digest. Do not lower requirements to pass.)
