//! Photometric profiles in the IESNA LM-63 form and their candela lookup.
//!
//! A luminaire profile is a small table of candela values against vertical and horizontal angles, and
//! it belongs to the light it describes: the document stores the parsed table, so a saved scene
//! renders the same light on every machine without a second file (Y32). The parser reads type C
//! (`photometric type 1`) profiles with `TILT=NONE` — the shape a workshop's luminaire files have —
//! and refuses every other form by name rather than guessing a coordinate system.
//!
//! Angles are degrees: a vertical angle of `0` points at nadir, along the light's local `-Z`; `180`
//! points at zenith. A horizontal angle is measured anticlockwise from the light's local `+X`. The
//! lookup interpolates bilinearly between the table's rows and columns and answers zero for a
//! direction outside the measured cone.

use geom::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The largest IESNA file the parser reads, in bytes.
pub const MAX_IES_BYTES: usize = 1 << 20;
/// The largest number of vertical angles a profile may carry.
pub const MAX_IES_VERTICAL_ANGLES: usize = 256;
/// The largest number of horizontal angles a profile may carry.
pub const MAX_IES_HORIZONTAL_ANGLES: usize = 256;
/// The largest number of candela values a profile may carry.
pub const MAX_IES_VALUES: usize = 65_536;
/// The largest candela value or multiplier a profile may carry.
pub const MAX_IES_CANDELA: f32 = 1_000_000.0;

/// A parsed IESNA LM-63 type C photometric profile.
///
/// The table is row-major: `candela` holds `vertical * horizontal` values, one row per vertical
/// angle and each row ordered by the horizontal angles. `vertical_angles` and `horizontal_angles`
/// are strictly ascending inside `0..=180` and `0..=360` degrees.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IesProfile {
    vertical_angles: Vec<f32>,
    horizontal_angles: Vec<f32>,
    candela: Vec<f32>,
}

impl IesProfile {
    /// Builds a profile from its table after checking sizes, ordering and candela values.
    pub fn new(vertical_angles: Vec<f32>, horizontal_angles: Vec<f32>, candela: Vec<f32>) -> Result<Self, IesError> {
        let profile = Self { vertical_angles, horizontal_angles, candela };
        profile.validate()?;
        Ok(profile)
    }

    /// Reads an IESNA LM-63 type C profile with `TILT=NONE` from its text.
    pub fn parse(text: &str) -> Result<Self, IesError> {
        if text.len() > MAX_IES_BYTES {
            return Err(IesError::TooLarge);
        }
        let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let Some(first) = lines.next() else { return Err(IesError::MissingHeader) };
        if !first.starts_with("IESNA") {
            return Err(IesError::MissingHeader);
        }
        let mut tilt = None;
        for line in lines.by_ref() {
            if let Some(rest) = line.strip_prefix("TILT=") {
                tilt = Some(rest.trim().to_owned());
                break;
            }
        }
        let Some(tilt) = tilt else { return Err(IesError::MissingTilt) };
        if !tilt.eq_ignore_ascii_case("NONE") {
            return Err(IesError::UnsupportedTilt { found: tilt });
        }
        let rest: String = lines.collect::<Vec<_>>().join(" ");
        let tokens: Vec<&str> = rest.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()).collect();
        let mut cursor = 0usize;
        let mut next = |what: &'static str| -> Result<f64, IesError> {
            let token = tokens.get(cursor).copied().ok_or(IesError::Truncated { what })?;
            cursor += 1;
            let value: f64 = token.parse().map_err(|_| IesError::NotANumber { what, found: token.to_owned() })?;
            if !value.is_finite() {
                return Err(IesError::NotANumber { what, found: token.to_owned() });
            }
            Ok(value)
        };

        let lamps = next("the number of lamps")?;
        if !(1.0..=f64::from(MAX_IES_CANDELA)).contains(&lamps) {
            return Err(IesError::HeaderValue { what: "the number of lamps", found: format!("{lamps}") });
        }
        let lumens = next("the lumens per lamp")?;
        if lumens < 0.0 || lumens > 1.0e12 {
            return Err(IesError::HeaderValue { what: "the lumens per lamp", found: format!("{lumens}") });
        }
        let multiplier = next("the candela multiplier")?;
        if !(0.0..=f64::from(MAX_IES_CANDELA)).contains(&multiplier) {
            return Err(IesError::HeaderValue { what: "the candela multiplier", found: format!("{multiplier}") });
        }
        let vertical_count = whole(next("the vertical angle count")?)?;
        if !(1..=MAX_IES_VERTICAL_ANGLES as i64).contains(&vertical_count) {
            return Err(IesError::VerticalCount { found: vertical_count });
        }
        let horizontal_count = whole(next("the horizontal angle count")?)?;
        if !(1..=MAX_IES_HORIZONTAL_ANGLES as i64).contains(&horizontal_count) {
            return Err(IesError::HorizontalCount { found: horizontal_count });
        }
        let photometric_type = whole(next("the photometric type")?)?;
        if photometric_type != 1 {
            return Err(IesError::UnsupportedPhotometricType { found: photometric_type });
        }
        let units_type = whole(next("the units type")?)?;
        if units_type != 1 && units_type != 2 {
            return Err(IesError::HeaderValue { what: "the units type", found: format!("{units_type}") });
        }
        for what in ["the luminaire width", "the luminaire length", "the luminaire height"] {
            let _ = next(what)?;
        }
        let _ = next("the ballast factor")?;
        let _ = next("the future use field")?;
        let watts = next("the input watts")?;
        if watts < 0.0 {
            return Err(IesError::HeaderValue { what: "the input watts", found: format!("{watts}") });
        }
        let nv = vertical_count as usize;
        let nh = horizontal_count as usize;
        let value_count = nv.checked_mul(nh).ok_or(IesError::TooManyValues { vertical: nv, horizontal: nh })?;
        if value_count > MAX_IES_VALUES {
            return Err(IesError::TooManyValues { vertical: nv, horizontal: nh });
        }
        let mut vertical_angles = Vec::with_capacity(nv);
        for _ in 0..nv {
            vertical_angles.push(next("a vertical angle")? as f32);
        }
        let mut horizontal_angles = Vec::with_capacity(nh);
        for _ in 0..nh {
            horizontal_angles.push(next("a horizontal angle")? as f32);
        }
        let mut candela = Vec::with_capacity(value_count);
        for index in 0..value_count {
            let raw = next("a candela value")?;
            let scaled = raw * multiplier;
            if !scaled.is_finite() || !(0.0..=f64::from(MAX_IES_CANDELA)).contains(&scaled) {
                return Err(IesError::Candela { index });
            }
            candela.push(scaled as f32);
        }
        Self::new(vertical_angles, horizontal_angles, candela)
    }

    /// The vertical angles, ascending in degrees from nadir.
    pub fn vertical_angles(&self) -> &[f32] {
        &self.vertical_angles
    }

    /// The horizontal angles, ascending in degrees from local `+X`.
    pub fn horizontal_angles(&self) -> &[f32] {
        &self.horizontal_angles
    }

    /// The row-major candela table, `vertical * horizontal` values.
    pub fn candela(&self) -> &[f32] {
        &self.candela
    }

    /// Checks the table's sizes, ordering and candela range.
    pub fn validate(&self) -> Result<(), IesError> {
        let nv = self.vertical_angles.len();
        let nh = self.horizontal_angles.len();
        if nv == 0 || nv > MAX_IES_VERTICAL_ANGLES {
            return Err(IesError::VerticalCount { found: i64::try_from(nv).unwrap_or(i64::MAX) });
        }
        if nh == 0 || nh > MAX_IES_HORIZONTAL_ANGLES {
            return Err(IesError::HorizontalCount { found: i64::try_from(nh).unwrap_or(i64::MAX) });
        }
        let expected = nv.checked_mul(nh).ok_or(IesError::TooManyValues { vertical: nv, horizontal: nh })?;
        if expected > MAX_IES_VALUES {
            return Err(IesError::TooManyValues { vertical: nv, horizontal: nh });
        }
        let mut previous = f32::NEG_INFINITY;
        for (index, angle) in self.vertical_angles.iter().copied().enumerate() {
            if !angle.is_finite() || !(0.0..=180.0).contains(&angle) || angle <= previous {
                return Err(IesError::VerticalAngles { index });
            }
            previous = angle;
        }
        previous = f32::NEG_INFINITY;
        for (index, angle) in self.horizontal_angles.iter().copied().enumerate() {
            if !angle.is_finite() || !(0.0..=360.0).contains(&angle) || angle <= previous {
                return Err(IesError::HorizontalAngles { index });
            }
            previous = angle;
        }
        if self.candela.len() != expected {
            return Err(IesError::ValueCount { expected, found: self.candela.len() });
        }
        for (index, value) in self.candela.iter().copied().enumerate() {
            if !value.is_finite() || !(0.0..=MAX_IES_CANDELA).contains(&value) {
                return Err(IesError::Candela { index });
            }
        }
        Ok(())
    }

    /// The candela value at one azimuth and vertical angle in degrees.
    ///
    /// A direction outside the measured vertical span answers zero: a luminaire profile describes its
    /// emitting cone, not a value to extrapolate. Horizontally, a table that reaches `360` wraps; a
    /// partial table clamps to its first and last column.
    pub fn candela_at(&self, azimuth: f32, vertical: f32) -> f32 {
        let nv = self.vertical_angles.len();
        let nh = self.horizontal_angles.len();
        if nv == 0 || nh == 0 || self.candela.len() != nv.saturating_mul(nh) {
            return 0.0;
        }
        if !azimuth.is_finite() || !vertical.is_finite() {
            return 0.0;
        }
        let first_v = self.vertical_angles[0];
        let last_v = self.vertical_angles[nv - 1];
        let (v0, v1, tv) = if nv == 1 {
            if (vertical - first_v).abs() > 0.5 {
                return 0.0;
            }
            (0, 0, 0.0)
        } else {
            if vertical < first_v || vertical > last_v {
                return 0.0;
            }
            let upper = self.vertical_angles.partition_point(|angle| *angle <= vertical);
            if upper == 0 {
                (0, 1, 0.0)
            } else if upper >= nv {
                (nv - 2, nv - 1, 1.0)
            } else {
                let a = self.vertical_angles[upper - 1];
                let b = self.vertical_angles[upper];
                let t = if b > a { (vertical - a) / (b - a) } else { 0.0 };
                (upper - 1, upper, t.clamp(0.0, 1.0))
            }
        };
        let (h0, h1, th) = self.horizontal_bracket(azimuth, nh);
        let at = |v: usize, h: usize| -> f32 { self.candela.get(v * nh + h).copied().unwrap_or(0.0) };
        let low = at(v0, h0) * (1.0 - th) + at(v0, h1) * th;
        let high = at(v1, h0) * (1.0 - th) + at(v1, h1) * th;
        low * (1.0 - tv) + high * tv
    }

    /// The two horizontal columns around `azimuth` and the interpolation weight.
    fn horizontal_bracket(&self, azimuth: f32, nh: usize) -> (usize, usize, f32) {
        if nh == 1 {
            return (0, 0, 0.0);
        }
        let first = self.horizontal_angles[0];
        let last = self.horizontal_angles[nh - 1];
        let wraps = first <= 1.0e-4 && (last - 360.0).abs() <= 1.0e-3;
        let mut azimuth = azimuth.rem_euclid(360.0);
        if wraps {
            if azimuth < first {
                azimuth += 360.0;
            }
        } else if azimuth < first {
            return (0, 1, 0.0);
        } else if azimuth > last {
            return (nh - 2, nh - 1, 1.0);
        }
        let upper = self.horizontal_angles.partition_point(|angle| *angle <= azimuth);
        if upper == 0 {
            return (0, 1, 0.0);
        }
        if upper >= nh {
            if wraps {
                // Between the last angle (360) and the first (0) of the next turn.
                let a = last;
                let b = first + 360.0;
                let t = if b > a { ((azimuth - a) / (b - a)).clamp(0.0, 1.0) } else { 0.0 };
                return (nh - 1, 0, t);
            }
            return (nh - 2, nh - 1, 1.0);
        }
        let a = self.horizontal_angles[upper - 1];
        let b = self.horizontal_angles[upper];
        let t = if b > a { (azimuth - a) / (b - a) } else { 0.0 };
        (upper - 1, upper, t.clamp(0.0, 1.0))
    }

    /// The candela value toward a direction in the light's own local frame.
    ///
    /// The local `-Z` axis is nadir (vertical angle zero) and `+X` is the zero azimuth, matching
    /// the direction a rectangular and a point light emit along.
    pub fn candela_toward(&self, direction_local: DVec3) -> f32 {
        if !direction_local.is_finite() {
            return 0.0;
        }
        let Some(unit) = direction_local.try_normalize() else { return 0.0 };
        let vertical = (-unit.z).clamp(-1.0, 1.0).acos().to_degrees() as f32;
        let azimuth = unit.y.atan2(unit.x).to_degrees().rem_euclid(360.0) as f32;
        self.candela_at(azimuth, vertical)
    }
}

fn whole(value: f64) -> Result<i64, IesError> {
    let rounded = value.round();
    if !rounded.is_finite() || (value - rounded).abs() > 1.0e-6 || rounded.abs() > 1.0e15 {
        return Err(IesError::HeaderValue { what: "an angle count", found: format!("{value}") });
    }
    Ok(rounded as i64)
}

/// Why an IES profile was refused.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum IesError {
    /// The file text is larger than the parser reads.
    #[error("an IES profile is at most {MAX_IES_BYTES} bytes")]
    TooLarge,
    /// The text does not start with the IESNA header line.
    #[error("the IES profile has no IESNA header")]
    MissingHeader,
    /// The text has no `TILT=` line.
    #[error("the IES profile has no TILT line")]
    MissingTilt,
    /// Only `TILT=NONE` is read; an included tilt table needs its geometry known.
    #[error("the IES profile uses TILT={found}; only TILT=NONE is supported")]
    UnsupportedTilt {
        /// The tilt word the file carried.
        found: String,
    },
    /// A photometric header token is not a number.
    #[error("the IES profile's {what} is not a number (`{found}`)")]
    NotANumber {
        /// The field being read.
        what: &'static str,
        /// The token the file carried.
        found: String,
    },
    /// A photometric header number is outside its range.
    #[error("the IES profile's {what} is outside its range (`{found}`)")]
    HeaderValue {
        /// The field being read.
        what: &'static str,
        /// The value the file carried.
        found: String,
    },
    /// The table has too few or too many vertical angles.
    #[error("the IES profile has {found} vertical angles; 1 to {MAX_IES_VERTICAL_ANGLES} are accepted")]
    VerticalCount {
        /// The count found.
        found: i64,
    },
    /// The table has too few or too many horizontal angles.
    #[error("the IES profile has {found} horizontal angles; 1 to {MAX_IES_HORIZONTAL_ANGLES} are accepted")]
    HorizontalCount {
        /// The count found.
        found: i64,
    },
    /// The table names more candela values than a profile may carry.
    #[error("the IES profile's {vertical} by {horizontal} table exceeds {MAX_IES_VALUES} values")]
    TooManyValues {
        /// The vertical count.
        vertical: usize,
        /// The horizontal count.
        horizontal: usize,
    },
    /// The file ends before a needed number.
    #[error("the IES profile ends before {what}")]
    Truncated {
        /// The field that was missing.
        what: &'static str,
    },
    /// A photometric type other than C.
    #[error("the IES profile declares photometric type {found}; only type C (1) is supported")]
    UnsupportedPhotometricType {
        /// The declared type.
        found: i64,
    },
    /// Vertical angles are not strictly ascending inside `0..=180`.
    #[error("the IES profile's vertical angle {index} breaks the ascending rule inside 0..=180 degrees")]
    VerticalAngles {
        /// The offending index.
        index: usize,
    },
    /// Horizontal angles are not strictly ascending inside `0..=360`.
    #[error("the IES profile's horizontal angle {index} breaks the ascending rule inside 0..=360 degrees")]
    HorizontalAngles {
        /// The offending index.
        index: usize,
    },
    /// The candela table's length disagrees with the angle counts.
    #[error("the IES profile carries {found} candela values, expected {expected}")]
    ValueCount {
        /// The expected count.
        expected: usize,
        /// The actual count.
        found: usize,
    },
    /// A candela value is not finite or outside its range.
    #[error("the IES profile's candela value {index} is outside 0..={MAX_IES_CANDELA}")]
    Candela {
        /// The offending index.
        index: usize,
    },
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    const COSINE: &str = "\
IESNA:LM-63-2002
[TEST] test
TILT=NONE
1 1000 1 3 1 1 2 0.1 0.1 0.1
1 1 10
0 45 90
0
100 50 0
";

    #[test]
    fn a_profile_parses_and_its_axis_matches_the_analytic_cosine_distribution() {
        let profile = IesProfile::parse(COSINE).expect("a well-formed profile");
        assert_eq!(profile.vertical_angles(), &[0.0, 45.0, 90.0]);
        assert_eq!(profile.horizontal_angles(), &[0.0]);
        // Nadir: 100 cd, 45 degrees: 50 cd, horizon: zero, and the lookup interpolates between.
        assert!((profile.candela_at(17.0, 0.0) - 100.0).abs() < 1.0e-4);
        assert!((profile.candela_at(17.0, 22.5) - 75.0).abs() < 1.0e-4);
        assert!((profile.candela_at(17.0, 45.0) - 50.0).abs() < 1.0e-4);
        assert_eq!(profile.candela_at(17.0, 90.0), 0.0);
        assert_eq!(profile.candela_at(17.0, 120.0), 0.0, "outside the measured cone is zero");
        // Toward the node's own -Z is nadir; toward +X is the horizon.
        assert!((profile.candela_toward(DVec3::NEG_Z) - 100.0).abs() < 1.0e-4);
        assert_eq!(profile.candela_toward(DVec3::X), 0.0);
    }

    #[test]
    fn a_multiplier_scales_the_table_and_a_two_column_table_interpolates_horizontally() {
        let text = "\
IESNA:LM-63-2002
TILT=NONE
1 1000 2 3 2 1 2 0.1 0.1 0.1
1 1 10
0 45 90
0 90
100 100 50 50 0 0
";
        let profile = IesProfile::parse(text).expect("two horizontal columns");
        assert_eq!(profile.horizontal_angles(), &[0.0, 90.0]);
        assert!((profile.candela_at(0.0, 0.0) - 200.0).abs() < 1.0e-3);
        assert!((profile.candela_at(90.0, 0.0) - 200.0).abs() < 1.0e-3);
        assert!((profile.candela_at(45.0, 0.0) - 200.0).abs() < 1.0e-3);
    }

    #[test]
    fn malformed_or_hostile_profiles_are_named_refusals() {
        assert_eq!(IesProfile::parse(""), Err(IesError::MissingHeader));
        assert!(IesProfile::parse("not an ies\nTILT=NONE\n").is_err());
        assert_eq!(IesProfile::parse("IESNA:LM-63-2002\n").expect_err("no tilt"), IesError::MissingTilt);
        let tilted = IesProfile::parse(&COSINE.replace("TILT=NONE", "TILT=INCLUDE")).expect_err("tilt");
        assert!(tilted.to_string().contains("TILT=INCLUDE"), "{tilted}");
        let truncated = IesProfile::parse(&COSINE.replace("100 50 0", "100 50")).expect_err("short");
        assert!(truncated.to_string().contains("ends before"), "{truncated}");
        let type_b = COSINE.replace("1 1000 1 3 1 1", "1 1000 1 3 1 2").replace("0 45 90\n0\n", "");
        assert!(IesProfile::parse(&type_b).is_err(), "type B is refused");
        let huge = COSINE.replace("1 1000 1 3 1 1 2", "1 1000 1 999 1 1 2");
        let error = IesProfile::parse(&huge).expect_err("999 vertical angles");
        assert!(error.to_string().contains("vertical angles"), "{error}");
        let negative = COSINE.replace("100 50 0", "100 -50 0");
        let error = IesProfile::parse(&negative).expect_err("negative candela");
        assert!(error.to_string().contains("candela value"), "{error}");
        let nan = COSINE.replace("100 50 0", "100 NaN 0");
        assert!(IesProfile::parse(&nan).is_err());
        let unordered = IesProfile::new(vec![45.0, 0.0], vec![0.0], vec![1.0, 2.0]).expect_err("unordered");
        assert!(unordered.to_string().contains("ascending"), "{unordered}");
        let over = IesProfile::new(vec![0.0, 190.0], vec![0.0], vec![1.0, 2.0]).expect_err("over 180");
        assert!(over.to_string().contains("ascending"), "{over}");
        let oversized = "IESNA:LM-63-2002\nTILT=NONE\n".to_owned() + &" ".repeat(MAX_IES_BYTES + 1);
        assert_eq!(IesProfile::parse(&oversized), Err(IesError::TooLarge));
    }
}
