# Observer reference
- Tools: beacon_search, beacon_observer_status, beacon_network_status.
- Observer fields: status online|offline, batteryVolts (null when mains), radio freqMhz/bwKhz/sf/cr, firmware/software versions, observationCount (includes non-packet observations).
- Coverage: directory windows repeat as since/until with cursor; traffic vs name rankings differ.

- MQTT source broker names are 30-day observation history, not active connections or radio links. For poller diagnostics resolve the corresponding node identity (not the observer UUID) and inspect beacon_polling.
