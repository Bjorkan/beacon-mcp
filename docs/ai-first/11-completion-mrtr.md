# AI-first 11 — Completion and stateless MRTR elicitation

Refs #131, epic #120. Base: `ai-first/10-skills` @ `31cdf33`.
Status: additive; 14-tool catalog unchanged.

Upstream re-verified 2026-11-29: latest published release still `v2.3.0`
(tag `7370576c…` → `4c391b84…`, docs `6660c56b…`); no delta adopted.

## completion/complete (prompts + resource templates only)

Implemented in `crates/beacon-mcp/src/completion.rs`, wired as
`ServerHandler::complete` in `crates/beacon-mcp/src/server.rs`.

Allowlist:

| Ref kind | Ref examples | Arg | Source |
|---|---|---|---|
| prompt | `diagnose_node`, `diagnose_observer`, `investigate_polling`, `analyze_battery`, `beacon_node_diagnostics` | `id` | not enumerated (honest empty) |
| prompt | `analyze_network` | `iata` | live `/iatas`, prefix-filtered |
| prompt | `compare_regions`, `beacon_region_comparison` | `iataA`, `iataB` | live `/iatas`, prefix-filtered |
| prompt | `investigate_link` | `hash` | not enumerated |
| prompt | `review_route`, `beacon_route_review` | `iata` | live `/iatas`; `pathKey` not enumerated |
| template | `beacon://iatas/{id}`, `beacon://iatas/{id}/network` | `id` | live `/iatas` |
| template | `beacon://regions/{id}` | `id` | live `/regions` |
| template | nodes/observers/packets/channels/traces + sub-resources | `id` | not enumerated |
| template | `beacon://server/capabilities` | — | rejected (takes no args) |

Rules:

- ≤10 values per response (`MAX_COMPLETION_VALUES=10`, below SDK max 100);
  `total` is the true match count, `hasMore = total > returned`.
- Short deadline: upstream list fetches bounded by 2 s timeout; any
  failure degrades honestly to empty (`total:0`, `hasMore:false`), never hangs.
- Invalid prompt/template/arg, arbitrary URLs, traversal (`..`), encoding
  (`%`), query/fragment (`?#&`), controls, or overlong values → `INVALID_ARGUMENT`
  pre-upstream with zero upstream calls (mock call-count asserted).
- No generic tool-argument completion: `Reference` only has prompt/resource
  variants; unknown prompt names are rejected; tool schemas are never enumerated.
- No message/packet bodies, telemetry values, or cross-IATA fan-out are used
  for suggestions. Node/observer names, UUID/pubkey prefixes, hashes, and
  channel numbers are deliberately non-enumerating to avoid unbounded scans;
  documented as honest empty.

## MRTR input_required (stateless, prompts only)

Implemented in `crates/beacon-mcp/src/mrtr.rs`.

- Eligible: `diagnose_node`, `diagnose_observer`, `investigate_polling`,
  `analyze_battery` with an ambiguous human-name selector (1–64 chars, not a
  UUID/IATA/pathKey, no traversal/encoding/URL).
- Supported peer = negotiated `2026-07-28`+ (request `_meta` or context
  protocol version) **and** client `elicitation.form` capability. Both are
  read from the request `_meta` first, then the `RequestContext` fallback.
- First contact on a supported peer → `GetPromptResponse::InputRequired`
  with a form `elicitation/create` asking only for `selectedId` (canonical
  RFC4122 UUID) plus opaque `request_state` = base64url(JSON{v,prompt,args})
  + `.` + hex(SHA-256(payload + `beacon-mrtr-v1`)).
- Retry (`prompts/get` with `inputResponses` + `requestState`):
  checksum-verified, prompt-matched, `selectedId` extracted from
  `ElicitResult{action,content:{selectedId}}` (also accepts flattened
  variants), revalidated as strict RFC4122 UUID, then resolved via the
  existing pure `prompts::get` path with the canonical ID substituted.
  Tampered state, mismatched prompt, missing/unknown selection →
  `INVALID_ARGUMENT`.
- The checksum is an integrity tag, not a secret: every retried identifier
  is revalidated against the allowlist; no client plans/tokens are trusted,
  no session/storage/state is kept. Identical retries succeed on two
  independent replicas (tested).
- Legacy peers (older protocol or no elicitation capability) → ordinary
  `Complete` with ambiguity text + `beacon_search` retry instructions;
  the same task resolves via `beacon_search` + canonical-ID tool call.
  No secrets or personal data are ever requested; schemas and fixtures
  assert this.

## Verified SDK/spec

- `rmcp =3.10.0`: `CompleteRequestParams{ref: Reference(Prompt|Resource),
  argument:{name,value}}`, `CompletionInfo{values≤100,total?,hasMore?}`,
  `CompleteResult::new` (defaults `resultType:"complete"`, stripped for
  legacy peers by the SDK), `InputRequiredResult{resultType:"input_required",
  inputRequests?,requestState?}`, `InputRequest::Elicitation(ElicitRequest)`,
  `ElicitRequestParams::FormElicitationParams{message,requested_schema}`,
  `GetPromptResponse::{Complete,InputRequired}`, handler gate rejecting
  `InputRequiredResult` to `<2026-07-28` peers.
- No false advertising: `InputRequiredResult` is only emitted when the
  per-request version + capability check passes; otherwise the ordinary
  fallback is returned.

## Tests

`crates/beacon-mcp/tests/completion_mrtr.rs` (7):

- Prompt IATA prefix returns ≤10 `A*` values; empty prefix truncates 12→10
  with `hasMore:true`, `total:12`.
- Invalid prompt/arg/URL/traversal rejected with zero upstream calls.
- Node `id` prefix returns honest empty with zero upstream calls.
- MRTR round-trip: challenge → valid retry completes with UUID; tampered
  state/selection rejected; schema contains no secret/password.
- Same retry succeeds on a second replica (no shared state).
- Legacy fallback returns `Ambiguous … beacon_search …` and the same task
  completes via ordinary `beacon_search` with the canonical UUID.
