//! The frame's meshes, flattened into world-space faces for the tracer.
//!
//! The viewport uploads what a frame describes as vertex buffers; the tracer needs a different shape:
//! one flat list of world-space faces, because the BVH knows nothing about drawables, buffers or a
//! document. This module is the one conversion between the two, so the camera, the lights and the
//! triangles of a final image all come from the frame a person was looking at.
//!
//! A [`Face`] is a triangle and the linear colour of the surface it belongs to, because a tracer that
//! lost the colour would trace the right geometry in the wrong material. The colour travels with the
//! triangle through the BVH's reorder, so a leaf's triangles and their colours are one run.
//!
//! The local-to-world transform is applied here, once, in double precision: a placement is a rigid
//! transform in millimetres, and the mesh itself is `f32` because the renderer's buffers are — the
//! widen-and-transform is the boundary where a physical size legitimately becomes a float and back
//! (AGENTS.md §4.3).
//!
//! Refuses: a frame whose triangles pass [`MAX_TRIANGLES`] is an error naming both numbers, because
//! the tracers's buffers and BVH are sized from it and a hostile scene must not be answered with an
//! allocation; a mesh that indexes a vertex it does not have, or whose index list is not a whole
//! number of triangles, is an error naming the index rather than a silently missing face.

use geom::{DVec3, MeshData};
use scene::{Decor, Drawable, FaceShading, SceneFrame, Surface};

use crate::FinalError;
use crate::ray::Triangle;

/// The most triangles one final render accepts.
///
/// A whole kitchen is tens of thousands; a million is a ceiling that still leaves the BVH, the node
/// buffers and the triangle buffer inside a few hundred megabytes, and past it a request is a
/// mistake rather than a big scene.
pub const MAX_TRIANGLES: usize = 1_000_000;

/// One triangle, the linear colour of the surface it came from and what that surface is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    /// The triangle, in world millimetres.
    pub triangle: Triangle,
    /// The linear RGB albedo of the surface, every channel inside `0..=1`.
    pub colour: [f32; 3],
    /// The finish the surface is made of: paint, conductor or pane.
    pub surface: Surface,
    /// The decor's coordinate at each of the three corners, in the drawable's own frame.
    ///
    /// Projected once, here, from the corner's local position — the frame the grain is defined in —
    /// so the shader only samples and two consumers cannot disagree about where a picture sits.
    pub uv: [[f32; 2]; 3],
    /// Which picture of [`Soup::decors`] the face is faced with, or `None` for its plain colour.
    pub decor: Option<u32>,
    /// Which normal map of [`Soup::decors`] the face wears, or `None`.
    pub normal_map: Option<u32>,
    /// Which emission mask of [`Soup::decors`] multiplies the face's emission, or `None` (Y18).
    pub emission_mask: Option<u32>,
    /// Which generated emboss map of [`Soup::decors`] clothes the face, or `None` (Y19).
    pub emboss: Option<u32>,
    /// The emboss map's coordinate at each of the three corners, in the map's own tiles.
    pub emboss_uv: [[f32; 2]; 3],
    /// The normal map's own coordinate at each of the three corners (U205).
    pub normal_uv: [[f32; 2]; 3],
    /// How strongly the normal map bends the normal, `0..=2`.
    pub normal_strength: f32,
    /// The shading normal at each of the three corners, in world space, straight from the mesh.
    ///
    /// A smooth primitive carries one normal per vertex and across a curved surface that is what
    /// makes its shading smooth; a flat mesh carries the face's own. Zero means "the mesh had no
    /// normal" and the tracer falls back to the geometric one (U165).
    pub normals: [[f32; 3]; 3],
    /// The unit world-space direction of the surface's grain in the face's tangent plane (Y34).
    ///
    /// It is the tangent anisotropy stretches along: the drawable's decor direction/fibre axis or
    /// normal-map direction, or its local `+X` when it names neither, projected onto the face.
    pub grain_axis: [f32; 3],
    /// True when a primary camera ray of the final render passes straight through this shell face.
    ///
    /// A room shell surface the viewport hides from its outer side keeps its faces for shadows and
    /// secondary bounces; only the tracer's own camera rays decline them (U211). The viewport frame
    /// never carries it: a viewport cut omits the branch from the frame entirely.
    pub hidden_from_camera: bool,
}

impl Face {
    /// A matte face of one colour, which is what a frame that names no finish describes.
    pub fn matte(triangle: Triangle, colour: [f32; 3]) -> Self {
        Self {
            triangle,
            colour,
            surface: Surface::MATTE,
            uv: [[0.0; 2]; 3],
            decor: None,
            normal_map: None,
            emission_mask: None,
            emboss: None,
            emboss_uv: [[0.0; 2]; 3],
            normal_uv: [[0.0; 2]; 3],
            normal_strength: 0.0,
            normals: [[0.0; 3]; 3],
            grain_axis: [1.0, 0.0, 0.0],
            hidden_from_camera: false,
        }
    }
}

/// A frame flattened for the tracer: its faces and the pictures they are faced with.
///
/// The pictures travel beside the faces and are named by index, because a decor is one image however
/// many panels are cut from it: three hundred boards of one oak are three hundred faces and one
/// texel buffer, and a face that copied its picture would copy it a million times over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Soup {
    /// Every face, in frame order.
    pub faces: Vec<Face>,
    /// The decors the faces name, each once, in the order the frame first names them.
    pub decors: Vec<Decor>,
}

impl Soup {
    /// The decor a face's index names.
    pub fn decor(&self, index: u32) -> Option<&Decor> {
        self.decors.get(usize::try_from(index).ok()?)
    }
}

/// The frame's drawables as world-space faces, in frame order, and the pictures they name.
pub fn faces_of(frame: &SceneFrame) -> Result<Soup, FinalError> {
    flatten(frame, MAX_TRIANGLES)
}

/// The same flattening under a caller's ceiling, which is how the cap is tested without a million
/// triangles.
fn flatten(frame: &SceneFrame, max: usize) -> Result<Soup, FinalError> {
    // A source is not geometry: a window's pane is the frame's picture of a rectangle the tracer
    // samples from `Lighting::areas`, and a shadow ray must pass through it instead of stopping on
    // the face that gives the light (L2).
    let bodies = frame.drawables().iter().filter(|drawable| drawable.faces == FaceShading::Lit);
    let mut count = 0usize;
    for drawable in bodies {
        count = count.saturating_add(drawable.mesh.triangle_count());
    }
    if count > max {
        return Err(FinalError::TooManyTriangles { count, max });
    }
    let mut triangles = Vec::with_capacity(count);
    let mut decors: Vec<Decor> = Vec::new();
    for drawable in frame.drawables() {
        if drawable.faces == FaceShading::Source {
            continue;
        }
        let mesh: &MeshData = &drawable.mesh;
        let transform = drawable.world_transform;
        // The index the faces of this drawable name, added once for the whole picture.
        let decor = decor_index(&mut decors, drawable.decor.as_ref());
        let normal_map = normal_index(&mut decors, drawable.normal_map.as_ref());
        let emission_mask = mask_index(&mut decors, drawable.emission_mask.as_ref());
        let emboss = emboss_index(&mut decors, drawable.emboss.as_ref());
        let normal_strength = drawable.normal_map.as_ref().map_or(0.0, scene::NormalMap::strength);
        let remainder = mesh.indices.len() % 3;
        if remainder != 0 {
            return Err(FinalError::MalformedMesh { index: mesh.indices.len() - remainder });
        }
        for corner in (0..mesh.indices.len()).step_by(3) {
            let mut points = [DVec3::ZERO; 3];
            let mut locals = [DVec3::ZERO; 3];
            let mut local_normals = [DVec3::Z; 3];
            let mut uv = [[0.0f32; 2]; 3];
            let mut emboss_uv = [[0.0f32; 2]; 3];
            let mut normal_uv = [[0.0f32; 2]; 3];
            let mut normals = [[0.0f32; 3]; 3];
            for (offset, point) in points.iter_mut().enumerate() {
                let Some(index) = mesh.indices.get(corner.saturating_add(offset)).copied() else {
                    return Err(FinalError::MalformedMesh { index: corner.saturating_add(offset) });
                };
                let Ok(index) = usize::try_from(index) else {
                    return Err(FinalError::MalformedMesh { index: corner.saturating_add(offset) });
                };
                let Some(position) = mesh.positions.get(index) else {
                    return Err(FinalError::MalformedMesh { index });
                };
                // The one place a mesh's `f32` millimetres become the tracer's `f64` ones.
                let local = DVec3::new(f64::from(position[0]), f64::from(position[1]), f64::from(position[2]));
                locals[offset] = local;
                *point = transform.transform_point3(local);
                // A placement is rigid, so the normal turns by its rotation and needs no inverse
                // transpose; a mesh with no normals leaves zero and the shader uses the face's own.
                if let Some(slot) = normals.get_mut(offset)
                    && let Some(normal) = mesh.normals.get(index)
                {
                    local_normals[offset] =
                        DVec3::new(f64::from(normal[0]), f64::from(normal[1]), f64::from(normal[2]));
                    let turned = transform.transform_vector3(local_normals[offset]);
                    *slot = [turned.x as f32, turned.y as f32, turned.z as f32];
                }
            }
            let fallback = (locals[1] - locals[0]).cross(locals[2] - locals[0]).try_normalize().unwrap_or(DVec3::Z);
            let local_grain = drawable.grain_axis(fallback);
            let world_grain = transform.transform_vector3(local_grain);
            let world_normal = transform.transform_vector3(fallback);
            let tangent_grain =
                (world_grain - world_normal * world_grain.dot(world_normal)).try_normalize().unwrap_or(DVec3::X);
            let grain_axis = [tangent_grain.x as f32, tangent_grain.y as f32, tangent_grain.z as f32];
            for (offset, slot) in uv.iter_mut().enumerate() {
                let local_normal = local_normals[offset].try_normalize().unwrap_or(fallback);
                // The coordinate is the panel's own: the same two numbers the viewport bakes into
                // the vertex, projected by the same function (`scene::Decor::uv3`) and from the same
                // pair of picture and placement — the record's numbers, or the node's own (Y15).
                *slot = if decor.is_some() {
                    drawable.uv3(locals[offset], local_normal)
                } else if emission_mask.is_some() {
                    // A mask on a surface with no decor reads the metre tile of its own frame.
                    drawable.mask_uv3(locals[offset], local_normal)
                } else {
                    [0.0, 0.0]
                };
                // The emboss map has its own tile size and its own coordinate (Y19).
                if let Some(emboss) = drawable.emboss.as_ref()
                    && let Some(slot) = emboss_uv.get_mut(offset)
                {
                    *slot = emboss.uv(locals[offset], local_normal);
                }
                // The normal map has its own placement as well (U205).
                if let Some(slot) = normal_uv.get_mut(offset)
                    && drawable.normal_map.is_some()
                {
                    *slot = drawable.normal_uv3(locals[offset], local_normal);
                }
            }
            triangles.push(Face {
                triangle: Triangle::new(points[0], points[1], points[2]),
                colour: albedo(drawable),
                surface: drawable.surface,
                uv,
                decor,
                normal_map,
                emission_mask,
                emboss,
                emboss_uv,
                normal_uv,
                normal_strength,
                normals,
                grain_axis,
                hidden_from_camera: drawable.hidden_from_camera,
            });
        }
    }
    Ok(Soup { faces: triangles, decors })
}

/// The index of `decor`'s picture in `decors`, adding it the first time the frame names it.
///
/// The id is the decor's own, so two drawables of one board share one entry however many revisions
/// rebuilt them. A drawable with no decor answers `None`, which the shader reads as "the colour
/// alone".
fn decor_index(decors: &mut Vec<Decor>, decor: Option<&Decor>) -> Option<u32> {
    let decor = decor?;
    if let Some(found) = decors.iter().position(|known| known.id() == decor.id()) {
        return u32::try_from(found).ok();
    }
    decors.push(decor.clone());
    u32::try_from(decors.len().saturating_sub(1)).ok()
}

/// The index of a normal map's picture in `decors`, adding it the first time a face names it.
///
/// The shader's picture table serves both kinds of image; a normal map only needs its texels and
/// dimensions, so the synthetic decor's tile size is never read as a decor.
fn normal_index(decors: &mut Vec<Decor>, normal: Option<&scene::NormalMap>) -> Option<u32> {
    let normal = normal?;
    if let Some(found) = decors.iter().position(|known| known.id() == normal.id()) {
        return u32::try_from(found).ok();
    }
    let millimetres = units::Length::from_micrometres(1_000_000);
    let decor =
        Decor::new(normal.id(), std::sync::Arc::new(normal.image().clone()), millimetres, scene::Turns::ALONG).ok()?;
    decors.push(decor);
    u32::try_from(decors.len().saturating_sub(1)).ok()
}

/// The index of an emission mask's picture in `decors`, adding it the first time a face names it.
fn mask_index(decors: &mut Vec<Decor>, mask: Option<&scene::EmissionMask>) -> Option<u32> {
    let mask = mask?;
    if let Some(found) = decors.iter().position(|known| known.id() == mask.id()) {
        return u32::try_from(found).ok();
    }
    let millimetres = units::Length::from_micrometres(1_000_000);
    let decor = Decor::new(mask.id(), std::sync::Arc::clone(mask.image()), millimetres, scene::Turns::ALONG).ok()?;
    decors.push(decor);
    u32::try_from(decors.len().saturating_sub(1)).ok()
}

/// The index of a generated emboss map in `decors`, adding it the first time a face names it.
///
/// The shader's picture table serves every image the tracer reads; an emboss map only needs its
/// texels and dimensions, so its synthetic decor's tile size is never read as a decor.
fn emboss_index(decors: &mut Vec<Decor>, emboss: Option<&scene::EmbossMap>) -> Option<u32> {
    let emboss = emboss?;
    if let Some(found) = decors.iter().position(|known| known.id() == emboss.id()) {
        return u32::try_from(found).ok();
    }
    let millimetres = units::Length::from_micrometres(1_000_000);
    let decor =
        Decor::new(emboss.id(), std::sync::Arc::clone(emboss.image()), millimetres, scene::Turns::ALONG).ok()?;
    decors.push(decor);
    u32::try_from(decors.len().saturating_sub(1)).ok()
}

/// The linear albedo a drawable's triangles are traced with.
///
/// A drawable's colour is `f32` data a test or a scene builder wrote, so a channel that is not finite
/// or outside `0..=1` is clamped rather than carried into the image: a negative albedo would emit
/// light and a NaN one would poison every sample it touches. Opacity is not read: a final render is
/// opaque until the material task gives it a transparent surface (`plan/BACKLOG.md`, Y3).
fn albedo(drawable: &Drawable) -> [f32; 3] {
    let mut colour = [0.0f32; 3];
    for (channel, value) in colour.iter_mut().zip(drawable.color) {
        *channel = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
    }
    colour
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::sync::Arc;

    use geom::DMat4;
    use scene::Drawable;

    use super::*;

    /// One quad on the XY plane, `side` millimetres square, two triangles.
    fn quad(side: f32) -> Arc<MeshData> {
        Arc::new(MeshData {
            positions: vec![[0.0, 0.0, 0.0], [side, 0.0, 0.0], [side, side, 0.0], [0.0, side, 0.0]],
            normals: Vec::new(),
            indices: vec![0, 1, 2, 0, 2, 3],
        })
    }

    fn id(value: u64) -> model::Id {
        model::Id::new(value).expect("a non-zero id")
    }

    use id as id_of;

    fn frame(meshes: &[(Arc<MeshData>, DMat4)]) -> SceneFrame {
        let mut frame = SceneFrame::default();
        for (index, (mesh, transform)) in meshes.iter().enumerate() {
            let id = id(index as u64 + 1);
            frame.push(Drawable::new(id, Arc::clone(mesh), *transform, [0.5, 0.5, 0.5, 1.0]));
        }
        frame
    }

    #[test]
    fn a_mesh_becomes_world_faces_through_its_placement() {
        let mesh = quad(200.0);
        let placed = DMat4::from_translation(DVec3::new(1000.0, 500.0, 250.0));
        let faces = faces_of(&frame(&[(Arc::clone(&mesh), placed)])).expect("the frame flattens").faces;
        assert_eq!(faces.len(), 2);
        assert_eq!(faces[0].triangle.v0, DVec3::new(1000.0, 500.0, 250.0), "the local origin moved with the placement");
        assert_eq!(faces[0].triangle.v1, DVec3::new(1200.0, 500.0, 250.0));
        assert_eq!(faces[1].triangle.v2, DVec3::new(1000.0, 700.0, 250.0));
        assert_eq!(faces[0].colour, [0.5, 0.5, 0.5], "the surface's colour travels with its triangle");
        // The mesh itself is untouched: the placement is applied to the output, never stored back.
        assert_eq!(mesh.positions[1], [200.0, 0.0, 0.0]);
    }

    #[test]
    fn a_hidden_from_camera_drawable_keeps_its_faces_and_carries_the_flag() {
        // U211: the shell keeps its triangles in the soup, for shadows and secondary bounces, and
        // each face says the camera declines it.
        let mesh = quad(100.0);
        let mut frame = SceneFrame::default();
        frame.push(Drawable::new(id(1), Arc::clone(&mesh), DMat4::IDENTITY, [1.0; 4]));
        frame.push(Drawable::new(id(2), Arc::clone(&mesh), DMat4::IDENTITY, [1.0; 4]).with_hidden_from_camera());
        let soup = faces_of(&frame).expect("the frame flattens");
        assert_eq!(soup.faces.len(), 4, "the hidden shell keeps its two triangles");
        assert!(!soup.faces[0].hidden_from_camera, "an ordinary face is shaded by the camera");
        assert!(!soup.faces[1].hidden_from_camera);
        assert!(soup.faces[2].hidden_from_camera, "the shell's faces are marked");
        assert!(soup.faces[3].hidden_from_camera);
    }

    #[test]
    fn a_hostile_colour_is_clamped_and_never_reaches_the_image() {
        let mesh = quad(10.0);
        let mut frame = SceneFrame::default();
        frame.push(Drawable::new(id(1), Arc::clone(&mesh), DMat4::IDENTITY, [f32::NAN, -2.0, 1.5, 1.0]));
        let faces = faces_of(&frame).expect("a hostile colour is not a broken mesh").faces;
        assert_eq!(
            faces[0].colour,
            [0.0, 0.0, 1.0],
            "a NaN channel is black, a negative one zero and a bright one white"
        );
    }

    #[test]
    fn every_drawable_keeps_its_own_placement_and_an_empty_frame_holds_nothing() {
        let mesh = quad(100.0);
        let first = DMat4::from_translation(DVec3::new(0.0, 0.0, 0.0));
        let second = DMat4::from_translation(DVec3::new(0.0, 0.0, 900.0));
        let faces = faces_of(&frame(&[(Arc::clone(&mesh), first), (Arc::clone(&mesh), second)]))
            .expect("the frame flattens")
            .faces;
        assert_eq!(faces.len(), 4);
        assert!((faces[0].triangle.v0.z - 0.0).abs() < 1e-9);
        assert!((faces[2].triangle.v0.z - 900.0).abs() < 1e-9, "the second drawable keeps its height");
        assert!(faces_of(&SceneFrame::default()).expect("an empty frame").faces.is_empty());
    }

    #[test]
    fn a_picture_travels_with_its_faces_and_is_named_once_however_many_boards_use_it() {
        // The board's own frame is where the decor is projected, so a placed drawable keeps the
        // coordinates of the board and not of the room it stands in.
        let texels = vec![[255, 0, 0, 255], [0, 0, 255, 255]];
        let image = std::sync::Arc::new(scene::DecorImage::new(2, 1, texels).expect("two texels"));
        let id = scene::DecorId::new(5).expect("five");
        let covers = units::Length::from_millimetres(600).expect("600 mm");
        let decor = scene::Decor::new(id, image, covers, scene::Turns::ALONG).expect("a decor");
        let mesh = quad(600.0);
        let mut frame = SceneFrame::default();
        for (index, translation) in [(1u64, 0.0), (2, 500.0), (3, 1000.0)] {
            let drawable = Drawable::new(
                id_of(index),
                Arc::clone(&mesh),
                DMat4::from_translation(DVec3::new(0.0, 0.0, translation)),
                [1.0; 4],
            );
            // Two of the three boards are cut from one picture; the third is plain paint.
            frame.push(if index == 3 { drawable } else { drawable.with_decor(decor.clone()) });
        }
        let soup = faces_of(&frame).expect("the frame flattens");
        assert_eq!(soup.decors.len(), 1, "one picture, however many boards are cut from it");
        assert_eq!(soup.faces.len(), 6, "three quads are six triangles");
        for (index, face) in soup.faces.iter().enumerate() {
            if index < 4 {
                assert_eq!(face.decor, Some(0), "a decorated face names the picture");
                assert!((face.uv[1][0] - 1.0).abs() < 1.0e-6, "600 mm of board is one picture across: {:?}", face.uv);
                // The picture is two texels wide and one high, so its texels are square only when it
                // covers 300 mm down: 600 mm of board is two pictures.
                assert!((face.uv[2][1] - 2.0).abs() < 1.0e-6, "and two of them down: {:?}", face.uv);
            } else {
                assert_eq!(face.decor, None, "a plain board names no picture");
                assert_eq!(face.uv, [[0.0; 2]; 3], "and carries no coordinate");
            }
        }
    }

    #[test]
    fn the_triangle_cap_is_a_sentence_naming_both_numbers() {
        let frame = frame(&[(quad(100.0), DMat4::IDENTITY)]);
        let error = flatten(&frame, 1).expect_err("two triangles do not fit under a cap of one");
        assert!(matches!(error, FinalError::TooManyTriangles { count: 2, max: 1 }), "{error}");
        assert!(error.to_string().contains('2') && error.to_string().contains('1'), "{error}");
    }

    #[test]
    fn a_mesh_that_names_a_vertex_it_does_not_have_is_a_sentence() {
        let broken = Arc::new(MeshData {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            normals: Vec::new(),
            indices: vec![0, 1, 99],
        });
        let error = faces_of(&frame(&[(broken, DMat4::IDENTITY)])).expect_err("index 99 is past the mesh");
        assert!(matches!(error, FinalError::MalformedMesh { index: 99 }), "{error}");
        assert!(error.to_string().contains("99"), "{error}");

        let partial = Arc::new(MeshData {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]],
            normals: Vec::new(),
            indices: vec![0, 1, 2, 0, 1],
        });
        let error = faces_of(&frame(&[(partial, DMat4::IDENTITY)])).expect_err("half a triangle is refused");
        assert!(matches!(error, FinalError::MalformedMesh { index: 3 }), "{error}");
    }

    #[test]
    fn a_light_s_pane_is_a_source_the_tracer_never_traces() {
        // A window's face is drawn by the viewport and sampled from `Lighting::areas`: it is not a
        // body, so a shadow ray must pass through it and the BVH must not hold it (L2).
        let mut scene = frame(&[(quad(100.0), DMat4::IDENTITY)]);
        let id = id(2);
        scene.push(Drawable::new(id, quad(50.0), DMat4::IDENTITY, [1.0; 4]).as_source());
        let soup = faces_of(&scene).expect("the bodies flatten");
        assert_eq!(soup.faces.len(), 2, "the body's two triangles and nothing of the pane");
        assert!(soup.faces.iter().all(|face| face.colour == [0.5, 0.5, 0.5]), "no face carries the pane's colour");
        // The cap counts bodies only, so a huge pane cannot refuse a frame that fits.
        assert!(flatten(&scene, 2).is_ok(), "the pane is not counted against the triangle cap");
    }
    #[test]
    fn a_normal_map_without_a_decor_carries_its_own_coordinate() {
        let texels = vec![[128, 128, 255, 255]; 4];
        let image = std::sync::Arc::new(scene::DecorImage::new(2, 2, texels).expect("an image"));
        let map = scene::NormalMap::new(scene::DecorId::new(9).expect("nine"), image, 1.0).with_mapping(
            units::Length::from_millimetres(300).expect("300 mm"),
            units::Length::from_millimetres(300).expect("300 mm"),
            [units::Length::ZERO; 2],
            scene::DecorDirection::AlongLength,
            scene::DecorProjection::Planar,
        );
        let drawable = Drawable::new(id_of(1), quad(300.0), DMat4::IDENTITY, [0.5, 0.5, 0.5, 1.0]).with_normal_map(map);
        let mut frame = SceneFrame::default();
        frame.push(drawable);
        let soup = faces_of(&frame).expect("the frame flattens");
        assert_eq!(soup.faces[0].decor, None, "no decor picture is needed");
        assert_eq!(soup.faces[0].normal_map, Some(0), "the map is named by the face");
        assert!(
            soup.faces.iter().any(|face| face.normal_uv.iter().any(|uv| uv[0].abs() > 0.1 || uv[1].abs() > 0.1)),
            "the normal map's own coordinate is built even with no decor: {:?}",
            soup.faces[0].normal_uv
        );
    }
}
