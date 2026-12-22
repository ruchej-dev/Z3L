//! Reading a record's part document out of the package folder.
//!
//! `engine` resolves an instance through the [`PartSource`] port and never touches the filesystem
//! (ADR 0149, `plan/notes/O13.md`); this is the shell's implementation of that port. A part document
//! lives inside the package that owns the record, named by a path relative to that package
//! (`docs/domain/nomenclature.md` §8), so the reader needs one thing the catalogue does not carry: a
//! package *number* is not a folder *name*.
//!
//! The digest a read answers is [`ContentHash::of_bytes`] — SHA-256 of the file exactly as it stands —
//! and the resolver compares it with the one the record was linked against. A file that changed is a
//! notice for a person, never a silent new version (§9.3).

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use catalog::{ContentHash, FolderSource, PartRef};
use engine::{PartRead, PartSource};
use model::ItemId;

/// The folder inside a directory that holds one folder per connected package.
///
/// `crates/catalog` names it too, and deliberately does not export it: a package path is the shell's
/// business, and the reader is the only thing outside that crate that joins one.
const PACKAGES_DIR: &str = "packages";

/// The part documents of one workshop's directory, read from the package folder.
///
/// The package folders are listed once and kept: `directory.json` names the connected packages,
/// every package's manifest numbers it, and a record's `ItemId` carries that number. A read after the
/// first costs one `open` of the part file, which the session's own cache then keeps.
pub(crate) struct PackageParts {
    root: PathBuf,
    /// The folder the workspace's interior asset library lives in, when the shell installed one.
    interior: Option<PathBuf>,
    /// The package number → folder name map, read on the first read and kept for this source.
    packages: OnceLock<Result<BTreeMap<u32, String>, String>>,
}

impl PackageParts {
    /// A reader over the directory at `root`: the folder the catalogue is read from.
    pub(crate) fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), interior: None, packages: OnceLock::new() }
    }

    /// The same reader also opening the workspace's interior asset library at `root` (N45).
    pub(crate) fn with_interior(mut self, root: impl Into<PathBuf>) -> Self {
        self.interior = Some(root.into());
        self
    }

    /// The package folder names by number, or the sentence saying why they could not be listed.
    fn packages(&self) -> Result<&BTreeMap<u32, String>, String> {
        match self.packages.get_or_init(|| read_packages(&self.root)) {
            Ok(packages) => Ok(packages),
            Err(refusal) => Err(refusal.clone()),
        }
    }
}

/// Lists the connected packages by number, reading `directory.json` and each manifest.
///
/// A folder that cannot be listed is a refusal the instance reports, not a panic: the scene opens and
/// the node is a placeholder (`docs/domain/document.md` §5.4). Two packages with one number would make
/// a record's part ambiguous, so the second one is refused rather than silently shadowed.
fn read_packages(root: &Path) -> Result<BTreeMap<u32, String>, String> {
    let source = FolderSource::at(root);
    let names = source.packages().map_err(|error| format!("the package folder could not be listed: {error}"))?;
    let mut packages = BTreeMap::new();
    for name in names {
        let manifest =
            source.manifest(&name).map_err(|error| format!("package `{name}` could not be read: {error}"))?;
        if let Some(previous) = packages.insert(manifest.id, name.clone()) {
            return Err(format!("packages `{previous}` and `{name}` both claim number {}", manifest.id));
        }
    }
    Ok(packages)
}

/// Reads one part document from disk, returning its digest and checking the part contract.
fn read_file(path: &Path) -> PartRead {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return PartRead::Missing,
        Err(error) => return PartRead::Refused(format!("{} could not be read: {error}", path.display())),
    };
    let hash = ContentHash::of_bytes(&bytes);
    match project::parse_part(&bytes, path) {
        Ok(scene) => PartRead::Document { document: Box::new(scene.into_document()), hash },
        Err(refusal) => PartRead::Refused(refusal.to_string()),
    }
}

impl PartSource for PackageParts {
    fn read(&self, item: ItemId, part: &PartRef) -> PartRead {
        if item.is_interior_asset() {
            let Some(root) = &self.interior else {
                return PartRead::Missing;
            };
            return read_file(&root.join(part.path().as_str()));
        }
        let name = match self.packages() {
            Ok(packages) => match packages.get(&item.package()) {
                Some(name) => name.clone(),
                // A record from a package that is not connected: the file cannot be reached, which is
                // the same answer as a file that is gone.
                None => return PartRead::Missing,
            },
            Err(refusal) => return PartRead::Refused(refusal),
        };
        let path = self.root.join(PACKAGES_DIR).join(&name).join(part.path().as_str());
        read_file(&path)
    }
}

impl fmt::Debug for PackageParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("PackageParts").field("root", &self.root).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::fs;

    use catalog::{PartPath, PartRef};
    use model::{Container, Id, Placement, Project};
    use project::SceneFile;

    use super::*;

    /// A directory with one package numbered `number`, its manifest and an empty record list.
    fn directory(name: &str, number: u32) -> PathBuf {
        let root = testkit::scratch_dir(name);
        fs::write(root.join("directory.json"), r#"{"version":1,"packages":["shop"]}"#).expect("the listing");
        let package = root.join(PACKAGES_DIR).join("shop");
        fs::create_dir_all(package.join("items")).expect("the package folder");
        let manifest = format!(r#"{{"version":2,"id":{number},"name":"Shop"}}"#);
        fs::write(package.join("manifest.json"), manifest).expect("the manifest");
        fs::write(package.join("registry.json"), r#"{"version":1}"#).expect("the registry");
        root
    }

    /// A part document on disk: one root container and nothing in it.
    fn write_part(root: &Path, bytes: &[u8]) -> PartRef {
        let package = root.join(PACKAGES_DIR).join("shop");
        fs::create_dir_all(package.join("parts")).expect("the parts folder");
        fs::write(package.join("parts").join("hinge.z3l"), bytes).expect("the part document");
        PartRef::new(
            PartPath::new("parts/hinge.z3l").expect("a path"),
            ContentHash::of_bytes(bytes),
            Some(model::Bounds::of_micrometres([0, 0, 0], [35_000, 60_000, 18_000]).expect("a box")),
        )
    }

    #[test]
    fn a_record_reads_the_document_its_package_carries_and_the_digest_of_the_file() {
        let root = directory("part_source_read", 7);
        let item = ItemId::new(7, 3).expect("an item");
        // The scene the record names is a whole document, so the reader goes through the same loader
        // a scene does and the digest is of the bytes on disk.
        let document = Project::new(Container::new(Id::new(1).expect("id"), "Hinge", Placement::IDENTITY, Vec::new()))
            .expect("a document");
        let bytes = SceneFile::new(document).to_bytes().expect("a document body");
        let part = write_part(&root, &bytes);

        let source = PackageParts::at(&root);
        let PartRead::Document { document, hash } = source.read(item, &part) else {
            panic!("the file is there and it is a part document");
        };
        assert_eq!(document.root().name(), "Hinge");
        assert_eq!(hash, ContentHash::of_bytes(&bytes));
        assert_eq!(&hash, part.hash(), "the record was linked to this exact file");
    }

    #[test]
    fn a_missing_file_a_missing_package_and_a_file_that_is_not_a_part_are_three_answers() {
        let root = directory("part_source_absent", 7);
        let item = ItemId::new(7, 3).expect("an item");
        let part =
            PartRef::new(PartPath::new("parts/lost.z3l").expect("a path"), ContentHash::of_bytes(b"whatever"), None);
        assert_eq!(PackageParts::at(&root).read(item, &part), PartRead::Missing);

        // A record whose package is not connected reads as missing: the folder it would live in is
        // not the folder that is open.
        let elsewhere = ItemId::new(9, 1).expect("an item");
        assert_eq!(PackageParts::at(&root).read(elsewhere, &part), PartRead::Missing);

        // A file that is there but says nothing a part may say is a refusal with its sentence.
        let not_a_part = root.join(PACKAGES_DIR).join("shop").join("parts");
        fs::create_dir_all(&not_a_part).expect("the parts folder");
        fs::write(not_a_part.join("lost.z3l"), "not a scene").expect("a broken file");
        assert!(matches!(PackageParts::at(&root).read(item, &part), PartRead::Refused(_)));
    }
}
