---
name: meshcore-polling-analysis
description: Analyze polling assignment, claims, and targets.
---

# MeshCore polling analysis
Use beacon_polling with a node UUID for assignment, live claim, slots, and targets; use beacon_history for trusted readings over time. Distinguish assigned poller from live claim and requested flags. `polled` means a stored reading exists, never assignment alone. latestReadingAt is the newest trusted reading; regional sampledAt is the later of battery/temperature timestamps. Report slot pressure (free vs handed-out) and stale claims by receivedAt. No writes; no live-transmission claims.

## Beacon 2.3.4
Use UUID or exact name. Separate managed assignment, foreign claims, and claimless local polling. `poller:null` does not mean no readings; foreign observers may be listed when foreign_claims checking is enabled. Foreign is source classification, not distrust. Report target latestReadingRssi separately from repeater lastRssiDb; claim signed, pollHost, pollIntervalMinutes and slots.free are as reported. Local pollers can have targets even when claim is null. Do not claim a live request or link from these fields.

For Beacon 2.3.5, inspect public poll-key verification, access/keyMode and latestReadingRequested (true requested, false own, null/absent unknown). These are not assignment or trust. signalMissing/strippingBrokers explain absent RSSI/SNR without implying weak reception.
