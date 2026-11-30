# AI-first R12 — Historical release audit (NO-GO)

**Superseded by PR #163:** Apps are withdrawn, additional execution and semantic
repairs are under verification, and real model evaluation is WAIVED by maintainer decision. The PASS
records below describe prior agents' reports, not a new independent validation.

Refs #135, #120, epic #120 (original PR #150). Base: `ai-first-fix/11-evals`
@ `44003d3`. No new product defect; release gate only.
Contract: `docs/ai-first/contracts/r12-expectation-contract.md`
(SHA-256 recorded at commit; reproducible via `sha256sum`).

Upstream pin unchanged: `v2.3.0`; latest published Release re-resolved
(tag `7370576c…` → `4c391b84…`, docs `6660c56b…`) with no handler/DTO delta
adopted. Gateway version stays `3.0.0` (verified unpublished: no tags on
origin, `main` uses the older `rust/` layout) — coherence preserved, no bump.

## AC1 aggregate audit: stages → PRs → verdicts

All eleven repair PRs validated independently (isolated worktree, exact SHAs,
contract reproduced) and green on the full gates. No finding left hidden.

| Stage | PR | Head | Finding / scope | Validator |
|---|---|---|---|---|
| R01 honest baseline/ledger | #151 | `9d9928d` | baseline inventory, historical-vs-oracle separation | PASS |
| R02 safe execution/metrics | #152 | `a0571b3` | budgets, fixed `unknown_tool` bucket (F11) | PASS |
| R03 operation parity | #153 | `b39b5d9` | 53/53 public-wire parity (F04, F07) | PASS |
| R04 typed contracts | #154 | `076b307` | discriminated modes, validators | PASS |
| R05 resolver/status | #155 | `cf3e25c` | live resolver, role-aware status/polling (F02, F05) | PASS |
| R06 geo/routing | #156 | `4531096` | IATA semantics, windows, 404-vs-empty taxonomy (F01, F06) | PASS |
| R07 evidence/links | #157 | `498f3f9` | cross-type links, typed evidence, text parity | PASS |
| R08 discovery/skills | #158 | `b27540b` | honest protocol, no spoof, skills truthfulness (F10) | PASS |
| R09 completion/MRTR | #159 | `36cb301` | genuine disambiguation, stateless retry (F09) | PASS |
| R10 real MCP Apps | #160 | `56a8e39` | superseded by maintainer decision to remove Apps | WITHDRAWN |
| R11 evals honesty | #161 | `44003d3` | strict corpus 119, public-wire parity, real-model WAIVED (F12) | PASS |

Contract hashes: R09 `132ff22…`, R10 `0ed0819…`, R11 `d7c7f11…` (full hashes in
each PR body); R01–R08 hashes recorded in their PR bodies. Original PRs
#136–#150 are superseded by this stack for every finding above; in
particular **#150 (`closes epic #120`) must not merge while deterministic technical gates
are red** — its acceptance criteria predate the repaired contracts.

## AC2 metadata coherence (this PR)

- `CHANGELOG.md` [3.0.0]: limitations rewritten to corrected truth
  (single-hash mode removed → explore from/to workaround; unknown packet →
  `NotFound`; 500 → `Unavailable`; lax IATA documented with strict path;
  unpolled wording fix; 119-scenario corpus; real-model WAIVED).
- `15-release-migration.md`: verification section re-pinned (119 evals,
  12/12 conformance, public-wire 53/53, real-model WAIVED); corpus claim
  corrected.
- `AGENTS.md`: gate/pinning notes re-pinned (119, public-wire parity,
  WAIVED gate, workaround-proven R-011/012/049/050).
- `14-evals-gates.md`: rewritten in R11; §results already post-R11 truth.
- Version strings untouched and coherent at `3.0.0` (Cargo, Dockerfile OCI
  label, User-Agent ×2, `serverInfo.version`, gate
  assertions) — no drift, no ad-hoc bump.

## AC3 image + canary/smoke/rollback (docs-only, no deploy)

Unchanged rules, re-verified present in `15-release-migration.md` and
`AGENTS.md`: production pulls a published SHA/digest via
`BEACON_MCP_IMAGE` (`compose.yaml`, `pull_policy: always`), never builds on
the host; local builds are CI verification only. Canary = one instance on
the new immutable image with the previous tag recorded; smoke = small
read-only `beacon_capabilities` + one `beacon_search` + one
`beacon_node_status` + one `resources/read` doc (success or well-formed tool
error, never bodies, no committed smoke scripts); watch access lines +
upstream error rate, health green on upstream outage; rollback = previous
immutable image (no state exists to migrate). `ci.yml` `publish-image` runs
only on `push` to `main`/`v*` — feature branches cannot publish.

## AC4 verdict: NO-GO (honest)

Full gates green on the candidate (fmt, clippy `-D warnings`, workspace
tests, release build, container, diff-check, upstream re-resolve). Release
verdict stays **NO-GO until deterministic gates pass**: real-model evidence is WAIVED per maintainer decision; see
R11 contract, and proprietary-host behavior is UNVERIFIED. This PR stays
Draft; no tag, no deploy, no auto-merge. The maintainer chooses bottom-up
or restack integration of #151–#162.

## Gates

`fmt --check`, `clippy -D warnings`, `test --workspace`, release `build`,
`container/run.sh`, `diff-check`, upstream `v2.3.0`.
