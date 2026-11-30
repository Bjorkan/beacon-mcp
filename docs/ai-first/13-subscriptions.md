# AI-first 13 — Ephemeral live subscriptions, audited coverage

Refs #133, epic #120. Base: `ai-first/12-apps` @ `76b4de0`.
Status: additive; 14-tool catalog unchanged; no new tools or schemas.

Upstream re-verified 2026-11-29: latest published release still `v2.3.0`
(tag `7370576c…` → `4c391b84…`, docs `6660c56b…`); no delta adopted.
Vendored contract untouched. Upstream WS audit below is against the pinned
commit `4c391b84` (cloned to `/tmp/beacon-server` during implementation,
read-only).

## Upstream audit (pinned commit)

Event catalogue is exhaustive at the pin — `internal/hub/hub.go`
`EventType` has exactly four values, and only three ingest call sites
broadcast:

| Upstream event | Broadcast site | Payload carried | Covers |
|---|---|---|---|
| `nodeUpdate` | `internal/ingest/side_effects.go` advert ingest | NodeID, PublicKey, Name, NodeType(Name), IATA, IsObserver, IsPoller, IATAs+lastHeard, DefaultScope, Radio, Lat/Lng, PossiblyForeign | `nodes/{id}` + `nodes/{id}/status` |
| `observerStatus` | `internal/ingest/status.go` status ingest | ObserverID, DisplayName, ObserverType, IATA, Online, Radio, Scopes, BatteryMV, UptimeSeconds, LastStatusAt | `observers/{id}` + `observers/{id}/status` |
| `packetObservation` | `internal/ingest/ingest.go` packet ingest | packetHash + routing meta | `packets/{hash}` (traffic opt-in) |
| `channelMessage` | `internal/ingest/side_effects.go` GrpTxt store | channelID + hash | `channels/{id}` (traffic opt-in) |

No WS event exists for polling assignment, node telemetry history,
observer polling claims, traces, IATA/region aggregates, or server
capabilities. `nodes/{id}/polling`, `nodes/{id}/telemetry`, and
`nodes/{id}/neighbors` therefore have **no live support**: readable via
`resources/read`, rejected as subscriptions (previously they were accepted
but never notified — silently subscribable; now honestly rejected).

## Changes

- `subscriptions.rs::received`: `nodeUpdate` fans out to `nodes/{id}` +
  `nodes/{id}/status`; `observerStatus` to `observers/{id}` +
  `observers/{id}/status`; traffic events unchanged. URI-only bus, no
  payload retention. `emit_uri` canonicalizes sub-resources as
  `beacon://{base}/{id}/{sub}` (fixes naive `base/sub`-first rebuild).
- `server.rs::accepted_subscription_filter`: accepts only nodes,
  nodes/status, observers, observers/status (+ packets/channels iff traffic
  enabled), max 20 URIs. Everything else is readable but unsubscribable.
- `listen` matching unchanged (exact canonical keys, verbatim requested URI
  in notify); extra fan-out URIs never leak to non-subscribed streams.
- Bridge unchanged: fresh ticket per connection, legacy-404 ticketless,
  hello/subscribed gating, 128 KiB cap, 30 s keepalive, 1 s→30 s backoff
  with missed-update warning, debounce dedup, permit bounds.

## Coverage matrix (wire-verified)

| Resource | Live | Source event |
|---|---|---|
| `nodes/{id}`, `nodes/{id}/status` | yes | `nodeUpdate` |
| `observers/{id}`, `observers/{id}/status` | yes | `observerStatus` |
| `packets/{hash}`, `channels/{id}` | opt-in | `packetObservation`, `channelMessage` |
| `nodes/{id}/polling`, `nodes/{id}/telemetry`, `nodes/{id}/neighbors` | no (read-only) | — |
| `traces`, `iatas`, `regions`, `server/capabilities`, `docs/*`, `ui://*` | no (read-only) | — |

Missed updates possible on reconnect/lag (warned, no replay); listeners
stay on their replica (no cross-replica delivery); disconnect/shutdown
frees permits and listeners; debounce coalesces bursts (500 ms default).

## Tests

- Existing `live_subscriptions.rs` (8) updated for fan-out expectations
  (reviewed change: exact sequences now include `/status` siblings);
  `live_packet_channels.rs` + `subscriptions.rs` units pass.
- New `subscription_mapping.rs` (5): fixture-shaped `nodeUpdate` /
  `observerStatus` fan-out, malformed/unknown events emit nothing, payload
  bytes never reach the bus, unsupported kinds rejected as subscriptions
  yet docs readable, traffic gating unchanged.

## OAuth mode (Phase 2)

Public mode behavior is unchanged. OAuth POST subscriptions are disabled by
default and require explicit opt-in. The existing public URI-only bridge is
reused; the HTTP response is bound to the authenticated subject, token expiry,
a hard lifetime and periodic fail-closed introspection. See
[authentication Phase 2](../authentication-phase-2.md) for limits and rollout.
