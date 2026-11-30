# Expectation Contract — remediation R08
Base branch: ai-first-fix/07-evidence-results
Base SHA: 498f3f923ef4a660926a5e9cbb125e531102d1fd
Issues: #128 #129 #130 #135 (epic #120; original PRs #143 #144 #145 #150)
Finding IDs: F10
Upstream: MeshCore-Beacon/beacon-server v2.3.0 (pinned; no upstream handler changes in scope). Spec MCP 2026-07-28; SDK rmcp 3.10.0 (KNOWN_VERSIONS without 2024-10-07).
## Defects (base): 2024-10-07 spoofed handshake via post-negotiation rewrite; one-directional Apps association (tool_meta dead); non-canonical echo risk; no read cache annotations; skill arg-shape conformance unproven; docs drift unchecked; per-revision full lifecycle matrix missing.
## AC1 coherent discovery/instructions/metadata/capabilities per claimed revision; no unsupported operation/protocol or stale docs.
## AC2 full discover/list/call/resource/prompt workflow per claimed revision; unsupported revisions per spec; legacy exception only with maintainer approval.
## AC3 TTL/scope on wire; live never stale-cached; changed content changed URI; static bytes deterministic.
## AC4 10 skills accurate examples + manifest/digest/read checks + no writes; tool-only fallback; prompts real selectors, no untrusted data as instructions.
## AC5 docs/contract drift checks; no profile switch or dynamic catalog.
## Negative controls: old 55 absent + error; unknown skill/resource/docs-v2/traversal rejected; directory/read unimplemented; no tasks/sampling/roots/event; 2024-10-07 never fake-success; live re-reads hit upstream; static zero-upstream byte-identical.
## Gates: fmt/clippy/test/build/container/diff + upstream tag check; per-revision wire proof; no auto-merge.
## Preserved: 1 server type/endpoint/binary/image; 14 tools fixed order; 53 GETs; 10 skills + 5 views with fallback; no auth/persistence/Events; version 3.0.0 coherent.
