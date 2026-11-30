# Polling reference
- Tools: beacon_polling, beacon_history, beacon_node_status.
- Claim fields: live, receivedAt, acceptsRequests, slots {free, max, own, requested, used}.
- Target fields: role poller|standby|unassigned, rank (null when unassigned), requested, lastAttempt/lastOk/latestReadingAt, misses, state.
- Timeouts: polling reads are normal cost; telemetry/history reads use the stats timeout.
