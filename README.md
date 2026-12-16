# Beacon MCP Server

> [!WARNING]
> **Deprecated — migrate to the official Beacon MCP server.**
>
> Beacon now includes its own official, native MCP server. This independent
> community gateway has been superseded and is no longer developed or
> maintained.
>
> This final gateway version will continue to work with Beacon Server 2.3.5.
> No further releases, bug fixes, security patches, or compatibility updates
> for newer Beacon versions are planned. Compatibility beyond 2.3.5 is not
> guaranteed.
>
> All new and existing users should use the official implementation instead.
> See the [official Beacon MCP documentation](https://github.com/MeshCore-Beacon/beacon-docs/blob/dev/docs/mcp.md).
>
> This repository and its existing releases are retained for historical
> reference. Thank you to everyone who has used and supported this project.

## Migrating to official Beacon MCP

The native MCP server runs directly within Beacon. A separate community
gateway is no longer needed.

1. Ask your Beacon administrator for the official MCP endpoint. If you operate
   Beacon yourself, use a Beacon Server version that includes native MCP,
   set `mcp.enabled: true` in `config.yaml`, restart Beacon Server, and ensure
   your reverse proxy forwards `/mcp` to it.
2. Connect your MCP client using Streamable HTTP at
   `https://beacon.example.org/mcp` (replace the hostname with your Beacon
   instance). If the endpoint is in private mode, use a client that supports
   bearer-token authentication and obtain a key from the administrator.
3. Refresh the available tools and check any saved prompts or automations:
   tool names and arguments may differ from this gateway.
4. After verifying the new connection, remove the old MCP connection and
   retire the separate gateway deployment if you operate it.

See the [official documentation](https://github.com/MeshCore-Beacon/beacon-docs/blob/dev/docs/mcp.md)
for configuration, access controls, and troubleshooting.

### Automatic migration notice

The gateway checks the configured Beacon origin's `/mcp` endpoint at startup
and every 24 hours with an unauthenticated, read-only MCP `tools/list`
request. If the native Beacon tool catalog is verified, both modern discovery
and legacy initialization recommend the exact endpoint to MCP clients.
The probe has a two-second timeout, does not follow redirects, and never
blocks normal gateway requests. A failed check (including a private endpoint
requiring authentication) leaves only the general deprecation notice.
An endpoint reachable by the gateway may not be reachable by every client;
ask your Beacon administrator for the public address or private credentials.
Clients may cache discovery for five minutes.

## Legacy gateway (historical documentation)

Explore the public MeshCore network from your AI assistant.

**Beacon MCP Server** is an unofficial, community-built MCP server that connects
an MCP-compatible assistant to a MeshCore Beacon. It is not affiliated with or
endorsed by the MeshCore or Beacon projects.

Ask about nodes, observers, packets, routes, traces, channels, and network
activity in plain language—the assistant takes care of finding the right data.

The connection is read-only. It cannot change the network, access Beacon admin
features, or send messages.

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
Streamable HTTP. Access rules, if any, are set by the service operator.

## What to expect

- **Safe exploration:** every operation is read-only and limited to Beacon's
  public API.
- **Useful boundaries:** searches are kept to manageable result sizes; add a
  place, time range, node, or channel when you need something more specific.
- **Fresh answers:** information comes from the connected Beacon when you ask,
  so availability and coverage follow that Beacon.
- **No history stored here:** the gateway has no database, cache, accounts, or
  sessions, and it does not log message or packet bodies.

For historical setup details or to understand the implementation, see
[AGENTS.md](AGENTS.md) for setup, deployment, architecture, security, and test
details.

The gateway currently exposes **14 read-only MCP tools** (`beacon_capabilities`,
`beacon_search`, `beacon_node_status`, `beacon_observer_status`,
`beacon_network_status`, `beacon_polling`, `beacon_history`,
`beacon_analyze_network`, `beacon_analyze_link`, `beacon_routes`,
`beacon_compare`, `beacon_packets`, `beacon_messages`, `beacon_explore`)
covering the Beacon Server **2.3.5** tagged public REST GET API (57 public
operations, all still reachable), including node activity, polling
assignments, poller claims, and node telemetry,
node-originated observations, neighbors, observer telemetry and adverts,
broker status, regional metadata, route evidence and additional statistics.
This is gateway release **3.1.0**, pinned to Beacon Server **2.3.5**. Sensor telemetry supports channel-specific selection via `beacon_history` (e.g. `metric: "sensor.humidityPct"`, `sensorChannel: 2`). Polling distinguishes assigned, foreign and claimless local observers; MQTT source names are available via `beacon_explore` operation `broker.sources`. See [2.3.4 sync](docs/beacon-2.3.4-sync.md).
The previous 55 tool names were removed in this major version — see
[migration notes](docs/ai-first/15-release-migration.md) for the old→new
mapping and client refresh steps.
The WebSocket ticket is fetched internally for resource subscriptions and
is not exposed as a user tool. Admin and write operations remain unavailable.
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

## Tool results and resources

Tool calls return structured JSON and a text summary, without automatic MCP
resource attachments. This avoids separate file-materialization approval
prompts in clients such as ChatGPT. Canonical resource URIs remain in
`structuredContent.data.links`; clients can discover resources and fetch them
explicitly via `resources/list`, `resources/templates/list` and
`resources/read`. No configuration change or client-specific mode is required.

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
readable resources without live subscriptions. No authentication, persistent
storage, callbacks, webhooks, MCP Events or replay are added. Enabling full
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

## Analysis workflows

Use the existing task tools for diagnostics and comparisons. The new historical reach and inter-area traffic reads are available through `beacon_explore` operations `node.reach`, `route.carriers` and `route.crossings`. See [2.3.5 sync](docs/beacon-2.3.5-sync.md). These are observed historical evidence, not proof of present reachability.

### Historical reach and inter-area analysis (Beacon 2.3.5+)

- `beacon_node_status`: `includeReach: true`, optional `reachHours` (1–72) and `maxHops` (1–63), for uniquely attributable first-hop flood traffic.
- `beacon_routes`: `mode: "carriers"` with `fromIata`/`toIata`, or `mode: "crossings"` with `sideA`/`sideB`.
- `beacon_analyze_network`: `mode: "interArea"`, disjoint `sideA`/`sideB` arrays, `hours`, optional carrier `limit` (1–30). Separate directional carriers from sampled crossings.
- `beacon_compare`: `metric: "reach"`, `nodeA`/`nodeB` UUIDs, optional `reachHours`/`maxHops`; compare coverage, not predicted range.

Historical evidence is not current reachability. Missing RSSI/SNR is not zero signal. The expert reads remain available; no new public tool names.
