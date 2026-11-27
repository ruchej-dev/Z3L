//! Folders: where a workshop files a record, and the tree it files it in.
//!
//! A folder is **not** a kind. A kind says what a thing *is* — its traits and the schema its card
//! shows; a folder says where the shop *looks for it*: by application, by series, by supplier
//! (`nomenclature.md` §4.2, ADR 0255). No consumer reads a folder, so a workshop reorganises its tree
//! without moving a single derived value.
//!
//! The tree is data — rows a package carries — and it is checked as a whole: a missing parent, a
//! cycle and a chain deeper than [`MAX_FOLDER_DEPTH`] are refused before any record is resolved.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::CatalogError;
use crate::slug::Slug;

/// How many folders a record may sit below: the tree's own depth limit (`AGENTS.md` §4.4).
pub const MAX_FOLDER_DEPTH: u16 = 16;

/// A folder's code, allocated by the package that declares the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct FolderCode(u16);

impl FolderCode {
    /// The smallest code: a constant table of our own rows falls back to it.
    pub const MIN: Self = Self(1);

    /// Creates a code from a non-zero number.
    pub const fn new(value: u16) -> Option<Self> {
        if value == 0 { None } else { Some(Self(value)) }
    }

    /// The number the package wrote.
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for FolderCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

impl TryFrom<u16> for FolderCode {
    type Error = CatalogError;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        Self::new(value).ok_or(CatalogError::Empty { row: "a folder code" })
    }
}

impl From<FolderCode> for u16 {
    fn from(code: FolderCode) -> Self {
        code.0
    }
}

/// One folder row of the directory's tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    code: FolderCode,
    slug: Slug,
    label: String,
    parent: Option<FolderCode>,
}

impl Folder {
    /// Builds a root folder.
    pub fn new(code: FolderCode, slug: Slug, label: impl Into<String>) -> Result<Self, CatalogError> {
        let label = label.into();
        if label.trim().is_empty() {
            return Err(CatalogError::Empty { row: "a folder label" });
        }
        Ok(Self { code, slug, label, parent: None })
    }

    /// The same folder under `parent`.
    pub const fn under(mut self, parent: FolderCode) -> Self {
        self.parent = Some(parent);
        self
    }

    /// The row's code.
    pub const fn code(&self) -> FolderCode {
        self.code
    }

    /// The row's slug.
    pub const fn slug(&self) -> &Slug {
        &self.slug
    }

    /// The name a person reads.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The folder this one sits under, when it is not a root.
    pub const fn parent(&self) -> Option<FolderCode> {
        self.parent
    }
}

/// Every folder the connected packages declare, checked as one tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderRegistry {
    rows: BTreeMap<FolderCode, Folder>,
    by_slug: BTreeMap<String, FolderCode>,
}

impl FolderRegistry {
    /// Builds the tree, refusing a duplicated row, a missing parent, a cycle and a chain too deep.
    pub fn new(rows: impl IntoIterator<Item = Folder>) -> Result<Self, CatalogError> {
        let mut registry = Self::default();
        for row in rows {
            if registry.rows.contains_key(&row.code) {
                return Err(CatalogError::DuplicateCode { code: row.code.to_string() });
            }
            if registry.by_slug.contains_key(row.slug.as_str()) {
                return Err(CatalogError::DuplicateSlug { slug: row.slug.to_string() });
            }
            registry.by_slug.insert(row.slug.to_string(), row.code);
            registry.rows.insert(row.code, row);
        }
        registry.check_tree()?;
        Ok(registry)
    }

    /// Walks every chain from its leaf upwards, with a seen-set and a depth cap and no recursion.
    fn check_tree(&self) -> Result<(), CatalogError> {
        for code in self.rows.keys().copied() {
            let mut seen = BTreeSet::new();
            let mut cursor = Some(code);
            let mut depth = 0;
            while let Some(current) = cursor {
                if depth >= MAX_FOLDER_DEPTH {
                    return Err(CatalogError::FolderTooDeep { folder: code, limit: MAX_FOLDER_DEPTH });
                }
                if !seen.insert(current) {
                    return Err(CatalogError::FolderCycle { folder: code });
                }
                let Some(row) = self.rows.get(&current) else { break };
                depth += 1;
                if let Some(parent) = row.parent()
                    && !self.rows.contains_key(&parent)
                {
                    return Err(CatalogError::UnknownFolderParent { folder: current, parent });
                }
                cursor = row.parent();
            }
        }
        Ok(())
    }

    /// The row with `code`.
    pub fn get(&self, code: FolderCode) -> Option<&Folder> {
        self.rows.get(&code)
    }

    /// The row with `slug`, when a package declares it.
    pub fn by_slug(&self, slug: &str) -> Option<&Folder> {
        self.by_slug.get(slug).and_then(|code| self.rows.get(code))
    }

    /// Every row, in code order.
    pub fn iter(&self) -> impl Iterator<Item = &Folder> {
        self.rows.values()
    }

    /// How many folders the directory declares.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether no package declares a folder.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn code(value: u16) -> FolderCode {
        FolderCode::new(value).expect("a non-zero folder code")
    }

    fn slug(text: &str) -> Slug {
        Slug::new(text).expect("a slug")
    }

    fn folder(value: u16, slug_text: &str) -> Folder {
        Folder::new(code(value), slug(slug_text), slug_text).expect("a folder")
    }

    #[test]
    fn a_tree_of_three_is_read_back_by_code_and_by_slug() {
        let tree = FolderRegistry::new([
            folder(1, "materials"),
            folder(2, "sheets").under(code(1)),
            folder(3, "chipboard").under(code(2)),
        ])
        .expect("a tree");
        assert_eq!(tree.get(code(3)).map(Folder::label), Some("chipboard"));
        assert_eq!(tree.by_slug("sheets").map(Folder::code), Some(code(2)));
        assert_eq!(tree.len(), 3);
    }

    #[test]
    fn a_missing_parent_is_refused() {
        let refused = FolderRegistry::new([folder(1, "sheets").under(code(9))]);
        assert!(matches!(refused, Err(CatalogError::UnknownFolderParent { .. })));
    }

    #[test]
    fn a_cycle_is_refused() {
        let refused = FolderRegistry::new([folder(1, "a").under(code(2)), folder(2, "b").under(code(1))]);
        assert!(matches!(refused, Err(CatalogError::FolderCycle { .. })));
    }

    #[test]
    fn a_folder_that_points_at_itself_is_a_cycle() {
        let refused = FolderRegistry::new([folder(1, "a").under(code(1))]);
        assert!(matches!(refused, Err(CatalogError::FolderCycle { .. })));
    }

    #[test]
    fn a_chain_longer_than_the_limit_is_refused() {
        let mut rows = vec![folder(1, "root")];
        for value in 2..=MAX_FOLDER_DEPTH + 1 {
            rows.push(folder(value, &format!("f{value}")).under(code(value - 1)));
        }
        let refused = FolderRegistry::new(rows);
        assert!(matches!(refused, Err(CatalogError::FolderTooDeep { .. })));
    }
}
