//! The armed contact gestures: the plane preview and the host-face preview (H5).
//!
//! The editor holds only which gesture is armed (`ui::ContactArm`); this module turns the pointer
//! into the record the one click would write, paints that promise over the scene, and returns the
//! pick for the shell to dispatch. Nothing here mutates the document: the plane pick returns a
//! `ContactPlane` for `node.contact_plane.set`, the host pick a `NodeContactPlace` for
//! `node.contact.place`, and both are one undo entry in the engine.
//!
//! Changes when: the contact gestures gain another target, a typed value or a different preview.

use std::sync::Arc;

use eframe::egui::{self, Pos2, Rect, Stroke, Ui};
use geom::{DMat4, DVec3, MeshData};
use model::{ContactPlane, ContactPlaneId, Id, Placement, Project, Sight};
use render::{Marker, MarkerShape};
use scene::{Camera, Drawable};
use ui::theme;
use ui::{ContactArm, ContactTarget, Lang, Message};

use crate::contact_mate::{self, MateCandidate, MateKey};
use crate::gizmo_math::{ray_to, screen_point, surface_under};

/// How one overlay plane draws beside the selected body's ordinary planes (U217).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlaneOverlayStyle {
    /// The chosen source plane of an explicit mate.
    Source,
    /// The active target plane of a candidate pair.
    Active,
    /// Another valid candidate, drawn as a quiet depth-tested outline.
    Candidate,
}

/// One contact plane the shell should draw in the depth-tested source pass.
pub(crate) type PlaneOverlaySpec = (Id, ContactPlaneId, PlaneOverlayStyle);

/// The place a contact-plane pick would write, with its world preview.
#[derive(Clone, Debug)]
pub(crate) enum ContactPreview {
    /// A local contact plane picked on the object surface.
    Plane {
        /// The world point on the object surface.
        world_origin: DVec3,
        /// The outward world normal of the previewed plane, after any flip.
        world_normal: DVec3,
    },
    /// A host face the attach click would bind the item to.
    Host {
        /// The item that would attach.
        node: Id,
        /// The host node under the pointer.
        host: Id,
        /// The world point on the host face.
        point: DVec3,
        /// The outward world normal of the host face.
        normal: DVec3,
        /// The item's world placement before the attachment.
        from_world: Placement,
        /// The item's world placement after the attachment.
        to_world: Placement,
    },
    /// The mate an explicit target pick would commit (U217).
    Mate {
        /// The moving item.
        node: Id,
        /// The item's world placement before the mate.
        from_world: Placement,
        /// The item's world placement after the mate.
        to_world: Placement,
    },
}

/// What a contact click asks the shell to write.
#[derive(Clone, Debug)]
pub(crate) enum ContactPick {
    /// Write this contact plane with `node.contact_plane.set`.
    Plane {
        /// The node that takes the plane.
        node: Id,
        /// The local record.
        plane: ContactPlane,
    },
    /// Attach the item with `node.contact.place`.
    Host {
        /// The host face and point in world coordinates.
        place: engine::NodeContactPlace,
    },
    /// Advance the explicit mate to its target-plane step; no command yet (U217).
    MateSource {
        /// The moving node.
        node: Id,
        /// The source plane picked on it.
        plane: ContactPlaneId,
    },
}

/// The live preview of the armed contact gesture.
#[derive(Debug, Default)]
pub(crate) struct ContactGizmo {
    preview: Option<ContactPreview>,
    /// The target plane chosen with Tab on a host face, kept while the pointer stays on it.
    target_preferred: Option<ContactPlaneId>,
    /// Candidates of the explicit mate's target step, sorted by score (U217).
    candidates: Vec<MateCandidate>,
    /// The active candidate identity kept across frames with hysteresis (U217).
    active: Option<MateKey>,
    /// A candidate chosen with Tab or a marker click, held while the pointer stays put (U217).
    cycle_hold: Option<(Pos2, MateKey)>,
    /// The depth-tested planes to draw for the current explicit gesture (U217).
    overlays: Vec<PlaneOverlaySpec>,
}

/// The four inks a selected body's contact-plane overlay draws with.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ContactInks {
    /// Low-alpha fill of an ordinary plane.
    pub muted_fill: [f32; 4],
    /// Outline and normal arrow of an ordinary plane.
    pub muted_stroke: [f32; 4],
    /// Fill of the selected, hovered or active plane.
    pub active_fill: [f32; 4],
    /// Outline and normal arrow of the selected, hovered or active plane.
    pub active_stroke: [f32; 4],
    /// Fill of the chosen source plane of an explicit mate (U217).
    pub source_fill: [f32; 4],
    /// Outline and normal arrow of the chosen source plane of an explicit mate (U217).
    pub source_stroke: [f32; 4],
    /// Outline and normal arrow of another mate candidate (U217).
    pub candidate_stroke: [f32; 4],
}

/// How far a drawn contact plane stands off its body face along its normal, in millimetres.
///
/// A source drawable writes no depth, but it tests against the opaque pass: the small bias keeps
/// the plane from fighting the face it sits on while still hiding it behind any other body (U216).
const PLANE_BIAS_MM: f64 = 0.35;
/// The width of a contact plane's outline ribbon, in millimetres.
const PLANE_OUTLINE_MM: f64 = 1.6;
/// The width of a contact plane's normal shaft, in millimetres.
const PLANE_ARROW_SHAFT_MM: f64 = 2.2;
/// The width of a contact plane's normal arrowhead, in millimetres.
const PLANE_ARROW_HEAD_MM: f64 = 7.0;
/// The shortest normal arrow a contact plane draws, in millimetres.
const PLANE_ARROW_MIN_MM: f64 = 22.0;
/// The longest normal arrow a contact plane draws, in millimetres.
const PLANE_ARROW_MAX_MM: f64 = 90.0;

impl ContactGizmo {
    /// Drops the preview; the armed gesture stays where the editor holds it.
    pub(crate) fn reset(&mut self) {
        self.preview = None;
        self.target_preferred = None;
        self.candidates.clear();
        self.active = None;
        self.cycle_hold = None;
        self.overlays.clear();
    }

    /// The planes the explicit mate preview highlights for the depth-tested plane pass (U217).
    pub(crate) fn overlay_specs(&self) -> &[PlaneOverlaySpec] {
        &self.overlays
    }

    /// The candidate keys of an explicit mate target step, for tests (U217).
    #[cfg(test)]
    pub(crate) fn candidate_keys(&self) -> Vec<MateKey> {
        self.candidates.iter().map(|candidate| candidate.key).collect()
    }

    /// The step sentence naming the chosen target body and plane while an explicit mate previews.
    pub(crate) fn step_sentence(&self, project: &Project, lang: Lang) -> Option<String> {
        let active = self.active.and_then(|key| contact_mate::candidate_for(&self.candidates, key))?;
        if !matches!(self.preview, Some(ContactPreview::Mate { .. })) {
            return None;
        }
        let name = project.node(active.host).map_or_else(|| active.host.to_string(), |node| node.name().to_owned());
        let plane = Message::ContactPlaneLabel.with(lang, [&active.target_plane.get().to_string()]);
        Some(Message::ContactStepNamed.with(lang, [Message::ContactStepDrop.text(lang), name.as_str(), plane.as_str()]))
    }

    /// Follows the pointer and reports the pick a click just asked for.
    #[allow(clippy::too_many_arguments, reason = "one frame's pointer, camera, document and armed gesture")]
    pub(crate) fn update(
        &mut self,
        response: &egui::Response,
        rect: Rect,
        camera: Camera,
        project: &Project,
        contact: &dyn geom::Contact,
        sight: Sight<'_>,
        arm: ContactArm,
        source_plane: Option<ContactPlaneId>,
        pointer_over_widget: bool,
        lang: Lang,
    ) -> Result<Option<ContactPick>, String> {
        self.preview = None;
        self.overlays.clear();
        if pointer_over_widget {
            return Ok(None);
        }
        let Some(pointer) = response.hover_pos().or_else(|| response.interact_pointer_pos()) else {
            return Ok(None);
        };
        let clicked = response.clicked_by(egui::PointerButton::Primary);
        let ray = ray_to(pointer, rect, camera);
        let probe = surface_under(project, contact, ray.origin(), ray.direction(), sight);
        match arm.target {
            ContactTarget::Plane => {
                let Some(probe) = probe else {
                    if clicked {
                        return Err(Message::ContactPlanePickRefused.text(lang).to_owned());
                    }
                    return Ok(None);
                };
                if probe.hit.id != arm.node && !project.is_in_subtree(probe.hit.id, arm.node) {
                    if clicked {
                        return Err(Message::ContactPlanePickRefused.text(lang).to_owned());
                    }
                    return Ok(None);
                }
                let Some(world) = project.world_placement(arm.node) else { return Ok(None) };
                let Ok(inverse) = world.inverse() else { return Ok(None) };
                let local_point = inverse.transform_point(probe.face.point);
                let Some(origin) = point_lengths(local_point) else { return Ok(None) };
                let Some(local_normal) = inverse.transform_vector(probe.face.normal).try_normalize() else {
                    return Ok(None);
                };
                let Some(id) = project.next_contact_plane_id(arm.node) else { return Ok(None) };
                let Ok(plane) = ContactPlane::new(id, origin, local_normal) else { return Ok(None) };
                self.preview =
                    Some(ContactPreview::Plane { world_origin: probe.face.point, world_normal: probe.face.normal });
                if clicked {
                    return Ok(Some(ContactPick::Plane { node: arm.node, plane }));
                }
            }
            ContactTarget::Host => {
                let Some(probe) = probe else {
                    if clicked {
                        return Err(Message::ContactHostPickRefused.text(lang).to_owned());
                    }
                    return Ok(None);
                };
                let Some(normal) = probe.face.normal.try_normalize() else { return Ok(None) };
                let source = source_plane
                    .filter(|plane| project.contact_plane(arm.node, *plane).is_some())
                    .or_else(|| project.primary_contact_plane(arm.node).map(|plane| plane.id()));
                let Some(source) = source else {
                    if clicked {
                        return Err(Message::ContactAttachNeedsPlane.text(lang).to_owned());
                    }
                    return Ok(None);
                };
                let candidates = face_targets(project, probe.hit.id, probe.face.point, normal);
                let Some(first) = candidates.first() else {
                    if clicked {
                        return Err(Message::ContactHostPickRefused.text(lang).to_owned());
                    }
                    return Ok(None);
                };
                let cycle = response.ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
                let mut index = self
                    .target_preferred
                    .and_then(|preferred| candidates.iter().position(|(id, _)| *id == preferred))
                    .unwrap_or(0);
                if cycle && candidates.len() > 1 {
                    index = (index + 1) % candidates.len();
                }
                let (target_plane, slide) = candidates.get(index).copied().unwrap_or(*first);
                self.target_preferred = Some(target_plane);
                let place = engine::NodeContactPlace {
                    node: arm.node,
                    plane: source,
                    host: probe.hit.id,
                    target_plane,
                    slide,
                    spin: units::Degrees::default(),
                };
                match engine::contact_place_attachment(project, &place) {
                    Ok(attachment) => {
                        let parent_world = project
                            .parent_of(arm.node)
                            .and_then(|parent| project.world_placement(parent))
                            .unwrap_or_else(|| project.root().placement());
                        let to_world = Placement::compose(parent_world, attachment.placement()).ok();
                        let from_world = project.world_placement(arm.node);
                        if let (Some(to_world), Some(from_world)) = (to_world, from_world) {
                            self.preview = Some(ContactPreview::Host {
                                node: arm.node,
                                host: probe.hit.id,
                                point: probe.face.point,
                                normal,
                                from_world,
                                to_world,
                            });
                        }
                        if clicked {
                            return Ok(Some(ContactPick::Host { place }));
                        }
                    }
                    Err(error) => {
                        if clicked {
                            return Err(error.to_string());
                        }
                    }
                }
            }
            ContactTarget::MateSource => {
                self.candidates.clear();
                self.active = None;
                self.target_preferred = None;
                let picked = contact_mate::nearest_source_plane(project, camera, rect, pointer, arm.node);
                if let Some(plane) = picked {
                    self.overlays.push((arm.node, plane, PlaneOverlayStyle::Source));
                    // A hovered source plane previews the chosen plane through its depth-tested
                    // overlay; the click advances to the target step.
                    if clicked {
                        return Ok(Some(ContactPick::MateSource { node: arm.node, plane }));
                    }
                } else if clicked {
                    return Err(Message::ContactMatePickSource.text(lang).to_owned());
                }
            }
            ContactTarget::MateTarget => {
                let Some(source) = arm.source else {
                    self.candidates.clear();
                    self.active = None;
                    if clicked {
                        return Err(Message::ContactMatePickSource.text(lang).to_owned());
                    }
                    return Ok(None);
                };
                let Some(start_world) = project.world_placement(arm.node) else { return Ok(None) };
                let candidates = contact_mate::collect_candidates(
                    project,
                    camera,
                    rect,
                    pointer,
                    arm.node,
                    Some(source),
                    None,
                    start_world,
                );
                let forward = response.ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
                let backward =
                    response.ctx.input_mut(|input| input.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab));
                let held = match self.cycle_hold {
                    Some((at, key)) if at.distance(pointer) <= 0.25 && candidates.iter().any(|c| c.key == key) => {
                        Some(key)
                    }
                    Some(_) => {
                        self.cycle_hold = None;
                        None
                    }
                    None => None,
                };
                let mut active = if let Some(key) = held {
                    Some(key)
                } else if forward || backward {
                    let step = if backward { -1 } else { 1 };
                    let cycled = contact_mate::cycle_candidate(&candidates, self.active, step);
                    self.cycle_hold = cycled.map(|key| (pointer, key));
                    cycled
                } else {
                    contact_mate::select_candidate(&candidates, self.active)
                };
                let mut clicked = clicked;
                if clicked && candidates.len() > 1 && contact_mate::marker_hit(&candidates, pointer) {
                    active = contact_mate::cycle_candidate(&candidates, active, 1);
                    self.cycle_hold = active.map(|key| (pointer, key));
                    clicked = false;
                }
                self.active = active;
                self.candidates = candidates;
                for (node, plane, style) in contact_mate::candidate_planes(&self.candidates, active) {
                    let style = if node == arm.node {
                        PlaneOverlayStyle::Source
                    } else if style {
                        PlaneOverlayStyle::Active
                    } else {
                        PlaneOverlayStyle::Candidate
                    };
                    self.overlays.push((node, plane, style));
                }
                let Some(chosen) = active.and_then(|key| contact_mate::candidate_for(&self.candidates, key)) else {
                    if clicked {
                        return Err(Message::ContactMateNothing.text(lang).to_owned());
                    }
                    return Ok(None);
                };
                self.preview =
                    Some(ContactPreview::Mate { node: arm.node, from_world: start_world, to_world: chosen.world });
                if clicked {
                    return Ok(Some(ContactPick::Host { place: chosen.place.clone() }));
                }
            }
        }
        Ok(None)
    }

    /// The depth-tested fill and marker lines of the plane or host face the next click would commit.
    ///
    /// The fill is a source drawable uploaded through the plane pass and the outline, normal arrow
    /// and tip are depth-tested scene markers, so geometry in front hides them. Only the ghost
    /// preview stays screen-space (`paint`).
    pub(crate) fn depth_overlays(
        &self,
        ui: &Ui,
        project: &Project,
        points_per_pixel: f32,
    ) -> (Vec<Drawable>, Vec<Marker>) {
        let Some(preview) = &self.preview else { return (Vec::new(), Vec::new()) };
        let accent = theme::accent(ui);
        let fill = theme::accent_fill(ui);
        let stroke = theme::HELPER_STROKE * points_per_pixel;
        let ink = marker_ink(accent);
        let mut drawables = Vec::new();
        let mut markers = Vec::new();
        let corners = match preview {
            ContactPreview::Plane { world_origin, world_normal } => plane_corners(*world_origin, *world_normal, 60.0),
            ContactPreview::Host { point, normal, host, .. } => {
                host_face_corners(project, *host, *point, *normal).or_else(|| plane_corners(*point, *normal, 40.0))
            }
            ContactPreview::Mate { .. } => None,
        };
        if let Some(corners) = corners {
            if let Some(drawable) = fill_drawable(&corners, marker_ink(fill)) {
                drawables.push(drawable);
            }
            for index in 0..corners.len() {
                let Some(&from) = corners.get(index) else { continue };
                let Some(&to) = corners.get((index + 1) % corners.len()) else { continue };
                markers.push(Marker::segment(from, to, ink, stroke));
            }
            if let ContactPreview::Plane { world_origin, world_normal } = preview
                && let Some(tip) =
                    (*world_origin + *world_normal * 40.0).is_finite().then_some(*world_origin + *world_normal * 40.0)
            {
                markers.push(Marker::segment(*world_origin, tip, ink, stroke));
                markers.push(Marker {
                    shape: MarkerShape::Point { at: tip },
                    color: ink,
                    width_px: 6.0 * points_per_pixel,
                    view: None,
                });
            }
        }
        (drawables, markers)
    }

    /// Paints the ghost preview over the viewport image; the contact plane and host face themselves
    /// are depth-tested scene geometry in [`ContactGizmo::depth_overlays`].
    pub(crate) fn paint(&self, ui: &Ui, rect: Rect, camera: Camera, project: &Project) {
        let Some(preview) = &self.preview else { return };
        match preview {
            ContactPreview::Plane { .. } => {}
            ContactPreview::Host { node, from_world, to_world, .. }
            | ContactPreview::Mate { node, from_world, to_world, .. } => {
                paint_ghost(ui, rect, camera, project, *node, *from_world, *to_world);
            }
        }
    }
}

/// A millimetre point as exact document lengths, or `None` when it cannot be stored.
fn point_lengths(point: DVec3) -> Option<[units::Length; 3]> {
    Some([
        units::Length::from_millimetres_f64(point.x)?,
        units::Length::from_millimetres_f64(point.y)?,
        units::Length::from_millimetres_f64(point.z)?,
    ])
}

/// Every target plane of `host` lying on the face at `point_world` with outward `normal_world`,
/// nearest first, with the in-plane slide that moves its origin to the picked point.
///
/// The model's [`Project::face_target`] answers the nearest plane alone; the armed target pick needs
/// the whole list so Tab can cycle the planes that share one face (U216).
fn face_targets(
    project: &Project,
    host: Id,
    point_world: DVec3,
    normal_world: DVec3,
) -> Vec<(ContactPlaneId, [units::Length; 2])> {
    let Some(normal_world) = normal_world.try_normalize() else { return Vec::new() };
    let Some(world) = project.world_placement(host) else { return Vec::new() };
    let Some(planes) = project.contact_planes(host) else { return Vec::new() };
    let mut found: Vec<(f64, ContactPlaneId, [units::Length; 2])> = Vec::new();
    for plane in planes.planes() {
        let Some(plane_normal) = (world.rotation() * plane.normal()).try_normalize() else { continue };
        if plane_normal.dot(normal_world) < 0.99 {
            continue;
        }
        let origin = world.transform_point(plane.origin_mm());
        let u = world.rotation() * plane.u();
        let v = world.rotation() * plane.v();
        let delta = point_world - origin;
        if delta.dot(plane_normal).abs() > model::CONTACT_PLANE_TOLERANCE_MM {
            continue;
        }
        let (Some(su), Some(sv)) =
            (units::Length::from_millimetres_f64(delta.dot(u)), units::Length::from_millimetres_f64(delta.dot(v)))
        else {
            continue;
        };
        found.push((delta.length(), plane.id(), [su, sv]));
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, id, slide)| (id, slide)).collect()
}

/// The triangles of the selected body's contact planes as depth-tested source drawables.
///
/// Each plane draws a low-alpha quad, its outline and a short normal arrow. The source pass blends
/// them over the opaque scene, tests depth and writes none, so a plane behind a body stays hidden
/// and never joins picking or the shadow pass. A selected, hovered or active target plane takes the
/// accent; every other plane stays muted (U216, ADR 0384).
#[allow(clippy::too_many_arguments, reason = "one selected body's plane set and its view-state accents")]
pub(crate) fn plane_overlay(
    project: &Project,
    node: Id,
    highlight: bool,
    selected: Option<ContactPlaneId>,
    hovered: Option<ContactPlaneId>,
    bound: Option<ContactPlaneId>,
    inks: ContactInks,
) -> Vec<Drawable> {
    if !highlight {
        return Vec::new();
    }
    let Some(planes) = project.contact_planes(node) else { return Vec::new() };
    let mut drawables = Vec::new();
    for plane in planes.planes() {
        let active = selected == Some(plane.id()) || hovered == Some(plane.id()) || bound == Some(plane.id());
        let (fill_ink, stroke_ink) =
            if active { (inks.active_fill, inks.active_stroke) } else { (inks.muted_fill, inks.muted_stroke) };
        let Some(world) = project.world_placement(node) else { continue };
        let transform = DMat4::from_rotation_translation(world.rotation(), world.translation());
        let extent = project.bounds_local(node).map(|(min, max)| (max - min).abs().max_element()).unwrap_or(100.0);
        let Some((fill, stroke)) = plane_meshes(plane, extent) else { continue };
        let Some(synthetic) = Id::new(u64::MAX) else { continue };
        drawables.push(Drawable::new(synthetic, Arc::new(fill), transform, fill_ink).as_source());
        drawables.push(Drawable::new(synthetic, Arc::new(stroke), transform, stroke_ink).as_source());
    }
    drawables
}

/// The depth-tested source drawables of one styled contact plane for a mate candidate or bound pair.
///
/// The active and source planes draw a quiet fill and outline; another candidate draws its outline
/// and normal arrow only, so the active pair reads first without a second loud fill (U217).
pub(crate) fn styled_plane_overlay(
    project: &Project,
    node: Id,
    plane_id: ContactPlaneId,
    style: PlaneOverlayStyle,
    inks: ContactInks,
) -> Vec<Drawable> {
    let Some(world) = project.world_placement(node) else { return Vec::new() };
    let Some(plane) = project.contact_plane(node, plane_id) else { return Vec::new() };
    let Some(synthetic) = Id::new(u64::MAX) else { return Vec::new() };
    let transform = DMat4::from_rotation_translation(world.rotation(), world.translation());
    let extent = project.bounds_local(node).map(|(min, max)| (max - min).abs().max_element()).unwrap_or(100.0);
    let Some((fill, stroke)) = plane_meshes(&plane, extent) else { return Vec::new() };
    match style {
        PlaneOverlayStyle::Source => vec![
            Drawable::new(synthetic, Arc::new(fill), transform, inks.source_fill).as_source(),
            Drawable::new(synthetic, Arc::new(stroke), transform, inks.source_stroke).as_source(),
        ],
        PlaneOverlayStyle::Active => vec![
            Drawable::new(synthetic, Arc::new(fill), transform, inks.active_fill).as_source(),
            Drawable::new(synthetic, Arc::new(stroke), transform, inks.active_stroke).as_source(),
        ],
        PlaneOverlayStyle::Candidate => {
            vec![Drawable::new(synthetic, Arc::new(stroke), transform, inks.candidate_stroke).as_source()]
        }
    }
}

/// The fill and outline/arrow meshes of one contact plane, in the body's local frame.
fn plane_meshes(plane: &ContactPlane, body_extent: f64) -> Option<(MeshData, MeshData)> {
    let normal = plane.normal();
    let u = plane.u();
    let v = plane.v();
    let origin = plane.origin_mm();
    let corners = match plane.support() {
        Some(support) if support.len() >= 3 => support
            .iter()
            .map(|point| {
                origin + u * point[0].millimetres_f64() + v * point[1].millimetres_f64() + normal * PLANE_BIAS_MM
            })
            .collect::<Vec<_>>(),
        _ => {
            let half = (body_extent * 0.3).clamp(25.0, 150.0);
            vec![
                origin - u * half - v * half + normal * PLANE_BIAS_MM,
                origin + u * half - v * half + normal * PLANE_BIAS_MM,
                origin + u * half + v * half + normal * PLANE_BIAS_MM,
                origin - u * half + v * half + normal * PLANE_BIAS_MM,
            ]
        }
    };
    let mut fill = MeshBuilder::default();
    for index in 1..corners.len().saturating_sub(1) {
        let (Some(a), Some(b), Some(c)) =
            (corners.first().copied(), corners.get(index).copied(), corners.get(index + 1).copied())
        else {
            continue;
        };
        fill.triangle(a, b, c, normal);
    }
    let mut stroke = MeshBuilder::default();
    let outline_width = (body_extent * 0.004).clamp(PLANE_OUTLINE_MM, 2.4);
    for index in 0..corners.len() {
        let (Some(a), Some(b)) = (corners.get(index).copied(), corners.get((index + 1) % corners.len()).copied())
        else {
            continue;
        };
        stroke.ribbon(a, b, outline_width, normal);
    }
    let half = corners
        .iter()
        .map(|corner| (corner - origin).length())
        .fold(0.0f64, f64::max)
        .clamp(PLANE_ARROW_MIN_MM, PLANE_ARROW_MAX_MM);
    let base = origin + normal * PLANE_BIAS_MM;
    let tip = base + normal * half;
    let shaft_end = base + normal * (half * 0.62);
    stroke.ribbon(base, shaft_end, PLANE_ARROW_SHAFT_MM, u);
    let head = PLANE_ARROW_HEAD_MM * 0.5;
    stroke.triangle(shaft_end - u * head, shaft_end + u * head, tip, normal);
    Some((fill.mesh(), stroke.mesh()))
}

/// The small triangle builder of the plane overlay.
#[derive(Default)]
struct MeshBuilder {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

impl MeshBuilder {
    fn vertex(&mut self, point: DVec3, normal: DVec3) -> u32 {
        let index = self.positions.len() as u32;
        self.positions.push([point.x as f32, point.y as f32, point.z as f32]);
        self.normals.push([normal.x as f32, normal.y as f32, normal.z as f32]);
        index
    }

    /// A triangle drawn from both sides, because a source fragment facing away is discarded.
    fn triangle(&mut self, a: DVec3, b: DVec3, c: DVec3, normal: DVec3) {
        let (a, b, c) = (self.vertex(a, normal), self.vertex(b, normal), self.vertex(c, normal));
        self.indices.extend_from_slice(&[a, b, c, a, c, b]);
    }

    fn quad(&mut self, a: DVec3, b: DVec3, c: DVec3, d: DVec3, normal: DVec3) {
        let (a, b, c, d) =
            (self.vertex(a, normal), self.vertex(b, normal), self.vertex(c, normal), self.vertex(d, normal));
        self.indices.extend_from_slice(&[a, b, c, a, c, d, a, c, b, a, d, c]);
    }

    /// A ribbon of `width` millimetres along `from`→`to`, lying across `normal`.
    fn ribbon(&mut self, from: DVec3, to: DVec3, width: f64, normal: DVec3) {
        let Some(direction) = (to - from).try_normalize() else { return };
        let Some(side) = normal.cross(direction).try_normalize() else { return };
        let side = side * (width * 0.5);
        self.quad(from - side, from + side, to + side, to - side, normal);
    }

    fn mesh(self) -> MeshData {
        MeshData { positions: self.positions, normals: self.normals, indices: self.indices }
    }
}

/// The four corners of a face plane around `origin`, spanning `reach` either side along its tangents.
fn plane_corners(origin: DVec3, normal: DVec3, reach: f64) -> Option<[DVec3; 4]> {
    let normal = normal.try_normalize()?;
    let axis = [DVec3::X, DVec3::Y, DVec3::Z]
        .into_iter()
        .min_by(|a, b| a.dot(normal).abs().total_cmp(&b.dot(normal).abs()))?;
    let u = (axis - normal * axis.dot(normal)).try_normalize()?;
    let v = normal.cross(u).try_normalize()?;
    Some([
        origin - u * reach - v * reach,
        origin + u * reach - v * reach,
        origin + u * reach + v * reach,
        origin - u * reach + v * reach,
    ])
}

/// Converts an egui colour to the straight gamma ink a drawable or marker uses.
fn marker_ink(color: egui::Color32) -> [f32; 4] {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, f32::from(a) / 255.0]
}

/// A depth-tested source quad of the contact preview's fill, from world-space corners.
fn fill_drawable(corners: &[DVec3], color: [f32; 4]) -> Option<Drawable> {
    if corners.len() < 3 {
        return None;
    }
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    for index in 1..corners.len().saturating_sub(1) {
        let a = corners[0];
        let b = corners[index];
        let c = corners[index + 1];
        let normal = (b - a).cross(c - a).try_normalize().unwrap_or(DVec3::Z);
        let base = positions.len() as u32;
        for point in [a, b, c] {
            positions.push([point.x as f32, point.y as f32, point.z as f32]);
            normals.push([normal.x as f32, normal.y as f32, normal.z as f32]);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 1]);
    }
    let synthetic = Id::new(u64::MAX)?;
    let mesh = Arc::new(MeshData { positions, normals, indices });
    Some(Drawable::new(synthetic, mesh, DMat4::IDENTITY, color).as_source())
}

/// The four world corners of the host face containing `point` with outward `normal`.
fn host_face_corners(project: &Project, host: Id, _point: DVec3, normal: DVec3) -> Option<[DVec3; 4]> {
    let (world, (min, max)) = project.world_placement(host).zip(project.bounds_local(host))?;
    let local_normal = world.rotation().conjugate() * normal;
    let axis = [0usize, 1, 2].into_iter().max_by(|a, b| local_normal[*a].abs().total_cmp(&local_normal[*b].abs()))?;
    let positive = local_normal[axis] >= 0.0;
    let fixed = if positive { max[axis] } else { min[axis] };
    let others: Vec<usize> = (0..3).filter(|index| *index != axis).collect();
    let first = *others.first()?;
    let second = *others.get(1)?;
    let corner = |a: f64, b: f64| {
        let mut local = min;
        local[axis] = fixed;
        local[first] = a;
        local[second] = b;
        world.transform_point(local)
    };
    Some([
        corner(min[first], min[second]),
        corner(max[first], min[second]),
        corner(max[first], max[second]),
        corner(min[first], max[second]),
    ])
}

/// The twelve edges of a box over eight local corners.
const EDGES: [(usize, usize); 12] =
    [(0, 1), (1, 3), (3, 2), (2, 0), (4, 5), (5, 7), (7, 6), (6, 4), (0, 4), (1, 5), (2, 6), (3, 7)];

/// Paints the ghost box of the item at the placement the attach click would write.
fn paint_ghost(
    ui: &Ui,
    rect: Rect,
    camera: Camera,
    project: &Project,
    node: Id,
    from_world: Placement,
    to_world: Placement,
) {
    let Some((min, max)) = project.bounds_local(node) else { return };
    let painter = ui.painter_at(rect);
    let ink = theme::accent(ui);
    let stroke = Stroke::new(theme::HELPER_STROKE, ink);
    let corners: Vec<DVec3> = (0..8)
        .map(|bits: u8| {
            DVec3::new(
                if bits & 1 == 0 { min.x } else { max.x },
                if bits & 2 == 0 { min.y } else { max.y },
                if bits & 4 == 0 { min.z } else { max.z },
            )
        })
        .map(|local| {
            let world = from_world.transform_point(local);
            let Ok(inverse) = from_world.inverse() else { return world };
            to_world.transform_point(inverse.transform_point(world))
        })
        .collect();
    let screen = |index: usize| corners.get(index).and_then(|corner| screen_point(camera, rect, *corner));
    for (from, to) in EDGES {
        if let (Some(from), Some(to)) = (screen(from), screen(to)) {
            painter.line_segment([from, to], stroke);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use model::{ContactPlaneId, Container, Geometry, Placement, Project};
    use scene::FaceShading;

    fn pid(value: u32) -> ContactPlaneId {
        ContactPlaneId::new(value).expect("plane id")
    }

    fn cube_project() -> (Project, Id) {
        let root = Container::new(Id::new(1).expect("root"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let cube = project
            .add_object(
                root,
                "Block",
                Placement::IDENTITY,
                Geometry::mesh(testkit::cube_mesh(testkit::millimetres(200))),
            )
            .expect("a cube");
        (project, cube)
    }

    fn plane(id: u32, origin: [units::Length; 3], normal: DVec3) -> ContactPlane {
        ContactPlane::new(pid(id), origin, normal).expect("a contact plane")
    }

    #[test]
    fn the_overlay_is_source_geometry_that_follows_the_highlight_and_the_active_plane() {
        let (mut project, cube) = cube_project();
        let mm = testkit::millimetres;
        project
            .add_contact_plane(cube, plane(1, [units::Length::ZERO, units::Length::ZERO, mm(100)], DVec3::Z))
            .expect("a plane");
        let inks = ContactInks {
            muted_fill: [0.2, 0.2, 0.2, 0.1],
            muted_stroke: [0.2, 0.2, 0.2, 0.5],
            active_fill: [0.8, 0.4, 0.1, 0.3],
            active_stroke: [0.8, 0.4, 0.1, 0.9],
            source_fill: [0.4, 0.5, 0.8, 0.2],
            source_stroke: [0.4, 0.5, 0.8, 0.8],
            candidate_stroke: [0.5, 0.5, 0.5, 0.4],
        };
        let muted = plane_overlay(&project, cube, true, None, None, None, inks);
        assert_eq!(muted.len(), 2, "one fill and one outline/arrow drawable");
        assert!(muted.iter().all(|drawable| drawable.faces == FaceShading::Source));
        assert!(muted.iter().all(|drawable| drawable.id != cube), "the overlay is not the body's own drawable");
        assert_eq!(muted[0].color, inks.muted_fill);
        assert_eq!(muted[1].color, inks.muted_stroke);

        let active = plane_overlay(&project, cube, true, Some(pid(1)), None, None, inks);
        assert_eq!(active[0].color, inks.active_fill);
        assert_eq!(active[1].color, inks.active_stroke);

        let hovered = plane_overlay(&project, cube, true, None, Some(pid(1)), None, inks);
        assert_eq!(hovered[0].color, inks.active_fill);
        assert!(plane_overlay(&project, cube, false, Some(pid(1)), None, None, inks).is_empty());
        // U217: the source pair keeps a fill and outline, while another candidate is a quiet
        // outline; every one of them is depth-tested source geometry.
        let source = styled_plane_overlay(&project, cube, pid(1), PlaneOverlayStyle::Source, inks);
        assert_eq!(source.len(), 2, "the source plane draws its fill and outline");
        assert!(source.iter().all(|drawable| drawable.faces == FaceShading::Source));
        assert_eq!(source[0].color, inks.source_fill);
        let candidate = styled_plane_overlay(&project, cube, pid(1), PlaneOverlayStyle::Candidate, inks);
        assert_eq!(candidate.len(), 1, "another candidate draws only its outline");
        assert_eq!(candidate[0].color, inks.candidate_stroke);
        assert!(candidate.iter().all(|drawable| drawable.faces == FaceShading::Source));
    }

    #[test]
    fn tab_cycles_between_target_planes_on_one_face() {
        let (mut project, cube) = cube_project();
        let mm = testkit::millimetres;
        for id in [1, 2] {
            project
                .add_contact_plane(cube, plane(id, [units::Length::ZERO, units::Length::ZERO, mm(100)], DVec3::Z))
                .expect("a target plane on the top face");
        }
        let point = DVec3::new(10.0, 20.0, 100.0);
        let candidates = face_targets(&project, cube, point, DVec3::Z);
        assert_eq!(candidates.len(), 2, "both planes share the top face");
        assert_eq!(candidates[0].0, pid(1));
        assert_eq!(candidates[1].0, pid(2));
        let (slide_u, slide_v) = (candidates[0].1[0].millimetres_f64(), candidates[0].1[1].millimetres_f64());
        assert!((slide_u - 10.0).abs() < 1.0e-6 && (slide_v - 20.0).abs() < 1.0e-6);
    }
}
