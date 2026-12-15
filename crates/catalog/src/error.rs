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
    /// A part reference that is not a file inside its package (`§8`).
    #[error(transparent)]
    Part(Box<crate::part::PartError>),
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
    /// A bore of a diameter no drill in the park has.
    #[error("the park holds no drill of {diameter}; a bore is never rounded to the nearest one")]
    NoDrill {
        /// The diameter the bore asked for.
        diameter: units::Length,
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
    /// A record names a rule no connected package declares for its property's family.
    #[error("item `{item}` names rule `{rule}`, which no connected package declares")]
    UnknownItemRule {
        /// The item.
        item: ItemId,
        /// The rule its property names, as the package wrote it.
        rule: String,
    },
    /// An item carries a class the semantic registry does not assign.
    #[error(
        "item `{item}` is classed `{class}`, which this build's registry does not assign; the rows are `docs/domain/classes.md`"
    )]
    UnknownClass {
        /// The item.
        item: ItemId,
        /// The class it names.
        class: model::ClassCode,
    },
    /// A record with axes also carries a scalar article or price, which a matrix owns.
    #[error(
        "item `{item}` declares axes and also carries `{property}`; a bought system keeps its articles and prices in the matrix"
    )]
    AxesWithScalar {
        /// The record.
        item: ItemId,
        /// The scalar row it also carries.
        property: String,
    },
    /// A record names an axis its kind does not cite.
    #[error("item `{item}` uses axis `{axis}`, which kind `{kind}` does not cite")]
    ItemAxisNotCited {
        /// The record.
        item: ItemId,
        /// Its kind.
        kind: crate::kind::KindCode,
        /// The axis it named.
        axis: String,
    },
    /// A record offers an axis value the axis row does not offer.
    #[error("item `{item}`, axis `{axis}`: `{value}` is not one of its offered values")]
    ItemAxisValue {
        /// The record.
        item: ItemId,
        /// The axis.
        axis: String,
        /// The value it named.
        value: String,
    },
    /// A kind cites an axis no package declares.
    #[error("kind `{kind}` cites axis `{axis}`, which no connected package declares")]
    UnknownAxis {
        /// The kind row.
        kind: String,
        /// The axis slug.
        axis: String,
    },
    /// A matrix cell has no row in the source that should answer it.
    #[error(
        "record `{record}` (`{item}`) has no cell for {values} in source `{system}`; the matrix does not hold that combination"
    )]
    MissingCell {
        /// The record.
        item: ItemId,
        /// Its name.
        record: String,
        /// Every axis value, written as `axis=value, …`.
        values: String,
        /// The source that should answer it.
        system: String,
    },
    /// A matrix row names an axis or a value the record does not offer.
    #[error("overlay `{overlay}`, item `{item}`, axis `{axis}`: {reason}")]
    MatrixRow {
        /// The overlay file's name.
        overlay: String,
        /// The record the row names.
        item: ItemId,
        /// The axis that is wrong.
        axis: String,
        /// What is wrong with it.
        reason: String,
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
    ///
    /// The property is named by the slug its file writes, because that is the word a person who
    /// wrote the record can find (`§5.2`).
    #[error("item `{item}` is missing `{property}`, which kind `{kind}` requires")]
    MissingProperty {
        /// The item.
        item: ItemId,
        /// The kind that requires it.
        kind: KindCode,
        /// The property that is absent, by slug.
        property: String,
    },
    /// An item carries a property its kind does not accept.
    #[error("item `{item}` carries `{property}`, which kind `{kind}` does not accept")]
    PropertyNotAccepted {
        /// The item.
        item: ItemId,
        /// The kind that refuses it.
        kind: KindCode,
        /// The property that is not accepted, by slug.
        property: String,
    },
    /// A value does not fit the property row that declares it.
    #[error("item `{item}`, property `{property}`: {reason}")]
    Property {
        /// The item.
        item: ItemId,
        /// The property row, by the slug its file writes.
        property: String,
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
    #[error(
        "item `{item}` is claimed from `{system}` by overlay `{overlay}` and by `{other}`; one record has one row per source"
    )]
    StockClaimed {
        /// The item.
        item: ItemId,
        /// The overlay that claims it.
        overlay: String,
        /// The overlay that already holds it.
        other: String,
        /// The source both overlays come from.
        system: String,
    },
    /// An overlay row does not carry the field its flavour reads.
    #[error("overlay `{overlay}`, item `{id}`: {reason}")]
    OverlayRow {
        /// The overlay file's name.
        overlay: String,
        /// The row's record.
        id: ItemId,
        /// What is wrong with the row.
        reason: String,
    },
    /// An overlay file is missing a fact its flavour requires.
    #[error("overlay `{overlay}`: {reason}")]
    OverlayFile {
        /// The overlay file's name.
        overlay: String,
        /// What is missing.
        reason: String,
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
    /// A rule table id is claimed twice.
    #[error("rule table `{id}` is declared twice; a table has one id")]
    DuplicateRule {
        /// The id both tables wrote.
        id: String,
    },
    /// Two tables answer one rule for one owner, so the chain cannot pick.
    #[error("two rule tables answer `{rule}` for {owner}; one rule has one table per owner")]
    RuleOwnerClaimed {
        /// The rule both tables answer.
        rule: String,
        /// The owner they share, in the words a person reads.
        owner: String,
    },
    /// A rule table declares no axis.
    #[error("rule table `{table}` declares no axis; a table is a lookup over at least one quantity")]
    RuleAxes {
        /// The table.
        table: String,
    },
    /// A rule table declares more axes than a lookup may have.
    #[error("rule table `{table}` declares {count} axes; the limit is {limit}")]
    RuleTooManyAxes {
        /// The table.
        table: String,
        /// How many axes it declared.
        count: usize,
        /// The limit.
        limit: usize,
    },
    /// Two axes of one table share a key.
    #[error("rule table `{table}` names axis `{axis}` twice; a table has one row per quantity")]
    RuleDuplicateAxis {
        /// The table.
        table: String,
        /// The key both axes wrote.
        axis: String,
    },
    /// An axis whose declared domain cannot be read.
    #[error("rule table `{table}`, axis `{axis}`: {reason}")]
    RuleAxis {
        /// The table.
        table: String,
        /// The axis.
        axis: String,
        /// What is wrong with it, in one sentence.
        reason: String,
    },
    /// A rule table declares no result field.
    #[error("rule table `{table}` declares no result; a cell has to answer something")]
    RuleFields {
        /// The table.
        table: String,
    },
    /// A rule table declares more result fields than a cell may carry.
    #[error("rule table `{table}` declares {count} results; the limit is {limit}")]
    RuleTooManyFields {
        /// The table.
        table: String,
        /// How many results it declared.
        count: usize,
        /// The limit.
        limit: usize,
    },
    /// Two result fields of one table share a key.
    #[error("rule table `{table}` names result `{field}` twice; a cell answers one value per result")]
    RuleDuplicateField {
        /// The table.
        table: String,
        /// The key both fields wrote.
        field: String,
    },
    /// A result field's declaration contradicts its own type.
    #[error("rule table `{table}`, result `{field}`: {reason}")]
    RuleField {
        /// The table.
        table: String,
        /// The result field.
        field: String,
        /// What is wrong with it, in one sentence.
        reason: String,
    },
    /// A rule table declares no cell.
    #[error("rule table `{table}` declares no cell; a lookup needs one answer per combination")]
    RuleCells {
        /// The table.
        table: String,
    },
    /// A rule table declares more cells than a lookup may hold.
    #[error("rule table `{table}` declares {count} cells; the limit is {limit}")]
    RuleTooManyCells {
        /// The table.
        table: String,
        /// How many cells it declared.
        count: usize,
        /// The limit.
        limit: usize,
    },
    /// A cell's key list does not match the table's axes.
    #[error("rule table `{table}`, cell {cell}: it names {keys} keys for {axes} axes")]
    RuleKeyCount {
        /// The table.
        table: String,
        /// The cell's number in the file, one-based.
        cell: usize,
        /// How many keys it names.
        keys: usize,
        /// How many axes the table declares.
        axes: usize,
    },
    /// A cell key names a value its axis does not hold.
    #[error("rule table `{table}`, axis `{axis}`: `{value}` is not one of its values")]
    RuleKeyOutside {
        /// The table.
        table: String,
        /// The axis.
        axis: String,
        /// The value the cell wrote.
        value: String,
    },
    /// A cell key covers no value at all.
    #[error("rule table `{table}`, axis `{axis}`: a span has to cover at least one value")]
    RuleKeyEmpty {
        /// The table.
        table: String,
        /// The axis.
        axis: String,
    },
    /// A combination no cell answers.
    #[error(
        "rule table `{table}` leaves {axis} = {value} uncovered; every combination of its axes has to be in one cell"
    )]
    RuleUncovered {
        /// The table.
        table: String,
        /// The axis the gap starts on.
        axis: String,
        /// The value nothing answers.
        value: String,
    },
    /// Two cells claim one combination.
    #[error("rule table `{table}`: two cells claim {axis} = {value}; one combination has one answer")]
    RuleOverlap {
        /// The table.
        table: String,
        /// The axis the overlap starts on.
        axis: String,
        /// The value both cells claim.
        value: String,
    },
    /// A mechanism record carries no class, so nothing says what it is made of.
    #[error("record `{name}` (`{item}`) carries no class; a mechanism is a class whose parts a rule names")]
    MechanismNoClass {
        /// The record.
        item: ItemId,
        /// Its name, for the sentence.
        name: String,
    },
    /// A mechanism record names no hardware rule table.
    #[error("record `{name}` (`{item}`) names no hardware rule table")]
    MechanismNoRule {
        /// The record.
        item: ItemId,
        /// Its name.
        name: String,
    },
    /// A mechanism record names a hardware rule table no package declares.
    #[error("record `{name}` (`{item}`) names rule table `{rule}`, which no package declares")]
    MechanismUnknownRule {
        /// The record.
        item: ItemId,
        /// Its name.
        name: String,
        /// The rule table it named.
        rule: String,
    },
    /// A rule table of a mechanism names no record field.
    #[error("rule table `{table}` names no record a mechanism is made of")]
    MechanismNoParts {
        /// The table.
        table: String,
    },
    /// A mechanism rule names a record the directory does not hold.
    #[error("mechanism `{item}`: field `{field}` names record `{part}`, which the directory does not hold")]
    MechanismUnknownPart {
        /// The mechanism record.
        item: ItemId,
        /// The field that named the part.
        field: String,
        /// The record it named.
        part: ItemId,
    },
    /// A cell names a result the table does not declare.
    #[error("rule table `{table}`, cell {cell}: `{field}` is not one of its results")]
    RuleUnknownField {
        /// The table.
        table: String,
        /// The cell's number in the file, one-based.
        cell: usize,
        /// The result key the cell wrote.
        field: String,
    },
    /// A cell omits a result its table requires.
    #[error("rule table `{table}`, cell {cell}: it does not answer `{field}`, which the table requires")]
    RuleMissingField {
        /// The table.
        table: String,
        /// The cell's number in the file, one-based.
        cell: usize,
        /// The result it omits.
        field: String,
    },
    /// A cell's value is not of its result's type.
    #[error("rule table `{table}`, result `{field}`: {reason}")]
    RuleValue {
        /// The table.
        table: String,
        /// The result field.
        field: String,
        /// Why the value cannot be one, in one sentence.
        reason: String,
    },
    /// A cell names a record the connected packages do not carry.
    #[error("rule table `{table}`, result `{field}`: item `{item}` is not one of the connected packages' records")]
    RuleUnknownItem {
        /// The table.
        table: String,
        /// The result field.
        field: String,
        /// The record it names.
        item: ItemId,
    },
    /// A rule table belongs to a record the connected packages do not carry.
    #[error("rule table `{table}` belongs to item `{item}`, which is not one of the connected packages' records")]
    RuleUnknownOwner {
        /// The table.
        table: String,
        /// The record it belongs to.
        item: ItemId,
    },
    /// A slug result is outside the closed list its field declares.
    #[error("rule table `{table}`, result `{field}`: `{slug}` is not one of its values")]
    RuleUnknownSlug {
        /// The table.
        table: String,
        /// The result field.
        field: String,
        /// The slug the cell wrote.
        slug: String,
    },
    /// An application names an axis the table does not have.
    #[error("rule table `{table}` has no axis `{axis}`")]
    RuleNoAxis {
        /// The table.
        table: String,
        /// The axis it was asked about.
        axis: String,
    },
    /// An application leaves an axis without a value.
    #[error("rule table `{table}` needs a value for axis `{axis}`")]
    RuleAxisMissing {
        /// The table.
        table: String,
        /// The axis it was not given.
        axis: String,
    },
    /// An application's value is outside its axis.
    #[error("rule table `{table}`, axis `{axis}`: `{value}` is not one of its values")]
    RuleOutside {
        /// The table.
        table: String,
        /// The axis.
        axis: String,
        /// The value it was given.
        value: String,
    },
    /// An application's combination no cell answers.
    #[error("rule table `{table}` answers nothing for the combination it was asked")]
    RuleUnanswered {
        /// The table.
        table: String,
    },
    /// A table of a family that derives a row omits the result that family must answer.
    #[error("rule table `{table}` is {family} and does not answer `{field}`")]
    RuleFamilyField {
        /// The table.
        table: String,
        /// The family, in the words a sentence uses.
        family: &'static str,
        /// The result the family requires.
        field: String,
    },
    /// A table of a family that derives a row is not keyed by the axis the derivation knows.
    #[error("rule table `{table}` is {family} and has no `{axis}` axis")]
    RuleFamilyAxis {
        /// The table.
        table: String,
        /// The family, in the words a sentence uses.
        family: &'static str,
        /// The axis the family requires.
        axis: String,
    },
}
