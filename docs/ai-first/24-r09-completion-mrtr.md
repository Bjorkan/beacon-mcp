# AI-first R09 — Real completion and stateless MRTR disambiguation

Refs #125, #131, epic #120. Base: `ai-first-fix/08-discovery-skills` @ `b27540b`.
Finding: F09 (MRTR and completion do not implement honest identity clarification).
Contract: `docs/ai-first/contracts/r09-expectation-contract.md`
(SHA-256 recorded at commit; reproducible via `sha256sum`).

Upstream pin unchanged: `v2.3.0`; no delta adopted.

## What changed

- `mrtr.rs`: request_state binds prompt + original args + verified candidate
  UUIDs (bounded ≤10), size-capped at 4KB pre-decode; checksum documented as
  corruption detection only. Elicitation carries the actual candidate list
  (name [entity] UUID); legacy fallback embeds the same list. New
  `extract_selection_with_action` distinguishes accept vs decline/cancel.
- `server.rs::get_prompt`: first contact resolves live via bounded
  node+observer search with get-verification (budget-counted, cross-replica
  safe). Unique → direct Complete; missing → NotFound-class Complete (never
  an elicitation to invent a UUID); collision → elicitation/fallback WITH
  candidates.
- `server.rs::get_prompt_retry` (now async): bounded state, checksum +
  version + prompt allowlist, ORIGINAL args preserved (client-mutated retry
  args ignored), decline handled distinctly, canonical-UUID syntax +
  membership in the freshly requeried set with entity/scope match, stale/
  fabricated/oversized/mismatched-prompt rejected, verified existence before
  completing via the static prompt template.
- `completion.rs`: upstream timeout/5xx propagate as transport errors,
  distinct from zero-match empty (error vs empty per MCP semantics).
- Tests: `completion_mrtr` mock query-aware (kalle→2 candidates,
  unique→1, else empty); `remediation_r09` (4 new): unique direct,
  collision candidates + stale/decline/oversized/missing handling,
  cross-replica valid + tamper rejection, outage error-vs-empty.

## Acceptance

- Unique name resolves directly (no elicitation); real collisions yield
  actual choices; nonexistent never asks for an invented UUID; legacy and
  tool-only fallback carry the same bounded candidates.
- Retry revalidates on the retrying replica (live requery): wrong-type,
  unknown, out-of-scope, fabricated/recomputed, oversized, declined all
  handled; no session/auth claims from the checksum.
- Original args enforced; same typed selection contract on retries.
- Completion distinguishes outage vs empty; valid prefixes use the right
  source with ≤10 suggestions and honest coverage; invalid refs rejected
  pre-network.

## Preserved / out of scope

Single binary/endpoint, 14 tools order, 53 GETs, read-only, no DB/auth,
budgets (R02), redacted 5xx. No global scans or cross-IATA fan-out.
R10 Apps, R11 evals untouched. Release NO-GO.

## Gates

`fmt --check`, `clippy -D warnings`, `test --workspace`, release `build`,
`container/run.sh`, `diff-check`, upstream `v2.3.0`.
