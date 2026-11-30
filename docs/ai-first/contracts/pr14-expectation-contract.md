# Expectation Contract — PR #14 (remaining P1: identity/polling/evidence/budget/schema)

PR: Bjorkan/beacon-mcp#14 (next stacked PR on approved PR #163)
Base branch: ai-first-fix/13-release (or current stacked chain head)
Base SHA: 673c241ad8d60720ceeea3c45c75f6d9848e4f22 (PR #163 head, approved; CI green run 46245589517)
Head SHA (candidate): TBD — PR14 head to be recorded at gate validation; all ACs bind that exact SHA
Issues: epic #120; sub-issues #121 #133 #134 #135 (left open; WAIVED/Apps-removed comments 2026-11-29, not closed by this PR)
Upstream: MeshCore-Beacon/beacon-server v2.3.0 pinned (tag `7370576c1442ac880fbe7e45f6aaa9d5e7b56403` → commit `4c391b849ade3e35884315126d61a468d51b24a6`, docs `6660c56b2dbae965836556dbbf0f6c9fb1b06640`, published 2026-11-28T16:04:31Z; latest-release re-verified 2026-11-29: still v2.3.0, no adoption)
Spec: MCP 2026-07-28 (legacy served back through 2024-11-05; 2024-10-07 honest negotiation only)
Gateway: 3.0.0 (AI-first unified catalog; upstream pin unchanged)

## Purpose

Land PR14 as the remaining-P1 remediation stack on top of 673c241 without
reopening decided scope (Apps removed, real-model WAIVED). The PR must prove:
(a) identity/status/polling honesty gaps closed (area C); (b) text/evidence/
telemetry semantics gaps closed (area D); (c) budget/deadline/cancel/progress
and capability-cache gaps closed (area B); (d) discovery-vs-execution schema
and 53-op parity gaps closed (area E); (e) full R01–R12 remediation stack
still green, with strict endpoint-specific fixtures, justified call budgets,
and honest protocol/skills/completion/subscription contracts. PR stays Draft;
no merge/tag/publish/deploy.

## Scope (in scope)

- Area C: `resolve_name_live` IATA + page-shape + verify + selector-count +
  status-workflow capability gating + completion/coverage + poller skip +
  summary/isPoller + polling-gating reuse + feature-flag ordering + polling
  shape contracts.
- Area D: composite-vs-direct shapes, telemetry units/aggregation/coverage,
  mock-vs-vendor shapes, `attach_read_evidence`, type/format
  standardization, measured/retryable honesty, transport-vs-conclusion,
  geo/time coverage, error/partial evidence, no payload logging, resource
  links/text/truncation/hostile-data, `eval_conformance` evidence comparison.
- Area B: slow-body/delayed-header fixtures, parallel attempts ≤ per-request/
  global caps, body/retry/parallel MCP accounting, deadline/cancel over
  permit/headers/body/backoff, correct codes + partials, no retry on
  429/Retry-After/forbidden/local-validation, jitter preservation, detail
  tiers + extra /info in budget, name+companions+retries, watch + real
  `peer.notify_progress` with `with_json_response(true)`, biased-select
  last-update guarantee, no wire-progress claim without proof, `info_cache`
  actually shared.
- Area E: discovery-vs-execution same contract, expert nested-args
  pre-upstream validation, reject unknown/combinator/type/UUID/time/limit/
  cursor-filter without network, real JSON-Schema validator vs strict
  limited documented check, recursion/depth/invalid-$ref/unknown-keyword/
  format protection, root oneOf `beacon_network_status`, conditional
  required explore describe/execute, output-schema improvement, response
  validation, 53-op public-wire parity with filters/negatives/pagination/
  windows, strict 14-allowlist, no old-55 alias, no public WS-ticket.
- Transversal: R01–R12 re-check; strict endpoint-specific fixtures
  (unmatched → no generic 200); call-budget justification; continuation/
  cursor/coverage; stats/activity/telemetry windows; routing direction; hash
  collisions; observer coverage; subscriptions/MRTR/completion; honest
  protocol versions (2024-11-05 oldest, 2024-10-07 negotiation); skills +
  tool-only; proprietary hosts UNVERIFIED; slopped-model output is never
  proof of client compat.

## Explicit non-goals (must NOT happen in this PR)

- No implementation by the planner; this file is a frozen contract only.
- No re-introduction of MCP Apps, UI extension, ui:// resources, mcp-app
  mime, host harness, or `_meta`-carried UI state.
- No real-model evaluation: no provider/judge/temperature/trial harness,
  no 95% bar, no committed secrets, no score fabrication, no PASS claim.
- No merge, no ready-for-review, no tag, no publish, no deploy, no
  auto-merge; PR stays Draft on a partial stack.
- No history rewrite of the stacked branches; base stays 673c241.
- No upstream adoption: pin stays v2.3.0; latest-release resolve-and-compare
  is read-only evidence, never a silent vendored-document overwrite.
- No closing of epic #120 or sub-issues #121 #133 #134 #135 from this PR.
- No new persistent state, auth, DB, Events webhooks/replay/outbox,
  Tasks/Sampling/Roots, or arbitrary-host proxy.

## Frozen architecture (regression floor, do not renegotiate)

One server type/endpoint/binary/image; exactly 14 MCP tools in fixed order
(beacon_capabilities, beacon_search, beacon_node_status,
beacon_observer_status, beacon_network_status, beacon_polling,
beacon_history, beacon_analyze_network, beacon_analyze_link,
beacon_routes, beacon_compare, beacon_packets, beacon_messages,
beacon_explore); 53 public REST GETs reachable (ws-ticket internal only);
10 skills with tool-only fallback (`crates/beacon-mcp/skills/*`,
`skills/list`+`skills/get`, no directory read); no Tasks/Events/Sampling/
Roots/webhooks/replay/auth/persistence; stateless read-only GET allowlist
(`crates/beacon-api/src/client.rs` `Operation` enum only); lists default 20,
reject above 50; one jittered retry only for transient/502/503/504 without
Retry-After; 5xx messages redacted; no packet/message bodies, auth headers,
upstream bodies, stack traces, or env values in logs; access log carries
method/tool/status/latency only; toolchain 1.99.1.

## Deficiencies (base 673c241 → to-fix in PR14; hypotheses marked)

C1 `resolve_name_live` takes only first IATA post (`unified.rs:485-499`:
`.and_then(|a| a.first())`, then `iata` single-string compare at
`493-499`; query builds single `iata` at `411-412`). Must validate the whole
`iatas` list, handle missing area/identity conservatively (never treat
"no area" as "match"), uppercase once. Observed on base; fix must add
fixture: multi-IATA node where first entry mismatches but a later entry
matches, plus missing-`iatas` item (must not match when a filter is given).

C2 `unwrap_or_default` on unexpected page shape (`unified.rs:461-466`:
`.and_then(as_array).cloned().or_else(as_array).unwrap_or_default()`).
Unexpected shape must not silently become safe NotFound/empty. Observed on
base; fix must surface unknown shape honestly (validation/unknown outcome,
never guessed NotFound). Hypothesis (not executed): no current fixture
covers a 200 with `{unexpected: true}` shape on search paths.

C3 Verify step does not compare actual detail id+name
(`unified.rs:325-329` `verify_node` returns body unchecked;
`528-531`/`994-1007` accept any 200 as verified). Fix must assert returned
detail id equals requested UUID and, for name paths, name equals normalized
query (case-insensitive); mismatch → NotFound/AmbiguousEntity, never
Complete on wrong identity. Observed gap by code read.

C4 Selector-count asymmetry: `beacon_search` enforces exactly-one selector
(`unified.rs:594-606`) and strict pre-upstream IATA/limit/cursor checks, but
status/history/polling/observer/network paths each re-implement id-vs-name
branches (`node_status 790-830`, `observer_status 1225-1240`,
`polling 1556ff`, `history 1712ff`). Fix must converge on one documented
rule: pure listing (no identifier) vs exactly-one identifier; unknown/
combinator selectors rejected pre-upstream with zero calls. Observed by read.

C5 Status-workflow capability matrix incomplete (`unified.rs:1022-1042`
`node_status` skip; `1518-1555` `polling()` gate): explicit
`features.polling=false` vs pre-2.3 (no `polling_v23`, version present) vs
`Unsupported` vs unknown/unavailable `/info` vs failed companion vs empty
history must each map distinctly (disabled → Unsupported + zero further
hits; pre-2.3 → Unsupported naming version; unknown/unavailable info →
proceed, coverage notes incapability; companion 404 → section unknown/
missing, never fatal; rate-limit/5xx with empty sections → Unavailable, never
NotFound). Observed partial: `1022-1023` comment states the principle but
`1174-1188` evidence/coverage and `polling()` `1609-1640` taxonomy need
matching tests for every cell.

C6 `node_status` completion/coverage ordering: `completion` computed at
`1168-1172` from warnings before `/info`-error coverage note at `1186-1187`
is appended; "Partial vs documented completeness" ambiguous when /info
fails but all sections ok. Fix must document and test: failed /info alone
does not flip Complete→Partial; coverage text carries the incapability
(`server capabilities unavailable, endpoint results as reported`).
Observed by read.

C7 `node.poller` skip invisible (`unified.rs:1047-1048`
`want_poller = detail != summary || isPoller==true`; `1099-1112` skip emits
no section/evidence when skipped). Skipped companions must still appear as
evidence (`status: suppressed/omitted` with reason `summary tier omits
redundant poller read`) or the tier rule must be documented in coverage;
silence is not visibility. Observed by read.

C8 Summary + `isPoller=true` must fetch poller detail within budget
(`1047-1048` gates it in, but no budget proof). Fix must prove tier
summary 6/12s/3 still fits node.get + /info + poller (+telemetry/polling
skips) with a bounded mock; companions+retries counted in
`maxUpstreamCalls`. Hypothesis: current corpus lacks a summary+isPoller
budget fixture.

C9 `polling()` gating reuse: `history`/expert/observer/network paths must
reuse the same feature-flag-before-version-assumption order (`polling()`
`1521-1554` reads `/features/polling` first, then `polling_v23`). Any path
that assumes version without reading the explicit flag risks misreporting
disabled as unsupported. Observed pattern in `node_status`; fix must audit
all gating call sites (`capabilities 301-321`, `node_status`, `polling`,
`history`, observer/network) to share `server_info_cached`.

C10 Feature-flag source: explicit `/features/polling` (`unified.rs:1028`,
`1523`) is authoritative over inferred version; fix must test flag=false on
a 2.3 server → Unsupported with exactly 1 upstream call (server.info) and
flag-absent + version-absent → proceed, not Unsupported. Partially covered
(PR163 D5); extend to pre-2.3 naming-version case.

C11 Polling shape contracts (`crates/beacon-domain/src/polling.rs:1-59`:
`polled = stored reading exists, never assignment alone`;
`extra_tools.rs:69-72` op mapping; `unified.rs:1557-1658` assignment
(polling: `poller` nullable obj name/observerId, `standbys` array,
`latestReadingAt` timestamp) vs claim/targets/slots (poller: live claim,
slots, targets) vs empty history (no readings → `polled=false`, never
`polled=true` from assignment). Fix must freeze: `polled` bool semantics,
`poller` nullable object, `standbys` array, `latestReadingAt` timestamp
semantics (newest trusted reading, latest bucket ≠ exact poll time),
claim-vs-assignment coverage line, empty-history wording. Observed
`SERVER_INSTRUCTIONS` (`server.rs:363`) states the rule; enforce with
typed tests, not prose alone.

D1 Composite-vs-direct shapes: `beacon_polling`/`beacon_history`/
`beacon_compare` composites must carry the same envelope sections as the
direct reads they wrap (`unified.rs:1579-1658` polling data keys
`node.polling`/`node.poller`; `history 1712ff`; `result.rs:312-335`
`attach_read_evidence`). Fix must verify all envelope shapes
(`schemaVersion`, `status`, `subject`, `query`, `data`, `evidence`,
`coverage`, `sources`, `limitations`, `warnings`, `nextActions`) identical
in kind across composite and direct paths. Observed gap by read; no single
test pins both shapes side by side.

D2 Telemetry units/aggregation/coverage (`crates/beacon-domain/src/
telemetry.rs:33-51` metric names `batteryMv`/`temperatureC`/
`uptimeSeconds`; `unified.rs:1189-1206` trusted-readings coverage;
`result.rs:353-389` semantic-text tests): uptimeSeconds = max per bucket,
others = means; observer = 1h snapshots; temperature field names exact;
missing ≠ 0; readings = bucket-count; latest bucket ≠ exact poll time;
mV ≠ percent. Fix must pin with fixtures (sparse buckets, all-missing
buckets, observer snapshots) and assert text says `reported uptime N s`,
`battery X mV`, never invents zero/missing. Partially covered by
`semantic_text_tests`; extend to aggregation + sparse + observer cases.

D3 Mock-vs-vendor shapes: `eval_mock.rs` strict fail-closed mock must match
`vendor/beacon-openapi.yaml` + Go types for poller (object, not string),
polled (object, not bool-string), uptimeSecs (number). Fix must add a
mock-shape audit test (polling/poller/telemetry/activity fixtures validated
against vendored schema field names/types) so mocks cannot drift into
shapes the real server never sends. Hypothesis: current mocks are
hand-written and unaudited against vendor.

D4 `attach_read_evidence` honesty (`result.rs:308-335`; `budget.rs:122-179`
`AttemptPermit` records; `server.rs:913-914` attach call): actual query/
timestamps/HTTP-status/op-keys/result must come from completed attempts;
section entries get `effectiveQuery/fetchedAt=null`,
`provenance=section_outcome`, `error.retryable` stripped (`323-329`).
Fix must test: effectiveQuery equals the query actually sent; times are
unix-ms-UTC; status recorded; truncated reads marked `truncated`, not `ok`.
Observed code; needs negative test (no guessed fetch metadata).

D5 Standardize type/format; no false measured/retryability
(`unified.rs:341-380` evidence_full; `result.rs:323-329`): `type`/`format`
fields standardized across sections; never claim `measured` without an
upstream value time; never emit `retryable` (removed). Fix must grep-pin:
no `retryable` in any success envelope; `units` only where domain defines
them.

D6 Transport vs conclusion; full HTTP vs geo/time coverage; evidence on
errors/partials (`unified.rs:1155-1166`, `1592-1607` section mapping;
`client.rs:638-663` classify): transport faults (timeout/5xx/429) stay
Unavailable/DeadlineExceeded/ResourceExhausted with `sources` reflecting
only completed reads; geo coverage (IATA/region/scope) and time coverage
(`[since,until)` stats, inclusive-`until` traces, `sentAt>=since` messages)
stated; errors/partials still carry evidence. Fix must test each mapping.

D7 No payload logging; resource links/text-only/truncation/hostile
(`server.rs:846-857` metrics canonical key, unknown→`unknown_tool`;
`unified.rs:214-238` links_for allowlist + `parse_uri` filter, take(8);
`result.rs` text ≤2000 chars, no structured duplication, no bodies):
fix must pin: logs carry method/tool/status/latency only; links only
canonical `beacon://` URIs (verified subject kinds, never raw args for
id-links); hostile names/messages/bodies treated as data, rendered
text-only, truncated. Observed code; needs hostile-input test.

D8 `eval_conformance` evidence comparison (`eval_conformance.rs:125-135`
drops entire `evidence` before comparing A/B runs): fix must normalize
timestamps/order only, not drop all evidence; assert same semantic reads
(same op keys + effective queries + outcomes) across two gateways. Current
drop-all weakens the gate (hypothesis: passes even when evidence diverges).
Fix replaces drop with timestamp/order normalization + semantic-read
equality.

B1 Slow-body/delayed-header fixtures: current deadline tests use fast
fallbacks (`eval_conformance.rs:143-173` 400ms sleep → 60ms client) but no
fixture where headers arrive fast and the body streams slowly, nor where
headers themselves are delayed past per-op timeout. Fix must add both
fixtures and prove permit held through body consumption
(`budget.rs:105-113` guard docs; `client.rs:457` `read_bounded`).

B2 Parallel-attempt accounting (`budget.rs:181-224` acquire; `server.rs:867-878`
tiers summary 6/12s/3, standard 12/20s/4, full 20/30s/4; `unified.rs:1052`
`tokio::join!` companions): parallel attempts ≤ per-request cap and global
HTTP cap (16); body reads + retry + parallel MCP calls all counted. Fix
must test max-parallel capture (e.g. full-tier node_status fans out 5 ways
within cap 4 → queued, still within deadline) and two concurrent MCP calls
within global caps.

B3 Deadline/cancel over permit/headers/body/backoff (`budget.rs:86-103`
`within`, `292-294` `cancel_aware_sleep`; `client.rs:408-420`,
`429-437`, `471-480` retry path): queue wait + header wait + body read +
retry backoff all observe cancel/deadline; correct code + partials
(Deadline→`DEADLINE_EXCEEDED`, cancel→`DEADLINE_EXCEEDED`/`Cancelled`
distinctly from HTTP timeout per conformance
`client_abort_is_distinct_from_http_timeout`); no retry on 429/
Retry-After/forbidden/local-validation; jitter preserved
(`client.rs:12-30`). Fix must add: cancel-during-backoff → Cancelled, not
Timeout; 429 + 503-with-Retry-After → zero immediate retry (hit count 1).

B4 Tier justification (`server.rs:867-878`): detail tiers summary 6/12s/3,
standard 12/20s/4, full 20/30s/4 + extra /info within budget; name paths add
search+verify companions + retries. Fix must document per-tier worst-case
attempt math (e.g. summary+isPoller: info+get+poller+1 retry ≤ 6) and pin
with a test that exhausts the tier without `RESOURCE_EXHAUSTED`.

B5 Progress honesty (`server.rs:883-951` token from `meta`/`context.meta`,
watch channel of ended attempts, `peer.notify_progress` with 100ms timeout,
`1324` `.with_json_response(true)` real transport): progress only with a
client token, monotone non-decreasing, no after-completion send, no send
without token, non-blocking (timeout), biased-select last-update guarantee.
Fix must test: no-token → zero notifications; token → monotone attempts-
ended messages over real transport; late update after workflow completion
still delivered or explicitly documented as best-effort (no silent drop
contradicting "guarantee"). Current code `928-948` risks dropping the final
update on `changed.is_err` path — prove or fix.

B6 `info_cache` actually shared (`budget.rs:37`, `252`, `282-290`;
`unified.rs:174-188`): success cached once per MCP call, failures never
cached, concurrent companions share one /info. Fix must test: node_status
full-tier with polling+telemetry performs exactly 1 /info; failed /info
followed by retry re-fetches (no poisoned "disabled").

E1 Discovery-vs-execution same contract: frozen JSONs
(`unified-tool-definitions.json` 13 + `explore-tool-definitions.json` 1)
must equal served `tools/list` on both 2026-07-28 and 2024-11-05 and equal
what `execute` enforces. Fix must add a byte-or-semantic equality test
(discovery JSON ↔ served list ↔ execute allowlist); any drift → FAIL.

E2 Expert nested-args + unknown/combinator/type/UUID/time/limit/cursor
rejection pre-upstream (`explore.rs:216-322` translate; `server.rs:286-352`
`validate_tool_input` + root oneOf/cross-field pass at `343-348`):
nested `operation.operationArgs` wrong types, unknown filters, combinator
misuse (`allOf`/`anyOf`/`oneOf`), bad UUID, bad time, limit 0/51, bad
cursor must all fail with INVALID_ARGUMENT and zero upstream hits. Fix must
extend `limits_and_injection_rejected_pre_upstream` + explore_gateway tests
to every cell with hit-count assertions.

E3 Validator reality check: either evaluate a real JSON-Schema validator
(draft 2020-12) or document the strict limited subset actually enforced
(`server.rs:286-352` hand-rolled required/unknown/field validator +
`validate_field_with_root`). Fix must: protect recursion/depth, invalid
`$ref`, unknown keywords, unknown `format` (must not crash or accept);
pin root `oneOf` for `beacon_network_status`; conditional-required for
explore `describe`/`execute` (`explore.rs:596-637`); improve output schemas;
validate responses (at least envelope shape). Hypothesis: current validator
is hand-rolled and weaker than the schema text implies.

E4 53-op public-wire parity with teeth (`parity` + `eval_regression::
public_wire_parity_53_with_filters_and_negatives`): every op reachable via
public `beacon_explore.execute` with non-default filters/limits/cursors/
path-ids and error negatives; pagination windows; region vs regionId
(mutual exclusion); scope/scopes, payloadType(s), routeType(s) exclusions;
stats/activity/telemetry windows enforced (activity 1h–720h, telemetry
24/72/168/720h, stats ~90d, `[since,until)` vs inclusive-`until` vs
`sentAt>=since`); routing direction (segments ≠ routes); hash collisions
(short hashes collide, exact stored-hop match 2/4/6 hex, packet prefix
4–16 hex odd allowed); observer coverage (directory ≠ assignment).
Fix keeps 53/53 green and adds the missing window/exclusion negatives.

E5 Strict allowlist: exactly 14 tools served; old 55 names →
INVALID_ARGUMENT with no alias (`release_gates::
old_fifty_five_names_rejected_without_alias`); no public WS-ticket op
(`unified.rs` internal `ws-ticket` only via subscriptions path;
`explore.rs:516` unknown-operation arm). Fix must keep both tests green and
add: `beacon_explore` with `op: ws-ticket` (any casing) → INVALID_ARGUMENT
with zero upstream hits.

## Acceptance criteria (all must hold on exact PR14 head SHA; TBD recorded at validation)

AC1 Identity honesty. Multi-IATA + missing-area + missing-identity fixtures
pass: whole-list match, no match on absent area, no match on absent
identity; unexpected search page shape never becomes NotFound; verified
detail id+name asserted; pure-listing vs exactly-one-selector rule uniform
across search/status/history/polling (C1–C4). Failure path: first-IATA-only
match, silent empty on bad shape, wrong-identity Complete → FAIL.

AC2 Status/capability honesty. Every capability-matrix cell tested:
explicit-disabled → Unsupported + 1 upstream call; pre-2.3 → Unsupported
naming version; unknown/unavailable /info → proceed with coverage note;
companion 404 → section unknown (Partial, never fatal); rate-limit/5xx with
empty sections → Unavailable (never NotFound); failed /info alone never
flips Complete→Partial; poller-skip visible in evidence/coverage;
summary+isPoller fetches poller within tier budget; all gating shares
`server_info_cached` with flag-before-version order (C5–C10). Failure path:
any cell mis-mapped, extra /info hits, silent skip → FAIL.

AC3 Polling/telemetry shapes. `polled` bool = stored reading exists;
`poller` nullable object (name/observerId); `standbys` array; `latestReadingAt`
= newest trusted reading (latest bucket ≠ exact poll time); claim vs
assignment vs targets/slots distinct in data + coverage; empty history →
unassigned wording; uptimeSeconds=max-per-bucket, others means, observer 1h
snapshots, exact temperature field names, missing≠0, readings=bucket-count,
mV≠percent (C11, D2). Failure path: assignment implying poll, invented
zero, wrong units/aggregation → FAIL.

AC4 Evidence/text/results. All envelopes carry full envelope keys; text
≤2000 chars, status/coverage/limitations/next-actions only, no body
duplication, no packet/message bodies; section entries typed outcomes with
source op; `attach_read_evidence` carries actual queries/timestamps/status/
op-keys; `effectiveQuery/fetchedAt=null` + `provenance=section_outcome` on
section rows; no `retryable` anywhere; no `measured` without upstream time;
transport vs conclusion separated; geo/time coverage stated; errors/partials
keep evidence; no payload in logs (D1, D4–D7). Failure path: invented
provenance, dropped error evidence, body in text/logs → FAIL.

AC5 Budget/deadline/cancel/progress/cache. Slow-body + delayed-header
fixtures abort with DEADLINE_EXCEEDED, no hang; parallel attempts within
per-request + global caps, all counted; deadline/cancel cover queue/headers/
body/backoff; cancel-during-backoff → Cancelled; 429/Retry-After/forbidden/
local-validation → zero immediate retry; jitter preserved; tier budgets fit
worst case incl. /info + companions + 1 retry; progress only with token,
monotone, real transport `with_json_response(true)`, biased-select
last-update proven; `info_cache` shared (1 /info per call), failures never
cached (B1–B6). Failure path: unbounded wait, progress without token,
non-monotone/regressing counts, retry on Retry-After, double /info → FAIL.

AC6 Schemas + 53-op parity. Discovery JSONs equal served lists on both
protocol versions and equal execute allowlist; nested/wrong-type/unknown/
combinator/UUID/time/limit/cursor rejected pre-upstream with zero hits;
recursion/depth/bad-$ref/unknown-keyword/format safe; root oneOf network
status; conditional-required explore describe/execute; improved output
schemas; response-shape validated; 53/53 public-wire parity with
filter/limit/cursor/path-id/negative/pagination/window/exclusion cases;
strict 14 allowlist, old-55 no-alias, no public ws-ticket (E1–E5). Failure
path: any ignored filter, any alias, any network hit on invalid input → FAIL.

AC7 Failure taxonomy + security. Unknown well-formed node/packet/trace ids →
NotFound; 429 → RESOURCE_EXHAUSTED; 503+Retry-After →
DEADLINE_EXCEEDED without immediate retry; 5xx messages redacted; outage →
tool error (`isError`), gateway stays healthy, no runaway retry; only fixed
`Operation` enum reaches network; URL/body lengths bounded; no caller host/
path/credentials/headers/admin route; no auth headers/bodies in logs/metrics
(unknown names → `unknown_tool`); SSRF-shaped ids and credential/query/
fragment base URLs refused pre-upstream. Failure path: Retry-After retried,
outage-unhealthy gateway, payload/secret in logs → FAIL.

AC8 Deterministic evals green (R01–R12 re-check). 119-scenario corpus passes
bounded-cost on strict fail-closed mock; 12/12 conformance green (11 tokio
+ 1 sync); no live egress or secrets in fixtures; every R (R01 honest
gates … R12 release) has at least one pinned regression test still green;
slopped-model output never cited as client-compat proof. Failure path: any
scenario red, any mock fallback-200, any live egress → FAIL.

AC9 Windows/cursors/coverage/routing/hashes/observers/subs/MRTR. Stats
(`[since,until)`, whole-hour rounding, ~90d retention, expired-window error
not widened), activity (1h–720h, rollups + raw tail, sparse-after-migration
wording), telemetry (bounded ranges, trusted readings default), traces
(inclusive `until`), messages (`sentAt>=since`, region/regionId resolved on
ordinary + channel + backfill reads) all enforced; continuation/cursor/
coverage exact (opaque/numeric/compound per endpoint, `hasMore:false` +
`truncated` on cut arrays, no fake cursors); route search = segments with
direction; short-hash collision warnings; exact hop-hash vs 4–16 packet
prefix rules; observer directory ≠ assignment; polling/telemetry/neighbors/
traces/IATAs/regions/docs readable without live support; canonical URI
notifies only (`nodeUpdate`, `observerStatus`, traffic-gated hints);
`completion/complete` ≤10 + honest `hasMore`, MRTR `input_required` only on
2026-07-28+ with form elicitation + independent revalidation. Failure path:
widened window, invented cursor, direction/collision silence → FAIL.

AC10 Docs/protocol/upstream/skills. AGENTS.md, README index, docs
14/15/26/27, R11/R12 contracts, CHANGELOG consistently state: Apps removed,
model WAIVED, 119 strict-mock corpus, 53/53 parity, 12-test conformance,
gateway 3.0.0, upstream v2.3.0 triple (tag→commit→docs), proprietary hosts
UNVERIFIED; 2024-10-07 gets honest negotiation, never spoofed handshake;
2024-11-05 oldest served; 10 skills listed with zero ui://, tool-only
fallback green (`agent_skills::core_tools_work_without_skills`); upstream
latest-release resolve-tag→commit + handler/DTO compare recorded as
read-only evidence (this contract header), no adoption. Failure path: stale
Apps/model-bar prose, version drift (Cargo vs Dockerfile label vs
User-Agent `beacon-mcp/3.0.0` vs serverInfo vs footer), silent vendored-doc
overwrite → FAIL.

AC11 Release hygiene. PR stays Draft; no merge/auto-merge/ready-tag; no
tag/publish/deploy; `ci.yml` publish-image gate still limited to `main`/`v*`;
production image by immutable SHA/digest via BEACON_MCP_IMAGE, never built
on host; epic #120 + sub-issues left open. Failure path: any violation →
FAIL/BLOCKED release.

AC12 Full gates on exact SHA. On a clean detached worktree at the recorded
PR14 head SHA with this frozen contract: `cargo +1.99.1 fmt --all --
--check`, `cargo +1.99.1 clippy --workspace --all-targets --locked -- -D
warnings`, `cargo +1.99.1 test --workspace --locked`, `cargo +1.99.1 build
--workspace --release --locked`, `tests/container/run.sh`,
`git diff --check`, plus `gh pr checks 14` green for the exact head SHA.
Any red gate → FAIL; any gate not run on the exact SHA → BLOCKED (not PASS).

## Negative controls (must fail on unfixed/base trees)

- Base 673c241: C1 multi-IATA fixture (later-entry match) fails
  (first-only logic); C2 bad-shape search returns empty/NotFound instead of
  honest unknown; C7 poller-skip emits no evidence; D8 A/B evidence-drop
  passes despite divergent evidence; B5 no-token run emits no proof either
  way (unpinned).
- Any tree restoring `eval_model_ab`/`eval-model-ab.py`/model CI job or
  Apps serving paths (`ui://`, mcp-app mime, `io.modelcontextprotocol/ui`)
  fails AC10/AC11 residue greps (PR163 D3/D4 controls carried).
- Any tree with generic-200 fallback mock (unmatched route → 200) fails the
  new strict-fixture test; any tree widening an expired/out-of-range window
  instead of INVALID_ARGUMENT fails AC9.
- R-011/012/049/050 single-hash workaround (`beacon_explore route.search`
  explicit from/to) must stay green; `{hash}`-only `beacon_analyze_link`
  stays rejected pre-upstream (`unified.rs:2052-2056` carried).

## Mandatory test commands (pinned toolchain 1.99.1, exact PR14 head SHA TBD)

```sh
cargo +1.99.1 fmt --all -- --check
cargo +1.99.1 clippy --workspace --all-targets --locked -- -D warnings
cargo +1.99.1 test --workspace --locked
cargo +1.99.1 build --workspace --release --locked
tests/container/run.sh
git diff --check
```

Targeted evidence (re-run in gate validation; names illustrative — PR14 must
provide at least one regression test per area/bullet, new or extended):

```sh
cargo +1.99.1 test -p beacon-mcp --test eval_regression --locked
cargo +1.99.1 test -p beacon-mcp --test eval_conformance --locked
cargo +1.99.1 test -p beacon-mcp --test release_gates --locked
cargo +1.99.1 test -p beacon-mcp --test agent_skills --locked
cargo +1.99.1 test -p beacon-mcp --test resources --locked
cargo +1.99.1 test -p beacon-mcp --test remediation_r05 --locked   # C: identity/polling matrix
cargo +1.99.1 test -p beacon-mcp --test remediation_r07 --locked   # D: evidence/text
cargo +1.99.1 test -p beacon-mcp --test remediation_r02 --locked   # B: budget/deadline
cargo +1.99.1 test -p beacon-mcp --test explore_gateway --locked   # E: expert gateway
cargo +1.99.1 test -p beacon-mcp --test schema_contracts --locked  # E: schemas
cargo +1.99.1 test -p beacon-mcp --test parity --locked            # 53-op + truncation
```

Fixtures: `crates/beacon-mcp/tests/fixtures/eval-scenarios.json`
(119 scenarios; R-007/R-008 AmbiguousEntity Kalle; R-011/012/049/050
route.search from/to workaround; R-107 discover/skills-no-UI; R-108 fixed
14 order; R-109 resources-no-UI) plus PR14 additions: multi-IATA +
missing-area/identity nodes, bad-shape search page, summary+isPoller
budget, explicit-disabled vs pre-2.3 vs unknown-/info matrix, sparse/
all-missing/observer-snapshot telemetry, slow-body + delayed-header
backends, nested-arg/unknown-filter/cursor/window negatives, strict
endpoint-specific mock (unmatched → 404, never generic 200).
Expected: all listed targets green, zero upstream calls on
discover/tools-list/resources/skills assertions and on every
pre-upstream rejection, bounded `maxUpstreamCalls` per scenario with
per-tier budget justification recorded in the PR description.

## PASS / FAIL / BLOCKED definitions

- PASS: every AC1–AC12 holds with observed command output on the exact
  recorded PR14 head SHA in an isolated worktree; this contract frozen
  (SHA-256 below) before any implementation; no requirement lowered.
- FAIL: any AC observably violated (red test, residue grep hit, wrong
  count/string in discover/tools/resources/skills output, insecure
  behavior, doc incoherence, invented evidence, widened window, retried
  Retry-After, progress without token).
- BLOCKED: any mandatory gate not executed on the exact head SHA, upstream
  compare not recorded, live/proprietary evidence requested but
  unauthorized, or a real contract error found (see below) — verdict stays
  NO-GO; PR stays Draft.

## Contract errors found

None blocking at freeze. If validation uncovers a further real error in THIS
contract, freeze a revised contract file and re-record its SHA-256 — do not
silently edit.

## Contract SHA-256

Contract-SHA256: 6e378f4917bf311e7680fd0ecaabe4ee7f73304eb882b1a8d73cab81350d6be8
(Frozen body = every line of this file except the `Contract-SHA256:` line above.
Freeze procedure: replace PENDING-FREEZE with the hex digest of
`grep -v '^Contract-SHA256:' docs/ai-first/contracts/pr14-expectation-contract.md | sha256sum`,
then do not edit the file. Verification re-runs that pipeline and must print
the recorded digest. Do not lower requirements to pass.)
