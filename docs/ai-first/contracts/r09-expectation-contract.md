# Expectation Contract — remediation R09
Base branch: ai-first-fix/08-discovery-skills
Base SHA: b27540bd753d3dce4ae8e4404c7315d090ef689c
Issues: #125 #131 (epic #120; original PRs #140 #146)
Finding IDs: F09
Upstream: MeshCore-Beacon/beacon-server v2.3.0 (pinned). Reads: beacon_search_nodes/observers (exact name, limit), node/observer get (verify), /iatas, /regions. No new endpoints.
Spec: MCP 2026-07-28 completion/complete (prompt/template args, <=10, honest hasMore), multi-round input_required/inputResponses/opaque request_state, form elicitation with client elicitation.form capability; rmcp 3.10.0 types.
## Defects (base): heuristic ambiguity without search; elicitation without candidates; retry discards original args, syntax-only check, no candidate-set check; public checksum overclaimed; prompts-only MRTR; completion hides upstream failure as empty; no bounded identity completion; template id dead-ends; R05 resolver unreachable from MRTR/completion.
## AC1 genuine disambiguation: unique->direct Complete; collision->elicitation/fallback WITH bounded verified candidates (<=10, truncation flag); missing->NotFound-class, never invent-UUID elicitation. Legacy + tool-only fallback carry same list.
## AC2 stateless retry: bounded opaque state (size/depth/version/prompt-args allowlist, checksum=corruption detection only); original request preserved; selectedId canonical AND member of freshly requeried set with type/scope match; wrong-type/unknown/out-of-scope/tampered/oversized/decline handled distinctly; two-replica proof; no session/auth claims; bounded rounds.
## AC3 completion honesty: only legitimate template/args; valid prefix uses correct source, <=10 + honest total/hasMore; outage/error vs empty distinct; invalid refs pre-network; bounded server-side filtering where supported, honest non-enumeration otherwise; no unbounded scans.
## AC4 budgets/security: resolver+completion upstream inside request budget; no payload logging; fixed metric labels.
## Negative controls: unique direct; colliding candidates; stale UUID; tampered/recomputed; oversized; decline; missing; cross-replica valid+tampered; error-vs-empty.
## Gates: fmt/clippy/test/build/container/diff + upstream tag check; validator traces wire handler->upstream; no model eval for R09.
## Preserved: 14 tools; 53 GETs; ws-ticket internal; read-only; no DB/auth/Tasks/Events; R05 resolver semantics reused; R02 budgets.
