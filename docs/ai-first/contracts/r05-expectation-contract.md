# Expectation Contract — remediation R05
Base branch: ai-first-fix/04-typed-tool-contracts
Base SHA: 076b307435be121a03ff42672e7ce1a06cc2ccfc
Issues: #124 #125 #127 (epic #120; original PRs #139 #140 #142)
Finding IDs: F02 F05
Upstream: MeshCore-Beacon/beacon-server v2.3.0 at 4c391b849ade13a58351b26d61a468d51b24a6 (annotated tag; Release 2026-11-28). Vendored contract vendor/beacon-openapi.yaml; docs commit 6660c56b2dbae965836556dbbf0f6c9fb1b06640. Gateway 3.0.0; pin unchanged.
## Current defects (base): UUID/full-key resolved:true without upstream; pubkey/prefix/area dropped; node_status UUID-only fixed companions role-blind; observer minimal; polling misses poller targets/slots + false NotFound; history node-telemetry-only; evidence [] always; one-call evals UUID-only.
## AC1 one-call named status SE-JKG-UGORptr-AB6B -> verified node + poller + trusted reading + telemetry battery/uptime, one MCP call; UUID/full-key/prefix repeat.
## AC2 identity correctness: collision AmbiguousEntity <=10 + coverage; wrong-type INVALID_ARGUMENT; unknown NotFound; suffix never prefix; area narrows; truncation honest.
## AC3 role-aware: repeater/observer/poller fixtures select paths; old/disabled -> Unsupported via /info; Fagerslatt targets/slots/claim/standbys reachable; no redundant neighbors in summary; detail/range differ observably.
## AC4 budgets/parallelism/faults: Partial preserves sections; 404 vs 429 vs 503/500 distinct; Retry-After respected; physical attempts incl resolver+/info counted.
## AC5 evidence interim: trusted responses nonempty machine-readable evidence + text-usable measurements; full model in R07.
## Negative controls: named one-call; UUID ghost; prefix-vs-suffix; cross-type both ways; poller gap; role/detail gap; fault mapping 500.
## Gates: fmt/clippy/test/build/container/diff + upstream tag check; validator traces ServerHandler->UnifiedTools->resolve+Operation on strict mock.
## Preserved: 14 tools order; 53 GETs; ws-ticket internal; read-only; no DB/auth/Tasks/Events; R04 schemas extended only; R06 geo/routing, R07 evidence model, R08-R11 out of scope.
