//! The factory's material defaults for new panels.
//!
//! A new panel takes its board, its edge band and its render appearance from one scene-owned set
//! (U225, ADR 0391). The values are record ids and never a resolved colour or thickness: the
//! catalogue and the render library stay the places that answer what a record means, and a scene
//! that opens beside another catalogue falls back readably to the first board, no edge and no
//! render appearance rather than refusing the file.
//!
//! The type is plain data with a [`Default`] that selects nothing. An empty set serializes as an
//! empty object and the scene envelope omits it, so a scene written before the defaults existed
//! keeps the same bytes (ADR 0240, ADR 0391).

use serde::{Deserialize, Serialize};

use crate::{ItemId, MaterialRef};

/// The scene's factory choices for a newly created panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PanelMaterialDefaults {
    /// The catalogue board a new panel is cut from, or `None` when the first board in the catalogue
    /// answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<ItemId>,
    /// The catalogue edge band a new rectangle panel's four ends take, or `None` for bare ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<ItemId>,
    /// The render material a new panel wears, or `None` for the placeholder tone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<MaterialRef>,
}

impl PanelMaterialDefaults {
    /// Whether no default is selected, so the scene envelope can omit the section.
    pub const fn is_empty(&self) -> bool {
        self.board.is_none() && self.edge.is_none() && self.finish.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_set_writes_an_empty_object_and_a_set_round_trips() {
        let empty = PanelMaterialDefaults::default();
        assert!(empty.is_empty());
        assert_eq!(serde_json::to_string(&empty).expect("serialize"), "{}");

        let board = ItemId::new(1, 9).expect("board id");
        let edge = ItemId::new(1, 101).expect("edge id");
        let finish = MaterialRef::new(4).expect("render material");
        let set = PanelMaterialDefaults { board: Some(board), edge: Some(edge), finish: Some(finish) };
        assert!(!set.is_empty());
        let text = serde_json::to_string(&set).expect("serialize");
        assert_eq!(serde_json::from_str::<PanelMaterialDefaults>(&text).expect("read back"), set);
        assert!(serde_json::from_str::<PanelMaterialDefaults>(r#"{"unknown": 1}"#).is_err(), "unknown keys refuse");
    }
}
