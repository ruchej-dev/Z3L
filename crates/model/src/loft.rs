//! A lofted body: a solid through two or more ordered closed planar sections (F2, ADR 0360).
//!
//! Each [`LoftSection`] is a closed `Path` in its own local `XY` plane — its stable segment ids and
//! its winding travel with it — and a rigid [`Placement`] that stands that plane in the body's
//! local frame. Consecutive sections may have different vertex counts and start corners, so the
//! common ring, the seam alignment, the winding rule and the closed shell are one definition in
//! `geom::loft`, read by the measured box, the parametric mesh and the geometry kernel alike.
//!
//! The body's own `path` mirrors the first section's contour so the generic outline query and the
//! scene file stay total; every loft edit keeps the mirror in step, and a loft carries no outline
//! holes.
//!
//! Changes when: the loft's stored data, its validation or the coordinate ceiling changes.

use geom::{DVec2, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::contour::{MAX_CONTOUR_COORDINATE, Path};
use crate::placement::Placement;
use crate::sweep::SweepEnds;

/// Smallest number of sections a loft accepts.
pub const MIN_LOFT_SECTIONS: usize = geom::loft::MIN_SECTIONS;

/// Largest number of sections a loft accepts.
pub const MAX_LOFT_SECTIONS: usize = geom::loft::MAX_SECTIONS;

/// Chord tolerance of a sampled section contour, in micrometres: the sweep's own tolerance.
pub const LOFT_SECTION_TOLERANCE_UM: f64 = crate::sweep::SWEEP_SECTION_TOLERANCE_UM;

/// One section of a loft: a closed contour in its local `XY` plane and the frame that places it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LoftSection {
    path: Path,
    placement: Placement,
}

impl LoftSection {
    /// Pairs a closed section contour with the placement of its plane in the body's local frame.
    pub const fn new(path: Path, placement: Placement) -> Self {
        Self { path, placement }
    }

    /// The closed section contour in its own local `XY` plane.
    pub const fn path(&self) -> &Path {
        &self.path
    }

    /// The placement of the section's plane in the body's local frame.
    pub const fn placement(&self) -> Placement {
        self.placement
    }
}

/// Serialized form of [`Loft`]; validation happens in its `TryFrom` implementation.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LoftWire {
    sections: Vec<LoftSection>,
    #[serde(default)]
    ends: SweepEnds,
}

/// A lofted body's feature: the ordered placed sections and how the two ends close.
#[derive(Clone, Debug, PartialEq)]
pub struct Loft {
    sections: Vec<LoftSection>,
    ends: SweepEnds,
}

/// Why a loft does not describe a solid the document can store.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum LoftError {
    /// The section list is shorter or longer than a loft accepts.
    #[error("a loft needs between {min} and {max} closed sections, got {count}")]
    SectionCount {
        /// The supplied section count.
        count: usize,
        /// The smallest accepted count.
        min: usize,
        /// The largest accepted count.
        max: usize,
    },
    /// A section's contour is not a closed chain.
    #[error("loft section {section} is open; a loft needs closed section contours")]
    OpenSection {
        /// Position of the rejected section.
        section: usize,
    },
    /// A section's contour cannot be sampled or is not a valid document ring.
    #[error("loft section {section} is not a valid contour: {message}")]
    SectionInvalid {
        /// Position of the rejected section.
        section: usize,
        /// The contour rule the section broke.
        message: String,
    },
    /// A section point lies outside the document's coordinate range.
    #[error("loft section {section} lies outside the supported coordinate range")]
    CoordinateOutOfRange {
        /// Position of the rejected section.
        section: usize,
    },
    /// A section carries an outline hole, which a loft cannot hold.
    #[error("a lofts body carries no outline holes")]
    Holes,
    /// The body's stored first outline does not match the loft's first section.
    #[error("a loft's outline must be its first section's contour")]
    FirstSectionMismatch,
    /// The section index is outside the loft.
    #[error("loft section {index} is outside a loft of {count} sections")]
    SectionIndex {
        /// The rejected index.
        index: usize,
        /// The number of sections the loft holds.
        count: usize,
    },
    /// A reorder did not name each section exactly once.
    #[error("a loft reorder must list every section index exactly once")]
    InvalidOrder,
    /// The section geometry or its common ring cannot be built.
    #[error(transparent)]
    Geometry(#[from] geom::loft::LoftError),
}

impl Loft {
    /// Validates the sections and the ends and stores them.
    ///
    /// Every section must be closed, enclose an area, not cross itself and wind the same way as
    /// the first; the aligned rings must build a closed shell of non-zero volume.
    pub fn new(sections: Vec<LoftSection>, ends: SweepEnds) -> Result<Self, LoftError> {
        let loft = Self { sections, ends };
        loft.validate()?;
        Ok(loft)
    }

    /// The ordered sections, at least two.
    pub fn sections(&self) -> &[LoftSection] {
        &self.sections
    }

    /// How the two ends close.
    pub const fn ends(&self) -> SweepEnds {
        self.ends
    }

    /// Replaces the whole ordered section list, keeping the end treatment.
    pub fn set_sections(&mut self, sections: Vec<LoftSection>) -> Result<(), LoftError> {
        let next = Self { sections, ..self.clone() };
        next.validate()?;
        self.sections = next.sections;
        Ok(())
    }

    /// Inserts one section at `index` (`0..=len`).
    pub fn add_section(&mut self, index: usize, section: LoftSection) -> Result<(), LoftError> {
        let count = self.sections.len();
        if index > count {
            return Err(LoftError::SectionIndex { index, count });
        }
        let mut sections = self.sections.clone();
        sections.insert(index, section);
        self.set_sections(sections)
    }

    /// Removes one section, refusing a removal that leaves fewer than two.
    pub fn remove_section(&mut self, index: usize) -> Result<(), LoftError> {
        let count = self.sections.len();
        if index >= count {
            return Err(LoftError::SectionIndex { index, count });
        }
        let mut sections = self.sections.clone();
        sections.remove(index);
        self.set_sections(sections)
    }

    /// Reorders the sections by a full permutation of their indices.
    pub fn reorder_sections(&mut self, order: &[usize]) -> Result<(), LoftError> {
        let count = self.sections.len();
        if order.len() != count {
            return Err(LoftError::InvalidOrder);
        }
        let mut seen = vec![false; count];
        let mut sections = Vec::with_capacity(count);
        for &index in order {
            let Some(slot) = seen.get_mut(index) else {
                return Err(LoftError::InvalidOrder);
            };
            if *slot {
                return Err(LoftError::InvalidOrder);
            }
            *slot = true;
            let Some(section) = self.sections.get(index) else {
                return Err(LoftError::InvalidOrder);
            };
            sections.push(section.clone());
        }
        self.set_sections(sections)
    }

    /// Replaces one section's contour and placement.
    pub fn set_section(&mut self, index: usize, section: LoftSection) -> Result<(), LoftError> {
        let count = self.sections.len();
        if index >= count {
            return Err(LoftError::SectionIndex { index, count });
        }
        let mut sections = self.sections.clone();
        let Some(slot) = sections.get_mut(index) else {
            return Err(LoftError::SectionIndex { index, count });
        };
        *slot = section;
        self.set_sections(sections)
    }

    /// Replaces the treatment of the two ends.
    pub fn set_ends(&mut self, ends: SweepEnds) -> Result<(), LoftError> {
        let next = Self { ends, ..self.clone() };
        next.validate()?;
        self.ends = ends;
        Ok(())
    }

    /// Validates the count, the closed and simple contours and the built shell.
    fn validate(&self) -> Result<(), LoftError> {
        let count = self.sections.len();
        if !(MIN_LOFT_SECTIONS..=MAX_LOFT_SECTIONS).contains(&count) {
            return Err(LoftError::SectionCount { count, min: MIN_LOFT_SECTIONS, max: MAX_LOFT_SECTIONS });
        }
        for (section, record) in self.sections.iter().enumerate() {
            if !record.path.is_closed() {
                return Err(LoftError::OpenSection { section });
            }
            let outside = |path: &Path| {
                let (min, max) = path.bounds_micrometres();
                min.iter()
                    .chain(max.iter())
                    .any(|value| value.unsigned_abs() > MAX_CONTOUR_COORDINATE.micrometres() as u64)
            };
            if outside(&record.path) {
                return Err(LoftError::CoordinateOutOfRange { section });
            }
            let placement = record.placement;
            if !placement.translation().is_finite() {
                return Err(LoftError::CoordinateOutOfRange { section });
            }
        }
        let sections = self.geom_sections()?;
        let rings = geom::loft::loft_rings(&sections)?;
        geom::loft::loft_shell(&rings, geom_ends(self.ends))?;
        Ok(())
    }

    /// The sections as the geometry layer's placed rings, in millimetres.
    pub fn geom_sections(&self) -> Result<Vec<geom::loft::Section>, LoftError> {
        let mut sections = Vec::with_capacity(self.sections.len());
        for (index, record) in self.sections.iter().enumerate() {
            let points = record
                .path
                .sampled_ring_points(LOFT_SECTION_TOLERANCE_UM)
                .map_err(|error| LoftError::SectionInvalid { section: index, message: error.to_string() })?;
            let points: Vec<DVec2> =
                points.iter().map(|point| DVec2::new(point[0].millimetres_f64(), point[1].millimetres_f64())).collect();
            sections.push(geom::loft::Section { points, frame: frame_of(record.placement) });
        }
        Ok(sections)
    }

    /// The end treatment in the geometry layer's form.
    pub fn geom_ends(&self) -> geom::sweep::SweepEnds {
        geom_ends(self.ends)
    }

    /// The measured local box of the lofted solid in millimetres, when the shell builds.
    pub(crate) fn bounds_mm(&self) -> Option<(DVec3, DVec3)> {
        let sections = self.geom_sections().ok()?;
        let rings = geom::loft::loft_rings(&sections).ok()?;
        let shell = geom::loft::loft_shell(&rings, geom_ends(self.ends)).ok()?;
        let mut min = DVec3::splat(f64::INFINITY);
        let mut max = DVec3::splat(f64::NEG_INFINITY);
        for point in &shell.positions {
            min = min.min(*point);
            max = max.max(*point);
        }
        if min.is_finite() && max.is_finite() { Some((min, max)) } else { None }
    }
}

impl TryFrom<LoftWire> for Loft {
    type Error = LoftError;

    fn try_from(wire: LoftWire) -> Result<Self, Self::Error> {
        Self::new(wire.sections, wire.ends)
    }
}

impl Serialize for Loft {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        LoftWire { sections: self.sections.clone(), ends: self.ends }.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Loft {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        LoftWire::deserialize(deserializer)?.try_into().map_err(serde::de::Error::custom)
    }
}

/// The end treatment in the geometry layer's form.
pub(crate) fn geom_ends(ends: SweepEnds) -> geom::sweep::SweepEnds {
    use crate::sweep::SweepEnd;
    geom::sweep::SweepEnds {
        start: match ends.start {
            SweepEnd::Cap => geom::sweep::SweepEnd::Cap,
            SweepEnd::Collapse => geom::sweep::SweepEnd::Collapse,
        },
        end: match ends.end {
            SweepEnd::Cap => geom::sweep::SweepEnd::Cap,
            SweepEnd::Collapse => geom::sweep::SweepEnd::Collapse,
        },
    }
}

/// The geometry frame of one placement, in millimetres.
pub(crate) fn frame_of(placement: Placement) -> geom::Frame {
    let rotation = placement.rotation();
    geom::Frame {
        origin: placement.translation(),
        x: rotation * DVec3::X,
        y: rotation * DVec3::Y,
        z: rotation * DVec3::Z,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::DQuat;
    use units::Length;

    use super::*;
    use crate::contour::Path;

    fn millimetres(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    fn square(size: i64) -> Path {
        Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(size), millimetres(size)]).expect("a square")
    }

    fn placed(z: i64, turn: i64) -> Placement {
        Placement::new(DVec3::new(0.0, 0.0, z as f64), DQuat::from_rotation_z((turn as f64).to_radians()))
            .expect("a placement")
    }

    fn sections() -> Vec<LoftSection> {
        vec![LoftSection::new(square(20), Placement::IDENTITY), LoftSection::new(square(10), placed(100, 0))]
    }

    #[test]
    fn a_loft_validates_its_sections_and_ends() {
        let loft = Loft::new(sections(), SweepEnds::NONE).expect("a loft");
        assert_eq!(loft.sections().len(), 2);
        assert!(loft.bounds_mm().is_some());

        let one = vec![LoftSection::new(square(10), Placement::IDENTITY)];
        assert!(matches!(Loft::new(one, SweepEnds::NONE), Err(LoftError::SectionCount { count: 1, .. })));

        let open = Path::polyline(vec![[Length::ZERO, Length::ZERO], [millimetres(10), Length::ZERO]], false)
            .expect("an open chain");
        let ring = vec![LoftSection::new(square(10), Placement::IDENTITY), LoftSection::new(open, placed(50, 0))];
        assert!(matches!(Loft::new(ring, SweepEnds::NONE), Err(LoftError::OpenSection { section: 1 })));

        // Two coincident sections enclose no volume.
        let coincident =
            vec![LoftSection::new(square(10), Placement::IDENTITY), LoftSection::new(square(10), Placement::IDENTITY)];
        assert!(matches!(
            Loft::new(coincident, SweepEnds::NONE),
            Err(LoftError::Geometry(geom::loft::LoftError::Empty))
        ));

        // An opposite winding between sections is refused by name.
        let reversed_path = Path::polyline(
            vec![
                [Length::ZERO, Length::ZERO],
                [Length::ZERO, millimetres(10)],
                [millimetres(10), millimetres(10)],
                [millimetres(10), Length::ZERO],
            ],
            true,
        )
        .expect("a clockwise ring");
        let reversed = LoftSection::new(reversed_path, placed(50, 0));
        let mixed = vec![LoftSection::new(square(10), Placement::IDENTITY), reversed];
        assert!(matches!(
            Loft::new(mixed, SweepEnds::NONE),
            Err(LoftError::Geometry(geom::loft::LoftError::Winding { .. }))
        ));

        // A crossing section is refused by name.
        let bow = Path::new(
            vec![
                crate::contour::ContourSegment::line([Length::ZERO, Length::ZERO], [millimetres(20), millimetres(10)])
                    .expect("line"),
                crate::contour::ContourSegment::line(
                    [millimetres(20), millimetres(10)],
                    [millimetres(20), Length::ZERO],
                )
                .expect("line"),
                crate::contour::ContourSegment::line([millimetres(20), Length::ZERO], [Length::ZERO, millimetres(6)])
                    .expect("line"),
                crate::contour::ContourSegment::line([Length::ZERO, millimetres(6)], [Length::ZERO, Length::ZERO])
                    .expect("line"),
            ],
            true,
        )
        .expect("a bow tie path");
        let crossing = vec![LoftSection::new(square(10), Placement::IDENTITY), LoftSection::new(bow, placed(50, 0))];
        assert!(Loft::new(crossing, SweepEnds::NONE).is_err(), "a crossing ring is refused");
    }

    #[test]
    fn a_loft_round_trips_and_edits_keep_its_invariants() {
        let mut loft = Loft::new(sections(), SweepEnds { start: crate::SweepEnd::Cap, end: crate::SweepEnd::Collapse })
            .expect("a loft");
        let text = serde_json::to_string(&loft).expect("serialize");
        let decoded: Loft = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(decoded, loft);

        let before = loft.clone();
        loft.reorder_sections(&[1, 0]).expect("reorder");
        assert_eq!(loft.sections()[0].placement().translation().z, 100.0);
        assert!(loft.reorder_sections(&[0, 0]).is_err(), "a duplicated index is refused");
        loft.reorder_sections(&[1, 0]).expect("restore order");
        assert_eq!(loft, before);

        loft.add_section(1, LoftSection::new(square(15), placed(50, 0))).expect("insert a middle section");
        assert_eq!(loft.sections().len(), 3);
        assert!(loft.add_section(9, LoftSection::new(square(5), placed(10, 0))).is_err());
        loft.remove_section(1).expect("remove the middle section");
        assert_eq!(loft, before);
        assert!(
            matches!(loft.remove_section(0), Err(LoftError::SectionCount { count: 1, .. })),
            "a loft that would be left with one section is refused"
        );
        assert_eq!(loft, before, "a refused edit leaves the sections as they stood");
    }
}
