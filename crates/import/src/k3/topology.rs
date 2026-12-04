//! Walking a record's faces: which sides they own, and in what order.
//!
//! A face names its first contour, a contour names its first side, and a side names the side that
//! continues the walk. The walk is the only thing that says whether a record is a surface: an owner
//! that is not the face being built, a side reached twice, a chain that does not join end to start, or
//! a contour no face reaches means the arrays are not what the header claimed, and the record is
//! refused rather than exported as a shape nobody drew.
//!
//! The first contour of a face is its outer one; the rest are holes. Sides whose owner is zero are
//! open boundaries and are never walked — an open shell is a legitimate object here, and closing it
//! would invent a surface.

use std::collections::HashSet;

use crate::error::ImportError;
use crate::k3::{malformed, pool::MeshRecord};

/// One closed contour of one face, as the vertex indices it visits in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Loop {
    /// The face this contour belongs to, counted from one.
    pub(crate) face: usize,
    /// The vertices the walk visits, in order; the walk closes back onto the first.
    pub(crate) vertices: Vec<u16>,
}

/// Every contour of every face, in face order and outer before holes.
pub(crate) fn loops(record: &MeshRecord) -> Result<Vec<Loop>, ImportError> {
    let mut used_sides: HashSet<i32> = HashSet::with_capacity(record.sides.len());
    let mut used_contours: HashSet<usize> = HashSet::with_capacity(record.contours.len());
    let mut walked = Vec::with_capacity(record.contours.len());
    for (index, face) in record.faces.iter().enumerate() {
        let owner = index.saturating_add(1);
        let mut contour = face.first_contour;
        if contour == 0 {
            return Err(malformed(record.start, format!("face {owner} names no contour")));
        }
        while contour != 0 {
            let Ok(position) = usize::try_from(contour) else {
                return Err(malformed(record.start, format!("face {owner} names contour {contour}")));
            };
            if position == 0 || position > record.contours.len() {
                return Err(malformed(
                    record.start,
                    format!("face {owner} names contour {contour} of {}", record.contours.len()),
                ));
            }
            if !used_contours.insert(position) {
                return Err(malformed(record.start, format!("contour {contour} is walked twice")));
            }
            walked.push(walk(record, owner, contour, &mut used_sides)?);
            contour = record.contours[position - 1].next_contour;
        }
    }
    if used_contours.len() != record.contours.len() {
        return Err(malformed(
            record.start,
            format!(
                "{} contours of {} are not named by any face",
                record.contours.len() - used_contours.len(),
                record.contours.len()
            ),
        ));
    }
    // Every side a face owns is walked exactly once, which the set already proved; what is left is
    // to prove the converse: a side the walk never reached while its owner claims a face.
    for (index, side) in record.sides.iter().enumerate() {
        let number = i32::try_from(index.saturating_add(1))
            .map_err(|_| malformed(record.start, "an edge index does not fit"))?;
        for (owner, signed) in [(side.plus, number), (side.minus, number.saturating_neg())] {
            let local = (1..=record.faces.len()).contains(&usize::try_from(owner).unwrap_or(0));
            if local && !used_sides.contains(&signed) {
                return Err(malformed(
                    record.start,
                    format!("side {signed} is owned by face {owner} and no contour walks it"),
                ));
            }
        }
    }
    Ok(walked)
}

/// Walks one contour from its first side, proving that it closes on the face that owns it.
fn walk(record: &MeshRecord, owner: usize, contour: i16, used_sides: &mut HashSet<i32>) -> Result<Loop, ImportError> {
    let first = i32::from(record.contours[usize::try_from(contour).unwrap_or(1) - 1].first_side);
    let mut at = first;
    let mut vertices = Vec::new();
    let mut previous_end: Option<u16> = None;
    loop {
        if at == 0 {
            return Err(malformed(record.start, format!("contour {contour} of face {owner} runs into no side")));
        }
        let Ok(index) = usize::try_from(at.unsigned_abs()) else {
            return Err(malformed(record.start, format!("contour {contour} names side {at}")));
        };
        if index == 0 || index > record.sides.len() {
            return Err(malformed(
                record.start,
                format!("contour {contour} names side {at} of {}", record.sides.len()),
            ));
        }
        if !used_sides.insert(at) {
            return Err(malformed(record.start, format!("side {at} is walked twice")));
        }
        let (face, next, from, to) = endpoints(record, at);
        if face != i32::try_from(owner).unwrap_or(i32::MAX) {
            return Err(malformed(
                record.start,
                format!("side {at} belongs to face {face} and contour {contour} is walked as face {owner}"),
            ));
        }
        if let Some(end) = previous_end
            && end != from
        {
            return Err(malformed(record.start, format!("side {at} starts at vertex {from} after vertex {end}")));
        }
        vertices.push(from);
        previous_end = Some(to);
        at = i32::from(next);
        if at == first {
            break;
        }
        if vertices.len() > record.sides.len() {
            return Err(malformed(record.start, format!("contour {contour} does not close")));
        }
    }
    if previous_end != vertices.first().copied() {
        return Err(malformed(record.start, format!("contour {contour} ends away from where it started")));
    }
    if vertices.len() < 3 {
        return Err(malformed(record.start, format!("contour {contour} visits {} vertices", vertices.len())));
    }
    Ok(Loop { face: owner, vertices })
}

/// Who owns one oriented side, which side follows it, and the vertices it runs between.
fn endpoints(record: &MeshRecord, signed: i32) -> (i32, i16, u16, u16) {
    let index = usize::try_from(signed.unsigned_abs()).unwrap_or(0).saturating_sub(1);
    let (Some(side), Some(&(from, to))) = (record.sides.get(index), record.edges.get(index)) else {
        return (0, 0, 0, 0);
    };
    if signed > 0 {
        (i32::from(side.plus), side.next_plus, from, to)
    } else {
        (i32::from(side.minus), side.next_minus, to, from)
    }
}
