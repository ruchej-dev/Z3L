//! The semantic class: a six-digit `GG.TT.VV` identity, the trait set that carries behaviour, and
//! the registry that is the only assigner (ADR 0094).
//!
//! The code identifies and the traits decide: no algorithm compares a code with a literal outside a
//! test, it asks the row what the class is made of, how it is measured, which machining it admits,
//! where it may sit and which dimensions a gizmo may change. The rows are a constant table in this
//! crate, checked row for row against `docs/domain/classes.md` by a test; the inheritance rules are
//! checked by the same test rather than walked at run time, because every row states its complete
//! trait set, so a lookup is a binary search and a trait is a bit test.
//!
//! A **family** (`GG.00.00`) is a heading, not a class: it carries a slug and a label and no traits,
//! and it is never assigned to a node. A **type** (`GG.TT.00`) and a **variant** (`GG.TT.VV`) are
//! the classes a document may carry.

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};
use text::Message;
use thiserror::Error;

/// The largest class code: two digits for each of group, type and variant.
pub const CLASS_MAX_CODE: u32 = 999_999;

/// Why a class code or its text form is not usable.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ClassCodeError {
    /// The numeric code is outside the supported range.
    #[error("class {value} is outside the supported range 0 to {max}")]
    OutOfRange {
        /// The rejected code.
        value: u32,
        /// The largest supported code.
        max: u32,
    },
    /// The text form is not a valid code.
    #[error("class `{text}` is not a valid code")]
    Invalid {
        /// The rejected text.
        text: String,
    },
}

/// A semantic class code in the strict `GG.TT.VV` tree.
///
/// The value is the stored integer code, from `0` (unclassified) to [`ClassCode::MAX`]. The dotted
/// form is a presentation only: it is produced by [`fmt::Display`] and accepted by `FromStr`, never
/// stored. A zero suffix names the parent: `10.01.00` is the type, `10.00.00` the family.
///
/// A code is valid whether or not the registry knows it: the shape is a property of the digits, the
/// meaning arrives with the row (ADR 0094). An unknown code is kept on load and refused on
/// assignment ([`ClassCode::is_assignable`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, JsonSchema)]
pub struct ClassCode(u32);

impl ClassCode {
    /// The unclassified class, `000000`, the default of every node.
    pub const UNCLASSIFIED: Self = Self(0);

    /// The editor's placeholder product class, «изделие общего назначения» / general product.
    ///
    /// `product.create` assigns it when the caller names no class, so a product always carries
    /// one (ADR 0097); a test proves it is the `70.01` registry row with `level = Product`.
    pub const GENERAL_PRODUCT: Self = Self(700_100);

    /// The `vertical panel` row, «стойка» / upright, the class a post fills a niche with (ADR 0099).
    ///
    /// The fill tool is bound to the row, and the row's `fill` trait decides that a post takes the
    /// niche's height and depth. A test proves the constant still names that row.
    pub const VERTICAL_PANEL: Self = Self(101_000);

    /// The `horizontal panel` row, «горизонт» / horizontal, the class a shelf fills a niche with
    /// (ADR 0099).
    ///
    /// A shelf takes the niche's width and depth; the row's `fill` trait is the one statement of
    /// that rule.
    pub const HORIZONTAL_PANEL: Self = Self(101_100);
    /// The class code of a bent panel, «Гнутая панель» (`10.16`).
    pub const BENT_PANEL: Self = Self(101_600);

    /// The `back panel` row, «стенка» / back, the class a wall fills a niche with (ADR 0200).
    ///
    /// A wall takes the niche's width and height and stands in the frontal plane, so the row's
    /// `fill` trait is what makes the wall cell a way to fill a void rather than a typed board.
    pub const BACK_PANEL: Self = Self(101_200);

    /// The `hanging rail` row, «штанга» / hanging rail, the linear part a wardrobe hangs clothes
    /// from.
    ///
    /// The class exists so the inspector can find a rail and measure where it hangs; no command
    /// creates a fitting yet, so a rail is a body or a panel a caller classes by hand.
    pub const HANGING_RAIL: Self = Self(200_600);

    /// The `drawer front, made` row (`10.26`), «фасад ящика, свой».
    ///
    /// The inspector reads the row so a drawer front is measured against its drawer bay rather
    /// than the product's own front opening (X174).
    pub const DRAWER_FRONT_MADE: Self = Self(102_600);

    /// The `drawer front, bought` row (`10.27`), «фасад ящика, покупной».
    ///
    /// A bought drawer front closes the same bay as a made one (X174).
    pub const DRAWER_FRONT_BOUGHT: Self = Self(102_700);

    /// The largest assignable code.
    pub const MAX: Self = Self(CLASS_MAX_CODE);

    /// Builds a code from its numeric value, or `None` when the value is not a valid tree position.
    ///
    /// A valid code has a non-zero group and a variant only under a type. Zero is
    /// [`ClassCode::UNCLASSIFIED`].
    pub const fn from_code(code: u32) -> Option<Self> {
        if code == 0 {
            return Some(Self(0));
        }
        let group = code / 10_000;
        let type_ = (code / 100) % 100;
        let variant = code % 100;
        if code <= CLASS_MAX_CODE && group != 0 && (variant == 0 || type_ != 0) { Some(Self(code)) } else { None }
    }

    /// The numeric code without separators, the only stored form.
    pub const fn value(self) -> u32 {
        self.0
    }

    /// Whether the code is unclassified.
    pub const fn is_unclassified(self) -> bool {
        self.0 == 0
    }

    /// The parent code: the type without its variant, or the family without its type.
    pub const fn parent(self) -> Self {
        let variant = self.0 % 100;
        let type_ = (self.0 / 100) % 100;
        if variant != 0 {
            Self(self.0 - variant)
        } else if type_ != 0 {
            Self(self.0 - type_ * 100)
        } else {
            Self(0)
        }
    }

    /// Whether `ancestor` is the code itself or one of its ancestors.
    ///
    /// `000000` is a sentinel, not a family: it matches only unclassified codes, so a report can ask
    /// for "everything without a class" instead of matching the whole tree.
    pub fn is_ancestor_or_self(self, ancestor: Self) -> bool {
        if ancestor.is_unclassified() {
            return self.is_unclassified();
        }
        let mut current = self;
        loop {
            if current == ancestor {
                return true;
            }
            if current.is_unclassified() {
                return false;
            }
            current = current.parent();
        }
    }

    /// The registry row this code names, when the registry knows it.
    pub fn row(self) -> Option<&'static ClassRow> {
        let index = REGISTRY.binary_search_by_key(&self.0, |row| row.code).ok()?;
        REGISTRY.get(index)
    }

    /// Whether the registry knows the code.
    pub fn is_registered(self) -> bool {
        self.row().is_some()
    }

    /// Whether a node may carry the code: unclassified, or a registered class that has not been
    /// withdrawn.
    ///
    /// A family heading is never assigned, neither is a code the registry does not know, and a
    /// retired row still renders but is no longer assignable (ADR 0094). Assignment checks this;
    /// loading keeps the number instead, even when it is unknown or retired.
    pub fn is_assignable(self) -> bool {
        self.is_unclassified() || self.row().is_some_and(|row| row.is_assignable())
    }

    /// The trait set of the class, or `None` for an unclassified code, an unknown code or a family.
    pub fn traits(self) -> Option<TraitSet> {
        self.row()?.traits
    }

    /// Where a fitting of this class attaches; a class naming none is placed freely.
    pub fn attach(self) -> Attach {
        self.traits().map(TraitSet::attach).unwrap_or(Attach::Free)
    }

    /// Every contact surface the class admits: its declared set plus the surfaces its legacy mount
    /// and attach traits imply. Empty for an unclassified or free class.
    pub fn contact(self) -> ContactSet {
        self.traits().map(TraitSet::contact).unwrap_or(ContactSet::NONE)
    }

    /// Whether the class plays the product role: `level = Product` (ADR 0097).
    ///
    /// The role is a trait and not a code range, so an export reader asks this question without
    /// knowing our digits.
    pub fn is_product_class(self) -> bool {
        self.traits().is_some_and(|traits| traits.level() == Level::Product)
    }

    /// The label pair of the class, or `None` when the registry does not know the code.
    pub fn label(self) -> Option<Message> {
        self.row().map(|row| row.label)
    }

    /// The mnemonic slug of the class, or `None` when the registry does not know the code.
    pub fn slug(self) -> Option<&'static str> {
        self.row().map(|row| row.slug)
    }

    /// Whether an object of this class may sit in or on `host` (ADR 0094).
    ///
    /// An unknown code has no host rule and claims nothing, so an insertion into it is refused.
    pub fn is_hosted_in(self, host: Self) -> bool {
        self.row().is_some_and(|row| row.hosts.iter().any(|prefix| prefix.covers(host)))
    }
}

impl fmt::Display for ClassCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let group = self.0 / 10_000;
        let type_ = (self.0 / 100) % 100;
        let variant = self.0 % 100;
        if variant != 0 {
            write!(formatter, "{group}.{:02}.{:02}", type_, variant)
        } else if type_ != 0 {
            write!(formatter, "{group}.{:02}", type_)
        } else {
            write!(formatter, "{group}")
        }
    }
}

impl FromStr for ClassCode {
    type Err = ClassCodeError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        let invalid = || ClassCodeError::Invalid { text: text.to_owned() };
        if text.is_empty() {
            return Err(invalid());
        }
        if !text.contains('.') {
            let raw = text.parse::<u32>().map_err(|_| invalid())?;
            // One or two digits name a family, the display form of a family code; a longer run is a
            // raw integer code. Both round-trip through [`fmt::Display`].
            let code = if text.len() <= 2 { raw * 10_000 } else { raw };
            return ClassCode::from_code(code).ok_or(ClassCodeError::OutOfRange { value: code, max: CLASS_MAX_CODE });
        }
        let mut parts = text.split('.');
        let group_text = parts.next().ok_or_else(invalid)?;
        let type_text = parts.next();
        let variant_text = parts.next();
        if parts.next().is_some() {
            return Err(invalid());
        }
        let parse_part = |part: &str, digits: usize| -> Result<u32, ClassCodeError> {
            if part.is_empty() || part.len() > digits || !part.chars().all(|c| c.is_ascii_digit()) {
                return Err(invalid());
            }
            let mut value = 0u32;
            for c in part.chars() {
                value = value * 10 + u32::from(c as u8 - b'0');
            }
            Ok(value)
        };
        let group = parse_part(group_text, 2)?;
        if group == 0 {
            return Err(invalid());
        }
        let type_ = match type_text {
            Some(part) => parse_part(part, 2)?,
            None => 0,
        };
        let variant = match variant_text {
            Some(part) => parse_part(part, 2)?,
            None => 0,
        };
        let code = group * 10_000 + type_ * 100 + variant;
        ClassCode::from_code(code).ok_or(ClassCodeError::OutOfRange { value: code, max: CLASS_MAX_CODE })
    }
}

impl Serialize for ClassCode {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_u32(self.0)
    }
}

impl<'de> Deserialize<'de> for ClassCode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let code = u32::deserialize(deserializer)?;
        ClassCode::from_code(code).ok_or_else(|| {
            de::Error::custom(format_args!("class {code} is outside the supported range 0 to {CLASS_MAX_CODE}"))
        })
    }
}

/// Where an object comes from: a nesting plan, a length cut, a purchase order, or the workshop's own
/// assembly (ADR 0217).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Supply {
    /// Cut from a sheet and nested.
    MadeFromSheet,
    /// Cut to length from linear stock.
    MadeFromLinear,
    /// Bought as a piece.
    BuyPiece,
    /// Assembled from a recipe by the shop, and counted once.
    MadeInShop,
}

impl Supply {
    /// The measure the supply implies when a class does not override it.
    pub const fn measure(self) -> Measure {
        match self {
            Self::MadeFromSheet => Measure::Area,
            Self::MadeFromLinear => Measure::Length,
            Self::BuyPiece | Self::MadeInShop => Measure::Count,
        }
    }

    /// The nesting the supply implies when a class does not override it.
    pub const fn nesting(self) -> Nesting {
        match self {
            Self::MadeFromSheet => Nesting::Member,
            Self::MadeFromLinear | Self::BuyPiece | Self::MadeInShop => Nesting::Never,
        }
    }

    const fn bits(self) -> u32 {
        match self {
            Self::MadeFromSheet => 0,
            Self::MadeFromLinear => 1,
            Self::BuyPiece => 2,
            Self::MadeInShop => 3,
        }
    }

    const fn from_bits(bits: u32) -> Self {
        match bits {
            0 => Self::MadeFromSheet,
            1 => Self::MadeFromLinear,
            2 => Self::BuyPiece,
            _ => Self::MadeInShop,
        }
    }
}

/// The unit of a report line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Measure {
    /// Square metres of sheet.
    Area,
    /// Linear metres of stock.
    Length,
    /// Pieces.
    Count,
}

impl Measure {
    const fn bits(self) -> u32 {
        match self {
            Self::Area => 0,
            Self::Length => 1,
            Self::Count => 2,
        }
    }

    const fn from_bits(bits: u32) -> Self {
        match bits {
            0 => Self::Area,
            1 => Self::Length,
            _ => Self::Count,
        }
    }
}

/// Whether a cutting plan owns the object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Nesting {
    /// Nested on a sheet.
    Member,
    /// Never nested.
    Never,
}

impl Nesting {
    const fn bits(self) -> u32 {
        match self {
            Self::Member => 0,
            Self::Never => 1,
        }
    }

    const fn from_bits(bits: u32) -> Self {
        match bits {
            0 => Self::Member,
            _ => Self::Never,
        }
    }
}

/// Which dimensions a gizmo may change and which resize commands are offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Extent {
    /// Every size.
    Free,
    /// The length only.
    LengthOnly,
    /// Not resized at all.
    None,
}

impl Extent {
    const fn bits(self) -> u32 {
        match self {
            Self::Free => 0,
            Self::LengthOnly => 1,
            Self::None => 2,
        }
    }

    const fn from_bits(bits: u32) -> Self {
        match bits {
            0 => Self::Free,
            1 => Self::LengthOnly,
            _ => Self::None,
        }
    }
}

/// Report grouping and the tree presentation: what kind of thing the class is.
///
/// `Level` never marks a component; a container carrying a class is a component (ADR 0034).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    /// A whole piece.
    Product,
    /// A bought or assembled part of a product.
    Component,
    /// A part cut or bought for a product.
    Part,
    /// A fitting mounted on one.
    Fitting,
}

impl Level {
    const fn bits(self) -> u32 {
        match self {
            Self::Product => 0,
            Self::Component => 1,
            Self::Part => 2,
            Self::Fitting => 3,
        }
    }

    const fn from_bits(bits: u32) -> Self {
        match bits {
            0 => Self::Product,
            1 => Self::Component,
            2 => Self::Part,
            _ => Self::Fitting,
        }
    }
}

/// Whether the object closes an opening, and therefore has gaps and a facade report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Opening {
    /// The object closes an opening.
    Closes,
}

impl Opening {
    const fn bits(self) -> u32 {
        match self {
            Self::Closes => 1,
        }
    }

    const fn from_bits(bits: u32) -> Option<Self> {
        match bits {
            0 => None,
            _ => Some(Self::Closes),
        }
    }
}

/// Where a product stands: on the floor or hung (ADR 0097).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mount {
    /// Stands on the floor.
    Floor,
    /// Hung on a wall.
    Wall,
}

impl Mount {
    /// Where the mount puts the piece, said in words for someone choosing a class.
    ///
    /// The sentence reports the rule the class carries; the height above the floor stays the
    /// maker's placement (ADR 0100), so this describes the position and never sets one.
    pub const fn label(self) -> Message {
        match self {
            Self::Floor => Message::MountFloor,
            Self::Wall => Message::MountWall,
        }
    }

    const fn bits(self) -> u32 {
        match self {
            Self::Floor => 1,
            Self::Wall => 2,
        }
    }

    const fn from_bits(bits: u32) -> Option<Self> {
        match bits {
            0 => None,
            1 => Some(Self::Floor),
            _ => Some(Self::Wall),
        }
    }
}

/// Which axis pair a part takes from a free box when it fills a void (ADR 0097).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fill {
    /// Height and depth, the post-like fill.
    HeightAndDepth,
    /// Width and depth, the shelf-like fill.
    WidthAndDepth,
    /// Width and height, the wall-like fill: the board stands in the frontal plane (ADR 0200).
    WidthAndHeight,
}

impl Fill {
    const fn bits(self) -> u32 {
        match self {
            Self::HeightAndDepth => 1,
            Self::WidthAndDepth => 2,
            Self::WidthAndHeight => 3,
        }
    }

    const fn from_bits(bits: u32) -> Option<Self> {
        match bits {
            0 => None,
            1 => Some(Self::HeightAndDepth),
            2 => Some(Self::WidthAndDepth),
            _ => Some(Self::WidthAndHeight),
        }
    }
}

/// How a fitting attaches to the surface it is placed on (O31).
///
/// The rule belongs to the class, never to the record: two things that attach differently are two
/// classes (ADR 0094). A class that names none stays [`Attach::Free`], so a workshop's own row is
/// never blocked by a missing trait.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Attach {
    /// A panel's face: the fitting clings to it and slides along it.
    Face,
    /// A panel's edge (a торце), for an inset foot and an edge handle.
    Edge,
    /// An opening: a rail spans between the niche's two side walls.
    Niche,
    /// A panel's underside, for a runner hung under a drawer.
    Underside,
    /// No attachment: the fitting follows the pointer freely.
    Free,
}

impl Attach {
    /// The word a card and a refusal use for this surface.
    pub const fn label(self) -> Message {
        match self {
            Self::Face => Message::AttachFace,
            Self::Edge => Message::AttachEdge,
            Self::Niche => Message::AttachNiche,
            Self::Underside => Message::AttachUnderside,
            Self::Free => Message::AttachFree,
        }
    }

    const fn bits(self) -> u32 {
        match self {
            Self::Face => 1,
            Self::Edge => 2,
            Self::Niche => 3,
            Self::Underside => 4,
            Self::Free => 0,
        }
    }

    const fn from_bits(bits: u32) -> Self {
        match bits {
            1 => Self::Face,
            2 => Self::Edge,
            3 => Self::Niche,
            4 => Self::Underside,
            _ => Self::Free,
        }
    }
}

/// One contact surface an object or fitting may stand on or cling to (T22, ADR 0361).
///
/// A class names the surfaces it may rest against: a chair stands on the floor, a pendant hangs
/// from the ceiling or a permitted panel underside, a sink sits on a worktop, a handle clings to a
/// facade face. A class whose contact set is empty is placed freely.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Contact {
    /// The floor plane, or a product standing on it.
    Floor,
    /// A wall plane.
    Wall,
    /// A ceiling plane, or a piece hanging from one.
    Ceiling,
    /// The underside of a panel, for a runner or a pendant.
    Underside,
    /// The top of a horizontal support: a worktop, a shelf, a table.
    Surface,
    /// A panel's face, for a fitting clinging to it.
    Face,
    /// A panel's edge.
    Edge,
    /// A niche between two walls.
    Niche,
}

impl Contact {
    /// Every surface, in the order the documentation lists them.
    pub const ALL: [Self; 8] =
        [Self::Floor, Self::Wall, Self::Ceiling, Self::Underside, Self::Surface, Self::Face, Self::Edge, Self::Niche];

    const fn bit(self) -> u8 {
        1 << (self as u8)
    }

    /// The word a refusal uses for this surface.
    pub const fn label(self) -> Message {
        match self {
            Self::Floor => Message::ContactFloor,
            Self::Wall => Message::ContactWall,
            Self::Ceiling => Message::ContactCeiling,
            Self::Underside => Message::AttachUnderside,
            Self::Surface => Message::ContactSurface,
            Self::Face => Message::AttachFace,
            Self::Edge => Message::AttachEdge,
            Self::Niche => Message::AttachNiche,
        }
    }
}

/// The set of contact surfaces a class admits, as one byte.
///
/// The set is a set and not one value: a pendant may hang from the ceiling **or** a permitted panel
/// underside, and a vase may stand on a floor or a tabletop. An empty set is a class with no
/// placement rule, which stays free everywhere.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ContactSet(u8);

impl ContactSet {
    /// No contact rule: the class is placed freely.
    pub const NONE: Self = Self(0);
    /// The floor plane.
    pub const FLOOR: Self = Self(Contact::Floor.bit());
    /// A wall plane.
    pub const WALL: Self = Self(Contact::Wall.bit());
    /// A ceiling plane.
    pub const CEILING: Self = Self(Contact::Ceiling.bit());
    /// A panel's underside.
    pub const UNDERSIDE: Self = Self(Contact::Underside.bit());
    /// The top of a horizontal support.
    pub const SURFACE: Self = Self(Contact::Surface.bit());
    /// A panel's face.
    pub const FACE: Self = Self(Contact::Face.bit());
    /// A panel's edge.
    pub const EDGE: Self = Self(Contact::Edge.bit());
    /// A niche between two walls.
    pub const NICHE: Self = Self(Contact::Niche.bit());

    /// Builds a set from the surfaces it contains.
    pub const fn of(contacts: &[Contact]) -> Self {
        let mut bits = 0u8;
        let mut index = 0;
        while index < contacts.len() {
            bits |= contacts[index].bit();
            index += 1;
        }
        Self(bits)
    }

    /// Whether the set admits `contact`.
    pub const fn contains(self, contact: Contact) -> bool {
        self.0 & contact.bit() != 0
    }

    /// The union of two sets.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether the set names no surface: a free class.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// How many surfaces the set admits.
    pub const fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    /// The admitted surfaces, in [`Contact::ALL`] order.
    pub fn iter(self) -> impl Iterator<Item = Contact> {
        Contact::ALL.into_iter().filter(move |contact| self.contains(*contact))
    }

    /// The surfaces a mount trait implies.
    pub const fn of_mount(mount: Option<Mount>) -> Self {
        match mount {
            Some(Mount::Floor) => Self::FLOOR,
            Some(Mount::Wall) => Self::WALL,
            None => Self::NONE,
        }
    }

    /// The surface an attach trait implies.
    pub const fn of_attach(attach: Attach) -> Self {
        match attach {
            Attach::Face => Self::FACE,
            Attach::Edge => Self::EDGE,
            Attach::Niche => Self::NICHE,
            Attach::Underside => Self::UNDERSIDE,
            Attach::Free => Self::NONE,
        }
    }

    /// Whether the contact keeps the object in its horizontal plane and refuses vertical travel.
    ///
    /// A class whose whole contact set stands on horizontal supports — the floor, a ceiling, an
    /// underside, a tabletop — slides in that plane and keeps its height. A wall-hung piece, a
    /// fitting on a face or a free class travels on all three axes.
    pub const fn keeps_height(self) -> bool {
        let horizontal = Self::FLOOR.0 | Self::CEILING.0 | Self::UNDERSIDE.0 | Self::SURFACE.0;
        self.0 != 0 && (self.0 & !horizontal) == 0
    }
}

/// One kind of machining a class admits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Operation {
    /// A shaped outline.
    Contour,
    /// Edge banding on an outline edge.
    EdgeBand,
    /// Drilled holes.
    Holes,
    /// Milled grooves.
    Grooves,
    /// A hinge cup bore.
    CupBore,
    /// A hinge mounting pattern.
    MountPattern,
    /// A sink or hob cutout.
    Cutout,
}

impl Operation {
    /// Every operation, in the order the documentation lists them.
    pub const ALL: [Self; 7] =
        [Self::Contour, Self::EdgeBand, Self::Holes, Self::Grooves, Self::CupBore, Self::MountPattern, Self::Cutout];

    const fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// The set of machining operations a class admits, as a bit mask.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct OperationSet(u8);

impl OperationSet {
    /// No machining at all.
    pub const NONE: Self = Self(0);

    /// Every operation.
    pub const ALL: Self = Self((1 << Operation::ALL.len()) - 1);

    /// Builds a set from the operations it contains.
    pub const fn of(operations: &[Operation]) -> Self {
        let mut bits = 0u8;
        let mut index = 0;
        while index < operations.len() {
            bits |= operations[index].bit();
            index += 1;
        }
        Self(bits)
    }

    /// Whether the set admits `operation`.
    pub const fn contains(self, operation: Operation) -> bool {
        self.0 & operation.bit() != 0
    }

    /// Whether the set admits no machining.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// How many operations the set admits.
    pub const fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    /// The admitted operations, in [`Operation::ALL`] order.
    pub fn iter(self) -> impl Iterator<Item = Operation> {
        Operation::ALL.into_iter().filter(move |operation| self.contains(*operation))
    }
}

/// The leading digits of a code, the way `host` names the classes an object may sit in.
///
/// `10` covers every class of the case, `10.2` every facade and `10.20` exactly one class, so the rule
/// keeps its prefix shape instead of listing every member (ADR 0094). A prefix never names a
/// document value; it is the registry's way of writing a set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ClassPrefix {
    value: u32,
    digits: u8,
}

impl ClassPrefix {
    /// Builds a prefix from the digits it holds, `digits` wide, without separators.
    ///
    /// `10` is `of(10, 2)`, `10.2` is `of(102, 3)` and `10.01.01` is `of(100101, 6)`. The registry
    /// test rejects a prefix outside `2..=6` digits or wider than its value.
    pub const fn of(value: u32, digits: u8) -> Self {
        Self { value, digits }
    }

    /// The digits without separators.
    pub const fn value(self) -> u32 {
        self.value
    }

    /// How many digits the prefix holds.
    pub const fn digits(self) -> u8 {
        self.digits
    }

    /// Whether the prefix covers `code`.
    pub const fn covers(self, code: ClassCode) -> bool {
        let divisor = match self.digits {
            2 => 10_000,
            3 => 1_000,
            4 => 100,
            5 => 10,
            _ => 1,
        };
        self.value == code.value() / divisor
    }
}

impl fmt::Display for ClassPrefix {
    /// Writes the digits the way the registry table does: `10`, `10.2`, `10.01.03`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        use std::fmt::Write as _;
        let padded = format!("{:0>width$}", self.value, width = usize::from(self.digits));
        for (index, digit) in padded.chars().enumerate() {
            if index > 0 && index % 2 == 0 {
                formatter.write_str(".")?;
            }
            formatter.write_char(digit)?;
        }
        Ok(())
    }
}

/// The behaviour of a class, packed into one bit mask.
///
/// A row states its complete set, so a lookup is a shift and a test rather than a walk up the
/// inheritance chain; the registry test checks that every variant agrees with its type instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TraitSet(u32);

/// Where the supply occupies the mask.
const SUPPLY_SHIFT: u32 = 0;
/// Where the measure occupies the mask.
const MEASURE_SHIFT: u32 = 2;
/// Where the nesting occupies the mask.
const NESTING_SHIFT: u32 = 4;
/// Where the extent occupies the mask.
const EXTENT_SHIFT: u32 = 5;
/// Where the level occupies the mask.
const LEVEL_SHIFT: u32 = 7;
/// Where the opening occupies the mask.
const OPENING_SHIFT: u32 = 9;
/// Where the mount occupies the mask.
const MOUNT_SHIFT: u32 = 10;
/// Where the fill occupies the mask.
const FILL_SHIFT: u32 = 12;
/// Where the operation set occupies the mask.
const OPERATIONS_SHIFT: u32 = 14;
/// Where the attachment surface occupies the mask.
const ATTACH_SHIFT: u32 = 21;
/// Where the contact-surface set occupies the mask (eight bits, one per [`Contact`]).
const CONTACT_SHIFT: u32 = 24;

impl TraitSet {
    /// Builds a trait set from its values.
    ///
    /// `opening`, `mount` and `fill` are absent when the class does not have the trait. One argument
    /// per trait keeps a registry row as readable as the document's column order; a struct literal
    /// would repeat nine field names in sixty-five rows.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        supply: Supply,
        measure: Measure,
        nesting: Nesting,
        extent: Extent,
        level: Level,
        opening: Option<Opening>,
        mount: Option<Mount>,
        fill: Option<Fill>,
        operations: OperationSet,
    ) -> Self {
        let opening = match opening {
            Some(opening) => opening.bits(),
            None => 0,
        };
        let mount = match mount {
            Some(mount) => mount.bits(),
            None => 0,
        };
        let fill = match fill {
            Some(fill) => fill.bits(),
            None => 0,
        };
        Self(
            (supply.bits() << SUPPLY_SHIFT)
                | (measure.bits() << MEASURE_SHIFT)
                | (nesting.bits() << NESTING_SHIFT)
                | (extent.bits() << EXTENT_SHIFT)
                | (level.bits() << LEVEL_SHIFT)
                | (opening << OPENING_SHIFT)
                | (mount << MOUNT_SHIFT)
                | (fill << FILL_SHIFT)
                | ((operations.0 as u32) << OPERATIONS_SHIFT),
        )
    }

    /// Where the object comes from.
    pub const fn supply(self) -> Supply {
        Supply::from_bits(self.field(SUPPLY_SHIFT, 0b11))
    }

    /// The unit of its report line.
    pub const fn measure(self) -> Measure {
        Measure::from_bits(self.field(MEASURE_SHIFT, 0b11))
    }

    /// Whether a cutting plan owns it.
    pub const fn nesting(self) -> Nesting {
        Nesting::from_bits(self.field(NESTING_SHIFT, 0b1))
    }

    /// Which dimensions a gizmo may change.
    pub const fn extent(self) -> Extent {
        Extent::from_bits(self.field(EXTENT_SHIFT, 0b11))
    }

    /// What kind of thing it is, for report grouping.
    pub const fn level(self) -> Level {
        Level::from_bits(self.field(LEVEL_SHIFT, 0b11))
    }

    /// Whether it closes an opening.
    pub const fn opening(self) -> Option<Opening> {
        Opening::from_bits(self.field(OPENING_SHIFT, 0b1))
    }

    /// Where the product stands, when it is a product.
    pub const fn mount(self) -> Option<Mount> {
        Mount::from_bits(self.field(MOUNT_SHIFT, 0b11))
    }

    /// Which axis pair it takes from a void, when it fills one.
    pub const fn fill(self) -> Option<Fill> {
        Fill::from_bits(self.field(FILL_SHIFT, 0b11))
    }

    /// The machining it admits.
    pub const fn operations(self) -> OperationSet {
        OperationSet(((self.0 >> OPERATIONS_SHIFT) & 0b111_1111) as u8)
    }

    /// The same traits with the surface a fitting attaches to.
    pub const fn attaching(self, attach: Attach) -> Self {
        let cleared = self.0 & !(0b111 << ATTACH_SHIFT);
        Self(cleared | (attach.bits() << ATTACH_SHIFT))
    }

    /// Where a fitting attaches; [`Attach::Free`] when the class names none.
    pub const fn attach(self) -> Attach {
        Attach::from_bits(self.field(ATTACH_SHIFT, 0b111))
    }

    /// The same traits with the contact surfaces a class admits.
    pub const fn contacting(self, contacts: ContactSet) -> Self {
        let cleared = self.0 & !(0xFF << CONTACT_SHIFT);
        Self(cleared | ((contacts.0 as u32) << CONTACT_SHIFT))
    }

    /// The contact surfaces the row itself declares, before the legacy mount and attach traits are
    /// folded in.
    pub const fn declared_contact(self) -> ContactSet {
        ContactSet(((self.0 >> CONTACT_SHIFT) & 0xFF) as u8)
    }

    /// Every surface the class may stand on or cling to: the declared contact set together with
    /// the surfaces its legacy `mount` and `attach` traits imply. Empty when it is placed freely.
    pub fn contact(self) -> ContactSet {
        let mut contacts = self.declared_contact();
        if let Some(mount) = self.mount() {
            contacts = contacts.union(ContactSet::of_mount(Some(mount)));
        }
        contacts.union(ContactSet::of_attach(self.attach()))
    }

    /// One packed field, masked to its width.
    const fn field(self, shift: u32, mask: u32) -> u32 {
        (self.0 >> shift) & mask
    }
}

/// One row of the class registry.
///
/// A family row has no traits; a class row has them. The code is the raw six-digit value and the
/// registry test proves every row is a valid [`ClassCode`], because a constant table cannot return
/// an error the way a constructor does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClassRow {
    code: u32,
    slug: &'static str,
    label: Message,
    traits: Option<TraitSet>,
    hosts: &'static [ClassPrefix],
    aliases: &'static [&'static str],
    retired: bool,
}

impl ClassRow {
    /// A family heading: a code, a slug and a label, and no traits.
    pub const fn family(code: u32, slug: &'static str, label: Message) -> Self {
        Self { code, slug, label, traits: None, hosts: &[], aliases: &[], retired: false }
    }

    /// One assignable class, with its complete trait set and the classes it may sit in.
    pub const fn class(
        code: u32,
        slug: &'static str,
        label: Message,
        traits: TraitSet,
        hosts: &'static [ClassPrefix],
    ) -> Self {
        Self { code, slug, label, traits: Some(traits), hosts, aliases: &[], retired: false }
    }

    /// The same row with search synonyms, which the picker matches but a document never stores.
    pub const fn with_aliases(mut self, aliases: &'static [&'static str]) -> Self {
        self.aliases = aliases;
        self
    }

    /// The same row withdrawn: it still resolves and renders, but it cannot be assigned again.
    pub const fn retired(mut self) -> Self {
        self.retired = true;
        self
    }

    /// The six-digit code.
    pub const fn code(self) -> u32 {
        self.code
    }

    /// The mnemonic slug: for people, export tables and search, never compared and never stored.
    pub const fn slug(self) -> &'static str {
        self.slug
    }

    /// The label pair the interface draws; the [`Message`] variant is the translation key.
    pub const fn label(self) -> Message {
        self.label
    }

    /// The complete trait set, or `None` for a family heading.
    pub const fn traits(self) -> Option<TraitSet> {
        self.traits
    }

    /// The classes an object of this class may sit in or on, written as code prefixes.
    pub const fn hosts(self) -> &'static [ClassPrefix] {
        self.hosts
    }

    /// Search synonyms a person may type instead of the label: `shelf` for a horizontal panel.
    ///
    /// They are searched, never displayed and never stored in a document: the slug is the stable
    /// mnemonic, the alias is only a second word for the same class.
    pub const fn aliases(self) -> &'static [&'static str] {
        self.aliases
    }

    /// Whether the row is a family heading rather than a class.
    pub const fn is_family(self) -> bool {
        self.traits.is_none()
    }

    /// Whether the row is a class rather than a family heading.
    pub const fn is_class(self) -> bool {
        self.traits.is_some()
    }

    /// Whether the row is withdrawn: still resolvable, no longer assignable.
    pub const fn is_retired(self) -> bool {
        self.retired
    }

    /// Whether a node may carry this row: a class that has not been withdrawn.
    pub const fn is_assignable(self) -> bool {
        self.is_class() && !self.retired
    }

    /// The parent code, one level up.
    pub fn parent(self) -> Option<ClassCode> {
        ClassCode::from_code(self.code).map(ClassCode::parent)
    }
}

/// Builds one row's trait set in the column order of the document table.
#[allow(clippy::too_many_arguments)]
const fn traits(
    level: Level,
    supply: Supply,
    measure: Measure,
    nesting: Nesting,
    extent: Extent,
    operations: &[Operation],
    opening: Option<Opening>,
    mount: Option<Mount>,
    fill: Option<Fill>,
) -> TraitSet {
    TraitSet::new(supply, measure, nesting, extent, level, opening, mount, fill, OperationSet::of(operations))
}

/// Every registry row, families and classes together, ascending by code.
///
/// The table is the registry's content for version 1: a test compares it with
/// `docs/domain/classes.md` row for row, so the prose cannot drift from what the program knows. A
/// code is append-only and immortal once shipped; a change to an existing row's traits is a
/// behaviour change and needs its own record (ADR 0094). The group digits carry the order of the
/// work — the case is `10` and the seat is `80` (ADR 0145) — so the table reads as the work order.
const REGISTRY: &[ClassRow] = &[
    // 10 — the case
    ClassRow::family(100_000, "case", Message::ClassFamilyCase).with_aliases(&["storage", "хранение"]),
    ClassRow::class(
        100_100,
        "cabinet",
        Message::ClassCabinet,
        traits(
            Level::Product,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            None,
            Some(Mount::Floor),
            None,
        ),
        &[],
    ),
    ClassRow::class(
        100_101,
        "base-cabinet",
        Message::ClassBaseCabinet,
        traits(
            Level::Product,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            None,
            Some(Mount::Floor),
            None,
        ),
        &[],
    )
    .with_aliases(&["nightstand", "chest", "тумба", "комод"]),
    ClassRow::class(
        100_102,
        "wall-cabinet",
        Message::ClassWallCabinet,
        traits(
            Level::Product,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            None,
            Some(Mount::Wall),
            None,
        ),
        &[],
    ),
    ClassRow::class(
        100_103,
        "tall-cabinet",
        Message::ClassTallCabinet,
        traits(
            Level::Product,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            None,
            Some(Mount::Floor),
            None,
        ),
        &[],
    )
    .with_aliases(&["wardrobe", "гардероб"]),
    ClassRow::class(
        101_000,
        "vertical-panel",
        Message::ClassVerticalPanel,
        traits(
            Level::Part,
            Supply::MadeFromSheet,
            Measure::Area,
            Nesting::Member,
            Extent::Free,
            &[Operation::Contour, Operation::EdgeBand, Operation::Cutout],
            None,
            None,
            Some(Fill::HeightAndDepth),
        ),
        &[ClassPrefix::of(1001, 4)],
    )
    .with_aliases(&["side", "side panel", "боковина", "перегородка", "стойка"]),
    ClassRow::class(
        101_100,
        "horizontal-panel",
        Message::ClassHorizontalPanel,
        traits(
            Level::Part,
            Supply::MadeFromSheet,
            Measure::Area,
            Nesting::Member,
            Extent::Free,
            &[Operation::Contour, Operation::EdgeBand, Operation::Cutout],
            None,
            None,
            Some(Fill::WidthAndDepth),
        ),
        &[ClassPrefix::of(1001, 4)],
    )
    .with_aliases(&["shelf", "bottom", "top", "полка", "полочка", "днище", "крыша"]),
    ClassRow::class(
        101_200,
        "back-panel",
        Message::ClassBackPanel,
        traits(
            Level::Part,
            Supply::MadeFromSheet,
            Measure::Area,
            Nesting::Member,
            Extent::Free,
            &[Operation::Contour, Operation::Cutout],
            None,
            None,
            Some(Fill::WidthAndHeight),
        ),
        &[ClassPrefix::of(1001, 4)],
    )
    .with_aliases(&["wall", "back", "стенка", "задняя стенка"]),
    ClassRow::class(
        101_300,
        "drawer-box-part",
        Message::ClassDrawerBoxPart,
        traits(
            Level::Part,
            Supply::MadeFromSheet,
            Measure::Area,
            Nesting::Member,
            Extent::Free,
            &[Operation::Contour, Operation::EdgeBand, Operation::Cutout],
            None,
            None,
            None,
        ),
        &[ClassPrefix::of(1030, 4)],
    )
    .with_aliases(&[
        "drawer side",
        "drawer bottom",
        "drawer back",
        "боковина ящика",
        "дно ящика",
        "задняя стенка ящика",
    ]),
    ClassRow::class(
        101_400,
        "glass-shelf",
        Message::ClassGlassShelf,
        traits(
            Level::Part,
            Supply::BuyPiece,
            Measure::Area,
            Nesting::Never,
            Extent::Free,
            &[Operation::Contour, Operation::Cutout],
            None,
            None,
            Some(Fill::WidthAndDepth),
        ),
        &[ClassPrefix::of(1001, 4)],
    ),
    ClassRow::class(
        101_500,
        "tamburat-panel",
        Message::ClassTamburatPanel,
        traits(
            Level::Part,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[Operation::Contour, Operation::EdgeBand, Operation::Cutout],
            None,
            None,
            None,
        ),
        &[ClassPrefix::of(1001, 4)],
    ),
    ClassRow::class(
        101_600,
        "bent-panel",
        Message::ClassBentPanel,
        traits(
            Level::Part,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[Operation::Contour, Operation::EdgeBand, Operation::Cutout],
            None,
            None,
            None,
        ),
        &[ClassPrefix::of(1001, 4)],
    ),
    ClassRow::class(
        102_000,
        "hinged-door-made",
        Message::ClassHingedDoorMade,
        traits(
            Level::Component,
            Supply::MadeFromSheet,
            Measure::Area,
            Nesting::Member,
            Extent::Free,
            &[Operation::Contour, Operation::EdgeBand, Operation::CupBore, Operation::MountPattern],
            Some(Opening::Closes),
            None,
            None,
        ),
        &[ClassPrefix::of(1001, 4)],
    ),
    ClassRow::class(
        102_100,
        "hinged-door-bought",
        Message::ClassHingedDoorBought,
        traits(
            Level::Component,
            Supply::BuyPiece,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            Some(Opening::Closes),
            None,
            None,
        ),
        &[ClassPrefix::of(1001, 4)],
    ),
    ClassRow::class(
        102_200,
        "sliding-door-made",
        Message::ClassSlidingDoorMade,
        traits(
            Level::Component,
            Supply::MadeFromSheet,
            Measure::Area,
            Nesting::Member,
            Extent::Free,
            &[Operation::Contour, Operation::EdgeBand, Operation::Grooves],
            Some(Opening::Closes),
            None,
            None,
        ),
        &[ClassPrefix::of(1001, 4)],
    ),
    ClassRow::class(
        102_300,
        "sliding-door-bought",
        Message::ClassSlidingDoorBought,
        traits(
            Level::Component,
            Supply::BuyPiece,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            Some(Opening::Closes),
            None,
            None,
        ),
        &[ClassPrefix::of(1001, 4)],
    ),
    ClassRow::class(
        102_400,
        "lift-up-made",
        Message::ClassLiftUpMade,
        traits(
            Level::Component,
            Supply::MadeFromSheet,
            Measure::Area,
            Nesting::Member,
            Extent::Free,
            &[Operation::Contour, Operation::EdgeBand, Operation::MountPattern],
            Some(Opening::Closes),
            None,
            None,
        ),
        &[ClassPrefix::of(1001, 4)],
    ),
    ClassRow::class(
        102_500,
        "lift-up-bought",
        Message::ClassLiftUpBought,
        traits(
            Level::Component,
            Supply::BuyPiece,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            Some(Opening::Closes),
            None,
            None,
        ),
        &[ClassPrefix::of(1001, 4)],
    ),
    ClassRow::class(
        102_600,
        "drawer-front-made",
        Message::ClassDrawerFrontMade,
        traits(
            Level::Component,
            Supply::MadeFromSheet,
            Measure::Area,
            Nesting::Member,
            Extent::Free,
            &[Operation::Contour, Operation::EdgeBand, Operation::MountPattern],
            Some(Opening::Closes),
            None,
            None,
        ),
        &[ClassPrefix::of(1001, 4)],
    ),
    ClassRow::class(
        102_700,
        "drawer-front-bought",
        Message::ClassDrawerFrontBought,
        traits(
            Level::Component,
            Supply::BuyPiece,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            Some(Opening::Closes),
            None,
            None,
        ),
        &[ClassPrefix::of(1001, 4)],
    ),
    ClassRow::class(
        103_000,
        "drawer-made",
        Message::ClassDrawerMade,
        traits(
            Level::Component,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            None,
            None,
            None,
        ),
        &[ClassPrefix::of(1001, 4)],
    ),
    ClassRow::class(
        103_100,
        "drawer-bought",
        Message::ClassDrawerBought,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None),
        &[ClassPrefix::of(1001, 4)],
    ),
    // 20 — boards-trim
    ClassRow::family(200_000, "boards-trim", Message::ClassFamilyBoardsTrim),
    ClassRow::class(
        200_100,
        "worktop",
        Message::ClassWorktop,
        traits(
            Level::Part,
            Supply::MadeFromLinear,
            Measure::Length,
            Nesting::Never,
            Extent::LengthOnly,
            &[Operation::Contour, Operation::Cutout],
            None,
            None,
            None,
        ),
        &[ClassPrefix::of(100101, 6), ClassPrefix::of(100103, 6)],
    )
    .with_aliases(&["countertop", "postformed worktop"]),
    ClassRow::class(
        200_200,
        "plinth",
        Message::ClassPlinth,
        traits(
            Level::Part,
            Supply::MadeFromLinear,
            Measure::Length,
            Nesting::Never,
            Extent::LengthOnly,
            &[Operation::Contour, Operation::Cutout],
            None,
            None,
            None,
        ),
        &[ClassPrefix::of(100101, 6), ClassPrefix::of(100103, 6)],
    ),
    ClassRow::class(
        200_300,
        "cornice",
        Message::ClassCornice,
        traits(
            Level::Part,
            Supply::MadeFromLinear,
            Measure::Length,
            Nesting::Never,
            Extent::LengthOnly,
            &[Operation::Contour, Operation::Cutout],
            None,
            None,
            None,
        ),
        &[ClassPrefix::of(100102, 6), ClassPrefix::of(100103, 6)],
    ),
    ClassRow::class(
        200_400,
        "wall-panel",
        Message::ClassWallPanel,
        traits(
            Level::Part,
            Supply::MadeFromLinear,
            Measure::Length,
            Nesting::Never,
            Extent::LengthOnly,
            &[Operation::Contour, Operation::Cutout, Operation::EdgeBand],
            None,
            None,
            None,
        ),
        &[],
    ),
    ClassRow::class(
        200_500,
        "edge-profile",
        Message::ClassEdgeProfile,
        traits(
            Level::Part,
            Supply::MadeFromLinear,
            Measure::Length,
            Nesting::Never,
            Extent::LengthOnly,
            &[Operation::Contour],
            None,
            None,
            None,
        ),
        &[],
    ),
    ClassRow::class(
        200_600,
        "hanging-rail",
        Message::ClassHangingRail,
        traits(
            Level::Part,
            Supply::MadeFromLinear,
            Measure::Length,
            Nesting::Never,
            Extent::LengthOnly,
            &[Operation::Holes],
            None,
            None,
            None,
        )
        .attaching(Attach::Niche),
        // A rail hangs in a wardrobe, and the wardrobe is the tall cabinet (0094 §6.2; a K3
        // wardrobe carries its rail as a `гардеробный профиль` between panels, never a table).
        &[ClassPrefix::of(100103, 6)],
    )
    .with_aliases(&["rod", "rail", "штанга"]),
    ClassRow::class(
        200_700,
        "filler",
        Message::ClassFiller,
        traits(
            Level::Part,
            Supply::MadeFromLinear,
            Measure::Length,
            Nesting::Never,
            Extent::LengthOnly,
            &[Operation::Contour, Operation::Cutout],
            None,
            None,
            None,
        ),
        &[ClassPrefix::of(100101, 6), ClassPrefix::of(100102, 6), ClassPrefix::of(100103, 6)],
    ),
    ClassRow::class(
        200_800,
        "sliding-door-profile",
        Message::ClassSlidingDoorProfile,
        traits(
            Level::Part,
            Supply::MadeFromLinear,
            Measure::Length,
            Nesting::Never,
            Extent::LengthOnly,
            &[Operation::Contour],
            None,
            None,
            None,
        ),
        &[],
    ),
    // 30 — surfaces
    ClassRow::family(300_000, "surfaces", Message::ClassFamilySurfaces),
    ClassRow::class(
        300_100,
        "table",
        Message::ClassTable,
        traits(
            Level::Product,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            None,
            Some(Mount::Floor),
            None,
        ),
        &[],
    ),
    ClassRow::class(
        300_101,
        "floor-table",
        Message::ClassFloorTable,
        traits(
            Level::Product,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            None,
            Some(Mount::Floor),
            None,
        ),
        &[],
    ),
    ClassRow::class(
        300_102,
        "wall-table",
        Message::ClassWallTable,
        traits(
            Level::Product,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            None,
            Some(Mount::Wall),
            None,
        ),
        &[],
    ),
    // 40 — lying
    ClassRow::family(400_000, "lying", Message::ClassFamilyLying),
    ClassRow::class(
        400_100,
        "bed",
        Message::ClassBed,
        traits(
            Level::Product,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            None,
            Some(Mount::Floor),
            None,
        ),
        &[],
    ),
    ClassRow::class(
        400_200,
        "mattress",
        Message::ClassMattress,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None),
        &[ClassPrefix::of(4001, 4)],
    ),
    // 50 — fittings
    ClassRow::family(500_000, "fittings", Message::ClassFamilyFittings),
    ClassRow::class(
        500_100,
        "card-hinge",
        Message::ClassCardHinge,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Face),
        &[ClassPrefix::of(1010, 4), ClassPrefix::of(102, 3)],
    ),
    ClassRow::class(
        500_101,
        "card-hinge-overlay",
        Message::ClassCardHingeOverlay,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Face),
        &[ClassPrefix::of(1010, 4), ClassPrefix::of(102, 3)],
    ),
    ClassRow::class(
        500_102,
        "card-hinge-inset",
        Message::ClassCardHingeInset,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Face),
        &[ClassPrefix::of(1010, 4), ClassPrefix::of(102, 3)],
    ),
    ClassRow::class(
        500_103,
        "card-hinge-half",
        Message::ClassCardHingeHalf,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Face),
        &[ClassPrefix::of(1010, 4), ClassPrefix::of(102, 3)],
    ),
    ClassRow::class(
        500_200,
        "cup-hinge",
        Message::ClassCupHinge,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Face),
        &[ClassPrefix::of(1010, 4), ClassPrefix::of(102, 3)],
    ),
    ClassRow::class(
        500_201,
        "cup-hinge-overlay",
        Message::ClassCupHingeOverlay,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Face),
        &[ClassPrefix::of(1010, 4), ClassPrefix::of(102, 3)],
    ),
    ClassRow::class(
        500_202,
        "cup-hinge-inset",
        Message::ClassCupHingeInset,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Face),
        &[ClassPrefix::of(1010, 4), ClassPrefix::of(102, 3)],
    ),
    ClassRow::class(
        500_203,
        "cup-hinge-half",
        Message::ClassCupHingeHalf,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Face),
        &[ClassPrefix::of(1010, 4), ClassPrefix::of(102, 3)],
    ),
    ClassRow::class(
        500_300,
        "runner",
        Message::ClassRunner,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Underside),
        &[ClassPrefix::of(1010, 4), ClassPrefix::of(103, 3)],
    ),
    ClassRow::class(
        500_301,
        "runner-roller",
        Message::ClassRunnerRoller,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Underside),
        &[ClassPrefix::of(1010, 4), ClassPrefix::of(103, 3)],
    ),
    ClassRow::class(
        500_302,
        "runner-ball",
        Message::ClassRunnerBall,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Underside),
        &[ClassPrefix::of(1010, 4), ClassPrefix::of(103, 3)],
    ),
    ClassRow::class(
        500_303,
        "runner-undermount",
        Message::ClassRunnerUndermount,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Underside),
        &[ClassPrefix::of(103, 3)],
    ),
    ClassRow::class(
        500_400,
        "handle",
        Message::ClassHandle,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Face),
        &[ClassPrefix::of(102, 3)],
    )
    .with_aliases(&["bar", "knob", "profile handle"]),
    ClassRow::class(
        500_500,
        "cam-connector",
        Message::ClassCamConnector,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None),
        &[ClassPrefix::of(1010, 4), ClassPrefix::of(1011, 4), ClassPrefix::of(1012, 4)],
    ),
    ClassRow::class(
        500_600,
        "shelf-pin",
        Message::ClassShelfPin,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Face),
        &[ClassPrefix::of(1010, 4)],
    ),
    ClassRow::class(
        500_700,
        "lift-mechanism",
        Message::ClassLiftMechanism,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Face),
        &[ClassPrefix::of(1024, 4), ClassPrefix::of(1025, 4)],
    ),
    ClassRow::class(
        500_800,
        "lock",
        Message::ClassLock,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Face),
        &[ClassPrefix::of(102, 3)],
    ),
    ClassRow::class(
        500_900,
        "light-profile",
        Message::ClassLightProfile,
        traits(
            Level::Fitting,
            Supply::MadeFromLinear,
            Measure::Length,
            Nesting::Never,
            Extent::LengthOnly,
            &[Operation::Contour],
            None,
            None,
            None,
        ),
        &[ClassPrefix::of(100102, 6)],
    ),
    ClassRow::class(
        501_000,
        "accessory",
        Message::ClassAccessory,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None),
        &[ClassPrefix::of(1001, 4)],
    ),
    ClassRow::class(
        501_100,
        "sliding-system",
        Message::ClassSlidingSystem,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None),
        &[ClassPrefix::of(1022, 4), ClassPrefix::of(1023, 4), ClassPrefix::of(100103, 6)],
    ),
    ClassRow::class(
        501_200,
        "support",
        Message::ClassSupport,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Face),
        &[ClassPrefix::of(1011, 4)],
    )
    .with_aliases(&["leg", "foot", "ножка", "опора"]),
    ClassRow::class(
        501_201,
        "inset-foot",
        Message::ClassInsetFoot,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .attaching(Attach::Edge),
        &[ClassPrefix::of(1011, 4)],
    )
    .with_aliases(&["inset support", "подпятник"]),
    ClassRow::class(
        501_300,
        "fastener",
        Message::ClassFastener,
        traits(Level::Fitting, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None),
        &[ClassPrefix::of(1010, 4), ClassPrefix::of(1011, 4), ClassPrefix::of(1012, 4), ClassPrefix::of(102, 3)],
    )
    .with_aliases(&["screw", "confirmat", "dowel", "biscuit", "винт", "конфирмат", "шкант"]),
    // 60 — appliances
    ClassRow::family(600_000, "appliances", Message::ClassFamilyAppliances),
    ClassRow::class(
        600_100,
        "sink",
        Message::ClassSink,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None),
        &[ClassPrefix::of(2001, 4)],
    )
    .with_aliases(&["inset sink", "under-mount sink", "врезная мойка"]),
    ClassRow::class(
        600_200,
        "hob",
        Message::ClassHob,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None),
        &[ClassPrefix::of(2001, 4)],
    )
    .with_aliases(&["gas hob", "induction hob", "газовая панель", "индукционная панель"]),
    ClassRow::class(
        600_300,
        "oven",
        Message::ClassOven,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None),
        &[ClassPrefix::of(1001, 4)],
    ),
    ClassRow::class(
        600_400,
        "extractor",
        Message::ClassExtractor,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None),
        &[],
    ),
    ClassRow::class(
        600_500,
        "dishwasher",
        Message::ClassDishwasher,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None),
        &[ClassPrefix::of(100101, 6)],
    )
    .with_aliases(&["integrated dishwasher", "free-standing dishwasher"]),
    ClassRow::class(
        600_600,
        "refrigerator",
        Message::ClassRefrigerator,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None),
        &[],
    )
    .with_aliases(&["integrated refrigerator", "free-standing refrigerator"]),
    ClassRow::class(
        600_700,
        "washer",
        Message::ClassWasher,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None),
        &[ClassPrefix::of(100101, 6)],
    )
    .with_aliases(&["integrated washer", "free-standing washer"]),
    // 70 — general
    ClassRow::family(700_000, "general", Message::ClassFamilyGeneral),
    ClassRow::class(
        700_100,
        "general-product",
        Message::ClassGeneralProduct,
        traits(
            Level::Product,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            None,
            Some(Mount::Floor),
            None,
        ),
        &[],
    ),
    // 80 — seating
    ClassRow::family(800_000, "seating", Message::ClassFamilySeating),
    ClassRow::class(
        800_100,
        "chair",
        Message::ClassChair,
        traits(
            Level::Product,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            None,
            Some(Mount::Floor),
            None,
        ),
        &[],
    )
    .with_aliases(&["dining chair", "office chair", "kitchen chair"]),
    ClassRow::class(
        800_200,
        "stool",
        Message::ClassStool,
        traits(
            Level::Product,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            None,
            Some(Mount::Floor),
            None,
        ),
        &[],
    ),
    ClassRow::class(
        800_300,
        "bench",
        Message::ClassBench,
        traits(
            Level::Product,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            None,
            Some(Mount::Floor),
            None,
        ),
        &[],
    ),
    ClassRow::class(
        800_400,
        "sofa",
        Message::ClassSofa,
        traits(
            Level::Product,
            Supply::MadeInShop,
            Measure::Count,
            Nesting::Never,
            Extent::Free,
            &[],
            None,
            Some(Mount::Floor),
            None,
        ),
        &[],
    ),
    // 85 — interior objects and fixtures: bought whole, placed by their contact surface (T22).
    ClassRow::family(850_000, "interior", Message::ClassFamilyInterior),
    ClassRow::class(
        850_100,
        "pendant",
        Message::ClassPendant,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .contacting(ContactSet::CEILING.union(ContactSet::UNDERSIDE)),
        &[ClassPrefix::of(1011, 4), ClassPrefix::of(1001, 4)],
    )
    .with_aliases(&["lamp", "chandelier", "ceiling light", "светильник", "люстра"]),
    ClassRow::class(
        850_200,
        "faucet",
        Message::ClassFaucet,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .contacting(ContactSet::SURFACE),
        &[ClassPrefix::of(2001, 4)],
    )
    .with_aliases(&["tap", "mixer", "кран", "смеситель"]),
    ClassRow::class(
        850_300,
        "vase",
        Message::ClassVase,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .contacting(ContactSet::SURFACE.union(ContactSet::FLOOR)),
        &[ClassPrefix::of(2001, 4), ClassPrefix::of(1011, 4), ClassPrefix::of(3001, 4)],
    ),
    ClassRow::class(
        850_400,
        "plant",
        Message::ClassPlant,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .contacting(ContactSet::FLOOR.union(ContactSet::SURFACE)),
        &[ClassPrefix::of(2001, 4), ClassPrefix::of(1011, 4), ClassPrefix::of(3001, 4)],
    )
    .with_aliases(&["potted plant", "flower", "растение", "цветок"]),
    ClassRow::class(
        850_500,
        "fruit-bowl",
        Message::ClassFruitBowl,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .contacting(ContactSet::SURFACE),
        &[ClassPrefix::of(3001, 4), ClassPrefix::of(2001, 4)],
    )
    .with_aliases(&["bowl", "fruit bowl", "чаша", "фруктовница"]),
    ClassRow::class(
        850_600,
        "books",
        Message::ClassBooks,
        traits(Level::Component, Supply::BuyPiece, Measure::Count, Nesting::Never, Extent::None, &[], None, None, None)
            .contacting(ContactSet::SURFACE),
        &[ClassPrefix::of(1011, 4), ClassPrefix::of(3001, 4), ClassPrefix::of(2001, 4)],
    )
    .with_aliases(&["book", "book stack", "книги", "книга"]),
];

/// Every registry row, families and classes together, ascending by code.
pub fn registry() -> &'static [ClassRow] {
    REGISTRY
}

#[cfg(test)]
mod tests {
    use super::*;

    use text::Lang;

    use crate::fixtures::class;

    #[test]
    fn class_codes_encode_three_levels_and_parents() {
        let cabinet = class("10.01.02");
        assert_eq!(cabinet.value(), 100_102);
        assert_eq!(cabinet.to_string(), "10.01.02");
        assert_eq!(cabinet.parent(), class("10.01"));
        assert_eq!(cabinet.parent().parent(), class("10"));
        assert_eq!(cabinet.parent().parent().parent(), ClassCode::UNCLASSIFIED);
        assert!(cabinet.is_ancestor_or_self(cabinet));
        assert!(cabinet.is_ancestor_or_self(class("10")));
        assert!(!class("10").is_ancestor_or_self(cabinet));
        assert!(!cabinet.is_ancestor_or_self(ClassCode::UNCLASSIFIED));
        assert!(ClassCode::UNCLASSIFIED.is_ancestor_or_self(ClassCode::UNCLASSIFIED));
        assert_eq!(class("10").value(), 100_000);
        assert_eq!(format!("{}", class("10")), "10");
        assert_eq!(format!("{}", ClassCode::UNCLASSIFIED), "0");
    }

    #[test]
    fn the_fill_classes_are_the_rows_they_name() {
        let post = ClassCode::VERTICAL_PANEL;
        let row = post.row().expect("the post class is a registry row");
        assert_eq!(row.slug(), "vertical-panel");
        assert_eq!(row.label(), Message::ClassVerticalPanel);
        assert_eq!(row.traits().expect("traits").fill(), Some(Fill::HeightAndDepth));
        assert!(post.is_assignable());

        let shelf = ClassCode::HORIZONTAL_PANEL;
        let row = shelf.row().expect("the shelf class is a registry row");
        assert_eq!(row.slug(), "horizontal-panel");
        assert_eq!(row.label(), Message::ClassHorizontalPanel);
        assert_eq!(row.traits().expect("traits").fill(), Some(Fill::WidthAndDepth));
        assert!(shelf.is_assignable());

        let wall = ClassCode::BACK_PANEL;
        let row = wall.row().expect("the back panel class is a registry row");
        assert_eq!(row.slug(), "back-panel");
        assert_eq!(row.label(), Message::ClassBackPanel);
        assert_eq!(row.traits().expect("traits").fill(), Some(Fill::WidthAndHeight));
        assert!(wall.is_assignable());
        assert!(row.aliases().contains(&"стенка"), "the workshop's own word finds the wall: {:?}", row.aliases());
    }

    #[test]
    fn the_group_digits_follow_the_order_of_the_work() {
        let families = registry()
            .iter()
            .filter(|row| row.is_family())
            .map(|row| (row.code() / 10_000, row.slug()))
            .collect::<Vec<_>>();
        assert_eq!(
            families,
            vec![
                (10, "case"),
                (20, "boards-trim"),
                (30, "surfaces"),
                (40, "lying"),
                (50, "fittings"),
                (60, "appliances"),
                (70, "general"),
                (80, "seating"),
                (85, "interior"),
            ],
            "the group digits carry the order of the work (ADR 0145)"
        );
        assert_eq!(class("10.01").slug(), Some("cabinet"), "the case opens the registry");
        assert_eq!(class("80.01").slug(), Some("chair"), "a scene prop closes it");
        assert_eq!(ClassCode::GENERAL_PRODUCT, class("70.01"));
    }

    #[test]
    fn the_general_product_placeholder_is_a_product_row() {
        let placeholder = ClassCode::GENERAL_PRODUCT;
        let row = placeholder.row().expect("the placeholder is a registry row");
        assert_eq!(row.slug(), "general-product");
        assert_eq!(row.label(), Message::ClassGeneralProduct);
        assert_eq!(row.traits().expect("a class row carries traits").level(), Level::Product);
        assert!(placeholder.is_assignable());
        assert!(placeholder.is_product_class());
        assert!(!class("10.11").is_product_class(), "a shelf is a part, not a product");
    }

    #[test]
    fn class_codes_reject_bad_text_and_out_of_range_codes() {
        assert_eq!(ClassCode::from_code(1_000_000), None);
        assert_eq!(ClassCode::from_code(CLASS_MAX_CODE), Some(ClassCode::MAX));
        assert!("".parse::<ClassCode>().is_err());
        assert!("0.0.0".parse::<ClassCode>().is_err());
        assert!("10.1.2.3".parse::<ClassCode>().is_err());
        assert!("10.123".parse::<ClassCode>().is_err());
        assert!("thirty".parse::<ClassCode>().is_err());
        assert_eq!("100102".parse::<ClassCode>().expect("bare code"), class("10.01.02"));
        assert_eq!("10.01".parse::<ClassCode>().expect("type form"), class("10.01"));
        assert_eq!("10".parse::<ClassCode>().expect("family form"), class("10"));
    }

    #[test]
    fn class_codes_serialize_as_integers() {
        let value = serde_json::to_value(class("10.01.02")).expect("serialize class");
        assert_eq!(value, serde_json::json!(100_102));
        let decoded: ClassCode = serde_json::from_value(value).expect("deserialize class");
        assert_eq!(decoded, class("10.01.02"));
        assert!(serde_json::from_value::<ClassCode>(serde_json::json!(1_000_000)).is_err());
    }

    #[test]
    fn a_lookup_finds_the_row_at_every_level() {
        let family = class("10");
        let type_row = class("10.01");
        let variant = class("10.01.02");

        assert!(family.row().expect("family row").is_family());
        assert!(type_row.row().expect("type row").is_class());
        assert!(variant.row().expect("variant row").is_class());
        assert_eq!(variant.parent(), type_row);
        assert_eq!(type_row.parent(), family);
        assert_eq!(variant.label(), Some(Message::ClassWallCabinet));
        assert_eq!(variant.slug(), Some("wall-cabinet"));
        assert_eq!(variant.row().expect("variant row").parent(), Some(type_row));
    }

    #[test]
    fn an_unknown_code_is_not_in_the_registry_and_is_not_assignable() {
        let unknown = class("20.01.09");
        assert!(!unknown.is_registered());
        assert_eq!(unknown.row(), None);
        assert_eq!(unknown.traits(), None);
        assert!(!unknown.is_assignable());
        assert!(ClassCode::UNCLASSIFIED.is_assignable());
        assert!(class("10.01.02").is_assignable());
        assert!(!class("10").is_assignable(), "a family heading is never assigned");
    }

    #[test]
    fn a_retired_row_still_renders_and_is_not_assignable() {
        let retired = ClassRow::class(
            400_100,
            "bed",
            Message::ClassBed,
            traits(
                Level::Product,
                Supply::MadeInShop,
                Measure::Count,
                Nesting::Never,
                Extent::Free,
                &[],
                None,
                Some(Mount::Floor),
                None,
            ),
            &[],
        )
        .retired();
        assert!(retired.is_retired());
        assert!(retired.is_class());
        assert!(!retired.is_assignable(), "a withdrawn class is never offered again");
        assert_eq!(retired.label(), Message::ClassBed, "it still renders under its own label");
        assert!(retired.traits().is_some(), "it still answers its traits");
        assert!(!ClassRow::family(400_000, "lying", Message::ClassFamilyLying).is_assignable());
    }

    #[test]
    fn aliases_are_search_words_and_never_repeat() {
        for row in registry() {
            let mut seen = std::collections::HashSet::new();
            for alias in row.aliases() {
                assert!(!alias.trim().is_empty(), "{} has an empty alias", row.slug());
                assert_eq!(alias.trim(), *alias, "{} has an alias with stray space", row.slug());
                assert!(seen.insert(alias.to_lowercase()), "{} repeats the alias `{alias}`", row.slug());
            }
        }
        let shelf = class("10.11").row().expect("the horizontal panel row");
        assert!(shelf.aliases().contains(&"shelf"));
        assert!(shelf.aliases().contains(&"полка"));
        assert!(shelf.aliases().contains(&"полочка"));
    }

    #[test]
    fn a_class_answers_its_traits_and_hosts() {
        let shelf = class("10.11");
        let traits = shelf.traits().expect("a shelf is a class");
        assert_eq!(traits.level(), Level::Part);
        assert_eq!(traits.supply(), Supply::MadeFromSheet);
        assert_eq!(traits.measure(), Measure::Area);
        assert_eq!(traits.nesting(), Nesting::Member);
        assert_eq!(traits.extent(), Extent::Free);
        assert_eq!(
            traits.operations(),
            OperationSet::of(&[Operation::Contour, Operation::EdgeBand, Operation::Cutout]),
            "a shelf is a board and takes a cutout (T21)"
        );
        assert_eq!(traits.opening(), None);
        assert_eq!(traits.fill(), Some(Fill::WidthAndDepth));
        assert!(shelf.is_hosted_in(class("10.01.01")));
        assert!(shelf.is_hosted_in(class("10.01")));
        assert!(!shelf.is_hosted_in(class("20.01")));

        let door = class("10.20");
        let door_traits = door.traits().expect("a door is a class");
        assert_eq!(door_traits.opening(), Some(Opening::Closes));
        assert_eq!(door_traits.operations().len(), 4);
        assert!(door_traits.operations().contains(Operation::CupBore));

        let hinge = class("50.02.01");
        let hinge_traits = hinge.traits().expect("a hinge is a class");
        assert_eq!(hinge_traits.extent(), Extent::None);
        assert!(hinge_traits.operations().is_empty());
        assert!(hinge.is_hosted_in(class("10.20")), "10.2 covers every facade");
        assert!(hinge.is_hosted_in(class("10.10")));
        assert!(!hinge.is_hosted_in(class("10.30")));
    }

    #[test]
    fn a_fastener_is_one_row_and_a_screw_is_a_word_for_it() {
        // §5: a behaviour the program reads earns a row, an article does not. A screw, a confirmat,
        // a dowel and a biscuit drill the same run and are bought the same way, so one row carries
        // them and the record's own name gives the purchase line (O35).
        let fastener = class("50.13");
        let row = fastener.row().expect("the fastener row");
        assert_eq!(row.slug(), "fastener");
        for word in ["screw", "confirmat", "dowel", "biscuit", "винт", "конфирмат", "шкант"] {
            assert!(row.aliases().contains(&word), "`{word}` finds the fastener row");
        }
        let traits = fastener.traits().expect("a fastener is a class");
        assert_eq!(traits.level(), Level::Fitting, "a fastener is bought, never made here");
        assert_eq!(traits.supply(), Supply::BuyPiece);
        assert_eq!(traits.measure(), Measure::Count, "a row is counted, not measured");
        assert_eq!(traits.extent(), Extent::None, "a fitting is never resized");
        assert_eq!(traits.operations(), OperationSet::NONE, "the bore goes into its host, not itself");
        for host in ["10.10", "10.11", "10.12", "10.20"] {
            assert!(fastener.is_hosted_in(class(host)), "a fastener is hosted by {host}");
        }
        assert!(!fastener.is_hosted_in(class("10.01")), "a fastener sits in a board, not in a cabinet");
        assert!(!class("50.05").row().is_some_and(|cam| cam.aliases().contains(&"screw")), "the cam keeps its own row");
    }

    #[test]
    fn a_rail_hangs_in_the_wardrobe_and_no_cornice_sits_on_a_table() {
        // The rail and the cornice were written against the table's old `10.02` (X144).
        let rail = class("20.06");
        assert!(rail.is_hosted_in(class("10.01.03")), "the wardrobe is the tall cabinet");
        assert!(!rail.is_hosted_in(class("10.01.01")), "a rail does not hang in a base cabinet");
        assert!(!rail.is_hosted_in(class("30.01")), "and never in a table");

        let cornice = class("20.03");
        assert!(cornice.is_hosted_in(class("10.01.02")), "a cornice caps a wall cabinet");
        assert!(cornice.is_hosted_in(class("10.01.03")));
        assert!(!cornice.is_hosted_in(class("30.01")), "a table carries an edge, not a cornice");
    }

    #[test]
    fn a_host_prefix_writes_the_digits_the_table_does() {
        assert_eq!(ClassPrefix::of(10, 2).to_string(), "10");
        assert_eq!(ClassPrefix::of(102, 3).to_string(), "10.2");
        assert_eq!(ClassPrefix::of(1002, 4).to_string(), "10.02");
        assert_eq!(ClassPrefix::of(100103, 6).to_string(), "10.01.03");
    }

    #[test]
    fn a_supply_derives_the_measure_and_nesting_of_a_row() {
        for row in registry() {
            let Some(traits) = row.traits() else { continue };
            // The glass shelf is the table's one documented override: glass is bought by area.
            if row.code() == class("10.14").value() {
                assert_eq!(traits.measure(), Measure::Area);
                continue;
            }
            assert_eq!(traits.measure(), traits.supply().measure(), "{} measure", row.slug());
            assert_eq!(traits.nesting(), traits.supply().nesting(), "{} nesting", row.slug());
        }
    }

    #[test]
    fn the_registry_is_a_sorted_consistent_tree() {
        check_table(registry()).expect("the shipped registry");
    }

    #[test]
    fn a_host_that_names_no_class_is_refused() {
        /// The table's old `10.02`, which no row of the registry carries.
        static HOSTS: [ClassPrefix; 1] = [ClassPrefix::of(1002, 4)];

        let family = ClassRow::family(200_000, "boards-trim", Message::ClassFamilyBoardsTrim);
        let shelf = ClassRow::class(
            200_600,
            "hanging-rail",
            Message::ClassHangingRail,
            traits(
                Level::Part,
                Supply::MadeFromLinear,
                Measure::Length,
                Nesting::Never,
                Extent::LengthOnly,
                &[Operation::Holes],
                None,
                None,
                None,
            ),
            &HOSTS,
        );
        assert_eq!(
            check_table(&[family, shelf]),
            Err("20.06 is hosted in 10.02, which covers no class of the registry".to_owned()),
            "the table refuses a host that outlived a renumbering"
        );
    }

    #[test]
    fn a_contradictory_override_is_rejected() {
        let family = ClassRow::family(100_000, "case", Message::ClassFamilyCase);
        let door = ClassRow::class(
            100_200,
            "hinged-door-made",
            Message::ClassHingedDoorMade,
            traits(
                Level::Component,
                Supply::MadeFromSheet,
                Measure::Area,
                Nesting::Member,
                Extent::Free,
                &[Operation::Contour],
                Some(Opening::Closes),
                None,
                None,
            ),
            &[],
        );
        let agreeing = ClassRow::class(
            100_201,
            "hinged-door-narrow",
            Message::ClassHingedDoorMade,
            traits(
                Level::Component,
                Supply::MadeFromSheet,
                Measure::Area,
                Nesting::Member,
                Extent::Free,
                &[Operation::Contour, Operation::EdgeBand],
                Some(Opening::Closes),
                None,
                None,
            ),
            &[],
        );
        assert!(check_table(&[family, door, agreeing]).is_ok());

        let contradicting = ClassRow::class(
            100_201,
            "hinged-door-never-nested",
            Message::ClassHingedDoorMade,
            traits(
                Level::Component,
                Supply::MadeFromSheet,
                Measure::Area,
                Nesting::Never,
                Extent::Free,
                &[Operation::Contour],
                Some(Opening::Closes),
                None,
                None,
            ),
            &[],
        );
        assert!(check_table(&[family, door, contradicting]).is_err(), "a stock trait may not change");

        let losing_an_operation = ClassRow::class(
            100_201,
            "hinged-door-unbored",
            Message::ClassHingedDoorMade,
            traits(
                Level::Component,
                Supply::MadeFromSheet,
                Measure::Area,
                Nesting::Member,
                Extent::Free,
                &[],
                Some(Opening::Closes),
                None,
                None,
            ),
            &[],
        );
        assert!(check_table(&[family, door, losing_an_operation]).is_err(), "a variant keeps its type's operations");
    }

    #[test]
    fn every_board_admits_a_cutout_and_a_trim_or_a_rod_does_not() {
        // T21, the owner's ruling of 2026-12-13: «вырезы допускают все панели». A board is what the
        // shop cuts from a sheet or from linear stock; a trim profile and a hanging rail are not
        // boards — a rail is drilled, which its own `H` operation already says — so the two keep their
        // own sets and the rule is proved over every row rather than the rows that were edited.
        let mut without = Vec::new();
        for row in registry() {
            let Some(traits) = row.traits() else { continue };
            if traits.level() != Level::Part {
                continue;
            }
            if traits.operations().contains(Operation::Cutout) {
                continue;
            }
            without.push(row.slug());
        }
        assert_eq!(
            without,
            ["edge-profile", "hanging-rail", "sliding-door-profile"],
            "every other part is a board and takes a cutout"
        );
    }

    #[test]
    fn the_registry_matches_the_document_table() {
        let rows = document_rows();
        assert_eq!(
            rows.len(),
            registry().iter().filter(|row| row.is_class()).count(),
            "the document and the registry disagree on how many classes exist"
        );
        for cells in rows {
            let code_text = cells[0].trim_matches('`');
            let code = code_text.parse::<ClassCode>().expect("a code in the table");
            let row = code.row().unwrap_or_else(|| panic!("{code_text} is in the document and not in the registry"));
            assert_eq!(row.code(), code.value(), "{code_text} code");
            assert_eq!(row.slug(), cells[2].trim_matches('`'), "{code_text} slug");
            let (english, russian) = cells[1].split_once(" / ").expect("two labels");
            assert_eq!(row.label().text(Lang::En), english, "{code_text} English label");
            assert_eq!(
                row.label().text(Lang::Ru),
                russian.trim_matches(|c| c == '«' || c == '»'),
                "{code_text} Russian label"
            );
            let traits = row.traits().expect("a table row is a class");
            assert_eq!(traits.level(), parse_level(&cells[3]), "{code_text} level");
            assert_eq!(traits.supply(), parse_supply(&cells[4]), "{code_text} supply");
            assert_eq!(traits.measure(), parse_measure(&cells[5]), "{code_text} measure");
            assert_eq!(traits.nesting(), parse_nesting(&cells[6]), "{code_text} nesting");
            assert_eq!(traits.extent(), parse_extent(&cells[7]), "{code_text} extent");
            assert_eq!(traits.operations(), parse_operations(&cells[8]), "{code_text} operations");
            assert_eq!(row.hosts(), parse_hosts(&cells[9]).as_slice(), "{code_text} host");
            assert_eq!(traits.opening(), parse_opening(&cells[10]), "{code_text} opening");
            assert_eq!(traits.mount(), parse_mount(&cells[11]), "{code_text} mount");
            assert_eq!(traits.fill(), parse_fill(&cells[12]), "{code_text} fill");
            let attach = if cells.len() >= 14 { parse_attach(&cells[13]) } else { Attach::Free };
            assert_eq!(traits.attach(), attach, "{code_text} attach");
            let declared = if cells.len() == 15 { parse_contact(&cells[14]) } else { ContactSet::NONE };
            let expected = ContactSet::of_mount(traits.mount()).union(ContactSet::of_attach(attach)).union(declared);
            assert_eq!(traits.declared_contact(), declared, "{code_text} declared contact");
            assert_eq!(traits.contact(), expected, "{code_text} contact");
        }
    }

    #[test]
    fn the_registry_matches_the_document_families() {
        let section = document_section();
        let start = section.find("The headings are listed").expect("the family paragraph");
        let paragraph = section[start..].split("\n\n").next().expect("a paragraph").replace('\n', " ");
        let mut documented = Vec::new();
        for part in paragraph.split(" · ") {
            let fields = part.split('`').collect::<Vec<_>>();
            if fields.len() < 5 {
                continue;
            }
            let code = fields[1].parse::<ClassCode>().expect("a family code in the paragraph");
            let row =
                code.row().unwrap_or_else(|| panic!("the document names the family {code} the registry does not"));
            assert!(row.is_family(), "{code} is a family heading");
            assert_eq!(row.slug(), fields[3], "{code} slug");
            let labels = fields[4].trim().trim_start_matches('—').trim();
            let (english, russian) = labels.split_once(" / ").expect("two labels");
            assert_eq!(row.label().text(Lang::En), english, "{code} English label");
            assert_eq!(
                row.label().text(Lang::Ru),
                russian.trim_matches(|c| matches!(c, '«' | '»' | '.')),
                "{code} Russian label"
            );
            documented.push(code);
        }
        // The paragraph runs in code order, which is the order of the work (ADR 0145), so a reader
        // meets the case a shop builds before the seating a scene props itself with.
        assert_eq!(
            documented,
            registry()
                .iter()
                .filter(|row| row.is_family())
                .map(|row| ClassCode::from_code(row.code()).expect("a family code"))
                .collect::<Vec<_>>(),
            "the document lists the families in another order than the registry holds them"
        );
    }

    /// The document the registry is checked against.
    const DOCUMENT: &str = include_str!("../../../docs/domain/classes.md");

    fn document_section() -> &'static str {
        let after = DOCUMENT.split("## 7. The registry").nth(1).expect("the registry section");
        after.split("## 8.").next().expect("the section ends")
    }

    fn document_rows() -> Vec<Vec<String>> {
        document_section()
            .lines()
            .filter(|line| line.starts_with("| `"))
            .map(|line| line.trim().trim_matches('|').split('|').map(|cell| cell.trim().to_owned()).collect::<Vec<_>>())
            .filter(|cells| cells.len() == 13 || cells.len() == 14 || cells.len() == 15)
            .collect()
    }

    /// Checks the structural rules of a registry table, so the shipped one and a broken sample share
    /// one judge.
    fn check_table(rows: &[ClassRow]) -> Result<(), String> {
        for (index, row) in rows.iter().enumerate() {
            let code = ClassCode::from_code(row.code()).ok_or_else(|| format!("{} is not a class code", row.code()))?;
            if let Some(previous) = index.checked_sub(1).and_then(|previous| rows.get(previous))
                && previous.code() >= row.code()
            {
                return Err(format!("{} is not after {}", row.code(), previous.code()));
            }
            for host in row.hosts() {
                if !(2..=6).contains(&host.digits()) {
                    return Err(format!("{} has a host prefix of {} digits", code, host.digits()));
                }
                let widest = 10u32.saturating_pow(u32::from(host.digits()));
                if host.value() >= widest {
                    return Err(format!("{} has the host prefix {} wider than its digits", code, host.value()));
                }
                if !names_a_class(rows, *host) {
                    return Err(format!("{code} is hosted in {host}, which covers no class of the registry"));
                }
            }
            if row.is_family() {
                if code.value() % 10_000 != 0 {
                    return Err(format!("the family heading {code} names a type"));
                }
                if !row.hosts().is_empty() {
                    return Err(format!("the family heading {code} cannot host anything"));
                }
                continue;
            }
            let parent_code =
                ClassCode::from_code(row.code()).ok_or_else(|| format!("{} is not a code", row.code()))?.parent();
            let parent = rows
                .iter()
                .find(|candidate| candidate.code() == parent_code.value())
                .ok_or_else(|| format!("{code} has no parent row"))?;
            if code.value() % 100 == 0 {
                if !parent.is_family() {
                    return Err(format!("the type {code} hangs under {parent_code}, which is a class"));
                }
                continue;
            }
            let Some(traits) = row.traits() else {
                return Err(format!("{code} is a class without traits"));
            };
            let Some(parent_traits) = parent.traits() else {
                return Err(format!("the variant {code} hangs under a family heading"));
            };
            if traits.level() != parent_traits.level() {
                return Err(format!("the variant {code} changes its type's level"));
            }
            if traits.supply() != parent_traits.supply() {
                return Err(format!("the variant {code} changes its type's supply"));
            }
            if traits.measure() != parent_traits.measure() {
                return Err(format!("the variant {code} changes its type's measure"));
            }
            if traits.nesting() != parent_traits.nesting() {
                return Err(format!("the variant {code} changes its type's nesting"));
            }
            if traits.opening() != parent_traits.opening() {
                return Err(format!("the variant {code} changes its type's opening"));
            }
            for operation in parent_traits.operations().iter() {
                if !traits.operations().contains(operation) {
                    return Err(format!(
                        "the variant {code} drops the {} operation of its type",
                        operation_name(operation)
                    ));
                }
            }
            for host in row.hosts() {
                if !parent.hosts().iter().any(|wider| covers_prefix(*wider, *host)) {
                    return Err(format!("the variant {code} adds the host {} its type does not have", host.value()));
                }
            }
        }
        Ok(())
    }

    /// Whether some class row of `rows` is a code `host` covers.
    ///
    /// A prefix that outlived a renumbering — `20.06` pointed at the table's old `10.02` for a
    /// while — hosts nothing at all: `is_hosted_in` answers false for every container, and nothing
    /// complained until an object that could be classed nowhere was filed as a defect (X144).
    fn names_a_class(rows: &[ClassRow], host: ClassPrefix) -> bool {
        rows.iter().any(|row| -> bool {
            !row.is_family() && ClassCode::from_code(row.code()).is_some_and(|code| host.covers(code))
        })
    }

    /// Whether `wider` covers every code `narrower` covers.
    fn covers_prefix(wider: ClassPrefix, narrower: ClassPrefix) -> bool {
        if wider.digits() > narrower.digits() {
            return false;
        }
        let factor = 10u32.saturating_pow(u32::from(narrower.digits() - wider.digits()));
        narrower.value() / factor == wider.value()
    }

    fn operation_name(operation: Operation) -> &'static str {
        match operation {
            Operation::Contour => "contour",
            Operation::EdgeBand => "edge band",
            Operation::Holes => "holes",
            Operation::Grooves => "grooves",
            Operation::CupBore => "cup bore",
            Operation::MountPattern => "mounting pattern",
            Operation::Cutout => "cutout",
        }
    }

    fn parse_level(text: &str) -> Level {
        match text {
            "product" => Level::Product,
            "component" => Level::Component,
            "part" => Level::Part,
            "fitting" => Level::Fitting,
            other => panic!("unknown level {other}"),
        }
    }

    fn parse_supply(text: &str) -> Supply {
        match text {
            "sheet" => Supply::MadeFromSheet,
            "linear" => Supply::MadeFromLinear,
            "piece" => Supply::BuyPiece,
            "shop" => Supply::MadeInShop,
            other => panic!("unknown supply {other}"),
        }
    }

    fn parse_measure(text: &str) -> Measure {
        match text {
            "area" => Measure::Area,
            "length" => Measure::Length,
            "count" => Measure::Count,
            other => panic!("unknown measure {other}"),
        }
    }

    fn parse_nesting(text: &str) -> Nesting {
        match text {
            "member" => Nesting::Member,
            "never" => Nesting::Never,
            other => panic!("unknown nesting {other}"),
        }
    }

    fn parse_extent(text: &str) -> Extent {
        match text {
            "free" => Extent::Free,
            "length" => Extent::LengthOnly,
            "none" => Extent::None,
            other => panic!("unknown extent {other}"),
        }
    }

    fn parse_operations(text: &str) -> OperationSet {
        if text == "—" {
            return OperationSet::NONE;
        }
        let operations = text
            .split_whitespace()
            .map(|letter| match letter {
                "C" => Operation::Contour,
                "E" => Operation::EdgeBand,
                "H" => Operation::Holes,
                "G" => Operation::Grooves,
                "U" => Operation::CupBore,
                "M" => Operation::MountPattern,
                "X" => Operation::Cutout,
                other => panic!("unknown operation {other}"),
            })
            .collect::<Vec<_>>();
        OperationSet::of(&operations)
    }

    fn parse_hosts(text: &str) -> Vec<ClassPrefix> {
        if text == "—" {
            return Vec::new();
        }
        text.split(", ")
            .map(|piece| {
                let digits = piece.trim_matches('`').replace('.', "");
                let length = u8::try_from(digits.len()).expect("a prefix of at most six digits");
                ClassPrefix::of(digits.parse().expect("a prefix of digits"), length)
            })
            .collect()
    }

    fn parse_opening(text: &str) -> Option<Opening> {
        match text {
            "closes" => Some(Opening::Closes),
            "—" => None,
            other => panic!("unknown opening {other}"),
        }
    }

    fn parse_mount(text: &str) -> Option<Mount> {
        match text {
            "floor" => Some(Mount::Floor),
            "wall" => Some(Mount::Wall),
            "—" => None,
            other => panic!("unknown mount {other}"),
        }
    }

    fn parse_attach(text: &str) -> Attach {
        match text.trim_matches('`') {
            "face" => Attach::Face,
            "edge" => Attach::Edge,
            "niche" => Attach::Niche,
            "underside" => Attach::Underside,
            "free" | "—" => Attach::Free,
            other => panic!("unknown attach {other}"),
        }
    }

    fn parse_contact(text: &str) -> ContactSet {
        let text = text.trim_matches('`');
        if text == "—" {
            return ContactSet::NONE;
        }
        let contacts = text
            .split_whitespace()
            .map(|word| match word {
                "floor" => Contact::Floor,
                "wall" => Contact::Wall,
                "ceiling" => Contact::Ceiling,
                "underside" => Contact::Underside,
                "surface" => Contact::Surface,
                "face" => Contact::Face,
                "edge" => Contact::Edge,
                "niche" => Contact::Niche,
                other => panic!("unknown contact surface {other}"),
            })
            .collect::<Vec<_>>();
        ContactSet::of(&contacts)
    }

    fn parse_fill(text: &str) -> Option<Fill> {
        match text {
            "w+d" => Some(Fill::WidthAndDepth),
            "h+d" => Some(Fill::HeightAndDepth),
            "w+h" => Some(Fill::WidthAndHeight),
            "—" => None,
            other => panic!("unknown fill {other}"),
        }
    }

    #[test]
    fn a_fitting_class_names_the_surface_it_attaches_to_and_the_rest_stay_free() {
        let support = "50.12".parse::<ClassCode>().expect("a class");
        let foot = "50.12.01".parse::<ClassCode>().expect("a class");
        let rail = "20.06".parse::<ClassCode>().expect("a class");
        let handle = "50.04".parse::<ClassCode>().expect("a class");
        let runner = "50.03.03".parse::<ClassCode>().expect("a class");
        assert_eq!(support.attach(), Attach::Face, "a support clings to a panel face");
        assert_eq!(foot.attach(), Attach::Edge, "an inset foot goes on an edge");
        assert_eq!(rail.attach(), Attach::Niche, "a rail spans a niche");
        assert_eq!(handle.attach(), Attach::Face);
        assert_eq!(runner.attach(), Attach::Underside, "a runner hangs under a drawer");
        let cabinet = "10.01".parse::<ClassCode>().expect("a class");
        assert_eq!(cabinet.attach(), Attach::Free, "a class naming none stays free");
        assert_eq!(ClassCode::UNCLASSIFIED.attach(), Attach::Free);
    }
    #[test]
    fn the_interior_rows_carry_their_contact_surfaces_and_hosts() {
        let exterior = ["85.01", "85.02", "85.03", "85.04", "85.05", "85.06"];
        for text in exterior {
            let code = class(text);
            let row = code.row().unwrap_or_else(|| panic!("{text} is a registry row"));
            assert_eq!(row.parent().map(|parent| parent.to_string()).as_deref(), Some("85"), "{text} parent");
            assert!(code.is_assignable(), "{text} is assignable");
            assert!(!row.label().text(Lang::En).trim().is_empty(), "{text} English label");
            assert!(!row.label().text(Lang::Ru).trim().is_empty(), "{text} Russian label");
            let traits = code.traits().expect("interior rows are classes");
            assert_eq!(traits.level(), Level::Component);
            assert_eq!(traits.supply(), Supply::BuyPiece);
            assert!(!traits.contact().is_empty(), "{text} names at least one contact surface");
        }
        assert!(class("20.01.09").row().is_none(), "an unknown class is still refused");

        let pendant = class("85.01");
        let contacts = pendant.contact();
        assert!(contacts.contains(Contact::Ceiling), "a pendant hangs from the ceiling");
        assert!(contacts.contains(Contact::Underside), "and under a permitted panel");
        assert!(pendant.is_hosted_in(class("10.11")), "a horizontal panel underside carries it");
        assert!(pendant.is_hosted_in(class("10.01")), "a cabinet underside carries it");
        assert!(!pendant.is_hosted_in(class("20.01")), "a worktop does not carry a pendant");
        assert!(contacts.keeps_height(), "a ceiling or underside contact keeps the height");

        let faucet = class("85.02");
        assert!(faucet.contact().contains(Contact::Surface));
        assert!(faucet.is_hosted_in(class("20.01")));
        assert!(!faucet.is_hosted_in(class("10.01.01")));

        let chair = class("80.01");
        assert_eq!(chair.contact(), ContactSet::FLOOR);
        assert!(chair.contact().keeps_height(), "a chair stays in the floor plane");

        let sink = class("60.01");
        assert!(sink.is_hosted_in(class("20.01")), "a sink accepts a worktop host");
        assert!(!sink.is_hosted_in(class("20.02")), "and no other host");
        assert!(!sink.is_hosted_in(class("10.01.01")));

        let handle = class("50.04");
        assert!(handle.contact().contains(Contact::Face), "a handle clings to a face");
        assert!(handle.is_hosted_in(class("10.20")), "a facade carries a handle");
        assert!(!handle.is_hosted_in(class("10.11")), "a shelf does not");
    }
}
