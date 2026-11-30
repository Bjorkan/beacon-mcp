# Expert reference
- Tool: beacon_explore (modes list/describe/execute).
- Keys: server.info, iata.list/get/border, region.list/get, scope.list/get, node.search/get/activity/neighbors/observations/poller/polling/telemetry/telemetry_latest, observer.search/get/activity/adverts/telemetry/directory, packet.search/get/backfill, message.search/backfill, channel.list/get/messages, route.list/search/cross/observations, trace.search/get, stats.top_advertisers/overview/series/observer_comparison/clock_drift/node_types/observation_stats/path_stats/payload_breakdown/radio_presets/scope_stats/signal/top_nodes/top_observers/top_talkers, broker.list.
- Rules: GET only; invalid/unknown/prohibited rejected before upstream; truncated arrays report hasMore=false with explicit truncated flag.
- broker.sources: original broker names, no cursor; broker.list: MQTT connections.
