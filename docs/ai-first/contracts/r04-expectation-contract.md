# Expectation Contract — remediation R04
Base branch: ai-first-fix/03-operation-parity
Base SHA: b39b5d9407bea1fa25eec31467b18d77645bba0b
Issues: #123 #127 (epic #120; original #138 #142)
Finding IDs: F01 F07
Upstream: v2.3.0 4c391b849ade3e35884315126d61a468d51bba0a (docs read; verify at commit)
Defects: 13 identical 23-prop schemas, ignored filters, missing selectors/cursors, conflicting combos
AC: distinct inputs; consumption proof; bounded outputs; CI drift+ordering; honest incompleteness
Negative: unknown prop, mutual exclusions, bad IATA/UUID/hash, reversed/out-of-range windows, oversized continuation, unknown IDs 404, nonpageable no cursor, legacy 23-prop break intentional
Gates: fmt/clippy/test/build/container/diff + upstream verify
Preserved: single binary, 14 names/order, 53 GETs, budgets, redacted 5xx, no DB/auth
