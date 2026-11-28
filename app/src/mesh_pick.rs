//! Picking for the viewport: sub-object elements of a mesh, and the scene object under the pointer.
//!
//! A mesh object's vertices are projected with the viewport camera and tested in screen space, the
//! same way the gizmo handles are hit-tested. A face is picked by the nearest ray hit against its
//! polygon, so an occluded face never wins over the one in front. A whole scene object is picked by
//! casting the pointer ray into the frame, which tests solids and line chains alike.
//!
//! Picking returns an index of one object, or a document `Id` for the scene, never a mesh pointer
//! or a triangle index; the caller keeps the document immutable and only changes view state.
//!
//! The object's world placement is composed once per pick rather than once per vertex, so a large
//! mesh does not walk the node tree for every index.

use eframe::egui::{Pos2, Rect};
use geom::DVec3;
use model::{Id, Mesh, Placement, Project};
use scene::{Camera, SceneFrame, ray_triangle};
use units::Length;

use crate::gizmo_math::{ray_to, screen_point};

/// Radius around a projected vertex that counts as a hit, in viewport points.
pub(crate) const VERTEX_PICK_RADIUS: f32 = 10.0;

/// The document object under `pointer`: the nearest solid face or the nearest line chain.
///
/// The ray is cast into the frame's camera, so the caller passes the frame it will draw rather than
/// a second camera that could disagree with it. A path has no mass to hit, so the frame widens the
/// test by a few screen points; the pointer still returns a document `Id`, never an index.
pub(crate) fn pick_scene(viewport: Rect, frame: &SceneFrame, pointer: Pos2) -> Option<Id> {
    let ray = ray_to(pointer, viewport, frame.camera);
    frame.pick(ray, f64::from(viewport.height()))
}

/// The shape under `pointer`: a solid face or a line chain, never a product envelope.
///
/// A rubber band starts only where there is no shape to pick, and a piece's envelope is not a
/// shape: the empty part of a product is empty space, so a rectangle can begin there (U103).
pub(crate) fn pick_surface(viewport: Rect, frame: &SceneFrame, pointer: Pos2) -> Option<Id> {
    let ray = ray_to(pointer, viewport, frame.camera);
    frame.pick_surface(ray, f64::from(viewport.height()))
}

/// The mesh of an editable object and its world placement, resolved once for bulk work.
pub(crate) fn vertex_frame(project: &Project, object: Id) -> Option<(Placement, &Mesh)> {
    let mesh = project.object(object)?.geometry().as_mesh()?;
    let placement = project.world_placement(object)?;
    Some((placement, mesh))
}

/// The vertex closest to `pointer` within [`VERTEX_PICK_RADIUS`], if any.
///
/// Vertices behind the camera are skipped by the projection. A tie goes to the lower index, which
/// keeps picking deterministic when two vertices land on the same pixel.
pub(crate) fn pick_vertex(camera: Camera, viewport: Rect, project: &Project, object: Id, pointer: Pos2) -> Option<u32> {
    let (placement, mesh) = vertex_frame(project, object)?;
    let mut best: Option<(f32, u32)> = None;
    for (index, local) in mesh.positions().iter().enumerate() {
        let Ok(vertex) = u32::try_from(index) else {
            continue;
        };
        let Some(screen) = screen_point(camera, viewport, to_world(placement, *local)) else {
            continue;
        };
        let distance = screen.distance(pointer);
        if distance > VERTEX_PICK_RADIUS {
            continue;
        }
        if best.is_none_or(|(closest, _)| distance < closest) {
            best = Some((distance, vertex));
        }
    }
    best.map(|(_, vertex)| vertex)
}

/// The nearest polygon face under `pointer`, if any.
///
/// Each polygon is fan-triangulated for the hit test but the polygon index is returned, so editing
/// keeps quads and larger faces intact. A tie goes to the lower index, which keeps picking
/// deterministic when two coplanar faces share an edge.
pub(crate) fn pick_face(camera: Camera, viewport: Rect, project: &Project, object: Id, pointer: Pos2) -> Option<u32> {
    let (placement, mesh) = vertex_frame(project, object)?;
    let ray = ray_to(pointer, viewport, camera);
    let mut nearest = f64::INFINITY;
    let mut hit = None;
    for (index, face) in mesh.faces().iter().enumerate() {
        let Ok(face_index) = u32::try_from(index) else {
            continue;
        };
        let Some(first) = face.first().copied() else {
            continue;
        };
        let Some(origin) = world_position(placement, mesh, first) else {
            continue;
        };
        let Some(rest) = face.get(1..) else {
            continue;
        };
        for pair in rest.windows(2) {
            let (Some(&left), Some(&right)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            let (Some(left), Some(right)) =
                (world_position(placement, mesh, left), world_position(placement, mesh, right))
            else {
                continue;
            };
            if let Some(distance) = ray_triangle(ray, origin, left, right)
                && distance < nearest
            {
                nearest = distance;
                hit = Some(face_index);
            }
        }
    }
    hit
}

/// One vertex of a mesh in world space.
fn world_position(placement: Placement, mesh: &Mesh, vertex: u32) -> Option<DVec3> {
    let index = usize::try_from(vertex).ok()?;
    let local = *mesh.positions().get(index)?;
    Some(to_world(placement, local))
}

/// Applies the object's world placement to a vertex stored in micrometres.
pub(crate) fn to_world(placement: Placement, local: [Length; 3]) -> DVec3 {
    placement.transform_point(DVec3::new(
        local[0].millimetres_f64(),
        local[1].millimetres_f64(),
        local[2].millimetres_f64(),
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use eframe::egui::Vec2;
    use geom::DQuat;
    use model::{Geometry, Mesh, Placement};
    use testkit::sample_project;

    use super::*;

    fn viewport() -> Rect {
        Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))
    }

    fn camera() -> Camera {
        Camera::new(DVec3::ZERO, 1000.0).expect("camera")
    }

    fn cube_project() -> (Project, Id) {
        let mut project = sample_project();
        let root = project.root().id();
        let mesh = testkit::cube_mesh(Length::from_millimetres(100).expect("length"));
        let id = project.add_object(root, "Cube", Placement::IDENTITY, Geometry::mesh(mesh)).expect("object");
        (project, id)
    }

    fn millimetres(value: f64) -> Length {
        Length::from_micrometres((value * 1_000.0).round() as i64)
    }

    /// The screen position of one vertex, written out so the test does not use picking on itself.
    fn vertex_screen(camera: Camera, viewport: Rect, project: &Project, object: Id, vertex: u32) -> Option<Pos2> {
        let (placement, mesh) = vertex_frame(project, object)?;
        let local = *mesh.positions().get(usize::try_from(vertex).ok()?)?;
        screen_point(camera, viewport, to_world(placement, local))
    }

    #[test]
    fn a_vertex_is_projected_through_the_object_placement() {
        let (mut project, cube) = cube_project();
        let camera = camera();
        let identity = vertex_screen(camera, viewport(), &project, cube, 0).expect("vertex is visible");

        let placement = Placement::new(camera.right() * 250.0, DQuat::IDENTITY).expect("placement");
        project.set_node_placement(cube, placement).expect("move the object");
        let moved = vertex_screen(camera, viewport(), &project, cube, 0).expect("vertex is still visible");

        assert_ne!(moved, identity, "moving the object moves its projected vertices");
        assert!(moved.x > identity.x, "the object moved to the right");
        assert!((moved.y - identity.y).abs() < 1.0, "a sideways move keeps the height");
    }

    #[test]
    fn picking_finds_the_nearest_vertex_within_the_radius() {
        let (project, cube) = cube_project();
        let camera = camera();
        let viewport = viewport();
        let vertex = vertex_screen(camera, viewport, &project, cube, 4).expect("vertex is visible");

        assert_eq!(pick_vertex(camera, viewport, &project, cube, vertex), Some(4));
        let near = vertex + Vec2::new(3.0, -2.0);
        assert_eq!(pick_vertex(camera, viewport, &project, cube, near), Some(4));

        assert_eq!(pick_vertex(camera, viewport, &project, cube, Pos2::new(2.0, 2.0)), None);
    }

    #[test]
    fn an_unknown_object_or_vertex_is_not_picked() {
        let (project, cube) = cube_project();
        let camera = camera();
        let viewport = viewport();
        let pointer = vertex_screen(camera, viewport, &project, cube, 0).expect("vertex");

        assert_eq!(pick_vertex(camera, viewport, &project, Id::new(99).expect("id"), pointer), None);
        assert_eq!(vertex_screen(camera, viewport, &project, cube, 8), None);
    }

    #[test]
    fn a_vertex_behind_the_camera_is_not_picked() {
        let camera = camera();
        let behind = camera.eye() - camera.forward() * 100.0;
        let positions = vec![
            [millimetres(behind.x), millimetres(behind.y), millimetres(behind.z)],
            [Length::ZERO; 3],
            [millimetres(10.0), Length::ZERO, Length::ZERO],
        ];
        let mesh = Mesh::new(positions, vec![vec![0, 1, 2]]).expect("mesh");
        let mut project = sample_project();
        let root = project.root().id();
        let object = project.add_object(root, "Behind", Placement::IDENTITY, Geometry::mesh(mesh)).expect("object");

        assert_eq!(vertex_screen(camera, viewport(), &project, object, 0), None);
        assert_ne!(
            pick_vertex(camera, viewport(), &project, object, viewport().center()),
            Some(0),
            "a vertex behind the camera never wins a pick"
        );
    }

    #[test]
    fn picking_returns_the_polygon_face_under_the_pointer() {
        let (project, cube) = cube_project();
        let camera = camera();
        let viewport = viewport();

        let top = face_screen(camera, viewport, &project, cube, 1).expect("top face is visible");
        assert_eq!(pick_face(camera, viewport, &project, cube, top), Some(1));

        // The bottom face sits behind the top one from this camera, so the nearer polygon wins even
        // though the pointer is over the bottom face's centre.
        let bottom = face_screen(camera, viewport, &project, cube, 0).expect("bottom face projects");
        assert_ne!(
            pick_face(camera, viewport, &project, cube, bottom),
            Some(0),
            "an occluded face never wins over the one in front"
        );

        assert_eq!(pick_face(camera, viewport, &project, cube, Pos2::new(2.0, 2.0)), None);
        assert_eq!(pick_face(camera, viewport, &project, Id::new(99).expect("id"), top), None);
    }

    #[test]
    fn a_face_behind_the_camera_is_not_picked() {
        let camera = camera();
        let behind = camera.eye() - camera.forward() * 200.0;
        let positions = vec![
            [millimetres(behind.x), millimetres(behind.y), millimetres(behind.z)],
            [millimetres(behind.x + 100.0), millimetres(behind.y), millimetres(behind.z)],
            [millimetres(behind.x), millimetres(behind.y + 100.0), millimetres(behind.z)],
        ];
        let mesh = Mesh::new(positions, vec![vec![0, 1, 2]]).expect("mesh");
        let mut project = sample_project();
        let root = project.root().id();
        let object = project.add_object(root, "Behind", Placement::IDENTITY, Geometry::mesh(mesh)).expect("object");

        assert_eq!(pick_face(camera, viewport(), &project, object, viewport().center()), None);
    }

    /// The screen position of one face's centre, without using picking.
    fn face_screen(camera: Camera, viewport: Rect, project: &Project, object: Id, face: u32) -> Option<Pos2> {
        let (placement, mesh) = vertex_frame(project, object)?;
        let polygon = mesh.faces().get(usize::try_from(face).ok()?)?;
        let mut sum = DVec3::ZERO;
        for vertex in polygon {
            sum += world_position(placement, mesh, *vertex)?;
        }
        let count = f64::from(u32::try_from(polygon.len()).ok()?);
        screen_point(camera, viewport, sum / count)
    }

    #[test]
    fn the_scene_pick_returns_a_path_document_id_under_the_pointer() {
        let camera = camera();
        let viewport = viewport();
        let id = Id::new(7).expect("id");
        let mut frame = SceneFrame { camera, ..SceneFrame::default() };
        let points = std::sync::Arc::from(vec![DVec3::new(-50.0, 0.0, 0.0), DVec3::new(50.0, 0.0, 0.0)]);
        frame.push_polyline(scene::Polyline::new(id, points, geom::DMat4::IDENTITY, [1.0; 4]));

        assert_eq!(pick_scene(viewport, &frame, viewport.center()), Some(id));
        assert_eq!(pick_scene(viewport, &frame, Pos2::new(2.0, 2.0)), None, "far from the path");
    }
}
