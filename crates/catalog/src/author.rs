//! One validated authoring operation over a workshop's catalogue directory (O46).
//!
//! A window card, a script and the command line all create, edit, list and read records through
//! [`Author`], so none of them writes a package file itself. A write takes [`FolderWriter`]'s lock
//! and its whole-directory validation: the candidate directory is built and checked with the
//! reader's own rules before a file moves, the manifest is bumped last, and a refusal leaves the
//! folder exactly as it was (`docs/domain/nomenclature.md` §12, §14).
//!
//! The render appearance is a pair of ids into the render library, and `catalog` never reads that
//! library (ADR 0244). The caller hands in a predicate that says whether the library carries a
//! number; a write naming a missing base or finish is refused by name before the folder moves. The
//! property rows still validate thickness and width, so an out-of-range width is the row's own
//! refusal naming `width`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use model::{Appearance, ItemId, MaterialRef};

use crate::catalogue::{Catalogue, Query};
use crate::error::CatalogError;
use crate::folder::FolderCode;
use crate::item::NomenclatureItem;
use crate::kind::KindCode;
use crate::property::{PropertyCode, PropertyValue};
use crate::slug::Slug;
use crate::source::{CatalogueSource, FolderSource};
use crate::write::{FolderWriter, WriteError};

/// The fields a card or a command supplies to create or edit one record (O46).
///
/// An edit replaces these fields on the existing record and keeps everything else it carried —
/// its class, axes, unit, external keys, family, rank and part document. `slug` is the text form;
/// [`Author`] validates it through [`Slug`] before building the record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordFields {
    /// The name a person reads.
    pub name: String,
    /// The record's slug inside its kind, as typed.
    pub slug: String,
    /// The folder the record is filed in, if any.
    pub folder: Option<FolderCode>,
    /// Whether the record is retired from production.
    pub archived: bool,
    /// The typed properties, keyed by the property row's code.
    pub props: BTreeMap<PropertyCode, PropertyValue>,
    /// The render appearance the record wears, if any.
    pub render_material: Option<Appearance>,
}

/// One validated request over a catalogue folder (O46).
#[derive(Clone, Debug, PartialEq)]
pub enum RecordRequest {
    /// List the records a query matches.
    List {
        /// The query, in the same shape the window asks.
        query: Query,
    },
    /// Read one record by id.
    Read {
        /// The record to read.
        id: ItemId,
    },
    /// Create a record in a package.
    Create {
        /// The package folder name, as the directory lists it.
        package: String,
        /// The kind the record is of.
        kind: KindCode,
        /// An explicit id, or `None` to take the package's next free serial.
        id: Option<ItemId>,
        /// The record's fields.
        fields: RecordFields,
    },
    /// Edit an existing record; its kind is never changed under the same id (`§3`).
    Edit {
        /// The record to edit.
        id: ItemId,
        /// The replacement fields.
        fields: RecordFields,
    },
}

/// What one authoring request answered (O46).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordOutcome {
    /// The records a list query matched, in the query's own order.
    List(Vec<NomenclatureItem>),
    /// The one record a read named.
    Read(NomenclatureItem),
    /// The record a create or edit wrote and validated.
    Written(NomenclatureItem),
}

/// The one validated authoring operation over a workshop's catalogue folder (O46).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Author {
    root: PathBuf,
}

impl Author {
    /// An author over the catalogue folder at `root`.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The folder this author reads and writes.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Performs `request`, using `holds_material` to check every render material the record names.
    ///
    /// List and read take a snapshot without taking the writer's lock. Create and edit hold the
    /// lock through [`FolderWriter`], validate the whole candidate directory with the reader's
    /// rules, and refuse a missing render material or an invalid property before any file moves.
    pub fn perform<F>(&self, request: &RecordRequest, holds_material: F) -> Result<RecordOutcome, WriteError>
    where
        F: Fn(MaterialRef) -> bool,
    {
        match request {
            RecordRequest::List { query } => self.list(query),
            RecordRequest::Read { id } => self.read(*id),
            RecordRequest::Create { package, kind, id, fields } => {
                self.create(package, *kind, *id, fields, holds_material)
            }
            RecordRequest::Edit { id, fields } => self.edit(*id, fields, holds_material),
        }
    }

    fn list(&self, query: &Query) -> Result<RecordOutcome, WriteError> {
        let catalogue = FolderSource::at(&self.root).snapshot()?;
        let answer = catalogue.query(query);
        let items = answer.ids().iter().filter_map(|id| catalogue.item(*id).cloned()).collect::<Vec<_>>();
        Ok(RecordOutcome::List(items))
    }

    fn read(&self, id: ItemId) -> Result<RecordOutcome, WriteError> {
        let catalogue = FolderSource::at(&self.root).snapshot()?;
        let item = catalogue.item(id).cloned().ok_or(WriteError::MissingItem { id })?;
        Ok(RecordOutcome::Read(item))
    }

    fn create<F>(
        &self,
        package: &str,
        kind: KindCode,
        id: Option<ItemId>,
        fields: &RecordFields,
        holds_material: F,
    ) -> Result<RecordOutcome, WriteError>
    where
        F: Fn(MaterialRef) -> bool,
    {
        let mut writer = FolderWriter::open(&self.root)?;
        writer.package_folder(package)?;
        writer.refuse_read_only(package)?;
        let manifest = FolderSource::at(&self.root).manifest(package)?;
        if let Some(id) = id
            && id.package() != manifest.id
        {
            return Err(WriteError::ForeignItem { package: package.to_owned(), item: id, owner: id.package() });
        }
        let id = match id {
            Some(id) => id,
            None => next_id(&writer.snapshot()?, manifest.id)?,
        };
        let item = build_item(id, kind, fields)?;
        check_materials(&item, &holds_material)?;
        writer.save_item(package, &item)?;
        Ok(RecordOutcome::Written(item))
    }

    fn edit<F>(&self, id: ItemId, fields: &RecordFields, holds_material: F) -> Result<RecordOutcome, WriteError>
    where
        F: Fn(MaterialRef) -> bool,
    {
        let mut writer = FolderWriter::open(&self.root)?;
        let catalogue = writer.snapshot()?;
        let existing = catalogue.item(id).cloned().ok_or(WriteError::MissingItem { id })?;
        let package = package_of(&self.root, id.package())?;
        writer.refuse_read_only(&package)?;
        let item = rebuild_item(&existing, fields)?;
        check_materials(&item, &holds_material)?;
        writer.save_item(&package, &item)?;
        Ok(RecordOutcome::Written(item))
    }
}

/// The next free serial of `package_id` in `catalogue`.
fn next_id(catalogue: &Catalogue, package_id: u32) -> Result<ItemId, WriteError> {
    let serial = catalogue
        .items()
        .filter(|item| item.id().package() == package_id)
        .map(|item| item.id().serial())
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(CatalogError::Empty { row: "a record serial" })?;
    ItemId::new(package_id, serial).ok_or_else(|| CatalogError::Empty { row: "a record id" }.into())
}

/// The folder name of the connected package that owns `package_id`.
fn package_of(root: &Path, package_id: u32) -> Result<String, WriteError> {
    let source = FolderSource::at(root);
    for name in source.packages()? {
        if source.manifest(&name)?.id == package_id {
            return Ok(name);
        }
    }
    Err(WriteError::MissingPackage { package: format!("number {package_id}"), path: root.join("packages") })
}

/// Builds a new record from validated fields.
fn build_item(id: ItemId, kind: KindCode, fields: &RecordFields) -> Result<NomenclatureItem, WriteError> {
    let slug = Slug::new(fields.slug.clone())?;
    let mut item = NomenclatureItem::new(id, kind, fields.name.clone(), slug, fields.props.clone())?;
    if fields.archived {
        item = item.archived();
    }
    if let Some(folder) = fields.folder {
        item = item.filed_in(folder);
    }
    if let Some(appearance) = fields.render_material {
        item = item.with_appearance(appearance);
    }
    Ok(item)
}

/// Rebuilds an existing record with `fields`, keeping the envelope this request does not edit.
fn rebuild_item(existing: &NomenclatureItem, fields: &RecordFields) -> Result<NomenclatureItem, WriteError> {
    let slug = Slug::new(fields.slug.clone())?;
    let mut item =
        NomenclatureItem::new(existing.id(), existing.kind(), fields.name.clone(), slug, fields.props.clone())?;
    if let Some(class) = existing.class() {
        item = item.classed_as(class);
    }
    for (axis, values) in existing.axes() {
        item = item.with_axis(axis.clone(), values.clone());
    }
    if fields.archived {
        item = item.archived();
    }
    for key in existing.external() {
        item = item.with_external(key.clone())?;
    }
    if let Some(folder) = fields.folder {
        item = item.filed_in(folder);
    }
    if let Some(unit) = existing.unit() {
        item = item.measured_in(unit);
    }
    if let Some(family) = existing.family() {
        item = item.in_family(family, existing.rank());
    }
    if let Some(appearance) = fields.render_material {
        item = item.with_appearance(appearance);
    }
    if let Some(part) = existing.part() {
        item = item.with_part(part.clone());
    }
    Ok(item)
}

/// Refuses a record whose render base or finish the caller's library does not carry.
fn check_materials<F>(item: &NomenclatureItem, holds_material: &F) -> Result<(), WriteError>
where
    F: Fn(MaterialRef) -> bool,
{
    let Some(appearance) = item.appearance() else { return Ok(()) };
    let base = appearance.base();
    if !holds_material(base) {
        return Err(WriteError::MissingRenderBase { item: item.id(), material: base });
    }
    if let Some(finish) = appearance.finish()
        && !holds_material(finish)
    {
        return Err(WriteError::MissingRenderFinish { item: item.id(), material: finish });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::fs;
    use std::path::PathBuf;

    use serde_json::json;
    use units::Length;

    use super::*;
    use crate::wire::{
        CATALOGUE_VERSION, KindWire, ManifestWire, PropertyTypeWire, PropertyWire, REGISTRY_VERSION, RegistryWire,
    };

    /// A scratch folder removed when the test ends.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("z3l-author-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create the scratch folder");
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

    /// A package holding one edge-banding kind with thickness and width 0.4..1000 mm.
    fn banding_folder(name: &str) -> TempDir {
        let temp = TempDir::new(name);
        let root = temp.path().to_path_buf();
        let package = root.join("packages").join("starter");
        fs::create_dir_all(package.join("items")).expect("the package folder");
        fs::write(
            root.join("directory.json"),
            json!({ "version": CATALOGUE_VERSION, "packages": ["starter"] }).to_string(),
        )
        .expect("the connected list");
        let manifest = ManifestWire::new(1, "Starter");
        fs::write(package.join("manifest.json"), serde_json::to_string(&manifest).expect("a manifest"))
            .expect("the manifest");
        let registry = RegistryWire {
            version: REGISTRY_VERSION,
            axes: Vec::new(),
            kinds: vec![KindWire {
                code: 5,
                slug: "edge-banding".to_owned(),
                label: "Edge banding".to_owned(),
                accepts: vec![1, 2],
                required: vec![1, 2],
                sets: Vec::new(),
                axes: Vec::new(),
                traits: vec![crate::kind::Trait::Banded],
            }],
            properties: vec![
                PropertyWire {
                    code: 1,
                    slug: "thickness".to_owned(),
                    label: "Thickness".to_owned(),
                    mode: crate::property::PropertyMode::Single,
                    ty: PropertyTypeWire::Length { min_um: 400, max_um: 1_000_000 },
                },
                PropertyWire {
                    code: 2,
                    slug: "width".to_owned(),
                    label: "Width".to_owned(),
                    mode: crate::property::PropertyMode::Single,
                    ty: PropertyTypeWire::Length { min_um: 400, max_um: 1_000_000 },
                },
            ],
            sets: Vec::new(),
            units: Vec::new(),
            folders: Vec::new(),
            families: Vec::new(),
            systems: Vec::new(),
        };
        fs::write(package.join("registry.json"), serde_json::to_string(&registry).expect("a registry"))
            .expect("the registry");
        temp
    }

    fn fields(
        name: &str,
        slug: &str,
        thickness_um: i64,
        width_um: i64,
        appearance: Option<Appearance>,
    ) -> RecordFields {
        let mut props = BTreeMap::new();
        props.insert(
            PropertyCode::new(1).expect("a code"),
            PropertyValue::Length(Length::from_micrometres(thickness_um)),
        );
        props.insert(PropertyCode::new(2).expect("a code"), PropertyValue::Length(Length::from_micrometres(width_um)));
        RecordFields {
            name: name.to_owned(),
            slug: slug.to_owned(),
            folder: None,
            archived: false,
            props,
            render_material: appearance,
        }
    }

    #[test]
    fn two_banding_records_take_their_thickness_width_and_render_material() {
        let temp = banding_folder("author-banding");
        let root = temp.path().to_path_buf();
        let base = MaterialRef::new(4).expect("a base");
        let finish = MaterialRef::new(9).expect("a finish");
        let author = Author::at(&root);
        let known = |reference: MaterialRef| reference == base || reference == finish;
        let banding = KindCode::new(5).expect("a kind");
        let first = author
            .perform(
                &RecordRequest::Create {
                    package: "starter".to_owned(),
                    kind: banding,
                    id: None,
                    fields: fields(
                        "Half millimetre band",
                        "half-mm-band",
                        500,
                        22_000,
                        Some(Appearance::new(base, Some(finish))),
                    ),
                },
                known,
            )
            .expect("the first band writes");
        let second = author
            .perform(
                &RecordRequest::Create {
                    package: "starter".to_owned(),
                    kind: banding,
                    id: None,
                    fields: fields(
                        "Two millimetre band",
                        "two-mm-band",
                        2_000,
                        22_000,
                        Some(Appearance::base_only(base)),
                    ),
                },
                known,
            )
            .expect("the second band writes");
        let RecordOutcome::Written(first) = first else { panic!("a create writes one record") };
        let RecordOutcome::Written(second) = second else { panic!("a create writes one record") };

        let catalogue = FolderSource::at(&root).snapshot().expect("the package reloads");
        let band = catalogue.banding(first.id()).expect("the first band resolves");
        assert_eq!((band.thickness, band.width), (Length::from_micrometres(500), Length::from_micrometres(22_000)));
        assert_eq!(catalogue.material(first.id()), Some(base));
        assert_eq!(
            catalogue.item(first.id()).and_then(NomenclatureItem::render_finish),
            Some(finish),
            "the finish is the second reference of the same appearance"
        );
        let band = catalogue.banding(second.id()).expect("the second band resolves");
        assert_eq!(band.thickness, Length::from_micrometres(2_000));
        assert_eq!(catalogue.material(second.id()), Some(base));
        let file = root.join("packages/starter/items/edge-banding-1.json");
        let json = fs::read_to_string(&file).expect("the record file");
        assert!(json.contains("\"render_material\""), "{json}");
        assert!(json.contains("\"base\": 4") && json.contains("\"finish\": 9"), "{json}");
        assert_eq!(first.id().serial(), 1);
        assert_eq!(second.id().serial(), 2);
    }

    #[test]
    fn a_missing_library_number_and_an_invalid_width_are_named_refusals() {
        let temp = banding_folder("author-refusals");
        let root = temp.path().to_path_buf();
        let before = FolderSource::at(&root).revision().expect("a stamp");
        let author = Author::at(&root);
        let banding = KindCode::new(5).expect("a kind");
        let missing = MaterialRef::new(99).expect("a material");
        let error = author
            .perform(
                &RecordRequest::Create {
                    package: "starter".to_owned(),
                    kind: banding,
                    id: None,
                    fields: fields("Missing", "missing", 2_000, 22_000, Some(Appearance::base_only(missing))),
                },
                |reference| reference.get() == 4,
            )
            .expect_err("a missing base is refused");
        assert!(matches!(error, WriteError::MissingRenderBase { material, .. } if material == missing));
        assert!(error.to_string().contains("99"), "{error}");

        let base = MaterialRef::new(4).expect("a base");
        let finish = MaterialRef::new(9).expect("a finish");
        let error = author
            .perform(
                &RecordRequest::Create {
                    package: "starter".to_owned(),
                    kind: banding,
                    id: None,
                    fields: fields(
                        "Missing finish",
                        "missing-finish",
                        2_000,
                        22_000,
                        Some(Appearance::new(base, Some(finish))),
                    ),
                },
                |reference| reference == base,
            )
            .expect_err("a missing finish is refused");
        assert!(matches!(error, WriteError::MissingRenderFinish { material, .. } if material == finish));
        assert!(error.to_string().contains("finish") && error.to_string().contains("9"), "{error}");

        let error = author
            .perform(
                &RecordRequest::Create {
                    package: "starter".to_owned(),
                    kind: banding,
                    id: None,
                    fields: fields("Too narrow", "too-narrow", 2_000, 200, None),
                },
                |_| true,
            )
            .expect_err("a width below the row's range is refused");
        let sentence = error.to_string();
        assert!(sentence.contains("width"), "{sentence}");
        assert!(FolderSource::at(&root).revision().expect("a stamp") == before, "nothing was written");
    }

    #[test]
    fn an_edit_changes_and_clears_the_appearance_and_a_read_lists_it() {
        let temp = banding_folder("author-edit");
        let root = temp.path().to_path_buf();
        let author = Author::at(&root);
        let banding = KindCode::new(5).expect("a kind");
        let base = MaterialRef::new(4).expect("a base");
        let RecordOutcome::Written(item) = author
            .perform(
                &RecordRequest::Create {
                    package: "starter".to_owned(),
                    kind: banding,
                    id: None,
                    fields: fields("Band", "band", 2_000, 22_000, Some(Appearance::base_only(base))),
                },
                |reference| reference == base,
            )
            .expect("the record writes")
        else {
            panic!("a create writes one record");
        };
        let mut edit = fields("Band renamed", "band-renamed", 2_000, 22_000, None);
        edit.archived = false;
        author
            .perform(&RecordRequest::Edit { id: item.id(), fields: edit.clone() }, |reference| reference == base)
            .expect("clearing the appearance writes");
        let RecordOutcome::Read(cleared) =
            author.perform(&RecordRequest::Read { id: item.id() }, |_| false).expect("the record reads")
        else {
            panic!("a read answers one record");
        };
        assert_eq!(cleared.name(), "Band renamed");
        assert_eq!(cleared.slug().as_str(), "band-renamed");
        assert_eq!(cleared.appearance(), None, "the appearance was cleared");

        let read = author.perform(&RecordRequest::List { query: Query::all() }, |_| false).expect("the list reads");
        let RecordOutcome::List(items) = read else { panic!("a list answers records") };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id(), item.id());
    }
}
