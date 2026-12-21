//! The loaded library: every record, validated as one value.
//!
//! A reader holds one `Library` and the shell swaps it whole (`docs/domain/nomenclature.md` §13 for
//! the same rule): there is no half-loaded library, and a file that breaks a rule leaves the
//! records in use where they are. The records are indexed by their stable id, so a lookup costs one
//! comparison and the file's order is a person's reading order, not the renderer's.

use std::collections::{BTreeMap, HashSet};

use crate::emboss::Emboss;
use crate::id::MaterialId;
use crate::material::{Base, Coat, ComposeError, MAX_GROUP_CHARS, MAX_NAME_CHARS, Material, MaterialError};

/// One base group and its optional coat, both read from one library (O18).
///
/// The frame turns this into its own surface once: the base's channels stay the base's and the
/// finish's coat becomes the clear layer over them, never a second drawable (ADR 0243). A base
/// named alone carries its own coat when its record has one, so a combined record draws the same
/// coat the material window previews (X160).
#[derive(Clone, Copy, Debug)]
pub struct Composition<'a> {
    base: &'a Base,
    coat: Option<Coat>,
}

impl<'a> Composition<'a> {
    /// What the part is made of.
    pub const fn base(&self) -> &'a Base {
        self.base
    }

    /// The clear layer over the base: the finish record's coat, or the base record's own when no
    /// finish is named.
    pub const fn coat(&self) -> Option<Coat> {
        self.coat
    }
}

/// Every material of one library, indexed by its stable id, and the folders it lists (ADR 0319).
///
/// A folder is a path of names separated by `/`; the list keeps a folder that holds no record so a
/// person can create a folder before filing anything in it. A record's own group is a folder of
/// the library as well, so an older file that only names `group` still shows its folders.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Library {
    records: BTreeMap<MaterialId, Material>,
    folders: Vec<String>,
    procedural: Vec<ProceduralMap>,
}

/// One named procedural relief map a workshop saved for reuse (U205). The map is a recipe with the
/// descriptor fields a material's emboss carries; applying it copies the recipe into the material's
/// draft, so a material stays self-contained when the library is copied or a map is later renamed.
#[derive(Clone, Debug, PartialEq)]
pub struct ProceduralMap {
    name: String,
    emboss: Emboss,
}

impl ProceduralMap {
    /// The name a person reads in the procedural maps gallery.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The validated descriptor the map stands for.
    pub const fn emboss(&self) -> &Emboss {
        &self.emboss
    }
}

/// Checks one folder path: at most [`MAX_GROUP_CHARS`] characters, non-blank segments separated by
/// one `/`, with no leading, trailing or repeated slash.
fn folder_path(folder: &str) -> Result<String, MaterialError> {
    let trimmed = folder.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_GROUP_CHARS
        || trimmed.split('/').any(|part| part.trim().is_empty() || part != part.trim())
    {
        return Err(MaterialError::FolderName { folder: folder.to_owned() });
    }
    Ok(trimmed.to_owned())
}

impl Library {
    /// Validates the records and indexes them, refusing the first one that breaks a rule.
    ///
    /// An id two records claim and two records a person cannot tell apart by name are refused here,
    /// because the library is a shop's own list and a duplicate is a mistake in it, not a value the
    /// renderer could pick between.
    pub fn new(materials: impl IntoIterator<Item = Material>) -> Result<Self, MaterialError> {
        let mut records = BTreeMap::new();
        let mut names: HashSet<String> = HashSet::new();
        let mut folders = Vec::new();
        for material in materials {
            if records.contains_key(&material.id()) {
                return Err(MaterialError::Duplicate { id: material.id() });
            }
            if !names.insert(material.name().trim().to_lowercase()) {
                return Err(MaterialError::DuplicateName { name: material.name().to_owned() });
            }
            if let Some(group) = material.group() {
                folders.push(folder_path(group)?);
            }
            records.insert(material.id(), material);
        }
        folders.sort();
        folders.dedup();
        Ok(Self { records, folders, procedural: Vec::new() })
    }

    /// The folders this library lists, sorted, each a path of `/`-separated names.
    pub fn folders(&self) -> &[String] {
        &self.folders
    }

    /// The library with one more folder listed; the folder is a path of `/`-separated names.
    pub fn with_folder(mut self, folder: &str) -> Result<Self, MaterialError> {
        let folder = folder_path(folder)?;
        let mut prefix = String::new();
        for part in folder.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if let Err(position) = self.folders.binary_search(&prefix) {
                self.folders.insert(position, prefix.clone());
            }
        }
        Ok(self)
    }

    /// The library with every folder in `folders` listed.
    pub fn with_folders(mut self, folders: impl IntoIterator<Item = String>) -> Result<Self, MaterialError> {
        for folder in folders {
            self = self.with_folder(&folder)?;
        }
        Ok(self)
    }

    /// A library assembled from an already validated map: the catalog merges several libraries and
    /// lets a material name repeat across them, so only the ids are unique here.
    pub(crate) fn from_map(records: BTreeMap<MaterialId, Material>) -> Self {
        Self { records, folders: Vec::new(), procedural: Vec::new() }
    }

    /// The procedural relief maps this library saved, sorted by name.
    pub fn procedural(&self) -> &[ProceduralMap] {
        &self.procedural
    }

    /// The saved procedural map named `name`, if this library holds one.
    pub fn procedural_named(&self, name: &str) -> Option<&Emboss> {
        self.procedural.iter().find(|map| map.name == name.trim()).map(ProceduralMap::emboss)
    }

    /// The library with one named procedural map added or replaced (U205).
    pub fn with_procedural(mut self, name: &str, emboss: Emboss) -> Result<Self, MaterialError> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(MaterialError::NameEmpty);
        }
        if trimmed.chars().count() > MAX_NAME_CHARS {
            return Err(MaterialError::NameTooLong { name: trimmed.to_owned() });
        }
        emboss.validated()?;
        if let Some(existing) = self.procedural.iter_mut().find(|map| map.name == trimmed) {
            existing.emboss = emboss;
        } else {
            self.procedural.push(ProceduralMap { name: trimmed.to_owned(), emboss });
            self.procedural.sort_by_key(|map| map.name.to_lowercase());
        }
        Ok(self)
    }

    /// The library without the saved procedural map named `name`.
    pub fn without_procedural(mut self, name: &str) -> Self {
        let trimmed = name.trim();
        self.procedural.retain(|map| map.name != trimmed);
        self
    }

    /// The record `id` names, or `None` when this library holds no such material.
    ///
    /// A missing record is what the caller reports and never what it substitutes: a part that names
    /// material 7 does not become the eight one because the eight one exists
    /// (`docs/domain/nomenclature.md` §16).
    pub fn get(&self, id: MaterialId) -> Option<&Material> {
        self.records.get(&id)
    }

    /// Every record, in the order the ids sort.
    pub fn records(&self) -> impl Iterator<Item = &Material> {
        self.records.values()
    }

    /// One surface composed from a base record and an optional finish record (ADR 0243, O18).
    ///
    /// The base supplies the base group and the finish supplies the coat group, so a veneer and a
    /// lacquer are two records composed where the frame asks. A base named alone supplies its own
    /// coat when its record carries one (X160), and a bare base reaches the frame with no coat. A
    /// record that is only a coat cannot be a base, and a record without a coat cannot be a finish;
    /// both are refused with the record named.
    pub fn compose(&self, base: MaterialId, finish: Option<MaterialId>) -> Result<Composition<'_>, ComposeError> {
        let record = self.records.get(&base).ok_or(ComposeError::MissingBase { base })?;
        if record.is_light() {
            return Err(ComposeError::BaseIsLight { base, name: record.name().to_owned() });
        }
        let base_group =
            record.base().ok_or_else(|| ComposeError::BaseIsFinish { base, name: record.name().to_owned() })?;
        let coat = match finish {
            None => record.coat().copied(),
            Some(finish) => {
                let finish_record = self.records.get(&finish).ok_or(ComposeError::MissingFinish { finish })?;
                let coat = finish_record
                    .coat()
                    .ok_or_else(|| ComposeError::FinishHasNoCoat { finish, name: finish_record.name().to_owned() })?;
                Some(*coat)
            }
        };
        Ok(Composition { base: base_group, coat })
    }

    /// The library with `material` replacing the record of the same id, or added beside the rest (U194).
    ///
    /// The whole library is validated again, so a rename that collides with another record's name is
    /// refused with that name before anything is written.
    pub fn with_record(&self, material: Material) -> Result<Self, MaterialError> {
        let mut records: Vec<Material> =
            self.records().filter(|record| record.id() != material.id()).cloned().collect();
        let group = material.group().map(str::to_owned);
        records.push(material);
        let library = Self::new(records)?;
        let folders = self.folders.iter().cloned().chain(group);
        library.with_folders(folders)
    }

    /// The library with every record filed under `from` or a path beneath it moved to `to`.
    ///
    /// `to` is a full path from the library root (e.g. `Wood/Veneer`), validated like any folder
    /// name; the destination must not already exist, must not be empty and must not lie inside the
    /// folder being moved. The folder list follows: old paths are rewritten, destination parents
    /// are listed, and a folder that held no record still moves. A record whose group is unaffected
    /// is untouched. The source is never changed.
    pub fn rename_folder(&self, from: &str, to: &str) -> Result<Self, MaterialError> {
        let from = folder_path(from)?;
        let to = folder_path(to)?;
        if from == to {
            return Ok(self.clone());
        }
        let source_known = self.folders.iter().any(|folder| folder == &from)
            || self.records.values().any(|record| {
                record.group().is_some_and(|group| {
                    group == from || group.strip_prefix(&from).is_some_and(|rest| rest.starts_with('/'))
                })
            });
        if !source_known {
            return Err(MaterialError::FolderMissing { folder: from });
        }
        if to == from || to.strip_prefix(&format!("{from}/")).is_some() {
            return Err(MaterialError::FolderName { folder: to });
        }
        if self.folders.iter().any(|folder| folder == &to)
            || self.records.values().any(|record| record.group() == Some(to.as_str()))
        {
            return Err(MaterialError::FolderExists { folder: to });
        }
        let rewrite = |group: &str| -> Option<String> {
            if group == from {
                Some(to.clone())
            } else {
                group.strip_prefix(&format!("{from}/")).map(|rest| format!("{to}/{rest}"))
            }
        };
        let mut records = Vec::new();
        for record in self.records.values() {
            let moved = match record.group().and_then(rewrite) {
                Some(group) => record.clone().with_group(group)?,
                None => record.clone(),
            };
            records.push(moved);
        }
        let mut library = Self::new(records)?;
        // Folders keep an empty path in the tree too, rewritten by the same prefix rule.
        library.folders = Vec::new();
        for folder in &self.folders {
            let destination = rewrite(folder).unwrap_or_else(|| folder.clone());
            library = library.with_folder(&destination)?;
        }
        Ok(library)
    }

    /// The library with every record path `old` replaced by `new`; used when a texture moves.
    pub fn retarget_picture(&self, old: &str, new: &str) -> Result<Self, MaterialError> {
        let mut records = Vec::new();
        for record in self.records.values() {
            let mut record = record.clone();
            if let Some(base) = record.base() {
                let mut rebuilt = base.clone();
                if let Some(decor) = base.decor()
                    && decor.picture() == old
                {
                    rebuilt = rebuilt.with_decor(Some(decor.with_picture(new)?));
                }
                if let Some(normal) = base.normal_map()
                    && normal.picture() == old
                {
                    rebuilt = rebuilt.with_normal_map(new, normal.strength())?;
                }
                if &rebuilt != base {
                    record = record.with_base(Some(rebuilt))?;
                }
            }
            if let Some(light) = record.light_block().cloned()
                && light.mask() == Some(old)
            {
                record = record.with_light(light.with_mask(Some(new))?)?;
            }
            records.push(record);
        }
        Self::new(records)?.with_folders(self.folders.clone())
    }

    /// The library without the record `id`, keeping its folders.
    pub fn without_record(&self, id: MaterialId) -> Self {
        let mut copy = self.clone();
        copy.records.remove(&id);
        copy
    }

    /// The id a record this library has never held takes: the largest one plus one, or the first.
    ///
    /// Ids are never reused (a catalogue record points at one, and a scene stores the number a part
    /// was given), so a record made in the editor is filed under the next free number instead of a
    /// counter kept in the file. `None` when the largest id is the last number an id can carry, which
    /// no library a workshop fills reaches.
    pub fn next_id(&self) -> Option<MaterialId> {
        let last = self.records.keys().next_back().map_or(0, |id| id.get());
        MaterialId::new(last.saturating_add(1))
    }

    /// How many records the library holds.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether the library holds no record at all.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::material::{Base, Coat};

    fn id(value: u32) -> MaterialId {
        MaterialId::new(value).expect("a non-zero id")
    }

    fn veneer(value: u32, name: &str) -> Material {
        Material::of_base(id(value), name, Base::matte([0.6, 0.45, 0.25]).expect("a board")).expect("a record")
    }

    #[test]
    fn a_library_indexes_its_records_and_answers_a_missing_one_with_none() {
        let lacquer = Material::new(id(2), "Lacquer 90", None, Some(Coat::glossed(90.0).expect("a coat")));
        let library = Library::new([veneer(1, "Oak"), lacquer.expect("a coat record")]).expect("two records");
        assert_eq!(library.len(), 2);
        assert_eq!(library.get(id(1)).map(Material::name), Some("Oak"));
        assert_eq!(library.get(id(9)), None, "a missing record is never another material");
        assert_eq!(library.records().map(Material::id).collect::<Vec<_>>(), vec![id(1), id(2)], "by id");
    }

    #[test]
    fn a_new_record_takes_the_first_free_id_and_never_a_used_one() {
        assert_eq!(Library::default().next_id(), Some(id(1)), "the first material a shop makes is 1");
        let library = Library::new([veneer(3, "Oak"), veneer(1, "Beech")]).expect("two records");
        assert_eq!(library.next_id(), Some(id(4)), "past the largest, never into a gap a catalogue record may name");
    }

    #[test]
    fn a_duplicate_id_is_refused() {
        let error = Library::new([veneer(1, "Oak"), veneer(1, "Beech")]).expect_err("one id twice");
        assert_eq!(error, MaterialError::Duplicate { id: id(1) });
        assert!(error.to_string().contains("twice"));
    }

    #[test]
    fn a_base_and_a_finish_compose_into_one_base_group_and_one_coat() {
        let base = Base::new([0.6, 0.45, 0.25], None, 0.8, 0.0, 1.5, 0.0, [0.0; 3]).expect("a veneer");
        let coat = Coat::glossed(90.0).expect("a lacquer");
        let records = [
            Material::of_base(id(1), "Veneer oak", base.clone()).expect("a base"),
            Material::new(id(2), "Lacquer 90", None, Some(coat)).expect("a finish"),
            Material::new(id(4), "Lacquer 50", None, Some(Coat::glossed(50.0).expect("a satin")))
                .expect("a satin finish"),
            // A record carrying both groups is still one record of the library, and its own coat is
            // the coat of the surface it names (X160).
            Material::new(id(3), "Melamine", Some(base.clone()), Some(coat)).expect("a combined record"),
        ];
        let library = Library::new(records).expect("four records");

        let alone = library.compose(id(1), None).expect("a base alone");
        assert_eq!(alone.base().roughness(), 0.8);
        assert_eq!(alone.coat(), None, "a bare base named alone reaches the frame with no coat");

        let composed = library.compose(id(1), Some(id(2))).expect("a veneer under a lacquer");
        assert_eq!(composed.base().colour(), [0.6, 0.45, 0.25]);
        let coat = composed.coat().expect("the finish supplies the coat");
        assert_eq!((coat.weight(), coat.gloss()), (1.0, 90.0));

        let combined_alone = library.compose(id(3), None).expect("a combined record as a base");
        let own = combined_alone.coat().expect("a combined record keeps its own coat");
        assert_eq!((own.weight(), own.gloss()), (1.0, 90.0));

        let overridden = library.compose(id(3), Some(id(4))).expect("a finish over a combined record");
        assert_eq!(
            overridden.coat().map(|coat| coat.gloss()),
            Some(50.0),
            "a named finish is the coat over the base, replacing the base's own"
        );
    }

    #[test]
    fn a_wrong_half_or_a_missing_record_is_refused_by_name() {
        let base = Base::matte([0.6, 0.45, 0.25]).expect("a board");
        let coat = Coat::glossed(90.0).expect("a lacquer");
        let library = Library::new([
            Material::of_base(id(1), "Veneer oak", base).expect("a base"),
            Material::new(id(2), "Lacquer 90", None, Some(coat)).expect("a finish"),
        ])
        .expect("two records");

        let finish_as_base = library.compose(id(2), None).expect_err("a finish has no base group");
        assert_eq!(finish_as_base, ComposeError::BaseIsFinish { base: id(2), name: "Lacquer 90".to_owned() });
        let text = finish_as_base.to_string();
        assert!(text.contains("material 2") && text.contains("Lacquer 90"), "{text}");

        let base_as_finish = library.compose(id(1), Some(id(1))).expect_err("a base has no coat");
        assert_eq!(base_as_finish, ComposeError::FinishHasNoCoat { finish: id(1), name: "Veneer oak".to_owned() });
        let text = base_as_finish.to_string();
        assert!(text.contains("material 1") && text.contains("Veneer oak"), "{text}");

        assert_eq!(library.compose(id(9), None).err(), Some(ComposeError::MissingBase { base: id(9) }));
        assert_eq!(library.compose(id(1), Some(id(9))).err(), Some(ComposeError::MissingFinish { finish: id(9) }));
    }

    #[test]
    fn folders_and_a_light_kind_round_trip_and_a_bad_folder_is_refused() {
        let light = crate::Light::colour([1.0, 0.9, 0.75], 4.0).expect("a light");
        let library = Library::new([veneer(1, "Oak"), Material::light(id(2), "Warm light", light).expect("a light")])
            .expect("two records")
            .with_folder("Wood/Veneer")
            .expect("a nested folder");
        assert_eq!(
            library.folders(),
            ["Wood".to_owned(), "Wood/Veneer".to_owned()],
            "a nested folder names its parent and a record's group is a folder"
        );
        assert_eq!(library.get(id(2)).map(Material::kind), Some(crate::MaterialKind::Light));
        assert!(library.clone().with_folder("Wood//Veneer").is_err(), "an empty segment is refused");
        assert!(
            library.without_record(id(2)).folders().contains(&"Wood/Veneer".to_owned()),
            "a folder stays when empty"
        );
        assert!(
            Material::new(id(3), "Bad light", None, Some(Coat::glossed(50.0).expect("a coat")))
                .expect("a coat record")
                .with_kind(crate::MaterialKind::Light)
                .is_err(),
            "a Light is emission-only and carries no coat"
        );
        let lamp = crate::Light::colour([1.0, 0.8, 0.6], 3.0).expect("a lamp");
        let only_light = Material::light(id(4), "Lamp", lamp).expect("a Light record");
        assert!(
            Library::new([veneer(1, "Oak"), only_light]).expect("two records").compose(id(4), None).is_err(),
            "a Light emits and cannot be the base of a shaded surface"
        );
    }

    #[test]
    fn two_records_a_person_cannot_tell_apart_are_refused() {
        let error = Library::new([veneer(1, "Oak"), veneer(2, " oak ")]).expect_err("one name twice");
        assert_eq!(error, MaterialError::DuplicateName { name: " oak ".to_owned() });
    }
}
