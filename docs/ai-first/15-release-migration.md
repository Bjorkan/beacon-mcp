# AI-first 15 — Release and migration (gateway 3.0.0)

Refs #135, epic #120. Base: `ai-first/14-evals-gates` @ `e8aea05`.
Status: release-final; no behavior change beyond versioning.

Upstream re-verified 2026-11-29: latest published release still `v2.3.0`
(tag `7370576c…` → `4c391b84…`, docs `6660c56b…`); no delta adopted.
SDK `rmcp =3.10.0`, MCP spec `2026-07-28` (stateless legacy to `2024-10-07`),
toolchain `1.99.1`. Gateway version is `3.0.0` everywhere (`Cargo.toml`,
Dockerfile OCI label, upstream User-Agent, `serverInfo.version`, App
footers); the upstream Beacon pin stays `v2.3.0` and is tracked separately
in `vendor/UPSTREAM.md`.

## One of everything

Exactly one server type, one endpoint (`/`), one 14-tool catalog in fixed
order, one production binary and one image. No profiles, aliases, dynamic
catalogs, sessions, tasks, persistence, or permanent legacy/expert mode.
Frozen contracts agree: `unified-tool-definitions.json` (13) +
`explore-tool-definitions.json` (1), 53-operation `REGISTRY`, 8 task
prompts + 3 legacy aliases, 9 static docs, 10 skills, 5 App views.

## Breaking tool names (55 → 14)

Full mapping lives in `docs/ai-first/07-unified-catalog.md`. Removed names
return clean `INVALID_ARGUMENT` ("unknown Beacon tool") with no alias; the
old JSON + `tests/fixtures/tool-names.json` stay on disk as the frozen
baseline asserted by `baseline_inventory`. Headline moves:

- `beacon_get_server_info` → `beacon_capabilities`
- `beacon_search_nodes`, `beacon_search_observers` → `beacon_search`
- `beacon_get_node` + activity/neighbors/polling/telemetry → `beacon_node_status`
- `beacon_get_observer` + activity/telemetry → `beacon_observer_status`
- network overview/series/top-* → `beacon_network_status`,
  `beacon_analyze_network`, `beacon_history`
- node polling/poller/directory → `beacon_polling`
- activity/telemetry reads → `beacon_history`
- stats/top/clock/radio/scope/signal → `beacon_analyze_network`
- route search/observations → `beacon_analyze_link`, `beacon_routes`
- route/trace lists, cross-IATA → `beacon_routes`
- observer/region compares → `beacon_compare`
- packet search/get/backfill/observations → `beacon_packets`
- message search/backfill/channels → `beacon_messages`
- everything, by explicit key → `beacon_explore`

## Client refresh / reconnect

1. Re-run discovery (`server/discover` or `tools/list`); drop any cached
   55-tool list — cached names will fail closed with `INVALID_ARGUMENT`.
2. Reconnect long-lived `subscriptions/listen` streams after upgrading;
   re-subscribe with canonical `beacon://` URIs (only nodes/status,
   observers/status, and traffic-gated packets/channels are accepted).
3. Replace removed names per the table above; `AmbiguousEntity` and
   `NotFound` are successful domain results — only `isError` means retry.
4. Extension clients: Skills (`io.modelcontextprotocol/skills`) and Apps
   (`io.modelcontextprotocol/apps`, `ui://beacon/v1/*`) degrade to plain
   tool calls when unsupported; completion covers prompt/template args
   only; MRTR elicitation appears only on `2026-07-28`+ with form support.

## Protocol and client support matrix

| Surface | Modern (`2026-07-28`) | Supported legacy (`2024-11-05`+) | Unknown `2024-10-07` |
|---|---|---|---|
| 14 tools + envelope | wire-verified | wire-verified, fixed order | honestly falls back to a supported revision (no spoofed handshake) — upgrade the client |
| Skills (no directory read) | lists/gets; files via `resources/read` | same; tool-only fallback | — (handshake only) |
| Apps (`ui://beacon/v1/*`) | 5 views + `apps` extension | same; tool-only fallback | — |
| Completion | prompt/template args, ≤10 | same | — |
| MRTR elicitation | form, stateless retry | ordinary ambiguous fallback | — |
| Subscriptions | `listen`, audited fan-out | same | unsupported; reads unaffected |
| Tasks / Events / Sampling / Roots | never advertised | never advertised |

Host support beyond the wire advertisement is unverified and never claimed;
tool-only clients complete every task (119-scenario strict-mock corpus proves
integration; model selection only via the opt-in A/B harness, BLOCKED
without provider).

## Guarantees, deployment, troubleshooting

- Public GET allowlist only (`Operation` enum + internal `ws-ticket`);
  unauthenticated, stateless, no database/cache/sessions/writes/Beacon
  changes. Bounded URLs/bodies, one jittered retry for transient
  502/503/504 without `Retry-After`, redacted 5xx, no bodies/headers/stacks
  in logs (access lines carry method/tool/status/latency only).
- Env/timeout/subscription knobs: see `AGENTS.md` configuration section.
  Reverse proxy terminates TLS, applies access policy, never buffers SSE,
  allows >15 s idles; use `wss://` for public WebSocket.
- Container: amd64, UID/GID 1000, read-only rootfs, no-new-privileges,
  256M/0.5CPU/100 PIDs, healthcheck; Compose requires `BEACON_MCP_IMAGE`
  as published SHA/digest with `pull_policy: always`.
- Troubleshooting: `INVALID_ARGUMENT` = fix the call (unknown tool/arg,
  bad UUID/IATA/hash, limit >50, inverted window); `NotFound`/`Ambiguous`
  = domain answers, refine and retry; `UNAVAILABLE`/`RESOURCE_EXHAUSTED` =
  upstream trouble or rate limit, back off; `DEADLINE_EXCEEDED` = narrowed
  filters, shorter window. Health stays green on upstream outage.

## Canary, smoke, rollback

1. Deploy the new immutable image (`BEACON_MCP_IMAGE=<sha/digest>`) to one
   instance; keep the previous immutable image tag recorded.
2. Limited read-only smoke only: `beacon_capabilities`, one `beacon_search`,
   one `beacon_node_status`, one `resources/read` doc — expect tool success
   or well-formed tool errors, never bodies printed; commit no smoke scripts.
3. Watch access logs (method/tool/status/latency) and upstream error rate;
   health/readiness must stay green even if Beacon errors.
4. Roll back with the previous immutable image if smoke or canary fails;
   no migration of stored state exists (there is none).
5. Release only after maintainer review; keep the PR Draft until all gates
   pass; never auto-merge; never release from a partial stack.

## Verification (PR15 gates)

`fmt --check`, `clippy --locked -D warnings`, `cargo test --workspace
--locked` (119/119 evals on a strict production-shaped mock, 12/12
conformance, 53/53 operation coverage via public-wire `beacon_explore.execute`
with filters/negatives, boundary/subs/skills/apps/completion/MRTR suites;
model A/B harness green with the provider gate BLOCKED), `cargo build
--workspace --release --locked`, `tests/container/run.sh`, discovery
assertion (14 tools fixed order, modern + legacy), old-55 rejection,
skills/apps fallback — see `tests/release_gates.rs`. Corrected contracts are
documented truth, not silent gaps (`14-evals-gates.md` §6–§7).
