# AI-first R07 — Evidence-first results, text fallback, typed links

Refs #124, #127, #129, epic #120. Base: `ai-first-fix/06-network-history-routing` @ `4531096`.
Findings: F05 (evidence/text placeholders) F06 residue (status mapping) F10 (resource links).
Contract: `docs/ai-first/contracts/r07-expectation-contract.md`
(SHA-256 recorded at commit; reproducible via `sha256sum`).

Upstream pin unchanged: `v2.3.0`; no delta adopted.

> Follow-up compatibility correction: tool responses no longer append wire
> `resource_link` blocks because some clients materialize them as attachments
> requiring separate approval. The historical R07 behavior below is superseded
> for tool-result attachments only; canonical `data.links` strings, typed URI
> semantics and explicit resource discovery/reads remain supported.

## What changed

- `evidence_entry`: typed entries (`section/status/sourceOp/effectiveQuery/
  fetchedAt/provenance` plus compat `op/detail`); every touched success path
  carries nonempty measured evidence with effective query + fetch time.
  Subjects carry verified kind (`node`/`observer`/entity) driving links.
- `links_for`/`with_links`: id-based links only from verified envelope
  subject kind — node UUIDs link only `beacon://nodes/{id}/*`, observers
  only `beacon://observers/{id}/status`. iata/hash/tag/server/docs links
  remain (parse-verified). `data.links` strings kept as compat fallback.
- `result.rs::success`: text carries status + subject identity + key
  measurements (battery mV, uptime, poller/assignment) + coverage +
  warnings/limitations/next actions, ≤2000 chars single block, control-char
  sanitized, no body dumps. Expert execute text carries key + counts + first
  identities (never generic-only).
- `server.rs::call_tool`: verified `data.links` URIs that `read_resource`
  serves become wire `resource_link` blocks (max 8, typed, mime-tagged);
  text stays first for legacy clients.
- Taxonomy frozen: packets detail shape-guarded; 404 absence vs
  rate-limit/deadline vs outage distinguished; analyze_link + history follow
  the same rule (unknown→NotFound, faults→Unavailable, budgets→wire).
- `remediation_r07` (5 new): typed nonempty evidence; text-only task
  completion (identity + battery in text, bound); wire links typed + readable
  + cross-type excluded; hostile strings safe; packet 404/INVALID/shape
  taxonomy.
- No new upstream reads for evidence/text/links (metadata about reads
  already made); output bounds preserved; no payload logging.

## Acceptance

- Every tool + expert execute returns the frozen envelope with typed
  evidence (section/status/sourceOp/effectiveQuery/time-window/fetch/
  measured/provenance/units); zero stays zero; gaps stay missing.
- Text-only clients recover subject/measurements/coverage/limitations;
  expert text bounded and useful; hostile strings safe; oversize fails or
  truncates explicitly.
- Wire `resource_link` blocks point at readable URIs with verified typed
  identities; no observer URL from node UUID; strings kept for compat.
- One frozen status mapping; empty search stays successful-empty; unknown
  well-formed id → NotFound; invalid → wire INVALID_ARGUMENT; unsupported/
  outage/deadline/too-large/partial per contract.
- Budgets/safety preserved (R02 executor, R03 adapters, fixed metrics).

## Preserved / out of scope

Single binary/endpoint, 14 tools order, 53 GETs, read-only, no DB/auth.
R08 discovery/skills, R09 MRTR, R10 Apps, R11 evals untouched. Release NO-GO.

## Gates

`fmt --check`, `clippy -D warnings`, `test --workspace`, release `build`,
`container/run.sh`, `diff-check`, upstream `v2.3.0`.
