//! The nomenclature directory: the items a workshop works from.
//!
//! This crate is the directory's data and its rules, never its files: a package is read and written
//! by the shell, and `param`, `mesh`, `engine` and `export` reach the directory through the queries
//! this crate answers (`docs/domain/nomenclature.md` §15).
//!
//! The design is one decision repeated at four scales (ADR 0148):
//!
//! - **one item envelope** ([`NomenclatureItem`]): an id, a kind, a name, a slug, typed properties,
//!   the render material it names (`§7`) and nothing a consumer may special-case;
//! - **registries, not code**: [`Kind`], [`Property`] and [`Family`] are rows a package carries, so a
//!   workshop's own vocabulary arrives as data;
//! - **traits are the closed vocabulary** ([`Trait`]): a consumer asks whether an item is a sheet or
//!   banded, never what its kind is called, so a new kind needs no code change;
//! - **a snapshot, not a live store**: a reader holds one value of one revision and the shell swaps
//!   it whole (ADR 0148, `§13`);
//! - **rules are tables** ([`RuleTable`]): a package's fastener pattern or supplier table is typed
//!   axes and typed cells, complete and non-overlapping when it loads, answered down the item →
//!   prototype → standard chain (ADR 0150, 0260).
//!
//! The `ItemId` itself lives in `model`, because a scene node stores it and `model` must not depend
//! on the directory: the id is document data, the record behind it is not.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod author;
mod axes;
mod catalogue;
mod error;
mod external;
mod family;
mod folder;
mod import;
mod interior;
mod item;
mod kind;
mod mechanism;
mod money;
mod overlay;
mod part;
mod plain;
mod price;
mod property;
mod prototype;
mod rule;
mod select;
mod set;
mod set_import;
mod skill_card;
mod slug;
mod source;
mod starter;
mod unit;
mod view;
mod wire;
mod write;

pub use author::{Author, RecordFields, RecordOutcome, RecordRequest};
pub use axes::{Axis, AxisCode, AxisRegistry};
pub use catalogue::{Answer, Catalogue, Column, FolderFilter, Query, Registries, Sort};
pub use error::CatalogError;
pub use external::{ExternalSystem, ExternalSystemRegistry};
pub use family::{Family, FamilyCode, FamilyRegistry};
pub use folder::{Folder, FolderCode, FolderRegistry, MAX_FOLDER_DEPTH};
pub use import::{Applied, PRICE_LIST_HEADER, PriceBatch};
pub use interior::{
    AssetDraft, AssetFolder, DEFAULT_ASSET_FOLDERS, INTERIOR_VERSION, InteriorAsset, InteriorError, InteriorLibrary,
    InteriorStore, LIBRARY_FILE, MAX_ASSET_NAME_CHARS, MAX_INTERIOR_ASSETS, PARTS_DIR, PromoteRequest, Promoted,
    THUMBS_DIR, default_folders, read_library,
};
pub use item::{ExternalKey, ExternalSystemId, MAX_EXTERNAL_KEYS, MAX_ITEM_NAME_CHARS, NomenclatureItem};
pub use kind::{Kind, KindCode, KindRegistry, Trait};
pub use mechanism::MechanismPart;
pub use money::{Currency, CurrencyError, Money};
pub use overlay::{OnHand, Overlay, PriceOverlay, Quote, StockOverlay, VariantCell, VariantMatrix, VariantRow};
pub use part::{ContentHash, MAX_HASH_CHARS, MAX_PART_PATH_CHARS, MIN_HASH_CHARS, PartError, PartPath, PartRef};
pub use plain::{PLAIN_BOARDS, PlainBoard};
pub use price::{Freshness, Price, PriceSource, PriceUnit, PriceView};
pub use property::{
    Asset, Date, MAX_ASSET_PATH_CHARS, MAX_SET_VALUES, Property, PropertyCode, PropertyMode, PropertyRegistry,
    PropertyType, PropertyValue, Rgb,
};
pub use prototype::{
    DOOR_PROTOTYPE_ID, DRAWER_PROTOTYPE_ID, PROTOTYPES_DIR, PrototypeLibrary, PrototypeLibraryError, PrototypeStore,
    built_in_prototypes, drawer_box, hinged_door, mechanism_numeric, validate_built_ins,
};
pub use rule::{
    AxisDomain, AxisKey, AxisType, AxisValue, FieldType, MAX_AXES, MAX_AXIS_POSITIONS, MAX_AXIS_VALUES, MAX_CELLS,
    MAX_FIELDS, MAX_POSITIONS, Pattern, PatternAlign, PatternCount, RuleAxis, RuleCell, RuleFamily, RuleField,
    RuleOwner, RuleRegistry, RuleTable, RuleTableParts, RuleValue,
};
pub use select::{DEFAULT_SLUG, Selection, Slot, SlotId, Step};
pub use set::{MAX_SET_ENTRIES, Set, SetCode, SetEntry, SetRegistry};
pub use set_import::{
    BaseError, BaseRow, HARDWARE_KIND_SLUG, HardwareSetSpec, PICTURE_SLUG, SetBatch, SetDocument, SetError, SetReport,
    read_base,
};
pub use skill_card::{SKILL_CARDS_DIR, SkillCardLibrary, SkillCardLibraryError, SkillCardStore};
pub use slug::{MAX_SLUG_CHARS, Slug};
pub use source::{AssetState, AvailablePackage, CatalogueSource, FolderSource, LoadError, ResolvedAsset, Revision};
pub use starter::{GROUP_SLUG, MATERIAL_SLUG, PRICE_SLUG, Starter, default_catalogue};
pub use unit::{MAX_DECIMALS, Quantity, Unit, UnitCode, UnitRegistry};
pub use view::{
    ARTICLE_SLUG, BandingView, BoardView, COLOR_SLUG, CUT_MULTIPLE_SLUG, CUTTING_LENGTH_SLUG, DEPTH_SLUG,
    DIAMETER_SLUG, EXTENSION_SLUG, GrooveCut, KERF_SLUG, LENGTH_SLUG, ProfileView, SHEET_LENGTH_SLUG, SHEET_WIDTH_SLUG,
    SheetView, StockView, THICKNESS_SLUG, ToolClass, ToolView, WIDTH_SLUG, temporary_banding, temporary_banding_id,
};
pub use wire::{
    CATALOGUE_VERSION, FamilyWire, FolderWire, INDEX_VERSION, IndexRowWire, IndexWire, ItemWire, KindWire,
    MANIFEST_VERSION, ManifestWire, PropertyTypeWire, PropertyWire, REGISTRY_VERSION, RegistryWire, RequiresWire,
    SetEntryWire, SetWire, UnitWire,
};
pub use write::{FolderWriter, PackageDraft, PackageFile, WriteError};
