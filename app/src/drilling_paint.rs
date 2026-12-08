//! What an authored drilling looks like: the axis it runs along and a cylinder for each bore.
//!
//! A drilling draws no body of its own — the hole is derived and never stored (ADR 0150, ADR 0272) —
//! so the viewport has to say where the bore is. It says it the way the prior art shows one: the
//! segment's axis as a line from its position point, and each bore as a cylinder of its own diameter
//! and its own length, so a through bore is as long as the board it crosses and a blind one as deep as
//! the number on the card. The picture is drawn over the model and not inside it: a bore is inside the
//! material by definition, so a picture the board could hide would show nothing.
//!
//! The shapes are the derivation's own answer — [`engine::drilled_holes`], the same walk the panels'
//! holes and the inspector's list come from — and they are built when the frame is rebuilt, not on
//! every frame: painting projects and strokes, and reads no document.
//!
//! Changes when: how a drilling is drawn changes, or the frame stops carrying the shapes.

use eframe::egui::{Painter, Rect, Stroke, Ui};
use engine::{DrilledHole, Session};
use geom::DVec3;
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
    /// The position point: the mouth of the near bore.
    pub(crate) origin: DVec3,
    /// The unit axis the bores run along.
    pub(crate) axis: DVec3,
    /// How long the line is drawn: the segment's own length.
    pub(crate) length_mm: f64,
    /// Whether the machining is applied: off draws the line and no cylinder.
    pub(crate) drilled: bool,
    /// The bores the axis really drills, in the order it crosses the panels.
    pub(crate) bores: Vec<BoreShape>,
}

impl DrillingShape {
    /// The world point the axis line ends at: the last bore's far end, or a stub.
    fn axis_end(&self) -> DVec3 {
        let reach =
            self.bores.iter().map(|bore| bore.start_mm + bore.length_mm).fold(0.0_f64, f64::max).max(AXIS_STUB_MM);
        self.origin + self.axis * reach
    }
}

/// One bore of a drilling, as the viewport draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BoreShape {
    /// How far from the mouth the material starts, in millimetres.
    pub(crate) start_mm: f64,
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
    project
        .drillings()
        .into_iter()
        .filter(|at| !flags.hides(project, at.id()))
        .filter_map(|at| {
            let line = project.drilling(at.id())?;
            Some(DrillingShape {
                id: at.id(),
                origin: at.origin(),
                axis: at.axis(),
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
        .collect()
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
            (screen_point(camera, rect, shape.origin), screen_point(camera, rect, shape.axis_end()))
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
            (screen_point(camera, rect, shape.origin), screen_point(camera, rect, shape.axis_end()))
        {
            painter.line_segment([from, to], Stroke::new(1.0, ghost));
        }
        if let Some(at) = screen_point(camera, rect, shape.origin) {
            painter.circle_filled(at, MOUTH_RADIUS, ink);
        }
        for bore in &shape.bores {
            let start = shape.origin + shape.axis * bore.start_mm;
            let end = start + shape.axis * bore.length_mm;
            let (Some(entry), Some(exit)) =
                (ring(start, shape.axis, bore.radius()), ring(end, shape.axis, bore.radius()))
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
    fn the_painter_strokes_the_axis_and_a_cylinder_of_rings_and_walls_for_each_bore() {
        // The picture of a drilling is one axis line, the dot at the position point and, per bore, two
        // rings and four walls — the shape a person reads as the cylinder the prior art draws.
        let origin = DVec3::new(0.0, 0.0, 18.0);
        let shapes = [DrillingShape {
            id: model::Id::new(9).expect("id"),
            origin,
            axis: DVec3::NEG_Z,
            length_mm: 18.0,
            drilled: true,
            bores: vec![BoreShape { start_mm: 0.0, length_mm: 18.0, diameter_mm: 5.0 }],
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
            origin,
            axis: DVec3::NEG_Z,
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
            origin,
            axis: DVec3::Z,
            length_mm: 0.0,
            drilled: true,
            bores: Vec::new(),
        };
        assert!(bare.axis_end().abs_diff_eq(origin + DVec3::Z * AXIS_STUB_MM, 1.0e-9));
        let drilled = DrillingShape {
            id: model::Id::new(9).expect("id"),
            origin,
            axis: DVec3::Z,
            length_mm: 52.0,
            drilled: true,
            bores: vec![
                BoreShape { start_mm: 5.0, length_mm: 10.0, diameter_mm: 7.0 },
                BoreShape { start_mm: 22.0, length_mm: 30.0, diameter_mm: 5.0 },
            ],
        };
        assert!(drilled.axis_end().abs_diff_eq(origin + DVec3::Z * 52.0, 1.0e-9), "the line covers both bores");
    }
}
