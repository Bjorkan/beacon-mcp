# Polling reference
- Tools: beacon_polling, beacon_history, beacon_node_status.
- Claim fields: live, receivedAt, acceptsRequests, slots {free, max, own, requested, used}.
- Target fields: role poller|standby|unassigned, rank (null when unassigned), requested, lastAttempt/lastOk/latestReadingAt, misses, state.
- Timeouts: polling reads are normal cost; telemetry/history reads use the stats timeout.

- Node flags isPoller (includes foreign/local), isForeignPoller, isLocalPoller. node.polling.foreign reports observerId/name/pollHost/signed/claimed/local/latestReadingAt. Empty may mean checking disabled. Foreign latestReadingAt is that observer's reading, not necessarily trusted. Node-level latestReadingAt is newest trusted.
- node.poller claim may be null with claimless targets. Claim fields include signed, foreign, pollHost, pollIntervalMinutes; max slots default 8, ceiling 32. Report slots.free, not max-used. foreignReadings24h is a subset of readings24h. LatestReadingRssi in dBm is received by poller, latestReadingSigned is verification of signature, not freshness or trust.

- Beacon 2.3.5: pollKeyVerified means proof of holding the public polling key; access/keyMode describe the last answered login. latestReadingRequested true means requested, false means own, null means unknown; distinct from assignment or trust. signalMissing/strippingBrokers identify missing RSSI/SNR; do not infer zero signal.
