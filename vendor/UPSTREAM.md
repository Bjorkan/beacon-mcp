# Vendored Beacon OpenAPI contract

- Repository: `https://github.com/MeshCore-Beacon/beacon-server`
- Commit: `d4d5d3b327f399ef2fc76b318d249c697ea8168f`
- Source: `docs/swagger.yaml`
- Documentation repository: `https://github.com/MeshCore-Beacon/beacon-docs`
- Documentation commit: `6660c56b2dbae965836556dbbf0f6c9fb1b06640`
- Documentation source: `docs/api-contract.md`
- Synchronized: 2026-12-16
- Source contract version: `2.3.5` (from pinned upstream release)
- Note: latest published release v2.3.5 (2026-12-16T00:15:45Z), annotated tag `36f6374e3a6667cb5ef53490d24abb2831f53948` resolves to the commit above. Historical notes below retained.
- Re-verified 2026-11-29 (PR14): GitHub `releases/latest` still `v2.3.0`, published `2026-11-28T16:04:31Z`, tag `7370576c1442ac880fbe7e45f6aaa9d5e7b56403` → commit `4c391b849ade3e35884315126d61a468d51b24a6`. No new release, no adoption. Vendored `vendor/beacon-openapi.yaml` (92 paths incl. admin) vs gateway allowlist: 53 public GET `Operation`s + internal `ws-ticket` only; admin/write excluded by `Operation` enum. Gateway `REGISTRY` = 53 entries. No silent overwrite.

To update, identify the latest published Beacon release, review its server and
documentation contracts, then pin the release's full commit and run:

```sh
python3 scripts/sync-openapi.py <full-beacon-server-commit>
cargo test --workspace --locked
```

The synchronization command refuses branches and moving tags; it requires a
full 40-character commit SHA. Review the upstream handlers and update the
checked-in Rust tool discovery contract deliberately if the API changes.

## Handler/DTO comparison (2026-11-29, PR14, read-only, no adoption)
- Vendor `paths` GET count: 70 total; non-admin 61. Excluded by gateway design (AGENTS §arch): `auth/*` (portal login, not public data), `me/*` (personal accounts/alerts/atlas/sessions/telemetry-requests, auth-required). Remainder maps 1:1 to the 53-entry `Operation` allowlist + internal `ws-ticket` (`client.rs` `Operation` enum only; no caller-controlled host/path).
- DTO spot-check: `NodePolling {polled bool, poller nullable obj name/observerId, standbys[], latestReadingAt ms}`, `NodeTelemetry {interval, points[{t,batteryMv,temperatureC,uptimeSeconds,readings}], untrustedReadings}`, `PacketPage`, `StatsOverview`, observer companions, `/info` null-minimums quirk — all served production-shaped by strict mocks (`eval_mock.rs`, `remediation_r14.rs` D3 audit pins field names vs vendor).
- Verdict: pin stays `v2.3.0` (`4c391b84…`, tag `7370576c…`, docs `6660c56b…`); no handler/DTO delta adopted.

## Re-verified 2026-11-29 (R18, read-only, no adoption)
Latest published release is now `v2.3.2` (published 2026-11-29T18:54:31Z), tag `b553729a` → commit `b9ac6d69` (per tag object). Pin stays `v2.3.0` (`4c391b84…`, tag `7370576c…`, docs `6660c56b…`); +21 commits ahead touch handlers/brokers/nodes/me_requests, node_telemetry, migrations 090–094 (polling claim limits, packet brokers). No handler/DTO adoption; no vendored overwrite. Gateway 53-op allowlist, 14 tools, 10 skills unchanged.

## 2026-11-30 — Adopt v2.3.4

Compared v2.3.0 to v2.3.4 (32 commits) using immutable released Swagger JSON and handlers. Exactly one new GET `/brokers/sources`; no removed operations or changed existing GET query schemas. 71 total GETs, 54 public reads plus internal ws-ticket; authenticated/admin operations excluded as before. Source broker list is an unpaged array of `{name}` records, local limit only. Node DTO adds isForeignPoller/isLocalPoller; polling foreign array is distinct from assigned poller/standbys; telemetry foreign is none/some/all, not a trust indicator. Claims add signed/foreign/pollHost/pollIntervalMinutes, slots max defaults to 8, ceiling 32. Poller targets include latestReadingRssi and latestReadingSigned, and claimless local pollers can have targets. Packet detail adds brokers; observer broker history covers 30 days. Sensors are channel-specific averages, optional per bucket, no backfill; IAQ accuracy is lowest in bucket. REST polled still means any stored reading ever; 36-hour threshold only applies to alerts. See docs/beacon-2.3.4-sync.md. No account/alert/Atlas/write adoption.

## 2026-12-16 — Adopt v2.3.5

Three new public GETs: node reach, area carriers and route crossings. Existing GET parameters unchanged. Advanced statistics routes require separate authorization and remain excluded. See docs/beacon-2.3.5-sync.md.
