---
name: meshcore-observer-diagnostics
description: Diagnose observers, gateways, and pollers.
---

# MeshCore observer diagnostics
Resolve the observer with beacon_search, then call beacon_observer_status. Report identity, activity, trusted telemetry, claim/target context, and directory coverage. Status online is as-reported, not a liveness proof. Distinguish observer-received signal stats from repeater-measured last RSSI/SNR. No writes; no reachability inference.

Observer broker history covers 30 days on Beacon 2.3.4; source broker names may differ from active connection names. Use beacon_explore broker.sources. A foreign claim or claimless local poller may deliver readings without a managed assignment.

Use signalEvidence and observer.brokers stripsSignal flags to distinguish broker stripping from RF weakness. Unknown or absent flags are not false, and missing RSSI/SNR is not zero. Do not infer observer-wide signal availability from a single broker.
