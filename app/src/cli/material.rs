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

use materials::{Catalog, Library, Store};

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
    let store = store.ok_or_else(|| {
        CliError::Material("this build has no workshop folder, so the material library cannot be edited".to_owned())
    })?;
    let catalog = Catalog::open(Some(store)).map_err(|error| CliError::Material(error.to_string()))?;
    let id = materials::MaterialId::new(args.id)
        .ok_or_else(|| CliError::Material("material 0 names no material; nothing was written".to_owned()))?;
    let Some(record) = catalog.get(id) else {
        return Err(CliError::Material(format!(
            "{id} is not in the workshop library {}; nothing was written",
            store.library_path().display()
        )));
    };
    match catalog.source_of(id).map(materials::LibraryInfo::kind) {
        Some(materials::LibraryKind::Workspace | materials::LibraryKind::Standard) => {}
        Some(materials::LibraryKind::External { path }) => {
            let file = Store::at(path).library_path();
            return Err(CliError::Material(format!(
                "{id} (`{}`) belongs to the external library {}, which is read-only; nothing was written",
                record.name(),
                file.display()
            )));
        }
        Some(materials::LibraryKind::Scene) | None => {
            return Err(CliError::Material(format!(
                "{id} is not in the workshop library {}; nothing was written",
                store.library_path().display()
            )));
        }
    }
    let edited = args
        .edit
        .apply(record)
        .map_err(|error| CliError::Material(format!("{id} (`{}`): {error}; nothing was written", record.name())))?;
    let workspace = catalog.workspace_library().ok_or_else(|| {
        CliError::Material(format!("{} holds no workshop library; nothing was written", store.library_path().display()))
    })?;
    let library = workspace.with_record(edited).map_err(|error| {
        CliError::Material(format!("{}: {error}; nothing was written", store.library_path().display()))
    })?;
    let channels = args.edit.channels().join(", ");
    if args.dry_run {
        let record = library
            .get(id)
            .map(materials::record_to_value)
            .transpose()
            .map_err(|error| CliError::Material(error.to_string()))?;
        let json = record
            .map(|value| serde_json::to_string(&value).map_err(|error| CliError::Material(error.to_string())))
            .transpose()?
            .unwrap_or_else(|| "null".to_owned());
        return Ok(format!(
            "dry run: {id} in {} would change {channels}; nothing was written\n{json}",
            store.library_path().display()
        ));
    }
    let edited_file = store.write_keeping_backup(&library).map_err(|error| CliError::Material(error.to_string()))?;
    // The readback comes from the file on disk, so it proves what a later run will read.
    let written = store.read().map_err(|error| CliError::Material(error.to_string()))?;
    let Some(written_record) = written.get(id) else {
        return Err(CliError::Material(format!("{id} was written but is not in {}", edited_file.library.display())));
    };
    let json = materials::record_to_value(written_record).map_err(|error| CliError::Material(error.to_string()))?;
    let json = serde_json::to_string(&json).map_err(|error| CliError::Material(error.to_string()))?;
    let mut lines =
        vec![format!("{id} `{}` in {}: changed {channels}", written_record.name(), edited_file.library.display())];
    if let Some(backup) = &edited_file.backup {
        lines.push(format!("backup: {}", backup.display()));
    }
    lines.push(json);
    Ok(lines.join("\n"))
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
}
