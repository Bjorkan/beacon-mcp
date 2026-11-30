# AI-first 10 — Agent Skills and reference library

Refs #130, epic #120. Base: `ai-first/09-resources-prompts` @ `78a7a5b`.
Status: additive; 14-tool catalog unchanged.

Upstream re-verified 2026-11-28: latest published release still `v2.3.0`
(tag `7370576c…` → `4c391b84…`, docs `6660c56b…`); no delta adopted.

## Verified specification and SDK

- Spec: MCP Skills Extension SEP-2640 beta, extension id
  `io.modelcontextprotocol/skills`; methods `skills/list`, `skills/get`,
  `resources/read` for skill files; optional `resources/directory/read`.
- SDK: `rmcp =3.10.0` (model types `Skill`, `SkillResource` with `sha256:`
  digests + `verify()`, `SkillFrontmatter`, `validate_skills`,
  `skill_name_from_uri`; capability builders `enable_skills()` /
  `enable_skills_with_directory_read()`; default trait methods return
  `method_not_found` when unimplemented).
- This build: `enable_skills()` **without** directory read (deliberate;
  skill files served via `resources/read`). `resources/directory/read`
  correctly returns unimplemented; the test pins this so a future capability
  change must update the test.

## The 10 skills

| Name | URI | Purpose → primary tools |
|---|---|---|
| meshcore-node-diagnostics | `skill://meshcore-node-diagnostics/SKILL.md` | Node health → `beacon_search`, `beacon_node_status` |
| meshcore-polling-analysis | `skill://meshcore-polling-analysis/SKILL.md` | Polling → `beacon_polling`, `beacon_history` |
| meshcore-telemetry-analysis | `skill://meshcore-telemetry-analysis/SKILL.md` | Telemetry → `beacon_history`, `beacon_node_status` |
| meshcore-observer-diagnostics | `skill://meshcore-observer-diagnostics/SKILL.md` | Observers → `beacon_observer_status` |
| meshcore-radio-analysis | `skill://meshcore-radio-analysis/SKILL.md` | Radio → `beacon_analyze_network`, `beacon_history` |
| meshcore-routing | `skill://meshcore-routing/SKILL.md` | Routes → `beacon_routes`, `beacon_analyze_link` |
| meshcore-network-analysis | `skill://meshcore-network-analysis/SKILL.md` | Network → `beacon_network_status`, `beacon_analyze_network`, `beacon_compare` |
| meshcore-packet-analysis | `skill://meshcore-packet-analysis/SKILL.md` | Packets → `beacon_packets` |
| meshcore-geography | `skill://meshcore-geography/SKILL.md` | Areas → `beacon_search`, `beacon_network_status` |
| meshcore-beacon-expert | `skill://meshcore-beacon-expert/SKILL.md` | All 53 reads → `beacon_explore` |

Each skill: `SKILL.md` (frontmatter name/description + task guidance naming only
the 14 tools, domain semantics, no-fabrication rules) + `reference.md`
(registry-derived reference). Content embedded in the binary via
`include_str!`; digests (`sha256:` + size) computed from the same bytes;
`validate_skills()` enforced; no runtime writes, scripts, uploads, dynamic
generation, or external content.

## Capability and fallback

Advertised: skills extension without directory read. `skills/list` (10,
deterministic order), `skills/get` (byte-identical, unknown → `INVALID_ARGUMENT`),
`resources/read` serves each file as `text/markdown`. Core tools complete all
tasks without Skills (tool-only fallback tested). Host rendering support is
unverified; no client-specific claims.

## No client state

No profiles, aliases, dynamic catalogs, sessions, storage, or background work.
Skill reads never touch Beacon upstream (`file_bytes` checked before
`parse_uri`/client).
