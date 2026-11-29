# Expectation Contract — R17 (complete tool contracts and AI usability)

PR: Bjorkan/beacon-mcp#TBD (`ai-first-fix/17-contract-usability`)
Base branch: `ai-first-fix/16-analysis-semantics`
Base SHA: 708e4a48ec4816d8df0c6be17f014ce2d7b8692d (PR #166 head, approved PASS + green CI 46311850203)
Head SHA (candidate): TBD — R17 PR head to be recorded at gate validation; all ACs bind that exact SHA
Issues: #123 #124 #127 #128 #129 #130 #131. All left open, never closed by this PR
Upstream: MeshCore-Beacon/beacon-server v2.3.0 pinned (tag `7375556c2dbae965883556dbbf0f6c9fb1b334` → commit `4c391b849ade3e3588431526d61a468d51b24a6`, docs `6660c56b2dbae965883556dbbf0f6c9fb1b56440`, published 2026-11-28)
Spec: MCP 2026-07-28 (legacy served back through 2024-11-05; 2024-10-07 honest negotiation only)
Gateway: 3.0.0 (AI-first unified catalog; upstream pin unchanged)

## Purpose

Land R17 as the contract-usability remediation on top of 708e4a4 without
reopening decided scope (Apps removed, real-model WAIVED, 14 tools fixed,
53 public GETs via allowlisted expert gateway). The PR must prove: (a) every
one of the 14 tool descriptions, input schemas and output schemas tells the
truth about what the implementation validates and returns — no R06-era
"deferred" prose for behavior that already shipped; (b) output contracts are
typed per completion state (Complete/Partial/evidence/coverage/sources/
limitations/warnings/nextActions/missing/unsupported) and honored on the
wire, without claiming full JSON Schema 2020-12 from the hand-rolled
subset validator; (c) human-readable identity (name/UUID/pubkey/prefix)
behaves identically across task tools — especially polling/history — with
ambiguity bounded and never guessed; (d) the default summary budget delivers
essential polling+telemetry for a human-readable node name in one call, or
says Partial explicitly; (e) progress delivery documents actual wire truth
(stateless, token-gated, best-effort) with no sessions. PR stays Draft; no
merge/tag/publish/deploy.

## Scope (in scope)

- Audit all 14 tools (`crates/beacon-workflows/src/unified-tool-definitions.json`
  13 entries + `crates/beacon-workflows/src/explore-tool-definitions.json`
  1 entry): names, titles, descriptions, input schemas (required/defaults/
  modes/behavior), output schemas, and served `tools/list` on both protocol
  versions. Discovery == validation == behavior.
- Remove or reconcile every obsolete description referring to deferred R06
  behavior that already shipped (known: `beacon_analyze_link` description;
  sweep for `deferred` / `until R06` / `tracked blocker` residue anywhere in
  tool definitions, code-facing messages, Skills, Resources, Prompts, docs).
- Human-readable identity in task tools: `beacon_polling` and
  `beacon_history` accept the same `id`-or-exact-`name` selector as
  `beacon_node_status`/`beacon_observer_status` (live-verified, bounded,
  cross-type mismatches explicit), OR the contract documents the two-call
  path (`beacon_search` then id call) as the frozen rule with identical
  no-guess guarantees; either way ambiguity returns bounded candidates
  (≤10), never an arbitrary pick. Rules in `unified.rs::single_identity` +
  `resolve_name_live` + `resolver.rs` stay consistent.
- Default summary budget audit (`context.rs` tiers 6/12/20 attempts):
  `beacon_node_status` with a human-readable name returns essential
  polling+telemetry within the Summary budget in one MCP call, or returns an
  explicit Partial with budget evidence — never a silent drop. Resolution
  costs (2 counted searches + verify + `/info` + companions) are accounted.
- Output schemas: replace the current floor (all 13 unified tools require
  only `schemaVersion`+`status`) with typed per-state contracts covering
  complete/partial/evidence/coverage/sources/limitations/warnings/
  nextActions/missing/unsupported, validated against the wire in tests.
  Either extend the supported validator honestly or document the supported
  subset and remove the full-2020-12 implication; never advertise
  unsupported constraints.
- Progress: keep the stateless implementation (watch-channel ended-attempt
  counts, client token only, no totals, no post-completion send, no
  sessions); document the actual wire behavior including JSON
  single-response transport limits; pin it with tests.
- Keep Server Instructions (`server.rs::SERVER_INSTRUCTIONS`), the 10 Skills,
  Resources, and Prompts synchronized (name only the 14 tools; tool-only
  fallback green; no stale prose).

## Explicit non-goals (must NOT happen in this PR)

- No implementation by the planner; this file is a frozen contract only.
- No architecture rewrite: no new server type/endpoint/binary/image, no new
  persistence/session/DB/cache layer, no Events webhooks/replay/outbox,
  no Tasks/Sampling/Roots.
- No re-introduction of MCP Apps, UI extension, ui:// resources, mcp-app
  mime, host harness, or `_meta`-carried UI state.
- No real-model evaluation: no provider/judge/temperature/trial harness,
  no 95% bar, no committed secrets, no score fabrication, no PASS claim
  (WAIVED stays WAIVED).
- No merge, no ready-for-review, no tag, no publish, no deploy, no
  auto-merge; PR stays Draft on a partial stack.
- No history rewrite of the stacked branches; base stays 708e4a4.
- No upstream adoption: pin stays v2.3.0; latest-release resolve-tag→commit
  + handler/DTO compare is read-only evidence, never a silent
  vendored-document overwrite.
- No closing of epic or issues #123 #124 #127 #128 #129 #130 #131.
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
method/tool/status/latency only; toolchain 1.99.1.

## Deficiencies (base 708e4a4 → to-fix in R17; observed vs hypothesis marked)

D1 Stale R06 prose on a shipped mode. Observed on base
(`crates/beacon-workflows/src/unified-tool-definitions.json:1094`,
`beacon_analyze_link` description): "Deferred modes return Unsupported
until R06; see beacon_explore route.search with from/to." R06 implemented
directional out/in/either and R16 reworked `either` into two upstream reads;
no unified path still returns "Unsupported until R06" for these modes. The
sentence is factually obsolete and contradicts the implemented behavior.
Hypothesis on harm (unexecuted, near-certain): model clients read the
deferred warning and route around the task tool to `beacon_explore`,
defeating the AI-first catalog.

D2 Residual deferred prose on the history path. Observed on base
(`crates/beacon-workflows/src/unified.rs:2042-2052`): the catch-all source
arm reports `"history source {source} is not implemented (tracked
blocker)"` with limitation `"{source} deferred"`. For genuinely unknown
source strings this is correct, but the wording implies planned work and no
sweep proves no other `deferred`/`tracked blocker` residue survives in
tool definitions, user-facing messages, Skills, Resources, Prompts, or
docs. R17 must grep-sweep and reconcile every hit (fix wording or record
the live behavior), not just D1.

D3 Output schemas promise almost nothing. Observed on base: all 13 unified
entries declare `outputSchema.required: ["schemaVersion", "status"]` only
(`unified-tool-definitions.json:26,192,323,439,578,708,871,1022,1144,1280,
1410,1556,1702`), while the served envelopes always carry `subject`,
`query`, `data`, `evidence`, `coverage`, `sources`, `limitations`,
`warnings`, `nextActions` (`unified.rs:78-110 envelope_json`). No
server-side output validation exists — only `validate_tool_input`
(`server.rs:312+`) guards inputs. Hypothesis (unexecuted): a regression
that drops `evidence`/`coverage`/`limitations` from any completion state
passes all current schema gates. R17 must type the per-state output
contracts and assert them against the wire.

D4 Draft 2020-12 over-claim. Observed on base: every tool definition
declares `"$schema": "https://json-schema.org/draft/2020-12/schema"`, but
the enforced validator is a hand-rolled subset
(`server.rs:59-310`): local `#/` `$ref` only, `oneOf`/`anyOf`/`not`/
`allOf`/`if`-`then`-`else`, `type` (incl. type arrays), `const`, `enum`,
`format: uuid` only, `min/maxLength`, `pattern`, `minimum`/`maximum`/
`exclusiveMinimum`, `min/maxItems` + `items`, `required`, `properties`,
`additionalProperties`; unknown keywords ignored (`server.rs:306-309`).
Missing versus real 2020-12 (non-exhaustive): `exclusiveMaximum`,
`multipleOf`, `prefixItems`, `contains`/`minContains`/`maxContains`,
`dependentRequired`/`dependentSchemas`, `unevaluatedProperties`,
non-uuid `format` assertions, `$dynamicRef`/vocabulary handling. R17 must
either implement a suitable validator or explicitly document and test the
supported subset and remove the implication that arbitrary 2020-12
constraints are enforced.

D5 Identity selectors differ across task tools. Observed on base:
`beacon_node_status` accepts `id`+`name` (+`iata`); `beacon_observer_status`
accepts `id`+`name` (+`iata`); but `beacon_polling` accepts only `id` plus
area filters (`id,iata,iatas,region,regionId,scope,limit,detail,
continuation` — no `name`), and `beacon_history` requires `id`
(`unified.rs:2022-2025`, no `name` in its props). `single_identity` is
enforced only in `node_status` (`unified.rs:1016`) and `observer_status`
(`unified.rs:1361`); `polling` id-path (`unified.rs:1760`) and `history`
(`unified.rs:1938+`) have no name path. Consequence: a caller holding only
a human-readable name needs two MCP calls for polling/history but one for
status — with no documented rule and no identical no-guess guarantee on
the polling/history side.

D6 Name-path cost against the Summary budget is unpinned. Observed on base:
`resolve_name_live` issues two counted upstream searches
(`unified.rs:442-470`, `call_counted` on `beacon_search_nodes` +
`beacon_search_observers`), then `node_status` pays `verify_node`
(`node.get`), `server_info_cached` (`/info`), plus companions (polling,
telemetry, poller when applicable) against `Tier::Summary` = 6 attempts
(`context.rs:20-26`). Hypothesis (unexecuted, must be proven by a failing
test on base): a summary `beacon_node_status` by name on a poller node
(2 searches + verify + info + polling + telemetry + poller = 7 counted
attempts) exhausts the budget and degrades to Partial, while the same call
by UUID stays Complete (5 attempts). R17 must either keep the one-call
name path inside budget for essential polling+telemetry or return an
explicit Partial with budget evidence — pinned by test, never silent.

D7 Progress has code but no frozen wire contract. Observed on base
(`server.rs:913-994`): progress notifications are best-effort monotone
ended-attempt counts, sent only when the client supplied a progress token,
never after completion, never blocking the deadline (100 ms timeout),
biased `select!` may skip a final update by design, and Streamable-HTTP
JSON single-response mode may not carry mid-request updates at all; the
watch count plus final evidence are authoritative. No doc freezes this, and
no test pins the no-token path, the no-post-completion rule, or the
JSON-mode limitation. R17 must document the truth and pin it; no sessions
for progress (frozen non-goal).

D8 Instruction/skill/resource/prompt drift risk. Observed on base:
`SERVER_INSTRUCTIONS` (`server.rs:389`) and the 10 Skills
(`crates/beacon-mcp/skills/*`) name task tools first, but nothing pins that
every tool rename/description/behavior change in R17 lands in all four
surfaces plus `docs/ai-first/param-matrix.md` and the frozen discovery
JSONs. R17 must add the sync check (tool-only tasks complete without
Skills support; zero ui:// residue).

## Acceptance criteria (all must hold on exact R17 head SHA; TBD at validation)

AC1 Discovery == validation == behavior; exactly 14. Served `tools/list`
on both protocol versions byte-matches the frozen JSONs (13 unified + 1
explore) in the fixed order; every documented required field is enforced
pre-upstream with zero upstream calls on rejection; every documented
default (limit 20, detail summary, ranges) is applied, never silently
dropped; unknown keys rejected; old 55 names return clean
`INVALID_ARGUMENT` with no alias; limit > 50 rejected. Failure path: any
served/validated/documented mismatch, any ignored filter, any alias → FAIL.

AC2 No stale prose. Case-insensitive grep over tool definitions,
user-facing messages, Skills, Resources, Prompts, Server Instructions,
README index, and `docs/ai-first/*` finds zero live claims of deferred
R06 behavior for shipped modes (D1 sentence gone or reconciled; D2
wording reconciled to "unknown source; supported sources are
nodeTelemetry/observerTelemetry/nodeActivity/observerActivity"); each
remaining `deferred`/`until R..`/`tracked blocker` hit, if any, cites the
live behavior and the covering test. Failure path: any stale-mode claim or
unexplained residue → FAIL.

AC3 Typed, wire-honored output contracts. Every tool ships an outputSchema
that types the envelope per completion state: required `schemaVersion`,
`status`, `subject`, `query`, `data`, `evidence`, `coverage`, `sources`
with state-correct shapes; `Partial` additionally requires non-empty
`warnings` plus per-section `evidence`; `AmbiguousEntity` requires bounded
`candidates`; `NotFound`/`Unsupported`/`Unavailable` require the reason in
`coverage`/`limitations` (no fabricated zeros); `missing` vs
`unsupported` explicitly distinguished. Wire tests assert the schema
against real `tools/call` payloads for all six states. Failure path: any
state served that its outputSchema does not describe, or any required
field droppable without a red test → FAIL.

AC4 Honest validator scope. The `$schema` 2020-12 declaration is either
backed by a suitable validator or the repo documents the exact supported
subset (D4 list, verified against code) plus an explicit
unsupported-keyword policy, with tests proving supported keywords enforce
and unsupported ones do not silently change decisions. Failure path:
2020-12 claim with subset enforcement, or undocumented divergence → FAIL.

AC5 Identity no-guess everywhere. Node/observer names, UUIDs, pubkeys, and
prefixes resolve through one documented rule on every task tool that takes
an identity: exact match resolves deterministically; collisions return
bounded candidates (≤10) with `AmbiguousEntity`; cross-type misuse
(observer UUID to a node path and reverse) is an explicit validation
error; pubkey/prefix sent directly to a task tool is rejected
pre-upstream with a `beacon_search`-first directive; nothing is ever
picked arbitrarily. `beacon_polling`/`beacon_history` either accept `name`
under the same rule or the contract records the two-call path with the
same guarantees, and tests pin whichever rule ships. Failure path: any
arbitrary pick, unbounded candidates, silent cross-type acceptance, or
name accepted on one tool but mishandled on another → FAIL.

AC6 One-call diagnostics in budget or explicit Partial. Summary
`beacon_node_status` by human-readable name returns essential polling +
telemetry evidence in one MCP call within the Summary budget on the
reference fixture (poller and non-poller nodes); if the budget cannot
cover the name path, the envelope is an explicit `Partial` whose evidence
names the budget outcome and whose coverage states what was omitted —
suppressed/skipped sections always carry evidence, never silence. Failure
path: essential section silently dropped, budget exhaustion presented as
`Complete`, or UUID-vs-name divergence in section content → FAIL.

AC7 Progress wire truth, no sessions. Documented behavior matches code:
token-gated only, monotone ended-attempt counts, no totals, no
post-completion send, 100 ms non-blocking cap, `select!` bias may skip a
trailing update, JSON single-response mode may deliver zero mid-request
updates while final evidence stays authoritative; no sessions, no replay,
no persistence. Tests pin: no-token call succeeds with no crash; token
call never sends after completion; evidence count is authoritative even
when notifications are absent. Failure path: progress invents totals,
blocks the deadline, sends post-completion, or requires a session → FAIL.

AC8 Instructions/Skills/Resources/Prompts synchronized. Server
Instructions, all 10 Skills, Resources, and Prompts name only the 14 tools
with current descriptions/modes; tool-only tasks (no Skills support)
complete end-to-end; zero `ui://`, mcp-app mime, or `_meta` UI-state
residue. Failure path: any stale tool name/mode, any task requiring
Skills, any Apps residue → FAIL.

AC9 Specialist access preserved. 53/53 public-wire parity via
`beacon_explore.execute` with filters/limits/cursors/path-ids and error
negatives stays green; frozen discovery JSONs still match served output;
no-public-ws-ticket holds. Failure path: any op reachable only via direct
client, any ignored explore filter, any old-name alias → FAIL.

AC10 Deterministic evals green (R01–R16 re-check). 119-scenario corpus
passes bounded-cost on the strict fail-closed mock; 12/12 conformance
green; R14/R15/R16 pins green (incl. continuation two-page-distinct,
window pins, param matrix, direction 3-mode, scope isolation, polling
mixed-error matrix); no live egress or secrets in fixtures; every prior R
keeps at least one pinned regression test green. Failure path: any
scenario red, any mock fallback-200, any live egress → FAIL.

AC11 Full gates on exact SHA. On a clean detached worktree at the recorded
R17 head SHA with this frozen contract: `cargo +1.99.1 fmt --all --
--check`, `cargo +1.99.1 clippy --workspace --all-targets --locked --
-D warnings`, `cargo +1.99.1 test --workspace --locked`, `cargo +1.99.1
build --workspace --release --locked`, `tests/container/run.sh`,
`git diff --check`, plus `gh pr checks` green for the exact head SHA. Any
red gate → FAIL; any gate not run on the exact SHA → BLOCKED (not PASS).

AC12 Docs / protocol / upstream coherence. AGENTS.md, README index, docs
14/15/26/27, param-matrix, R15/R16/R17 contracts consistently state: Apps
removed, model WAIVED, 119 strict-mock corpus, 53/53 parity, 12-test
conformance, gateway 3.0.0, upstream v2.3.0 triple (tag→commit→docs),
proprietary hosts UNVERIFIED; 2024-10-07 gets honest negotiation, never a
spoofed handshake; 2024-11-05 oldest served; validator subset (AC4) and
progress truth (AC7) stated identically everywhere. Upstream
latest-release resolve-tag→commit + handler/DTO compare recorded as
read-only evidence (this contract header), no adoption. Failure path:
stale prose, version drift (Cargo vs Dockerfile label vs User-Agent
`beacon-mcp/3.0.0` vs serverInfo vs footer), silent vendored-doc overwrite
→ FAIL.

## Required tests (pinned toolchain 1.99.1, exact R17 head SHA TBD)

```sh
cargo +1.99.1 fmt --all -- --check
cargo +1.99.1 clippy --workspace --all-targets --locked -- -D warnings
cargo +1.99.1 test --workspace --locked
cargo +1.99.1 build --workspace --release --locked
tests/container/run.sh
git diff --check
```

Targeted evidence (re-run in gate validation; names illustrative — R17 must
provide at least one regression test per AC3/AC4/AC5/AC6/AC7, new or
extended):

```sh
cargo +1.99.1 test -p beacon-mcp --test eval_regression --locked
cargo +1.99.1 test -p beacon-mcp --test eval_conformance --locked
cargo +1.99.1 test -p beacon-mcp --test release_gates --locked
cargo +1.99.1 test -p beacon-mcp --test agent_skills --locked
cargo +1.99.1 test -p beacon-mcp --test resources_prompts --locked
cargo +1.99.1 test -p beacon-mcp --test remediation_r17 --locked   # NEW: contracts + identity + budget + progress pins
cargo +1.99.1 test -p beacon-mcp --test schema_contracts --locked # validator-subset pins
cargo +1.99.1 test -p beacon-mcp --test unified_catalog --locked  # 14-tool order + one-call status
cargo +1.99.1 test -p beacon-mcp --test parity --locked           # 53-op + truncation
cargo +1.99.1 test -p beacon-mcp --test explore_gateway --locked # expert gateway
```

At least one NEW test must demonstrably FAIL on base 708e4a4
(prior-failure proof): e.g. `polling`/`history` called with `{name}`
(rejected on base: `Unrecognized key: "name"`), or an output-shape test
requiring `evidence`+`coverage` in outputSchema required-lists (absent on
base), or a summary-by-name poller-node budget test asserting essential
polling+telemetry `Complete` in one call (degrades on base). The gate log
must quote the base failure and the head pass.

Fixtures: `crates/beacon-mcp/tests/fixtures/eval-scenarios.json`
(119 scenarios) plus R17 additions: named node with human-readable name +
poller/non-poller variants with hit-counter + upstream-query assertions
(resolution searches, verify get, `/info`, polling, telemetry, poller);
`name`-to-`polling`/`history` fixtures; all-six-completion-state envelopes
(Complete/Partial/AmbiguousEntity/NotFound/Unsupported/Unavailable) with
`missing` vs `unsupported` cases; validator-subset matrices (supported
keywords enforce; unsupported 2020-12 keywords do not change decisions);
progress fixtures (no-token success; token monotone non-decreasing; zero
post-completion sends). Expected: all listed targets green, zero upstream
calls on every pre-upstream rejection, bounded `maxUpstreamCalls` per
scenario, mock asserts on received upstream queries (exact scope/name
filters applied locally; no invented query params).

## PASS / FAIL / BLOCKED definitions

- PASS: every AC1–AC12 holds with observed command output on the exact
  recorded R17 head SHA in an isolated worktree; this contract frozen
  (SHA-256 below) before any implementation; no requirement lowered.
- FAIL: any AC observably violated (red test, residue grep hit, wrong
  count/string in discover/tools/resources/skills output, name-path budget
  exhaustion presented as Complete, arbitrary identity pick, invented
  progress totals, temporary-as-absence, insecure behavior, doc
  incoherence).
- BLOCKED: any mandatory gate not executed on the exact head SHA, upstream
  compare not recorded, live/proprietary evidence requested but
  unauthorized, or a real contract error found (see below) — verdict stays
  NO-GO; PR stays Draft.

## Negative controls (must fail on unfixed/base trees)

- Base 708e4a4: NEW `polling {name}` / `history {name}` one-call test fails
  (base rejects `name`: `Unrecognized key`) — required prior-failure proof
  for AC5 unless the contract records the two-call rule, in which case the
  two-call no-guess test must still fail-then-pass on its ambiguity bound.
- Output-shape test requiring per-state `evidence`/`coverage`/`limitations`
  in outputSchema required-lists fails on base (only `schemaVersion` +
  `status` required) but passes after R17 — required prior-failure proof
  for AC3.
- Summary-by-name poller-node budget test fails on base (Partial via
  budget exhaustion, or essential section missing) but meets AC6 after R17
  (Complete in budget or explicit Partial with budget evidence).
- Validator test asserting an unsupported 2020-12 keyword (e.g.
  `exclusiveMaximum` / `multipleOf` / `prefixItems`) is NOT enforced must
  hold on any tree; a tree claiming full 2020-12 conformance fails AC4.
- Progress test with no token succeeds with zero notifications on any
  tree; a tree sending progress without a token, after completion, or from
  a session/state store fails AC7.
- Any tree restoring `eval_model_ab`/`eval-model-ab.py`/model CI job or Apps
  serving paths (`ui://`, mcp-app mime, `io.modelcontextprotocol/ui`)
  fails AC8/AC12 residue greps.
- Any tree with a generic-200 fallback mock (unmatched route → 200) fails
  the strict-fixture tests; any tree retrying immediately on `Retry-After`
  fails the taxonomy pins.
- R-011/012/049/050 single-hash workaround (`beacon_explore route.search`
  explicit from/to) stays green; `{hash}`-only `beacon_analyze_link`
  stays rejected pre-upstream.
- Bidirectional claim from single-direction evidence fails AC3/AC12 on any
  tree; invented-zero telemetry (missing reported as 0) fails AC3.

## Contract errors found

None blocking at freeze. Two notes that do NOT require a revised
contract: (1) Upstream `/stats/scopes` genuinely has no `scope` query
parameter, so scope isolation stays a local exact case-sensitive filter —
R17 prose must say so wherever scope filtering is described. (2) The
`section_outcome` collapse (`ResourceExhausted`/`ResponseTooLarge` →
`unavailable`, `Timeout` → `unavailable` at `unified.rs:408-419`) is the
frozen taxonomy floor; R17 output contracts must type these wire outcomes
as they are, not as a new taxonomy. If validation uncovers a further real
error in THIS contract, freeze a revised contract file and re-record its
SHA-256 — do not silently edit.

## Contract SHA-256

Contract-SHA256: f86ba2644b7ddebd34d2a27c719ac6abbb72345cc4b1dad1017c82ab4b06025b
(Frozen body = every line of this file except the `Contract-SHA256:` line above.
Freeze procedure: replace PENDING-FREEZE with the hex digest of
`grep -v '^Contract-SHA256:' docs/ai-first/contracts/r17-expectation-contract.md | sha256sum`,
then do not edit the file. Verification re-runs that pipeline and must print
the recorded digest. Do not lower requirements to pass.)
