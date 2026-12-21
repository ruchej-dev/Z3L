//! The two places a drilling's picture is answered: the frame draws it, and the shell picks it.
//!
//! A drilling draws no body of its own — the hole is derived and never stored (ADR 0150, ADR 0272) —
//! so the viewport says where the line is. The **frame** says it (`scene_build::collect_drilling`):
//! the segment's axis and a wire cylinder per bore are chains of the frame's own depth-tested line
//! pass, built once per rebuild and drawn in one call for the whole scene. That is what makes eight
//! hundred imported lines cost a buffer and not forty thousand screen-space shapes, and what keeps a
//! bore inside a board hidden by the board instead of painted over it (I4, measured 2026-12-12).
//!
//! The shell is left with two jobs. **Picking**: a line lies inside the material, so a ray answers the
//! board; the line's own projected segment is the target instead, and [`pick`] measures the hand
//! against it (U131). **The armed drill's ghost**: while a maker places a line, [`ring`] and
//! [`outline`] draw the cylinder the card is about to commit, which is a handful of strokes and not a
//! scene of them.
//!
//! A panel's **fastener row** is pictured the same way the frame pictures a line (U134): its record's
//! rule places the fasteners along the end, its model's line is the bore, and the frame draws it.
//!
//! Changes when: how a drilling is drawn, picked or ghosted changes.

use eframe::egui::{Painter, Rect, Stroke};
use engine::Session;
use geom::DVec3;
use scene::{Camera, SceneFrame};
use ui::ViewFlags;

use crate::gizmo_math::screen_point;

/// How many points a ring is drawn with while a drill is armed, or a bore's ghost is stroked.
pub(crate) const RING_SEGMENTS: usize = 32;

/// One drilling line as the shell picks it, in world millimetres.
///
/// The frame carries the picture; this is the cheap list the pointer is measured against, built with
/// the frame and holding no derivation.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DrillingShape {
    /// The node the picture belongs to, which a click on the line selects.
    pub(crate) id: model::Id,
    /// The line's world frame: its origin is the start, its `+Z` the direction the main bore runs.
    pub(crate) placement: model::Placement,
    /// How long the line is drawn: the segment's own length.
    pub(crate) length_mm: f64,
}

impl DrillingShape {
    /// The start of the line: the point both bores are measured from.
    fn origin(&self) -> DVec3 {
        self.placement.translation()
    }

    /// The unit direction the main bore runs in; the response runs the other way.
    fn axis(&self) -> DVec3 {
        self.placement.rotation() * DVec3::Z
    }

    /// The world point the axis line ends at: the segment's own length.
    fn axis_end(&self) -> DVec3 {
        self.origin() + self.axis() * self.length_mm
    }
}

/// Every drilling of the session's document, in the world, ready to pick.
///
/// Only the frame's rule is applied: a segment a person hid is not picked, exactly as it is not
/// drawn. Nothing is derived here — the list is one walk of the tree, so a kitchen of hundreds of
/// lines costs a walk and not a per-line derivation (which was 4.4 s before I4's fix).
pub(crate) fn shapes_of(session: &Session, flags: &ViewFlags) -> Vec<DrillingShape> {
    let project = session.project();
    project
        .drillings()
        .into_iter()
        .filter(|at| !flags.hides(project, at.id()))
        .filter_map(|at| {
            let line = project.drilling(at.id())?;
            Some(DrillingShape {
                id: at.id(),
                // The line's own frame converted to the world: the node's placement is relative to its
                // container, and a line below a moved product has to stand where the product puts it.
                placement: project.world_placement(at.id())?,
                length_mm: line.length().millimetres_f64(),
            })
        })
        .collect()
}

/// How much deeper than a solid surface a line's closest point may lie and still count as on it.
///
/// A line born on a face shares the face's depth to within arithmetic noise; one hidden inside the
/// material or beyond a board stands at least a micrometre deeper, which is the document's own
/// resolution (X157).
const SURFACE_SLACK_MM: f64 = 1.0e-3;

/// The node an overlay line under `pointer` names, when the hand is on a visible one.
///
/// A drilling has no body to ray-pick and its line lies inside the material, so the picture is the
/// target: the pointer is measured against the projected line at the radius a line chain is picked at
/// and the nearest one answers (U131). The line is also tested against the frame's solids, so a line
/// hidden behind a board the ray crosses first loses to that board (X157); only a line in front of or
/// on the visible surface — or in empty air — keeps the click.
pub(crate) fn pick(
    shapes: &[DrillingShape],
    frame: &SceneFrame,
    rect: Rect,
    pointer: eframe::egui::Pos2,
) -> Option<model::Id> {
    let camera = frame.camera;
    let ray = crate::gizmo_math::ray_to(pointer, rect, camera);
    let surface = frame.solid_hit_distance(ray);
    let mut best: Option<(f32, model::Id)> = None;
    for shape in shapes {
        let (Some(from), Some(to)) =
            (screen_point(camera, rect, shape.origin()), screen_point(camera, rect, shape.axis_end()))
        else {
            continue;
        };
        let Some(distance) = crate::gizmo_math::distance_to_segment(pointer, from, to) else {
            continue;
        };
        let reach = scene::LINE_PICK_RADIUS_POINTS as f32;
        if distance > reach {
            continue;
        }
        let Some((along, _)) = scene::ray_segment(ray, shape.origin(), shape.axis_end()) else {
            continue;
        };
        if surface.is_some_and(|hit| along > hit + SURFACE_SLACK_MM) {
            continue;
        }
        if best.is_none_or(|(closest, _)| distance < closest) {
            best = Some((distance, shape.id));
        }
    }
    best.map(|(_, id)| id)
}

/// A circle of `radius` around `centre`, set square on `axis`, in world millimetres.
///
/// The plane needs one direction across the axis; the world's own up wins unless the axis is that
/// direction, where the second axis takes its place. A zero-length axis or a radius that is no number
/// has no ring, which is the caller's own refusal rather than a picture made up here.
pub(crate) fn ring(centre: DVec3, axis: DVec3, radius: f64) -> Option<Vec<DVec3>> {
    if !centre.is_finite() || !axis.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    let axis = axis.try_normalize()?;
    let reference = if axis.z.abs() > 0.99 { DVec3::X } else { DVec3::Z };
    let across = axis.cross(reference).try_normalize()?;
    let up = axis.cross(across).try_normalize()?;
    Some(
        (0..RING_SEGMENTS)
            .map(|step| {
                let turn = std::f64::consts::TAU * (step as f64) / (RING_SEGMENTS as f64);
                centre + across * (radius * turn.cos()) + up * (radius * turn.sin())
            })
            .collect(),
    )
}

/// Draws a closed world ring as one stroke, point by point.
pub(crate) fn outline(painter: &Painter, camera: Camera, rect: Rect, ring: &[DVec3], stroke: Stroke) {
    for index in 0..ring.len() {
        let (Some(from), Some(to)) = (
            ring.get(index).and_then(|point| screen_point(camera, rect, *point)),
            ring.get((index + 1) % ring.len()).and_then(|point| screen_point(camera, rect, *point)),
        ) else {
            continue;
        };
        painter.line_segment([from, to], stroke);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_ring_is_a_circle_of_the_bore_set_square_on_its_axis() {
        let axis = DVec3::Z;
        let circle = ring(DVec3::new(100.0, 100.0, 18.0), axis, 4.0).expect("a ring");
        assert_eq!(circle.len(), RING_SEGMENTS);
        for corner in &circle {
            assert!((corner.z - 18.0).abs() < 1.0e-9, "the ring lies on the mouth's plane: {corner:?}");
            let radius = (corner.x - 100.0).hypot(corner.y - 100.0);
            assert!((radius - 4.0).abs() < 1.0e-9, "the ring is the bore's radius: {radius}");
        }
        assert!(ring(DVec3::ZERO, DVec3::ZERO, 4.0).is_none(), "an axis of no length has no ring");
        assert!(ring(DVec3::ZERO, DVec3::X, 0.0).is_none(), "a bore of no width has no ring");
    }

    /// The view the painter is tested through: an axonometric eye, so a bore's rings project as
    /// ellipses instead of collapsing into the axis.
    fn camera() -> Camera {
        Camera::new(DVec3::new(300.0, 250.0, 400.0), 1_200.0).expect("a camera")
    }

    fn viewport() -> Rect {
        Rect::from_min_size(eframe::egui::Pos2::ZERO, eframe::egui::vec2(800.0, 600.0))
    }

    #[test]
    fn a_click_on_a_visible_line_picks_it_and_a_board_in_front_keeps_the_click() {
        // U131 let a maker pick a line through the material; X157 measured that this stole a click
        // from the visible board over a hidden bore. The overlay now answers only a line in front of
        // or on the nearest solid surface, and a solid that crosses the ray first owns the click.
        let camera = camera();
        let rect = viewport();
        let origin = DVec3::new(0.0, 0.0, 18.0);
        let shape = DrillingShape {
            id: model::Id::new(9).expect("id"),
            placement: model::Placement::new(origin, geom::DQuat::from_rotation_x(std::f64::consts::PI))
                .expect("a line"),
            length_mm: 30.0,
        };
        let on_the_line = screen_point(camera, rect, origin + DVec3::NEG_Z * 12.0).expect("on screen");
        let empty = SceneFrame { camera, ..SceneFrame::default() };
        assert_eq!(
            pick(std::slice::from_ref(&shape), &empty, rect, on_the_line),
            Some(shape.id),
            "the hand is on a line in empty air"
        );
        let beside = on_the_line + eframe::egui::vec2(40.0, 0.0);
        assert_eq!(pick(std::slice::from_ref(&shape), &empty, rect, beside), None, "a hand far from it names nothing");
        // A wall between the camera and the line takes the click, as the rendered picture shows the
        // wall and hides the line (X157).
        let mut wall = SceneFrame { camera, ..SceneFrame::default() };
        let mesh = std::sync::Arc::new(geom::MeshData {
            positions: vec![
                [-500.0, -500.0, 100.0],
                [500.0, -500.0, 100.0],
                [500.0, 500.0, 100.0],
                [-500.0, 500.0, 100.0],
            ],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
        });
        wall.push(scene::Drawable::new(model::Id::new(10).expect("id"), mesh, geom::DMat4::IDENTITY, [1.0; 4]));
        assert_eq!(
            pick(std::slice::from_ref(&shape), &wall, rect, on_the_line),
            None,
            "a line hidden behind a solid loses to it"
        );
    }

    #[test]
    fn the_axis_line_reaches_the_segment_the_document_stores() {
        let origin = DVec3::new(10.0, 20.0, 30.0);
        let shape = DrillingShape {
            id: model::Id::new(9).expect("id"),
            placement: model::Placement::new(origin, geom::DQuat::IDENTITY).expect("a line"),
            length_mm: 52.0,
        };
        assert!(shape.axis_end().abs_diff_eq(origin + DVec3::Z * 52.0, 1.0e-9), "the line is the segment's own");
    }
}
