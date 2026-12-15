//! Reading a downloaded hardware set off disk into one catalogue package.
//!
//! The set is a folder tree of Basis-Mebelshchik documents, a Basis XML nomenclature base and
//! sometimes a `.config` descriptor (`docs/research/basis/LIBRARY_SET.ru.md`). The shell walks the
//! folder, reads each document through `crates/import`, converts it into our own scene file with
//! [`crate::part_convert`] and hands the plain facts to `catalog::SetBatch`; the catalogue crate
//! authors the package and the shell keeps no private write path (`AGENTS.md` §4.1).
//!
//! Nothing foreign is copied into the package: the record's part document is our converted scene
//! file, its picture is the document's thumbnail as an `Asset`, and the XML row's article is the join
//! between the two.

use std::fs;
use std::path::{Path, PathBuf};

use catalog::{
    BaseRow, CatalogueSource, Currency, Date, ExternalSystemId, FolderSource, FolderWriter, HardwareSetSpec, SetBatch,
    SetDocument, SetReport, read_base,
};

/// How deep the folder walk may go before it refuses a tree, so a hostile link farm cannot walk the
/// whole disk.
const MAX_WALK_DEPTH: usize = 32;
/// The extensions a model document of a Basis set carries.
const DOCUMENT_EXTENSIONS: &[&str] = &["fr3d", "f3d"];

/// What one set import did, in the words the status line shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ImportedSet {
    /// The records, quotes and refusals the catalogue plan reported.
    pub report: SetReport,
    /// Documents that could not be read, converted or joined, each a sentence naming the file.
    pub failed_documents: Vec<String>,
    /// How many `.config` descriptors the folder carries; their numbers stay in the file until a
    /// hardware rule table has fields to hold them.
    pub config_files: usize,
}

impl ImportedSet {
    /// One sentence for the status line after the import.
    pub(crate) fn sentence(&self) -> String {
        let mut sentence = self.report.sentence();
        if !self.failed_documents.is_empty() {
            let names: Vec<&str> = self.failed_documents.iter().take(3).map(String::as_str).collect();
            sentence.push_str(&format!("; {} documents failed ({})", self.failed_documents.len(), names.join("; ")));
        }
        if self.config_files > 0 {
            sentence.push_str(&format!("; {} parametric descriptors left in their own table", self.config_files));
        }
        sentence
    }
}

/// Reads `source` and installs it as one package in the directory at `root`.
///
/// The package number is the next free one above the connected packages, and the package is named
/// after the source folder. The writer validates the whole candidate directory before it connects
/// the package, so a refused set leaves the directory exactly as it was.
pub(crate) fn import_folder(root: &Path, source: &Path, date: Date, currency: Currency) -> Result<ImportedSet, String> {
    let mut bases = Vec::new();
    let mut documents = Vec::new();
    let mut config_files = 0usize;
    walk(source, &mut bases, &mut documents, &mut config_files)?;
    bases.sort();
    documents.sort();
    if bases.is_empty() {
        return Err(format!("{}: the folder holds no XML nomenclature base", source.display()));
    }
    let mut rows: Vec<BaseRow> = Vec::new();
    for base in &bases {
        let bytes = fs::read(base).map_err(|error| format!("{}: {error}", base.display()))?;
        let mut read = read_base(&bytes).map_err(|error| format!("{}: {error}", base.display()))?;
        rows.append(&mut read);
    }

    let mut failed = Vec::new();
    let mut facts = Vec::with_capacity(documents.len());
    for path in &documents {
        let file = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                failed.push(format!("{file}: {error}"));
                continue;
            }
        };
        let document = match import::basis::read(&bytes) {
            Ok(document) => document,
            Err(error) => {
                failed.push(format!("{file}: {error}"));
                continue;
            }
        };
        let article = document.header().code().map(|code| code.trim().to_owned()).filter(|code| !code.is_empty());
        let thumbnail = document.header().thumbnail().map(<[u8]>::to_vec);
        let fallback = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let part = match crate::part_convert::convert_basis_part(&document, &fallback) {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                failed.push(format!("{file}: {error}"));
                None
            }
        };
        facts.push(SetDocument { file, article, part, thumbnail });
    }

    let folder = source
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "hardware-set".to_owned());
    let title = folder.clone();
    let system =
        ExternalSystemId::new(system_slug(&folder)).map_err(|error| format!("{}: {error}", source.display()))?;
    let id = next_package_id(root)?;
    let spec = HardwareSetSpec { folder, id, title, system, date, currency };
    let existing = FolderSource::at(root).snapshot().map_err(|error| error.to_string())?;
    let batch = SetBatch::plan_with(rows, facts, spec, &existing).map_err(|error| error.to_string())?;
    let (draft, report) = batch.into_parts();
    let mut writer = FolderWriter::open(root).map_err(|error| error.to_string())?;
    writer.install_package(draft).map_err(|error| error.to_string())?;
    writer.close();
    Ok(ImportedSet { report, failed_documents: failed, config_files })
}

/// The next package number above the connected packages, skipping the program's reserved zero.
fn next_package_id(root: &Path) -> Result<u32, String> {
    let source = FolderSource::at(root);
    let mut highest = 0u32;
    let packages = source.packages().map_err(|error| error.to_string())?;
    for package in packages {
        if let Ok(manifest) = source.manifest(&package) {
            highest = highest.max(manifest.id);
        }
    }
    highest
        .checked_add(1)
        .filter(|id| *id != 0 && *id != model::ItemId::BUILT_IN_PACKAGE)
        .ok_or_else(|| "the package numbers are exhausted".to_owned())
}

/// A foreign system id from a set's folder name: lower-case ASCII letters, digits and single dashes.
fn system_slug(folder: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in folder.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    let shortened: String = out.chars().take(48).collect();
    let shortened = shortened.trim_end_matches('-');
    if shortened.is_empty() { "set".to_owned() } else { shortened.to_owned() }
}

/// Walks a set folder without following symbolic links, collecting its XML bases, its documents
/// and the count of parametric descriptors.
fn walk(
    root: &Path,
    bases: &mut Vec<PathBuf>,
    documents: &mut Vec<PathBuf>,
    config_files: &mut usize,
) -> Result<(), String> {
    if !root.is_dir() {
        return Err(format!("{}: the folder is not a directory", root.display()));
    }
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((folder, depth)) = stack.pop() {
        if depth > MAX_WALK_DEPTH {
            return Err(format!("{}: the folder tree nests deeper than {MAX_WALK_DEPTH} levels", folder.display()));
        }
        let entries = fs::read_dir(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| format!("{}: {error}", folder.display()))?;
            let path = entry.path();
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(_) => continue,
            };
            if metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                stack.push((path, depth.saturating_add(1)));
                continue;
            }
            if !metadata.is_file() {
                continue;
            }
            let extension =
                path.extension().map(|extension| extension.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            if extension == "xml" {
                bases.push(path);
            } else if DOCUMENT_EXTENSIONS.contains(&extension.as_str()) {
                documents.push(path);
            } else if extension == "config" {
                *config_files = config_files.saturating_add(1);
            }
        }
    }
    Ok(())
}

/// The default currency for a directory that has none yet: the market's own rouble.
pub(crate) fn default_currency() -> Result<Currency, String> {
    Currency::new("RUB", 100).map_err(|error| error.to_string())
}

/// Reads a directory's currency when it has one, else returns the workshop default.
pub(crate) fn currency_of(root: &Path) -> Result<Currency, String> {
    let snapshot = FolderSource::at(root).snapshot().map_err(|error| error.to_string())?;
    match snapshot.currency() {
        Some(currency) => Ok(currency.clone()),
        None => default_currency(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use catalog::{AssetState, FolderSource};

    const BASE: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<Database><Materials>\
<Material><Article>A-1</Article><Name>Hinge 35</Name><Group_Name>Hinges/SALICE</Group_Name><Unit_Measure>шт</Unit_Measure><Price>110.61</Price><Thickness>7.5</Thickness><Color_HEX>F6B67F</Color_HEX><NoAvailable>N</NoAvailable></Material>\
<Material><Article>A-2</Article><Name>Shelf pin</Name><Group_Name>Fixings</Group_Name><Unit_Measure>компл</Unit_Measure><Price>0</Price><Thickness>0</Thickness><Color>-1</Color><NoAvailable>N</NoAvailable></Material>\
<Material><Article></Article><Name>No article row</Name><Group_Name>Loose</Group_Name><Unit_Measure>шт</Unit_Measure></Material>\
</Materials></Database>";

    #[test]
    fn a_downloaded_set_becomes_one_package_with_converted_parts_pictures_and_quotes() {
        let root = testkit::scratch_dir("hardware-set-root");
        let source = root.join("supplied");
        fs::create_dir_all(source.join("hinges")).expect("the set folder");
        fs::write(source.join("base.xml"), BASE).expect("the base");
        let image_bytes = b"\x89PNG\r\n\x1a\nhinge-preview";
        fs::write(
            source.join("hinges").join("hinge.f3d"),
            testkit::basis::hardware_article("A-1", "Петля", image_bytes),
        )
        .expect("the hinge document");
        fs::write(
            source.join("hinges").join("orphan.fr3d"),
            testkit::basis::hardware_article("A-999", "Чужая", b"other"),
        )
        .expect("the unmatched document");
        fs::write(source.join("petli.config"), b"not read").expect("the descriptor");

        let date = Date::new(2026, 12, 15).expect("a date");
        let currency = Currency::new("RUB", 100).expect("a currency");
        let imported = import_folder(&root, &source, date, currency).expect("the set imports");
        assert_eq!(imported.report.records, 2);
        assert_eq!(imported.report.parts, 1, "one document joined by its article");
        assert_eq!(imported.report.pictures, 1);
        assert_eq!(imported.report.priced, 1);
        assert_eq!(imported.report.missing_article, ["No article row"]);
        assert!(imported.report.unmatched_documents.iter().any(|name| name == "orphan.fr3d"), "{:?}", imported.report);
        assert_eq!(imported.config_files, 1);
        assert!(imported.failed_documents.is_empty(), "{:?}", imported.failed_documents);

        let source = FolderSource::at(&root);
        let names = source.packages().expect("the connected list");
        assert_eq!(names, ["supplied"], "one new package, connected in the same act");
        let manifest = source.manifest("supplied").expect("its manifest");
        assert_eq!(manifest.package_version, 1, "the initial package wrote one manifest version");
        let catalogue = source.snapshot().expect("the directory reads back");
        let hinge = catalogue.items().find(|item| item.name() == "Hinge 35").expect("the hinge record");
        let part = hinge.part().expect("the converted document is its part");
        assert!(part.path().as_str().ends_with(".z3l"), "the part is our own scene file, never the foreign container");
        let part_path = root.join("packages").join("supplied").join(part.path().as_str());
        let part_bytes = fs::read(&part_path).expect("the part file");
        assert_eq!(part.hash(), &catalog::ContentHash::of_bytes(&part_bytes));
        let scene = project::parse_part(&part_bytes, &part_path).expect("our part contract accepts the conversion");
        assert!(
            scene.document().root().children().iter().any(|child| !child.name().trim().is_empty()),
            "the converted file carries the document's nodes"
        );
        let picture = hinge
            .props()
            .values()
            .find_map(|value| match value {
                catalog::PropertyValue::Asset(asset) => Some(asset),
                _ => None,
            })
            .expect("the thumbnail is the record's picture asset");
        let resolved = source.resolve_asset("supplied", picture).expect("the picture resolves");
        assert_eq!(resolved.state, AssetState::Current);
        assert_eq!(fs::read(&resolved.path).expect("the picture bytes").as_slice(), image_bytes.as_slice());

        let quote = catalogue.quotes(hinge.id()).next().expect("the supplier quote");
        assert_eq!(quote.amount().minor(), 11_061);
        assert_eq!(quote.source().as_str(), "supplied");
        assert_eq!(quote.date(), date);
        assert_eq!(quote.currency().code(), "RUB");
        let pin = catalogue.items().find(|item| item.name() == "Shelf pin").expect("the pin record");
        assert!(pin.unit().is_some(), "компл maps to a unit row");
        assert!(pin.part().is_none());
    }

    #[test]
    fn a_set_installs_beside_a_package_using_the_common_codes_and_slugs() {
        let root = testkit::scratch_dir("hardware-set-beside");
        let package = root.join("packages").join("shop");
        fs::create_dir_all(package.join("items")).expect("the shop package");
        fs::write(root.join("directory.json"), r#"{"version":1,"packages":["shop"]}"#).expect("the list");
        fs::write(
            package.join("manifest.json"),
            serde_json::to_string(&catalog::ManifestWire::new(1, "Shop")).expect("a manifest"),
        )
        .expect("the manifest");
        fs::write(
            package.join("registry.json"),
            serde_json::json!({
                "version": catalog::REGISTRY_VERSION,
                "kinds": [{ "code": 1, "slug": "sheet-material", "label": "Sheet material", "accepts": [1], "required": [1] }],
                "properties": [{ "code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 100000 }],
                "units": [{ "code": 1, "slug": "piece", "label": "Piece", "quantity": "count", "scale": 1, "decimals": 0 }],
                "folders": [{ "code": 1, "slug": "materials", "label": "Materials" }]
            })
            .to_string(),
        )
        .expect("the registry");
        fs::write(
            package.join("items").join("sheet-material-1.json"),
            serde_json::json!({
                "id": "1-1", "kind": "sheet-material", "name": "Oak shelf", "slug": "oak-shelf",
                "props": { "thickness": { "type": "length", "value": 18000 } }
            })
            .to_string(),
        )
        .expect("the shop record");

        let source = root.join("supplied");
        fs::create_dir_all(&source).expect("the set folder");
        fs::write(source.join("base.xml"), BASE).expect("the base");

        let date = Date::new(2026, 12, 15).expect("a date");
        let currency = Currency::new("RUB", 100).expect("a currency");
        let imported = import_folder(&root, &source, date, currency).expect("the set installs beside the shop");
        assert_eq!(imported.report.records, 2);

        let source = FolderSource::at(&root);
        assert_eq!(source.packages().expect("the list"), ["shop", "supplied"]);
        let catalogue = source.snapshot().expect("both packages read together");
        assert!(catalogue.item(model::ItemId::new(1, 1).expect("an id")).is_some(), "the shop's record survives");
        assert!(catalogue.items().any(|item| item.name() == "Hinge 35"), "the set's record landed");
        let manifest = source.manifest("supplied").expect("its manifest");
        assert_eq!(manifest.id, 2, "the next package number above the shop's");
    }

    #[test]
    fn a_folder_with_no_xml_base_is_refused_and_writes_nothing() {
        let root = testkit::scratch_dir("hardware-set-empty");
        let source = root.join("empty");
        fs::create_dir_all(&source).expect("the folder");
        let date = Date::new(2026, 12, 15).expect("a date");
        let currency = Currency::new("RUB", 100).expect("a currency");
        let refusal = import_folder(&root, &source, date, currency).expect_err("no XML base");
        assert!(refusal.contains("no XML nomenclature base"), "{refusal}");
        assert!(!root.join("directory.json").exists(), "a refusal writes nothing");
    }
}
