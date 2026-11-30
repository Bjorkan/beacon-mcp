# OAuth delegated Atlas and Alerts

## Goal and scope

Users must be able to work with their own Atlas and Alerts through their
Beacon-backed OAuth authorization. Phase 1 and 2 provide identity and live
stream foundations. The unified release candidate (#188) incorporates the read, write and
cross-service verification milestones. The two personal reads are:

Pinned Beacon v2.3.4 at d67ab0c7a9d9b8e7c41375a41cc0a4fd0cbc23af:
`internal/api/handlers/me_atlas.go`, `me_alerts.go`, `internal/api/atlas.go`
and `alerts.go` reviewed at that commit. The user is derived from the native
session by upstream middleware, never a request parameter.

| MCP tool | Required extra scope | Fixed upstream method/path |
| --- | --- | --- |
| beacon_atlas | beacon:atlas:read | GET /api/v1/me/atlas |
| beacon_alerts | beacon:alerts:read | GET /api/v1/me/alerts |

Both require baseline beacon:read. Default public catalog remains 14 tools;
personal tools are listed only for the authenticated request's relevant
scope. No arguments accepted. No user ID, account selection, generic endpoint
or upstream credentials in MCP input or output. The broker rechecks the
access token, grant, client, audience, scopes and isolated native account
session before a read; rechecks authorization before returning the result.
Native session tokens remain in the broker's durable vault. No retries.

## Enable

Set MCP_OAUTH_PERSONAL_ENABLED=true on both components of the trusted Beacon
broker overlay. The gateway requires the broker issuer path /mcp-auth and
derives the exact /delegated endpoint from that issuer. Reconnect and
explicitly consent to the additional scopes. Older public-only tokens remain
valid for public tools and cannot read personal data. No database migration is needed for these personal tools; the broker adds a
locked rate-limiting dependency. Do not expose the broker's internal route without
its existing TLS proxy, rate limits and authorization header redaction.

## Personal writes

Write scopes are separate (beacon:atlas:write and beacon:alerts:write),
explicitly consented, and disabled by default. Enable them only after the
[production acceptance checks](authentication-production.md) pass. Upstream PUT /me/atlas replaces the complete document with
baseRevision, range and pins; preserve unrelated pins and settings, surface
409 atlas_conflict, never auto-retry a stale revision. Alerts supports
PUT /me/alerts/rules (upsert by target and kind), DELETE /me/alerts/rules/{id}
and PUT /me/alerts/channels. Validate target keys, thresholds, rule UUID and
channel switches; do not silently enable notifications or remove rules.
Do not implement device registration, user administration, or arbitrary
API forwarding. Mutations need explicit user intent, destructive annotations,
and a separate write authorization and test gate.

## Verification

Broker tests exercise real DCR and signed CIMD issued scoped tokens with the durable vault,
reject wrong scopes, refresh/native tokens, missing gateway credentials,
user-ID injection, arbitrary operations and revocation. Gateway wire tests verify discovery and invocation scope isolation on the actual MCP router with a simulated broker. Live Beacon and ChatGPT
scope negotiation and interoperability require controlled deployment validation.

## Write activation and safeguards

Enable MCP_OAUTH_PERSONAL_WRITE_ENABLED=true on both components only after
personal reads are enabled. Consent requires corresponding read and write scopes.
Four new tools map to the fixed operations above. Atlas is a complete replacement
with baseRevision; preserve unrelated pins and settings. Unpinning may remove
associated alerts. The client must show the intended changes and ask for confirmation;
confirm=true is an explicit input guard, not proof of human approval. Upstream
is authoritative for availability, thresholds, revision and target ownership.
The broker validates and dispatches once; no retries. A timeout/revocation after
dispatch can mean a write already took effect; read current state before any
further change. A successful response acknowledges upstream status, not a local
cached copy. No device management or arbitrary forwarding.

The cascade on unpin is confirmed in upstream `db/user_atlas.go`: the same
transaction calls `DeleteUnpinnedAlertRules`. The Atlas write scope consent
explicitly discloses this consequence. Before replacing Atlas, review removed
pins and their associated rules with the user; never describe unpinning as an
unrelated or reversible display-only edit.

The delegated endpoint is rate-limited independently (240 attempts/minute,
including invalid credentials, and eight concurrent account operations).
The single fixed bucket is intentional for the single-replica broker behind
a trusted proxy. It cannot be bypassed with forwarded IP headers. The gateway
has its separate per-user request quota. Restart resets in-memory limits.

Atlas replacement has an additional broker-enforced precondition: `removePins`
contains the exact intentional removals as `node:<publicKey>` or
`observer:<observerPublicKey>`. It defaults to empty. The broker reads the
current Atlas and rejects a stale revision (409) or mismatched removals (412)
without dispatching a PUT. The upstream revision check still protects against
concurrent changes after preflight. Exclude read-only IDs from the replacement
payload. This guard does not independently prove human confirmation.
