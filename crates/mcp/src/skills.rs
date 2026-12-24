//! The workflow skills that ship inside the binary and teach the assistant how to work a scene.
//!
//! A skill is a Markdown procedure under `.pi/skills/<name>/SKILL.md`. The repository copy is the
//! one source: `include_str!` compiles the current text into the binary, so a skill edit reaches
//! the next build without a second copy to synchronise.
//!
//! Two sets travel differently (J55). The five furniture skills are the staged intake-to-validation
//! pipeline and are embedded in the assistant's system message, kept short and pointing at the
//! Furniture Knowledge Base topics (`engine::knowledge`) instead of repeating construction rules.
//! The four render/material skills are not furniture construction and are not embedded in every
//! request: they are served on demand as `skill.<name>` knowledge topics, so a request about a
//! wardrobe does not carry 51 KiB of material authoring prose.
//!
//! [`crate::openai`] owns the wire; this module owns which procedures travel with it and which wait
//! to be asked for.

use serde_json::{Value, json};

/// One embedded procedure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Skill {
    /// The folder name in the skill frontmatter, stable for tests and logs.
    pub name: &'static str,
    /// The whole Markdown file, frontmatter included.
    pub text: &'static str,
}

/// The furniture skills the built-in assistant carries in its system message.
pub const SKILLS: [Skill; 5] = [
    Skill { name: "image-brief", text: include_str!("../../../.pi/skills/image-brief/SKILL.md") },
    Skill { name: "furniture-blueprint", text: include_str!("../../../.pi/skills/furniture-blueprint/SKILL.md") },
    Skill { name: "furniture-components", text: include_str!("../../../.pi/skills/furniture-components/SKILL.md") },
    Skill { name: "furniture-validation", text: include_str!("../../../.pi/skills/furniture-validation/SKILL.md") },
    Skill { name: "cad-execution", text: include_str!("../../../.pi/skills/cad-execution/SKILL.md") },
];

/// The render/material skills served on demand as `skill.<name>` knowledge topics (J55).
pub const ON_DEMAND_SKILLS: [Skill; 4] = [
    Skill {
        name: "scene-clean-materialize",
        text: include_str!("../../../.pi/skills/scene-clean-materialize/SKILL.md"),
    },
    Skill { name: "visual-render-check", text: include_str!("../../../.pi/skills/visual-render-check/SKILL.md") },
    Skill { name: "material-authoring", text: include_str!("../../../.pi/skills/material-authoring/SKILL.md") },
    Skill { name: "material-library", text: include_str!("../../../.pi/skills/material-library/SKILL.md") },
];

/// The prefix of an on-demand skill topic id.
pub const ON_DEMAND_PREFIX: &str = "skill.";

/// The byte budget of one on-demand skill answer: the largest skill is under 17 KiB.
pub const ON_DEMAND_BUDGET_BYTES: usize = 20 * 1024;

/// The section appended to the built-in assistant's system message: the furniture procedures only.
pub fn system_section() -> String {
    let mut out = String::from(
        "\n\nFurniture workflow skills embedded in this build. When the person's request matches a \
         skill, follow its procedure; read the whole skill before you act and do not invent a shortcut \
         around its checks. Construction rules live in the `knowledge` tool by topic id, and render or \
         material procedures are loaded on demand with `knowledge` topics `skill.material-authoring`, \
         `skill.material-library`, `skill.visual-render-check` and `skill.scene-clean-materialize`:\n",
    );
    for skill in SKILLS {
        out.push_str("\n--- skill: ");
        out.push_str(skill.name);
        out.push_str(" ---\n");
        out.push_str(skill.text.trim());
        out.push('\n');
    }
    out
}

/// The description line of a skill's frontmatter, without the quotes.
fn description(skill: &Skill) -> String {
    skill
        .text
        .lines()
        .find_map(|line| line.strip_prefix("description:"))
        .map(|value| value.trim().trim_matches('"').to_owned())
        .unwrap_or_default()
}

/// The on-demand skill a topic id names, or `None` when it names none.
pub fn on_demand(name: &str) -> Option<&'static Skill> {
    ON_DEMAND_SKILLS.iter().find(|skill| skill.name == name)
}

/// The index rows of the on-demand skills, merged into the knowledge index by the lookup.
pub fn on_demand_entries() -> Vec<Value> {
    ON_DEMAND_SKILLS
        .iter()
        .map(|skill| {
            json!({
                "topic": format!("{ON_DEMAND_PREFIX}{}", skill.name),
                "category": "skill",
                "title": skill.name,
                "summary": description(skill),
            })
        })
        .collect()
}

/// One on-demand skill as a knowledge topic answer, or `None` when the id names no skill.
pub fn on_demand_topic(id: &str) -> Option<Value> {
    let name = id.trim().strip_prefix(ON_DEMAND_PREFIX)?;
    let skill = on_demand(name)?;
    Some(json!({
        "schema": engine::KNOWLEDGE_SCHEMA,
        "topic": id.trim(),
        "category": "skill",
        "kind": "on_demand_skill",
        "title": skill.name,
        "summary": description(skill),
        "read_only": true,
        "text": skill.text,
        "sources": [format!(".pi/skills/{}/SKILL.md", skill.name)],
    }))
}

/// Every on-demand skill topic id, in the order the index lists them.
pub fn on_demand_ids() -> Vec<String> {
    ON_DEMAND_SKILLS.iter().map(|skill| format!("{ON_DEMAND_PREFIX}{}", skill.name)).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::str::FromStr;

    use engine::CommandRegistry;
    use model::{ClassCode, registry};

    use super::*;

    /// The furniture pipeline's five skills.
    const FURNITURE_SKILLS: [&str; 5] =
        ["image-brief", "furniture-blueprint", "furniture-components", "furniture-validation", "cad-execution"];

    #[test]
    fn the_system_section_embeds_only_the_five_furniture_skills() {
        assert_eq!(SKILLS.len(), 5, "the system prompt embeds only the furniture pipeline");
        let names: Vec<&str> = SKILLS.iter().map(|skill| skill.name).collect();
        assert_eq!(names, FURNITURE_SKILLS, "the embedded skills are the five furniture procedures");
        let section = system_section();
        for skill in SKILLS {
            assert!(
                skill.text.starts_with(&format!("---\nname: {}\n", skill.name)),
                "{} starts with its own name in the frontmatter",
                skill.name
            );
            assert!(skill.text.contains("description:"), "{} carries a description", skill.name);
            assert!(skill.text.lines().count() <= 200, "{} stays within the skill budget", skill.name);
            assert!(section.contains(skill.text.trim()), "the whole text of {} travels", skill.name);
        }
        for skill in ON_DEMAND_SKILLS {
            assert!(
                !section.contains(&format!("--- skill: {} ---", skill.name)),
                "{} is not embedded in every request",
                skill.name
            );
            assert!(
                !section.contains(skill.text.trim()),
                "the full text of {} does not travel in the system prompt",
                skill.name
            );
        }
        assert!(
            section.contains("skill.material-authoring") && section.contains("skill.visual-render-check"),
            "the prompt names the on-demand skill topics"
        );
        assert!(section.len() <= 24 * 1024, "the embedded skills stay compact: {} bytes", section.len());
    }

    #[test]
    fn the_on_demand_skills_are_the_four_render_and_material_procedures() {
        let names: Vec<&str> = ON_DEMAND_SKILLS.iter().map(|skill| skill.name).collect();
        assert_eq!(names, ["scene-clean-materialize", "visual-render-check", "material-authoring", "material-library"]);
        for skill in ON_DEMAND_SKILLS {
            assert!(
                skill.text.starts_with(&format!("---\nname: {}\n", skill.name)),
                "{} starts with its own name in the frontmatter",
                skill.name
            );
            assert!(skill.text.contains("description:"), "{} carries a description", skill.name);
            assert!(skill.text.lines().count() <= 200, "{} stays within the skill budget", skill.name);
            let topic = on_demand_topic(&format!("{ON_DEMAND_PREFIX}{}", skill.name)).expect("the skill answers");
            assert_eq!(topic["kind"], json!("on_demand_skill"));
            assert_eq!(topic["text"], json!(skill.text));
            let size = serde_json::to_string(&topic).expect("the answer serializes").len();
            assert!(size <= ON_DEMAND_BUDGET_BYTES, "{} answer is {size} bytes", skill.name);
        }
        assert!(on_demand_topic("skill.not-a-skill").is_none());
        assert!(on_demand_topic("material-authoring").is_none(), "the topic id carries its prefix");
        assert_eq!(on_demand_entries().len(), 4);
        assert_eq!(on_demand_ids().len(), 4);
    }

    #[test]
    fn the_furniture_skills_reference_real_knowledge_topics_and_keep_no_real_sketch_numbers() {
        let known: BTreeSet<&str> = engine::knowledge::ids().into_iter().collect();
        for skill in SKILLS {
            for token in skill.text.split('`').skip(1).step_by(2) {
                let token = token.trim();
                let looks_like_topic = token.contains('.')
                    && engine::knowledge::CATEGORIES.iter().any(|category| token.starts_with(&format!("{category}.")));
                if looks_like_topic {
                    assert!(known.contains(token), "{} references unknown knowledge topic `{token}`", skill.name);
                }
            }
        }
        let blueprint = SKILLS.iter().find(|skill| skill.name == "furniture-blueprint").expect("blueprint skill");
        for topic in [
            "semantics.status-ledger",
            "semantics.drawing",
            "geometry.panels",
            "construction.drawers",
            "construction.mezzanines",
            "construction.gaps-and-standards",
            "capabilities.status",
            "verification.pre-build",
        ] {
            assert!(blueprint.text.contains(topic), "furniture-blueprint references {topic}");
        }
        let components = SKILLS.iter().find(|skill| skill.name == "furniture-components").expect("components skill");
        for topic in [
            "capabilities.status",
            "construction.carcass",
            "construction.drawers",
            "construction.mezzanines",
            "construction.plinth",
            "construction.rails",
            "construction.hardware",
            "construction.joins",
        ] {
            assert!(components.text.contains(topic), "furniture-components references {topic}");
        }
        let validation = SKILLS.iter().find(|skill| skill.name == "furniture-validation").expect("validation skill");
        for topic in ["verification.inspect", "verification.pre-build", "verification.post-build"] {
            assert!(validation.text.contains(topic), "furniture-validation references {topic}");
        }
        let execution = SKILLS.iter().find(|skill| skill.name == "cad-execution").expect("execution skill");
        for topic in ["capabilities.status", "capabilities.recipes", "semantics.status-ledger"] {
            assert!(execution.text.contains(topic), "cad-execution references {topic}");
        }
        let image = SKILLS.iter().find(|skill| skill.name == "image-brief").expect("image brief skill");
        assert!(image.text.contains("semantics.status-ledger"));
        assert!(image.text.contains("semantics.drawing"));

        for skill in SKILLS.iter().chain(ON_DEMAND_SKILLS.iter()) {
            for number in ["2964", "2932", "2864", "1120"] {
                assert!(
                    !skill.text.contains(number),
                    "{} still carries the real test-sketch number {number}",
                    skill.name
                );
            }
        }
        assert!(blueprint.text.contains("1200"), "the synthetic example is present");
        assert!(image.text.contains("1200"), "the synthetic example is present");
    }

    #[test]
    fn every_class_code_named_by_the_furniture_skills_exists_and_no_absent_command_is_taught() {
        let furniture: String = SKILLS.iter().map(|skill| skill.text).collect::<Vec<_>>().join("\n");
        let codes = [
            "10.01", "10.01.01", "10.01.02", "10.01.03", "10.10", "10.11", "10.12", "10.13", "10.20", "10.21", "10.22",
            "10.23", "10.24", "10.25", "10.26", "10.27", "10.30", "10.31", "20.01", "20.02", "20.06", "20.07", "50.03",
            "70.01",
        ];
        for code in codes {
            let parsed = ClassCode::from_str(code).expect("a class code shape");
            assert!(
                registry().iter().any(|row| row.code() == parsed.value()),
                "{code} is named by a skill and must exist in model::registry()"
            );
        }
        let registry = CommandRegistry::new();
        for id in ["drawer.create", "mezzanine.create"] {
            assert!(registry.get(id).is_none(), "{id} is not a real command");
            assert!(!furniture.contains(id), "the furniture skills do not teach the absent command {id}");
        }
    }
}
