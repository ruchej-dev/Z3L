//! Screen-space icons for authored lights.
//!
//! A light has no shaded mesh, so the viewport cannot pick it through a ray against a drawable.
//! Instead it projects the node's world frame and paints a glyph that shows its kind and its
//! direction: a star for a light and a dashed arrow for a sun. A click on the glyph returns the
//! node id ([ADR 0036]). Picking stays in screen space and never touches the document.
//!
//! An authored camera is a solid scene object now — a pyramid with a rectangular base and a shaded
//! triangle on top showing its direction — so the viewport draws it depth-tested like any other
//! body and the mesh ray picks it; it has no screen-space glyph.
//!
//! [ADR 0036]: ../docs/decisions/0036-cameras-and-lights-are-scene-objects.md

use eframe::egui;
use egui::{Color32, Pos2, Stroke, Ui, Vec2};
use geom::DVec3;
use model::{CameraSize, Id, LightKind, NodeQuery, Placement, Project, StructuralKind};
use scene::Camera;
use ui::{ViewFlags, theme};

use crate::gizmo_math::{distance_to_segment, screen_point};

/// Length of a light glyph from its centre to its ray tips, in screen points.
const ICON_SIZE_POINTS: f64 = 30.0;

/// Radius around an icon centre that counts as a click, in points.
const ICON_PICK_RADIUS: f32 = 10.0;

/// Distance from a glyph line that still counts as a click, in points.
const EDGE_PICK_RADIUS: f32 = 4.0;

/// Radius of a light circle, in points.
const LIGHT_RADIUS: f32 = 5.0;

/// Inner radius of a light ray, in points.
const RAY_INNER: f32 = 8.0;

/// Outer radius of a light ray, in points.
const RAY_OUTER: f32 = 12.0;

/// Length of a sun direction arrow, in points.
const SUN_ARROW_LENGTH: f32 = 30.0;

/// The fill colour of a light icon.
const LIGHT_COLOR: Color32 = Color32::from_rgb(255, 198, 92);

/// The outline of an unselected icon.
const OUTLINE_COLOR: Color32 = Color32::from_gray(42);

/// The outline and lines of a selected icon.
const SELECTED_COLOR: Color32 = Color32::WHITE;

/// One authored light projected into the viewport.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SceneIcon {
    /// The document node the icon stands for.
    pub(crate) id: Id,
    /// The projected world origin, in viewport points.
    pub(crate) position: Pos2,
    /// The aimed-at point: a sun arrow tip.
    pub(crate) tip: Option<Pos2>,
    /// The filled light circle radius.
    circle: Option<f32>,
    /// Every glyph line, used for painting and picking.
    segments: Vec<(Pos2, Pos2)>,
}

/// Projects every authored light that is in front of the camera.
///
/// `previewed` carries the world placements of lights inside the nodes an active drag moves. It
/// wins over the document so a glyph follows the pointer in the same frame as the axis handles;
/// an empty slice reads the document.
pub(crate) fn icons(
    camera: Camera,
    viewport: egui::Rect,
    project: &Project,
    previewed: &[(Id, Placement)],
    flags: &ViewFlags,
) -> Vec<SceneIcon> {
    let mut icons = Vec::new();
    for id in project.query(&NodeQuery::any().with_kind(StructuralKind::Light)) {
        // A hidden light draws no glyph and takes no click, like a hidden body.
        if flags.hides(project, id) {
            continue;
        }
        let Some(world) = previewed_world(project, id, previewed) else {
            continue;
        };
        let Some(position) = screen_point(camera, viewport, world.translation()) else {
            continue;
        };
        if let Some(icon) = light_icon(camera, viewport, project, id, world, position) {
            icons.push(icon);
        }
    }
    icons
}

/// A node's world placement, preferring a previewed one during a drag.
fn previewed_world(project: &Project, id: Id, previewed: &[(Id, Placement)]) -> Option<Placement> {
    previewed
        .iter()
        .find(|(node, _)| *node == id)
        .map(|(_, placement)| *placement)
        .or_else(|| project.world_placement(id))
}

/// Builds a light star and, for a sun, a dashed arrow along its travel direction.
fn light_icon(
    camera: Camera,
    viewport: egui::Rect,
    project: &Project,
    id: Id,
    world: Placement,
    position: Pos2,
) -> Option<SceneIcon> {
    let light = project.light(id)?;
    let mut segments = Vec::new();
    for step in 0..8 {
        let angle = std::f32::consts::TAU * step as f32 / 8.0;
        let direction = Vec2::new(angle.cos(), angle.sin());
        segments.push((position + direction * RAY_INNER, position + direction * RAY_OUTER));
    }

    let tip = match light.kind() {
        // A sun and a window both emit along the node's local `-Z`, so both wear the same dashed
        // arrow: a rectangle that turns under the hand has to say which way it faces, or its rotation
        // is invisible (U162). A point light radiates everywhere and has no direction to show.
        LightKind::Sun | LightKind::Area | LightKind::Spot => {
            let travel = world.rotation() * -DVec3::Z;
            let size = icon_world_size(camera, viewport, world.translation(), ICON_SIZE_POINTS);
            screen_point(camera, viewport, world.translation() + travel * size).and_then(|end| {
                let delta = end - position;
                let length = delta.length();
                if !length.is_finite() || length <= f32::EPSILON {
                    return None;
                }
                let direction = delta / length;
                let start = position + direction * (RAY_OUTER + 3.0);
                let arrow_tip = position + direction * SUN_ARROW_LENGTH;
                segments.extend(dashed(start, arrow_tip));
                let perpendicular = Vec2::new(-direction.y, direction.x);
                let base = arrow_tip - direction * 6.0;
                segments.push((arrow_tip, base + perpendicular * 3.0));
                segments.push((arrow_tip, base - perpendicular * 3.0));
                Some(arrow_tip)
            })
        }
        // A point light's glyph is its star alone: it radiates from a place and has no direction.
        LightKind::Point => None,
    };

    Some(SceneIcon { id, position, tip, circle: Some(LIGHT_RADIUS), segments })
}

/// A world size that projects to roughly `points` screen points at the node's depth.
fn icon_world_size(camera: Camera, viewport: egui::Rect, origin: DVec3, points: f64) -> f64 {
    let height = viewport.height().max(1.0) as f64;
    match camera.projection() {
        scene::Projection::Perspective { fov_y } => {
            let distance = (origin - camera.eye()).length().max(1.0);
            2.0 * distance * (fov_y * 0.5).tan() / height * points
        }
        scene::Projection::Orthographic { height: visible } => visible / height * points,
    }
}

/// Splits a screen-space line into dashes.
pub(crate) fn dashed(start: Pos2, end: Pos2) -> Vec<(Pos2, Pos2)> {
    let delta = end - start;
    let length = delta.length();
    if !length.is_finite() || length <= f32::EPSILON {
        return Vec::new();
    }
    let direction = delta / length;
    let mut segments = Vec::new();
    let mut travelled = 0.0;
    while travelled < length {
        let dash_end = (travelled + 4.0).min(length);
        segments.push((start + direction * travelled, start + direction * dash_end));
        travelled += 8.0;
    }
    segments
}

/// The distance from `pointer` to the icon glyph, or `None` when the click misses it.
fn hit_distance(icon: &SceneIcon, pointer: Pos2) -> Option<f32> {
    let mut best = None;
    let centre = icon.position.distance(pointer);
    if centre <= ICON_PICK_RADIUS + icon.circle.unwrap_or(0.0) {
        best = Some(centre);
    }
    for (start, end) in &icon.segments {
        let Some(distance) = distance_to_segment(pointer, *start, *end) else {
            continue;
        };
        if distance <= EDGE_PICK_RADIUS {
            best = Some(best.map_or(distance, |closest: f32| closest.min(distance)));
        }
    }
    best
}

/// The closest light icon under `pointer`, if any.
///
/// An icon is small and easy to miss behind a large panel, so it is tested before the mesh ray.
/// A tie goes to the first icon in tree order, keeping the result deterministic. Authored cameras
/// are solid scene objects now, so the mesh ray picks them like any other body.
pub(crate) fn pick(
    camera: Camera,
    viewport: egui::Rect,
    project: &Project,
    pointer: Pos2,
    previewed: &[(Id, Placement)],
    flags: &ViewFlags,
) -> Option<Id> {
    let mut best: Option<(f32, Id)> = None;
    for icon in icons(camera, viewport, project, previewed, flags) {
        let Some(distance) = hit_distance(&icon, pointer) else {
            continue;
        };
        if best.is_none_or(|(closest, _)| distance < closest) {
            best = Some((distance, icon.id));
        }
    }
    best.map(|(_, id)| id)
}

/// The rectangle in `viewport` that an authored camera renders into: the largest rectangle that
/// matches the camera's resolution aspect, centred in the view. What falls outside it is outside
/// the film, like Blender's camera frame in camera view. The projection shapes what the camera
/// sees inside the frame; the aspect shapes the frame itself.
pub(crate) fn camera_render_frame(viewport: egui::Rect, size: CameraSize) -> Option<egui::Rect> {
    let render_aspect = size.width() as f32 / size.height() as f32;
    if !render_aspect.is_finite() || render_aspect <= 0.0 {
        return None;
    }
    let view_aspect = viewport.width() / viewport.height();
    if view_aspect >= render_aspect {
        // The view is wider than the film: letterbox, full height.
        let height = viewport.height();
        let width = height * render_aspect;
        let left = viewport.center().x - width * 0.5;
        Some(egui::Rect::from_min_max(egui::pos2(left, viewport.top()), egui::pos2(left + width, viewport.bottom())))
    } else {
        // The view is taller than the film: pillarbox, full width.
        let width = viewport.width();
        let height = width / render_aspect;
        let top = viewport.center().y - height * 0.5;
        Some(egui::Rect::from_min_max(egui::pos2(viewport.left(), top), egui::pos2(viewport.right(), top + height)))
    }
}

/// Paints one rectangle as dashes, one dash run per side.
fn paint_dashed_rect(painter: &egui::Painter, rect: egui::Rect, stroke: Stroke) {
    let min = rect.min;
    let max = rect.max;
    let top_right = egui::pos2(max.x, min.y);
    let bottom_left = egui::pos2(min.x, max.y);
    for (start, end) in [(min, top_right), (top_right, max), (max, bottom_left), (bottom_left, min)] {
        for (dash_start, dash_end) in dashed(start, end) {
            painter.line_segment([dash_start, dash_end], stroke);
        }
    }
}

/// One view the scene gizmos paint into: its rectangle, its camera and, when the view looks
/// through an authored camera, that camera's id so its render field can be framed.
pub(crate) struct GizmoView {
    /// The viewport rectangle, in viewport points.
    pub(crate) viewport: egui::Rect,
    /// The camera the view draws with.
    pub(crate) camera: Camera,
    /// The authored camera this view looks through, if any.
    pub(crate) look_through: Option<Id>,
}

/// Paints every light icon over the viewport image.
///
/// When the view looks through an authored camera, it also draws that camera's render field as a
/// dashed frame (passepartout) marking the exact region the camera renders for its resolution,
/// aspect and projection; the frame follows the camera live.
pub(crate) fn paint(
    ui: &Ui,
    project: &Project,
    selection: &[Id],
    previewed: &[(Id, Placement)],
    flags: &ViewFlags,
    view: GizmoView,
) {
    let painter = ui.painter().with_clip_rect(view.viewport);
    // The passepartout: the camera's own film frame, dashed, centred in the view. A view that is
    // not looking through an authored camera draws none.
    if let Some(id) = view.look_through
        && let Some(camera_node) = project.camera(id)
        && let Some(frame) = camera_render_frame(view.viewport, camera_node.size())
    {
        paint_dashed_rect(&painter, frame, Stroke::new(1.0, theme::line(ui)));
    }
    for icon in icons(view.camera, view.viewport, project, previewed, flags) {
        let selected = selection.contains(&icon.id);
        let color = LIGHT_COLOR;
        let outline = if selected { SELECTED_COLOR } else { OUTLINE_COLOR };
        let width = if selected { 2.0 } else { 1.0 };
        if let Some(radius) = icon.circle {
            painter.circle_filled(icon.position, radius, color);
            painter.circle_stroke(icon.position, radius, Stroke::new(width, outline));
        }
        for (start, end) in &icon.segments {
            let line = if selected { SELECTED_COLOR } else { color };
            painter.line_segment([*start, *end], Stroke::new(width, line));
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use eframe::egui;
    use egui::{Pos2, Rect, Vec2};
    use geom::{DQuat, DVec3};
    use model::{CameraProjection, LightSpec, Placement};
    use testkit::sample_project;

    use super::*;

    fn viewport() -> Rect {
        Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))
    }

    /// A view from `+Z` looking at the origin, so screen right is world `+X`.
    fn camera() -> Camera {
        Camera::new(DVec3::ZERO, 1000.0).expect("camera").looked_from(
            DVec3::new(0.0, 0.0, 1000.0),
            DVec3::X,
            DVec3::Y,
            -DVec3::Z,
        )
    }

    fn scene_project() -> (Project, Id) {
        let mut project = sample_project();
        let root = project.root().id();
        project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("camera");
        let away = Placement::new(DVec3::new(200.0, 0.0, 0.0), DQuat::IDENTITY).expect("placement");
        let light = project.add_light(root, "Key", away, LightSpec::sun([1.0; 3], 1.0)).expect("light");
        (project, light)
    }

    #[test]
    fn a_light_projects_to_an_icon_and_picks_by_screen_distance() {
        let (project, light_id) = scene_project();
        let icons = icons(camera(), viewport(), &project, &[], &ViewFlags::default());
        assert_eq!(icons.len(), 1);
        assert_eq!(icons[0].id, light_id);
        assert!(icons[0].circle.is_some(), "a light shows a circle");

        // A click on the icon hits the exact node, not its parent container.
        assert_eq!(pick(camera(), viewport(), &project, icons[0].position, &[], &ViewFlags::default()), Some(light_id));
        assert_eq!(pick(camera(), viewport(), &project, Pos2::new(5.0, 5.0), &[], &ViewFlags::default()), None);
    }

    #[test]
    fn a_hidden_light_draws_no_glyph_and_takes_no_click() {
        let mut project = sample_project();
        let root = project.root().id();
        let light_id =
            project.add_light(root, "Key", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.0)).expect("light");
        let shown = icons(camera(), viewport(), &project, &[], &ViewFlags::default());
        let icon = shown.iter().find(|icon| icon.id == light_id).expect("the light draws");
        let position = icon.position;

        let mut flags = ViewFlags::default();
        flags.set_hidden(light_id, true);
        assert!(icons(camera(), viewport(), &project, &[], &flags).is_empty(), "a hidden light draws nothing");
        assert_eq!(
            pick(camera(), viewport(), &project, position, &[], &flags),
            None,
            "and the glyph a hidden node left behind takes no click"
        );
    }

    #[test]
    fn a_previewed_placement_moves_the_icon_before_the_command_lands() {
        let (project, light_id) = scene_project();
        let world = project.world_placement(light_id).expect("light world");
        let before = icons(camera(), viewport(), &project, &[], &ViewFlags::default())
            .into_iter()
            .find(|icon| icon.id == light_id)
            .expect("light icon")
            .position;

        let delta = DVec3::new(150.0, 0.0, 0.0);
        let moved = Placement::new(world.translation() + delta, world.rotation()).expect("placement");
        let after = icons(camera(), viewport(), &project, &[(light_id, moved)], &ViewFlags::default())
            .into_iter()
            .find(|icon| icon.id == light_id)
            .expect("light icon")
            .position;

        let expected = screen_point(camera(), viewport(), world.translation() + delta).expect("moved origin in front");
        assert!((after - expected).length() < 1.0e-3, "the icon follows the previewed world placement");
        assert!((after - before).length() > 10.0, "the preview moved the icon on screen");
    }

    #[test]
    fn a_sun_icon_shows_where_it_shines_and_a_point_light_has_no_direction() {
        let mut project = sample_project();
        let root = project.root().id();
        let turn = DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
        let placement = Placement::new(DVec3::ZERO, turn).expect("placement");
        let sun = project.add_light(root, "Sun", placement, LightSpec::sun([1.0; 3], 1.0)).expect("sun");
        let point =
            project.add_light(root, "Fill", Placement::IDENTITY, LightSpec::point([1.0; 3], 1.0)).expect("point light");
        let window = project
            .add_light(root, "Window", placement, LightSpec::area([1.0; 3], 1.0, model::LightSize::DEFAULT))
            .expect("window");

        let icons = icons(camera(), viewport(), &project, &[], &ViewFlags::default());
        let sun_icon = icons.iter().find(|icon| icon.id == sun).expect("sun icon");
        let point_icon = icons.iter().find(|icon| icon.id == point).expect("point icon");
        let window_icon = icons.iter().find(|icon| icon.id == window).expect("window icon");
        let tip = sun_icon.tip.expect("a sun has a direction arrow");
        assert!(tip.x < sun_icon.position.x - 20.0, "turning the sun about Y points its rays to screen left");
        assert!(point_icon.tip.is_none(), "a point light radiates in every direction");
        // A window emits from one side too, so it wears the same arrow: its rotation has to be read
        // while the hand is still on the ring (U162).
        let window_tip = window_icon.tip.expect("a window has a direction arrow");
        assert!(window_tip.x < window_icon.position.x - 20.0, "the window's normal turns with it");
    }

    #[test]
    fn a_light_behind_the_viewport_camera_has_no_icon() {
        let (mut project, light_id) = scene_project();
        let behind = camera().eye() - camera().forward() * 100.0;
        project
            .set_node_placement(light_id, Placement::new(behind, DQuat::IDENTITY).expect("placement"))
            .expect("move the light");
        let icons = icons(camera(), viewport(), &project, &[], &ViewFlags::default());
        assert!(icons.iter().all(|icon| icon.id != light_id));
    }

    #[test]
    fn the_render_frame_marks_the_camera_film_in_the_view() {
        // A 4:3 view showing a 16:9 camera is pillarboxed: full width, centred height.
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let hd = CameraSize::new(1920, 1080).expect("high definition");
        let frame = camera_render_frame(viewport, hd).expect("a frame");
        assert!((frame.min - Pos2::new(0.0, 75.0)).length() < 1.0e-6);
        assert!((frame.max - Pos2::new(800.0, 525.0)).length() < 1.0e-6);

        // A view as wide as the film fills the view.
        let wide = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let full = camera_render_frame(wide, hd).expect("a frame");
        assert!((full.min - Pos2::ZERO).length() < 1.0e-6);
        assert!((full.max - Pos2::new(1920.0, 1080.0)).length() < 1.0e-6);

        // A tall film in a wide view is letterboxed: full height, centred width.
        let portrait = CameraSize::new(1080, 1920).expect("portrait");
        let letterboxed = camera_render_frame(viewport, portrait).expect("a frame");
        assert!((letterboxed.min - Pos2::new(231.25, 0.0)).length() < 1.0e-6);
        assert!((letterboxed.max - Pos2::new(568.75, 600.0)).length() < 1.0e-6);
    }
}
