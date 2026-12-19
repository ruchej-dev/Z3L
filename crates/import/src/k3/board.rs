//! A board's own shape: the outline its blank draws, how thick it is, and the holes through it.
//!
//! K3 does not store a panel as a panel. It stores the board's parametric solid as sub-meshes — the
//! blank, one sub-mesh per banded edge, the front or back it carries — and the file's own numbers
//! say which of them is the board: the smallest side of the blank is the thickness, and the two
//! faces square to that side are its outline.
//!
//! The outline is read where the file states it exactly, from the blank's **caps**: every face whose
//! plane is one of the two thickness ends. The largest cap gives the ring, so a rectangular board is
//! a rectangle and a shaped one keeps its shape; a cap whose bounds do not cover the blank's own box
//! is a board split into pieces, and the board is laid down as the box with a count, because a
//! piece's ring would be half a board.
//!
//! A hole is carried only when it goes through: an inner contour that appears on both caps is a
//! through hole, and one that appears on one cap alone is a bore the file drilled and this build
//! does not carry. That is K3's own reading — a cup bore is a blind hole — and it is why a door's
//! hinge cup is not punched through the board as a mesh hole.
//!
//! Nothing here knows a document, a command or an undo entry: the answer is a panel's outline, its
//! two sides, its thickness and the holes in its own frame, all in micrometres.
//!
//! Changes when: what a K3 board is, or how its blank states its shape, changes.

use model::{Contour, PanelNominalSize, PanelOutline};
use units::Length;

use crate::error::ImportError;
use crate::k3::{self, Block, body, malformed, topology};

/// A part whose smallest side is under this is a band rather than a board, in millimetres.
///
/// The file draws a banded edge as a part of its own: it is a veneer strip a few tenths of a
/// millimetre thick, and it belongs to the board it is glued to, not beside it. An 8.x build states
/// a one-millimetre band, and the strip's own box is a rounded `f64`, so the bound carries the
/// cap's tolerance: a strip at 1.0000000000000004 mm is a one-millimetre band.
pub(crate) const BAND_MM: f64 = 1.0;

/// How far a vertex may stand off a cap's plane and still be on it, in millimetres.
///
/// The file stores whole tenths of a millimetre in these samples, so the two are the same plane by
/// construction; the tolerance is what keeps a rounded number from making a face a wall.
const CAP_TOLERANCE: f64 = 1.0e-6;

/// How far two rings may differ and still be the same hole seen from the two faces, in millimetres.
const HOLE_TOLERANCE: f64 = 1.0e-3;

/// How far a ring's bounds may miss the blank's box and still be the board's whole outline.
const COVER_TOLERANCE: f64 = 1.0e-3;

/// One edge band a board carries, read from the strip's own part.
///
/// The strip is a part of the board's solid like the blank is: a few tenths of a millimetre thick and
/// lying against one of the blank's four ends. Which end it covers is therefore geometry, not a name
/// or a length to match - the file states the strip's own box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    /// The panel edge the strip covers.
    pub edge: model::RectEdge,
    /// The strip's own thickness.
    pub thickness: Length,
    /// The strip's own width across the board's edge, the second smallest extent of its box.
    pub width: Length,
}

/// A board read from its blank: the panel it becomes, in the blank's own frame.
#[derive(Clone, Debug)]
pub(crate) struct Board {
    /// The outline anchored at the ring's base corner: a rectangle, or the ring the file drew.
    pub(crate) outline: PanelOutline,
    /// The outline's length and width, which are its bounds.
    pub(crate) size: PanelNominalSize,
    /// The board's thickness: the blank's smallest side.
    pub(crate) thickness: Length,
    /// The through holes, each a closed ring in the panel's own frame.
    pub(crate) holes: Vec<Contour>,
    /// Where the panel's zero corner stands in the blank's frame, in millimetres.
    pub(crate) corner: [f64; 3],
    /// The panel's own axes in the blank's frame: `axes[k]` is the direction of the panel's axis `k`.
    pub(crate) axes: [[f64; 3]; 3],
    /// The blank's own box in its frame, `[low, high]` on each axis, in millimetres.
    ///
    /// A band strip lies just outside it on the end it covers, which is how the strip names its edge.
    pub(crate) blank: [f64; 6],
    /// Whether the file drew the board as its box and this build had to give up the shape.
    pub(crate) boxed: bool,
    /// The bores the file drilled into the board and this build does not carry: blind holes, whose
    /// inner contours appear on one face alone.
    pub(crate) bores: usize,
}

/// The edge a band strip covers, read from the strip's own box in the blank's frame.
///
/// A strip is thin on one of the blank's in-plane axes and lies against the blank's box on that
/// axis: the side it stands outside on is the end it bands. The panel's own axes are the blank's in
/// the order [`Board::axes`] keeps, so the same side becomes one of the four panel edges. A part that
/// is not a thin strip against the blank - a hinge, a rail, a strip standing proud - names no edge,
/// and the caller counts it rather than guessing one.
pub(crate) fn banded(board: &Board, strip: [f64; 6]) -> Option<Band> {
    let extent = [strip[3] - strip[0], strip[4] - strip[1], strip[5] - strip[2]];
    let mut thin = 0usize;
    for axis in 1..3 {
        if extent[axis] < extent[thin] {
            thin = axis;
        }
    }
    let thickness = extent.get(thin).copied().unwrap_or_default();
    if !(thickness > 0.0 && thickness <= BAND_MM + CAP_TOLERANCE) {
        return None;
    }
    // The strip's box is the band's own size: its thinnest side is the thickness and the next
    // thinnest is the width across the board's edge (the longest is the edge's length).
    let mut others: Vec<f64> =
        extent.iter().enumerate().filter(|(axis, _)| *axis != thin).map(|(_, value)| *value).collect();
    others.sort_by(f64::total_cmp);
    let width = others.first().copied().unwrap_or_default();
    if !(width > 0.0 && width.is_finite()) {
        return None;
    }
    let low = board.blank.get(thin).copied()?;
    let high = board.blank.get(thin.saturating_add(3)).copied()?;
    let side = if strip.get(thin).copied()? >= high - COVER_TOLERANCE {
        1.0
    } else if strip.get(thin.saturating_add(3)).copied()? <= low + COVER_TOLERANCE {
        -1.0
    } else {
        return None;
    };
    let mut axis = 0usize;
    let mut best = 0.0f64;
    for (index, direction) in board.axes.iter().enumerate() {
        let value = direction.get(thin).copied().unwrap_or_default().abs();
        if value > best {
            best = value;
            axis = index;
        }
    }
    if best < 0.5 || axis > 1 {
        // A strip that banded a face rather than an end names no edge of a board's outline.
        return None;
    }
    let direction = board.axes.get(axis)?.get(thin).copied()?;
    let positive = direction.signum() * side > 0.0;
    let edge = match (axis, positive) {
        (0, true) => model::RectEdge::Right,
        (0, false) => model::RectEdge::Left,
        (1, true) => model::RectEdge::Top,
        _ => model::RectEdge::Bottom,
    };
    Some(Band { edge, thickness: micrometres(thickness).ok()?, width: micrometres(width).ok()? })
}

/// The three ends of one board's blank, as they were read from the file.
struct Caps {
    /// The cap at the low end: its outer ring and its inner rings, in the blank's frame.
    low: Option<Cap>,
    /// The cap at the high end.
    high: Option<Cap>,
    /// The blank's box, `[low, high]` on each axis.
    low_corner: [f64; 3],
    high_corner: [f64; 3],
}

/// One cap of a blank: the ring its largest face draws, and every inner ring of that end.
#[derive(Clone, Debug)]
struct Cap {
    /// The outer ring of the largest face at this end, as the file winds it.
    outer: Vec<[f64; 2]>,
    /// Every inner ring of every face at this end.
    holes: Vec<Vec<[f64; 2]>>,
}

/// Reads one block as a board, or answers `None` when the block is not one.
///
/// A block that is a band, or one whose blank states no cap at all, is not a board: the caller keeps
/// it as a body, which is what it was before panels existed.
pub(crate) fn of(block: &Block) -> Result<Option<Board>, ImportError> {
    let Some(caps) = caps(block)? else { return Ok(None) };
    let (low, high) = (caps.low_corner, caps.high_corner);
    let sides = [high[0] - low[0], high[1] - low[1], high[2] - low[2]];
    if !sides.iter().all(|side| side.is_finite()) {
        return Err(malformed(0, "a board's blank states a side that is not a number"));
    }
    // The thickness is the smallest side, and the panel's other two axes are the remaining ones in
    // the order that keeps the frame right-handed: `x × y = z` for the board's own local frame.
    let mut w = 0usize;
    for axis in 1..3 {
        if sides[axis] < sides[w] {
            w = axis;
        }
    }
    if sides[w] < BAND_MM {
        return Ok(None);
    }
    let (u, v) = match w {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    let thickness = micrometres(sides[w])?;
    let mut board = Board {
        outline: PanelOutline::default(),
        blank: [low[0], low[1], low[2], high[0], high[1], high[2]],
        size: PanelNominalSize::new(micrometres(sides[u])?, micrometres(sides[v])?)
            .map_err(|error| malformed(0, format!("a board's blank is not a panel's size: {error}")))?,
        thickness,
        holes: Vec::new(),
        corner: [0.0; 3],
        axes: [[0.0; 3]; 3],
        boxed: false,
        bores: 0,
    };
    board.corner[u] = low[u];
    board.corner[v] = low[v];
    board.corner[w] = low[w];
    for (axis, slot) in board.axes.iter_mut().enumerate() {
        let source = [u, v, w][axis];
        if let Some(value) = slot.get_mut(source) {
            *value = 1.0;
        }
    }
    let empty = Cap { outer: Vec::new(), holes: Vec::new() };
    let high_cap = caps.high.unwrap_or_else(|| empty.clone());
    let low_cap = caps.low.unwrap_or(empty);
    let (lo_u, hi_u) = (low[u], high[u]);
    let (lo_v, hi_v) = (low[v], high[v]);
    let covers = |ring: &[[f64; 2]]| {
        let Some(box_) = ring_bounds(ring) else { return false };
        (box_[0] - lo_u).abs() <= COVER_TOLERANCE
            && (box_[1] - lo_v).abs() <= COVER_TOLERANCE
            && (box_[2] - hi_u).abs() <= COVER_TOLERANCE
            && (box_[3] - hi_v).abs() <= COVER_TOLERANCE
    };
    // The outline is the end whose largest face covers the whole blank: a board's two ends can be
    // drawn in either order, and one of them may be the side the file names first.
    let outer: Vec<[f64; 2]> = if covers(&high_cap.outer) {
        high_cap.outer.clone()
    } else if covers(&low_cap.outer) {
        low_cap.outer.clone()
    } else {
        Vec::new()
    };
    if outer.len() < 3 {
        // A blank whose largest cap is not its whole outline is a board split into pieces, or one
        // whose ends this build did not read: the box is the answer, and the caller counts it.
        board.boxed = true;
    } else {
        let ring = anchored(&outer, lo_u, lo_v);
        let Some(box_) = ring_bounds(&ring) else {
            return Err(malformed(0, "a board's outline states no corner"));
        };
        let (length, width) = (box_[2], box_[3]);
        board.size = PanelNominalSize::new(micrometres(length)?, micrometres(width)?)
            .map_err(|error| malformed(0, format!("a board's outline is not a panel's size: {error}")))?;
        board.outline = if is_rectangle(&ring, length, width) {
            PanelOutline::default()
        } else {
            PanelOutline::Contour { contour: ring_contour(&ring, some_start(block)?)? }
        };
        for (hole, through) in holes_of(&low_cap, &high_cap) {
            if !through {
                board.bores = board.bores.saturating_add(1);
                continue;
            }
            let ring = anchored(&hole, lo_u, lo_v);
            board.holes.push(ring_contour(&ring, some_start(block)?)?);
        }
    }
    Ok(Some(board))
}

/// The first byte a record of the block starts at, for a refusal's sentence.
fn some_start(block: &Block) -> Result<usize, ImportError> {
    block.records().first().map(|record| record.start).ok_or_else(|| malformed(0, "a board's block holds no record"))
}

/// A ring's bounds, `[xmin, ymin, xmax, ymax]`, or `None` for an empty ring.
fn ring_bounds(ring: &[[f64; 2]]) -> Option<[f64; 4]> {
    let (Some(first), Some(second)) = (ring.first(), ring.get(1)) else { return None };
    let mut box_ = [first[0], first[1], second[0], second[1]];
    if box_[2] < box_[0] {
        box_.swap(0, 2);
    }
    if box_[3] < box_[1] {
        box_.swap(1, 3);
    }
    for point in ring.iter().skip(2) {
        box_[0] = box_[0].min(point[0]);
        box_[1] = box_[1].min(point[1]);
        box_[2] = box_[2].max(point[0]);
        box_[3] = box_[3].max(point[1]);
    }
    Some(box_)
}

/// A ring's points moved so that its own minimum corner is the origin.
fn anchored(ring: &[[f64; 2]], u: f64, v: f64) -> Vec<[f64; 2]> {
    ring.iter().map(|point| [point[0] - u, point[1] - v]).collect()
}

/// Whether an anchored ring is exactly the rectangle of its own bounds.
///
/// A board cut square is stored as a rectangle, not as a four-point ring: the two draw the same, and
/// a rectangle is edited by its sides instead of by a contour's points (ADR 0042).
fn is_rectangle(ring: &[[f64; 2]], length: f64, width: f64) -> bool {
    if ring.len() != 4 {
        return false;
    }
    let corners = [[0.0, 0.0], [length, 0.0], [length, width], [0.0, width]];
    corners.iter().all(|corner| {
        ring.iter().any(|point| {
            (point[0] - corner[0]).abs() <= COVER_TOLERANCE && (point[1] - corner[1]).abs() <= COVER_TOLERANCE
        })
    })
}

/// A closed ring of lines in micrometres, turned counter-clockwise by the model's own rule.
///
/// The document's outline runs counter-clockwise from its zero corner (ADR 0042) and
/// [`Contour::from_polygon`] is the one constructor that makes it so; the file winds one face the
/// other way round, so a ring that arrives reversed is turned here and nowhere else.
fn ring_contour(ring: &[[f64; 2]], at: usize) -> Result<Contour, ImportError> {
    let points = ring
        .iter()
        .map(|point| Ok([micrometres(point[0])?, micrometres(point[1])?]))
        .collect::<Result<Vec<_>, ImportError>>()?;
    Contour::from_polygon(points).map_err(|error| malformed(at, format!("a board's outline is not a ring: {error}")))
}

/// Twice the signed area of a ring, positive when it runs counter-clockwise.
fn signed_area(ring: &[[f64; 2]]) -> f64 {
    let mut sum = 0.0;
    for (index, point) in ring.iter().enumerate() {
        let next = ring[(index + 1) % ring.len()];
        sum += point[0] * next[1] - next[0] * point[1];
    }
    sum
}

/// The holes of one board: every inner ring, and whether it goes through.
///
/// A hole is carried when it appears on both ends: the same ring at both caps is material missing
/// through the whole board, while a ring on one end alone is a bore that stops inside it.
fn holes_of(low: &Cap, high: &Cap) -> Vec<(Vec<[f64; 2]>, bool)> {
    let mut out = Vec::new();
    for hole in &high.holes {
        let through = low.holes.iter().any(|other| same_ring(hole, other));
        out.push((hole.clone(), through));
    }
    for hole in &low.holes {
        if high.holes.iter().any(|other| same_ring(hole, other)) {
            continue;
        }
        out.push((hole.clone(), false));
    }
    out
}

/// Whether two rings are the same hole seen from the two ends, by their bounds.
///
/// The file states a hole's outline twice, once per face, with the same numbers; the bounds are
/// compared rather than the points because the two walks may start at a different corner.
fn same_ring(left: &[[f64; 2]], right: &[[f64; 2]]) -> bool {
    let (Some(a), Some(b)) = (ring_bounds(left), ring_bounds(right)) else { return false };
    a.iter().zip(b).all(|(one, other)| (one - other).abs() <= HOLE_TOLERANCE)
}

/// The two ends of a block's blank, with every inner ring of each.
///
/// A cap is a face whose every corner shares one coordinate on the blank's smallest axis, and whose
/// plane is one of the blank's two ends. The largest such face is the board's outline; the others at
/// the same end are pieces of a split cap or a surface the file laid on it, and their inner rings are
/// still candidates for a hole.
fn caps(block: &Block) -> Result<Option<Caps>, ImportError> {
    let Some((low_corner, high_corner)) = bounds(block) else { return Ok(None) };
    let sides = [high_corner[0] - low_corner[0], high_corner[1] - low_corner[1], high_corner[2] - low_corner[2]];
    let mut w = 0usize;
    for axis in 1..3 {
        if sides[axis] < sides[w] {
            w = axis;
        }
    }
    let (u, v) = match w {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    let ends = [low_corner[w], high_corner[w]];
    let mut ends_read: [Option<Cap>; 2] = [None, None];
    let mut areas = [f64::NEG_INFINITY; 2];
    for (end, level) in ends.iter().enumerate() {
        let mut found = Cap { outer: Vec::new(), holes: Vec::new() };
        let mut largest = f64::NEG_INFINITY;
        for record in block.records() {
            for loops in body::by_face(record)? {
                let Some(outer) = loops.first() else { continue };
                let points = ring_of(record, outer, u, v);
                if points.len() < 3 {
                    continue;
                }
                if !on_cap(record, outer, w, *level) {
                    continue;
                }
                let area = signed_area(&points).abs();
                if area > largest {
                    largest = area;
                    found.outer = points;
                }
                for hole in loops.iter().skip(1) {
                    let ring = ring_of(record, hole, u, v);
                    if ring.len() >= 3 {
                        found.holes.push(ring);
                    }
                }
            }
        }
        if largest.is_finite() {
            areas[end] = largest;
            ends_read[end] = Some(found);
        }
    }
    Ok(Some(Caps { low: ends_read[0].take(), high: ends_read[1].take(), low_corner, high_corner }))
}

/// The two corners of a block's own box, or `None` when it holds no vertex.
fn bounds(block: &Block) -> Option<([f64; 3], [f64; 3])> {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for record in block.records() {
        for vertex in &record.vertices {
            for (axis, value) in vertex.iter().enumerate() {
                if let Some(slot) = low.get_mut(axis) {
                    *slot = slot.min(*value);
                }
                if let Some(slot) = high.get_mut(axis) {
                    *slot = slot.max(*value);
                }
            }
        }
    }
    low.iter().chain(&high).all(|value| value.is_finite()).then_some((low, high))
}

/// One contour of a face, as points of the blank's own plane.
fn ring_of(record: &k3::MeshRecord, contour: &topology::Loop, u: usize, v: usize) -> Vec<[f64; 2]> {
    contour
        .vertices
        .iter()
        .filter_map(|vertex| record.vertices.get(usize::from(*vertex)))
        .map(|point| [point[u], point[v]])
        .collect()
}

/// Whether a face lies on the cap at `level` of the blank's thickness axis.
fn on_cap(record: &k3::MeshRecord, contour: &topology::Loop, w: usize, level: f64) -> bool {
    !contour.vertices.is_empty()
        && contour.vertices.iter().all(|vertex| {
            record
                .vertices
                .get(usize::from(*vertex))
                .is_some_and(|point| point[w] - level <= CAP_TOLERANCE && level - point[w] <= CAP_TOLERANCE)
        })
}

/// One millimetre value as the document's whole micrometres, at the geometry boundary.
fn micrometres(millimetres: f64) -> Result<Length, ImportError> {
    crate::scale::micrometres(millimetres, crate::scale::MICROMETRES_PER_MILLIMETRE)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    const CABINET: &[u8] = include_bytes!("../../tests/fixtures/k3/214.k3");

    #[test]
    fn a_hole_is_carried_only_when_both_ends_state_it() {
        // The two ends of a ring are the same hole when their bounds agree; a ring on one end alone
        // is a bore that stops inside the board and is not punched through it.
        let through = vec![[0.0, 0.0], [40.0, 0.0], [40.0, 40.0], [0.0, 40.0]];
        let mirrored = vec![[40.0, 40.0], [0.0, 40.0], [0.0, 0.0], [40.0, 0.0]];
        let elsewhere = vec![[100.0, 0.0], [140.0, 0.0], [140.0, 40.0], [100.0, 40.0]];
        assert!(same_ring(&through, &mirrored), "the same outline walked from another corner");
        assert!(!same_ring(&through, &elsewhere), "two holes at two places are two holes");
        let low = Cap { outer: Vec::new(), holes: vec![through.clone()] };
        let high = Cap { outer: Vec::new(), holes: vec![through.clone(), elsewhere.clone()] };
        let holes = holes_of(&low, &high);
        assert_eq!(holes.len(), 2, "both rings of the high end are spoken for once");
        assert!(holes[0].1, "the ring both ends state goes through");
        assert!(!holes[1].1, "the ring one end states is a bore");
    }

    #[test]
    fn a_ring_is_reversed_into_the_documents_own_winding() {
        let clockwise = [[0.0, 0.0], [0.0, 10.0], [10.0, 10.0], [10.0, 0.0]];
        assert!(signed_area(&clockwise) < 0.0, "the file's holes run clockwise");
        let ring = ring_contour(&clockwise, 0).expect("a ring");
        let geometry = ring.to_geometry().expect("a ring in the geometry layer");
        assert!(geometry.is_counter_clockwise().unwrap_or(false), "the document's outlines run the other way");
        assert_eq!(ring.segments().len(), 4);
    }

    /// Every board the file draws: the blank of each panel container, read in the scene's order.
    fn cabinet_boards(project: &k3::Project) -> Vec<Board> {
        fn walk(node: &k3::Node, blocks: &[Block], into: &mut Vec<Board>) {
            let k3::Kind::Group { panel, children, .. } = &node.kind else { return };
            if *panel {
                for child in children {
                    let k3::Kind::Instance { block, .. } = &child.kind else { continue };
                    let Some(block) = blocks.get(*block as usize) else { continue };
                    if let Some(board) = of(block).expect("a block reads") {
                        into.push(board);
                    }
                }
            }
            for child in children {
                walk(child, blocks, into);
            }
        }
        let mut boards = Vec::new();
        for root in &project.scene().roots {
            walk(root, project.blocks(), &mut boards);
        }
        boards
    }

    #[test]
    fn the_cabinets_boards_state_their_outline_and_their_thickness() {
        // The seven boards of the cabinet, from the blanks their panel containers place: each is a
        // rectangle whose two sides and thickness the file states, and one of them is a 3 mm back.
        let project = k3::read(CABINET).expect("the cabinet reads");
        let boards = cabinet_boards(&project);
        assert_eq!(boards.len(), 7, "the whole cabinet is seven boards");
        let thicknesses: Vec<i64> = boards.iter().map(|board| board.thickness.micrometres()).collect();
        assert!(thicknesses.contains(&16_000), "sixteen millimetre boards: {thicknesses:?}");
        assert!(thicknesses.contains(&3_000), "and a three millimetre back: {thicknesses:?}");
        let back = boards.iter().find(|board| board.thickness.micrometres() == 3_000).expect("the back");
        assert_eq!((back.size.length().micrometres(), back.size.width().micrometres()), (703_000, 283_000));
        assert!(boards.iter().all(|board| !board.boxed), "every board states its own cap");
        let bores: usize = boards.iter().map(|board| board.bores).sum();
        assert_eq!(bores, 1, "the door's hinge cup is the one bore the file draws and this build ignores");
        assert!(boards.iter().all(|board| board.holes.is_empty()), "nothing goes through these boards");
        // A board's own frame: the ring starts at the blank's base corner and the thickness runs
        // along the panel's own z, so the panel is a rigid turn of the blank and not a new geometry.
        for board in &boards {
            assert_eq!(board.corner[2], 0.0, "every blank is drawn from its own base face");
            assert_eq!(board.axes[2], [0.0, 0.0, 1.0], "the thickness is the blank's own z here");
        }
    }
}
