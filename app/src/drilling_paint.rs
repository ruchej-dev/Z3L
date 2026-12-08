//! What an authored drilling looks like: the axis it runs along and a cylinder for each bore.
//!
//! A drilling draws no body of its own — the hole is derived and never stored (ADR 0150, ADR 0272) —
//! so the viewport has to say where the bore is. It says it the way the prior art shows one: the
//! segment's axis as a line from its position point, and each bore as a cylinder of its own diameter
//! and its own length, so a through bore is as long as the board it crosses and a blind one as deep as
//! the number on the card. The picture is drawn over the model and not inside it: a bore is inside the
//! material by definition, so a picture the board could hide would show nothing.
//!
//! A panel's **fastener row** is pictured the same way (U134): its record's rule places the fasteners
//! along the end and its model's line is the bore, so a confirmat draws the same cylinders a line a
//! person drilled does. The fastener's body is not drawn: a bought part is pictured where it stands
//! by the scene, and the bore is what the shop machines.
//!
//! The shapes are the derivation's own answer — [`engine::drilled_holes`], the same walk the panels'
//! holes and the inspector's list come from — and they are built when the frame is rebuilt, not on
//! every frame: painting projects and strokes, and reads no document.
//!
//! Changes when: how a drilling is drawn changes, or the frame stops carrying the shapes.

use eframe::egui::{Painter, Rect, Stroke, Ui};
use engine::{DrilledHole, Session};
use geom::{DQuat, DVec3};
use scene::Camera;
use ui::{ViewFlags, theme};

use crate::gizmo_math::screen_point;

/// How many points a bore's ring is drawn with.
pub(crate) const RING_SEGMENTS: usize = 32;

/// How many walls of the drawing cylinder carry a line, so the two rings read as one body.
const WALLS: usize = 4;

/// The length of the axis line of a segment that crosses no panel, in millimetres.
///
/// A segment that drills nothing still says where it points: the line is a short stub whose length is
/// a picture's business and never a number the document stores.
const AXIS_STUB_MM: f64 = 40.0;

/// Radius of the dot at the position point, in points.
const MOUTH_RADIUS: f32 = 2.5;

/// How much of the accent a bore's rings are filled with, so the two read as one body.
///
/// The bore is drawn over the model and not inside it — a hole is inside the material by definition —
/// so the fill says "this is a bore" without hiding the board under it.
const BORE_FILL_ALPHA: u8 = 96;

/// One drilling of the document as the viewport draws it, in world millimetres.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DrillingShape {
    /// The node the picture belongs to, which a click on the line selects.
    pub(crate) id: model::Id,
    /// The line's world frame: its origin is the start, its `+Z` the direction the main bore runs.
    pub(crate) placement: model::Placement,
    /// How long the line is drawn: the segment's own length.
    pub(crate) length_mm: f64,
    /// Whether the machining is applied: off draws the line and no cylinder.
    pub(crate) drilled: bool,
    /// The bores the axis really drills, in the order it crosses the panels.
    pub(crate) bores: Vec<BoreShape>,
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

    /// The same shape under a drag preview, so the cylinders follow the line while it moves.
    ///
    /// The picture is the document's own until the drop commits it; a preview is one rigid transform
    /// applied to the line, so the cylinders move with it and the derivation settles on the next
    /// rebuild (U131).
    fn previewed(&self, preview: crate::gizmo_math::Preview<'_>) -> Option<Self> {
        Some(Self { placement: preview.moved_world(self.placement)?, ..self.clone() })
    }

    /// The world point the axis line ends at: the farthest bore's end, or the line's own length.
    fn axis_end(&self) -> DVec3 {
        let reach = self
            .bores
            .iter()
            .map(|bore| bore.start_mm + bore.length_mm)
            .fold(self.length_mm, f64::max)
            .max(AXIS_STUB_MM);
        self.origin() + self.axis() * reach
    }
}

/// One bore of a drilling, as the viewport draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BoreShape {
    /// How far from the start the material begins, measured along the bore's own direction.
    pub(crate) start_mm: f64,
    /// Whether the bore runs forward along the line: the main one does, the response backwards.
    pub(crate) forward: bool,
    /// How far the bore travels in the material.
    pub(crate) length_mm: f64,
    /// The bore's diameter.
    pub(crate) diameter_mm: f64,
}

impl BoreShape {
    /// The cylinder of one derived hole, in the millimetres the frame works in.
    fn of(hole: &DrilledHole) -> Self {
        Self {
            start_mm: hole.start_mm(),
            forward: hole.is_forward(),
            length_mm: hole.depth().millimetres_f64(),
            diameter_mm: hole.diameter().millimetres_f64(),
        }
    }

    /// The bore's radius.
    fn radius(self) -> f64 {
        self.diameter_mm / 2.0
    }

    /// Whether the bore is a body the viewport can draw at all.
    fn is_drawable(self) -> bool {
        self.radius().is_finite() && self.radius() > 0.0 && self.length_mm.is_finite() && self.length_mm > 0.0
    }
}

/// Every authored drilling of the session's document, in the world, ready to paint.
///
/// Only the segments whose machining is applied are pictured: a line a maker removed exists as its
/// own segment and draws no cylinder, which is the state K3's «Удалить сверловку» leaves. A segment
/// whose axis crosses no panel keeps its line and draws no cylinder either — the document refused
/// nothing there, the panels simply moved. A segment a person hid draws nothing at all: its picture is
/// the segment's, and the frame hides what the tree hides.
pub(crate) fn shapes_of(session: &Session, flags: &ViewFlags) -> Vec<DrillingShape> {
    let project = session.project();
    let mut shapes: Vec<DrillingShape> = project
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
                drilled: line.drilled(),
                bores: if line.drilled() {
                    engine::drilled_holes(project, session.catalogue(), at.id())
                        .iter()
                        .map(BoreShape::of)
                        .filter(|bore| bore.is_drawable())
                        .collect()
                } else {
                    Vec::new()
                },
            })
        })
        .collect();
    // The fasteners a panel's rows place are lines of drilling too, and they are drawn the way a
    // hand-authored one is: the record's model decides the bores, not the picture (U134).
    for at in session.instances().fastening() {
        if flags.hides(project, at.id()) {
            continue;
        }
        if let Some(shape) = fastening_shape(project, session.catalogue(), *at) {
            shapes.push(shape);
        }
    }
    shapes
}

/// One line a panel's fastener row places, pictured as the cylinders its model's bores make.
///
/// A fastener is not a node: its line and the bores it drills are the derivation's, so the picture is
/// built the way a segment's is and the record's model decides the numbers (U134).
fn fastening_shape(
    project: &model::Project,
    catalogue: &catalog::Catalogue,
    at: model::DrillingAt,
) -> Option<DrillingShape> {
    let placement = model::Placement::new(at.origin(), DQuat::from_rotation_arc(DVec3::Z, at.axis())).ok()?;
    Some(DrillingShape {
        id: at.id(),
        placement,
        length_mm: 0.0,
        drilled: true,
        bores: engine::drilled_holes_of(project, catalogue, at)
            .iter()
            .map(BoreShape::of)
            .filter(|bore| bore.is_drawable())
            .collect(),
    })
}

/// The node an overlay line under `pointer` names, when the hand is on one.
///
/// A drilling has no body to ray-pick and its line lies inside the material, so the picture is the
/// target: the pointer is measured against the projected line at the radius a line chain is picked at
/// and the nearest one answers (U131). This is what lets a maker select a line and move it.
pub(crate) fn pick(
    shapes: &[DrillingShape],
    camera: Camera,
    rect: Rect,
    pointer: eframe::egui::Pos2,
) -> Option<model::Id> {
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
        if distance <= reach && best.is_none_or(|(closest, _)| distance < closest) {
            best = Some((distance, shape.id));
        }
    }
    best.map(|(_, id)| id)
}

/// The shapes under a live drag: the dragged lines' frames moved, every other picture unchanged.
///
/// A drag writes nothing, so the document's shapes are where the line was; the preview is one rigid
/// transform applied to the moved nodes, and `moving` names the lines under them, so the cylinders of
/// a dragged line follow it at once while a dragged board leaves every other line where it stands
/// (U131).
pub(crate) fn previewed(
    shapes: &[DrillingShape],
    preview: Option<crate::gizmo_math::Preview<'_>>,
    moving: &[model::Id],
) -> Vec<DrillingShape> {
    let Some(preview) = preview else {
        return shapes.to_vec();
    };
    shapes
        .iter()
        .map(|shape| {
            if !moving.contains(&shape.id) {
                return shape.clone();
            }
            shape.previewed(preview).unwrap_or_else(|| shape.clone())
        })
        .collect()
}

/// Paints every drilling of the frame: its line, its position point and, when the machining is
/// applied, a cylinder per bore.
pub(crate) fn paint(ui: &Ui, rect: Rect, camera: Camera, shapes: &[DrillingShape]) {
    if shapes.is_empty() {
        return;
    }
    let painter = ui.painter().with_clip_rect(rect);
    let ink = theme::accent(ui);
    let ghost = theme::text_dim(ui);
    for shape in shapes {
        if let (Some(from), Some(to)) =
            (screen_point(camera, rect, shape.origin()), screen_point(camera, rect, shape.axis_end()))
        {
            painter.line_segment([from, to], Stroke::new(1.0, ghost));
        }
        if let Some(at) = screen_point(camera, rect, shape.origin()) {
            painter.circle_filled(at, MOUTH_RADIUS, ink);
        }
        for bore in &shape.bores {
            // The main bore runs forward along the line and the response backwards from the same
            // start, so the direction is the bore's own (U131).
            let direction = if bore.forward { shape.axis() } else { -shape.axis() };
            let start = shape.origin() + direction * bore.start_mm;
            let end = start + direction * bore.length_mm;
            let (Some(entry), Some(exit)) =
                (ring(start, direction, bore.radius()), ring(end, direction, bore.radius()))
            else {
                continue;
            };
            let stroke = Stroke::new(1.4, ink);
            let fill = ink.gamma_multiply(f32::from(BORE_FILL_ALPHA) / 255.0);
            // The body is the strip between the two rings and a disc at each end, so the bore reads as
            // one cylinder and not as two hoops: the picture the prior art draws of a hole.
            let screen: Vec<(Option<eframe::egui::Pos2>, Option<eframe::egui::Pos2>)> = entry
                .iter()
                .zip(&exit)
                .map(|(near, far)| (screen_point(camera, rect, *near), screen_point(camera, rect, *far)))
                .collect();
            for index in 0..screen.len() {
                let (Some(from), Some(to)) = screen.get(index).copied().unwrap_or_default() else {
                    continue;
                };
                let (Some(next), Some(next_far)) = screen.get((index + 1) % screen.len()).copied().unwrap_or_default()
                else {
                    continue;
                };
                painter.add(eframe::egui::Shape::convex_polygon(vec![from, next, next_far, to], fill, Stroke::NONE));
            }
            for end_ring in [&entry, &exit] {
                let points: Vec<eframe::egui::Pos2> =
                    end_ring.iter().filter_map(|point| screen_point(camera, rect, *point)).collect();
                if points.len() >= 3 {
                    painter.add(eframe::egui::Shape::convex_polygon(points, fill, stroke));
                }
            }
            for index in (0..entry.len()).step_by(entry.len() / WALLS) {
                let (Some(from), Some(to)) = (
                    entry.get(index).and_then(|point| screen_point(camera, rect, *point)),
                    exit.get(index).and_then(|point| screen_point(camera, rect, *point)),
                ) else {
                    continue;
                };
                painter.line_segment([from, to], stroke);
            }
        }
    }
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
    use model::Id;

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

    /// A post with a board standing on its end, and the line a fastener row places on that end.
    fn fastener_line() -> (model::Project, model::DrillingAt) {
        let size = model::PanelNominalSize::new(testkit::millimetres(720), testkit::millimetres(560)).expect("a size");
        let post = model::Panel::new(
            Id::new(2).expect("id"),
            "Post",
            size,
            None,
            testkit::millimetres(18),
            model::Placement::IDENTITY,
        )
        .expect("a post");
        let standing =
            model::Placement::new(DVec3::ZERO, DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2)).expect("a board");
        let board = model::Panel::new(Id::new(5).expect("id"), "Board", size, None, testkit::millimetres(18), standing)
            .expect("a board");
        let root = model::Container::new(
            Id::new(1).expect("id"),
            "Root",
            model::Placement::IDENTITY,
            vec![post.into(), board.into()],
        );
        let project = model::Project::new(root).expect("a project");
        let response = model::Bore::new(testkit::millimetres(7), model::BoreDepth::Blind(testkit::millimetres(14)))
            .expect("a response bore");
        let main = model::Bore::new(testkit::millimetres(5), model::BoreDepth::Blind(testkit::millimetres(30)))
            .expect("a main bore");
        let at = model::DrillingAt::new(
            Id::new(2).expect("id"),
            DVec3::new(37.0, 0.0, 9.0),
            DVec3::Y,
            Some(response),
            Some(main),
        );
        (project, at)
    }

    #[test]
    fn a_fastener_line_is_pictured_as_the_cylinders_its_model_drills() {
        // U134: the fastener's body is not our picture — the two bores its model's line names are, so
        // a confirmat's row shows the cylinders a line a person drilled would show.
        let (project, at) = fastener_line();
        let shape = fastening_shape(&project, &testkit::sample_catalog(), at).expect("a shape");
        assert_eq!(shape.id, at.id(), "the picture belongs to the panel that owns the row");
        assert_eq!(shape.bores.len(), 2, "the model names both bores");
        let main = shape.bores[0];
        assert_eq!(main.diameter_mm, 5.0, "the main bore is the record's Ø5");
        assert!(main.forward, "and runs forward, into the post");
        assert_eq!(main.length_mm, 30.0);
        let response = shape.bores[1];
        assert_eq!(response.diameter_mm, 7.0, "the response bore is the record's Ø7");
        assert!(!response.forward, "and runs backwards, into the board behind");
        assert_eq!(response.length_mm, 14.0);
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
    fn the_painter_strokes_the_axis_and_a_cylinder_of_rings_and_walls_for_each_bore() {
        // The picture of a drilling is one axis line, the dot at the position point and, per bore, two
        // rings and four walls — the shape a person reads as the cylinder the prior art draws.
        let origin = DVec3::new(0.0, 0.0, 18.0);
        let shapes = [DrillingShape {
            id: model::Id::new(9).expect("id"),
            placement: model::Placement::new(origin, geom::DQuat::from_rotation_x(std::f64::consts::PI))
                .expect("a line"),
            length_mm: 18.0,
            drilled: true,
            bores: vec![BoreShape { start_mm: 0.0, forward: true, length_mm: 18.0, diameter_mm: 5.0 }],
        }];
        let ctx = eframe::egui::Context::default();
        let mut ink = eframe::egui::Color32::TRANSPARENT;
        let output = ctx.run_ui(eframe::egui::RawInput { screen_rect: Some(viewport()), ..Default::default() }, |ui| {
            ink = theme::accent(ui);
            paint(ui, viewport(), camera(), &shapes);
        });
        let strokes: Vec<eframe::egui::Stroke> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                eframe::egui::Shape::LineSegment { stroke, .. } => Some(*stroke),
                _ => None,
            })
            .collect();
        let dots =
            output.shapes.iter().filter(|clipped| matches!(clipped.shape, eframe::egui::Shape::Circle(_))).count();
        let bodies =
            output.shapes.iter().filter(|clipped| matches!(&clipped.shape, eframe::egui::Shape::Path(_))).count();
        output.drop_without_applying_deltas();
        assert_eq!(dots, 1, "one dot at the position point");
        assert_eq!(strokes.len(), 1 + WALLS, "the axis and the four walls of one bore");
        assert_eq!(bodies, 2 + RING_SEGMENTS, "a disc at each end and one quad per segment of the body");
        assert!(strokes.iter().any(|stroke| stroke.color == ink), "the bore takes the accent ink");
    }

    #[test]
    fn a_click_on_the_line_picks_it_though_the_board_hides_it() {
        // A drilling's line lies inside the material, so a ray pick answers the board: the overlay's
        // own hit test is what lets a maker select the line and move it (U131).
        let camera = camera();
        let rect = viewport();
        let origin = DVec3::new(0.0, 0.0, 18.0);
        let shape = DrillingShape {
            id: model::Id::new(9).expect("id"),
            placement: model::Placement::new(origin, geom::DQuat::from_rotation_x(std::f64::consts::PI))
                .expect("a line"),
            length_mm: 30.0,
            drilled: true,
            bores: Vec::new(),
        };
        let on_the_line = screen_point(camera, rect, origin + DVec3::NEG_Z * 12.0).expect("on screen");
        assert_eq!(
            pick(std::slice::from_ref(&shape), camera, rect, on_the_line),
            Some(shape.id),
            "the hand is on the line"
        );
        let beside = on_the_line + eframe::egui::vec2(40.0, 0.0);
        assert_eq!(pick(std::slice::from_ref(&shape), camera, rect, beside), None, "a hand far from it names nothing");
    }

    #[test]
    fn the_axis_line_reaches_the_farthest_bore_and_stands_as_a_stub_without_one() {
        let origin = DVec3::new(10.0, 20.0, 30.0);
        let bare = DrillingShape {
            id: model::Id::new(9).expect("id"),
            placement: model::Placement::new(origin, geom::DQuat::IDENTITY).expect("a line"),
            length_mm: 0.0,
            drilled: true,
            bores: Vec::new(),
        };
        assert!(bare.axis_end().abs_diff_eq(origin + DVec3::Z * AXIS_STUB_MM, 1.0e-9));
        let drilled = DrillingShape {
            id: model::Id::new(9).expect("id"),
            placement: model::Placement::new(origin, geom::DQuat::IDENTITY).expect("a line"),
            length_mm: 52.0,
            drilled: true,
            bores: vec![
                BoreShape { start_mm: 5.0, forward: true, length_mm: 10.0, diameter_mm: 7.0 },
                BoreShape { start_mm: 22.0, forward: false, length_mm: 30.0, diameter_mm: 5.0 },
            ],
        };
        assert!(drilled.axis_end().abs_diff_eq(origin + DVec3::Z * 52.0, 1.0e-9), "the line covers both bores");
    }
}
