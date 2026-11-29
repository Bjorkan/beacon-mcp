# AI-first R03 — Exact operation parity and expert gateway

Refs #123, #126, epic #120. Base: `ai-first-fix/02-safe-execution` @ `a0571b3`.
Findings: F04 (expert not validated parity) + F07 (pagination/schema not end-to-end).
Contract: R03 planner `ses_ddb29092fffe8Ukp1sxeGXM07q`.

Upstream pin unchanged: `v2.3.0` (`4c391b84…`); no delta adopted.

## What changed

- `crates/beacon-workflows/src/explore.rs`: deleted the generic raw query
  builder (guessed IDs, `to_string()` array encoding). `execute()` now:
  - validates bounded object + `continuation` token shape pre-network;
  - decodes op-bound versioned continuation, verifies operation + exact
    filters, injects upstream cursor fields, rejects wrong-op / changed-filter
    / tampered / oversized tokens with zero upstream calls;
  - maps operation-key args to legacy tool args once
    (`translate_operation_args`: `iata`→`id`, `regionId`→`id`,
    `scope`→`id`, `channelID`/`id`→`id`/`channelId` with type coercion;
    wrong field names rejected pre-network);
  - dispatches to the proven legacy typed handler that owns the tool
    (`dispatch_legacy` tries Core/Packet/Routing/Analytics/Extra by
    `definition()`; first owner wins). Validation, required path params,
    mutual exclusions and exact serialization (IATA uppercase, `iatas`
    comma-join, UUID/hex/tag/number rules) are therefore identical to the
    legacy reference by construction — no second implementation.
  - wraps upstream cursor state in the versioned opaque token bound to op +
    filters/sort/order/window; nonpageable truncations never mint a token;
  - enforces output bound (truncate to requested limit, `hasMore:false` +
    `truncated:true`, drop fake cursor).
- `list(category, limit, continuation)`: full filtered catalog collected
  cheaply (no upstream), then bounded with opaque offset continuation
  (`op="explore.list"`, filters=`{category}`). Returns
  `{items,count,total,hasMore,truncated,categories,nextCursor?}`; all 53 keys
  discoverable despite max-50 per-call bound. `ExploreTools::execute` list arm
  forwards `continuation`.
- `explore-tool-definitions.json`: `beacon_explore.inputSchema` gains
  `continuation` (string ≤4096) so MCP validation accepts paged list calls.
- `crates/beacon-mcp/tests/explore_gateway.rs`: `args_for()` corrected to
  canonical operation-key args (`regionId`, `channelId` mapping, required
  `from`/`to`, `fromHash`/`toHash`, `sort`, `since`/`until`, backfill IDs);
  mock returns realistic minimal shapes per endpoint class (arrays for
  array_page/page, objects otherwise, `telemetry/latest` items envelope);
  `all_53` asserts key + data presence (not permissive `raw:123`).
- `crates/beacon-mcp/tests/remediation_r03.rs` (new, 6 tests): exact path
  param (`regions/3`, no `regionId=` query), comma-joined `iatas=ARN,GOT`
  (no JSON-array encoding), 8 wrong-field/type/bound/traversal rejections
  with zero upstream hits, 53/53 list via 20+20+13 + continuation
  (list/describe stay upstream-free), describe parity, oversized-array
  truncation without fake cursor.

## Acceptance

- 53/53 reachable through public `beacon_explore.execute` with exact
  method/path/query (strict mock), non-default filters, path-specific IDs,
  realistic shapes; invalid args rejected before network (call-count proof).
- Arrays/booleans/enums/region/scope serialize as pinned upstream expects;
  no unexpected extra params (legacy allowlist authoritative).
- All keys discoverable via bounded list + continuation (20+20+13=53);
  describe returns correct schema + example + capabilities; no WS-ticket.
- Continuation round-trip op-bound + filter-bound; tampered/wrong-op/changed/
  oversized rejected; nonpageable truncation mints no cursor.
- Golden legacy-vs-expert parity holds by construction (same handler, same
  URL/query); output bounds enforced; oversized fails/truncates explicitly.

## Preserved / out of scope

Single binary/endpoint, 14 tools order, 53 GET allowlist, WS internal,
immutable image, no DB/auth/persistence/Events, canonical errors, R02 budgets
honored (all execute paths go through `BeaconClient` budget hooks), redacted
5xx, no payload logging. R04 owns task schemas, R05 identity/status, R06
geo/routing, R07 evidence, R08 discovery, R09 MRTR, R10 Apps, R11 evals.
Release remains NO-GO.

## Gates

`fmt --check`, `clippy -D warnings`, `test --workspace`, release `build`,
`tests/container/run.sh`, `git diff --check`, upstream `v2.3.0` verified.
