//! `z3l validate`: check every panel, object and instance through the geometry kernel, with no
//! window and no write (U190).
//!
//! A recipe can pass its dry run and save a scene whose panel will not build; the renderer then
//! drops the node and leaves a blank or incomplete picture. This door evaluates the whole document
//! — hidden nodes and cutaway walls included — and reports each refused node id with its sentence,
//! exiting nonzero when anything failed. `--json` prints one machine-readable report instead.

use engine::Session;
use project::SceneFile;
use serde_json::{Value, json};

use super::{CliError, ValidateArgs};
use crate::scene_build::{self, GeometryCheck};

/// What one validation found.
pub(super) struct Outcome {
    /// The text to print: human lines or the JSON report.
    pub(super) text: String,
    /// Whether any geometry-bearing node failed.
    pub(super) failed: bool,
    /// Whether the text is JSON, which stays on standard output even when the check failed.
    pub(super) json: bool,
}

/// Runs the geometry check over a saved scene and returns what to print.
pub fn perform(args: &ValidateArgs) -> Result<Outcome, CliError> {
    let file = args.scene.file_name().map(|name| name.to_string_lossy().into_owned());
    let scene = SceneFile::read(&args.scene).map_err(CliError::Scene)?;
    let session = super::recipe::session_of(scene.into_document())?;
    let check = scene_build::check_geometry(&session).map_err(CliError::Geometry)?;
    Ok(report(args, file, session.project().revision().get(), &check))
}

/// Renders one checked scene as the machine report or the human lines.
fn report(args: &ValidateArgs, file: Option<String>, revision: u64, check: &GeometryCheck) -> Outcome {
    let failed = !check.failures.is_empty();
    let text = if args.json {
        let failures: Vec<Value> = check
            .failures
            .iter()
            .map(|failure| json!({ "node": failure.id.get(), "message": failure.message }))
            .collect();
        let value = json!({
            "document": { "file": file, "revision": revision },
            "checked": check.checked,
            "failures": failures,
        });
        serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_owned())
    } else if failed {
        let mut lines = vec![format!(
            "{}: {} geometry failure(s) among {} node(s) checked",
            args.scene.display(),
            check.failures.len(),
            check.checked
        )];
        lines.extend(check.failures.iter().map(|failure| format!("  node {}: {}", failure.id, failure.message)));
        lines.join("\n")
    } else {
        format!("{}: {} node(s) checked, no geometry failures", args.scene.display(), check.checked)
    };
    Outcome { text, failed, json: args.json }
}

/// Checks the geometry of `session` after a recipe applied, refusing with the failed nodes named.
pub(super) fn ensure_geometry(session: &Session) -> Result<(), CliError> {
    let check = scene_build::check_geometry(session).map_err(CliError::Geometry)?;
    if check.failures.is_empty() {
        return Ok(());
    }
    let mut sentence = format!("{} node(s) failed geometry among {} checked:", check.failures.len(), check.checked);
    for failure in &check.failures {
        sentence.push_str(&format!(" node {}: {};", failure.id, failure.message));
    }
    Err(CliError::Geometry(sentence))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use model::{CutoutDepth, CutoutShape, EdgeProfile, EdgeProfileKind, FaceSide, Id, PanelRect, ProfileTarget};
    use project::SceneFile;
    use testkit::{millimetres, sample_project, scratch_dir};
    use units::Length;

    use super::*;

    /// A saved scene whose panel 2 carries a cutout profile: the document accepts it, the kernel
    /// refuses to cut a profile on a cutout contour (U190's unbuildable panel).
    pub(super) fn unbuildable_scene(directory: &std::path::Path) -> (std::path::PathBuf, Id) {
        let mut project = sample_project();
        let panel = Id::new(2).expect("panel id");
        let rect = PanelRect::new(millimetres(20), millimetres(20), millimetres(50), millimetres(40)).expect("rect");
        let machining =
            project.add_cutout(panel, CutoutShape::Rectangle(rect), CutoutDepth::Through, FaceSide::A).expect("cutout");
        let kind = EdgeProfileKind::Roundover { top_radius: millimetres(3), bottom_radius: Length::ZERO };
        let profile = EdgeProfile::new(ProfileTarget::Cutout { machining }, kind).expect("a cutout profile");
        project.set_panel_profile(panel, profile).expect("the document accepts the cutout profile");
        let path = directory.join("bad.z3l");
        SceneFile::new(project).write(&path).expect("the scene writes");
        (path, panel)
    }

    #[test]
    fn a_clean_scene_validates_zero_and_writes_nothing() {
        let directory = scratch_dir("cli-validate-clean");
        let path = directory.join("clean.z3l");
        SceneFile::new(sample_project()).write(&path).expect("the scene writes");
        let before = std::fs::read(&path).expect("the scene reads");
        let args = ValidateArgs { scene: path.clone(), json: false };
        let outcome = perform(&args).expect("the scene validates");
        assert!(!outcome.failed, "a clean scene has no geometry failures");
        assert!(outcome.text.contains("no geometry failures"), "{}", outcome.text);
        assert_eq!(std::fs::read(&path).expect("the scene reads"), before, "validate never writes");

        let json = perform(&ValidateArgs { scene: path, json: true }).expect("the JSON validates");
        let value: Value = serde_json::from_str(&json.text).expect("JSON");
        assert_eq!(value["failures"], json!([]));
        assert_eq!(value["checked"], json!(2), "the two sample panels were built");
    }

    #[test]
    #[ignore = "the owner's scene: run with Z3L_SCENE pointing at a clean kitchen"]
    fn a_clean_kitchen_validates_zero() {
        let Ok(path) = std::env::var("Z3L_SCENE") else {
            println!("Z3L_SCENE names no saved scene");
            return;
        };
        let outcome =
            perform(&ValidateArgs { scene: std::path::PathBuf::from(path), json: true }).expect("the check ran");
        assert!(!outcome.failed, "the kitchen builds: {}", outcome.text);
    }

    #[test]
    fn an_unbuildable_panel_fails_validate_with_its_id_and_sentence() {
        let directory = scratch_dir("cli-validate-bad");
        let (path, panel) = unbuildable_scene(&directory);
        let before = std::fs::read(&path).expect("the scene reads");
        let outcome = perform(&ValidateArgs { scene: path.clone(), json: false }).expect("the check ran");
        assert!(outcome.failed, "the cutout profile cannot be built");
        assert!(outcome.text.contains(&panel.to_string()), "the report names the panel id: {}", outcome.text);
        assert!(outcome.text.contains("cutout"), "and the kernel sentence: {}", outcome.text);
        assert_eq!(std::fs::read(&path).expect("the scene reads"), before, "validate never writes");

        let json = perform(&ValidateArgs { scene: path.clone(), json: true }).expect("the JSON check ran");
        assert!(json.failed);
        let value: Value = serde_json::from_str(&json.text).expect("JSON");
        let failures = value["failures"].as_array().expect("a failures array");
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0]["node"], json!(panel.get()));
        assert!(failures[0]["message"].as_str().is_some_and(|text| text.contains("cutout")));
        assert_eq!(
            super::super::run(&super::super::Command::Validate(ValidateArgs { scene: path, json: false })),
            Some(super::super::EXIT_FAILED),
            "a failed check exits nonzero"
        );
    }
}
