---
name: meshcore-polling-analysis
description: Analyze polling assignment, claims, and targets.
---

# MeshCore polling analysis
Use beacon_polling with a node UUID for assignment, live claim, slots, and targets; use beacon_history for trusted readings over time. Distinguish assigned poller from live claim and requested flags. `polled` means a stored reading exists, never assignment alone. latestReadingAt is the newest trusted reading; regional sampledAt is the later of battery/temperature timestamps. Report slot pressure (free vs handed-out) and stale claims by receivedAt. No writes; no live-transmission claims.
