# Parameter-to-execution matrix (R15, frozen 2026-11-29)

Base: `7977a20`. Every advertised argument on all 14 tools is **applied** (forwarded upstream), **consumed** (budget tier / selector / mode), **normalized** with documented rules, or **rejected** pre-upstream with `INVALID_ARGUMENT` and zero upstream hits. Silent ignore is prohibited.

Conventions: `detail` is always consumed as budget tier (summary 6/12s/3, standard 12/20s/4, full 20/30s/4) via `context_for`/`tier_for`; queue wait counts toward deadline. `limit` default 20, reject >50 (lists) or per-tool default noted. IATA inputs uppercased; `iata` folds to `iatas:[IATA]`. `region` vs `regionId` mutually exclusive everywhere. Time windows validated by `check_time_window` (calendar timestamps, `since < until`); unsupported/single-sided windows rejected, never widened.

## beacon_capabilities
| arg | disposition |
|---|---|
| detail | consumed (budget tier) |

## beacon_search
| arg | disposition |
|---|---|
| id/name/pubkey/prefix | selector; exactly-one enforced, else INVALID_ARGUMENT |
| iata/iatas/region/regionId/scope | forwarded to node search (broad listing); strict IATA validated pre-upstream |
| limit | forwarded (default 10 broad listing); 1..50 enforced |
| sort/order/cursor/pageCursor | forwarded (broad listing only); identifier search with any of these → rejected |
| continuation | **rejected** (use cursor/pageCursor for broad listing) |
| detail | consumed (budget tier) |

## beacon_node_status / beacon_observer_status
| arg | disposition |
|---|---|
| id/name | selector; exactly-one enforced via `single_identity`; pubkey/prefix → rejected (resolve via search first) |
| iata | area filter for name resolution (whole-list match; missing area never matches) |
| detail/activityRange/telemetryRange/neighborLimit | applied (companions, ranges) + detail consumed as tier |
| compact (node only) | opt-in projection of node metadata after reads; retains telemetry, evidence, and identity; omitted paths reported in `data.compaction.omittedFields` |
| (others) | unknown keys rejected by schema validation pre-upstream |

## beacon_network_status
| arg | disposition |
|---|---|
| iata/iatas/region/regionId/scope | forwarded to stats overview/top-nodes (area scoping); region vs regionId mutex |
| detail | consumed (budget tier) |
| limit | forwarded where applicable |

## beacon_polling
| arg | disposition |
|---|---|
| id/name | mutually exclusive; UUID or exact node name (optional IATA); absent → directory listing |
| iata/iatas/region/regionId/scope/limit | directory mode only, except iata as a name-resolution constraint; entity mode rejects all other directory filters before /info |
| detail | consumed (budget tier) |
| continuation | **rejected** (directory uses limit; id reads are single-entity) |
| afterId | N/A (messages only) |

## beacon_history
| arg | disposition |
|---|---|
| id/name/source | dispatch by source; require exactly one UUID or exact name except series, where neither is accepted |
| range/interval/since/until | entity reads use trailing range; only observerActivity supports until; since rejected on entity reads; nodeActivity rejects interval; series requires since+until and rejects range/interval |
| metric | applied locally (point-field filter incl. `counts` alias for counter semantics; nodeTelemetry additionally supports `sensors`, `sensor.<field>` and unambiguous sensor aliases; unknown → INVALID_ARGUMENT; observerActivity only heard) |
| sensorChannel | nodeTelemetry only, positive integer; with no metric selects all fields of that channel, or combines with sensors/sensor metric; other sources/top-level metrics rejected before upstream |
| limit | applied locally (truncate points, coverage notes truncation) |
| detail | consumed (budget tier) |
| iata/iatas/region/regionId/scope | series: forwarded (scope rejected); entity reads reject area filters except iata for exact-name resolution |

## beacon_analyze_network
| arg | disposition |
|---|---|
| mode/iata/iatas/region/regionId/since/until/limit/detail | forwarded per mode; until only for series/signal/path; limit only ranked/array modes; range/interval removed from discovery and rejected |

## beacon_analyze_link
| arg | disposition |
|---|---|
| from/to/direction/limit/detail | applied; hashes removed; out/in/either with per-direction evidence |

## beacon_routes
| arg | disposition |
|---|---|
| mode/iata/pathKey/tag/hash/from/to/limit/detail | applied per mode (search needs from+to; trace needs tag; observations need iata+pathKey) |
| continuation | **rejected** (use limit + explicit filters per mode) |

## beacon_compare
| arg | disposition |
|---|---|
| nodeA/nodeB, observerA/observerB, iataA/iataB | selector; exactly-one mode enforced, both members required, else INVALID_ARGUMENT |
| since/until | honored only by observer_comparison (both required); node dual-telemetry with since/until → rejected; single-sided → rejected |
| range/detail | range only for dual telemetry; cannot combine with explicit observer comparison window; IATA snapshots reject all time filters; detail consumed as tier |

## beacon_packets
| arg | disposition |
|---|---|
| hash | packet.get; cannot combine with search filters, windows, limit or continuation |
| iata/iatas/region/regionId/scope/since/until/payloadType/routeType/limit | forwarded to packet.search |
| continuation | applied via shared `continuation` codec (`packet.search` binding; filter/window verified, cursor/pageCursor injected, next token minted; wrong-op/changed-filter/tampered/oversized rejected pre-upstream) |
| detail | consumed (budget tier) |

## beacon_messages
| arg | disposition |
|---|---|
| channel/channelHash | applied (mutually exclusive); channel → channelId |
| iata/iatas/region/regionId/scope/since/until/limit | forwarded |
| afterId | applied (routes to message.backfill; backfill never mints tokens) |
| continuation | applied via shared codec (`message.search` binding; same verification/mint as packets); afterId+continuation mutually exclusive → rejected |
| detail | consumed (budget tier) |

## beacon_explore
| arg | disposition |
|---|---|
| mode (list/describe/execute) | applied; describe/execute require operation (+args) |
| operation/args | applied via operation-key translate + legacy dispatch; unknown op/args rejected pre-upstream with zero hits |
| category/limit/continuation (list) | applied (list pagination) |
| continuation (execute) | top-level or `args.continuation`, never both; applied via shared codec (op-bound, filter-verified, cursor-injected, next-minted; backfill ops never mint) |
| irrelevant mode parameters | rejected: list cannot take operation/args; describe cannot take category/limit/args/continuation; execute cannot take top-level category/limit |

Notes: `cursor`/`pageCursor` raw fields are only advertised on `beacon_search` broad listing (forwarded) and handled internally via opaque `continuation` on packets/messages (+ explore). Numeric `cursor` vs opaque `pageCursor` misuse rejected per endpoint rules. Truncated (capped) vs exhausted (`hasMore:false`, no fake cursor) honored; changed-filter/mismatched-token rejected; cross-replica replay identical given same upstream state (timestamps ties via opaque pageCursor).

Beacon 2.3.4: `broker.sources` supports only a local `limit` (default 20, max 50), no continuation or upstream filters; no new public tool names. See [sync contract](../beacon-2.3.4-sync.md).

AI contract: IATA filters describe observation-area membership, not necessarily physical location. Use explicit ISO 8601 UTC timestamps for `since`/`until`; retain operation-specific time semantics rather than converting a rolling duration silently. The unified output schemas describe optional tool-specific data fields and common evidence. `nextActions` remains human-readable; `nextCalls`, when present, suggests a validated identity-based follow-up with concrete arguments. Agents must choose based on user intent and revalidate every call; ambiguous or broad search results never select a candidate automatically.

Explore continuation preserves numeric cursor types and compound route/trace tie-breakers on replay; tokens retain the existing exact-filter binding. The tool discovery catalog has a 65,000-byte compact JSON regression ceiling; sparse nullable upstream fields remain accepted by the published output schemas. Follow-up hints require a resolved identity and, for telemetry history, a returned telemetry section.
