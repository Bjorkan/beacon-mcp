---
name: meshcore-observer-diagnostics
description: Diagnose observers, gateways, and pollers.
---

# MeshCore observer diagnostics
Resolve the observer with beacon_search, then call beacon_observer_status. Report identity, activity, trusted telemetry, claim/target context, and directory coverage. Status online is as-reported, not a liveness proof. Distinguish observer-received signal stats from repeater-measured last RSSI/SNR. No writes; no reachability inference.
