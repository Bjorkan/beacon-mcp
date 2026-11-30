# Telemetry reference
- Tools: beacon_history, beacon_node_status.
- Metrics: batteryMv (mV), temperatureC (C), uptimeSeconds (s, bucket-max), packetsSent/Received/increments, counterSpanSecs (rate denominator), airtimeTx/RxSecs, noiseFloorDb, lastRssiDb/lastSnrDb (repeater-measured), queueLength, readings/untrustedReadings.
- Clock: signed device-minus-server drift; minFirmwareVersion is a floor, not exact firmware.

- sensors fields: channel; temperatureC °C, humidityPct %, pressureHpa hPa, gasOhms Ω, iaq index 0–500, iaqAccuracy 0–3 (minimum in bucket), voltageV V, currentA A, powerW W, distanceM m, percent %, luminosityLux lux. All optional measurements are bucket averages except accuracy. No position or raw sensor payloads. Filter with sensor.<field>, or non-temperature bare alias; metric=sensors selects all, sensorChannel selects one. Sensor temperature remains separate from board telemetry.
- Power is voltage times current when both carried in one reading, then aggregated; no calculation from separate means. Missing pre-upgrade sensors not backfilled. Foreign readings are trusted on the same advert evidence; foreign share is not a trust or signing indicator.
