//! The workshop's prototype library: built-in records plus the user's versioned JSON files.
//!
//! The library lives beside the workspace settings in `prototypes/<id>.json` (chief decision for
//! Q3, ADR 0315 §11). A built-in prototype ships with the build and is read-only; a user prototype
//! is a file the workshop edits through the window form and is loaded and validated on start. The
//! library holds `model::Prototype` records and never a document, geometry or catalogue.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use model::{
    ClassCode, Formula, FormulaUnit, ItemId, MechanismBinding, Numeric, Prototype, PrototypeDerived, PrototypeError,
    PrototypeKind, PrototypeParameter, PrototypeParameterType, PrototypeStep, PrototypeValue,
};
use serde_json::json;
use thiserror::Error;
use units::Length;

/// The folder inside the workspace that holds the user's prototype JSON files.
pub const PROTOTYPES_DIR: &str = "prototypes";
/// The built-in drawer-box prototype id.
pub const DRAWER_PROTOTYPE_ID: &str = "drawer-box";
/// The built-in hinged-door prototype id.
pub const DOOR_PROTOTYPE_ID: &str = "hinged-door";

/// Why the prototype library or one file could not be read, validated or written.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum PrototypeLibraryError {
    /// A file could not be read.
    #[error("cannot read {path}: {reason}")]
    Read {
        /// The file.
        path: PathBuf,
        /// The operating-system reason.
        reason: String,
    },
    /// A file could not be written.
    #[error("cannot write {path}: {reason}")]
    WriteFile {
        /// The file.
        path: PathBuf,
        /// The operating-system reason.
        reason: String,
    },
    /// A file is not a valid prototype.
    #[error("{path}: {reason}")]
    Invalid {
        /// The file.
        path: PathBuf,
        /// The validation sentence.
        reason: String,
    },
    /// A prototype claims a built-in id.
    #[error("prototype `{id}` is built in and read-only; give the copy another id")]
    ReadOnly {
        /// The built-in id.
        id: String,
    },
    /// Two user files claim one id.
    #[error("prototype `{id}` is declared twice in the library")]
    Duplicate {
        /// The repeated id.
        id: String,
    },
}

/// The prototypes available to the window and the engine: built-ins and the workshop's own.
#[derive(Clone, Debug, PartialEq)]
pub struct PrototypeLibrary {
    built_in: Vec<Prototype>,
    user: BTreeMap<String, Prototype>,
}

impl Default for PrototypeLibrary {
    fn default() -> Self {
        Self::built_in()
    }
}

impl PrototypeLibrary {
    /// The library with the two built-in prototypes and no user records.
    pub fn built_in() -> Self {
        Self { built_in: built_in_prototypes(), user: BTreeMap::new() }
    }

    /// A library from an explicit list, for tests and for a store's reader.
    pub fn from_parts(built_in: Vec<Prototype>, user: Vec<Prototype>) -> Result<Self, PrototypeLibraryError> {
        let mut directory = Self { built_in, user: BTreeMap::new() };
        for prototype in user {
            if directory.built_in.iter().any(|built| built.id == prototype.id) {
                return Err(PrototypeLibraryError::ReadOnly { id: prototype.id });
            }
            if directory.user.insert(prototype.id.clone(), prototype.clone()).is_some() {
                return Err(PrototypeLibraryError::Duplicate { id: prototype.id });
            }
        }
        Ok(directory)
    }

    /// Every built-in prototype, in its stable order.
    pub fn built_ins(&self) -> impl Iterator<Item = &Prototype> {
        self.built_in.iter()
    }

    /// Every user prototype, ordered by id.
    pub fn user_records(&self) -> impl Iterator<Item = &Prototype> {
        self.user.values()
    }

    /// Every prototype the library offers, built-ins first then the user's.
    pub fn all(&self) -> impl Iterator<Item = &Prototype> {
        self.built_in.iter().chain(self.user.values())
    }

    /// Finds a prototype by id, the user's update winning over a same-id built-in if one was injected.
    pub fn get(&self, id: &str) -> Option<&Prototype> {
        self.user.get(id).or_else(|| self.built_in.iter().find(|prototype| prototype.id == id))
    }

    /// Finds one pinned version by id and version.
    pub fn get_version(&self, id: &str, version: u32) -> Option<&Prototype> {
        self.get(id).filter(|prototype| prototype.version == version)
    }

    /// Whether `id` names a read-only built-in prototype.
    pub fn is_built_in(&self, id: &str) -> bool {
        self.built_in.iter().any(|prototype| prototype.id == id)
    }

    /// Adds or replaces one user prototype after validating it.
    pub fn insert_user(&mut self, prototype: Prototype) -> Result<(), PrototypeLibraryError> {
        prototype.validate().map_err(|error| PrototypeLibraryError::Invalid {
            path: PathBuf::from(format!("{}.json", prototype.id)),
            reason: error.to_string(),
        })?;
        if self.is_built_in(&prototype.id) {
            return Err(PrototypeLibraryError::ReadOnly { id: prototype.id });
        }
        self.user.insert(prototype.id.clone(), prototype);
        Ok(())
    }

    /// A copy of a built-in prototype under a new user id, ready to edit.
    pub fn duplicate(&self, id: &str, new_id: &str) -> Result<Prototype, PrototypeLibraryError> {
        let source = self.get(id).ok_or_else(|| PrototypeLibraryError::Invalid {
            path: PathBuf::from(format!("{id}.json")),
            reason: format!("no prototype `{id}` is in the library"),
        })?;
        let mut copy = source.clone();
        copy.id = new_id.to_owned();
        copy.validate().map_err(|error| PrototypeLibraryError::Invalid {
            path: PathBuf::from(format!("{new_id}.json")),
            reason: error.to_string(),
        })?;
        if self.is_built_in(new_id) {
            return Err(PrototypeLibraryError::ReadOnly { id: new_id.to_owned() });
        }
        Ok(copy)
    }
}

/// The user library folder on disk: `prototypes/<id>.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrototypeStore {
    root: PathBuf,
}

impl PrototypeStore {
    /// A store rooted at the workspace's `prototypes/` folder.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The folder this store reads and writes.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Reads every `.json` file in the folder over the built-ins. A missing folder is an empty
    /// user library; a malformed file is a refusal naming its path.
    pub fn read(&self) -> Result<PrototypeLibrary, PrototypeLibraryError> {
        let mut library = PrototypeLibrary::built_in();
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(library),
            Err(error) => {
                return Err(PrototypeLibraryError::Read { path: self.root.clone(), reason: error.to_string() });
            }
        };
        let mut paths = Vec::new();
        for entry in entries {
            let entry = entry
                .map_err(|error| PrototypeLibraryError::Read { path: self.root.clone(), reason: error.to_string() })?;
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
                paths.push(path);
            }
        }
        paths.sort();
        for path in paths {
            let text = fs::read_to_string(&path)
                .map_err(|error| PrototypeLibraryError::Read { path: path.clone(), reason: error.to_string() })?;
            let prototype = Prototype::from_json(&text)
                .map_err(|error| PrototypeLibraryError::Invalid { path: path.clone(), reason: error.to_string() })?;
            if library.is_built_in(&prototype.id) {
                return Err(PrototypeLibraryError::ReadOnly { id: prototype.id });
            }
            if library.user.contains_key(&prototype.id) {
                return Err(PrototypeLibraryError::Duplicate { id: prototype.id });
            }
            library.user.insert(prototype.id.clone(), prototype);
        }
        Ok(library)
    }

    /// Writes one user prototype atomically as `<id>.json`, refusing a built-in id.
    pub fn save(&self, prototype: &Prototype) -> Result<(), PrototypeLibraryError> {
        prototype.validate().map_err(|error| PrototypeLibraryError::Invalid {
            path: self.root.join(format!("{}.json", prototype.id)),
            reason: error.to_string(),
        })?;
        if PrototypeLibrary::built_in().is_built_in(&prototype.id) {
            return Err(PrototypeLibraryError::ReadOnly { id: prototype.id.clone() });
        }
        fs::create_dir_all(&self.root)
            .map_err(|error| PrototypeLibraryError::WriteFile { path: self.root.clone(), reason: error.to_string() })?;
        let path = self.root.join(format!("{}.json", prototype.id));
        let text = prototype
            .to_json()
            .map_err(|error| PrototypeLibraryError::Invalid { path: path.clone(), reason: error.to_string() })?;
        let temp = path.with_extension("json.tmp");
        let write = (|| -> io::Result<()> {
            let mut file = fs::File::create(&temp)?;
            file.write_all(text.as_bytes())?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            fs::rename(&temp, &path)?;
            Ok(())
        })();
        if let Err(error) = write {
            let _ = fs::remove_file(&temp);
            return Err(PrototypeLibraryError::WriteFile { path, reason: error.to_string() });
        }
        Ok(())
    }
}

/// The two built-in prototypes: a drawer box dictated by its runner and a hinged door dictated by
/// its hinge. They are ordinary records in the same format a workshop's own file uses.
pub fn built_in_prototypes() -> Vec<Prototype> {
    vec![drawer_box(), hinged_door()]
}

/// The built-in drawer-box prototype: its box depth follows the runner's `extension` property and
/// its sides, bottom and back follow the card's width, height and board thickness.
pub fn drawer_box() -> Prototype {
    let board = ItemId::new(1, 2).unwrap_or(ItemId::FIRST);
    let runner = "50.03.02".parse::<ClassCode>().unwrap_or(ClassCode::UNCLASSIFIED);
    Prototype {
        schema: model::PROTOTYPE_SCHEMA,
        id: DRAWER_PROTOTYPE_ID.to_owned(),
        version: 1,
        kind: PrototypeKind::Assembly,
        name: "Drawer box".to_owned(),
        mechanism: Some(MechanismBinding {
            role: "runner".to_owned(),
            class: runner,
            properties: vec!["extension".to_owned()],
        }),
        parameters: vec![
            PrototypeParameter {
                key: "board".to_owned(),
                name: "Board".to_owned(),
                ty: PrototypeParameterType::Item,
                default: PrototypeValue::Item(board),
                min: None,
                max: None,
                group: Some("Body".to_owned()),
            },
            length_param("width", "Width", 600, 150, 2000),
            length_param("height", "Height", 150, 50, 1000),
            length_param("thickness", "Board thickness", 18, 6, 40),
            length_param("runner_extension", "Extension fallback", 450, 100, 1200),
        ],
        derived: vec![
            PrototypeDerived {
                key: "length".to_owned(),
                formula: Formula::Name { name: "mechanism.extension".to_owned() },
            },
            PrototypeDerived {
                key: "inner_width".to_owned(),
                formula: Formula::Sub {
                    left: Box::new(Formula::Name { name: "width".to_owned() }),
                    right: Box::new(Formula::Mul {
                        left: Box::new(Formula::Literal { value: 2, unit: FormulaUnit::Number }),
                        right: Box::new(Formula::Name { name: "thickness".to_owned() }),
                    }),
                },
            },
            PrototypeDerived {
                key: "inner_length".to_owned(),
                formula: Formula::Sub {
                    left: Box::new(Formula::Name { name: "length".to_owned() }),
                    right: Box::new(Formula::Name { name: "thickness".to_owned() }),
                },
            },
            PrototypeDerived { key: "width_mm".to_owned(), formula: mm_of("width") },
            PrototypeDerived { key: "thickness_mm".to_owned(), formula: mm_of("thickness") },
        ],
        steps: vec![
            PrototypeStep {
                name: "box".to_owned(),
                command: "assembly.create".to_owned(),
                params: json!({
                    "parent": {"$parent": true},
                    "name": "Drawer",
                    "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]}
                }),
            },
            // The product frame is X width, Y depth (back at 0, front at +Y), Z height. A side panel
            // runs its length along the depth, its width up the height and its thickness across the
            // width: the cyclic quarter-turn keeps the local Z (thickness) on world X.
            panel_step(
                "side_left",
                "Drawer side L",
                json!({"length": {"$param": "length"}, "width": {"$param": "height"}}),
                json!({"translation": [0.0, 0.0, 0.0], "rotation": [0.5, 0.5, 0.5, 0.5]}),
            ),
            panel_step(
                "side_right",
                "Drawer side R",
                json!({"length": {"$param": "length"}, "width": {"$param": "height"}}),
                json!({
                    "translation": [
                        {"$formula": {"op": "sub", "left": {"op": "name", "name": "width_mm"}, "right": {"op": "name", "name": "thickness_mm"}}},
                        0.0,
                        0.0
                    ],
                    "rotation": [0.5, 0.5, 0.5, 0.5]
                }),
            ),
            // The bottom lies flat between the sides, from the back panel to the front, with its
            // faces up and down.
            panel_step(
                "bottom",
                "Drawer bottom",
                json!({"length": {"$param": "inner_width"}, "width": {"$param": "inner_length"}}),
                json!({
                    "translation": [
                        {"$formula": {"op": "name", "name": "thickness_mm"}},
                        {"$formula": {"op": "name", "name": "thickness_mm"}},
                        0.0
                    ],
                    "rotation": [0.0, 0.0, 0.0, 1.0]
                }),
            ),
            // The back stands across the inner width at the rear, its width up the height and its
            // thickness inward along +Y (a quarter-turn about X maps local Z onto world -Y).
            panel_step(
                "back",
                "Drawer back",
                json!({"length": {"$param": "inner_width"}, "width": {"$param": "height"}}),
                json!({
                    "translation": [
                        {"$formula": {"op": "name", "name": "thickness_mm"}},
                        {"$formula": {"op": "name", "name": "thickness_mm"}},
                        0.0
                    ],
                    "rotation": [std::f64::consts::FRAC_1_SQRT_2, 0.0, 0.0, std::f64::consts::FRAC_1_SQRT_2]
                }),
            ),
        ],
    }
}

/// The built-in hinged-door prototype: a door leaf from the card, with two hinge instances from the
/// mechanism record whose cup dimension decides the hinge inset.
pub fn hinged_door() -> Prototype {
    let board = ItemId::new(1, 2).unwrap_or(ItemId::FIRST);
    let hinge_item = ItemId::new(1, 304).unwrap_or(ItemId::FIRST);
    let hinge = "50.02.01".parse::<ClassCode>().unwrap_or(ClassCode::UNCLASSIFIED);
    Prototype {
        schema: model::PROTOTYPE_SCHEMA,
        id: DOOR_PROTOTYPE_ID.to_owned(),
        version: 1,
        kind: PrototypeKind::Assembly,
        name: "Hinged door".to_owned(),
        mechanism: Some(MechanismBinding {
            role: "hinge".to_owned(),
            class: hinge,
            properties: vec!["width".to_owned(), "depth".to_owned()],
        }),
        parameters: vec![
            PrototypeParameter {
                key: "board".to_owned(),
                name: "Board".to_owned(),
                ty: PrototypeParameterType::Item,
                default: PrototypeValue::Item(board),
                min: None,
                max: None,
                group: Some("Leaf".to_owned()),
            },
            length_param("width", "Width", 400, 100, 1400),
            length_param("height", "Height", 700, 150, 2800),
            PrototypeParameter {
                key: "hinge".to_owned(),
                name: "Hinge record".to_owned(),
                ty: PrototypeParameterType::Item,
                default: PrototypeValue::Item(hinge_item),
                min: None,
                max: None,
                group: Some("Hardware".to_owned()),
            },
        ],
        derived: vec![
            PrototypeDerived { key: "cup_mm".to_owned(), formula: mm_of("mechanism.width") },
            PrototypeDerived {
                key: "hinge_y_mm".to_owned(),
                formula: Formula::Div {
                    left: Box::new(Formula::Name { name: "height".to_owned() }),
                    right: Box::new(Formula::Literal { value: 2_000, unit: FormulaUnit::Length }),
                },
            },
        ],
        steps: vec![
            PrototypeStep {
                name: "door".to_owned(),
                command: "assembly.create".to_owned(),
                params: json!({
                    "parent": {"$parent": true},
                    "name": "Door",
                    "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]}
                }),
            },
            panel_step(
                "leaf",
                "Door leaf",
                json!({"length": {"$param": "height"}, "width": {"$param": "width"}}),
                json!({"translation": [0.0, 0.0, 0.0], "rotation": [-0.5, -0.5, -0.5, 0.5]}),
            ),
            PrototypeStep {
                name: "hinge_low".to_owned(),
                command: "catalogue.insert".to_owned(),
                params: json!({
                    "parent": {"$root": true},
                    "item": {"$param": "hinge"},
                    "name": "Hinge lower",
                    "placement": {
                        "translation": [
                            {"$formula": {"op": "name", "name": "cup_mm"}},
                            0.0,
                            {"$formula": {"op": "sub", "left": {"op": "name", "name": "hinge_y_mm"}, "right": {"op": "name", "name": "cup_mm"}}}
                        ],
                        "rotation": [0.0, 0.0, 0.0, 1.0]
                    }
                }),
            },
            PrototypeStep {
                name: "hinge_high".to_owned(),
                command: "catalogue.insert".to_owned(),
                params: json!({
                    "parent": {"$root": true},
                    "item": {"$param": "hinge"},
                    "name": "Hinge upper",
                    "placement": {
                        "translation": [
                            {"$formula": {"op": "name", "name": "cup_mm"}},
                            0.0,
                            {"$formula": {"op": "add", "left": {"op": "name", "name": "hinge_y_mm"}, "right": {"op": "name", "name": "cup_mm"}}}
                        ],
                        "rotation": [0.0, 0.0, 0.0, 1.0]
                    }
                }),
            },
        ],
    }
}

fn length_param(key: &str, name: &str, default_mm: i64, min_mm: i64, max_mm: i64) -> PrototypeParameter {
    PrototypeParameter {
        key: key.to_owned(),
        name: name.to_owned(),
        ty: PrototypeParameterType::Length,
        default: PrototypeValue::Length(Length::from_micrometres(default_mm.saturating_mul(1_000))),
        min: Some(PrototypeValue::Length(Length::from_micrometres(min_mm.saturating_mul(1_000)))),
        max: Some(PrototypeValue::Length(Length::from_micrometres(max_mm.saturating_mul(1_000)))),
        group: Some("Body".to_owned()),
    }
}

fn mm_of(name: &str) -> Formula {
    Formula::Div {
        left: Box::new(Formula::Name { name: name.to_owned() }),
        right: Box::new(Formula::Literal { value: 1_000, unit: FormulaUnit::Length }),
    }
}

fn panel_step(name: &str, label: &str, nominal_size: serde_json::Value, placement: serde_json::Value) -> PrototypeStep {
    PrototypeStep {
        name: name.to_owned(),
        command: "panel.create".to_owned(),
        params: json!({
            "parent": {"$root": true},
            "name": label,
            "nominal_size": nominal_size,
            "material": {"$param": "board"},
            "placement": placement
        }),
    }
}

/// Evaluates one mechanism property value to the numeric operand a formula uses.
pub fn mechanism_numeric(value: &catalog_property::PropertyValue) -> Option<Numeric> {
    match value {
        catalog_property::PropertyValue::Length(length) => Some(Numeric::Length(length.micrometres())),
        catalog_property::PropertyValue::Count(count) => i64::try_from(*count).ok().map(Numeric::Number),
        catalog_property::PropertyValue::Number(number) => Some(Numeric::Number(*number)),
        _ => None,
    }
}

/// A small alias so this module can name the directory's property value without exporting it.
mod catalog_property {
    pub use crate::property::PropertyValue;
}

/// Checks the built-ins are valid records in the published format (called by tests and at load).
pub fn validate_built_ins() -> Result<(), PrototypeError> {
    for prototype in built_in_prototypes() {
        prototype.validate()?;
        let text = prototype.to_json()?;
        Prototype::from_json(&text)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_built_in_prototypes_round_trip_as_valid_records() {
        validate_built_ins().expect("built-ins validate");
        let library = PrototypeLibrary::built_in();
        assert!(library.get(DRAWER_PROTOTYPE_ID).is_some());
        assert!(library.get(DOOR_PROTOTYPE_ID).is_some());
        assert!(library.is_built_in(DRAWER_PROTOTYPE_ID));
    }

    #[test]
    fn a_store_reads_and_writes_versioned_user_files_and_refuses_a_built_in_id() {
        let root = std::env::temp_dir().join(format!("z3l-prototypes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let store = PrototypeStore::at(&root);
        let empty = store.read().expect("missing folder is empty");
        assert_eq!(empty.user_records().count(), 0);
        let mut copy = empty.duplicate(DRAWER_PROTOTYPE_ID, "drawer-box-shop").expect("duplicate");
        copy.version = 3;
        copy.name = "Shop drawer".to_owned();
        store.save(&copy).expect("save");
        let read = store.read().expect("read back");
        let loaded = read.get("drawer-box-shop").expect("user record");
        assert_eq!(loaded.version, 3);
        assert_eq!(loaded.name, "Shop drawer");
        assert_eq!(loaded.kind, PrototypeKind::Assembly);
        let built_in = read.get(DRAWER_PROTOTYPE_ID).expect("built in").clone();
        let error = store.save(&built_in).expect_err("read only");
        assert!(error.to_string().contains("built in"), "{error}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_library_copy_of_a_built_in_can_be_duplicated_and_edited_without_touching_the_original() {
        let library = PrototypeLibrary::built_in();
        let copy = library.duplicate(DRAWER_PROTOTYPE_ID, "my-drawer").expect("copy");
        assert_eq!(copy.id, "my-drawer");
        assert_eq!(library.get(DRAWER_PROTOTYPE_ID).expect("built in").id, DRAWER_PROTOTYPE_ID);
    }
}
