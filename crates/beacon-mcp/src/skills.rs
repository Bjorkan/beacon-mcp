//! Embedded MeshCore Agent Skills (SEP-2640 beta, immutable, no runtime writes).
//! Assets compiled in via `include_str!`; digests verified at startup and in tests.

use rmcp::model::{Skill, SkillFrontmatter, SkillResource, SkillResources};

struct SkillDef {
    name: &'static str,
    description: &'static str,
    skill_uri: &'static str,
    skill_md: &'static str,
    ref_uri: &'static str,
    ref_md: &'static str,
}

macro_rules! define_skills {
    ($(($name:literal, $desc:literal)),*) => {
        vec![
            $(
                SkillDef {
                    name: $name,
                    description: $desc,
                    skill_uri: concat!("skill://", $name, "/SKILL.md"),
                    skill_md: include_str!(concat!("../skills/", $name, "/SKILL.md")),
                    ref_uri: concat!("skill://", $name, "/reference.md"),
                    ref_md: include_str!(concat!("../skills/", $name, "/reference.md")),
                }
            ),*
        ]
    };
}

fn definitions() -> Vec<SkillDef> {
    define_skills!(
        (
            "meshcore-node-diagnostics",
            "Diagnose a MeshCore node from read-only evidence."
        ),
        (
            "meshcore-polling-analysis",
            "Analyze polling assignment, claims, and targets."
        ),
        (
            "meshcore-telemetry-analysis",
            "Analyze telemetry with missing-data honesty."
        ),
        (
            "meshcore-observer-diagnostics",
            "Diagnose observers, gateways, and pollers."
        ),
        (
            "meshcore-radio-analysis",
            "Analyze radio configuration, presets, and signal evidence."
        ),
        (
            "meshcore-routing",
            "Inspect saved routes, segments, and traces."
        ),
        (
            "meshcore-network-analysis",
            "Analyze network trends, coverage, and top talkers."
        ),
        (
            "meshcore-packet-analysis",
            "Analyze packets, observations, and backfill."
        ),
        (
            "meshcore-geography",
            "Work with IATA areas, regions, scopes, and positions."
        ),
        (
            "meshcore-beacon-expert",
            "Expert gateway over all 53 public reads."
        )
    )
}

pub fn skills() -> Vec<Skill> {
    definitions()
        .into_iter()
        .map(|definition| {
            let files = vec![
                SkillResource::from_bytes(definition.skill_uri, definition.skill_md.as_bytes()),
                SkillResource::from_bytes(definition.ref_uri, definition.ref_md.as_bytes()),
            ];
            Skill::new(
                definition.skill_uri,
                SkillFrontmatter::new(definition.name, definition.description),
                SkillResources::Files(files),
            )
        })
        .collect()
}

/// Exact bytes for a skill file URI, plus MIME type.
pub fn file_bytes(uri: &str) -> Option<(&'static str, &'static str)> {
    for definition in definitions() {
        if uri == definition.skill_uri {
            return Some((definition.skill_md, "text/markdown"));
        }
        if uri == definition.ref_uri {
            return Some((definition.ref_md, "text/markdown"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{definitions, file_bytes, skills};
    use rmcp::model::validate_skills;

    #[test]
    fn ten_skills_validate_with_matching_digests() {
        let catalog = skills();
        assert_eq!(catalog.len(), 10);
        validate_skills(&catalog).unwrap();
        for skill in &catalog {
            if let rmcp::model::SkillResources::Files(files) = &skill.resources {
                for file in files {
                    let (bytes, _) = file_bytes(&file.uri).unwrap();
                    file.verify(bytes.as_bytes()).unwrap();
                }
            } else {
                panic!("skills must list files");
            }
        }
        // No removed tool names in skill content.
        for definition in definitions() {
            for text in [definition.skill_md, definition.ref_md] {
                for legacy in [
                    "beacon_get_node",
                    "beacon_search_nodes",
                    "beacon_diagnose_node",
                    "beacon_compare_regions",
                    "beacon_get_top_advertisers",
                ] {
                    assert!(!text.contains(legacy), "{legacy} in {}", definition.name);
                }
            }
        }
    }
}
