//! The item envelope: one record of one package, and nothing a consumer may special-case.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use model::{Appearance, ClassCode, ItemId, MaterialRef};
use serde::{Deserialize, Serialize};

use crate::catalogue::Catalogue;
use crate::error::CatalogError;
use crate::kind::KindCode;
use crate::part::PartRef;
use crate::property::{PropertyCode, PropertySet};
use crate::slug::Slug;

/// The longest item name a package may carry.
pub const MAX_ITEM_NAME_CHARS: usize = 120;

/// The most external keys one item may name.
pub const MAX_EXTERNAL_KEYS: usize = 8;

/// A foreign system an item is known in: `1c`, `erp`, `supplier-egger`.
///
/// A registry id rather than a free string, so `1C` and `1с` cannot become two worlds (`§5.3`). It
/// is a slug because that is exactly what it must be: an ASCII name nobody localises.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ExternalSystemId(Slug);

impl ExternalSystemId {
    /// Validates a system id.
    pub fn new(text: impl Into<String>) -> Result<Self, CatalogError> {
        Slug::new(text).map(Self)
    }

    /// The id as written.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl TryFrom<String> for ExternalSystemId {
    type Error = CatalogError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::new(text)
    }
}

impl From<ExternalSystemId> for String {
    fn from(id: ExternalSystemId) -> Self {
        id.0.into()
    }
}

/// One row of an item's foreign keys: which system, and the key that system uses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalKey {
    /// The system the key belongs to.
    pub system: ExternalSystemId,
    /// The key's value in that system.
    pub key: String,
}

impl ExternalKey {
    /// A row, refusing an empty key: nothing is matched by name, and nothing by an empty one.
    pub fn new(system: ExternalSystemId, key: impl Into<String>) -> Result<Self, CatalogError> {
        let key = key.into();
        if key.trim().is_empty() {
            return Err(CatalogError::Empty { row: "an external key" });
        }
        Ok(Self { system, key })
    }
}

/// One nomenclature record: an item of the directory.
///
/// The envelope is deliberately small (`§3`): an id, a kind, a name, a slug, an archived flag, typed
/// properties, the render appearance it wears and the foreign keys an importer fills. The part
/// document joins it with its reader, so no field exists here that nothing reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NomenclatureItem {
    id: ItemId,
    kind: KindCode,
    /// What the record *is*, in the registry that carries meaning (`docs/domain/classes.md`).
    ///
    /// The class is the record's own entity and not a reading of its part document: a leg is a
    /// support wherever it is drawn, and it is the class that tells a build, an order package and an
    /// insertion what may be done with the thing (ADR 0094, ADR 0267). A package whose class this
    /// build does not know is refused by name rather than guessed at ([`CatalogError`], §16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    class: Option<ClassCode>,
    /// The axes the record uses and the values it is offered in (`§11.1`, O40).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    axes: BTreeMap<String, Vec<crate::property::PropertyValue>>,
    /// The folder the record is filed under, when a workshop filed it (`§4.2`).
    #[serde(default)]
    folder: Option<crate::folder::FolderCode>,
    name: String,
    slug: Slug,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    props: PropertySet,
    /// The unit a stock count is read in, when the record names one (`§5.4`).
    #[serde(default)]
    unit: Option<crate::unit::UnitCode>,
    #[serde(default)]
    external: Vec<ExternalKey>,
    /// The family the record stands in for its kin in, when it belongs to one (`§6`).
    #[serde(default)]
    family: Option<crate::family::FamilyCode>,
    /// Where the record sits inside its family, from the reference sample outwards.
    #[serde(default)]
    rank: Option<u16>,
    /// The material of the render's library this record is made of (`§7`).
    ///
    /// A reference and never a description: the library is the render's own (`crates/materials`),
    /// the record only points at one of its numbers, and one edit to a material reaches every record
    /// that names it (ADR 0244). A board, an edge band and a handle speak the same way, because a
    /// material is a material whatever the kind is called.
    ///
    /// It carries a base and at most one finish (ADR 0243, O18): a veneer and a lacquer are two
    /// library records and the record stores the two numbers, never a resolved colour or gloss.
    ///
    /// It is called `render_material` because a workshop's own "material" is a *property* — chipboard,
    /// abs — and the render's is the picture the surface wears; the two words must not become one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    render_material: Option<Appearance>,
    /// The part document the record carries: a scene file inside its package, the hash it was linked
    /// against and the box it was measured at (`§8`, ADR 0149).
    ///
    /// A reference, never the geometry: the file is the package's, the reader is whoever holds the
    /// folder, and the record only says which version it was linked to. A hinge whose cup bore moved
    /// is a *notice* and a re-link, not a silent new version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    part: Option<PartRef>,
}

impl NomenclatureItem {
    /// Builds an item, refusing an empty name.
    pub fn new(
        id: ItemId,
        kind: KindCode,
        name: impl Into<String>,
        slug: Slug,
        props: PropertySet,
    ) -> Result<Self, CatalogError> {
        let name = name.into();
        let length = name.chars().count();
        if name.trim().is_empty() {
            return Err(CatalogError::Empty { row: "an item name" });
        }
        if length > MAX_ITEM_NAME_CHARS {
            return Err(CatalogError::TooLong { text: name, length, limit: MAX_ITEM_NAME_CHARS });
        }
        Ok(Self {
            id,
            kind,
            class: None,
            axes: BTreeMap::new(),
            folder: None,
            name,
            slug,
            archived: false,
            props,
            unit: None,
            external: Vec::new(),
            family: None,
            rank: None,
            render_material: None,
            part: None,
        })
    }

    /// What the record is, when the package classes it.
    ///
    /// A record without a class is a row this build counts and prices but cannot reason about: nothing
    /// refuses it, and every surface that needs the class says so in words rather than guessing.
    pub const fn class(&self) -> Option<ClassCode> {
        self.class
    }

    /// The same record, classed as `class`.
    pub fn classed_as(mut self, class: ClassCode) -> Self {
        self.class = Some(class);
        self
    }

    /// The axes the record uses and the values it offers on each (`§11.1`, O40).
    pub const fn axes(&self) -> &BTreeMap<String, Vec<crate::property::PropertyValue>> {
        &self.axes
    }

    /// Whether the record names any axis.
    pub fn has_axes(&self) -> bool {
        !self.axes.is_empty()
    }

    /// The same record using `axis` in the values `values` (in the package's own order).
    pub fn with_axis(mut self, axis: impl Into<String>, values: Vec<crate::property::PropertyValue>) -> Self {
        self.axes.insert(axis.into(), values);
        self
    }

    /// The folder the record is filed under, when a workshop filed it.
    pub const fn folder(&self) -> Option<crate::folder::FolderCode> {
        self.folder
    }

    /// The same record filed in `folder` (`§4.2`).
    pub fn filed_in(mut self, folder: crate::folder::FolderCode) -> Self {
        self.folder = Some(folder);
        self
    }

    /// The same record with no folder: an unfiled record is listed, not hidden.
    pub const fn unfiled(mut self) -> Self {
        self.folder = None;
        self
    }

    /// The unit the record's stock count is read in, when it names one.
    pub const fn unit(&self) -> Option<crate::unit::UnitCode> {
        self.unit
    }

    /// The same record measured in `unit` (`§5.4`).
    pub fn measured_in(mut self, unit: crate::unit::UnitCode) -> Self {
        self.unit = Some(unit);
        self
    }

    /// The same record made of `material` of the render's library (`§7`).
    ///
    /// A bare library record is the base alone; [`Self::with_appearance`] names a finish over it too.
    pub const fn with_render_material(mut self, material: MaterialRef) -> Self {
        self.render_material = Some(Appearance::base_only(material));
        self
    }

    /// The same record wearing `appearance`: a base and an optional finish over it (`§7`, O18).
    pub const fn with_appearance(mut self, appearance: Appearance) -> Self {
        self.render_material = Some(appearance);
        self
    }

    /// The render appearance the record wears, when it names one.
    ///
    /// The directory answers whether a record *has* the reference; whether the library still carries
    /// those numbers is not this crate's question, because the library is the render's (ADR 0244).
    pub const fn appearance(&self) -> Option<Appearance> {
        self.render_material
    }

    /// The base render material the record is made of, when it names one.
    pub const fn render_material(&self) -> Option<MaterialRef> {
        match self.render_material {
            Some(appearance) => Some(appearance.base()),
            None => None,
        }
    }

    /// The finish the record lays over its base, when its appearance names one.
    pub const fn render_finish(&self) -> Option<MaterialRef> {
        match self.render_material {
            Some(appearance) => appearance.finish(),
            None => None,
        }
    }

    /// The same record carrying a part document (`§8`).
    ///
    /// The caller has already checked the path and the hash when it built the [`PartRef`]; nothing
    /// here reads the file, because a snapshot holds no files.
    pub fn with_part(mut self, part: PartRef) -> Self {
        self.part = Some(part);
        self
    }

    /// The part document the record carries, when it carries one.
    pub const fn part(&self) -> Option<&PartRef> {
        self.part.as_ref()
    }

    /// The same item marked out of production: it still resolves, and every card says so.
    pub fn archived(mut self) -> Self {
        self.archived = true;
        self
    }

    /// The same record placed in `family` at `rank`, which is where a substitution reads it (`§10`).
    ///
    /// The registry decides whether the family exists and whether the rank is free; this value only
    /// carries what the package wrote.
    pub fn in_family(mut self, family: crate::family::FamilyCode, rank: Option<u16>) -> Self {
        self.family = Some(family);
        self.rank = rank;
        self
    }

    /// The family the record belongs to, when it belongs to one.
    pub const fn family(&self) -> Option<crate::family::FamilyCode> {
        self.family
    }

    /// Where the record sits inside its family, from the reference sample outwards.
    pub const fn rank(&self) -> Option<u16> {
        self.rank
    }

    /// The same item with one more foreign key.
    pub fn with_external(mut self, key: ExternalKey) -> Result<Self, CatalogError> {
        if self.external.len() >= MAX_EXTERNAL_KEYS {
            return Err(CatalogError::TooLong {
                text: format!("{} external keys", self.external.len() + 1),
                length: self.external.len() + 1,
                limit: MAX_EXTERNAL_KEYS,
            });
        }
        self.external.push(key);
        Ok(self)
    }

    /// The record's id.
    pub const fn id(&self) -> ItemId {
        self.id
    }

    /// The kind the record is of.
    pub const fn kind(&self) -> KindCode {
        self.kind
    }

    /// The name a person reads.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The record's slug, unique within its kind.
    pub const fn slug(&self) -> &Slug {
        &self.slug
    }

    /// The text a query matches this record by, folded to lower case once for the index.
    ///
    /// The record's *article* is its slug — a supplier writes the article number there — so a
    /// person searching for an article and one searching for a name type into the same field, and
    /// the foreign keys a shop knows the thing by are on the same line (ADR 0257). The parts are
    /// joined by a newline, which no name, slug or key carries, so a fragment cannot match across
    /// the seam of two of them.
    ///
    /// The fold is here and not in a query: a window may not lowercase a million rows on every
    /// keystroke, so the index holds the folded text and a query compares it as it stands (O26).
    pub fn search_text(&self) -> String {
        let length = self.name.len() + self.slug.as_str().len();
        let mut text = String::with_capacity(length);
        text.extend(self.name.chars().flat_map(char::to_lowercase));
        text.push('\n');
        text.extend(self.slug.as_str().chars().flat_map(char::to_lowercase));
        for key in &self.external {
            text.push('\n');
            text.extend(key.key.chars().flat_map(char::to_lowercase));
        }
        text
    }

    /// Whether the workshop retired the record; it still resolves.
    pub const fn is_archived(&self) -> bool {
        self.archived
    }

    /// Every property the record carries.
    pub const fn props(&self) -> &PropertySet {
        &self.props
    }

    /// One property's value, when the record carries it.
    pub fn prop(&self, code: PropertyCode) -> Option<&crate::property::PropertyValue> {
        self.props.get(&code)
    }

    /// The record's foreign keys.
    pub fn external(&self) -> &[ExternalKey] {
        &self.external
    }

    /// The same record with one property written over.
    ///
    /// An importer rewrites one row of one record at a time and cannot rebuild the envelope, so it
    /// edits the property set in place; the row rules are enforced where every write meets them, in
    /// the directory the writer validates before it touches the folder ([`crate::FolderWriter`]).
    pub fn with_prop(mut self, code: PropertyCode, value: crate::property::PropertyValue) -> Self {
        self.props.insert(code, value);
        self
    }

    /// Checks the record against the registries it names, and nothing else.
    ///
    /// A package's reader hands every row through this: an unknown kind, an unknown property, a
    /// missing required property, a property the kind does not accept, a value outside its range and
    /// a repeated foreign system are each refused with the row named.
    pub fn check(&self, directory: &Catalogue) -> Result<(), CatalogError> {
        let kind =
            directory.kinds().get(self.kind).ok_or(CatalogError::UnknownKind { item: self.id, kind: self.kind })?;
        // A class this build's registry does not assign is a package mistake: the code is a meaning,
        // and an unknown meaning is a sentence and never a silent reinterpretation (§4.5, ADR 0094).
        if let Some(class) = self.class
            && !class.is_assignable()
        {
            return Err(CatalogError::UnknownClass { item: self.id, class });
        }
        for code in self.props.keys() {
            let row = directory
                .properties()
                .get(*code)
                .ok_or(CatalogError::UnknownProperty { item: self.id, property: *code })?;
            if !kind.accepts().contains(code) {
                return Err(CatalogError::PropertyNotAccepted {
                    item: self.id,
                    kind: self.kind,
                    property: row.slug().to_string(),
                });
            }
            let value = self.props.get(code).ok_or(CatalogError::UnknownProperty { item: self.id, property: *code })?;
            row.check(value).map_err(|reason| CatalogError::Property {
                item: self.id,
                property: row.slug().to_string(),
                reason,
            })?;
            if let crate::property::PropertyValue::Ref(target) = value
                && directory.item(*target).is_none()
            {
                return Err(CatalogError::Property {
                    item: self.id,
                    property: row.slug().to_string(),
                    reason: format!("`{target}` is not an item of the connected packages"),
                });
            }
            // A price is read through the kind that carries it: the traits say what one price buys,
            // so a priced record whose kind names no unit cannot be answered and is refused here.
            if matches!(value, crate::property::PropertyValue::Money(_)) && kind.price_unit().is_none() {
                return Err(CatalogError::PriceWithoutUnit { item: self.id, kind: self.kind });
            }
        }
        for required in kind.required() {
            if !self.props.contains_key(required) {
                let property = directory
                    .properties()
                    .get(*required)
                    .map_or_else(|| required.to_string(), |row| row.slug().to_string());
                return Err(CatalogError::MissingProperty { item: self.id, kind: self.kind, property });
            }
        }
        if let Some(family) = self.family
            && directory.families().get(family).is_none()
        {
            return Err(CatalogError::UnknownFamily { code: family });
        }
        // Filing is data, so a folder no package declares is a row a card cannot draw: the record is
        // refused here rather than listed under a branch that has no name (`§4.2`).
        if let Some(folder) = self.folder
            && directory.folders().get(folder).is_none()
        {
            return Err(CatalogError::UnknownItemFolder { item: self.id, folder });
        }
        // A unit says what a stock count is read in, and a price is computed from the kind's own
        // trait: a length unit on a per-metre kind agrees, and a length unit on a per-sheet kind is
        // two readings of one number (§5.4).
        if let Some(unit) = self.unit {
            let row = directory
                .units()
                .get(unit)
                .ok_or(CatalogError::UnknownItemUnit { item: self.id, unit: unit.to_string() })?;
            let agrees = match kind.price_unit() {
                Some(crate::price::PriceUnit::Metre) => row.quantity() == crate::unit::Quantity::Length,
                Some(_) => row.quantity() != crate::unit::Quantity::Length,
                None => true,
            };
            if !agrees {
                return Err(CatalogError::UnitPriceDisagreement {
                    item: self.id,
                    kind: self.kind,
                    unit: row.slug().to_string(),
                });
            }
        }
        let mut systems: BTreeSet<&str> = BTreeSet::new();
        for key in &self.external {
            if !systems.insert(key.system.as_str()) {
                return Err(CatalogError::DuplicateExternalKey {
                    item: self.id,
                    system: key.system.as_str().to_owned(),
                });
            }
            // A system is a registry row, so a key written with a word nobody declared is refused
            // here rather than becoming a second world for one supplier (`§5.3`).
            if !directory.systems().has(&key.system) {
                return Err(CatalogError::UnknownSystem { item: self.id, system: key.system.as_str().to_owned() });
            }
        }
        Ok(())
    }
}

impl fmt::Display for NomenclatureItem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.id, self.name)
    }
}
