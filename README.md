# Beacon MCP Server

Explore the public MeshCore network from your AI assistant.

**Beacon MCP Server** is an unofficial, community-built MCP server that connects
an MCP-compatible assistant to a MeshCore Beacon. It is not affiliated with or
endorsed by the MeshCore or Beacon projects.

Ask about nodes, observers, packets, routes, traces, channels, and network
activity in plain language—the assistant takes care of finding the right data.

Public network access is read-only. It cannot change the network, access Beacon
admin features, or send messages. With explicit operator opt-in and your own
Beacon-backed OAuth consent, the connection can also read and manage your personal
Atlas and Alerts. These account operations are separate from the public tools.

## Things you can ask

- “Which observers are online in my region?”
- “Find nodes with this name or public-key prefix.”
- “Show recent public channel messages for this location.”
- “How did network activity change between these two times?”
- “Which routes connect these locations?”
- “Which nodes sent the most direct adverts in my region?”
- “Compare the packets heard by these two observers.”
- “Show the details for this packet or trace.”
- “Show hourly originated packet activity for this node over the last 48 hours.”
- “Show observations originating from this node, then continue with the next cursor.”
- “Show a repeater's battery and temperature history and which observer polls it.”
- “Which nodes have excessive clock drift, and which radio presets are used?”
- “Compare received signal distributions, path statistics and active talkers.”

Available results depend on the public data provided by the connected Beacon.

## Connect

You need the MCP address from the person or community running the service. A
regular deployment uses the root of its own subdomain, with no additional path:

```text
https://mcp.example.org
```

Add that address as a remote MCP server in an MCP client that supports
Streamable HTTP. Once connected, enable the Beacon tools and start asking
questions—there is no separate Beacon MCP Server interface to learn.

The service speaks the current MCP protocol revision and still accepts older
clients: supported legacy revisions begin at `2024-11-05`. Requests for
`2024-10-07` negotiate a supported revision rather than claiming unsupported compatibility.

If you run into a connection error, check that you are using the dedicated
subdomain without an extra path and that your client supports MCP over
Streamable HTTP. Access rules, if any, are set by the service operator. Optional OAuth protection
is described in [authentication](docs/authentication.md); it is off by default
and requires an external authorization server.

## What to expect

- **Safe exploration:** public operations are read-only and limited to Beacon's
  public API. Optional personal account operations require OAuth scopes; changes
  require separate write opt-in and consent.
- **Useful boundaries:** searches are kept to manageable result sizes; add a
  place, time range, node, or channel when you need something more specific.
- **Fresh answers:** information comes from the connected Beacon when you ask,
  so availability and coverage follow that Beacon.
- **No history stored here:** the gateway has no database, cache, accounts, or
  sessions, and it does not log message or packet bodies.

Want to run the service, contribute, or understand the implementation? See
[AGENTS.md](AGENTS.md) for setup, deployment, architecture, security, and test
details.

The gateway exposes **14 public read-only MCP tools** (`beacon_capabilities`,
`beacon_search`, `beacon_node_status`, `beacon_observer_status`,
`beacon_network_status`, `beacon_polling`, `beacon_history`,
`beacon_analyze_network`, `beacon_analyze_link`, `beacon_routes`,
`beacon_compare`, `beacon_packets`, `beacon_messages`, `beacon_explore`)
covering the Beacon Server **2.3.4** tagged public REST GET API (54 public
operations, all still reachable), including node activity, polling
assignments, poller claims, and node telemetry,
node-originated observations, neighbors, observer telemetry and adverts,
broker status, regional metadata, route evidence and additional statistics.
This is gateway release **3.1.0**, pinned to Beacon Server **2.3.4**. Sensor telemetry supports channel-specific selection via `beacon_history` (e.g. `metric: "sensor.humidityPct"`, `sensorChannel: 2`). Polling distinguishes assigned, foreign and claimless local observers; MQTT source names are available via `beacon_explore` operation `broker.sources`. See [2.3.4 sync](docs/beacon-2.3.4-sync.md).
The previous 55 tool names were removed in this major version — see
[migration notes](docs/ai-first/15-release-migration.md) for the old→new
mapping and client refresh steps.
The WebSocket ticket is fetched internally for resource subscriptions and
is not exposed as a user tool. Admin and network writes remain unavailable.

## Optional personal Atlas and Alerts

A Beacon-backed OAuth deployment can expose up to six additional account tools,
depending on the current access token's scopes: `beacon_atlas`, `beacon_alerts`,
`beacon_atlas_replace`, `beacon_alert_upsert`, `beacon_alert_delete`, and
`beacon_alert_channels`. Read-only grants cannot perform writes. The write
feature is disabled by default; enable both personal access flags on the broker
and gateway, then reconnect and explicitly consent. Read current state before
changes. Replacing the complete Atlas requires its current revision and must
preserve unrelated pins; removing a pin can also delete its alert rules.
Confirm mutations before calling and re-read on conflict or unknown outcome.
See [delegated account access](docs/authentication-personal.md).
Large unpaged arrays may be truncated to 50 results; narrow the filters
for more precise answers.

Ten embedded Agent Skills ship in the binary and name only the 14 tools;
assistants without Skills support complete the same tasks through plain tool calls.
MCP Apps are not supported.

The gateway is built in Rust. For a local build, use
`cargo test --workspace --locked` and
`cargo run --package beacon-mcp --locked` with `BEACON_BASE_URL`
set to your Beacon server. Production deployments pull a published image;
`compose.yaml` requires an explicit `BEACON_MCP_IMAGE` SHA or digest.

At the default `LOG_LEVEL=info`, the gateway logs one concise line per
incoming request to the MCP root, including the HTTP/MCP method, tool name
when available, HTTP status and response-header latency. Health checks are
not logged; SDK lifecycle INFO noise is filtered out. No request or response
body is logged. Legacy clients without MCP method headers are labelled
`unspecified`, and a 200 HTTP status can still contain an MCP tool error.
Set `LOG_LEVEL=debug` or `trace` for verbose troubleshooting.

## Live resource subscriptions (on by default)

The gateway enables MCP `subscriptions/listen` (revision `2026-07-28`) by
default; set `BEACON_SUBSCRIPTIONS_ENABLED=false` to turn it off. The gateway
exposes seven public read-only resource templates: `beacon://nodes/{id}` and
`beacon://observers/{id}` (UUID), plus `beacon://packets/{hash}`,
`beacon://channels/{id}`, `beacon://traces/{tag}`, `beacon://iatas/{iata}`
and `beacon://regions/{id}`. Every resource read fetches fresh Beacon data
with no local cache. Clients can read them with
`resources/read`, and open a long-lived `subscriptions/listen` POST with
`notifications.resourceSubscriptions` containing those URIs. Every matching
upstream `nodeUpdate` / `observerStatus` causes a
`notifications/resources/updated` on the corresponding listening stream: each
`nodeUpdate` invalidates `beacon://nodes/{id}` and `beacon://nodes/{id}/status`,
each `observerStatus` invalidates `beacon://observers/{id}` and
`beacon://observers/{id}/status`. Polling, telemetry and neighbor resources
have no live upstream event and are therefore readable but not subscribable
(see `docs/ai-first/13-subscriptions.md` for the audited matrix). The
client should re-read the resource after a notification. For legacy clients
resource reads still work but legacy `resources/subscribe` is **not** available.

Packet and channel change hints are **opt-in** because public Beacon instances
may carry high observation volumes. Set `BEACON_SUBSCRIPTIONS_TRAFFIC_ENABLED=true`
(along with subscriptions enabled) to also request Beacon's existing
`packetObservation` and `channelMessage` WebSocket events. These emit only
canonical packet/channel resource-URI updates; message contents and packet
payloads are not retained by the process-local bus. By default the gateway
subscribes only to node and observer changes. Traces, regions, IATAs,
polling, telemetry, neighbor lists, server capabilities, docs and UI views are
readable resources without live subscriptions. No persistent storage, callbacks, webhooks, MCP Events or replay are added.
OAuth-protected deployments disable subscriptions by default; Phase 2 allows
explicitly enabled, revalidated subscriptions. Enabling full
traffic may increase upstream bandwidth and load; leave it off on busy
public Beacon instances unless the operator has reviewed capacity.

A single process-wide WebSocket connection connects to Beacon's existing `/ws`
endpoint (derived from `BEACON_BASE_URL`, or specified using `BEACON_WS_URL`).
No changes to Beacon Server are needed. This uses an ephemeral, process-local
subscription bus; it cannot replay missed events or deliver offline alerts.
Configure `BEACON_SUBSCRIPTIONS_MAX_STREAMS` (default 64) and
`BEACON_SUBSCRIPTIONS_DEBOUNCE_MS` (default 500). Disable the feature if your
MCP client does not support `subscriptions/listen` or the Beacon deployment
should not carry the extra WebSocket. Reverse proxies must
**not buffer** SSE responses, must allow long-lived streaming POST responses,
and must allow idle connections beyond the SDK's keepalive interval (15 s).
Always use `wss://` for public Beacon WebSocket connections.

## Stateless analysis workflows

Two optional composite MCP tools use only bounded public Beacon GET requests:
`beacon_diagnose_node` gathers node details, originated activity and up to 20
neighbors; `beacon_compare_regions` compares independently sampled IATA network
overviews. Native MCP Prompts guide node diagnostics, IATA comparison and saved
route review. These are read-only functions with no persistent storage, local accounts,
webhooks or MCP Events. Only in-flight data is held in RAM.
