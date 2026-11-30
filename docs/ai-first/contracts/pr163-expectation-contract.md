# Expectation Contract — PR #163 (remove MCP Apps, repair AI-first gates)

PR: Bjorkan/beacon-mcp#163 (`Remove MCP Apps and repair remaining AI-first correctness/release gates (NO-GO)`)
Base branch: ai-first-fix/12-release
Base SHA: eae85714ebb98c87d05912a5899363d3738fb6a9 (R12 head, PR #162 Draft)
Head SHA (candidate): c3f73beff9cdf1796b4b45b8fcda0703341474e3 (13 stacked commits + 1 fix commit)
Issues: epic #120; sub-issues #121 #133 #134 #135; Apps issue #132 (closed not_planned)
Upstream: MeshCore-Beacon/beacon-server v2.3.0 pinned (tag `7370576c1442ac880fbe7f45f6aaa9d5e7b56403` → commit `4c391b849ade3e35884315126d61a468d51b24a6`, docs `6660c56b2dbae965836556dbbf0f6c9fb1b06640`)
Spec: MCP 2026-07-28 (legacy served back through 2024-11-05; 2024-10-07 honest negotiation only)
Gateway: 3.0.0 (AI-first unified catalog; upstream pin unchanged)

## Purpose

Land PR #163 as the Apps-removal + correctness-gate repair on top of R12, staying Draft
on the stacked ai-first-fix chain. The PR must prove: (a) MCP Apps fully removed with no
UI extension, no ui:// resources, no mcp-app mime, no host harness; (b) the P0 stack
overflow in tools/call fixed by heap-pinning; (c) the real-model A/B gate fully waived
per maintainer binding decision (WAIVED, never PASS, nothing fabricated); (d) P1 A–E
behavior (budget/deadline/cancel/progress, identity/capabilities/polling,
text/evidence/semantics, schemas/53-op parity) intact and covered by the deterministic
corpus (119 scenarios), 53-op public-wire parity, and 12-test conformance.

## Scope (in scope)

- Apps-removal verification across source, tests, fixtures, docs, contracts.
- Stack-safety repair: `server.rs` call_tool, `budget.rs` run_with_budget_and_progress,
  `unified.rs` execute dispatch.
- Resolver NotFound tolerance for missing observer search.
- Real-model gate removal: CI, release-evidence, harness scripts/tests, docs.
- Request-local /info cache shared by capabilities/node_status/polling.
- Doc/contract coherence updates (AGENTS, CHANGELOG, 14/15/26/27, R11/R12 contracts, README).

## Explicit non-goals (must NOT happen in this PR)

- No re-introduction of MCP Apps, UI extension (`io.modelcontextprotocol/ui`), ui://
  resources, mcp-app mime, host-driven views, or `_meta`-carried UI state.
- No real-model evaluation: no provider, judge, temperature/trial harness, 95% bar,
  committed secrets, or model-performance report. Historical commits/reports stay as
  history; nothing is re-litigated or re-scored.
- No merge, no ready-for-review, no tag, no publish, no deploy, no auto-merge.
- No history rewrite of the stacked branches; base stays eae8571.
- No upstream adoption: pin stays v2.3.0; latest-release resolve-and-compare is
  read-only evidence, never a silent vendored-document overwrite.
- No closing of epic #120 or sub-issues from this PR.

## Frozen architecture (regression floor, do not renegotiate)

One server type/endpoint/binary/image; exactly 14 MCP tools in fixed order
(beacon_capabilities, beacon_search, beacon_node_status, beacon_observer_status,
beacon_network_status, beacon_polling, beacon_history, beacon_analyze_network,
beacon_analyze_link, beacon_routes, beacon_compare, beacon_packets, beacon_messages,
beacon_explore); 53 public REST GETs reachable (ws-ticket internal only); 10 skills with
tool-only fallback; no Tasks/Events/Sampling/Roots/webhooks/replay/auth/persistence;
stateless read-only GET allowlist; lists default 20, reject above 50; single jittered
retry only for transient/502/503/504 without Retry-After; 5xx messages redacted; no
packet/message bodies, auth headers, upstream bodies, stack traces, or env values in
logs; access log carries method/tool/status/latency only.

## Deficiencies (base eae8571 → fixed or to-verify in candidate c3f73be)

D1 Stack overflow in tools/call (P0, fixed in c3f73be, verified present-state).
Base has zero `Box::pin` in `crates/beacon-mcp/src/server.rs`, `crates/beacon-api/src/budget.rs`,
`crates/beacon-workflows/src/unified.rs` (verified: `git show eae8571:<file> | grep -c Box::pin` = 0/0/0).
Candidate heaps-pins at three sites: `server.rs:900-916` (boxed dispatch future +
comment), `server.rs:926` (`Box::pin(workflow)` in the progress branch),
`budget.rs:270` (`Box::pin(CURRENT.scope(state, fut))` + comment),
`unified.rs:282-297` (each of the 13 dispatch branches `Box::pin(...).await` + comment).
Observed: `cargo +1.99.1 test -p beacon-mcp --test agent_skills
core_tools_work_without_skills` passes on head with default RUST_MIN_STACK (0.10s, ok).
Hypothesis (not re-executed at base): on base this test overflows the stack in the
unoptimized test profile because `tokio::pin!`-held large match future lived on the
stack. Mechanism is consistent with the three-site fix; treat base-overflow as
hypothesis, head-pass as observed fact.

D2 Observer-search 404 propagated as fatal (P0, regressed inside this stack by 219c9a2,
fixed in c3f73be). 219c9a2 changed the `collect` closure to `let data = result?;`,
so the strict fail-closed mock (no `/api/v1/observers` search route →
`crates/beacon-mcp/tests/support/eval_mock.rs` falls through to 404) made R-007/R-008
name resolution fail instead of returning AmbiguousEntity from the two colliding node
hits (`eval_mock.rs:182-187`: two `Kalle` node items). Candidate `unified.rs:456-460`
tolerates `ErrorCode::NotFound` as empty candidates while still propagating validation,
deadline, exhaustion, and transport errors. Observed: `eval_regression` 4/4 pass on
head, R-007/R-008 expect `AmbiguousEntity` + `Kalle` with `maxUpstreamCalls: 3`
(`fixtures/eval-scenarios.json:1891` region aside, R-007 block verified).
Hypothesis (not executed at 219c9a2..ff3c61c): corpus R-007 fails on those intermediate
SHAs. The code path (`result?` + mock 404) makes this near-certain but unexecuted.

D3 Real-model gate remnants (P0, removed across stack + c3f73be, verify-no-residue).
Observed on head: `scripts/eval-model-ab.py` deleted, `tests/eval_model_ab.rs` deleted
(463 lines in stack diff), `docs/ai-first/28-real-model-gate.md` deleted,
`tests/fixtures/r10_host_harness.mjs` deleted, `tests/mcp_apps.rs` deleted,
`docs/ai-first/12-mcp-apps.md` + `25-r10-real-mcp-apps.md` deleted, `.github/workflows/ci.yml`
contains no `model`/`eval` job refs, `docs/ai-first/release-evidence.json` reads
`status: WAIVED` with explicit no-PASS/no-fabrication scope. c3f73be also removed
`eval_mock` `__eval_reset`/`base_url` helpers. To-verify: full-tree grep for
`eval-model-ab`, `eval_model_ab`, `28-real-model`, `release-readiness`, `95%`, and any
`tasks`/`sampling`/`roots` extension advertisement must return only historical
(CHANGELOG/history) or test-negative mentions.

D4 Apps-removal completeness (P1-A, done in stack, verify-no-residue).
Observed on head: source grep for `mcp_apps|ui://|modelcontextprotocol/ui` in
`crates/beacon-mcp/src/` returns only unrelated `_meta` protocol-metadata handling
(`server.rs:1059-1066`, `request_logging.rs:60`) — no UI extension served.
`release_gates.rs: skills_listed_without_ui_with_tool_only_fallback` passes (10 skills,
0 ui:// resources, tool-only call ok); `version_and_extensions_coherent` passes
(`io.modelcontextprotocol/ui` null, skills object, banned `tasks/sampling/roots/event`
absent); eval R-107 asserts skills extension advertised with zero upstream calls;
R-109 asserts `beacon://docs/v1/overview` present and
`ui://beacon` / `text/html;profile=mcp-app` / `io.modelcontextprotocol/ui` absent.
`resources.rs:99-106` asserts exactly 14 resource templates (was 15 with Apps).
To-verify: `resources_prompts.rs` doc/template counts and `registry_parity` 53-op
frozen discovery JSONs unchanged except reviewed contract deltas.

D5 Request-local /info sharing (P1-C, in c3f73be, observed code + passing tests).
`budget.rs:279-290` (`cached_info`/`store_info`, success cached, failures never cached);
`unified.rs:174-188` (`server_info_cached`); used by `capabilities` (`unified.rs:301-321`),
`polling` gate (`unified.rs:1512-1555`: disabled-feature → Unsupported with zero further
hits; pre-2.3 → Unsupported naming server version), node/observer status paths.
To-verify: polling Unsupported paths cost exactly 1 upstream call (server.info) and a
failed /info never reads as "polling disabled".

D6 Single-hash mode stays removed (contract, covered by workaround corpus).
`unified.rs:2052-2056` rejects `{hash}`-only `beacon_analyze_link` pre-upstream
(`from and to hop hashes are required (single-hash mode removed)`); eval R-011/012/049/050
prove the `beacon_explore` `route.search` explicit from/to workaround on the public wire
(mock `eval_mock.rs` route.search from/to branch returns `aabbccdd`).

## Acceptance criteria (all must hold on exact candidate SHA c3f73be)

AC1 Apps gone. `server/discover` advertises `io.modelcontextprotocol/skills`, does NOT
advertise `io.modelcontextprotocol/ui`; `resources/list` contains zero `ui://` URIs and
zero `text/html;profile=mcp-app`; `resources/templates/list` returns exactly 14;
`tools/list` returns exactly the 14 fixed-order tools on both 2026-07-28 and 2024-11-05;
full-tree source grep finds no `ui://`, `mcp-app`, `modelcontextprotocol/ui` serving
path. Failure path: any ui:// resource or ui extension object → FAIL.

AC2 Stack-safe tools/call. `agent_skills::core_tools_work_without_skills` passes with
default (unset) RUST_MIN_STACK; full `cargo +1.99.1 test --workspace --locked`
(unoptimized) passes with no stack-overflow abort in any target. Failure path: any
`thread '<..>' has overflowed its stack` in any test target → FAIL (regression of D1).

AC3 Real-model gate WAIVED, not passed, not resurrected. `release-evidence.json`
`status` is `WAIVED` with no-scores-claimed wording; no `eval_model_ab` target, no
`scripts/eval-model-ab.py`, no `28-real-model-gate.md`, no model/provider/judge job in
`ci.yml`; docs (AGENTS/14/26/27/README) state WAIVED/OUT OF SCOPE identically.
Failure path: any blocking provider-gated job, any fabricated score, any `PASS` claim
for model evaluation → FAIL.

AC4 Budget/deadline/cancel/progress. Attempt permits held until HTTP-end and counted in
`completed` progress (`budget.rs:301-337` unit test green); client cancel yields
`DEADLINE_EXCEEDED`/`Cancelled` distinctly from HTTP timeout (conformance
`client_abort_is_distinct_from_http_timeout` green); progress notifications only when
the client supplied a token, never fabricated totals; detail tiers summary 6/12s/3,
standard 12/20s/4, full 20/30s/4 (`server.rs:867-878`); queue wait counts toward
deadline. Failure path: unbounded wait, progress without token, cancel indistinguishable
from timeout → FAIL.

AC5 Identity/capabilities/polling honesty. R-007/R-008 return AmbiguousEntity with
bounded candidates and `maxUpstreamCalls ≤ 3`; colliding/unknown identities never
guessed; polling on pre-2.3 or explicitly-disabled servers returns Unsupported with no
further upstream reads; assignment (polling) vs claim/targets/slots (poller) reported
as distinct sections with per-section status; unknown id → NotFound, rate-limit/5xx
with empty sections → Unavailable (never converted to nonexistence). Failure path:
guess on collision, 404-vs-503 confusion, failed-/info implying disabled → FAIL.

AC6 Text/evidence/semantics. Every unified envelope carries `schemaVersion`, `status`
(one of Complete/Partial/AmbiguousEntity/NotFound/Unsupported/Unavailable), `subject`,
`query`, `data`, `evidence`, `coverage`, `sources`, `limitations`, `warnings`,
`nextActions`; text block carries only status/coverage/limitations/next-actions
(≤2000 chars), never duplicates structured data and never prints packet/message bodies;
evidence entries are per-section with outcome status (ok/missing/unknown/disabled/
unsupported/unavailable/error/truncated/derived), source op, effective query, fetch
time, and error detail; read evidence attached from actual completed HTTP attempts
(`result.rs:308+` `attach_read_evidence`). Failure path: invented provenance, zero-as-
missing confusion, body text in logs/text → FAIL.

AC7 Schemas + 53-op parity. All 53 registry ops reachable via public
`beacon_explore.execute` with non-default filters/limits/cursors/path-ids and error
negatives (`eval_regression::public_wire_parity_53_with_filters_and_negatives` green);
frozen discovery JSONs (`unified-tool-definitions.json` 13 + `explore-tool-definitions.json` 1)
match dispatch; old 55 names rejected with clean INVALID_ARGUMENT and no alias
(`release_gates::old_fifty_five_names_rejected_without_alias` green); list limits
default 20 / reject > 50; region vs regionId (and scope/scopes, payloadType(s),
routeType(s)) mutual-exclusion enforced pre-upstream. Failure path: any op reachable
only via direct client, any ignored filter, any old-name alias → FAIL.

AC8 Deterministic evals green. 119-scenario corpus passes with bounded cost on the
strict fail-closed mock (`eval_corpus_passes_with_bounded_cost` green, observed 4/4 in
`eval_regression`); 12/12 conformance green (11 tokio + 1 sync test in
`eval_conformance.rs`); no live egress or secrets in fixtures
(`fixtures_contain_no_live_egress_or_secrets` green). Failure path: any corpus scenario
red, any mock fallback-200, any live egress → FAIL.

AC9 Upstream failure taxonomy. Unknown well-formed node/packet/trace ids → 404 →
NotFound; 429 → RESOURCE_EXHAUSTED; 503 with Retry-After → DEADLINE_EXCEEDED without
immediate retry; 5xx messages redacted; upstream outage surfaces as tool error
(`isError`), gateway health stays green, no runaway retry loop. Security: no
caller-controlled host/path/credentials/headers/admin route reaches
`Operation` enum (`client.rs`); URL/body lengths bounded; no auth headers or bodies in
logs or metrics (unknown names bucket to fixed `unknown_tool`). Failure path:
immediate retry on Retry-After, outage-unhealthy gateway, payload in logs → FAIL.

AC10 Docs/protcol/upstream contracts. AGENTS.md, README index, docs 14/15/26/27, R11/R12
contracts consistently state: Apps removed, model WAIVED, 119 strict-mock corpus,
53/53 public-wire parity, 12-test conformance, gateway 3.0.0, upstream v2.3.0 pin with
tag→commit→docs triple; 2024-10-07 gets honest version negotiation, never a spoofed
handshake; proprietary hosts marked UNVERIFIED. Upstream latest-release
resolve-tag→commit + handler/DTO compare recorded as read-only evidence (no adoption).
Failure path: stale Apps/model-bar prose, version drift (Cargo vs Dockerfile label vs
User-Agent vs serverInfo vs footer), silent vendored-doc overwrite → FAIL.

AC11 Release hygiene. PR stays Draft; no merge/auto-merge/ready-tag; no tag/publish/
deploy from this stack; `ci.yml` publish-image gate still limited to `main`/`v*`
(`needs: [test, container]` on head); production image referenced by immutable
SHA/digest via BEACON_MCP_IMAGE, never built on host; epic #120 and sub-issues left
open. Failure path: any of the above violated → FAIL/BLOCKED release.

AC12 Full gates on exact SHA. On a clean detached worktree at c3f73be with this frozen
contract: `cargo +1.99.1 fmt --all -- --check`, `cargo +1.99.1 clippy --workspace
--all-targets --locked -- -D warnings`, `cargo +1.99.1 test --workspace --locked`,
`cargo +1.99.1 build --workspace --release --locked`, `tests/container/run.sh`,
`git diff --check`, plus `gh pr checks 163` green for the exact head SHA. Any red gate
→ FAIL; any gate not run on the exact SHA → BLOCKED (not PASS).

## Negative controls (must fail on unfixed/base trees)

- Base eae8571 (zero Box::pin): stack-safety AC2 has no boxing evidence; head-only
  fix must be the delta (hypothesis-flagged, see D1).
- Intermediate 219c9a2..ff3c61c (`result?` in collect): R-007/R-008 must fail with a
  404-propagated error instead of AmbiguousEntity (hypothesis-flagged, see D2).
- Base resources/templates count 15 (with Apps) vs head 14: `resources.rs` 14-assertion
  must fail on base.
- R-109 absence assertions (`ui://beacon`, mcp-app mime, ui extension id) must fail on
  any tree reintroducing Apps serving paths.
- Any tree restoring `eval_model_ab`/`eval-model-ab.py`/model CI job fails AC3/AC11
  residue greps.

## Mandatory test commands (pinned toolchain 1.99.1, exact SHA c3f73be)

```sh
cargo +1.99.1 fmt --all -- --check
cargo +1.99.1 clippy --workspace --all-targets --locked -- -D warnings
cargo +1.99.1 test --workspace --locked
cargo +1.99.1 build --workspace --release --locked
tests/container/run.sh
git diff --check
```

Targeted evidence (already observed green on head; re-run in gate validation):

```sh
cargo +1.99.1 test -p beacon-mcp --test agent_skills core_tools_work_without_skills --locked
cargo +1.99.1 test -p beacon-mcp --test eval_regression --locked
cargo +1.99.1 test -p beacon-mcp --test eval_conformance --locked
cargo +1.99.1 test -p beacon-mcp --test release_gates --locked
cargo +1.99.1 test -p beacon-mcp --test resources --locked
```

Fixtures: `crates/beacon-mcp/tests/fixtures/eval-scenarios.json` (119 scenarios;
R-007/R-008 AmbiguousEntity Kalle; R-011/012/049/050 route.search from/to workaround;
R-107 discover/skills-no-UI; R-108 fixed 14 order; R-109 resources-no-UI);
`crates/beacon-mcp/tests/support/eval_mock.rs` (strict fail-closed, Kalle collision pair,
route.search from/to branch, no observer-search route → 404); `tests/fixtures/tool-names.json`
(55 old names for rejection test). Expected: all listed targets green, zero upstream calls
on discover/tools-list/resources assertions, bounded `maxUpstreamCalls` per scenario.

## PASS / FAIL / BLOCKED definitions

- PASS: every AC1–AC12 holds with observed command output on the exact candidate SHA
  c3f73be in an isolated worktree; this contract frozen (SHA-256 below) before any
  implementation; no requirement lowered.
- FAIL: any AC observably violated (red test, residue grep hit, wrong count/string in
  discover/tools/resources/skills output, insecure behavior, doc incoherence).
- BLOCKED: any mandatory gate not executed on the exact SHA, upstream compare not
  recorded, live/proprietary evidence requested but unauthorized, or a real contract
  error found (see below) — release verdict stays NO-GO; PR stays Draft.

## Contract errors found

None blocking. Two notes that do NOT require a revised contract: (1) c3f73be's message
attributes the CI model-gate removal to itself, but the net `eae8571..HEAD` CI diff is
only the publish-gate `needs: [test, container]` change — the model-gate removal landed
in earlier stack commits; end-state (no model gate) is what AC3 pins. (2) The R12
contract's "5 host-driven Apps" preserved-clause is superseded by the maintainer's
binding Apps-removal decision implemented in this PR; this contract records the
supsersession explicitly. If validation uncovers a further real error in THIS contract,
freeze a revised contract file and re-record its SHA-256 — do not silently edit.

## Contract SHA-256

Contract-SHA256: c9527ce84c775164ac8403b84eb32b77f99d536ba003ef6d8088bf4f88b69719
(Frozen body = every line of this file except the `Contract-SHA256:` line above.
Freeze procedure: replace PENDING-FREEZE with the hex digest of
`grep -v '^Contract-SHA256:' docs/ai-first/contracts/pr163-expectation-contract.md | sha256sum`,
then do not edit the file. Verification re-runs that pipeline and must print the
recorded digest. Do not lower requirements to pass.)
