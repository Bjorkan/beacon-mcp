---
name: meshcore-telemetry-analysis
description: Analyze telemetry with missing-data honesty.
---

# MeshCore telemetry analysis
Use beacon_history with id and range (24h/72h/168h/720h). Bucket start is the measurement label, not the sample instant. Missing buckets are sparse, never zero. Untrusted readings are excluded unless requested and counted separately. Divide counter increments by counterSpanSecs, never wall-clock width. Report batteryMv, temperatureC, uptimeSeconds maxima, queue length, and noise floor with units. Never derive battery SOC, duty-cycle percentages, or health scores.

## Sensor channels (Beacon 2.3.4)
Check beacon_capabilities server.features.sensors; absent is unknown on older versions. With beacon_history source=nodeTelemetry use metric=sensors or sensor.<field>, optionally sensorChannel. Channel 1 is board, 2+ added sensors; names are not supplied. Top-level temperatureC is not an external sensor. No sensor backfill. Missing channels/fields are not zero or proof of failure; readings is total included readings per bucket. foreign none/some/all indicates origin, not trust. Preserve IAQ accuracy and avoid recomputing power from averages.
