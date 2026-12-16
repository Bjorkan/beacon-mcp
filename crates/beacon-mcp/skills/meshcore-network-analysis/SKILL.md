---
name: meshcore-network-analysis
description: Analyze network trends, coverage, and top talkers.
---

# MeshCore network analysis
Use beacon_network_status for the most recent rolled 24h (not synchronized across regions), beacon_analyze_network for rankings (observation counts, not packet counts), signal distributions, scope stats, and node-type counts. Use beacon_compare for region pairs over comparable windows. Distinguish coverage (what was observed) from performance (what links can do). No fabricated link quality or health scores.

For inter-area questions use beacon_analyze_network mode=interArea with explicit disjoint sideA and sideB (1–10 area codes each), hours and optional carrier limit. Return sampled crossings plus both directional carrier rankings separately. Preserve partial failures, unclear direction, hop-match coverage and truncation; never calculate delivery rates or failover from these populations.

Carrier results cap newest adverts/paths, so truncated=false does not guarantee completeness. Crossings sample up to 2000 newest packets and may reduce that further; preserve notes and shareOf denominators.
