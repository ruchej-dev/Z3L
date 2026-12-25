//! `z3l export-mesh`: write evaluated triangle geometry as GLB or binary STL with no window.
//!
//! The saved scene is read once, its geometry is evaluated through the same collector the shell's
//! File menu uses, and the writer refuses invalid or empty geometry and an existing output file
//! unless the caller asks to replace it. The scene file itself is never written.

use export::{ExportError, MeshFormat};
use project::SceneFile;

use super::{CliError, ExportMeshArgs};

/// Exports the scene or the named selection and returns the lines to print.
pub fn perform(args: &ExportMeshArgs) -> Result<Vec<String>, CliError> {
    let scene = SceneFile::read(&args.scene).map_err(CliError::Scene)?;
    let overrides = super::material::scene_overrides(&scene, &args.scene)?;
    let mut session = super::recipe::session_of(scene.into_document())?;
    if let Some(overrides) = overrides.as_ref().filter(|library| !library.is_empty()) {
        let merged = super::material::catalog_with_scene(session.materials_shared(), Some(overrides));
        session = session.with_materials(merged);
    }
    let project = session.project();
    if let Some(selection) = &args.selection {
        for id in selection {
            if !project.contains_node(*id) {
                return Err(CliError::Mesh(format!("`--selection` names node {id}, which is not in this scene")));
            }
        }
    }
    let mesh =
        crate::scene_build::export_mesh_of_session(&session, args.selection.as_deref()).map_err(CliError::Mesh)?;
    if mesh.is_empty() {
        return Err(CliError::Mesh(match args.selection {
            Some(_) => "the selected nodes have no triangle geometry to export".to_owned(),
            None => "the scene has no triangle geometry to export".to_owned(),
        }));
    }
    let summary = mesh.write(&args.out, args.format, args.overwrite).map_err(|error| match error {
        ExportError::FileExists { path } => {
            CliError::Mesh(format!("{} already exists; pass `--force` to overwrite it", path.display()))
        }
        other => CliError::Mesh(other.to_string()),
    })?;
    Ok(vec![format!(
        "wrote {}: {} part(s), {} vertices, {} triangles, {} bytes ({})",
        args.out.display(),
        summary.parts,
        summary.vertices,
        summary.triangles,
        summary.bytes,
        format_word(summary.format),
    )])
}

/// The word the report prints for a format.
const fn format_word(format: MeshFormat) -> &'static str {
    match format {
        MeshFormat::Glb => "glb",
        MeshFormat::Stl => "stl",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::path::PathBuf;

    use export::MeshFormat;
    use project::SceneFile;

    use super::*;
    use crate::cli::{CliError, Command, parse};

    fn words(line: &[&str]) -> Vec<String> {
        line.iter().map(|word| (*word).to_owned()).collect()
    }

    fn saved_demo(name: &str) -> PathBuf {
        let directory = testkit::scratch_dir(name);
        let session = crate::scene_build::demo_session().expect("the demo session");
        let path = directory.join("demo.z3l");
        SceneFile::new(session.project().clone()).write(&path).expect("the demo scene is saved");
        path
    }

    fn parsed(line: &[&str]) -> crate::cli::ExportMeshArgs {
        let Command::ExportMesh(args) = parse(&words(line)).expect("export-mesh parses") else {
            panic!("the line names export-mesh");
        };
        args
    }

    #[test]
    fn the_line_reads_format_from_the_flag_or_suffix_and_refuses_a_mismatch() {
        let from_suffix = parsed(&["export-mesh", "scene.z3l", "--out", "parts.stl"]);
        assert_eq!(from_suffix.format, MeshFormat::Stl);
        assert!(!from_suffix.overwrite && from_suffix.selection.is_none());

        let from_flag = parsed(&["export-mesh", "scene.z3l", "--out", "parts.bin", "--format", "GLB"]);
        assert_eq!(from_flag.format, MeshFormat::Glb);

        let selection =
            parsed(&["export-mesh", "scene.z3l", "--out", "parts.glb", "--selected", "2, 4", "--overwrite"]);
        assert_eq!(selection.selection, Some(vec![model::Id::new(2).expect("id"), model::Id::new(4).expect("id")]));
        assert!(selection.overwrite, "`--overwrite` is the overwrite rule");

        let mismatch = parse(&words(&["export-mesh", "scene.z3l", "--out", "parts.glb", "--format", "stl"]))
            .expect_err("a disagreeing format suffix is refused");
        assert!(mismatch.to_string().contains("disagrees with"), "{mismatch}");

        let unknown = parse(&words(&["export-mesh", "scene.z3l", "--out", "parts.stl", "--format", "obj"]))
            .expect_err("an unsupported format is refused");
        assert!(unknown.to_string().contains("name `glb` or `stl`"), "{unknown}");

        let no_suffix = parse(&words(&["export-mesh", "scene.z3l", "--out", "parts"])).expect_err("no format");
        assert!(no_suffix.to_string().contains("use .glb or .stl"), "{no_suffix}");

        let bad_id = parse(&words(&["export-mesh", "scene.z3l", "--out", "parts.glb", "--selection", "0"]))
            .expect_err("zero is not a node id");
        assert!(bad_id.to_string().contains("start at one"), "{bad_id}");
    }

    #[test]
    fn perform_writes_glb_and_stl_from_the_scene_and_leaves_the_scene_alone() {
        let scene = saved_demo("cli-mesh-export");
        let before = std::fs::read(&scene).expect("the scene reads");
        let directory = scene.parent().expect("the scene folder");
        let glb = directory.join("demo.glb");
        let stl = directory.join("demo.stl");

        let lines =
            perform(&parsed(&["export-mesh", &scene.display().to_string(), "--out", &glb.display().to_string()]))
                .expect("glb writes");
        assert!(lines[0].contains("(glb)") && lines[0].contains("triangle"), "{lines:?}");
        let bytes = std::fs::read(&glb).expect("the glb is on disk");
        assert_eq!(&bytes[..4], b"glTF", "the suffix picked GLB");
        assert!(import::read(&bytes).is_ok(), "the importer reads the GLB");

        let lines = perform(&parsed(&[
            "export-mesh",
            &scene.display().to_string(),
            "--out",
            &stl.display().to_string(),
            "--format",
            "stl",
        ]))
        .expect("stl writes");
        assert!(lines[0].contains("(stl)"), "{lines:?}");
        let bytes = std::fs::read(&stl).expect("the stl is on disk");
        assert!(import::read(&bytes).is_ok(), "the importer reads the STL");

        assert_eq!(std::fs::read(&scene).expect("the scene reads"), before, "the scene file is unchanged");
    }

    #[test]
    fn an_existing_file_is_refused_without_force_and_replaced_with_it() {
        let scene = saved_demo("cli-mesh-overwrite");
        let out = scene.parent().expect("the scene folder").join("demo.glb");
        std::fs::write(&out, b"old bytes").expect("the target exists");
        let args = parsed(&["export-mesh", &scene.display().to_string(), "--out", &out.display().to_string()]);
        let refusal = perform(&args).expect_err("an existing target is refused");
        assert!(matches!(refusal, CliError::Mesh(_)));
        let sentence = refusal.to_string();
        assert!(sentence.contains("already exists") && sentence.contains("--force"), "{sentence}");
        assert_eq!(std::fs::read(&out).expect("the target reads"), b"old bytes", "nothing was overwritten");

        let forced =
            parsed(&["export-mesh", &scene.display().to_string(), "--out", &out.display().to_string(), "--force"]);
        perform(&forced).expect("`--force` replaces the file");
        let bytes = std::fs::read(&out).expect("the target reads");
        assert_eq!(&bytes[..4], b"glTF", "the new GLB replaced the old bytes");
    }

    #[test]
    fn an_empty_scene_and_an_empty_selection_are_refused_without_a_file() {
        let directory = testkit::scratch_dir("cli-mesh-empty");
        let session = crate::scene_build::empty_session().expect("an empty scene");
        let scene = directory.join("empty.z3l");
        SceneFile::new(session.project().clone()).write(&scene).expect("the empty scene is saved");
        let out = directory.join("empty.glb");
        let refusal =
            perform(&parsed(&["export-mesh", &scene.display().to_string(), "--out", &out.display().to_string()]))
                .expect_err("an empty scene has no geometry");
        assert!(refusal.to_string().contains("no triangle geometry"), "{refusal}");
        assert!(!out.exists(), "a refusal writes no file");

        let demo = saved_demo("cli-mesh-empty-selection");
        let missing = directory.join("missing.glb");
        let refusal = perform(&parsed(&[
            "export-mesh",
            &demo.display().to_string(),
            "--out",
            &missing.display().to_string(),
            "--selection",
            "999",
        ]))
        .expect_err("an unknown node is refused");
        assert!(refusal.to_string().contains("node 999"), "{refusal}");
        assert!(!missing.exists(), "a refusal writes no file");
    }

    #[test]
    fn a_selection_exports_only_the_named_subtree() {
        let scene = saved_demo("cli-mesh-selection");
        let directory = scene.parent().expect("the scene folder");
        let session = crate::scene_build::demo_session().expect("the demo session");
        let project = session.project();
        let panel = project
            .root()
            .children()
            .iter()
            .flat_map(|node| match node {
                model::Node::Container(group) => group.children().to_vec(),
                _ => vec![node.clone()],
            })
            .find_map(|node| node.as_panel().map(|panel| (panel.name().to_owned(), panel.id())))
            .expect("the demo has a panel");
        let (name, id) = panel;
        let all = directory.join("all.glb");
        let part = directory.join("part.glb");
        perform(&parsed(&["export-mesh", &scene.display().to_string(), "--out", &all.display().to_string()]))
            .expect("the whole scene exports");
        let lines = perform(&parsed(&[
            "export-mesh",
            &scene.display().to_string(),
            "--out",
            &part.display().to_string(),
            "--selection",
            &id.get().to_string(),
        ]))
        .expect("the selection exports");
        assert!(lines[0].contains("part(s)"), "{lines:?}");
        let full_bytes = std::fs::read(&all).expect("all reads");
        let part_bytes = std::fs::read(&part).expect("part reads");
        let full = import::read(&full_bytes).expect("all imports");
        let selected = import::read(&part_bytes).expect("selection imports");
        assert_eq!(selected.meshes()[0].name(), Some(name.as_str()), "the selected panel is named");
        let full_faces: usize = full.meshes().iter().map(|mesh| mesh.mesh().faces().len()).sum();
        let part_faces: usize = selected.meshes().iter().map(|mesh| mesh.mesh().faces().len()).sum();
        assert!(part_faces > 0 && part_faces < full_faces, "selection {part_faces} against full {full_faces}");
    }
}
