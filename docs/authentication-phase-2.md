# OAuth Phase 2 — authenticated live subscriptions

## Scope

Phase 1 (#179) merged opt-in account authentication. It deliberately disabled
live subscriptions in OAuth mode. Phase 2 restores only modern POST
`subscriptions/listen` for the same public resource URI coverage as before.
No new tools, broker storage schema, OAuth scope, user account reads, Atlas,
alerts, upstream writes or Events. The pinned upstream Beacon v2.3.4 release
and immutable commit `d67ab0c7a9d9b8e7c41375a41cc0a4fd0cbc23af` are unchanged;
no upstream integration changes are needed because the same public bridge is
reused.

## Opt in

Set `MCP_OAUTH_SUBSCRIPTIONS_ENABLED=true` and
`BEACON_SUBSCRIPTIONS_ENABLED=true` with the existing Phase 1 configuration.
Default false preserves Phase 1. Public deployments remain unchanged.
Modern MCP POST SSE requires a valid bearer token; standalone GET remains 405.
Configure the TLS proxy not to buffer SSE or log credentials. Keep broker and
gateway private behind the proxy as before.

## Authorization lifecycle

- Initial request uses Phase 1 issuer, sole audience, token type, expiration,
  scope, UUID and allowlist validation. Authorization header is stripped before
  rmcp or the upstream public bridge sees the request.
- An authenticated SSE response retains its own bearer token only in ephemeral
  request memory. It is not logged, persisted, forwarded to Beacon, or placed
  in SDK request context. No detached renewal task.
- At most 16 authenticated SSE responses per replica, at most two per subject,
  in addition to the existing public bridge limit. Excess responses return 429.
- Recheck against the configured introspection endpoint every 30 seconds
  measured from the start of the preceding authorization check; close
  on inactive token, changed subject, scope/issuer/audience/type/allowlist failure,
  rate/concurrency exhaustion, timeout or broker outage. Renewal uses the same
  bounded request budget, no retries. No output while renewal is pending.
- No stream extends past its initially authorized token expiry or five minutes
  from the initial authorization check, whichever is earlier. SDK response
  preparation does not extend the deadline. A shorter expiry on renewal
  shortens the deadline. Client reconnects with a valid token; no replay.
- Revocation is bounded, not instant: an already authorized stream can receive
  updates until the next check (up to 30 seconds, plus transport scheduling and
  previously buffered bytes). Introspection may take up to five seconds, during
  which no new stream data is forwarded. Backpressure cannot skip the check on
  subsequent body polling. The SSE response sets `X-Accel-Buffering: no`;
  proxy buffering must still remain disabled. A transport stalled by a slow
  reader may retain its bounded stream slot until body polling resumes or
  the transport disconnects; no new body chunks are yielded without checking
  the deadline and authorization renewal. Configure proxy write timeouts.
- A closed SSE response is EOF, not a new HTTP 401 after headers were sent.
  Disconnect releases its quota and the underlying subscription listener.

## Verification gate

Offline tests target the actual MCP router with a simulated introspection server:
valid listen/notification, revocation, broker outage, changed authorized subject,
scope removal, token expiry, audience change, wire-level quota rejection,
ordinary JSON calls at quota, disconnect cleanup and reconnection. Direct
lease tests cover idle expiry, already-expired tokens and response-preparation
delays. Phase 1 tests cover public metadata and disabled subscriptions even
when a live bridge is supplied.
Run the full Rust formatting, check, Clippy, workspace tests, hardened container,
broker tests and dependency gates. Keep draft until all required checks pass.
This phase is not live-tested against real Beacon or ChatGPT; operator validation
of real TLS and client reconnect behavior remains separate.

## Rollback

Set `MCP_OAUTH_SUBSCRIPTIONS_ENABLED=false` and restart the gateway to restore
Phase 1 behavior. Keep the existing broker database and keys; no migration is
needed. For image rollback use the matching immutable Phase 1 image pair.

## Broker dependency compatibility

After merging the current main dependency updates, the broker's existing
CIMD startup tests exposed an incompatible draft acknowledgement. The pinned
`oidc-provider@9.15.1` implements CIMD draft-03 (upstream commit
`f8246a13448240e277545ef7a30f57ccc63f3630`). Acknowledge that exact draft,
retain exact URL allowlists, reject root/issuer client identifiers, display
the metadata hostname, and verify that an advertised private_key_jwt cannot
be downgraded to none. Shared-secret CIMD metadata must fail without redirect.
The broker dependency versions remain those already adopted on main.
