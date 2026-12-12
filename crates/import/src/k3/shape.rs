//! The solids a prototype states as parameters rather than as a block of mesh records.
//!
//! A K3 project normally keeps every prototype as a block of meshes. A 7.4 project may state some of
//! them as parameters only: a record of `u16 kind, u16 type, f64 a, f64 b, f64 c` in front of the
//! chains of blocks. `72.k3` has 15 such prototypes among its 368, and each leaf that places one
//! states the solid's own box, which is how the numbers are proved — a cylinder of radius `a`,
//! height `b` and `c` sides fills `2a × 2a × b`, and a box fills `a × b × c`.
//!
//! The solid built here is the one the file describes and not an approximation of a shape it does
//! not: a cylinder is a regular polygon of the stated side count, and a box is a box. Both are
//! triangles in the document's micrometres, wound so their normals face out, so they draw and pick
//! like a body read from a block. Nothing here reads a file or knows a document.

use model::Mesh;
use units::Length;

use crate::error::ImportError;
use crate::k3::malformed;
use crate::k3::pool::Prototype;

/// The fewest sides a cylinder may have, so a corrupt record cannot ask for a degenerate polygon.
const MIN_SIDES: usize = 3;

/// Builds the solid a parameter-only prototype states.
pub(crate) fn mesh(prototype: &Prototype) -> Result<Mesh, ImportError> {
    match prototype {
        Prototype::Cuboid { size } => cuboid(*size),
        Prototype::Cylinder { radius, height, sides } => cylinder(*radius, *height, usize::from(*sides)),
        // A block is read as a body by `body`, and it is not a parameter of a solid.
        Prototype::Block(_) => Err(malformed(0, "a block of records is not a parametric solid")),
    }
}

/// A box whose zero corner is its own origin: eight corners and twelve outward triangles.
fn cuboid(size: [f64; 3]) -> Result<Mesh, ImportError> {
    let [x, y, z] = size;
    let corners = [
        [0.0, 0.0, 0.0],
        [x, 0.0, 0.0],
        [x, y, 0.0],
        [0.0, y, 0.0],
        [0.0, 0.0, z],
        [x, 0.0, z],
        [x, y, z],
        [0.0, y, z],
    ];
    let mut positions = Vec::with_capacity(8);
    for corner in corners {
        positions.push(micrometres(corner)?);
    }
    // Each face is wound counter-clockwise seen from outside.
    let faces = vec![
        vec![0, 2, 1],
        vec![0, 3, 2],
        vec![4, 5, 6],
        vec![4, 6, 7],
        vec![0, 1, 5],
        vec![0, 5, 4],
        vec![1, 2, 6],
        vec![1, 6, 5],
        vec![2, 3, 7],
        vec![2, 7, 6],
        vec![3, 0, 4],
        vec![3, 4, 7],
    ];
    Mesh::new(positions, faces).map_err(|error| malformed(0, format!("a box does not make a mesh: {error}")))
}

/// A cylinder standing on its own `z = 0`, centred on its axis.
///
/// The ring's vertices are on the radius the file states, so the polygon's box is the solid's own and
/// a leaf's stated box proves the parameters; the caps are fanned from a centre vertex each so the
/// surface stays triangles.
fn cylinder(radius: f64, height: f64, sides: usize) -> Result<Mesh, ImportError> {
    let sides = sides.max(MIN_SIDES);
    let step = std::f64::consts::TAU / sides as f64;
    let mut positions = Vec::with_capacity(sides.saturating_mul(2).saturating_add(2));
    for level in [0.0, height] {
        for index in 0..sides {
            let angle = step * index as f64;
            positions.push(micrometres([radius * angle.cos(), radius * angle.sin(), level])?);
        }
    }
    let bottom_centre = u32::try_from(positions.len()).map_err(|_| malformed(0, "a cylinder's vertices do not fit"))?;
    positions.push(micrometres([0.0, 0.0, 0.0])?);
    let top_centre = bottom_centre.saturating_add(1);
    positions.push(micrometres([0.0, 0.0, height])?);
    let ring = |index: usize, level: usize| -> u32 {
        u32::try_from(level.saturating_mul(sides).saturating_add(index % sides)).unwrap_or_default()
    };
    let mut faces = Vec::with_capacity(sides.saturating_mul(4));
    for index in 0..sides {
        let next = index.saturating_add(1);
        // The side runs upward and outward: `bᵢ → bᵢ₊₁ → tᵢ₊₁`, then `bᵢ → tᵢ₊₁ → tᵢ`.
        faces.push(vec![ring(index, 0), ring(next, 0), ring(next, 1)]);
        faces.push(vec![ring(index, 0), ring(next, 1), ring(index, 1)]);
        // The bottom cap faces down and the top cap up, so the solid closes.
        faces.push(vec![bottom_centre, ring(next, 0), ring(index, 0)]);
        faces.push(vec![top_centre, ring(index, 1), ring(next, 1)]);
    }
    Mesh::new(positions, faces).map_err(|error| malformed(0, format!("a cylinder does not make a mesh: {error}")))
}

/// One corner in the document's micrometres.
fn micrometres(point: [f64; 3]) -> Result<[Length; 3], ImportError> {
    let mut out = [Length::ZERO; 3];
    for (slot, value) in out.iter_mut().zip(point) {
        *slot = Length::from_millimetres_f64(value)
            .ok_or_else(|| malformed(0, format!("a solid's corner stands at {value} mm")))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    /// The box a mesh occupies in millimetres: `[xmin, ymin, zmin, xmax, ymax, zmax]`.
    fn box_of(mesh: &Mesh) -> [f64; 6] {
        let mut out = [f64::MAX, f64::MAX, f64::MAX, f64::MIN, f64::MIN, f64::MIN];
        for position in mesh.positions() {
            for (axis, slot) in position.iter().enumerate() {
                let value = slot.millimetres_f64();
                out[axis] = out[axis].min(value);
                out[axis + 3] = out[axis + 3].max(value);
            }
        }
        out
    }

    /// Whether every edge of the surface is in exactly two triangles.
    fn closed(mesh: &Mesh) -> bool {
        let mut edges: std::collections::HashMap<(u32, u32), usize> = std::collections::HashMap::new();
        for face in mesh.faces() {
            for index in 0..face.len() {
                let a = face[index];
                let b = face[(index + 1) % face.len()];
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        !edges.is_empty() && edges.values().all(|count| *count == 2)
    }

    #[test]
    fn a_cylinder_is_a_closed_surface_of_the_size_its_parameters_state() {
        let mesh = mesh(&Prototype::Cylinder { radius: 2.0, height: 30.0, sides: 24 }).expect("a cylinder");
        assert!(closed(&mesh), "the caps close the tube");
        let box_ = box_of(&mesh);
        for (measured, want) in box_.iter().zip([-2.0, -2.0, 0.0, 2.0, 2.0, 30.0]) {
            assert!((measured - want).abs() < 1.0e-6, "the solid fills its own box: {box_:?}");
        }
    }

    #[test]
    fn a_box_is_twelve_triangles_of_the_size_it_states() {
        let mesh = mesh(&Prototype::Cuboid { size: [568.0, 522.0, 584.0] }).expect("a box");
        assert_eq!(mesh.faces().len(), 12, "six sides, two triangles each");
        assert!(closed(&mesh), "the box is closed");
        let box_ = box_of(&mesh);
        for (measured, want) in box_.iter().zip([0.0, 0.0, 0.0, 568.0, 522.0, 584.0]) {
            assert!((measured - want).abs() < 1.0e-6, "the box is its size: {box_:?}");
        }
    }
}
