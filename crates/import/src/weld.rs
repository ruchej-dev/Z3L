//! The weld: corners a file wrote slightly apart become one vertex.
//!
//! An STL repeats every corner once per facet, and the reader already names the repeat when the two
//! spellings are byte-identical. A supplier's file is not that tidy: its exporter rounds each facet
//! on its own, so the corner one facet wrote as `12.000001` is `11.999999` in the next, and a shell
//! that should have been closed keeps a boundary edge everywhere two facets meet. No boolean can
//! take such a surface, so the reader joins the corners that agree inside one declared tolerance
//! before the mesh reaches the document.
//!
//! The tolerance is the workshop's answer, not the document's: how far out a supplier's file may be
//! is a property of the shop that buys from them, so the reader is handed the number and reports
//! what it joined.
//!
//! The weld is deterministic and total: vertices are visited in index order, a merged corner always
//! takes the slot of the earliest vertex it agrees with, and a face that welding turns degenerate is
//! dropped — it has no area to draw and the document refuses a face that repeats a vertex.

use std::collections::HashMap;

use model::{Mesh, MeshError};
use units::Length;

/// The corners of one file, as an integer grid address of the weld's own cells.
type Cell = (i64, i64, i64);

/// What one weld joined.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Welded {
    joined: usize,
}

impl Welded {
    /// How many corners became another corner.
    pub const fn joined(self) -> usize {
        self.joined
    }
}

/// Joins every pair of corners that lie within `tolerance` of one another.
///
/// A tolerance of zero joins only the corners that are already the same point, which is what an
/// exact reader does; the document's own resolution is one micrometre, so a shop that wants the
/// corners exactly as the file wrote them sets the tolerance to zero.
pub(crate) fn weld(mesh: Mesh, tolerance: Length) -> Result<(Mesh, Welded), MeshError> {
    let tolerance_um = tolerance.micrometres();
    if tolerance_um <= 0 {
        return weld_exactly(mesh);
    }
    let cell = tolerance_um;
    let distance = i128::from(tolerance_um) * i128::from(tolerance_um);
    let positions = mesh.positions();
    let mut kept: Vec<[Length; 3]> = Vec::with_capacity(positions.len());
    let mut cells: HashMap<Cell, Vec<u32>> = HashMap::with_capacity(positions.len());
    let mut remap: Vec<u32> = Vec::with_capacity(positions.len());
    for point in positions {
        let address = address(*point, cell);
        let mut found: Option<u32> = None;
        // A point can agree with one in a neighbouring cell as easily as with one in its own, so the
        // twenty-seven cells around it are searched and the earliest candidate wins, which is what
        // keeps the answer independent of the hash order.
        for offset in neighbours() {
            let key = (
                address.0.saturating_add(offset[0]),
                address.1.saturating_add(offset[1]),
                address.2.saturating_add(offset[2]),
            );
            let Some(bucket) = cells.get(&key) else {
                continue;
            };
            for candidate in bucket {
                let Some(other) = kept.get(*candidate as usize).copied() else {
                    continue;
                };
                if squared_distance(*point, other) <= distance && found.is_none_or(|seen| *candidate < seen) {
                    found = Some(*candidate);
                }
            }
        }
        match found {
            Some(index) => remap.push(index),
            None => {
                let Some(index) = u32::try_from(kept.len()).ok() else {
                    return Err(MeshError::TooManyVertices {
                        count: kept.len().saturating_add(1),
                        max: model::MAX_MESH_VERTICES,
                    });
                };
                kept.push(*point);
                cells.entry(address).or_default().push(index);
                remap.push(index);
            }
        }
    }
    let joined = positions.len().saturating_sub(kept.len());
    let faces = rebuild(mesh.faces(), &remap);
    let welded = Mesh::new(kept, faces)?;
    Ok((welded, Welded { joined }))
}

/// The exact case: corners the file spelled the same way become one, nothing else moves.
fn weld_exactly(mesh: Mesh) -> Result<(Mesh, Welded), MeshError> {
    let positions = mesh.positions();
    let mut slots: HashMap<[Length; 3], u32> = HashMap::with_capacity(positions.len());
    let mut kept: Vec<[Length; 3]> = Vec::with_capacity(positions.len());
    let mut remap: Vec<u32> = Vec::with_capacity(positions.len());
    for point in positions {
        match slots.get(point) {
            Some(index) => remap.push(*index),
            None => {
                let Some(index) = u32::try_from(kept.len()).ok() else {
                    return Err(MeshError::TooManyVertices {
                        count: kept.len().saturating_add(1),
                        max: model::MAX_MESH_VERTICES,
                    });
                };
                slots.insert(*point, index);
                kept.push(*point);
                remap.push(index);
            }
        }
    }
    let joined = positions.len().saturating_sub(kept.len());
    let faces = rebuild(mesh.faces(), &remap);
    let welded = Mesh::new(kept, faces)?;
    Ok((welded, Welded { joined }))
}

/// The faces with their corners renamed, and a face that welding left without area dropped.
fn rebuild(faces: &[Vec<u32>], remap: &[u32]) -> Vec<Vec<u32>> {
    let mut out = Vec::with_capacity(faces.len());
    for face in faces {
        let mut ring: Vec<u32> = Vec::with_capacity(face.len());
        for corner in face {
            let Some(named) = remap.get(*corner as usize).copied() else {
                continue;
            };
            // Two corners that welded into one are one corner in the ring: keeping both would name a
            // vertex twice, which the document refuses and which draws a sliver of no area.
            if ring.last() != Some(&named) {
                ring.push(named);
            }
        }
        // The ring is closed, so its own last corner may repeat its first one.
        while ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() >= 3 {
            out.push(ring);
        }
    }
    out
}

/// The integer cell a point falls in, at the weld's own cell size.
fn address(point: [Length; 3], cell: i64) -> Cell {
    let cell = cell.max(1);
    (
        point[0].micrometres().div_euclid(cell),
        point[1].micrometres().div_euclid(cell),
        point[2].micrometres().div_euclid(cell),
    )
}

/// The twenty-seven cells around one, its own included.
fn neighbours() -> impl Iterator<Item = [i64; 3]> {
    (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| [x, y, z])))
}

/// The squared distance between two points, wide enough that no coordinate overflows it.
fn squared_distance(a: [Length; 3], b: [Length; 3]) -> i128 {
    let dx = i128::from(a[0].micrometres()) - i128::from(b[0].micrometres());
    let dy = i128::from(a[1].micrometres()) - i128::from(b[1].micrometres());
    let dz = i128::from(a[2].micrometres()) - i128::from(b[2].micrometres());
    dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy)).saturating_add(dz.saturating_mul(dz))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn corner(x: i64, y: i64) -> [Length; 3] {
        [Length::from_micrometres(x), Length::from_micrometres(y), Length::ZERO]
    }

    #[test]
    fn corners_that_agree_inside_the_tolerance_become_one() {
        // The clause the task turns on: a facet soup whose corners disagree by micrometres is the
        // closed shell the kernel needs once the workshop's tolerance reaches them.
        let soup = Mesh::new(
            vec![
                corner(0, 0),
                corner(10_000, 0),
                corner(10_000, 10_000),
                corner(0, 2),
                corner(10_000, 10_002),
                corner(0, 10_000),
            ],
            vec![vec![0, 1, 2], vec![3, 4, 5]],
        )
        .expect("two facets");
        let (loose, joined) = weld(soup.clone(), Length::from_micrometres(1)).expect("welds");
        assert_eq!(loose.positions().len(), 6, "one micrometre is short of the two the file is out by");
        assert_eq!(joined.joined(), 0);

        let (tight, joined) = weld(soup, Length::from_micrometres(2)).expect("welds");
        assert_eq!(tight.positions().len(), 4, "the two spellings of each shared corner are one corner");
        assert_eq!(joined.joined(), 2);
        assert_eq!(tight.faces(), &[vec![0, 1, 2], vec![0, 2, 3]], "both facets keep their area");
    }

    #[test]
    fn a_welded_facet_soup_is_the_closed_shell_the_kernel_takes() {
        // The clause W2 turns on: an STL spells every corner once per facet, and a supplier's export
        // may round each facet on its own, so the shell is open before the kernel ever sees it. The
        // workspace's tolerance is what closes it, and the kernel's own closure test is the gate.
        let soup = tetrahedron_soup();
        let (loose, _) = weld(soup.clone(), Length::from_micrometres(1)).expect("welds");
        let refusal = body_of(&loose).expect_err("one micrometre is short of the two the file is out by");
        // Two facets spell a corner one way and two the other, so the identical spellings already
        // joined: eight corners and no closed edge.
        assert!(refusal.contains("8 edges have no second triangle"), "{refusal}");

        let (tight, joined) = weld(soup, Length::from_micrometres(2)).expect("welds");
        assert_eq!(tight.positions().len(), 4, "four corners, however many spellings the file used");
        assert_eq!(joined.joined(), 8);
        assert!(body_of(&tight).is_ok(), "the welded shell is a body the kernel can cut");
    }

    /// A tetrahedron written the way an STL writes one: every facet spells its own three corners,
    /// and the odd facets are a micrometre the other way in `x`.
    fn tetrahedron_soup() -> Mesh {
        let corners = [[0i64, 0, 0], [20_000, 0, 0], [0, 20_000, 0], [0, 0, 20_000]];
        let triangles = [[0usize, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
        let mut positions = Vec::with_capacity(12);
        let mut faces = Vec::with_capacity(4);
        for (index, triangle) in triangles.iter().enumerate() {
            let shift = if index % 2 == 0 { 1 } else { -1 };
            let base = u32::try_from(positions.len()).expect("a dozen corners");
            for corner in triangle {
                let [x, y, z] = corners[*corner];
                positions.push([
                    Length::from_micrometres(x.saturating_add(shift)),
                    Length::from_micrometres(y),
                    Length::from_micrometres(z),
                ]);
            }
            faces.push(vec![base, base.saturating_add(1), base.saturating_add(2)]);
        }
        Mesh::new(positions, faces).expect("four facets")
    }

    /// The kernel body of a welded mesh, or the sentence the kernel refuses it with.
    fn body_of(mesh: &Mesh) -> Result<kernel::MeshBody, String> {
        let positions = mesh
            .positions()
            .iter()
            .map(|point| {
                geom::DVec3::new(point[0].millimetres_f64(), point[1].millimetres_f64(), point[2].millimetres_f64())
            })
            .collect();
        let triangles = mesh.faces().iter().map(|face| [face[0], face[1], face[2]]).collect();
        kernel::MeshBody::new(positions, triangles).map_err(|error| error.to_string())
    }

    #[test]
    fn a_zero_tolerance_joins_only_the_corners_the_file_spelled_the_same_way() {
        let soup = Mesh::new(
            vec![
                corner(0, 0),
                corner(10_000, 0),
                corner(10_000, 10_000),
                corner(0, 0),
                corner(10_000, 10_000),
                corner(0, 10_000),
            ],
            vec![vec![0, 1, 2], vec![3, 4, 5]],
        )
        .expect("two facets");
        let (welded, joined) = weld(soup, Length::ZERO).expect("welds");
        assert_eq!(welded.positions().len(), 4);
        assert_eq!(joined.joined(), 2);
        assert_eq!(welded.faces(), &[vec![0, 1, 2], vec![0, 2, 3]]);
    }

    #[test]
    fn welding_two_corners_of_one_face_drops_the_face_it_leaves_without_area() {
        let sliver = Mesh::new(
            vec![corner(0, 0), corner(10_000, 0), corner(10_000, 1), corner(0, 10_000)],
            vec![vec![0, 1, 2], vec![0, 1, 3]],
        )
        .expect("one sliver and one triangle");
        let (welded, joined) = weld(sliver, Length::from_micrometres(2)).expect("welds");
        assert_eq!(joined.joined(), 1);
        assert_eq!(welded.faces().len(), 1, "the sliver had no area left to keep");
    }

    #[test]
    fn a_weld_that_takes_every_face_is_a_readable_refusal() {
        let sliver =
            Mesh::new(vec![corner(0, 0), corner(1, 0), corner(0, 1)], vec![vec![0, 1, 2]]).expect("one small triangle");
        let refusal = weld(sliver, Length::from_micrometres(10)).expect_err("nothing is left");
        assert!(matches!(refusal, MeshError::Empty), "{refusal:?}");
    }
}
