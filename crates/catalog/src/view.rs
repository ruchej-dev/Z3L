//! Narrow typed views: what a consumer asks the directory, so it never matches a kind code.
//!
//! A panel's material is a *board*, an edge band is a *banding*, a machining tool is a *tool*: the
//! consumer says so, the directory answers from the kind's traits and its reserved property slugs
//! (`docs/domain/nomenclature.md` §15). The slugs below are the one vocabulary the directory and its
//! readers share; a kind declares them like any other property, so a workshop's own sheet kind
//! answers the same query.

use model::{Bounds, ItemId, MaterialRef};
use units::{Degrees, Length};

use crate::catalogue::Catalogue;
use crate::error::CatalogError;
use crate::item::NomenclatureItem;
use crate::kind::{Kind, Trait};
use crate::price::PriceView;
use crate::property::{PropertyType, PropertyValue};
use crate::slug::Slug;

/// The property naming a board's or a band's thickness.
pub const THICKNESS_SLUG: &str = "thickness";
/// The property naming an edge band's width, and a profile's section width.
pub const WIDTH_SLUG: &str = "width";
/// The property naming a bought thing's third dimension, measured front to back.
///
/// A support is length by width by depth and never a cylinder with a diameter: a leg may lean, and a
/// bracket has three numbers of its own (ADR 0267).
pub const DEPTH_SLUG: &str = "depth";
/// The property naming the shortest run a linear record is bought in: a bar sold by the metre cannot
/// be bought as the 0.6 m a build asks for, so a purchase is a whole multiple of this length.
pub const CUT_MULTIPLE_SLUG: &str = "cut-multiple";
/// The property naming the bar a profile is bought in.
pub const LENGTH_SLUG: &str = "length";
/// The property naming the width of material a blade removes.
pub const KERF_SLUG: &str = "kerf";
/// The property naming the diameter a bit cuts with, and a fastener's shank.
pub const DIAMETER_SLUG: &str = "diameter";
/// The property naming the layout rule a record's fasteners are laid by.
///
/// The name of a rule table the package carries — `side-panel-pattern` — never its numbers: a
/// workshop overrides the pattern in its own table, and the record keeps naming the rule
/// (`docs/domain/fasteners.md` §2).
pub const LAYOUT_RULE_SLUG: &str = "layout-rule";
/// The property naming how deep a tool reaches in one pass.
pub const CUTTING_LENGTH_SLUG: &str = "cutting-length";
/// The property naming the angle a drill's point comes to, which shapes the end of a blind bore.
pub const POINT_ANGLE_SLUG: &str = "point-angle";
/// The property naming what a record looks like, as the decor's own name: `oak`, `white`.
///
/// A text rather than a colour: a workshop reads its decor by name, and the scene's material arrives
/// from the render's library, which the record names by a reference (`§7`).
pub const COLOR_SLUG: &str = "color";
/// The property naming the stock group a record is bought in.
pub const GROUP_SLUG: &str = "group";
/// The property naming the price of one purchase unit.
pub const PRICE_SLUG: &str = "price";
/// The reserved property slug of the maker code a matrix row answers.
pub const ARTICLE_SLUG: &str = "article";
/// The reserved property slug of a runner's extension travel: how far it pulls the drawer out.
pub const EXTENSION_SLUG: &str = "extension";
/// The property naming the long side of the sheet a board is bought in.
pub const SHEET_LENGTH_SLUG: &str = "sheet-length";
/// The property naming the short side of that sheet.
pub const SHEET_WIDTH_SLUG: &str = "sheet-width";

/// The sheet a board is bought in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SheetView {
    /// The long side.
    pub length: Length,
    /// The short side.
    pub width: Length,
}

/// A board, seen the way a panel that is made from it needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardView {
    /// The record.
    pub id: ItemId,
    /// The name a person reads.
    pub name: String,
    /// The nominal thickness a panel takes from it.
    pub thickness: Length,
    /// The decor's name, when the record says: `oak`, `white`.
    pub color: Option<String>,
    /// The workshop's stock group or supplier name, when the record carries one.
    pub group: Option<String>,
    /// The sheet it is bought in, when the record carries one.
    pub sheet: Option<SheetView>,
    /// Whether the record is the program's own plain board rather than a workshop's row (O36).
    ///
    /// A plain board has no decor, no price and no stock, so a card says so in words and a list puts
    /// it last. It is read from the id and never from a property: no package may claim the reserved
    /// package number, so the two can never be confused.
    pub built_in: bool,
}

/// An edge band, seen the way a panel's band needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BandingView {
    /// The record.
    pub id: ItemId,
    /// The name a person reads.
    pub name: String,
    /// The thickness the band adds.
    pub thickness: Length,
    /// The width the band is cut from.
    pub width: Length,
    /// The band's own name for its decor, when the record says.
    pub color: Option<String>,
    /// Whether the record is a temporary one built from an imported file's numbers (K21).
    pub temporary: bool,
}

/// The highest thickness or width a temporary banding record can carry, in micrometres.
///
/// The document's own ceiling for a panel's third side is one metre, so the 26 free bits of the
/// package and serial hold either number with room to spare.
const TEMPORARY_LIMIT_UM: u32 = 1_000_000;

/// The top nibble that marks a temporary banding id's package.
const TEMPORARY_PACKAGE_TAG: u32 = 0xF000_0000;

/// The id of a temporary banding record stating `thickness` and `width`, or `None` for a value the
/// document cannot hold.
///
/// An imported file can state a band that no catalogue record carries, and substituting another
/// record's thickness would put a guess on the panel (K21). The program therefore owns a built-in
/// banding record whose id packs the two numbers: the width in the low bits of the package and the
/// thickness in the serial. A scene that names one still resolves it with no catalogue beside it,
/// and the record is named as temporary wherever a person reads it.
pub fn temporary_banding_id(thickness: Length, width: Length) -> Option<ItemId> {
    let thickness =
        u32::try_from(thickness.micrometres()).ok().filter(|value| *value > 0 && *value <= TEMPORARY_LIMIT_UM)?;
    let width = u32::try_from(width.micrometres()).ok().filter(|value| *value > 0 && *value <= TEMPORARY_LIMIT_UM)?;
    ItemId::new(TEMPORARY_PACKAGE_TAG | width, thickness)
}

/// The thickness and width a temporary banding id packs, or `None` when `id` is not one.
pub fn temporary_banding(id: ItemId) -> Option<(Length, Length)> {
    let package = id.package();
    if package & 0xF000_0000 != TEMPORARY_PACKAGE_TAG {
        return None;
    }
    let width = package & 0x0FFF_FFFF;
    let thickness = id.serial();
    if width == 0 || width > TEMPORARY_LIMIT_UM || thickness == 0 || thickness > TEMPORARY_LIMIT_UM {
        return None;
    }
    Some((Length::from_micrometres(i64::from(thickness)), Length::from_micrometres(i64::from(width))))
}

/// A profile, seen the way a moulding or a bar is bought by the metre and cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileView {
    /// The record.
    pub id: ItemId,
    /// The name a person reads.
    pub name: String,
    /// The bar's length.
    pub length: Length,
    /// The section's width.
    pub width: Length,
    /// The section's depth, when the record says it: a cornice has one, a plain bead need not.
    pub thickness: Option<Length>,
    /// The profile's own name for its decor, when the record says.
    pub color: Option<String>,
}

/// The stock block a record is bought in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockView {
    /// The long side of the sheet.
    pub length: Length,
    /// The short side of the sheet.
    pub width: Length,
    /// The workshop's own stock group, when it has one.
    pub group: Option<String>,
    /// The price of one sheet, with the unit the kind buys in, when the record carries one.
    pub price: Option<PriceView>,
}

/// What a tool does to the material, which is what tells a blade from a bit or a drill.
///
/// The class is a trait of the kind and not a property, because it decides behaviour: a blade's kerf
/// *is* the slot's width, a bit's diameter *is* the narrowest slot it can cut and a drill's point
/// angle *is* the cone at the end of the bore it makes, so a reader that asked every tool for a
/// diameter would let a blade answer a router's question (`docs/domain/technology.md` §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToolClass {
    /// A blade: one pass of its own kerf, in from an end.
    Saw,
    /// A bit that plunges and follows an outline or a bound; its diameter is the cut's own radius.
    Router,
    /// A drill: it bores along its own axis, and its point angle ends a blind bore.
    Drill,
}

impl ToolClass {
    /// Every class, in the order the card lists them.
    pub const ALL: [Self; 3] = [Self::Saw, Self::Router, Self::Drill];

    /// The trait that declares this class on a kind.
    pub const fn as_trait(self) -> Trait {
        match self {
            Self::Saw => Trait::Saw,
            Self::Router => Trait::Router,
            Self::Drill => Trait::Drill,
        }
    }

    /// The class a kind's traits name, when they name exactly one.
    ///
    /// A kind that names two classes says nothing a reader can act on, so it is not a tool: the
    /// answer is `None` rather than a guess at which of the two the workshop meant.
    pub fn of(kind: &Kind) -> Option<Self> {
        let mut named = Self::ALL.iter().copied().filter(|class| kind.has(class.as_trait()));
        let class = named.next()?;
        named.next().is_none().then_some(class)
    }
}

/// A cutter, a blade, a bit or a drill, seen the way a machining operation and the workshop's park
/// need it.
///
/// The size fields are the ways a tool states its cut and only its own class answers with one: a
/// saw's `kerf`, a router's `diameter`, a drill's `diameter` and `point_angle`. All of them are
/// optional in the record, so a tool whose size a package has not filled in still resolves as itself
/// and the operation that needs the number says what it is missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolView {
    /// The record.
    pub id: ItemId,
    /// The name a person reads.
    pub name: String,
    /// What the tool does to the material.
    pub class: ToolClass,
    /// The width of material a blade removes, when the record is a saw's.
    pub kerf: Option<Length>,
    /// The diameter of the cut a bit makes, when the record is a router's or a drill's.
    pub diameter: Option<Length>,
    /// How deep the tool reaches in one pass, when the record says.
    pub cutting_length: Option<Length>,
    /// The angle a drill's point comes to, when the record is a drill's.
    pub point_angle: Option<Degrees>,
}

impl ToolView {
    /// The width of the cut this tool makes in one pass: a blade's kerf or a bit's diameter.
    ///
    /// A drill answers `None`: the bore's width is the operation's own number and a drill is chosen
    /// for it, so a drill that answered a diameter here would be read as a tool that cuts a slot.
    pub fn cut_width(&self) -> Option<Length> {
        match self.class {
            ToolClass::Saw => self.kerf,
            ToolClass::Router => self.diameter,
            ToolClass::Drill => None,
        }
    }

    /// The radius this tool cuts around the axis it follows, when it is one that follows an outline.
    ///
    /// Only a router's radius is a shape on the panel — a milling's corner radius *is* that number —
    /// so a blade or a drill answers `None` here even when a diameter is written on its record.
    pub fn radius(&self) -> Option<Length> {
        if self.class != ToolClass::Router {
            return None;
        }
        Some(Length::from_micrometres(self.diameter?.micrometres() / 2))
    }
}

/// How the workshop's park cuts a slot of one width.
///
/// The tool is chosen at the machine, never stored in the document (`docs/domain/technology.md`
/// §4), so this is the answer a card shows and a post-processor reads: one pass of a blade whose
/// kerf is exactly the width, or overlapping passes of a bit that is narrower.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrooveCut {
    /// One pass with a blade whose kerf is exactly the slot's width.
    Saw {
        /// The blade the park would mount.
        tool: ItemId,
    },
    /// `passes` overlapping passes with the widest bit that fits.
    Router {
        /// The bit the park would mount.
        tool: ItemId,
        /// How many passes the bit needs to clear the whole width.
        passes: u32,
    },
}

impl Catalogue {
    /// The board with `id`, when the record is of a kind that is bought as a sheet.
    ///
    /// A record that is not a sheet, or one whose kind declares no `thickness`, is not a board: the
    /// answer is `None` and the caller keeps its own fallback, exactly as an absent material does.
    pub fn board(&self, id: ItemId) -> Option<BoardView> {
        let item = self.item(id)?;
        let kind = self.kinds().get(item.kind())?;
        if !kind.has(Trait::Sheet) {
            return None;
        }
        let thickness = self.length(item, THICKNESS_SLUG)?;
        let sheet = match (self.length(item, SHEET_LENGTH_SLUG), self.length(item, SHEET_WIDTH_SLUG)) {
            (Some(length), Some(width)) => Some(SheetView { length, width }),
            _ => None,
        };
        Some(BoardView {
            id,
            name: item.name().to_owned(),
            thickness,
            color: self.text(item, COLOR_SLUG).map(str::to_owned),
            group: self.text(item, GROUP_SLUG).map(str::to_owned),
            sheet,
            built_in: id.is_built_in(),
        })
    }

    /// The edge band with `id`, when the record is of a banded kind that is not a sheet.
    pub fn banding(&self, id: ItemId) -> Option<BandingView> {
        if let Some((thickness, width)) = temporary_banding(id) {
            let name = text::Message::TemporaryBanding
                .with(text::Lang::En, [thickness.millimetres_text(), width.millimetres_text()]);
            return Some(BandingView { id, name, thickness, width, color: None, temporary: true });
        }
        let item = self.item(id)?;
        let kind = self.kinds().get(item.kind())?;
        if !kind.has(Trait::Banded) || kind.has(Trait::Sheet) {
            return None;
        }
        Some(BandingView {
            id,
            name: item.name().to_owned(),
            thickness: self.length(item, THICKNESS_SLUG)?,
            width: self.length(item, WIDTH_SLUG)?,
            color: self.text(item, COLOR_SLUG).map(str::to_owned),
            temporary: false,
        })
    }

    /// The profile with `id`, when the record is of a kind bought by length.
    ///
    /// A record that is not linear, or one whose kind declares no `length`, is not a profile: the
    /// answer is `None` and the caller keeps its own fallback, exactly as an absent board does.
    pub fn profile(&self, id: ItemId) -> Option<ProfileView> {
        let item = self.item(id)?;
        let kind = self.kinds().get(item.kind())?;
        if !kind.has(Trait::Linear) {
            return None;
        }
        Some(ProfileView {
            id,
            name: item.name().to_owned(),
            length: self.length(item, LENGTH_SLUG)?,
            width: self.length(item, WIDTH_SLUG)?,
            thickness: self.length(item, THICKNESS_SLUG),
            color: self.text(item, COLOR_SLUG).map(str::to_owned),
        })
    }

    /// The render material `id` is made of, when the record names one (`§7`).
    ///
    /// The one reader that asks nothing about the kind's traits: a board, an edge band and a handle
    /// say which material they are made of the same way, because what differs between them is their
    /// kind and not how they speak about a material. A record the directory does not carry, and a
    /// record that names no material, both answer `None`; whether the library still holds the number
    /// is asked by the side that has the library, because this crate never does (ADR 0244).
    pub fn material(&self, id: ItemId) -> Option<MaterialRef> {
        self.item(id)?.render_material()
    }

    /// Every board the directory carries and then the program's plain ones, in id order.
    ///
    /// The plain boards come last because they are the fallback and never the shop's own pick: a
    /// maker choosing a material sees the boards they buy first, and the plain rows below them.
    pub fn boards(&self) -> impl Iterator<Item = BoardView> + '_ {
        self.items().chain(self.plain.values()).filter_map(move |item| self.board(item.id()))
    }

    /// The program's plain boards, in thickness order.
    pub fn plain_boards(&self) -> impl Iterator<Item = BoardView> + '_ {
        self.plain.values().filter_map(move |item| self.board(item.id()))
    }

    /// The plain board of exactly `thickness`, when the program ships one.
    ///
    /// The comparison is in micrometres and never in rounded millimetres: 15.5 mm is not a 16 mm
    /// board, and a caller that wants the nearest one asks [`Catalogue::nearest_plain_board`] and
    /// says so. This is the query an imported project's board thickness reads (O36).
    pub fn plain_board(&self, thickness: Length) -> Option<BoardView> {
        self.plain_boards().find(|board| board.thickness == thickness)
    }

    /// The plain board nearest `thickness`, when the program ships one at all.
    ///
    /// A thickness no row names is a fact about the file and not about the directory, so the caller
    /// that must still cut a panel takes this row and reports the number the file asked for. Two rows
    /// equally far away resolve to the thinner one, because a board is never assumed thicker than the
    /// number it was measured at.
    pub fn nearest_plain_board(&self, thickness: Length) -> Option<BoardView> {
        let wanted = thickness.micrometres();
        self.plain_boards().min_by_key(|board| {
            let board = board.thickness.micrometres();
            (board.abs_diff(wanted), board)
        })
    }

    /// Every edge band the directory carries, in id order.
    pub fn bandings(&self) -> impl Iterator<Item = BandingView> + '_ {
        self.items().filter_map(move |item| self.banding(item.id()))
    }

    /// Every profile the directory carries, in id order.
    pub fn profiles(&self) -> impl Iterator<Item = ProfileView> + '_ {
        self.items().filter_map(move |item| self.profile(item.id()))
    }

    /// The tool with `id`, when the record is of a kind whose traits name a tool class.
    ///
    /// A record that is not a tool — a sheet, a fastener, a dowel that happens to carry a diameter —
    /// is not one, and the answer is `None`: the class is a trait of the kind, not a property a value
    /// could imitate (`docs/domain/technology.md` §4).
    pub fn tool(&self, id: ItemId) -> Option<ToolView> {
        let item = self.item(id)?;
        let kind = self.kinds().get(item.kind())?;
        let class = ToolClass::of(kind)?;
        Some(ToolView {
            id,
            name: item.name().to_owned(),
            class,
            kerf: self.length(item, KERF_SLUG),
            diameter: self.length(item, DIAMETER_SLUG),
            cutting_length: self.length(item, CUTTING_LENGTH_SLUG),
            point_angle: self.angle(item, POINT_ANGLE_SLUG),
        })
    }

    /// The drill with `id`, when the record is one and its kind says so.
    ///
    /// A drill is a tool whose class is [`ToolClass::Drill`], so a blade or a bit asks for nothing
    /// here and a drill answers the numbers a bore is made with: its diameter, its cutting length and
    /// the point angle that ends a blind bore (`docs/domain/technology.md` §4).
    pub fn drill(&self, id: ItemId) -> Option<ToolView> {
        self.tool(id).filter(|tool| tool.class == ToolClass::Drill)
    }

    /// The drill whose diameter is exactly `width`, or the sentence naming the width it has none for.
    ///
    /// The park is asked at post-processing and the answer is never the nearest drill: a workshop's
    /// bore is Ø7 or it is not, and a program that rounded a bore to Ø8 would drill another part
    /// (`docs/domain/technology.md` §4). Two drills of one diameter resolve to the first in id order,
    /// because a park that holds two of a size has chosen neither for us.
    pub fn drill_for(&self, width: Length) -> Result<ToolView, CatalogError> {
        self.tools()
            .filter(|tool| tool.class == ToolClass::Drill)
            .find(|tool| tool.diameter == Some(width))
            .ok_or(CatalogError::NoDrill { diameter: width })
    }

    /// Every tool the park carries, in id order.
    pub fn tools(&self) -> impl Iterator<Item = ToolView> + '_ {
        self.items().filter_map(move |item| self.tool(item.id()))
    }

    /// Every drill the park carries, in id order.
    pub fn drills(&self) -> impl Iterator<Item = ToolView> + '_ {
        self.tools().filter(|tool| tool.class == ToolClass::Drill)
    }

    /// How the park cuts a slot `width` wide, or `None` when nothing in it can.
    ///
    /// One fixed order and no negotiation (`docs/domain/technology.md` §4): a blade whose kerf is
    /// exactly the width, one pass; otherwise the widest bit that fits, in `ceil(width / diameter)`
    /// overlapping passes, because the widest bit clears the slot in the fewest passes. A cut is
    /// never widened to a blade's kerf and never narrowed to a bit's diameter, so a width the park
    /// cannot reach answers `None` and the card says the width.
    pub fn groove_cut(&self, width: Length) -> Option<GrooveCut> {
        let micros = width.micrometres();
        if micros <= 0 {
            return None;
        }
        let tools: Vec<ToolView> = self.tools().collect();
        if let Some(saw) = tools.iter().find(|tool| tool.kerf.is_some_and(|kerf| kerf == width)) {
            return Some(GrooveCut::Saw { tool: saw.id });
        }
        let bit = tools
            .iter()
            .filter(|tool| tool.class == ToolClass::Router)
            .filter_map(|tool| tool.diameter.map(|diameter| (tool.id, diameter.micrometres())))
            .filter(|(_, diameter)| *diameter > 0 && *diameter <= micros)
            .min_by_key(|(id, diameter)| (std::cmp::Reverse(*diameter), *id))?;
        let passes = micros.saturating_add(bit.1 - 1) / bit.1;
        let passes = passes.clamp(1, i64::from(u32::MAX)) as u32;
        Some(GrooveCut::Router { tool: bit.0, passes })
    }

    /// A length property of `item`, looked up by the row's slug and read only when it is a length.
    pub fn length(&self, item: &NomenclatureItem, slug: &str) -> Option<Length> {
        let (_, value) = self.prop_by_slug(item, slug)?;
        match value {
            PropertyValue::Length(length) => Some(*length),
            _ => None,
        }
    }

    /// The box a record's own numbers describe: what a scene draws when the library holds no model.
    ///
    /// A bought thing is length by width by depth, and a bar's section is a diameter; a record that
    /// names no length has no box. The length runs along `+Z` and the section across the other two, so
    /// which way the thing stands is the placement's turn and never a number the catalogue guesses
    /// (ADR 0267).
    pub fn footprint(&self, item: &NomenclatureItem) -> Option<Bounds> {
        let length = self.length(item, LENGTH_SLUG)?;
        let diameter = self.length(item, DIAMETER_SLUG);
        let width = self.length(item, WIDTH_SLUG).or(diameter)?;
        let depth = self.length(item, DEPTH_SLUG).or(diameter).or(Some(width))?;
        Bounds::new([Length::ZERO, Length::ZERO, Length::ZERO], [width, depth, length]).ok()
    }

    /// A text property of `item`, looked up by the row's slug and read only when it is a text.
    pub fn text<'a>(&'a self, item: &'a NomenclatureItem, slug: &str) -> Option<&'a str> {
        match self.prop_by_slug(item, slug)?.1 {
            PropertyValue::Text(text) => Some(text.as_str()),
            _ => None,
        }
    }

    /// A rule reference of `item`, looked up by the row's slug and read only when it names a rule.
    ///
    /// The name is the value a record stores since O45: the card picks it from the rules the package
    /// holds, so a reader never parses a free text and never sees a typo as an absent rule.
    pub fn rule_name<'a>(&'a self, item: &'a NomenclatureItem, slug: &str) -> Option<&'a str> {
        match self.prop_by_slug(item, slug)?.1 {
            PropertyValue::Rule(rule) => Some(rule.as_str()),
            _ => None,
        }
    }

    /// An angle property of `item`, looked up by the row's slug and read only when it is a number.
    ///
    /// A measured number is stored in the base of the unit its row declares
    /// (`docs/domain/nomenclature.md` §5.4), so an angle in a `degree` row is millidegrees and the
    /// answer is the document's own `Degrees`.
    pub fn angle(&self, item: &NomenclatureItem, slug: &str) -> Option<Degrees> {
        match self.prop_by_slug(item, slug)?.1 {
            PropertyValue::Number(millidegrees) => Some(Degrees::from_millidegrees(*millidegrees)),
            _ => None,
        }
    }

    /// The stock block of `item`: a sheet, a price and a group, when the record carries them.
    pub fn stock(&self, item: &NomenclatureItem) -> Option<StockView> {
        let length = self.length(item, SHEET_LENGTH_SLUG)?;
        let width = self.length(item, SHEET_WIDTH_SLUG)?;
        let group = self.text(item, GROUP_SLUG).map(str::to_owned);
        Some(StockView { length, width, group, price: self.price(item) })
    }

    /// The code of the row `item`'s kind keeps its price in, when it accepts one.
    ///
    /// An importer writes a price by this code and never by a constant, because a workshop's kind may
    /// name the row `price` and a supplier's kind may name it something else.
    pub fn price_code(&self, item: &NomenclatureItem) -> Option<crate::property::PropertyCode> {
        let kind = self.kinds().get(item.kind())?;
        let wanted = Slug::new(PRICE_SLUG).ok()?;
        kind.accepts()
            .iter()
            .copied()
            .find(|code| self.properties().get(*code).is_some_and(|row| row.slug() == &wanted))
    }

    /// The price `item` carries, with the unit its kind buys in.
    ///
    /// The stored value is an amount with its currency and its provenance; the unit is answered from
    /// the kind's traits, so a record cannot disagree with its own kind about what a price is for
    /// (`§11`). A record with no price, or whose kind names no unit, answers `None` and the caller
    /// keeps its own fallback.
    pub fn price(&self, item: &NomenclatureItem) -> Option<PriceView> {
        let (_, value) = self.prop_by_slug(item, PRICE_SLUG)?;
        let PropertyValue::Money(price) = value else {
            return None;
        };
        let unit = self.kinds().get(item.kind())?.price_unit()?;
        Some(PriceView { price: price.clone(), unit })
    }

    /// The record's value of the property whose row is named `slug`, with its declared type.
    ///
    /// A property the kind does not accept is not the record's: a package may declare a row the kind
    /// never uses, and a reader must not answer from it.
    /// One record property by its slug, for a consumer that reads a typed number such as a
    /// runner's `extension` (`docs/domain/prototypes.md` §3, Q3).
    pub fn property_value<'a>(
        &'a self,
        item: &'a NomenclatureItem,
        slug: &str,
    ) -> Option<&'a crate::property::PropertyValue> {
        self.prop_by_slug(item, slug).map(|(_, value)| value)
    }

    pub(crate) fn prop_by_slug<'a>(
        &'a self,
        item: &'a NomenclatureItem,
        slug: &str,
    ) -> Option<(PropertyType, &'a PropertyValue)> {
        let kind = self.kinds().get(item.kind())?;
        let code = self.property_code(kind, slug)?;
        let row = self.properties().get(code)?;
        let value = item.prop(code)?;
        Some((row.ty().clone(), value))
    }

    /// The code of the property `kind` accepts under `slug`, when it accepts one.
    ///
    /// A kind's schema is its own rows folded with its sets', so this is the one lookup a reader and
    /// the program's own plain boards share (O36).
    pub(crate) fn property_code(&self, kind: &Kind, slug: &str) -> Option<crate::property::PropertyCode> {
        let wanted = Slug::new(slug).ok()?;
        kind.accepts()
            .iter()
            .copied()
            .find(|code| self.properties().get(*code).is_some_and(|row| row.slug() == &wanted))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::collections::BTreeMap;

    use super::*;
    use crate::kind::{Kind, KindCode};
    use crate::money::{Currency, Money};
    use crate::price::{Price, PriceSource, PriceUnit};
    use crate::property::{Date, Property, PropertyCode, PropertyRegistry};
    use crate::slug::Slug;

    fn code(value: u16) -> PropertyCode {
        PropertyCode::new(value).expect("a non-zero code")
    }

    fn slug(text: &str) -> Slug {
        Slug::new(text).expect("a slug")
    }

    /// The starter package's sheet and banding rows, as a package would declare them.
    fn registry() -> (PropertyRegistry, Kind) {
        let mm = |value: i64| Length::from_micrometres(value * 1_000);
        let range = |min: i64, max: i64| PropertyType::Length { min: mm(min), max: mm(max) };
        let properties = PropertyRegistry::new([
            Property::new(code(1), slug(THICKNESS_SLUG), "Thickness", range(1, 100)).expect("a row"),
            Property::new(code(2), slug(WIDTH_SLUG), "Width", range(1, 100)).expect("a row"),
            Property::new(code(3), slug(COLOR_SLUG), "Decor", PropertyType::Text { max_chars: 48 }).expect("a row"),
            Property::new(code(4), slug(SHEET_LENGTH_SLUG), "Sheet length", range(1, 6_000)).expect("a row"),
            Property::new(code(5), slug(SHEET_WIDTH_SLUG), "Sheet width", range(1, 6_000)).expect("a row"),
            Property::new(code(6), slug(PRICE_SLUG), "Price", PropertyType::Money).expect("a row"),
        ])
        .expect("five rows");
        let kind = Kind::new(
            KindCode::new(1).expect("a kind code"),
            slug("sheet-material"),
            "Sheet material",
            [code(1), code(2), code(3), code(4), code(5), code(6)],
            [code(1)],
            [Trait::Sheet, Trait::Nestable, Trait::PriceSheet],
        )
        .expect("a kind");
        (properties, kind)
    }

    fn item(id: ItemId, kind: u16, props: BTreeMap<PropertyCode, PropertyValue>) -> NomenclatureItem {
        NomenclatureItem::new(id, KindCode::new(kind).expect("a kind code"), "White melamine", slug("white"), props)
            .expect("an item")
    }

    fn directory(item: NomenclatureItem, kinds: impl IntoIterator<Item = Kind>) -> Catalogue {
        let (properties, _) = registry();
        Catalogue::new(
            [item],
            crate::catalogue::Registries {
                kinds: crate::kind::KindRegistry::new(kinds).expect("kinds"),
                properties,
                ..crate::catalogue::Registries::default()
            },
        )
        .expect("a directory")
    }

    // The tool rows carry the slugs a cutter or a drill states its size with, on codes of their own.
    const KERF: u16 = 10;
    const DIAMETER: u16 = 11;
    const CUTTING_LENGTH: u16 = 12;
    const POINT_ANGLE: u16 = 13;

    fn tool_registry() -> PropertyRegistry {
        let range = |min: i64, max: i64| PropertyType::Length {
            min: Length::from_micrometres(min * 1_000),
            max: Length::from_micrometres(max * 1_000),
        };
        PropertyRegistry::new([
            Property::new(code(KERF), slug(KERF_SLUG), "Kerf", range(1, 100)).expect("a row"),
            Property::new(code(DIAMETER), slug(DIAMETER_SLUG), "Diameter", range(1, 100)).expect("a row"),
            Property::new(code(CUTTING_LENGTH), slug(CUTTING_LENGTH_SLUG), "Cutting length", range(1, 100))
                .expect("a row"),
            // A drill's point angle, read in the degrees a person types and stored in millidegrees.
            Property::new(
                code(POINT_ANGLE),
                slug(POINT_ANGLE_SLUG),
                "Point angle",
                PropertyType::Number { unit: slug("degree"), min: 30_000, max: 180_000 },
            )
            .expect("a row"),
        ])
        .expect("four rows")
    }

    /// The one unit a measured number in these tests is read in.
    fn degrees() -> crate::unit::UnitRegistry {
        crate::unit::UnitRegistry::new([crate::unit::Unit::new(
            crate::unit::UnitCode::new(1).expect("a unit code"),
            slug("degree"),
            "Degree",
            crate::unit::Quantity::Angle,
            1_000,
            0,
        )
        .expect("a unit")])
        .expect("a registry")
    }

    /// A kind that accepts the three tool rows and carries `traits`.
    fn tool_kind(kind: u16, label: &str, traits: impl IntoIterator<Item = Trait>) -> Kind {
        Kind::new(
            KindCode::new(kind).expect("a kind code"),
            slug(&format!("tool-{kind}")),
            label,
            [code(KERF), code(DIAMETER), code(CUTTING_LENGTH), code(POINT_ANGLE)],
            [],
            traits,
        )
        .expect("a kind")
    }

    fn millimetres(value: i64) -> Length {
        Length::from_micrometres(value * 1_000)
    }

    fn tool(id: u32, kind: u16, name: &str, props: BTreeMap<PropertyCode, PropertyValue>) -> NomenclatureItem {
        NomenclatureItem::new(
            ItemId::new(7, id).expect("an item id"),
            KindCode::new(kind).expect("a kind code"),
            name,
            slug(&format!("tool-{id}")),
            props,
        )
        .expect("an item")
    }

    fn park(items: impl IntoIterator<Item = NomenclatureItem>, kinds: impl IntoIterator<Item = Kind>) -> Catalogue {
        Catalogue::new(
            items,
            crate::catalogue::Registries {
                kinds: crate::kind::KindRegistry::new(kinds).expect("kinds"),
                properties: tool_registry(),
                units: degrees(),
                ..crate::catalogue::Registries::default()
            },
        )
        .expect("a park")
    }

    /// A park with the blade and the two bits the starter package ships.
    fn starter_park() -> Catalogue {
        let blade = tool(
            1,
            9,
            "4 mm kerf blade",
            BTreeMap::from([
                (code(KERF), PropertyValue::Length(millimetres(4))),
                (code(CUTTING_LENGTH), PropertyValue::Length(millimetres(30))),
            ]),
        );
        let bit = |id: u32, name: &str, diameter: i64| {
            tool(
                id,
                10,
                name,
                BTreeMap::from([
                    (code(DIAMETER), PropertyValue::Length(millimetres(diameter))),
                    (code(CUTTING_LENGTH), PropertyValue::Length(millimetres(18))),
                ]),
            )
        };
        park(
            [blade, bit(2, "6 mm straight bit", 6), bit(3, "3 mm straight bit", 3)],
            [
                tool_kind(9, "Saw blade", [Trait::Saw, Trait::Piece]),
                tool_kind(10, "Router bit", [Trait::Router, Trait::Piece]),
            ],
        )
    }

    #[test]
    fn a_blade_answers_its_kerf_and_a_bit_its_diameter_and_radius() {
        let park = starter_park();
        let blade = park.tool(ItemId::new(7, 1).expect("an id")).expect("the blade");
        assert_eq!(blade.class, ToolClass::Saw);
        assert_eq!(blade.kerf, Some(millimetres(4)));
        assert_eq!(blade.diameter, None, "a blade is not asked for a diameter");
        assert_eq!(blade.cut_width(), Some(millimetres(4)));
        assert_eq!(blade.cutting_length, Some(millimetres(30)));
        assert_eq!(blade.radius(), None, "a blade cannot follow an outline, so it has no radius");

        let bit = park.tool(ItemId::new(7, 2).expect("an id")).expect("the 6 mm bit");
        assert_eq!(bit.class, ToolClass::Router);
        assert_eq!(bit.diameter, Some(millimetres(6)));
        assert_eq!(bit.kerf, None);
        assert_eq!(bit.cut_width(), Some(millimetres(6)));
        assert_eq!(bit.radius(), Some(millimetres(3)), "a 6 mm bit leaves a 3 mm corner");
        assert_eq!(park.tools().count(), 3);
    }

    #[test]
    fn a_record_whose_kind_names_no_tool_class_is_not_a_tool() {
        // A dowel carries a diameter and is bought by the piece; without a class trait nothing about
        // it says its diameter is a cut, so it is not a tool and cannot answer a router's question.
        let dowel =
            tool(1, 20, "6 mm dowel", BTreeMap::from([(code(DIAMETER), PropertyValue::Length(millimetres(6)))]));
        let dowels = park([dowel], [tool_kind(20, "Dowel", [Trait::Piece, Trait::Bought])]);
        assert!(dowels.tool(ItemId::new(7, 1).expect("an id")).is_none());
        assert_eq!(dowels.tools().count(), 0);

        // A kind that claims two classes says nothing a reader can act on.
        let ambiguous = ItemId::new(7, 2).expect("an id");
        let both = park(
            [tool(2, 21, "Ambiguous", BTreeMap::from([(code(DIAMETER), PropertyValue::Length(millimetres(6)))]))],
            [tool_kind(21, "Ambiguous", [Trait::Saw, Trait::Router])],
        );
        assert!(both.tool(ambiguous).is_none(), "two classes name no class");
    }

    #[test]
    fn a_drill_answers_its_diameter_and_point_angle_and_never_a_cut_width() {
        let id = ItemId::new(7, 1).expect("an id");
        let row = tool(
            1,
            15,
            "Ø7 through drill",
            BTreeMap::from([
                (code(DIAMETER), PropertyValue::Length(millimetres(7))),
                (code(CUTTING_LENGTH), PropertyValue::Length(millimetres(70))),
                (code(POINT_ANGLE), PropertyValue::Number(118_000)),
            ]),
        );
        let park = park([row], [tool_kind(15, "Drill", [Trait::Drill, Trait::Piece])]);
        let drill = park.drill(id).expect("a drill");
        assert_eq!(drill.class, ToolClass::Drill, "the class is the kind's trait");
        assert_eq!(drill.diameter, Some(millimetres(7)));
        assert_eq!(drill.point_angle, Some(units::Degrees::from_millidegrees(118_000)), "118° stored in millidegrees");
        assert_eq!(drill.cut_width(), None, "a bore's width is the operation's number, not the drill's");
        assert_eq!(drill.radius(), None, "a drill follows no outline, so it has no corner radius");
        assert_eq!(park.drills().count(), 1);
        assert_eq!(park.drill_for(millimetres(7)).map(|drill| drill.id), Ok(id));
        let refusal = park.drill_for(millimetres(6)).expect_err("the park holds no Ø6 drill");
        assert!(refusal.to_string().contains("6 mm"), "the sentence names the diameter: {refusal}");
        assert_eq!(ToolClass::ALL.len(), 3, "three classes of tool");
    }

    #[test]
    fn the_park_cuts_a_slot_with_a_matching_blade_or_the_widest_bit_that_fits() {
        let park = starter_park();
        let blade = ItemId::new(7, 1).expect("an id");
        let six = ItemId::new(7, 2).expect("an id");
        let three = ItemId::new(7, 3).expect("an id");
        assert_eq!(park.groove_cut(millimetres(4)), Some(GrooveCut::Saw { tool: blade }), "a kerf is one sawn pass");
        assert_eq!(
            park.groove_cut(millimetres(5)),
            Some(GrooveCut::Router { tool: three, passes: 2 }),
            "a 5 mm slot is two passes of the bit that fits"
        );
        assert_eq!(park.groove_cut(millimetres(6)), Some(GrooveCut::Router { tool: six, passes: 1 }));
        assert_eq!(park.groove_cut(millimetres(3)), Some(GrooveCut::Router { tool: three, passes: 1 }));
        assert_eq!(
            park.groove_cut(millimetres(2)),
            None,
            "no blade and no bit cuts 2 mm, and a wider kerf is never cut instead"
        );
        assert_eq!(park.groove_cut(Length::ZERO), None, "a slot of no width is not a slot");
    }

    #[test]
    fn a_sheet_record_answers_with_its_thickness_colour_and_sheet() {
        let millimetres = |value: i64| Length::from_micrometres(value * 1_000);
        let props = BTreeMap::from([
            (code(1), PropertyValue::Length(millimetres(18))),
            (code(3), PropertyValue::Text("white".to_owned())),
            (code(4), PropertyValue::Length(millimetres(2_800))),
            (code(5), PropertyValue::Length(millimetres(2_070))),
        ]);
        let (_, kind) = registry();
        let id = ItemId::new(712, 34).expect("an item id");
        let directory = directory(item(id, 1, props), [kind]);
        let board = directory.board(id).expect("a board");
        assert_eq!(board.thickness, millimetres(18));
        assert_eq!(board.color.as_deref(), Some("white"));
        assert_eq!(board.sheet, Some(SheetView { length: millimetres(2_800), width: millimetres(2_070) }));
        assert_eq!(directory.boards().count(), 1);
    }

    #[test]
    fn a_stocked_board_answers_its_price_with_the_unit_the_kind_buys() {
        let millimetres = |value: i64| Length::from_micrometres(value * 1_000);
        let currency = Currency::new("RUB", 100).expect("a currency");
        let date = Date::new(2026, 11, 20).expect("a date");
        let system = crate::item::ExternalSystemId::new("erp").expect("a system");
        let price = Price::imported(Money::from_minor(320_000), currency, system.clone(), date);
        let props = BTreeMap::from([
            (code(1), PropertyValue::Length(millimetres(18))),
            (code(4), PropertyValue::Length(millimetres(2_800))),
            (code(5), PropertyValue::Length(millimetres(2_070))),
            (code(6), PropertyValue::Money(price.clone())),
        ]);
        let (_, kind) = registry();
        let id = ItemId::new(712, 34).expect("an item id");
        let directory = directory(item(id, 1, props), [kind]);
        let stock = directory.stock(directory.item(id).expect("the record")).expect("a stock block");
        let priced = stock.price.expect("the price the record carries");
        assert_eq!(priced.unit, PriceUnit::Sheet, "a sheet-material kind is priced by the sheet");
        assert_eq!(priced.value().minor(), 320_000);
        assert_eq!(priced.currency().code(), "RUB");
        assert_eq!(priced.price.source(), &PriceSource::imported(system));
        assert_eq!(priced.price.date(), Some(date));
        assert_eq!(directory.currency().map(Currency::code), Some("RUB"));
    }

    #[test]
    fn a_record_of_a_kind_that_is_not_a_sheet_is_not_a_board() {
        let props = BTreeMap::from([(code(1), PropertyValue::Length(Length::from_micrometres(2_000)))]);
        let fastener = Kind::new(
            KindCode::new(2).expect("a kind code"),
            slug("fastener"),
            "Fastener",
            [code(1)],
            [],
            [Trait::Piece, Trait::Bought],
        )
        .expect("a kind");
        let id = ItemId::new(712, 40).expect("an item id");
        let directory = directory(item(id, 2, props), [fastener]);
        assert!(directory.board(id).is_none(), "a bought piece is not a board");
        assert!(directory.banding(id).is_none(), "and not a band either");
    }

    #[test]
    fn a_record_answers_the_render_material_it_names_and_none_when_it_names_none() {
        let millimetres = |value: i64| Length::from_micrometres(value * 1_000);
        let props = || BTreeMap::from([(code(1), PropertyValue::Length(millimetres(18)))]);
        let (_, kind) = registry();
        let id = ItemId::new(712, 34).expect("an item id");
        let material = MaterialRef::new(7).expect("a material");

        let finish = MaterialRef::new(9).expect("a finish");
        let named = directory(
            item(id, 1, props()).with_appearance(model::Appearance::new(material, Some(finish))),
            [kind.clone()],
        );
        assert_eq!(named.material(id), Some(material), "the reference the record carries");
        assert_eq!(
            named.item(id).and_then(NomenclatureItem::render_finish),
            Some(finish),
            "and the finish its appearance names"
        );

        let bare = directory(item(id, 1, props()), [kind]);
        assert_eq!(bare.material(id), None, "a record that names no material answers none");
        assert_eq!(bare.material(ItemId::new(712, 99).expect("an item id")), None, "neither does an absent record");
    }

    #[test]
    fn a_sheet_without_a_declared_thickness_answers_nothing_rather_than_zero() {
        let (_, declared) = registry();
        // The same kind with nothing required: a package may declare a sheet whose thickness a
        // workshop fills in later, and the directory must answer `None` rather than a zero board.
        let kind = Kind::new(
            declared.code(),
            declared.slug().clone(),
            "Sheet material",
            [code(1), code(2), code(3), code(4), code(5), code(6)],
            [],
            [Trait::Sheet],
        )
        .expect("a kind");
        let id = ItemId::new(712, 34).expect("an item id");
        let directory = directory(item(id, 1, BTreeMap::new()), [kind]);
        assert!(directory.board(id).is_none(), "the caller keeps its own fallback");
    }

    #[test]
    fn a_record_without_a_model_draws_the_box_its_own_numbers_describe() {
        // A leg is three numbers and a bar is a length and a diameter, so the phantom is the box the
        // record's dimensions make and never a guess: the length runs along `+Z` (ADR 0267).
        let directory = crate::starter::default_catalogue().expect("the starter package");
        let leg = directory.item(ItemId::new(1, 301).expect("an item id")).expect("the leg");
        let box_ = directory.footprint(leg).expect("a leg has three numbers");
        assert_eq!(box_.max(), [millimetres(60), millimetres(50), millimetres(60)], "width, depth, length");
        assert_eq!(box_.min(), [Length::ZERO, Length::ZERO, Length::ZERO], "the record's zero corner is its own");
        let pipe = directory.item(ItemId::new(1, 104).expect("an item id")).expect("the pipe");
        let box_ = directory.footprint(pipe).expect("a bar has a length and a diameter");
        assert_eq!(box_.max(), [millimetres(25), millimetres(25), millimetres(2_000)], "a bar's section is round");
    }
    #[test]
    fn a_temporary_banding_id_packs_and_resolves_the_file_s_numbers() {
        // K21: an imported file's band that no catalogue record carries is a built-in record whose id
        // packs the thickness and width, so the card, the geometry and the order package resolve the
        // same numbers with no catalogue beside them.
        let mm = |value: i64| Length::from_micrometres(value * 1_000);
        let id = temporary_banding_id(mm(1), mm(16)).expect("a valid temporary band");
        assert!(id.is_built_in(), "the record belongs to the build");
        assert_eq!(temporary_banding(id), Some((mm(1), mm(16))));
        assert!(id != temporary_banding_id(mm(1), mm(22)).expect("another width"));
        let directory = Catalogue::default();
        let band = directory.banding(id).expect("a temporary band resolves with no catalogue");
        assert!(band.temporary, "and is named as temporary");
        assert_eq!(band.thickness, mm(1));
        assert_eq!(band.width, mm(16));
        assert!(band.name.contains("Temporary"), "the name says what it is: {}", band.name);
        assert!(temporary_banding_id(Length::ZERO, mm(16)).is_none(), "a zero thickness is no band");
        assert!(temporary_banding_id(mm(1001), mm(16)).is_none(), "past the document ceiling is no band");
        assert!(
            temporary_banding(ItemId::new(ItemId::BUILT_IN_PACKAGE, 5).expect("a plain board")).is_none(),
            "a plain board is not a temporary band"
        );
    }
}
