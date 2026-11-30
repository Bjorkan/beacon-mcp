# Node diagnostics reference
- Tools: beacon_search, beacon_node_status.
- Identity: node UUIDs (v1-8 RFC4122) differ from observer UUIDs; full 64-hex keys differ from 1-64 hex prefixes (collisions stay ambiguous).
- Windows: node activity 1h-720h; telemetry 24/72/168/720h; stats half-open [since,until); traces inclusive until.
- Polling: assignment (poller/standbys) differs from live claim; polled means a stored reading exists; latestReadingAt is newest trusted reading.
- No fabrication: advert is not a bidirectional link; neighbor is not reachability; relay is not delivery.

- isPoller includes managed/foreign claims and claimless local pollers. isForeignPoller and isLocalPoller clarify the mode. An empty foreign list can mean foreign-claim checking is off. Polling, telemetry and packet broker data do not establish live reachability.
