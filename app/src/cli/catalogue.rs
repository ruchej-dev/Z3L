//! `z3l catalogue list|read|create|edit`: the workshop's catalogue authored without a window (O46).
//!
//! Every verb goes through `catalog::Author`, the same validated operation the window card uses:
//! a write takes `FolderWriter`'s lock, validates the whole candidate directory with the reader's
//! rules and moves the package's revision once. The render library is loaded beside the directory
//! only to answer whether a material number it names exists; `catalog` itself stores ids and never
//! reads the library (ADR 0244). Output is the record's own `ItemWire` JSON, so `render_material`
//! and the property slugs are the same words the package file carries.

use std::collections::BTreeMap;
use std::path::Path;

use catalog::{
    Author, Catalogue, CatalogueSource, FolderSource, ItemWire, KindCode, PropertyCode, PropertyValue, Query,
    RecordFields, RecordOutcome, RecordRequest,
};
use materials::Catalog;
use model::{Appearance, MaterialRef};

use super::{CatalogueAction, CatalogueArgs, CliError};

/// Performs one `z3l catalogue list|read|create|edit` line in the workspace's own catalogue.
pub fn perform(args: &CatalogueArgs) -> Result<String, CliError> {
    let root = args
        .root
        .clone()
        .or_else(|| crate::settings_store::SettingsStore::for_workspace().catalogue_root())
        .unwrap_or_default();
    let store = if cfg!(test) { None } else { crate::settings_store::SettingsStore::for_workspace().materials() };
    let library = Catalog::open(store.as_ref()).map_err(|error| CliError::Catalog(error.to_string()))?;
    perform_with(&root, &library, &args.action)
}

/// The same request over an explicit catalogue folder and render library, for tests and the CLI.
pub(crate) fn perform_with(root: &Path, library: &Catalog, action: &CatalogueAction) -> Result<String, CliError> {
    let catalogue = FolderSource::at(root).snapshot().map_err(|error| CliError::Catalog(error.to_string()))?;
    let author = Author::at(root);
    let holds = |reference: MaterialRef| {
        materials::MaterialId::new(reference.get()).is_some_and(|id| library.get(id).is_some())
    };
    match action {
        CatalogueAction::List { kind, name, archived } => {
            let kind = kind.as_deref().map(|slug| resolve_kind(&catalogue, slug)).transpose()?;
            let query = Query { kind, text: name.clone().unwrap_or_default(), archived: *archived, ..Query::all() };
            let outcome = author
                .perform(&RecordRequest::List { query }, holds)
                .map_err(|error| CliError::Catalog(error.to_string()))?;
            let RecordOutcome::List(items) = outcome else {
                return Err(CliError::Catalog("a list answered no record list".to_owned()));
            };
            let wires = items.iter().map(|item| wire_of(&catalogue, item)).collect::<Result<Vec<_>, CliError>>()?;
            pretty_value(&serde_json::json!({ "count": wires.len(), "items": wires }))
        }
        CatalogueAction::Read { id } => {
            let outcome = author
                .perform(&RecordRequest::Read { id: *id }, holds)
                .map_err(|error| CliError::Catalog(error.to_string()))?;
            let RecordOutcome::Read(item) = outcome else {
                return Err(CliError::Catalog(format!("a read of `{id}` answered no record")));
            };
            pretty_item(&wire_of(&catalogue, &item)?)
        }
        CatalogueAction::Create { package, kind, name, slug, thickness, width, decor, material, finish, folder } => {
            let kind = resolve_kind(&catalogue, kind)?;
            let package = match package {
                Some(package) => package.clone(),
                None => {
                    let packages =
                        FolderSource::at(root).packages().map_err(|error| CliError::Catalog(error.to_string()))?;
                    match packages.as_slice() {
                        [only] => only.clone(),
                        [] => {
                            return Err(CliError::Catalog(
                                "the catalogue carries no package to create a record in".to_owned(),
                            ));
                        }
                        _ => {
                            return Err(CliError::Usage(format!(
                                "`catalogue create` needs `--package <name>`: the directory connects {}",
                                packages.join(", ")
                            )));
                        }
                    }
                }
            };
            let mut props = BTreeMap::new();
            if let Some(value) = thickness {
                set_prop(&catalogue, &mut props, "thickness", PropertyValue::Length(*value))?;
            }
            if let Some(value) = width {
                set_prop(&catalogue, &mut props, "width", PropertyValue::Length(*value))?;
            }
            if let Some(value) = decor {
                set_prop(&catalogue, &mut props, "color", PropertyValue::Text(value.clone()))?;
            }
            let folder = folder.as_deref().map(|slug| resolve_folder(&catalogue, slug)).transpose()?;
            let render_material = appearance_of(*material, *finish)?;
            let fields = RecordFields {
                name: name.clone(),
                slug: slug.clone().unwrap_or_else(|| slug_of(name)),
                folder,
                archived: false,
                props,
                render_material,
            };
            let outcome = author
                .perform(&RecordRequest::Create { package, kind, id: None, fields }, holds)
                .map_err(|error| CliError::Catalog(error.to_string()))?;
            let RecordOutcome::Written(item) = outcome else {
                return Err(CliError::Catalog("a create answered no written record".to_owned()));
            };
            pretty_item(&wire_of(&catalogue, &item)?)
        }
        CatalogueAction::Edit {
            id,
            name,
            slug,
            thickness,
            width,
            decor,
            material,
            finish,
            clear_finish,
            clear_appearance,
            folder,
            archived,
        } => {
            let existing =
                catalogue.item(*id).ok_or_else(|| CliError::Catalog(format!("item `{id}` is not in the catalogue")))?;
            let mut props = existing.props().clone();
            if let Some(value) = thickness {
                set_prop(&catalogue, &mut props, "thickness", PropertyValue::Length(*value))?;
            }
            if let Some(value) = width {
                set_prop(&catalogue, &mut props, "width", PropertyValue::Length(*value))?;
            }
            if let Some(value) = decor {
                set_prop(&catalogue, &mut props, "color", PropertyValue::Text(value.clone()))?;
            }
            let folder = match folder {
                Some(slug) => Some(resolve_folder(&catalogue, slug)?),
                None => existing.folder(),
            };
            let render_material =
                edited_appearance(existing.appearance(), *material, *finish, *clear_finish, *clear_appearance)?;
            let fields = RecordFields {
                name: name.clone().unwrap_or_else(|| existing.name().to_owned()),
                slug: slug.clone().unwrap_or_else(|| existing.slug().as_str().to_owned()),
                folder,
                archived: archived.unwrap_or_else(|| existing.is_archived()),
                props,
                render_material,
            };
            let outcome = author
                .perform(&RecordRequest::Edit { id: *id, fields }, holds)
                .map_err(|error| CliError::Catalog(error.to_string()))?;
            let RecordOutcome::Written(item) = outcome else {
                return Err(CliError::Catalog("an edit answered no written record".to_owned()));
            };
            pretty_item(&wire_of(&catalogue, &item)?)
        }
    }
}

/// The written form of one record, with the directory's own slugs for kind and properties.
fn wire_of(catalogue: &Catalogue, item: &catalog::NomenclatureItem) -> Result<ItemWire, CliError> {
    ItemWire::from_item(
        item,
        catalogue.kinds(),
        catalogue.properties(),
        catalogue.families(),
        catalogue.folders(),
        catalogue.units(),
    )
    .map_err(|error| CliError::Catalog(error.to_string()))
}

fn pretty_value(value: &serde_json::Value) -> Result<String, CliError> {
    serde_json::to_string_pretty(value).map_err(|error| CliError::Catalog(error.to_string()))
}

fn pretty_item(wire: &ItemWire) -> Result<String, CliError> {
    serde_json::to_string_pretty(wire).map_err(|error| CliError::Catalog(error.to_string()))
}

fn resolve_kind(catalogue: &Catalogue, slug: &str) -> Result<KindCode, CliError> {
    catalogue
        .kinds()
        .by_slug(slug)
        .map(|kind| kind.code())
        .ok_or_else(|| CliError::Catalog(format!("the catalogue declares no kind `{slug}`")))
}

fn resolve_folder(catalogue: &Catalogue, slug: &str) -> Result<catalog::FolderCode, CliError> {
    catalogue
        .folders()
        .by_slug(slug)
        .map(|folder| folder.code())
        .ok_or_else(|| CliError::Catalog(format!("the catalogue declares no folder `{slug}`")))
}

fn set_prop(
    catalogue: &Catalogue,
    props: &mut BTreeMap<PropertyCode, PropertyValue>,
    slug: &str,
    value: PropertyValue,
) -> Result<(), CliError> {
    let row = catalogue
        .properties()
        .by_slug(slug)
        .ok_or_else(|| CliError::Catalog(format!("the catalogue declares no `{slug}` property")))?;
    props.insert(row.code(), value);
    Ok(())
}

fn appearance_of(base: Option<MaterialRef>, finish: Option<MaterialRef>) -> Result<Option<Appearance>, CliError> {
    match (base, finish) {
        (None, None) => Ok(None),
        (Some(base), finish) => Ok(Some(Appearance::new(base, finish))),
        (None, Some(_)) => {
            Err(CliError::Usage("a render finish needs a base: name one with `--render-material <id>`".to_owned()))
        }
    }
}

fn edited_appearance(
    current: Option<Appearance>,
    base: Option<MaterialRef>,
    finish: Option<MaterialRef>,
    clear_finish: bool,
    clear_appearance: bool,
) -> Result<Option<Appearance>, CliError> {
    if clear_appearance {
        return Ok(None);
    }
    let mut appearance = current;
    if clear_finish {
        appearance = appearance.map(|appearance| Appearance::base_only(appearance.base()));
    }
    if let Some(base) = base {
        let kept_finish = if clear_finish { None } else { appearance.and_then(|appearance| appearance.finish()) };
        appearance = Some(Appearance::new(base, finish.or(kept_finish)));
    } else if let Some(finish) = finish {
        let Some(base) = appearance.map(|appearance| appearance.base()) else {
            return Err(CliError::Usage(
                "a render finish needs a base: name one with `--render-material <id>`".to_owned(),
            ));
        };
        appearance = Some(Appearance::new(base, Some(finish)));
    }
    Ok(appearance)
}

/// A slug derived from a name, matching the catalogue card's own rule.
fn slug_of(name: &str) -> String {
    let mut slug = String::new();
    for letter in name.chars() {
        if letter.is_ascii_alphanumeric() {
            slug.push(letter.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::fs;
    use std::path::PathBuf;

    use model::ItemId;
    use serde_json::Value;

    use super::*;
    use crate::settings_store::SettingsStore;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("z3l-cli-catalogue-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("the scratch folder");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn folder(name: &str) -> (TempDir, PathBuf, Catalog) {
        let temp = TempDir::new(name);
        let root = temp.path().to_path_buf();
        let package = root.join("packages").join("starter");
        fs::create_dir_all(package.join("items")).expect("the package folder");
        fs::write(root.join("directory.json"), r#"{"version":1,"packages":["starter"]}"#).expect("the list");
        fs::write(package.join("manifest.json"), r#"{"version":2,"id":1,"name":"Starter"}"#).expect("the manifest");
        fs::write(
            package.join("registry.json"),
            serde_json::json!({
                "version": 2,
                "kinds": [{
                    "code": 5, "slug": "edge-banding", "label": "Edge banding",
                    "accepts": [1, 2, 3], "required": [1, 2], "traits": ["banded"]
                }],
                "properties": [
                    { "code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 400, "max_um": 1000000 },
                    { "code": 2, "slug": "width", "label": "Width", "type": "length", "min_um": 400, "max_um": 1000000 },
                    { "code": 3, "slug": "color", "label": "Decor", "type": "text", "max_chars": 48 }
                ]
            })
            .to_string(),
        )
        .expect("the registry");
        let record = materials::Material::of_base(
            materials::MaterialId::new(4).expect("a material id"),
            "Oak veneer",
            materials::Base::matte([0.5, 0.4, 0.25]).expect("a base"),
        )
        .expect("a material");
        let library = Catalog::from(materials::Library::new([record]).expect("one material"));
        (temp, root, library)
    }

    fn parsed(text: &str) -> Value {
        serde_json::from_str(text).expect("JSON output")
    }

    #[test]
    fn headless_create_read_list_and_edit_carry_thickness_width_and_render_material() {
        let (_temp, root, library) = folder("cli-records");
        for (thickness, name) in [("0.5", "Half millimetre edge"), ("2.0", "Two millimetre edge")] {
            let output = perform_with(
                &root,
                &library,
                &CatalogueAction::Create {
                    package: None,
                    kind: "edge-banding".to_owned(),
                    name: name.to_owned(),
                    slug: None,
                    thickness: Some(units::Length::from_micrometres(
                        (thickness.parse::<f64>().expect("mm") * 1_000.0) as i64,
                    )),
                    width: Some(units::Length::from_micrometres(22_000)),
                    decor: Some("oak".to_owned()),
                    material: Some(MaterialRef::new(4).expect("a material")),
                    finish: None,
                    folder: None,
                },
            )
            .expect("the record writes");
            let wire = parsed(&output);
            assert_eq!(wire["kind"], "edge-banding");
            assert_eq!(wire["props"]["width"], serde_json::json!({"type": "length", "value": 22000}));
            assert_eq!(wire["render_material"]["base"], 4);
            assert!(output.contains("\"render_material\""), "{output}");
        }
        let listing = parsed(
            &perform_with(
                &root,
                &library,
                &CatalogueAction::List { kind: Some("edge-banding".to_owned()), name: None, archived: false },
            )
            .expect("the list works"),
        );
        assert_eq!(listing["count"], 2, "{listing}");
        let first_id = listing["items"][0]["id"].as_str().expect("an id").to_owned();
        let read = perform_with(
            &root,
            &library,
            &CatalogueAction::Read { id: first_id.parse::<ItemId>().expect("an item id") },
        )
        .expect("the read works");
        assert!(read.contains("\"render_material\""), "{read}");

        let edited = parsed(
            &perform_with(
                &root,
                &library,
                &CatalogueAction::Edit {
                    id: first_id.parse::<ItemId>().expect("an item id"),
                    name: Some("Renamed edge".to_owned()),
                    slug: None,
                    thickness: None,
                    width: Some(units::Length::from_micrometres(19_000)),
                    decor: None,
                    material: None,
                    finish: None,
                    clear_finish: false,
                    clear_appearance: true,
                    folder: None,
                    archived: None,
                },
            )
            .expect("the edit works"),
        );
        assert_eq!(edited["name"], "Renamed edge");
        assert_eq!(edited["props"]["width"], serde_json::json!({"type": "length", "value": 19000}));
        assert!(edited.get("render_material").is_none(), "the appearance was cleared: {edited}");
        let catalogue = FolderSource::at(&root).snapshot().expect("reloads");
        let id: ItemId = first_id.parse().expect("an id");
        assert_eq!(catalogue.banding(id).map(|band| band.width), Some(units::Length::from_micrometres(19_000)));
        assert_eq!(catalogue.material(id), None);
    }

    #[test]
    fn headless_refusals_name_the_missing_material_the_invalid_width_and_write_nothing() {
        let (_temp, root, library) = folder("cli-refusals");
        let error = perform_with(
            &root,
            &library,
            &CatalogueAction::Create {
                package: None,
                kind: "edge-banding".to_owned(),
                name: "Missing material".to_owned(),
                slug: None,
                thickness: Some(units::Length::from_micrometres(2_000)),
                width: Some(units::Length::from_micrometres(22_000)),
                decor: None,
                material: Some(MaterialRef::new(99).expect("a material")),
                finish: None,
                folder: None,
            },
        )
        .expect_err("a missing library number is refused");
        assert!(error.to_string().contains("99"), "{error}");

        let error = perform_with(
            &root,
            &library,
            &CatalogueAction::Create {
                package: None,
                kind: "edge-banding".to_owned(),
                name: "Too narrow".to_owned(),
                slug: None,
                thickness: Some(units::Length::from_micrometres(2_000)),
                width: Some(units::Length::from_micrometres(200)),
                decor: None,
                material: None,
                finish: None,
                folder: None,
            },
        )
        .expect_err("a width under the row's range is refused");
        assert!(error.to_string().contains("width"), "{error}");
        let files = fs::read_dir(root.join("packages/starter/items")).expect("items dir").count();
        assert_eq!(files, 0, "nothing was written");
    }

    #[test]
    fn the_parse_names_the_headless_verbs_and_keeps_the_window_form() {
        let command = crate::cli::parse(&[
            "catalogue".to_owned(),
            "list".to_owned(),
            "--kind".to_owned(),
            "edge-banding".to_owned(),
        ])
        .expect("the list parses");
        let crate::cli::Command::CatalogueRecord(args) = command else { panic!("a headless catalogue command") };
        assert!(matches!(args.action, CatalogueAction::List { kind: Some(ref kind), .. } if kind == "edge-banding"));

        let command = crate::cli::parse(&[
            "catalogue".to_owned(),
            "create".to_owned(),
            "--kind".to_owned(),
            "edge-banding".to_owned(),
            "--name".to_owned(),
            "Oak edge".to_owned(),
            "--thickness".to_owned(),
            "0.5".to_owned(),
            "--width".to_owned(),
            "22".to_owned(),
            "--render-material".to_owned(),
            "4".to_owned(),
        ])
        .expect("the create parses");
        let crate::cli::Command::CatalogueRecord(args) = command else { panic!("a headless catalogue command") };
        assert!(
            matches!(args.action, CatalogueAction::Create { thickness: Some(length), .. } if length.micrometres() == 500)
        );
        assert!(crate::cli::parse(&["catalogue".to_owned(), "/tmp/shop".to_owned()]).is_ok(), "the window form stays");
        let _ = SettingsStore::for_workspace();
    }
}
