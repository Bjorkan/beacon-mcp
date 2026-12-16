---
name: meshcore-routing
description: Inspect saved routes, segments, and traces.
---

# MeshCore routing
Use beacon_routes: list for compound-cursor pages (reuse exact nextCursor), or iata+pathKey for retained full-route evidence. Use beacon_analyze_link for hop-hash evidence: route search returns segments trimmed to span, never full routes; 1-4 byte hop hashes and 4-16 hex packet prefixes collide, so ambiguous matches stay ambiguous. TRACE widths are excluded from route evidence. Never claim present reachability or bidirectional links from retained data.

On Beacon 2.3.5 use beacon_explore with node.reach, route.carriers or route.crossings (describe first). Reach is historical uniquely identified first-hop flood traffic; crossings are sampled and hops only partly resolved. Straight-line observer distances and map links are not RF range predictions or guaranteed paths.

Use beacon_routes mode=carriers (fromIata/toIata) for directional flood adverts or mode=crossings (sideA/sideB) for sampled traffic heard on both sides. Use beacon_analyze_network mode=interArea for both directions and crossings; their populations and share denominators differ. Do not equate exact, likely and ambiguous relay matches.
