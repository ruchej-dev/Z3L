//! The conversion: a K3 scene as the nodes a document can hold.
//!
//! Three things are decided here and nowhere else.
//!
//! **A world matrix becomes a placement.** Every matrix in a K3 tree is world, and a placement is
//! rigid and composed from the root, so a leaf's matrix is written as it stands and its parents'
//! matrices are not multiplied in again. A matrix whose determinant is −1 is a mirror, and a mirror
//! has no placement to live in: the reflection is baked into that instance's own vertices and the
//! placement keeps the rotation that is left, so the world does not move by a micrometre.
//!
//! **A part gets its name from the element list.** The scene nodes carry no names at all; the file's
//! element list does, with the size of each element beside it. A body is named by the element whose
//! size is its own, each element used once, and a body that matches nothing keeps a name built from
//! its block. A name the file never stated is never invented for a part that has one.
//!
//! **A guide is a path.** A line node's two points are already world coordinates, so they become an
//! open chain and nothing is drawn from them: K3 keeps axes and hole markers there, and which one a
//! line is has not been proved.

use geom::{DMat3, DQuat, DVec3};
use model::{Mesh, Placement};
use units::Length;

use crate::error::ImportError;
use crate::k3::Project;
use crate::k3::element::Element;

/// How far a size may be from an element's size and still be that element, in millimetres.
const SIZE_TOLERANCE: f64 = 0.5;

/// What the list calls a panel's blank, and what it calls one of its banded edges.
const BLANK: &str = "Полотно панели";
const BAND: &str = "Кромка";

/// One conversion: the bodies to create and the guides to draw.
#[derive(Clone, Debug)]
pub struct Plan {
    /// The bodies, in the order a walk of the tree meets them.
    pub nodes: Vec<Planned>,
    /// The guide lines, at their world ends.
    pub guides: Vec<Guide>,
}

/// One body the document should hold.
#[derive(Clone, Debug)]
pub struct Planned {
    /// What the file calls it, or a name built from its block when it says nothing.
    pub name: String,
    /// Where it stands, relative to the container it is created in.
    pub placement: Placement,
    /// Its surface, in micrometres and its own frame.
    pub mesh: Mesh,
    /// Whether the file mirrors this instance, so its vertices were reflected to keep the world.
    pub mirrored: bool,
}

/// One guide line, at its world ends.
#[derive(Clone, Debug, PartialEq)]
pub struct Guide {
    /// A name the shell can show in the tree.
    pub name: String,
    /// The first end.
    pub from: [f64; 3],
    /// The second end.
    pub to: [f64; 3],
}

/// Turns a read project into what a document would create from it.
pub(crate) fn plan(project: &Project) -> Result<Plan, ImportError> {
    let bodies = project.bodies()?;
    let mut elements: Vec<(bool, Element)> =
        project.elements().iter().cloned().map(|element| (false, element)).collect();
    let mut nodes = Vec::new();
    for (ordinal, placed) in project.scene().instances().into_iter().enumerate() {
        let body = bodies.get(placed.block as usize).ok_or_else(|| {
            // A prototype index past the geometry is what a file of another version looks like once
            // the container has been read: the numbers are numbers, but the layout is not the one
            // this build was measured on, so the title is the answer and not the index.
            crate::k3::malformed(
                0,
                format!(
                    "a placed part names prototype {} and this file's geometry holds {} — this build reads the 7.6 layout, and the file's own title is «{}»",
                    placed.block,
                    bodies.len(),
                    project.title()
                ),
            )
        })?;
        let rotation = DMat3::from_cols(
            DVec3::new(placed.matrix[0], placed.matrix[4], placed.matrix[8]),
            DVec3::new(placed.matrix[1], placed.matrix[5], placed.matrix[9]),
            DVec3::new(placed.matrix[2], placed.matrix[6], placed.matrix[10]),
        );
        let mirrored = rotation.determinant() < 0.0;
        // With the reflection taken out of the rotation, what is left is a proper turn, and the
        // vertices carry the reflection instead — the pair together still draws the same world.
        let proper =
            if mirrored { DMat3::from_cols(rotation.x_axis, rotation.y_axis, -rotation.z_axis) } else { rotation };
        let mesh = if mirrored { reflect(&body.mesh) } else { body.mesh.clone() };
        let placement = Placement::new(
            DVec3::new(placed.matrix[3], placed.matrix[7], placed.matrix[11]),
            DQuat::from_mat3(&proper).normalize(),
        )
        .map_err(|error| crate::k3::malformed(0, format!("a placement is not a placement: {error}")))?;
        nodes.push(Planned {
            name: element_name(&mesh, &mut elements).unwrap_or_else(|| format!("Part {}", ordinal.saturating_add(1))),
            placement,
            mesh,
            mirrored,
        });
    }
    let guides = project
        .scene()
        .lines()
        .into_iter()
        .enumerate()
        .map(|(ordinal, (from, to))| Guide { name: format!("Guide {}", ordinal.saturating_add(1)), from, to })
        .collect();
    Ok(Plan { nodes, guides })
}

/// The name of the part whose board this body is, taking the board out of the list.
///
/// The list writes a panel as three things in a row: its blank (`Полотно панели`), one `Кромка` per
/// banded edge carrying that edge's length, and then the part itself — `Полка`, `Стойка`, `Дно`. The
/// body the file draws is the *blank*, so a body is matched to the blank by its size and named after
/// the part that follows the bands. A body that is not a blank is named by its own element.
fn element_name(mesh: &Mesh, elements: &mut [(bool, Element)]) -> Option<String> {
    let size = sizes(mesh)?;
    let found =
        elements.iter().position(|(used, element)| !*used && element.size.is_some_and(|own| agrees(own, size)))?;
    if let Some((used, _)) = elements.get_mut(found) {
        *used = true;
    }
    let blank = elements.get(found).is_some_and(|(_, element)| element.name == BLANK);
    if !blank {
        return elements.get(found).map(|(_, element)| element.name.clone());
    }
    // Past the blank come its bands, then the part. The bands are marked used as they are passed, so
    // a banded edge can never be mistaken for a part of its own.
    for (used, element) in elements.iter_mut().skip(found.saturating_add(1)) {
        if *used {
            continue;
        }
        if element.name == BAND {
            *used = true;
            continue;
        }
        if element.size.is_some() {
            *used = true;
            return Some(element.name.clone());
        }
        break;
    }
    elements.get(found).map(|(_, element)| element.name.clone())
}

/// The three sides of a body's own box, sorted so that a turned board still matches its element.
fn sizes(mesh: &Mesh) -> Option<[f64; 3]> {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for position in mesh.positions() {
        for (axis, slot) in low.iter_mut().enumerate() {
            let value = position[axis].micrometres() as f64 / 1_000.0;
            *slot = slot.min(value);
        }
        for (axis, slot) in high.iter_mut().enumerate() {
            let value = position[axis].micrometres() as f64 / 1_000.0;
            *slot = slot.max(value);
        }
    }
    if !low.iter().all(|value| value.is_finite()) || !high.iter().all(|value| value.is_finite()) {
        return None;
    }
    let mut sides = [high[0] - low[0], high[1] - low[1], high[2] - low[2]];
    sides.sort_by(f64::total_cmp);
    Some(sides)
}

/// Whether a body's own sides are the element's, whichever way round either pair is.
fn agrees(element: [f64; 3], body: [f64; 3]) -> bool {
    let mut element = element;
    element.sort_by(f64::total_cmp);
    element.iter().zip(body).all(|(left, right)| (left - right).abs() <= SIZE_TOLERANCE)
}

/// The same surface with one axis reflected, which is what a mirror instance needs.
fn reflect(mesh: &Mesh) -> Mesh {
    let positions = mesh
        .positions()
        .iter()
        .map(|position| {
            [position[0], position[1], Length::from_micrometres(position[2].micrometres().saturating_neg())]
        })
        .collect();
    let faces = mesh.faces().iter().map(|face| {
        // A reflection turns the surface inside out, so every triangle is wound back the other way.
        let mut face = face.clone();
        face.reverse();
        face
    });
    // The mesh was valid before the reflection and every index still names a vertex, so the only
    // reason this could fail is a mesh the document itself refused on the way in.
    Mesh::new(positions, faces.collect()).unwrap_or_else(|_| mesh.clone())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    const CUBE: &[u8] = include_bytes!("../../tests/fixtures/k3/215.k3");
    const HINGE: &[u8] = include_bytes!("../../tests/fixtures/k3/Накладная.k3");
    const CABINET: &[u8] = include_bytes!("../../tests/fixtures/k3/214.k3");

    #[test]
    fn a_placements_rotation_and_translation_draw_the_matrix_the_file_wrote() {
        let project = crate::k3::read(CABINET).expect("the cabinet");
        let bodies = project.bodies().expect("bodies");
        let plan = project.plan().expect("a plan");
        let placed = project.scene().instances();
        assert_eq!(plan.nodes.len(), placed.len());
        let mut mirrored = 0usize;
        for ((planned, at), body) in plan.nodes.iter().zip(&placed).zip(&bodies) {
            let _ = body;
            // The corner is the one the body draws: for a mirrored instance its vertices were
            // reflected, so the placement and the matrix reach the same world point along different
            // roads — which is exactly what has to be proved.
            let corner = planned.mesh.positions()[0];
            let local = DVec3::new(
                corner[0].micrometres() as f64 / 1000.0,
                corner[1].micrometres() as f64 / 1000.0,
                corner[2].micrometres() as f64 / 1000.0,
            );
            let by_placement = planned.placement.translation() + planned.placement.rotation() * local;
            let original = bodies[at.block as usize].mesh.positions()[0];
            let source = DVec3::new(
                original[0].micrometres() as f64 / 1000.0,
                original[1].micrometres() as f64 / 1000.0,
                original[2].micrometres() as f64 / 1000.0,
            );
            let raw = DVec3::new(
                at.matrix[0] * source.x + at.matrix[1] * source.y + at.matrix[2] * source.z + at.matrix[3],
                at.matrix[4] * source.x + at.matrix[5] * source.y + at.matrix[6] * source.z + at.matrix[7],
                at.matrix[8] * source.x + at.matrix[9] * source.y + at.matrix[10] * source.z + at.matrix[11],
            );
            if planned.mirrored {
                mirrored = mirrored.saturating_add(1);
            }
            assert!(
                (by_placement - raw).length() < 1.0e-6,
                "a placement draws {by_placement:?} where the matrix draws {raw:?}"
            );
        }
        assert!(mirrored > 0, "the cabinet turns at least one part over, which is the case proved here");
    }

    #[test]
    fn the_cube_is_one_body_at_the_origin_and_a_guide_is_an_open_chain() {
        let cube = crate::k3::read(CUBE).expect("the cube");
        let plan = cube.plan().expect("a plan");
        assert_eq!(plan.nodes.len(), 1);
        assert!(!plan.nodes[0].mirrored);
        assert!(plan.guides.is_empty());

        let cabinet = crate::k3::read(CABINET).expect("the cabinet");
        let plan = cabinet.plan().expect("a plan");
        assert_eq!(plan.guides.len(), 32, "the cabinet's guides");
        assert!(plan.guides.iter().all(|guide| guide.from != guide.to));
    }

    #[test]
    fn a_part_is_named_by_the_element_of_its_own_size() {
        let cabinet = crate::k3::read(CABINET).expect("the cabinet");
        let plan = cabinet.plan().expect("a plan");
        let names: Vec<&str> = plan.nodes.iter().map(|node| node.name.as_str()).collect();
        for part in ["Полка", "Стойка", "Дно", "Крышка", "Задняя стенка"] {
            assert!(names.contains(&part), "the cabinet has a {part}: {names:?}");
        }
        assert!(
            plan.nodes.iter().any(|node| node.name.starts_with("Part ")),
            "a part the list does not name keeps a name of its own"
        );
        // The hinge's parts are not elements of a product, so none of them is named after one.
        let hinge = crate::k3::read(HINGE).expect("the hinge");
        assert!(hinge.plan().expect("a plan").nodes.iter().all(|node| node.name.starts_with("Part ")));
    }
}
