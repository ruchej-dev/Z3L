//! A supplier's hardware set read into one package: its XML base and the documents beside it.
//!
//! A downloaded set is a folder tree of models and a Basis-Mebelshchik XML nomenclature base
//! (`docs/domain/basis-file.md` › Materials, the catalogue and the library set). The XML row and the
//! document join on **the article inside the document**, never on a file name: `Header.Article.Code`
//! is the key, and a document without one is reported by its file name rather than guessed at.
//!
//! The crate's layer keeps it honest: this module reads the XML rows and plans a package from plain
//! facts, while the shell reads the documents, converts each into our own scene file through
//! `crates/import` and hands the bytes over as a [`SetDocument`]. Nothing here opens a document or
//! parses a foreign format.
//!
//! What the plan writes:
//!
//! - one record per row with an article, carrying `article`, `thickness`, `color` and `picture` as
//!   its properties, the article as a foreign key of the set's own system, its unit row from the six
//!   spellings the corpus states, and the group path as the folder tree;
//! - the converted document as the record's part document and its thumbnail as an `Asset` picture;
//! - every supplier price as one quote overlay, because a supplier's number is a quote and never the
//!   shop's own price (`docs/domain/nomenclature.md` §11);
//! - a report naming every row without an article, every refused row and every document that matched
//!   no record or repeated another.

use std::collections::{BTreeMap, BTreeSet};

use units::Length;

use crate::catalogue::{Catalogue, Registries};
use crate::error::CatalogError;
use crate::external::ExternalSystemRegistry;
use crate::family::FamilyRegistry;
use crate::folder::{FolderCode, FolderRegistry, MAX_FOLDER_DEPTH};
use crate::item::{ExternalKey, ExternalSystemId, MAX_ITEM_NAME_CHARS, NomenclatureItem};
use crate::kind::{KindCode, KindRegistry, Trait};
use crate::money::{Currency, Money};
use crate::overlay::{Overlay, PriceOverlay};
use crate::part::{ContentHash, PartPath, PartRef};
use crate::property::{Asset, Date, PropertyCode, PropertyMode, PropertyRegistry, PropertyValue, Rgb};
use crate::set::SetRegistry;
use crate::slug::{MAX_SLUG_CHARS, Slug};
use crate::unit::{Quantity, UnitCode, UnitRegistry};
use crate::view::{ARTICLE_SLUG, COLOR_SLUG, THICKNESS_SLUG};
use crate::wire::{
    KindWire, PropertyTypeWire, PropertyWire, RegistryWire, SetEntryWire, SetWire, SystemWire, UnitWire,
};
use crate::write::{PackageDraft, PackageFile, WriteError};

/// The largest XML base this build reads, so a mistaken file cannot force an unbounded parse.
pub const MAX_BASE_BYTES: usize = 32 << 20;
/// The most rows one XML base may hold.
pub const MAX_BASE_ROWS: usize = 100_000;
/// The deepest XML element tree the reader walks.
const MAX_XML_DEPTH: usize = 32;
/// The kind slug a set package files every imported record under.
pub const HARDWARE_KIND_SLUG: &str = "hardware";
/// The property slug naming the record's picture asset.
pub const PICTURE_SLUG: &str = "picture";
/// The property code of `article` in a set package.
#[cfg(test)]
const PROPERTY_ARTICLE: u16 = 1;
/// The property code of `thickness` in a set package.
#[cfg(test)]
const PROPERTY_THICKNESS: u16 = 2;
/// The property code of `color` in a set package.
#[cfg(test)]
const PROPERTY_COLOR: u16 = 3;
/// The property code of `picture` in a set package.
#[cfg(test)]
const PROPERTY_PICTURE: u16 = 4;
/// The unit code of a piece (`шт`).
#[cfg(test)]
const UNIT_PIECE: u16 = 1;
/// The unit code of a set or kit (`компл`).
#[cfg(test)]
const UNIT_SET: u16 = 2;
/// The unit code of a metre (`м`, `пог. м`).
/// The largest thickness property value a row may carry, in micrometres (1 m).
const MAX_THICKNESS_UM: i64 = 1_000_000;
/// The largest article text a row may carry, in characters.
const MAX_ARTICLE_CHARS: usize = 128;

/// Why an XML nomenclature base could not be read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BaseError {
    /// The file is larger than this build reads.
    #[error("the XML base is {bytes} bytes; the limit is {max}")]
    TooLarge {
        /// The size of the file.
        bytes: usize,
        /// The supported maximum.
        max: usize,
    },
    /// The bytes are not UTF-8.
    #[error("the XML base is not UTF-8 at byte {at}")]
    Utf8 {
        /// The byte position where UTF-8 decoding failed.
        at: usize,
    },
    /// The XML is not well formed.
    #[error("the XML base is malformed at byte {at}: {reason}")]
    Malformed {
        /// The byte offset of the problem.
        at: usize,
        /// What is wrong, in the words a person reads.
        reason: String,
    },
    /// The base carries more records than this build accepts.
    #[error("the XML base holds more than {max} records")]
    TooManyRows {
        /// The supported maximum.
        max: usize,
    },
}

/// Why a set could not be planned.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SetError {
    /// A row, a registry or the record set the loader would refuse.
    #[error(transparent)]
    Catalog(#[from] CatalogError),
    /// The draft itself is not one the writer accepts.
    #[error(transparent)]
    Write(#[from] WriteError),
    /// The directory has no free code left for one registry family.
    #[error("the directory has no free {row} code left")]
    Full {
        /// What ran out of codes.
        row: &'static str,
    },
}

/// One `<Material>` row of a Basis XML nomenclature base, as the file states it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BaseRow {
    /// The supplier's article code, empty when the row states none.
    pub article: String,
    /// The name a person reads.
    pub name: String,
    /// The slash-separated catalogue path the row states.
    pub group: String,
    /// The raw `Unit_Measure` spelling.
    pub unit: String,
    /// The raw `Price` spelling, in major currency units.
    pub price: String,
    /// The raw `Thickness` spelling, in millimetres.
    pub thickness: String,
    /// The raw `Color` integer, a .NET ARGB number.
    pub color: String,
    /// The raw `Color_HEX` spelling, six hexadecimal digits.
    pub color_hex: String,
    /// The raw `NoAvailable` flag.
    pub no_available: String,
}

/// Reads a Basis XML nomenclature base into its `<Material>` rows.
///
/// The grammar is the measured one: UTF-8 with a BOM, one root `Database > Materials > Material*`,
/// every field a child element. A malformed file is a sentence naming the byte, never a partially
/// read base.
pub fn read_base(bytes: &[u8]) -> Result<Vec<BaseRow>, BaseError> {
    if bytes.len() > MAX_BASE_BYTES {
        return Err(BaseError::TooLarge { bytes: bytes.len(), max: MAX_BASE_BYTES });
    }
    let text = std::str::from_utf8(bytes).map_err(|error| BaseError::Utf8 { at: error.valid_up_to() })?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let root = Element::parse(text)?;
    let mut rows = Vec::new();
    collect_materials(&root, &mut rows)?;
    Ok(rows)
}

/// One XML element: its tag name, its own text and its children.
#[derive(Clone, Debug)]
struct Element {
    name: String,
    text: String,
    children: Vec<Element>,
}

impl Element {
    /// Parses one well-formed XML document, refusing malformed nesting and an unbounded depth.
    fn parse(text: &str) -> Result<Self, BaseError> {
        let mut stack: Vec<Element> = Vec::new();
        let mut root: Option<Element> = None;
        let mut at = 0usize;
        let bytes = text.as_bytes();
        while at < bytes.len() {
            let Some(open) = text[at..].find('<') else {
                let tail = &text[at..];
                if let Some(top) = stack.last_mut() {
                    append_text(top, tail, bytes.len())?;
                } else if !tail.trim().is_empty() {
                    return Err(malformed(at, "text outside the document root"));
                }
                break;
            };
            let open_at = at.saturating_add(open);
            if open_at > at {
                let chunk = &text[at..open_at];
                if let Some(top) = stack.last_mut() {
                    append_text(top, chunk, open_at)?;
                } else if !chunk.trim().is_empty() {
                    return Err(malformed(at, "text outside the document root"));
                }
            }
            if text[open_at..].starts_with("<?") {
                let Some(end) = text[open_at..].find("?>") else {
                    return Err(malformed(open_at, "an XML declaration is not closed"));
                };
                at = open_at.saturating_add(end).saturating_add(2);
                continue;
            }
            if text[open_at..].starts_with("<!--") {
                let Some(end) = text[open_at..].find("-->") else {
                    return Err(malformed(open_at, "an XML comment is not closed"));
                };
                at = open_at.saturating_add(end).saturating_add(3);
                continue;
            }
            if text[open_at..].starts_with("<![CDATA[") {
                let Some(end) = text[open_at..].find("]]>") else {
                    return Err(malformed(open_at, "a CDATA section is not closed"));
                };
                let start = open_at.saturating_add(9);
                let data = text.get(start..open_at.saturating_add(end)).unwrap_or("");
                let Some(top) = stack.last_mut() else {
                    return Err(malformed(open_at, "a CDATA section outside the document root"));
                };
                top.text.push_str(data);
                at = open_at.saturating_add(end).saturating_add(3);
                continue;
            }
            if text[open_at..].starts_with("<!") {
                let Some(end) = text[open_at..].find('>') else {
                    return Err(malformed(open_at, "a declaration is not closed"));
                };
                at = open_at.saturating_add(end).saturating_add(1);
                continue;
            }
            let Some(close) = find_tag_end(text, open_at.saturating_add(1)) else {
                return Err(malformed(open_at, "a tag is not closed"));
            };
            let inner = text.get(open_at.saturating_add(1)..close).unwrap_or("");
            if let Some(name) = inner.strip_prefix('/') {
                let name = name.trim();
                let Some(top) = stack.pop() else {
                    return Err(malformed(open_at, "an end tag has no open element"));
                };
                if top.name != name {
                    return Err(malformed(open_at, format!("end tag `{name}` closes `{}`", top.name)));
                }
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(top);
                } else if root.replace(top).is_some() {
                    return Err(malformed(open_at, "the document has two roots"));
                }
            } else {
                let self_closing = inner.ends_with('/');
                let body = inner.trim_end_matches('/').trim();
                let name = body.split(|ch: char| ch.is_whitespace()).next().unwrap_or("").trim();
                if name.is_empty() {
                    return Err(malformed(open_at, "a tag has no name"));
                }
                if !name.chars().all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | ':')) {
                    return Err(malformed(open_at, format!("`{name}` is not an element name")));
                }
                if stack.len() >= MAX_XML_DEPTH {
                    return Err(malformed(open_at, format!("the tree nests deeper than {MAX_XML_DEPTH} levels")));
                }
                let element = Element { name: name.to_owned(), text: String::new(), children: Vec::new() };
                if self_closing {
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(element);
                    } else if root.replace(element).is_some() {
                        return Err(malformed(open_at, "the document has two roots"));
                    }
                } else {
                    stack.push(element);
                }
            }
            at = close.saturating_add(1);
        }
        if !stack.is_empty() {
            let name = stack.last().map(|element| element.name.as_str()).unwrap_or("");
            return Err(malformed(bytes.len(), format!("element `{name}` is never closed")));
        }
        root.ok_or_else(|| malformed(0, "the base holds no root element"))
    }
}

/// The offset of the `>` that closes a tag, skipping quoted attribute values.
fn find_tag_end(text: &str, from: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut quote: Option<u8> = None;
    let mut at = from;
    while let Some(&byte) = bytes.get(at) {
        match quote {
            Some(wanted) if byte == wanted => quote = None,
            Some(_) => {}
            None if byte == b'"' || byte == b'\'' => quote = Some(byte),
            None if byte == b'>' => return Some(at),
            None => {}
        }
        at = at.saturating_add(1);
    }
    None
}

/// Appends decoded character data to an element's text.
fn append_text(element: &mut Element, raw: &str, at: usize) -> Result<(), BaseError> {
    element.text.push_str(&unescape(raw, at)?);
    Ok(())
}

/// Decodes the five XML entities and numeric character references.
fn unescape(raw: &str, at: usize) -> Result<String, BaseError> {
    if !raw.contains('&') {
        return Ok(raw.to_owned());
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(index) = rest.find('&') {
        out.push_str(rest.get(..index).unwrap_or(""));
        let after = rest.get(index.saturating_add(1)..).unwrap_or("");
        let Some(end) = after.find(';') else {
            return Err(malformed(at, "an entity is not closed"));
        };
        let name = after.get(..end).unwrap_or("");
        let decoded = match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ if name.starts_with("#x") || name.starts_with("#X") => {
                u32::from_str_radix(name.get(2..).unwrap_or(""), 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(|| malformed(at, format!("`&{name};` is not a character")))?
            }
            _ if name.starts_with('#') => name
                .get(1..)
                .and_then(|digits| digits.parse::<u32>().ok())
                .and_then(char::from_u32)
                .ok_or_else(|| malformed(at, format!("`&{name};` is not a character")))?,
            _ => return Err(malformed(at, format!("`&{name};` is not an XML entity"))),
        };
        out.push(decoded);
        rest = after.get(end.saturating_add(1)..).unwrap_or("");
    }
    out.push_str(rest);
    Ok(out)
}

fn malformed(at: usize, reason: impl Into<String>) -> BaseError {
    BaseError::Malformed { at, reason: reason.into() }
}

/// Finds every `Material` element and turns it into a row.
fn collect_materials(root: &Element, rows: &mut Vec<BaseRow>) -> Result<(), BaseError> {
    let mut stack: Vec<(&Element, u32)> = vec![(root, 1)];
    while let Some((element, depth)) = stack.pop() {
        if depth as usize > MAX_XML_DEPTH {
            return Err(malformed(0, format!("the tree nests deeper than {MAX_XML_DEPTH} levels")));
        }
        if element.name == "Material" {
            if rows.len() >= MAX_BASE_ROWS {
                return Err(BaseError::TooManyRows { max: MAX_BASE_ROWS });
            }
            rows.push(row_of(element));
            continue;
        }
        for child in element.children.iter().rev() {
            stack.push((child, depth.saturating_add(1)));
        }
    }
    Ok(())
}

/// One row's fields, by the element names the base uses.
fn row_of(element: &Element) -> BaseRow {
    let mut row = BaseRow::default();
    for child in &element.children {
        let value = child.text.trim().to_owned();
        match child.name.as_str() {
            "Article" => row.article = value,
            "Name" => row.name = value,
            "Group_Name" => row.group = value,
            "Unit_Measure" => row.unit = value,
            "Price" => row.price = value,
            "Thickness" => row.thickness = value,
            "Color" => row.color = value,
            "Color_HEX" => row.color_hex = value,
            "NoAvailable" => row.no_available = value,
            _ => {}
        }
    }
    row
}

/// What a set import needs to know that the tree does not hold: who the package is and which money
/// and day its quotes are written in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HardwareSetSpec {
    /// The package folder name, which is also how the directory connects it.
    pub folder: String,
    /// The package number its item ids carry.
    pub id: u32,
    /// The name a person reads in the package list.
    pub title: String,
    /// The foreign system the set's articles and quotes are known in.
    pub system: ExternalSystemId,
    /// The day the supplier's prices are quoted for.
    pub date: Date,
    /// The workshop's currency; the XML base states none.
    pub currency: Currency,
}

/// One `.fr3d` or `.f3d` document a caller read and converted for the import.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetDocument {
    /// The file name the report names it by.
    pub file: String,
    /// The article inside the document (`Header.Article.Code`), when it states one.
    pub article: Option<String>,
    /// Our own scene-file bytes the shell converted the document into, when conversion succeeded.
    pub part: Option<Vec<u8>>,
    /// The document's preview picture, when it carries one.
    pub thumbnail: Option<Vec<u8>>,
}

/// What the plan found and what it refused, in the words the status line shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetReport {
    /// How many records the package carries.
    pub records: usize,
    /// How many records have a supplier price quote.
    pub priced: usize,
    /// How many records carry a converted part document.
    pub parts: usize,
    /// How many records carry a picture.
    pub pictures: usize,
    /// Rows with no article, skipped and named by their own name (or `(unnamed)`).
    pub missing_article: Vec<String>,
    /// Rows refused for another reason, each a sentence naming the row.
    pub refused_rows: Vec<String>,
    /// Documents whose article matched no record, named by file.
    pub unmatched_documents: Vec<String>,
    /// Documents whose article another document had already claimed, named by file.
    pub duplicate_documents: Vec<String>,
    /// Values omitted from a record that was still written, each naming the row and the field.
    pub warnings: Vec<String>,
}

impl SetReport {
    /// One sentence for the status line, after the package landed.
    pub fn sentence(&self) -> String {
        let mut sentence = format!("{} records, {} prices", self.records, self.priced);
        if self.parts > 0 {
            sentence.push_str(&format!(", {} models", self.parts));
        }
        if self.pictures > 0 {
            sentence.push_str(&format!(", {} pictures", self.pictures));
        }
        let mut parts = Vec::new();
        if !self.missing_article.is_empty() {
            parts.push(format!("{} without an article", self.missing_article.len()));
        }
        if !self.refused_rows.is_empty() {
            parts.push(format!("{} refused", self.refused_rows.len()));
        }
        if !self.unmatched_documents.is_empty() {
            parts.push(format!("{} documents matched no record", self.unmatched_documents.len()));
        }
        if !self.duplicate_documents.is_empty() {
            parts.push(format!("{} repeated an article", self.duplicate_documents.len()));
        }
        if !parts.is_empty() {
            sentence.push_str(" — ");
            sentence.push_str(&parts.join("; "));
        }
        sentence
    }
}

/// The codes and slugs the connected packages already claim, so a new package never redeclares one.
#[derive(Default)]
struct Taken {
    codes: BTreeSet<u16>,
    slugs: BTreeSet<String>,
}

/// One registry family's taken codes and slugs, plus the foreign systems already declared.
#[derive(Default)]
struct Usage {
    kinds: Taken,
    properties: Taken,
    sets: Taken,
    units: Taken,
    folders: Taken,
    systems: BTreeSet<String>,
}

impl Usage {
    /// Reads what the directory already holds.
    fn of(catalogue: &Catalogue) -> Self {
        let mut usage = Self::default();
        for row in catalogue.kinds().iter() {
            usage.kinds.codes.insert(row.code().get());
            usage.kinds.slugs.insert(row.slug().as_str().to_owned());
        }
        for row in catalogue.properties().iter() {
            usage.properties.codes.insert(row.code().get());
            usage.properties.slugs.insert(row.slug().as_str().to_owned());
        }
        for row in catalogue.sets().iter() {
            usage.sets.codes.insert(row.code().get());
            usage.sets.slugs.insert(row.slug().as_str().to_owned());
        }
        for row in catalogue.units().iter() {
            usage.units.codes.insert(row.code().get());
            usage.units.slugs.insert(row.slug().as_str().to_owned());
        }
        for row in catalogue.folders().iter() {
            usage.folders.codes.insert(row.code().get());
            usage.folders.slugs.insert(row.slug().as_str().to_owned());
        }
        for row in catalogue.systems().iter() {
            usage.systems.insert(row.id().as_str().to_owned());
        }
        usage
    }
}

impl Taken {
    /// The smallest positive code no connected package claims.
    fn next_code(&mut self, what: &'static str) -> Result<u16, SetError> {
        for code in 1..=u16::MAX {
            if self.codes.insert(code) {
                return Ok(code);
            }
        }
        Err(SetError::Full { row: what })
    }

    /// A slug the directory does not hold: the desired word when it is free, else one prefixed by
    /// the supplier's own system id, then numbered until it is.
    fn unique_slug(&mut self, desired: &str, prefix: &str) -> String {
        if self.slugs.insert(desired.to_owned()) {
            return desired.to_owned();
        }
        let base = truncate_slug(&format!("{prefix}-{desired}"));
        if self.slugs.insert(base.clone()) {
            return base;
        }
        let mut n = 2u32;
        loop {
            let candidate = truncate_slug(&format!("{base}-{n}"));
            if self.slugs.insert(candidate.clone()) {
                return candidate;
            }
            if n == u32::MAX {
                return candidate;
            }
            n = n.saturating_add(1);
        }
    }
}

/// The codes and slugs one set package's rows take, allocated around the directory's own rows.
struct Layout {
    kind_code: u16,
    kind_slug: String,
    set_code: u16,
    set_slug: String,
    article_code: u16,
    article_slug: String,
    thickness_code: u16,
    thickness_slug: String,
    color_code: u16,
    color_slug: String,
    picture_code: u16,
    picture_slug: String,
    piece_code: u16,
    piece_slug: String,
    set_unit_code: u16,
    set_unit_slug: String,
    metre_code: u16,
    metre_slug: String,
    square_metre_code: u16,
    square_metre_slug: String,
}

impl Layout {
    fn allocate(usage: &mut Usage, system: &str) -> Result<Self, SetError> {
        let article_code = usage.properties.next_code("a property")?;
        let thickness_code = usage.properties.next_code("a property")?;
        let color_code = usage.properties.next_code("a property")?;
        let picture_code = usage.properties.next_code("a property")?;
        let article_slug = usage.properties.unique_slug(ARTICLE_SLUG, system);
        let thickness_slug = usage.properties.unique_slug(THICKNESS_SLUG, system);
        let color_slug = usage.properties.unique_slug(COLOR_SLUG, system);
        let picture_slug = usage.properties.unique_slug(PICTURE_SLUG, system);
        let kind_code = usage.kinds.next_code("a kind")?;
        let kind_slug = usage.kinds.unique_slug(HARDWARE_KIND_SLUG, system);
        let set_code = usage.sets.next_code("a set")?;
        let set_slug = usage.sets.unique_slug("hardware", system);
        let piece_code = usage.units.next_code("a unit")?;
        let set_unit_code = usage.units.next_code("a unit")?;
        let metre_code = usage.units.next_code("a unit")?;
        let square_metre_code = usage.units.next_code("a unit")?;
        let piece_slug = usage.units.unique_slug("piece", system);
        let set_unit_slug = usage.units.unique_slug("set", system);
        let metre_slug = usage.units.unique_slug("m", system);
        let square_metre_slug = usage.units.unique_slug("sqm", system);
        Ok(Self {
            kind_code,
            kind_slug,
            set_code,
            set_slug,
            article_code,
            article_slug,
            thickness_code,
            thickness_slug,
            color_code,
            color_slug,
            picture_code,
            picture_slug,
            piece_code,
            piece_slug,
            set_unit_code,
            set_unit_slug,
            metre_code,
            metre_slug,
            square_metre_code,
            square_metre_slug,
        })
    }

    fn unit_code(&self, spelling: &str) -> Option<(u16, &str)> {
        match spelling {
            "шт" | "шт." | "piece" | "pcs" => Some((self.piece_code, "Piece")),
            "компл" | "компл." | "set" => Some((self.set_unit_code, "Set")),
            "м" | "пог. м" | "пог.м" | "m" => Some((self.metre_code, "Metre")),
            "кв.м" | "кв. м" | "м2" | "м²" | "sqm" => Some((self.square_metre_code, "Square metre")),
            _ => None,
        }
    }
}

/// A planned package ready for [`crate::FolderWriter::install_package`].
#[derive(Clone, Debug)]
pub struct SetBatch {
    draft: PackageDraft,
    report: SetReport,
}

impl SetBatch {
    /// Plans one package from XML-base rows and the documents the shell converted.
    ///
    /// Nothing is written: a malformed spec or an invalid registry is a refusal and the folder stays
    /// untouched. Row-level problems are reported instead, so one row without an article does not
    /// cost the other three thousand.
    pub fn plan(rows: Vec<BaseRow>, documents: Vec<SetDocument>, spec: HardwareSetSpec) -> Result<Self, SetError> {
        Self::plan_with(rows, documents, spec, &Catalogue::default())
    }

    /// The same plan against a directory that already holds packages: every code and slug the new
    /// package takes avoids the rows they claim, so installing beside a shop package stays readable.
    pub fn plan_with(
        rows: Vec<BaseRow>,
        documents: Vec<SetDocument>,
        spec: HardwareSetSpec,
        existing: &Catalogue,
    ) -> Result<Self, SetError> {
        let mut report = SetReport::default();
        let mut usage = Usage::of(existing);
        let mut system = spec.system.clone();
        let mut suffix = 2u32;
        while usage.systems.contains(system.as_str()) {
            let candidate = truncate_slug(&format!("{}-{suffix}", spec.system.as_str()));
            system = ExternalSystemId::new(candidate)?;
            suffix = suffix.saturating_add(1);
        }
        usage.systems.insert(system.as_str().to_owned());
        let layout = Layout::allocate(&mut usage, system.as_str())?;
        // First pass: which articles become records. A row without an article has no key to join on,
        // and a repeated article would make the join ambiguous.
        let mut kept: Vec<KeptRow> = Vec::new();
        let mut articles: BTreeSet<String> = BTreeSet::new();
        for row in rows {
            let article = row.article.trim().to_owned();
            let name = row.name.trim().to_owned();
            if article.is_empty() {
                let label = if name.is_empty() { "(unnamed)".to_owned() } else { name };
                report.missing_article.push(label);
                continue;
            }
            if article.chars().count() > MAX_ARTICLE_CHARS {
                report.refused_rows.push(format!(
                    "row `{name}`: the article is {} characters long; the limit is {MAX_ARTICLE_CHARS}",
                    article.chars().count()
                ));
                continue;
            }
            let name = if name.is_empty() { article.clone() } else { name };
            if name.chars().count() > MAX_ITEM_NAME_CHARS {
                report.refused_rows.push(format!(
                    "row `{}`: the name is {} characters long; the limit is {MAX_ITEM_NAME_CHARS}",
                    article,
                    name.chars().count()
                ));
                continue;
            }
            if !articles.insert(article.clone()) {
                report.refused_rows.push(format!("row `{name}` repeats article `{article}`"));
                continue;
            }
            kept.push(KeptRow { article, name, row });
        }

        // Which document joins which article, and what matched nothing.
        let mut by_article: BTreeMap<String, SetDocument> = BTreeMap::new();
        let kept_articles: BTreeSet<&str> = kept.iter().map(|entry| entry.article.as_str()).collect();
        for document in documents {
            let article = document.article.as_deref().map(str::trim).filter(|article| !article.is_empty());
            let Some(article) = article else {
                report.unmatched_documents.push(document.file.clone());
                continue;
            };
            if !kept_articles.contains(article) {
                report.unmatched_documents.push(document.file.clone());
                continue;
            }
            if by_article.contains_key(article) {
                report.duplicate_documents.push(document.file.clone());
                continue;
            }
            by_article.insert(article.to_owned(), document);
        }

        // The folder tree the group paths name.
        let mut folders = FolderTree::default();
        for entry in &kept {
            let path = group_segments(&entry.row.group);
            if path.len() > usize::from(MAX_FOLDER_DEPTH) {
                report.refused_rows.push(format!(
                    "row `{}`: the group path `{}` is deeper than {MAX_FOLDER_DEPTH} levels",
                    entry.name, entry.row.group
                ));
                continue;
            }
            folders.ensure(&path, &mut usage, system.as_str())?;
        }
        let folder_rows = folders.rows();

        let registry = registry(&system, &folder_rows, &layout);
        let rows = registry.rows()?;
        let registries = Registries {
            kinds: KindRegistry::new(rows.kinds)?,
            properties: PropertyRegistry::new(rows.properties)?,
            families: FamilyRegistry::new(rows.families)?,
            systems: ExternalSystemRegistry::new(rows.systems)?,
            sets: SetRegistry::new(rows.sets)?,
            units: UnitRegistry::new(rows.units)?,
            folders: FolderRegistry::new(rows.folders)?,
            axes: crate::axes::AxisRegistry::new(rows.axes)?,
        };

        let mut items = Vec::new();
        let mut quotes: Vec<(model::ItemId, Money)> = Vec::new();
        let mut files = Vec::new();
        let mut serial = 0u32;
        let mut taken_slugs: BTreeSet<String> = BTreeSet::new();
        for entry in kept {
            let path = group_segments(&entry.row.group);
            if path.len() > usize::from(MAX_FOLDER_DEPTH) {
                // Already reported above; the record would lose its folder, so it stays out.
                continue;
            }
            serial = serial.saturating_add(1);
            let Some(item_id) = model::ItemId::new(spec.id, serial) else {
                report.refused_rows.push(format!("row `{}`: no item id is left in the package", entry.name));
                break;
            };
            let slug = match unique_slug(&entry.article, serial, &mut taken_slugs) {
                Ok(slug) => slug,
                Err(error) => {
                    report.refused_rows.push(format!("row `{}`: {error}", entry.name));
                    continue;
                }
            };
            let mut props = BTreeMap::new();
            props.insert(prop_code(layout.article_code), PropertyValue::Text(entry.article.clone()));
            if let Some(raw) = entry.row.thickness.trim().strip_suffix("мм").or(Some(entry.row.thickness.trim()))
                && !raw.is_empty()
            {
                match parse_scaled(raw, 1_000u128) {
                    Ok(0) => {}
                    Ok(um) if um <= u64::try_from(MAX_THICKNESS_UM).unwrap_or(0) => {
                        let um = i64::try_from(um).unwrap_or(0);
                        props.insert(
                            prop_code(layout.thickness_code),
                            PropertyValue::Length(Length::from_micrometres(um)),
                        );
                    }
                    Ok(um) => report.warnings.push(format!(
                        "row `{}`: thickness {um} µm is outside the {MAX_THICKNESS_UM} µm limit, so it is left out",
                        entry.name
                    )),
                    Err(reason) => {
                        report
                            .warnings
                            .push(format!("row `{}`: thickness `{raw}` is not a length: {reason}", entry.name));
                    }
                }
            }
            if let Some(color) = row_color(&entry.row) {
                props.insert(prop_code(layout.color_code), PropertyValue::Color(color));
            } else if !entry.row.color_hex.trim().is_empty() && !matches!(entry.row.color.trim(), "" | "-1" | "0") {
                report.warnings.push(format!(
                    "row `{}`: colour `{}` is not a six-digit hexadecimal value",
                    entry.name,
                    entry.row.color_hex.trim()
                ));
            }
            let folder = folders.code(&path);
            let unit = unit_code(&layout, &entry.row.unit, &entry.name, &mut report);
            let mut item =
                NomenclatureItem::new(item_id, kind_code(layout.kind_code), entry.name.clone(), slug.clone(), props)?
                    .measured_in_optional(unit);
            if let Some(folder) = folder {
                item = item.filed_in(folder);
            }
            if no_available(&entry.row.no_available) {
                item = item.archived();
            }
            let external = ExternalKey::new(system.clone(), entry.article.clone())?;
            item = item.with_external(external)?;

            if let Some(document) = by_article.get(&entry.article) {
                if let Some(part) = document.part.as_deref().filter(|bytes| !bytes.is_empty()) {
                    let text = format!("parts/{}.z3l", slug.as_str());
                    match PartPath::new(text.clone()) {
                        Ok(path) => {
                            let hash = ContentHash::of_bytes(part);
                            item = item.with_part(PartRef::new(path, hash, None));
                            files.push(PackageFile::part(&text, part.to_vec()));
                            report.parts = report.parts.saturating_add(1);
                        }
                        Err(_) => {
                            report.warnings.push(format!("row `{}`: the part path is not a package path", entry.name));
                        }
                    }
                }
                if let Some(image) = document.thumbnail.as_deref().filter(|bytes| !bytes.is_empty()) {
                    let relative = format!("pictures/{}.png", slug.as_str());
                    let hash = ContentHash::of_bytes(image);
                    if let Ok(asset) = Asset::new(relative.clone(), hash.as_str()) {
                        item = item.with_prop(prop_code(layout.picture_code), PropertyValue::Asset(asset));
                        files.push(PackageFile::asset(&relative, image.to_vec()));
                        report.pictures = report.pictures.saturating_add(1);
                    }
                }
            }

            let price_text = entry.row.price.trim();
            if !price_text.is_empty() {
                match parse_scaled(price_text, u64::from(spec.currency.minor_scale())) {
                    Ok(0) => {}
                    Ok(minor) => {
                        quotes.push((item_id, Money::from_minor(minor)));
                    }
                    Err(reason) => {
                        report
                            .warnings
                            .push(format!("row `{}`: price `{price_text}` is not money: {reason}", entry.name));
                    }
                }
            }
            items.push(item);
        }
        report.records = items.len();
        report.priced = quotes.len();

        // The cheapest gate there is: the directory the reader would build decides, and the overlay
        // is checked against the same records.
        let catalogue = Catalogue::new(items.clone(), registries)?;
        let mut overlays = Vec::new();
        if !quotes.is_empty() {
            let name = format!("prices-{}", system.as_str());
            let overlay = PriceOverlay::new(name, system.clone(), spec.date, spec.currency.clone(), quotes)?;
            overlays.push(Overlay::Prices(overlay));
        }
        let _ = catalogue.with_overlays(overlays.clone())?;

        let mut draft = PackageDraft::new(spec.folder, spec.id, spec.title, registry)?;
        for item in items {
            draft.push_item(item);
        }
        for overlay in overlays {
            draft.push_overlay(overlay);
        }
        for file in files {
            draft.push_file(file)?;
        }
        Ok(Self { draft, report })
    }

    /// What the plan found and refused.
    pub const fn report(&self) -> &SetReport {
        &self.report
    }

    /// The package draft the writer installs.
    pub fn into_parts(self) -> (PackageDraft, SetReport) {
        (self.draft, self.report)
    }
}

/// A row that will become a record.
struct KeptRow {
    article: String,
    name: String,
    row: BaseRow,
}

/// The folder rows a group-path tree names.
#[derive(Default)]
struct FolderTree {
    rows: Vec<crate::wire::FolderWire>,
    codes: BTreeMap<(Option<u16>, String), u16>,
}

impl FolderTree {
    /// Makes sure every path segment exists, allocating a code and slug the directory does not hold.
    fn ensure(&mut self, path: &[String], usage: &mut Usage, system: &str) -> Result<(), SetError> {
        let mut parent = None;
        for segment in path {
            let key = (parent, segment.clone());
            if let Some(code) = self.codes.get(&key).copied() {
                parent = Some(code);
                continue;
            }
            let code = usage.folders.next_code("a folder")?;
            let slug = usage.folders.unique_slug(&format!("folder-{code}"), system);
            self.rows.push(crate::wire::FolderWire { code, slug, label: segment.clone(), parent });
            self.codes.insert(key, code);
            parent = Some(code);
        }
        Ok(())
    }

    /// The folder code for the full path, when the tree carries it.
    fn code(&self, path: &[String]) -> Option<FolderCode> {
        let mut parent = None;
        for segment in path {
            let code = *self.codes.get(&(parent, segment.clone()))?;
            parent = Some(code);
        }
        FolderCode::new(parent?)
    }

    fn rows(&self) -> Vec<crate::wire::FolderWire> {
        self.rows.clone()
    }
}

/// The registry one set package declares: its kind, property rows, set, units and folders.
fn registry(system: &ExternalSystemId, folders: &[crate::wire::FolderWire], layout: &Layout) -> RegistryWire {
    let mut registry = RegistryWire::new();
    registry.kinds.push(KindWire {
        code: layout.kind_code,
        slug: layout.kind_slug.clone(),
        label: "Hardware".to_owned(),
        accepts: Vec::new(),
        required: Vec::new(),
        sets: vec![layout.set_slug.clone()],
        axes: Vec::new(),
        traits: vec![Trait::Bought],
    });
    registry.properties.extend([
        PropertyWire {
            code: layout.article_code,
            slug: layout.article_slug.clone(),
            label: "Article".to_owned(),
            mode: PropertyMode::Single,
            ty: PropertyTypeWire::Text { max_chars: MAX_ARTICLE_CHARS },
        },
        PropertyWire {
            code: layout.thickness_code,
            slug: layout.thickness_slug.clone(),
            label: "Thickness".to_owned(),
            mode: PropertyMode::Single,
            ty: PropertyTypeWire::Length { min_um: 0, max_um: MAX_THICKNESS_UM },
        },
        PropertyWire {
            code: layout.color_code,
            slug: layout.color_slug.clone(),
            label: "Colour".to_owned(),
            mode: PropertyMode::Single,
            ty: PropertyTypeWire::Color,
        },
        PropertyWire {
            code: layout.picture_code,
            slug: layout.picture_slug.clone(),
            label: "Picture".to_owned(),
            mode: PropertyMode::Single,
            ty: PropertyTypeWire::Asset,
        },
    ]);
    registry.sets.push(SetWire {
        code: layout.set_code,
        slug: layout.set_slug.clone(),
        label: "Hardware".to_owned(),
        entries: vec![
            SetEntryWire { property: layout.article_code, required: true, default: None },
            SetEntryWire { property: layout.thickness_code, required: false, default: None },
            SetEntryWire { property: layout.color_code, required: false, default: None },
            SetEntryWire { property: layout.picture_code, required: false, default: None },
        ],
    });
    registry.units.extend([
        UnitWire {
            code: layout.piece_code,
            slug: layout.piece_slug.clone(),
            label: "Piece".to_owned(),
            quantity: Quantity::Count,
            scale: 1,
            decimals: 0,
        },
        UnitWire {
            code: layout.set_unit_code,
            slug: layout.set_unit_slug.clone(),
            label: "Set".to_owned(),
            quantity: Quantity::Count,
            scale: 1,
            decimals: 0,
        },
        UnitWire {
            code: layout.metre_code,
            slug: layout.metre_slug.clone(),
            label: "Metre".to_owned(),
            quantity: Quantity::Length,
            scale: 1_000_000,
            decimals: 3,
        },
        UnitWire {
            code: layout.square_metre_code,
            slug: layout.square_metre_slug.clone(),
            label: "Square metre".to_owned(),
            quantity: Quantity::Area,
            scale: 1_000_000,
            decimals: 3,
        },
    ]);
    registry.folders.extend(folders.iter().cloned());
    registry.systems.push(SystemWire { id: system.as_str().to_owned(), label: system.as_str().to_owned() });
    registry
}

/// A code that is always a property code: a constant table cannot fail.
fn prop_code(value: u16) -> PropertyCode {
    PropertyCode::new(value).unwrap_or(PropertyCode::MIN)
}

fn kind_code(value: u16) -> KindCode {
    KindCode::new(value).unwrap_or(KindCode::MIN)
}

/// The unit row a `Unit_Measure` spelling names, when it is one of the corpus's six spellings.
fn unit_code(layout: &Layout, raw: &str, row_name: &str, report: &mut SetReport) -> Option<crate::unit::UnitCode> {
    let spelling = raw.trim().to_lowercase();
    if spelling.is_empty() {
        return None;
    }
    match layout.unit_code(spelling.as_str()) {
        Some((code, _)) => UnitCode::new(code),
        None => {
            report
                .warnings
                .push(format!("row `{row_name}`: the unit `{raw}` is not one this build maps, so it is left out"));
            None
        }
    }
}

/// A small convenience so the record builder reads in one chain.
trait MeasuredInOptional {
    fn measured_in_optional(self, unit: Option<crate::unit::UnitCode>) -> Self;
}

impl MeasuredInOptional for NomenclatureItem {
    fn measured_in_optional(self, unit: Option<crate::unit::UnitCode>) -> Self {
        match unit {
            Some(unit) => self.measured_in(unit),
            None => self,
        }
    }
}

/// The folder path a `Group_Name` states: slash-separated segments, trimmed and non-empty.
fn group_segments(group: &str) -> Vec<String> {
    group.split('/').map(str::trim).filter(|segment| !segment.is_empty()).map(str::to_owned).collect()
}

/// Whether `NoAvailable` states that the record is retired.
fn no_available(raw: &str) -> bool {
    matches!(raw.trim().to_ascii_lowercase().as_str(), "y" | "yes" | "true" | "1")
}

/// The colour a row states: `Color_HEX` first, else the low 24 bits of the .NET ARGB integer.
fn row_color(row: &BaseRow) -> Option<Rgb> {
    let hex = row.color_hex.trim().trim_start_matches('#');
    if hex.len() == 6
        && let Ok(value) = u32::from_str_radix(hex, 16)
    {
        return Some(Rgb::new(((value >> 16) & 0xff) as u8, ((value >> 8) & 0xff) as u8, (value & 0xff) as u8));
    }
    let value = row.color.trim().parse::<i64>().ok()?;
    if value < 0 {
        return None;
    }
    let value = u32::try_from(value).ok()?;
    Some(Rgb::new(((value >> 16) & 0xff) as u8, ((value >> 8) & 0xff) as u8, (value & 0xff) as u8))
}

/// A non-negative decimal `text` times `scale`, rounded half away from zero to whole units.
fn parse_scaled(text: &str, scale: impl Into<u128>) -> Result<u64, String> {
    let text = text.trim().replace(',', ".");
    if text.is_empty() {
        return Err("it is empty".to_owned());
    }
    if text.starts_with('-') {
        return Err("a negative number is not a size or a price".to_owned());
    }
    let scale = scale.into();
    if scale == 0 {
        return Err("the currency has no minor scale".to_owned());
    }
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (text.as_str(), ""),
    };
    if whole.is_empty() && fraction.is_empty() {
        return Err("it has no digits".to_owned());
    }
    if !whole.chars().all(|ch| ch.is_ascii_digit()) || !fraction.chars().all(|ch| ch.is_ascii_digit()) {
        return Err("it carries something besides digits and one decimal point".to_owned());
    }
    let whole = if whole.is_empty() { 0u128 } else { whole.parse::<u128>().map_err(|_| "it is too large")? };
    let mut scaled = whole.checked_mul(scale).ok_or_else(|| "it is too large".to_owned())?;
    let digits = scale.to_string().len().saturating_sub(1);
    let mut fraction_value = 0u128;
    if !fraction.is_empty() {
        let mut digits_kept = fraction.chars().take(digits).collect::<String>();
        while digits_kept.len() < digits {
            digits_kept.push('0');
        }
        if !digits_kept.is_empty() {
            fraction_value = digits_kept.parse::<u128>().map_err(|_| "it is too large".to_owned())?;
        }
        if let Some(dropped) = fraction.chars().nth(digits).and_then(|ch| ch.to_digit(10))
            && dropped >= 5
        {
            fraction_value = fraction_value.checked_add(1).ok_or_else(|| "it is too large".to_owned())?;
            if fraction_value >= scale {
                fraction_value = 0;
                scaled = scaled.checked_add(scale).ok_or_else(|| "it is too large".to_owned())?;
            }
        }
    }
    scaled = scaled.checked_add(fraction_value).ok_or_else(|| "it is too large".to_owned())?;
    u64::try_from(scaled).map_err(|_| "it is too large".to_owned())
}

/// One ASCII slug for an article, unique in the package and falling back to the serial when the
/// article has no ASCII letters or digits.
fn unique_slug(article: &str, serial: u32, taken: &mut BTreeSet<String>) -> Result<Slug, CatalogError> {
    let mut base = String::new();
    let mut dash = false;
    for ch in article.chars() {
        if ch.is_ascii_alphanumeric() {
            base.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !base.is_empty() {
            base.push('-');
            dash = true;
        }
    }
    while base.ends_with('-') {
        base.pop();
    }
    if base.is_empty() {
        base = format!("item-{serial}");
    }
    let candidate = truncate_slug(&base);
    if taken.insert(candidate.clone()) {
        return Slug::new(candidate);
    }
    let suffix = format!("-{serial}");
    let stem = truncate_slug(&format!("{candidate}{suffix}"));
    let slug = Slug::new(stem.clone())?;
    if taken.insert(stem) {
        return Ok(slug);
    }
    let mut n = 2u32;
    loop {
        let text = truncate_slug(&format!("{candidate}-{n}"));
        if taken.insert(text.clone()) {
            return Slug::new(text);
        }
        if n == u32::MAX {
            return Ok(slug);
        }
        n = n.saturating_add(1);
    }
}

/// Cuts a slug to the length limit without leaving a trailing dash, keeping at least one character.
fn truncate_slug(text: &str) -> String {
    let mut value: String = text.chars().take(MAX_SLUG_CHARS).collect();
    while value.len() > 1 && value.ends_with('-') {
        value.pop();
    }
    if value.is_empty() { "item".to_owned() } else { value }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    const BASE: &str = "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<Database><Materials>\
<Material><Article>A-100</Article><Name>Hinge 35</Name><Group_Name>Hinges/SALICE/Clip</Group_Name><Unit_Measure>шт</Unit_Measure><Price>110.61</Price><Thickness>7.5</Thickness><Color_HEX>F6B67F</Color_HEX><NoAvailable>N</NoAvailable></Material>\
<Material><Article>A-200</Article><Name>Shelf pin &amp; cap</Name><Group_Name>Fixings</Group_Name><Unit_Measure>компл.</Unit_Measure><Price>0</Price><Thickness>0</Thickness><Color>-1</Color><NoAvailable>Y</NoAvailable></Material>\
<Material><Article></Article><Name>Unnamed row</Name><Group_Name>Loose</Group_Name><Unit_Measure>шт</Unit_Measure></Material>\
</Materials></Database>";

    fn spec() -> HardwareSetSpec {
        HardwareSetSpec {
            folder: "supplier".to_owned(),
            id: 2,
            title: "Supplier".to_owned(),
            system: ExternalSystemId::new("supplier").expect("a system"),
            date: Date::new(2026, 12, 15).expect("a date"),
            currency: Currency::new("RUB", 100).expect("a currency"),
        }
    }

    #[test]
    fn an_xml_base_is_read_row_by_row_with_its_fields_and_entities() {
        let rows = read_base(BASE.as_bytes()).expect("a well-formed base");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].article, "A-100");
        assert_eq!(rows[0].name, "Hinge 35");
        assert_eq!(rows[0].group, "Hinges/SALICE/Clip");
        assert_eq!(rows[0].unit, "шт");
        assert_eq!(rows[0].price, "110.61");
        assert_eq!(rows[0].thickness, "7.5");
        assert_eq!(rows[0].color_hex, "F6B67F");
        assert_eq!(rows[1].name, "Shelf pin & cap", "an entity is decoded, not kept as text");
        assert_eq!(rows[1].no_available, "Y");
        assert!(rows[2].article.is_empty());
    }

    #[test]
    fn a_malformed_base_is_a_sentence_naming_the_byte() {
        let broken = b"<Database><Materials><Material><Article>A</Article></Materials></Database>";
        let error = read_base(broken).expect_err("a mismatched end tag");
        assert!(error.to_string().contains("malformed at byte"), "{error}");
    }

    #[test]
    fn a_set_plans_records_folders_units_quotes_and_the_article_join() {
        let rows = read_base(BASE.as_bytes()).expect("a well-formed base");
        let documents = vec![
            SetDocument {
                file: "hinge.f3d".to_owned(),
                article: Some("A-100".to_owned()),
                part: Some(b"part-bytes".to_vec()),
                thumbnail: Some(b"png-bytes".to_vec()),
            },
            SetDocument {
                file: "orphan.fr3d".to_owned(),
                article: Some("A-999".to_owned()),
                part: Some(b"orphan".to_vec()),
                thumbnail: None,
            },
        ];
        let batch = SetBatch::plan(rows, documents, spec()).expect("a plan");
        let report = batch.report();
        assert_eq!(report.records, 2);
        assert_eq!(report.parts, 1);
        assert_eq!(report.pictures, 1);
        assert_eq!(report.priced, 1);
        assert_eq!(report.missing_article, ["Unnamed row"]);
        assert_eq!(report.unmatched_documents, ["orphan.fr3d"]);
        assert_eq!(report.refused_rows, Vec::<String>::new());

        let (draft, _) = batch.into_parts();
        let items = draft.items();
        let hinge = items.iter().find(|item| item.name() == "Hinge 35").expect("the hinge");
        assert_eq!(hinge.prop(prop_code(PROPERTY_ARTICLE)), Some(&PropertyValue::Text("A-100".to_owned())));
        assert_eq!(
            hinge.prop(prop_code(PROPERTY_THICKNESS)),
            Some(&PropertyValue::Length(Length::from_micrometres(7_500)))
        );
        assert_eq!(hinge.prop(prop_code(PROPERTY_COLOR)), Some(&PropertyValue::Color(Rgb::new(0xf6, 0xb6, 0x7f))));
        assert!(hinge.part().is_some(), "the joined document is the record's part");
        assert!(matches!(hinge.prop(prop_code(PROPERTY_PICTURE)), Some(PropertyValue::Asset(_))));
        let folder = hinge.folder().and_then(|code| draft.registry().folders.iter().find(|row| row.code == code.get()));
        assert_eq!(folder.map(|row| row.label.as_str()), Some("Clip"), "the group path reaches its leaf folder");
        assert_eq!(hinge.unit().map(|code| code.get()), Some(UNIT_PIECE), "the six spellings map to one unit row");

        let pin = items.iter().find(|item| item.name() == "Shelf pin & cap").expect("the pin");
        assert!(pin.is_archived(), "NoAvailable Y retires the record");
        assert_eq!(pin.unit().map(|code| code.get()), Some(UNIT_SET), "компл. is the set unit");
        assert!(pin.part().is_none(), "no document joined it");

        let overlays = draft.overlays();
        assert_eq!(overlays.len(), 1, "one overlay per batch");
        let Overlay::Prices(overlay) = &overlays[0] else { panic!("a price overlay") };
        assert_eq!(overlay.len(), 1);
        assert_eq!(overlay.price(hinge.id()), Some(Money::from_minor(11_061)), "110.61 rubles is 11061 kopeks");
        assert_eq!(overlay.source().as_str(), "supplier");

        assert_eq!(draft.files().len(), 2, "one part file and one picture file");
        assert!(draft.files().iter().any(|file| file.path().starts_with("parts/")));
        assert!(draft.files().iter().any(|file| file.path().starts_with("assets/pictures/")));
    }

    #[test]
    fn a_second_document_for_one_article_is_reported_and_not_stored_twice() {
        let rows = read_base(BASE.as_bytes()).expect("a well-formed base");
        let document = |file: &str| SetDocument {
            file: file.to_owned(),
            article: Some("A-100".to_owned()),
            part: Some(file.as_bytes().to_vec()),
            thumbnail: None,
        };
        let batch = SetBatch::plan(rows, vec![document("first.f3d"), document("second.f3d")], spec()).expect("a plan");
        assert_eq!(batch.report().parts, 1, "the first document joins the record");
        assert_eq!(batch.report().duplicate_documents, ["second.f3d"]);
    }

    #[test]
    fn a_decimal_price_is_converted_to_minor_units_by_the_currency_scale() {
        assert_eq!(parse_scaled("110.61", 100u128), Ok(11_061));
        assert_eq!(parse_scaled("70", 100u128), Ok(7_000));
        assert_eq!(parse_scaled("7.5", 1_000u128), Ok(7_500));
        assert_eq!(parse_scaled("0.9999", 1_000u128), Ok(1_000), "rounds the dropped digit half away");
        assert!(parse_scaled("abc", 100u128).is_err());
        assert!(parse_scaled("-1", 100u128).is_err());
    }
}
