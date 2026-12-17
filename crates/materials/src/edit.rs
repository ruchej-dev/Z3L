//! One edit to an existing library record, as a command line or a recipe names it (U194).
//!
//! A look is tuned one channel at a time: the roughness of a board, the gloss of its coat, the axis
//! its decor's fibre runs along. The edit names only the channels it changes and keeps every other
//! channel of the record it was given, so setting one number never rewrites the rest of a shop's
//! record. Every channel goes through the same validation the record itself uses, so a value out of
//! range is refused with the field and the range it crossed.

use crate::id::MaterialId;
use crate::material::{Coat, FibreAxis, Material, MaterialError};

/// The channels one edit changes on a record; every field left `None` keeps the record's own value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MaterialEdit {
    /// A new name for the record.
    pub name: Option<String>,
    /// The base's linear RGB albedo.
    pub colour: Option<[f32; 3]>,
    /// The base's microfacet roughness, `0..=1`.
    pub roughness: Option<f32>,
    /// The base's metallic level, `0..=1`.
    pub metallic: Option<f32>,
    /// The base's index of refraction.
    pub ior: Option<f32>,
    /// The base's dielectric specular level, `0..=1`.
    pub specular: Option<f32>,
    /// The base's bump strength, `0..=1`.
    pub bump: Option<f32>,
    /// The coat's weight, `0..=1`; a record without a coat gains one with the default gloss.
    pub coat_weight: Option<f32>,
    /// The coat's gloss in percent, `0..=100`; a record without a coat gains one at full weight.
    pub coat_gloss: Option<f32>,
    /// The coat's own index of refraction.
    pub coat_ior: Option<f32>,
    /// The coat's linear RGB tint.
    pub coat_tint: Option<[f32; 3]>,
    /// Which axis of the decor picture the board's fibre runs along.
    pub fibre_axis: Option<FibreAxis>,
}

/// Why an edit was refused: nothing was named, a channel has no group on this record, or a value
/// crossed its range.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum EditError {
    /// The edit named no channel at all.
    #[error("no channel was named, so the record would stay as it is")]
    Empty,
    /// A base channel on a record that is only a coat (a finish).
    #[error("{id} (`{name}`) is a finish with no base group, so `{field}` has nothing to change")]
    NoBase {
        /// The record's id.
        id: MaterialId,
        /// The record's name.
        name: String,
        /// The base channel the edit named.
        field: &'static str,
    },
    /// A fibre axis on a record with no decor to orient.
    #[error("{id} (`{name}`) has no decor, so it has no fibre axis to set")]
    NoDecor {
        /// The record's id.
        id: MaterialId,
        /// The record's name.
        name: String,
    },
    /// A channel value or the new name the record refused.
    #[error(transparent)]
    Material(#[from] MaterialError),
}

impl MaterialEdit {
    /// Whether the edit names no channel.
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.colour.is_none()
            && self.roughness.is_none()
            && self.metallic.is_none()
            && self.ior.is_none()
            && self.specular.is_none()
            && self.bump.is_none()
            && self.coat_weight.is_none()
            && self.coat_gloss.is_none()
            && self.coat_ior.is_none()
            && self.coat_tint.is_none()
            && self.fibre_axis.is_none()
    }

    /// Whether any base channel is named.
    fn touches_base(&self) -> bool {
        self.colour.is_some()
            || self.roughness.is_some()
            || self.metallic.is_some()
            || self.ior.is_some()
            || self.specular.is_some()
            || self.bump.is_some()
            || self.fibre_axis.is_some()
    }

    /// Whether any coat channel is named.
    fn touches_coat(&self) -> bool {
        self.coat_weight.is_some() || self.coat_gloss.is_some() || self.coat_ior.is_some() || self.coat_tint.is_some()
    }

    /// The first base channel this edit names, for the sentence a finish refuses.
    fn first_base_field(&self) -> &'static str {
        if self.colour.is_some() {
            "base colour"
        } else if self.roughness.is_some() {
            "base roughness"
        } else if self.metallic.is_some() {
            "base metallic"
        } else if self.ior.is_some() {
            "base ior"
        } else if self.specular.is_some() {
            "base specular"
        } else if self.bump.is_some() {
            "base bump"
        } else {
            "decor fibre axis"
        }
    }

    /// The channels this edit names, in the order a person reads them, for a readback line.
    pub fn channels(&self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.name.is_some() {
            names.push("name");
        }
        if self.colour.is_some() {
            names.push("base.colour");
        }
        if self.roughness.is_some() {
            names.push("base.roughness");
        }
        if self.metallic.is_some() {
            names.push("base.metallic");
        }
        if self.ior.is_some() {
            names.push("base.ior");
        }
        if self.specular.is_some() {
            names.push("base.specular");
        }
        if self.bump.is_some() {
            names.push("base.bump");
        }
        if self.fibre_axis.is_some() {
            names.push("decor.fibre");
        }
        if self.coat_weight.is_some() {
            names.push("coat.weight");
        }
        if self.coat_gloss.is_some() {
            names.push("coat.gloss");
        }
        if self.coat_ior.is_some() {
            names.push("coat.ior");
        }
        if self.coat_tint.is_some() {
            names.push("coat.tint");
        }
        names
    }

    /// Applies the edit to `record`, keeping every channel the edit did not name.
    ///
    /// A record with no coat gains one with the window's defaults (full weight, 70 % gloss, glass
    /// index) before a coat channel is written, so a board can be given a satin finish in one act.
    /// A base channel on a coat-only record, or a fibre axis on a record with no decor, is refused
    /// with the record named.
    pub fn apply(&self, record: &Material) -> Result<Material, EditError> {
        if self.is_empty() {
            return Err(EditError::Empty);
        }
        let id = record.id();
        let base = if self.touches_base() {
            let Some(existing) = record.base() else {
                return Err(EditError::NoBase { id, name: record.name().to_owned(), field: self.first_base_field() });
            };
            let mut base = existing.clone();
            if let Some(colour) = self.colour {
                base = base.with_colour(colour)?;
            }
            if let Some(roughness) = self.roughness {
                base = base.with_roughness(roughness)?;
            }
            if let Some(metallic) = self.metallic {
                base = base.with_metallic(metallic)?;
            }
            if let Some(ior) = self.ior {
                base = base.with_ior(ior)?;
            }
            if let Some(specular) = self.specular {
                base = base.with_specular(specular)?;
            }
            if let Some(bump) = self.bump {
                base = base.with_bump(bump)?;
            }
            if let Some(fibre) = self.fibre_axis {
                let Some(decor) = base.decor().cloned() else {
                    return Err(EditError::NoDecor { id, name: record.name().to_owned() });
                };
                base = base.with_decor(Some(decor.with_fibre(fibre)));
            }
            Some(base)
        } else {
            record.base().cloned()
        };
        let coat = if self.touches_coat() {
            let mut coat = match record.coat() {
                Some(coat) => *coat,
                None => Coat::new(1.0, 70.0, Coat::IOR)?,
            };
            if let Some(weight) = self.coat_weight {
                coat = coat.with_weight(weight)?;
            }
            if let Some(gloss) = self.coat_gloss {
                coat = coat.with_gloss(gloss)?;
            }
            if let Some(ior) = self.coat_ior {
                coat = coat.with_ior(ior)?;
            }
            if let Some(tint) = self.coat_tint {
                coat = coat.with_tint(tint)?;
            }
            Some(coat)
        } else {
            record.coat().copied()
        };
        let name = self.name.clone().unwrap_or_else(|| record.name().to_owned());
        Ok(Material::new(id, name, base, coat)?)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use units::Length;

    use super::*;
    use crate::material::{Base, Decor, Turns};

    fn id(value: u32) -> MaterialId {
        MaterialId::new(value).expect("a non-zero id")
    }

    fn board() -> Material {
        let decor = Decor::new("textures/oak.png", Length::from_millimetres(600).expect("a length"), Turns::ALONG)
            .expect("a decor");
        let base = Base::new([0.6, 0.4, 0.2], Some(decor), 0.9, 0.0, 1.5, 0.0, [0.0; 3]).expect("a board");
        Material::of_base(id(1), "Oak", base).expect("a record")
    }

    #[test]
    fn one_channel_changes_and_the_rest_of_the_record_stays() {
        let edited = MaterialEdit { roughness: Some(0.35), ..MaterialEdit::default() }
            .apply(&board())
            .expect("the edit applies");
        let base = edited.base().expect("a board");
        assert_eq!(base.roughness(), 0.35);
        assert_eq!(base.colour(), [0.6, 0.4, 0.2]);
        assert_eq!(base.decor().map(Decor::picture), Some("textures/oak.png"));
        assert_eq!(edited.name(), "Oak");
    }

    #[test]
    fn a_finish_gloss_adds_a_coat_and_keeps_the_board_under_it() {
        let edited = MaterialEdit { coat_gloss: Some(50.0), ..MaterialEdit::default() }
            .apply(&board())
            .expect("the edit applies");
        let coat = edited.coat().expect("a coat appeared");
        assert_eq!(coat.weight(), 1.0);
        assert_eq!(coat.gloss(), 50.0);
        assert_eq!(edited.base().map(Base::roughness), Some(0.9));
        let reweighed = MaterialEdit { coat_weight: Some(0.4), ..MaterialEdit::default() }
            .apply(&edited)
            .expect("the weight changes");
        assert_eq!(reweighed.coat().map(Coat::gloss), Some(50.0));
        assert_eq!(reweighed.coat().map(Coat::weight), Some(0.4));
    }

    #[test]
    fn the_fibre_axis_turns_the_decor_and_a_record_without_one_refuses() {
        let edited = MaterialEdit { fibre_axis: Some(FibreAxis::Height), ..MaterialEdit::default() }
            .apply(&board())
            .expect("the edit applies");
        assert_eq!(edited.base().and_then(Base::decor).map(Decor::fibre), Some(FibreAxis::Height));
        let plain = Material::of_base(id(2), "Paint", Base::matte([0.9; 3]).expect("a board")).expect("a record");
        let error = MaterialEdit { fibre_axis: Some(FibreAxis::Height), ..MaterialEdit::default() }
            .apply(&plain)
            .expect_err("no decor, no fibre axis");
        assert!(matches!(error, EditError::NoDecor { .. }), "{error}");
    }

    #[test]
    fn a_value_out_of_range_names_the_field_and_the_range() {
        let error = MaterialEdit { roughness: Some(1.5), ..MaterialEdit::default() }
            .apply(&board())
            .expect_err("roughness past one");
        let text = error.to_string();
        assert!(text.contains("base roughness") && text.contains("1.5"), "{text}");
        let empty = MaterialEdit::default().apply(&board()).expect_err("nothing named");
        assert_eq!(empty, EditError::Empty);
    }

    #[test]
    fn a_base_channel_on_a_finish_record_is_refused_naming_the_record() {
        let finish =
            Material::new(id(9), "Lacquer", None, Some(Coat::glossed(90.0).expect("a coat"))).expect("a finish record");
        let error = MaterialEdit { roughness: Some(0.4), ..MaterialEdit::default() }
            .apply(&finish)
            .expect_err("a finish has no base");
        let text = error.to_string();
        assert!(text.contains("Lacquer") && text.contains("base roughness"), "{text}");
    }
}
