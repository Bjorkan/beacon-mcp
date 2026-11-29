# AI-first R02 — Safe execution on the real HTTP boundary

Refs #125, #134, epic #120. Base: `ai-first-fix/01-honest-gates` @ `9d9928d`.
Findings: F03 (budgets/caps/cancellation off-path), F11 (metrics cardinality).
Contract: R02 planner `ses_ddb355c79ffei3GeKj215GUXXq`.

Upstream pin unchanged: `v2.3.0` (`4c391b84…`); no delta adopted.

## What changed

- `crates/beacon-api/src/budget.rs` (new): single request-scoped physical
  budget at the HTTP attempt boundary. Task-local `BudgetState`
  (`max_attempts`, absolute `deadline`, `CancellationToken`, physical
  `attempts`, per-request concurrency). `check_attempt()` fails closed on
  cancel/deadline/attempt/concurrency without touching the network.
  `run_with_budget()` acquires the process-global 16-permit semaphore with a
  deadline-aware timeout (queue wait counts toward the deadline, never an
  unbounded wait); permits release on all exits. `cancel_aware_sleep()`
  aborts retry backoff immediately on cancellation. WS lifecycle untouched
  (no task-local budget there, existing `Live` path preserved).
- `crates/beacon-api/src/client.rs`: `request()` and `array_page_with_id()`
  call `budget::check_attempt()` before every physical attempt (including
  retries) and use `cancel_aware_sleep()` for both retry paths.
  Retry-After responses are never retried (existing guard preserved).
  New `budget_error()` maps budget exhaustion to canonical codes
  (`RESOURCE_EXHAUSTED` for attempts/concurrency, `DEADLINE_EXCEEDED` for
  deadline/cancel).
- `crates/beacon-api/src/lib.rs`, `Cargo.toml`: export `budget`, add
  `tokio-util` dep for `CancellationToken`.
- `crates/beacon-workflows/src/context.rs`: `capabilities_from_info()`
  derives `activity_v22`/`polling_v23` from `/info.serverVersion`
  (unknown/unparseable fails closed to both false). No hardcoded `true/true`.
- `crates/beacon-workflows/src/unified.rs`: `call_counted()` is now
  admission-only (cancel/deadline check, no logical pre-increment) —
  physical counting happens exactly once in the client, including retries.
  `polling()` reads `/info` in-budget first and returns `Unsupported` on
  pre-2.3 servers with zero further hits; v2.3 proceeds to polling.
- `crates/beacon-mcp/src/server.rs`: `call_tool()` canonicalizes metrics to
  `metrics::canonical_tool()` (unknown → `unknown_tool`), derives
  Summary/Standard/Full budgets from `detail`, links real transport
  `context.ct` cancellation, emits real wire `notifications/progress`
  (monotonic attempt counts) only when the client supplied a progress token
  (background poller aborted after the call; zero messages when absent).
  `complete()` and upstream `read_resource()` run inside the same 6/12s/3
  budget (no uncounted paths). Embedded/docs/skills reads stay local.
- `crates/beacon-mcp/src/metrics.rs`: `record()` buckets unknown tools to
  `unknown_tool` and unknown codes to `INTERNAL`; new `KNOWN_TOOLS` (14 +
  `unknown_tool`) export; existing test switched to canonical tool; new
  `unknown_names_bucket_to_fixed_key` test.
- `crates/beacon-mcp/tests/remediation_r01.rs`: F11 documenting test flipped
  to assert the fix (2000 unknown names add zero keys, all keys canonical).
- `crates/beacon-mcp/tests/remediation_r02.rs` (new, 7 tests): physical
  bounds + retry counting, Retry-After single-hit, unknown-tool bucket via
  MCP, old-server `Unsupported` with only `/info`, v2.3 `Complete` with
  `/info`+polling, capability parser honesty, budget error mapping.
- Eval corpus unchanged and green: polling scenarios still pass because the
  mock `/info` reports 2.3.0 (gating) and `/info`+polling(+retry) stays
  within stated `maxUpstreamCalls`.

## Acceptance (falsifiable)

- Physical: `beacon_polling` on 503-without-Retry-After issues exactly 2
  polling hits + 1 `/info` hit, all within Summary 6; mock counter proves it.
- Cardinality: 200 distinct unknown `tools/call` names → snapshot keys all
  in `KNOWN_TOOLS`, `unknown_tool` present, zero raw names retained.
- Retry-After: 429+`Retry-After` mock hit exactly once, surfaced as error.
- Capabilities: `/info` 2.1.0 → `Unsupported`, log shows `/info` only;
  `/info` 2.3.0 → `Complete`, log shows `/info` + `/polling`.
- Cancellation: handler abort stops further upstream hits (task abort drops
  in-flight reqwest + cancel-aware backoff); permits release via RAII.
  Progress: token-supplied slow calls emit monotonic
  `notifications/progress`; tokenless calls emit none.

## Preserved / out of scope

Single binary/endpoint, 14 tools order, 53 GET allowlist, WS ticket internal,
immutable image, no DB/auth/persistence/Sampling/Tasks/Events, redacted 5xx,
no payload logging, URL/body bounds, one jittered retry only for
transient/502/503/504-without-Retry-After, BEACON_* semantics. R03 owns
operation parity, R04 typed schemas, R05 identity/status, R06 routing,
R07 evidence, R08 discovery, R09 MRTR, R10 Apps, R11 model evals.
Release remains NO-GO (F01/F02/F04–F10/F12 open).

## Gates

`fmt --check`, `clippy -D warnings`, `test --workspace`, release `build`,
`tests/container/run.sh`, `git diff --check`, upstream `v2.3.0` verified.
