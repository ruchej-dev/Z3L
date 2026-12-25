//! The starter package: the rows a workspace opens with, written as data.
//!
//! A workspace with no directory cannot make a panel, and a package is what a directory is made of,
//! so the first package is shipped in code the same way its file will be shipped later: the kinds the
//! shop's sections are grouped by, the standard sets their schemas are composed from, the units those
//! numbers are read in, the folder tree a person files them under, and the records a workshop starts
//! from. Nothing here is a constant a consumer reads — the reader asks the [`Catalogue`] it builds,
//! exactly as it will ask a package off disk (ADR 0255).
//!
//! The board is stocked as a 2800 x 2070 mm sheet and priced by the sheet, because the order package
//! writes both and an empty stock block would leave those columns untested (ADR 0120).

use std::collections::BTreeMap;

use model::{ClassCode, ItemId};
use units::{Degrees, Length};

use crate::catalogue::{Catalogue, Registries};
use crate::error::CatalogError;
use crate::folder::{Folder, FolderCode, FolderRegistry};
use crate::item::NomenclatureItem;
use crate::kind::{Kind, KindCode, KindRegistry, Trait};
use crate::money::{Currency, Money};
use crate::part::PartRef;
use crate::price::Price;
use crate::property::{Property, PropertyCode, PropertyRegistry, PropertyType, PropertyValue};
use crate::rule::{
    AxisDomain, AxisKey, AxisType, AxisValue, FieldType, Pattern, PatternCount, RuleAxis, RuleCell, RuleFamily,
    RuleField, RuleOwner, RuleTable, RuleTableParts, RuleValue,
};
use crate::set::{Set, SetCode, SetEntry, SetRegistry};
use crate::slug::Slug;
use crate::unit::{Quantity, Unit, UnitCode, UnitRegistry};
use crate::view::{
    ARTICLE_SLUG, COLOR_SLUG, CUT_MULTIPLE_SLUG, CUTTING_LENGTH_SLUG, DEPTH_SLUG, DIAMETER_SLUG, EXTENSION_SLUG,
    KERF_SLUG, LAYOUT_RULE_SLUG, LENGTH_SLUG, POINT_ANGLE_SLUG, SHEET_LENGTH_SLUG, SHEET_WIDTH_SLUG, THICKNESS_SLUG,
    WIDTH_SLUG,
};

/// The package number the starter package owns.
pub const STARTER_PACKAGE: u32 = 1;

/// The kind code of a chipboard record.
pub const CHIPBOARD_KIND_CODE: u16 = 1;
/// The kind code of an MDF record.
pub const MDF_KIND_CODE: u16 = 2;
/// The kind code of an HDF record.
pub const HDF_KIND_CODE: u16 = 3;
/// The kind code of a glass record.
pub const GLASS_KIND_CODE: u16 = 4;
/// The kind code of an edge banding.
pub const BANDING_KIND_CODE: u16 = 5;
/// The kind code of a profile bought by the metre.
pub const PROFILE_KIND_CODE: u16 = 6;
/// The kind code of a bought component.
pub const COMPONENT_KIND_CODE: u16 = 7;
/// The kind code of a shop-made assembly.
pub const ASSEMBLY_KIND_CODE: u16 = 8;
/// The kind code of a saw blade.
pub const SAW_KIND_CODE: u16 = 9;
/// The kind code of a router bit.
pub const ROUTER_KIND_CODE: u16 = 10;
/// The kind code of a bar: a pipe bought by the metre, sized by a diameter.
pub const BAR_KIND_CODE: u16 = 11;
/// The kind code of a fastener: a screw, a dowel or a connector bought by the piece.
pub const FASTENER_KIND_CODE: u16 = 12;
/// The kind code of a fibreboard record: the thin sheet a back is cut from.
pub const FIBREBOARD_KIND_CODE: u16 = 13;
/// The kind code of a plywood record.
pub const PLYWOOD_KIND_CODE: u16 = 14;
/// The kind code of a drill: the tool a bore is made with.
pub const DRILL_KIND_CODE: u16 = 15;
/// The kind code of a bought system: one record whose articles and prices are a variant matrix.
pub const SYSTEM_KIND_CODE: u16 = 16;
/// The axis slug of a system's nominal length.
pub const NOMINAL_LENGTH_AXIS: &str = "nominal-length";
/// The axis slug of a system's design or variant.
pub const VARIANT_AXIS: &str = "variant";

/// The property naming what a record is made of, in the workshop's words: `chipboard`, `abs`.
pub const MATERIAL_SLUG: &str = "material";
/// The property naming the stock group a record is bought in.
pub const GROUP_SLUG: &str = "group";
/// The property naming the price of one purchase unit.
pub const PRICE_SLUG: &str = "price";

/// The smallest physical side a package may declare, in micrometres.
///
/// Edge banding is bought from 0.4 mm (0.45 mm PVC, 0.5 mm ABS) and the thickness property is shared
/// by every kind, so the range starts below a millimetre.
pub const MIN_SIZE_UM: i64 = 400;
/// The largest thickness or width a package may declare, in millimetres.
///
/// One metre, the document's own ceiling for a board's thickness: the row is shared by every kind
/// that carries it, so it holds the widest value a part may take rather than the common one.
pub const MAX_SIZE_MM: i64 = 1_000;
/// The largest sheet side or bar length a package may declare, in millimetres.
pub const MAX_SHEET_MM: i64 = 6_000;
/// The bluntest point a drill may declare: a flat-ended bit.
pub const MAX_POINT_ANGLE_DEGREES: i64 = 180;
/// The sharpest point a drill may declare, in degrees.
///
/// Below a third of a right angle a point stops being a drill's and becomes a chamfering tool's, so the
/// row's range ends there rather than at zero; the number is the range's, not a workshop's.
pub const MIN_POINT_ANGLE_DEGREES: i64 = 30;

/// One record the builder wrote, before the registries are read.
///
/// A row names its kind, its folder and its unit by row, because the package's registries are built
/// after the rows are collected: a row is data, and the registry that resolves it is the reader's.
#[derive(Clone, Debug)]
struct Row {
    serial: u32,
    kind: String,
    folder: FolderCode,
    unit: UnitCode,
    prefix: &'static str,
    name: String,
    props: BTreeMap<PropertyCode, PropertyValue>,
    /// The axes a bought system uses and the values it offers (`§11.1`, O40).
    axes: BTreeMap<String, Vec<PropertyValue>>,
    /// What the record is, in the class registry: a support, a rail, a board (`ADR 0267`).
    class: Option<ClassCode>,
    group: Option<String>,
    price: Option<Money>,
    /// The part document the record places, when the row is a part rather than a board.
    part: Option<PartRef>,
}

/// A package built row by row, then read as one [`Catalogue`].
#[derive(Clone, Debug, Default)]
pub struct Starter {
    rows: Vec<Row>,
    currency: Option<Currency>,
}

/// A code that is always a property code: a constant table cannot fail, and the smallest code is the
/// one a table of our own rows falls back to.
fn code(value: u16) -> PropertyCode {
    PropertyCode::new(value).unwrap_or(PropertyCode::MIN)
}

fn kind_code(value: u16) -> KindCode {
    KindCode::new(value).unwrap_or(KindCode::MIN)
}

fn folder_code(value: u16) -> FolderCode {
    FolderCode::new(value).unwrap_or(FolderCode::MIN)
}

fn unit_code(value: u16) -> UnitCode {
    UnitCode::new(value).unwrap_or(UnitCode::MIN)
}

fn set_code(value: u16) -> SetCode {
    SetCode::new(value).unwrap_or(SetCode::MIN)
}

/// A class a record of this package is, read from the registry's own text form.
///
/// A typo falls back to unclassified and never to a wrong class, and the tests below name every
/// class the starter carries, so a typo is a failing test rather than a record nobody classed.
fn class(text: &str) -> ClassCode {
    text.parse().unwrap_or(ClassCode::UNCLASSIFIED)
}

/// A length written in whole millimetres, which is the only unit a package of ours types.
fn millimetres(value: i64) -> Length {
    Length::from_micrometres(value.saturating_mul(1_000))
}

/// An angle written in whole degrees as the millidegrees a measured number stores.
///
/// The base of the angle quantity is the millidegree (`docs/domain/nomenclature.md` §5.4), so a row's
/// range and a record's value are typed in degrees by a person and held by this number.
fn millidegrees(value: i64) -> i64 {
    value.saturating_mul(1_000)
}

/// An angle written in whole degrees, the way a package of ours types one.
fn degrees(value: i64) -> Degrees {
    Degrees::from_millidegrees(millidegrees(value))
}

fn slug(text: &str) -> Result<Slug, CatalogError> {
    Slug::new(text)
}

impl Starter {
    /// The registries and no record yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a sheet record of `kind`: the board, sheet or pane a panel's material names.
    ///
    /// The kind is a slug, because a sheet record's kind is the shop's word for what it is —
    /// `chipboard`, `mdf`, `hdf`, `glass` — and a slug no package declares is a refusal when the
    /// package is read, naming the row.
    pub fn board(mut self, kind: &str, serial: u32, name: &str, material: &str, thickness: Length) -> Self {
        let props = BTreeMap::from([
            (code(THICKNESS), PropertyValue::Length(thickness)),
            (code(MATERIAL), PropertyValue::Text(material.to_owned())),
        ]);
        self.rows.push(Row {
            serial,
            kind: kind.to_owned(),
            folder: folder_code(MATERIALS),
            unit: unit_code(UNIT_SHEET),
            prefix: "board",
            name: name.to_owned(),
            props,
            axes: BTreeMap::new(),
            class: None,
            group: None,
            price: None,
            part: None,
        });
        self
    }

    /// Adds an edge band: the record a panel's band names.
    pub fn banding(mut self, serial: u32, name: &str, material: &str, thickness: Length, width: Length) -> Self {
        let props = BTreeMap::from([
            (code(THICKNESS), PropertyValue::Length(thickness)),
            (code(WIDTH), PropertyValue::Length(width)),
            (code(MATERIAL), PropertyValue::Text(material.to_owned())),
        ]);
        self.rows.push(Row {
            serial,
            kind: "edge-banding".to_owned(),
            folder: folder_code(BANDING_FOLDER),
            unit: unit_code(UNIT_METRE),
            prefix: "band",
            name: name.to_owned(),
            props,
            axes: BTreeMap::new(),
            class: None,
            group: None,
            price: None,
            part: None,
        });
        self
    }

    /// Adds a profile: a moulding or a bar the shop buys by the metre and cuts.
    pub fn profile(mut self, serial: u32, name: &str, length: Length, width: Length, thickness: Length) -> Self {
        let props = BTreeMap::from([
            (code(LENGTH), PropertyValue::Length(length)),
            (code(WIDTH), PropertyValue::Length(width)),
            (code(THICKNESS), PropertyValue::Length(thickness)),
        ]);
        self.rows.push(Row {
            serial,
            kind: "profile".to_owned(),
            folder: folder_code(PROFILES),
            unit: unit_code(UNIT_METRE),
            prefix: "profile",
            name: name.to_owned(),
            props,
            axes: BTreeMap::new(),
            class: None,
            group: None,
            price: None,
            part: None,
        });
        self
    }

    /// Adds a support: a leg the shop buys whole, sized by length, width and depth.
    ///
    /// It is classed `50.12`, so a build that names it gets one counted and priced line rather than a
    /// solid nobody counts (`docs/domain/classes.md` §7.5, ADR 0267). The seat of a leg is the
    /// horizontal panel it bolts to, which is the class's host.
    pub fn support(mut self, serial: u32, name: &str, size: (Length, Length, Length)) -> Self {
        let props = BTreeMap::from([
            (code(LENGTH), PropertyValue::Length(size.0)),
            (code(WIDTH), PropertyValue::Length(size.1)),
            (code(DEPTH), PropertyValue::Length(size.2)),
        ]);
        self.rows.push(Row {
            serial,
            kind: "component".to_owned(),
            folder: folder_code(COMPONENTS),
            unit: unit_code(UNIT_PIECE),
            prefix: "support",
            name: name.to_owned(),
            props,
            axes: BTreeMap::new(),
            class: Some(class("50.12")),
            group: None,
            price: None,
            part: None,
        });
        self
    }

    /// Adds a bought fitting: a piece sized by length, width and depth and classed by the registry.
    ///
    /// A runner, a cup hinge and a handle are components the shop buys whole; the class names what
    /// the fitting is and where it mounts (`docs/domain/classes.md` §7.5). The dimensions fill the
    /// card and the phantom box until a part document is linked, and the article is added beside
    /// them because a supplier's model joins its record by that code.
    pub fn component(mut self, serial: u32, name: &str, size: (Length, Length, Length), class_text: &str) -> Self {
        let props = BTreeMap::from([
            (code(LENGTH), PropertyValue::Length(size.0)),
            (code(WIDTH), PropertyValue::Length(size.1)),
            (code(DEPTH), PropertyValue::Length(size.2)),
        ]);
        self.rows.push(Row {
            serial,
            kind: "component".to_owned(),
            folder: folder_code(COMPONENTS),
            unit: unit_code(UNIT_PIECE),
            prefix: "component",
            name: name.to_owned(),
            props,
            axes: BTreeMap::new(),
            class: if class_text.trim().is_empty() { None } else { Some(class(class_text)) },
            group: None,
            price: None,
            part: None,
        });
        self
    }

    /// Adds a bar: a pipe or a rod the shop buys by the metre and cuts to length.
    ///
    /// The cut multiple is the shortest run it is bought in, so a 0.6 m rail costs a whole metre
    /// (`docs/domain/nomenclature.md` §11). A bar is classed `20.06` when it hangs clothes; the kind
    /// and the class are separate answers, which is why the caller names the class it wants.
    pub fn bar(
        mut self,
        serial: u32,
        name: &str,
        length: Length,
        diameter: Length,
        cut_multiple: Length,
        class_text: &str,
    ) -> Self {
        let props = BTreeMap::from([
            (code(LENGTH), PropertyValue::Length(length)),
            (code(DIAMETER), PropertyValue::Length(diameter)),
            (code(CUT_MULTIPLE), PropertyValue::Length(cut_multiple)),
        ]);
        self.rows.push(Row {
            serial,
            kind: "bar".to_owned(),
            folder: folder_code(PROFILES),
            unit: unit_code(UNIT_METRE),
            prefix: "bar",
            name: name.to_owned(),
            props,
            axes: BTreeMap::new(),
            class: Some(class(class_text)),
            group: None,
            price: None,
            part: None,
        });
        self
    }

    /// Adds a bought system: one record whose articles, prices and counts are a variant matrix.
    ///
    /// The record offers the axis values it is sold in and carries no article and no price of its
    /// own (`§11.1`, O40). A build names the record and the axis values it chose; the matrix
    /// answers the cell.
    pub fn system(mut self, serial: u32, name: &str, lengths: &[Length], variants: &[&str]) -> Self {
        let mut axes = BTreeMap::new();
        axes.insert(
            NOMINAL_LENGTH_AXIS.to_owned(),
            lengths.iter().copied().map(PropertyValue::Length).collect::<Vec<_>>(),
        );
        axes.insert(
            VARIANT_AXIS.to_owned(),
            variants.iter().map(|variant| PropertyValue::Text((*variant).to_owned())).collect::<Vec<_>>(),
        );
        self.rows.push(Row {
            serial,
            kind: "system".to_owned(),
            folder: folder_code(COMPONENTS),
            unit: unit_code(UNIT_PIECE),
            prefix: "system",
            name: name.to_owned(),
            props: BTreeMap::new(),
            axes,
            class: Some(class("50.03")),
            group: None,
            price: None,
            part: None,
        });
        self
    }

    /// Adds a saw blade: the tool a kerf is cut with, its kerf being the slot's width.
    ///
    /// A blade enters the panel from an end, so the park offers it for an open slot and never for a
    /// pass along an outline (`docs/domain/technology.md` §4). A tool is filed in the `tools` section
    /// and never beside the profiles it cuts.
    pub fn saw(mut self, serial: u32, name: &str, kerf: Length, cutting_length: Length) -> Self {
        let props = BTreeMap::from([
            (code(KERF), PropertyValue::Length(kerf)),
            (code(CUTTING_LENGTH), PropertyValue::Length(cutting_length)),
        ]);
        self.rows.push(Row {
            serial,
            kind: "saw-blade".to_owned(),
            folder: folder_code(TOOLS),
            unit: unit_code(UNIT_PIECE),
            prefix: "blade",
            name: name.to_owned(),
            props,
            axes: BTreeMap::new(),
            class: None,
            group: None,
            price: None,
            part: None,
        });
        self
    }

    /// Adds a router bit: the tool a bounded slot or an outline pass is cut with.
    pub fn router(mut self, serial: u32, name: &str, diameter: Length, cutting_length: Length) -> Self {
        let props = BTreeMap::from([
            (code(DIAMETER), PropertyValue::Length(diameter)),
            (code(CUTTING_LENGTH), PropertyValue::Length(cutting_length)),
        ]);
        self.rows.push(Row {
            serial,
            kind: "router-bit".to_owned(),
            folder: folder_code(TOOLS),
            unit: unit_code(UNIT_PIECE),
            prefix: "bit",
            name: name.to_owned(),
            props,
            axes: BTreeMap::new(),
            class: None,
            group: None,
            price: None,
            part: None,
        });
        self
    }

    /// Adds a drill: the tool a bore is made with, sized by its diameter and pointed by its angle.
    ///
    /// The angle is typed in degrees and stored in millidegrees, the base of the angle quantity, so a
    /// package of ours writes the number a workshop says (`docs/domain/nomenclature.md` §5.4).
    pub fn drill(
        mut self,
        serial: u32,
        name: &str,
        diameter: Length,
        cutting_length: Length,
        point_angle: Degrees,
    ) -> Self {
        let props = BTreeMap::from([
            (code(DIAMETER), PropertyValue::Length(diameter)),
            (code(CUTTING_LENGTH), PropertyValue::Length(cutting_length)),
            (code(POINT_ANGLE), PropertyValue::Number(point_angle.millidegrees())),
        ]);
        self.rows.push(Row {
            serial,
            kind: "drill".to_owned(),
            folder: folder_code(TOOLS),
            unit: unit_code(UNIT_PIECE),
            prefix: "drill",
            name: name.to_owned(),
            props,
            axes: BTreeMap::new(),
            class: None,
            group: None,
            price: None,
            part: None,
        });
        self
    }

    /// Adds a fastener: a screw, a dowel or a connector, classed `50.13` and laid by `rule`.
    ///
    /// The catalogue holds one record per *size* and never one per joint: the length and the
    /// diameter are the part's, the pattern is the rule table's, and a double connector's longer rod
    /// is another record of the same kind rather than another fastener type (`fasteners.md` §2).
    pub fn fastener(mut self, serial: u32, name: &str, length: Length, diameter: Length, rule: &str) -> Self {
        let props = BTreeMap::from([
            (code(LENGTH), PropertyValue::Length(length)),
            (code(DIAMETER), PropertyValue::Length(diameter)),
            (code(LAYOUT_RULE), PropertyValue::Rule(rule.to_owned())),
        ]);
        self.rows.push(Row {
            serial,
            kind: "fastener".to_owned(),
            folder: folder_code(COMPONENTS),
            unit: unit_code(UNIT_PIECE),
            prefix: "fastener",
            name: name.to_owned(),
            props,
            axes: BTreeMap::new(),
            class: Some(class("50.13")),
            group: None,
            price: None,
            part: None,
        });
        self
    }

    /// Gives the last record added its decor, in the workshop's own word: `oak`, `white`.
    pub fn decor(mut self, color: &str) -> Self {
        if let Some(row) = self.rows.last_mut() {
            row.props.insert(code(COLOR), PropertyValue::Text(color.to_owned()));
        }
        self
    }

    /// Gives the last record added the maker's article code.
    ///
    /// The article is a property of the record and never a field of its own: a supplier's model
    /// joins its record by this code and a workshop searches it beside the name (`§3`, O42).
    pub fn article(mut self, article: &str) -> Self {
        if let Some(row) = self.rows.last_mut() {
            row.props.insert(code(ARTICLE), PropertyValue::Text(article.to_owned()));
        }
        self
    }

    /// Gives the last record added the extension travel a runner pulls a drawer out.
    pub fn extension(mut self, extension: Length) -> Self {
        if let Some(row) = self.rows.last_mut() {
            row.props.insert(code(EXTENSION), PropertyValue::Length(extension));
        }
        self
    }

    /// Gives the last record added the part document it places.
    ///
    /// A board is a board and a part is a file: a fastener, a hinge or a runner whose record names a
    /// part document is a shape the scene draws and the bores its own line drills.
    pub fn part(mut self, part: PartRef) -> Self {
        if let Some(row) = self.rows.last_mut() {
            row.part = Some(part);
        }
        self
    }

    /// Gives the last record added the sheet it is bought in.
    pub fn in_sheet(mut self, sheet: (Length, Length)) -> Self {
        if let Some(row) = self.rows.last_mut() {
            row.props.insert(code(SHEET_LENGTH), PropertyValue::Length(sheet.0));
            row.props.insert(code(SHEET_WIDTH), PropertyValue::Length(sheet.1));
        }
        self
    }

    /// Puts the last record added into a stock group at a whole purchase-unit price.
    pub fn stocked(mut self, group: &str, price: Money) -> Self {
        if let Some(row) = self.rows.last_mut() {
            row.group = Some(group.to_owned());
            row.price = Some(price);
        }
        self
    }

    /// The currency the package's prices are written in.
    pub fn currency(mut self, currency: Option<Currency>) -> Self {
        self.currency = currency;
        self
    }

    /// Reads the rows as one directory, refusing a duplicate id, an unknown kind or an out-of-range
    /// value.
    pub fn catalogue(self) -> Result<Catalogue, CatalogError> {
        let properties = properties()?;
        let sets = sets()?;
        let units = units()?;
        let folders = folders()?;
        let kinds = kinds()?;
        let mut items = Vec::with_capacity(self.rows.len());
        for row in &self.rows {
            let kind = kinds.by_slug(&row.kind).ok_or(CatalogError::UnknownKindSlug { slug: row.kind.clone() })?;
            let mut props = row.props.clone();
            if let Some(group) = &row.group {
                props.insert(code(GROUP), PropertyValue::Text(group.clone()));
            }
            let id =
                ItemId::new(STARTER_PACKAGE, row.serial).ok_or(CatalogError::Empty { row: "a record's serial" })?;
            if let Some(price) = row.price {
                // A price is written in the currency its package names: an amount without one cannot
                // be built at all (`§11`, ADR 0120), so the package refuses instead of guessing.
                let currency = self.currency.clone().ok_or(CatalogError::PriceWithoutCurrency { item: id })?;
                props.insert(code(PRICE), PropertyValue::Money(Price::typed(price, currency)));
            }
            let item = NomenclatureItem::new(
                id,
                kind.code(),
                row.name.clone(),
                slug(&format!("{}-{}", row.prefix, row.serial))?,
                props,
            )?
            .filed_in(row.folder)
            .measured_in(row.unit);
            let item = match row.class {
                Some(class) => item.classed_as(class),
                None => item,
            };
            let item = match &row.part {
                Some(part) => item.with_part(part.clone()),
                None => item,
            };
            let mut item = item;
            for (axis, values) in &row.axes {
                item = item.with_axis(axis.clone(), values.clone());
            }
            items.push(item);
        }
        let axes = axes()?;
        Catalogue::new(items, Registries { kinds, properties, sets, units, folders, axes, ..Registries::default() })
    }
}

/// The property codes of the starter package, in the order its rows declare them.
const THICKNESS: u16 = 1;
const WIDTH: u16 = 2;
const COLOR: u16 = 3;
const SHEET_LENGTH: u16 = 4;
const SHEET_WIDTH: u16 = 5;
const MATERIAL: u16 = 6;
const GROUP: u16 = 7;
const PRICE: u16 = 8;
const LENGTH: u16 = 9;
const KERF: u16 = 10;
const DIAMETER: u16 = 11;
const CUTTING_LENGTH: u16 = 12;
const DEPTH: u16 = 13;
const CUT_MULTIPLE: u16 = 14;
const LAYOUT_RULE: u16 = 15;
const POINT_ANGLE: u16 = 16;
const ARTICLE: u16 = 17;
const EXTENSION: u16 = 18;

/// The set codes of the starter package.
const SET_SHEET: u16 = 1;
const SET_SHEET_MATERIAL: u16 = 2;
const SET_BANDING: u16 = 3;
const SET_LINEAR: u16 = 4;
const SET_PRICE: u16 = 5;
const SET_PURCHASE: u16 = 6;
const SET_BLADE: u16 = 7;
const SET_BIT: u16 = 8;
const SET_SOLID: u16 = 9;
const SET_BAR: u16 = 10;
const SET_FASTENER: u16 = 11;
const SET_DRILL: u16 = 12;
const SET_SHEET_PRESET: u16 = 13;

/// The unit codes of the starter package.
const UNIT_MILLIMETRE: u16 = 1;
const UNIT_METRE: u16 = 2;
const UNIT_SHEET: u16 = 3;
const UNIT_PIECE: u16 = 4;
const UNIT_SET: u16 = 5;
const UNIT_DEGREE: u16 = 6;

/// The folder codes of the starter package: the sections the owner listed.
const MATERIALS: u16 = 1;
const PROFILES: u16 = 2;
const BANDING_FOLDER: u16 = 3;
const COMPONENTS: u16 = 4;
const ASSEMBLIES: u16 = 5;
const TOOLS: u16 = 6;

fn millimetre_range(max_mm: i64) -> PropertyType {
    PropertyType::Length { min: Length::from_micrometres(MIN_SIZE_UM), max: millimetres(max_mm) }
}

/// The property rows every kind above draws its schema from.
fn properties() -> Result<PropertyRegistry, CatalogError> {
    PropertyRegistry::new([
        Property::new(code(THICKNESS), slug(THICKNESS_SLUG)?, "Thickness", millimetre_range(MAX_SIZE_MM))?,
        Property::new(code(WIDTH), slug(WIDTH_SLUG)?, "Width", millimetre_range(MAX_SIZE_MM))?,
        Property::new(code(LENGTH), slug(LENGTH_SLUG)?, "Length", millimetre_range(MAX_SHEET_MM))?,
        Property::new(code(COLOR), slug(COLOR_SLUG)?, "Decor", PropertyType::Text { max_chars: 48 })?,
        Property::new(code(SHEET_LENGTH), slug(SHEET_LENGTH_SLUG)?, "Sheet length", millimetre_range(MAX_SHEET_MM))?,
        Property::new(code(SHEET_WIDTH), slug(SHEET_WIDTH_SLUG)?, "Sheet width", millimetre_range(MAX_SHEET_MM))?,
        Property::new(code(MATERIAL), slug(MATERIAL_SLUG)?, "Made of", PropertyType::Text { max_chars: 48 })?,
        Property::new(code(GROUP), slug(GROUP_SLUG)?, "Stock group", PropertyType::Text { max_chars: 64 })?,
        Property::new(code(PRICE), slug(PRICE_SLUG)?, "Price", PropertyType::Money)?,
        Property::new(code(KERF), slug(KERF_SLUG)?, "Kerf", millimetre_range(MAX_SIZE_MM))?,
        Property::new(code(DIAMETER), slug(DIAMETER_SLUG)?, "Diameter", millimetre_range(MAX_SIZE_MM))?,
        Property::new(
            code(CUTTING_LENGTH),
            slug(CUTTING_LENGTH_SLUG)?,
            "Cutting length",
            millimetre_range(MAX_SIZE_MM),
        )?,
        Property::new(code(DEPTH), slug(DEPTH_SLUG)?, "Depth", millimetre_range(MAX_SIZE_MM))?,
        Property::new(code(CUT_MULTIPLE), slug(CUT_MULTIPLE_SLUG)?, "Cut multiple", millimetre_range(MAX_SHEET_MM))?,
        Property::new(
            code(LAYOUT_RULE),
            slug(LAYOUT_RULE_SLUG)?,
            "Layout rule",
            PropertyType::Rule { family: RuleFamily::Fastener },
        )?,
        // A drill's point angle: the one measured number the starter ships, read in degrees and stored
        // in millidegrees, which is why the package also carries a `degree` unit row (§5.4).
        Property::new(
            code(POINT_ANGLE),
            slug(POINT_ANGLE_SLUG)?,
            "Point angle",
            PropertyType::Number {
                unit: slug("degree")?,
                min: millidegrees(MIN_POINT_ANGLE_DEGREES),
                max: millidegrees(MAX_POINT_ANGLE_DEGREES),
            },
        )?,
        // The maker's own article code, a text a supplier joins its model to and a search reads
        // beside the name (`§3`, `§5.3`, O42).
        Property::new(code(ARTICLE), slug(ARTICLE_SLUG)?, "Article", PropertyType::Text { max_chars: 128 })?,
        // A runner's extension travel is a length the build asks the record for; the drawer's clear
        // pull-out is measured from it and never written as a number in code (Q3, O52).
        Property::new(code(EXTENSION), slug(EXTENSION_SLUG)?, "Extension", millimetre_range(MAX_SIZE_MM))?,
    ])
}

/// The standard sets, so a kind's schema is composed instead of repeated (ADR 0255).
///
/// A default is a workshop's number a new record starts at, and the ones below are the shop's own:
/// a 2800 x 2070 mm sheet, an 18 mm board, a 2 x 22 mm band, a 2780 mm bar. A workshop overrides them
/// in its own package rather than in our code.
fn sets() -> Result<SetRegistry, CatalogError> {
    SetRegistry::new([
        Set::new(
            set_code(SET_SHEET),
            slug("sheet")?,
            "Sheet",
            [
                SetEntry::new(code(SHEET_LENGTH), false).defaulting(PropertyValue::Length(millimetres(2_800))),
                SetEntry::new(code(SHEET_WIDTH), false).defaulting(PropertyValue::Length(millimetres(2_070))),
            ],
        )?,
        Set::new(
            set_code(SET_SHEET_MATERIAL),
            slug("sheet-material")?,
            "Sheet material",
            [
                SetEntry::new(code(THICKNESS), true),
                SetEntry::new(code(MATERIAL), false),
                SetEntry::new(code(COLOR), false),
            ],
        )?,
        Set::new(
            set_code(SET_BANDING),
            slug("banding")?,
            "Banding",
            [
                SetEntry::new(code(THICKNESS), true).defaulting(PropertyValue::Length(millimetres(2))),
                SetEntry::new(code(WIDTH), true).defaulting(PropertyValue::Length(millimetres(22))),
                SetEntry::new(code(MATERIAL), false),
                SetEntry::new(code(COLOR), false),
            ],
        )?,
        Set::new(
            set_code(SET_LINEAR),
            slug("linear")?,
            "Linear",
            [
                SetEntry::new(code(LENGTH), true).defaulting(PropertyValue::Length(millimetres(2_780))),
                SetEntry::new(code(WIDTH), true),
                SetEntry::new(code(THICKNESS), false),
                SetEntry::new(code(MATERIAL), false),
                SetEntry::new(code(COLOR), false),
            ],
        )?,
        Set::new(
            set_code(SET_BAR),
            slug("bar")?,
            "Bar",
            [
                SetEntry::new(code(LENGTH), true).defaulting(PropertyValue::Length(millimetres(2_000))),
                SetEntry::new(code(DIAMETER), true),
                SetEntry::new(code(CUT_MULTIPLE), false),
                SetEntry::new(code(MATERIAL), false),
                SetEntry::new(code(COLOR), false),
            ],
        )?,
        // A fastener names the rule its line is laid by, and nothing of the rule's own numbers: the
        // diameter and the length are the part's, the pattern is the workshop's (`fasteners.md` §2).
        Set::new(
            set_code(SET_FASTENER),
            slug("fastener")?,
            "Fastener",
            [
                SetEntry::new(code(LENGTH), true),
                SetEntry::new(code(DIAMETER), false),
                SetEntry::new(code(LAYOUT_RULE), true),
                SetEntry::new(code(MATERIAL), false),
                SetEntry::new(code(COLOR), false),
            ],
        )?,
        Set::new(
            set_code(SET_SOLID),
            slug("solid")?,
            "Solid",
            [
                SetEntry::new(code(LENGTH), true),
                SetEntry::new(code(WIDTH), true),
                SetEntry::new(code(DEPTH), true),
                SetEntry::new(code(MATERIAL), false),
                SetEntry::new(code(COLOR), false),
                SetEntry::new(code(ARTICLE), false),
                SetEntry::new(code(EXTENSION), false),
            ],
        )?,
        Set::new(set_code(SET_PRICE), slug("price")?, "Price", [SetEntry::new(code(PRICE), false)])?,
        Set::new(set_code(SET_PURCHASE), slug("purchase")?, "Purchase", [SetEntry::new(code(GROUP), false)])?,
        Set::new(
            set_code(SET_BLADE),
            slug("blade")?,
            "Blade",
            [SetEntry::new(code(KERF), true), SetEntry::new(code(CUTTING_LENGTH), false)],
        )?,
        Set::new(
            set_code(SET_BIT),
            slug("bit")?,
            "Bit",
            [SetEntry::new(code(DIAMETER), true), SetEntry::new(code(CUTTING_LENGTH), false)],
        )?,
        // A drill states the bore it makes and the cone it ends in: its diameter, the reach of its
        // flutes, and the point angle a blind bore is coned with (`docs/domain/technology.md` §4).
        Set::new(
            set_code(SET_DRILL),
            slug("drill")?,
            "Drill",
            [
                SetEntry::new(code(DIAMETER), true),
                SetEntry::new(code(CUTTING_LENGTH), false),
                SetEntry::new(code(POINT_ANGLE), true),
            ],
        )?,
        // An example template a maker applies in the card: no kind cites it, so it changes no
        // schema and only fills the defaults of a sheet record (O53).
        Set::new(
            set_code(SET_SHEET_PRESET),
            slug("sheet-preset")?,
            "Sheet preset",
            [
                SetEntry::new(code(THICKNESS), false).defaulting(PropertyValue::Length(millimetres(18))),
                SetEntry::new(code(SHEET_LENGTH), false).defaulting(PropertyValue::Length(millimetres(2_800))),
                SetEntry::new(code(SHEET_WIDTH), false).defaulting(PropertyValue::Length(millimetres(2_070))),
            ],
        )?,
    ])
}

/// The units the package's records are read in.
///
/// A unit scales what a person reads and never what is stored (`AGENTS.md` §4.3), so `mm` and `m` are
/// two readings of one length and a sheet, a piece and a set are three ways of counting.
fn units() -> Result<UnitRegistry, CatalogError> {
    UnitRegistry::new([
        Unit::new(unit_code(UNIT_MILLIMETRE), slug("mm")?, "Millimetre", Quantity::Length, 1_000, 1)?,
        Unit::new(unit_code(UNIT_METRE), slug("m")?, "Metre", Quantity::Length, 1_000_000, 2)?,
        Unit::new(unit_code(UNIT_SHEET), slug("sheet")?, "Sheet", Quantity::Count, 1, 0)?,
        Unit::new(unit_code(UNIT_PIECE), slug("piece")?, "Piece", Quantity::Count, 1, 0)?,
        Unit::new(unit_code(UNIT_SET), slug("set")?, "Set", Quantity::Count, 1, 0)?,
        // A drill's point angle: a person types 118 and the file holds 118 000 millidegrees.
        Unit::new(unit_code(UNIT_DEGREE), slug("degree")?, "Degree", Quantity::Angle, 1_000, 0)?,
    ])
}

/// The sections a workshop files its records under: what it buys by the sheet, by the metre, the
/// profiles it cuts, the tools it mounts on a machine, and what it makes (`nomenclature.md` §4.2).
fn folders() -> Result<FolderRegistry, CatalogError> {
    FolderRegistry::new([
        Folder::new(folder_code(MATERIALS), slug("materials")?, "Materials")?,
        Folder::new(folder_code(PROFILES), slug("profiles")?, "Profiles")?,
        Folder::new(folder_code(BANDING_FOLDER), slug("banding")?, "Banding")?,
        Folder::new(folder_code(COMPONENTS), slug("components")?, "Components")?,
        Folder::new(folder_code(ASSEMBLIES), slug("assemblies")?, "Assemblies")?,
        // The tools are a section of their own: a drill, a bit and a blade are filed nowhere else, and
        // a factory's own directory lists them the same way.
        Folder::new(folder_code(TOOLS), slug("tools")?, "Tools")?,
    ])
}

/// The axes a bought system is offered in: a nominal length and a design.
fn axes() -> Result<crate::axes::AxisRegistry, CatalogError> {
    use crate::axes::{Axis, AxisCode, AxisRegistry};
    AxisRegistry::new([
        Axis::new(
            AxisCode::new(1).ok_or(CatalogError::Empty { row: "an axis code" })?,
            slug(NOMINAL_LENGTH_AXIS)?,
            "Nominal length",
            vec![
                PropertyValue::Length(millimetres(270)),
                PropertyValue::Length(millimetres(360)),
                PropertyValue::Length(millimetres(450)),
                PropertyValue::Length(millimetres(500)),
            ],
        )?,
        Axis::new(
            AxisCode::new(2).ok_or(CatalogError::Empty { row: "an axis code" })?,
            slug(VARIANT_AXIS)?,
            "Design",
            vec![
                PropertyValue::Text("antaro".to_owned()),
                PropertyValue::Text("orion".to_owned()),
                PropertyValue::Text("terra".to_owned()),
            ],
        )?,
    ])
}

/// A bought system: one record whose articles and prices live in a variant matrix (`§11.1`, O40).
fn system_kind() -> Result<Kind, CatalogError> {
    let row = Kind::new(
        kind_code(SYSTEM_KIND_CODE),
        slug("system")?,
        "System",
        [],
        [],
        [Trait::Piece, Trait::Bought, Trait::PricePiece],
    )?;
    Ok(row.with_sets([slug("price")?]).with_axes([slug(NOMINAL_LENGTH_AXIS)?, slug(VARIANT_AXIS)?]))
}

/// The kinds, each of which cites the sets its schema is composed from and declares no row of its own.
fn kinds() -> Result<KindRegistry, CatalogError> {
    KindRegistry::new([
        sheet_kind(CHIPBOARD_KIND_CODE, "chipboard", "Chipboard")?,
        sheet_kind(MDF_KIND_CODE, "mdf", "MDF")?,
        sheet_kind(HDF_KIND_CODE, "hdf", "HDF")?,
        sheet_kind(FIBREBOARD_KIND_CODE, "fibreboard", "Fibreboard")?,
        sheet_kind(PLYWOOD_KIND_CODE, "plywood", "Plywood")?,
        sheet_kind(GLASS_KIND_CODE, "glass", "Glass")?,
        banding_kind()?,
        profile_kind()?,
        component_kind()?,
        assembly_kind()?,
        saw_kind()?,
        router_kind()?,
        drill_kind()?,
        bar_kind()?,
        fastener_kind()?,
        system_kind()?,
    ])
}

/// A sheet material: a board, a sheet or a pane, bought by the sheet and nested into one.
///
/// The four kinds below are four rows and not four levels: `chipboard`, `mdf`, `hdf` and `glass` carry
/// the same schema because they cite the same sets, and a workshop adds a fifth kind by writing a row
/// (ADR 0255).
fn sheet_kind(code: u16, name: &str, label: &str) -> Result<Kind, CatalogError> {
    let row = Kind::new(
        kind_code(code),
        slug(name)?,
        label,
        [],
        [],
        [Trait::Sheet, Trait::Nestable, Trait::Bought, Trait::PriceSheet],
    )?;
    Ok(row.with_sets([slug("sheet-material")?, slug("sheet")?, slug("price")?, slug("purchase")?]))
}

fn banding_kind() -> Result<Kind, CatalogError> {
    let row = Kind::new(
        kind_code(BANDING_KIND_CODE),
        slug("edge-banding")?,
        "Edge banding",
        [],
        [],
        [Trait::Banded, Trait::Bought, Trait::PriceMetre],
    )?;
    Ok(row.with_sets([slug("banding")?, slug("price")?, slug("purchase")?]))
}

fn profile_kind() -> Result<Kind, CatalogError> {
    let row = Kind::new(
        kind_code(PROFILE_KIND_CODE),
        slug("profile")?,
        "Profile",
        [],
        [],
        [Trait::Linear, Trait::Bought, Trait::PriceMetre],
    )?;
    Ok(row.with_sets([slug("linear")?, slug("price")?, slug("purchase")?]))
}

fn component_kind() -> Result<Kind, CatalogError> {
    let row = Kind::new(
        kind_code(COMPONENT_KIND_CODE),
        slug("component")?,
        "Component",
        [],
        [],
        [Trait::Piece, Trait::Bought, Trait::PricePiece],
    )?;
    Ok(row.with_sets([slug("solid")?, slug("price")?, slug("purchase")?]))
}

/// A bar: a pipe or a rod the shop buys by the metre, its section a diameter and never a width.
fn bar_kind() -> Result<Kind, CatalogError> {
    let row = Kind::new(
        kind_code(BAR_KIND_CODE),
        slug("bar")?,
        "Bar",
        [],
        [],
        [Trait::Linear, Trait::Bought, Trait::PriceMetre],
    )?;
    Ok(row.with_sets([slug("bar")?, slug("price")?, slug("purchase")?]))
}

fn assembly_kind() -> Result<Kind, CatalogError> {
    let row = Kind::new(
        kind_code(ASSEMBLY_KIND_CODE),
        slug("assembly")?,
        "Assembly",
        [],
        [],
        [Trait::Piece, Trait::Shop, Trait::PricePiece],
    )?;
    Ok(row.with_sets([slug("price")?, slug("purchase")?]))
}

/// A saw blade: a tool whose kerf is the width of the slot it cuts.
///
/// The class is a trait and the kerf is its own property, so a blade is never asked the diameter a
/// bit cuts with and a reader can tell the two apart by what the kind is (`docs/domain/technology.md`
/// §4).
fn saw_kind() -> Result<Kind, CatalogError> {
    let row = Kind::new(
        kind_code(SAW_KIND_CODE),
        slug("saw-blade")?,
        "Saw blade",
        [],
        [],
        [Trait::Saw, Trait::Piece, Trait::Bought, Trait::PricePiece],
    )?;
    Ok(row.with_sets([slug("blade")?, slug("price")?, slug("purchase")?]))
}

/// A router bit: a tool that plunges into a face, its diameter the narrowest slot it cuts.
fn router_kind() -> Result<Kind, CatalogError> {
    let row = Kind::new(
        kind_code(ROUTER_KIND_CODE),
        slug("router-bit")?,
        "Router bit",
        [],
        [],
        [Trait::Router, Trait::Piece, Trait::Bought, Trait::PricePiece],
    )?;
    Ok(row.with_sets([slug("bit")?, slug("price")?, slug("purchase")?]))
}

/// A drill: a tool that bores along its own axis, its point angle the cone at the end of a blind bore.
///
/// The class is a trait like the blade's and the bit's, so a drill is never asked the width of a slot
/// and a blind bore's cone is made from a number a workshop chose (`docs/domain/technology.md` §4).
fn drill_kind() -> Result<Kind, CatalogError> {
    let row = Kind::new(
        kind_code(DRILL_KIND_CODE),
        slug("drill")?,
        "Drill",
        [],
        [],
        [Trait::Drill, Trait::Piece, Trait::Bought, Trait::PricePiece],
    )?;
    Ok(row.with_sets([slug("drill")?, slug("price")?, slug("purchase")?]))
}

/// A fastener: a screw, a dowel or a connector the shop buys by the piece.
///
/// The kind's schema asks for the layout rule's *name* and never its numbers, so one record serves a
/// workshop whose pitch differs from the starter's (`docs/domain/fasteners.md` §2, ADR 0260).
fn fastener_kind() -> Result<Kind, CatalogError> {
    let row = Kind::new(
        kind_code(FASTENER_KIND_CODE),
        slug("fastener")?,
        "Fastener",
        [],
        [],
        [Trait::Piece, Trait::Bought, Trait::PricePiece],
    )?;
    Ok(row.with_sets([slug("fastener")?, slug("price")?, slug("purchase")?]))
}

/// The directory a workspace opens with: an oak and a white carcass board, the thin sheets a back is
/// cut from, the two edges, the cornice a top is finished with and the fittings a wardrobe hangs on.
///
/// The 4 mm HDF row is not a convenience: an applied or a grooved back is a thin sheet and an inset
/// one is a carcass board, so without the row the planes of two back types would have no material to
/// read and would fall back to a number written in code (`docs/domain/prototypes.md` §16.4). The
/// 3 mm HDF row is the sheet a maker also buys for a 3 mm back, and the three fitting records give
/// a build a cup hinge, a drawer runner and a handle to pick with their classes, articles and piece
/// prices before a supplier's package arrives (O52).
pub fn default_catalogue() -> Result<Catalogue, CatalogError> {
    let sheet = (millimetres(2_800), millimetres(2_070));
    Starter::new()
        .board("chipboard", 1, "Oak veneered chipboard", "chipboard", millimetres(18))
        .decor("oak")
        .in_sheet(sheet)
        .stocked("chipboard-18-oak", Money::from_minor(320_000))
        .board("chipboard", 2, "White melamine chipboard", "chipboard", millimetres(18))
        .decor("white")
        .in_sheet(sheet)
        .stocked("chipboard-18-white", Money::from_minor(240_000))
        .board("hdf", 3, "HDF back sheet", "hdf", millimetres(4))
        .decor("raw")
        .in_sheet(sheet)
        .stocked("hdf-4", Money::from_minor(95_000))
        .board("hdf", 4, "HDF back sheet 3 mm", "hdf", millimetres(3))
        .decor("raw")
        .in_sheet(sheet)
        .stocked("hdf-3", Money::from_minor(75_000))
        .banding(101, "Oak ABS edge", "abs", millimetres(2), millimetres(22))
        .decor("oak")
        .stocked("edge-oak", Money::from_minor(1_200))
        .banding(102, "White ABS edge", "abs", millimetres(2), millimetres(22))
        .decor("white")
        .stocked("edge-white", Money::from_minor(900))
        .profile(103, "Oak cornice", millimetres(2_780), millimetres(40), millimetres(20))
        .decor("oak")
        .stocked("cornice-oak", Money::from_minor(45_000))
        // A leg a workshop buys whole: three numbers, no diameter, and the class that counts it.
        .support(301, "Adjustable leg 60 x 60 x 50", (millimetres(60), millimetres(60), millimetres(50)))
        .stocked("leg-60", Money::from_minor(18_000))
        // The three fittings a wardrobe's drawers and doors hang on: classed by the class registry,
        // joined by their article and priced by the piece so the order package writes a line each.
        .component(304, "Cup hinge 35 overlay", (millimetres(35), millimetres(35), millimetres(13)), "50.02.01")
        .article("H-35")
        .stocked("hinge-35", Money::from_minor(45_000))
        .component(305, "Ball-bearing runner 450", (millimetres(450), millimetres(45), millimetres(12)), "50.03.02")
        .article("R-450")
        .extension(millimetres(450))
        .stocked("runner-450", Money::from_minor(120_000))
        .component(306, "Handle 128", (millimetres(128), millimetres(12), millimetres(10)), "50.04")
        .article("HD-128")
        .stocked("handle-128", Money::from_minor(25_000))
        // The rail's pipe, bought by the metre and never in the 0.6 m a build asks for.
        .bar(104, "Chrome hanging pipe 25", millimetres(2_000), millimetres(25), millimetres(1_000), "20.06")
        .stocked("pipe-25", Money::from_minor(32_000))
        // The shop's dowel, laid by the System 32 rule the same package carries: one record per size,
        // and the pattern is the table's, so a workshop's own pitch needs no new record. A dowel has
        // no head, so its `length` *is* the reach the length refusal compares with the stack — an
        // article that counts its head inside the nominal declares the reach it buys
        // (`docs/domain/fasteners.md` §4).
        .fastener(302, "Dowel 8 x 30", millimetres(30), millimetres(8), "side-panel-pattern")
        .stocked("dowel-8x30", Money::from_minor(450))
        .saw(201, "4 mm kerf blade", millimetres(4), millimetres(30))
        .router(202, "6 mm straight bit", millimetres(6), millimetres(18))
        .router(203, "3 mm straight bit", millimetres(3), millimetres(12))
        // A factory drills its own way with the bits it owns: the three finished sizes and the Ø7 a
        // through bore is marked with, all at the common 118° point a shop grinds to.
        .drill(204, "Ø3 twist drill", millimetres(3), millimetres(33), degrees(118))
        .drill(205, "Ø5 twist drill", millimetres(5), millimetres(52), degrees(118))
        .drill(206, "Ø7 through drill", millimetres(7), millimetres(70), degrees(118))
        .drill(207, "Ø8 twist drill", millimetres(8), millimetres(75), degrees(118))
        .currency(Currency::new("RUB", 100).ok())
        .catalogue()
        .and_then(|directory| directory.with_rules(default_rules()?))
        .map(Catalogue::with_plain_boards)
}

/// The fastener pattern the starter package ships: the shop's System 32 row on a side panel.
///
/// A thickness picks the screw length and the pattern the panel is drilled to: a 32 mm pitch, 37 mm
/// from the near edge, one row per shelf. It is the package's own data, so a workshop overrides the
/// numbers in its own package instead of in our code (`docs/domain/technology.md` §5, ADR 0150).
fn default_rules() -> Result<Vec<RuleTable>, CatalogError> {
    let thickness = |value: i64| millimetres(value).micrometres();
    let axis = RuleAxis::of(
        slug("thickness")?,
        AxisType::Length,
        AxisDomain::Steps { min: thickness(16), max: thickness(22), step: thickness(2) },
    );
    let fields = [
        RuleField::new(slug("length")?, FieldType::Length, true),
        RuleField::new(slug("pattern")?, FieldType::Positions, true),
        // The least wall a bore may leave: four millimetres each side, so a Ø8 dowel in an 18 mm side
        // is a fit and in a 12 mm board is not. The number is the workshop's, not ours (ADR 0260, O35).
        RuleField::new(slug("min-wall")?, FieldType::Length, true),
        // How deep the fastener bites into the panel behind the host: the depth the length refusal
        // adds to the host's own thickness (owner's answer, 2026-12-05; `fasteners.md` §4).
        RuleField::new(slug("engagement")?, FieldType::Length, true),
    ];
    let pattern = Pattern::new(millimetres(32), millimetres(37), millimetres(32), PatternCount::Fit);
    let mut cells = Vec::new();
    for value in [16, 18, 20, 22] {
        cells.push(RuleCell::new(
            [AxisKey::point(AxisValue::Length(millimetres(value)))],
            [
                (slug("length")?, RuleValue::Length(millimetres(value.saturating_add(2)))),
                (slug("pattern")?, RuleValue::Positions(pattern.clone())),
                (slug("min-wall")?, RuleValue::Length(millimetres(4))),
                (slug("engagement")?, RuleValue::Length(millimetres(12))),
            ],
        ));
    }
    Ok(vec![RuleTable::new(RuleTableParts {
        id: slug("system-32-side")?,
        label: "System 32 row on a side panel".to_owned(),
        family: RuleFamily::Fastener,
        rule: slug("side-panel-pattern")?,
        owner: RuleOwner::Standard,
        axes: vec![axis],
        fields: fields.to_vec(),
        cells,
    })?])
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::price::{PriceSource, PriceUnit};

    #[test]
    fn the_starter_classes_a_support_and_a_pipe_and_sizes_them_as_a_build_reads_them() {
        let directory = default_catalogue().expect("the starter package");
        let support = directory.item(ItemId::new(STARTER_PACKAGE, 301).expect("an item id")).expect("the leg");
        assert_eq!(support.class(), Some(class("50.12")), "a leg is a support, and the class is the record's");
        assert_eq!(directory.length(support, DEPTH_SLUG), Some(millimetres(50)), "the leg's depth is the third number");
        assert_eq!(directory.length(support, LENGTH_SLUG), Some(millimetres(60)));
        assert_eq!(directory.length(support, WIDTH_SLUG), Some(millimetres(60)));
        assert!(directory.length(support, DIAMETER_SLUG).is_none(), "a leg is not a cylinder with a diameter");
        let pipe = directory.item(ItemId::new(STARTER_PACKAGE, 104).expect("an item id")).expect("the pipe");
        assert_eq!(pipe.class(), Some(class("20.06")), "a pipe that hangs clothes is the hanging rail's class");
        assert_eq!(directory.length(pipe, DIAMETER_SLUG), Some(millimetres(25)));
        assert_eq!(
            directory.length(pipe, CUT_MULTIPLE_SLUG),
            Some(millimetres(1_000)),
            "the workshop buys the pipe in whole metres"
        );
    }

    #[test]
    fn a_fastener_naming_a_rule_no_package_declares_is_refused_with_both_named() {
        // O45: a layout rule is a reference and not a free name, and the rule chain has to answer it
        // for the record; the refusal names the record and the rule.
        let directory = Starter::new()
            .fastener(302, "Dowel 8 x 30", millimetres(30), millimetres(8), "ghost-rule")
            .catalogue()
            .expect("the rows are a directory");
        let refusal = directory.with_rules(Vec::new()).expect_err("no table declares ghost-rule");
        let sentence = refusal.to_string();
        assert!(sentence.contains("1-302"), "the record is named: {sentence}");
        assert!(sentence.contains("ghost-rule"), "the rule is named: {sentence}");
    }

    #[test]
    fn the_default_directory_carries_the_shop_s_fastener_pattern() {
        let directory = default_catalogue().expect("the starter package");
        let table = directory.rule("system-32-side").expect("the starter's own table");
        let mut inputs = BTreeMap::new();
        inputs.insert(slug("thickness").expect("a slug"), AxisValue::Length(millimetres(18)));
        let cell = table.apply(&inputs).expect("the 18 mm row");
        let field = slug("pattern").expect("a slug");
        let expected = Pattern::new(millimetres(32), millimetres(37), millimetres(32), PatternCount::Fit);
        assert_eq!(cell.value(&field), Some(&RuleValue::Positions(expected.clone())), "the cell answers the pattern");
        let positions: Vec<i64> =
            expected.positions(millimetres(720)).into_iter().map(|position| position.micrometres() / 1_000).collect();
        assert_eq!(positions.len(), 21, "37 + 20 x 32 mm on a 720 mm side");
        assert_eq!(positions.first(), Some(&37));
        assert_eq!(positions.last(), Some(&677));
        assert_eq!(
            directory
                .rule_for(&table.rule().clone(), RuleFamily::Fastener, ItemId::new(1, 1).expect("an id"), None)
                .map(RuleTable::id),
            Some(table.id()),
            "the standard answers when the item has no table of its own"
        );
    }

    #[test]
    fn the_starter_ships_one_fastener_and_the_rule_its_line_is_laid_by() {
        let directory = default_catalogue().expect("the starter package");
        let id = ItemId::new(STARTER_PACKAGE, 302).expect("an item id");
        let confirmat = directory.item(id).expect("the confirmat");
        assert_eq!(confirmat.class(), Some(class("50.13")), "a confirmat is a fastener, and the class is the record's");
        assert_eq!(directory.length(confirmat, LENGTH_SLUG), Some(millimetres(30)), "a dowel's length is its reach");
        assert_eq!(directory.length(confirmat, DIAMETER_SLUG), Some(millimetres(8)));
        // The record names the rule and never its numbers (O35, `docs/domain/fasteners.md` §2): the
        // name is what the owner chain is asked, so a workshop's own table answers for the same record.
        let rule = directory.rule_name(confirmat, LAYOUT_RULE_SLUG).expect("the record names its layout rule");
        assert_eq!(confirmat.prop(code(LAYOUT_RULE)), Some(&PropertyValue::Rule(rule.to_owned())));
        let rule = Slug::new(rule).expect("the rule's name is a slug");
        let table = directory
            .rule_for(&rule, RuleFamily::Fastener, id, None)
            .expect("the shipped table answers the record's rule");
        assert_eq!(table.id().to_string(), "system-32-side");
        assert_eq!(table.family(), RuleFamily::Fastener);
        let price = directory.price(confirmat).expect("the confirmat is priced");
        assert_eq!(price.unit, PriceUnit::Piece, "a fastener is bought by the piece");
    }

    #[test]
    fn the_default_directory_answers_a_board_a_band_and_a_profile() {
        let directory = default_catalogue().expect("the starter package");
        let oak = ItemId::new(STARTER_PACKAGE, 1).expect("an item id");
        let board = directory.board(oak).expect("a board");
        assert_eq!(board.name, "Oak veneered chipboard");
        assert_eq!(board.thickness, Length::from_micrometres(18_000));
        let sheet = board.sheet.expect("the board is stocked");
        assert_eq!(
            (sheet.length, sheet.width),
            (Length::from_micrometres(2_800_000), Length::from_micrometres(2_070_000))
        );
        assert_eq!(
            directory.boards().filter(|board| !board.built_in).count(),
            4,
            "the shop's own boards, without the program's plain ones"
        );

        let edge = ItemId::new(STARTER_PACKAGE, 101).expect("an item id");
        let band = directory.banding(edge).expect("a band");
        assert_eq!((band.thickness, band.width), (Length::from_micrometres(2_000), Length::from_micrometres(22_000)));
        assert!(directory.board(edge).is_none(), "a band is not a board");

        let cornice = ItemId::new(STARTER_PACKAGE, 103).expect("an item id");
        let profile = directory.profile(cornice).expect("a profile");
        assert_eq!(profile.name, "Oak cornice");
        assert_eq!(profile.length, Length::from_micrometres(2_780_000));
        assert_eq!(profile.width, Length::from_micrometres(40_000));
        assert_eq!(profile.thickness, Some(Length::from_micrometres(20_000)));
        assert_eq!(profile.color.as_deref(), Some("oak"));
        assert!(directory.board(cornice).is_none(), "a profile is not a board");
        assert_eq!(directory.profiles().count(), 1);
        assert_eq!(directory.currency().map(Currency::code), Some("RUB"));
    }

    #[test]
    fn the_folder_tree_lists_the_sections_the_shop_looks_through() {
        let directory = default_catalogue().expect("the starter package");
        let labels: Vec<&str> = directory.folders().iter().map(Folder::label).collect();
        assert_eq!(
            labels,
            ["Materials", "Profiles", "Banding", "Components", "Assemblies", "Tools"],
            "the tools are a section of their own, and the profiles keep the one they had"
        );
        for folder in directory.folders().iter() {
            assert_eq!(folder.parent(), None, "the sections are roots; a workshop files under them");
        }
        let filed_in = |serial: u32| {
            let id = ItemId::new(STARTER_PACKAGE, serial).expect("an item id");
            directory
                .item(id)
                .and_then(NomenclatureItem::folder)
                .and_then(|folder| directory.folders().get(folder))
                .map(Folder::label)
        };
        assert_eq!(filed_in(1), Some("Materials"), "a board is filed where it is bought");
        assert_eq!(filed_in(103), Some("Profiles"), "a cornice is a profile and not a cutter");
        assert_eq!(filed_in(104), Some("Profiles"), "the hanging pipe is a profile too");
        assert_eq!(filed_in(201), Some("Tools"), "a blade is a tool");
        assert_eq!(filed_in(202), Some("Tools"), "a bit is a tool");
        assert_eq!(filed_in(204), Some("Tools"), "a drill is a tool");
    }

    #[test]
    fn a_kind_takes_its_schema_from_the_sets_it_cites() {
        let directory = default_catalogue().expect("the starter package");
        let chipboard = directory.kinds().by_slug("chipboard").expect("the chipboard kind");
        assert_eq!(chipboard.sets().len(), 4, "the kind declares no row of its own, only the sets");
        let from_sets: Vec<PropertyCode> = chipboard
            .sets()
            .iter()
            .filter_map(|set| directory.sets().by_slug(set.as_str()))
            .flat_map(|set| set.entries().iter().map(SetEntry::property))
            .collect();
        for property in &from_sets {
            assert!(chipboard.accepts().contains(property), "a set's row is accepted by the kind");
        }
        assert_eq!(chipboard.accepts().len(), from_sets.len(), "and nothing else is");
        assert_eq!(
            chipboard.required().iter().copied().collect::<Vec<_>>(),
            [code(THICKNESS)],
            "a required row is required because its set says so"
        );
        assert!(
            chipboard.accepts().contains(&code(SHEET_LENGTH)),
            "a board bought cut to size carries no sheet, so the sheet's rows are offered and not demanded"
        );
        assert!(chipboard.has(Trait::Sheet) && chipboard.has(Trait::PriceSheet));
    }

    #[test]
    fn the_standard_sets_start_a_record_at_the_workshop_s_numbers() {
        let directory = default_catalogue().expect("the starter package");
        let default = |set: &str, property: PropertyCode| {
            directory
                .sets()
                .by_slug(set)
                .and_then(|row| row.entries().iter().find(|entry| entry.property() == property))
                .and_then(SetEntry::default)
                .cloned()
        };
        assert_eq!(
            default("sheet", code(SHEET_LENGTH)),
            Some(PropertyValue::Length(Length::from_micrometres(2_800_000)))
        );
        assert_eq!(
            default("sheet-material", code(THICKNESS)),
            None,
            "a board's thickness is the maker's line and not a number we guess"
        );
        assert_eq!(default("banding", code(THICKNESS)), Some(PropertyValue::Length(Length::from_micrometres(2_000))));
        assert_eq!(default("linear", code(LENGTH)), Some(PropertyValue::Length(Length::from_micrometres(2_780_000))));
    }

    #[test]
    fn every_record_is_measured_in_a_unit_its_kind_s_price_agrees_with() {
        // The load refuses a length unit on a per-sheet kind, so a package that builds at all answers
        // this; the test names the units the starter reads its own rows in.
        let directory = default_catalogue().expect("the starter package");
        let unit_of = |serial: u32| {
            let id = ItemId::new(STARTER_PACKAGE, serial).expect("an item id");
            directory
                .item(id)
                .and_then(NomenclatureItem::unit)
                .and_then(|unit| directory.units().get(unit))
                .map(|row| (row.slug().to_string(), row.quantity()))
        };
        assert_eq!(unit_of(1), Some(("sheet".to_owned(), Quantity::Count)));
        assert_eq!(unit_of(103), Some(("m".to_owned(), Quantity::Length)));
    }

    #[test]
    fn the_default_directory_carries_the_thin_sheet_a_back_is_cut_from() {
        // An applied or a grooved back is 4 mm and an inset one is the 18 mm carcass board, so the
        // default package must answer both instead of leaving one to a number in code.
        let directory = default_catalogue().expect("the starter package");
        let thin = directory
            .boards()
            .find(|board| board.thickness == Length::from_micrometres(4_000))
            .expect("the thin sheet a back is cut from");
        assert_eq!(thin.name, "HDF back sheet");
        let sheet = thin.sheet.expect("the row is stocked, so the order package writes its stock block");
        assert_eq!(
            (sheet.length, sheet.width),
            (Length::from_micrometres(2_800_000), Length::from_micrometres(2_070_000))
        );
        assert_eq!(thin.color.as_deref(), Some("raw"), "an unfinished sheet reads by its own name");
        assert!(
            directory.boards().any(|board| board.thickness == Length::from_micrometres(18_000)),
            "the inset type keeps the carcass board"
        );
        assert!(
            directory.bandings().all(|band| band.thickness != thin.thickness),
            "a back sheet is not banded: the sheet kind carries no banded trait"
        );
    }

    #[test]
    fn the_default_directory_carries_the_3_mm_hdf_back_sheet_with_its_stock() {
        // O52: a 3 mm back is a sheet the shop buys as surely as the 4 mm one, so the default
        // catalogue carries both rows under the same HDF kind, decor and sheet rules.
        let directory = default_catalogue().expect("the starter package");
        let id = ItemId::new(STARTER_PACKAGE, 4).expect("the 3 mm HDF item id");
        let record = directory.item(id).expect("the 3 mm HDF back sheet");
        assert_eq!(record.name(), "HDF back sheet 3 mm");
        assert_eq!(record.kind(), KindCode::new(HDF_KIND_CODE).expect("the HDF kind"));
        assert_eq!(record.class(), None, "a sheet record names no fitting class");
        let kind = directory.kinds().get(record.kind()).expect("the HDF kind");
        for trait_ in [Trait::Sheet, Trait::Nestable, Trait::Bought, Trait::PriceSheet] {
            assert!(kind.has(trait_), "the 3 mm HDF row is a {trait_:?} sheet kind");
        }
        let board = directory.board(id).expect("the 3 mm board");
        assert_eq!(board.thickness, millimetres(3));
        assert_eq!(board.color.as_deref(), Some("raw"));
        let sheet = board.sheet.expect("the 3 mm back is bought as a sheet");
        assert_eq!((sheet.length, sheet.width), (millimetres(2_800), millimetres(2_070)));
        assert_eq!(
            record.folder().and_then(|folder| directory.folders().get(folder)).map(Folder::label),
            Some("Materials")
        );
        assert_eq!(directory.text(record, GROUP_SLUG), Some("hdf-3"));
        let price = directory.price(record).expect("the 3 mm back is priced");
        assert_eq!(price.unit, PriceUnit::Sheet);
        assert_eq!(price.value().minor(), 75_000);
        assert_eq!(price.currency().code(), "RUB");
        assert!(
            directory.boards().any(|other| other.id == ItemId::new(STARTER_PACKAGE, 3).expect("the 4 mm id")),
            "the 4 mm row stays beside it"
        );
    }

    #[test]
    fn the_default_directory_carries_a_classed_runner_a_cup_hinge_and_a_handle() {
        // O52: the three fittings a wardrobe build asks for are records of the component kind,
        // classed in the class registry, carrying their article and piece price (and the runner
        // its extension travel) so the order package writes one priced line per fitting.
        let directory = default_catalogue().expect("the starter package");
        let expected = [
            (304, "50.02.01", "Cup hinge 35 overlay", "H-35", 45_000, "hinge-35", None),
            (305, "50.03.02", "Ball-bearing runner 450", "R-450", 120_000, "runner-450", Some(millimetres(450))),
            (306, "50.04", "Handle 128", "HD-128", 25_000, "handle-128", None),
        ];
        for (serial, class_text, name, article, price_minor, group, extension) in expected {
            let id = ItemId::new(STARTER_PACKAGE, serial).expect("a fitting id");
            let record = directory.item(id).unwrap_or_else(|| panic!("the fitting record {serial}"));
            assert_eq!(record.name(), name);
            assert_eq!(record.kind(), KindCode::new(COMPONENT_KIND_CODE).expect("the component kind"));
            let class = class_text.parse::<ClassCode>().expect("a class code");
            assert!(class.is_assignable(), "the class is in the registry: {class_text}");
            assert_eq!(record.class(), Some(class), "the record carries its fitting class");
            let kind = directory.kinds().get(record.kind()).expect("the component kind");
            for trait_ in [Trait::Piece, Trait::Bought, Trait::PricePiece] {
                assert!(kind.has(trait_), "a fitting is a {trait_:?} bought component");
            }
            assert_eq!(directory.text(record, ARTICLE_SLUG), Some(article));
            assert_eq!(directory.text(record, GROUP_SLUG), Some(group));
            assert_eq!(directory.length(record, EXTENSION_SLUG), extension);
            assert_eq!(
                record.folder().and_then(|folder| directory.folders().get(folder)).map(Folder::label),
                Some("Components")
            );
            let price = directory.price(record).expect("a fitting is priced");
            assert_eq!(price.unit, PriceUnit::Piece, "a fitting is bought by the piece");
            assert_eq!(price.value().minor(), price_minor);
            assert_eq!(price.currency().code(), "RUB");
        }
        // The catalogue was validated as one directory by `default_catalogue`, class registry and
        // the shipped rule table both included; the starter rule is still there for the fastener.
        assert!(directory.rules().iter().any(|table| table.id().to_string() == "system-32-side"));
        for item in directory.items() {
            if let Some(class) = item.class() {
                assert!(class.is_assignable(), "every classed starter record names a registry row: {class}");
            }
        }
    }

    #[test]
    fn the_plain_boards_follow_the_shop_s_own_and_stand_in_thickness_order() {
        // The program's own boards are a fallback, never the shop's pick: a maker choosing a material
        // sees the boards they buy first and the plain rows under them, thinnest first (O36).
        let directory = default_catalogue().expect("the starter package");
        let boards: Vec<crate::view::BoardView> = directory.boards().collect();
        let first_plain = boards.iter().position(|board| board.built_in).expect("the set is installed");
        assert!(
            boards[..first_plain].iter().all(|board| !board.built_in),
            "a plain board never stands in front of one the shop buys"
        );
        assert_eq!(first_plain, 4, "the starter's own four boards come first");
        assert_eq!(boards.len(), 4 + crate::plain::PLAIN_BOARDS.len());
        let thicknesses: Vec<i64> = boards[first_plain..].iter().map(|board| board.thickness.micrometres()).collect();
        assert!(thicknesses.windows(2).all(|pair| pair[0] <= pair[1]), "in thickness order: {thicknesses:?}");
        assert_eq!(directory.plain_boards().count(), crate::plain::PLAIN_BOARDS.len());
    }

    #[test]
    fn a_plain_board_is_named_after_what_it_is_and_is_never_priced_stocked_or_filed() {
        // The set is impersonal on purpose: no decor, no sheet, no price and no stock group, so a
        // board can never be sold, priced, ordered or written into a package. It travels in the
        // program's own package number, which no manifest may claim (O36).
        let directory = default_catalogue().expect("the starter package");
        let chipboard = directory.plain_board(millimetres(16)).expect("the plain 16 mm board");
        assert!(chipboard.built_in);
        assert_eq!(chipboard.id.package(), ItemId::BUILT_IN_PACKAGE);
        assert_eq!(chipboard.name, "Chipboard 16 mm");
        assert_eq!(chipboard.thickness, millimetres(16));
        assert_eq!(chipboard.color, None, "a plain board has no decor");
        assert_eq!(chipboard.sheet, None, "and no sheet it is bought in");
        let record = directory.item(chipboard.id).expect("the record a panel names");
        assert_eq!(record.slug().as_str(), "chipboard-16", "a panel reports the board's own slug");
        assert!(directory.price(record).is_none(), "nothing prices a plain board");
        assert!(directory.stock(record).is_none(), "nothing stocks it");
        let source = crate::item::ExternalSystemId::new("erp").expect("a system");
        assert!(directory.on_hand(chipboard.id, &source).is_none(), "and no overlay counts it");
        assert!(
            directory.items().all(|item| item.id() != chipboard.id),
            "it is not a package's row, so no listing, price import or write sees it"
        );
        let hdf = directory.plain_board(millimetres(3)).expect("the plain 3 mm HDF of a back");
        assert_eq!(hdf.name, "HDF 3 mm");
        assert!(hdf.built_in);
    }

    #[test]
    fn a_plain_board_is_read_to_the_micrometre_and_the_nearest_one_when_none_matches() {
        // An imported project states a thickness in micrometres, so 15.5 mm is not a 16 mm board: the
        // exact query answers nothing and the nearest query names the 16 mm row the panel takes (O36).
        let directory = default_catalogue().expect("the starter package");
        assert_eq!(
            directory.plain_board(Length::from_micrometres(16_000)).map(|board| board.id),
            directory.plain_board(millimetres(16)).map(|board| board.id),
            "a micron-exact 16 mm is the 16 mm row"
        );
        assert!(
            directory.plain_board(Length::from_micrometres(16_400)).is_none(),
            "16.4 mm is not a board the program ships"
        );
        let nearest = directory.nearest_plain_board(Length::from_micrometres(15_500)).expect("a neighbour");
        assert_eq!(nearest.thickness, millimetres(16));
        // Equally far from two rows, the thinner one answers: a board is never assumed thicker than
        // the number the file measured.
        let between = directory.nearest_plain_board(Length::from_micrometres(5_000)).expect("a neighbour");
        assert_eq!(between.thickness, Length::from_micrometres(4_000), "4 mm is as near as 6 mm, and thinner");
        assert!(
            crate::Catalogue::default().nearest_plain_board(millimetres(16)).is_none(),
            "a directory the set was never installed into answers nothing rather than guessing"
        );
    }

    #[test]
    fn the_default_directory_carries_the_park_a_kerf_is_cut_with() {
        // The 4 mm HDF back sits in a sawn kerf, so the shop's park must answer that width with one
        // pass, and a width no blade cuts with a bit's passes; the document stores neither.
        let directory = default_catalogue().expect("the starter package");
        let blade = ItemId::new(STARTER_PACKAGE, 201).expect("an item id");
        let tool = directory.tool(blade).expect("the blade");
        assert_eq!(tool.class, crate::view::ToolClass::Saw);
        assert_eq!(tool.kerf, Some(Length::from_micrometres(4_000)));
        assert_eq!(tool.cutting_length, Some(Length::from_micrometres(30_000)));
        assert_eq!(
            directory.groove_cut(Length::from_micrometres(4_000)),
            Some(crate::view::GrooveCut::Saw { tool: blade }),
            "the park's own blade is the one sawn pass of a back-sheet kerf"
        );

        assert_eq!(directory.tools().count(), 7, "one blade, the two straight bits and four drills");
        let bit = ItemId::new(STARTER_PACKAGE, 202).expect("an item id");
        assert_eq!(directory.tool(bit).expect("the 6 mm bit").radius(), Some(Length::from_micrometres(3_000)));
        assert!(
            directory.board(blade).is_none() && directory.profile(blade).is_none(),
            "a tool is neither a board nor a profile, and it is filed under Tools"
        );
    }

    #[test]
    fn the_starter_ships_drills_whose_point_angle_ends_a_blind_bore() {
        let directory = default_catalogue().expect("the starter package");
        let seven = ItemId::new(STARTER_PACKAGE, 206).expect("an item id");
        let drill = directory.drill(seven).expect("the Ø7 through drill");
        assert_eq!(drill.class, crate::view::ToolClass::Drill, "a drill is a class of tool");
        assert_eq!(drill.diameter, Some(millimetres(7)));
        assert_eq!(drill.cutting_length, Some(millimetres(70)), "a through drill reaches further than a board");
        assert_eq!(drill.point_angle, Some(degrees(118)), "118°, the point a shop grinds to");
        assert_eq!(drill.cut_width(), None, "a bore's width is the operation's number, not the drill's");
        assert_eq!(drill.radius(), None, "a drill follows no outline, so it has no corner radius");
        assert_eq!(drill.kerf, None, "a drill states no kerf");

        assert_eq!(directory.drills().count(), 4, "Ø3, Ø5, Ø7 and Ø8");
        let five = directory.drill_for(millimetres(5)).expect("the park has a Ø5 drill");
        assert_eq!(five.id, ItemId::new(STARTER_PACKAGE, 205).expect("an id"));
        let refusal = directory.drill_for(millimetres(6)).expect_err("no drill of Ø6 in the park");
        assert!(refusal.to_string().contains("6 mm"), "the sentence names the diameter asked for: {refusal}");
        assert!(
            directory.drill(ItemId::new(STARTER_PACKAGE, 202).expect("an item id")).is_none(),
            "a bit is not a drill"
        );
    }

    #[test]
    fn a_drill_whose_point_angle_is_outside_its_range_is_refused_with_the_field_named() {
        let refused = Starter::new()
            .drill(1, "Steep drill", millimetres(5), millimetres(40), degrees(200))
            .catalogue()
            .expect_err("200° is past a flat point");
        let sentence = refused.to_string();
        assert!(sentence.contains("point-angle"), "the sentence names the field: {sentence}");
        assert!(sentence.contains("180000"), "and the range it left, in the unit's base: {sentence}");
    }

    #[test]
    fn a_board_is_priced_by_the_sheet_in_the_currency_its_package_names() {
        let directory = default_catalogue().expect("the starter package");
        let oak = ItemId::new(STARTER_PACKAGE, 1).expect("an item id");
        let price = directory.price(directory.item(oak).expect("the board")).expect("the price the board carries");
        assert_eq!(price.unit, PriceUnit::Sheet);
        assert_eq!(price.value().minor(), 320_000);
        assert_eq!(price.currency().code(), "RUB");
        assert_eq!(price.price.source(), &PriceSource::Typed, "a package written in code types its own prices");
    }

    #[test]
    fn a_priced_board_in_a_package_with_no_currency_is_refused() {
        // A price is an amount in a currency; an amount without one is not a price a reader can print.
        let refusal = Starter::new()
            .board("chipboard", 7, "Oak board", "chipboard", Length::from_micrometres(18_000))
            .decor("oak")
            .stocked("oak-18", Money::from_minor(320_000))
            .catalogue()
            .expect_err("no currency, no price");
        let sentence = refusal.to_string();
        assert!(sentence.contains("1-7") && sentence.contains("no currency"), "{sentence}");
    }

    #[test]
    fn a_board_without_a_serial_is_refused() {
        let refusal = Starter::new()
            .board("chipboard", 0, "No serial", "chipboard", Length::from_micrometres(18_000))
            .decor("white")
            .catalogue()
            .expect_err("a record needs a serial");
        assert!(refusal.to_string().contains("serial"), "{refusal}");
    }

    #[test]
    fn a_board_of_a_kind_no_package_declares_is_refused_with_the_slug_named() {
        let refusal = Starter::new()
            .board("acrylic", 7, "Acrylic pane", "acrylic", Length::from_micrometres(18_000))
            .catalogue()
            .expect_err("no such kind");
        let sentence = refusal.to_string();
        assert!(sentence.contains("acrylic"), "{sentence}");
    }

    #[test]
    fn an_edge_band_is_a_record_from_four_tenths_of_a_millimetre() {
        let half = Length::from_micrometres(500);
        let directory = Starter::new()
            .banding(101, "Half millimetre edge", "abs", half, millimetres(22))
            .decor("white")
            .catalogue()
            .expect("a 0.5 mm edge band is a record a workshop stocks");
        let band = directory.banding(ItemId::new(STARTER_PACKAGE, 101).expect("an item id")).expect("the band");
        assert_eq!(band.thickness, half);
        let refusal = Starter::new()
            .banding(101, "Too thin", "abs", Length::from_micrometres(300), millimetres(22))
            .decor("white")
            .catalogue()
            .expect_err("three tenths of a millimetre is below the range");
        assert!(refusal.to_string().contains("outside"), "{refusal}");
    }

    #[test]
    fn a_value_outside_the_declared_range_is_refused_with_the_record_named() {
        let refusal = Starter::new()
            .board("chipboard", 7, "Fat board", "chipboard", Length::from_micrometres(5_000_000))
            .decor("white")
            .catalogue()
            .expect_err("5 m is not a board");
        let sentence = refusal.to_string();
        assert!(sentence.contains("1-7") && sentence.contains("5000 mm"), "{sentence}");
    }
}
