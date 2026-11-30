# OAuth production release and activation runbook

## Release boundary

Use the unified PR #188, which incorporates #185, #186 and #187. Do not merge
partial feature branches. This runbook is a checklist, not evidence that
deployment or live account acceptance has already occurred.

Prerequisites:
- The exact release head targets current main and passes formatting, all
  targets, Clippy, workspace tests, release build, real broker/gateway TLS
  tests, hardened gateway and broker image checks, npm audit and CodeQL.
  Investigate any failure, skipped required gate or new security alert.
- Verify the pinned upstream Beacon v2.3.4 contract at
  d67ab0c7a9d9b8e7c41375a41cc0a4fd0cbc23af. Repeat this review if the pin changes.
- Maintainer reviews and merges the complete release; no automatic merge.
- The post-merge CI publication job must finish successfully for **both**
  linux/amd64 images. Do not deploy a PR build or the mutable edge tag.

## 1. Prepare immutable images and private configuration

Use the actual post-merge SHA or verified digests for both images:
```dotenv
BEACON_MCP_IMAGE=ghcr.io/bjorkan/beacon-mcp:sha-<full-merged-sha>
BEACON_MCP_BROKER_IMAGE=ghcr.io/bjorkan/beacon-mcp-broker:sha-<full-merged-sha>
BEACON_BASE_URL=https://beacon.example.org
BROKER_BEACON_ORIGIN=https://beacon.example.org
MCP_PUBLIC_URL=https://mcp.example.org
MCP_OAUTH_ISSUER=https://beacon.example.org/mcp-auth
MCP_OAUTH_INTROSPECTION_URL=https://beacon.example.org/mcp-auth/token/introspection
MCP_OAUTH_CLIENT_ID=beacon-mcp
MCP_AUTH_ALLOW_ALL_USERS=false
MCP_AUTH_ALLOWED_USERS=<designated-test-account-uuid>
BROKER_DCR_MODE=disabled
BROKER_ALLOWED_CALLBACKS=<exact-client-callback>
BROKER_CIMD_URLS=<exact-trusted-client-metadata-url>
BROKER_CIMD_JWKS_URLS=<exact-trusted-client-jwks-url-if-required>
MCP_OAUTH_PERSONAL_ENABLED=false
MCP_OAUTH_PERSONAL_WRITE_ENABLED=false
MCP_OAUTH_SUBSCRIPTIONS_ENABLED=false
```

All example hosts and bracketed values must be replaced with actual operator
configuration. Use the existing issuer/resource identity and existing storage
key for an existing database; changing either fails closed. Use a designated
test account and isolated acceptance environment before changing the production
allowlist. Confirm exact registration URLs with the actual client; CIMD is
preferred, but client compatibility is not presumed. Do not enable unrestricted
registration to bypass a failed client connection.

Inject the same high-entropy URL-safe MCP OAuth client secret into both
containers, and the separate 32-byte base64url storage key into the broker.
Use private secret injection or mounted read-only files per the
[broker guide](../broker/README.md). The base Compose files do not mount
secret files automatically. Keep environment files out of version control and
restrict their permissions. Do not print resolved Compose configuration,
secrets, OAuth responses, cookies or account payloads into logs.

For a new broker only, create its local private data directory (UID/GID 1000,
mode 0700) as documented in the broker guide. For an existing broker, stop it
and take a consistent backup of the entire data directory, including journal
files. Protect the backup and storage key separately. Record the previous
immutable image pair and configuration securely. Never share the directory
between replicas or rotate the storage key by overwriting its value.

## 2. Deploy with personal access disabled

In a protected operator shell with the prepared environment, using the checked
out Compose files from the merged release:

```sh
docker compose -f compose.yaml -f compose.oauth.yaml pull
docker compose -f compose.yaml -f compose.oauth.yaml up -d
docker compose -f compose.yaml -f compose.oauth.yaml ps
```

Retain existing production routing and restrict direct listener access. The
broker is same-origin with Beacon, on /mcp-auth/* plus the path-specific RFC
8414 discovery URL. Preserve Host, path and Authorization in the reverse proxy.
Disable credential, query and body logging; rate-limit OAuth and delegated
routes. Restrict readiness and, where possible, the delegated route to the
gateway. See the broker guide for the routing example. Do not disable TLS
verification or use broad forwarding-header trust.

Check from the operator host (replace hosts with the configured origins):
```sh
curl -fsS http://127.0.0.1:3000/healthz
curl -fsS -H 'Host: mcp.example.org' http://127.0.0.1:3000/readyz
curl -fsS -H 'Host: beacon.example.org' http://127.0.0.1:3001/mcp-auth/readyz
curl -fsS https://mcp.example.org/.well-known/oauth-protected-resource
curl -fsS https://beacon.example.org/.well-known/oauth-authorization-server/mcp-auth
```

Check exact issuer, resource and advertised scopes. An anonymous MCP request
must receive a 401 challenge in OAuth mode. Authorized baseline access exposes
14 tools; native Beacon and refresh tokens are not accepted as access tokens.
A public deployment without the OAuth overlay still exposes 14 tools without
authentication. Verify absence of credentials in public upstream requests and
logs. Readiness alone does not demonstrate user login.

## 3. Read-only acceptance

Set MCP_OAUTH_PERSONAL_ENABLED=true and keep MCP_OAUTH_PERSONAL_WRITE_ENABLED=false
on both components. Recreate both services with the same Compose command.
Connect a designated account in the actual client and explicitly consent.
Use a fresh authorization rather than expecting an old token to gain scopes.

- Verify actual Beacon local and portal login, where supported by the deployment.
- Verify the correct account, Atlas pins/revision and Alerts rules/channel
  settings against the Beacon interface. A grant with both read scopes exposes
  16 tools. Read-only grants cannot call any of the four mutation tools.
- Verify another test account cannot see the first account's data.
- Verify token refresh, broker restart, dedicated Beacon session revocation and
  disabled feature behavior; old tokens must not acquire new permissions.
- Keep writes disabled if any client cannot request or retain the required
  scopes or if any of the above checks fail.

## 4. Write acceptance — isolated account and test data only

After read-only acceptance, enable MCP_OAUTH_PERSONAL_WRITE_ENABLED=true on
both components **in the isolated acceptance environment**. Reconnect and
consent to both read and both write scopes. A combined grant exposes 20 tools.
Use disposable pins/rules only. Record the initial state securely; do not copy
private account payloads into a PR or test report.

| Check | Expected outcome |
| --- | --- |
| Atlas add/rename | Read-back shows correct pin and incremented revision; unrelated pins preserved |
| Stale baseRevision | CONFLICT; no change |
| Omitted pin without matching removePins | ATLAS_REMOVAL_MISMATCH; no change |
| Explicit removal | Only intended pin removed; associated alert cascade disclosed and verified |
| Rule create/update/disable/delete | Read-back matches intended rule, unrelated rules preserved |
| Channel switches | Only explicitly requested switches change; restore original values |
| Read-only or wrong-scope token | No mutation |
| Broker outage / lost response | Fail closed or unknown outcome; read state before any further mutation |
| Grant/session revoked | Further account access denied; existing accepted writes not reversed |
| Restart and refresh | Same authorized account and scopes; no cross-account data |

Check the actual ChatGPT client receives usable structured or text JSON data
and prompts for explicit user confirmation before mutations. The confirm input
and removal precondition are safeguards, not independently authenticated human
approval. Do not use a production user's account to test destructive operations.
If push is unavailable, verify the switch/read-back semantics rather than
claiming actual notification delivery. Device registration is out of scope.

Only after these tests pass, obtain operator acceptance and apply the intended
production allowlist/registration policy and feature flags. Monitor 401/403/429/
503 rates, broker readiness, storage capacity and user-reported scope failures
without logging private data. Preserve the previous immutable image pair.

## 5. Rollback and incident response

Disable writes on both components first and recreate services; verify write
tools disappear and direct calls fail. Disable personal reads as well if
needed. For suspected credential compromise, take MCP ingress offline and revoke
the affected dedicated Beacon sessions. Follow the broker maintenance guide.
If reverting code, restore the previous matching immutable image pair and
configuration only after verifying database compatibility. Do not restore an
old token snapshot to roll back authorization; the offline invalidation
procedure in the broker guide is required after backup restoration. No account
schema migration is introduced by this personal feature.

Disabling access or reverting an image does not undo a write already accepted
by Beacon. Re-read state and perform separately authorized corrective actions
if required. Preserve evidence without recording credentials or private data.

## Acceptance record (complete before production activation)

Record release SHA, both image digests, upstream version, CI and CodeQL links,
test environment and client version, pass/fail for sections 2–4, observed
limitations, rollback validation and operator approval. Do not mark live
acceptance passed from offline test results alone.
