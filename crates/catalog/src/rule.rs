//! Placement rules as typed tables: axes, cells and the checks a package is read through.
//!
//! A workshop's fastener pattern and a supplier's hinge table are data, not code
//! (`docs/domain/technology.md` §5, ADR 0150). A [`RuleTable`] is a closed lookup: typed axes naming
//! the quantities a cell keys on, one answer per cell, and a result whose fields say what kind of
//! value each answer is. Nothing here is an expression — a table cannot compute, it can only answer —
//! so a package is checked once, when it loads, instead of trusted at every call.
//!
//! Three rules are the whole of it:
//!
//! - **completeness**: every combination of the axes is answered by exactly one cell, and a gap is a
//!   refusal naming the axis and the value ([`CatalogError::RuleUncovered`]);
//! - **no overlap**: two cells claiming one combination are refused
//!   ([`CatalogError::RuleOverlap`]);
//! - **the chain**: a rule is answered by the item's own table, then the prototype's, then the
//!   workshop standard's, and the caller is told which one answered ([`Catalogue::rule_for`]).
//!
//! A table is checked in [`RuleTable::new`] without a directory; its item references are checked by
//! [`crate::catalogue::Catalogue::with_rules`], which is the first point that holds both.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use model::ItemId;
use serde::{Deserialize, Serialize};
use units::Length;

use crate::error::CatalogError;
use crate::slug::Slug;

/// The most axes one table may have.
///
/// Four is the widest a printed hinge table gets (overlay, door thickness, plate height, mounting);
/// a fifth axis is a table that was really two, and the limit keeps the load-time check bounded.
pub const MAX_AXES: usize = 4;
/// The most cells one table may hold.
pub const MAX_CELLS: usize = 256;
/// The most result fields one table may declare.
pub const MAX_FIELDS: usize = 8;
/// The most values a closed axis may list.
pub const MAX_AXIS_VALUES: usize = 128;
/// The most positions one axis may hold once its steps or its range are read.
///
/// It is a ceiling on the index space the load-time check walks, not on a length a person may
/// declare: a range of 24 mm is 24 000 micrometres and is nowhere near it.
pub const MAX_AXIS_POSITIONS: usize = 1 << 20;
/// The most positions one fastener pattern yields.
///
/// A pattern is a row on a panel, not a program: a fit that would yield more than this is a mistake
/// in the table, and the cap keeps a wrong span from allocating a list nobody draws.
pub const MAX_POSITIONS: usize = 1_024;

/// The field a fastener table answers its row with: the pattern a run is laid by.
pub const PATTERN_FIELD: &str = "pattern";
/// The axis a fastener table is keyed by: the thickness of the panel the row is drilled into.
pub const THICKNESS_AXIS: &str = "thickness";
/// The field a fastener table answers the least wall it leaves beside a bore with.
pub const MIN_WALL_FIELD: &str = "min-wall";
/// The field a fastener table answers how deep the fastener bites into the panel behind the host.
pub const ENGAGEMENT_FIELD: &str = "engagement";

/// The results a fastener table answers: the row, the wall beside a bore and the depth it bites.
pub const FASTENER_FIELDS: [(&str, FieldType); 3] =
    [(PATTERN_FIELD, FieldType::Positions), (MIN_WALL_FIELD, FieldType::Length), (ENGAGEMENT_FIELD, FieldType::Length)];

/// The two families of placement rule (`technology.md` §5, ADR 0150).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuleFamily {
    /// A workshop pattern: a dowel, a minifix, a confirmat, a shelf pin.
    Fastener,
    /// A supplier table: a hinge or a runner, by its own axes.
    Hardware,
}

impl RuleFamily {
    /// Every family, in the order a card lists them.
    pub const ALL: [Self; 2] = [Self::Fastener, Self::Hardware];

    /// The results a table of this family must answer, with the type each carries.
    ///
    /// The names live here and nowhere else in the code: a derivation asks the family, and a package
    /// whose table omits one is refused when the package is read rather than answering nothing at the
    /// moment a joint is measured (O35, `docs/domain/fasteners.md` §2, §4).
    ///
    /// A fastener answers the row it is laid by (`pattern`), the wall it must leave beside a bore
    /// (`min-wall`), and how deep it bites into the panel behind its host (`engagement`) — the three
    /// numbers the editor's refusals compute from, and all three of them a workshop's own.
    pub const fn fields(self) -> &'static [(&'static str, FieldType)] {
        match self {
            Self::Fastener => &FASTENER_FIELDS,
            Self::Hardware => &[],
        }
    }

    /// The field a table of this family answers a derived row with, when the family has one.
    pub const fn pattern_field(self) -> Option<&'static str> {
        match self {
            Self::Fastener => Some(PATTERN_FIELD),
            Self::Hardware => None,
        }
    }

    /// The axis a caller always knows before it asks, when the family has one.
    pub const fn key_axis(self) -> Option<&'static str> {
        match self {
            Self::Fastener => Some(THICKNESS_AXIS),
            Self::Hardware => None,
        }
    }

    /// What the family is called in a sentence.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Fastener => "a fastener pattern",
            Self::Hardware => "a hardware table",
        }
    }
}

/// Who owns a table, and therefore where it stands in the chain that answers a rule.
///
/// The chain is fixed (`technology.md` §5): the item's own table wins, the prototype's comes next,
/// and the workshop standard is the fallback. The prototype step answers nothing until the
/// prototype records land (Q1, Q2); a table may already name its prototype, so the chain needs no
/// change when they do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleOwner {
    /// The workshop's own pattern, the fallback of the chain.
    Standard,
    /// The record the table belongs to: a hinge, a runner, a fastener.
    Item(ItemId),
    /// A prototype, by the slug the library will carry.
    Prototype(Slug),
}

impl RuleOwner {
    /// The owner in the words a refusal uses.
    pub fn name(&self) -> String {
        match self {
            Self::Standard => "the standard".to_owned(),
            Self::Item(item) => format!("item `{item}`"),
            Self::Prototype(slug) => format!("prototype `{slug}`"),
        }
    }
}

/// What an axis measures.
///
/// The type decides how a written value is read: a length is micrometres, a number is an integer in
/// the base of its own quantity, and a slug is one word out of a closed list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AxisType {
    /// A physical length, stored in micrometres like every other one.
    Length,
    /// An integer in the base of its quantity.
    Number,
    /// One slug of a closed list.
    Slug,
}

impl AxisType {
    /// The type in the words a refusal uses.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Length => "a length",
            Self::Number => "a number",
            Self::Slug => "a word",
        }
    }
}

/// One value of an axis, in the quantity's base integer.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AxisValue {
    /// A length in micrometres.
    Length(Length),
    /// An integer.
    Number(i64),
    /// One slug of a closed list.
    Slug(Slug),
}

impl AxisValue {
    /// The type the value is read as.
    pub const fn ty(&self) -> AxisType {
        match self {
            Self::Length(_) => AxisType::Length,
            Self::Number(_) => AxisType::Number,
            Self::Slug(_) => AxisType::Slug,
        }
    }

    /// The value in the words a refusal uses.
    pub fn text(&self) -> String {
        match self {
            Self::Length(length) => length.to_string(),
            Self::Number(number) => number.to_string(),
            Self::Slug(slug) => slug.to_string(),
        }
    }

    /// The value as a number, when it is one: a length in micrometres, or the integer itself.
    fn number(&self) -> Option<i64> {
        match self {
            Self::Length(length) => Some(length.micrometres()),
            Self::Number(number) => Some(*number),
            Self::Slug(_) => None,
        }
    }
}

/// The closed domain of an axis: what values it holds, in the order it holds them.
///
/// A `Values` axis is a list; a `Steps` axis is a grid whose ends are both on it; a `Range` axis is
/// continuous and a cell spans it half-open, so a range `0..24` is tiled by `[0, 6)`, `[6, 12)`, ….
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AxisDomain {
    /// A closed list of values, sorted by the table's own order.
    Values(Vec<AxisValue>),
    /// A grid: `min`, `min + step`, … up to `max`, which is on the grid.
    Steps {
        /// The first position, in the type's base integer.
        min: i64,
        /// The last position, on the grid.
        max: i64,
        /// The distance between two positions.
        step: i64,
    },
    /// A continuous interval, `min..max`.
    Range {
        /// The first value, included.
        min: i64,
        /// The end of the interval, not included.
        max: i64,
    },
}

/// One axis of a table: the quantity, its type and the values it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleAxis {
    key: Slug,
    ty: AxisType,
    domain: AxisDomain,
}

impl RuleAxis {
    /// An axis, before the table checks it.
    pub fn of(key: Slug, ty: AxisType, domain: AxisDomain) -> Self {
        Self { key, ty, domain }
    }

    /// The quantity's slug: `thickness`, `overlay`, `door-thickness`.
    pub const fn key(&self) -> &Slug {
        &self.key
    }

    /// What the axis measures.
    pub const fn ty(&self) -> AxisType {
        self.ty
    }

    /// The values it holds.
    pub const fn domain(&self) -> &AxisDomain {
        &self.domain
    }

    /// How many positions the axis holds once its domain is read.
    fn size(&self) -> usize {
        match &self.domain {
            AxisDomain::Values(values) => values.len(),
            AxisDomain::Steps { min, max, step } => {
                let span = max.saturating_sub(*min);
                let steps = if *step > 0 { span / *step } else { 0 };
                usize::try_from(steps.saturating_add(1)).unwrap_or(usize::MAX)
            }
            AxisDomain::Range { min, max } => usize::try_from(max.saturating_sub(*min)).unwrap_or(usize::MAX),
        }
    }

    /// Sorts a closed list and refuses the domains a table cannot walk.
    fn normalise(&mut self, table: &str) -> Result<(), CatalogError> {
        let axis = self.key.to_string();
        let reason = |reason: &str| CatalogError::RuleAxis {
            table: table.to_owned(),
            axis: axis.clone(),
            reason: reason.to_owned(),
        };
        match &mut self.domain {
            AxisDomain::Values(values) => {
                if values.is_empty() {
                    return Err(reason("it lists no value"));
                }
                if values.len() > MAX_AXIS_VALUES {
                    return Err(reason(&format!("it lists {} values; the limit is {MAX_AXIS_VALUES}", values.len())));
                }
                if let Some(value) = values.iter().find(|value| value.ty() != self.ty) {
                    return Err(reason(&format!(
                        "the axis is read as {} and the value `{}` is {}",
                        self.ty.name(),
                        value.text(),
                        value.ty().name()
                    )));
                }
                values.sort();
                let mut unique = values.iter();
                if let Some(mut previous) = unique.next() {
                    for value in unique {
                        if value == previous {
                            return Err(reason(&format!("it lists `{}` twice", value.text())));
                        }
                        previous = value;
                    }
                }
            }
            AxisDomain::Steps { min, max, step } => {
                if self.ty == AxisType::Slug {
                    return Err(reason("a grid is a quantity; a closed list of words is `values`"));
                }
                if *step <= 0 {
                    return Err(reason("its step has to be longer than zero"));
                }
                if max < min {
                    return Err(reason("its last position is before its first"));
                }
                if max.saturating_sub(*min) % *step != 0 {
                    return Err(reason("its last position is not on its step"));
                }
            }
            AxisDomain::Range { min, max } => {
                if self.ty == AxisType::Slug {
                    return Err(reason("a range is a quantity; a closed list of words is `values`"));
                }
                if min >= max {
                    return Err(reason("its range has to end after it starts"));
                }
            }
        }
        if self.size() > MAX_AXIS_POSITIONS {
            return Err(reason(&format!("it holds more than {MAX_AXIS_POSITIONS} positions")));
        }
        Ok(())
    }

    /// The position of `value` on the axis's index space.
    fn index(&self, value: &AxisValue) -> Option<usize> {
        match &self.domain {
            AxisDomain::Values(values) => values.iter().position(|listed| listed == value),
            AxisDomain::Steps { min, max, step } => {
                let number = value.number()?;
                if *step <= 0 || number > *max {
                    return None;
                }
                let offset = number.checked_sub(*min)?;
                if offset % *step != 0 {
                    return None;
                }
                usize::try_from(offset / *step).ok()
            }
            AxisDomain::Range { min, max } => {
                let number = value.number()?;
                if number < *min || number >= *max {
                    return None;
                }
                usize::try_from(number - *min).ok()
            }
        }
    }

    /// The index range a cell key covers, when the axis accepts it.
    fn span(&self, key: &AxisKey) -> Result<Range<usize>, SpanRefusal> {
        match &self.domain {
            AxisDomain::Values(values) => {
                let position = |value: &AxisValue| {
                    values.iter().position(|listed| listed == value).ok_or_else(|| SpanRefusal::Outside(value.text()))
                };
                match key {
                    AxisKey::Point(value) => {
                        let index = position(value)?;
                        Ok(index..index.saturating_add(1))
                    }
                    AxisKey::Span { from, to } => {
                        let (start, end) = (position(from)?, position(to)?);
                        if start > end {
                            return Err(SpanRefusal::Empty);
                        }
                        Ok(start..end.saturating_add(1))
                    }
                }
            }
            AxisDomain::Steps { min, max, step } => {
                let position = |value: &AxisValue| {
                    let number = value.number().ok_or_else(|| SpanRefusal::Outside(value.text()))?;
                    let offset = number.checked_sub(*min).ok_or_else(|| SpanRefusal::Outside(value.text()))?;
                    if *step <= 0 || number > *max || offset % *step != 0 {
                        return Err(SpanRefusal::Outside(value.text()));
                    }
                    usize::try_from(offset / *step).map_err(|_| SpanRefusal::Outside(value.text()))
                };
                match key {
                    AxisKey::Point(value) => {
                        let index = position(value)?;
                        Ok(index..index.saturating_add(1))
                    }
                    AxisKey::Span { from, to } => {
                        let (start, end) = (position(from)?, position(to)?);
                        if start > end {
                            return Err(SpanRefusal::Empty);
                        }
                        Ok(start..end.saturating_add(1))
                    }
                }
            }
            AxisDomain::Range { min, max } => {
                let AxisKey::Span { from, to } = key else {
                    return Err(SpanRefusal::Empty);
                };
                let number = |value: &AxisValue| value.number().ok_or_else(|| SpanRefusal::Outside(value.text()));
                let (start, end) = (number(from)?, number(to)?);
                if start < *min {
                    return Err(SpanRefusal::Outside(from.text()));
                }
                if end > *max {
                    return Err(SpanRefusal::Outside(to.text()));
                }
                if start >= end {
                    return Err(SpanRefusal::Empty);
                }
                let start = usize::try_from(start - *min).map_err(|_| SpanRefusal::Empty)?;
                let end = usize::try_from(end - *min).map_err(|_| SpanRefusal::Empty)?;
                Ok(start..end)
            }
        }
    }

    /// The value at `index`, in the words a refusal uses.
    fn value_at(&self, index: usize) -> String {
        match &self.domain {
            AxisDomain::Values(values) => values.get(index).map_or_else(|| index.to_string(), AxisValue::text),
            AxisDomain::Steps { min, step, .. } => {
                let offset = i64::try_from(index).unwrap_or(i64::MAX).saturating_mul(*step);
                format_number(self.ty, min.saturating_add(offset))
            }
            AxisDomain::Range { min, .. } => {
                format_number(self.ty, min.saturating_add(i64::try_from(index).unwrap_or(i64::MAX)))
            }
        }
    }
}

/// Why a cell key cannot be placed on its axis.
enum SpanRefusal {
    /// A value the axis does not hold.
    Outside(String),
    /// A span that covers nothing.
    Empty,
}

/// What kind of value a result field carries (`technology.md` §5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FieldType {
    /// A length in micrometres.
    Length,
    /// An integer in the base of its own quantity.
    Number,
    /// An unsigned count.
    Count,
    /// One word out of the list the field declares.
    Slug,
    /// A record of the directory.
    Item,
    /// A set of positions a fastener pattern yields.
    Positions,
}

impl FieldType {
    /// The type in the words a refusal uses.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Length => "a length",
            Self::Number => "a number",
            Self::Count => "a count",
            Self::Slug => "a word",
            Self::Item => "a record",
            Self::Positions => "a set of positions",
        }
    }
}

/// One result field a table's cells answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleField {
    key: Slug,
    ty: FieldType,
    required: bool,
    options: Vec<Slug>,
}

impl RuleField {
    /// A result field, before the table checks it.
    pub fn new(key: Slug, ty: FieldType, required: bool) -> Self {
        Self { key, ty, required, options: Vec::new() }
    }

    /// The same field with the closed list a `Slug` field answers.
    pub fn with_values(mut self, options: impl IntoIterator<Item = Slug>) -> Self {
        self.options = options.into_iter().collect();
        self
    }

    /// The field's slug.
    pub const fn key(&self) -> &Slug {
        &self.key
    }

    /// What kind of value it carries.
    pub const fn ty(&self) -> FieldType {
        self.ty
    }

    /// Whether every cell has to answer it.
    pub const fn required(&self) -> bool {
        self.required
    }

    /// The closed list a `Slug` field accepts.
    pub fn values(&self) -> &[Slug] {
        &self.options
    }

    /// Refuses a field whose own declaration contradicts its type.
    fn check(&self, table: &str) -> Result<(), CatalogError> {
        let reason = match self.ty {
            FieldType::Slug if self.options.is_empty() => Some("a slug result has to name the values it may answer"),
            FieldType::Slug => {
                let mut seen = BTreeSet::new();
                if self.options.iter().any(|option| !seen.insert(option.clone())) {
                    Some("it lists one value twice")
                } else {
                    None
                }
            }
            _ if !self.options.is_empty() => Some("only a slug result names the values it may answer"),
            _ => None,
        };
        match reason {
            Some(reason) => Err(CatalogError::RuleField {
                table: table.to_owned(),
                field: self.key.to_string(),
                reason: reason.to_owned(),
            }),
            None => Ok(()),
        }
    }
}

/// The answer one cell gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleValue {
    /// A length in micrometres.
    Length(Length),
    /// An integer.
    Number(i64),
    /// An unsigned count.
    Count(u64),
    /// One word out of the field's list.
    Slug(Slug),
    /// A record of the directory.
    Item(ItemId),
    /// A set of positions a fastener pattern yields.
    Positions(Pattern),
}

impl RuleValue {
    /// What kind of value it is.
    pub const fn ty(&self) -> FieldType {
        match self {
            Self::Length(_) => FieldType::Length,
            Self::Number(_) => FieldType::Number,
            Self::Count(_) => FieldType::Count,
            Self::Slug(_) => FieldType::Slug,
            Self::Item(_) => FieldType::Item,
            Self::Positions(_) => FieldType::Positions,
        }
    }
}

/// How a pattern places its positions: from the near edge, or one at each end of the span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternAlign {
    /// The row starts at the setback and walks along the span by the pitch.
    Start,
    /// One position at each end: the setback from the near edge and the least corner from the far.
    Ends,
}

/// A fastener pattern: the row a shop drills, described instead of enumerated.
///
/// The positions follow from the panel's own span, so the table says how the row is built and the
/// panel says how long it is. `setback` is the distance from the panel's edge to the first position,
/// `pitch` the distance between two, and `min_corner` the least distance the last one keeps from the
/// far edge. A row from both ends has no pitch of its own: its two ends are the two positions, and
/// `pitch` is zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    pitch: Length,
    setback: Length,
    min_corner: Length,
    count: PatternCount,
    align: PatternAlign,
}

impl Pattern {
    /// A pattern that walks from the near edge, before the table checks it.
    pub const fn new(pitch: Length, setback: Length, min_corner: Length, count: PatternCount) -> Self {
        Self { pitch, setback, min_corner, count, align: PatternAlign::Start }
    }

    /// A pattern with one position at each end of the span.
    ///
    /// The row is two positions today: `setback` from the near edge and the least corner from the
    /// far one. A pitch is not part of it, so the table writes zero (ADR 0260 anticipated the field).
    pub const fn from_ends(setback: Length, min_corner: Length, count: PatternCount) -> Self {
        Self { pitch: Length::ZERO, setback, min_corner, count, align: PatternAlign::Ends }
    }

    /// The distance from the first position to the second.
    pub const fn pitch(&self) -> Length {
        self.pitch
    }

    /// How the row places its positions.
    pub const fn align(&self) -> PatternAlign {
        self.align
    }

    /// The distance from the panel's edge to the first position.
    pub const fn setback(&self) -> Length {
        self.setback
    }

    /// The least distance the last position keeps from the far edge.
    pub const fn min_corner(&self) -> Length {
        self.min_corner
    }

    /// How many positions the row has.
    pub const fn count(&self) -> &PatternCount {
        &self.count
    }

    /// The positions on a panel `span` long, measured from the near edge.
    ///
    /// A fitted row stops at the last position that keeps `min_corner` from the far edge; a counted
    /// one yields the count it names. The result is capped at [`MAX_POSITIONS`], so a wrong span
    /// cannot allocate a list nobody draws.
    pub fn positions(&self, span: Length) -> Vec<Length> {
        let pitch = self.pitch.micrometres();
        let setback = self.setback.micrometres();
        if setback < 0 {
            return Vec::new();
        }
        if self.align == PatternAlign::Ends {
            let PatternCount::Fixed(2) = self.count else {
                return Vec::new();
            };
            let far = span.micrometres().saturating_sub(self.min_corner.micrometres());
            if far <= setback {
                return Vec::new();
            }
            return vec![Length::from_micrometres(setback), Length::from_micrometres(far)];
        }
        if pitch <= 0 {
            return Vec::new();
        }
        let far = span.micrometres().saturating_sub(self.min_corner.micrometres());
        let count = match self.count {
            PatternCount::Fixed(count) => count,
            PatternCount::Fit if far < setback => 0,
            PatternCount::Fit => {
                let room = far.saturating_sub(setback);
                u32::try_from(room / pitch).unwrap_or(u32::MAX).saturating_add(1)
            }
        };
        let mut positions = Vec::with_capacity((count as usize).min(MAX_POSITIONS));
        for step in 0..count {
            if positions.len() >= MAX_POSITIONS {
                break;
            }
            let offset = setback.saturating_add(i64::from(step).saturating_mul(pitch));
            positions.push(Length::from_micrometres(offset));
        }
        positions
    }

    /// Refuses a pattern a workshop could not drill.
    fn check(&self) -> Result<(), String> {
        if self.setback < Length::ZERO {
            return Err("the setback cannot be behind the edge".to_owned());
        }
        if self.min_corner < Length::ZERO {
            return Err("the corner distance cannot be behind the edge".to_owned());
        }
        if self.setback < self.min_corner {
            return Err(format!(
                "the setback of {} is nearer the edge than the corner distance of {}",
                self.setback, self.min_corner
            ));
        }
        match self.align {
            PatternAlign::Start => {
                if self.pitch <= Length::ZERO {
                    return Err("the pitch has to be longer than zero".to_owned());
                }
                if let PatternCount::Fixed(0) = self.count {
                    return Err("a counted row has to have at least one position".to_owned());
                }
            }
            PatternAlign::Ends => {
                if !matches!(self.count, PatternCount::Fixed(2)) {
                    return Err("a row from both ends has to name two positions".to_owned());
                }
            }
        }
        Ok(())
    }
}

/// How many positions a pattern yields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternCount {
    /// A count the table names.
    Fixed(u32),
    /// As many as fit between the setback and the far edge.
    Fit,
}

/// One key of one cell: a value, or a span of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AxisKey {
    /// One value.
    Point(AxisValue),
    /// A span of values: inclusive on a list or a grid, half-open on a range.
    Span {
        /// The first value.
        from: AxisValue,
        /// The last value, or the first one outside the span on a range.
        to: AxisValue,
    },
}

impl AxisKey {
    /// One value.
    pub fn point(value: AxisValue) -> Self {
        Self::Point(value)
    }

    /// A span of values.
    pub fn span(from: AxisValue, to: AxisValue) -> Self {
        Self::Span { from, to }
    }
}

/// One answer of a table: a key per axis, and the values the cell answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleCell {
    keys: Vec<AxisKey>,
    values: BTreeMap<Slug, RuleValue>,
}

impl RuleCell {
    /// A cell, before the table checks it.
    pub fn new(keys: impl IntoIterator<Item = AxisKey>, values: impl IntoIterator<Item = (Slug, RuleValue)>) -> Self {
        Self { keys: keys.into_iter().collect(), values: values.into_iter().collect() }
    }

    /// One key per axis, in the table's axis order.
    pub fn keys(&self) -> &[AxisKey] {
        &self.keys
    }

    /// What the cell answers, by result field.
    pub const fn values(&self) -> &BTreeMap<Slug, RuleValue> {
        &self.values
    }

    /// One answer, by the field's slug.
    pub fn value(&self, field: &Slug) -> Option<&RuleValue> {
        self.values.get(field)
    }
}

/// The parts of a table, before it is checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleTableParts {
    /// The table's own id: its file name and its identity in the directory.
    pub id: Slug,
    /// The name a person reads.
    pub label: String,
    /// Which family of rule it is.
    pub family: RuleFamily,
    /// The rule it answers: two tables with one rule and one owner is a refusal.
    pub rule: Slug,
    /// Who owns it, and where it stands in the chain.
    pub owner: RuleOwner,
    /// What the cells key on.
    pub axes: Vec<RuleAxis>,
    /// What the cells answer.
    pub fields: Vec<RuleField>,
    /// The answers themselves.
    pub cells: Vec<RuleCell>,
}

/// A checked lookup: typed axes, typed answers, and no combination left or claimed twice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleTable {
    id: Slug,
    label: String,
    family: RuleFamily,
    rule: Slug,
    owner: RuleOwner,
    axes: Vec<RuleAxis>,
    fields: Vec<RuleField>,
    cells: Vec<RuleCell>,
    /// The index range each cell covers, in the axes' own order: what `apply` matches and what the
    /// load-time tiling check walks.
    boxes: Vec<Vec<Range<usize>>>,
}

impl RuleTable {
    /// Checks a table and builds it, refusing a gap or an overlap by the axis it starts on.
    pub fn new(parts: RuleTableParts) -> Result<Self, CatalogError> {
        let RuleTableParts { id, label, family, rule, owner, mut axes, fields, cells } = parts;
        let table = id.to_string();
        if label.trim().is_empty() {
            return Err(CatalogError::Empty { row: "a rule table label" });
        }
        if axes.is_empty() {
            return Err(CatalogError::RuleAxes { table });
        }
        if axes.len() > MAX_AXES {
            return Err(CatalogError::RuleTooManyAxes { table, count: axes.len(), limit: MAX_AXES });
        }
        let mut named = BTreeSet::new();
        for axis in &axes {
            if !named.insert(axis.key().clone()) {
                return Err(CatalogError::RuleDuplicateAxis { table, axis: axis.key().to_string() });
            }
        }
        for axis in &mut axes {
            axis.normalise(&table)?;
        }
        if fields.is_empty() {
            return Err(CatalogError::RuleFields { table });
        }
        if fields.len() > MAX_FIELDS {
            return Err(CatalogError::RuleTooManyFields { table, count: fields.len(), limit: MAX_FIELDS });
        }
        let mut answered = BTreeSet::new();
        for field in &fields {
            if !answered.insert(field.key().clone()) {
                return Err(CatalogError::RuleDuplicateField { table, field: field.key().to_string() });
            }
            field.check(&table)?;
        }
        // A family that derives a row says what it must answer and what the derivation can always
        // name: refused here, once, instead of answering nothing while a joint is measured (O35).
        for (field, ty) in family.fields() {
            if !fields.iter().any(|declared| declared.key().as_str() == *field && declared.ty() == *ty) {
                return Err(CatalogError::RuleFamilyField { table, family: family.name(), field: (*field).to_owned() });
            }
        }
        if let Some(axis) = family.key_axis()
            && !axes.iter().any(|declared| declared.key().as_str() == axis)
        {
            return Err(CatalogError::RuleFamilyAxis { table, family: family.name(), axis: axis.to_owned() });
        }
        if cells.is_empty() {
            return Err(CatalogError::RuleCells { table });
        }
        if cells.len() > MAX_CELLS {
            return Err(CatalogError::RuleTooManyCells { table, count: cells.len(), limit: MAX_CELLS });
        }
        let mut boxes = Vec::with_capacity(cells.len());
        for (number, cell) in cells.iter().enumerate() {
            let cell_number = number.saturating_add(1);
            if cell.keys().len() != axes.len() {
                return Err(CatalogError::RuleKeyCount {
                    table,
                    cell: cell_number,
                    keys: cell.keys().len(),
                    axes: axes.len(),
                });
            }
            let mut box_ = Vec::with_capacity(axes.len());
            for (axis, key) in axes.iter().zip(cell.keys()) {
                match axis.span(key) {
                    Ok(range) => box_.push(range),
                    Err(SpanRefusal::Empty) => {
                        return Err(CatalogError::RuleKeyEmpty { table, axis: axis.key().to_string() });
                    }
                    Err(SpanRefusal::Outside(value)) => {
                        return Err(CatalogError::RuleKeyOutside { table, axis: axis.key().to_string(), value });
                    }
                }
            }
            for (key, value) in cell.values() {
                let Some(field) = fields.iter().find(|field| field.key() == key) else {
                    return Err(CatalogError::RuleUnknownField { table, cell: cell_number, field: key.to_string() });
                };
                if value.ty() != field.ty() {
                    return Err(CatalogError::RuleValue {
                        table: table.clone(),
                        field: key.to_string(),
                        reason: format!(
                            "the cell answers {} and the result is {}",
                            value.ty().name(),
                            field.ty().name()
                        ),
                    });
                }
                if let RuleValue::Slug(slug) = value
                    && !field.values().contains(slug)
                {
                    return Err(CatalogError::RuleUnknownSlug {
                        table: table.clone(),
                        field: key.to_string(),
                        slug: slug.to_string(),
                    });
                }
                if let RuleValue::Positions(pattern) = value
                    && let Err(reason) = pattern.check()
                {
                    return Err(CatalogError::RuleValue { table: table.clone(), field: key.to_string(), reason });
                }
            }
            for field in &fields {
                if field.required() && !cell.values().contains_key(field.key()) {
                    return Err(CatalogError::RuleMissingField {
                        table,
                        cell: cell_number,
                        field: field.key().to_string(),
                    });
                }
            }
            boxes.push(box_);
        }
        check_tiling(&axes, &boxes, &table)?;
        Ok(Self { id, label, family, rule, owner, axes, fields, cells, boxes })
    }

    /// The table's own id.
    pub const fn id(&self) -> &Slug {
        &self.id
    }

    /// The name a person reads.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Which family of rule it is.
    pub const fn family(&self) -> RuleFamily {
        self.family
    }

    /// The rule it answers, which is what the owner chain matches on.
    pub const fn rule(&self) -> &Slug {
        &self.rule
    }

    /// Who owns it.
    pub const fn owner(&self) -> &RuleOwner {
        &self.owner
    }

    /// What its cells key on.
    pub fn axes(&self) -> &[RuleAxis] {
        &self.axes
    }

    /// What its cells answer.
    pub fn fields(&self) -> &[RuleField] {
        &self.fields
    }

    /// Its answers.
    pub fn cells(&self) -> &[RuleCell] {
        &self.cells
    }

    /// The cell that answers one combination, by the axes' slugs.
    ///
    /// Every axis has to be given a value, and a value the axis does not hold is a refusal rather
    /// than a miss: a caller that invented a thickness has a bug, not a table that ran out.
    pub fn apply(&self, inputs: &BTreeMap<Slug, AxisValue>) -> Result<&RuleCell, CatalogError> {
        let table = self.id.to_string();
        for key in inputs.keys() {
            if !self.axes.iter().any(|axis| axis.key() == key) {
                return Err(CatalogError::RuleNoAxis { table, axis: key.to_string() });
            }
        }
        let mut wanted = Vec::with_capacity(self.axes.len());
        for axis in &self.axes {
            let value = inputs
                .get(axis.key())
                .ok_or_else(|| CatalogError::RuleAxisMissing { table: table.clone(), axis: axis.key().to_string() })?;
            let index = axis.index(value).ok_or_else(|| CatalogError::RuleOutside {
                table: table.clone(),
                axis: axis.key().to_string(),
                value: value.text(),
            })?;
            wanted.push(index);
        }
        for (cell, box_) in self.cells.iter().zip(&self.boxes) {
            if box_.iter().zip(&wanted).all(|(range, index)| range.contains(index)) {
                return Ok(cell);
            }
        }
        // The load-time check promises this cannot happen; a table built some other way may still
        // answer nothing, and a sentence beats a panic.
        Err(CatalogError::RuleUnanswered { table })
    }
}

/// Every rule table the connected packages declare.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleRegistry {
    rows: BTreeMap<Slug, RuleTable>,
}

impl RuleRegistry {
    /// Builds the registry, refusing an id two tables claim and two tables answering one rule for
    /// one owner.
    pub fn new(rows: impl IntoIterator<Item = RuleTable>) -> Result<Self, CatalogError> {
        let mut registry = Self::default();
        let mut owners: BTreeSet<(Slug, RuleFamily, String)> = BTreeSet::new();
        for row in rows {
            if registry.rows.contains_key(row.id()) {
                return Err(CatalogError::DuplicateRule { id: row.id().to_string() });
            }
            let claim = (row.rule().clone(), row.family(), row.owner().name());
            if !owners.insert(claim) {
                return Err(CatalogError::RuleOwnerClaimed { rule: row.rule().to_string(), owner: row.owner().name() });
            }
            registry.rows.insert(row.id().clone(), row);
        }
        Ok(registry)
    }

    /// The table with `id`, when a package declares it.
    pub fn get(&self, id: &str) -> Option<&RuleTable> {
        self.rows.get(&Slug::new(id).ok()?)
    }

    /// The table that answers `rule` for `owner`, when one does.
    pub fn of(&self, rule: &Slug, family: RuleFamily, owner: &RuleOwner) -> Option<&RuleTable> {
        self.rows.values().find(|row| row.rule() == rule && row.family() == family && row.owner() == owner)
    }

    /// Every table, in id order.
    pub fn iter(&self) -> impl Iterator<Item = &RuleTable> {
        self.rows.values()
    }

    /// How many tables the directory carries.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether no package declares a table.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// Refuses a table that leaves a combination unanswered or answers one twice.
fn check_tiling(axes: &[RuleAxis], boxes: &[Vec<Range<usize>>], table: &str) -> Result<(), CatalogError> {
    // Overlap first: it is the refusal a person fixes by deleting a row.
    for (index, left) in boxes.iter().enumerate() {
        for right in boxes.iter().skip(index.saturating_add(1)) {
            let mut shared: Option<(usize, usize)> = None;
            let mut overlap = true;
            for (axis, (left, right)) in left.iter().zip(right).enumerate() {
                let low = left.start.max(right.start);
                let high = left.end.min(right.end);
                if low >= high {
                    overlap = false;
                    break;
                }
                shared.get_or_insert((axis, low));
            }
            if let (true, Some((axis, value))) = (overlap, shared) {
                return Err(CatalogError::RuleOverlap {
                    table: table.to_owned(),
                    axis: axes.get(axis).map_or_else(String::new, |axis| axis.key().to_string()),
                    value: axes.get(axis).map_or_else(String::new, |axis| axis.value_at(value)),
                });
            }
        }
    }
    let clip: Vec<Range<usize>> = axes.iter().map(|axis| 0..axis.size()).collect();
    let all: Vec<&[Range<usize>]> = boxes.iter().map(Vec::as_slice).collect();
    match uncovered(&clip, &all, 0) {
        Some((axis, value)) => Err(CatalogError::RuleUncovered {
            table: table.to_owned(),
            axis: axes.get(axis).map_or_else(String::new, |axis| axis.key().to_string()),
            value: axes.get(axis).map_or_else(String::new, |axis| axis.value_at(value)),
        }),
        None => Ok(()),
    }
}

/// The first point of `clip` no box covers, found by cutting the clip at the boxes' own boundaries.
///
/// Every cut falls where a cell starts or ends, so the recursion visits the arrangement's slabs
/// instead of its points, and a table that tiles does so in one pass per cell.
fn uncovered(clip: &[Range<usize>], boxes: &[&[Range<usize>]], depth: usize) -> Option<(usize, usize)> {
    if boxes.is_empty() {
        let axis = depth.min(clip.len().saturating_sub(1));
        return Some((axis, clip.get(axis).map_or(0, |range| range.start)));
    }
    let covered = boxes
        .iter()
        .any(|box_| box_.iter().zip(clip).all(|(range, clip)| range.start <= clip.start && clip.end <= range.end));
    if covered || depth >= clip.len() {
        return None;
    }
    let range = clip.get(depth)?;
    let mut bounds = vec![range.start, range.end];
    for box_ in boxes {
        let Some(slot) = box_.get(depth) else { continue };
        if slot.start > range.start && slot.start < range.end {
            bounds.push(slot.start);
        }
        if slot.end > range.start && slot.end < range.end {
            bounds.push(slot.end);
        }
    }
    bounds.sort_unstable();
    bounds.dedup();
    for (start, end) in bounds.iter().copied().zip(bounds.iter().copied().skip(1)) {
        if start >= end {
            continue;
        }
        let active: Vec<&[Range<usize>]> = boxes
            .iter()
            .copied()
            .filter(|box_| box_.get(depth).is_some_and(|slot| slot.start <= start && slot.end >= end))
            .collect();
        if active.is_empty() {
            return Some((depth, start));
        }
        let mut inner = clip.to_vec();
        let Some(slot) = inner.get_mut(depth) else { return Some((depth, start)) };
        *slot = start..end;
        if let Some(found) = uncovered(&inner, &active, depth.saturating_add(1)) {
            return Some(found);
        }
    }
    None
}

/// A number of a typed axis, in the words a refusal uses.
fn format_number(ty: AxisType, number: i64) -> String {
    match ty {
        AxisType::Length => Length::from_micrometres(number).to_string(),
        _ => number.to_string(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn slug(text: &str) -> Slug {
        Slug::new(text).expect("a slug")
    }

    fn millimetres(value: i64) -> Length {
        Length::from_micrometres(value.saturating_mul(1_000))
    }

    fn length(value: i64) -> AxisValue {
        AxisValue::Length(millimetres(value))
    }

    /// A System 32 side panel: a thickness grid and a row of shelf pins that fits the panel.
    fn system_32() -> RuleTable {
        let axes = vec![RuleAxis::of(
            slug("thickness"),
            AxisType::Length,
            AxisDomain::Steps {
                min: millimetres(16).micrometres(),
                max: millimetres(22).micrometres(),
                step: millimetres(2).micrometres(),
            },
        )];
        let fields = vec![
            RuleField::new(slug("length"), FieldType::Length, true),
            RuleField::new(slug("pattern"), FieldType::Positions, true),
            RuleField::new(slug("min-wall"), FieldType::Length, true),
            RuleField::new(slug("engagement"), FieldType::Length, true),
        ];
        let cells = [16, 18, 20, 22]
            .into_iter()
            .map(|thickness| {
                let pattern = Pattern::new(millimetres(32), millimetres(37), millimetres(32), PatternCount::Fit);
                RuleCell::new(
                    [AxisKey::point(length(thickness))],
                    [
                        (slug("length"), RuleValue::Length(millimetres(thickness.saturating_add(2)))),
                        (slug("pattern"), RuleValue::Positions(pattern)),
                        (slug("min-wall"), RuleValue::Length(millimetres(4))),
                        (slug("engagement"), RuleValue::Length(millimetres(12))),
                    ],
                )
            })
            .collect();
        RuleTable::new(RuleTableParts {
            id: slug("system-32-side"),
            label: "System 32 row on a side panel".to_owned(),
            family: RuleFamily::Fastener,
            rule: slug("side-panel-pattern"),
            owner: RuleOwner::Standard,
            axes,
            fields,
            cells,
        })
        .expect("a complete table")
    }

    /// A supplier hinge table: overlay by a half-open range, door thickness on a grid.
    fn hinge(cells: Vec<RuleCell>) -> Result<RuleTable, CatalogError> {
        let axes = vec![
            RuleAxis::of(
                slug("overlay"),
                AxisType::Length,
                AxisDomain::Range { min: millimetres(0).micrometres(), max: millimetres(24).micrometres() },
            ),
            RuleAxis::of(
                slug("door-thickness"),
                AxisType::Length,
                AxisDomain::Steps {
                    min: millimetres(16).micrometres(),
                    max: millimetres(22).micrometres(),
                    step: millimetres(2).micrometres(),
                },
            ),
        ];
        let fields = vec![
            RuleField::new(slug("plate"), FieldType::Item, true),
            RuleField::new(slug("cup"), FieldType::Length, true),
            RuleField::new(slug("mounting"), FieldType::Slug, false).with_values([
                slug("overlay"),
                slug("inset"),
                slug("half-overlay"),
            ]),
            RuleField::new(slug("pattern"), FieldType::Positions, false),
        ];
        RuleTable::new(RuleTableParts {
            id: slug("cup-hinge-110"),
            label: "Cup hinge 110".to_owned(),
            family: RuleFamily::Hardware,
            rule: slug("cup-hinge"),
            owner: RuleOwner::Standard,
            axes,
            fields,
            cells,
        })
    }

    fn hinge_cell(overlay: (i64, i64), thickness: i64) -> RuleCell {
        RuleCell::new(
            [AxisKey::span(length(overlay.0), length(overlay.1)), AxisKey::point(length(thickness))],
            [
                (slug("plate"), RuleValue::Item(ItemId::new(7, 3).expect("an item id"))),
                (slug("cup"), RuleValue::Length(millimetres(35))),
                (slug("mounting"), RuleValue::Slug(slug("overlay"))),
            ],
        )
    }

    #[test]
    fn a_system_32_table_answers_a_thickness_and_yields_the_expected_positions() {
        let table = system_32();
        let mut inputs = BTreeMap::new();
        inputs.insert(slug("thickness"), length(18));
        let cell = table.apply(&inputs).expect("the 18 mm cell");
        let expected = Pattern::new(millimetres(32), millimetres(37), millimetres(32), PatternCount::Fit);
        assert_eq!(cell.value(&slug("pattern")), Some(&RuleValue::Positions(expected.clone())));
        let positions: Vec<i64> =
            expected.positions(millimetres(720)).into_iter().map(|position| position.micrometres() / 1_000).collect();
        assert_eq!(positions.first(), Some(&37), "the row starts at the setback");
        assert_eq!(positions.last(), Some(&677), "and stops before the far corner");
        assert_eq!(positions.len(), 21, "37 + 20 x 32 mm");
        assert!(positions.windows(2).all(|pair| pair[1] - pair[0] == 32), "one pitch apart");
    }

    #[test]
    fn a_row_from_both_ends_places_one_position_at_each_setback() {
        let pattern = Pattern::from_ends(millimetres(37), millimetres(37), PatternCount::Fixed(2));
        let positions: Vec<i64> =
            pattern.positions(millimetres(500)).into_iter().map(|position| position.micrometres() / 1_000).collect();
        assert_eq!(positions, vec![37, 463], "37 mm from each end of a 500 mm edge");
        assert_eq!(pattern.pitch(), Length::ZERO, "a two-end row has no pitch of its own");
        assert_eq!(pattern.align(), PatternAlign::Ends);
        assert!(pattern.positions(millimetres(74)).is_empty(), "two positions at the same millimetre are one hole");
        assert_eq!(
            Pattern::from_ends(millimetres(37), millimetres(37), PatternCount::Fixed(2)).check(),
            Ok(()),
            "two positions from both ends are a row a shop can drill"
        );
        assert!(
            Pattern::from_ends(millimetres(37), millimetres(37), PatternCount::Fit).check().is_err(),
            "a fitted row has no pair of ends to put two positions on"
        );
    }

    #[test]
    fn a_step_axis_and_a_range_tile_their_own_domains() {
        // Four door thicknesses, six overlay quarters: a table that tiles one and not the other is
        // refused, and the refusal names the axis that ran out.
        let mut cells = Vec::new();
        for thickness in [16, 18, 20, 22] {
            for (from, to) in [(0, 6), (6, 12), (12, 18), (18, 24)] {
                cells.push(hinge_cell((from, to), thickness));
            }
        }
        let table = hinge(cells).expect("a complete table");
        let mut inputs = BTreeMap::new();
        inputs.insert(slug("overlay"), length(9));
        inputs.insert(slug("door-thickness"), length(20));
        let cell = table.apply(&inputs).expect("the cell for a 9 mm overlay on a 20 mm door");
        assert_eq!(cell.value(&slug("cup")), Some(&RuleValue::Length(millimetres(35))));
    }

    #[test]
    fn an_uncovered_door_thickness_is_refused_with_the_axis_named() {
        // Every overlay quarter is answered, and the 20 mm door is not.
        let mut cells = Vec::new();
        for thickness in [16, 18, 22] {
            for (from, to) in [(0, 6), (6, 12), (12, 18), (18, 24)] {
                cells.push(hinge_cell((from, to), thickness));
            }
        }
        let refusal = hinge(cells).expect_err("the 20 mm door has no cell");
        let sentence = refusal.to_string();
        assert!(sentence.contains("door-thickness"), "the axis is named: {sentence}");
        assert!(sentence.contains("20 mm"), "and the value nothing answers: {sentence}");
    }

    #[test]
    fn an_uncovered_overlay_is_refused_with_the_axis_named() {
        // The two outer quarters are answered for every thickness and the middle is not.
        let mut cells = Vec::new();
        for thickness in [16, 18, 20, 22] {
            for (from, to) in [(0, 6), (18, 24)] {
                cells.push(hinge_cell((from, to), thickness));
            }
        }
        let refusal = hinge(cells).expect_err("the middle of the overlay range is a gap");
        let sentence = refusal.to_string();
        assert!(sentence.contains("overlay"), "the axis is named: {sentence}");
        assert!(sentence.contains("6 mm"), "and the first value nothing answers: {sentence}");
    }

    #[test]
    fn two_cells_claiming_one_combination_are_refused() {
        let mut cells = Vec::new();
        for thickness in [16, 18, 20, 22] {
            for (from, to) in [(0, 6), (6, 12), (12, 18), (18, 24)] {
                cells.push(hinge_cell((from, to), thickness));
            }
        }
        cells.push(hinge_cell((0, 6), 18));
        let refusal = hinge(cells).expect_err("one combination, one answer");
        assert!(refusal.to_string().contains("two cells claim"), "{refusal}");
    }

    #[test]
    fn a_key_off_its_axis_is_refused_with_the_axis_and_the_value() {
        let mut cells = Vec::new();
        for thickness in [16, 18, 20, 22] {
            for (from, to) in [(0, 6), (6, 12), (12, 18), (18, 24)] {
                cells.push(hinge_cell((from, to), thickness));
            }
        }
        // 19 mm is not on the 2 mm door-thickness grid.
        cells.push(hinge_cell((0, 6), 19));
        let refusal = hinge(cells).expect_err("19 mm is not one of the table's values");
        let sentence = refusal.to_string();
        assert!(sentence.contains("door-thickness") && sentence.contains("19 mm"), "{sentence}");
    }

    #[test]
    fn a_range_axis_needs_a_span_and_a_grid_does_not() {
        let mut cells = Vec::new();
        for thickness in [16, 18, 20, 22] {
            for (from, to) in [(0, 6), (6, 12), (12, 18), (18, 24)] {
                cells.push(hinge_cell((from, to), thickness));
            }
        }
        // A point on the continuous overlay axis covers nothing: a range is tiled by spans.
        cells.push(RuleCell::new(
            [AxisKey::point(length(9)), AxisKey::point(length(16))],
            [
                (slug("plate"), RuleValue::Item(ItemId::new(7, 3).expect("an item id"))),
                (slug("cup"), RuleValue::Length(millimetres(35))),
            ],
        ));
        let refusal = hinge(cells).expect_err("a point cannot key a range");
        assert!(refusal.to_string().contains("overlay"), "{refusal}");
    }

    #[test]
    fn a_cell_that_omits_a_required_result_is_refused() {
        let mut cells = Vec::new();
        for thickness in [16, 18, 20, 22] {
            for (from, to) in [(0, 6), (6, 12), (12, 18), (18, 24)] {
                cells.push(hinge_cell((from, to), thickness));
            }
        }
        // A cell that answers no plate: the table says every cell has one.
        cells.push(RuleCell::new(
            [AxisKey::span(length(0), length(6)), AxisKey::point(length(16))],
            [(slug("cup"), RuleValue::Length(millimetres(35)))],
        ));
        let refusal = hinge(cells).expect_err("the plate is required");
        assert!(refusal.to_string().contains("plate"), "{refusal}");
    }

    #[test]
    fn a_slug_outside_its_list_is_refused() {
        let mut cells = Vec::new();
        for thickness in [16, 18, 20, 22] {
            for (from, to) in [(0, 6), (6, 12), (12, 18), (18, 24)] {
                cells.push(hinge_cell((from, to), thickness));
            }
        }
        cells.push(RuleCell::new(
            [AxisKey::span(length(0), length(6)), AxisKey::point(length(16))],
            [
                (slug("plate"), RuleValue::Item(ItemId::new(7, 3).expect("an item id"))),
                (slug("cup"), RuleValue::Length(millimetres(35))),
                (slug("mounting"), RuleValue::Slug(slug("bought"))),
            ],
        ));
        let refusal = hinge(cells).expect_err("`bought` is not a mounting form");
        assert!(refusal.to_string().contains("bought"), "{refusal}");
    }

    #[test]
    fn a_pattern_that_cannot_be_drilled_is_refused() {
        let mut cells = Vec::new();
        for thickness in [16, 18, 20, 22] {
            for (from, to) in [(0, 6), (6, 12), (12, 18), (18, 24)] {
                cells.push(hinge_cell((from, to), thickness));
            }
        }
        // The setback is nearer the edge than the corner distance it promises.
        cells.push(RuleCell::new(
            [AxisKey::span(length(6), length(12)), AxisKey::point(length(16))],
            [
                (slug("plate"), RuleValue::Item(ItemId::new(7, 3).expect("an item id"))),
                (slug("cup"), RuleValue::Length(millimetres(35))),
                (
                    slug("pattern"),
                    RuleValue::Positions(Pattern::new(
                        millimetres(32),
                        millimetres(10),
                        millimetres(37),
                        PatternCount::Fit,
                    )),
                ),
            ],
        ));
        let refusal = hinge(cells).expect_err("a 10 mm setback cannot keep a 37 mm corner");
        assert!(refusal.to_string().contains("pattern"), "{refusal}");
    }

    #[test]
    fn an_input_outside_its_axis_is_a_refusal_not_a_miss() {
        let table = system_32();
        let mut inputs = BTreeMap::new();
        inputs.insert(slug("thickness"), length(17));
        let refusal = table.apply(&inputs).expect_err("17 mm is off the grid");
        assert!(refusal.to_string().contains("17 mm"), "{refusal}");

        let mut missing = BTreeMap::new();
        missing.insert(slug("width"), length(18));
        let refusal = table.apply(&missing).expect_err("`width` is not an axis");
        assert!(refusal.to_string().contains("width"), "{refusal}");
    }

    #[test]
    fn a_rule_chain_refuses_two_tables_for_one_owner() {
        let mut rows = vec![system_32()];
        let mut second = system_32();
        second.id = slug("system-32-front");
        rows.push(second);
        let refusal = RuleRegistry::new(rows).expect_err("one rule, one standard table");
        assert!(refusal.to_string().contains("side-panel-pattern"), "{refusal}");
    }
}
