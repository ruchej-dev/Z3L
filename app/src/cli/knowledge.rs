//! The Furniture Knowledge Base on the command line: the same lookup the assistant's `knowledge`
//! tool answers (J55).
//!
//! A capability the assistant has must be reachable from a shell too (AGENTS.md §4.11). The base
//! lives in [`engine::knowledge`] and the on-demand skill merge in `mcp::knowledge`, so the line,
//! the MCP server and the chat wire answer one value.

/// The knowledge index or one topic as pretty JSON, or the readable refusal sentence.
pub fn report(topic: Option<&str>) -> Result<String, String> {
    let request = mcp::KnowledgeRequest { topic: topic.map(str::to_owned) };
    let answer = mcp::knowledge_answer(&request);
    if answer.failed() {
        let sentence =
            answer.body().get("error").and_then(serde_json::Value::as_str).unwrap_or("the knowledge lookup refused");
        return Err(sentence.to_owned());
    }
    serde_json::to_string_pretty(answer.body())
        .map_err(|error| format!("the knowledge answer cannot be printed: {error}"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_line_prints_the_index_and_one_topic_and_refuses_an_unknown_one() {
        let index: serde_json::Value = serde_json::from_str(&report(None).expect("the index prints")).expect("JSON");
        assert_eq!(index["schema"], serde_json::json!(engine::KNOWLEDGE_SCHEMA));
        assert!(index["topics"].as_array().is_some_and(|topics| !topics.is_empty()));
        assert_eq!(index["skills"].as_array().map(Vec::len), Some(4));

        let card: serde_json::Value =
            serde_json::from_str(&report(Some("construction.carcass")).expect("a topic prints")).expect("JSON");
        assert_eq!(card["topic"], serde_json::json!("construction.carcass"));

        let skill: serde_json::Value =
            serde_json::from_str(&report(Some("skill.material-authoring")).expect("a skill prints")).expect("JSON");
        assert_eq!(skill["kind"], serde_json::json!("on_demand_skill"));

        let refused = report(Some("no.such.topic")).expect_err("an unknown topic refuses");
        assert!(refused.contains("unknown knowledge topic"), "the refusal is readable: {refused}");
    }
}
