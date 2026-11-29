# Expectation Contract — R15 (parameter + pagination correctness)

PR: Bjorkan/beacon-mcp#TBD (`ai-first-fix/15-parameter-pagination`)
Base branch: `ai-first-fix/14-remaining-p1`
Base SHA: 7977a209ad211317df0523342660e92d71444983 (PR #164 head, approved PASS + green CI 46250444613)
Head SHA (candidate): TBD — R15 PR head to be recorded at gate validation; all ACs bind that exact SHA
Issues: epic #120; sub-issues #123 #125 #127 #134 (all left open, never closed by this PR)
Upstream: MeshCore-Beacon/beacon-server v2.3.0 pinned (tag `7370576c1442ac880fbe7f45f6aaa9d5e7b56403` → commit `4c391b849ade3e35884315126d61a468d51b24a6`, docs `6660c56b2dbae965836556dbbf0f6c9fb1b06640`, published 2026-11-28)
Spec: MCP 2026-07-28 (legacy served back through 2024-11-05; 2024-10-07 honest negotiation only)
Gateway: 3.0.0 (AI-first unified catalog; upstream pin unchanged)

## Purpose

Land R15 as the parameter + pagination correctness remediation on top of 7977a20
without reopening decided scope (Apps removed, real-model WAIVED, 14 tools fixed,
53 public GETs via allowlisted expert gateway). The PR must prove: (a) the
`continuation` tokens advertised by `beacon_packets` / `beacon_messages` actually
drive upstream pagination (two consecutive pages distinct, filters/windows
preserved); (b) every advertised argument on all 14 tools is applied, explicitly
normalized with documented rules, or rejected pre-upstream with a clear
validation error — silent ignore prohibited; (c) the existing stateless
`crates/beacon-api/src/continuation.rs` mechanism is reused (no second
incompatible token system); (d) `beacon_history` explicit windows and
`beacon_compare` time-window arguments are honored per mode, never silently
substituted with a default window; (e) a checked-in parameter-to-execution
matrix pins the disposition of every argument. PR stays Draft; no
merge/tag/publish/deploy.

## Scope (in scope)

- `beacon_packets` / `beacon_messages`: decode advertised `continuation` via the
  shared `continuation.rs` codec, verify operation binding + exact filter/window
  match, inject the upstream cursor fields (`cursor` / `pageCursor`) into the
  forwarded request, and mint the next token from the returned
  `pagination.nextCursor` (same pattern as `explore.rs:358-450`).
- Full audit of EVERY advertised argument on all 14 tools (including
  mode-dependent args): each arg is applied (forwarded or consumed as
  budget-tier/selector), explicitly normalized with documented rules
  (e.g. IATA uppercasing, `iata`→`iatas` folding), or rejected pre-upstream
  with `INVALID_ARGUMENT`. Checked-in parameter-to-execution matrix required
  (e.g. `docs/ai-first/param-matrix.md` or a fixture reviewed in the PR).
- `beacon_history`: per-source disposition of `since`/`until`/`range`/`interval`/
  `metric`/`limit`/`detail`/area filters; explicit unsupported windows rejected,
  never widened to a default.
- `beacon_compare`: per-mode disposition of `since`/`until`/`range`/`detail`;
  single-sided windows and mode-ignored args rejected or documented, never
  silently dropped.
- Token hardening: invalid / oversized / tampered / wrong-operation /
  changed-filter / mismatched-window tokens rejected pre-upstream
  (`INVALID_ARGUMENT`, zero upstream hits). Timestamp-tie behavior
  (opaque `pageCursor` preferred over numeric `cursor`), cursor/page boundary
  behavior, truncated-vs-exhausted distinction (`hasMore:false` + `truncated`,
  no fake cursor), changed-filter rejection, pagination across replicas.
- Regression tests that assert on the actual upstream query parameters observed
  by the mock backend (not on echoed tool args), including at least one test
  that fails on the base SHA (e.g. two consecutive packet/message pages
  distinct; mismatched token rejected with zero upstream hits).
- Transversal: failure taxonomy, security (allowlist, bounds, no secret/body
  logging), deterministic evals green, docs/protocol/upstream coherence.

## Explicit non-goals (must NOT happen in this PR)

- No implementation by the planner; this file is a frozen contract only.
- No architecture rewrite: no new server type/endpoint/binary/image, no new
  token/persistence/session/DB/cache layer, no second incompatible
  continuation system; reuse `continuation.rs`.
- No re-introduction of MCP Apps, UI extension, ui:// resources, mcp-app mime,
  host harness, or `_meta`-carried UI state.
- No real-model evaluation: no provider/judge/temperature/trial harness,
  no 95% bar, no committed secrets, no score fabrication, no PASS claim
  (WAIVED stays WAIVED).
- No merge, no ready-for-review, no tag, no publish, no deploy, no
  auto-merge; PR stays Draft on a partial stack.
- No history rewrite of the stacked branches; base stays 7977a20.
- No upstream adoption: pin stays v2.3.0; latest-release resolve-tag→commit +
  handler/DTO compare is read-only evidence, never a silent vendored-document
  overwrite.
- No closing of epic #120 or sub-issues #123 #125 #127 #134 from this PR.
- No new persistent state, auth, DB, Events webhooks/replay/outbox,
  Tasks/Sampling/Roots, arbitrary-host proxy, or Beacon changes.

## Frozen architecture (regression floor, do not renegotiate)

One server type/endpoint/binary/image; exactly 14 MCP tools in fixed order
(`beacon_capabilities`, `beacon_search`, `beacon_node_status`,
`beacon_observer_status`, `beacon_network_status`, `beacon_polling`,
`beacon_history`, `beacon_analyze_network`, `beacon_analyze_link`,
`beacon_routes`, `beacon_compare`, `beacon_packets`, `beacon_messages`,
`beacon_explore`); 53 public REST GETs reachable (ws-ticket internal only);
10 skills with tool-only fallback (`crates/beacon-mcp/skills/*`,
`skills/list`+`skills/get`, no directory read); no Tasks/Events/Sampling/
Roots/webhooks/replay/auth/persistence; stateless read-only GET allowlist
(`crates/beacon-api/src/client.rs` `Operation` enum only); lists default 20,
reject above 50; one jittered retry only for transient/502/503/504 without
`Retry-After`; 5xx messages redacted; no packet/message bodies, auth headers,
upstream bodies, stack traces, or env values in logs; access log carries
method/tool/status/latency only; toolchain 1.99.1.

## Deficiencies (base 7977a20 → to-fix in R15; observed vs hypothesis marked)

D1 `beacon_packets` advertises `continuation` but never consumes it.
Observed on base: `unified.rs:2802-2944` (`packets`) reads `hash`, `limit`,
`iatas`/`region`/`regionId`/`scope`/`since`/`until`/`payloadType`/`routeType`
and `iata`, but never reads `args["continuation"]`, never calls
`continuation::decode`, never injects `cursor`/`pageCursor` into `map`, and
never mints a token from the returned `pagination.nextCursor`. A second call
with the returned token therefore repeats page 1 (hypothesis on exact
duplication: near-certain by code read — no cursor can reach
`packet_tools.rs:367-368` `put("cursor")`/`put("pageCursor")` — but not
executed against base). The `explore` path for the same upstream op
(`explore.rs:358-450`) does implement decode/verify/inject/mint correctly,
proving the mechanism exists and `packets` simply does not use it.

D2 `beacon_messages` advertises `continuation` but never consumes it.
Observed on base: `unified.rs:2947-3034` (`messages`) reads `limit`,
`channel`→`channelId`, `channelHash`, `iatas`, `region`, `regionId`, `scope`,
`since`, `until`, `afterId`, `iata`, but never reads `args["continuation"]`
and never touches the continuation codec (same gap as D1). `afterId`
backfill routing (`2982-2998`) is wired; opaque `continuation` replay is not.
Observed: schema advertises `"continuation"` (`unified-tool-definitions.json`
`beacon_messages` properties) while the workflow ignores it — advertised
continuation with no execution path.

D3 `beacon_history` accepts parameters it does not consistently forward or
enforce. Observed on base (`unified.rs:1831-2039`):
  - `series` mode (`1841-1903`) forwards only
    `iatas`/`region`/`regionId`/`since`/`until` (+`iata` fold); advertised
    `metric`, `limit`, `detail`, `interval`, `scope` are silently dropped.
  - Non-series modes (`1937-1957`): only `id` + `range` (+`interval`, and
    `until` for `observerActivity` only) are forwarded. Advertised `metric`,
    `limit`, `detail`, area filters (`iata`/`iatas`/`region`/`regionId`/
    `scope`) are silently dropped on every non-series source.
  - `observerTelemetry` / `nodeActivity` silently drop caller-supplied
    `since`/`until` (only `nodeTelemetry` explicitly rejects them at
    `1913-1917`; `observerActivity` forwards `until` but drops `since` at
    `1939-1948`). Dropping an explicit window while returning data is the
    prohibited silent-window substitution (hypothesis on user-visible harm:
    unexecuted, but the code path is observed).
  - `detail` is consumed as the budget-tier selector (`tier_for`,
    `unified.rs:43-49` via `context_for`) — that is applied, not ignored —
    but `limit` and `metric` have no observed effect on any history path.
    Hypothesis (to verify in implementation): upstream telemetry/activity
    endpoints take no `limit`/`metric` query params, so the correct fix is
    explicit rejection or documented normalization, not forwarding.

D4 `beacon_compare` accepts time-window arguments some modes ignore.
Observed on base (`unified.rs:2518-2773`):
  - `nodeA`/`nodeB` path (`2525-2600`) forwards only `range` to dual
    `node.telemetry` reads; caller-supplied `since`/`until` pass
    `check_time_window` validation (`2524`) but are then silently dropped.
  - `observerA`/`observerB` without both `since`+`until` (`2662-2726`)
    forwards only `range` to dual `observer.telemetry` reads; a single-sided
    `since` or `until` is silently dropped (the comparison endpoint at
    `2608-2660` requires both).
  - `detail` is consumed as budget tier (applied, per D3 note) but has no
    documented comparison semantic; `iataA`/`iataB` path forwards whole
    `args.clone()` to the `beacon_compare_regions` composite (`2734-2738`)
    — exact downstream disposition of extra keys there is hypothesis
    (unverified by this plan; implementation must pin it in the matrix).
  - No mutual-exclusion validation between the three comparison modes:
    `nodeA`+`observerA` together silently take the node path
    (hypothesis by read order; unexecuted).

D5 Hash-mode parameter shadowing (packets). Observed: when `hash` is present,
`packets` (`2805-2884`) builds a one-key `map` and returns `packet.get`;
advertised `limit`, filters, and `continuation` are silently ignored in this
mode. Correct fix is explicit rejection (or documented mode precedence),
never silent shadowing. Hypothesis (unexecuted): no current test passes
`hash` + `limit`/`continuation` together.

D6 Region mutual-exclusion asymmetry. Observed: `messages` enforces
`region` vs `regionId` pre-upstream (`2951-2953`); `packets` has no such
check (`2886-2908` puts both). Whether upstream prefers one or errors is
hypothesis (vendor openapi lists both; implementation must pin and test one
documented rule). The matrix must record the chosen rule per tool.

D7 Full 14-tool audit outstanding. Observed: D1–D6 cover the four named
tools; the remaining ten tools' mode-dependent args (e.g. `beacon_routes`
search/trace/observations/list modes, `beacon_analyze_network` modes,
`beacon_network_status` oneOf branches, `beacon_search`/`beacon_polling`
selectors) are unaudited in this plan beyond the PR14 contract. The R15
implementation must extend the matrix to every advertised property of all 14
tools and prove each is applied / normalized-with-rules / rejected. Any
property that is neither forwarded, tier/selector-consumed, nor rejected is
a D1-class defect by definition.

D8 Codec reuse constraint. Observed: `crates/beacon-api/src/continuation.rs`
(`encode`/`decode`, op-bound, filter-bound, `MAX_TOKEN_BYTES` 2048,
`TOKEN_VERSION` 1) plus `explore.rs:358-450` (filter-mismatch rejection,
cursor injection, token minting, truncation-no-token) is the frozen
mechanism. `continuation_tokens.rs` pins round-trip/binding/tamper/size at
codec level only — no workflow-level two-page-distinct test exists for
`beacon_packets`/`beacon_messages` (observed: grep finds continuation tests
only for `beacon_explore` list mode in `remediation_r03.rs:240-300` and
`eval_regression.rs:600-645` route.list/packet.search-via-explore). R15 must
not invent a second token format.

## Acceptance criteria (all must hold on exact R15 head SHA; TBD at validation)

AC1 Consecutive pages are distinct. With a mock backend serving ≥2 pages of
packet search and message search results, `beacon_packets` page 1 returns a
non-empty `continuation` token; calling `beacon_packets` with
`{same filters + continuation}` returns page 2 with disjoint items; same for
`beacon_messages`. The mock asserts the second request's upstream query
carries the page-1 cursor (`cursor` and/or `pageCursor`) with otherwise
identical filter/window query params. Failure path: page 2 identical to page
1, empty token despite `hasMore`, or cursor absent from the upstream query →
FAIL. At least one of these tests must demonstrably fail on base 7977a20
(prior-failure regression proof).

AC2 Tokens preserve filters and windows. A token minted for filters F + window
W used with changed filters F′, a changed window, or a changed limit is
rejected pre-upstream with `INVALID_ARGUMENT` (`continuation filter
mismatch` or equivalent) and zero upstream hits; replaying the token with
identical filters/windows on another replica (fresh handler, same mock
state) yields the same next page when upstream state is unchanged.
Timestamp-tie pages (identical `firstHeardAt`/`heardAt` across the boundary)
advance via the opaque `pageCursor`, never by re-sorting on the timestamp.
Failure path: changed-filter token honored, or same-filter replay divergent
on identical upstream state → FAIL.

AC3 Invalid / oversized / tampered / mismatched tokens rejected pre-upstream.
Garbage base64, wrong-version, wrong-operation, tampered-payload, oversized
(>4096 chars arg / >2048 bytes body), and `cursor`+`pageCursor` misuse per
`packet_tools.rs:185-193,214-224` rules are all rejected with
`INVALID_ARGUMENT` and zero upstream hits (hit-counter assertion on the
mock). Failure path: any such token causes an upstream request → FAIL.

AC4 Cross-replica pagination. No server-side session: the token is
self-contained (op + exact cursors + filters + sort/order + pinned window);
two gateway replicas against the same upstream state return the same page
for the same (filters, token). Truncated-vs-exhausted is honored:
nonpageable truncation yields `hasMore:false` + `truncated:true` with no
token minted; genuine exhaustion yields no token and no `truncated` flag.
No invented totals or fabricated cursors. Failure path: replica divergence
on identical state, or a minted token with no upstream cursor → FAIL.

AC5 Every advertised argument implemented or rejected. The checked-in
parameter-to-execution matrix lists every property in
`unified-tool-definitions.json` (13 tools) + `explore-tool-definitions.json`
for all 14 tools, and for each records exactly one disposition: forwarded
(upstream query/body key), consumed (tier/selector/mode dispatch with the
code line), normalized (rule + location, e.g. IATA uppercasing,
`iata`→`iatas` folding, `channel`→`channelId`), or rejected
(`INVALID_ARGUMENT` condition + location). Zero matrix rows may read
"ignored". Mode-dependent args are matrixed per mode (history sources,
compare pairs, routes modes, analyze_network modes, network_status oneOf).
`detail` rows record tier-selector consumption (`tier_for`). Any advertised
property with no applied/normalized/rejected proof → FAIL.

AC6 Tests inspect upstream query params, not echoed args. Pagination and
filter tests assert on the query string / parsed query the mock backend
received (as `eval_regression.rs` does via hit counting and as `packet_tools`
tests do), never solely on the envelope's echoed `query` field. The suite
includes: (i) two-page-distinct for packets and messages; (ii) mismatched /
tampered token with zero upstream hits; (iii) explicit-window preservation
(history series + observer comparison echo the window in the upstream
query). Failure path: tests pass while the mock received no cursor, or tests
assert only echoed args → FAIL.

AC7 No silent window widening or substitution. Out-of-range / reversed /
expired windows are `INVALID_ARGUMENT` (existing `check_time_window`
behavior kept); explicit `since`/`until` on a mode that does not support
them is rejected, never replaced by `range:"24h"` or any default; single-
sided windows (only `since` or only `until`) on compare-observer and
history-observerActivity paths are rejected, never half-applied. Coverage
text states the effective window actually used. Failure path: default-window
fallback on an explicit-but-unsupported window → FAIL.

AC8 All specialist operations stay accessible. 53/53 public-wire parity via
`beacon_explore.execute` with filters/limits/cursors/path-ids and error
negatives stays green (`public_wire_parity_53_with_filters_and_negatives`
or its R15 successor); frozen discovery JSONs still match served
`tools/list` on both protocol versions; old-55-names rejection and
no-public-ws-ticket hold. Failure path: any op reachable only via direct
client, any ignored explore filter, any old-name alias → FAIL.

AC9 Failure taxonomy + security preserved. Unknown well-formed
node/packet/trace ids → NotFound; 429 → RESOURCE_EXHAUSTED; 503 with
`Retry-After` → DEADLINE_EXCEEDED without immediate retry; 5xx messages
redacted; outage → tool error (`isError`), gateway stays healthy, no runaway
retry; only the fixed `Operation` enum reaches the network; URL/body lengths
bounded; no caller host/path/credentials/headers/admin route; no auth
headers, message/packet bodies, upstream bodies, stack traces, or env values
in logs or metrics (unknown names → `unknown_tool`). Failure path: retry on
`Retry-After`, outage-unhealthy gateway, payload/secret in logs → FAIL.

AC10 Deterministic evals green (R01–R14 re-check). 119-scenario corpus passes
bounded-cost on the strict fail-closed mock; 12/12 conformance green;
R14's 16 tests green; no live egress or secrets in fixtures; every prior R
keeps at least one pinned regression test green. Failure path: any scenario
red, any mock fallback-200, any live egress → FAIL.

AC11 Docs / protocol / upstream coherence. AGENTS.md, README index, docs
14/15/26/27, R14/R15 contracts consistently state: Apps removed, model
WAIVED, 119 strict-mock corpus, 53/53 parity, 12-test conformance, gateway
3.0.0, upstream v2.3.0 triple (tag→commit→docs), proprietary hosts
UNVERIFIED; 2024-10-07 gets honest negotiation, never a spoofed handshake;
2024-11-05 oldest served; 10 skills listed with zero ui://, tool-only
fallback green; upstream latest-release resolve-tag→commit + handler/DTO
compare recorded as read-only evidence (this contract header), no adoption.
The parameter-to-execution matrix is referenced from the docs. Failure path:
stale prose, version drift (Cargo vs Dockerfile label vs User-Agent
`beacon-mcp/3.0.0` vs serverInfo vs footer), silent vendored-doc overwrite
→ FAIL.

AC12 Full gates on exact SHA. On a clean detached worktree at the recorded
R15 head SHA with this frozen contract: `cargo +1.99.1 fmt --all -- --check`,
`cargo +1.99.1 clippy --workspace --all-targets --locked -- -D warnings`,
`cargo +1.99.1 test --workspace --locked`,
`cargo +1.99.1 build --workspace --release --locked`,
`tests/container/run.sh`, `git diff --check`, plus `gh pr checks` green for
the exact head SHA. Any red gate → FAIL; any gate not run on the exact SHA
→ BLOCKED (not PASS).

## Mandatory test commands (pinned toolchain 1.99.1, exact R15 head SHA TBD)

```sh
cargo +1.99.1 fmt --all -- --check
cargo +1.99.1 clippy --workspace --all-targets --locked -- -D warnings
cargo +1.99.1 test --workspace --locked
cargo +1.99.1 build --workspace --release --locked
tests/container/run.sh
git diff --check
```

Targeted evidence (re-run in gate validation; names illustrative — R15 must
provide at least one regression test per AC1–AC7, new or extended):

```sh
cargo +1.99.1 test -p beacon-mcp --test eval_regression --locked
cargo +1.99.1 test -p beacon-mcp --test eval_conformance --locked
cargo +1.99.1 test -p beacon-mcp --test release_gates --locked
cargo +1.99.1 test -p beacon-mcp --test agent_skills --locked
cargo +1.99.1 test -p beacon-mcp --test resources --locked
cargo +1.99.1 test -p beacon-mcp --test continuation_tokens --locked
cargo +1.99.1 test -p beacon-mcp --test remediation_r15 --locked   # NEW: pagination + param matrix pins
cargo +1.99.1 test -p beacon-mcp --test parity --locked            # 53-op + truncation
cargo +1.99.1 test -p beacon-mcp --test explore_gateway --locked  # expert gateway
```

Fixtures: `crates/beacon-mcp/tests/fixtures/eval-scenarios.json`
(119 scenarios incl. R-011/012/049/050 route.search from/to workaround) plus
R15 additions: two-page packet search with millisecond-tie items across the
boundary; two-page message search + backfill; token-mismatch / tampered /
oversized negatives with hit-counter assertions; explicit-window history
series + observer-comparison fixtures asserting the upstream query carries
the exact window; single-sided-window negatives; hash+filter negative;
region+regionId negative for packets (per matrix rule); mode-mutex negative
for compare. Expected: all listed targets green, zero upstream calls on
every pre-upstream rejection, bounded `maxUpstreamCalls` per scenario,
mock asserts on received upstream query params.

## PASS / FAIL / BLOCKED definitions

- PASS: every AC1–AC12 holds with observed command output on the exact
  recorded R15 head SHA in an isolated worktree; this contract frozen
  (SHA-256 below) before any implementation; no requirement lowered.
- FAIL: any AC observably violated (red test, residue grep hit, wrong
  count/string in discover/tools/resources/skills output, page-2 identical
  to page-1, changed-filter token honored, silent window substitution,
  insecure behavior, doc incoherence, tests asserting only echoed args).
- BLOCKED: any mandatory gate not executed on the exact head SHA, upstream
  compare not recorded, live/proprietary evidence requested but
  unauthorized, or a real contract error found (see below) — verdict stays
  NO-GO; PR stays Draft.

## Negative controls (must fail on unfixed/base trees)

- Base 7977a20: new two-consecutive-pages test for `beacon_packets` /
  `beacon_messages` via `continuation` fails (page 2 repeats page 1; no
  cursor reaches upstream) — required prior-failure proof for AC1.
- Mismatched-filter / tampered-token test against unified packets/messages
  fails on base (token accepted-ignored or page repeated) while the same
  test via `beacon_explore` passes (proves the mechanism existed and the
  unified path was the gap).
- Single-sided `since`-only compare-observer call returns data on base
  (window silently dropped) but must be `INVALID_ARGUMENT` after R15.
- `observerTelemetry` + explicit `since`/`until` returns data on base
  (windows silently dropped) but must be rejected or matrix-documented
  after R15.
- `hash` + `continuation` packets call succeeds on base (continuation
  silently shadowed); after R15 it is rejected or matrix-documented.
- Any tree restoring `eval_model_ab`/`eval-model-ab.py`/model CI job or Apps
  serving paths (`ui://`, mcp-app mime, `io.modelcontextprotocol/ui`)
  fails AC9/AC11 residue greps (PR163 D3/D4 controls carried).
- Any tree with a generic-200 fallback mock (unmatched route → 200) fails
  the strict-fixture tests; any tree widening an expired/out-of-range window
  instead of `INVALID_ARGUMENT` fails AC7.
- R-011/012/049/050 single-hash workaround (`beacon_explore route.search`
  explicit from/to) stays green; `{hash}`-only `beacon_analyze_link`
  stays rejected pre-upstream.

## Contract errors found

None blocking at freeze. Two notes that do NOT require a revised contract:
(1) `detail` on packets/messages/history/compare is consumed as the
budget-tier selector (`tier_for` via `context_for`), which counts as
"applied" in the matrix — implementation must record this rather than treat
it as dropped. (2) Whether upstream packet search enforces `region` vs
`regionId` mutual exclusion is unverified in this plan (vendor openapi lists
both params); the implementation must pin one documented rule and test it —
either choice satisfies AC5 as long as it is enforced pre-upstream and
matrixed. If validation uncovers a further real error in THIS contract,
freeze a revised contract file and re-record its SHA-256 — do not silently
edit.

## Contract SHA-256

Contract-SHA256: c5d655db67f6e55998f972e3b82195036aacfd257d6a81bfe46d7e4c61bdcca9
(Frozen body = every line of this file except the `Contract-SHA256:` line above.
Freeze procedure: replace PENDING-FREEZE with the hex digest of
`grep -v '^Contract-SHA256:' docs/ai-first/contracts/r15-expectation-contract.md | sha256sum`,
then do not edit the file. Verification re-runs that pipeline and must print
the recorded digest. Do not lower requirements to pass.)
