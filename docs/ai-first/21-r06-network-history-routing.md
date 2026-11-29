# AI-first R06 — Geographic correctness, history, routing

Refs #124, #127, #134, epic #120. Base: `ai-first-fix/05-identity-status-polling` @ `cf3e25c`.
Findings: F01 (ignored filters) + F06 (routing/status mapping).
Contract: `docs/ai-first/contracts/r06-expectation-contract.md`
(SHA-256 recorded at commit; reproducible via `sha256sum`).

Upstream pin unchanged: `v2.3.0`; no delta adopted.

## What changed

- `check_time_window`: parses bounds to instants, rejects `since >= until`
  (zero-width windows never widened silently).
- `analyze_network`: all 8 modes wired (topNodes/topObservers/topTalkers/
  series/signal/path/scopeStats/payload) with area/window/limit forwarding;
  series coverage notes whole-hour buckets + ~90d retention.
- `analyze_link`: explicit `from`/`to` hop hashes (2/4/6 hex, collision-aware)
  via `route.search`; `direction:in` reverses observably; segments labelled
  trimmed-to-span, never bidirectional proof. Single-hash remains removed.
- `routes`: `search` (from/to) and `trace` (tag, shape-checked) wired;
  `observations` error mapping fixed (404 vs unavailable); list unchanged.
- `compare`: node pairs via dual telemetry + observer pairs via dual
  telemetry or comparable-window `observer-comparison`; independent snapshots
  stated; cross-type UUIDs rejected.
- `packets`: detail mapping fixed (404→NotFound; rate-limit/deadline
  propagate; other→Unavailable) + invalid-shape guard; search already
  forwarded in R04.
- `messages`: `afterId` advertised + routed to `messages/backfill`
  (extra adapter); search stays on `message.search`; evidence added.
- `network_status`: scope joins overview with scope stats (both explicit in
  sources/evidence; scope names case-sensitive); no silent global.
- Schemas: `messages.afterId`, `routes.from/to` added (extensions, not
  weakenings).
- `remediation_r04`: link/routes/compare/scope assertions flipped to assert
  wired behavior.
- `remediation_r06` (new, 5 tests): two-area non-crossing, link pair +
  direction + invalid widths, packet 404/500/shape, message channel routing
  + backfill + exclusions, windows + trace + observer-comparison + scope join.

## Acceptance

- JKG never returns global/other-area data; canonical ≈ effective ≈ upstream
  query on strict mock; invalid area → INVALID_ARGUMENT; wellformed-no-data →
  honest empty; conflicting selectors rejected pre-upstream.
- Link pair works both directions; collisions/emptiness honest; no invented
  from/to; segments labelled; advert ≠ bidirectional.
- Packet detail: 404→NotFound, invalid-200→Unavailable, 5xx/429 never
  NotFound; valid empty stays successful.
- History dispatches to the right endpoint with effective range/interval/
  metric/window; no silent 24h; unsupported explicit ranges rejected.
- Route trace/path/observer/node/region comparisons use exact composite
  identity + cursors; observer/node compare uses comparable windows.
- All reads through request executor (attempts/bytes/deadline/concurrency
  bounded; Retry-After respected); text carries facts; measured reads carry
  evidence.

## Preserved / out of scope

Single binary/endpoint, 14 tools order, 53 GETs, budgets (R02), redacted 5xx,
no DB/auth. R07 owns full evidence model + text + links; R08 discovery; R09
MRTR; R10 Apps; R11 evals. Release NO-GO.

## Gates

`fmt --check`, `clippy -D warnings`, `test --workspace`, release `build`,
`container/run.sh`, `diff-check`, upstream `v2.3.0`.
