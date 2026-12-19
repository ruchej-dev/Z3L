//! The sweep tool's draft: a section carried along a guided spine, before its one command (F1).
//!
//! The `model.create.sweep` cell arms a default flame-like body: a teardrop section carried along an
//! S-shaped spine that tapers and turns to a collapsed tip. The draft holds the body and the
//! placement the pointer gives it; every number stays view state until the one
//! `object.sweep.create` command, so the preview the viewport paints is the body the command stores
//! and Escape costs no undo entry (ADR 0093, ADR 0353).
//!
//! Changes when: the default flame, the numbers the sweep card edits or the create request change.

use engine::ObjectSweepCreate;
use model::{Constructive, ConstructiveError, Feature, Id, Path, Placement, Sweep, SweepEnd, SweepEnds, SweepStation};
use units::{Degrees, Length};

/// Smallest tangent angle the tool card offers, in degrees: the section plane stays below a right
/// angle to the guide tangent.
pub const MIN_SWEEP_ANGLE_DEGREES: f64 = -89.0;

/// Largest tangent angle the tool card offers, in degrees.
pub const MAX_SWEEP_ANGLE_DEGREES: f64 = 89.0;

/// A length of whole millimetres as the document's micrometres.
const fn mm(value: i64) -> Length {
    Length::from_micrometres(value.saturating_mul(1_000))
}

/// The default flame's section: a teardrop bulb with its point at the top of the local `XY` plane.
fn flame_section() -> Option<Path> {
    let points = vec![
        [Length::ZERO, mm(14)],
        [mm(4), mm(6)],
        [mm(6), mm(1)],
        [mm(5), mm(-4)],
        [mm(2), mm(-7)],
        [Length::ZERO, mm(-8)],
        [mm(-2), mm(-7)],
        [mm(-5), mm(-4)],
        [mm(-6), mm(1)],
        [mm(-4), mm(6)],
    ];
    Path::polyline(points, true).ok()
}

/// The default flame's spine: an S-curve of 120 mm that turns and tapers toward its tip.
fn flame_stations() -> Vec<SweepStation> {
    let zero = [Length::ZERO, Length::ZERO, Length::ZERO];
    vec![
        SweepStation::at(zero),
        SweepStation {
            at: [mm(16), Length::ZERO, mm(52)],
            via: Some([mm(12), Length::ZERO, mm(22)]),
            scale: 760,
            twist: Degrees::from_millidegrees(25_000),
        },
        SweepStation {
            at: [mm(-2), Length::ZERO, mm(118)],
            via: Some([mm(4), Length::ZERO, mm(82)]),
            scale: 320,
            twist: Degrees::from_millidegrees(-15_000),
        },
    ]
}

/// The default flame's two ends: a capped foot and a collapsed tip.
fn flame_ends() -> SweepEnds {
    SweepEnds { start: SweepEnd::Cap, end: SweepEnd::Collapse }
}

/// The sweep tool's live draft: the body before its one command and where the pointer places it.
#[derive(Clone, Debug, PartialEq)]
pub struct SweepDraft {
    section: Path,
    stations: Vec<SweepStation>,
    orientation: Degrees,
    ends: SweepEnds,
    placement: Placement,
}

impl SweepDraft {
    /// The default flame-like teardrop at `placement`, or `None` when the document refuses it.
    pub fn flame(placement: Placement) -> Option<Self> {
        let draft = Self {
            section: flame_section()?,
            stations: flame_stations(),
            orientation: Degrees::ZERO,
            ends: flame_ends(),
            placement,
        };
        draft.constructive().ok()?;
        Some(draft)
    }

    /// Where the draft stands in its parent's frame: the pointer's point on the work plane.
    pub const fn placement(&self) -> Placement {
        self.placement
    }

    /// Moves the draft to a new placement on the work plane.
    pub fn set_placement(&mut self, placement: Placement) {
        self.placement = placement;
    }

    /// The fixed angle of the section plane to the guide tangent.
    pub const fn orientation(&self) -> Degrees {
        self.orientation
    }

    /// Sets the fixed tangent angle in whole degrees, clamped to the accepted range.
    pub fn set_orientation_degrees(&mut self, degrees: f64) {
        if !degrees.is_finite() {
            return;
        }
        let rounded = degrees.round().clamp(MIN_SWEEP_ANGLE_DEGREES, MAX_SWEEP_ANGLE_DEGREES) as i64;
        let millidegrees = rounded.saturating_mul(1_000);
        if (MIN_SWEEP_ANGLE_DEGREES as i64 * 1_000..=MAX_SWEEP_ANGLE_DEGREES as i64 * 1_000).contains(&millidegrees) {
            self.orientation = Degrees::from_millidegrees(millidegrees);
        }
    }

    /// The constructive body the draft describes.
    pub fn constructive(&self) -> Result<Constructive, ConstructiveError> {
        let sweep = Sweep::new(self.stations.clone(), self.orientation, self.ends)?;
        Constructive::new(self.section.clone(), Vec::new(), vec![Feature::Sweep(sweep)])
    }

    /// The `object.sweep.create` request the commit dispatches for a node named `name`.
    pub fn create_request(&self, parent: Id, name: String) -> ObjectSweepCreate {
        ObjectSweepCreate {
            parent,
            name,
            placement: self.placement,
            section: self.section.clone(),
            stations: self.stations.clone(),
            orientation: self.orientation,
            ends: self.ends,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_default_flame_is_a_valid_swept_body_a_teardrop_section_with_a_collapsed_tip() {
        let draft = SweepDraft::flame(Placement::IDENTITY).expect("the default flame builds");
        let body = draft.constructive().expect("a valid constructive body");
        let sweep = body.sweep_feature().expect("a sweep base");
        assert_eq!(sweep.stations().len(), 3);
        assert_eq!(sweep.ends().end, SweepEnd::Collapse, "the tip closes to a point");
        assert_eq!(sweep.orientation(), Degrees::ZERO);
        let request = draft.create_request(Id::new(1).expect("id"), "Flame".to_owned());
        assert_eq!(request.stations, sweep.stations(), "the request carries the previewed body");
        assert_eq!(request.section, *body.path());
    }

    #[test]
    fn the_angle_clamps_to_the_accepted_range_and_turns_the_section_plane() {
        let mut draft = SweepDraft::flame(Placement::IDENTITY).expect("the default flame");
        draft.set_orientation_degrees(30.0);
        assert_eq!(draft.orientation().degrees_f64(), 30.0);
        draft.set_orientation_degrees(120.0);
        assert_eq!(draft.orientation().degrees_f64(), 89.0, "an angle past a right angle is clamped");
        draft.set_orientation_degrees(-500.0);
        assert_eq!(draft.orientation().degrees_f64(), -89.0);
        draft.set_orientation_degrees(f64::NAN);
        assert_eq!(draft.orientation().degrees_f64(), -89.0, "a non-finite angle leaves the draft alone");
    }
}
