//! The one sentence a refusal speaks: which package row, which rule.

use model::ItemId;
use thiserror::Error;

use crate::family::FamilyCode;
use crate::kind::KindCode;
use crate::property::PropertyCode;
use crate::slug::MAX_SLUG_CHARS;

/// Why a directory row, a value or a whole package was refused.
///
/// Every variant names the row it refuses, because a package arrives from a supplier and a person
/// has to find the line: "which package, which item, which property, which value"
/// (`docs/domain/nomenclature.md` §16).
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum CatalogError {
    /// A row with an empty name, label or slug.
    #[error("`{row}` is empty; a row that names itself must have one")]
    Empty {
        /// What was empty, in the words a person reads.
        row: &'static str,
    },
    /// A text that cannot be a slug.
    #[error("`{text}` is not a slug: use 1 to {MAX_SLUG_CHARS} characters of ASCII letters, digits, `-` and `_`")]
    Slug {
        /// The text that was refused.
        text: String,
    },
    /// A row longer than its budget.
    #[error("`{text}` is {length} characters long; the limit is {limit}")]
    TooLong {
        /// The text that was refused.
        text: String,
        /// How many characters it has.
        length: usize,
        /// How many it may have.
        limit: usize,
    },
    /// Two rows of one registry claim the same code.
    #[error("`{code}` is declared twice; a registry row has one code")]
    DuplicateCode {
        /// The code that repeated, as the registry prints it.
        code: String,
    },
    /// Two rows of one registry claim the same slug.
    #[error("`{slug}` is declared twice; a registry row has one slug")]
    DuplicateSlug {
        /// The slug that repeated.
        slug: String,
    },
    /// A kind requires a property it does not accept.
    #[error("kind `{kind}` requires property `{property}`, which it does not accept")]
    RequiredNotAccepted {
        /// The kind row.
        kind: KindCode,
        /// The property row.
        property: PropertyCode,
    },
    /// A kind names more than one price unit, so one price has two readings.
    #[error("kind `{kind}` names more than one price unit; a kind buys in one unit")]
    PriceUnits {
        /// The kind row.
        kind: KindCode,
    },
    /// A record carries a price and its kind buys in no unit.
    #[error(
        "item `{item}` carries a price, and kind `{kind}` names no price unit: a price buys a sheet, a metre, a piece or a set"
    )]
    PriceWithoutUnit {
        /// The item.
        item: ItemId,
        /// The kind whose traits name no unit.
        kind: KindCode,
    },
    /// A record carries a price and the record names no currency for it.
    #[error("item `{item}` carries a price, and its package names no currency to write it in")]
    PriceWithoutCurrency {
        /// The item.
        item: ItemId,
    },
    /// Two records of one directory are priced in different currencies, and one directory is one money.
    #[error(
        "item `{item}` is priced in {currency}, and item `{other}` in {other_currency}; a directory names one currency"
    )]
    MixedCurrency {
        /// The item that disagrees.
        item: ItemId,
        /// The currency it names.
        currency: String,
        /// The item that set the directory's currency.
        other: ItemId,
        /// The currency that item names.
        other_currency: String,
    },
    /// A closed list with no value, or with one value twice.
    #[error("the closed list of `{slug}` is empty or repeats a value")]
    EnumList {
        /// The property row's slug.
        slug: String,
    },
    /// A unit whose scale is zero, so nothing converts to the base with it.
    #[error("unit `{slug}` scales by zero, so no value reaches its quantity's base")]
    UnitScale {
        /// The unit row's slug.
        slug: String,
    },
    /// A unit asking a field for more decimals than a field may show.
    #[error("unit `{slug}` asks for {decimals} decimals; the limit is {limit}")]
    TooManyDecimals {
        /// The unit row's slug.
        slug: String,
        /// How many it asks for.
        decimals: u8,
        /// How many a field may show.
        limit: u8,
    },
    /// A set that names no property.
    #[error("set `{slug}` names no property; a set exists to name some")]
    EmptySet {
        /// The set row's slug.
        slug: String,
    },
    /// A set naming one property twice.
    #[error("set `{slug}` names property `{property}` twice; a set holds one entry per property")]
    DuplicateSetProperty {
        /// The set row's slug.
        slug: String,
        /// The property it names twice.
        property: PropertyCode,
    },
    /// A kind citing a set no connected package declares.
    #[error("kind `{kind}` cites set `{slug}`, which no connected package declares")]
    UnknownSet {
        /// The kind row.
        kind: KindCode,
        /// The set's slug, as the package wrote it.
        slug: String,
    },
    /// A set entry naming a property no package declares.
    #[error("set `{set}` names property `{property}`, which no connected package declares")]
    UnknownSetProperty {
        /// The set row.
        set: crate::set::SetCode,
        /// The property row.
        property: PropertyCode,
    },
    /// A set default that does not fit its property row.
    #[error("set `{set}`, property `{property}`: the default is refused because {reason}")]
    SetDefault {
        /// The set row.
        set: crate::set::SetCode,
        /// The property row.
        property: PropertyCode,
        /// What is wrong with the default, in the words the row supplies.
        reason: String,
    },
    /// A folder whose parent no connected package declares.
    #[error("folder `{folder}` sits under `{parent}`, which no connected package declares")]
    UnknownFolderParent {
        /// The folder row.
        folder: crate::folder::FolderCode,
        /// The parent it names.
        parent: crate::folder::FolderCode,
    },
    /// A folder chain that returns to a folder it already held.
    #[error("folder `{folder}` is its own ancestor; the folder tree has a cycle")]
    FolderCycle {
        /// The folder the walk started from.
        folder: crate::folder::FolderCode,
    },
    /// A folder chain deeper than the tree allows.
    #[error("folder `{folder}` sits deeper than {limit} levels; the folder tree is bounded")]
    FolderTooDeep {
        /// The folder the walk started from.
        folder: crate::folder::FolderCode,
        /// The limit it passed.
        limit: u16,
    },
    /// A record filed in a folder no connected package declares.
    #[error("item `{item}` is filed in folder `{folder}`, which no connected package declares")]
    UnknownItemFolder {
        /// The item.
        item: ItemId,
        /// The folder it names.
        folder: crate::folder::FolderCode,
    },
    /// A record filed in a folder its file names by slug, which none declares.
    #[error("item `{item}` is filed in folder `{slug}`, which no connected package declares")]
    UnknownFolderSlug {
        /// The item.
        item: ItemId,
        /// The slug its file wrote.
        slug: String,
    },
    /// A record measured in a unit its file names by slug, which none declares.
    #[error("item `{item}` is measured in `{slug}`, which no connected package declares")]
    UnknownUnitSlug {
        /// The item.
        item: ItemId,
        /// The slug its file wrote.
        slug: String,
    },
    /// A property measured in a unit no connected package declares.
    #[error("property `{property}` is measured in `{unit}`, which no connected package declares")]
    UnknownUnit {
        /// The property row.
        property: PropertyCode,
        /// The unit's slug.
        unit: String,
    },
    /// A record naming a unit no connected package declares.
    #[error("item `{item}` is measured in `{unit}`, which no connected package declares")]
    UnknownItemUnit {
        /// The item.
        item: ItemId,
        /// The unit's slug, as the package wrote it.
        unit: String,
    },
    /// A record whose unit measures what its kind's price is not read in.
    #[error(
        "item `{item}` is measured in `{unit}`, and its kind `{kind}` is priced per metre: a length unit and a priced length go together"
    )]
    UnitPriceDisagreement {
        /// The item.
        item: ItemId,
        /// The kind row.
        kind: KindCode,
        /// The unit's slug.
        unit: String,
    },
    /// A file whose path is absolute, leaves its package or is empty.
    #[error("`{path}` is not a path inside a package: write it relative to the package's root")]
    AssetPath {
        /// The path that was refused.
        path: String,
    },
    /// An item names a kind the connected packages do not declare.
    #[error("item `{item}` is of kind `{kind}`, which no connected package declares")]
    UnknownKind {
        /// The item.
        item: ItemId,
        /// The kind it names.
        kind: KindCode,
    },
    /// An item carries a property the registries do not declare.
    #[error("item `{item}` carries property `{property}`, which no connected package declares")]
    UnknownProperty {
        /// The item.
        item: ItemId,
        /// The property it names.
        property: PropertyCode,
    },
    /// An item is missing a property its kind requires.
    #[error("item `{item}` is missing `{property}`, which kind `{kind}` requires")]
    MissingProperty {
        /// The item.
        item: ItemId,
        /// The kind that requires it.
        kind: KindCode,
        /// The property that is absent.
        property: PropertyCode,
    },
    /// An item carries a property its kind does not accept.
    #[error("item `{item}` carries `{property}`, which kind `{kind}` does not accept")]
    PropertyNotAccepted {
        /// The item.
        item: ItemId,
        /// The kind that refuses it.
        kind: KindCode,
        /// The property that is not accepted.
        property: PropertyCode,
    },
    /// A value does not fit the property row that declares it.
    #[error("item `{item}`, property `{property}`: {reason}")]
    Property {
        /// The item.
        item: ItemId,
        /// The property row.
        property: PropertyCode,
        /// What is wrong, in the words the row itself supplies.
        reason: String,
    },
    /// An item repeats another item's slug inside one kind.
    #[error("item `{item}` takes the slug `{slug}`, which item `{other}` already holds in kind `{kind}`")]
    DuplicateItemSlug {
        /// The item.
        item: ItemId,
        /// The item that holds the slug.
        other: ItemId,
        /// The kind both are of.
        kind: KindCode,
        /// The slug both claim.
        slug: String,
    },
    /// An item repeats another item's id.
    #[error("item `{id}` is declared twice; an item id is never reused")]
    DuplicateItem {
        /// The id that repeated.
        id: ItemId,
    },
    /// A foreign system is declared twice.
    #[error("`{system}` is declared twice; one id names one system")]
    DuplicateSystem {
        /// The system id that repeated.
        system: String,
    },
    /// One overlay file names one item twice.
    #[error("overlay `{overlay}` names item `{item}` twice; one file holds one count per record")]
    DuplicateStock {
        /// The overlay's name.
        overlay: String,
        /// The item it names twice.
        item: ItemId,
    },
    /// Two overlays of the directory name one item, so its count has two answers.
    #[error("item `{item}` is counted by overlay `{overlay}` and by `{other}`; one record has one stock")]
    StockClaimed {
        /// The item.
        item: ItemId,
        /// The overlay that claims it.
        overlay: String,
        /// The overlay that already holds it.
        other: String,
    },
    /// An overlay names a source no connected package declares.
    #[error("overlay `{overlay}` is written by `{system}`, which no connected package declares")]
    UnknownStockSource {
        /// The overlay's name.
        overlay: String,
        /// The system it names.
        system: String,
    },
    /// An item names a foreign system no connected package declares.
    #[error("item `{item}` names foreign system `{system}`, which no connected package declares")]
    UnknownSystem {
        /// The item.
        item: ItemId,
        /// The system it names.
        system: String,
    },
    /// Two records claim one foreign key, so an import would resolve it to two items.
    #[error("item `{item}` claims `{system}` key `{key}`, which item `{other}` already holds")]
    ExternalKeyClaimed {
        /// The item.
        item: ItemId,
        /// The item that already holds the key.
        other: ItemId,
        /// The system both keys belong to.
        system: String,
        /// The key both claim.
        key: String,
    },
    /// An item names its external key twice.
    #[error("item `{item}` names `{system}` twice; an item has one key per system")]
    DuplicateExternalKey {
        /// The item.
        item: ItemId,
        /// The system whose key repeated.
        system: String,
    },
    /// A family code is not declared.
    #[error("`{code}` is not a family any connected package declares")]
    UnknownFamily {
        /// The family that was asked for.
        code: FamilyCode,
    },
    /// Two members of one family hold one rank.
    #[error(
        "item `{item}` and item `{other}` both hold rank {rank} in family `{family}`; a family ranks each member once"
    )]
    DuplicateRank {
        /// The family both belong to.
        family: crate::family::FamilyCode,
        /// The rank both claim.
        rank: u16,
        /// The record that claims it.
        item: ItemId,
        /// The record that already holds it.
        other: ItemId,
    },
    /// A family's reference sample is not one of its members.
    #[error("family `{family}` is read against item `{sample}`, which is not one of its members")]
    SampleNotMember {
        /// The family.
        family: crate::family::FamilyCode,
        /// The record it names as its sample.
        sample: ItemId,
    },
    /// A slot id is not the shape a rule writes.
    #[error("`{text}` is not a slot id: use lower-case letters, digits and `.`, `-` or `_` between them")]
    SlotId {
        /// The text that was refused.
        text: String,
    },
    /// A record names a family by a slug no connected package declares.
    #[error("`{slug}` is not a family any connected package declares")]
    UnknownFamilySlug {
        /// The slug the file used.
        slug: String,
    },
    /// A record carries a rank and names no family to hold it.
    #[error("item `{item}` carries a rank and names no family; a rank orders the members of a family")]
    RankWithoutFamily {
        /// The record.
        item: ItemId,
    },
    /// A record names a kind by a slug no connected package declares.
    #[error("`{slug}` is not a kind any connected package declares")]
    UnknownKindSlug {
        /// The slug the file used.
        slug: String,
    },
    /// A record names a property by a slug no connected package declares.
    #[error("`{slug}` is not a property any connected package declares")]
    UnknownPropertySlug {
        /// The slug the file used.
        slug: String,
    },
    /// A date the calendar does not have.
    #[error("`{text}` is not a date this calendar has; write a year, a month and a day")]
    Date {
        /// The date as it was written.
        text: String,
    },
}
