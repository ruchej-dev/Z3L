//! `z3l materials set` and `z3l materials preview`: the workshop's render-material library edited and
//! traced from the command line, with a backup (U194).
//!
//! A look is tuned one channel at a time and a script must be able to do what the material window
//! does: change a record's roughness, coat or fibre axis, keep the file it replaced beside the new
//! one byte for byte, and trace the record to a PNG without opening a window. A standard record is
//! edited by saving a workspace override under the standard id, while a connected external folder
//! stays read-only and a refusal names the file or the library it belongs to.
//!
//! The same module reads the scene's own material records from the envelope's `materials` section: a
//! recipe writes them and a render stands them in front of the workshop library in memory, so a look
//! can be reproduced from a recipe without editing `library.json` (U194).

use std::path::Path;
use std::sync::Arc;

use materials::{Catalog, Library, MaterialRequest, Store, Workshop};

use super::{CliError, MaterialPreviewArgs, MaterialSetArgs};

/// The size a preview picture takes when the line names none: the material window's own swatch.
pub const PREVIEW_SIZE: (u32, u32) = (360, 250);

/// The samples per pixel a preview takes when the line names none.
pub const PREVIEW_SAMPLES: u32 = 12;

/// Applies one channel edit to a workshop record, keeping the old file beside the new one (U194).
pub fn set(args: &MaterialSetArgs) -> Result<String, CliError> {
    let store = if cfg!(test) { None } else { crate::settings_store::SettingsStore::for_workspace().materials() };
    set_with(store.as_ref(), args)
}

/// The same edit over an explicit workshop folder, so a test hands in its own scratch store (U194).
pub(crate) fn set_with(store: Option<&Store>, args: &MaterialSetArgs) -> Result<String, CliError> {
    let id = materials::MaterialId::new(args.id)
        .ok_or_else(|| CliError::Material("material 0 names no material; nothing was written".to_owned()))?;
    let workshop = Workshop::new(store.cloned());
    let outcome = workshop
        .execute(&MaterialRequest::Edit { id: args.id, edit: args.edit.clone(), dry_run: args.dry_run })
        .map_err(|error| CliError::Material(error.to_string()))?;
    let record = outcome.material.as_ref().ok_or_else(|| {
        CliError::Material(format!("{id} was written but is not in the workshop library; nothing can be read back"))
    })?;
    let record_json = materials::record_to_value(record).map_err(|error| CliError::Material(error.to_string()))?;
    let json = serde_json::to_string(&record_json).map_err(|error| CliError::Material(error.to_string()))?;
    let channels = args.edit.channels().join(", ");
    if args.dry_run {
        return Ok(format!(
            "dry run: {id} in {} would change {channels}; nothing was written\n{json}",
            store.map(|store| store.library_path().display().to_string()).unwrap_or_default()
        ));
    }
    let library = outcome.body.get("library").and_then(|value| value.as_str()).map(str::to_owned).unwrap_or_default();
    let mut lines = vec![format!("{id} `{}` in {library}: changed {channels}", record.name())];
    if let Some(backup) = &outcome.backup {
        lines.push(format!("backup: {}", backup.display()));
    }
    lines.push(json);
    Ok(lines.join("\n"))
}

/// Performs one shared material-operation request and prints the same JSON report the MCP tool
/// answers with (J34).
pub fn operate(request: &MaterialRequest) -> Result<String, CliError> {
    let store = if cfg!(test) { None } else { crate::settings_store::SettingsStore::for_workspace().materials() };
    operate_with(store, request)
}

/// The same operation over an explicit workshop folder, so a test drives the CLI's own path.
pub(crate) fn operate_with(store: Option<Store>, request: &MaterialRequest) -> Result<String, CliError> {
    let outcome = Workshop::new(store).execute(request).map_err(|error| CliError::Material(error.to_string()))?;
    serde_json::to_string_pretty(&outcome.body).map_err(|error| CliError::Material(error.to_string()))
}

/// Traces one material record of the library to a PNG, without opening a window (U194).
pub fn preview(args: &MaterialPreviewArgs) -> Result<String, CliError> {
    let store = if cfg!(test) { None } else { crate::settings_store::SettingsStore::for_workspace().materials() };
    preview_with(store.as_ref(), args)
}

/// The same preview over an explicit workshop folder, creating the headless device itself (U194).
pub(crate) fn preview_with(store: Option<&Store>, args: &MaterialPreviewArgs) -> Result<String, CliError> {
    // The record is looked up before a device is asked for, so a mistyped id is a sentence on a
    // machine that cannot trace at all.
    let catalog = Catalog::open(store).map_err(|error| CliError::Material(error.to_string()))?;
    let id = materials::MaterialId::new(args.id)
        .ok_or_else(|| CliError::Material("material 0 names no material".to_owned()))?;
    if catalog.get(id).is_none() {
        return Err(CliError::Material(format!("{id} is not in the material libraries this workspace reads")));
    }
    let state = crate::preview::render_state().map_err(CliError::Material)?;
    preview_on(store, args, &state)
}

/// The same preview on a device the caller already has, so a test can skip a machine without one.
pub(crate) fn preview_on(
    store: Option<&Store>,
    args: &MaterialPreviewArgs,
    state: &eframe::egui_wgpu::RenderState,
) -> Result<String, CliError> {
    let catalog = Catalog::open(store).map_err(|error| CliError::Material(error.to_string()))?;
    let id = materials::MaterialId::new(args.id)
        .ok_or_else(|| CliError::Material("material 0 names no material".to_owned()))?;
    let Some(record) = catalog.get(id) else {
        return Err(CliError::Material(format!("{id} is not in the material libraries this workspace reads")));
    };
    let image = crate::material_preview::render_with(
        &state.device,
        &state.queue,
        record,
        Some(&catalog),
        args.width,
        args.height,
        args.samples,
    )
    .map_err(CliError::Material)?;
    let mut pixels = Vec::with_capacity(image.pixels.len() * 4);
    for pixel in &image.pixels {
        pixels.extend_from_slice(&pixel.to_array());
    }
    r#final::image::save_rgba8(args.width, args.height, &pixels, &args.out)
        .map_err(|error| CliError::Material(error.to_string()))?;
    let bytes = std::fs::metadata(&args.out).map(|metadata| metadata.len()).unwrap_or(0);
    Ok(format!(
        "{id} `{}`: {} x {}, {} sample(s), {} bytes",
        record.name(),
        args.width,
        args.height,
        args.samples,
        bytes
    ))
}

/// The scene-local material records a saved scene carries, read from its envelope section (U194).
///
/// A section that is present but breaks the record rules is a sentence naming the scene file, never
/// a silently ignored list.
pub(crate) fn scene_overrides(scene: &project::SceneFile, path: &Path) -> Result<Option<Library>, CliError> {
    let Some(value) = scene.materials() else {
        return Ok(None);
    };
    materials::records_from_value(value).map(Some).map_err(|error| {
        CliError::Material(format!("{}: the scene's `materials` section is refused: {error}", path.display()))
    })
}

/// The workshop catalog with the scene's own records standing in front of it, in memory only (U194).
pub(crate) fn catalog_with_scene(workshop: Arc<Catalog>, overrides: Option<&Library>) -> Arc<Catalog> {
    match overrides {
        Some(records) if !records.is_empty() => Arc::new(workshop.with_overrides(records)),
        _ => workshop,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use materials::{Base, Decor, FibreAxis, LibraryKind, Material, MaterialEdit, MaterialId, Turns};
    use units::Length;

    use super::*;

    fn id(value: u32) -> MaterialId {
        MaterialId::new(value).expect("a non-zero id")
    }

    /// A scratch workspace folder holding one record faced with a decor.
    fn workspace(name: &str) -> Store {
        let store = Store::at(testkit::scratch_dir(name));
        let decor = Decor::new("textures/oak.png", Length::from_millimetres(600).expect("a size"), Turns::ALONG)
            .expect("a decor");
        let base = Base::new([0.55, 0.4, 0.25], Some(decor), 0.9, 0.0, 1.5, 0.0, [0.0; 3]).expect("a board");
        let record = Material::of_base(id(1), "Workshop oak", base).expect("a record");
        store.write(&Library::new([record]).expect("one record")).expect("the library writes");
        let texels: [u8; 4] = [200, 120, 60, 255];
        std::fs::create_dir_all(store.textures()).expect("the textures folder");
        testkit::write_png(&store.textures().join("oak.png"), 1, 1, &texels).expect("the picture");
        store
    }

    #[test]
    fn set_changes_one_channel_keeps_a_backup_and_a_second_apply_round_trips() {
        let store = workspace("cli-materials-set");
        let original = std::fs::read(store.library_path()).expect("the file reads");
        let edit = MaterialEdit { roughness: Some(0.35), ..MaterialEdit::default() };
        let args = MaterialSetArgs { id: 1, edit, dry_run: false };
        let report = set_with(Some(&store), &args).expect("the edit lands");
        assert!(report.contains("base.roughness") && report.contains("\"roughness\":0.35"), "{report}");
        assert!(report.contains("library.json.bak"), "the backup is named: {report}");
        assert_eq!(
            std::fs::read(store.root().join("library.json.bak")).expect("the backup reads"),
            original,
            "the old file is kept byte for byte"
        );
        let written = store.read().expect("the library reads");
        let record = written.get(id(1)).expect("the record");
        assert_eq!(record.base().map(Base::roughness), Some(0.35));
        assert_eq!(record.base().and_then(Base::decor).map(Decor::picture), Some("textures/oak.png"));

        // A second apply back to the original roughness restores the original bytes.
        let back = MaterialSetArgs {
            id: 1,
            edit: MaterialEdit { roughness: Some(0.9), ..MaterialEdit::default() },
            dry_run: false,
        };
        set_with(Some(&store), &back).expect("the second edit lands");
        assert_eq!(std::fs::read(store.library_path()).expect("the file reads"), original, "the round trip is exact");
    }

    #[test]
    fn a_dry_run_validates_and_writes_nothing() {
        let store = workspace("cli-materials-dry");
        let before = std::fs::read(store.library_path()).expect("the file reads");
        let args = MaterialSetArgs {
            id: 1,
            edit: MaterialEdit {
                coat_gloss: Some(50.0),
                fibre_axis: Some(FibreAxis::Height),
                ..MaterialEdit::default()
            },
            dry_run: true,
        };
        let report = set_with(Some(&store), &args).expect("the dry run answers");
        assert!(report.starts_with("dry run:") && report.contains("nothing was written"), "{report}");
        assert!(report.contains("\"gloss\":50.0"), "the would-be record is read back: {report}");
        assert_eq!(std::fs::read(store.library_path()).expect("the file reads"), before, "nothing was written");
        assert!(!store.root().join("library.json.bak").exists(), "no backup is made for a dry run");
    }

    #[test]
    fn an_out_of_range_value_is_refused_by_field_and_writes_nothing() {
        let store = workspace("cli-materials-range");
        let before = std::fs::read(store.library_path()).expect("the file reads");
        let args = MaterialSetArgs {
            id: 1,
            edit: MaterialEdit { roughness: Some(1.5), ..MaterialEdit::default() },
            dry_run: false,
        };
        let error = set_with(Some(&store), &args).expect_err("roughness past one").to_string();
        assert!(error.contains("base roughness") && error.contains("1.5") && error.contains("0"), "{error}");
        assert_eq!(std::fs::read(store.library_path()).expect("the file reads"), before);
        assert!(!store.root().join("library.json.bak").exists());
    }

    #[test]
    fn a_standard_record_is_overridden_in_the_workspace_and_an_external_one_is_refused() {
        let store = workspace("cli-materials-readonly");
        let standard = Catalog::open(Some(&store)).expect("the catalog opens");
        let standard_id = standard
            .records()
            .find(|record| standard.source_of(record.id()).is_some_and(|info| info.kind() == &LibraryKind::Standard))
            .map(Material::id)
            .expect("the standard set has a record");
        let before = std::fs::read(store.library_path()).expect("the file reads");
        let args = MaterialSetArgs {
            id: standard_id.get(),
            edit: MaterialEdit { roughness: Some(0.4), ..MaterialEdit::default() },
            dry_run: false,
        };
        let report = set_with(Some(&store), &args).expect("the standard record saves as an override");
        assert!(report.contains("base.roughness"), "{report}");
        let reopened = Catalog::open(Some(&store)).expect("the catalog opens");
        assert!(reopened.overridden(standard_id), "the workspace now overrides the standard record");
        assert_eq!(reopened.get(standard_id).and_then(Material::base).map(Base::roughness), Some(0.4));
        assert_eq!(
            reopened.standard_record(standard_id).and_then(Material::base).map(Base::roughness),
            standard.get(standard_id).and_then(Material::base).map(Base::roughness),
            "the embedded default is still there to reset to"
        );

        // A connected external library is refused naming its own file, and its bytes stay as they are.
        let external = Store::at(testkit::scratch_dir("cli-materials-external"));
        let record =
            Material::of_base(id(1), "External oak", Base::matte([0.5, 0.4, 0.3]).expect("a board")).expect("a record");
        external.write(&Library::new([record]).expect("one record")).expect("the external library writes");
        let external_before = std::fs::read(external.library_path()).expect("the external file reads");
        let connection =
            materials::Connection::new("Shop", external.root(), materials::FIRST_EXTERNAL_BASE).expect("a connection");
        store.write_connections(&[connection]).expect("the connection writes");
        let args = MaterialSetArgs {
            id: materials::FIRST_EXTERNAL_BASE + 1,
            edit: MaterialEdit { roughness: Some(0.4), ..MaterialEdit::default() },
            dry_run: false,
        };
        let error = set_with(Some(&store), &args).expect_err("an external library is read-only").to_string();
        assert!(error.contains("read-only") && error.contains("library.json"), "{error}");
        assert!(
            error.contains(&external.library_path().display().to_string()),
            "the refusal names the external file: {error}"
        );
        assert_eq!(std::fs::read(external.library_path()).expect("the external file reads"), external_before);
        assert_ne!(std::fs::read(store.library_path()).expect("the workshop file reads"), before);
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn preview_traces_the_record_to_a_png() {
        let store = workspace("cli-materials-preview");
        let Ok(state) = crate::preview::render_state() else {
            println!("this machine has no GPU adapter, so a material preview cannot be traced here");
            return;
        };
        let out = store.root().join("preview.png");
        let args = MaterialPreviewArgs { id: 1, out: out.clone(), width: 96, height: 64, samples: 2 };
        let report = preview_on(Some(&store), &args, &state).expect("the preview traces");
        assert!(report.contains("96 x 64") && report.contains("Workshop oak"), "{report}");
        let bytes = std::fs::read(&out).expect("the PNG is written");
        assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']), "the preview is a PNG");
    }

    #[test]
    fn an_unknown_material_id_is_refused_before_any_device_work() {
        let store = workspace("cli-materials-preview-missing");
        let out = store.root().join("missing.png");
        let args = MaterialPreviewArgs { id: 42, out: out.clone(), width: 96, height: 64, samples: 2 };
        let error = preview_with(Some(&store), &args).expect_err("no record 42").to_string();
        assert!(error.contains("material 42") && error.contains("not in"), "{error}");
        assert!(!out.exists(), "nothing is written for a refused id");
    }

    #[test]
    fn the_new_material_subcommands_parse_into_shared_requests() {
        let parse = |line: &[&str]| {
            super::super::parse(&line.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>())
                .expect("the line parses")
        };
        let created = parse(&[
            "materials",
            "create",
            "--kind",
            "light",
            "--name",
            "Lamp",
            "--id",
            "9",
            "--dry-run",
            "--light-temperature",
            "3000",
            "--light-intensity",
            "6",
            "--light-two-sided",
            "true",
        ]);
        let super::super::Command::MaterialOp(materials::MaterialRequest::Create { id, kind, dry_run, edit, .. }) =
            created
        else {
            panic!("create parses into a MaterialOp");
        };
        assert_eq!(id, Some(9));
        assert_eq!(kind, materials::MaterialKind::Light);
        assert!(dry_run);
        let light = edit.light.expect("the light block parses");
        assert_eq!(light.temperature, Some(3000.0));
        assert_eq!(light.intensity, Some(6.0));
        assert_eq!(light.two_sided, Some(true));

        let edited = parse(&[
            "materials",
            "edit",
            "4",
            "--roughness",
            "0.4",
            "--decor-picture",
            "textures/oak.png",
            "--decor-angle",
            "90",
            "--emboss",
            "st10",
            "--emboss-length-mm",
            "2800",
            "--emboss-width-mm",
            "1200",
            "--light-near-start-mm",
            "20",
            "--light-near-end-mm",
            "200",
        ]);
        let super::super::Command::MaterialSet(set) = edited else { panic!("edit parses as a set") };
        assert_eq!(set.id, 4);
        let decor = set.edit.decor.expect("decor block");
        assert_eq!(decor.picture.as_deref(), Some("textures/oak.png"));
        assert_eq!(
            decor.direction.map(materials::DecorDirection::degrees),
            Some(units::Degrees::from_millidegrees(90_000))
        );
        let emboss = set.edit.emboss.expect("emboss block");
        assert_eq!(emboss.preset, Some(materials::EmbossPreset::St10));
        assert_eq!(emboss.length, Some(units::Length::from_millimetres(2800).expect("a length")));
        assert_eq!(emboss.width, Some(units::Length::from_millimetres(1200).expect("a length")));

        let op = parse(&["materials", "texture", "import", "scan.png", "--as", "wood/oak.png", "--dry-run"]);
        assert!(matches!(
            op,
            super::super::Command::MaterialOp(materials::MaterialRequest::TextureImport { dry_run: true, .. })
        ));
        let op = parse(&[
            "materials",
            "texture",
            "generate",
            "--family",
            "wood",
            "--as",
            "wood/oak-gen.png",
            "--width",
            "64",
            "--height",
            "48",
            "--tile-width-mm",
            "600",
            "--tile-height-mm",
            "400",
            "--repeat",
            "2",
            "--seed",
            "7",
            "--palette",
            "0.8,0.6,0.4;0.3,0.2,0.1",
            "--knots",
            "5",
            "--knot-scatter",
            "0.25",
            "--knot-size-mm",
            "60",
            "--plank-angle",
            "30",
            "--plank-width-mm",
            "120",
            "--plank-length-mm",
            "1200",
            "--grout-mm",
            "3",
            "--material",
            "4",
            "--direction",
            "45",
            "--dry-run",
        ]);
        let super::super::Command::MaterialOp(materials::MaterialRequest::TextureGenerate {
            target,
            settings,
            material,
            direction,
            dry_run,
            ..
        }) = op
        else {
            panic!("texture generate parses into a TextureGenerate request");
        };
        assert_eq!(target.as_deref(), Some("wood/oak-gen.png"));
        assert_eq!(settings.family, materials::TextureFamily::Wood);
        assert_eq!((settings.width, settings.height), (64, 48));
        assert_eq!(settings.tile_width, units::Length::from_millimetres(600).expect("a length"));
        assert_eq!(settings.tile_height, units::Length::from_millimetres(400).expect("a length"));
        assert_eq!(settings.repeat, 2);
        assert_eq!(settings.seed, 7);
        assert_eq!(settings.palette.as_ref().map(Vec::len), Some(2));
        assert_eq!(settings.knot_frequency, 5);
        assert!((settings.knot_scatter - 0.25).abs() < 1e-6);
        assert_eq!(settings.knot_size, units::Length::from_millimetres(60).expect("a length"));
        assert_eq!(settings.plank_angle, units::Degrees::from_millidegrees(30_000));
        assert_eq!(settings.plank_width, units::Length::from_millimetres(120).expect("a length"));
        assert_eq!(settings.plank_length, units::Length::from_millimetres(1200).expect("a length"));
        assert_eq!(settings.grout, units::Length::from_millimetres(3).expect("a length"));
        assert_eq!(material, Some(4));
        assert_eq!(direction, Some(units::Degrees::from_millidegrees(45_000)));
        assert!(dry_run);
        let errors = |line: &[&str]| {
            super::super::parse(&line.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>()).is_err()
        };
        assert!(errors(&["materials", "texture", "generate"]), "the family is required");
        assert!(errors(&["materials", "texture", "generate", "--family", "plastic"]), "an unknown family is refused");

        let op = parse(&["materials", "package", "export", "look.zip"]);
        assert!(matches!(op, super::super::Command::MaterialOp(materials::MaterialRequest::ArchiveExport { .. })));
        let op = parse(&["materials", "library", "connect", "/tmp/shared", "--name", "Shop"]);
        assert!(matches!(op, super::super::Command::MaterialOp(materials::MaterialRequest::LibraryConnect { .. })));
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn the_generate_command_and_mcp_answer_the_same_report_and_preview_the_attached_decor() {
        let store = workspace("cli-materials-generate");
        let request = materials::MaterialRequest::TextureGenerate {
            target: Some("procedural/oak-gen.png".to_owned()),
            settings: materials::TextureSettings {
                family: materials::TextureFamily::Wood,
                width: 48,
                height: 48,
                seed: 5,
                ..materials::TextureSettings::of_family(materials::TextureFamily::Wood)
            },
            material: Some(1),
            direction: Some(units::Degrees::from_millidegrees(0)),
            replace: false,
            dry_run: false,
        };
        let dry = materials::MaterialRequest::TextureGenerate {
            target: Some("procedural/oak-gen.png".to_owned()),
            settings: materials::TextureSettings {
                family: materials::TextureFamily::Wood,
                width: 48,
                height: 48,
                seed: 5,
                ..materials::TextureSettings::of_family(materials::TextureFamily::Wood)
            },
            material: Some(1),
            direction: Some(units::Degrees::from_millidegrees(0)),
            replace: false,
            dry_run: true,
        };
        let cli_dry = operate_with(Some(store.clone()), &dry).expect("the CLI dry run");
        let session = crate::scene_build::empty_session().expect("an empty session");
        let server = mcp::CommandServer::new(std::sync::Arc::new(std::sync::Mutex::new(session)), None, None)
            .with_workshop(materials::Workshop::new(Some(store.clone())));
        let answer = server.materials(&dry);
        assert!(!answer.failed(), "the MCP dry run answers: {:?}", answer.body());
        assert_eq!(cli_dry, serde_json::to_string_pretty(answer.body()).expect("json"));
        assert!(!store.root().join("textures/procedural/oak-gen.png").exists(), "the dry run wrote no picture");

        let cli = operate_with(Some(store.clone()), &request).expect("the CLI generates");
        let cli_library = std::fs::read(store.library_path()).expect("the edited library");
        let cli_picture = std::fs::read(store.root().join("textures/procedural/oak-gen.png")).expect("the picture");
        assert!(cli.contains("\"family\": \"wood\""), "{cli}");
        assert!(cli.contains("textures/procedural/oak-gen.png"), "{cli}");
        let record = store.read().expect("the library reads").get(id(1)).cloned().expect("the record");
        assert_eq!(
            record.base().and_then(materials::Base::decor).map(materials::Decor::picture),
            Some("textures/procedural/oak-gen.png")
        );
        // A preview of the attached record traces the generated decor on the real swatch.
        let Ok(state) = crate::preview::render_state() else {
            println!("this machine has no GPU adapter, so the generated decor preview is skipped");
            return;
        };
        let out = store.root().join("generated-preview.png");
        let args = MaterialPreviewArgs { id: 1, out: out.clone(), width: 96, height: 64, samples: 2 };
        let report = preview_on(Some(&store), &args, &state).expect("the preview traces");
        assert!(report.contains("96 x 64"), "{report}");
        assert!(std::fs::read(&out).expect("the preview PNG").starts_with(&[0x89, b'P', b'N', b'G']));
        assert_eq!(std::fs::read(store.library_path()).expect("the library"), cli_library);
        assert_eq!(
            std::fs::read(store.root().join("textures/procedural/oak-gen.png")).expect("the picture"),
            cli_picture
        );
    }

    #[test]
    fn cli_and_mcp_produce_the_same_answer_and_backup() {
        let store = workspace("cli-materials-mcp-parity");
        let initial = std::fs::read(store.library_path()).expect("the initial library");
        let request = materials::MaterialRequest::Edit {
            id: 1,
            edit: MaterialEdit {
                roughness: Some(0.35),
                decor: Some(materials::DecorEdit {
                    picture: Some("textures/oak.png".to_owned()),
                    width: Some(units::Length::from_millimetres(900).expect("a length")),
                    fibre: Some(materials::FibreAxis::Height),
                    ..Default::default()
                }),
                emboss: Some(materials::EmbossEdit {
                    preset: Some(materials::EmbossPreset::St28),
                    ..Default::default()
                }),
                ..MaterialEdit::default()
            },
            dry_run: false,
        };
        let cli = operate_with(Some(store.clone()), &request).expect("the CLI performs the edit");
        let cli_library = std::fs::read(store.library_path()).expect("the edited library");
        let cli_backup = std::fs::read(store.root().join("library.json.bak")).expect("the backup");
        assert_eq!(cli_backup, initial, "the old bytes are kept");

        std::fs::remove_file(store.root().join("library.json.bak")).expect("remove the backup");
        std::fs::write(store.library_path(), &initial).expect("restore the initial library");
        let session = crate::scene_build::empty_session().expect("an empty session");
        let server = mcp::CommandServer::new(std::sync::Arc::new(std::sync::Mutex::new(session)), None, None)
            .with_workshop(materials::Workshop::new(Some(store.clone())));
        let answer = server.materials(&request);
        assert!(!answer.failed(), "the MCP tool performs the edit: {:?}", answer.body());
        let mcp = serde_json::to_string_pretty(answer.body()).expect("the MCP answer prints as JSON");
        assert_eq!(cli, mcp, "CLI and MCP answer one body");
        assert_eq!(std::fs::read(store.library_path()).expect("the edited library"), cli_library);
        assert_eq!(std::fs::read(store.root().join("library.json.bak")).expect("the backup"), cli_backup);
        let record = store.read().expect("the library reads").get(id(1)).cloned().expect("the record");
        assert_eq!(
            record.base().and_then(materials::Base::decor).map(materials::Decor::width),
            Some(units::Length::from_millimetres(900).expect("a length"))
        );
        assert_eq!(record.emboss().and_then(|emboss| emboss.kind().preset()), Some(materials::EmbossPreset::St28));

        // A dry run from either door validates the same request and writes nothing.
        let dry = materials::MaterialRequest::Create {
            id: Some(2),
            name: "Pine".to_owned(),
            kind: materials::MaterialKind::Surface,
            group: None,
            edit: MaterialEdit { roughness: Some(0.7), ..MaterialEdit::default() },
            dry_run: true,
        };
        let cli_dry = operate_with(Some(store.clone()), &dry).expect("dry run");
        let answer = server.materials(&dry);
        assert!(!answer.failed());
        assert_eq!(cli_dry, serde_json::to_string_pretty(answer.body()).expect("json"));
        assert!(cli_dry.contains("nothing_written"));
        assert!(store.read().expect("library").get(id(2)).is_none());
    }

    #[test]
    fn the_mcp_material_tool_refuses_an_unknown_action_and_offers_a_preview_no_device_sentence() {
        let store = workspace("cli-materials-mcp-refusals");
        let session = crate::scene_build::empty_session().expect("an empty session");
        let server = mcp::CommandServer::new(std::sync::Arc::new(std::sync::Mutex::new(session)), None, None)
            .with_workshop(materials::Workshop::new(Some(store)));
        let tools = mcp::tools::headless_definitions();
        assert!(tools.iter().any(|tool| tool.name == mcp::TOOL_MATERIALS));
        let bad = materials::MaterialRequest::Edit {
            id: 1,
            edit: MaterialEdit { roughness: Some(1.5), ..MaterialEdit::default() },
            dry_run: false,
        };
        let refusal = server.materials(&bad);
        assert!(refusal.failed());
        assert!(
            refusal.body()["error"].as_str().is_some_and(|sentence| sentence.contains("base roughness")),
            "{:?}",
            refusal.body()
        );
        let preview = server.materials(&materials::MaterialRequest::Preview {
            id: 1,
            width: Some(120),
            height: Some(90),
            samples: Some(2),
        });
        assert!(preview.failed(), "a server with no device refuses the preview with a sentence");
        assert!(preview.body()["error"].as_str().is_some_and(|sentence| sentence.contains("no device")));
    }

    #[test]
    fn the_finish_channel_flags_parse_and_validate_by_name() {
        let parse =
            |line: &[&str]| super::super::parse(&line.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>());
        let command = parse(&[
            "materials",
            "edit",
            "7",
            "--subsurface",
            "0.4",
            "--subsurface-radius-mm",
            "3.5",
            "--anisotropy",
            "0.6",
            "--dispersion",
            "0.05",
            "--coat-anisotropy",
            "0.3",
        ])
        .expect("the finish flags parse");
        let super::super::Command::MaterialSet(args) = command else { panic!("edit parses as a set") };
        assert_eq!(args.edit.subsurface, Some(0.4));
        assert_eq!(args.edit.subsurface_radius.map(|length| length.micrometres()), Some(3_500));
        assert_eq!(args.edit.anisotropy, Some(0.6));
        assert_eq!(args.edit.dispersion, Some(0.05));
        assert_eq!(args.edit.coat_anisotropy, Some(0.3));
        let error = parse(&["materials", "edit", "7", "--subsurface-radius-mm", "dark"]).expect_err("not a length");
        assert!(error.to_string().contains("--subsurface-radius-mm"), "{error}");
        let base = materials::Base::matte([0.5; 3]).expect("a board");
        let bad = materials::MaterialEdit { dispersion: Some(0.75), ..materials::MaterialEdit::default() };
        let refusal =
            bad.apply(&materials::Material::of_base(id(1), "Oak", base).expect("a record")).expect_err("too high");
        assert!(refusal.to_string().contains("base dispersion") && refusal.to_string().contains("0.5"), "{refusal}");
    }
}
