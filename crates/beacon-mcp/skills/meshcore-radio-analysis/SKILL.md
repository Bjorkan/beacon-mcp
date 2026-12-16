---
name: meshcore-radio-analysis
description: Analyze radio configuration, presets, and signal evidence.
---

# MeshCore radio analysis
Parse presets as freqMhz,bwKhz,sf with optional /cr; spreading factor 7-12 only. Use beacon_analyze_network for observed preset distributions and signal stats (observer-received averages), and beacon_history for repeater-measured last RSSI/SNR. Never conflate the two directions. Report sourceType observer|node for every preset claim. No regulatory or duty-cycle claims.

Broker stripsSignal and poller signalMissing explain missing RSSI/SNR; report missing data rather than weak signal. Historical reach from beacon_node_status includeReach=true is not direct RF range or present link proof.
