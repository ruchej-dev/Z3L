//! The loaded directory: every registry row and every item, validated as one value.
//!
//! A reader holds one `Catalogue` of one revision and the shell swaps it whole (`§13`): there is no
//! half-loaded directory, and a package that fails validation leaves the previous value in place.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::Arc;

use model::{ClassCode, ItemId};
use units::Length;

use crate::error::CatalogError;
use crate::external::ExternalSystemRegistry;
use crate::family::FamilyRegistry;
use crate::folder::{FolderCode, FolderRegistry};
use crate::item::NomenclatureItem;
use crate::kind::{KindCode, KindRegistry};
use crate::overlay::{OnHand, Overlay, Quote, VariantCell, VariantMatrix};
use crate::property::{PropertyRegistry, PropertyType, PropertyValue};
use crate::rule::{AxisValue, RuleFamily, RuleOwner, RuleRegistry, RuleTable, RuleValue};
use crate::rule::{ENGAGEMENT_FIELD, MIN_WALL_FIELD};
use crate::set::SetRegistry;
use crate::slug::Slug;
use crate::unit::UnitRegistry;
use crate::view::LAYOUT_RULE_SLUG;

/// Every registry the connected packages declare, as one value.
///
/// The bundle exists so a caller cannot build a directory with six of the seven tables and find out
/// at the first refusal: `Default` is an empty directory, and a package's rows are added to it
/// (`§13`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registries {
    /// What a record is: its traits and the schema its card shows.
    pub kinds: KindRegistry,
    /// Every attribute a record may carry.
    pub properties: PropertyRegistry,
    /// The grouping records stand in for each other in.
    pub families: FamilyRegistry,
    /// The systems a foreign key names.
    pub systems: ExternalSystemRegistry,
    /// The property sets a kind composes its schema from (`§4.1`).
    pub sets: SetRegistry,
    /// What a measured value is read in (`§5.4`).
    pub units: UnitRegistry,
    /// Where a workshop files a record (`§4.2`).
    pub folders: FolderRegistry,
    /// The axes a bought system is offered in (`§11.1`, O40).
    pub axes: crate::axes::AxisRegistry,
}

/// One column of the window's table, as the header sorts by it (ADR 0257).
///
/// The columns are the facts a record actually carries: its name, its kind, the decor and the
/// thickness its properties state, its price, the folder it is filed in and whether it is retired.
/// A record whose kind does not carry the property has no value in that column and sorts after the
/// ones that have, in either direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Column {
    /// The name a person reads.
    Name,
    /// The kind the record is of.
    Kind,
    /// The decor's name, from the record's `color` property.
    Decor,
    /// The board's or band's thickness, from its `thickness` property.
    Thickness,
    /// The maker's article code, from the record's `article` property.
    Article,
    /// The sheet size a board is bought in, from its `sheet-length` property.
    SheetSize,
    /// The record's main dimensions: length when it has one, else thickness or diameter.
    Dimensions,
    /// A compact key size chosen for a mixed table row.
    Size,
    /// The preferred supplier or stock source, when an overlay names one.
    SupplierStock,
    /// The price of one purchase unit.
    Price,
    /// The folder the record is filed in, with the unfiled records after the filed ones.
    Folder,
    /// Whether the record is retired from production.
    Archived,
}

/// The order a query answers in, and the index it reads the answer from.
///
/// Two orders cover what a window draws (`docs/domain/nomenclature.md` §4.2): the registry's own
/// grouping by kind, and the shops' by folder. Both are built once per revision in
/// [`Catalogue::new`], so the sort never runs inside a frame (ADR 0257).
///
/// A column of the table is a third kind of order: the answer is filtered through one of the two
/// indexes and sorted by the column the person pressed, which is a pass over the answer and never
/// over the record's fields in the comparator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sort {
    /// By kind, then name, then id.
    #[default]
    Kind,
    /// By folder, then name, then id, with the unfiled records last.
    Folder,
    /// By one column of the table, ascending or descending, then by name and id.
    Column {
        /// The column whose header the person pressed.
        column: Column,
        /// Whether the order runs from the last value to the first.
        descending: bool,
    },
}

/// Which records a query asks about, by where they are filed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FolderFilter {
    /// Every record, filed or not.
    #[default]
    Any,
    /// The records filed directly under one folder, its subfolders not included.
    Filed(FolderCode),
    /// The records no folder holds: the *Unfiled* branch, which must never hide a record (§4.2).
    Unfiled,
}

impl FolderFilter {
    /// Whether a record filed in `folder` — or in none — passes this filter.
    fn admits(self, folder: Option<FolderCode>) -> bool {
        match self {
            Self::Any => true,
            Self::Filed(code) => folder == Some(code),
            Self::Unfiled => folder.is_none(),
        }
    }
}

/// What a window asks the directory: a filter, an order, and nothing the frame rebuilds.
///
/// `Default` is every live record, by kind — the list a window opens on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    /// One kind, or every kind the packages declare.
    pub kind: Option<KindCode>,
    /// One semantic class, or every class the records carry.
    pub class: Option<ClassCode>,
    /// Where the record is filed.
    pub folder: FolderFilter,
    /// A fragment matched without case inside the name, the slug and the foreign keys.
    pub text: String,
    /// Whether retired records are offered beside the live ones.
    ///
    /// A record taken out of production still resolves and is still listed when this is set; the
    /// window marks it, and nothing in the directory disappears silently (§6).
    pub archived: bool,
    /// The order the answer comes in, and the index it is read from.
    pub sort: Sort,
}

impl Query {
    /// Every live record the packages carry, by kind.
    pub fn all() -> Self {
        Self::default()
    }
}

/// What one query answers: the ids in the index's order, and how many rows each scope holds.
///
/// The counts are per kind and per folder under the query's text and archived switch alone: the
/// kind and folder filters do not narrow them, so a navigator can say where the matches are while
/// one branch is open (ADR 0257). A scope with no match answers zero rather than being absent, so a
/// branch of the folder tree is drawn whether or not it holds a row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    ids: Vec<ItemId>,
    kinds: BTreeMap<KindCode, usize>,
    classes: BTreeMap<ClassCode, usize>,
    folders: BTreeMap<FolderCode, usize>,
    unfiled: usize,
}

impl Answer {
    /// The records that matched, in the query's order.
    pub fn ids(&self) -> &[ItemId] {
        &self.ids
    }

    /// How many records matched, which is what the count line says.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether nothing matched the query.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// How many records of `kind` match the query's text and archived switch.
    pub fn of_kind(&self, kind: KindCode) -> usize {
        self.kinds.get(&kind).copied().unwrap_or(0)
    }

    /// How many records of `class` match the query's text and archived switch.
    pub fn of_class(&self, class: ClassCode) -> usize {
        self.classes.get(&class).copied().unwrap_or(0)
    }

    /// The classes the matching records carry, in class code order, with their counts.
    pub fn classes(&self) -> impl Iterator<Item = (ClassCode, usize)> + '_ {
        self.classes.iter().map(|(class, count)| (*class, *count))
    }

    /// How many matching records are filed directly under `folder`.
    pub fn in_folder(&self, folder: FolderCode) -> usize {
        self.folders.get(&folder).copied().unwrap_or(0)
    }

    /// How many matching records no folder holds.
    pub fn unfiled(&self) -> usize {
        self.unfiled
    }

    /// How many records the directory holds under the query's text and archived switch.
    pub fn total(&self) -> usize {
        self.kinds.values().sum()
    }
}

/// One record as an index holds it: the facts a query tests, and its folded search text.
///
/// The text is folded once per revision and shared by the two orders through an `Arc`, so a
/// keystroke neither lowercases a row nor allocates one (O26).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    id: ItemId,
    kind: KindCode,
    class: Option<ClassCode>,
    folder: Option<FolderCode>,
    archived: bool,
    text: Arc<str>,
}

/// One record's value in the column the table's header sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key<'a> {
    /// A text: the name or the decor.
    Text(Option<&'a str>),
    /// A measured length: the thickness.
    Length(Option<Length>),
    /// An amount in minor units: the price.
    Money(Option<i64>),
    /// The kind the record is of.
    Kind(KindCode),
    /// The folder the record is filed in.
    Folder(Option<FolderCode>),
    /// Whether the record is retired.
    Flag(bool),
}

/// Compares two values of one column, with the absent ones last whatever the direction is.
///
/// The header names one column, so both sides are always the same variant; two different ones are
/// equal rather than an order nobody asked for.
fn compare_keys(left: &Key<'_>, right: &Key<'_>, descending: bool) -> Ordering {
    match (left, right) {
        (Key::Text(left), Key::Text(right)) => ordered(*left, *right, descending),
        (Key::Length(left), Key::Length(right)) => ordered(*left, *right, descending),
        (Key::Money(left), Key::Money(right)) => ordered(*left, *right, descending),
        (Key::Folder(left), Key::Folder(right)) => ordered(*left, *right, descending),
        (Key::Kind(left), Key::Kind(right)) => direction(*left, *right, descending),
        (Key::Flag(left), Key::Flag(right)) => direction(*left, *right, descending),
        _ => Ordering::Equal,
    }
}

/// Compares two values, with an absent one after a present one in either direction.
fn ordered<T: Ord>(left: Option<T>, right: Option<T>, descending: bool) -> Ordering {
    match (left, right) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(left), Some(right)) => direction(left, right, descending),
    }
}

/// Compares two values in the direction the header asks for.
fn direction<T: Ord>(left: T, right: T, descending: bool) -> Ordering {
    if descending { right.cmp(&left) } else { left.cmp(&right) }
}

/// Everything the connected packages declare, indexed for the queries consumers use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalogue {
    items: BTreeMap<ItemId, NomenclatureItem>,
    /// The program's own plain boards, by id, when [`Catalogue::with_plain_boards`] installed them.
    ///
    /// They are not package rows: they are absent from [`Catalogue::items`], from the by-kind and
    /// by-slug indexes and from [`Catalogue::len`], so nothing lists, prices, writes or exports them
    /// as a record of the directory. A scene that names one still resolves it, because
    /// [`Catalogue::item`] answers the two maps together (O36).
    pub(crate) plain: BTreeMap<ItemId, NomenclatureItem>,
    kinds: KindRegistry,
    properties: PropertyRegistry,
    families: FamilyRegistry,
    systems: ExternalSystemRegistry,
    sets: SetRegistry,
    units: UnitRegistry,
    folders: FolderRegistry,
    axes: crate::axes::AxisRegistry,
    rules: RuleRegistry,
    /// Every record of one kind, in name order then id: the by-kind index a query walks.
    by_kind: BTreeMap<KindCode, Vec<Entry>>,
    /// Every record filed under one folder (`None` is *Unfiled*), in name order then id.
    ///
    /// The order is per folder and not per subtree: a broad branch is answered by the window asking
    /// its children too, because a record belongs to the one folder it is filed in (§4.2).
    by_folder: BTreeMap<Option<FolderCode>, Vec<Entry>>,
    by_slug: BTreeMap<KindCode, BTreeMap<String, ItemId>>,
    by_external: BTreeMap<(String, String), ItemId>,
    by_family: BTreeMap<crate::family::FamilyCode, Vec<ItemId>>,
    overlays: Vec<Overlay>,
    on_hand: BTreeMap<(ItemId, crate::item::ExternalSystemId), OnHand>,
    quotes: BTreeMap<(ItemId, crate::item::ExternalSystemId), Quote>,
    /// The variant matrices the overlays carry, in name order (`§11.1`, O40).
    matrices: Vec<VariantMatrix>,
    pub(crate) currency: Option<crate::money::Currency>,
}

impl Catalogue {
    /// Validates the rows and builds the indexes, refusing the first row that breaks a rule.
    ///
    /// The order is the checklist of `§16`: the sets name rows that exist, a property's unit exists,
    /// a kind's schema is expanded from its sets, then each item against the registries, then a slug
    /// two items claim inside one kind. Every refusal names the row, because a package arrives from a
    /// supplier and a person has to find the line.
    pub fn new(
        items: impl IntoIterator<Item = NomenclatureItem>,
        registries: Registries,
    ) -> Result<Self, CatalogError> {
        let items: Vec<NomenclatureItem> = items.into_iter().collect();
        let Registries { properties, families, systems, sets, units, folders, .. } = registries.clone();
        // A set names property rows the connected packages must declare, and a default it carries is
        // a value of that row: a card that starts a record at a value the row refuses is a package
        // mistake, not a person's.
        for set in sets.iter() {
            for entry in set.entries() {
                let row = properties
                    .get(entry.property())
                    .ok_or(CatalogError::UnknownSetProperty { set: set.code(), property: entry.property() })?;
                if let Some(default) = entry.default() {
                    row.check(default).map_err(|reason| CatalogError::SetDefault {
                        set: set.code(),
                        property: entry.property(),
                        reason,
                    })?;
                }
            }
        }
        // A measured number names its unit by slug, and one no package declares is a value a reader
        // cannot scale (`§5.4`).
        for property in properties.iter() {
            if let PropertyType::Number { unit, .. } = property.ty()
                && units.by_slug(unit.as_str()).is_none()
            {
                return Err(CatalogError::UnknownUnit { property: property.code(), unit: unit.to_string() });
            }
        }
        // An axis a kind cites must be declared, and a record with axes may not also carry the
        // scalar article or price a matrix owns (`§11.1`, O40).
        let axes = registries.axes.clone();
        for kind in registries.kinds.iter() {
            for slug in kind.axes() {
                if axes.by_slug(slug.as_str()).is_none() {
                    return Err(CatalogError::UnknownAxis { kind: kind.slug().to_string(), axis: slug.to_string() });
                }
            }
        }
        for item in items.iter() {
            if !item.has_axes() {
                continue;
            }
            let kind = registries
                .kinds
                .get(item.kind())
                .ok_or(CatalogError::UnknownKind { item: item.id(), kind: item.kind() })?;
            for (slug, values) in item.axes() {
                if !kind.axes().iter().any(|axis| axis.as_str() == slug) {
                    return Err(CatalogError::ItemAxisNotCited {
                        item: item.id(),
                        kind: item.kind(),
                        axis: slug.clone(),
                    });
                }
                let Some(axis) = axes.by_slug(slug) else { continue };
                for value in values {
                    if !axis.offers(value) {
                        return Err(CatalogError::ItemAxisValue {
                            item: item.id(),
                            axis: slug.clone(),
                            value: format!("{value:?}"),
                        });
                    }
                }
            }
            for code in item.props().keys() {
                let Some(row) = properties.get(*code) else { continue };
                let scalar = row.slug().as_str();
                if scalar == crate::view::PRICE_SLUG || scalar == crate::view::ARTICLE_SLUG {
                    return Err(CatalogError::AxesWithScalar { item: item.id(), property: scalar.to_owned() });
                }
            }
        }
        // A kind's schema is its own rows plus every cited set's, folded once here: no query walks a
        // chain, and `accepts`/`required` keep answering the question a consumer asks (`§4.1`).
        let kinds = registries.kinds.expanded(&sets)?;
        let mut directory =
            Self { kinds, properties, families, systems, sets, units, folders, axes, ..Self::default() };
        for item in items {
            let id = item.id();
            if directory.items.contains_key(&id) {
                return Err(CatalogError::DuplicateItem { id });
            }
            let kind = item.kind();
            if let Some(other) = directory.by_slug.get(&kind).and_then(|slugs| slugs.get(item.slug().as_str())).copied()
            {
                return Err(CatalogError::DuplicateItemSlug { item: id, other, kind, slug: item.slug().to_string() });
            }
            directory.by_slug.entry(kind).or_default().insert(item.slug().to_string(), id);
            let entry = Entry {
                id,
                kind,
                class: item.class(),
                folder: item.folder(),
                archived: item.is_archived(),
                text: Arc::from(item.search_text()),
            };
            directory.by_kind.entry(kind).or_default().push(entry.clone());
            directory.by_folder.entry(item.folder()).or_default().push(entry);
            directory.items.insert(id, item);
        }
        // The two orders the window reads are built here, once per revision, so a query walks ids
        // instead of collecting and sorting names inside a frame (ADR 0257, O26).
        fn sort_orders<K: Ord>(orders: &mut BTreeMap<K, Vec<Entry>>, items: &BTreeMap<ItemId, NomenclatureItem>) {
            for entries in orders.values_mut() {
                entries.sort_by(|left, right| {
                    let name = |entry: &Entry| items.get(&entry.id).map_or("", NomenclatureItem::name);
                    name(left).cmp(name(right)).then(left.id.cmp(&right.id))
                });
            }
        }
        sort_orders(&mut directory.by_kind, &directory.items);
        sort_orders(&mut directory.by_folder, &directory.items);
        // A family orders its members by rank, so two members of one family cannot hold one rank:
        // a substitution would answer whichever came first in the file (`§6`).
        let mut ranks: BTreeMap<(crate::family::FamilyCode, u16), ItemId> = BTreeMap::new();
        for item in directory.items.values() {
            if let (Some(family), Some(rank)) = (item.family(), item.rank())
                && let Some(other) = ranks.insert((family, rank), item.id())
            {
                return Err(CatalogError::DuplicateRank { family, rank, item: item.id(), other });
            }
        }
        let ids: Vec<ItemId> = directory.items.keys().copied().collect();
        let mut externals: Vec<(String, String, ItemId)> = Vec::new();
        for id in ids {
            let Some(item) = directory.items.get(&id) else {
                continue;
            };
            item.check(&directory)?;
            // The keys are copied out here and filed after the walk, so a directory of many records
            // is checked without cloning every one of them to satisfy the borrow checker.
            for external in item.external() {
                externals.push((external.system.as_str().to_owned(), external.key.clone(), id));
            }
            if let Some(family) = item.family() {
                directory.by_family.entry(family).or_default().push(id);
            }
        }
        for (system, key, id) in externals {
            directory.index_external(system, key, id)?;
        }
        // A family read against a record that is not one of its members is a mistake in the package: the
        // rank it would order by belongs to another family.
        for family in directory.families.iter() {
            if let Some(sample) = family.sample()
                && !directory.items.get(&sample).is_some_and(|item| item.family() == Some(family.code()))
            {
                return Err(CatalogError::SampleNotMember { family: family.code(), sample });
            }
        }
        for members in directory.by_family.values_mut() {
            members.sort_by_key(|id| {
                let Some(item) = directory.items.get(id) else {
                    return (u16::MAX, *id);
                };
                (item.rank().unwrap_or(u16::MAX), *id)
            });
        }
        // Prices outlive the rows that wrote them: the currency is the one every record agrees on, and
        // a second one is a package mistake rather than a reader's guess (`§11`).
        directory.currency = directory.declared_currency()?;
        Ok(directory)
    }

    /// The record with `id`, when the connected packages carry it or the program ships it.
    ///
    /// A plain board is a record a scene may name, so it is answered here beside the directory's own
    /// rows: a panel cut from it resolves, an order package names it, and a parts table reads its
    /// name. It is still not one of [`Catalogue::items`], because it belongs to no package (O36).
    pub fn item(&self, id: ItemId) -> Option<&NomenclatureItem> {
        self.items.get(&id).or_else(|| self.plain.get(&id))
    }

    /// Every record of `kind`, in name order then id.
    pub fn items_of_kind(&self, kind: KindCode) -> impl Iterator<Item = &NomenclatureItem> {
        self.by_kind.get(&kind).into_iter().flatten().filter_map(|entry| self.items.get(&entry.id))
    }

    /// Answers `query` in the order it asks for, with the count each scope holds.
    ///
    /// The answer is read from the index [`Catalogue::new`] built, so a query walks ids and never
    /// collects or sorts a name: a keystroke costs the shell's worker, not the frame (ADR 0257). The
    /// text is matched without allocating a folded copy of a record, and the only list built is the
    /// answer's own.
    ///
    /// The counts beside the ids are per kind and per folder under the query's text and archived
    /// switch alone — its kind and folder filters do not narrow them — because a navigator says
    /// where the matches are while one branch is open.
    ///
    /// The program's own plain boards are not in the answer: they belong to no package, carry no
    /// folder and are no part of a listing (O36).
    pub fn query(&self, query: &Query) -> Answer {
        // One fold per keystroke, and none per record: the index already holds the folded text.
        let needle = query.text.trim().to_lowercase();
        let mut answer = Answer::default();
        match query.sort {
            Sort::Kind | Sort::Column { .. } => {
                // The index is keyed by kind, so walking it is already the by-kind order; a column
                // order filters the same walk and sorts what it answered.
                for entries in self.by_kind.values() {
                    for entry in entries {
                        Self::collect(entry, query, &needle, &mut answer);
                    }
                }
            }
            Sort::Folder => {
                // The registry's own order, with the unfiled records last: a branch the tree draws
                // is answered before the records no branch holds.
                for folder in self.folders.iter() {
                    let Some(entries) = self.by_folder.get(&Some(folder.code())) else {
                        continue;
                    };
                    for entry in entries {
                        Self::collect(entry, query, &needle, &mut answer);
                    }
                }
                if let Some(entries) = self.by_folder.get(&None) {
                    for entry in entries {
                        Self::collect(entry, query, &needle, &mut answer);
                    }
                }
            }
        }
        if let Sort::Column { column, descending } = query.sort {
            self.sort_by_column(&mut answer.ids, column, descending);
        }
        answer
    }

    /// Offers one indexed record to a query's answer: counts it in its scopes, and lists it when it
    /// passes. Nothing is allocated per record; only the answer and its counts grow.
    fn collect(entry: &Entry, query: &Query, needle: &str, answer: &mut Answer) {
        if !query.archived && entry.archived {
            return;
        }
        if !entry.text.contains(needle) {
            return;
        }
        *answer.kinds.entry(entry.kind).or_default() += 1;
        if let Some(class) = entry.class {
            *answer.classes.entry(class).or_default() += 1;
        }
        match entry.folder {
            Some(folder) => *answer.folders.entry(folder).or_default() += 1,
            None => answer.unfiled += 1,
        }
        if query.kind.is_some_and(|kind| kind != entry.kind) {
            return;
        }
        if query.class.is_some_and(|class| entry.class != Some(class)) {
            return;
        }
        if !query.folder.admits(entry.folder) {
            return;
        }
        answer.ids.push(entry.id);
    }

    /// Orders an answer by one column of the table (`ADR 0257`).
    ///
    /// The key of every record is read once into one list and the list is sorted, so the comparator
    /// never looks a record up: a million matches cost one pass and one allocation, and the answer
    /// it replaces is reused as the result. A record without the column's property sorts after the
    /// records that have it, in either direction, and two equal values fall back to the name and
    /// then the id, so the order is the same on every load.
    fn sort_by_column(&self, ids: &mut Vec<ItemId>, column: Column, descending: bool) {
        let mut keyed: Vec<(Key<'_>, &str, ItemId)> = Vec::with_capacity(ids.len());
        for id in ids.iter() {
            let Some(item) = self.items.get(id) else { continue };
            keyed.push((self.key_of(item, column), item.name(), *id));
        }
        keyed.sort_unstable_by(|(left, left_name, left_id), (right, right_name, right_id)| {
            compare_keys(left, right, descending)
                .then_with(|| left_name.cmp(right_name))
                .then_with(|| left_id.cmp(right_id))
        });
        ids.clear();
        ids.extend(keyed.into_iter().map(|(_, _, id)| id));
    }

    /// The value one record carries in `column`.
    fn key_of<'a>(&'a self, item: &'a NomenclatureItem, column: Column) -> Key<'a> {
        match column {
            Column::Name => Key::Text(Some(item.name())),
            Column::Kind => Key::Kind(item.kind()),
            Column::Decor => Key::Text(self.text_property(item, crate::view::COLOR_SLUG)),
            Column::Thickness => Key::Length(self.length_property(item, crate::view::THICKNESS_SLUG)),
            Column::Article => Key::Text(self.text_property(item, crate::view::ARTICLE_SLUG)),
            Column::SheetSize => Key::Length(self.length_property(item, crate::view::SHEET_LENGTH_SLUG)),
            Column::Dimensions => {
                let length = self
                    .length_property(item, crate::view::LENGTH_SLUG)
                    .or_else(|| self.length_property(item, crate::view::DIAMETER_SLUG))
                    .or_else(|| self.length_property(item, crate::view::THICKNESS_SLUG));
                Key::Length(length)
            }
            Column::Size => {
                let size = self
                    .length_property(item, crate::view::THICKNESS_SLUG)
                    .or_else(|| self.length_property(item, crate::view::SHEET_LENGTH_SLUG))
                    .or_else(|| self.length_property(item, crate::view::LENGTH_SLUG))
                    .or_else(|| self.length_property(item, crate::view::DIAMETER_SLUG))
                    .or_else(|| self.length_property(item, crate::view::KERF_SLUG));
                Key::Length(size)
            }
            Column::SupplierStock => Key::Text(
                self.stocks(item.id())
                    .next()
                    .map(|row| row.source().as_str())
                    .or_else(|| self.quotes(item.id()).next().map(|row| row.source().as_str())),
            ),
            Column::Price => Key::Money(self.price_property(item, crate::view::PRICE_SLUG)),
            Column::Folder => Key::Folder(item.folder()),
            Column::Archived => Key::Flag(item.is_archived()),
        }
    }

    /// The text a record carries in the property with `slug`, when the directory declares it.
    fn text_property<'a>(&self, item: &'a NomenclatureItem, slug: &str) -> Option<&'a str> {
        let code = self.properties.by_slug(slug)?.code();
        match item.prop(code)? {
            PropertyValue::Text(text) => Some(text.as_str()),
            _ => None,
        }
    }

    /// The length a record carries in the property with `slug`, when it declares one.
    fn length_property(&self, item: &NomenclatureItem, slug: &str) -> Option<Length> {
        let code = self.properties.by_slug(slug)?.code();
        match item.prop(code)? {
            PropertyValue::Length(length) => Some(*length),
            _ => None,
        }
    }

    /// The amount, in minor units, that a record carries in the property with `slug`.
    fn price_property(&self, item: &NomenclatureItem, slug: &str) -> Option<i64> {
        let code = self.properties.by_slug(slug)?.code();
        match item.prop(code)? {
            PropertyValue::Money(price) => i64::try_from(price.value().minor()).ok(),
            _ => None,
        }
    }

    /// The record of `kind` whose slug is `slug`, when one carries it.
    pub fn item_by_slug(&self, kind: KindCode, slug: &str) -> Option<&NomenclatureItem> {
        self.by_slug.get(&kind).and_then(|slugs| slugs.get(slug)).and_then(|id| self.items.get(id))
    }

    /// Every record the connected packages carry, in id order.
    ///
    /// The program's plain boards are not among them: they are not a package's rows, so a listing, a
    /// price import and a package write never see one. [`Catalogue::plain_boards`] answers them.
    pub fn items(&self) -> impl Iterator<Item = &NomenclatureItem> {
        self.items.values()
    }

    /// The same directory with the program's plain boards beside its own records (O36).
    ///
    /// A plain board is offered for each material and thickness the connected packages can express:
    /// the kind is read by its slug and the thickness by its own property, so a directory that names
    /// neither carries no such board rather than a row whose kind it never declared. The set carries
    /// no decor, price, stock or folder, so a board can never be sold, priced, ordered or written
    /// into a package, and it lives in the reserved package
    /// [`ItemId::BUILT_IN_PACKAGE`](model::ItemId::BUILT_IN_PACKAGE) no manifest may claim.
    ///
    /// Installing twice is installing once: a row already present is replaced by the same row.
    #[must_use]
    pub fn with_plain_boards(mut self) -> Self {
        for row in crate::plain::PLAIN_BOARDS {
            if let Some(item) = row.record(&self) {
                self.plain.insert(item.id(), item);
            }
        }
        self
    }

    /// The kind registry.
    pub const fn kinds(&self) -> &KindRegistry {
        &self.kinds
    }

    /// The property registry.
    pub const fn properties(&self) -> &PropertyRegistry {
        &self.properties
    }

    /// The family registry.
    pub const fn families(&self) -> &FamilyRegistry {
        &self.families
    }

    /// The property set registry.
    pub const fn sets(&self) -> &SetRegistry {
        &self.sets
    }

    /// The unit registry.
    pub const fn units(&self) -> &UnitRegistry {
        &self.units
    }

    /// The folder tree.
    pub const fn folders(&self) -> &FolderRegistry {
        &self.folders
    }

    /// The axes a bought system is offered in.
    pub const fn axes(&self) -> &crate::axes::AxisRegistry {
        &self.axes
    }

    /// The overlays the directory carries, in name order.
    pub fn overlays(&self) -> &[Overlay] {
        &self.overlays
    }

    /// How many of `id` are on hand from `source`, with the overlay that measured it.
    ///
    /// A record with no overlay answers `None` and not a zero: a workshop may know a material it does
    /// not stock, and a zero is a count somebody measured. Two sources may count one record at once;
    /// the source names which count is asked for.
    pub fn on_hand(&self, id: ItemId, source: &crate::item::ExternalSystemId) -> Option<&OnHand> {
        self.on_hand.get(&(id, source.clone()))
    }

    /// Every stock count of `id`, in source order.
    pub fn stocks(&self, id: ItemId) -> impl Iterator<Item = &OnHand> {
        self.on_hand.iter().filter(move |((item, _), _)| *item == id).map(|(_, value)| value)
    }

    /// Every quoted price of `id`, in source order.
    pub fn quotes(&self, id: ItemId) -> impl Iterator<Item = &Quote> {
        self.quotes.iter().filter(move |((item, _), _)| *item == id).map(|(_, value)| value)
    }

    /// One cell of a bought system's variant matrix, or the record's own row when it has no axes.
    ///
    /// A record without axes answers with the empty key from its own properties and overlays; a record
    /// with axes answers the cell of one matrix source, and a combination no matrix holds is a
    /// sentence naming the record, every axis value and the source (`§11.1`, O40).
    pub fn variant_cell(
        &self,
        item: ItemId,
        axes: &BTreeMap<String, PropertyValue>,
    ) -> Result<VariantCell, CatalogError> {
        let record = self.item(item).ok_or(CatalogError::MissingCell {
            item,
            record: item.to_string(),
            values: String::new(),
            system: "the directory".to_owned(),
        })?;
        if !record.has_axes() {
            let article = self.text(record, crate::view::ARTICLE_SLUG).map(str::to_owned);
            let price = self.price(record).map(|view| view.price);
            let stock = self.stocks(item).next();
            return Ok(VariantCell {
                article,
                price,
                on_hand: stock.map(OnHand::count),
                source: stock.map(|row| row.source().clone()),
                date: stock.map(OnHand::date),
                overlay: stock.map(|row| row.overlay().to_owned()),
            });
        }
        // Every axis the record uses needs a value, and an unknown axis is a refusal naming it.
        let mut values = Vec::new();
        for (slug, offered) in record.axes() {
            let Some(value) = axes.get(slug) else {
                return Err(CatalogError::RuleAxisMissing {
                    table: format!("matrix of `{}`", record.name()),
                    axis: slug.clone(),
                });
            };
            if !offered.contains(value) {
                return Err(CatalogError::ItemAxisValue {
                    item,
                    axis: slug.clone(),
                    value: crate::overlay::axis_value_text(value),
                });
            }
            values.push(format!("{slug}={}", crate::overlay::axis_value_text(value)));
        }
        for slug in axes.keys() {
            if !record.axes().contains_key(slug) {
                return Err(CatalogError::ItemAxisNotCited { item, kind: record.kind(), axis: slug.clone() });
            }
        }
        let written = values.join(", ");
        let source = self
            .matrices
            .iter()
            .find(|matrix| matrix.names(item))
            .map(|matrix| matrix.source().as_str().to_owned())
            .or_else(|| self.matrices.first().map(|matrix| matrix.source().as_str().to_owned()))
            .unwrap_or_else(|| "the directory".to_owned());
        let mut found: Option<(&VariantMatrix, &crate::overlay::VariantRow)> = None;
        for matrix in &self.matrices {
            if let Some(row) = matrix.cell(item, axes) {
                found = Some((matrix, row));
                break;
            }
        }
        let Some((matrix, row)) = found else {
            return Err(CatalogError::MissingCell {
                item,
                record: record.name().to_owned(),
                values: written,
                system: source,
            });
        };
        let price = match (row.price, matrix.currency()) {
            (Some(amount), Some(currency)) => {
                Some(crate::price::Price::imported(amount, currency.clone(), matrix.source().clone(), matrix.date()))
            }
            _ => None,
        };
        Ok(VariantCell {
            article: row.article.clone(),
            price,
            on_hand: row.on_hand,
            source: Some(matrix.source().clone()),
            date: Some(matrix.date()),
            overlay: Some(matrix.name().to_owned()),
        })
    }

    /// The article of one matrix cell (or the record's own article when it has no axes).
    pub fn article_with_axes(
        &self,
        item: ItemId,
        axes: &BTreeMap<String, PropertyValue>,
    ) -> Result<Option<String>, CatalogError> {
        Ok(self.variant_cell(item, axes)?.article)
    }

    /// The price of one matrix cell, with the record's `PriceUnit`.
    pub fn price_with_axes(
        &self,
        item: ItemId,
        axes: &BTreeMap<String, PropertyValue>,
    ) -> Result<Option<crate::price::PriceView>, CatalogError> {
        let cell = self.variant_cell(item, axes)?;
        let Some(price) = cell.price else { return Ok(None) };
        let record = self.item(item).ok_or(CatalogError::MissingCell {
            item,
            record: item.to_string(),
            values: String::new(),
            system: "the directory".to_owned(),
        })?;
        let Some(unit) = self.kinds().get(record.kind()).and_then(crate::kind::Kind::price_unit) else {
            return Ok(None);
        };
        Ok(Some(crate::price::PriceView { price, unit }))
    }

    /// How many of one matrix cell are on hand (or the record's own count when it has no axes).
    pub fn on_hand_with_axes(
        &self,
        item: ItemId,
        axes: &BTreeMap<String, PropertyValue>,
    ) -> Result<Option<u64>, CatalogError> {
        Ok(self.variant_cell(item, axes)?.on_hand)
    }

    /// Resolves the record's part document for one axis choice, refusing a cell no matrix holds.
    pub fn part_with_axes(
        &self,
        item: ItemId,
        axes: &BTreeMap<String, PropertyValue>,
    ) -> Result<Option<&crate::part::PartRef>, CatalogError> {
        self.variant_cell(item, axes)?;
        Ok(self.item(item).and_then(NomenclatureItem::part))
    }

    /// The same directory with the overlays a package carries, refusing one record claimed twice by
    /// one source for one flavour.
    ///
    /// Stock and prices are overlays and not properties (`§11`): they resolve beside the records,
    /// survive a record being absent, and removing the file leaves every other query as before. Two
    /// sources may answer for one record at once; a second overlay from the same source is a refusal
    /// naming both files.
    pub fn with_overlays(mut self, overlays: impl IntoIterator<Item = Overlay>) -> Result<Self, CatalogError> {
        let mut counted: BTreeMap<(ItemId, crate::item::ExternalSystemId), OnHand> = BTreeMap::new();
        let mut stocks: BTreeMap<(ItemId, crate::item::ExternalSystemId), String> = BTreeMap::new();
        let mut quoted: BTreeMap<(ItemId, crate::item::ExternalSystemId), Quote> = BTreeMap::new();
        let mut prices: BTreeMap<(ItemId, crate::item::ExternalSystemId), String> = BTreeMap::new();
        let mut matrices: Vec<VariantMatrix> = Vec::new();
        let mut held: Vec<Overlay> = Vec::new();
        for overlay in overlays {
            match &overlay {
                Overlay::Stock(stock) => {
                    for (id, count) in stock.rows() {
                        let key = (id, stock.source().clone());
                        if let Some(other) = stocks.get(&key) {
                            return Err(CatalogError::StockClaimed {
                                item: id,
                                overlay: stock.name().to_owned(),
                                other: other.clone(),
                                system: stock.source().as_str().to_owned(),
                            });
                        }
                        stocks.insert(key.clone(), stock.name().to_owned());
                        counted.insert(key, OnHand::of(stock, count));
                    }
                }
                Overlay::Prices(prices_overlay) => {
                    for (id, amount) in prices_overlay.rows() {
                        let key = (id, prices_overlay.source().clone());
                        if let Some(other) = prices.get(&key) {
                            return Err(CatalogError::StockClaimed {
                                item: id,
                                overlay: prices_overlay.name().to_owned(),
                                other: other.clone(),
                                system: prices_overlay.source().as_str().to_owned(),
                            });
                        }
                        prices.insert(key.clone(), prices_overlay.name().to_owned());
                        quoted.insert(key, Quote::of(prices_overlay, amount));
                    }
                }
                Overlay::Variants(matrix) => {
                    for row in matrix.rows() {
                        if let Some(item) = self.item(row.item) {
                            for (axis, value) in &row.axes {
                                let offered = item.axes().get(axis);
                                let Some(offered) = offered else {
                                    return Err(CatalogError::MatrixRow {
                                        overlay: matrix.name().to_owned(),
                                        item: row.item,
                                        axis: axis.clone(),
                                        reason: "the record does not use this axis".to_owned(),
                                    });
                                };
                                if !offered.contains(value) {
                                    return Err(CatalogError::MatrixRow {
                                        overlay: matrix.name().to_owned(),
                                        item: row.item,
                                        axis: axis.clone(),
                                        reason: format!(
                                            "`{}` is not one of its offered values",
                                            crate::overlay::axis_value_text(value)
                                        ),
                                    });
                                }
                            }
                        }
                    }
                    matrices.push(matrix.clone());
                }
            }
            held.push(overlay);
        }
        held.sort_by(|left, right| left.name().cmp(right.name()));
        matrices.sort_by(|left, right| left.name().cmp(right.name()));
        self.overlays = held;
        self.on_hand = counted;
        self.quotes = quoted;
        self.matrices = matrices;
        Ok(self)
    }

    /// The rule tables the connected packages declare.
    pub const fn rules(&self) -> &RuleRegistry {
        &self.rules
    }

    /// The rule table with `id`, when a package declares it.
    pub fn rule(&self, id: &str) -> Option<&RuleTable> {
        self.rules.get(id)
    }

    /// The table that answers `rule` for `item`, walked down the owner chain (`§5`).
    ///
    /// The item's own table answers first, the prototype's next, the workshop standard's last. The
    /// prototype step answers nothing while no prototype record exists; a table may already name
    /// its prototype, so the chain needs no change when one does (Q1, Q2).
    pub fn rule_for(
        &self,
        rule: &Slug,
        family: RuleFamily,
        item: ItemId,
        prototype: Option<&Slug>,
    ) -> Option<&RuleTable> {
        if let Some(table) = self.rules.of(rule, family, &RuleOwner::Item(item)) {
            return Some(table);
        }
        if let Some(prototype) = prototype
            && let Some(table) = self.rules.of(rule, family, &RuleOwner::Prototype(prototype.clone()))
        {
            return Some(table);
        }
        self.rules.of(rule, family, &RuleOwner::Standard)
    }

    /// The positions of a fastener run on a host panel `thickness` thick, across a stretch `span` long.
    ///
    /// The record names its layout rule and the chain answers whose numbers apply, so a workshop's
    /// table replaces the shipped pitch with no change to the record (`docs/domain/fasteners.md`
    /// §2, ADR 0260). The table's own axis picks the cell and its pattern yields the row.
    ///
    /// `None` is a record that is not a fastener, names no rule, names one nobody declares, or a
    /// thickness outside the table's grid: a caller that reports a count says nothing rather than
    /// guessing one (§4.5 — a number nobody derived is worse than an absent line).
    pub fn fastener_positions(&self, item: ItemId, thickness: Length, span: Length) -> Option<Vec<Length>> {
        self.fastener_positions_by(None, item, thickness, span)
    }

    /// The positions of a run laid by `rule`, or by the record's own rule for `None`.
    ///
    /// One joint may be laid by a pitch of its own without the record it is bought as changing (S4,
    /// `docs/domain/fasteners.md` §2): the name replaces the record's layout rule and the chain
    /// answers whose table holds it. A name nobody declares answers `None` instead of falling back to
    /// the record's rule, because a run that quietly ignores the rule a person picked is a number
    /// nobody derived.
    pub fn fastener_positions_by(
        &self,
        rule: Option<&str>,
        item: ItemId,
        thickness: Length,
        span: Length,
    ) -> Option<Vec<Length>> {
        let cell = self.fastener_cell(rule, item, thickness)?;
        let field = Slug::new(RuleFamily::Fastener.pattern_field()?).ok()?;
        match cell.value(&field)? {
            RuleValue::Positions(pattern) => Some(pattern.positions(span)),
            _ => None,
        }
    }

    /// The rule names of `family` that answer a record through the owner chain, sorted, for a picker.
    ///
    /// The list is what the directory can lay this record by: a rule whose chain reaches no table is
    /// not offered, because picking it would lay the joint by nothing.
    pub fn rules_for(&self, family: RuleFamily, item: ItemId) -> Vec<String> {
        let mut names: Vec<String> = self
            .rules
            .iter()
            .filter(|table| table.family() == family)
            .map(|table| table.rule().to_string())
            .filter(|name| {
                let Ok(slug) = Slug::new(name.clone()) else {
                    return false;
                };
                self.rule_for(&slug, family, item, None).is_some()
            })
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// The least wall the record's own rule leaves beside one of its bores on a host `thickness` thick.
    ///
    /// The number is the workshop's, carried by the same table the pattern comes from, so a package
    /// that drills deeper above and below its boards says so once (ADR 0260, `fasteners.md` §4).
    pub fn fastener_wall(&self, item: ItemId, thickness: Length) -> Option<Length> {
        self.fastener_number(item, thickness, MIN_WALL_FIELD)
    }

    /// How deep the record bites into the panel behind the host it is drilled into.
    ///
    /// A fastener's own record says how long it is; this says how much of the panel behind it that
    /// length may reach, which is the workshop's habit and not the article's (ADR 0260,
    /// `fasteners.md` §4).
    pub fn fastener_engagement(&self, item: ItemId, thickness: Length) -> Option<Length> {
        self.fastener_number(item, thickness, ENGAGEMENT_FIELD)
    }

    /// One length a fastener's rule answers by name for a host `thickness` thick.
    fn fastener_number(&self, item: ItemId, thickness: Length, field: &str) -> Option<Length> {
        let cell = self.fastener_cell(None, item, thickness)?;
        match cell.value(&Slug::new(field).ok()?)? {
            RuleValue::Length(value) => Some(*value),
            _ => None,
        }
    }

    /// The cell a fastener's rule answers for a host `thickness` thick.
    ///
    /// The record names its layout rule and the chain answers whose numbers apply, so a workshop's
    /// table replaces the shipped pitch, wall and bite with no change to the record (ADR 0260). A
    /// joint that names a rule of its own asks for that one instead, and a name nobody declares
    /// answers no cell rather than the record's.
    fn fastener_cell(&self, rule: Option<&str>, item: ItemId, thickness: Length) -> Option<&crate::rule::RuleCell> {
        let family = RuleFamily::Fastener;
        let record = self.item(item)?;
        let rule = match rule {
            Some(name) => Slug::new(name).ok()?,
            None => Slug::new(self.rule_name(record, LAYOUT_RULE_SLUG)?).ok()?,
        };
        let table = self.rule_for(&rule, family, item, None)?;
        let axis = Slug::new(family.key_axis()?).ok()?;
        table.apply(&BTreeMap::from([(axis, AxisValue::Length(thickness))])).ok()
    }

    /// The same directory with the rule tables a package carries, refusing one that names a record
    /// the directory does not hold.
    ///
    /// A table is checked for its shape in [`RuleTable::new`]; this is the first point that holds a
    /// table and the records it names together, so an item reference is checked here once instead of
    /// at every lookup.
    pub fn with_rules(mut self, tables: impl IntoIterator<Item = RuleTable>) -> Result<Self, CatalogError> {
        let rules = RuleRegistry::new(tables)?;
        for table in rules.iter() {
            let id = table.id().to_string();
            if let RuleOwner::Item(item) = table.owner()
                && self.item(*item).is_none()
            {
                return Err(CatalogError::RuleUnknownOwner { table: id, item: *item });
            }
            for cell in table.cells() {
                for (field, value) in cell.values() {
                    if let RuleValue::Item(item) = value
                        && self.item(*item).is_none()
                    {
                        return Err(CatalogError::RuleUnknownItem {
                            table: id.clone(),
                            field: field.to_string(),
                            item: *item,
                        });
                    }
                }
            }
        }
        self.rules = rules;
        // Both halves are in hand now: every record's rule reference has to name a rule of its
        // property's family that the owner chain can answer for that record (O45). A load refusal
        // names the record and the rule, because both are what a person opens the package to fix.
        for item in self.items.values() {
            for (code, value) in item.props() {
                let Some(row) = self.properties.get(*code) else { continue };
                let PropertyType::Rule { family } = row.ty() else { continue };
                let mut named = Vec::new();
                collect_rules(value, &mut named);
                for rule in named {
                    let reachable = Slug::new(rule.clone())
                        .is_ok_and(|slug| self.rule_for(&slug, *family, item.id(), None).is_some());
                    if !reachable {
                        return Err(CatalogError::UnknownItemRule { item: item.id(), rule: rule.clone() });
                    }
                }
            }
        }
        Ok(self)
    }

    /// The registry of the foreign systems an item's keys name.
    pub const fn systems(&self) -> &ExternalSystemRegistry {
        &self.systems
    }

    /// The records of `family`, nearest the reference sample first.
    ///
    /// Ordered by rank and then by id, so a substitution that walks the list is stable across two
    /// loads of one directory: a file written in another order still answers the same member (`§10`).
    pub fn family_members(&self, family: crate::family::FamilyCode) -> impl Iterator<Item = &NomenclatureItem> {
        self.by_family.get(&family).into_iter().flatten().filter_map(|id| self.items.get(id))
    }

    /// How many records the family holds.
    pub fn family_size(&self, family: crate::family::FamilyCode) -> usize {
        self.by_family.get(&family).map_or(0, Vec::len)
    }

    /// The record a foreign system knows by `key`, when one claims it.
    ///
    /// An import matches its columns through this and never by a record's name (`§5.3`).
    pub fn by_external(&self, system: &str, key: &str) -> Option<&NomenclatureItem> {
        let id = self.by_external.get(&(system.to_owned(), key.to_owned()))?;
        self.items.get(id)
    }

    /// Files one record's foreign key under the pair an import asks by, refusing a pair two claim.
    fn index_external(&mut self, system: String, key: String, item: ItemId) -> Result<(), CatalogError> {
        let pair = (system, key);
        if let Some(other) = self.by_external.get(&pair) {
            return Err(CatalogError::ExternalKeyClaimed { item, other: *other, system: pair.0, key: pair.1 });
        }
        self.by_external.insert(pair, item);
        Ok(())
    }

    /// The currency the directory's prices are written in, when any record is priced.
    pub const fn currency(&self) -> Option<&crate::money::Currency> {
        self.currency.as_ref()
    }

    /// Reads the one currency the priced records agree on, refusing a directory priced in two.
    fn declared_currency(&self) -> Result<Option<crate::money::Currency>, CatalogError> {
        let mut found: Option<(ItemId, &crate::money::Currency)> = None;
        for item in self.items.values() {
            for value in item.props().values() {
                let crate::property::PropertyValue::Money(price) = value else {
                    continue;
                };
                match found {
                    Some((other, other_currency)) if other_currency != price.currency() => {
                        return Err(CatalogError::MixedCurrency {
                            item: item.id(),
                            currency: price.currency().code().to_owned(),
                            other,
                            other_currency: other_currency.code().to_owned(),
                        });
                    }
                    Some(_) => {}
                    None => found = Some((item.id(), price.currency())),
                }
            }
        }
        Ok(found.map(|(_, currency)| currency.clone()))
    }

    /// How many records the directory carries.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether no package carries a record.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// The rule names a property value carries, single or in a list.
fn collect_rules(value: &PropertyValue, out: &mut Vec<String>) {
    match value {
        PropertyValue::Rule(rule) => out.push(rule.clone()),
        PropertyValue::Set(values) => {
            for value in values {
                collect_rules(value, out);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::collections::BTreeMap;

    use units::Length;

    use super::*;
    use crate::external::ExternalSystemRegistry;
    use crate::family::{Family, FamilyCode};
    use crate::kind::{Kind, Trait};
    use crate::money::{Currency, Money};
    use crate::price::Price;
    use crate::property::{Property, PropertyCode, PropertyType, PropertyValue};
    use crate::rule::{
        AxisDomain, AxisKey, AxisType, AxisValue, FieldType, Pattern, PatternCount, RuleAxis, RuleCell, RuleFamily,
        RuleField, RuleOwner, RuleTable, RuleTableParts, RuleValue,
    };
    use crate::slug::Slug;

    fn id(package: u32, serial: u32) -> ItemId {
        ItemId::new(package, serial).expect("a non-zero item id")
    }

    fn kind() -> Kind {
        Kind::new(
            KindCode::new(1).expect("a kind code"),
            Slug::new("sheet-material").expect("a slug"),
            "Sheet material",
            [PropertyCode::new(1).expect("a property code")],
            [PropertyCode::new(1).expect("a property code")],
            [Trait::Sheet, Trait::Nestable],
        )
        .expect("a kind")
    }

    fn thickness() -> Property {
        Property::new(
            PropertyCode::new(1).expect("a property code"),
            Slug::new("thickness").expect("a slug"),
            "Thickness",
            PropertyType::Length { min: Length::from_micrometres(1_000), max: Length::from_micrometres(60_000) },
        )
        .expect("a property")
    }

    fn board(serial: u32, name: &str, slug: &str) -> NomenclatureItem {
        let props = BTreeMap::from([(
            PropertyCode::new(1).expect("a property code"),
            PropertyValue::Length(Length::from_micrometres(18_000)),
        )]);
        NomenclatureItem::new(
            id(712, serial),
            KindCode::new(1).expect("a kind code"),
            name,
            Slug::new(slug).expect("a slug"),
            props,
        )
        .expect("an item")
    }

    fn directory(items: impl IntoIterator<Item = NomenclatureItem>) -> Result<Catalogue, CatalogError> {
        directory_with(items, ExternalSystemRegistry::default())
    }

    fn directory_with(
        items: impl IntoIterator<Item = NomenclatureItem>,
        systems: ExternalSystemRegistry,
    ) -> Result<Catalogue, CatalogError> {
        Catalogue::new(
            items,
            Registries {
                kinds: KindRegistry::new([kind()]).expect("one kind"),
                properties: PropertyRegistry::new([thickness()]).expect("one property"),
                families: FamilyRegistry::new([Family::new(
                    FamilyCode::new(1).expect("a family code"),
                    Slug::new("oak").expect("a slug"),
                    "Oak",
                )
                .expect("a family")])
                .expect("one family"),
                systems,
                ..Registries::default()
            },
        )
    }

    fn system(text: &str) -> crate::item::ExternalSystemId {
        crate::item::ExternalSystemId::new(text).expect("a system id")
    }

    fn declared_systems() -> ExternalSystemRegistry {
        ExternalSystemRegistry::new([crate::external::ExternalSystem::new(system("erp"), "ERP").expect("a row")])
            .expect("one system")
    }

    /// A table of one cell, answering the board it names (or `id(712, 34)` when it names none).
    fn rule(id_text: &str, owner: RuleOwner, plate: Option<ItemId>) -> RuleTable {
        let thickness = Length::from_micrometres(18_000);
        let field = Slug::new("plate").expect("a slug");
        RuleTable::new(RuleTableParts {
            id: Slug::new(id_text).expect("a slug"),
            label: format!("Table {id_text}"),
            family: RuleFamily::Hardware,
            rule: Slug::new("cup-hinge").expect("a slug"),
            owner,
            axes: vec![RuleAxis::of(
                Slug::new("thickness").expect("a slug"),
                AxisType::Length,
                AxisDomain::Values(vec![AxisValue::Length(thickness)]),
            )],
            fields: vec![RuleField::new(field.clone(), FieldType::Item, true)],
            cells: vec![RuleCell::new(
                [AxisKey::point(AxisValue::Length(thickness))],
                [(field, RuleValue::Item(plate.unwrap_or_else(|| id(712, 34))))],
            )],
        })
        .expect("a complete table")
    }

    #[test]
    fn a_fastener_run_is_derived_from_the_record_s_rule_and_the_host_s_thickness() {
        // The record names the rule and nothing of the rule's numbers, so the derivation is the
        // chain plus the host: the starter's confirmat on an 18 mm side is a 32 mm row, 37 mm in
        // (O35, `docs/domain/fasteners.md` §2).
        let directory = crate::starter::default_catalogue().expect("the starter package");
        let confirmat = id(crate::starter::STARTER_PACKAGE, 302);
        let millimetres = |value: i64| Length::from_micrometres(value * 1_000);
        let positions = directory
            .fastener_positions(confirmat, millimetres(18), millimetres(200))
            .expect("the 18 mm cell of the record's rule");
        let widths: Vec<i64> = positions.iter().map(|position| position.micrometres() / 1_000).collect();
        assert_eq!(widths, vec![37, 69, 101, 133, 165], "37 mm in, a 32 mm pitch, 32 mm kept from the far edge");
        assert!(
            directory.fastener_positions(confirmat, millimetres(12), millimetres(200)).is_none(),
            "a 12 mm board is off the table's grid"
        );
    }

    #[test]
    fn a_joint_may_be_laid_by_a_rule_of_its_own_and_the_chain_answers_it() {
        // A person changes the pitch of one joint without touching the catalogue record it is bought
        // as (S4, `docs/domain/fasteners.md` §2): the name replaces the record's layout rule.
        let directory = crate::starter::default_catalogue().expect("the starter package");
        let confirmat = id(crate::starter::STARTER_PACKAGE, 302);
        let millimetres = |value: i64| Length::from_micrometres(value * 1_000);
        let shipped = directory.fastener_positions(confirmat, millimetres(18), millimetres(200)).expect("the row");
        assert_eq!(
            directory.rules_for(RuleFamily::Fastener, confirmat),
            vec!["side-panel-pattern".to_owned()],
            "the record's chain answers the shipped table and nothing else"
        );
        assert_eq!(
            directory.fastener_positions_by(Some("side-panel-pattern"), confirmat, millimetres(18), millimetres(200)),
            Some(shipped.clone()),
            "naming the record's own rule changes nothing"
        );
        assert!(
            directory
                .fastener_positions_by(Some("nobody-declares-this"), confirmat, millimetres(18), millimetres(200))
                .is_none(),
            "a rule nobody declares answers nothing rather than the record's row"
        );

        let pattern = |pitch: i64, from: i64, keep: i64| {
            Pattern::new(millimetres(pitch), millimetres(from), millimetres(keep), PatternCount::Fit)
        };
        let wide = RuleTable::new(RuleTableParts {
            id: Slug::new("wide-side").expect("a slug"),
            label: "A wide row".to_owned(),
            family: RuleFamily::Fastener,
            rule: Slug::new("wide-pitch").expect("a slug"),
            owner: RuleOwner::Item(confirmat),
            axes: vec![RuleAxis::of(
                Slug::new("thickness").expect("a slug"),
                AxisType::Length,
                AxisDomain::Values(vec![AxisValue::Length(millimetres(18))]),
            )],
            fields: vec![
                RuleField::new(Slug::new("length").expect("a slug"), FieldType::Length, true),
                RuleField::new(Slug::new("pattern").expect("a slug"), FieldType::Positions, true),
                RuleField::new(Slug::new("min-wall").expect("a slug"), FieldType::Length, true),
                RuleField::new(Slug::new("engagement").expect("a slug"), FieldType::Length, true),
            ],
            cells: vec![RuleCell::new(
                [AxisKey::point(AxisValue::Length(millimetres(18)))],
                [
                    (Slug::new("length").expect("a slug"), RuleValue::Length(millimetres(20))),
                    (Slug::new("pattern").expect("a slug"), RuleValue::Positions(pattern(100, 50, 50))),
                    (Slug::new("min-wall").expect("a slug"), RuleValue::Length(millimetres(4))),
                    (Slug::new("engagement").expect("a slug"), RuleValue::Length(millimetres(12))),
                ],
            )],
        })
        .expect("a complete table");
        let mut tables: Vec<RuleTable> = directory.rules().iter().cloned().collect();
        tables.push(wide);
        let directory = directory.with_rules(tables).expect("the table's owner is a record");
        assert!(
            directory.rules_for(RuleFamily::Fastener, confirmat).contains(&"wide-pitch".to_owned()),
            "the record's own table is offered beside the standard's"
        );
        let widths: Vec<i64> = directory
            .fastener_positions_by(Some("wide-pitch"), confirmat, millimetres(18), millimetres(200))
            .expect("the joint's own pitch")
            .iter()
            .map(|position| position.micrometres() / 1_000)
            .collect();
        assert_eq!(widths, vec![50, 150], "a 100 mm pitch 50 mm in, 50 mm kept at the far edge");
        assert_eq!(
            directory.fastener_positions(confirmat, millimetres(18), millimetres(200)),
            Some(shipped),
            "and a joint that names no rule still reads the record's row"
        );
    }

    #[test]
    fn a_fastener_table_without_its_family_s_results_is_refused_by_name() {
        let thickness = Length::from_micrometres(18_000);
        let field = Slug::new("length").expect("a slug");
        let refusal = RuleTable::new(RuleTableParts {
            id: Slug::new("no-pattern").expect("a slug"),
            label: "A row without a pattern".to_owned(),
            family: RuleFamily::Fastener,
            rule: Slug::new("side-panel-pattern").expect("a slug"),
            owner: RuleOwner::Standard,
            axes: vec![RuleAxis::of(
                Slug::new("thickness").expect("a slug"),
                AxisType::Length,
                AxisDomain::Values(vec![AxisValue::Length(thickness)]),
            )],
            fields: vec![RuleField::new(field.clone(), FieldType::Length, true)],
            cells: vec![RuleCell::new(
                [AxisKey::point(AxisValue::Length(thickness))],
                [(field, RuleValue::Length(thickness))],
            )],
        })
        .expect_err("a fastener table answers a pattern or it is not one");
        let sentence = refusal.to_string();
        assert!(sentence.contains("pattern") && sentence.contains("fastener pattern"), "{sentence}");
    }

    #[test]
    fn a_rule_that_names_a_record_the_directory_lacks_is_refused() {
        let refusal = directory([board(34, "White melamine", "white")])
            .expect("a directory")
            .with_rules([rule("orphan", RuleOwner::Standard, Some(id(712, 99)))])
            .expect_err("no package carries 712-99");
        let sentence = refusal.to_string();
        assert!(sentence.contains("712-99") && sentence.contains("orphan"), "{sentence}");
    }

    #[test]
    fn a_rule_belonging_to_a_record_the_directory_lacks_is_refused() {
        let refusal = directory([board(34, "White melamine", "white")])
            .expect("a directory")
            .with_rules([rule("orphan", RuleOwner::Item(id(712, 99)), None)])
            .expect_err("the owner is absent");
        let sentence = refusal.to_string();
        assert!(sentence.contains("belongs to item `712-99`"), "{sentence}");
    }

    #[test]
    fn the_item_s_table_answers_before_the_prototype_s_and_the_standard_s() {
        let owner = id(712, 34);
        let prototype = Slug::new("wardrobe").expect("a slug");
        let rule_name = Slug::new("cup-hinge").expect("a slug");
        let directory = directory([board(34, "White melamine", "white")])
            .expect("a directory")
            .with_rules([
                rule("standard", RuleOwner::Standard, None),
                rule("prototype", RuleOwner::Prototype(prototype.clone()), None),
                rule("item", RuleOwner::Item(owner), None),
            ])
            .expect("three owners, one rule");
        let answer = |item: ItemId, prototype: Option<&Slug>| {
            directory.rule_for(&rule_name, RuleFamily::Hardware, item, prototype).map(|table| table.id().to_string())
        };
        assert_eq!(answer(owner, Some(&prototype)).as_deref(), Some("item"), "the record's own table wins");
        assert_eq!(answer(id(712, 35), Some(&prototype)).as_deref(), Some("prototype"), "then the prototype's");
        assert_eq!(answer(id(712, 35), None).as_deref(), Some("standard"), "and the standard is the fallback");
    }

    #[test]
    fn a_record_is_found_by_id_by_kind_and_by_slug() {
        let directory = directory([board(34, "White melamine", "chipboard-18-white")]).expect("a directory");
        let item = directory.item(id(712, 34)).expect("the record");
        assert_eq!(item.name(), "White melamine");

        let kind = KindCode::new(1).expect("a kind code");
        assert_eq!(directory.items_of_kind(kind).count(), 1);
        assert_eq!(directory.item_by_slug(kind, "chipboard-18-white").map(NomenclatureItem::id), Some(id(712, 34)));
        assert!(directory.item(id(712, 35)).is_none());
        assert!(directory.item_by_slug(kind, "chipboard-18-oak").is_none());
        assert_eq!(directory.len(), 1);
    }

    #[test]
    fn a_missing_required_property_names_the_item_and_the_row() {
        let bare = NomenclatureItem::new(
            id(712, 34),
            KindCode::new(1).expect("a kind code"),
            "White melamine",
            Slug::new("white").expect("a slug"),
            BTreeMap::new(),
        )
        .expect("an item");
        let refusal = directory([bare]).expect_err("a sheet without a thickness");
        let sentence = refusal.to_string();
        assert!(
            sentence.contains("712-34") && sentence.contains("`1`"),
            "the item and the property are named: {sentence}"
        );
    }

    #[test]
    fn a_value_outside_its_range_is_refused_with_the_item_and_the_property() {
        let props = BTreeMap::from([(
            PropertyCode::new(1).expect("a property code"),
            PropertyValue::Length(Length::from_micrometres(200_000)),
        )]);
        let too_thick = NomenclatureItem::new(
            id(712, 34),
            KindCode::new(1).expect("a kind code"),
            "Fat board",
            Slug::new("fat").expect("a slug"),
            props,
        )
        .expect("an item");
        let refusal = directory([too_thick]).expect_err("200 mm is not a board");
        let sentence = refusal.to_string();
        assert!(sentence.contains("712-34") && sentence.contains("200 mm"), "{sentence}");
    }

    #[test]
    fn an_item_id_and_a_slug_inside_one_kind_are_claimed_once() {
        let refusal = directory([board(34, "One", "white"), board(34, "Two", "oak")]).expect_err("one id, one record");
        assert!(refusal.to_string().contains("declared twice"), "{refusal}");

        let refusal = directory([board(34, "One", "white"), board(35, "Two", "white")]).expect_err("one slug per kind");
        let sentence = refusal.to_string();
        assert!(sentence.contains("712-35") && sentence.contains("712-34"), "both records are named: {sentence}");
    }

    #[test]
    fn an_unknown_kind_is_refused_before_its_properties_are_read() {
        let item = NomenclatureItem::new(
            id(712, 34),
            KindCode::new(9).expect("a kind code"),
            "Mystery",
            Slug::new("mystery").expect("a slug"),
            BTreeMap::new(),
        )
        .expect("an item");
        let refusal = directory([item]).expect_err("no package declares kind 9");
        assert!(refusal.to_string().contains("kind `9`"), "{refusal}");
    }

    /// A kind priced by the sheet, with one price row.
    fn priced_kind(traits: impl IntoIterator<Item = Trait>) -> Kind {
        Kind::new(
            KindCode::new(2).expect("a kind code"),
            Slug::new("sheet-material-priced").expect("a slug"),
            "Sheet material",
            [PropertyCode::new(2).expect("a property code")],
            [],
            traits,
        )
        .expect("a kind")
    }

    fn price_row() -> Property {
        Property::new(
            PropertyCode::new(2).expect("a property code"),
            Slug::new("price").expect("a slug"),
            "Price",
            PropertyType::Money,
        )
        .expect("a property")
    }

    fn priced(serial: u32, currency: &str) -> NomenclatureItem {
        let currency = Currency::new(currency, 100).expect("a currency");
        let props = BTreeMap::from([(
            PropertyCode::new(2).expect("a property code"),
            PropertyValue::Money(Price::typed(Money::from_minor(320_000), currency)),
        )]);
        NomenclatureItem::new(
            id(712, serial),
            KindCode::new(2).expect("a kind code"),
            "Oak veneered chipboard",
            Slug::new(format!("priced-{serial}")).expect("a slug"),
            props,
        )
        .expect("an item")
    }

    fn priced_directory(
        items: impl IntoIterator<Item = NomenclatureItem>,
        kind: Kind,
    ) -> Result<Catalogue, CatalogError> {
        Catalogue::new(
            items,
            Registries {
                kinds: KindRegistry::new([kind]).expect("one kind"),
                properties: PropertyRegistry::new([price_row()]).expect("one property"),
                ..Registries::default()
            },
        )
    }

    #[test]
    fn a_priced_record_needs_a_kind_that_says_what_one_price_buys() {
        // The unit is a trait, so a price on a kind with none can never be read: the load refuses it
        // instead of leaving a consumer to guess.
        let refusal = priced_directory([priced(34, "EUR")], priced_kind([Trait::Sheet]))
            .expect_err("the kind names no price unit");
        let sentence = refusal.to_string();
        assert!(sentence.contains("712-34") && sentence.contains("no price unit"), "{sentence}");
    }

    #[test]
    fn a_directory_is_priced_in_one_currency_and_a_second_one_names_both_records() {
        let directory = priced_directory([priced(34, "EUR")], priced_kind([Trait::PriceSheet])).expect("one currency");
        assert_eq!(
            directory.currency().map(Currency::code),
            Some("EUR"),
            "the directory reads the money its records carry"
        );

        let refusal = priced_directory([priced(34, "EUR"), priced(35, "RUB")], priced_kind([Trait::PriceSheet]))
            .expect_err("one directory, one money");
        let sentence = refusal.to_string();
        assert!(sentence.contains("712-35") && sentence.contains("712-34"), "both records are named: {sentence}");
        assert!(sentence.contains("EUR") && sentence.contains("RUB"), "and both currencies: {sentence}");
    }

    /// A family registry with one `oak` family, optionally read against `sample`.
    fn oak_family(sample: Option<ItemId>) -> FamilyRegistry {
        let row = Family::new(FamilyCode::new(1).expect("a family code"), Slug::new("oak").expect("a slug"), "Oak")
            .expect("a family");
        let row = match sample {
            Some(sample) => row.sampled(sample),
            None => row,
        };
        FamilyRegistry::new([row]).expect("one family")
    }

    fn ranked(serial: u32, rank: Option<u16>) -> NomenclatureItem {
        board(serial, "White melamine", &format!("white-{serial}"))
            .in_family(FamilyCode::new(1).expect("a family code"), rank)
    }

    #[test]
    fn a_family_orders_its_members_by_rank_and_then_by_id() {
        let directory = Catalogue::new(
            [ranked(35, Some(2)), ranked(34, None), ranked(36, Some(1))],
            Registries {
                kinds: KindRegistry::new([kind()]).expect("one kind"),
                properties: PropertyRegistry::new([thickness()]).expect("one property"),
                families: oak_family(None),
                ..Registries::default()
            },
        )
        .expect("a directory");
        let family = FamilyCode::new(1).expect("a family code");
        let order: Vec<ItemId> = directory.family_members(family).map(NomenclatureItem::id).collect();
        assert_eq!(order, vec![id(712, 36), id(712, 35), id(712, 34)], "rank one, rank two, then the unranked");
        assert_eq!(directory.family_size(family), 3);
        assert_eq!(directory.family_members(FamilyCode::new(2).expect("a code")).count(), 0);
    }

    #[test]
    fn two_members_of_one_family_cannot_hold_one_rank() {
        let refusal = Catalogue::new(
            [ranked(34, Some(1)), ranked(35, Some(1))],
            Registries {
                kinds: KindRegistry::new([kind()]).expect("one kind"),
                properties: PropertyRegistry::new([thickness()]).expect("one property"),
                families: oak_family(None),
                ..Registries::default()
            },
        )
        .expect_err("a family ranks each member once");
        let sentence = refusal.to_string();
        assert!(
            sentence.contains("712-35") && sentence.contains("712-34") && sentence.contains("rank 1"),
            "{sentence}"
        );
    }

    #[test]
    fn a_family_read_against_a_record_of_another_family_is_refused() {
        let refusal = Catalogue::new(
            [ranked(34, Some(1))],
            Registries {
                kinds: KindRegistry::new([kind()]).expect("one kind"),
                properties: PropertyRegistry::new([thickness()]).expect("one property"),
                families: oak_family(Some(id(712, 99))),
                ..Registries::default()
            },
        )
        .expect_err("712-99 is not an oak member");
        assert!(refusal.to_string().contains("712-99"), "{refusal}");
    }

    #[test]
    fn a_foreign_key_reads_its_record_and_an_undeclared_system_is_refused() {
        let key = crate::item::ExternalKey::new(system("erp"), "A-1200").expect("a key");
        let anchored = board(34, "White melamine", "white").with_external(key).expect("a key");
        let directory = directory_with([anchored], declared_systems()).expect("a directory");
        assert_eq!(directory.by_external("erp", "A-1200").map(NomenclatureItem::id), Some(id(712, 34)));
        assert!(directory.by_external("erp", "A-1201").is_none(), "nothing is matched by name");

        // A system is a registry row: a key written with a word nobody declared is refused, so `1C`
        // and `1с` cannot become two worlds for one supplier.
        let stranger = crate::item::ExternalKey::new(system("1c"), "K-1").expect("a key");
        let stray = board(35, "Oak", "oak").with_external(stranger).expect("a key");
        let refusal = directory_with([stray], declared_systems()).expect_err("no package declares `1c`");
        let sentence = refusal.to_string();
        assert!(sentence.contains("`1c`") && sentence.contains("712-35"), "{sentence}");
    }

    #[test]
    fn two_records_claiming_one_foreign_key_are_refused() {
        let key = || crate::item::ExternalKey::new(system("erp"), "A-1200").expect("a key");
        let first = board(34, "White melamine", "white").with_external(key()).expect("a key");
        let second = board(35, "Oak", "oak").with_external(key()).expect("a key");
        let refusal = directory_with([first, second], declared_systems()).expect_err("one key, one record");
        let sentence = refusal.to_string();
        assert!(
            sentence.contains("712-35") && sentence.contains("712-34") && sentence.contains("A-1200"),
            "{sentence}"
        );
    }

    #[test]
    fn a_reference_must_resolve_to_a_record_of_the_directory() {
        let property = Property::new(
            PropertyCode::new(2).expect("a property code"),
            Slug::new("plug").expect("a slug"),
            "Plug",
            PropertyType::Ref,
        )
        .expect("a property");
        let kind = Kind::new(
            KindCode::new(2).expect("a kind code"),
            Slug::new("fastener").expect("a slug"),
            "Fastener",
            [PropertyCode::new(2).expect("a property code")],
            [],
            [Trait::Piece],
        )
        .expect("a kind");
        let item = NomenclatureItem::new(
            id(712, 40),
            KindCode::new(2).expect("a kind code"),
            "Dowel",
            Slug::new("dowel").expect("a slug"),
            BTreeMap::from([(PropertyCode::new(2).expect("a property code"), PropertyValue::Ref(id(712, 41)))]),
        )
        .expect("an item");
        let refusal = Catalogue::new(
            [item],
            Registries {
                kinds: KindRegistry::new([kind]).expect("one kind"),
                properties: PropertyRegistry::new([property]).expect("one property"),
                ..Registries::default()
            },
        )
        .expect_err("712-41 is absent");
        assert!(refusal.to_string().contains("712-41"), "{refusal}");
    }

    fn set_code(value: u16) -> crate::set::SetCode {
        crate::set::SetCode::new(value).expect("a set code")
    }

    fn entry(value: u16, required: bool) -> crate::set::SetEntry {
        crate::set::SetEntry::new(PropertyCode::new(value).expect("a property code"), required)
    }

    fn density() -> Property {
        Property::new(
            PropertyCode::new(3).expect("a property code"),
            Slug::new("density").expect("a slug"),
            "Density",
            PropertyType::Number { unit: Slug::new("kg-m3").expect("a slug"), min: 0, max: 2_000 },
        )
        .expect("a property")
    }

    fn density_unit() -> crate::unit::Unit {
        crate::unit::Unit::new(
            crate::unit::UnitCode::new(1).expect("a unit code"),
            Slug::new("kg-m3").expect("a slug"),
            "Kilogram per cubic metre",
            crate::unit::Quantity::Density,
            1,
            0,
        )
        .expect("a unit")
    }

    fn decorated_row() -> Property {
        Property::new(
            PropertyCode::new(2).expect("a property code"),
            Slug::new("decor").expect("a slug"),
            "Decor",
            PropertyType::Text { max_chars: 48 },
        )
        .expect("a property")
    }

    fn chipboard_kind() -> Kind {
        Kind::new(
            KindCode::new(1).expect("a kind code"),
            Slug::new("chipboard").expect("a slug"),
            "Chipboard",
            [],
            [],
            [Trait::Sheet],
        )
        .expect("a kind")
        .with_sets([Slug::new("sheet").expect("a slug"), Slug::new("board").expect("a slug")])
    }

    fn two_sets() -> crate::set::SetRegistry {
        crate::set::SetRegistry::new([
            crate::set::Set::new(set_code(1), Slug::new("sheet").expect("a slug"), "Sheet", [entry(1, true)])
                .expect("a set"),
            crate::set::Set::new(
                set_code(2),
                Slug::new("board").expect("a slug"),
                "Board",
                [entry(3, true), entry(2, false)],
            )
            .expect("a set"),
        ])
        .expect("two sets")
    }

    fn composed() -> Registries {
        Registries {
            kinds: KindRegistry::new([chipboard_kind()]).expect("one kind"),
            properties: PropertyRegistry::new([thickness(), decorated_row(), density()]).expect("three rows"),
            sets: two_sets(),
            units: crate::unit::UnitRegistry::new([density_unit()]).expect("one unit"),
            ..Registries::default()
        }
    }

    #[test]
    fn a_kind_composing_two_sets_accepts_their_union_and_still_requires_a_row() {
        let directory = Catalogue::new([], composed()).expect("a directory");
        let kind = directory.kinds().get(KindCode::new(1).expect("a kind code")).expect("the kind");
        assert_eq!(kind.accepts().len(), 3, "its own rows plus every set's");
        assert!(kind.required().contains(&PropertyCode::new(1).expect("a code")));
        assert!(
            kind.required().contains(&PropertyCode::new(3).expect("a code")),
            "the second set's required row is required too"
        );
        assert!(!kind.required().contains(&PropertyCode::new(2).expect("a code")), "an optional row stays optional");

        // The record carries the first set's required row and the optional one, and misses the second
        // set's required row: the schema expansion is what refuses it.
        let props = BTreeMap::from([
            (PropertyCode::new(1).expect("a code"), PropertyValue::Length(Length::from_micrometres(18_000))),
            (PropertyCode::new(2).expect("a code"), PropertyValue::Text("oak".to_owned())),
        ]);
        let board = NomenclatureItem::new(
            id(712, 40),
            KindCode::new(1).expect("a kind code"),
            "Chipboard",
            Slug::new("chipboard-18-oak").expect("a slug"),
            props,
        )
        .expect("an item");
        let refusal = Catalogue::new([board], composed()).expect_err("density is required by the second set");
        assert!(
            matches!(&refusal, CatalogError::MissingProperty { property, .. } if property == "density"),
            "{refusal}"
        );
    }

    #[test]
    fn a_kind_that_cites_a_set_no_package_declares_is_refused() {
        let kind = Kind::new(
            KindCode::new(1).expect("a kind code"),
            Slug::new("chipboard").expect("a slug"),
            "Chipboard",
            [],
            [],
            [],
        )
        .expect("a kind")
        .with_sets([Slug::new("lumber").expect("a slug")]);
        let registries = Registries { kinds: KindRegistry::new([kind]).expect("one kind"), ..Registries::default() };
        let refusal = Catalogue::new([], registries).expect_err("no such set");
        assert!(matches!(refusal, CatalogError::UnknownSet { .. }), "{refusal}");
        assert!(refusal.to_string().contains("lumber"), "{refusal}");
    }

    #[test]
    fn a_set_names_a_property_the_packages_declare_and_a_default_its_row_accepts() {
        let unknown = crate::set::SetRegistry::new([crate::set::Set::new(
            set_code(1),
            Slug::new("sheet").expect("a slug"),
            "Sheet",
            [entry(9, true)],
        )
        .expect("a set")])
        .expect("one set");
        let refusal = Catalogue::new([], Registries { sets: unknown, ..Registries::default() })
            .expect_err("property 9 is not declared");
        assert!(matches!(refusal, CatalogError::UnknownSetProperty { .. }), "{refusal}");

        let wrong = crate::set::SetRegistry::new([crate::set::Set::new(
            set_code(1),
            Slug::new("sheet").expect("a slug"),
            "Sheet",
            [entry(1, true).defaulting(PropertyValue::Text("18".to_owned()))],
        )
        .expect("a set")])
        .expect("one set");
        let refusal = Catalogue::new(
            [],
            Registries {
                properties: PropertyRegistry::new([thickness()]).expect("one row"),
                sets: wrong,
                ..Registries::default()
            },
        )
        .expect_err("a text is not a thickness");
        assert!(matches!(refusal, CatalogError::SetDefault { .. }), "{refusal}");
    }

    #[test]
    fn a_measured_number_in_an_undeclared_unit_is_refused() {
        let refusal = Catalogue::new(
            [],
            Registries { properties: PropertyRegistry::new([density()]).expect("one row"), ..Registries::default() },
        )
        .expect_err("kg-m3 is not declared");
        assert!(matches!(refusal, CatalogError::UnknownUnit { .. }), "{refusal}");
        assert!(refusal.to_string().contains("kg-m3"), "{refusal}");
    }

    #[test]
    fn a_list_property_refuses_a_repeated_value_and_a_single_one_a_list() {
        let applications = Property::new(
            PropertyCode::new(1).expect("a property code"),
            Slug::new("applications").expect("a slug"),
            "Applications",
            PropertyType::Enum(vec!["kitchen".to_owned(), "office".to_owned()]),
        )
        .expect("a row")
        .repeated();
        let kind = Kind::new(
            KindCode::new(1).expect("a kind code"),
            Slug::new("board").expect("a slug"),
            "Board",
            [PropertyCode::new(1).expect("a property code")],
            [],
            [],
        )
        .expect("a kind");
        let registries = |row: Property| Registries {
            kinds: KindRegistry::new([kind.clone()]).expect("one kind"),
            properties: PropertyRegistry::new([row]).expect("one row"),
            ..Registries::default()
        };
        let twice = PropertyValue::Set(vec![
            PropertyValue::Enum("kitchen".to_owned()),
            PropertyValue::Enum("kitchen".to_owned()),
        ]);
        let board = |value: PropertyValue| {
            NomenclatureItem::new(
                id(712, 41),
                KindCode::new(1).expect("a kind code"),
                "Board",
                Slug::new("board-41").expect("a slug"),
                BTreeMap::from([(PropertyCode::new(1).expect("a code"), value)]),
            )
            .expect("an item")
        };
        let refusal =
            Catalogue::new([board(twice)], registries(applications)).expect_err("a list holds one of each value");
        assert!(refusal.to_string().contains("repeats"), "{refusal}");

        let single = Property::new(
            PropertyCode::new(1).expect("a property code"),
            Slug::new("applications").expect("a slug"),
            "Applications",
            PropertyType::Enum(vec!["kitchen".to_owned()]),
        )
        .expect("a row");
        let refusal = Catalogue::new(
            [board(PropertyValue::Set(vec![PropertyValue::Enum("kitchen".to_owned())]))],
            registries(single),
        )
        .expect_err("a single-value row refuses a list");
        assert!(refusal.to_string().contains("not a list"), "{refusal}");
    }

    #[test]
    fn a_record_filed_in_a_folder_the_tree_lacks_is_refused() {
        let folder = crate::folder::FolderCode::new(5).expect("a folder code");
        let item = board(42, "Filed board", "filed-board").filed_in(folder);
        let refusal = directory([item]).expect_err("the tree is empty");
        assert!(matches!(refusal, CatalogError::UnknownItemFolder { .. }), "{refusal}");
    }

    #[test]
    fn a_record_measured_in_a_unit_the_packages_lack_is_refused() {
        let unit = crate::unit::UnitCode::new(5).expect("a unit code");
        let item = board(43, "Measured board", "measured-board").measured_in(unit);
        let refusal = directory([item]).expect_err("no unit is declared");
        assert!(matches!(refusal, CatalogError::UnknownItemUnit { .. }), "{refusal}");
    }

    #[test]
    fn a_record_says_what_it_is_in_its_own_file() {
        let class = "10.11".parse::<model::ClassCode>().expect("a class code");
        let classed = board(44, "Oak shelf", "oak-shelf").classed_as(class);
        assert_eq!(classed.class(), Some(class));
        assert_eq!(board(45, "Bare board", "bare-board").class(), None, "a record need not be classed");
        let text = serde_json::to_string(&classed).expect("the record writes");
        assert!(text.contains("\"class\""), "the class is written beside the kind: {text}");
        let read: NomenclatureItem = serde_json::from_str(&text).expect("the record reads");
        assert_eq!(read.class(), Some(class), "the class travels in the record's own file");
        let unclassed = serde_json::to_string(&board(45, "Bare board", "bare-board")).expect("the record writes");
        assert!(!unclassed.contains("\"class\""), "an unclassed record writes no field: {unclassed}");
    }

    #[test]
    fn a_class_the_registry_does_not_assign_is_refused_with_the_item_and_the_code() {
        let class = "99.99.99".parse::<model::ClassCode>().expect("a class code");
        let item = board(46, "Classed board", "classed-board").classed_as(class);
        let refusal = directory([item]).expect_err("no registry row carries 99.99.99");
        assert!(matches!(refusal, CatalogError::UnknownClass { .. }), "{refusal}");
        let sentence = refusal.to_string();
        assert!(sentence.contains("712-46") && sentence.contains("99.99.99"), "the item and the code: {sentence}");
    }

    /// A second kind, so a query's by-kind order has two groups to walk.
    ///
    /// It accepts the thickness row without requiring it, so a record can be one the table has no
    /// value for in that column.
    fn hardware() -> Kind {
        Kind::new(
            KindCode::new(2).expect("a kind code"),
            Slug::new("hardware").expect("a slug"),
            "Hardware",
            [PropertyCode::new(1).expect("a property code"), PropertyCode::new(2).expect("a property code")],
            [],
            [Trait::Bought],
        )
        .expect("a kind")
    }

    /// The sheet kind of the query fixtures, which also answers a decor.
    fn sheet_kind() -> Kind {
        Kind::new(
            KindCode::new(1).expect("a kind code"),
            Slug::new("sheet-material").expect("a slug"),
            "Sheet material",
            [PropertyCode::new(1).expect("a property code"), PropertyCode::new(2).expect("a property code")],
            [PropertyCode::new(1).expect("a property code")],
            [Trait::Sheet, Trait::Nestable],
        )
        .expect("a kind")
    }

    /// The decor's name, which the table draws in a column of its own.
    fn color() -> Property {
        Property::new(
            PropertyCode::new(2).expect("a property code"),
            Slug::new("color").expect("a slug"),
            "Color",
            PropertyType::Text { max_chars: 40 },
        )
        .expect("a property")
    }

    fn folder_code(number: u16) -> crate::folder::FolderCode {
        crate::folder::FolderCode::new(number).expect("a folder code")
    }

    /// A directory of the two kinds, two folders and the system a foreign key names.
    fn query_directory(items: impl IntoIterator<Item = NomenclatureItem>) -> Catalogue {
        Catalogue::new(
            items,
            Registries {
                kinds: KindRegistry::new([sheet_kind(), hardware()]).expect("two kinds"),
                properties: PropertyRegistry::new([thickness(), color()]).expect("two properties"),
                systems: declared_systems(),
                folders: FolderRegistry::new([
                    crate::folder::Folder::new(folder_code(1), Slug::new("boards").expect("a slug"), "Boards")
                        .expect("a folder"),
                    crate::folder::Folder::new(folder_code(2), Slug::new("edges").expect("a slug"), "Edges")
                        .expect("a folder"),
                ])
                .expect("two folders"),
                ..Registries::default()
            },
        )
        .expect("a directory")
    }

    /// A board of the key's kind, cut from stock `millimetres` thick.
    fn board_mm(serial: u32, name: &str, slug: &str, millimetres: i64) -> NomenclatureItem {
        let props = BTreeMap::from([(
            PropertyCode::new(1).expect("a property code"),
            PropertyValue::Length(Length::from_micrometres(millimetres * 1_000)),
        )]);
        NomenclatureItem::new(
            id(712, serial),
            KindCode::new(1).expect("a kind code"),
            name,
            Slug::new(slug).expect("a slug"),
            props,
        )
        .expect("an item")
    }

    /// A record of the second kind that carries no thickness at all.
    fn bare(serial: u32, name: &str, slug: &str) -> NomenclatureItem {
        NomenclatureItem::new(
            id(712, serial),
            KindCode::new(2).expect("a kind code"),
            name,
            Slug::new(slug).expect("a slug"),
            BTreeMap::new(),
        )
        .expect("an item")
    }

    /// The same record with a decor named.
    fn decorated(item: NomenclatureItem, decor: &str) -> NomenclatureItem {
        item.with_prop(PropertyCode::new(2).expect("a property code"), PropertyValue::Text(decor.to_owned()))
    }

    /// A record of the second kind, with the one property it needs.
    fn screw(serial: u32, name: &str, slug: &str) -> NomenclatureItem {
        let props = BTreeMap::from([(
            PropertyCode::new(1).expect("a property code"),
            PropertyValue::Length(Length::from_micrometres(4_000)),
        )]);
        NomenclatureItem::new(
            id(712, serial),
            KindCode::new(2).expect("a kind code"),
            name,
            Slug::new(slug).expect("a slug"),
            props,
        )
        .expect("an item")
    }

    /// The names a query answered, in the order it answered them.
    fn names(directory: &Catalogue, query: &Query) -> Vec<String> {
        directory
            .query(query)
            .ids()
            .iter()
            .filter_map(|id| directory.item(*id))
            .map(|item| item.name().to_owned())
            .collect()
    }

    #[test]
    fn a_query_answers_in_the_order_of_the_index_it_reads() {
        let directory = query_directory([
            board(34, "White melamine", "white"),
            board(35, "Oak veneer", "oak").filed_in(folder_code(2)),
            screw(36, "Confirmat", "confirmat").filed_in(folder_code(1)),
            board(37, "Ash", "ash"),
        ]);
        assert_eq!(
            names(&directory, &Query::all()),
            vec!["Ash", "Oak veneer", "White melamine", "Confirmat"],
            "by kind, then by name: the sheet records before the hardware one"
        );
        assert_eq!(
            names(&directory, &Query { sort: Sort::Folder, ..Query::all() }),
            vec!["Confirmat", "Oak veneer", "Ash", "White melamine"],
            "by folder, then by name, with the records no folder holds last"
        );
        assert_eq!(
            directory.query(&Query { sort: Sort::Folder, ..Query::all() }).ids()[0],
            id(712, 36),
            "the folder order starts at the first folder the registry declares"
        );
    }

    #[test]
    fn a_query_matches_the_name_the_slug_and_a_foreign_key_ignoring_case() {
        let key = crate::item::ExternalKey::new(system("erp"), "A-1200").expect("a key");
        let directory = query_directory([
            board(34, "ДСП Белый", "dsp-belyi"),
            board(35, "Oak veneer", "oak-18").with_external(key).expect("a key"),
        ]);
        let found = |text: &str| names(&directory, &Query { text: text.to_owned(), ..Query::all() });
        assert_eq!(found("дсп"), vec!["ДСП Белый"], "a name matches whatever case the person types");
        assert_eq!(found("DSP"), vec!["ДСП Белый"], "and the slug an article lives in does too");
        assert_eq!(found("a-1200"), vec!["Oak veneer"], "a supplier's key is the article the shop knows");
        assert_eq!(found(""), vec!["Oak veneer", "ДСП Белый"], "a cleared filter asks for the listing");
        assert!(found("яблоко").is_empty(), "nothing is matched by a name no record carries");
    }

    #[test]
    fn a_queries_counts_agree_with_its_filter_and_never_hide_an_unfiled_record() {
        let directory = query_directory([
            board(34, "Oak veneer", "oak-1").filed_in(folder_code(1)),
            board(35, "Oak door", "oak-2").filed_in(folder_code(1)),
            board(36, "Oak shelf", "oak-3"),
            screw(37, "Oak pin", "oak-pin").filed_in(folder_code(2)),
        ]);
        let sheet = KindCode::new(1).expect("a kind code");
        let answer = directory.query(&Query { text: "oak".to_owned(), ..Query::all() });
        assert_eq!(answer.len(), 4);
        assert_eq!(answer.of_kind(sheet), 3);
        assert_eq!(answer.in_folder(folder_code(1)), 2);
        assert_eq!(answer.in_folder(folder_code(2)), 1);
        assert_eq!(answer.unfiled(), 1, "the record no folder holds is counted, never hidden");
        assert_eq!(answer.total(), 4);
        assert_eq!(answer.in_folder(folder_code(9)), 0, "a branch with no match is drawn with a zero");

        let narrowed = directory.query(&Query {
            kind: Some(KindCode::new(2).expect("a kind code")),
            text: "oak".to_owned(),
            ..Query::all()
        });
        assert_eq!(narrowed.len(), 1);
        assert_eq!(narrowed.of_kind(sheet), 3, "a kind filter does not narrow the counts beside it");
        assert_eq!(narrowed.total(), 4);
    }

    #[test]
    fn a_class_filter_narrows_records_and_counts_keep_the_text_and_archived_scope() {
        let shelf: ClassCode = "10.11".parse().expect("a shelf class");
        let drawer: ClassCode = "10.12".parse().expect("a drawer class");
        let directory = query_directory([
            board(34, "Oak shelf", "oak-shelf").classed_as(shelf),
            board(35, "Oak drawer", "oak-drawer").classed_as(drawer),
            screw(36, "Oak pin", "oak-pin"),
        ]);
        let answer = directory.query(&Query { text: "oak".to_owned(), ..Query::all() });
        assert_eq!(answer.len(), 3);
        assert_eq!(answer.of_class(shelf), 1);
        assert_eq!(answer.of_class(drawer), 1);
        let query = Query { class: Some(shelf), text: "oak".to_owned(), ..Query::all() };
        let filtered = directory.query(&query);
        assert_eq!(names(&directory, &query), vec!["Oak shelf"]);
        assert_eq!(filtered.of_class(drawer), 1, "a class filter leaves the counts beside it whole");
        assert_eq!(filtered.of_kind(KindCode::new(2).expect("a kind code")), 1);
    }

    #[test]
    fn the_archived_switch_brings_retired_records_back() {
        let directory =
            query_directory([board(34, "Live board", "live"), board(35, "Retired board", "retired").archived()]);
        assert_eq!(names(&directory, &Query::all()), vec!["Live board"], "a listing opens on what is in production");
        assert_eq!(
            names(&directory, &Query { archived: true, ..Query::all() }),
            vec!["Live board", "Retired board"],
            "the switch brings the retired rows back rather than deleting them (§6)"
        );
    }

    #[test]
    fn a_folder_filter_admits_only_the_records_filed_there() {
        let directory = query_directory([
            board(34, "Filed board", "filed").filed_in(folder_code(1)),
            board(35, "Other board", "other").filed_in(folder_code(2)),
            board(36, "Loose board", "loose"),
        ]);
        let filed = Query { folder: FolderFilter::Filed(folder_code(2)), ..Query::all() };
        assert_eq!(names(&directory, &filed), vec!["Other board"]);
        let unfiled = Query { folder: FolderFilter::Unfiled, ..Query::all() };
        assert_eq!(names(&directory, &unfiled), vec!["Loose board"]);
    }

    /// The names a query answered, ordered by one column of the table, retired rows included.
    fn order(directory: &Catalogue, column: Column, descending: bool) -> Vec<String> {
        names(directory, &Query { sort: Sort::Column { column, descending }, archived: true, ..Query::all() })
    }

    #[test]
    fn a_column_order_sorts_by_its_header_and_lists_a_missing_value_last() {
        let directory = query_directory([
            decorated(board_mm(34, "Oak", "oak", 18), "oak"),
            bare(35, "Pin", "pin"),
            decorated(board_mm(36, "Ash", "ash", 10), "ash").filed_in(folder_code(1)),
            board_mm(37, "Birch", "birch", 25).filed_in(folder_code(2)),
            board_mm(38, "Zed", "zed", 18).archived(),
        ]);
        assert_eq!(
            order(&directory, Column::Thickness, false),
            vec!["Ash", "Oak", "Zed", "Birch", "Pin"],
            "thinnest first, the record with no thickness last"
        );
        assert_eq!(
            order(&directory, Column::Thickness, true),
            vec!["Birch", "Oak", "Zed", "Ash", "Pin"],
            "and the absent value stays last when the order reverses"
        );
        assert_eq!(
            order(&directory, Column::Decor, false),
            vec!["Ash", "Oak", "Birch", "Pin", "Zed"],
            "a record whose kind carries no decor follows the ones that do"
        );
        assert_eq!(
            order(&directory, Column::Folder, false),
            vec!["Ash", "Birch", "Oak", "Pin", "Zed"],
            "the first folder, then the second, then the unfiled records"
        );
        assert_eq!(
            order(&directory, Column::Archived, true)[0],
            "Zed",
            "the retired record leads the descending order"
        );
        assert_eq!(order(&directory, Column::Name, false), vec!["Ash", "Birch", "Oak", "Pin", "Zed"]);
        assert_eq!(
            order(&directory, Column::Kind, false),
            vec!["Ash", "Birch", "Oak", "Zed", "Pin"],
            "the sheet records before the hardware one"
        );
    }

    #[test]
    fn two_records_with_one_value_in_a_column_fall_back_to_their_names() {
        let directory = query_directory([
            board_mm(34, "Oak", "oak", 18),
            board_mm(35, "Ash", "ash", 18),
            board_mm(36, "Birch", "birch", 10),
        ]);
        assert_eq!(order(&directory, Column::Thickness, false), vec!["Birch", "Ash", "Oak"]);
        assert_eq!(
            order(&directory, Column::Thickness, true),
            vec!["Ash", "Oak", "Birch"],
            "two equal values keep their names' order even when the column reverses"
        );
    }

    #[test]
    fn a_price_order_reads_the_priced_records_of_the_starter() {
        let directory = crate::starter::default_catalogue().expect("the starter package");
        let query = Query { sort: Sort::Column { column: Column::Price, descending: false }, ..Query::all() };
        let answer = directory.query(&query);
        let rows: Vec<Option<u64>> = answer
            .ids()
            .iter()
            .filter_map(|id| directory.item(*id))
            .map(|item| directory.price(item).map(|view| view.price.value().minor()))
            .collect();
        let priced: Vec<u64> = rows.iter().flatten().copied().collect();
        assert!(priced.len() > 1, "the starter prices more than one record");
        assert!(priced.windows(2).all(|pair| pair[0] <= pair[1]), "cheapest first: {priced:?}");
        assert!(rows.last().is_some_and(Option::is_none), "a record with no price is listed last");
    }

    #[test]
    #[ignore = "builds a million records; run it deliberately with `cargo test -p catalog --lib a_query_over_a_million_records -- --ignored --nocapture`"]
    fn a_query_over_a_million_records_costs_the_rows_it_answers() {
        const ROWS: u32 = 1_000_000;
        let folders = FolderRegistry::new((1..=8).map(|number| {
            crate::folder::Folder::new(
                folder_code(number),
                Slug::new(format!("folder-{number}")).expect("a slug"),
                format!("Folder {number}"),
            )
            .expect("a folder")
        }))
        .expect("eight folders");

        let started = std::time::Instant::now();
        let items: Vec<NomenclatureItem> = (1..=ROWS)
            .map(|serial| {
                let mut item = board_mm(
                    serial,
                    &format!("board {serial:07}"),
                    &format!("board-{serial:07}"),
                    10 + i64::from(serial % 20),
                );
                if serial % 3 == 0 {
                    item = item.filed_in(folder_code((serial % 8 + 1) as u16));
                }
                if serial % 10 == 0 {
                    item = item.archived();
                }
                item
            })
            .collect();
        let generated = started.elapsed();

        let started = std::time::Instant::now();
        let directory = Catalogue::new(
            items,
            Registries {
                kinds: KindRegistry::new([kind()]).expect("one kind"),
                properties: PropertyRegistry::new([thickness()]).expect("one property"),
                folders,
                ..Registries::default()
            },
        )
        .expect("a million records");
        let built = started.elapsed();

        let started = std::time::Instant::now();
        let all = directory.query(&Query::all());
        let unfiltered = started.elapsed();

        let started = std::time::Instant::now();
        let filtered = directory.query(&Query { text: "board 0999999".to_owned(), ..Query::all() });
        let by_text = started.elapsed();

        let started = std::time::Instant::now();
        let by_folder = directory.query(&Query { sort: Sort::Folder, ..Query::all() });
        let folder_order = started.elapsed();

        let started = std::time::Instant::now();
        let by_thickness = directory
            .query(&Query { sort: Sort::Column { column: Column::Thickness, descending: false }, ..Query::all() });
        let column_order = started.elapsed();

        println!(
            "catalog: {ROWS} records — generated {generated:.0?}, index built {built:.0?}, \
             unfiltered {unfiltered:.0?}, one text hit {by_text:.0?}, by folder {folder_order:.0?}, \
             by thickness {column_order:.0?}; \
             an index entry is {} bytes",
            std::mem::size_of::<Entry>()
        );
        assert_eq!(all.len() as u32, ROWS / 10 * 9, "every live record, and no retired one");
        assert_eq!(all.ids()[0], id(712, 1), "the answer is the index's order, not the file's");
        assert_eq!(all.ids()[all.len() - 1], id(712, ROWS - 1), "and it ends at the last live record");
        assert_eq!(filtered.ids(), [id(712, 999_999)], "a text fragment answers the one record it names");
        assert_eq!(by_folder.len(), all.len(), "both orders answer the same set");
        assert_eq!(by_thickness.len(), all.len(), "and the column order answers it too");
        assert_eq!(all.of_kind(KindCode::new(1).expect("a kind code")), all.len());
    }

    #[test]
    fn a_two_axis_system_answers_one_cell_and_misses_with_a_sentence() {
        use crate::axes::AxisRegistry;
        use crate::overlay::{Overlay, VariantMatrix, VariantRow};
        use crate::part::{ContentHash, PartPath, PartRef};
        use crate::price::Price;
        let base = crate::starter::default_catalogue().expect("the starter");
        let system_kind = base.kinds().by_slug("system").expect("the starter ships the system kind").code();
        let price_code = base.properties().by_slug(crate::view::PRICE_SLUG).expect("a price row").code();
        let part =
            PartRef::new(PartPath::new("parts/drawer.z3l").expect("a path"), ContentHash::of_bytes(b"drawer"), None);
        let lengths = [Length::from_micrometres(270_000), Length::from_micrometres(360_000)];
        let variants = ["antaro", "orion"];
        let system = NomenclatureItem::new(
            id(1, 999),
            system_kind,
            "Drawer system",
            Slug::new("drawer-system").expect("a slug"),
            BTreeMap::new(),
        )
        .expect("the system")
        .with_part(part.clone())
        .with_axis("nominal-length", lengths.iter().copied().map(PropertyValue::Length).collect())
        .with_axis("variant", variants.iter().map(|v| PropertyValue::Text((*v).to_owned())).collect());
        let registries = Registries {
            kinds: base.kinds().clone(),
            properties: base.properties().clone(),
            families: base.families().clone(),
            systems: base.systems().clone(),
            sets: base.sets().clone(),
            units: base.units().clone(),
            folders: base.folders().clone(),
            axes: base.axes().clone(),
        };
        let mut items: Vec<NomenclatureItem> = base.items().cloned().collect();
        items.push(system.clone());
        let directory = Catalogue::new(items, registries).expect("the directory with a system");
        let date = crate::property::Date::new(2026, 12, 15).expect("a date");
        let source = crate::item::ExternalSystemId::new("erp").expect("a source");
        let currency = crate::money::Currency::new("RUB", 100).expect("a currency");
        let row = |length: Length, variant: &str, article: &str, minor: u64, on_hand: u64| VariantRow {
            item: id(1, 999),
            axes: BTreeMap::from([
                ("nominal-length".to_owned(), PropertyValue::Length(length)),
                ("variant".to_owned(), PropertyValue::Text(variant.to_owned())),
            ]),
            article: Some(article.to_owned()),
            price: Some(crate::money::Money::from_minor(minor)),
            on_hand: Some(on_hand),
        };
        let matrix = VariantMatrix::new(
            "erp-matrix",
            source,
            date,
            Some(currency.clone()),
            vec![
                row(lengths[0], "antaro", "A-270", 10_000, 5),
                row(lengths[1], "antaro", "A-360", 12_000, 3),
                row(lengths[0], "orion", "O-270", 11_000, 7),
            ],
        )
        .expect("a matrix");
        let directory = directory.with_overlays([Overlay::Variants(matrix)]).expect("the matrix loads");

        let key = |length: Length, variant: &str| {
            BTreeMap::from([
                ("nominal-length".to_owned(), PropertyValue::Length(length)),
                ("variant".to_owned(), PropertyValue::Text(variant.to_owned())),
            ])
        };
        let cell = directory.variant_cell(id(1, 999), &key(lengths[0], "antaro")).expect("the cell");
        assert_eq!(cell.article.as_deref(), Some("A-270"));
        assert_eq!(cell.price.as_ref().map(Price::value), Some(crate::money::Money::from_minor(10_000)));
        assert_eq!(cell.on_hand, Some(5));
        assert_eq!(
            directory.article_with_axes(id(1, 999), &key(lengths[1], "antaro")).expect("article"),
            Some("A-360".to_owned())
        );
        let priced =
            directory.price_with_axes(id(1, 999), &key(lengths[0], "orion")).expect("a price").expect("priced");
        assert_eq!(priced.value(), crate::money::Money::from_minor(11_000));
        assert_eq!(priced.price.currency().code(), "RUB");
        assert_eq!(directory.on_hand_with_axes(id(1, 999), &key(lengths[0], "orion")).expect("stock"), Some(7));
        assert_eq!(directory.part_with_axes(id(1, 999), &key(lengths[0], "antaro")).expect("the part"), Some(&part));
        assert_eq!(directory.part_with_axes(id(1, 999), &key(lengths[1], "antaro")).expect("the part"), Some(&part));

        let refusal = directory.variant_cell(id(1, 999), &key(lengths[1], "orion")).expect_err("no cell");
        let sentence = refusal.to_string();
        assert!(sentence.contains("Drawer system"), "{sentence}");
        assert!(sentence.contains("nominal-length=360") && sentence.contains("variant=orion"), "{sentence}");
        assert!(sentence.contains("erp"), "the source is named: {sentence}");

        // A record with no axes answers the same queries with the empty key.
        let support = id(crate::starter::STARTER_PACKAGE, 301);
        let empty = BTreeMap::new();
        assert_eq!(directory.article_with_axes(support, &empty).expect("article"), None);
        let own = directory.price_with_axes(support, &empty).expect("price").expect("priced");
        assert_eq!(own.value(), crate::money::Money::from_minor(18_000));
        assert_eq!(directory.on_hand_with_axes(support, &empty).expect("stock"), None);

        // A record with axes that also carries a scalar price is refused at load.
        let mut with_price = system.clone();
        with_price = with_price.with_prop(
            price_code,
            PropertyValue::Money(Price::typed(crate::money::Money::from_minor(1), currency.clone())),
        );
        let bad = Registries {
            kinds: base.kinds().clone(),
            properties: base.properties().clone(),
            families: base.families().clone(),
            systems: base.systems().clone(),
            sets: base.sets().clone(),
            units: base.units().clone(),
            folders: base.folders().clone(),
            axes: AxisRegistry::new(base.axes().iter().cloned()).expect("axes"),
        };
        let mut bad_items: Vec<NomenclatureItem> = base.items().cloned().collect();
        bad_items.push(with_price);
        let refusal = Catalogue::new(bad_items, bad).expect_err("axes and a scalar price");
        assert!(matches!(refusal, CatalogError::AxesWithScalar { .. }), "{refusal}");
    }
}
