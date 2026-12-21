//! The armed contact gestures: the plane preview and the host-face preview (H5).
//!
//! The editor holds only which gesture is armed (`ui::ContactArm`); this module turns the pointer
//! into the record the one click would write, paints that promise over the scene, and returns the
//! pick for the shell to dispatch. Nothing here mutates the document: the plane pick returns a
//! `ContactPlane` for `node.contact_plane.set`, the host pick a `NodeContactPlace` for
//! `node.contact.place`, and both are one undo entry in the engine.
//!
//! Changes when: the contact gestures gain another target, a typed value or a different preview.

use eframe::egui::{self, Pos2, Rect, Stroke, Ui};
use geom::DVec3;
use model::{ContactPlane, Id, Placement, Project, Sight};
use scene::Camera;
use ui::theme;
use ui::{ContactArm, ContactTarget, Lang, Message};

use crate::gizmo_math::{ray_to, screen_point, surface_under};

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
}

/// The live preview of the armed contact gesture.
#[derive(Debug, Default)]
pub(crate) struct ContactGizmo {
    preview: Option<ContactPreview>,
}

impl ContactGizmo {
    /// Drops the preview; the armed gesture stays where the editor holds it.
    pub(crate) fn reset(&mut self) {
        self.preview = None;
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
        pointer_over_widget: bool,
        lang: Lang,
    ) -> Result<Option<ContactPick>, String> {
        self.preview = None;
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
                let Some(source) = project.primary_contact_plane(arm.node).map(|plane| plane.id()) else {
                    if clicked {
                        return Err(Message::ContactAttachNeedsPlane.text(lang).to_owned());
                    }
                    return Ok(None);
                };
                let Some((target_plane, slide)) = project.face_target(probe.hit.id, probe.face.point, normal) else {
                    if clicked {
                        return Err(Message::ContactHostPickRefused.text(lang).to_owned());
                    }
                    return Ok(None);
                };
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
        }
        Ok(None)
    }

    /// Paints the plane or the host face the next click would commit.
    pub(crate) fn paint(&self, ui: &Ui, rect: Rect, camera: Camera, project: &Project) {
        let Some(preview) = &self.preview else { return };
        match preview {
            ContactPreview::Plane { world_origin, world_normal } => {
                paint_plane(ui, rect, camera, *world_origin, *world_normal);
            }
            ContactPreview::Host { node, host, point, normal, from_world, to_world } => {
                paint_world_face(ui, rect, camera, project, *host, *point, *normal);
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

/// Paints the plane a contact-plane click would write: the quad of its plane and its outward normal.
fn paint_plane(ui: &Ui, rect: Rect, camera: Camera, origin: DVec3, normal: DVec3) {
    let painter = ui.painter_at(rect);
    let ink = theme::accent(ui);
    let fill = theme::accent_fill(ui);
    let stroke = Stroke::new(theme::HELPER_STROKE, ink);
    if let Some(corners) = plane_corners(origin, normal, 60.0) {
        let screen: Option<Vec<Pos2>> = corners.into_iter().map(|point| screen_point(camera, rect, point)).collect();
        if let Some(points) = screen {
            painter.add(egui::Shape::convex_polygon(points, fill, stroke));
        }
        if let Some(tip) = screen_point(camera, rect, origin + normal * 40.0)
            && let Some(home) = screen_point(camera, rect, origin)
        {
            painter.line_segment([home, tip], stroke);
            painter.circle_filled(tip, 3.0, ink);
        }
    }
}

/// The twelve edges of a box over eight local corners.
const EDGES: [(usize, usize); 12] =
    [(0, 1), (1, 3), (3, 2), (2, 0), (4, 5), (5, 7), (7, 6), (6, 4), (0, 4), (1, 5), (2, 6), (3, 7)];

/// Paints the host face under the pointer as the plane a click will attach to.
pub(crate) fn paint_world_face(
    ui: &Ui,
    rect: Rect,
    camera: Camera,
    project: &Project,
    host: Id,
    point: DVec3,
    normal: DVec3,
) {
    let painter = ui.painter_at(rect);
    let ink = theme::accent(ui);
    let fill = theme::accent_fill(ui);
    let stroke = Stroke::new(theme::HELPER_STROKE, ink);
    let corners = project
        .world_placement(host)
        .zip(project.bounds_local(host))
        .and_then(|(world, (min, max))| {
            let local_normal = world.rotation().conjugate() * normal;
            let axis =
                [0usize, 1, 2].into_iter().max_by(|a, b| local_normal[*a].abs().total_cmp(&local_normal[*b].abs()))?;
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
        })
        .or_else(|| plane_corners(point, normal, 40.0));
    let Some(corners) = corners else { return };
    let screen: Option<Vec<Pos2>> = corners.into_iter().map(|corner| screen_point(camera, rect, corner)).collect();
    if let Some(points) = screen {
        painter.add(egui::Shape::convex_polygon(points, fill, stroke));
    }
}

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
