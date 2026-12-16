---
name: meshcore-geography
description: Work with IATA areas, regions, scopes, and positions.
---

# MeshCore geography
IATA codes are Beacon network partitions, not airports; normalize to uppercase 3-alnum. Scopes are case-sensitive (never lowercase %23bc-style codes). Regions expand to member IATAs. Positions carry locationSource advert|manual plus possiblyForeign (foreign is never trusted). Use beacon_network_status and beacon_search with area filters; region and regionId are mutually exclusive, as are iata and iatas. Border GeoJSON may be absent (available=false).

Carrier sender-side assignment uses nearest recorded area position, while crossings require hearings on both sides. Neither defines geographic borders. Distances and map lines are straight-line evidence, not propagation paths.
