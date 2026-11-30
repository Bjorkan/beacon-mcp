# OAuth Phase 3 — cross-service verification

## Objective

Phase 1 introduced OAuth and the isolated broker; Phase 2 (#183) introduced
revocation-aware SSE leases. Their test suites previously exercised a real
provider and a real gateway separately, with simulated peers. Phase 3 joins
those components into a required release quality check. Scope is deliberately
verification, not new personal account tools: Atlas, alerts, writes and new
scopes remain out of scope under the repository's existing allowlist policy.

## Offline architecture

The existing broker integration tests run the real oidc-provider and persistent
encrypted libSQL database. A separate process runs the built Rust release
binary with its normal OAuth configuration. A test-only HTTPS loopback proxy
forwards exactly the introspection endpoint to the broker; the other allowed
public fixture endpoint returns a known node and rejects credentials. The
test CA and leaf are freshly generated, trusted only on the isolated Linux CI
runner and removed after the test. No production TLS bypass or credential is
used. No external network service is required after dependencies are installed.

## Acceptance checks

- DCR and signed CIMD authorization-code/PKCE, consent, refresh and revocation
  using the real provider.
- Missing, invented, native Beacon and OAuth refresh tokens cannot invoke
  public tools in OAuth mode; real access tokens can.
- Real protected-resource metadata and TLS-backed introspection readiness.
- Public data reads do not receive bearer credentials or browser cookies.
  Rejected requests do not reach the public data endpoint.
- Broker outage fails closed (readiness and protected calls return 503).
  Persistent grant survives broker restart and the same gateway accepts it.
- Refreshed access token is usable and revoked access/refresh tokens fail.
- Signed CIMD case opens a real authenticated POST SSE subscription, revokes
  the grant and requires clean EOF with the production 30-second recheck
  interval. Existing Phase 2 tests still cover actual notification delivery.
- Quality job fails if this integration command fails; publish already
  depends on quality, broker and hardened-container jobs.

## Execution

On an isolated disposable Linux runner with the release binary built using
the pinned Rust toolchain, Node, OpenSSL and sudo available:

```sh
cargo +1.99.1 build --workspace --release --locked
sh tests/oauth/run.sh
```

The script temporarily modifies the runner's trusted CA store. Do not run
it on a production host. It starts only loopback services and uses ephemeral
fixture credentials and databases. Normal `npm test` still runs the original
broker-only suite without requiring a gateway binary or a test CA.

## Limits and rollout

No production implementation, persistent schema, new dependency or public
tool changes in this phase. The proxy simulates the TLS/introspection route;
it does not replace testing the actual reverse proxy, real Beacon local/portal
accounts, upstream WebSocket delivery or ChatGPT reconnect support. Those
remain operator acceptance checks before enabling authenticated subscriptions.
No production deployment or real account access is authorized by this test.

Rollback: revert the test-only PR if necessary; existing OAuth configuration
and data remain compatible.
