//! The viewport pointer of a CAD dimension tool: snapping, curve picking, live preview and clicks.
//!
//! The draft lives in the UI editor as view state (`ui::DimensionDraft`); this module resolves the
//! pointer through the one scene snap resolver, names the nearest analytic curve when a radial tool
//! asks, paints the preview from the same model presentation the committed dimension uses, and
//! reports when a click committed the draft.

use eframe::egui::{self, Pos2, Rect};
use engine::{DimensionSet, EditScope, Session};
use geom::DVec3;
use model::{
    DimensionMeasurement, DimensionPlacement, DimensionStyle, DraftingHandleKind, Id, Project, Sight, SnapKinds,
};
use scene::Camera;
use ui::{DimensionAction, DimensionEvent, theme};
use units::Length;

use crate::drafting_scene;
use crate::gizmo_math::{Aim, screen_point};
use crate::scene_snap::{self, ScenePoint, SceneSnap};

/// The keyboard state a click carries while a dimension tool runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DimensionModifiers {
    /// Shift locks the next point to the plane axis through the last placed point.
    pub(crate) axis_lock: bool,
    /// Alt takes the pointer as it is, without a surface and without snaps.
    pub(crate) ignore_snaps: bool,
}

/// Everything one pointer frame of a dimension tool reads.
pub(crate) struct DimensionInput<'a> {
    /// The camera the viewport draws through.
    pub(crate) camera: Camera,
    /// The viewport rectangle, in points.
    pub(crate) rect: Rect,
    /// The workspace's allowed snaps.
    pub(crate) kinds: SnapKinds,
    /// The contact adapter the probe uses.
    pub(crate) contact: Option<&'a dyn geom::Contact>,
    /// Whether the chrome owns the pointer this frame.
    pub(crate) pointer_over_widget: bool,
    /// The keyboard state a click carries.
    pub(crate) modifiers: DimensionModifiers,
    /// The hidden set, so a hidden part is crossed by the snap probe.
    pub(crate) sight: Sight<'a>,
}

/// One selected-dimension grip drag in flight.
#[derive(Debug)]
struct Drag {
    dimension: Id,
    kind: model::DimensionKind,
    anchors: Vec<model::Anchor>,
    style: DimensionStyle,
    value_override: Option<DimensionMeasurement>,
    base: DimensionPlacement,
    base_effective_offset_mm: f64,
    handle_kind: DraftingHandleKind,
    start_pointer: Pos2,
    screen_direction: egui::Vec2,
    pixels_per_mm: f32,
    scale: f64,
    scope: EditScope,
}

/// Pointer state of the dimension tool and selected-dimension grip drag.
#[derive(Debug, Default)]
pub(crate) struct DimensionGizmo {
    hover: Option<ScenePoint>,
    drag: Option<Drag>,
}

impl DimensionGizmo {
    /// Drops the hover marker, for example when the tool leaves.
    pub(crate) fn reset(&mut self) {
        self.hover = None;
    }

    /// Drops a selected-dimension grip drag, for example when another tool takes the pointer.
    pub(crate) fn cancel_drag(&mut self) {
        self.drag = None;
    }

    /// Whether a selected-dimension grip drag is currently active.
    pub(crate) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// What captured the pointer in the last frame, for the status bar's readout.
    pub(crate) fn snap_kind(&self) -> Option<model::SnapKind> {
        self.hover.and_then(|hover| hover.kind)
    }

    /// Whether the capture came from a body past the snap budget.
    pub(crate) fn snap_coarse(&self) -> bool {
        self.hover.is_some_and(|hover| hover.coarse)
    }

    /// Reads one pointer frame and returns a commit request when a click finished the draft.
    pub(crate) fn update(
        &mut self,
        response: &egui::Response,
        project: &Project,
        editor: &mut ui::Editor,
        input: DimensionInput<'_>,
        hit_node: Option<Id>,
    ) -> Option<DimensionAction> {
        let DimensionInput { camera, rect, kinds, contact, pointer_over_widget, modifiers, sight } = input;
        let Some(draft) = editor.dimension() else {
            self.reset();
            return None;
        };
        let first = draft.points().last().copied();
        let tool = draft.tool();
        let placing = draft.is_placing();
        let pointer = response.hover_pos().or_else(|| response.interact_pointer_pos());
        let Some(pointer) = pointer else {
            self.reset();
            return None;
        };
        let snap = SceneSnap {
            kinds,
            contact,
            first,
            axis_lock: modifiers.axis_lock,
            ignore_snaps: modifiers.ignore_snaps,
            sight,
        };
        let resolved = scene_snap::resolve(project, Aim { camera, rect, pointer }, snap);
        if let Some(point) = resolved {
            self.hover = Some(point);
            editor.dimension_cursor(project, point.point);
        } else {
            self.hover = None;
        }
        if pointer_over_widget || !response.clicked_by(egui::PointerButton::Primary) {
            return None;
        }
        if tool.is_curve() && !placing {
            let node = hit_node?;
            let curve = nearest_curve_index(project, node, camera, rect, pointer)?;
            let event = editor.dimension_curve(project, node, curve)?;
            return (event == DimensionEvent::Commit).then_some(DimensionAction::Commit);
        }
        let point = self.hover?.point;
        let event = editor.dimension_click(project, point)?;
        (event == DimensionEvent::Commit).then_some(DimensionAction::Commit)
    }

    /// Paints the live preview of the draft and the snap marker.
    pub(crate) fn paint(
        &self,
        ui: &egui::Ui,
        rect: Rect,
        camera: Camera,
        project: &Project,
        draft: &ui::DimensionDraft,
    ) {
        let Some((kind, anchors, style, placement)) = draft.parts() else {
            if let Some(hover) = self.hover {
                let painter = ui.painter().with_clip_rect(rect);
                let color = theme::accent(ui);
                painter.circle_filled(hover.screen, 3.0, color);
            }
            return;
        };
        let Some(preview_id) = model::Id::new(1) else {
            return;
        };
        let preview = model::Dimension::new(preview_id, kind, anchors, style, placement, None);
        if let Ok(mark) = project.dimension_presentation(&preview) {
            drafting_scene::paint_mark(ui, rect, camera, &mark, theme::drafting(ui));
        }
        if let Some(hover) = self.hover {
            let painter = ui.painter().with_clip_rect(rect);
            painter.circle_filled(hover.screen, 3.0, theme::accent(ui));
        }
    }

    /// Paints the selected dimension's editable placement grips.
    pub(crate) fn paint_handles(
        &self,
        ui: &egui::Ui,
        rect: Rect,
        camera: Camera,
        project: &Project,
        selected: Option<Id>,
    ) {
        let Some(id) = selected else {
            return;
        };
        let Some(record) = project.dimension(id) else {
            return;
        };
        let Ok(handles) = project.dimension_handles(record) else {
            return;
        };
        let painter = ui.painter().with_clip_rect(rect);
        let accent = theme::accent(ui);
        let dark = theme::chrome(ui);
        for handle in handles {
            let Some(screen) =
                screen_point(camera, rect, DVec3::new(handle.position[0], handle.position[1], handle.position[2]))
            else {
                continue;
            };
            painter.circle_filled(screen, 5.0, dark);
            painter.circle_stroke(screen, 5.0, egui::Stroke::new(1.8, accent));
            painter.circle_filled(screen, 2.0, accent);
        }
    }
}

impl DimensionGizmo {
    /// Updates a grip drag on the selected dimension's placement handles.
    pub(crate) fn update_selected_drag(&mut self, input: DimensionDragInput<'_>) -> Result<bool, String> {
        let DimensionDragInput { ui, response, rect, camera, session, editor, pointer_over_widget } = input;
        let pointer = response.interact_pointer_pos().or_else(|| response.hover_pos());
        if self.drag.is_none() {
            if pointer_over_widget || !ui.input(|input| input.pointer.primary_pressed()) {
                return Ok(false);
            }
            let Some(pointer) = pointer else {
                return Ok(false);
            };
            let Some(dimension_id) = editor.selected_dimension() else {
                return Ok(false);
            };
            let Some(record) = session.project().dimension(dimension_id).cloned() else {
                return Ok(false);
            };
            let handles = session.project().dimension_handles(&record).map_err(|error| error.to_string())?;
            let mut chosen: Option<(f32, model::DraftingHandle)> = None;
            for handle in handles {
                let Some(screen) =
                    screen_point(camera, rect, DVec3::new(handle.position[0], handle.position[1], handle.position[2]))
                else {
                    continue;
                };
                let distance = screen.distance(pointer);
                if distance <= 11.0 && chosen.is_none_or(|(best, _)| distance < best) {
                    chosen = Some((distance, handle));
                }
            }
            let Some((_distance, handle)) = chosen else {
                return Ok(false);
            };
            let Some(start_screen) =
                screen_point(camera, rect, DVec3::new(handle.position[0], handle.position[1], handle.position[2]))
            else {
                return Ok(false);
            };
            let far = [
                handle.position[0] + handle.direction[0] * 100.0,
                handle.position[1] + handle.direction[1] * 100.0,
                handle.position[2] + handle.direction[2] * 100.0,
            ];
            let Some(end_screen) = screen_point(camera, rect, DVec3::new(far[0], far[1], far[2])) else {
                return Ok(false);
            };
            let vector = end_screen - start_screen;
            let length = vector.length();
            if length <= 1e-3 {
                return Ok(false);
            }
            let base = record.placement().clone();
            let base_offset_mm = base.offset.millimetres_f64();
            let effective = if base_offset_mm.abs() < 1e-6 { 10.0 } else { base_offset_mm };
            self.drag = Some(Drag {
                dimension: dimension_id,
                kind: record.kind(),
                anchors: record.anchors().to_vec(),
                style: record.style().clone(),
                value_override: record.value_override().cloned(),
                base,
                base_effective_offset_mm: effective,
                handle_kind: handle.kind,
                start_pointer: pointer,
                screen_direction: vector / length,
                pixels_per_mm: length / 100.0,
                scale: if handle.scale.abs() < 1e-9 { 1.0 } else { handle.scale },
                scope: session.edit_scope(),
            });
            return Ok(false);
        }
        let Some(drag) = self.drag.as_ref() else {
            return Ok(false);
        };
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            session.cancel_edit(drag.scope);
            self.drag = None;
            return Ok(true);
        }
        let down = ui.input(|input| input.pointer.primary_down());
        if !down {
            let scope = drag.scope;
            self.drag = None;
            session.end_edit();
            let _ = scope;
            return Ok(false);
        }
        let Some(pointer) = pointer else {
            return Ok(false);
        };
        let delta_screen = pointer - drag.start_pointer;
        let along = delta_screen.dot(drag.screen_direction) / drag.pixels_per_mm.max(1e-6);
        let delta_mm = f64::from(along);
        let mut placement = drag.base.clone();
        match drag.handle_kind {
            DraftingHandleKind::Offset => {
                let value = drag.base_effective_offset_mm + delta_mm / drag.scale;
                placement.offset =
                    Length::from_millimetres_f64(value).ok_or_else(|| "offset out of range".to_owned())?;
            }
            DraftingHandleKind::Text => {
                let value = drag.base.text_offset.millimetres_f64() + delta_mm;
                placement.text_offset =
                    Length::from_millimetres_f64(value).ok_or_else(|| "text position out of range".to_owned())?;
            }
        }
        let params = DimensionSet {
            dimension: drag.dimension,
            kind: drag.kind,
            anchors: drag.anchors.clone(),
            style: drag.style.clone(),
            placement,
            value_override: drag.value_override.clone(),
        };
        let value = serde_json::to_value(&params).map_err(|error| error.to_string())?;
        let scope = drag.scope;
        session.dispatch_in(scope, engine::DIMENSION_SET_ID, &value).map_err(|error| error.to_string())?;
        Ok(true)
    }
}

/// One frame of the selected-dimension grip drag update.
pub(crate) struct DimensionDragInput<'a> {
    /// The frame's `egui` handle.
    pub(crate) ui: &'a egui::Ui,
    /// The viewport response.
    pub(crate) response: &'a egui::Response,
    /// The viewport rectangle.
    pub(crate) rect: Rect,
    /// The camera.
    pub(crate) camera: Camera,
    /// The session the drag writes into.
    pub(crate) session: &'a mut Session,
    /// The editor owning the selection.
    pub(crate) editor: &'a mut ui::Editor,
    /// Whether the chrome covers the pointer.
    pub(crate) pointer_over_widget: bool,
}

/// The curve of `node` nearest the pointer on screen, or `None` when the node has no curves.
fn nearest_curve_index(project: &Project, node: Id, camera: Camera, rect: Rect, pointer: Pos2) -> Option<u32> {
    let placement = project.world_placement(node)?;
    let curves = project.node_curves(node).ok()?;
    let mut best: Option<(f32, u32)> = None;
    for (index, curve) in curves.iter().enumerate() {
        let Ok(curve_index) = u32::try_from(index) else {
            continue;
        };
        let center = DVec3::new(curve.center[0].millimetres_f64(), curve.center[1].millimetres_f64(), 0.0);
        let radius = curve.radius.millimetres_f64();
        let start = curve.start_angle.radians_f64();
        let sweep = curve.sweep.radians_f64();
        let steps = 48;
        for step in 0..=steps {
            let angle = start + sweep * (step as f64 / steps as f64);
            let local = center + DVec3::new(radius * angle.cos(), radius * angle.sin(), 0.0);
            let world = placement.transform_point(local);
            let Some(screen) = screen_point(camera, rect, world) else {
                continue;
            };
            let distance = screen.distance(pointer);
            if best.is_none_or(|(closest, _)| distance < closest) {
                best = Some((distance, curve_index));
            }
        }
    }
    best.map(|(_, index)| index)
}
