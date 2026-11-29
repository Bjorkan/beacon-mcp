# AI-first baseline (PR 01, #121)

Frozen, behavior-preserving baseline. No catalog change.

- [01-baseline-inventory.md](01-baseline-inventory.md) — 55 tools, 7 resources,
  3 prompts, errors/limits/cursors/subscriptions, future operation keys.
- [01-upstream-comparison.md](01-upstream-comparison.md) — pin resolution method.
- [01-upstream-diff.md](01-upstream-diff.md) — per-handler diff, signed no-delta.
- [01-capability-matrix.md](01-capability-matrix.md) — rmcp 3.10.0, protocol
  revisions, extension support, SDK upgrade decision.
- [01-eval-baseline.md](01-eval-baseline.md) — bilingual SV/EN eval seed
  (EVAL-01..06). Executable offline harness: `crates/beacon-mcp/tests/baseline_eval.rs`.

- [02-workspace.md](02-workspace.md) — four-crate split, dependency rule, module map (no behavior change).

- [03-registry.md](03-registry.md) — canonical operation registry, JSON Schema contracts, continuation tokens.

- [04-domain.md](04-domain.md) — pure typed entities, metric registry, polling/time/evidence semantics.

- [05-workflow-engine.md](05-workflow-engine.md) — shared resolver, deterministic planner, budgets, envelope, progress/cancellation.

- [06-expert-gateway.md](06-expert-gateway.md) — list/describe/execute over the 53-read registry; legacy catalog retained.

- [07-unified-catalog.md](07-unified-catalog.md) — breaking 14-tool cutover, old→new mapping, envelope/text parity, no fabrication.

- [08-discovery-metadata.md](08-discovery-metadata.md) — instructions, identity/metadata, cache TTL/scope, determinism.

- [09-resources-prompts.md](09-resources-prompts.md) — sub-resources, static docs, links, 8+3 prompts.

- [10-agent-skills.md](10-agent-skills.md) — 10 embedded skills, manifest/digest rules, capability/fallback.

- [11-completion-mrtr.md](11-completion-mrtr.md) — completion allowlist (≤10, honest hasMore) + stateless MRTR elicitation with fallback.

- MCP Apps were removed from the planned release by maintainer decision.

- [13-subscriptions.md](13-subscriptions.md) — audited WS event→URI coverage, status fan-out, honest filter, no replay.

- [14-evals-gates.md](14-evals-gates.md) — 106-scenario eval corpus, conformance gates, aggregate observability, known defects.

- [15-release-migration.md](15-release-migration.md) — 3.0.0 release: fixed catalog, old→new mapping, client refresh, canary/smoke/rollback.

- Real model evaluation: WAIVED by maintainer decision (see `release-evidence.json`; historical `28-real-model-gate.md` removed).

- [param-matrix.md](param-matrix.md) — R15 checked-in parameter-to-execution matrix: every advertised argument on all 14 tools (applied / consumed / normalized / rejected).
