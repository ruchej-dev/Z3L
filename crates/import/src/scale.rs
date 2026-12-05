//! One place where a file's numbers become the document's micrometres.
//!
//! The document measures in integer micrometres ([ADR 0003]) and a model file does not: an STL is
//! written in millimetres by convention and a glTF in metres by specification. The conversion
//! happens here, once per vertex, so every reader shares one rounding rule and one bound, and no
//! caller multiplies a coordinate after the import.
//!
//! [ADR 0003]: ../docs/decisions/0003-length-is-integer-micrometres.md

use units::Length;

use crate::error::ImportError;

/// The micrometres in one millimetre, which is the unit an STL is written in.
pub(crate) const MICROMETRES_PER_MILLIMETRE: f64 = 1_000.0;

/// The micrometres in one metre, which is the unit a glTF is written in.
pub(crate) const MICROMETRES_PER_METRE: f64 = 1_000_000.0;

/// The largest magnitude a coordinate of one imported model may have.
///
/// The document's own drawing bound: a vertex past it is a file that meant kilometres, and refusing
/// it here keeps a hostile model from placing a body no frame can enclose.
pub(crate) const MAX_COORDINATE: Length = model::MAX_CONTOUR_COORDINATE;

/// One coordinate, in the file's unit, as the document's micrometres.
///
/// A value that is not a number, and one whose conversion overflows the document's own bound, are
/// the same refusal: the file asked for a size the document cannot hold.
pub(crate) fn micrometres(value: f64, per_unit: f64) -> Result<Length, ImportError> {
    let scaled = value * per_unit;
    let max = MAX_COORDINATE.micrometres();
    if !scaled.is_finite() || scaled.abs() > max as f64 {
        return Err(ImportError::Coordinate { value: scaled, max });
    }
    Ok(Length::from_micrometres(scaled.round() as i64))
}
