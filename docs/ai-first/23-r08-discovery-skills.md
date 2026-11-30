# AI-first R08 — Discovery, resources, instructions, prompts, skills, protocol

Refs #128, #129, #130, #135, epic #120. Base: `ai-first-fix/07-evidence-results` @ `498f3f9`.
Finding: F10 (resource navigation, discovery, compatibility).
Contract: `docs/ai-first/contracts/r08-expectation-contract.md`
(SHA-256 recorded at commit; reproducible via `sha256sum`).

Upstream pin unchanged: `v2.3.0`; no delta adopted.

## What changed

- `server.rs::initialize`: removed the `2024-10-07` version rewrite (spoof).
  SDK-unknown revisions now negotiate honestly to a supported fallback;
  2024-11-05 stays the oldest fully served revision. No fake handshake.
- `server.rs::list_tools`: bidirectional Apps association — tools rendering
  a `ui://` view carry `_meta[apps]{resourceUri,version}` merged with the
  existing `category` meta (resource→tool already existed via
  `resource_meta`).
- `read_resource`: canonical URIs already guaranteed by `parse_uri`
  normalization (UUID lowercase, IATA uppercase, hex lowercase, numbers
  canonical); echo preserved.
- Tests: `release_gates` + `protocol_parity` + `live_subscriptions` assert
  honest fallback (never `2024-10-07` echo); `remediation_r08` (4 new):
  per-revision full lifecycle (discover/list/call on 5 supported revisions,
  honest 2024-10-07 transport rejection), tool→view association, skill
  token allowlist (14 tools + known operation keys + documented bans),
  frozen-catalog drift (53 ops / 13+1 tools / fixed order).
- Docs: `14-evals-gates`, `15-release-migration`, `08-discovery-metadata`,
  `01-capability-matrix` state honest fallback, never spoofed success.

## Acceptance

- Discover/initialize/list/call/resource/prompt flows coherent per claimed
  revision; unsupported revisions handled per spec; no stale docs.
- TTL/scope verified on the wire (`discover` public cache; live reads
  uncached, static bytes deterministic; changed content → changed URI).
- 10 skills carry accurate examples, manifest/digest/read checks, no writes;
  tool-only fallback proven; prompts use real selectors, no untrusted data
  as instructions.
- Contract/drift checks green; no profile switch or dynamic catalog.

## Preserved / out of scope

Single binary/endpoint, 14 tools order, 53 GETs, read-only, no DB/auth.
R09 MRTR, R10 Apps, R11 evals untouched. Release NO-GO.

## Gates

`fmt --check`, `clippy -D warnings`, `test --workspace`, release `build`,
`container/run.sh`, `diff-check`, upstream `v2.3.0`.
