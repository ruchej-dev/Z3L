//! The insertion tool: the ghost of the record the next click places, and the click itself.
//!
//! The arm holds the record (`ui::InsertArm`) and the container every creation lands in
//! (`Editor::creation_target`); this module turns the pointer into the one place the click would put
//! it. The point is the face under the hand — the surface the ruler would measure, taken through the
//! narrators' one probe (`gizmo_math::surface_under`, ADR 0118) — and the ghost is the box the record
//! was measured at, drawn on that face: a hinge is a thing with a size, so the maker sees what the
//! click will hang before it hangs it (ADR 0149).
//!
//! The click writes one `catalogue.insert`: one undo entry and one instance node. The arm stays,
//! because a workshop hangs four hinges in a run, and Escape is what ends the tool.
//!
//! The ghost is shell paint, not the session overlay: an overlay entry is keyed by the id of a node
//! the document holds, and the instance the next click makes has none yet (ADR 0093, as for
//! `fill_gizmo`).
//!
//! Changes when: the insertion gains a second anchor (an end, a niche), a typed number, or a key that
//! flips the part it places.

use eframe::egui::{self, Pos2, Rect, Stroke, Ui};
use geom::{Contact, DVec2, DVec3};
use model::{Attach, Bounds, Id, ItemId, Placement, Project, Sight};
use scene::Camera;
use ui::theme;
use ui::{InsertArm, InsertSurface};

use crate::gizmo_math::{WorkPlane, screen_point, surface_under};

/// What one pointer frame of the insertion tool carries besides the camera and the records.
///
/// The contact adapter is what measures a body the boxes cannot describe, so the face under the hand
/// is the face the ruler would find (U121); the chrome flag is what keeps a press on a plate from
/// placing a part behind it.
#[derive(Clone, Copy)]
pub(crate) struct InsertInput<'a> {
    /// The adapter the probe measures the bodies with.
    pub(crate) contact: &'a dyn Contact,
    /// Whether the chrome — a panel, a card — owns the pointer this frame.
    pub(crate) pointer_over_widget: bool,
}

/// What the click would write: the record, its place in the container's frame, and its box.
#[derive(Clone, Copy, Debug)]
pub(crate) struct InsertGhost {
    /// The record in hand.
    pub(crate) item: ItemId,
    /// Where the instance's own origin would sit, in the parent's frame.
    pub(crate) placement: Placement,
    /// The box the record was measured at, or `None` when the directory never measured it.
    pub(crate) bounds: Option<Bounds>,
    /// The host node and the world contact point and normal when a contact plane met a face.
    pub(crate) contact: Option<(Id, DVec3, DVec3)>,
}

/// The live insertion tool: the place under the pointer, which the click would write.
#[derive(Debug, Default)]
pub(crate) struct InsertGizmo {
    ghost: Option<InsertGhost>,
}

impl InsertGizmo {
    /// The place the click would insert at, `None` while the pointer names no surface.
    pub(crate) fn ghost(&self) -> Option<InsertGhost> {
        self.ghost
    }

    /// Drops the ghost; the tool wrote nothing.
    pub(crate) fn reset(&mut self) {
        self.ghost = None;
    }

    /// Follows the pointer, paints the ghost and reports whether the click placed the record.
    ///
    /// `record` is the record in the arm's hand with the box the directory measured, or `None` while
    /// the card has chosen none: an unchosen arm draws nothing and commits nothing, because there is
    /// no part to place (the card's own row says so).
    #[allow(
        clippy::too_many_arguments,
        reason = "one frame's pointer, camera, document and input, as every gizmo reads them"
    )]
    #[allow(
        clippy::too_many_arguments,
        reason = "one frame's pointer, camera, document and input, as every gizmo reads them"
    )]
    pub(crate) fn update(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        rect: Rect,
        camera: Camera,
        project: &Project,
        parent: Id,
        arm: &mut InsertArm,
        bounds: Option<Bounds>,
        input: InsertInput<'_>,
        sight: Sight<'_>,
    ) -> bool {
        let Some(item) = arm.item else {
            self.ghost = None;
            return false;
        };
        let Some(pointer) = response.hover_pos().or_else(|| response.interact_pointer_pos()) else {
            self.ghost = None;
            arm.clear_insert_surface();
            return false;
        };
        if input.pointer_over_widget {
            self.ghost = None;
            arm.clear_insert_surface();
            return false;
        }
        let ray = crate::gizmo_math::ray_to(pointer, rect, camera);
        let probe = surface_under(project, input.contact, ray.origin(), ray.direction(), sight);
        let surface = match probe {
            Some(probe) => surface_of(project, &probe, arm.attach, sight, input.contact),
            None => {
                // A class that clings to a surface has nothing to cling to in empty space; a free one
                // follows the camera's own plane, which is the ground a maker expects.
                let plane = WorkPlane::from_camera(camera);
                let Some(local) = plane.pointer_point(camera, rect, pointer) else {
                    self.ghost = None;
                    arm.clear_insert_surface();
                    return false;
                };
                InsertSurface {
                    attach: Attach::Free,
                    point: plane.world(local),
                    normal: DVec3::Z,
                    walls: None,
                    host: model::ClassCode::UNCLASSIFIED,
                    host_id: None,
                }
            }
        };
        if !arm.offer_insert_surface(surface) {
            self.ghost = None;
            return false;
        }
        let Some(preview) = arm.insert_preview() else {
            self.ghost = None;
            return false;
        };
        let world = if let Some(plane) = &preview.plane {
            // A contact plane hangs the asset so its outward normal opposes the host face normal;
            // the item origin sits behind the contact point by its local contact origin (H3).
            match plane.placement_on(preview.anchor, preview.normal) {
                Some(world) => world,
                None => {
                    self.ghost = None;
                    return false;
                }
            }
        } else {
            let Some(plane) = WorkPlane::from_face(preview.anchor, preview.normal) else {
                self.ghost = None;
                return false;
            };
            let Some(world) = plane.placement_at(DVec2::ZERO) else {
                self.ghost = None;
                return false;
            };
            world
        };
        // The command stores a placement relative to the container, so the world frame is measured
        // into the parent's own frame here rather than inside the command.
        let Ok(placement) = project.placement_in_parent(parent, world) else {
            self.ghost = None;
            return false;
        };
        let contact =
            preview.host_id.filter(|_| preview.plane.is_some()).map(|host| (host, preview.anchor, preview.normal));
        let ghost = InsertGhost { item, placement, bounds, contact };
        self.ghost = Some(ghost);
        paint(ui, camera, rect, ghost);
        response.clicked()
    }
}

/// The surface under the pointer as the insertion arm reads it: a face, an edge, an underside or a
/// niche, with the niche's two side walls taken from the modelled void and the host's own class.
fn surface_of(
    project: &Project,
    probe: &model::Probe,
    attach: Attach,
    sight: Sight<'_>,
    contact: &dyn Contact,
) -> InsertSurface {
    let host = project.class(probe.hit.id).unwrap_or(model::ClassCode::UNCLASSIFIED);
    if attach == Attach::Niche
        && let Ok(niche) = project.niche(probe.face.point, sight, Some(contact))
    {
        let right =
            project.world_placement(niche.product).map(|placement| placement.rotation() * DVec3::X).unwrap_or(DVec3::X);
        let left = niche.min;
        let right_end = left + right * niche.size.x;
        return InsertSurface {
            attach: Attach::Niche,
            point: probe.face.point,
            normal: probe.face.normal,
            walls: Some((left, right_end)),
            host,
            host_id: Some(probe.hit.id),
        };
    }
    let attach = if project.panel(probe.hit.id).is_some() {
        let face_normal =
            project.world_placement(probe.hit.id).map(|placement| placement.rotation() * DVec3::Z).unwrap_or(DVec3::Z);
        if probe.face.normal.dot(face_normal).abs() > 0.8 {
            if probe.face.normal.z < -0.5 { Attach::Underside } else { Attach::Face }
        } else {
            Attach::Edge
        }
    } else {
        Attach::Face
    };
    InsertSurface {
        attach,
        point: probe.face.point,
        normal: probe.face.normal,
        walls: None,
        host,
        host_id: Some(probe.hit.id),
    }
}

/// The twelve edges of a box, as pairs of corner indices.
const EDGES: [(usize, usize); 12] =
    [(0, 1), (1, 3), (3, 2), (2, 0), (4, 5), (5, 7), (7, 6), (6, 4), (0, 4), (1, 5), (2, 6), (3, 7)];

/// How far the cross reaches either side of the point a record with no box leaves, in points.
const CROSS_REACH: f32 = 5.0;

/// Paints the ghost: the record's box at the place the click would hang it.
fn paint(ui: &Ui, camera: Camera, rect: Rect, ghost: InsertGhost) {
    let painter = ui.painter_at(rect);
    let ink = theme::accent(ui);
    let Some(origin) = screen_point(camera, rect, ghost.placement.translation()) else {
        return;
    };
    let Some(bounds) = ghost.bounds else {
        // A record the directory never measured has no box to draw: the point is still the promise,
        // so the cross stands where the part will go.
        painter.line_segment(
            [origin - egui::vec2(CROSS_REACH, 0.0), origin + egui::vec2(CROSS_REACH, 0.0)],
            Stroke::new(1.5, ink),
        );
        painter.line_segment(
            [origin - egui::vec2(0.0, CROSS_REACH), origin + egui::vec2(0.0, CROSS_REACH)],
            Stroke::new(1.5, ink),
        );
        return;
    };
    // The box belongs to the record's own frame, so the instance's placement puts it in the world:
    // what the ghost draws is what the node will draw once the command has written it.
    let corners = bounds.corners();
    let corner = |index: usize| -> Option<Pos2> {
        let unit = corners.get(index)?;
        let local = unit.map(|value| value.millimetres_f64());
        screen_point(camera, rect, ghost.placement.transform_point(DVec3::new(local[0], local[1], local[2])))
    };
    for (from, to) in EDGES {
        if let (Some(from), Some(to)) = (corner(from), corner(to)) {
            painter.line_segment([from, to], Stroke::new(1.5, ink));
        }
    }
}
