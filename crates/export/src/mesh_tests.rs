//! The mesh writer's gate: conversions, determinism, round-trips through the importer and refusals.

#![allow(clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use geom::{DMat4, DQuat, DVec3, MeshData};
use units::Length;

use crate::ExportError;
use crate::mesh::{MeshFormat, MeshMaterial, MeshPart, MeshScene};

fn triangle_mesh() -> MeshData {
    MeshData {
        positions: vec![[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [0.0, 50.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        indices: vec![0, 1, 2],
    }
}

fn flat_triangle_mesh() -> MeshData {
    MeshData { positions: triangle_mesh().positions, normals: Vec::new(), indices: vec![0, 1, 2] }
}

fn scene_with(mesh: MeshData, transform: DMat4) -> MeshScene {
    MeshScene::from_parts(vec![MeshPart::new(
        "Board",
        Arc::new(mesh),
        transform,
        Some(MeshMaterial { color: [0.8, 0.5, 0.2, 1.0], roughness: 0.6, metallic: 0.1 }),
    )])
}

fn scratch(name: &str) -> PathBuf {
    testkit::scratch_dir(name)
}

fn glb_json(bytes: &[u8]) -> serde_json::Value {
    let length = u32::from_le_bytes(bytes.get(12..16).expect("json length").try_into().expect("four bytes")) as usize;
    serde_json::from_slice(bytes.get(20..20 + length).expect("json chunk")).expect("valid json")
}

fn imported_points(imported: &import::Imported) -> Vec<[f64; 3]> {
    let mut points = Vec::new();
    for mesh in imported.meshes() {
        for point in mesh.mesh().positions() {
            points.push(point.map(|value: Length| value.micrometres() as f64 / 1_000.0));
        }
    }
    points
}

fn bounds(points: &[[f64; 3]]) -> ([f64; 3], [f64; 3]) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for point in points {
        for axis in 0..3 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    (min, max)
}

#[test]
fn glb_round_trips_through_the_import_reader_with_units_axes_and_names() {
    // A 90 degree turn about Z and a translation: the node matrix must carry both through the
    // Z-up -> Y-up conversion so the imported world bounds match the source in millimetres.
    let rotation = DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
    let transform = DMat4::from_rotation_translation(rotation, DVec3::new(10.0, 20.0, 30.0));
    let scene = scene_with(triangle_mesh(), transform);
    let bytes = scene.to_glb_bytes().expect("glb bytes");

    let json = glb_json(&bytes);
    assert_eq!(json["asset"]["version"], "2.0");
    assert_eq!(json["nodes"][0]["name"], "Board");
    assert!(json["nodes"][0]["matrix"].is_array());
    assert_eq!(json["meshes"][0]["primitives"][0]["attributes"]["NORMAL"], 1);
    let red = json["materials"][0]["pbrMetallicRoughness"]["baseColorFactor"][0].as_f64().expect("base colour");
    assert!((red - 0.8).abs() < 1.0e-6, "base colour {red}");
    assert!(json.get("images").is_none(), "no embedded textures");
    assert!(json.get("textures").is_none(), "no texture references");

    let imported = import::read(&bytes).expect("import reads our glb");
    assert_eq!(imported.len(), 1);
    assert_eq!(imported.meshes()[0].name(), Some("Board"));
    assert_eq!(imported.meshes()[0].mesh().faces().len(), 1, "one triangle");
    let points = imported_points(&imported);
    let (min, max) = bounds(&points);
    // Local (100,0) turns to (0,100) and (0,50) turns to (-50,0); translated by (10,20,30).
    assert!((min[0] - -40.0).abs() < 1.0e-3, "min x {min:?}");
    assert!((max[0] - 10.0).abs() < 1.0e-3, "max x {max:?}");
    assert!((min[1] - 20.0).abs() < 1.0e-3, "min y {min:?}");
    assert!((max[1] - 120.0).abs() < 1.0e-3, "max y {max:?}");
    assert!((min[2] - 30.0).abs() < 1.0e-3, "min z {min:?}");
    assert!((max[2] - 30.0).abs() < 1.0e-3, "max z {max:?}");
}

#[test]
fn glb_emits_normals_even_when_the_source_mesh_has_none() {
    let scene = scene_with(flat_triangle_mesh(), DMat4::IDENTITY);
    let bytes = scene.to_glb_bytes().expect("glb bytes");
    let json = glb_json(&bytes);
    assert_eq!(json["accessors"][1]["type"], "VEC3", "normal accessor is present");
    assert_eq!(json["accessors"][1]["count"], 3);
}

#[test]
fn stl_is_binary_millimetres_z_up_and_bakes_the_world_transform() {
    let rotation = DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
    let transform = DMat4::from_rotation_translation(rotation, DVec3::new(10.0, 20.0, 30.0));
    let scene = scene_with(triangle_mesh(), transform);
    let bytes = scene.to_stl_bytes().expect("stl bytes");
    assert_eq!(bytes.len(), 80 + 4 + 50);
    let count = u32::from_le_bytes(bytes[80..84].try_into().expect("count"));
    assert_eq!(count, 1);

    let imported = import::read(&bytes).expect("import reads our stl");
    assert_eq!(imported.len(), 1);
    assert_eq!(imported.meshes()[0].mesh().faces().len(), 1);
    let points = imported_points(&imported);
    let (min, max) = bounds(&points);
    assert!((min[0] - -40.0).abs() < 1.0e-3, "min x {min:?}");
    assert!((max[0] - 10.0).abs() < 1.0e-3, "max x {max:?}");
    assert!((min[1] - 20.0).abs() < 1.0e-3, "min y {min:?}");
    assert!((max[1] - 120.0).abs() < 1.0e-3, "max y {max:?}");
    assert!((min[2] - 30.0).abs() < 1.0e-3, "min z {min:?}");
    assert!((max[2] - 30.0).abs() < 1.0e-3, "max z {max:?}");
}

#[test]
fn both_formats_are_byte_identical_for_the_same_scene() {
    let transform = DMat4::from_rotation_translation(DQuat::from_rotation_x(0.4), DVec3::new(1.0, 2.0, 3.0));
    let first = scene_with(triangle_mesh(), transform);
    let second = scene_with(triangle_mesh(), transform);
    assert_eq!(first.to_glb_bytes().expect("first glb"), second.to_glb_bytes().expect("second glb"));
    assert_eq!(first.to_stl_bytes().expect("first stl"), second.to_stl_bytes().expect("second stl"));
}

#[test]
fn writing_refuses_an_existing_file_without_overwrite_and_replaces_with_it() {
    let directory = scratch("mesh-overwrite");
    let path = directory.join("board.glb");
    let scene = scene_with(triangle_mesh(), DMat4::IDENTITY);
    let first = scene.write_glb(&path, false).expect("first write succeeds");
    let original = std::fs::read(&path).expect("written file");
    assert_eq!(original.len(), first.bytes);
    assert_eq!(first.format, MeshFormat::Glb);
    assert_eq!(first.parts, 1);
    assert_eq!(first.triangles, 1);

    let refusal = scene.write_glb(&path, false).expect_err("existing file is refused");
    assert!(matches!(refusal, ExportError::FileExists { path: ref_path } if ref_path == path));
    assert_eq!(std::fs::read(&path).expect("file unchanged"), original);

    let changed = MeshScene::from_parts(vec![MeshPart::new(
        "Board",
        Arc::new(triangle_mesh()),
        DMat4::from_translation(DVec3::new(5.0, 0.0, 0.0)),
        None,
    )]);
    changed.write_glb(&path, true).expect("overwrite succeeds");
    assert_ne!(std::fs::read(&path).expect("replaced file"), original);
    let temporary: Vec<_> = std::fs::read_dir(&directory)
        .expect("directory reads")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(temporary.is_empty(), "no temporary file is left behind: {temporary:?}");
}

#[test]
fn missing_and_invalid_geometry_is_refused_with_a_readable_value() {
    let directory = scratch("mesh-refusal");
    let path = directory.join("none.glb");
    let empty = MeshScene::new();
    assert!(matches!(empty.write_glb(&path, false), Err(ExportError::NoGeometry)));
    assert!(!path.exists(), "a refused export writes nothing");

    let bad_index = MeshData { positions: triangle_mesh().positions, normals: Vec::new(), indices: vec![0, 1, 9] };
    let refusal = scene_with(bad_index, DMat4::IDENTITY).to_glb_bytes().expect_err("bad index");
    assert!(matches!(refusal, ExportError::InvalidMesh { reason, .. } if reason.contains("outside")));

    let non_finite = MeshData {
        positions: vec![[f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: Vec::new(),
        indices: vec![0, 1, 2],
    };
    let refusal = scene_with(non_finite, DMat4::IDENTITY).to_stl_bytes().expect_err("nan vertex");
    assert!(matches!(refusal, ExportError::InvalidMesh { reason, .. } if reason.contains("finite")));

    let mismatched_normals =
        MeshData { positions: triangle_mesh().positions, normals: vec![[0.0, 0.0, 1.0]], indices: vec![0, 1, 2] };
    let refusal = scene_with(mismatched_normals, DMat4::IDENTITY).to_glb_bytes().expect_err("normal count mismatch");
    assert!(matches!(refusal, ExportError::InvalidMesh { reason, .. } if reason.contains("normal buffer")));

    let degenerate = MeshData {
        positions: vec![[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
        normals: Vec::new(),
        indices: vec![0, 1, 2],
    };
    let refusal = scene_with(degenerate, DMat4::IDENTITY).to_glb_bytes().expect_err("no area");
    assert!(matches!(refusal, ExportError::NoGeometry));
}

#[test]
fn format_is_inferred_from_the_extension_case_insensitively() {
    assert_eq!(MeshFormat::from_path(Path::new("a.glb")), Some(MeshFormat::Glb));
    assert_eq!(MeshFormat::from_path(Path::new("a.STL")), Some(MeshFormat::Stl));
    assert_eq!(MeshFormat::from_path(Path::new("a.obj")), None);
    assert_eq!(MeshFormat::from_path(Path::new("no-extension")), None);
}
