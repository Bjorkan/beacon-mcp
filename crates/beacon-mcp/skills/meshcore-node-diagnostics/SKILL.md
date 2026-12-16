---
name: meshcore-node-diagnostics
description: Diagnose a MeshCore node from read-only evidence.
---

# MeshCore node diagnostics
Resolve the node with beacon_search (UUID, name, key, or prefix; never guess ambiguous matches). Then call beacon_node_status once with the resolved UUID.
Report identity, advert, originated activity, neighbor evidence, polling assignment vs live claim, trusted telemetry (missing is null, never zero), and poller targets. Treat sparse buckets as missing, not zero. Never infer offline status, link quality, or health scores. Mention coverage gaps and next actions from the response.

On Beacon 2.3.4, distinguish server-assigned poller, foreign observer and claimless local poller. Null assignment does not exclude readings. Report sensor channel metrics separately from board telemetry; no sensor backfill, and foreign origin does not imply untrusted.

For explicit historical repeater reach use beacon_node_status includeReach=true with optional reachHours (1–72) and maxHops (1–63). Count only uniquely attributable first-hop flood packets; straight-line observer distances are not direct range. MeshMapper range measures separate mobile samples. Compare two UUIDs via beacon_compare metric=reach, not telemetry.

No usable hash sizes means the packets cannot be attributed, even if the result count is zero. Beacon reach uses at most 5000 newest seeded packets and a whole-hour start; inspect notes, actual timestamps and hashSizesUsed. MeshMapper range disc is direct discovery samples and firstHop is wardriving samples; compare percentiles only with sample counts and time context.
