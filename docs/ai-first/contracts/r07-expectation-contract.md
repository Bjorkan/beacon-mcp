# Expectation Contract — remediation R07
Base branch: ai-first-fix/06-network-history-routing
Base SHA: 4531096f7968b46f58b347c5df84e68eef721251
Issues: #124 #127 #129 (epic #120; original PRs #139 #142 #144)
Finding IDs: F05 F06 F10
Upstream: MeshCore-Beacon/beacon-server v2.3.0 at 4c391b849ade3e35884315126d61a468d51b24a6 (annotated tag; Release 2026-11-28). Vendored contract vendor/beacon-openapi.yaml; docs commit 6660c56b2dbae965836556dbbf0f6c9fb1b06640. Gateway 3.0.0; pin unchanged.
## Defects (base): envelope evidence [] always (evidence_entry untyped, no per-section status/source/effective-window/fetch/measured-vs-derived); text omits subject/measurements; expert generic success text; data.links strings, zero wire resource_link, cross-type links; analyze_link/history error mapping inconsistent.
## AC1 typed semantic result all 14 + expert: evidence entries section/status/sourceOp/effectiveQuery/timeWindow/fetchedAt/measured/provenance/units/error; subject verified typed identity; coverage request-vs-complete; sources executed ops; limitations/warnings per-section; nextActions typed bounded re-validatable; strict mock exact path/query; zero stays zero; gaps missing; derived justified.
## AC2 text parity: subject + facts (identity/battery/uptime/poller/window/failures/truncation) <=2000 chars single block; expert key + counts + first identities; hostile safe; oversize fail/partition explicitly.
## AC3 typed links: content [text, resource_link...]; links verified typed identities pointing at readable URIs; cross-type yields zero that-type links; data.links strings compat; fresh reads; small versioned docs only.
## AC4 taxonomy frozen: empty->Complete+empty; unknown well-formed id->NotFound; invalid->INVALID_ARGUMENT pre-upstream; unsupported->Unsupported; outage/timeout/5xx->Unavailable; deadline->DEADLINE_EXCEEDED; too-large->RESPONSE_TOO_LARGE/bounded; partial on companion failure; shared constructor.
## AC5 budgets/safety: no new upstream reads; byte/item bounds; no payload logging; R02/R03 untouched.
## Negative controls: trusted telemetry evidence fields; sparse gaps not zero; text-only battery/poller/uptime; wire links + cross-type; hostile strings; packet 404-vs-500-vs-shape.
## Gates: fmt/clippy/test/build/container/diff + upstream tag check; strict wire tests; no model eval for R07.
## Preserved: 14 tools order; 53 GETs; ws-ticket internal; read-only; no DB/auth/Tasks/Events; R01-R06 intact; R08-R11 out of scope.
