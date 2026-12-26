//! Commands that author a drilling segment, and the holes one derives from it.
//!
//! A segment is a leaf with no geometry: the document stores a frame and two bores, and every panel
//! the axis crosses derives its own hole from them ([`Project::holes`]). Two things follow from that
//! and shape this module.
//!
//! **The bores name their role, and each is measured on its own ray.** The **main** bore (the file's
//! `far` field) runs forward along the line and takes the first panel the axis meets; the
//! **response** bore (`near`) runs backwards from the same start into the first panel behind it. The
//! panels are found by their world boxes ordered along each ray, so a panel that is not the first in
//! either direction receives nothing (ADR 0272, ADR 0274).
//!
//! **A blind depth is measured from the material, not from the mouth.** The segment's origin is the
//! position point — the place a person clicked, which may stand in the air above a board — so a blind
//! bore's reach is the distance from the origin to the material it enters plus the depth the author
//! typed. [`Project::holes`] measures that distance against the panel's own material, and a
//! [`BoreDepth::Through`] bore states no number at all: it takes the thickness of what it crosses.
//!
//! The commands here change the document and bump one revision each; they never store a hole. A
//! grease pencil mark on a board is not the document's data either.

use geom::DVec3;
use units::Length;

use crate::*;

/// The shortest distance along an axis that tells two panels apart, in millimetres.
///
/// Two boards clamped face to face enter the axis at the same point; one micrometre is the
/// document's own resolution, so anything closer is the same place.
const SAME_ENTRY_MM: f64 = 0.001;

/// How far a ray may lie from a box's face plane and still be that face's plane, in millimetres.
///
/// A click snaps onto the face, so a line drawn along one carries the face's own coordinate; one
/// micrometre is the document's resolution, and anything closer is the same plane (X148).
const COPLANAR_MM: f64 = 0.001;

/// The bore a command measures a panel's material with: one millimetre, narrow enough to enter any
/// material a board holds and never the bore a person authored.
const PROBE_DIAMETER: Length = Length::from_micrometres(1_000);

impl Project {
    /// Adds a drilling segment to an existing container and bumps the revision once.
    ///
    /// The bores are validated by [`DrillingSegment::new`]; a segment that would drill nothing is
    /// refused and nothing changes.
    pub fn add_drilling(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        placement: Placement,
        spec: DrillingSpec,
    ) -> Result<Id, ProjectError> {
        if !self.is_container(parent) {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        let next_revision = self.next_revision()?;
        let id = self.allocate_id()?;
        let segment = DrillingSegment::new(id, name, placement, spec)?;
        if self.attach(parent, None, Node::Drilling(segment)).is_none() {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        self.revision = next_revision;
        Ok(id)
    }

    /// Replaces a segment's frame, both bores and the blank they came from, in one revision.
    ///
    /// The author draws the segment again: the same node, a new mouth and new numbers. A segment that
    /// would drill nothing is refused before the revision moves. `blank` is the workshop preset the
    /// numbers are the blank's, or `None` when the author typed them by hand (O38).
    pub fn replace_drilling(
        &mut self,
        id: Id,
        placement: Placement,
        spec: DrillingSpec,
        blank: Option<BlankId>,
    ) -> Result<Revision, ProjectError> {
        if self.drilling(id).is_none() {
            return Err(ProjectError::NotADrilling { id });
        }
        let next_revision = self.next_revision()?;
        let Some(node) = self.node_mut(id) else {
            return Err(ProjectError::NodeNotFound { id });
        };
        let Some(segment) = node.as_drilling_mut() else {
            return Err(ProjectError::NotADrilling { id });
        };
        segment.set_placement(placement);
        segment.set_bores(spec.near, spec.far)?;
        segment.set_length(spec.length)?;
        segment.set_blank(blank);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Applies or removes the machining of the segments `ids` name, in one revision.
    ///
    /// The line and its numbers stay either way: what moves is whether the panels receive a hole and
    /// whether the viewport draws a cylinder. An id that is no segment is skipped, so a selection of
    /// panels and lines acts on the lines it holds; returns how many segments moved.
    pub fn drill_drillings(&mut self, ids: &[Id], drilled: bool) -> Result<(Revision, usize), ProjectError> {
        let next_revision = self.next_revision()?;
        let mut moved = 0_usize;
        for id in ids {
            let Some(node) = self.node_mut(*id) else {
                continue;
            };
            let Some(segment) = node.as_drilling_mut() else {
                continue;
            };
            if segment.drilled() != drilled {
                segment.set_drilled(drilled);
                moved = moved.saturating_add(1);
            }
        }
        if moved == 0 {
            return Ok((self.revision, 0));
        }
        self.revision = next_revision;
        Ok((next_revision, moved))
    }

    /// Every drilling segment of the document, ids in tree order.
    ///
    /// The pair of the whole-document buttons: with nothing selected the command applies to the lines
    /// the piece holds, and this is the list it walks.
    pub fn drilling_ids(&self) -> Vec<Id> {
        self.drillings().into_iter().map(|at| at.id()).collect()
    }

    /// The drilling segment a node id names, or `None` for another kind.
    pub fn drilling(&self, id: Id) -> Option<&DrillingSegment> {
        self.node(id)?.as_drilling()
    }

    /// The drilling segments of the whole tree, each with its world frame, in tree order.
    ///
    /// The frame is the document's own answer: the segment's origin is the position point and its
    /// local `+Z`, turned into the world, is the axis.
    pub fn drillings(&self) -> Vec<DrillingAt> {
        let mut found = Vec::new();
        collect_drillings(self.root.children(), Placement::IDENTITY, &mut found, 0);
        found
    }

    /// Derives the holes one panel receives from every drilling segment of the document.
    ///
    /// `geometry` is the panel's resolved geometry — core, banding and thickness — because the
    /// crossing is clipped against the material the person made, exactly as a hardware drilling is
    /// (`model::derive_holes`). The document has no catalogue, so the caller that holds one resolves
    /// the geometry and passes it.
    ///
    /// A segment reaches a panel from its start in **two directions**: the **main** bore runs forward
    /// along the line into the first panel it meets, and the **response** bore runs backward into the
    /// first panel behind the start. A panel that is not the first in either direction receives
    /// nothing, and the two directions are measured on the panels' world boxes, which is exact for the
    /// boards a shop drills and never asks another panel's geometry.
    pub fn holes(&self, panel: Id, geometry: &PanelGeometry) -> Result<DerivedHoles, ProjectError> {
        self.holes_with(panel, geometry, &[])
    }

    /// Derives the holes one panel receives from this document's segments and from `lines`.
    ///
    /// `lines` are the drilling lines other documents bring into this one: an instance's model
    /// drills the panels of the scene it was placed in, and the resolver hands its lines over in the
    /// host's frame (O39). They are paired with the panels exactly as the document's own segments
    /// are — the main bore ahead of the start, the response behind it — so a model's line and an
    /// authored one cannot disagree about which board gets which bore.
    pub fn holes_with(
        &self,
        panel: Id,
        geometry: &PanelGeometry,
        lines: &[DrillingAt],
    ) -> Result<DerivedHoles, ProjectError> {
        let body = self.panel(panel).ok_or(ProjectError::PanelNotFound { id: panel })?;
        let placement = self.world_placement(panel).ok_or(ProjectError::NodeNotFound { id: panel })?;
        let boxes = self.panel_boxes();
        let mut drillings = Vec::new();
        for segment in self.drillings().into_iter().chain(lines.iter().copied()) {
            // A line whose machining is removed crosses the panels and drills nothing: the line stays
            // in the document and its numbers stay on the card (K3's «Удалить сверловку»).
            if self.drilling(segment.id()).is_some_and(|line| !line.drilled()) {
                continue;
            }
            let (origin, axis) = (segment.origin(), segment.axis());
            // The main bore runs forward along the line and the response backwards from its start, so
            // each bore has one direction of its own and a panel takes a bore only when it is the
            // first one met that way.
            let (bore, direction) = if nearest_panel(&boxes, origin, axis) == Some(panel) {
                (segment.far(), axis)
            } else if nearest_panel(&boxes, origin, -axis) == Some(panel) {
                (segment.near(), -axis)
            } else {
                continue;
            };
            let Some(bore) = bore else {
                continue;
            };
            let depth = match bore.depth() {
                BoreDepth::Through => BoreDepth::Through,
                BoreDepth::Blind(depth) => {
                    // Where the bore meets this panel's material, measured from the line's start along
                    // the bore's own direction.
                    let probe = Drilling::through(segment.id(), origin, direction, bore.diameter())
                        .map_err(|error| derivation(segment.id(), error))?;
                    let Some(reach) = entering_distance(body, geometry, placement, &probe)? else {
                        continue;
                    };
                    BoreDepth::Blind(millimetres(reach + depth.millimetres_f64(), segment.id())?)
                }
            };
            let drilling = Drilling::new(segment.id(), origin, direction, bore.diameter(), depth)
                .map_err(|error| derivation(segment.id(), error))?;
            drillings.push(drilling);
        }
        derive_holes(body, geometry, placement, &drillings).map_err(|error| derivation(panel, error))
    }

    /// The panels one axis crosses, in the order its boxes meet them, with the material each holds
    /// there or the mark that the axis only grazes it.
    ///
    /// `resolve` answers a panel's resolved geometry — the caller that holds a catalogue supplies it,
    /// because banding's thickness lives there — and a panel it answers `None` for is skipped. This is
    /// what a command measures before it stores a segment, and what a card lists after one exists: the
    /// bore each panel receives is the first and the second of this list.
    ///
    /// A ray that lies in the plane of one of a panel's faces grazes that panel instead of crossing
    /// it: it would run along the surface and never enter the material. The panel is still listed, so
    /// the command can name it in its refusal, and [`AxisPanel::grazes`] is what tells the two apart
    /// (X148).
    ///
    /// The order is the panels' world boxes along the axis, the same order [`Project::holes`] reads,
    /// so a segment is judged by the panels it will drill.
    pub fn axis_panels(
        &self,
        origin: DVec3,
        axis: DVec3,
        resolve: &mut dyn FnMut(Id) -> Option<PanelGeometry>,
    ) -> Result<Vec<AxisPanel>, ProjectError> {
        let mut found: Vec<(f64, Id, bool)> = Vec::new();
        for (id, (min, max)) in self.panel_boxes() {
            match box_hit(origin, axis, min, max) {
                Some(BoxHit::Crossed(enter, exit)) if exit > SAME_ENTRY_MM => {
                    found.push((enter.max(0.0), id, false));
                }
                Some(BoxHit::Grazed(entry)) => found.push((entry, id, true)),
                _ => {}
            }
        }
        found.sort_by(|first, second| first.0.total_cmp(&second.0).then(first.1.cmp(&second.1)));
        let mut panels = Vec::new();
        for (entry, id, grazed) in found {
            let Some(panel) = self.panel(id) else {
                continue;
            };
            if grazed {
                panels.push(AxisPanel {
                    panel: id,
                    name: panel.name().to_owned(),
                    material: Length::ZERO,
                    entry,
                    grazed: true,
                });
                continue;
            }
            let Some(placement) = self.world_placement(id) else {
                continue;
            };
            let Some(geometry) = resolve(id) else {
                continue;
            };
            let probe = Drilling::through(id, origin, axis, PROBE_DIAMETER).map_err(|error| derivation(id, error))?;
            let holes = derive_holes(panel, &geometry, placement, std::slice::from_ref(&probe))
                .map_err(|error| derivation(id, error))?;
            let Some(hole) = holes.holes().first().copied() else {
                continue;
            };
            panels.push(AxisPanel {
                panel: id,
                name: panel.name().to_owned(),
                material: hole.depth(),
                entry,
                grazed: false,
            });
        }
        Ok(panels)
    }

    /// The world boxes of every panel in the document, in tree order.
    ///
    /// A box is what orders the panels along a drilling's axis; nothing else here reads one.
    fn panel_boxes(&self) -> Vec<(Id, (DVec3, DVec3))> {
        let mut boxes = Vec::new();
        let mut stack: Vec<(&Container, u32)> = vec![(&self.root, 0)];
        while let Some((container, depth)) = stack.pop() {
            if depth > Self::MAX_ASSEMBLY_DEPTH {
                continue;
            }
            for child in container.children() {
                match child {
                    Node::Container(inner) => stack.push((inner, depth.saturating_add(1))),
                    Node::Array(array) => stack.push((array.container(), depth.saturating_add(1))),
                    Node::Panel(panel) => {
                        if let Some(box_) = self.world_box(panel.id()) {
                            boxes.push((panel.id(), box_));
                        }
                    }
                    Node::Object(_) | Node::Camera(_) | Node::Light(_) | Node::Instance(_) | Node::Drilling(_) => {}
                }
            }
        }
        boxes
    }
}

/// One panel an axis meets, and the material it holds there — or the mark that it only grazes it.
#[derive(Clone, Debug, PartialEq)]
pub struct AxisPanel {
    panel: Id,
    name: String,
    material: Length,
    entry: f64,
    grazed: bool,
}

impl AxisPanel {
    /// The panel the axis meets.
    pub const fn panel(&self) -> Id {
        self.panel
    }

    /// The panel's stored name, which a refusal prints.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The material the axis crosses here: the panel's thickness along the axis.
    ///
    /// It is zero for a graze, which enters no material at all.
    pub const fn material(&self) -> Length {
        self.material
    }

    /// How far the axis travels to reach this panel, in millimetres from the mouth.
    pub const fn distance_mm(&self) -> f64 {
        self.entry
    }

    /// Whether the axis only lies in the plane of one of the panel's faces.
    ///
    /// A bore on such an axis would run along the surface and never enter the material, so a command
    /// refuses it by name instead of storing a hole nothing cuts (X148).
    pub const fn grazes(&self) -> bool {
        self.grazed
    }
}

/// One drilling segment of the document, resolved into the world.
///
/// The value is the document's answer to "where is this segment, and what does it drill": a frame
/// whose origin is the position point and whose `+Z` is the axis, and the two bores the author
/// stored. It is derived on read and never stored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrillingAt {
    id: Id,
    origin: DVec3,
    axis: DVec3,
    near: Option<Bore>,
    far: Option<Bore>,
}

impl DrillingAt {
    /// One line of drilling in a document's own frame: a mouth, an axis and the two bores.
    ///
    /// The frame is what a caller composes; the document's own walk builds these from its nodes, and
    /// an instance resolver builds them from a model's line in the scene's frame (O39).
    pub const fn new(id: Id, origin: DVec3, axis: DVec3, near: Option<Bore>, far: Option<Bore>) -> Self {
        Self { id, origin, axis, near, far }
    }

    /// The node the bores come from, which every hole names as its source.
    pub const fn id(self) -> Id {
        self.id
    }

    /// The start in world millimetres: the point both bores are measured from.
    pub const fn origin(self) -> DVec3 {
        self.origin
    }

    /// The unit axis of the bore, in the world.
    pub const fn axis(self) -> DVec3 {
        self.axis
    }

    /// The response bore: the first panel behind the start receives it.
    pub const fn near(self) -> Option<Bore> {
        self.near
    }

    /// The main bore: the first panel the axis meets ahead of the start receives it.
    pub const fn far(self) -> Option<Bore> {
        self.far
    }
}

/// Walks a container's children, resolving every drilling segment into the world.
fn collect_drillings(children: &[Node], parent: Placement, out: &mut Vec<DrillingAt>, depth: u32) {
    if depth > Project::MAX_ASSEMBLY_DEPTH {
        return;
    }
    for child in children {
        match child {
            Node::Container(container) => {
                let Ok(world) = Placement::compose(parent, container.placement()) else {
                    continue;
                };
                collect_drillings(container.children(), world, out, depth.saturating_add(1));
            }
            Node::Array(array) => {
                let Ok(world) = Placement::compose(parent, array.placement()) else {
                    continue;
                };
                collect_drillings(array.children(), world, out, depth.saturating_add(1));
            }
            Node::Drilling(segment) => {
                let Ok(world) = Placement::compose(parent, segment.placement()) else {
                    continue;
                };
                out.push(DrillingAt {
                    id: segment.id(),
                    origin: world.translation(),
                    axis: world.transform_vector(DVec3::Z),
                    near: segment.near(),
                    far: segment.far(),
                });
            }
            Node::Panel(_) | Node::Object(_) | Node::Camera(_) | Node::Light(_) | Node::Instance(_) => {}
        }
    }
}

/// How far the material one bore enters lies from the mouth, in millimetres, or `None` when the
/// panel does not meet it.
fn entering_distance(
    panel: &Panel,
    geometry: &PanelGeometry,
    placement: Placement,
    probe: &Drilling,
) -> Result<Option<f64>, ProjectError> {
    let holes = derive_holes(panel, geometry, placement, std::slice::from_ref(probe))
        .map_err(|error| derivation(panel.id(), error))?;
    let Some(hole) = holes.holes().first().copied() else {
        return Ok(None);
    };
    let entry = placement.transform_point(DVec3::new(
        hole.entry()[0].millimetres_f64(),
        hole.entry()[1].millimetres_f64(),
        hole.entry()[2].millimetres_f64(),
    ));
    Ok(Some((entry - probe.entry()).dot(probe.direction()).max(0.0)))
}

/// The parameter at which the axis enters the box of `panel`, in millimetres from the mouth.
///
/// A mouth inside its own box enters at zero, and a box wholly behind the mouth never enters at all:
/// a bore only travels forward.
/// The panel a bore running from `origin` along `direction` meets first, if any.
///
/// The two bores of a line are cast in opposite directions from one start, so this is the question
/// each of them asks: the nearest world box along its own ray. A tie is broken by the panel's id, so
/// two boards whose faces touch answer one panel and the answer never moves between frames.
fn nearest_panel(boxes: &[(Id, (DVec3, DVec3))], origin: DVec3, direction: DVec3) -> Option<Id> {
    let mut best: Option<(f64, Id)> = None;
    for (id, _) in boxes {
        let Some(entry) = axis_entry(boxes, *id, origin, direction) else {
            continue;
        };
        if best.is_none_or(|(closest, chosen)| {
            entry < closest - SAME_ENTRY_MM || (entry <= closest + SAME_ENTRY_MM && *id < chosen)
        }) {
            best = Some((entry, *id));
        }
    }
    best.map(|(_, id)| id)
}

fn axis_entry(boxes: &[(Id, (DVec3, DVec3))], panel: Id, origin: DVec3, axis: DVec3) -> Option<f64> {
    let (min, max) = boxes.iter().find(|(id, _)| *id == panel).map(|(_, box_)| *box_)?;
    let BoxHit::Crossed(enter, exit) = box_hit(origin, axis, min, max)? else {
        return None;
    };
    // A panel that only touches the start is behind that bore, not in front of it: a line drawn on a
    // joint must not drill the board on its own face (U131).
    (exit > SAME_ENTRY_MM).then(|| enter.max(0.0))
}

/// What the ray `origin + t·axis` does to one axis-aligned box.
#[derive(Clone, Copy, Debug, PartialEq)]
enum BoxHit {
    /// The ray passes through the box: the parameters where it enters and leaves, in millimetres.
    Crossed(f64, f64),
    /// The ray lies in the plane of one of the box's faces and touches its extent there.
    ///
    /// It runs along the surface and enters no material, which is the defect a command refuses rather
    /// than the crossing it used to be counted as (X148).
    Grazed(f64),
}

/// The slab method, and the one case it must not answer as a crossing.
///
/// An axis parallel to a face either lies inside that face's slab or misses the box entirely, which is
/// the only case a division would mishandle, so it is asked first. When such an axis lies exactly in a
/// boundary plane of the slab, the ray runs in that face's plane: it grazes the box, and a hole on it
/// would cut along the surface instead of into the material.
fn box_hit(origin: DVec3, axis: DVec3, min: DVec3, max: DVec3) -> Option<BoxHit> {
    if !min.is_finite() || !max.is_finite() || !origin.is_finite() || !axis.is_finite() {
        return None;
    }
    let (mut enter, mut exit) = (f64::NEG_INFINITY, f64::INFINITY);
    let (low, high) = (min.to_array(), max.to_array());
    let (at, step) = (origin.to_array(), axis.to_array());
    let mut coplanar = false;
    let mut moving = false;
    for slab in 0..3 {
        let (Some(low), Some(high), Some(at), Some(step)) =
            (low.get(slab), high.get(slab), at.get(slab), step.get(slab))
        else {
            return None;
        };
        let (low, high, at, step) = (*low, *high, *at, *step);
        if step.abs() <= f64::EPSILON {
            if at < low || at > high {
                return None;
            }
            // On the boundary plane the ray is in the face, not inside the box; strictly between the
            // two planes it passes through the material along this axis as any other ray does.
            if (at - low).abs() <= COPLANAR_MM || (at - high).abs() <= COPLANAR_MM {
                coplanar = true;
            }
            continue;
        }
        moving = true;
        let first = (low - at) / step;
        let second = (high - at) / step;
        let (first, second) = if first <= second { (first, second) } else { (second, first) };
        enter = enter.max(first);
        exit = exit.min(second);
    }
    if !moving || exit < enter {
        return None;
    }
    Some(if coplanar { BoxHit::Grazed(enter.max(0.0)) } else { BoxHit::Crossed(enter, exit) })
}

/// Rounds a millimetre distance into a stored length, or refuses one the document cannot hold.
fn millimetres(value: f64, source: Id) -> Result<Length, ProjectError> {
    if !value.is_finite() {
        return Err(derivation(source, HoleError::OutOfRange { object: source }));
    }
    let micrometres = (value * 1_000.0).round();
    if !(micrometres >= i64::MIN as f64 && micrometres < i64::MAX as f64) {
        return Err(derivation(source, HoleError::OutOfRange { object: source }));
    }
    Ok(Length::from_micrometres(micrometres as i64))
}

/// The project's sentence for a derivation that failed on one node.
fn derivation(node: Id, error: HoleError) -> ProjectError {
    ProjectError::DrillingDerivation { node, reason: error.to_string() }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::DVec3;

    use crate::drilling::MAX_LINE_LENGTH;
    use crate::fixtures::{millimetres, sample_project};
    use crate::*;

    /// Two boards stacked on `Z` with a 2 mm gap, 700 x 500, and their ids.
    ///
    /// The shelf spans `z = 0..16` and the cover `z = 18..36`, so an axis along `+Z` from under the
    /// shelf crosses the shelf first and the cover second — the two panels a drilling names.
    fn stacked() -> (Project, Id, Id) {
        let size = PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size");
        let shelf = Panel::new(Id::new(2).expect("id"), "Shelf", size, None, millimetres(16), Placement::IDENTITY)
            .expect("a shelf");
        let cover_at = Placement::new(DVec3::new(0.0, 0.0, 18.0), geom::DQuat::IDENTITY).expect("a placed cover");
        let cover =
            Panel::new(Id::new(5).expect("id"), "Cover", size, None, millimetres(18), cover_at).expect("a cover");
        let root =
            Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![shelf.into(), cover.into()]);
        let project = Project::new(root).expect("a project");
        (project, Id::new(2).expect("shelf"), Id::new(5).expect("cover"))
    }

    /// A line's start in the gap between the two boards, facing `+Z`, at `(x, y)`.
    ///
    /// The main bore runs forward from here into the cover and the response backward into the shelf,
    /// which is the one start that drills both boards of the fixture.
    fn mouth(x: i64, y: i64) -> Placement {
        Placement::new(DVec3::new(x as f64, y as f64, 17.0), geom::DQuat::IDENTITY).expect("a placed segment")
    }

    /// One hole in one panel, as `(diameter, depth, through)` in millimetres.
    fn only_hole(project: &Project, panel: Id, source: Id) -> (i64, i64, bool) {
        let body = project.panel(panel).expect("a panel");
        let geometry = body.geometry_with_fallbacks().expect("geometry");
        let holes = project.holes(panel, &geometry).expect("the holes");
        assert!(holes.diagnostics().is_empty(), "{:?}", holes.diagnostics());
        let holes = holes.holes();
        assert_eq!(holes.len(), 1, "exactly one bore reaches this panel");
        let hole = holes[0];
        assert_eq!(hole.source(), source, "the hole names the segment that made it");
        (hole.diameter().micrometres() / 1_000, hole.depth().micrometres() / 1_000, hole.is_through())
    }

    #[test]
    fn a_line_whose_machining_is_removed_drills_nothing_and_keeps_its_numbers() {
        // K3's «Удалить сверловку»: the hole goes and the line stays, so a piece is drilled in one pass
        // and revised in another without the maker drawing it again.
        let (mut project, shelf, _cover) = stacked();
        let root = project.root().id();
        let near = Bore::new(millimetres(8), BoreDepth::Blind(millimetres(10))).expect("a blind bore");
        let id = project
            .add_drilling(
                root,
                "Drilling",
                mouth(100, 100),
                DrillingSpec::new(Some(near), None, millimetres(30), true).expect("a line spec"),
            )
            .expect("a segment");
        only_hole(&project, shelf, id);

        let before = project.revision();
        let (revision, moved) = project.drill_drillings(&[id], false).expect("the machining is removed");
        assert_eq!(moved, 1, "one line moved");
        assert!(revision > before, "removing the machining is one revision");
        let line = project.drilling(id).expect("the line stays");
        assert!(!line.drilled(), "and says its machining is off");
        assert_eq!(line.near().map(Bore::diameter), Some(millimetres(8)), "its numbers stay on the card");
        let geometry = project.panel(shelf).expect("shelf").geometry_with_fallbacks().expect("geometry");
        let holes = project.holes(shelf, &geometry).expect("the holes");
        assert!(holes.holes().is_empty(), "and the panel receives nothing: {holes:?}");

        // Removing what is already off moves no revision, so a button press twice is one entry.
        let (unchanged, moved) = project.drill_drillings(&[id], false).expect("nothing to remove");
        assert_eq!((moved, unchanged), (0, revision), "a second press writes nothing");

        let (_, moved) = project.drill_drillings(&[id], true).expect("the machining is applied");
        assert_eq!(moved, 1);
        only_hole(&project, shelf, id);
    }

    #[test]
    fn a_line_refuses_a_length_that_is_no_segment() {
        // The length is a number of the line's own, so it is validated with the bores it travels with.
        let (mut project, _shelf, _cover) = stacked();
        let root = project.root().id();
        let near = Bore::through(millimetres(5)).expect("a through bore");
        assert!(DrillingSpec::new(Some(near), None, Length::ZERO, true).is_err());
        let too_long = Length::from_micrometres(MAX_LINE_LENGTH.micrometres() + 1);
        assert!(DrillingSpec::new(Some(near), None, too_long, true).is_err());
        let id = project
            .add_drilling(
                root,
                "Drilling",
                mouth(100, 100),
                DrillingSpec::new(Some(near), None, millimetres(30), true).expect("a line spec"),
            )
            .expect("a segment");
        assert_eq!(project.drilling(id).expect("the line").length(), millimetres(30));
    }

    #[test]
    fn a_line_drills_its_main_bore_ahead_and_its_response_behind() {
        let (mut project, shelf, cover) = stacked();
        let root = project.root().id();
        let near = Bore::new(millimetres(8), BoreDepth::Blind(millimetres(10))).expect("a blind bore");
        let far = Bore::through(millimetres(5)).expect("a through bore");
        let id = project
            .add_drilling(
                root,
                "Drilling",
                mouth(100, 100),
                DrillingSpec::new(Some(near), Some(far), millimetres(30), true).expect("a line spec"),
            )
            .expect("a segment");
        assert_eq!(id, Id::new(6).expect("the next free id belongs to the segment"));

        let geometry = project.panel(shelf).expect("shelf").geometry_with_fallbacks().expect("geometry");
        let holes = project.holes(shelf, &geometry).expect("the shelf's holes");
        assert_eq!(holes.holes().len(), 1, "the shelf behind the start gets the response bore and nothing else");
        let hole = holes.holes()[0];
        assert_eq!(hole.diameter(), millimetres(8));
        assert_eq!(hole.depth(), millimetres(10), "a blind bore stops where the author said");
        assert!(!hole.is_through(), "the shelf is not crossed");

        let geometry = project.panel(cover).expect("cover").geometry_with_fallbacks().expect("geometry");
        let holes = project.holes(cover, &geometry).expect("the cover's holes");
        assert_eq!(holes.holes().len(), 1, "the cover ahead of the start gets the main bore and nothing else");
        let hole = holes.holes()[0];
        assert_eq!(hole.diameter(), millimetres(5));
        assert_eq!(hole.depth(), millimetres(18), "a through bore takes the panel it crosses");
        assert!(hole.is_through());
    }

    #[test]
    fn the_main_bore_lands_ahead_whichever_way_the_line_points() {
        // The owner's rule (U131): the start is the point both bores are measured from, the main
        // bore runs forward along the line and the response backwards. A line drawn into the shelf
        // therefore drills the shelf with its main bore, and the same joint drawn the other way
        // keeps the roles with the arrow instead of with the order the panels happen to sit in.
        use std::f64::consts::PI;
        let (mut project, shelf, cover) = stacked();
        let root = project.root().id();
        let response = Bore::new(millimetres(8), BoreDepth::Blind(millimetres(10))).expect("a blind bore");
        let main = Bore::through(millimetres(5)).expect("a through bore");
        let down = Placement::new(DVec3::new(100.0, 100.0, 17.0), geom::DQuat::from_rotation_x(PI)).expect("a line");
        let id = project
            .add_drilling(
                root,
                "Down",
                down,
                DrillingSpec::new(Some(response), Some(main), millimetres(30), true).expect("a line spec"),
            )
            .expect("a segment");
        assert_eq!(only_hole(&project, shelf, id), (5, 16, true), "the main bore runs down into the shelf");
        assert_eq!(only_hole(&project, cover, id), (8, 10, false), "the response bore runs up into the cover");
    }

    #[test]
    fn an_axis_lying_in_a_face_grazes_the_panel_and_drills_nothing() {
        // X148: a ray that runs in the plane of a board's top face used to be counted as a crossing,
        // and the derived hole followed the surface — 600 mm along the 700 mm shelf inside its 16 mm
        // of material. It grazes the panel now: the derivation answers no hole, and the command that
        // measures the line can name the board it runs along.
        use std::f64::consts::FRAC_PI_2;
        let (mut project, shelf, _cover) = stacked();
        let root = project.root().id();
        let main = Bore::through(millimetres(5)).expect("a through bore");
        // The mouth on the shelf's top face, the axis along it.
        let along = Placement::new(DVec3::new(100.0, 100.0, 16.0), geom::DQuat::from_rotation_y(FRAC_PI_2))
            .expect("a placed segment");
        let id = project
            .add_drilling(
                root,
                "Graze",
                along,
                DrillingSpec::new(None, Some(main), millimetres(30), true).expect("a line spec"),
            )
            .expect("a stored line");
        let geometry = project.panel(shelf).expect("the shelf").geometry_with_fallbacks().expect("geometry");
        assert!(
            project.holes(shelf, &geometry).expect("the holes").holes().is_empty(),
            "a bore cannot run along the face of the board it names"
        );

        let mut resolve = |_id: Id| None;
        let panels = project
            .axis_panels(along.translation(), along.transform_vector(DVec3::Z), &mut resolve)
            .expect("the panels the axis meets");
        let first = panels.first().expect("the shelf the axis lies in");
        assert!(first.grazes(), "the axis lies in the face rather than crossing the material");
        assert_eq!(first.name(), "Shelf");
        assert_eq!(first.material(), Length::ZERO, "a graze enters no material");
        assert_eq!(id, project.drilling_ids()[0]);
    }

    #[test]
    fn both_holes_follow_a_segment_moved_thirty_millimetres() {
        let (mut project, shelf, cover) = stacked();
        let root = project.root().id();
        let near = Bore::new(millimetres(8), BoreDepth::Blind(millimetres(10))).expect("a blind bore");
        let far = Bore::through(millimetres(5)).expect("a through bore");
        let id = project
            .add_drilling(
                root,
                "Drilling",
                mouth(100, 100),
                DrillingSpec::new(Some(near), Some(far), millimetres(30), true).expect("a line spec"),
            )
            .expect("a segment");

        let centre = |project: &Project, panel: Id, axis: usize| -> i64 {
            let body = project.panel(panel).expect("a panel");
            let geometry = body.geometry_with_fallbacks().expect("geometry");
            let holes = project.holes(panel, &geometry).expect("the holes");
            let world = project.world_placement(panel).expect("a placement");
            let entry = holes.holes()[0].entry();
            let local = DVec3::new(entry[0].millimetres_f64(), entry[1].millimetres_f64(), entry[2].millimetres_f64());
            (world.transform_point(local).to_array()[axis] * 1_000.0).round() as i64
        };

        let (shelf_before, cover_before) = (centre(&project, shelf, 0), centre(&project, cover, 0));
        project
            .replace_drilling(
                id,
                mouth(130, 100),
                DrillingSpec::new(Some(near), Some(far), millimetres(30), true).expect("a line spec"),
                None,
            )
            .expect("the segment moves");
        assert_eq!(centre(&project, shelf, 0) - shelf_before, 30_000, "the shelf's hole moves with the segment");
        assert_eq!(centre(&project, cover, 0) - cover_before, 30_000, "the cover's hole moves with it");
    }

    #[test]
    fn a_zero_length_bore_drills_one_panel_and_not_two() {
        let (mut project, shelf, cover) = stacked();
        let root = project.root().id();
        let near = Bore::new(millimetres(8), BoreDepth::Blind(millimetres(10))).expect("a blind bore");
        let id = project
            .add_drilling(
                root,
                "Drilling",
                mouth(100, 100),
                DrillingSpec::new(Some(near), None, millimetres(30), true).expect("a line spec"),
            )
            .expect("a segment");
        assert_eq!(only_hole(&project, shelf, id), (8, 10, false));
        let body = project.panel(cover).expect("cover");
        let geometry = body.geometry_with_fallbacks().expect("geometry");
        assert!(project.holes(cover, &geometry).expect("the cover's holes").is_empty(), "no main bore is wanted");
    }

    #[test]
    fn a_through_bore_takes_each_panels_own_thickness() {
        for thickness in [16, 18] {
            let size = PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size");
            let board =
                Panel::new(Id::new(2).expect("id"), "Board", size, None, millimetres(thickness), Placement::IDENTITY)
                    .expect("a board");
            let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![board.into()]);
            let mut project = Project::new(root).expect("a project");
            let root = project.root().id();
            // The main bore runs forward, so the start sits under the board and the bore goes through.
            let below = Placement::new(DVec3::new(100.0, 100.0, -5.0), geom::DQuat::IDENTITY).expect("a segment");
            let main = Bore::through(millimetres(5)).expect("a through bore");
            let id = project
                .add_drilling(
                    root,
                    "Drilling",
                    below,
                    DrillingSpec::new(None, Some(main), millimetres(30), true).expect("a line spec"),
                )
                .expect("a segment");
            let (diameter, depth, through) = only_hole(&project, Id::new(2).expect("board"), id);
            assert_eq!(diameter, 5, "the bore is the one the segment names");
            assert_eq!(depth, thickness, "a through bore takes the crossed panel's thickness");
            assert!(through, "and it leaves the board");
        }
    }

    #[test]
    fn an_axis_that_misses_every_panel_drills_nothing() {
        let (mut project, shelf, cover) = stacked();
        let root = project.root().id();
        let far_away = Placement::new(DVec3::new(5_000.0, 5_000.0, -5.0), geom::DQuat::IDENTITY).expect("a segment");
        let near = Bore::through(millimetres(8)).expect("a through bore");
        project
            .add_drilling(
                root,
                "Drilling",
                far_away,
                DrillingSpec::new(Some(near), None, millimetres(30), true).expect("a line spec"),
            )
            .expect("a segment");
        for panel in [shelf, cover] {
            let body = project.panel(panel).expect("a panel");
            let geometry = body.geometry_with_fallbacks().expect("geometry");
            assert!(project.holes(panel, &geometry).expect("the holes").is_empty());
        }
    }

    #[test]
    fn a_third_panel_along_the_axis_receives_nothing() {
        let size = PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size");
        let board = |id: u64, at: f64| {
            let placement = Placement::new(DVec3::new(0.0, 0.0, at), geom::DQuat::IDENTITY).expect("a placed board");
            Panel::new(Id::new(id).expect("id"), "Board", size, None, millimetres(18), placement)
                .expect("a board")
                .into()
        };
        let root = Container::new(
            Id::new(1).expect("id"),
            "Root",
            Placement::IDENTITY,
            vec![board(2, 0.0), board(5, 20.0), board(7, 60.0)],
        );
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let near = Bore::new(millimetres(8), BoreDepth::Blind(millimetres(10))).expect("a blind bore");
        let far = Bore::through(millimetres(5)).expect("a through bore");
        project
            .add_drilling(
                root,
                "Drilling",
                mouth(100, 100),
                DrillingSpec::new(Some(near), Some(far), millimetres(30), true).expect("a line spec"),
            )
            .expect("a segment");
        let third = Id::new(7).expect("the third board");
        let body = project.panel(third).expect("the third board");
        let geometry = body.geometry_with_fallbacks().expect("geometry");
        let holes = project.holes(third, &geometry).expect("the holes");
        assert!(holes.is_empty(), "only two panels on one axis carry a bore");
    }

    #[test]
    fn a_line_that_drills_nothing_is_refused_before_a_node_exists() {
        // The spec is the gate: a caller that names no bore cannot build one, so no revision moves.
        let (project, _shelf, _cover) = stacked();
        assert!(matches!(DrillingSpec::new(None, None, millimetres(30), true), Err(DrillingError::NoBore)));
        assert_eq!(project.revision(), project.revision(), "a refused spec writes nothing");
    }

    #[test]
    fn a_segment_resolves_its_origin_and_axis_through_the_tree() {
        let (mut project, _shelf, _cover) = stacked();
        let root = project.root().id();
        let near = Bore::through(millimetres(5)).expect("a through bore");
        // The segment is turned a quarter turn about X, so its `+Z` points along world `-Y`.
        let turn = geom::DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2);
        let placement = Placement::new(DVec3::new(10.0, 20.0, 30.0), turn).expect("a turned segment");
        let id = project
            .add_drilling(
                root,
                "Drilling",
                placement,
                DrillingSpec::new(Some(near), None, millimetres(30), true).expect("a line spec"),
            )
            .expect("a segment");
        let found = project.drillings();
        assert_eq!(found.len(), 1);
        let segment = found[0];
        assert_eq!(segment.id(), id);
        assert_eq!(segment.origin(), DVec3::new(10.0, 20.0, 30.0));
        assert!((segment.axis() - DVec3::new(0.0, -1.0, 0.0)).length() < 1.0e-9, "{:?}", segment.axis());
        assert_eq!(segment.near(), Some(near));
        assert_eq!(segment.far(), None);
    }

    #[test]
    fn the_sample_project_carries_no_segment_until_one_is_added() {
        let mut project = sample_project();
        assert!(project.drillings().is_empty(), "a fresh document drills nothing");
        let root = project.root().id();
        let near = Bore::through(millimetres(5)).expect("a through bore");
        project
            .add_drilling(
                root,
                "Drilling",
                Placement::IDENTITY,
                DrillingSpec::new(Some(near), None, millimetres(30), true).expect("a line spec"),
            )
            .expect("a segment");
        assert_eq!(project.drillings().len(), 1);
    }
}
