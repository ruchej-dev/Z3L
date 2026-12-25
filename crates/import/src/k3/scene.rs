//! The scene tree: what a block is placed as, and the groups it is placed under.
//!
//! The tree sits at the end of section six as a count and then length-delimited nodes. A node's kind
//! says what it is: a placed instance of a prototype (type 6), a line (type 2), a group (type 7) or a
//! panel container (type 14) whose children are one board's parts.
//!
//! The two things that make this tree unusual are worth stating before the code. Every matrix is
//! **world**, a leaf's included: applying a leaf's matrix alone reproduces section 2's box, so a
//! parent's matrix is never multiplied in again. And a group's or a panel's own framing starts after a
//! prefix whose meaning is not decoded, so the matrix is found from its own last row and proved by
//! the children fitting exactly to the end of the node.

use crate::error::ImportError;
use crate::k3::class::{self, PanelType};
use crate::k3::pool::{Pool, Prototype};
use crate::k3::{bytes, container, malformed};

/// The bytes a type-6 node spends after its matrix: two unknown bytes, a block code, a box and an
/// index.
const INSTANCE_SUFFIX: usize = 184;

/// The bytes a type-2 node spends before its two world points.
const LINE_POINTS: usize = 48;

/// The bytes a unit's header spends before its kind: its four-byte tag and ten zeros.
const UNIT_KIND: usize = 25;

/// The header field that states the length of the unit's own block.
const UNIT_BLOCK: usize = 23;

/// The header field that states the material or the bought record the unit names.
const UNIT_RECORD: usize = 27;

/// The header field that states a board's position code.
const UNIT_POSITION: usize = 31;

/// The header field that states a board's own percentage.
const UNIT_FINISH: usize = 35;

/// The kind a unit's header states for a board.
const KIND_BOARD: u16 = 61;

/// The most nodes one tree may hold, so a corrupt count cannot ask for an allocation.
const MAX_NODES: usize = 100_000;

/// The most levels the tree may nest.
const MAX_DEPTH: usize = 128;

/// The end of a node's payload where a type-6 matrix begins, counted back from the node's end.
const MATRIX_FROM_END: usize = INSTANCE_SUFFIX;

/// How far a matrix's last row may be from `[0, 0, 0, 1]` and still be one, as a number.
const AFFINE_TOLERANCE: f64 = 1.0e-9;

/// How far a leaf's stated box may be from the box of what it names, in millimetres.
///
/// A prototype's box is the file's own rounded number and may be wider than the surface it draws, so
/// the check is containment inside this tolerance and never an equality.
const SOLID_TOLERANCE: f64 = 0.5;

/// Where a group's child count lies, counted forward from the start of its matrix.
const GROUP_CHILDREN: usize = 176;
const GROUP_CHILDREN_START: usize = 180;

/// The word a panel container's stated trailer opens with, and the length word beside it.
///
/// A 7.x panel container's children end exactly on its node; an 8.x one writes a block after them
/// that states its own length: a kind word, then a length word whose high bit says a block is
/// present, then that many bytes. The 8.0 wardrobe writes the empty statement — kind `0`, length
/// `0` — and the 8.0 kitchen writes kind `2` and a block of 326 to 612 bytes (K27).
const PANEL_TRAILER_KIND: u32 = 2;

/// The bit of a trailer's length word that says a block follows it.
const PANEL_TRAILER_PRESENT: u32 = 0x8000_0000;

/// The bytes a trailer states itself with, kind word and length word together.
const PANEL_TRAILER_HEAD: usize = 8;

/// One node of the tree.
#[derive(Clone, Debug)]
pub struct Node {
    /// The byte the node starts at, relative to section six.
    pub offset: usize,
    /// What the node is.
    pub kind: Kind,
}

/// What one placed part of a board is, as the part's own prefix states it.
///
/// The state is the second byte of a type-6 payload: `1` for a board's blank, `3` or `4` for one of
/// the edge bands glued to it (the value differs between the samples), and something else for a
/// hinge, a rail or any other part the file places. It is the file's own word for what the part is,
/// so a band is not guessed from being thinner than a millimetre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// A board's blank: the slab the outline is read from.
    Blank,
    /// One of the blank's edge bands.
    Band,
    /// Anything else the file places.
    Other(u8),
}

impl Part {
    /// What the prefix's byte says the part is.
    pub const fn of(byte: u8) -> Self {
        match byte {
            1 => Self::Blank,
            3 | 4 => Self::Band,
            other => Self::Other(other),
        }
    }

    /// The byte the file wrote, so a diagnostic can name a part this build does not classify.
    pub const fn byte(self) -> u8 {
        match self {
            Self::Blank => 1,
            Self::Band => 3,
            Self::Other(byte) => byte,
        }
    }
}

/// The drilling a K3 segment states: two bores and where the line's start stands (K30).
///
/// A K3 `FixHole` value is `[h1],d1,[h2],d2,{x|y|z}` in its documentation; in the files measured
/// the first four fields are the two depths and diameters and the fifth is the fixing record the
/// line belongs to (or zero for a free hole). A negative depth is the same bore with its direction
/// reversed, which is why the line's own two points span `|h1| + |h2|` and the start stands `|h2|`
/// along the line from `from`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineDrill {
    /// The response bore behind the start: depth and diameter, when the file states it.
    pub near: Option<(units::Length, units::Length)>,
    /// The main bore ahead of the start: depth and diameter, when the file states it.
    pub far: Option<(units::Length, units::Length)>,
    /// How far along the line's direction the start stands from `from`.
    pub start: units::Length,
    /// The line's own length, which is the span of the two bores.
    pub length: units::Length,
}

/// What a node is.
#[derive(Clone, Debug)]
pub enum Kind {
    /// A placed prototype: a world matrix and the block it draws.
    Instance {
        /// What the part is, as its own prefix says.
        part: Part,
        /// The block's index in the geometry pool.
        block: u32,
        /// The prototype the file names, as the leaf itself writes it.
        prototype: u32,
        /// The node's world matrix, row-major, in millimetres.
        matrix: [f64; 16],
        /// The block's own box, `[xmin, ymin, zmin, xmax, ymax, zmax]` in its local frame.
        local_box: [f64; 6],
        /// The code the file writes beside the index, which is a check and not a reference.
        code: u16,
    },
    /// A placed prototype the file states as parameters rather than as a block of meshes.
    ///
    /// The leaf states the solid's own box, so the parameters are proved by the geometry the file
    /// itself gives them: a cylinder of radius `a`, height `b` and `c` sides whose box is
    /// `2a × 2a × b`, or a box `a × b × c`.
    Solid {
        /// What the part is, as its own prefix says.
        part: Part,
        /// The prototype the file names, as the leaf itself writes it.
        prototype: u32,
        /// The solid the parameters state.
        shape: Prototype,
        /// The node's world matrix, row-major, in millimetres.
        matrix: [f64; 16],
        /// The solid's own box, as the leaf states it.
        local_box: [f64; 6],
    },
    /// A node whose type this build does not read, kept only for its own length.
    ///
    /// `1.k3` writes type 0 and type 8 nodes among a board's machining, and a reader that refuses
    /// them cannot open the file at all. The type is kept so a diagnostic can name it, and nothing is
    /// made of it: the node advances the cursor by its declared size and the conversion counts it.
    Opaque {
        /// The type the file writes.
        kind: u16,
    },
    /// A guide or a drilling segment: two points in the world, already in millimetres.
    Line {
        /// The first point.
        from: [f64; 3],
        /// The second point.
        to: [f64; 3],
        /// The bores the file states for this segment, when it states any (K30).
        drilling: Option<LineDrill>,
    },
    /// A group of nodes, or a panel and its parts.
    Group {
        /// Whether the group is a panel container.
        panel: bool,
        /// The unit the group is, when its own block says so.
        unit: Option<Unit>,
        /// The group's world matrix, row-major.
        matrix: [f64; 16],
        /// The group's raw box, whose meaning is not decoded.
        raw_box: [f64; 6],
        /// The nodes under it, in order.
        children: Vec<Node>,
    },
}

/// What a unit's own attribute block says about the unit.
///
/// The block is what makes a group a *unit* rather than a plain container: it opens with a tag,
/// states the length of its own block, the kind of thing the unit is, the material or bought record it
/// names, and — on a board — the position code from which the classifier's type and the document's
/// class both follow (`docs/domain/k3-file.md` › The furniture classifier).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    /// The kind the header states: 61 a board, 65 a rail, 68 a hinge, and so on.
    pub kind: u16,
    /// The material, or the bought record the unit names.
    pub record: u32,
    /// A board's position code, when the header states one of the four.
    pub position: Option<PanelType>,
    /// The finish the header states, `100` on a board.
    pub finish: u32,
    /// What a linear member (kind 75) states about its type and material family.
    pub long: Option<LongMember>,
    /// What a profile member (kind 65) states in its own block.
    pub profile: Option<ProfileUnit>,
}

/// The numbers a K3 linear-member unit (`75`) states: its long type (`LongType`, 0..7) and the
/// material family (`1` panel, `2` profile).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LongMember {
    /// `LongType`: 0 worktop, 1 cornice, 2 wall panel, 3 splashback, 4 cornice profile, 5 plinth,
    /// 6 bottom profile, 7 baluster.
    pub kind: u32,
    /// The material family the child member is: `1` a panel, `2` a profile.
    pub material_type: u32,
}

/// The numbers a K3 profile linear member's own unit (`65`) states in its block: its length and
/// the cuts on its two ends. Each end is a cut kind (`0` none, `1` width, `2` height) and an angle
/// in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProfileUnit {
    /// The member's length in millimetres.
    pub length: f64,
    /// The start end's cut kind and angle.
    pub start: (u32, f64),
    /// The end end's cut kind and angle.
    pub end: (u32, f64),
}

impl Unit {
    /// What the header calls this kind of unit, or `None` when this build does not name it.
    pub fn kind_name(&self) -> Option<&'static str> {
        class::unit_kind(self.kind)
    }

    /// Whether the unit is a board.
    pub const fn is_board(&self) -> bool {
        self.kind == KIND_BOARD
    }
}

impl Node {
    /// Whether this node answers a placed prototype.
    pub const fn instance(&self) -> Option<(u32, &[f64; 16], [f64; 6], u16)> {
        match &self.kind {
            Kind::Instance { block, matrix, local_box, code, .. } => Some((*block, matrix, *local_box, *code)),
            _ => None,
        }
    }
}

/// The scene's roots, and what the file says about them.
#[derive(Clone, Debug)]
pub struct Scene {
    /// The root nodes, in order.
    pub roots: Vec<Node>,
    /// The banding types the scene states, in the order the parameter area holds them.
    pub bandings: Vec<Banding>,
    /// The FixHole, FixSide and FixHz tables the scene states (K30).
    fixes: Fixes,
}

/// One banding type the scene states: the file's own material and colour for an edge band.
///
/// K3 writes a banding type as a short string of four numbers - the material, the colour, a bit mask
/// and the band's width - in the parameter area the scene keeps between the geometry pool and the
/// tree. The mask is the field the macro interface calls `setpan6par`'s `arr[4]`: the low bit says
/// the band is inside the panel's declared size and the eighth says it covers the front edge (a full
/// set of bands reads `9` in the cabinet sample). The string is found by its own shape, exactly as a
/// chunk name is, because that area declares no length (`docs/domain/k3-file.md`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Banding {
    /// The file's own material number for the band.
    pub material: u32,
    /// The file's colour number, which this build does not read.
    pub colour: u32,
    /// The bit mask: `1` for a band inside the declared size, `8` for the front edge.
    pub mask: u32,
    /// The band's own width in millimetres, which a shop cuts to the board's thickness.
    pub width: f64,
}

impl Banding {
    /// Whether the band is inside the panel's declared size, which is the mask's low bit.
    pub const fn included(self) -> bool {
        self.mask & 1 != 0
    }
}

/// The banding types a section states, found by the shape of their parameter string.
///
/// The run must stand alone between NULs and parse as exactly four numbers, so a run of digits
/// inside a matrix cannot be mistaken for one.
fn bandings(section: &[u8]) -> Vec<Banding> {
    let mut found = Vec::new();
    let mut at = 0usize;
    while at < section.len() {
        if !section[at].is_ascii_digit() {
            at = at.saturating_add(1);
            continue;
        }
        let begin = at;
        let mut end = at;
        while end < section.len() && (section[end].is_ascii_digit() || section[end] == b'#') {
            end = end.saturating_add(1);
        }
        let alone =
            (begin == 0 || section[begin.saturating_sub(1)] == 0) && (end >= section.len() || section[end] == 0);
        if alone
            && end.saturating_sub(begin) >= 7
            && let Ok(text) = std::str::from_utf8(&section[begin..end])
            && let Some(banding) = parse_banding(text)
        {
            found.push(banding);
        }
        at = end.max(begin.saturating_add(1));
    }
    found
}

/// One banding string: `material#colour#mask#width`.
fn parse_banding(text: &str) -> Option<Banding> {
    let mut parts = text.split('#');
    let material = parts.next()?.parse().ok()?;
    let colour = parts.next()?.parse().ok()?;
    let mask = parts.next()?.parse().ok()?;
    let width: f64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || material == 0 || !width.is_finite() || width <= 0.0 {
        return None;
    }
    Some(Banding { material, colour, mask, width })
}

/// One placed prototype: where it sits in the tree, what it draws and how it is turned.
#[derive(Clone, Debug)]
pub struct Placed {
    /// The child index at each level, from the root down.
    pub path: Vec<usize>,
    /// The block's index in the geometry pool.
    pub block: u32,
    /// The node's world matrix, row-major, in millimetres.
    pub matrix: [f64; 16],
    /// The block's own box in its local frame, as the leaf states it.
    pub local_box: [f64; 6],
}

impl Scene {
    /// The FixSide values the file states, `side;length` pairs.
    pub fn fix_sides(&self) -> &[(u32, f64)] {
        self.fixes.sides()
    }

    /// The FixHz panel thicknesses the file states.
    pub fn fix_thicknesses(&self) -> &[f64] {
        self.fixes.thicknesses()
    }

    /// Every instance in the tree, in the order a walk meets them.
    pub fn instances(&self) -> Vec<Placed> {
        let mut found = Vec::new();
        for (index, root) in self.roots.iter().enumerate() {
            walk(root, &[index], &mut found);
        }
        found
    }

    /// Every line in the tree, as two world points.
    pub fn lines(&self) -> Vec<([f64; 3], [f64; 3])> {
        let mut found = Vec::new();
        for root in &self.roots {
            collect_lines(root, &mut found);
        }
        found
    }

    /// How many nodes of each kind the tree holds, by the type the file writes.
    pub fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        for root in &self.roots {
            count(root, &mut counts);
        }
        counts
    }
}

/// How many nodes of each kind a tree holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Placed prototypes drawn from a block of mesh records.
    pub instances: usize,
    /// Placed prototypes the file states as parameters, drawn as the solid they name.
    pub solids: usize,
    /// Guide lines.
    pub lines: usize,
    /// Groups.
    pub groups: usize,
    /// Panel containers.
    pub panels: usize,
    /// Nodes of a type this build does not read.
    pub opaque: usize,
}

/// One `FixHole` string: its two bores and the record it names.
#[derive(Clone, Debug, PartialEq)]
struct FixHole {
    main: Option<(f64, f64)>,
    response: Option<(f64, f64)>,
    record: u32,
}

impl FixHole {
    /// Parses `h1,d1,h2,d2,record`; a zero depth or diameter is no bore.
    fn parse(text: &str) -> Option<Self> {
        let mut fields = text.trim().split(',');
        let number = |value: &str| value.trim().parse::<f64>().ok();
        let h1 = number(fields.next()?)?;
        let d1 = number(fields.next()?)?;
        let h2 = number(fields.next()?)?;
        let d2 = number(fields.next()?)?;
        let record = fields.next()?.trim().parse::<u32>().ok()?;
        let main = (h1 != 0.0 && d1 > 0.0).then_some((h1.abs(), d1));
        let response = (h2 != 0.0 && d2 > 0.0).then_some((h2.abs(), d2));
        (main.is_some() || response.is_some()).then_some(Self { main, response, record })
    }

    /// The span of the two bores, in millimetres.
    fn span(&self) -> f64 {
        self.main.map_or(0.0, |(depth, _)| depth) + self.response.map_or(0.0, |(depth, _)| depth)
    }
}

/// The FixHole, FixSide and FixHz chunks of a file: the values a fixing segment carries (K30).
#[derive(Clone, Debug, Default)]
pub(crate) struct Fixes {
    holes: Vec<FixHole>,
    /// The `FixSide` values, `side;length`, read and kept for the diagnostic.
    sides: Vec<(u32, f64)>,
    /// The `FixHz` values, the panel thicknesses the fixings name.
    thicknesses: Vec<f64>,
}

impl Fixes {
    /// Reads the three chunks of section six. A chunk that is absent yields no values.
    fn read(section: &[u8]) -> Self {
        fn records<'a>(section: &'a [u8], name: &str) -> Vec<(u8, &'a [u8])> {
            let chunks = container::chunks(section);
            let Some(index) = chunks.iter().position(|chunk| chunk.name == name) else { return Vec::new() };
            let Some(payload) = container::payload(section, &chunks, index) else { return Vec::new() };
            container::records(payload)
        }
        fn text(bytes: &[u8]) -> String {
            crate::k3::text::decode(bytes).trim_matches('\0').trim().to_owned()
        }
        let holes =
            records(section, "FixHole").into_iter().filter_map(|(_, bytes)| FixHole::parse(&text(bytes))).collect();
        let sides = records(section, "FixSide")
            .into_iter()
            .filter_map(|(_, bytes)| {
                let text = text(bytes);
                let (side, length) = text.split_once(';')?;
                Some((side.trim().parse().ok()?, length.trim().parse().ok()?))
            })
            .collect();
        let thicknesses = records(section, "FixHz")
            .into_iter()
            .filter_map(|(kind, bytes)| {
                if kind == 1 && bytes.len() == 8 {
                    bytes::f64_at(bytes, 0).filter(|value| value.is_finite() && *value > 1.0e-3)
                } else {
                    None
                }
            })
            .collect();
        Self { holes, sides, thicknesses }
    }

    /// The hole a line of `length` mm under `unit` states, when one does.
    fn hole_for(&self, unit: Option<Unit>, length: f64, span_pass: bool) -> Option<FixHole> {
        let unit = unit?;
        if !matches!(unit.kind, 65 | 68..=72) {
            return None;
        }
        if span_pass {
            let matching: Vec<&FixHole> =
                self.holes.iter().filter(|hole| (hole.span() - length).abs() <= 0.05).collect();
            if matching.is_empty() {
                return None;
            }
            if let Some(exact) = matching.iter().find(|hole| hole.record == unit.record && hole.record != 0) {
                return Some((*exact).clone());
            }
            if unit.kind == 68
                && let Some(free) = matching.iter().find(|hole| hole.record == 0)
            {
                return Some((*free).clone());
            }
            return matching
                .iter()
                .find(|hole| hole.record != 0 && hole.record == unit.record)
                .or_else(|| matching.iter().find(|hole| hole.record != 0))
                .or_else(|| matching.first())
                .map(|hole| (*hole).clone());
        }
        self.holes.iter().find(|hole| hole.record != 0 && hole.record == unit.record).cloned()
    }

    /// The `FixSide` values read from the file.
    pub(crate) fn sides(&self) -> &[(u32, f64)] {
        &self.sides
    }

    /// The `FixHz` panel thicknesses read from the file.
    pub(crate) fn thicknesses(&self) -> &[f64] {
        &self.thicknesses
    }
}

/// Reads the tree that ends section six.
///
/// The root count can only be found by trying: the file's whole tree must end exactly on the end of
/// the section, and a count that a nested group also happens to answer is not a root stream. The
/// first position whose stream accounts for the section wins, and a file whose tree cannot be found
/// is refused rather than imported as a pile of unplaced bodies.
pub(crate) fn read(section: &[u8], from: usize, title: &str, pool: &Pool) -> Result<Scene, ImportError> {
    let fixes = Fixes::read(section);
    let mut first: Option<ImportError> = None;
    for at in from..section.len().saturating_sub(4) {
        let Some(count) = bytes::u32_at(section, at) else { continue };
        let Ok(count) = usize::try_from(count) else { continue };
        if count == 0 || count > MAX_NODES {
            continue;
        }
        match roots(section, at.saturating_add(4), count, pool) {
            Ok(mut roots) => {
                attach_line_drilling(&mut roots, &fixes);
                return Ok(Scene { roots, bandings: bandings(section), fixes });
            }
            Err(error) => first = first.or(Some(error)),
        }
    }
    Err(first.map_or_else(|| no_tree(from, title), |error| named(error, title)))
}

/// Attaches the drilling a file states to the line nodes under its fixing units (K30).
///
/// A segment is a drilling line when its length equals the span of a `FixHole` value and the line
/// stands under a fixing, hinge, hanger or rail unit; where a unit carries a record-named value the
/// record decides among equal spans. A unit with no span-matching line at all falls back to its own
/// record's value (the 7.6 fixture's short line): a line with no parameters stays a guide.
fn attach_line_drilling(roots: &mut [Node], fixes: &Fixes) {
    let mut matched = std::collections::BTreeSet::new();
    for root in roots.iter_mut() {
        attach_lines(root, None, fixes, true, &mut matched);
    }
    for root in roots.iter_mut() {
        attach_lines(root, None, fixes, false, &mut matched);
    }
}

fn attach_lines(
    node: &mut Node,
    unit: Option<(usize, Unit)>,
    fixes: &Fixes,
    span_pass: bool,
    matched: &mut std::collections::BTreeSet<usize>,
) {
    match &mut node.kind {
        Kind::Group { unit: own, children, .. } => {
            let next = own.map(|u| (node.offset, u)).or(unit);
            for child in children {
                attach_lines(child, next, fixes, span_pass, matched);
            }
        }
        Kind::Line { from, to, drilling } => {
            let Some((unit_offset, current)) = unit else { return };
            if !span_pass && matched.contains(&unit_offset) {
                return;
            }
            let delta = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
            let length = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
            let Some(hole) = fixes.hole_for(Some(current), length, span_pass) else { return };
            let Some(lmm) = crate::scale::micrometres(length, crate::scale::MICROMETRES_PER_MILLIMETRE).ok() else {
                return;
            };
            let bore = |value: Option<(f64, f64)>| -> Option<(units::Length, units::Length)> {
                let (depth, diameter) = value?;
                let depth = crate::scale::micrometres(depth, crate::scale::MICROMETRES_PER_MILLIMETRE).ok()?;
                let diameter = crate::scale::micrometres(diameter, crate::scale::MICROMETRES_PER_MILLIMETRE).ok()?;
                Some((depth, diameter))
            };
            let start_mm = hole.response.map_or(0.0, |(depth, _)| depth);
            let start = crate::scale::micrometres(start_mm, crate::scale::MICROMETRES_PER_MILLIMETRE).ok();
            let (near, far) = (bore(hole.response), bore(hole.main));
            let Some(start) = start else { return };
            if near.is_none() && far.is_none() {
                return;
            }
            *drilling = Some(LineDrill { near, far, start, length: lmm });
            if span_pass {
                matched.insert(unit_offset);
            }
        }
        _ => {}
    }
}

/// The same refusal with the file's own title on the end of it.
///
/// A tree that cannot be proved is either a wrong candidate or a stream that is not a scene at all,
/// and the person holding the file can only act on what the file says it is — so the title, the one
/// place K3 writes its own sentence, travels with the refusal wherever the reader stopped.
pub(crate) fn named(error: ImportError, title: &str) -> ImportError {
    match error {
        ImportError::K3 { offset, reason } if !title.is_empty() && !reason.contains(title) => {
            ImportError::K3 { offset, reason: format!("{reason} (the file's own title is «{title}»)") }
        }
        other => other,
    }
}

/// The sentence a file whose tree cannot be found gets.
///
/// K3 writes its own version into the title and nothing else states it, so the sentence names the
/// title rather than a byte offset that means nothing to the person holding the file.
pub(crate) fn no_tree(offset: usize, title: &str) -> ImportError {
    malformed(
        offset,
        format!("no run of scene nodes in section 6 accounts for the whole section; the file's own title is «{title}»"),
    )
}

/// The `count` nodes that start at `at` and must end at the end of the section.
fn roots(section: &[u8], at: usize, count: usize, pool: &Pool) -> Result<Vec<Node>, ImportError> {
    let mut nodes = Vec::with_capacity(count.min(MAX_NODES));
    let mut cursor = at;
    for _ in 0..count {
        let (node, end) = read_node(section, cursor, 0, pool)?;
        nodes.push(node);
        cursor = end;
    }
    if cursor != section.len() {
        return Err(malformed(cursor, format!("the roots end at {cursor} and the section at {}", section.len())));
    }
    Ok(nodes)
}

/// One node, and the byte after it.
fn read_node(section: &[u8], at: usize, depth: usize, pool: &Pool) -> Result<(Node, usize), ImportError> {
    if depth > MAX_DEPTH {
        return Err(malformed(at, "the scene tree nests deeper than this build reads"));
    }
    let kind = bytes::u16_at(section, at).ok_or_else(|| malformed(at, "a node ends inside its type"))?;
    let size =
        bytes::u32_at(section, at.saturating_add(2)).ok_or_else(|| malformed(at, "a node ends inside its size"))?;
    let Ok(size) = usize::try_from(size) else {
        return Err(malformed(at, "a node's size does not fit this machine"));
    };
    let start = at.saturating_add(6);
    let end = start.checked_add(size).ok_or_else(|| malformed(at, "a node's size overflows the section"))?;
    if end > section.len() {
        return Err(malformed(at, format!("a node of {size} bytes runs past the end of section 6")));
    }
    let kind = match kind {
        6 => instance(section, at, start, end, pool)?,
        2 => line(section, at, start, end)?,
        7 | 14 => group(section, start, end, kind == 14, depth, pool)?,
        // A type this build does not model is carried by its own length: refusing it would refuse a
        // whole file over one machining record, and its framing is already proved by the size.
        other => Kind::Opaque { kind: other },
    };
    Ok((Node { offset: at, kind }, end))
}

/// A type-6 node: its suffix is at the end, so the matrix is found from the end.
///
/// The leaf is proved by the prototype it names. The id is an index into the file's prototype list,
/// which every measured build counts from zero — `72.k3`, `3.k3`, `110.k3` and `1-74.k3` alike —
/// but no byte in the file states the base, so both readings are still tried and the *geometry the
/// leaf states* is the proof: the code beside the id must be the one the block computes, and a
/// solid's stated box must be the one its parameters give. A leaf that answers neither is refused,
/// which is what keeps a wrongly chosen group from parsing into parts that look right and name
/// nothing. A file whose pool starts after its first blocks makes a zero-based list look one-based;
/// that is the pool's fault and is fixed in `pool::locate`, not here.
fn instance(section: &[u8], at: usize, start: usize, end: usize, pool: &Pool) -> Result<Kind, ImportError> {
    let matrix_at = end.checked_sub(MATRIX_FROM_END).ok_or_else(|| malformed(at, "a type 6 node is too short"))?;
    if matrix_at < start {
        return Err(malformed(at, "a type 6 node's suffix begins before its payload"));
    }
    let matrix = matrix_at_offset(section, matrix_at)?;
    let code = bytes::u16_at(section, matrix_at.saturating_add(130))
        .ok_or_else(|| malformed(matrix_at.saturating_add(130), "an instance's block code is missing"))?;
    let mut local_box = [0.0f64; 6];
    for (index, slot) in local_box.iter_mut().enumerate() {
        let offset = matrix_at.saturating_add(132).saturating_add(index.saturating_mul(8));
        let value = bytes::f64_at(section, offset).ok_or_else(|| malformed(offset, "an instance's box ends early"))?;
        if !value.is_finite() {
            return Err(malformed(offset, "an instance's box holds a number that is not finite"));
        }
        *slot = value;
    }
    let named = bytes::u32_at(section, matrix_at.saturating_add(180))
        .ok_or_else(|| malformed(matrix_at.saturating_add(180), "an instance's prototype id is missing"))?;
    let part = Part::of(section.get(start.saturating_add(1)).copied().unwrap_or(0));
    let mut refusal = None;
    for base in [named as usize, (named as usize).wrapping_sub(1)] {
        let Some(prototype) = pool.prototypes.get(base) else { continue };
        match *prototype {
            Prototype::Block(index) => {
                let Some(held) = pool.blocks.get(index) else { continue };
                let expected = 0x8000 | held.highest_id().saturating_add(1);
                // The box the leaf states is the prototype's own, so it must hold the block's
                // surface: a candidate that merely shares the code with another prototype (the two
                // id bases name different blocks for one leaf) is otherwise accepted silently.
                if code != expected || !states_the_block(held, local_box) {
                    refusal.get_or_insert(malformed(
                        matrix_at.saturating_add(130),
                        format!(
                            "an instance writes code 0x{code:04x} for prototype {named}, which is 0x{expected:04x}"
                        ),
                    ));
                    continue;
                }
                let block = u32::try_from(index)
                    .map_err(|_| malformed(matrix_at.saturating_add(180), "a prototype index does not fit"))?;
                return Ok(Kind::Instance { part, block, prototype: named, matrix, local_box, code });
            }
            shape @ (Prototype::Cylinder { .. } | Prototype::Cuboid { .. }) => {
                if !shape.states(local_box) {
                    refusal.get_or_insert(malformed(
                        matrix_at.saturating_add(132),
                        format!("an instance names prototype {named} and the box it states is not that solid's"),
                    ));
                    continue;
                }
                return Ok(Kind::Solid { part, prototype: named, shape, matrix, local_box });
            }
        }
    }
    Err(refusal.unwrap_or_else(|| {
        malformed(
            matrix_at.saturating_add(180),
            format!("an instance names prototype {named} and the file holds {}", pool.prototypes.len()),
        )
    }))
}

/// Whether the box a leaf states holds the block's own surface.
///
/// The file writes the *prototype's* box beside the leaf's matrix, and a prototype box may be wider
/// than the surface it draws (the hinge's is seven millimetres wider than its plate), so the box
/// must contain the block's corners rather than equal them. The tolerance is the file's own rounding.
fn states_the_block(block: &super::Block, local_box: [f64; 6]) -> bool {
    let Some(bounds) = block.bounds() else { return false };
    (0..3).all(|axis| {
        local_box[axis] <= bounds[axis] + SOLID_TOLERANCE && local_box[axis + 3] + SOLID_TOLERANCE >= bounds[axis + 3]
    })
}

/// A type-2 node: 25 bytes of prefix, then two world points.
fn line(section: &[u8], at: usize, start: usize, end: usize) -> Result<Kind, ImportError> {
    let points = end.checked_sub(LINE_POINTS).ok_or_else(|| malformed(at, "a line node is too short"))?;
    if points < start {
        return Err(malformed(at, "a line node's points begin before its payload"));
    }
    let from = point(section, points)?;
    let to = point(section, points.saturating_add(24))?;
    Ok(Kind::Line { from, to, drilling: None })
}

/// Three finite doubles at `at`.
fn point(section: &[u8], at: usize) -> Result<[f64; 3], ImportError> {
    let mut point = [0.0f64; 3];
    for (axis, slot) in point.iter_mut().enumerate() {
        let offset = at.saturating_add(axis.saturating_mul(8));
        let value = bytes::f64_at(section, offset).ok_or_else(|| malformed(offset, "a point ends early"))?;
        if !value.is_finite() {
            return Err(malformed(offset, "a point holds a number that is not finite"));
        }
        *slot = value;
    }
    Ok(point)
}

/// The sixteen doubles of a world matrix at `at`, whose last row must be the affine one.
fn matrix_at_offset(section: &[u8], at: usize) -> Result<[f64; 16], ImportError> {
    let mut matrix = [0.0f64; 16];
    for (index, slot) in matrix.iter_mut().enumerate() {
        let offset = at.saturating_add(index.saturating_mul(8));
        let value = bytes::f64_at(section, offset).ok_or_else(|| malformed(offset, "a matrix ends early"))?;
        if !value.is_finite() {
            return Err(malformed(offset, "a matrix holds a number that is not finite"));
        }
        *slot = value;
    }
    let last = [matrix[12], matrix[13], matrix[14], matrix[15]];
    let approximated = last.iter().zip([0.0, 0.0, 0.0, 1.0]).all(|(found, want)| (found - want).abs() <= 1.0e-9);
    if !approximated {
        return Err(malformed(at, "a matrix's last row is not [0, 0, 0, 1]"));
    }
    Ok(matrix)
}

/// Whether the bytes after a panel container's children are a trailer the file frames itself.
///
/// The trailer is the panel's own block of attributes, and this build does not read a byte of it: it
/// is framed, not decoded, the way a chunk is. What it must prove is its own end, because accepting
/// "whatever is left" instead framed six false root streams inside the kitchen's parameter area and
/// made the wardrobe's own tree read a wrong root (K27). So the two words it opens with are checked
/// against the bytes that remain: kind `0` with no length is the empty statement an unwritten block
/// leaves, and kind `2` with the present bit and a length that lands exactly on the node's end is
/// the block itself. Anything else is refused with the offset that disagrees.
fn trailer_frames(section: &[u8], at: usize, end: usize) -> bool {
    let (Some(kind), Some(tagged)) = (bytes::u32_at(section, at), bytes::u32_at(section, at.saturating_add(4))) else {
        return false;
    };
    let Ok(stated) = usize::try_from(tagged & !PANEL_TRAILER_PRESENT) else { return false };
    let fits = at.saturating_add(PANEL_TRAILER_HEAD).saturating_add(stated) == end;
    if !fits {
        return false;
    }
    match tagged & PANEL_TRAILER_PRESENT {
        0 => kind == 0 && stated == 0,
        _ => kind == PANEL_TRAILER_KIND,
    }
}

/// A type-7 or type-14 node: its matrix sits after a prefix, so the prefix is searched.
fn group(
    section: &[u8],
    start: usize,
    end: usize,
    panel: bool,
    depth: usize,
    pool: &Pool,
) -> Result<Kind, ImportError> {
    // A unit states where its own block ends, and the matrix follows it: that is a better place to
    // look than a scan, because a block that carries a matrix of its own — an attribute a newer
    // export writes — would otherwise be read as the node's placement.
    if let Some(matrix_at) = unit_matrix_at(section, start, end)
        && let Ok(kind) = group_with(section, start, matrix_at, end, panel, depth, pool)
    {
        return Ok(kind);
    }
    // The matrix is found by its own last row and proved by its children, at every offset the payload
    // can hold it: a 7.4 group writes `0.9999999999999998` where a 7.6 group writes `1.0`, so the row
    // is compared inside a tolerance and never by the bytes of one.
    let mut fault = None;
    let mut matrix_at = start;
    while matrix_at.saturating_add(128) <= end {
        if !last_row_is_affine(section, matrix_at) {
            matrix_at = matrix_at.saturating_add(1);
            continue;
        }
        match group_with(section, start, matrix_at, end, panel, depth, pool) {
            Ok(kind) => return Ok(kind),
            Err(error) => fault = fault.or(Some(error)),
        }
        matrix_at = matrix_at.saturating_add(1);
    }
    Err(fault.unwrap_or_else(|| malformed(start, "a group's matrix is not in its payload")))
}

/// Whether the four doubles at `at + 96` are the affine row of a world matrix, `[0, 0, 0, 1]`.
fn last_row_is_affine(section: &[u8], at: usize) -> bool {
    let Some(one) = bytes::f64_at(section, at.saturating_add(120)) else { return false };
    if (one - 1.0).abs() > AFFINE_TOLERANCE {
        return false;
    }
    [0usize, 8, 16].into_iter().all(|offset| {
        bytes::f64_at(section, at.saturating_add(96).saturating_add(offset))
            .is_some_and(|value| value.abs() <= AFFINE_TOLERANCE)
    })
}

/// A group whose matrix is at `matrix_at`, proved by its children filling the node exactly.
fn group_with(
    section: &[u8],
    start: usize,
    matrix_at: usize,
    end: usize,
    panel: bool,
    depth: usize,
    pool: &Pool,
) -> Result<Kind, ImportError> {
    let matrix = matrix_at_offset(section, matrix_at)?;
    let count_at = matrix_at.saturating_add(GROUP_CHILDREN);
    let count =
        bytes::u32_at(section, count_at).ok_or_else(|| malformed(count_at, "a group's child count is missing"))?;
    let Ok(count) = usize::try_from(count) else {
        return Err(malformed(count_at, "a group's child count does not fit"));
    };
    if count > MAX_NODES {
        return Err(malformed(count_at, format!("a group declares {count} children")));
    }
    let mut raw_box = [0.0f64; 6];
    for (index, slot) in raw_box.iter_mut().enumerate() {
        let offset = matrix_at.saturating_add(128).saturating_add(index.saturating_mul(8));
        *slot = bytes::f64_at(section, offset).ok_or_else(|| malformed(offset, "a group's box ends early"))?;
    }
    let mut children = Vec::with_capacity(count.min(MAX_NODES));
    let mut cursor = matrix_at.saturating_add(GROUP_CHILDREN_START);
    for _ in 0..count {
        let (child, next) = read_node(section, cursor, depth.saturating_add(1), pool)?;
        children.push(child);
        cursor = next;
    }
    if cursor != end && !(panel && trailer_frames(section, cursor, end)) {
        return Err(malformed(
            cursor,
            format!(
                "a group's children end at {cursor} and its node at {end}, and the bytes between are no trailer this build frames"
            ),
        ));
    }
    Ok(Kind::Group { panel, unit: unit_of(section, start, matrix_at), matrix, raw_box, children })
}

/// Where a unit's matrix begins, when the node's payload opens with a unit block.
///
/// A unit's payload opens with a four-byte tag the programme does not keep constant — `ff f2 ff 00`
/// in every 7.6 sample, `00 01 00 00` or `ff 18 ff 00` for units of a 7.4 project, and both in one
/// file — so the tag is not the test. What makes the block a unit is its own numbers: the `u16` at
/// `+23` is the length of the block, the matrix follows it, and `group_with` then proves the framing
/// with the children and the matrix's own last row. A plain container states `0xffff` here, which is
/// no block.
fn unit_matrix_at(section: &[u8], start: usize, end: usize) -> Option<usize> {
    let prefix = section.get(start..end)?;
    let block = usize::from(bytes::u16_at(prefix, UNIT_BLOCK)?);
    let matrix_at = UNIT_KIND.checked_add(block)?.checked_add(start)?;
    (block != 0 && matrix_at < end).then_some(matrix_at)
}

/// The unit header a group's payload opens with, when it opens with one.
///
/// A group is a *unit* only when the length the block states at `+23` fits inside the prefix the
/// framing proved: a plain container states `0xffff` there, and a group whose numbers do not add up
/// is treated as a container rather than as a half-read unit. The four bytes in front of the block
/// are a per-unit tag whose meaning is unproven, so they are kept as raw and never tested.
fn unit_of(section: &[u8], start: usize, matrix_at: usize) -> Option<Unit> {
    let prefix = section.get(start..matrix_at)?;
    let block = usize::from(bytes::u16_at(prefix, UNIT_BLOCK)?);
    // The block is the unit's own; a project saved after a catalogue export appends more to the same
    // prefix, so the block is required to fit inside the prefix and not to end it. A plain container
    // states `0xffff` here, which no prefix holds.
    if block == 0 || UNIT_KIND.checked_add(block)? > prefix.len() {
        return None;
    }
    let kind = bytes::u16_at(prefix, UNIT_KIND)?;
    let record = bytes::u32_at(prefix, UNIT_RECORD)?;
    // A board states a position and a finish; a unit of another kind has a block too short for them,
    // which is why they are read only where they mean something.
    let position = match kind {
        KIND_BOARD => PanelType::from_code(bytes::u32_at(prefix, UNIT_POSITION)?),
        _ => None,
    };
    let finish = bytes::u32_at(prefix, UNIT_FINISH).unwrap_or(0);
    let body = prefix.get(UNIT_KIND..UNIT_KIND.checked_add(block)?)?;
    let long = (kind == 75 && body.len() >= 22).then(|| LongMember {
        kind: bytes::u32_at(body, 2).unwrap_or(0),
        material_type: bytes::u32_at(body, 14).unwrap_or(0),
    });
    let profile = (kind == 65 && body.len() >= 118).then(|| ProfileUnit {
        length: bytes::f64_at(body, 14).unwrap_or(0.0),
        start: (bytes::u32_at(body, 70).unwrap_or(0), bytes::f64_at(body, 74).unwrap_or(0.0)),
        end: (bytes::u32_at(body, 106).unwrap_or(0), bytes::f64_at(body, 110).unwrap_or(0.0)),
    });
    Some(Unit { kind, record, position, finish, long, profile })
}

/// Walks one node, gathering its instances with the path that names them.
fn walk(node: &Node, path: &[usize], into: &mut Vec<Placed>) {
    match &node.kind {
        Kind::Instance { block, matrix, local_box, .. } => {
            into.push(Placed { path: path.to_vec(), block: *block, matrix: *matrix, local_box: *local_box })
        }
        Kind::Group { children, .. } => {
            for (index, child) in children.iter().enumerate() {
                let mut child_path = path.to_vec();
                child_path.push(index);
                walk(child, &child_path, into);
            }
        }
        Kind::Line { .. } | Kind::Opaque { .. } | Kind::Solid { .. } => {}
    }
}

/// Gathers every line of one subtree.
fn collect_lines(node: &Node, into: &mut Vec<([f64; 3], [f64; 3])>) {
    match &node.kind {
        Kind::Line { from, to, .. } => into.push((*from, *to)),
        Kind::Opaque { .. } => {}
        Kind::Group { children, .. } => children.iter().for_each(|child| collect_lines(child, into)),
        Kind::Instance { .. } | Kind::Solid { .. } => {}
    }
}

/// Counts the nodes of one subtree.
fn count(node: &Node, into: &mut Counts) {
    match &node.kind {
        Kind::Instance { .. } => into.instances = into.instances.saturating_add(1),
        Kind::Solid { .. } => into.solids = into.solids.saturating_add(1),
        Kind::Line { .. } => into.lines = into.lines.saturating_add(1),
        Kind::Opaque { .. } => into.opaque = into.opaque.saturating_add(1),
        Kind::Group { panel, children, .. } => {
            if *panel {
                into.panels = into.panels.saturating_add(1);
            } else {
                into.groups = into.groups.saturating_add(1);
            }
            children.iter().for_each(|child| count(child, into));
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::k3::PanelType;

    const CABINET: &[u8] = include_bytes!("../../tests/fixtures/k3/214.k3");

    /// A pool with no prototype: enough for the nodes a test builds by hand.
    fn empty_pool() -> super::super::pool::Pool {
        super::super::pool::Pool { span: 0..0, blocks: Vec::new(), prototypes: Vec::new() }
    }

    /// A block holding one record with a known id, so the code a leaf must state is known.
    fn block_of(id: u16) -> super::super::pool::MeshRecord {
        super::super::pool::MeshRecord {
            start: 0,
            end: 0,
            id,
            vertices: vec![[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]],
            edges: Vec::new(),
            sides: Vec::new(),
            faces: Vec::new(),
            contours: Vec::new(),
        }
    }

    /// A type-6 leaf: a 25-byte prefix and the 184-byte suffix the file writes.
    fn leaf(named: u32, code: u16, boxed: [f64; 6]) -> Vec<u8> {
        let mut suffix = Vec::new();
        let mut matrix = [0.0f64; 16];
        matrix[0] = 1.0;
        matrix[5] = 1.0;
        matrix[10] = 1.0;
        matrix[15] = 1.0;
        for value in matrix {
            suffix.extend_from_slice(&value.to_le_bytes());
        }
        suffix.extend_from_slice(&[0u8; 2]);
        suffix.extend_from_slice(&code.to_le_bytes());
        for value in boxed {
            suffix.extend_from_slice(&value.to_le_bytes());
        }
        suffix.extend_from_slice(&named.to_le_bytes());
        let mut payload = vec![0u8; 25];
        payload.extend_from_slice(&suffix);
        let mut node = Vec::new();
        node.extend_from_slice(&6u16.to_le_bytes());
        node.extend_from_slice(&u32::try_from(payload.len()).expect("a short node").to_le_bytes());
        node.extend_from_slice(&payload);
        node
    }

    #[test]
    fn a_group_matrix_before_the_old_cursor_is_found_and_read_to_a_tolerance() {
        // A 7.4 group writes its matrix 31 bytes into the payload and its last row as
        // 0.9999999999999998. A search for the bytes of 1.0 from 120 bytes in finds neither, which
        // is how the tree of a 7.4 project was once read as a catalogue of element records.
        let mut payload = vec![0u8; 31];
        let mut matrix = [0.0f64; 16];
        matrix[0] = 1.0;
        matrix[5] = 1.0;
        matrix[10] = 1.0;
        matrix[15] = 0.999_999_999_999_999_8;
        matrix[3] = 10.0;
        matrix[7] = 20.0;
        matrix[11] = 30.0;
        for value in matrix {
            payload.extend_from_slice(&value.to_le_bytes());
        }
        payload.extend_from_slice(&[0u8; 48]);
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.extend_from_slice(&2u16.to_le_bytes());
        payload.extend_from_slice(&73u32.to_le_bytes());
        payload.extend_from_slice(&[0u8; 73]);
        let mut node = Vec::new();
        node.extend_from_slice(&7u16.to_le_bytes());
        node.extend_from_slice(&u32::try_from(payload.len()).expect("a short node").to_le_bytes());
        node.extend_from_slice(&payload);
        let (read, end) = read_node(&node, 0, 0, &empty_pool()).expect("the group frames");
        assert_eq!(end, node.len(), "the child ends where the group does");
        assert!(matches!(read.kind, Kind::Group { .. }));
    }

    #[test]
    fn a_leaf_resolves_the_prototype_whether_the_file_counts_from_zero_or_one() {
        // Every measured file counts a project's prototypes from zero, but no byte states the base,
        // so a file that counts from one is still read when the code beside the id proves it.
        let pool = super::super::pool::Pool {
            span: 0..0,
            blocks: vec![super::super::pool::Block { meshes: vec![block_of(1)] }],
            prototypes: vec![Prototype::Block(0)],
        };
        for named in [0u32, 1] {
            let node = leaf(named, 0x8002, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
            let (read, _) = read_node(&node, 0, 0, &pool).expect("the leaf names the block");
            assert!(matches!(read.kind, Kind::Instance { block: 0, .. }), "id {named}");
        }
        let wrong = leaf(0, 0x8004, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        assert!(read_node(&wrong, 0, 0, &pool).is_err(), "a code the block does not compute is refused");
        // A box that does not hold the block's own surface is refused too: two prototypes can share a
        // code, and the box is what tells the leaf's own block from its neighbour (K12).
        let other = leaf(0, 0x8002, [10.0, 10.0, 10.0, 11.0, 11.0, 11.0]);
        assert!(read_node(&other, 0, 0, &pool).is_err(), "a box away from the block is refused");
    }

    #[test]
    fn a_prototype_stated_as_parameters_is_proved_by_the_box_the_leaf_states() {
        // A cylinder states a radius and a height, and the leaf that places it states the solid's own
        // box: `2r × 2r × h`. A box that is not that one is a refusal, not a wrong-sized cylinder.
        let pool = super::super::pool::Pool {
            span: 0..0,
            blocks: Vec::new(),
            prototypes: vec![Prototype::Cylinder { radius: 2.0, height: 30.0, sides: 24 }],
        };
        let node = leaf(0, 0, [-2.0, -2.0, 0.0, 2.0, 2.0, 30.0]);
        let (read, _) = read_node(&node, 0, 0, &pool).expect("the solid is the box the leaf states");
        assert!(matches!(read.kind, Kind::Solid { .. }));
        let wrong = leaf(0, 0, [-1.0, -1.0, 0.0, 1.0, 1.0, 30.0]);
        assert!(read_node(&wrong, 0, 0, &pool).is_err(), "another solid's box is refused");
    }

    /// Every unit in a tree, in the order a walk meets them.
    fn units(node: &Node, into: &mut Vec<Unit>) {
        if let Kind::Group { unit, children, .. } = &node.kind {
            into.extend(unit);
            for child in children {
                units(child, into);
            }
        }
    }

    #[test]
    fn a_section_with_no_scene_tree_is_refused_by_the_file_title() {
        // The title is the only place K3 states what the file is, and a person holding it can act
        // on that sentence and not on a byte offset. A section of zeros frames no stream at all,
        // so the refusal is the fallback — and it still names the title.
        let section = [0u8; 96];
        let error = read(&section, 0, "K3-Mebel 9.9.9999", &empty_pool()).expect_err("no tree frames");
        let sentence = error.to_string();
        assert!(sentence.contains("scene nodes"), "the refusal says what was not found: {sentence}");
        assert!(sentence.contains("9.9.9999"), "and names the file's own title: {sentence}");
    }

    #[test]
    fn a_tree_that_stops_part_way_keeps_the_title_in_its_sentence() {
        // A count the scan believes and nodes that run past the section: the reader stops inside a
        // node, and the sentence carries both the byte and the file's own sentence.
        let mut section = vec![0u8; 96];
        section[8..12].copy_from_slice(&1u32.to_le_bytes());
        section[12..14].copy_from_slice(&6u16.to_le_bytes());
        section[14..18].copy_from_slice(&4096u32.to_le_bytes());
        let error = read(&section, 0, "K3-Mebel 9.9.9999", &empty_pool()).expect_err("the node runs past the section");
        let sentence = error.to_string();
        assert!(sentence.contains("the file's own title is «K3-Mebel 9.9.9999»"), "the title travels: {sentence}");
    }

    #[test]
    fn a_unit_states_its_kind_and_a_board_its_position() {
        // The cabinet's own units: seven boards with the position codes the panel constructor takes,
        // one rail, five hinges, the parts of the fixings and six hangers. The counts are the
        // measurement, so a change in the reader that moves one is a defect and not a new baseline.
        let project = crate::k3::read(CABINET).expect("the cabinet");
        let mut found = Vec::new();
        for root in &project.scene().roots {
            units(root, &mut found);
        }
        assert_eq!(found.len(), 53, "the cabinet's units");
        let mut kinds: Vec<(u16, usize)> = Vec::new();
        for unit in &found {
            match kinds.iter_mut().find(|(kind, _)| *kind == unit.kind) {
                Some((_, count)) => *count += 1,
                None => kinds.push((unit.kind, 1)),
            }
        }
        kinds.sort_unstable();
        assert_eq!(
            kinds,
            vec![(61, 7), (65, 1), (68, 5), (69, 16), (70, 16), (71, 2), (72, 6)],
            "boards, a rail, hinges, the parts of the fixings and the hangers"
        );
        assert_eq!(found.iter().filter(|unit| unit.is_board()).count(), 7, "seven boards");
        let positions: Vec<PanelType> = found.iter().filter_map(|unit| unit.position).collect();
        let count = |want: PanelType| positions.iter().filter(|held| **held == want).count();
        assert_eq!(count(PanelType::Upright), 2, "the two 720 high uprights");
        assert_eq!(count(PanelType::Shelf), 3, "the shelf and the top and bottom boards");
        assert_eq!(count(PanelType::InsetWall), 2, "the 3 mm back of each half");
        assert_eq!(count(PanelType::OverlayWall), 0, "this cabinet has no face-mounted wall");
        assert_eq!(
            found.iter().find(|unit| unit.kind == 68).and_then(Unit::kind_name),
            Some("hinge"),
            "the kind the header states is named"
        );
    }

    #[test]
    fn a_panel_container_frames_the_trailer_its_export_writes() {
        // K27: an 8.x panel writes a block after its children that states its own length — the 8.0
        // wardrobe's is the empty statement, kind 0 and no bytes. The block is framed and not read,
        // and the node's end is proved by it: a trailer that does not land on the node is refused
        // with the offset where the children end, because accepting whatever is left framed six
        // false root streams inside the kitchen's parameter area.
        let node = |trailer: &[u8]| {
            let mut node = Vec::new();
            node.extend_from_slice(&14u16.to_le_bytes());
            node.extend_from_slice(&0u32.to_le_bytes());
            node.resize(6 + 120, 0); // the header and the prefix its matrix follows
            for value in [1.0f64, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0] {
                node.extend_from_slice(&value.to_le_bytes());
            }
            node.resize(node.len() + 48, 0); // the panel's own box
            node.extend_from_slice(&0u32.to_le_bytes()); // no children
            node.extend_from_slice(trailer);
            let size = u32::try_from(node.len() - 6).expect("a short node");
            node[2..6].copy_from_slice(&size.to_le_bytes());
            node
        };
        let reads = |trailer: &[u8]| read_node(&node(trailer), 0, 0, &empty_pool());
        for (name, trailer) in [
            ("a 7.x panel writes no trailer", Vec::new()),
            ("the wardrobe's empty statement", vec![0u8; 8]),
            ("a stated block", {
                let mut trailer = Vec::new();
                trailer.extend_from_slice(&2u32.to_le_bytes());
                trailer.extend_from_slice(&(0x8000_0000u32 | 4).to_le_bytes());
                trailer.extend_from_slice(&1u32.to_le_bytes());
                trailer
            }),
        ] {
            let (read, end) = reads(&trailer).unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(end, node(&trailer).len(), "{name} ends on its node");
            assert!(matches!(read.kind, Kind::Group { panel: true, .. }), "{name} is a panel");
        }
        // A kind the grammar does not name, and a block whose length misses the node's end.
        let mut wrong_kind = Vec::new();
        wrong_kind.extend_from_slice(&3u32.to_le_bytes());
        wrong_kind.extend_from_slice(&0u32.to_le_bytes());
        let refused = reads(&wrong_kind).expect_err("a kind the grammar does not name");
        assert!(refused.to_string().contains("no trailer this build frames"), "{refused}");
        let mut short = Vec::new();
        short.extend_from_slice(&2u32.to_le_bytes());
        short.extend_from_slice(&(0x8000_0000u32 | 8).to_le_bytes());
        short.extend_from_slice(&1u32.to_le_bytes());
        let refused = reads(&short).expect_err("the block does not land on the node");
        assert!(refused.to_string().contains("no trailer this build frames"), "{refused}");
    }

    #[test]
    fn a_group_may_stand_for_a_unit_with_no_children() {
        // A unit that is its own whole part — a coordinate system, a bought fitting, a board a
        // catalogue export stores without a blank — declares no children: its attribute block and
        // its matrix are the payload, and a group with zero children is still a group. Refusing the
        // count made the reader skip the real matrix of every such unit and take a candidate that
        // happened to frame, which is how a project's tree came out as another stream.
        let mut node = Vec::new();
        node.extend_from_slice(&7u16.to_le_bytes());
        node.extend_from_slice(&300u32.to_le_bytes());
        node.resize(6 + 120, 0); // a node header and the prefix its matrix follows
        for value in [1.0f64, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0] {
            node.extend_from_slice(&value.to_le_bytes());
        }
        node.resize(node.len() + 48, 0); // the group's own box
        node.extend_from_slice(&0u32.to_le_bytes()); // no children
        assert_eq!(node.len(), 306, "the node ends where its matrix's child list would begin");
        let (read, end) = read_node(&node, 0, 0, &empty_pool()).expect("a childless group is a group");
        assert_eq!(end, node.len(), "the node ends on its payload");
        match read.kind {
            Kind::Group { children, panel, .. } => {
                assert!(children.is_empty(), "no children, and none invented");
                assert!(!panel, "a type 7 node is a plain group");
            }
            other => panic!("a type 7 node is a group, not {other:?}"),
        }
    }
}
