---
name: meshcore-routing
description: Inspect saved routes, segments, and traces.
---

# MeshCore routing
Use beacon_routes: list for compound-cursor pages (reuse exact nextCursor), or iata+pathKey for retained full-route evidence. Use beacon_analyze_link for hop-hash evidence: route search returns segments trimmed to span, never full routes; 1-4 byte hop hashes and 4-16 hex packet prefixes collide, so ambiguous matches stay ambiguous. TRACE widths are excluded from route evidence. Never claim present reachability or bidirectional links from retained data.
