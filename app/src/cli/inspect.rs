//! The inspection door: the rules' findings for a saved scene, as one JSON list.
//!
//! The pass is [`engine::Session::inspect`] and nothing else, so the command line, the tool server
//! and the assistant's panel cannot disagree about a finding (ADR 0191). The session is built the
//! way a recipe and a query build it — the scene, the build's catalogue and the contact adapter — so
//! a rule measures exactly what the window measures.
//!
//! Nothing is written: the file is read, the rules run in memory and the process exits. The answer
//! is the tool's own envelope, with the document it read beside the list, so a person can check a
//! scene and a client can compare the two doors.
//!
//! Changes when: a finding's wire shape changes, which is the tool's change too.

use engine::Finding;
use project::SceneFile;
use serde_json::{Value, json};

use super::{CliError, InspectArgs};

/// Reads the scene and prints the findings the rules prove, in the report's own order.
pub fn report(args: &InspectArgs) -> Result<String, CliError> {
    let file = args.scene.file_name().map(|name| name.to_string_lossy().into_owned());
    let scene = SceneFile::read(&args.scene).map_err(CliError::Scene)?;
    let mut session = super::recipe::session_of(scene.into_document())?;
    super::recipe::open_product(&mut session, args.product)?;
    session.resolve_instances();
    let findings: Vec<Value> = session.inspect().iter().map(Finding::wire).collect();
    let mut envelope = json!({
        "document": {"file": file, "revision": session.project().revision().get()},
        "findings": findings,
    });
    if args.geometry {
        let check = crate::scene_build::check_geometry(&session).map_err(CliError::Geometry)?;
        let failures: Vec<Value> = check
            .failures
            .iter()
            .map(|failure| json!({ "node": failure.id.get(), "message": failure.message }))
            .collect();
        envelope["geometry"] = json!({ "checked": check.checked, "failures": failures });
    }
    serde_json::to_string_pretty(&envelope).map_err(|error| CliError::Query(error.to_string()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use model::{Container, Geometry, Id, Mesh, PanelNominalSize, Path, Placement, Project};
    use testkit::{millimetres, scratch_dir};

    use super::*;

    #[test]
    fn inspect_geometry_adds_the_same_evaluation_list_as_validate() {
        let directory = scratch_dir("cli-inspect-geometry");
        let mut project = model::testing::sample_project();
        let panel = Id::new(2).expect("panel id");
        let mm = |value: i64| millimetres(value);
        let rect = model::PanelRect::new(mm(20), mm(20), mm(50), mm(40)).expect("rect");
        let machining = project
            .add_cutout(panel, model::CutoutShape::Rectangle(rect), model::CutoutDepth::Through, model::FaceSide::A)
            .expect("cutout");
        let kind = model::EdgeProfileKind::Roundover { top_radius: mm(3), bottom_radius: units::Length::ZERO };
        let profile = model::EdgeProfile::new(model::ProfileTarget::Cutout { machining }, kind).expect("profile");
        project.set_panel_profile(panel, profile).expect("the document accepts it");
        let file = directory.join("bad.z3l");
        SceneFile::new(project).write(&file).expect("the scene is saved");

        let plain: Value = serde_json::from_str(
            &report(&InspectArgs { scene: file.clone(), product: None, geometry: false }).expect("the rules run"),
        )
        .expect("a report");
        assert!(plain.get("geometry").is_none(), "the geometry list is opt-in");
        let checked: Value = serde_json::from_str(
            &report(&InspectArgs { scene: file, product: None, geometry: true }).expect("the rules and geometry run"),
        )
        .expect("a report");
        assert_eq!(checked["geometry"]["failures"][0]["node"], json!(panel.get()));
        assert!(
            checked["geometry"]["failures"][0]["message"].as_str().is_some_and(|text| text.contains("cutout")),
            "{checked}"
        );
        assert!(checked["geometry"]["checked"].as_u64().is_some_and(|count| count >= 2));
    }

    #[test]
    fn the_cli_and_the_server_report_the_same_findings() {
        let directory = scratch_dir("cli-inspect-findings");
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let wall_size = PanelNominalSize::new(millimetres(600), millimetres(400)).expect("a wall size");
        let stance = geom::DQuat::from_xyzw(-0.5, -0.5, -0.5, 0.5);
        let at = Placement::new(geom::DVec3::new(0.0, 500.0, 0.0), stance).expect("a wall placement");
        let first = project.add_panel(root, "Wall A", wall_size, None, millimetres(18), at).expect("a wall");
        let second = project.add_panel(root, "Wall B", wall_size, None, millimetres(18), at).expect("a wall");
        let closed = Path::rectangle([millimetres(0), millimetres(0)], [millimetres(100), millimetres(50)])
            .expect("a closed path");
        let path =
            project.add_object(root, "Outline", Placement::IDENTITY, Geometry::Path(closed)).expect("a closed path");
        let triangle = Mesh::new(
            vec![
                [millimetres(0), millimetres(0), millimetres(0)],
                [millimetres(3), millimetres(0), millimetres(0)],
                [millimetres(0), millimetres(2), millimetres(0)],
            ],
            vec![vec![0, 1, 2]],
        )
        .expect("a micro triangle");
        let micro =
            project.add_object(root, "Shard", Placement::IDENTITY, Geometry::mesh(triangle)).expect("a micro mesh");
        let file = directory.join("walls.z3l");
        SceneFile::new(project).write(&file).expect("the scene is saved");

        let args = InspectArgs { scene: file.clone(), product: None, geometry: false };
        let report: Value = serde_json::from_str(&report(&args).expect("the rules run")).expect("a report");
        let findings = report["findings"].as_array().expect("findings");
        assert!(
            findings.iter().any(|finding| finding["code"] == json!("coplanar_faces")
                && finding["nodes"] == json!([first.get(), second.get()])),
            "the overlapping pair is named with both ids: {report}"
        );
        assert!(
            findings.iter().any(|finding| finding["code"] == json!("import_leftover")
                && finding["nodes"] == json!([path.get(), micro.get()])),
            "the leftovers are one finding naming the path and the micro mesh: {report}"
        );

        assert!(report.get("warnings").is_none(), "warnings are not repeated in a second array: {report}");
        let coplanar = findings.iter().filter(|finding| finding["code"] == json!("coplanar_faces")).count();
        assert_eq!(coplanar, 1, "a warning appears once in the findings array: {report}");

        let scene = SceneFile::read(&file).expect("the saved scene reads");
        let session = super::super::recipe::session_of(scene.into_document()).expect("a session");
        let served = mcp::findings(&session);
        assert!(served.get("warnings").is_none(), "the server's answer does not duplicate warnings: {served}");
        assert_eq!(report["findings"], served["findings"], "the CLI and the MCP answers are the same list");
        assert_eq!(report["document"]["revision"], served["revision"], "and the same revision");
    }
}
