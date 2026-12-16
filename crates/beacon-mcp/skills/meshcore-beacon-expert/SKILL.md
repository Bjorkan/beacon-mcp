---
name: meshcore-beacon-expert
description: Expert gateway over all 54 public reads.
---

# MeshCore Beacon expert
Use beacon_explore for any allowlisted read: list (bounded, category-filtered over the 54 operation keys), describe (exact input/output schemas plus runnable example, capabilities, and limitations), execute (validated call preserving raw upstream fields plus common metadata). Direct execute with valid args needs no prior list/describe. The internal WS ticket is never listable, describable, or executable. Same budgets, pagination, continuation, and canonical errors as task tools. Prefer task tools when they fit; reach for explore for specialist reads.

Beacon 2.3.4 adds broker.sources (original MQTT source names, bounded array, no cursor); older servers may return 404. Distinguish broker.list connection status. Use node.telemetry for raw per-channel sensors and optional untrusted inclusion.

Prefer task tools for historical analysis: beacon_node_status includeReach, beacon_routes carriers/crossings, beacon_analyze_network interArea, beacon_compare metric=reach. Use beacon_explore for exact raw reads or advanced filters only.
