# AI-first R10 — Real MCP Apps (no fixtures)

Refs #132, #129, epic #120. Base: `ai-first-fix/09-completion-mrtr` @ `36cb301`.
Finding: F08 (all five MCP Apps display hardcoded mock data as LIVE).
Contract: `docs/ai-first/contracts/r10-expectation-contract.md`
(SHA-256 recorded at commit; reproducible via `sha256sum`).

Upstream pin unchanged: `v2.3.0`; no delta adopted.

## What changed

- `apps/*.html` (5): fixture scripts replaced with a shared
  spec-conformant host bridge (`BeaconBridge`: JSON-RPC 2.0 over
  postMessage, `ui/initialize` → `initialized`,
  `ui/notifications/tool-input|tool-result|tool-cancelled` inbound,
  `tools/call` + `resources/read` outbound, `toolCallId` stale-drop,
  responses correlated by request id) plus per-view real renderers
  (loading/empty/partial/error, missing-never-zero, `textContent`-only,
  no `ARN`/`LIVE`/fixture in production bundles, `WAITING` initial feed).
  Bridge block byte-identical in all five (drift-tested).
- `apps.rs`: extension id `io.modelcontextprotocol/ui` (SEP-1865);
  `resource_meta` → `{csp, permissions, domain, prefersBorder}`;
  `tool_meta` → `{resourceUri, visibility: ["model", "app"]}`.
- `server.rs`: association comment updated (R08 shape superseded).
- Tests: `mcp_apps.rs` (7) re-pinned to spec metadata + protocol tokens
  (bridge strings required; `FIXTURE`/`mcp/callTool`/`>LIVE<`/`>ARN<`
  banned; `WAITING` initial). New `remediation_r10.rs` (3): bridge
  byte-identity + protocol tokens, spec metadata + fixed 14-tool order,
  headless-Chromium mock-host roundtrip per view
  (`tests/fixtures/r10_host_harness.mjs`: handshake, two distinct
  envelopes, stale drop, hostile inert, Apply path; graceful SKIP with no
  browser binary). `remediation_r01.rs` F08 baseline re-pinned to assert
  the fix (historical behavior kept as comment, per-file precedent).
  `remediation_r08.rs` + `release_gates.rs` extension-id references
  updated. Docs `12-mcp-apps`, `01-capability-matrix`,
  `15-release-migration`, `AGENTS.md` updated to the spec id.

## Acceptance

- Each view handshakes (`ui/initialize`), renders only host data, drops
  stale notifications, shows honest `HOST`/`PARTIAL`/`EMPTY`/`ERROR`
  (never fake `LIVE`), and completes the Apply path through `tools/call`.
- Hostile strings render inert in a real DOM (one script tag, zero imgs).
- Tool-only clients complete every task without Apps; 14-tool order and
  53 reads preserved.

## Preserved / out of scope

Single binary/endpoint, 14 tools order, 53 GETs, read-only, no DB/auth,
budgets (R02), redacted 5xx. Proprietary-host behavior stays UNVERIFIED.
R11 evals + release untouched. Release NO-GO.

## Gates

`fmt --check`, `clippy -D warnings`, `test --workspace`, release `build`,
`container/run.sh`, `diff-check`, upstream `v2.3.0`.
