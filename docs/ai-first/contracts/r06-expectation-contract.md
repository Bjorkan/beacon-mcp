# Expectation Contract — remediation R06
Base branch: ai-first-fix/05-identity-status-polling
Base SHA: cf3e25cf76ed051847188ff7c5ada52bd3733c18
Issues: #124 #127 #134 (epic #120; original PRs #139 #142 #149)
Finding IDs: F01 F06
Upstream: MeshCore-Beacon/beacon-server v2.3.0 at 4c391b849ade3e35884315126d61a468d51b24a6 (annotated tag; Release 2026-11-28). Vendored contract vendor/beacon-openapi.yaml; docs commit 6660c56b2dbae965836556dbbf0f6c9fb1b06640. Gateway 3.0.0; pin unchanged.
## Defects (base): analyze_network only topNodes; link single-hash broken + pair deferred; routes search/trace deferred + observations 404-flattened; compare nodes/observers deferred; packets detail all-errors-NotFound + no shape check; messages no backfill/channel-detail; network scope deferred; string-compare time windows, equal bounds accepted; inclusive/exclusive rules unenforced.
## AC1 no widened geography: two areas disjoint; canonical~=effective~=upstream; invalid->INVALID_ARGUMENT; wellformed-empty honest; conflicts rejected pre-upstream.
## AC2 link works: from/to pairs + reversed direction + collisions + no-evidence; no invented endpoints; segments labeled; advert!=bidirectional.
## AC3 packets/messages mapping: hash 404->NotFound, invalid-200->Unavailable, 5xx/429 never NotFound; valid empty stays successful; channel routing + backfill reachable; cursors round-trip; nonpageable truncation honest.
## AC4 history/routing/compare: right endpoint + effective range/interval/metric/window; no silent 24h; unsupported ranges rejected; whole-hour + retention surfaced; comparable observer windows; exact composite identity + cursors; region=independent snapshots.
## AC5 budgets/text/evidence: executor bounds; Retry-After respected; 503 deadline_exceeded->DEADLINE_EXCEEDED; fixed metrics; text facts; measured evidence.
## Negative controls: two-area; link pair/reversed/collision/empty + old hash pins; packet 404/500/shape; history equal-bounds + series window; routes search/trace; compare nodes/observers; message channel/backfill + XORs.
## Gates: fmt/clippy/test/build/container/diff + upstream tag check; validator traces ServerHandler->UnifiedTools->Operation on strict mock; counts physical attempts.
## Preserved: 14 tools order; 53 GETs; ws-ticket internal; read-only; no DB/auth/Tasks/Events; R04 schemas extended only; R07-R11 out of scope.
