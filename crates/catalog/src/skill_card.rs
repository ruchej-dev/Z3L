//! The workshop's skill card library: validated cards stored as JSON beside the prototype library.
//!
//! A skill card binds materials, methods, gaps and workshop standards to a recorded prototype
//! (model::SkillCard, J12). The library is workspace data: it reads `skill-cards/<id>.json`, keeps
//! one record per id and validates every card on load and save. It owns no document, geometry or
//! catalogue record; the engine resolves the card against the live catalogue, profile and prototype
//! library when a build is requested.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use model::{SkillCard, SkillCardError};
use thiserror::Error;

/// The folder inside the workspace that holds the workshop's skill-cards JSON files.
pub const SKILL_CARDS_DIR: &str = "skill-cards";

/// Why the skill card library or one file could not be read, validated or written.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum SkillCardLibraryError {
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
    /// A file is not a valid skill card.
    #[error("{path}: {reason}")]
    Invalid {
        /// The file.
        path: PathBuf,
        /// The validation sentence.
        reason: String,
    },
    /// Two files claim one card id.
    #[error("skill card `{id}` is declared twice in the library")]
    Duplicate {
        /// The repeated id.
        id: String,
    },
}

/// The skill cards available to the build path and the window, ordered by id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillCardLibrary {
    cards: BTreeMap<String, SkillCard>,
}

impl SkillCardLibrary {
    /// An empty library.
    pub fn empty() -> Self {
        Self::default()
    }

    /// A library from an explicit list, refusing a duplicate id or an invalid card.
    pub fn from_parts(cards: Vec<SkillCard>) -> Result<Self, SkillCardLibraryError> {
        let mut library = Self::default();
        for card in cards {
            if library.cards.contains_key(&card.id) {
                return Err(SkillCardLibraryError::Duplicate { id: card.id });
            }
            library.insert(card)?;
        }
        Ok(library)
    }

    /// One card by id.
    pub fn get(&self, id: &str) -> Option<&SkillCard> {
        self.cards.get(id)
    }

    /// Every card, ordered by id.
    pub fn all(&self) -> impl Iterator<Item = &SkillCard> {
        self.cards.values()
    }

    /// How many cards the library holds.
    pub fn len(&self) -> usize {
        self.cards.len()
    }

    /// Whether the library holds no cards.
    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    /// Adds or replaces one card after validating it.
    pub fn insert(&mut self, card: SkillCard) -> Result<(), SkillCardLibraryError> {
        card.validate().map_err(|error: SkillCardError| SkillCardLibraryError::Invalid {
            path: PathBuf::from(format!("{}.json", card.id)),
            reason: error.to_string(),
        })?;
        self.cards.insert(card.id.clone(), card);
        Ok(())
    }
}

/// The user skill card folder on disk: `skill-cards/<id>.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillCardStore {
    root: PathBuf,
}

impl SkillCardStore {
    /// A store rooted at the workspace's `skill-cards/` folder.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The folder this store reads and writes.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Reads every `.json` file in the folder. A missing folder is an empty library; a malformed
    /// file is a refusal naming its path.
    pub fn read(&self) -> Result<SkillCardLibrary, SkillCardLibraryError> {
        let mut library = SkillCardLibrary::empty();
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(library),
            Err(error) => {
                return Err(SkillCardLibraryError::Read { path: self.root.clone(), reason: error.to_string() });
            }
        };
        let mut paths = Vec::new();
        for entry in entries {
            let entry = entry
                .map_err(|error| SkillCardLibraryError::Read { path: self.root.clone(), reason: error.to_string() })?;
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
                paths.push(path);
            }
        }
        paths.sort();
        for path in paths {
            let text = fs::read_to_string(&path)
                .map_err(|error| SkillCardLibraryError::Read { path: path.clone(), reason: error.to_string() })?;
            let card = SkillCard::from_json(&text)
                .map_err(|error| SkillCardLibraryError::Invalid { path: path.clone(), reason: error.to_string() })?;
            if library.cards.contains_key(&card.id) {
                return Err(SkillCardLibraryError::Duplicate { id: card.id });
            }
            library.cards.insert(card.id.clone(), card);
        }
        Ok(library)
    }

    /// Writes one card atomically as `<id>.json`.
    pub fn save(&self, card: &SkillCard) -> Result<(), SkillCardLibraryError> {
        card.validate().map_err(|error| SkillCardLibraryError::Invalid {
            path: self.root.join(format!("{}.json", card.id)),
            reason: error.to_string(),
        })?;
        fs::create_dir_all(&self.root)
            .map_err(|error| SkillCardLibraryError::WriteFile { path: self.root.clone(), reason: error.to_string() })?;
        let path = self.root.join(format!("{}.json", card.id));
        let text = card
            .to_json()
            .map_err(|error| SkillCardLibraryError::Invalid { path: path.clone(), reason: error.to_string() })?;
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
            return Err(SkillCardLibraryError::WriteFile { path, reason: error.to_string() });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use model::{ItemId, SKILL_CARD_SCHEMA, SkillMaterial, SkillStandard};

    fn card(id: &str) -> SkillCard {
        SkillCard {
            schema: SKILL_CARD_SCHEMA,
            id: id.to_owned(),
            name: "Shop drawer".to_owned(),
            prototype: "drawer-box".to_owned(),
            version: None,
            materials: vec![SkillMaterial {
                parameter: "board".to_owned(),
                item: ItemId::new(1, 2).expect("a board id"),
                name: "White melamine".to_owned(),
            }],
            standards: vec![SkillStandard {
                parameter: "thickness".to_owned(),
                standard: "board-thickness".to_owned(),
            }],
            methods: vec!["Drawer box from the shop runner".to_owned()],
            gaps: vec!["No back groove".to_owned()],
        }
    }

    #[test]
    fn a_store_reads_and_writes_validated_cards_and_a_missing_folder_is_empty() {
        let root = std::env::temp_dir().join(format!("z3l-skill-cards-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let store = SkillCardStore::at(&root);
        assert!(store.read().expect("missing folder is empty").is_empty());
        store.save(&card("drawer-shop")).expect("save");
        let read = store.read().expect("read back");
        assert_eq!(read.len(), 1);
        assert_eq!(read.get("drawer-shop").expect("card").name, "Shop drawer");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_library_refuses_a_duplicate_or_invalid_card() {
        let library = SkillCardLibrary::from_parts(vec![card("drawer-shop")]).expect("one card");
        assert_eq!(library.len(), 1);
        let mut bad = card("bad");
        bad.name = "  ".to_owned();
        assert!(SkillCardLibrary::from_parts(vec![bad]).is_err());
        let mut broken = card("drawer-shop");
        broken.materials.clear();
        let mut library = library;
        assert!(library.insert(broken).is_ok(), "a valid replacement lands");
        let duplicate = SkillCardLibrary::from_parts(vec![card("twice"), card("twice")]);
        assert!(matches!(duplicate, Err(SkillCardLibraryError::Duplicate { .. })), "duplicate ids are refused");
    }
}
