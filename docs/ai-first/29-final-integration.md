# Safe final integration and rollback (R18, 2026-11-29)

## Risk
GitHub Actions `publish-image` runs on `push` to `main` and version tags after successful CI. The stacked chain (`12-release` → `13-remove-mcp-apps` → `14-remaining-p1` → `15-parameter-pagination` → `16-analysis-semantics` → `17-contract-usability` → `18-final-integration`) contains intermediate revisions, including pre-Apps-removal and pre-correction trees. Merging bottom-up as ordinary PR merges could publish an intermediate implementation.

## Strategy (prepare only — do NOT execute without explicit maintainer authorization)
1. Verify every stacked PR head has independent PASS + green CI on its exact SHA (PR #163 `673c241`, #164 `e52d505`/`7977a20`, #165 `d3c1f8c`, #166 `708e4a4`, #167 `240627e`, #R18 head TBD). No FAIL/BLOCKED may remain.
2. Create ONE final integration PR with base `main` and head = the fully validated final tree (squashed or tree-identical export of the R18 head; never the intermediate commits as separate merges). Alternative with identical guarantee: temporarily disable `publish-image` (workflow_dispatch only) during intermediate integration, re-enable only for the final validated merge — but the preferred path is the single final PR so no intermediate tree ever reaches `main`.
3. The final PR must contain: the complete validated tree, all frozen contracts (pr163/pr14/r15/r16/r17/r18 with SHA-256 digests), independent validator verdicts per PR + final audit, full gate logs (fmt/clippy/test/build/container/diff + `gh pr checks` green on the exact head), upstream pin evidence (v2.3.0 tag→commit, no adoption), and this rollback plan.
4. Require explicit maintainer authorization (comment/approval) before merge, tag, image publication, or deployment. Never auto-merge. Never merge a partial stack. Keep all stacked PRs Draft until the final authorization.
5. Rollback: if the canary/smoke fails after publication, redeploy the previous immutable image digest recorded in `BEACON_MCP_IMAGE` history (see `docs/ai-first/15-release-migration.md` canary/smoke/rollback). No stored state exists to migrate (stateless gateway); rollback is image replacement only. Keep the previous digest recorded in the final PR description.
6. Post-merge verification: re-run `beacon_capabilities`, one `beacon_search`, one `beacon_node_status`, one `resources/read` doc (read-only, no bodies printed); health/readiness must stay green on upstream outage.

## What R18 does NOT do
- No merge of any stacked PR into `main`.
- No tag creation, no image publication, no deployment.
- No `main` branch movement, no workflow modification to enable publication.
- Issues and epics stay open until maintainer closes them after release.

## Evidence required before authorization
- R18 independent validation PASS + final audit PASS (no FAIL/unresolved BLOCKED) on the exact final head SHA.
- `gh pr checks` green for that exact head (Quality + Container pass, Publish skipping on PR).
- Upstream still v2.3.0 (tag→commit re-verified, no adoption), 14 tools / 53 ops / 10 skills intact, no Apps/model/persistence.
