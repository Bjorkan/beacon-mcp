# R19 — Remaining explicit parameter contracts

Base: fcd6690e01a0de4a8b21ebcee7243d8c4ac7896e (PR #168). Refs #120 #123 #124 #125 #127 #134 #135.

Scope: address the verified remaining defects from the final source audit without changing the catalog, upstream, stateless/no-auth/read-only constraints or release scope.

## Acceptance
- Entity history never ignores explicit times: observerTelemetry/nodeActivity reject since/until, observerActivity rejects since and honors until, series rejects trailing range/interval. Unsupported requests fail before upstream. Invalid calendar validation remains intact.
- Network analysis no longer advertises unused range/interval; unsupported mode-specific limits/windows reject, valid series/signal/path requests do not receive unsupported default limit.
- Polling by UUID rejects area/limit filters before /info; name-based polling/history reuse the bounded resolver, optional IATA narrows resolution, ambiguous names return candidates rather than selecting one. Existing UUID paths still work.
- IATA comparison rejects time selectors and explicit observer windows cannot be combined with range. Packet hash reads reject search filters. Remove unused hashes selector from link discovery.
- Tests exercise actual wire responses, zero upstream calls for invalid requests, real named resolution and collision handling.
- Progress remains explicitly best-effort on the current stateless JSON transport. Do not claim guaranteed mid-request notifications or add session state.
- All existing CI gates and 14/53 parity must pass. No Apps or real-model gate.
- No merge, tag, publication or deployment. Independent subagents and local pinned Rust/gh are unavailable in the current environment; this contract is authored by the implementing assistant, not a purported independent planning agent. Draft PR is for CI and subsequent independent review; no validation PASS is claimed until observed.

Upstream checked: latest release v2.3.2, annotated tag b553729af7b978ae1d1a8ca70011ccb59d74010f -> b9ac6d69b7fd03a5356f27b09dad61c0c053ab0c. Observer handlers unchanged from v2.3.0; node handlers and telemetry DTO file differ (already noted in R18). Use pinned v2.3.0 contract; no adoption.
