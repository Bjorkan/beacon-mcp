---
name: meshcore-telemetry-analysis
description: Analyze telemetry with missing-data honesty.
---

# MeshCore telemetry analysis
Use beacon_history with id and range (24h/72h/168h/720h). Bucket start is the measurement label, not the sample instant. Missing buckets are sparse, never zero. Untrusted readings are excluded unless requested and counted separately. Divide counter increments by counterSpanSecs, never wall-clock width. Report batteryMv, temperatureC, uptimeSeconds maxima, queue length, and noise floor with units. Never derive battery SOC, duty-cycle percentages, or health scores.
