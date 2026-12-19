//! The sweep tool's ghost: the flame the pointer places, drawn as a wireframe over the scene (F1).
//!
//! The draft holds the body and the pointer only moves its placement on the work plane; the ghost is
//! the body's own derived mesh projected into the viewport, so what the person sees before the click
//! is the shape the one `object.sweep.create` command stores (ADR 0353). Nothing here writes the
//! document: Escape drops the draft for free.
//!
//! Changes when: the sweep ghost's drawing or the plane the pointer places it on changes.

use std::collections::HashSet;

use eframe::egui::{self, Color32, Pos2, Stroke, Ui};
use geom::DVec3;
use model::Placement;
use scene::Camera;
use ui::SweepDraft;
use ui::theme;

use crate::gizmo_math::{WorkPlane, ray_to, screen_point};

/// The ink of the ghost's wireframe: the theme's own accent, so the preview reads as one thing with
/// the ribbon cell that armed it and changes with the palette.
const GHOST_INK: Color32 = theme::ACCENT;

/// The stroke of one ghost edge, in points.
const GHOST_STROKE: f32 = 1.4;

/// The placement the pointer names on the work plane: the plane's own frame moved to the point under
/// the pointer.
pub(crate) fn pointer_placement(
    camera: Camera,
    viewport: egui::Rect,
    plane: WorkPlane,
    pointer: Pos2,
) -> Option<Placement> {
    let ray = ray_to(pointer, viewport, camera);
    let world = plane.ray_point(ray)?;
    plane.placement_at(plane.local(world))
}

/// Paints the draft's swept body as a wireframe at the draft's placement.
pub(crate) fn paint(ui: &Ui, viewport: egui::Rect, camera: Camera, draft: &SweepDraft) {
    let Ok(body) = draft.constructive() else {
        return;
    };
    let Ok(mesh) = param::build_sweep_mesh(&body) else {
        return;
    };
    let painter = ui.painter().with_clip_rect(viewport);
    let placement = draft.placement();
    let project = |index: usize| -> Option<Pos2> {
        let position = mesh.positions().get(index)?;
        let local =
            DVec3::new(position[0].millimetres_f64(), position[1].millimetres_f64(), position[2].millimetres_f64());
        let world = placement.transform_point(local);
        screen_point(camera, viewport, world)
    };
    let stroke = Stroke::new(GHOST_STROKE, GHOST_INK);
    // Each triangle edge once: the same quad edge is drawn once however many triangles share it.
    let mut drawn: HashSet<(u32, u32)> = HashSet::new();
    for face in mesh.faces() {
        let count = face.len();
        for corner in 0..count {
            let a = face[corner];
            let b = face[(corner + 1) % count];
            let key = if a < b { (a, b) } else { (b, a) };
            if !drawn.insert(key) {
                continue;
            }
            if let (Some(first), Some(second)) = (project(a as usize), project(b as usize)) {
                painter.line_segment([first, second], stroke);
            }
        }
    }
}
