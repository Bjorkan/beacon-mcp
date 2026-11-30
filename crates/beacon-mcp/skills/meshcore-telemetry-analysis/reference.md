# Telemetry reference
- Tools: beacon_history, beacon_node_status.
- Metrics: batteryMv (mV), temperatureC (C), uptimeSeconds (s, bucket-max), packetsSent/Received/increments, counterSpanSecs (rate denominator), airtimeTx/RxSecs, noiseFloorDb, lastRssiDb/lastSnrDb (repeater-measured), queueLength, readings/untrustedReadings.
- Clock: signed device-minus-server drift; minFirmwareVersion is a floor, not exact firmware.
