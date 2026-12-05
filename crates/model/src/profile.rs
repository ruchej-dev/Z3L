//! The workshop's own numbers: the defaults a rule reads when the document carries none.
//!
//! These values are settings and never document data (`PROJECT.md`, §Domain specifications): a scene
//! file, a package and a product know nothing about the shop that made them, so the inspector reads
//! them from here and a workshop with another board changes one value instead of editing code
//! (ADR 0191). The record's values are the defaults, and a later session fills the same type from
//! the workspace settings (J12) without moving a rule.
//!
//! The type is plain data with a [`Default`] a caller can start from. It is deliberately small: a
//! field exists when a rule reads it, so the profile cannot drift into a second, unused copy of the
//! standards. The material, the drawer type, the edge type and the rail type a prototype will seed
//! from are the same setting one layer up and arrive with the prototypes that read them.
//!
//! The numbers travel as one versioned value, [`Standards`], so the file a workshop edits
//! (`app/src/settings_store.rs`, `standards.json`) and the value a rule reads are the same thing
//! (O2). Reading is the only place that judges them: a number outside its range is a sentence
//! naming the field, never a silent clamp, because a clamped gap measures the shop by a reveal it
//! never chose.
//!
//! Changes when: a rule needs a number the document cannot answer, and the workshop owns it.

use serde::{Deserialize, Serialize};
use units::Length;

/// The sheet a part is cut from, when neither the document nor the catalogue names one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sheet {
    /// The long side of the sheet.
    pub length: Length,
    /// The short side of the sheet.
    pub width: Length,
}

impl Default for Sheet {
    /// The 2800 x 2070 mm sheet the starter catalogue stocks, the commonest board a workshop buys.
    fn default() -> Self {
        Self { length: Length::from_micrometres(2_800_000), width: Length::from_micrometres(2_070_000) }
    }
}

/// The numbers a workshop builds by: gaps, tolerances, the rail's drop and the sheet.
///
/// Every field is a `Length` in whole micrometres, so a rule can compare it with the document
/// without a second unit. A missing field of a serialized profile takes its default, and a field
/// this build does not read is refused rather than ignored (`AGENTS.md` §4.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorkshopProfile {
    /// The clearance on each side of a shelf in its opening: the shelf is cut this much narrower
    /// than the span between its uprights, on both ends together with [`Self::shelf_loose`].
    pub shelf_gap: Length,
    /// How much narrower than the nominal shelf [`Self::shelf_gap`] allows still counts as loose.
    ///
    /// A shelf narrower than `opening - 2 * shelf_gap - shelf_loose` is a warning and not a fit.
    pub shelf_loose: Length,
    /// The gap between two fronts of a pair, and the reveal of a single front.
    pub door_gap: Length,
    /// How far a front's gap or width may drift from the nominal before it is a warning.
    pub door_tolerance: Length,
    /// How far the centre of a hanging rail stands below the underside of the top above it.
    pub rail_drop: Length,
    /// How far [`Self::rail_drop`] may drift before it is a warning.
    pub rail_tolerance: Length,
    /// The least clear distance between a hanging rail and a shelf.
    pub rail_clearance: Length,
    /// The sheet a part is cut from when no material names one.
    pub sheet: Sheet,
}

/// The widest a gap, a tolerance or a clearance may be: a hundred millimetres.
///
/// A reveal wider than a hand is a mistake in the file rather than a workshop's choice — nothing a
/// cabinet is assembled at needs more — so the reader refuses it and names the field.
pub const MAX_GAP: Length = Length::from_micrometres(100_000);

/// The furthest a hanging rail may stand below the top above it: a metre.
pub const MAX_RAIL_DROP: Length = Length::from_micrometres(1_000_000);

/// The narrowest sheet side a workshop's standards may name: a hundred millimetres.
pub const MIN_SHEET_SIDE: Length = Length::from_micrometres(100_000);

/// The widest sheet side a workshop's standards may name: ten metres.
pub const MAX_SHEET_SIDE: Length = Length::from_micrometres(10_000_000);

impl Default for WorkshopProfile {
    /// The numbers ADR 0191 records: a 2 mm shelf gap, a 2 mm front gap with a 0.5 mm tolerance, a
    /// rail 40 mm below the top with 5 mm of slack and 50 mm clear of a shelf, and a 2800 x 2070 mm
    /// sheet.
    fn default() -> Self {
        Self {
            shelf_gap: Length::from_micrometres(2_000),
            shelf_loose: Length::from_micrometres(2_000),
            door_gap: Length::from_micrometres(2_000),
            door_tolerance: Length::from_micrometres(500),
            rail_drop: Length::from_micrometres(40_000),
            rail_tolerance: Length::from_micrometres(5_000),
            rail_clearance: Length::from_micrometres(50_000),
            sheet: Sheet::default(),
        }
    }
}

impl WorkshopProfile {
    /// Checks every number against the range this build can measure with.
    ///
    /// The first field that fails is the one the sentence names, in the order the file lists them,
    /// so a workshop fixing a hand-edited file reads one mistake at a time instead of a list of
    /// them. Nothing is replaced: the caller keeps the defaults it had.
    pub fn validate(&self) -> Result<(), StandardsError> {
        let gap = |field, value: Length| within(field, value, Length::ZERO, MAX_GAP);
        gap("shelf_gap", self.shelf_gap)?;
        gap("shelf_loose", self.shelf_loose)?;
        gap("door_gap", self.door_gap)?;
        gap("door_tolerance", self.door_tolerance)?;
        gap("rail_tolerance", self.rail_tolerance)?;
        gap("rail_clearance", self.rail_clearance)?;
        within("rail_drop", self.rail_drop, Length::ZERO, MAX_RAIL_DROP)?;
        within("sheet", self.sheet.length, MIN_SHEET_SIDE, MAX_SHEET_SIDE)?;
        within("sheet", self.sheet.width, MIN_SHEET_SIDE, MAX_SHEET_SIDE)?;
        Ok(())
    }
}

/// The version of the standards file this build reads and writes.
///
/// A file from another version is a readable error and never a migration: before `1.0` a schema
/// bump changes the layout and deletes the old reader in the same change (`AGENTS.md` §4.5,
/// ADR 0096). It is its own number rather than `ui::settings::SETTINGS_VERSION`, because the two
/// files have their own lives — a workshop's numbers do not change when the interface does.
pub const STANDARDS_VERSION: u32 = 1;

/// The workshop's standards as one file: the schema version and the numbers it carries.
///
/// `standards.json` sits beside the workspace settings in the application's config directory, so a
/// shop moves its whole workspace by copying one folder (O2). A field the file leaves out takes
/// its record default; a key this build does not read is refused rather than ignored, and a
/// missing version is refused as version zero rather than defaulted into the current one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Standards {
    /// The schema version the file was written with.
    pub version: u32,
    /// The numbers themselves.
    pub profile: WorkshopProfile,
}

impl Default for Standards {
    /// The record's numbers at the version this build writes.
    fn default() -> Self {
        Self { version: STANDARDS_VERSION, profile: WorkshopProfile::default() }
    }
}

impl Standards {
    /// Parses a standards file, refusing a version this build does not read and any number
    /// outside its range.
    ///
    /// The version is probed before the full value is read, because `#[serde(default)]` would
    /// otherwise turn a missing version into the current one and a file from a later build would
    /// load with its unknown numbers silently dropped.
    pub fn read_json(text: &str) -> Result<Self, StandardsError> {
        #[derive(Deserialize)]
        struct Probe {
            #[serde(default)]
            version: u32,
        }
        let probe: Probe = serde_json::from_str(text).map_err(|error| StandardsError::Json(error.to_string()))?;
        if probe.version != STANDARDS_VERSION {
            return Err(StandardsError::Version { found: probe.version, expected: STANDARDS_VERSION });
        }
        let mut standards: Self =
            serde_json::from_str(text).map_err(|error| StandardsError::Json(error.to_string()))?;
        standards.version = STANDARDS_VERSION;
        standards.profile.validate()?;
        Ok(standards)
    }

    /// Serialises the standards as pretty JSON at the current version.
    pub fn to_json(&self) -> Result<String, StandardsError> {
        let current = Self { version: STANDARDS_VERSION, ..*self };
        serde_json::to_string_pretty(&current).map_err(|error| StandardsError::Json(error.to_string()))
    }
}

/// Why a standards file is not one this build can measure by.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum StandardsError {
    /// The text is not JSON, or it is not the shape [`Standards`] holds.
    #[error("the standards file is not readable: {0}")]
    Json(String),
    /// The file was written by another version of the program.
    #[error("the standards file is version {found}, and this build reads version {expected}")]
    Version {
        /// The version the file names.
        found: u32,
        /// The version this build reads.
        expected: u32,
    },
    /// A number is outside the range this build can measure with.
    #[error("the standards file names {field} as {value}, and this build takes {min} to {max}")]
    OutOfRange {
        /// The field, under the key the file spells it by.
        field: &'static str,
        /// The number the file names.
        value: Length,
        /// The smallest value the build accepts.
        min: Length,
        /// The largest value the build accepts.
        max: Length,
    },
}

/// [`Ok`] when `value` lies between `min` and `max`, both ends included.
fn within(field: &'static str, value: Length, min: Length, max: Length) -> Result<(), StandardsError> {
    if value < min || value > max {
        return Err(StandardsError::OutOfRange { field, value, min, max });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_record_defaults_are_inside_their_ranges() {
        assert_eq!(WorkshopProfile::default().validate(), Ok(()), "the numbers the record holds load");
        assert_eq!(Standards::default().version, STANDARDS_VERSION);
    }

    #[test]
    fn a_standards_file_round_trips_at_the_current_version() {
        let standards = Standards {
            version: STANDARDS_VERSION,
            profile: WorkshopProfile {
                door_gap: Length::from_millimetres(3).expect("a gap"),
                ..WorkshopProfile::default()
            },
        };
        let text = standards.to_json().expect("serialize");
        let read = Standards::read_json(&text).expect("read back");
        assert_eq!(read, standards);
        assert_eq!(read.profile.door_gap, Length::from_micrometres(3_000), "the file's number is the one rules read");
    }

    #[test]
    fn a_stale_standards_file_is_one_sentence_naming_both_versions() {
        let text = Standards::default().to_json().expect("serialize");
        let text = text
            .replace(&format!("\"version\": {STANDARDS_VERSION}"), &format!("\"version\": {}", STANDARDS_VERSION + 1));
        let error = Standards::read_json(&text).expect_err("a version this build does not read");
        assert_eq!(error, StandardsError::Version { found: STANDARDS_VERSION + 1, expected: STANDARDS_VERSION });
        let sentence = error.to_string();
        assert!(
            sentence.contains(&(STANDARDS_VERSION + 1).to_string())
                && sentence.contains(&STANDARDS_VERSION.to_string()),
            "the sentence names what it found and what it reads: {sentence}"
        );
    }

    #[test]
    fn a_missing_version_is_not_read_as_the_current_one() {
        let error = Standards::read_json(r#"{"profile": {"door_gap": 3000}}"#).expect_err("no version, no read");
        assert_eq!(error, StandardsError::Version { found: 0, expected: STANDARDS_VERSION });
    }

    #[test]
    fn a_number_outside_its_range_names_the_field_and_the_range() {
        let text = Standards::default().to_json().expect("serialize");
        let text =
            text.replace(&format!("\"door_gap\": {}", 2_000), &format!("\"door_gap\": {}", MAX_GAP.micrometres() + 1));
        let error = Standards::read_json(&text).expect_err("a gap wider than the range");
        assert_eq!(
            error,
            StandardsError::OutOfRange {
                field: "door_gap",
                value: Length::from_micrometres(MAX_GAP.micrometres() + 1),
                min: Length::ZERO,
                max: MAX_GAP,
            }
        );
        let sentence = error.to_string();
        assert!(
            sentence.contains("door_gap") && sentence.contains("100 mm"),
            "the sentence names the field and the range: {sentence}"
        );
    }

    #[test]
    fn a_short_sheet_side_is_refused_under_the_key_the_file_spells() {
        let text = Standards::default().to_json().expect("serialize");
        let text = text
            .replace(&format!("\"width\": {}", 2_070_000), &format!("\"width\": {}", MIN_SHEET_SIDE.micrometres() - 1));
        let error = Standards::read_json(&text).expect_err("a sheet narrower than the range");
        assert!(matches!(error, StandardsError::OutOfRange { field: "sheet", .. }), "{error}");
    }

    #[test]
    fn either_end_of_every_range_is_accepted() {
        let edges = WorkshopProfile {
            shelf_gap: MAX_GAP,
            shelf_loose: Length::ZERO,
            door_gap: Length::ZERO,
            door_tolerance: MAX_GAP,
            rail_drop: MAX_RAIL_DROP,
            rail_tolerance: MAX_GAP,
            rail_clearance: Length::ZERO,
            sheet: Sheet { length: MAX_SHEET_SIDE, width: MIN_SHEET_SIDE },
        };
        assert_eq!(edges.validate(), Ok(()), "a number at either end of its range is the workshop's choice");
    }

    #[test]
    fn the_defaults_are_the_numbers_the_record_holds() {
        let profile = WorkshopProfile::default();
        assert_eq!(profile.shelf_gap, Length::from_millimetres(2).expect("a length"));
        assert_eq!(profile.door_gap, Length::from_millimetres(2).expect("a length"));
        assert_eq!(profile.door_tolerance, Length::from_micrometres(500));
        assert_eq!(profile.rail_drop, Length::from_millimetres(40).expect("a length"));
        assert_eq!(profile.rail_tolerance, Length::from_millimetres(5).expect("a length"));
        assert_eq!(profile.rail_clearance, Length::from_millimetres(50).expect("a length"));
        assert_eq!(profile.sheet.length, Length::from_millimetres(2_800).expect("a length"));
        assert_eq!(profile.sheet.width, Length::from_millimetres(2_070).expect("a length"));
    }

    #[test]
    fn a_missing_field_takes_its_default_and_an_unknown_one_is_refused() {
        let read: WorkshopProfile = serde_json::from_str(r#"{"door_gap": 3000}"#).expect("a profile with one field");
        assert_eq!(read.door_gap, Length::from_micrometres(3_000));
        assert_eq!(read.rail_drop, WorkshopProfile::default().rail_drop, "the rest keeps its default");
        assert!(
            serde_json::from_str::<WorkshopProfile>(r#"{"door_gap": 3000, "door_gapp": 1}"#).is_err(),
            "a key the profile does not read is refused, not ignored"
        );
    }

    #[test]
    fn the_profile_round_trips_through_json() {
        let profile = WorkshopProfile { shelf_gap: Length::from_micrometres(4_000), ..WorkshopProfile::default() };
        let text = serde_json::to_string(&profile).expect("serialize");
        let read: WorkshopProfile = serde_json::from_str(&text).expect("read back");
        assert_eq!(read, profile);
    }
}
