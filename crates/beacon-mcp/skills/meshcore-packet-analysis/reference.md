# Packet reference
- Tools: beacon_packets, beacon_messages, beacon_history.
- IDs: packet 16 hex; trace tag 8 hex; region/channel numeric 1..=i32::MAX; IATA 3-alnum uppercased.
- Cross-IATA search can return multi-megabyte arrays; the gateway caps reads at its limit with the analytics timeout.
