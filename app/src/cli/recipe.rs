//! A recipe: one command per line, one batch, one undo entry, one write.
//!
//! A recipe is JSON Lines — one object per line, `{"command": <id>, "params": {...}}` — because a
//! line is a step and a diff of two recipes reads as a diff of two runs (the same argument the order
//! package makes for its tables, ADR 0095). A line may also name what its command creates, with
//! `"as": <name>`, and a later line may then write `{"$ref": <name>}` where a command wants an id:
//! the reference is resolved as the batch runs, so a recipe that bands the panel it just made needs
//! no knowledge of the document's ids (J18). Nothing here mutates a document directly: every line is
//! a [`engine::BatchStep`] and the whole list is one [`engine::Session::batch`], so undo, the class
//! guard and the command's own validation stay the only door (`docs/domain/prototypes.md` §8). The
//! batch is the same operation a tool over the same commands calls, so the two answers cannot
//! disagree (ADR 0190, ADR 0198).
//!
//! A run is all or nothing and one undo entry: the batch plans the whole list on a copy of the
//! document and installs it in one piece, and the scene is written once, at the end, through
//! [`project::SceneFile`] and only when every line succeeded and `--dry-run` is absent. A failing
//! line reports its number and the command's own sentence, and writes nothing at all — a recipe that
//! half applied would be a scene nobody asked for.
//!
//! Changes when: the step shape grows a key, or a run stops being one undo entry.

use std::path::Path;

use engine::{BatchOptions, BatchReport, BatchStep, CommandError, CommandRegistry, ParamEcho, Session, StepOutcome};
use materials::{Library, Material};
use project::SceneFile;
use serde_json::{Map, Value};

use super::{CliError, RunArgs};

/// One line of a recipe, already read and checked: a command to dispatch, or a scene-local material
/// record that stands in front of the workshop library for this scene alone (U194).
#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// A command line dispatched into the one batch.
    Command {
        /// The line it came from, counting from one, so an error can name it.
        line: usize,
        /// The stable command id it dispatches.
        command: String,
        /// The parameters it hands that command; an empty object when the line omits them.
        params: Value,
        /// The name this line gives the node it creates, for a later line to refer to.
        name: Option<String>,
    },
    /// A material record the scene carries as its own (U194).
    Material {
        /// The line it came from, counting from one.
        line: usize,
        /// The validated record, in the shape `library.json` writes.
        record: Box<Material>,
    },
}

impl Step {
    /// The line of the recipe file this step came from.
    fn line(&self) -> usize {
        match self {
            Self::Command { line, .. } | Self::Material { line, .. } => *line,
        }
    }

    /// The engine step this line dispatches into the batch, or `None` for a material record.
    fn batch(&self) -> Option<BatchStep> {
        match self {
            Self::Command { command, params, name, .. } => {
                let step = BatchStep::new(command.clone(), params.clone());
                Some(match name {
                    Some(name) => step.named(name.clone()),
                    None => step,
                })
            }
            Self::Material { .. } => None,
        }
    }

    /// The command id of a command step, for a refusal sentence.
    fn command(&self) -> Option<&str> {
        match self {
            Self::Command { command, .. } => Some(command),
            Self::Material { .. } => None,
        }
    }
}

/// Runs a recipe against a saved scene and returns the lines to print.
///
/// The scene is read once, the commands run as one batch, and the document is written once: to
/// `--out` when the line names one, over the scene read otherwise. `--dry-run` plans the whole batch
/// without changing the document, so a recipe can be checked against a real document before it
/// changes a file. A `{"material": {…}}` line adds the record to the scene's own `materials`
/// section, which a render reads in front of the workshop library without editing it (U194).
pub fn perform(args: &RunArgs) -> Result<Vec<String>, CliError> {
    let scene = SceneFile::read(&args.scene).map_err(CliError::Scene)?;
    let settings = scene.settings();
    let extra = scene.extra().clone();
    let existing_materials = scene.materials().cloned();
    let mut session = session_of(scene.into_document())?;
    open_product(&mut session, args.product)?;
    let steps = parse(&read(&args.commands)?)?;
    if steps.is_empty() {
        if args.check_geometry {
            super::validate::ensure_geometry(&session)?;
        }
        return Ok(vec![format!("{}: the recipe holds no step, so nothing was written", args.commands.display())]);
    }
    let echoes = preflight(&steps)?;
    let batch: Vec<BatchStep> = steps.iter().filter_map(Step::batch).collect();
    let report = session.batch(&batch, BatchOptions::ALL_OR_NOTHING.dry_run(args.dry_run));
    if let Some((number, error)) = report.refusal() {
        return Err(dispatch_error(&steps, number, error));
    }
    let materials_value = recipe_materials(&steps, &existing_materials, &args.scene)?;
    let mut lines = performed(&steps, &report, &echoes, args.dry_run);
    let revision = session.project().revision().get();
    if args.check_geometry {
        // A dry run planned the batch on a copy; apply it in memory (nothing is written to disk) so
        // the geometry check sees the document the recipe would save (U190).
        if args.dry_run {
            let applied = session.batch(&batch, BatchOptions::ALL_OR_NOTHING);
            if let Some((number, error)) = applied.refusal() {
                return Err(dispatch_error(&steps, number, error));
            }
        }
        super::validate::ensure_geometry(&session)?;
    }
    if args.dry_run {
        lines.push(format!("dry run: {} steps, revision {revision}, nothing was written", steps.len()));
        return Ok(lines);
    }
    let target = args.out.as_deref().unwrap_or(args.scene.as_path());
    let mut file = SceneFile::new(session.project().clone()).with_settings(settings).with_extra(extra);
    if let Some(value) = materials_value {
        file = file.with_materials(value);
    }
    file.write(target).map_err(CliError::Scene)?;
    lines.push(format!("{} steps, revision {revision} -> {}", steps.len(), target.display()));
    Ok(lines)
}

/// The scene's material section after a recipe's material lines are folded in, or the section the
/// scene already carried when the recipe names none (U194).
fn recipe_materials(
    steps: &[Step],
    existing: &Option<Value>,
    scene_path: &std::path::Path,
) -> Result<Option<Value>, CliError> {
    let records: Vec<&Material> = steps
        .iter()
        .filter_map(|step| match step {
            Step::Material { record, .. } => Some(record.as_ref()),
            Step::Command { .. } => None,
        })
        .collect();
    if records.is_empty() {
        return Ok(existing.clone());
    }
    let mut library = match existing {
        Some(value) => materials::records_from_value(value).map_err(|error| {
            CliError::Material(format!("{}: the scene's `materials` section is refused: {error}", scene_path.display()))
        })?,
        None => Library::default(),
    };
    for record in records {
        library = library
            .with_record(record.clone())
            .map_err(|error| CliError::Recipe(format!("the recipe's material records are refused: {error}")))?;
    }
    let value = materials::records_to_value(&library).map_err(|error| CliError::Material(error.to_string()))?;
    Ok(Some(value))
}

/// Opens the session a headless run works in: the document, the default catalogue, the workshop's
/// render material library and the contact adapter, which is the same four the window gives a
/// scene (`docs/domain/scene-file.md` records that the file carries no catalogue, so a headless run
/// starts from the build's own).
///
/// `query` opens the same session, so a report and a recipe read one document in one way, and a
/// render material list reads the same merged library from every door (U178).
pub(super) fn session_of(document: model::Project) -> Result<Session, CliError> {
    let catalog = crate::scene_build::default_catalog().map_err(CliError::Catalog)?;
    let materials = workshop_catalog()?;
    Ok(Session::with_directory(document, catalog)
        .with_interior(workshop_interior())
        .with_materials(materials)
        .with_contact(crate::scene_build::contact_engine())
        .with_shapes(crate::contact_shapes::contact_shapes_engine()))
}

/// The workspace's interior asset library for a headless run, or the empty one when no folder is
/// there (N45).
fn workshop_interior() -> catalog::InteriorLibrary {
    if cfg!(test) {
        return catalog::InteriorLibrary::empty();
    }
    crate::settings_store::SettingsStore::for_workspace()
        .interior()
        .and_then(|store| store.read().ok())
        .unwrap_or_default()
}

/// The session without a render-material snapshot, for a command that installs its own workshop
/// library after reading it (the `render` line, which reports a refused library as a line rather
/// than failing the run).
pub(super) fn bare_session_of(document: model::Project) -> Result<Session, CliError> {
    let catalog = crate::scene_build::default_catalog().map_err(CliError::Catalog)?;
    Ok(Session::with_directory(document, catalog)
        .with_interior(workshop_interior())
        .with_contact(crate::scene_build::contact_engine())
        .with_shapes(crate::contact_shapes::contact_shapes_engine()))
}

/// The workshop's render-material catalog: the embedded standard set always and, outside a test
/// build, the workshop folder's own library when it is present. A refused library is the sentence
/// naming its file, never a silently empty list (U178).
fn workshop_catalog() -> Result<materials::Catalog, CliError> {
    let store = if cfg!(test) { None } else { crate::settings_store::SettingsStore::for_workspace().materials() };
    materials::Catalog::open(store.as_ref()).map_err(|error| CliError::Query(error.to_string()))
}

/// Opens the product the recipe builds in.
///
/// Opening a piece is how a person selects the workspace, and it is session state, not a command: the
/// window opens what the person double-clicks. A headless run has no person, so `--product` names
/// one and a scene with exactly one product opens it — one product is no guess. A scene with several
/// and no flag leaves the workspace closed; the steps still write where their own parameters name,
/// because a command is not gated by the open piece (ADR 0098, ADR 0226). The open itself is
/// [`Session::open_named_product`], the same call the tool surface makes for its `product` field, so
/// both doors refuse an id that is not a product in one sentence (ADR 0212).
pub(super) fn open_product(session: &mut Session, product: Option<model::Id>) -> Result<(), CliError> {
    let chosen = match product {
        Some(id) => Some(id),
        None => match session.project().products().as_slice() {
            [only] => Some(*only),
            _ => None,
        },
    };
    match chosen {
        Some(id) => session.open_named_product(id).map_err(|refusal| CliError::Recipe(refusal.to_string())),
        None => Ok(()),
    }
}

/// Echoes every step's parsed parameters with the units their schema names, and refuses a value
/// past the scene's physical bound before the batch runs.
///
/// A unit refusal is a dispatch refusal, so it carries the line number and the command's own
/// sentence; an unknown command is refused by the same preflight instead of a batch report. Material
/// steps have no parameters to echo.
fn preflight(steps: &[Step]) -> Result<Vec<ParamEcho>, CliError> {
    let registry = CommandRegistry::new();
    let mut echoes = Vec::with_capacity(steps.len());
    for step in steps {
        let Step::Command { line, command, params, .. } = step else {
            continue;
        };
        let spec = registry.get(command).ok_or_else(|| CliError::Dispatch {
            line: *line,
            command: command.clone(),
            error: CommandError::UnknownCommand { id: command.clone() },
        })?;
        let echo = spec.param_echo(params);
        if !echo.refusals.is_empty() {
            return Err(CliError::Dispatch {
                line: *line,
                command: command.clone(),
                error: CommandError::InvalidParams { command: spec.id(), message: echo.refusals.join("; ") },
            });
        }
        echoes.push(echo);
    }
    Ok(echoes)
}

/// The lines a run prints before its own last line: one per step that ran, numbered by the recipe's
/// own lines so the output of a recipe with blank lines still points at the file.
///
/// A dry run prints the unit echo before each step's outcome line: one line per parameter with the
/// unit its schema names, and a warning line when an aim point looks like millimetres written into
/// a micrometre field. A refused step is not printed: the refusal becomes the error the run fails
/// with.
fn performed(steps: &[Step], report: &BatchReport, echoes: &[ParamEcho], dry_run: bool) -> Vec<String> {
    let mut lines = Vec::new();
    let mut index = 0usize;
    for step in steps {
        match step {
            Step::Command { line, command, .. } => {
                let source = report.steps().get(index);
                let echo = echoes.get(index);
                index += 1;
                if dry_run && let Some(echo) = echo {
                    for line_text in &echo.lines {
                        lines.push(format!("{line}: {command} {}", line_text.text));
                    }
                    for warning in &echo.warnings {
                        lines.push(format!("{line}: {command} warning: {warning}"));
                    }
                }
                let Some(source) = source else {
                    continue;
                };
                let StepOutcome::Ran(outcome) = source.outcome() else {
                    continue;
                };
                lines.push(match outcome.created_id() {
                    Some(id) => format!("{line}: {} created {id}", source.command()),
                    None => format!("{line}: {} ok", source.command()),
                });
                for warning in outcome.warnings() {
                    lines.push(format!(
                        "{line}: {} warning {}: {}",
                        source.command(),
                        warning.code.id(),
                        warning.message.with(text::Lang::En, &warning.args)
                    ));
                }
            }
            Step::Material { line, record } => {
                let outcome = if dry_run { "would override" } else { "overrides" };
                lines.push(format!("{line}: {} (`{}`) {outcome} the scene's record", record.id(), record.name()));
            }
        }
    }
    lines
}

/// The error a refused batch fails the run with: the recipe line, the command and its own sentence.
///
/// A batch is one answer, so the run stops at the first refusal; the report is what says what the
/// applied steps would have been, and the command line writes none of it.
fn dispatch_error(steps: &[Step], number: usize, error: &engine::CommandError) -> CliError {
    let commands: Vec<&Step> = steps.iter().filter(|step| step.command().is_some()).collect();
    match commands.get(number.saturating_sub(1)) {
        Some(step) => CliError::Dispatch {
            line: step.line(),
            command: step.command().unwrap_or("").to_owned(),
            error: error.clone(),
        },
        None => CliError::Recipe(format!("step {number} refused: {error}")),
    }
}

/// Reads the recipe file, naming it when it cannot be read.
fn read(path: &Path) -> Result<String, CliError> {
    std::fs::read_to_string(path).map_err(|error| CliError::Recipe(format!("cannot read {}: {error}", path.display())))
}

/// Reads every step of a recipe, naming the line that is not one.
///
/// A blank line is skipped so a recipe can be laid out in groups. Every other line is one JSON
/// object with `command` and, optionally, `params` and `as`; any other key is refused rather than
/// ignored, because a misspelt `param` would otherwise run the command with no parameters at all.
fn parse(text: &str) -> Result<Vec<Step>, CliError> {
    let mut steps = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let number = index.saturating_add(1);
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line)
            .map_err(|error| CliError::Recipe(format!("line {number}: not JSON: {error}")))?;
        let Value::Object(object) = value else {
            return Err(CliError::Recipe(format!("line {number}: a step is one JSON object, not {}", kind(&value))));
        };
        steps.push(step(number, object)?);
    }
    Ok(steps)
}

/// Reads one step out of the object a line held.
///
/// A line naming `material` is a scene-local material record in the shape `library.json` writes
/// (U194) and names nothing else; any other line is one command step with `command`, optional
/// `params` and optional `as`, and any other key is refused rather than ignored, because a
/// misspelt `param` would otherwise run the command with no parameters at all.
fn step(number: usize, object: Map<String, Value>) -> Result<Step, CliError> {
    if let Some(value) = object.get("material").cloned() {
        if object.len() != 1 {
            return Err(CliError::Recipe(format!(
                "line {number}: a material step names only `material`, not other keys"
            )));
        }
        let record = materials::record_from_value(value)
            .map_err(|error| CliError::Recipe(format!("line {number}: the material record is refused: {error}")))?;
        return Ok(Step::Material { line: number, record: Box::new(record) });
    }
    for key in object.keys() {
        if key != "command" && key != "params" && key != "as" {
            return Err(CliError::Recipe(format!(
                "line {number}: `{key}` is not a step key; a step names `command`, `params` and `as`"
            )));
        }
    }
    let command = match object.get("command") {
        Some(Value::String(id)) if !id.trim().is_empty() => id.clone(),
        Some(other) => {
            return Err(CliError::Recipe(format!("line {number}: `command` is a command id, not {}", kind(other))));
        }
        None => return Err(CliError::Recipe(format!("line {number}: the step names no `command`"))),
    };
    let params = match object.get("params") {
        None => Value::Object(Map::new()),
        Some(Value::Object(params)) => Value::Object(params.clone()),
        Some(other) => {
            return Err(CliError::Recipe(format!("line {number}: `params` is one JSON object, not {}", kind(other))));
        }
    };
    let name = match object.get("as") {
        None => None,
        Some(Value::String(name)) if !name.trim().is_empty() => Some(name.clone()),
        Some(Value::String(_)) => {
            return Err(CliError::Recipe(format!("line {number}: `as` names nothing: the name is blank")));
        }
        Some(other) => {
            return Err(CliError::Recipe(format!("line {number}: `as` is a step's name, not {}", kind(other))));
        }
    };
    Ok(Step::Command { line: number, command, params, name })
}

/// What a JSON value is, for a sentence that says what was written instead.
const fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a flag",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use model::{ClassCode, Envelope, Id, Placement};
    use testkit::{millimetres, sample_project, scratch_dir};
    use units::Length;

    use super::*;

    /// One recipe line that creates a panel under `parent`.
    fn panel_line(parent: Id, name: &str) -> String {
        serde_json::json!({
            "command": "panel.create",
            "params": {
                "parent": parent.get(),
                "name": name,
                "nominal_size": {"length": 700_000, "width": 500_000},
                "material": "1-1",
                "placement": {"translation": [0, 0, 0], "rotation": [0, 0, 0, 1]},
            }
        })
        .to_string()
    }

    /// The same line under the name a later line refers to what it creates by.
    fn named_panel_line(parent: Id, name: &str, alias: &str) -> String {
        let mut line: serde_json::Value = serde_json::from_str(&panel_line(parent, name)).expect("a step object");
        if let Some(object) = line.as_object_mut() {
            object.insert("as".to_owned(), serde_json::json!(alias));
        }
        line.to_string()
    }

    /// One recipe line that renames a node without creating anything.
    fn rename_line(id: Id) -> String {
        format!(r#"{{"command":"node.rename","params":{{"node":{},"name":"Frame"}}}}"#, id.get())
    }

    /// The recipe most tests run: two creations and one edit, three lines in all.
    fn recipe(parent: Id) -> String {
        format!("{}\n\n{}\n{}\n", panel_line(parent, "Side"), panel_line(parent, "Shelf"), rename_line(parent))
    }

    /// A saved scene with one product, and the scene's path with the root's and the product's ids.
    fn saved(directory: &Path) -> (std::path::PathBuf, Id, Id) {
        let mut project = sample_project();
        let root = project.root().id();
        let envelope = Envelope::new(millimetres(600), millimetres(560), millimetres(720)).expect("a valid box");
        let product = project
            .add_product(root, "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("a product beside the sample nodes");
        let path = directory.join("cabinet.z3l");
        SceneFile::new(project).write(&path).expect("the fixture scene is saved");
        (path, root, product)
    }

    /// The words a test passes, without the program name.
    fn words(line: &[&str]) -> Vec<String> {
        line.iter().map(|word| (*word).to_owned()).collect()
    }

    /// The panels a container holds.
    fn children(project: &model::Project, container: Id) -> usize {
        project.container(container).map_or(0, |container| container.children().len())
    }

    #[test]
    fn an_id_that_is_not_a_product_is_refused_in_one_sentence() {
        // The headless door names a product with a flag and the tool surface with a field; both
        // print the engine's one sentence when the id is not a product (ADR 0098, ADR 0212).
        let directory = scratch_dir("cli-recipe-no-product");
        let (_path, root, product) = saved(&directory);
        let scene = SceneFile::read(&directory.join("cabinet.z3l")).expect("the fixture reads");
        let mut session = session_of(scene.into_document()).expect("a session");

        let refusal = open_product(&mut session, Some(root)).expect_err("the root is not a product");
        assert!(
            refusal.to_string().contains(&format!("no product has id {root}; name a product of the scene")),
            "the sentence names the id: {refusal}"
        );
        assert_eq!(session.active_product(), None, "a refusal opens nothing");

        open_product(&mut session, Some(product)).expect("the fixture holds its product");
        assert_eq!(session.active_product(), Some(product));
        open_product(&mut session, None).expect("a scene with one product opens it without the flag");
        assert_eq!(session.active_product(), Some(product));
    }

    #[test]
    fn a_three_line_recipe_builds_the_scene_in_one_undo_entry() {
        let directory = scratch_dir("cli-recipe-group");
        let (path, _root, product) = saved(&directory);
        let recipe_path = directory.join("build.jsonl");
        std::fs::write(&recipe_path, recipe(product)).expect("the recipe is written");
        let command = crate::cli::parse(&words(&[
            "run",
            &path.display().to_string(),
            "--commands",
            &recipe_path.display().to_string(),
        ]))
        .expect("the line parses");
        let crate::cli::Command::Run(args) = command else {
            panic!("the line names a run");
        };
        let lines = perform(&args).expect("the recipe runs");
        let steps: Vec<&String> = lines.iter().filter(|line| !line.contains(" warning ")).collect();
        assert_eq!(steps.len(), 4, "one line per step and one for the write: {lines:?}");
        assert!(steps.first().is_some_and(|line| line.starts_with("1: panel.create")), "{lines:?}");
        assert!(
            steps.get(1).is_some_and(|line| line.starts_with("3: panel.create")),
            "the blank line keeps the recipe's own numbering: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line.contains("warning body_overlap")),
            "a landed overlap warning is printed beside its step: {lines:?}"
        );

        let written = SceneFile::read(&path).expect("the scene is written back");
        let project = written.document();
        assert_eq!(children(project, product), 2, "two panels were created under the product");
        assert_eq!(project.container(product).map(model::Container::name), Some("Frame"), "the rename happened");
    }

    #[test]
    fn the_whole_recipe_is_one_undo_entry() {
        let directory = scratch_dir("cli-recipe-undo");
        let (_path, _root, product) = saved(&directory);
        let scene = SceneFile::read(&directory.join("cabinet.z3l")).expect("the fixture reads");
        let mut session = session_of(scene.into_document()).expect("a session");
        open_product(&mut session, Some(product)).expect("the fixture holds its product");
        let steps = parse(&recipe(product)).expect("the recipe parses");
        let batch: Vec<BatchStep> = steps.iter().filter_map(Step::batch).collect();
        let report = session.batch(&batch, BatchOptions::ALL_OR_NOTHING);
        assert_eq!(report.effect(), engine::BatchEffect::Landed, "the whole recipe is one batch");
        assert_eq!(report.steps().len(), 3);
        assert_eq!(children(session.project(), product), 2, "both panels are there before the undo");
        session.undo().expect("one undo entry covers the whole recipe");
        assert_eq!(children(session.project(), product), 0, "one undo removes both panels");
        assert!(!session.can_undo(), "the recipe left exactly one entry");
    }

    #[test]
    fn a_dry_run_leaves_the_file_untouched() {
        let directory = scratch_dir("cli-recipe-dry");
        let (path, _root, product) = saved(&directory);
        let before = std::fs::read(&path).expect("the fixture reads");
        let recipe_path = directory.join("build.jsonl");
        std::fs::write(&recipe_path, recipe(product)).expect("the recipe is written");
        let args = RunArgs {
            scene: path.clone(),
            commands: recipe_path,
            out: None,
            product: None,
            dry_run: true,
            check_geometry: true,
        };
        let lines = perform(&args).expect("the recipe runs");
        assert!(lines.last().is_some_and(|line| line.starts_with("dry run: 3 steps")), "{lines:?}");
        assert_eq!(std::fs::read(&path).expect("the fixture still reads"), before, "nothing was written");
    }

    #[test]
    fn an_out_path_is_written_instead_of_the_scene_read() {
        let directory = scratch_dir("cli-recipe-out");
        let (path, _root, product) = saved(&directory);
        let before = std::fs::read(&path).expect("the fixture reads");
        let recipe_path = directory.join("build.jsonl");
        std::fs::write(&recipe_path, recipe(product)).expect("the recipe is written");
        let out = directory.join("built.z3l");
        let args = RunArgs {
            scene: path.clone(),
            commands: recipe_path,
            out: Some(out.clone()),
            product: None,
            dry_run: false,
            check_geometry: true,
        };
        perform(&args).expect("the recipe runs");
        assert_eq!(std::fs::read(&path).expect("the scene still reads"), before, "the input is untouched");
        let built = SceneFile::read(&out).expect("the result is a scene");
        assert_eq!(children(built.document(), product), 2);
    }

    #[test]
    fn a_failing_step_names_its_line_and_writes_nothing() {
        let directory = scratch_dir("cli-recipe-fail");
        let (path, _root, product) = saved(&directory);
        let before = std::fs::read(&path).expect("the fixture reads");
        let recipe_path = directory.join("build.jsonl");
        let missing = Id::new(9_999).expect("an id");
        let text = format!("{}\n{}\n", panel_line(product, "Side"), panel_line(missing, "Ghost"));
        std::fs::write(&recipe_path, text).expect("the recipe is written");
        let args = RunArgs {
            scene: path.clone(),
            commands: recipe_path,
            out: None,
            product: None,
            dry_run: false,
            check_geometry: true,
        };
        let error = perform(&args).expect_err("the second step cannot land");
        let message = error.to_string();
        assert!(
            message.starts_with("line 2 `panel.create`:"),
            "the sentence names the line and the command: {message}"
        );
        assert_eq!(std::fs::read(&path).expect("the scene still reads"), before, "nothing was written");
    }

    #[test]
    fn a_recipe_whose_result_cannot_build_refuses_with_the_node_id_and_writes_nothing() {
        let directory = scratch_dir("cli-recipe-geometry");
        let mut project = model::testing::sample_project();
        let panel = Id::new(2).expect("panel id");
        let rect =
            model::PanelRect::new(millimetres(20), millimetres(20), millimetres(50), millimetres(40)).expect("rect");
        let machining = project
            .add_cutout(panel, model::CutoutShape::Rectangle(rect), model::CutoutDepth::Through, model::FaceSide::A)
            .expect("cutout");
        let kind = model::EdgeProfileKind::Roundover { top_radius: millimetres(3), bottom_radius: Length::ZERO };
        let profile = model::EdgeProfile::new(model::ProfileTarget::Cutout { machining }, kind).expect("profile");
        project.set_panel_profile(panel, profile).expect("the document accepts it");
        let path = directory.join("bad.z3l");
        SceneFile::new(project).write(&path).expect("the scene writes");
        let recipe_path = directory.join("rename.jsonl");
        std::fs::write(&recipe_path, format!("{}\n", rename_line(panel))).expect("the recipe writes");
        let before = std::fs::read(&path).expect("the scene reads");
        let out = directory.join("written.z3l");
        let args = RunArgs {
            scene: path.clone(),
            commands: recipe_path.clone(),
            out: Some(out.clone()),
            product: None,
            dry_run: false,
            check_geometry: true,
        };
        let error = perform(&args).expect_err("the unbuildable panel fails the run");
        let message = error.to_string();
        assert!(message.contains("node 2") && message.contains("cutout"), "{message}");
        assert_eq!(std::fs::read(&path).expect("the scene reads"), before, "the input is untouched");
        assert!(!out.exists(), "nothing is written when the geometry check fails");

        // `--no-check` writes the result, and so does a dry run's geometry check fail.
        let skipped = RunArgs { check_geometry: false, ..args.clone() };
        perform(&skipped).expect("checking can be switched off");
        assert!(out.is_file(), "the unchecked run wrote its result");
        let dry = RunArgs { dry_run: true, out: None, ..args };
        let error = perform(&dry).expect_err("a dry run checks the geometry it planned");
        assert!(error.to_string().contains("node 2"), "{error}");
    }

    #[test]
    fn a_recipe_bands_the_panel_an_earlier_line_named() {
        let directory = scratch_dir("cli-recipe-reference");
        let (path, _root, product) = saved(&directory);
        let recipe_path = directory.join("build.jsonl");
        let banding = concat!(
            r#"{"command":"panel.edge_banding.set","params":{"panel":{"$ref":"side"},"#,
            r#""edge":1,"material":"1-101","included_in_size":true}}"#
        );
        std::fs::write(&recipe_path, format!("{}\n{banding}\n", named_panel_line(product, "Side", "side")))
            .expect("the recipe is written");
        let args = RunArgs {
            scene: path.clone(),
            commands: recipe_path,
            out: None,
            product: None,
            dry_run: false,
            check_geometry: true,
        };
        let lines = perform(&args).expect("the recipe runs");
        let steps: Vec<&String> = lines.iter().filter(|line| !line.contains(" warning ")).collect();
        assert!(
            steps.first().is_some_and(|line| line.starts_with("1: panel.create created")),
            "the first line names the id it created: {lines:?}"
        );
        assert!(steps.get(1).is_some_and(|line| line.as_str() == "2: panel.edge_banding.set ok"), "{lines:?}");

        let written = SceneFile::read(&path).expect("the scene is written back");
        let project = written.document();
        let panel = project
            .container(product)
            .and_then(|container| container.children().first().map(model::Node::id))
            .expect("the line created one panel under the product");
        assert_eq!(
            project.panel(panel).map(|panel| panel.edge_banding().len()),
            Some(1),
            "the band landed on the panel the name stood for"
        );
        let saved = std::fs::read(&path).expect("the scene still reads");
        assert!(!saved.windows(4).any(|window| window == b"$ref"), "a saved scene holds ids, not references");
    }

    #[test]
    fn a_dry_run_echoes_units_and_warns_about_a_misplaced_aim_point() {
        let directory = scratch_dir("cli-recipe-echo");
        let path = directory.join("scene.z3l");
        SceneFile::new(sample_project()).write(&path).expect("the sample scene is saved");
        let before = std::fs::read(&path).expect("the scene reads");
        let recipe_path = directory.join("camera.jsonl");
        let text = format!(
            "{}\n{}\n",
            r#"{"command":"camera.create","params":{"parent":1,"name":"Camera","placement":{"translation":[0,-2300,1600],"rotation":[0,0,0,1]},"projection":{"kind":"perspective","fov_y":50000}}}"#,
            r#"{"command":"camera.aim.set","params":{"camera":5,"target":[2300,4300,1550]}}"#
        );
        std::fs::write(&recipe_path, text).expect("the recipe is written");
        let args = RunArgs {
            scene: path.clone(),
            commands: recipe_path,
            out: None,
            product: None,
            dry_run: true,
            check_geometry: false,
        };
        let lines = perform(&args).expect("the dry run plans the recipe");
        assert!(
            lines.iter().any(
                |line| line.starts_with("1: camera.create placement.translation = [0,-2300,1600] mm (millimetres;")
            ),
            "the placement translation names millimetres: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line.starts_with("1: camera.create projection.fov_y = 50000 millidegrees (50°)")),
            "the field of view names millidegrees: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line
                .starts_with("2: camera.aim.set target = [2300,4300,1550] µm (micrometres; 2.3, 4.3, 1.55 mm)")),
            "the aim target names micrometres and its millimetre reading: {lines:?}"
        );
        let warning = lines
            .iter()
            .find(|line| line.starts_with("2: camera.aim.set warning:"))
            .expect("the misplaced aim point is reported");
        assert!(
            warning.contains("1000×") && warning.contains("millimetres") && warning.contains("micrometres"),
            "{warning}"
        );
        assert!(lines.last().is_some_and(|line| line.starts_with("dry run: 2 steps")), "{lines:?}");
        assert_eq!(std::fs::read(&path).expect("the scene still reads"), before, "a dry run writes nothing");
    }

    #[test]
    fn a_dry_run_refuses_a_value_past_the_scene_bound_with_both_unit_names() {
        let directory = scratch_dir("cli-recipe-bound");
        let path = directory.join("scene.z3l");
        SceneFile::new(sample_project()).write(&path).expect("the sample scene is saved");
        let before = std::fs::read(&path).expect("the scene reads");
        let recipe_path = directory.join("place.jsonl");
        std::fs::write(
            &recipe_path,
            r#"{"command":"node.placement.set","params":{"node":2,"placement":{"translation":[2300000,4300000,1550000],"rotation":[0,0,0,1]}}}"#,
        )
        .expect("the recipe is written");
        let args = RunArgs {
            scene: path.clone(),
            commands: recipe_path,
            out: None,
            product: None,
            dry_run: true,
            check_geometry: false,
        };
        let error = perform(&args).expect_err("a translation past 1 km is refused");
        let text = error.to_string();
        assert!(text.contains("line 1 `node.placement.set`"), "{text}");
        assert!(text.contains("2300000") && text.contains("millimetres") && text.contains("micrometres"), "{text}");
        assert_eq!(std::fs::read(&path).expect("the scene still reads"), before, "nothing was written");
    }

    #[test]
    fn a_dry_run_refuses_a_light_face_written_in_millimetres() {
        let directory = scratch_dir("cli-recipe-light-unit");
        let path = directory.join("scene.z3l");
        SceneFile::new(sample_project()).write(&path).expect("the sample scene is saved");
        let recipe_path = directory.join("light.jsonl");
        std::fs::write(
            &recipe_path,
            r#"{"command":"light.params.set","params":{"light":6,"kind":"area","color":[1,1,1],"intensity":40,"size":{"width":1200,"height":1400}}}"#,
        )
        .expect("the recipe is written");
        let args = RunArgs {
            scene: path,
            commands: recipe_path,
            out: None,
            product: None,
            dry_run: true,
            check_geometry: false,
        };
        let error = perform(&args).expect_err("a 1.2 mm face is refused");
        let text = error.to_string();
        assert!(text.contains("line 1 `light.params.set`"), "{text}");
        assert!(text.contains("1200") && text.contains("10000"), "{text}");
        assert!(text.contains("micrometres") && text.contains("millimetres"), "{text}");
    }

    #[test]
    fn a_line_that_is_not_a_step_names_its_line() {
        for (text, expected) in [
            (r#"{"param":{}}"#, "is not a step key"),
            (r#"{"command":"node.rename","param":{}}"#, "is not a step key"),
            (r#"{"command":7}"#, "`command` is a command id"),
            (r#"{"command":"node.rename","params":[]}"#, "`params` is one JSON object"),
            (r#"{"command":"node.rename","as":7}"#, "`as` is a step's name"),
            (r#"{"command":"node.rename","as":"  "}"#, "`as` names nothing"),
            ("[]", "a step is one JSON object"),
            ("not json", "not JSON"),
        ] {
            let error = parse(text).expect_err("the line is not a step");
            let message = error.to_string();
            assert!(message.starts_with("line 1:"), "{message}");
            assert!(message.contains(expected), "`{expected}` is missing from: {message}");
        }
    }

    #[test]
    fn a_blank_line_is_skipped_and_keeps_the_numbering() {
        let id = Id::new(1).expect("an id");
        let steps = parse(&format!("\n  \n{}\n", rename_line(id))).expect("one step");
        assert_eq!(steps.len(), 1);
        assert_eq!(steps.first().map(Step::line), Some(3), "the step keeps the line it came from");
        assert!(parse("").expect("an empty recipe parses").is_empty(), "an empty recipe holds no step");
    }

    #[test]
    fn a_run_without_a_recipe_names_the_missing_flag() {
        let error = crate::cli::parse(&words(&["run", "scene.z3l"])).expect_err("`--commands` is required");
        assert!(error.to_string().contains("--commands"), "{error}");
    }

    #[test]
    fn a_material_line_writes_the_scenes_own_record_and_keeps_it_across_another_recipe() {
        let directory = scratch_dir("cli-recipe-material");
        let (path, _root, product) = saved(&directory);
        let recipe_path = directory.join("look.jsonl");
        let material = serde_json::json!({
            "id": 1,
            "name": "Scene oak",
            "base": { "colour": [0.5, 0.4, 0.3], "roughness": 0.35 }
        });
        std::fs::write(
            &recipe_path,
            format!("{}\n{}\n", panel_line(product, "Side"), serde_json::json!({"material": material})),
        )
        .expect("the recipe is written");
        let out = directory.join("look.z3l");
        let args = RunArgs {
            scene: path.clone(),
            commands: recipe_path.clone(),
            out: Some(out.clone()),
            product: None,
            dry_run: false,
            check_geometry: false,
        };
        let lines = perform(&args).expect("the recipe runs");
        assert!(
            lines.iter().any(|line| line.starts_with("2: material 1 (`Scene oak`) overrides")),
            "the material line is echoed by its line number: {lines:?}"
        );
        let written = SceneFile::read(&out).expect("the scene reads");
        let records = materials::records_from_value(written.materials().expect("the section is written"))
            .expect("the records read back");
        let record = records.get(materials::MaterialId::new(1).expect("an id")).expect("the record");
        assert_eq!(record.name(), "Scene oak");
        assert_eq!(record.base().map(materials::Base::roughness), Some(0.35));

        // A second recipe over the written scene keeps the section it did not touch.
        let rename_path = directory.join("rename.jsonl");
        let panel = written
            .document()
            .node_entries()
            .into_iter()
            .find(|entry| entry.parent == product)
            .map(|entry| entry.id)
            .expect("the created panel");
        std::fs::write(&rename_path, format!("{}\n", rename_line(panel))).expect("the recipe writes");
        let again = RunArgs {
            scene: out.clone(),
            commands: rename_path,
            out: None,
            product: None,
            dry_run: false,
            check_geometry: false,
        };
        perform(&again).expect("the rename runs");
        let rewritten = SceneFile::read(&out).expect("the scene reads");
        assert_eq!(rewritten.materials(), written.materials(), "a recipe that names no material keeps the section");
    }

    #[test]
    fn a_material_line_is_dry_run_and_validated_like_a_command() {
        let directory = scratch_dir("cli-recipe-material-refusal");
        let (path, _root, _product) = saved(&directory);
        let before = std::fs::read(&path).expect("the scene reads");
        let recipe_path = directory.join("look.jsonl");
        let good = serde_json::json!({
            "material": { "id": 1, "name": "Scene oak", "base": { "colour": [0.5, 0.4, 0.3], "roughness": 0.35 } }
        });
        std::fs::write(&recipe_path, format!("{}\n", good)).expect("the recipe is written");
        let args = RunArgs {
            scene: path.clone(),
            commands: recipe_path.clone(),
            out: None,
            product: None,
            dry_run: true,
            check_geometry: false,
        };
        let lines = perform(&args).expect("the dry run runs");
        assert!(lines.iter().any(|line| line.contains("would override")), "{lines:?}");
        assert_eq!(std::fs::read(&path).expect("the scene still reads"), before, "nothing was written");

        for (line, expected) in [
            (
                serde_json::json!({"material": {"id": 1, "name": "Oak", "shininess": 4}}).to_string(),
                "the material record is refused",
            ),
            (
                serde_json::json!({"material": {"id": 1, "name": "Oak", "base": {"colour": [0.5, 0.4, 0.3], "roughness": 2.0}}}).to_string(),
                "base roughness",
            ),
            (
                serde_json::json!({"material": {"id": 1, "name": "Oak"}, "command": "node.rename"}).to_string(),
                "names only `material`",
            ),
        ] {
            std::fs::write(&recipe_path, format!("{line}\n")).expect("the recipe writes");
            let error = perform(&args).expect_err("the record is refused");
            let message = error.to_string();
            assert!(message.starts_with("line 1:"), "{message}");
            assert!(message.contains(expected), "`{expected}` is missing from: {message}");
        }
    }
}
