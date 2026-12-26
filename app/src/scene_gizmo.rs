//! Picking and the render frame for authored scene objects.
//!
//! A light's glyph is depth-tested scene line geometry in the frame (`scene_build::light_wire`), so
//! geometry in front hides it. Its screen projection is still computed here for the projected
//! glyph hit-test: a click on the glyph returns the node id ([ADR 0036]), and the projection follows
//! a previewed placement during a drag. Picking stays in screen space and never touches the document.
//!
//! An authored camera is a solid scene object — a pyramid with a rectangular base and a flat up
//! triangle — drawn depth-tested like any other body; the mesh ray picks it and it has no
//! screen-space glyph.
//!
//! [ADR 0036]: ../docs/decisions/0036-cameras-and-lights-are-scene-objects.md

use eframe::egui;
use egui::{Pos2, Stroke, Ui};
use model::{CameraSize, Id, NodeQuery, Placement, Project, StructuralKind};
use scene::Camera;
use ui::{ViewFlags, theme};

use crate::gizmo_math::{distance_to_segment, screen_point};

/// Radius around an icon centre that counts as a click, in points.
const ICON_PICK_RADIUS: f32 = 10.0;

/// Distance from a glyph line that still counts as a click, in points.
const EDGE_PICK_RADIUS: f32 = 4.0;

/// Radius of a light circle, in points.
const LIGHT_RADIUS: f32 = 5.0;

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

/// Projects a light's depth-tested world glyph into the screen space its pick test reads.
fn light_icon(
    camera: Camera,
    viewport: egui::Rect,
    project: &Project,
    id: Id,
    world: Placement,
    position: Pos2,
) -> Option<SceneIcon> {
    let light = project.light(id)?;
    let transform = geom::DMat4::from_rotation_translation(world.rotation(), world.translation());
    let (chains, tip_local) = crate::scene_build::light_wire(light.kind());
    let mut segments = Vec::with_capacity(chains.len());
    for chain in &chains {
        let mut previous = None;
        for point in chain {
            let world = transform.transform_point3(*point);
            let screen = screen_point(camera, viewport, world);
            if let (Some(start), Some(end)) = (previous, screen) {
                segments.push((start, end));
            }
            previous = screen;
        }
    }
    let tip = tip_local
        .map(|local| transform.transform_point3(local))
        .and_then(|world| screen_point(camera, viewport, world));
    Some(SceneIcon { id, position, tip, circle: Some(LIGHT_RADIUS), segments })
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
    /// The authored camera this view looks through, if any.
    pub(crate) look_through: Option<Id>,
}

/// Paints the view's 2D chrome over the viewport image.
///
/// The light glyphs are depth-tested scene geometry now and paint nothing here. When the view looks
/// through an authored camera, this paints that camera's render field as a dashed frame
/// (passepartout) marking the exact region the camera renders for its resolution, aspect and
/// projection; the frame follows the camera live.
pub(crate) fn paint(ui: &Ui, project: &Project, view: GizmoView) {
    let painter = ui.painter().with_clip_rect(view.viewport);
    // The passepartout: the camera's own film frame, dashed, centred in the view. A view that is
    // not looking through an authored camera draws none.
    if let Some(id) = view.look_through
        && let Some(camera_node) = project.camera(id)
        && let Some(frame) = camera_render_frame(view.viewport, camera_node.size())
    {
        paint_dashed_rect(&painter, frame, Stroke::new(1.0, theme::line(ui)));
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
