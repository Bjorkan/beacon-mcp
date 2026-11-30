---
name: meshcore-packet-analysis
description: Analyze packets, observations, and backfill.
---

# MeshCore packet analysis
Use beacon_packets: search (prefer opaque pageCursor across millisecond ties), get by 16-hex hash (lowercased), node observations by observation-ID cursor (ordered by first-heard time then ID, not globally monotonic; reuse exact cursors), backfill strictly after an observation ID. Server firstHeardAt/lastHeardAt differ from observer-reported heardAt; firstToLastMs is the observer-clock span. Hash prefixes 4-16 hex admit odd lengths.

Beacon 2.3.4 packet detail brokers lists sorted MQTT arrival names, not RF hops. Older packets may have an empty list; another broker may appear after presence flush. beacon_explore broker.sources lists original broker names seen by observers over 30 days, unlike broker.list which lists connection status. Observer broker filters use source names.
