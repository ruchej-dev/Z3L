//! What a surface wears in the scene: a base material and, optionally, one finish over it.
//!
//! A surface is a base and at most one coat (ADR 0243): a veneer is a base, a lacquer is the coat
//! laid over it, and the two are two records of the render's library composed where a catalogue
//! record or a node becomes a frame (ADR 0244, O18). The document and the catalogue only store the
//! two numbers the library handed out, never a resolved colour or a gloss.
//!
//! A finish without a base describes nothing a renderer can see through, so the pair is one value
//! that cannot be built half empty: a file naming only a finish is refused with the material id it
//! named.

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use crate::ids::MaterialRef;

/// The render appearance of a surface: a base material and at most one finish over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, JsonSchema)]
pub struct Appearance {
    /// What the part is made of: a veneer, a paint, a metal, a patina.
    base: MaterialRef,
    /// The clear finish laid over the base, or `None` for the base alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    finish: Option<MaterialRef>,
}

/// The written form before validation, where a finish may sit without its base.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppearanceWire {
    #[serde(default)]
    base: Option<MaterialRef>,
    #[serde(default)]
    finish: Option<MaterialRef>,
}

impl<'de> Deserialize<'de> for Appearance {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = AppearanceWire::deserialize(deserializer)?;
        match wire.base {
            Some(base) => Ok(Self { base, finish: wire.finish }),
            None => Err(serde::de::Error::custom(match wire.finish {
                Some(finish) => format!("material {finish} is named as a finish with no base material"),
                None => "an appearance names no base material".to_owned(),
            })),
        }
    }
}

impl Appearance {
    /// A base with its optional finish.
    pub const fn new(base: MaterialRef, finish: Option<MaterialRef>) -> Self {
        Self { base, finish }
    }

    /// A surface with no finish over it: the base alone.
    pub const fn base_only(base: MaterialRef) -> Self {
        Self { base, finish: None }
    }

    /// What the part is made of.
    pub const fn base(&self) -> MaterialRef {
        self.base
    }

    /// The finish over the base, when the surface carries one.
    pub const fn finish(&self) -> Option<MaterialRef> {
        self.finish
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn material(value: u32) -> MaterialRef {
        MaterialRef::new(value).expect("a non-zero material")
    }

    #[test]
    fn an_appearance_travels_as_the_two_ids_and_keeps_a_base_alone_quiet() {
        let base = material(4);
        let finish = material(9);
        let bare = Appearance::base_only(base);
        let json = serde_json::to_string(&bare).expect("serialize");
        assert_eq!(json, r#"{"base":4}"#, "a base alone writes one id and no finish");
        assert_eq!(serde_json::from_str::<Appearance>(&json).expect("read back"), bare);

        let finished = Appearance::new(base, Some(finish));
        let json = serde_json::to_string(&finished).expect("serialize");
        assert_eq!(json, r#"{"base":4,"finish":9}"#);
        assert_eq!(serde_json::from_str::<Appearance>(&json).expect("read back"), finished);
        assert_eq!(finished.base(), base);
        assert_eq!(finished.finish(), Some(finish));
    }

    #[test]
    fn a_finish_without_a_base_is_refused_by_the_material_it_names() {
        let error = serde_json::from_str::<Appearance>(r#"{"finish":9}"#).expect_err("no base material");
        let text = error.to_string();
        assert!(text.contains("material 9"), "{text}");
        assert!(text.contains("finish"), "{text}");
        assert!(serde_json::from_str::<Appearance>(r#"{}"#).is_err(), "an appearance needs a base");
        assert!(serde_json::from_str::<Appearance>(r#"{"base":0}"#).is_err(), "zero is not a material");
        assert!(serde_json::from_str::<Appearance>(r#"{"base":4,"extra":1}"#).is_err(), "unknown fields refuse");
    }
}
