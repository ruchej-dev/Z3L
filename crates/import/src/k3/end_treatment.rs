//! K3's end treatment (operation 25) as the document's end profile record.
//!
//! K3-Mebel's macro interface command 25 (`Установить торцевую обработку`) takes an input array
//! with the treatment type (3 is a roundover), the contour id, the side or corner number, the
//! finish section, the shift coefficient, the top and bottom radii and the offset and length along
//! the end. The grammar is documented at `wikimacro.k3info.ru` (pages «Установить торцевую
//! обработку» and «Прочитать торцевую обработку») and cited in `plan/notes/N39.md`; no project file
//! in the measured corpus states this record yet, so this module maps the operation's own input
//! array to [`model::EdgeProfile`] and leaves a file reader to hand it a record once one is
//! measured.
//!
//! Changes when: K3's operation-25 array or the document's end-profile record changes.

use model::{EdgeProfile, EdgeRef, FinishSection, ProfileTarget, RectEdge, ThicknessShift};
use units::Length;

use crate::error::ImportError;
use crate::scale::{MICROMETRES_PER_MILLIMETRE, micrometres};

/// One K3 operation-25 end treatment, in the document's units and typed record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Operation25 {
    /// The contour id: `1` is the main contour, `> 1` an insert/cutout contour.
    pub contour: u32,
    /// The side or corner number: `-1` the whole contour, `1/3/5/7` sides D/C/E/B, `2/4/6/8`
    /// corners and `>= 10` an element of a closed contour.
    pub side: i32,
    /// The finish section the treatment is included in.
    pub finish: FinishSection,
    /// The thickness shift coefficient in ten-thousandths.
    pub shift: ThicknessShift,
    /// The top radius at face `A`.
    pub top_radius: Length,
    /// The bottom radius at face `B`.
    pub bottom_radius: Length,
    /// The signed offset from the start (negative measures from the end).
    pub offset: Length,
    /// The signed length (zero reaches the end; negative measures from the end).
    pub length: Length,
}

impl Operation25 {
    /// Reads K3's operation-25 input array `[type, contour, side, section, coeff, a6, a7, offset, length]`.
    ///
    /// Type `0` is no treatment and answers `None`; type `1` (groove) and type `2` (chamfer) are
    /// refused by name because the document keeps those as its own records; type `3` is a
    /// roundover. The array indices follow K3's 1-based documentation: the slice's index 0 is
    /// `Array[1]`.
    pub fn parse(values: &[f64]) -> Result<Option<Self>, ImportError> {
        let field = |index: usize| -> Result<f64, ImportError> {
            values.get(index).copied().ok_or_else(|| malformed(format!("operation 25 is missing Array[{}]", index + 1)))
        };
        let kind = field(0)?;
        if !kind.is_finite() {
            return Err(malformed("operation 25 has no finite treatment type"));
        }
        if kind == 0.0 {
            return Ok(None);
        }
        if kind != 3.0 {
            return Err(malformed(format!(
                "operation 25 states treatment type {kind}; only 3 (roundover) is a profile record"
            )));
        }
        let contour = whole_number(field(1)?, "contour id")?;
        if contour == 0 || contour > i64::from(u32::MAX) {
            return Err(malformed(format!("operation 25 states contour id {contour}")));
        }
        let side = whole_number(field(2)?, "side or corner number")?;
        let side = i32::try_from(side).map_err(|_| malformed("operation 25 side number does not fit"))?;
        let section = whole_number(field(3)?, "finish section")?;
        let section = u8::try_from(section).map_err(|_| malformed("operation 25 finish section does not fit"))?;
        let finish = FinishSection::from_k3_code(section)
            .ok_or_else(|| malformed(format!("operation 25 names finish section {section}, outside 1..=12")))?;
        let coefficient = field(4)?;
        if !coefficient.is_finite() {
            return Err(malformed("operation 25 states a non-finite shift coefficient"));
        }
        let parts = (coefficient * f64::from(model::SHIFT_ONE)).round();
        if !(0.0..=f64::from(model::SHIFT_ONE)).contains(&parts) {
            return Err(malformed(format!("operation 25 shift coefficient {coefficient} is outside 0..=1")));
        }
        let shift = ThicknessShift::from_parts(parts as i32)
            .map_err(|error| malformed(format!("operation 25 shift coefficient: {error}")))?;
        let top_radius = length(field(5)?, "top radius")?;
        let bottom_radius = length(field(6)?, "bottom radius")?;
        if top_radius.is_negative() || bottom_radius.is_negative() || (top_radius.is_zero() && bottom_radius.is_zero())
        {
            return Err(malformed("operation 25 roundover radii must be non-negative and not both zero"));
        }
        let offset = length(field(7)?, "start offset")?;
        let length_value = length(field(8)?, "treatment length")?;
        Ok(Some(Self {
            contour: u32::try_from(contour).map_err(|_| malformed("operation 25 contour id does not fit"))?,
            side,
            finish,
            shift,
            top_radius,
            bottom_radius,
            offset,
            length: length_value,
        }))
    }

    /// The target of the operation on the main contour of a rectangular panel.
    ///
    /// Side `D` (`1`) is the bottom edge, `C` (`3`) the right, `E` (`5`) the top and `B` (`7`) the
    /// left; `-1` targets the whole contour. An insert contour needs the cutout record id, so a
    /// caller maps it through [`Self::profile_on`] with the document's own id; a corner or an
    /// element of a closed contour is refused by name.
    pub fn target_on_rectangle(self) -> Result<ProfileTarget, ImportError> {
        if self.contour != 1 {
            return Err(malformed(format!(
                "operation 25 names contour {}; an insert contour needs its document cutout id",
                self.contour
            )));
        }
        match self.side {
            -1 => Ok(ProfileTarget::WholeContour),
            1 => Ok(ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Bottom.id() } }),
            3 => Ok(ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Right.id() } }),
            5 => Ok(ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Top.id() } }),
            7 => Ok(ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Left.id() } }),
            other => {
                Err(malformed(format!("operation 25 side or corner {other} is not an end of a rectangular panel")))
            }
        }
    }

    /// The profile record on `target`, or `None` when the array is longer than the operation's
    /// fields or the radii are not a usable section.
    pub fn profile_on(self, target: ProfileTarget) -> Result<EdgeProfile, ImportError> {
        let profile = EdgeProfile::postform(target, self.top_radius, self.bottom_radius, self.shift)
            .map_err(|error| malformed(format!("operation 25 profile: {error}")))?;
        Ok(profile
            .with_span(self.offset, self.length)
            .map_err(|error| malformed(format!("operation 25 span: {error}")))?
            .with_finish(self.finish))
    }

    /// The profile record on the main contour of a rectangular panel.
    pub fn profile(self) -> Result<EdgeProfile, ImportError> {
        let target = self.target_on_rectangle()?;
        self.profile_on(target)
    }
}

fn malformed(reason: impl Into<String>) -> ImportError {
    ImportError::K3 { offset: 0, reason: reason.into() }
}

fn whole_number(value: f64, what: &str) -> Result<i64, ImportError> {
    if !value.is_finite() || (value - value.round()).abs() > 1.0e-6 {
        return Err(malformed(format!("operation 25 {what} {value} is not a whole number")));
    }
    let rounded = value.round();
    if rounded < i64::MIN as f64 || rounded > i64::MAX as f64 {
        return Err(malformed(format!("operation 25 {what} does not fit")));
    }
    Ok(rounded as i64)
}

fn length(value: f64, what: &str) -> Result<Length, ImportError> {
    micrometres(value, MICROMETRES_PER_MILLIMETRE)
        .map_err(|_| malformed(format!("operation 25 {what} {value} mm is not a document length")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use model::MachiningId;

    const SAMPLE: &str = include_str!("../../tests/fixtures/k3/operation-25.json");

    #[test]
    fn an_operation_25_sample_imports_to_the_end_profile_record() {
        let values: Vec<f64> = serde_json::from_str(SAMPLE).expect("the sample array");
        let operation = Operation25::parse(&values).expect("operation 25 parses").expect("a treatment");
        assert_eq!(operation.contour, 1);
        assert_eq!(operation.side, 3, "side C is the right edge");
        assert_eq!(operation.finish, FinishSection::FaceA);
        assert_eq!(operation.shift.parts(), 2_500);
        let profile = operation.profile().expect("the profile record");
        assert_eq!(profile.target(), ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Right.id() } });
        assert_eq!(profile.top_radius(), Length::from_millimetres(6).expect("mm"));
        assert_eq!(profile.bottom_radius(), Length::from_millimetres(2).expect("mm"));
        assert_eq!(profile.shift().parts(), 2_500);
        assert_eq!(profile.offset(), Length::from_millimetres(20).expect("mm"));
        assert_eq!(profile.length(), Length::from_millimetres(300).expect("mm"));
        assert_eq!(profile.finish(), Some(FinishSection::FaceA));
        assert_eq!(
            operation
                .profile_on(ProfileTarget::Cutout { machining: MachiningId::new(9).expect("id") })
                .expect("a cutout target")
                .target(),
            ProfileTarget::Cutout { machining: MachiningId::new(9).expect("id") }
        );
    }

    #[test]
    fn operation_25_refuses_types_and_targets_it_cannot_hold_by_name() {
        let values: Vec<f64> = serde_json::from_str(SAMPLE).expect("the sample array");
        let mut absent = values.clone();
        absent[0] = 0.0;
        assert!(Operation25::parse(&absent).expect("absent parses").is_none());
        let mut groove = values.clone();
        groove[0] = 1.0;
        let error = Operation25::parse(&groove).expect_err("groove is not a roundover profile");
        assert!(error.to_string().contains("treatment type 1"), "{error}");
        let mut corner = values.clone();
        corner[2] = 2.0;
        let operation = Operation25::parse(&corner).expect("parses").expect("a treatment");
        let error = operation.target_on_rectangle().expect_err("a corner is not a rectangle end");
        assert!(error.to_string().contains("side or corner 2"), "{error}");
        let mut insert = values;
        insert[1] = 4.0;
        let operation = Operation25::parse(&insert).expect("parses").expect("a treatment");
        let error = operation.target_on_rectangle().expect_err("an insert needs its cutout id");
        assert!(error.to_string().contains("contour 4"), "{error}");
    }
}
