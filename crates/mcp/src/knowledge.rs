//! The read-only Furniture Knowledge Base lookup shared by every door (J55).
//!
//! The base itself lives in [`engine::knowledge`]; this module merges the on-demand render/material
//! skills from [`crate::skills`] into the same index and topic namespace (`skill.<name>`), so one
//! `knowledge` call answers both construction topics and the procedures that are not embedded in
//! the system prompt. It writes no document, moves no revision and leaves no undo entry in Plan or
//! Build.

use serde_json::Value;

use crate::skills;
use crate::tools::{Answer, KnowledgeRequest};

/// Answers one `knowledge` request: the index when no topic is named, one topic card otherwise.
pub fn answer(request: &KnowledgeRequest) -> Answer {
    let topic = request.topic.as_deref().map(str::trim).filter(|id| !id.is_empty());
    match topic {
        None => {
            let mut index = engine::knowledge_index();
            if let Some(object) = index.as_object_mut() {
                object.insert("skills".to_owned(), Value::Array(skills::on_demand_entries()));
            }
            Answer::ok(index)
        }
        Some(id) => {
            if let Some(skill) = skills::on_demand_topic(id) {
                return Answer::ok(skill);
            }
            match engine::knowledge_lookup(Some(id)) {
                Ok(card) => Answer::ok(card),
                Err(mut sentence) => {
                    sentence.push_str(&format!("; on-demand skills: {}", skills::on_demand_ids().join(", ")));
                    Answer::refused(sentence)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use serde_json::json;

    use super::*;

    #[test]
    fn the_index_lists_construction_topics_and_on_demand_skills() {
        let answer = answer(&KnowledgeRequest::default());
        assert!(!answer.failed(), "the index answers: {:?}", answer.body());
        assert_eq!(answer.body()["schema"], json!(engine::KNOWLEDGE_SCHEMA));
        assert_eq!(answer.body()["read_only"], json!(true));
        assert!(answer.body()["topics"].as_array().is_some_and(|topics| topics.len() >= 20));
        assert_eq!(answer.body()["skills"].as_array().map(Vec::len), Some(4));
        let size = serde_json::to_string(answer.body()).expect("serializes").len();
        assert!(size <= engine::knowledge::INDEX_BUDGET_BYTES + 4 * 1024, "the merged index stays bounded: {size}");
    }

    #[test]
    fn a_topic_answers_one_card_and_an_unknown_topic_refuses_readably() {
        let card = answer(&KnowledgeRequest { topic: Some("construction.drawers".to_owned()) });
        assert!(!card.failed(), "a construction topic answers: {:?}", card.body());
        assert_eq!(card.body()["topic"], json!("construction.drawers"));
        assert!(card.body()["rules"].as_array().is_some_and(|rules| !rules.is_empty()));

        let skill = answer(&KnowledgeRequest { topic: Some("skill.material-authoring".to_owned()) });
        assert!(!skill.failed(), "an on-demand skill answers: {:?}", skill.body());
        assert_eq!(skill.body()["kind"], json!("on_demand_skill"));
        assert!(skill.body()["text"].as_str().is_some_and(|text| text.contains("material-authoring")));

        let refused = answer(&KnowledgeRequest { topic: Some("no.such.topic".to_owned()) });
        assert!(refused.failed(), "an unknown topic refuses");
        let sentence = refused.body()["error"].as_str().unwrap_or_default();
        assert!(sentence.contains("unknown knowledge topic"), "the refusal names the mistake: {sentence}");
        assert!(sentence.contains("construction.carcass"), "the refusal lists construction topics: {sentence}");
        assert!(sentence.contains("skill.material-authoring"), "and the on-demand skills: {sentence}");
    }

    #[test]
    fn the_lookup_never_touches_a_document() {
        // The answer is a pure function of the request: it takes no session, so it cannot write.
        let first = answer(&KnowledgeRequest { topic: Some("verification.pre-build".to_owned()) });
        let second = answer(&KnowledgeRequest { topic: Some("verification.pre-build".to_owned()) });
        assert_eq!(first.body(), second.body(), "the same topic answers the same card");
        assert!(!first.failed());
    }
}
