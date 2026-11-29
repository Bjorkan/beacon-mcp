# AI-first 01 — SDK / protocol / extension capability matrix

Refs #121, epic #120. Pinned SDK: `rmcp = "=3.10.0"` (`rust/Cargo.toml:14`).
MCP spec reference: `2026-07-28` (verify negotiated revisions before integration work).

## 1. Protocol revisions

| Revision | SDK (`KNOWN_VERSIONS`, oldest first) | Gateway | Evidence |
|----------|--------------------------------------|---------|----------|
| `2024-10-07` | **not** in SDK list | honest SDK fallback, never a spoofed handshake (R08) | `rust/tests/protocol_parity.rs` asserts fallback |
| `2024-11-05` | known | supported | SDK `model.rs:204-210`, parity tests |
| `2025-03-26` | known | supported | SDK + parity tests |
| `2025-06-18` | known | supported | SDK + parity tests |
| `2025-11-25` | known (`LATEST_WITH_INITIALIZE`) | supported; unknown versions fall back here | `protocol_parity.rs` asserts `1999-01-01` → `2025-11-25` |
| `2026-07-28` | known (`LATEST`, `NO_INITIALIZE`, SEP-2567 per-request `_meta`, no `initialize`) | wire-verified via `server/discover`, `tools/list`, `tools/call`; SSE streams | `server.rs`, `http.rs` tests |

Gateway advertises: tools + resources (+subscribe flag iff live) + prompts.
No `Instructions`, icons, `_meta` discovery extras. Legacy
`resources/subscribe` capability is explicitly nulled (`server.rs:228-230`)
because only modern `subscriptions/listen` is supported.

## 2. Extensions and host features

| Capability | Status | Notes |
|------------|--------|-------|
| Instructions | **absent** | no field in `server.rs`; planned PR 08 |
| Cache hints / versioned discovery | **absent** | planned PR 08; no server-side cache today |
| Resource links / embedded content | **absent** (plain text + structured content only) | planned PR 09 |
| Prompts (3) | **wire-verified** | `prompts.rs`, `resources/prompts` tests |
| Skills extension (SEP-2640 beta, `io.modelcontextprotocol/skills`) | **wire-verified** (skills/list, skills/get, resources/read; NO directory read) | rmcp 3.10.0 `enable_skills()`; see `10-agent-skills.md`; tool-only fallback tested |
| MCP Apps | **wire-verified** (5 embedded ui:// views, `text/html;profile=mcp-app`, `io.modelcontextprotocol/ui`; R10 host-driven, no fixtures; tool-only fallback tested) | rmcp 3.10.0 generic extensions; see `12-mcp-apps.md` + `25-r10-real-mcp-apps.md`; proprietary-host behavior unverified |
| Completion (`completion/complete`) | **wire-verified** (prompt + template args only, ≤10, honest hasMore) | rmcp 3.10.0 `CompleteResult`; see `11-completion-mrtr.md`; tool args never completed |
| MRTR / elicitation (`input_required`) | **wire-verified** (prompts only, 2026-07-28+ + form elicitation; legacy fallback) | stateless retry with revalidation; see `11-completion-mrtr.md` |
| Sampling, Roots | **absent** | never advertised |
| Tasks, Events (incl. webhooks/replay) | **absent by policy** | `docs/mcp-events-migration.md` non-implementation; do not advertise |
| Progress notifications | **absent** (bounded fan-out exists internally in composites, no wire progress) | planned PR 05/07 |
| Cancellation | **supported** (HTTP timeout, retry sleeps, streaming; no background continuation) | `client.rs`, `http.rs` tests |
| Subscriptions (`subscriptions/listen`) | **wire-verified** (modern only) | `subscriptions.rs`, `live_subscriptions.rs`; ticket + 404 fallback, debounce, 20-URI filter, traffic opt-in |

Rule: SDK Implements ≠ Host Supports. The matrix above is gateway wire support.
Host (client) support stays **unknown** until tested against named clients;
PR 14 must verify fallbacks (tool-only clients complete all tasks).

## 3. SDK upgrade decision

Stay on `rmcp =3.10.0`. Rationale: pinned toolchain/CI green, `KNOWN_VERSIONS`
covers all required revisions, no missing fix requires an upgrade for the
baseline. Re-evaluate only if a later PR needs an SDK-implemented extension
(Skills/Apps/MRTR) that 3.10.0 lacks; any upgrade is a reviewed contract change
with full gate re-run.
