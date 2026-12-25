//! A Basis scene as the nodes a document would create.
//!
//! The document's `Model` is a tree of `Obj` nodes, each with its own `Trans`, and this module is the
//! one place that decides what each of them becomes. Four rules, and nothing else is read:
//!
//! - **the tree is the file's tree.** A container (`1005`, `4001`, `4004`, `10001`) becomes a
//!   container and its children live under it, so the nesting a maker knows is the nesting they get;
//! - **a `4002` is a panel.** Its `Contour` is a ring set: the largest ring is the outline, the ones
//!   inside it are holes, a circle is a ring of its own. The outline is anchored at the panel's own
//!   zero corner and the placement is compensated, so every world point stays where the file drew it
//!   (ADR 0083). `Thick` is the board and `Mat` its material, by the words and the code the file
//!   writes;
//! - **a `3001` is one body per part of the component it names**, placed where the instance stands,
//!   each part carrying its own material;
//! - **a `10000` is a body too**, because its blob is the same multi-material mesh a component's is;
//! - **a drilling is a line and never a body.** A component's `Hole` is a point, an axis, a diameter
//!   and a depth in the component's own frame, and the instance that places the component places the
//!   line; a `3000` states the same numbers through its own `Trans`, and a `1004` that subtracts one
//!   keeps its other operand and drops the step. Two records that name the same point, axis,
//!   diameter and depth are one line (the owner's ruling of 2026-12-12, I4).
//!
//! What this build cannot reproduce is counted and named, never used to refuse the file: the owner's
//! ruling of 2026-12-13 makes the content the rule (`plan/notes/I2.md`). A constructive body is I5's
//! work, a cut I6's; a hole's pattern is counted because the file names no plane for it; a bent panel
//! and a panel with no board are named because no later task will invent them, and neither is
//! flattened into a shape it is not.
//!
//! The file's stated type (`FileType`) is never consulted: the same program writes scenes, hardware
//! documents and fragments in one container, and the import follows what a document holds.

use std::collections::{HashMap, HashSet};

use std::f64::consts::FRAC_1_SQRT_2;

use geom::{DQuat, DVec3};
use model::{
    BendAxis, BentForm, BooleanOp, Bore, BoreDepth, Contour, DrillingSpec, Mesh, PanelNominalSize, PanelOutline,
    Placement,
};
use units::{Degrees, Length};

use crate::basis::contour::{self, Record};
use crate::basis::cut::{self, Reading};
use crate::basis::outline;
use crate::basis::{Document, Kind, Node, malformed, mesh, revolve};
use crate::error::ImportError;
use crate::plan::{
    Material, Plan, Planned, PlannedBand, PlannedKind, PlannedMachining, Skipped, Step, StepShape, Swept,
};

/// The object kinds this module reads, as the file numbers them.
const K_CONTAINERS: &[i32] = &[1005, 4001, 4004, 4005, 10001];
const K_PANEL: i32 = 4002;
const K_INSTANCE: i32 = 3001;
const K_MESH_BODY: i32 = 10000;
/// An extrusion: a profile swept along the local `Z` by `Thickness`, which is negative on some
/// profiles — the other side of the plane (I5).
const K_EXTRUDE: i32 = 2004;
/// A revolution: a profile turned about the local `Y`, stored with no axis and no turn (I5).
const K_REVOLVE: i32 = 2002;
/// A boolean step. It is read only where its operands make it a drilling: a `1004` that subtracts a
/// drill cylinder keeps its other operand and drops the step (I4).
const K_BOOLEAN: i32 = 1004;
/// A drill cylinder: a drilling stated as a body, whose own fields are zero and whose placement is
/// its `Trans` (measured: 25 of them, every one a root, point `(0, 0, 0)` and axis `+Z`).
const K_DRILL_BODY: i32 = 3000;
/// How close two axes must be, in the units of the dedupe key, to be the same line.
const AXIS_RESOLUTION: f64 = 1.0e4;

/// The words a skipped kind is reported by, in the importer's own language.
///
/// The number stays in front, because it is what a person greps their file for; the words are what
/// makes the report readable without the domain file open beside it.
const KINDS: &[(i32, &str)] = &[
    (1001, "dimension frame"),
    (1002, "layer"),
    (1003, "object"),
    (1004, "boolean"),
    (2001, "sweep"),
    (4003, "block"),
    (4005, "semi-finished part"),
    (4006, "cutout"),
    (6000, "marker"),
    (8001, "line"),
    (8002, "circle"),
    (8100, "contour set"),
    (9000, "annotation"),
];

/// How deep the tree may nest before the walk refuses it, so a hostile file cannot exhaust the stack.
const MAX_DEPTH: usize = 64;

/// The most steps one body's history may hold.
///
/// The document stores a bounded feature list and a step is one feature, so a tree this build cannot
/// hold is counted and named here rather than refused by the command that would end an import.
const MAX_STEPS: usize = 30;

/// The most nodes one document may turn into, so a scene stays a scene.
const MAX_NODES: usize = 65_536;

/// The most children one container may state, so its walk is bounded before it begins.
const MAX_CHILDREN: usize = 65_536;

/// How far a ring's bounds may miss the outline's and still be a hole in it, in millimetres.
const JOINT: f64 = 1.0e-3;

/// The half turn that puts a Basis document into the document's own frame.
///
/// The program is **Y-up with `+Z` towards its viewer** — measured on the owner's cabinet: its
/// shelves' thickness lies along `Y`, its depth along `Z`, its back sheet at the low `Z` and its
/// height, 2 310 mm, along `Y`. The document is `+Z` up with its front towards `+Y` and a viewer's
/// left at `+X` (`docs/domain/products.md`), and the program draws its origin at the left, bottom and
/// far corner of the box, so its viewer's left is `-X`.
///
/// One half turn about the axis through `+Y` and `+Z` does both: `X` becomes `-X` — the maker's left
/// stays their left — `Y` becomes `Z` — up stays up — and `Z` becomes `Y` — the front stays the
/// front. It is a rotation and not a mirror, so a piece keeps its handedness (ADR 0264 is the same
/// decision for a glTF, taken at the same door).
const FRAME: DQuat = DQuat::from_xyzw(0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2, 0.0);

impl Document {
    /// The nodes a document would create from this document's model.
    ///
    /// The whole file's answer is decided here, before a document is touched: a caller applies the
    /// plan with the commands it already has, so an import is one undo entry and a plan that cannot
    /// be made is a sentence rather than a half-imported scene (K18).
    pub fn plan(&self) -> Result<Plan, ImportError> {
        let mut builder = Builder {
            block: self.block(),
            components: HashMap::new(),
            placed: HashSet::new(),
            lines: HashSet::new(),
            nodes: Vec::new(),
            kinds: Vec::new(),
            refused: Vec::new(),
            skipped: Skipped::default(),
        };
        if let Some(list) = self.furn_list() {
            // A component is named after its own `FastID` in the dictionary, so the list's children
            // are read by their fields and never by a name: the one they carry is the number an
            // instance looks them up by (docs/domain/basis-file.md).
            for component in list.kids() {
                if let Some(id) = component.int("FastID") {
                    builder.components.insert(id, component);
                }
            }
        }
        if let Some(model) = self.model() {
            let start = builder.nodes.len();
            for root in objects(model) {
                builder.walk(root, None, Placement::IDENTITY, true, 0)?;
            }
            // A library item that holds several models — a hinge beside the two spare cups it ships
            // with, a bracket beside the drills it mounts by — arrives as one group named after the
            // document, so the tree holds one file and not a row of orphan siblings (measured: 4 890
            // of the owner's 6 810 set documents hold more than one model root).
            //
            // A product scene is one model whose parts are its own, so it is not wrapped: the file is
            // the product, and its 19 roots are the cabinet's parts (measured on `шкаф.b3d`).
            if self.kind() != Some(Kind::Model) {
                builder.group(start, model.at(), self.header().name());
            }
        }
        builder.unplaced_components();
        Ok(Plan::new(builder.nodes, builder.skipped, builder.kinds, builder.refused, None))
    }
}

/// The `Obj` children of a node, whether the file writes them under an `Objs` array or beside it.
fn objects(node: &Node) -> Vec<&Node> {
    let mut out = Vec::new();
    for kid in node.kids() {
        match kid.name() {
            "Obj" => out.push(kid),
            "Objs" => out.extend(kid.children("Obj")),
            _ => {}
        }
    }
    out
}

/// The walk: one node, its kind, and everything the file nests under it.
struct Builder<'a> {
    block: usize,
    components: HashMap<i32, &'a Node>,
    /// The components some instance names, so the ones it does not are counted with their holes.
    placed: HashSet<i32>,
    /// The lines already planned, by the numbers that make two records one drilling.
    lines: HashSet<LineKey>,
    nodes: Vec<Planned>,
    kinds: Vec<(String, usize)>,
    refused: Vec<String>,
    skipped: Skipped,
}

impl<'a> Builder<'a> {
    /// Plans one object and, for a container, its children.
    ///
    /// `carried` is the placement of the ancestors that became no node of their own — a `1004` keeps
    /// its own frame but is not created, so its operands stand in it — and `at_root` says whether
    /// that frame is the file's own root, which is the one place its up axis becomes the document's.
    fn walk(
        &mut self,
        node: &'a Node,
        parent: Option<usize>,
        carried: Placement,
        at_root: bool,
        depth: usize,
    ) -> Result<(), ImportError> {
        if depth >= MAX_DEPTH {
            return Err(malformed(self.block, node.at(), format!("the model nests deeper than {MAX_DEPTH} levels")));
        }
        if self.nodes.len() >= MAX_NODES {
            return Err(malformed(
                self.block,
                node.at(),
                format!("the model holds more than {MAX_NODES} objects, and a scene is smaller"),
            ));
        }
        let kind = node.int("Type").unwrap_or_default();
        let own = self.placement(node)?;
        // The file's up axis becomes the document's here and only here: a root's placement is the
        // world, and everything under it is stated in its parent's axes already.
        let own = if at_root { turn(own) } else { own };
        let placement = Placement::compose(carried, own).map_err(|error| {
            malformed(
                self.block,
                node.at(),
                format!("a placement cannot be composed with the one it stands in: {error}"),
            )
        })?;
        let name = node.text("Name").map(|name| name.trim().to_owned()).filter(|name| !name.is_empty());
        if K_CONTAINERS.contains(&kind) {
            let index = self.push(Planned {
                offset: node.at(),
                parent,
                name,
                source_name: None,
                class: None,
                placement,
                kind: PlannedKind::Component,
            });
            let children = objects(node);
            if children.len() > MAX_CHILDREN {
                return Err(malformed(
                    self.block,
                    node.at(),
                    format!("a container holds more than {MAX_CHILDREN} children"),
                ));
            }
            for child in children {
                self.walk(child, Some(index), Placement::IDENTITY, false, depth.saturating_add(1))?;
            }
            return Ok(());
        }
        match kind {
            K_PANEL => {
                if let Some(panel) = self.panel(node, placement, name.clone())? {
                    self.push(Planned {
                        offset: node.at(),
                        parent,
                        name,
                        source_name: None,
                        class: None,
                        placement: panel.placement,
                        kind: panel.kind,
                    });
                }
                Ok(())
            }
            K_INSTANCE => self.instance(node, parent, placement, name),
            K_MESH_BODY => self.body(node, parent, placement, name, node.blob("TriData")),
            K_EXTRUDE => self.extrusion(node, parent, placement, name),
            K_REVOLVE => self.revolution(node, parent, placement, name),
            K_DRILL_BODY => {
                let numbers = Drilling::of(node);
                self.line(node, parent, placement, name, numbers)
            }
            K_BOOLEAN => self.boolean(node, parent, placement, depth),
            other => {
                self.count_kind(other);
                Ok(())
            }
        }
    }

    /// Adds one node and answers its index, which its children name as their parent.
    fn push(&mut self, node: Planned) -> usize {
        let index = self.nodes.len();
        self.nodes.push(node);
        index
    }

    /// Wraps the nodes the model's roots made in one group named after the document.
    ///
    /// `start` is the index the first of those nodes was pushed at. A document whose roots made a
    /// single node is left as it is: a group around one thing is a click the person has to learn for
    /// nothing. The group is inserted *before* them rather than appended, because a parent must
    /// precede its children in the plan (the importer creates the nodes in this order), so every
    /// parent index at or after `start` moves up by one.
    fn group(&mut self, start: usize, offset: usize, name: &str) {
        let roots = (start..self.nodes.len())
            .filter(|index| self.nodes.get(*index).is_some_and(|node| node.parent.is_none()))
            .count();
        if roots < 2 {
            return;
        }
        let name = match name.split_once('\r') {
            Some((words, _code)) => words,
            None => name,
        };
        let name = name.trim();
        let group = Planned {
            offset,
            parent: None,
            name: (!name.is_empty()).then(|| name.to_owned()),
            source_name: None,
            class: None,
            placement: Placement::IDENTITY,
            kind: PlannedKind::Component,
        };
        self.nodes.insert(start, group);
        for node in self.nodes.iter_mut().skip(start.saturating_add(1)) {
            node.parent = Some(match node.parent {
                Some(parent) => parent.saturating_add(1),
                None => start,
            });
        }
    }

    /// Counts a node of a kind this build does not make an object of, under its own words.
    fn count_kind(&mut self, kind: i32) {
        let words = KINDS
            .iter()
            .find(|(number, _)| *number == kind)
            .map(|(_, words)| (*words).to_owned())
            .unwrap_or_else(|| "object of this type".to_owned());
        self.count(&format!("{kind} {words}"));
    }

    /// Names one object the conversion did not make, by the name and the id the file gives it.
    fn refuse(&mut self, what: &str, node: &Node) {
        let name = node.text("Name").map(str::trim).filter(|name| !name.is_empty()).unwrap_or("unnamed");
        let id = node.int("ID");
        let sentence = match id {
            Some(id) => format!("{what} `{name}` (#{id})"),
            None => format!("{what} `{name}`"),
        };
        self.refused.push(sentence);
    }

    /// Adds one to a named count, keeping the order the kinds were first met in.
    fn count(&mut self, key: &str) {
        if let Some(entry) = self.kinds.iter_mut().find(|(name, _)| name == key) {
            entry.1 = entry.1.saturating_add(1);
        } else {
            self.kinds.push((key.to_owned(), 1));
        }
    }

    /// The placement a node states, in the file's own frame.
    ///
    /// A node's placement is relative to its parent, so the file's frame reaches the document at the
    /// roots alone ([`turn`]): a child's numbers are its parent's axes, which the parent already
    /// carries, and turning them twice would rotate a cabinet's own parts against each other.
    fn placement(&self, node: &Node) -> Result<Placement, ImportError> {
        let Some(trans) = node.child("Trans") else { return Ok(Placement::IDENTITY) };
        let value = |name: &str| trans.number(name).unwrap_or_default();
        let translation = DVec3::new(value("X"), value("Y"), value("Z"));
        if !translation.is_finite() {
            return Err(malformed(self.block, node.at(), "a placement stands at a point that is not a number"));
        }
        let rotation = DQuat::from_xyzw(value("Rx"), value("Ry"), value("Rz"), value("Rw"));
        let rotation = if !rotation.is_finite() || rotation.length() <= f64::EPSILON {
            DQuat::IDENTITY
        } else {
            rotation.normalize()
        };
        Placement::new(translation, rotation)
            .map_err(|error| malformed(self.block, node.at(), format!("a placement is not rigid: {error}")))
    }

    /// A `4002` panel: its ring set, its thickness, its material and its bands.
    fn panel(
        &mut self,
        node: &'a Node,
        placement: Placement,
        _name: Option<String>,
    ) -> Result<Option<PlannedPanel>, ImportError> {
        let Some(blob) = node.blob("Contour") else {
            self.count("panel with no contour");
            return Ok(None);
        };
        let thickness = node.number("Thick").and_then(length);
        let Some(thickness) = thickness.filter(|thickness| *thickness > Length::ZERO) else {
            // 62 of 812 measured panels state a thickness of zero: a panel of no board is not a
            // panel, and neither is one whose board no document length can hold.
            self.count("panel with no board");
            self.refuse("a panel of no board", node);
            return Ok(None);
        };
        let records = contour::records(blob, self.block)?;
        let (rings, _open) = contour::rings(&records);
        let Some((outline_shape, holes)) = self.rings_of(&records, &rings) else {
            self.count("panel with no outline");
            return Ok(None);
        };
        let shift = outline_shape.shift;
        let ring = contour::ring_contour(&records, &outline_shape.ring, shift, self.block)?;
        let size = PanelNominalSize::new(
            micrometres(outline_shape.bounds[2] - outline_shape.bounds[0], self.block)?,
            micrometres(outline_shape.bounds[3] - outline_shape.bounds[1], self.block)?,
        )
        .map_err(|error| malformed(self.block, node.at(), format!("a panel's outline is not a size: {error}")))?;
        let mut carried = Vec::with_capacity(holes.len());
        for hole in holes {
            match contour::ring_contour(&records, &hole, shift, self.block) {
                Ok(ring) => carried.push(ring),
                // A hole this build cannot frame leaves the panel whole and says so: a hole is
                // missing material, and a panel without one is a shape the shop cuts again.
                Err(_) => self.count("hole this build cannot frame"),
            }
        }
        // A board our own features can draw — the nominal rectangle, with corner radii and chamfers,
        // bowed edges and nothing else — is born as the *parametric* panel, so its four ends, its
        // treatments and its trims are editable numbers rather than a ring of segments. Only a shape
        // our features cannot draw keeps the ring the file stated (the owner's ruling of 2026-12-13).
        let (outline, size, shift, anchor) = match outline::parametric(&ring) {
            Some(found) => {
                // A bow may stand outside the nominal rectangle, so the panel's zero is the
                // rectangle's corner and not the ring's bounds: the ring and the placement both move
                // by that difference, and every world point stays where the file drew it.
                let shift = [shift[0] - found.origin[0], shift[1] - found.origin[1]];
                let anchor = [outline_shape.bounds[0] + found.origin[0], outline_shape.bounds[1] + found.origin[1]];
                (Some(found.outline), found.size, shift, anchor)
            }
            None => (
                Some(PanelOutline::Contour { contour: ring.clone() }),
                size,
                shift,
                [outline_shape.bounds[0], outline_shape.bounds[1]],
            ),
        };
        let bent = node.flag("Bent") == Some(true) || node.child("BentContour").is_some();
        let (bend, size) = if bent {
            match self.bent_form(node, size) {
                Some(form) => {
                    let nominal = match form.nominal_size() {
                        Ok(nominal) => nominal,
                        Err(error) => {
                            self.count("bent panel");
                            self.refuse(&format!("a bent panel with an unsupported bend ({error})"), node);
                            return Ok(None);
                        }
                    };
                    if nominal != size {
                        if matches!(outline, Some(PanelOutline::Rect { .. })) {
                            (Some(form), nominal)
                        } else {
                            self.count("bent panel");
                            self.refuse("a bent panel whose bend does not match its outline", node);
                            return Ok(None);
                        }
                    } else {
                        (Some(form), size)
                    }
                }
                None => {
                    self.count("bent panel");
                    self.refuse("a bent panel with an unsupported bend", node);
                    return Ok(None);
                }
            }
        } else {
            (None, size)
        };
        let ring = if outline_shape.shift == shift {
            ring
        } else {
            contour::ring_contour(&records, &outline_shape.ring, shift, self.block)?
        };
        let seats = outline::seats(outline.as_ref().unwrap_or(&PanelOutline::default()), size);
        let bands = self.bands(node, &outline_shape.ring, &seats);
        let machining = self.cuts(node, &ring, &seats, shift, thickness)?;
        let material = node.text("Mat").map(Material::of).filter(|material| !material.name().is_empty());
        let decor_direction = texture_direction(node);
        Ok(Some(PlannedPanel {
            placement: anchored(placement, anchor),
            kind: PlannedKind::Panel {
                outline,
                bands: Vec::new(),
                outline_bands: bands,
                size,
                thickness,
                holes: carried,
                machining,
                material,
                decor_direction,
                bend,
            },
        }))
    }

    /// The bend a Basis board states in `BentContour`, mapped to the document's bend form.
    ///
    /// A `BentContour` is the side profile of the bend in the board's own plane: one arc is K3's
    /// arc form (chord and sagitta), and a line-arc-line chain is its wall form (two straight legs
    /// joined by an arc). Any other profile or a sweep past a semicircle is a shape the document's
    /// bend form cannot express and answers `None`, which the caller refuses by the node's name.
    fn bent_form(&mut self, node: &Node, size: PanelNominalSize) -> Option<BentForm> {
        let raw = node.blob("BentContour")?;
        let records = contour::records(raw, self.block).ok()?;
        let bent_direction = node.int("BentDirection");
        let concave_for = |counter_clockwise: bool| -> bool {
            match bent_direction {
                Some(direction) => direction != 1,
                None => counter_clockwise,
            }
        };
        let axis_width = |axis: BendAxis| match axis {
            BendAxis::Y => size.width(),
            BendAxis::X => size.length(),
        };
        if let [Record::Arc { center, start, end, counter_clockwise }] = records.as_slice() {
            let chord_vec = [end[0] - start[0], end[1] - start[1]];
            let axis = if chord_vec[0].abs() >= chord_vec[1].abs() { BendAxis::Y } else { BendAxis::X };
            let radius = ((start[0] - center[0]).powi(2) + (start[1] - center[1]).powi(2)).sqrt();
            let chord = (chord_vec[0].powi(2) + chord_vec[1].powi(2)).sqrt();
            if !(radius > 0.0 && chord > 0.0) {
                return None;
            }
            let from = (start[1] - center[1]).atan2(start[0] - center[0]);
            let to = (end[1] - center[1]).atan2(end[0] - center[0]);
            let sweep = if *counter_clockwise {
                (to - from).rem_euclid(std::f64::consts::TAU)
            } else {
                (from - to).rem_euclid(std::f64::consts::TAU)
            };
            if sweep <= 1.0e-9 || sweep >= std::f64::consts::PI - 1.0e-6 {
                return None;
            }
            let mid = [(start[0] + end[0]) * 0.5, (start[1] + end[1]) * 0.5];
            let centre_to_mid = ((mid[0] - center[0]).powi(2) + (mid[1] - center[1]).powi(2)).sqrt();
            let sagitta = radius - centre_to_mid;
            if !(sagitta > 0.0 && sagitta < chord * 0.5) {
                return None;
            }
            let form = BentForm::Arc {
                chord: length(chord)?,
                sagitta: length(sagitta)?,
                width: axis_width(axis),
                shift: Length::ZERO,
                axis,
                concave: concave_for(*counter_clockwise),
            };
            form.shape().ok()?;
            return Some(form);
        }
        if let [
            Record::Line { start: first, end: first_end },
            Record::Arc { center, start, end, counter_clockwise },
            Record::Line { end: last_end, .. },
        ] = records.as_slice()
        {
            let joined = (first_end[0] - start[0]).abs() < 1.0e-3
                && (first_end[1] - start[1]).abs() < 1.0e-3
                && (last_end[0] - end[0]).abs() < 1.0e-3
                && (last_end[1] - end[1]).abs() < 1.0e-3;
            if !joined {
                return None;
            }
            let leg_a = ((first_end[0] - first[0]).powi(2) + (first_end[1] - first[1]).powi(2)).sqrt();
            let leg_b = ((last_end[0] - end[0]).powi(2) + (last_end[1] - end[1]).powi(2)).sqrt();
            let radius = ((start[0] - center[0]).powi(2) + (start[1] - center[1]).powi(2)).sqrt();
            let from = (start[1] - center[1]).atan2(start[0] - center[0]);
            let to = (end[1] - center[1]).atan2(end[0] - center[0]);
            let sweep = if *counter_clockwise {
                (to - from).rem_euclid(std::f64::consts::TAU)
            } else {
                (from - to).rem_euclid(std::f64::consts::TAU)
            };
            if !(leg_a > 0.0 && leg_b > 0.0 && radius > 0.0 && sweep > 1.0e-9 && sweep < std::f64::consts::TAU - 1.0e-6)
            {
                return None;
            }
            let chord_dir = [start[0] - center[0] + end[0] - center[0], start[1] - center[1] + end[1] - center[1]];
            let axis = if chord_dir[0].abs() >= chord_dir[1].abs() { BendAxis::Y } else { BendAxis::X };
            let angle = Degrees::from_millidegrees((sweep.to_degrees() * 1000.0).round() as i64);
            let form = BentForm::Wall {
                leg_a: length(leg_a)?,
                leg_b: length(leg_b)?,
                angle,
                radius: length(radius)?,
                width: axis_width(axis),
                symmetric: false,
                axis,
                concave: concave_for(*counter_clockwise),
            };
            form.shape().ok()?;
            return Some(form);
        }
        None
    }

    /// The machining the file puts on the board, recognised by its own geometry.
    ///
    /// The program calls a rebate in the face, a slot in the end and a mitre of the end all «паз»,
    /// and our model keeps them apart, so [`cut::read`] decides which operation each record is. A
    /// shape this build has no operation for — a countersink, a rounded corner, a milled recess — is
    /// counted under its own words and named by the name the file gives it, never guessed (§4.9).
    fn cuts(
        &mut self,
        node: &Node,
        ring: &Contour,
        seats: &[outline::Seat],
        shift: [f64; 2],
        thickness: Length,
    ) -> Result<Vec<PlannedMachining>, ImportError> {
        let Some(group) = node.child("Cuts") else { return Ok(Vec::new()) };
        // The board's own outline decides whether a channel it states is material: a file draws a
        // cutter's path over its blank, and a band beyond the outline is not a cut of this board.
        let outline = ring.to_geometry().ok().and_then(|geometry| geom::Region::new(geometry, Vec::new()).ok());
        let mut out = Vec::new();
        for cut in group.children("Cut") {
            match cut::read(cut, seats, outline.as_ref(), shift, thickness, self.block)? {
                Reading::Carried(machining) => out.push(machining),
                Reading::Uncarried(words) => {
                    self.count(words);
                    self.refuse("a cut this build cannot carry", cut);
                }
            }
        }
        Ok(out)
    }

    /// The outline ring and the rings inside it, or `None` when the records frame no ring.
    ///
    /// The outline is the ring that encloses the most area, and `shift` is the outline's own minimum
    /// corner negated: the ring the document stores is moved by it so that corner becomes the
    /// panel's zero.
    fn rings_of(&mut self, records: &[Record], rings: &[Vec<usize>]) -> Option<(RingShape, Vec<Vec<usize>>)> {
        let mut shapes: Vec<RingShape> = rings
            .iter()
            .filter_map(|ring| {
                let bounds = contour::ring_bounds(records, ring)?;
                Some(RingShape {
                    ring: ring.clone(),
                    bounds,
                    area: contour::ring_area(records, ring).abs(),
                    shift: [-bounds[0], -bounds[1]],
                })
            })
            .collect();
        shapes.sort_by(|left, right| right.area.total_cmp(&left.area));
        let outline = shapes.first()?.clone();
        let mut holes = Vec::new();
        for ring in shapes.iter().skip(1) {
            // A ring that stands outside the outline is a second piece of a board, which one panel
            // cannot hold: it is named instead of becoming a hole in the middle.
            let inside = ring.bounds[0] >= outline.bounds[0] - JOINT
                && ring.bounds[1] >= outline.bounds[1] - JOINT
                && ring.bounds[2] <= outline.bounds[2] + JOINT
                && ring.bounds[3] <= outline.bounds[3] + JOINT;
            if inside {
                holes.push(ring.ring.clone());
            } else {
                self.count("ring outside the outline");
            }
        }
        Some((outline, holes))
    }

    /// The bands the file glues to the panel's ends, each on the end its `Elem` names.
    ///
    /// `Elem` is an index into the contour's own record list, which is not the ring's travel order:
    /// the records of 51 of 252 measured panels are stored out of order and 30 of those carry bands,
    /// so the index is mapped onto the ring instead of taken as a position in it. The seat that
    /// mapping lands on says which end of the board the band covers — a rectangle's end, or the
    /// segment of the ring a shaped board was built from.
    fn bands(&mut self, node: &Node, ring: &[usize], seats: &[outline::Seat]) -> Vec<PlannedBand> {
        let Some(butts) = node.child("Butts") else { return Vec::new() };
        let mut out = Vec::new();
        for butt in butts.kids() {
            let Some(elem) = butt.int("Elem").and_then(|elem| usize::try_from(elem).ok()) else {
                self.count("band with no segment");
                continue;
            };
            let Some(seat) = ring.iter().position(|index| *index == elem) else {
                self.count("band on a segment the contour does not have");
                continue;
            };
            let Some(material) = butt.text("Mat").map(Material::of).filter(|material| !material.name().is_empty())
            else {
                self.count("band with no material");
                continue;
            };
            let Some(end) = seats.get(seat).map(|seat| seat.edge) else {
                self.count("band on a segment the contour does not have");
                continue;
            };
            let thickness = butt.number("Thick").and_then(length).unwrap_or(Length::ZERO);
            let width = butt.number("Width").and_then(length).unwrap_or(Length::ZERO);
            out.push(PlannedBand { edge: end, thickness, width, material });
        }
        out
    }

    /// A `3001`: one body per part of the component the instance names, and one line per hole it
    /// states.
    fn instance(
        &mut self,
        node: &'a Node,
        parent: Option<usize>,
        placement: Placement,
        name: Option<String>,
    ) -> Result<(), ImportError> {
        let Some(fast_id) = node.int("FastID") else {
            self.count("instance of no component");
            return Ok(());
        };
        let Some(component) = self.components.get(&fast_id).copied() else {
            self.count("instance of a component the file does not carry");
            return Ok(());
        };
        self.placed.insert(fast_id);
        let blob = component.blob("TriData");
        self.body(node, parent, placement, name.clone(), blob)?;
        self.holes(component, parent, placement, name)
    }

    /// The drilling lines a component states, placed where the instance that names it stands.
    ///
    /// A hole is a point and an axis in the component's own frame — measured: a component carries no
    /// `Trans` of its own — so the instance's placement is the whole of the composition, and the
    /// panel each line drills is derived by the document from the line itself (ADR 0272).
    fn holes(
        &mut self,
        component: &'a Node,
        parent: Option<usize>,
        placement: Placement,
        name: Option<String>,
    ) -> Result<(), ImportError> {
        let Some(group) = component.child("Holes") else { return Ok(()) };
        let component_name =
            component.text("Name").map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned).or(name);
        for hole in group.children("Hole") {
            let numbers = Drilling::of(hole);
            self.pattern(hole);
            self.line(hole, parent, placement, component_name.clone(), numbers)?;
        }
        Ok(())
    }

    /// The drill points and slots a hole's own contour states, counted and named.
    ///
    /// The circles of a pattern lie on a plane through the hole's point, normal to its axis, and the
    /// file names no basis for that plane: measured on the only two patterns of the corpus, the
    /// component's own XY puts every circle 24 mm off the hole's line and the flipped `y` puts them on
    /// it, so neither reading is proved and a wrong one drills a shop's boards in the wrong place.
    /// The points are therefore counted and named, and the hole's own line still lands (§4.9).
    fn pattern(&mut self, hole: &Node) {
        let Some(blob) = hole.blob("Contour") else { return };
        let Ok(records) = contour::records(blob, self.block) else {
            self.count("pattern this build cannot frame");
            return;
        };
        let (rings, open) = contour::rings(&records);
        for ring in &rings {
            let circle = ring.len() == 1 && matches!(records.get(ring[0]), Some(Record::Circle { .. }));
            if circle {
                self.count("drill point of a pattern");
            } else {
                self.count("slot of a pattern");
            }
        }
        for _ in 0..open {
            self.count("pattern this build cannot frame");
        }
    }

    /// One drilling line: its frame, its bore and the line's own length.
    ///
    /// A file's line is the file's own statement — a hardware document has no boards at all, and in a
    /// scene the board a line drills may stand later in the file than the line — so the node it
    /// becomes is not measured against the document here (I4).
    fn line(
        &mut self,
        node: &'a Node,
        parent: Option<usize>,
        carried: Placement,
        name: Option<String>,
        numbers: Drilling,
    ) -> Result<(), ImportError> {
        let Drilling { point, axis, radius, depth, mode } = numbers;
        let point = DVec3::from_array(point);
        let axis = DVec3::from_array(axis);
        if !point.is_finite() || !axis.is_finite() {
            self.count("drilling stated by numbers that are not numbers");
            self.refuse("a drilling that stands at no point", node);
            return Ok(());
        }
        if axis.length() <= 1.0e-6 {
            self.count("drilling with no axis");
            self.refuse("a drilling with no axis", node);
            return Ok(());
        }
        let Some(frame) = Placement::new(point, DQuat::from_rotation_arc(DVec3::Z, axis.normalize())).ok() else {
            self.count("drilling whose axis is no direction");
            self.refuse("a drilling whose axis is no direction", node);
            return Ok(());
        };
        let placement = Placement::compose(carried, frame).map_err(|error| {
            malformed(self.block, node.at(), format!("a drilling cannot stand where it says: {error}"))
        })?;
        // The diameter and the depth are the file's own numbers: a bore that is no bore is counted
        // and named rather than turned into a hole of a size the file never stated.
        let Some(diameter) = Length::from_millimetres_f64((radius * 2.0).abs()) else {
            self.count("drilling this build cannot cut");
            self.refuse("a drilling of no diameter", node);
            return Ok(());
        };
        let Some(depth) = Length::from_millimetres_f64(depth.abs()) else {
            self.count("drilling this build cannot cut");
            self.refuse("a drilling of no depth", node);
            return Ok(());
        };
        let bore = Bore::new(diameter, BoreDepth::Blind(depth));
        let Ok(bore) = bore else {
            self.count("drilling this build cannot cut");
            let reason = bore.err().map(|error| error.to_string()).unwrap_or_default();
            self.refused.push(format!("a drilling this build cannot cut: {reason}"));
            return Ok(());
        };
        let Ok(spec) = DrillingSpec::new(None, Some(bore), depth, true) else {
            self.count("drilling this build cannot cut");
            self.refused.push("a drilling whose line is no segment".to_owned());
            return Ok(());
        };
        let key = LineKey::of(parent, placement, axis.normalize(), diameter, depth);
        if !self.lines.insert(key) {
            // Two records that name the same point, axis, diameter and depth are one line: a `.f3d`
            // states a fitting's hole in the component and again as a drill body (I1).
            self.count("drilling the file states twice");
            return Ok(());
        }
        self.push(Planned {
            offset: node.at(),
            parent,
            name,
            source_name: None,
            class: None,
            placement,
            kind: PlannedKind::Drilling { spec, fastener: None, drill_mode: mode },
        });
        Ok(())
    }

    /// A `1004`: a boolean step, which is a drilling in one shape and a solid body in every other.
    ///
    /// A difference whose operand is a drill cylinder keeps its other operands and drops the step —
    /// the cylinder is a line, not a body — and the operands are read in the step's own frame, which
    /// carries its placement without becoming a node (I4). Every other step is read as the history of
    /// one body: the step's own placement is already composed by [`Builder::walk`], so the tree is
    /// read from the identity and composes it once (I5).
    fn boolean(
        &mut self,
        node: &'a Node,
        parent: Option<usize>,
        placement: Placement,
        depth: usize,
    ) -> Result<(), ImportError> {
        let operands = objects(node);
        let drills = operands.iter().filter(|operand| operand.int("Type") == Some(K_DRILL_BODY)).count();
        if drills > 0 {
            for operand in operands {
                self.walk(operand, parent, placement, false, depth.saturating_add(1))?;
            }
            return Ok(());
        }
        self.constructive(node, parent, depth)
    }

    /// A `2004` that stands on its own: one profile swept by one height, which is one body.
    fn extrusion(
        &mut self,
        node: &'a Node,
        parent: Option<usize>,
        placement: Placement,
        name: Option<String>,
    ) -> Result<(), ImportError> {
        let Some((profile, negative)) = self.swept(node)? else { return Ok(()) };
        let placement = if negative { other_side(placement, profile.height) } else { placement };
        let material = material_of(node);
        self.push(Planned {
            offset: node.at(),
            parent,
            name,
            source_name: None,
            class: None,
            placement,
            kind: PlannedKind::Constructive { profile, steps: Vec::new(), material, mirrored: false },
        });
        Ok(())
    }

    /// A `2002` that stands on its own: the surface its profile turns, baked to a mesh.
    fn revolution(
        &mut self,
        node: &'a Node,
        parent: Option<usize>,
        placement: Placement,
        name: Option<String>,
    ) -> Result<(), ImportError> {
        let Some(mesh) = self.revolved(node)? else { return Ok(()) };
        let material = material_of(node);
        self.push(Planned {
            offset: node.at(),
            parent,
            name,
            source_name: None,
            class: None,
            placement,
            kind: PlannedKind::Body { mesh, mirrored: false, material },
        });
        Ok(())
    }

    /// The body a `1004` states: the profile its left spine starts from and one step per operation.
    ///
    /// The step's own placement is already in `node`'s frame, so the walk starts the tree at the
    /// identity: composing it twice would turn a fitting's own parts against each other.
    fn constructive(&mut self, node: &'a Node, parent: Option<usize>, depth: usize) -> Result<(), ImportError> {
        // The file's up axis becomes the document's at a root and nowhere else, exactly as it does
        // for every other node of the walk ([`turn`]): the tree is read from the identity, so the
        // turn has to be said here instead.
        let Some(tree) = self.tree(node, Placement::IDENTITY, depth, true)? else { return Ok(()) };
        // A body the file calls «Вычитание тел1» is named after the operation that built it, which is
        // a builder's step and not a part: the shell names a root after the file it came from, and
        // keeps the file's own word only for a body that stands inside a container.
        let name =
            parent.and_then(|_| node.text("Name").map(|name| name.trim().to_owned()).filter(|name| !name.is_empty()));
        self.push(Planned {
            offset: node.at(),
            parent,
            name,
            source_name: None,
            class: None,
            placement: tree.placement,
            kind: PlannedKind::Constructive {
                profile: tree.profile,
                steps: tree.steps,
                material: tree.material,
                mirrored: false,
            },
        });
        Ok(())
    }

    /// One constructive tree: its left spine's extrusion, and a step for every operation above it.
    ///
    /// The tree is binary in every measured sample, and it is left-nested, so its left spine is the
    /// body's first feature and every right operand is a step's frozen cutter. A tree that starts
    /// from anything but an extrusion is refused by name: this document's body begins with a sweep of
    /// its own path, and nothing creates one that begins with a surface (I5).
    fn tree(
        &mut self,
        node: &'a Node,
        carried: Placement,
        depth: usize,
        at_root: bool,
    ) -> Result<Option<Tree>, ImportError> {
        if depth >= MAX_DEPTH {
            return Err(malformed(self.block, node.at(), format!("the model nests deeper than {MAX_DEPTH} levels")));
        }
        let own = self.placement(node)?;
        let own = if at_root { turn(own) } else { own };
        let world = Placement::compose(carried, own).map_err(|error| {
            malformed(
                self.block,
                node.at(),
                format!("a placement cannot be composed with the one it stands in: {error}"),
            )
        })?;
        match node.int("Type").unwrap_or_default() {
            K_EXTRUDE => {
                let material = material_of(node);
                let Some((profile, negative)) = self.swept(node)? else { return Ok(None) };
                let placement = if negative { other_side(world, profile.height) } else { world };
                Ok(Some(Tree { placement, profile, steps: Vec::new(), material }))
            }
            K_BOOLEAN => {
                let operands = objects(node);
                let [left, right] = operands.as_slice() else {
                    self.count(&format!("boolean of {} bodies", operands.len()));
                    self.refuse("a boolean that is not of two bodies", node);
                    return Ok(None);
                };
                let Some(op) = operation(node) else {
                    self.count("boolean of an operation this build does not know");
                    self.refuse("a boolean of an unknown operation", node);
                    return Ok(None);
                };
                let Some(mut tree) = self.tree(left, world, depth.saturating_add(1), false)? else { return Ok(None) };
                let Some(step) = self.step(right, world, tree.placement, op, tree.material.as_ref())? else {
                    return Ok(None);
                };
                tree.steps.push(step);
                if tree.steps.len() > MAX_STEPS {
                    self.count("boolean tree with more steps than one body holds");
                    self.refuse("a boolean tree this build cannot hold", node);
                    return Ok(None);
                }
                Ok(Some(tree))
            }
            kind => {
                let words = match kind {
                    K_REVOLVE => "revolution a body is cut from",
                    2001 => "sweep a body is cut from",
                    _ => "body a boolean starts from",
                };
                self.count(words);
                self.refuse("a body this build cannot start from", node);
                Ok(None)
            }
        }
    }

    /// One step's cutter: its shape, and where it stands in the frame of the body it cuts.
    fn step(
        &mut self,
        node: &'a Node,
        carried: Placement,
        base: Placement,
        op: BooleanOp,
        body: Option<&Material>,
    ) -> Result<Option<Step>, ImportError> {
        let own = self.placement(node)?;
        let world = Placement::compose(carried, own).map_err(|error| {
            malformed(
                self.block,
                node.at(),
                format!("a placement cannot be composed with the one it stands in: {error}"),
            )
        })?;
        let kind = node.int("Type").unwrap_or_default();
        let (shape, world) = match kind {
            K_EXTRUDE => {
                let Some((profile, negative)) = self.swept(node)? else { return Ok(None) };
                let world = if negative { other_side(world, profile.height) } else { world };
                (StepShape::Swept(profile), world)
            }
            K_REVOLVE => {
                let Some(mesh) = self.revolved(node)? else { return Ok(None) };
                (StepShape::Mesh(mesh), world)
            }
            other => {
                self.count(&format!("{other} cutter this build cannot freeze"));
                self.refuse("a boolean whose cutter this build cannot make", node);
                return Ok(None);
            }
        };
        if material_of(node).as_ref() != body {
            // A fitting of two materials states one of them on a cutter: the step stores no material
            // of its own, so the report says which body wears the one it does not keep (ADR 0197).
            self.count("cutter of another material");
        }
        let placement = base
            .inverse()
            .and_then(|inverse| Placement::compose(inverse, world))
            .map_err(|error| malformed(self.block, node.at(), format!("a cutter has no frame here: {error}")))?;
        let name =
            node.text("Name").map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned).unwrap_or_default();
        Ok(Some(Step { op, name, placement, shape }))
    }

    /// The profile a `2004` sweeps and the side of the plane its thickness names.
    fn swept(&mut self, node: &'a Node) -> Result<Option<(Swept, bool)>, ImportError> {
        let Some(blob) = node.blob("Contour") else {
            self.count("extrusion with no profile");
            self.refuse("an extrusion of no profile", node);
            return Ok(None);
        };
        let thickness = node.number("Thickness").filter(|thickness| thickness.is_finite() && *thickness != 0.0);
        let Some(height) = thickness.and_then(|thickness| length(thickness.abs())) else {
            self.count("extrusion with no height");
            self.refuse("an extrusion of no height", node);
            return Ok(None);
        };
        let records = contour::records(blob, self.block)?;
        let (rings, open) = contour::rings(&records);
        if open > 0 {
            self.count("profile that does not close");
            self.refuse("a profile that does not close", node);
            return Ok(None);
        }
        let Some((outline, holes)) = self.rings_of(&records, &rings) else {
            self.count("extrusion with no outline");
            self.refuse("an extrusion of no outline", node);
            return Ok(None);
        };
        if rings.len() != holes.len().saturating_add(1) {
            // A profile of several pieces is one body of several solids — a hanger's bracket states
            // three rings that share no area — and this document's body is one ring with holes. Taking
            // the largest ring would store a solid the file never stated, so the body is named (I5).
            self.count("profile of several pieces");
            self.refuse("an extrusion of several pieces", node);
            return Ok(None);
        }
        let Ok(path) = contour::ring_contour(&records, &outline.ring, [0.0, 0.0], self.block) else {
            self.count("profile this build cannot frame");
            self.refuse("a profile this build cannot frame", node);
            return Ok(None);
        };
        let mut carried = Vec::with_capacity(holes.len());
        for hole in &holes {
            match contour::ring_contour(&records, hole, [0.0, 0.0], self.block) {
                Ok(ring) => carried.push(ring),
                // A hole is missing material: a profile that loses one is a solid the shop does not
                // get, so the whole body is named rather than stored with its hole filled in.
                Err(_) => {
                    self.count("profile hole this build cannot frame");
                    self.refuse("a body whose hole this build cannot frame", node);
                    return Ok(None);
                }
            }
        }
        Ok(Some((Swept { path, holes: carried, height }, thickness.is_some_and(|thickness| thickness < 0.0))))
    }

    /// The surface a `2002` turns, baked: the document has no revolution feature (I5).
    fn revolved(&mut self, node: &'a Node) -> Result<Option<Mesh>, ImportError> {
        let Some(blob) = node.blob("Contour") else {
            self.count("revolution with no profile");
            self.refuse("a revolution of no profile", node);
            return Ok(None);
        };
        let records = contour::records(blob, self.block)?;
        let (rings, open) = contour::rings(&records);
        let Some(ring) = rings.first().filter(|_| open == 0 && rings.len() == 1) else {
            self.count("revolution whose profile is not one ring");
            self.refuse("a revolution this build cannot turn", node);
            return Ok(None);
        };
        let Ok(profile) = contour::ring_contour(&records, ring, [0.0, 0.0], self.block) else {
            self.count("profile this build cannot frame");
            self.refuse("a revolution whose profile this build cannot frame", node);
            return Ok(None);
        };
        match revolve::surface(&profile, self.block) {
            Ok(mesh) => {
                // The document has no revolution feature, so the leaf arrives as the surface the
                // file's profile turns: the report says so, because a maker who wants to edit the
                // profile is the one who asks for the feature (I5).
                self.count("revolution baked to a mesh");
                Ok(Some(mesh))
            }
            Err(_) => {
                self.count("revolution this build cannot turn");
                self.refuse("a revolution this build cannot turn", node);
                Ok(None)
            }
        }
    }

    /// The holes of the components no instance places, counted rather than landed in the air.
    ///
    /// A component's holes are stated in its own frame, and nothing puts that frame in the world: in
    /// a hardware document the body is the constructive tree, which I5 imports, and a scene may hold
    /// spare parts. A line imported from it would stand at the document's own origin with nothing to
    /// drill (measured: 472 of 1 832 holes).
    fn unplaced_components(&mut self) {
        let mut ids: Vec<i32> = self.components.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            if self.placed.contains(&id) {
                continue;
            }
            let Some(component) = self.components.get(&id).copied() else { continue };
            let Some(group) = component.child("Holes") else { continue };
            for _ in group.children("Hole") {
                self.count("drill of a component the model does not place");
            }
        }
    }

    /// A node whose `TriData` becomes one body per part, placed where the node stands.
    fn body(
        &mut self,
        node: &'a Node,
        parent: Option<usize>,
        placement: Placement,
        name: Option<String>,
        blob: Option<&'a [u8]>,
    ) -> Result<(), ImportError> {
        let Some(blob) = blob else {
            self.count("body with no mesh");
            return Ok(());
        };
        let parts = mesh::parts(blob, self.block)?;
        if parts.is_empty() {
            self.count("body with no triangle");
            return Ok(());
        }
        let many = parts.len() > 1;
        for part in parts {
            if part.stated_matrix {
                // Measured: every part in the live tree states the identity, and I1 ruled baking a
                // matrix out. A part that states another is drawn where its own numbers are.
                self.count("part that states a matrix");
            }
            let material = Material::of(&part.material);
            let material = (!material.name().is_empty()).then_some(material);
            let part_name = match (many, &material) {
                (true, Some(material)) => match &name {
                    Some(name) => Some(format!("{name} — {}", material.name())),
                    None => Some(material.name().to_owned()),
                },
                _ => name.clone(),
            };
            self.push(Planned {
                offset: node.at(),
                parent,
                name: part_name,
                source_name: None,
                class: None,
                placement,
                kind: PlannedKind::Body { mesh: part.mesh, mirrored: false, material },
            });
        }
        Ok(())
    }
}

/// The texture direction a `4002` panel states, when it states one (U185).
///
/// The corpus states `TexDir` as `1` or `2` and `TexAngle` in radians (`1.570796` is a quarter
/// turn); `TexDir` `1` without an angle is the common default and reads as along the panel's
/// length, `TexDir` `2` as along its width, and a non-zero `TexAngle` as an angle anticlockwise
/// from the length, normalised to `0°..360°`. The two directions are measured values; which axis
/// the shop calls first is read from that common default and falls back to the length.
fn texture_direction(node: &Node) -> Option<model::DecorDirection> {
    let angle = node.number("TexAngle").filter(|value| value.is_finite() && *value != 0.0);
    if let Some(angle) = angle {
        let degrees = Degrees::from_radians(angle)?;
        let normalized = degrees.millidegrees().rem_euclid(360_000);
        return match normalized {
            0 => Some(model::DecorDirection::AlongLength),
            90_000 => Some(model::DecorDirection::AlongWidth),
            millidegrees => model::DecorDirection::angle(Degrees::from_millidegrees(millidegrees)).ok(),
        };
    }
    match node.int("TexDir") {
        Some(1) => Some(model::DecorDirection::AlongLength),
        Some(2) => Some(model::DecorDirection::AlongWidth),
        _ => None,
    }
}

/// A panel the file states, with the placement its anchored outline needs.
struct PlannedPanel {
    placement: Placement,
    kind: PlannedKind,
}

/// One ring of a panel: the records it chains, their box, its area and the shift that puts its own
/// minimum corner at the origin.
#[derive(Clone)]
struct RingShape {
    ring: Vec<usize>,
    bounds: [f64; 4],
    area: f64,
    shift: [f64; 2],
}

/// One drilling as the file states it: an origin, an axis, a tool radius and a depth.
///
/// Both records that state a drilling write the same fields, so one reading serves them: a
/// component's `Hole` carries them directly, and a `3000` writes its origin in `X`/`Y`/`Z` and its
/// axis beside them. Measured: a `3000`'s own point is `(0, 0, 0)` and its axis `(0, 0, 1)` in all 25
/// of the corpus, with the placement in its own `Trans`, so the frame the walk composes is the one
/// that carries it.
#[derive(Clone, Copy, Debug)]
struct Drilling {
    point: [f64; 3],
    axis: [f64; 3],
    radius: f64,
    depth: f64,
    mode: Option<i64>,
}

impl Drilling {
    /// The numbers a node states, in its own frame.
    fn of(node: &Node) -> Self {
        let value = |name: &str| node.number(name).unwrap_or_default();
        Self {
            point: [value("X"), value("Y"), value("Z")],
            axis: [value("DirX"), value("DirY"), value("DirZ")],
            radius: value("Radius").abs(),
            depth: value("Depth").abs(),
            mode: node.int("DrillMode").map(i64::from),
        }
    }
}

/// The numbers that make two drilling records one line.
///
/// Rounded to the document's own resolutions — a micrometre of point, diameter and depth, a tenth of
/// a thousandth of an axis — because the program writes one hole twice, and not by one expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct LineKey {
    parent: Option<usize>,
    point: [i64; 3],
    axis: [i64; 3],
    diameter: i64,
    depth: i64,
}

impl LineKey {
    /// The key of one line, from the frame it was placed at and the numbers it states.
    fn of(parent: Option<usize>, placement: Placement, axis: DVec3, diameter: Length, depth: Length) -> Self {
        let at = placement.translation();
        let micrometres = |value: f64| (value * 1000.0).round() as i64;
        let direction = |value: f64| (value * AXIS_RESOLUTION).round() as i64;
        Self {
            parent,
            point: [micrometres(at.x), micrometres(at.y), micrometres(at.z)],
            axis: [direction(axis.x), direction(axis.y), direction(axis.z)],
            diameter: diameter.micrometres(),
            depth: depth.micrometres(),
        }
    }
}

/// The body's first feature and its steps, as the tree reader carries them up.
struct Tree {
    placement: Placement,
    profile: Swept,
    steps: Vec<Step>,
    material: Option<Material>,
}

/// The material a node states, in the words and the code the file writes, when it states one.
fn material_of(node: &Node) -> Option<Material> {
    node.text("Mat").map(Material::of).filter(|material| !material.name().is_empty())
}

/// The operation a `1004` states: `CSGType` absent is a difference, `1` a union, `2` an intersection.
///
/// Measured on the corpus: 20 steps state no `CSGType` and 5 state `1`, and every name agrees with
/// the reading («Вычитание телN», «Объединение телN»); `2` is named by the domain file and is in no
/// file of the collection.
fn operation(node: &Node) -> Option<BooleanOp> {
    match node.int("CSGType") {
        None => Some(BooleanOp::Difference),
        Some(1) => Some(BooleanOp::Union),
        Some(2) => Some(BooleanOp::Intersection),
        Some(_) => None,
    }
}

/// The placement a shape of negative thickness takes: the same profile on the other side of it.
///
/// The document sweeps a profile along `+Z` from its own plane, and the file states a solid between
/// `Thickness` and `0`, so a negative thickness puts the two faces the other way round. Moving the
/// shape by its own height along its own `-Z` puts every world point exactly where the file drew it
/// without reflecting the profile, which a mirror would (I5).
fn other_side(placement: Placement, height: Length) -> Placement {
    let shift = placement.rotation() * DVec3::new(0.0, 0.0, -height.millimetres_f64());
    Placement::new(placement.translation() + shift, placement.rotation()).unwrap_or(placement)
}

/// One placement carried from the file's frame into the document's.
fn turn(placement: Placement) -> Placement {
    Placement::new(FRAME * placement.translation(), (FRAME * placement.rotation()).normalize()).unwrap_or(placement)
}

/// The placement a panel stands at once its outline owns the panel's zero corner.
///
/// A placement is rigid, so the corner the outline no longer sits at is put into the translation: the
/// panel's own frame moves onto the corner and every world point stays where the file had it (ADR
/// 0083's panel anchor).
fn anchored(placement: Placement, corner: [f64; 2]) -> Placement {
    let shift = placement.rotation() * DVec3::new(corner[0], corner[1], 0.0);
    let translation = placement.translation() + shift;
    Placement::new(translation, placement.rotation()).unwrap_or(placement)
}

/// One millimetre value as a document length, or `None` when it is not one.
fn length(millimetres: f64) -> Option<Length> {
    Length::from_millimetres_f64(millimetres)
}

/// One millimetre value as a document length, refused when it is not one.
fn micrometres(millimetres: f64, block: usize) -> Result<Length, ImportError> {
    length(millimetres).ok_or_else(|| malformed(block, 0, format!("a placement stands at {millimetres} mm")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::basis::Kind;
    use crate::basis::fixtures;
    use crate::basis::fixtures::{
        ContourRecord, MeshPart, blob, byte, contour, object, raw, real, text, tridata, zlib,
    };
    use crate::plan::{PlannedEdge, PlannedKind, StepShape};
    use model::{ContourSegment, RectEdge};

    /// The names the fixtures write, and the id each one has in the document's dictionary.
    const NAMES: &[&str] = &[
        "",
        "Document",
        "VersionMajor",
        "VersionMinor",
        "FurnList",
        "Model",
        "ModelParams",
        "Camera",
        "Obj",
        "Objs",
        "Type",
        "Name",
        "Trans",
        "X",
        "Y",
        "Z",
        "Rx",
        "Ry",
        "Rz",
        "Rw",
        "Contour",
        "Thick",
        "Mat",
        "Butts",
        "Butt",
        "Elem",
        "Width",
        "FastID",
        "TriData",
        "Bent",
        "BentContour",
        "BentDirection",
        "InterlayerThickness",
        "Header",
        "Version",
        "Thumbnail",
        "FileType",
        "Article",
        "Holes",
        "Hole",
        "DirX",
        "DirY",
        "DirZ",
        "Radius",
        "Depth",
        "DrillMode",
        "CSGType",
        "Thickness",
        "Cuts",
        "Cut",
        "Trajectory",
        "Params",
        "typ",
        "TexDir",
        "TexAngle",
    ];

    /// The id of a name in the fixtures' dictionary.
    fn at(name: &str) -> u32 {
        let index = NAMES.iter().position(|candidate| *candidate == name).expect("a written name");
        u32::try_from(index).expect("a short dictionary")
    }

    /// One `Obj` of `kind`, with its name, its placement and the fields `extra` adds.
    fn node(kind: i32, name: &str, placed: Option<[f64; 7]>, extra: &[Vec<u8>]) -> Vec<u8> {
        let mut fields = vec![fixtures::int(at("Type"), kind), text(at("Name"), name)];
        if let Some([x, y, z, rx, ry, rz, rw]) = placed {
            fields.push(object(
                at("Trans"),
                &[
                    real(at("X"), x),
                    real(at("Y"), y),
                    real(at("Z"), z),
                    real(at("Rx"), rx),
                    real(at("Ry"), ry),
                    real(at("Rz"), rz),
                    real(at("Rw"), rw),
                ],
            ));
        }
        fields.extend_from_slice(extra);
        object(at("Obj"), &fields)
    }

    /// A container of `children`, as a `1005` block writes one.
    fn container(name: &str, placed: Option<[f64; 7]>, children: &[Vec<u8>]) -> Vec<u8> {
        let mut objs = Vec::with_capacity(children.len());
        objs.extend_from_slice(children);
        node(1005, name, placed, &[object(at("Objs"), &objs)])
    }

    /// A `4002` panel of `thickness`, its ring, its material and whatever `extra` adds.
    fn panel(name: &str, thickness: f64, material: &str, ring: &[ContourRecord], extra: &[Vec<u8>]) -> Vec<u8> {
        let mut fields =
            vec![blob(at("Contour"), &contour(ring, false)), real(at("Thick"), thickness), text(at("Mat"), material)];
        fields.extend_from_slice(extra);
        node(4002, name, None, &fields)
    }

    /// A `4002` panel carrying `cuts`, one `Cut` each, as its `Cuts` records.
    fn cuts(records: &[Vec<u8>]) -> Vec<u8> {
        object(at("Cuts"), records)
    }

    /// One `Cut`: its name, the profile a run carries, and optionally the program's own `typ`.
    fn cut(name: &str, section: &[ContourRecord], run: &[ContourRecord], typ: Option<i32>) -> Vec<u8> {
        let mut fields = vec![
            text(at("Name"), name),
            blob(at("Contour"), &contour(section, false)),
            blob(at("Trajectory"), &contour(run, false)),
        ];
        if let Some(typ) = typ {
            fields.push(object(at("Params"), &[fixtures::int(at("typ"), typ)]));
        }
        object(at("Cut"), &fields)
    }

    /// One straight run from `from` to `to`, which is what a cut is carried along.
    fn run(from: [f64; 2], to: [f64; 2]) -> Vec<ContourRecord> {
        vec![ContourRecord::Line(from, to)]
    }

    /// A `3001` instance of the component `component`, placed at `placed`.
    fn instance(name: &str, component: i32, placed: [f64; 7]) -> Vec<u8> {
        node(3001, name, Some(placed), &[fixtures::int(at("FastID"), component)])
    }

    /// A `FurnList` component of `fast_id`, carrying `blob` as its mesh.
    fn component(fast_id: i32, name: &str, mesh: Vec<u8>) -> Vec<u8> {
        object(at("Obj"), &[fixtures::int(at("FastID"), fast_id), text(at("Name"), name), blob(at("TriData"), &mesh)])
    }

    /// One `Hole` of a component: its point, its axis, its tool radius, its depth and `extra`.
    fn hole(point: [f64; 3], axis: [f64; 3], radius: f64, depth: f64, extra: &[Vec<u8>]) -> Vec<u8> {
        let mut fields = vec![
            real(at("X"), point[0]),
            real(at("Y"), point[1]),
            real(at("Z"), point[2]),
            real(at("DirX"), axis[0]),
            real(at("DirY"), axis[1]),
            real(at("DirZ"), axis[2]),
            real(at("Radius"), radius),
            real(at("Depth"), depth),
        ];
        fields.extend_from_slice(extra);
        object(at("Hole"), &fields)
    }

    /// A `FurnList` component of `fast_id` with `holes` and no mesh of its own.
    fn fitting(fast_id: i32, name: &str, holes: &[Vec<u8>]) -> Vec<u8> {
        object(at("Obj"), &[fixtures::int(at("FastID"), fast_id), text(at("Name"), name), object(at("Holes"), holes)])
    }

    /// A `3000` drill body at `placed`, its own point at zero and its axis `+Z`.
    fn drill_body(name: &str, placed: [f64; 7], radius: f64, depth: f64) -> Vec<u8> {
        node(
            3000,
            name,
            Some(placed),
            &[
                real(at("DirX"), 0.0),
                real(at("DirY"), 0.0),
                real(at("DirZ"), 1.0),
                real(at("Radius"), radius),
                real(at("Depth"), depth),
            ],
        )
    }

    /// A `2004` extrusion of `ring` by `thickness`, its material and whatever it states of its own.
    fn extrusion(
        name: &str,
        thickness: f64,
        material: &str,
        ring: &[ContourRecord],
        placed: Option<[f64; 7]>,
    ) -> Vec<u8> {
        node(
            2004,
            name,
            placed,
            &[blob(at("Contour"), &contour(ring, false)), real(at("Thickness"), thickness), text(at("Mat"), material)],
        )
    }

    /// A `2002` revolution of `ring`, its material and its placement.
    fn revolution(name: &str, material: &str, ring: &[ContourRecord], placed: Option<[f64; 7]>) -> Vec<u8> {
        node(2002, name, placed, &[blob(at("Contour"), &contour(ring, false)), text(at("Mat"), material)])
    }

    /// A `1004` boolean of `csg` — `None` is the absent field, which is a difference — over `operands`.
    fn boolean(name: &str, csg: Option<i32>, operands: &[Vec<u8>]) -> Vec<u8> {
        let mut fields = Vec::new();
        if let Some(csg) = csg {
            fields.push(fixtures::int(at("CSGType"), csg));
        }
        fields.push(object(at("Objs"), operands));
        node(1004, name, None, &fields)
    }

    /// The constructive bodies a plan holds.
    fn bodies(plan: &Plan) -> Vec<&Planned> {
        plan.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Constructive { .. })).collect()
    }

    /// The drilling lines a plan holds.
    fn lines(plan: &Plan) -> Vec<&Planned> {
        plan.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Drilling { .. })).collect()
    }

    /// The kinds a plan counted, as name and count.
    fn kinds(plan: &Plan) -> Vec<(&str, usize)> {
        plan.kinds().iter().map(|(name, count)| (name.as_str(), *count)).collect()
    }

    /// One whole millimetre as a document length.
    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).expect("a whole number of millimetres")
    }

    /// Whether a point or a direction is within a micrometre of the one a test expects.
    fn near(left: DVec3, right: (f64, f64, f64)) -> bool {
        (left.x - right.0).abs() < 1.0e-3 && (left.y - right.1).abs() < 1.0e-3 && (left.z - right.2).abs() < 1.0e-3
    }

    /// A document of `file_type` whose model holds `roots` and whose component list holds
    /// `components`.
    fn document(file_type: i32, roots: &[Vec<u8>], components: &[Vec<u8>]) -> Document {
        // The header block has a dictionary of its own, so its field ids are its own as well.
        let names = ["", "Header", "Version", "Thumbnail", "Article", "Name", "Code", "FurnType", "FileType"];
        let article = object(4, &[text(5, "Шкаф"), fixtures::int(8, file_type)]);
        let header = raw(&fixtures::body(&names, &[object(1, &[fixtures::int(2, 11), article])]));
        let mut model = roots.to_vec();
        let body = fixtures::body(
            NAMES,
            &[object(
                at("Document"),
                &[
                    fixtures::int(at("VersionMajor"), 25),
                    fixtures::int(at("VersionMinor"), 11),
                    object(at("FurnList"), components),
                    object(at("Model"), &std::mem::take(&mut model)),
                    object(at("ModelParams"), &[]),
                    object(at("Camera"), &[]),
                ],
            )],
        );
        let bytes = fixtures::file(&[header, zlib(&body)]);
        crate::basis::read(&bytes).expect("a frameable document")
    }

    /// Whether a point is `want`, a quaternion turn away from rounding out of the last bit.
    fn turned(point: DVec3, want: (f64, f64, f64)) -> bool {
        let tolerance = 1.0e-9;
        (point.x - want.0).abs() < tolerance
            && (point.y - want.1).abs() < tolerance
            && (point.z - want.2).abs() < tolerance
    }

    /// A ring of four lines, the rectangle `(x0, y0)` to `(x1, y1)`.
    fn rectangle(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<ContourRecord> {
        vec![
            ContourRecord::Line([x0, y0], [x1, y0]),
            ContourRecord::Line([x1, y0], [x1, y1]),
            ContourRecord::Line([x1, y1], [x0, y1]),
            ContourRecord::Line([x0, y1], [x0, y0]),
        ]
    }

    #[test]
    fn a_panels_tex_dir_and_tex_angle_become_its_texture_direction() {
        // U185: the panel states its texture direction in `TexDir` (1 or 2) and `TexAngle` radians;
        // the plan carries the direction so the shell writes it on the board the file describes.
        let ring = rectangle(0.0, 0.0, 100.0, 50.0);
        let roots = vec![container(
            "Блок",
            Some([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]),
            &[
                panel("Длина", 18.0, "ДСП", &ring, &[fixtures::int(at("TexDir"), 1)]),
                panel("Ширина", 18.0, "ДСП", &ring, &[fixtures::int(at("TexDir"), 2)]),
                panel(
                    "Угол",
                    18.0,
                    "ДСП",
                    &ring,
                    &[fixtures::int(at("TexDir"), 1), fixtures::real(at("TexAngle"), 0.5)],
                ),
                panel(
                    "Пол-оборота",
                    18.0,
                    "ДСП",
                    &ring,
                    &[fixtures::int(at("TexDir"), 1), fixtures::real(at("TexAngle"), std::f64::consts::FRAC_PI_2)],
                ),
                panel("Нет", 18.0, "ДСП", &ring, &[]),
            ],
        )];
        let document = document(1, &roots, &[]);
        let plan = document.plan().expect("a scene plans");
        let directions: Vec<Option<model::DecorDirection>> = plan
            .nodes()
            .iter()
            .filter_map(|node| match &node.kind {
                PlannedKind::Panel { decor_direction, .. } => Some(*decor_direction),
                _ => None,
            })
            .collect();
        assert_eq!(
            directions,
            vec![
                Some(model::DecorDirection::AlongLength),
                Some(model::DecorDirection::AlongWidth),
                Some(model::DecorDirection::Angle(Degrees::from_radians(0.5).expect("a finite angle"))),
                Some(model::DecorDirection::AlongWidth),
                None,
            ]
        );
    }

    #[test]
    fn a_scene_lands_as_a_container_of_a_panel_with_its_hole_its_band_and_the_parts_of_its_fittings() {
        // A block holding one panel — a rectangle with a round hole and a band on its first segment —
        // and one instance of a two-part component, which is the whole of a scene's content.
        let ring = {
            let mut ring = rectangle(18.0, -6.0, 546.0, 540.0);
            ring.push(ContourRecord::Circle([200.0, 200.0], 20.0));
            ring
        };
        let butts = object(
            at("Butts"),
            &[object(
                at("Butt"),
                &[
                    fixtures::int(at("Elem"), 0),
                    text(at("Mat"), "ПВХ 08/23\r1"),
                    real(at("Width"), 0.0),
                    real(at("Thick"), 0.8),
                ],
            )],
        );
        let board = panel("Горизонтальная1", 18.0, "ДСП 18\rДСП 18", &ring, &[butts]);
        let mesh = tridata(&[
            MeshPart("сталь\rS-6012", [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]]),
            MeshPart("пластик", [[0.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, 10.0]]),
        ]);
        let roots = vec![container(
            "Блок4",
            Some([10.0, 20.0, 30.0, 0.0, 0.0, 0.0, 1.0]),
            &[board, instance("Hettich Rastex 15", 42, [11.0, 21.0, 31.0, 0.0, 0.0, 0.0, 1.0])],
        )];
        let document = document(1, &roots, &[component(42, "Hettich Rastex 15", mesh)]);
        let plan = document.plan().expect("a scene plans");
        let nodes = plan.nodes();
        assert_eq!(nodes.len(), 4, "the block, its panel and the two parts of the fitting");

        let block = nodes.first().expect("the block");
        assert_eq!(block.name.as_deref(), Some("Блок4"));
        assert!(matches!(block.kind, PlannedKind::Component));
        assert!(block.parent.is_none(), "the file's root is the document's root");
        // The block stands at `(10, 20, 30)` in the file's own frame, which is Y-up: the frame turn
        // puts the maker's left at `-X`, up at `Z` and the front at `Y`.
        let at = block.placement.translation();
        assert!(turned(at, (-10.0, 30.0, 20.0)), "the block stands at ({}, {}, {})", at.x, at.y, at.z);

        let PlannedKind::Panel { outline, outline_bands, size, thickness, holes, material, .. } = &nodes[1].kind else {
            panic!("the board is a panel, not a {:?}", nodes[1].kind);
        };
        assert_eq!(nodes[1].parent, Some(0), "the panel lives in the block");
        assert_eq!(*thickness, Length::from_millimetres(18).expect("18 mm"));
        assert_eq!(size.length(), Length::from_millimetres(528).expect("528 mm"));
        assert_eq!(size.width(), Length::from_millimetres(546).expect("546 mm"));
        assert_eq!(material.as_ref().map(|m| m.name()), Some("ДСП 18"));
        assert_eq!(material.as_ref().and_then(|m| m.code()), Some("ДСП 18"));
        assert_eq!(holes.len(), 1, "the circle is a hole through the board");
        assert_eq!(outline_bands.len(), 1, "the band is on the end its `Elem` names");
        assert_eq!(outline_bands[0].edge, PlannedEdge::End(RectEdge::Bottom.id()));
        assert_eq!(outline_bands[0].material.name(), "ПВХ 08/23");
        assert_eq!(outline_bands[0].thickness, Length::from_millimetres_f64(0.8).expect("a band"));
        // A plain rectangle of a board is born as the nominal rectangle, not as a ring: it gets the
        // four ends, the corner treatments and the trims a standard panel has, and its size is the
        // box the file drew (the owner's ruling of 2026-12-13).
        let Some(PanelOutline::Rect { corner_features, edge_bows }) = outline else {
            panic!("a plain rectangle is the nominal rectangle, not a ring");
        };
        assert!(corner_features.is_empty() && edge_bows.is_empty(), "and it has no treatments");
        // The outline owns the panel's zero corner and the placement moved onto it, so the board's
        // world corner is where the file drew it: the block's `(10, 20, 30)` plus the panel's own
        // `(18, -6, 0)`, which is the corner the file drew its contour at.
        let placed = nodes[1].placement.translation();
        assert!(
            turned(placed, (18.0, -6.0, 0.0)),
            "the corner, in the parent's own axes: ({}, {}, {})",
            placed.x,
            placed.y,
            placed.z
        );
        let world = Placement::compose(block.placement, nodes[1].placement).expect("a rigid pair");
        let world = world.translation();
        assert!(
            turned(world, (-28.0, 30.0, 14.0)),
            "the board stands where the file drew it: ({}, {}, {})",
            world.x,
            world.y,
            world.z
        );

        // The fixture's triangle ends in a `u32` of edge flags and not in a float, so a reader that
        // took the last four bytes for a number would move the next part's corners by one word.
        let PlannedKind::Body { mesh, .. } = &nodes[2].kind else { panic!("a part is a body") };
        assert_eq!(mesh.positions().len(), 3, "one triangle");
        assert_eq!(mesh.positions()[1], [mm(10), mm(0), mm(0)], "the corners are where the part wrote them");

        for (index, part) in [("сталь", "S-6012"), ("пластик", "")].iter().enumerate() {
            let node = nodes.get(2 + index).expect("a part of the fitting");
            let PlannedKind::Body { material, .. } = &node.kind else { panic!("a part is a body") };
            let material = material.as_ref().expect("a part carries its material");
            assert_eq!(material.name(), part.0);
            assert_eq!(material.code().unwrap_or_default(), part.1);
            assert!(node.name.as_deref().is_some_and(|name| name.starts_with("Hettich Rastex 15")));
            assert_eq!(node.parent, Some(0), "the parts stand where the instance does");
        }
        assert_eq!(plan.not_carried(), 0);
    }

    #[test]
    fn a_scene_comes_into_the_documents_frame_once_at_its_root() {
        // The owner, 2026-12-14: the program is Y-up with its depth along Z. The document is Z-up
        // with its front at +Y, so a root's placement takes one half turn while its children keep
        // their own numbers — a part of a cabinet is stated in its parent's axes, which the parent
        // already carries.
        let board = panel("Полка", 16.0, "ЛДСП", &rectangle(0.0, 0.0, 100.0, 50.0), &[]);
        // The block stands a metre up along the file's Y, which is up.
        let block = container("Блок", Some([0.0, 1000.0, 0.0, 0.0, 0.0, 0.0, 1.0]), &[board]);
        let document = document(1, &[block], &[]);
        let plan = document.plan().expect("the document plans");
        let first = plan.nodes().first().expect("the block");
        let at = first.placement.translation();
        assert!(
            turned(at, (0.0, 0.0, 1000.0)),
            "the file's up becomes the document's up: ({}, {}, {})",
            at.x,
            at.y,
            at.z
        );
        assert!(
            turned(first.placement.rotation() * DVec3::Y, (0.0, 0.0, 1.0)),
            "the file's Y axis became the document's Z axis"
        );
        assert!(
            turned(first.placement.rotation() * DVec3::X, (-1.0, 0.0, 0.0)),
            "and the file's X axis points the other way, so the maker's left stays their left"
        );
    }

    #[test]
    fn a_hardware_document_that_holds_several_models_arrives_as_one_group() {
        // Measured on the owner's sets: 4 890 of 6 810 documents hold more than one model root — a
        // hinge beside the two spare cups it ships with — so importing them flat would leave a row
        // of orphan siblings at the document's root. The owner's ruling of 2026-12-14 is one group.
        let arm = extrusion("Плечо", 18.0, "Сталь", &rectangle(0.0, 0.0, 100.0, 50.0), None);
        let cup = extrusion("Чашка", 18.0, "Сталь", &rectangle(0.0, 0.0, 20.0, 20.0), None);
        let plan = document(2, &[arm, cup], &[]).plan().expect("the document plans");
        let nodes = plan.nodes();
        assert_eq!(nodes.len(), 3, "one group and the two models it holds");
        let group = nodes.first().expect("the group");
        assert!(matches!(group.kind, PlannedKind::Component), "a group is a container");
        assert!(group.parent.is_none(), "the group is the document's own node");
        assert_eq!(group.name.as_deref(), Some("Шкаф"), "named after the document's own article");
        for model in nodes.iter().skip(1) {
            assert!(matches!(model.kind, PlannedKind::Constructive { .. }), "{:?}", model.kind);
            assert_eq!(model.parent, Some(0), "each model lives in the group");
        }
    }

    #[test]
    fn a_hardware_document_of_one_model_is_not_wrapped() {
        let only = extrusion("Плечо", 18.0, "Сталь", &rectangle(0.0, 0.0, 100.0, 50.0), None);
        let plan = document(2, &[only], &[]).plan().expect("the document plans");
        assert_eq!(plan.nodes().len(), 1);
        assert!(plan.nodes()[0].parent.is_none(), "a group around one thing is a click for nothing");
    }

    #[test]
    fn a_product_scene_keeps_its_parts_at_the_documents_root() {
        // The cabinet is one product and its roots are the parts it is made of: a level above them
        // would be the file's own structure and not the product's.
        let left = extrusion("Боковина", 18.0, "ДСП", &rectangle(0.0, 0.0, 100.0, 50.0), None);
        let right = extrusion("Боковина2", 18.0, "ДСП", &rectangle(200.0, 0.0, 300.0, 50.0), None);
        let plan = document(1, &[left, right], &[]).plan().expect("the document plans");
        assert_eq!(plan.nodes().len(), 2);
        for root in plan.nodes() {
            assert!(root.parent.is_none(), "a scene's roots are the document's roots");
        }
    }

    #[test]
    fn a_semi_finished_part_is_a_group_of_the_components_it_holds() {
        // Measured on the sets: 552 documents — every Kinvaro L-80 lifting mechanism — are one
        // `4005` root holding placed instances. A reader that skips the kind imports none of them:
        // the component is then "a component the model does not place" and the file is empty.
        let bracket = fitting(9, "Кронштейн Kinvaro", &[hole([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 2.5, 13.0, &[])]);
        let part = node(
            4005,
            "Подъёмник Kinvaro L-80",
            None,
            &[object(at("Objs"), &[instance("Кронштейн Kinvaro", 9, [500.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0])])],
        );
        let plan = document(3, &[part], &[bracket]).plan().expect("the document plans");
        let nodes = plan.nodes();
        assert_eq!(nodes.len(), 2, "the part's group and the line its component drills");
        assert!(matches!(nodes[0].kind, PlannedKind::Component));
        assert_eq!(nodes[0].name.as_deref(), Some("Подъёмник Kinvaro L-80"));
        assert!(nodes[0].parent.is_none(), "one model, so no group above it");
        assert!(matches!(nodes[1].kind, PlannedKind::Drilling { .. }));
        assert_eq!(nodes[1].parent, Some(0), "the line stands in the part");
        assert!(
            !kinds(&plan).iter().any(|(name, _)| *name == "drill of a component the model does not place"),
            "the instance places its component: {:?}",
            kinds(&plan)
        );
    }

    #[test]
    fn a_difference_becomes_one_body_with_its_profile_and_its_frozen_cutter() {
        // The shape of every `.f3d` fitting measured: a profile, and a difference whose tool is the
        // second profile at its own placement.
        let base = extrusion("Профиль", 18.0, "Хром матовый\r-16", &rectangle(0.0, 0.0, 100.0, 50.0), None);
        let cutter = extrusion(
            "Профиль2",
            18.0,
            "Хром матовый\r-16",
            &rectangle(10.0, 10.0, 30.0, 30.0),
            Some([5.0, 5.0, 0.0, 0.0, 0.0, 0.0, 1.0]),
        );
        let root = boolean("Вычитание тел1", None, &[base, cutter]);
        let plan = document(2, &[root], &[]).plan().expect("the document plans");
        let bodies = bodies(&plan);
        assert_eq!(bodies.len(), 1, "one tree is one body");
        let Some(PlannedKind::Constructive { profile, steps, material, .. }) = Some(&bodies[0].kind) else {
            panic!("the tree is a constructive body: {:?}", bodies[0].kind);
        };
        assert_eq!(profile.height, mm(18), "the height is the file's own thickness");
        assert_eq!(
            material.as_ref().and_then(|material| material.code()),
            Some("-16"),
            "the code the base sells it by"
        );
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].op, BooleanOp::Difference);
        let StepShape::Swept(swept) = &steps[0].shape else { panic!("the cutter is a profile the file sweeps") };
        assert_eq!(swept.height, mm(18));
        assert!(
            near(steps[0].placement.translation(), (5.0, 5.0, 0.0)),
            "the cutter stands where the file puts it: {:?}",
            steps[0].placement.translation()
        );
        assert!(plan.skipped().total() == 0, "nothing was left behind: {:?}", kinds(&plan));
    }

    #[test]
    fn a_negative_thickness_puts_the_body_on_the_other_side_of_its_own_plane() {
        // A profile stating −18 mm occupies the eighteen millimetres below its plane; the document
        // sweeps upward only, so the body's plane moves down by the same height and the solid stands
        // exactly where the file drew it (I5).
        let solid = extrusion(
            "Профиль",
            -18.0,
            "Сталь",
            &rectangle(0.0, 0.0, 100.0, 50.0),
            Some([0.0, 0.0, 7.0, 0.0, 0.0, 0.0, 1.0]),
        );
        let plan = document(2, &[solid], &[]).plan().expect("the document plans");
        let bodies = bodies(&plan);
        assert_eq!(bodies.len(), 1);
        let Some(PlannedKind::Constructive { profile, .. }) = Some(&bodies[0].kind) else { panic!("a body") };
        assert_eq!(profile.height, mm(18), "the height is the magnitude the file states");
        // The file's own `+Z` becomes the document's `+Y` at a root, so the plane that stood at
        // z = 7 mm and swept down to 7 − 18 stands at the document's y = −11 mm.
        let lifted = bodies[0].placement.translation();
        assert!((lifted.y - (7.0 - 18.0)).abs() < 1.0e-6, "the plane moved down by its own height: {lifted:?}");
        assert!(lifted.z.abs() < 1.0e-6, "and nothing moved across the front: {lifted:?}");
    }

    #[test]
    fn a_revolution_leaf_is_baked_to_a_mesh_and_reported_as_baked() {
        // All five revolutions in the corpus state a profile on one side of the local Y and no axis:
        // the surface is baked, because the document has no revolution feature (the filed default).
        let pin = revolution("Вращение", "Хром", &rectangle(-6.0, 0.0, -4.0, 20.0), None);
        let plan = document(2, &[pin], &[]).plan().expect("the document plans");
        assert_eq!(plan.nodes().len(), 1);
        let Some(PlannedKind::Body { mesh, material, .. }) = Some(&plan.nodes()[0].kind) else {
            panic!("a revolution is a baked body: {:?}", plan.nodes()[0].kind);
        };
        assert!(!mesh.faces().is_empty(), "the surface has triangles");
        assert_eq!(material.as_ref().map(|material| material.name()), Some("Хром"));
    }

    #[test]
    fn a_tree_that_starts_from_a_revolution_is_named_and_not_made() {
        // A body's history begins with an extrusion and a revolution is a surface this document holds
        // no feature for, so the tree is named instead of arriving as a solid nothing can rebuild.
        let turned = revolution("Вращение", "Хром", &rectangle(-6.0, 0.0, -4.0, 20.0), None);
        let cutter = extrusion("Профиль", 5.0, "Хром", &rectangle(0.0, 0.0, 10.0, 10.0), None);
        let root = boolean("Вычитание тел1", None, &[turned, cutter]);
        let plan = document(2, &[root], &[]).plan().expect("the document plans");
        assert!(plan.nodes().is_empty(), "nothing the document cannot rebuild is created");
        assert_eq!(kinds(&plan), [("revolution a body is cut from", 1)]);
        // The sentence names the node that is the reason, so a shop can find it in the file.
        assert_eq!(plan.refused(), ["a body this build cannot start from `Вращение`"]);
    }

    #[test]
    fn an_unknown_csg_type_and_a_step_of_one_operand_are_readable_refusals() {
        let left = extrusion("Профиль", 18.0, "Сталь", &rectangle(0.0, 0.0, 100.0, 50.0), None);
        let right = extrusion("Профиль2", 5.0, "Сталь", &rectangle(0.0, 0.0, 10.0, 10.0), None);
        let odd = boolean("Объединение тел1", Some(7), &[left.clone(), right.clone()]);
        let single = boolean("Вычитание тел1", None, &[left]);
        let plan = document(2, &[odd, single], &[]).plan().expect("the document plans");
        assert!(plan.nodes().is_empty());
        assert_eq!(kinds(&plan), [("boolean of an operation this build does not know", 1), ("boolean of 1 bodies", 1)]);
        assert_eq!(
            plan.refused(),
            [
                "a boolean of an unknown operation `Объединение тел1`",
                "a boolean that is not of two bodies `Вычитание тел1`"
            ]
        );
    }

    #[test]
    fn a_union_names_its_operation_and_freezes_a_baked_cutter() {
        // Measured: `CSGType` 1 is a union, and its right operand may be a revolution, which this
        // build bakes and stores as the step's own shape.
        let base = extrusion("Профиль", 11.0, "Хром", &rectangle(0.0, 0.0, 100.0, 50.0), None);
        let turned = revolution("Вращение", "Хром", &rectangle(-6.0, 0.0, -4.0, 20.0), None);
        let root = boolean("Объединение тел1", Some(1), &[base, turned]);
        let plan = document(2, &[root], &[]).plan().expect("the document plans");
        let bodies = bodies(&plan);
        assert_eq!(bodies.len(), 1);
        let Some(PlannedKind::Constructive { steps, .. }) = Some(&bodies[0].kind) else { panic!("a body") };
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].op, BooleanOp::Union);
        assert!(matches!(steps[0].shape, StepShape::Mesh(_)), "the revolution is baked into the step");
    }

    #[test]
    fn the_owners_hardware_documents_are_read_where_they_lie() {
        // I5's measurement, kept as a net: the owner's collection is gitignored under `local/basis/`,
        // so this reads it where it lies and says nothing on a machine without it. The numbers are
        // the ones the session measured on the 13 hardware documents and the 32 fragments.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../local/basis");
        let Ok(hardware) = std::fs::read_dir(root.join("f3d")) else { return };
        let mut solid_bodies = 0usize;
        let mut steps = 0usize;
        for entry in hardware.flatten() {
            let bytes = std::fs::read(entry.path()).expect("a hardware document");
            let plan = crate::basis::read(&bytes).expect("the document frames").plan().expect("it plans");
            for node in plan.nodes() {
                if let PlannedKind::Constructive { steps: body, .. } = &node.kind {
                    solid_bodies = solid_bodies.saturating_add(1);
                    steps = steps.saturating_add(body.len());
                }
            }
        }
        assert_eq!(solid_bodies, 25, "the fit\'s solid bodies, each one object");
        assert_eq!(steps, 10, "the boolean steps they carry");
        if let Ok(fragments) = std::fs::read_dir(root.join("fr3d")) {
            let mut bodies = 0usize;
            let mut counted = 0usize;
            for entry in fragments.flatten() {
                let bytes = std::fs::read(entry.path()).expect("a fragment");
                let plan = crate::basis::read(&bytes).expect("the fragment frames").plan().expect("it plans");
                for node in plan.nodes() {
                    if matches!(node.kind, PlannedKind::Constructive { .. }) {
                        bodies = bodies.saturating_add(1);
                    }
                }
                counted = counted.saturating_add(
                    plan.kinds()
                        .iter()
                        .filter(|(name, _)| name == "2001 sweep")
                        .map(|(_, count)| *count)
                        .sum::<usize>(),
                );
            }
            assert_eq!(bodies, 69, "the fragments\' bodies");
            assert_eq!(counted, 8, "and the sweeps, which this build counts and does not bake");
        }
        // The owner's ruling of 2026-12-14: a library document that holds several models is one
        // group, so an import never leaves orphan siblings at the document's root. A product scene
        // is one model and keeps its parts there (measured: 19 roots in `шкаф.b3d`).
        let mut grouped = 0usize;
        for folder in [root.join("f3d"), root.join("fr3d")] {
            let Ok(entries) = std::fs::read_dir(folder) else { continue };
            for entry in entries.flatten() {
                let bytes = std::fs::read(entry.path()).expect("a document");
                let plan = crate::basis::read(&bytes).expect("it frames").plan().expect("it plans");
                let roots = plan.nodes().iter().filter(|node| node.parent.is_none()).count();
                assert!(roots <= 1, "{} left {roots} siblings at the root", entry.path().display());
                if plan
                    .nodes()
                    .first()
                    .is_some_and(|node| node.parent.is_none() && matches!(node.kind, PlannedKind::Component))
                {
                    grouped = grouped.saturating_add(1);
                }
            }
        }
        assert!(grouped > 0, "a library document of several models arrives as one group");
    }

    #[test]
    fn a_bent_panel_reads_as_the_documents_bent_panel() {
        // One circular arc in `BentContour`: chord 1000, sagitta 133.974596 (radius 1000, 60° arc,
        // developed length 1047.197551 mm). The flat `Contour` is the developed rectangle and states
        // the width (400) and length (1047.198). The arc is minor and its profile maps to `Arc`.
        let arc = [ContourRecord::Arc([500.0, -866.025403784], [0.0, 0.0], [1000.0, 0.0], false)];
        let bent = panel(
            "Гнутая",
            16.0,
            "ДВП\r1",
            &rectangle(0.0, 0.0, 1047.198, 400.0),
            &[
                fixtures::flag(at("Bent"), true),
                blob(at("BentContour"), &contour(&arc, false)),
                byte(at("BentDirection"), 1),
            ],
        );
        let document = document(1, &[bent], &[]);
        let plan = document.plan().expect("the document plans");
        assert!(plan.refused().is_empty(), "the bend is one the document carries: {:?}", plan.refused());
        assert_eq!(plan.nodes().len(), 1, "one bent panel");
        let PlannedKind::Panel { bend, size, .. } = &plan.nodes()[0].kind else { panic!("a panel") };
        let Some(model::BentForm::Arc { chord, sagitta, width, axis, .. }) = bend else {
            panic!("a bent panel with an arc: {bend:?}");
        };
        assert_eq!(*chord, Length::from_millimetres(1000).expect("1000 mm"));
        assert!((sagitta.millimetres_f64() - 133.974596).abs() < 0.002, "the sagitta from the arc: {sagitta:?}");
        assert_eq!(*width, Length::from_millimetres(400).expect("400 mm"));
        assert_eq!(*axis, model::BendAxis::Y);
        assert!((size.length().millimetres_f64() - 1047.198).abs() < 0.002);
        assert_eq!(plan.nodes()[0].class, None, "the panel create with a bend sets its bent class");
    }

    #[test]
    fn a_bent_panel_this_build_cannot_express_is_still_refused_by_name() {
        // Two arcs in one profile are no single K3 bent form this document stores; the board is
        // neither flattened nor baked, and the sentence names it.
        let arcs = [
            ContourRecord::Arc([50.0, 0.0], [0.0, 0.0], [100.0, 0.0], true),
            ContourRecord::Arc([150.0, 0.0], [100.0, 0.0], [200.0, 0.0], true),
        ];
        let bent = panel(
            "Сложная гнутaя",
            16.0,
            "ДВП\r1",
            &rectangle(0.0, 0.0, 100.0, 50.0),
            &[fixtures::flag(at("Bent"), true), blob(at("BentContour"), &contour(&arcs, false))],
        );
        let nothing = panel("Без доски", 0.0, "ДСП", &rectangle(0.0, 0.0, 100.0, 50.0), &[]);
        let document = document(1, &[bent, nothing], &[]);
        let plan = document.plan().expect("the document plans");
        assert!(plan.nodes().is_empty(), "neither board becomes a panel");
        let kinds: Vec<(&str, usize)> = plan.kinds().iter().map(|(name, count)| (name.as_str(), *count)).collect();
        assert_eq!(kinds, [("bent panel", 1), ("panel with no board", 1)]);
        assert_eq!(
            plan.refused(),
            ["a bent panel with an unsupported bend `Сложная гнутaя`", "a panel of no board `Без доски`"],
            "each board is named by its own name"
        );
    }

    #[test]
    fn a_kind_this_build_does_not_make_an_object_of_is_counted_under_its_own_words() {
        let frame = node(1001, "Линия стыка", None, &[]);
        let line = node(8001, "Ось", None, &[]);
        let text = node(9000, "Размер", None, &[]);
        let document = document(1, &[frame.clone(), line, text, frame], &[]);
        let plan = document.plan().expect("the document plans");
        assert!(plan.nodes().is_empty());
        let kinds: Vec<(&str, usize)> = plan.kinds().iter().map(|(name, count)| (name.as_str(), *count)).collect();
        assert_eq!(kinds, [("1001 dimension frame", 2), ("8001 line", 1), ("9000 annotation", 1)]);
    }

    #[test]
    fn the_holes_of_a_component_land_as_lines_where_its_instance_stands() {
        // The owner's own cabinet states its confirmat's pair this way: two holes in a component that
        // has no mesh at all, at the component's own frame, and the instance puts them in the scene.
        let pair = [
            hole([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 3.5, 18.0, &[]),
            hole([18.0, 0.0, 0.0], [1.0, 0.0, 0.0], 2.5, 34.0, &[]),
        ];
        let fitting = fitting(7, "Евровинт 6х50", &pair);
        let block = container("Блок", None, &[instance("Евровинт 6х50", 7, [1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0])]);
        let plan = document(1, &[block], &[fitting]).plan().expect("the document plans");
        let lines = lines(&plan);
        assert_eq!(lines.len(), 2, "one line per hole the component states");
        assert!(near(lines[0].placement.translation(), (1.0, 2.0, 3.0)), "the instance places the line");
        assert!(near(lines[0].placement.transform_vector(DVec3::Z), (1.0, 0.0, 0.0)), "+Z is the file's axis");
        assert!(near(lines[1].placement.translation(), (19.0, 2.0, 3.0)), "the second point is its own");
        let PlannedKind::Drilling { spec, drill_mode, .. } = &lines[0].kind else { panic!("a line") };
        assert_eq!(drill_mode, &None, "the fixture states no `DrillMode`");
        let far = spec.far.expect("the hole is the main bore");
        assert_eq!(far.diameter(), mm(7), "a 3.5 mm radius is a 7 mm bore");
        assert_eq!(far.depth(), model::BoreDepth::Blind(mm(18)));
        assert_eq!(spec.near, None, "the file does not say which side of the point is behind it");
        assert_eq!(lines[0].name.as_deref(), Some("Евровинт 6х50"), "the line keeps the component's name");
    }

    #[test]
    fn a_drill_body_is_a_line_and_never_a_mesh_object() {
        let body = drill_body("Отверстие", [10.0, 20.0, 30.0, 0.0, 0.0, 0.0, 1.0], 7.5, 13.5);
        let plan = document(1, &[body], &[]).plan().expect("the document plans");
        assert_eq!(plan.nodes().len(), 1, "the cylinder is one node and it is not a body");
        let PlannedKind::Drilling { spec, drill_mode, .. } = &plan.nodes()[0].kind else { panic!("a line") };
        assert_eq!(drill_mode, &None);
        assert_eq!(spec.far.map(model::Bore::diameter), Some(mm(15)));
        // The body is a root, so the file's frame is turned once here and only here: the point
        // (10, 20, 30) becomes (-10, 30, 20) and the local `+Z` becomes `+Y` (ADR 0283).
        assert!(near(plan.nodes()[0].placement.translation(), (-10.0, 30.0, 20.0)));
        assert!(near(plan.nodes()[0].placement.transform_vector(DVec3::Z), (0.0, 1.0, 0.0)));
    }

    #[test]
    fn a_difference_over_a_drill_body_keeps_its_operand_and_drops_the_step() {
        let part = tridata(&[MeshPart("сталь", [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]])]);
        let body = node(10000, "Тело", None, &[blob(at("TriData"), &part)]);
        let drill = drill_body("Отверстие", [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0], 4.0, 18.0);
        let boolean =
            node(1004, "Вычитание", Some([5.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]), &[object(at("Objs"), &[body, drill])]);
        let plan = document(1, &[boolean], &[]).plan().expect("the document plans");
        assert_eq!(plan.nodes().len(), 2, "the body and the line, and no boolean node");
        assert!(matches!(plan.nodes()[0].kind, PlannedKind::Body { .. }));
        assert!(matches!(plan.nodes()[1].kind, PlannedKind::Drilling { .. }));
        assert!(kinds(&plan).is_empty(), "the step is read, so no kind is left over: {:?}", kinds(&plan));
        // The step's own frame reaches its operands without a node of its own.
        assert!(near(plan.nodes()[0].placement.translation(), (-5.0, 0.0, 0.0)));
        assert!(near(plan.nodes()[1].placement.translation(), (-5.0, 0.0, 0.0)));
    }

    #[test]
    fn a_pattern_is_counted_and_named_rather_than_drilled_in_a_guessed_plane() {
        // The file writes a pattern's circles as `(x, y, r)` on a plane through the hole's point and
        // normal to its axis, and names no basis for that plane: the two patterns of the corpus do not
        // agree on which axes they are written along (§4.9). The hole's own line still lands.
        let pattern = contour(
            &[
                ContourRecord::Circle([0.0, 12.0], 3.25),
                ContourRecord::Circle([9.0, 12.0], 3.25),
                ContourRecord::Line([0.0, 0.0], [0.0, 3.0]),
                ContourRecord::Line([0.0, 3.0], [10.0, 3.0]),
                ContourRecord::Line([10.0, 3.0], [0.0, 0.0]),
            ],
            false,
        );
        let one = hole([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 3.25, 2.5, &[blob(at("Contour"), &pattern)]);
        let fitting = fitting(7, "Направляющая", &[one]);
        let block = container("Блок", None, &[instance("Направляющая", 7, [0.0; 7])]);
        let plan = document(1, &[block], &[fitting]).plan().expect("the document plans");
        assert_eq!(lines(&plan).len(), 1, "the hole's own line lands");
        assert_eq!(kinds(&plan), [("body with no mesh", 1), ("drill point of a pattern", 2), ("slot of a pattern", 1)]);
    }

    #[test]
    fn two_records_of_one_hole_are_one_line() {
        let same = || hole([4.0, 5.0, 6.0], [0.0, 1.0, 0.0], 2.5, 13.0, &[]);
        let fitting = fitting(7, "Полкодержатель", &[same(), same()]);
        let block = container("Блок", None, &[instance("Полкодержатель", 7, [0.0; 7])]);
        let plan = document(1, &[block], &[fitting]).plan().expect("the document plans");
        assert_eq!(lines(&plan).len(), 1, "one hole is one line");
        assert_eq!(kinds(&plan), [("body with no mesh", 1), ("drilling the file states twice", 1)]);
    }

    #[test]
    fn a_hole_of_a_component_the_model_does_not_place_is_counted() {
        let fitting = fitting(7, "Полкодержатель", &[hole([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 2.5, 13.0, &[])]);
        let plan = document(1, &[container("Блок", None, &[])], &[fitting]).plan().expect("the document plans");
        assert_eq!(plan.nodes().len(), 1, "only the block is made");
        assert!(lines(&plan).is_empty());
        assert_eq!(kinds(&plan), [("drill of a component the model does not place", 1)]);
    }

    #[test]
    fn a_drilling_with_no_axis_is_named_and_never_drilled() {
        let no_axis = node(3000, "Сверло", None, &[real(at("Radius"), 4.0), real(at("Depth"), 18.0)]);
        let plan = document(1, &[no_axis], &[]).plan().expect("the document plans");
        assert!(plan.nodes().is_empty());
        assert_eq!(kinds(&plan), [("drilling with no axis", 1)]);
        assert_eq!(plan.refused(), ["a drilling with no axis `Сверло`"]);
    }

    #[test]
    fn a_band_names_the_segment_the_contour_stores_and_not_the_one_it_travels() {
        // The records of a ring are not stored in walk order: the file's `Elem 1` names the second
        // record, which is the ring's third segment once the ring is chained, and a converter that
        // took `Elem` as a travel index would band the far end instead.
        let ring = vec![
            ContourRecord::Line([0.0, 0.0], [100.0, 0.0]),
            ContourRecord::Line([100.0, 50.0], [0.0, 50.0]),
            ContourRecord::Line([100.0, 0.0], [100.0, 50.0]),
            ContourRecord::Line([0.0, 50.0], [0.0, 0.0]),
        ];
        let butts = object(
            at("Butts"),
            &[object(at("Butt"), &[fixtures::int(at("Elem"), 1), text(at("Mat"), "ПВХ"), real(at("Thick"), 0.4)])],
        );
        let board = panel("Бок", 16.0, "ЛДСП", &ring, &[butts]);
        let document = document(1, &[board], &[]);
        let plan = document.plan().expect("the document plans");
        let PlannedKind::Panel { outline_bands, .. } = &plan.nodes().first().expect("a panel").kind else {
            panic!("the board is a panel");
        };
        assert_eq!(outline_bands.first().map(|band| band.edge), Some(PlannedEdge::End(RectEdge::Top.id())));
    }

    #[test]
    fn a_rounded_corner_becomes_a_radius_of_the_parametric_panel() {
        // A board with one rounded corner is a nominal panel with a corner radius, not a shape whose
        // every end is a segment: the parametric panel keeps the number the shop edits, and the round
        // hole stays the one thing our features cannot state (the owner's ruling of 2026-12-13).
        let ring = vec![
            ContourRecord::Line([0.0, 0.0], [100.0, 0.0]),
            ContourRecord::Line([100.0, 0.0], [100.0, 40.0]),
            ContourRecord::Arc([60.0, 40.0], [100.0, 40.0], [60.0, 80.0], true),
            ContourRecord::Line([60.0, 80.0], [0.0, 80.0]),
            ContourRecord::Line([0.0, 80.0], [0.0, 0.0]),
            ContourRecord::Circle([30.0, 40.0], 10.0),
        ];
        let board = panel("Диск", 16.0, "ЛДСП", &ring, &[]);
        let document = document(1, &[board], &[]);
        let plan = document.plan().expect("the document plans");
        let PlannedKind::Panel { outline, holes, size, .. } = &plan.nodes().first().expect("a panel").kind else {
            panic!("the board is a panel");
        };
        let Some(PanelOutline::Rect { corner_features, edge_bows }) = outline else {
            panic!("a rounded corner is a treatment of the nominal rectangle");
        };
        assert!(edge_bows.is_empty());
        assert_eq!(corner_features.len(), 1, "one rounded corner");
        assert_eq!(
            corner_features.first().map(|feature| feature.feature()),
            Some(model::CornerFeatureKind::Radius { radius: mm(40) }),
            "the radius the file drew, as the number the card edits"
        );
        assert_eq!(size.length(), mm(100));
        assert_eq!(size.width(), mm(80));
        assert_eq!(holes.len(), 1, "the circle is a hole");
        assert!(holes[0].segments().all(ContourSegment::is_arc), "a circle is one arc");
    }

    #[test]
    fn a_shape_our_features_cannot_draw_keeps_the_ring_the_file_states() {
        // A notch is not a corner treatment: the board is born as the ring, its ends are its own
        // segments, and the band on one of them is a ring band (I6).
        let ring = vec![
            ContourRecord::Line([0.0, 0.0], [40.0, 0.0]),
            ContourRecord::Line([40.0, 0.0], [40.0, 8.0]),
            ContourRecord::Line([40.0, 8.0], [60.0, 8.0]),
            ContourRecord::Line([60.0, 8.0], [60.0, 0.0]),
            ContourRecord::Line([60.0, 0.0], [100.0, 0.0]),
            ContourRecord::Line([100.0, 0.0], [100.0, 20.0]),
            ContourRecord::Line([100.0, 20.0], [0.0, 20.0]),
            ContourRecord::Line([0.0, 20.0], [0.0, 0.0]),
        ];
        let butts = object(
            at("Butts"),
            &[object(at("Butt"), &[fixtures::int(at("Elem"), 5), text(at("Mat"), "ПВХ"), real(at("Thick"), 0.4)])],
        );
        let board = panel("С вырезом", 16.0, "ЛДСП", &ring, &[butts]);
        let document = document(1, &[board], &[]);
        let plan = document.plan().expect("the document plans");
        let PlannedKind::Panel { outline, outline_bands, .. } = &plan.nodes().first().expect("a panel").kind else {
            panic!("the board is a panel");
        };
        let Some(PanelOutline::Contour { contour }) = outline else { panic!("a notch keeps the ring") };
        assert_eq!(contour.segments().count(), 8, "the ring the file drew, notch and all");
        assert_eq!(outline_bands.len(), 1);
        assert!(
            matches!(outline_bands.first().map(|band| band.edge), Some(PlannedEdge::Segment(5))),
            "a ring's end is the segment its `Elem` names"
        );
    }

    #[test]
    fn an_instance_of_a_component_the_list_does_not_carry_is_counted_and_says_so() {
        let lost = instance("Петля", 7, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        let document = document(1, &[lost], &[]);
        let plan = document.plan().expect("the document plans");
        assert!(plan.nodes().is_empty());
        let kinds: Vec<(&str, usize)> = plan.kinds().iter().map(|(name, count)| (name.as_str(), *count)).collect();
        assert_eq!(kinds, [("instance of a component the file does not carry", 1)]);
    }

    #[test]
    fn the_stated_document_type_does_not_decide_whether_a_model_is_read() {
        // The owner's ruling of 2026-12-13: the content is the rule. A document whose `FileType` is a
        // number this build does not name is imported like the rest, and the kind is only reported.
        let board = panel("Полка", 16.0, "ЛДСП", &rectangle(0.0, 0.0, 100.0, 50.0), &[]);
        for file_type in [1, 4] {
            let document = document(file_type, std::slice::from_ref(&board), &[]);
            assert_eq!(document.file_type(), Some(file_type));
            assert_eq!(document.kind().is_some(), file_type == 1, "kind names only the three it knows");
            let plan = document.plan().expect("the document plans whatever type it states");
            assert_eq!(plan.nodes().len(), 1, "type {file_type} imports like the rest");
        }
        assert_eq!(Kind::Model.extension(), "b3d", "the reader still names the kinds it knows");
    }
    /// One cut profile of `points`, closed as the file stores a section.
    fn profile(points: &[[f64; 2]]) -> Vec<ContourRecord> {
        let mut out = Vec::with_capacity(points.len());
        for (at, point) in points.iter().enumerate() {
            let next = points.get((at + 1) % points.len()).copied().unwrap_or(*point);
            out.push(ContourRecord::Line(*point, next));
        }
        out
    }

    /// The machining one board of a plan carries.
    fn machining_of(plan: &Plan) -> &[PlannedMachining] {
        let PlannedKind::Panel { machining, .. } = &plan.nodes().first().expect("a board").kind else {
            panic!("the file states a panel");
        };
        machining
    }

    #[test]
    fn a_channel_in_a_panel_face_imports_as_a_blind_cutout_of_its_band() {
        // The program calls a rebate in a face «паз» as well, and it is the one cut of the corpus
        // that opens at a large face: the section sits beside the line it runs along and its `y`
        // spans from face B (measured on `паз в пласти 4х5` and on the centred `ПАЗ НАКЛАДНОЙ`,
        // `plan/notes/I6.md`). One board, two channels: one stated beside the run, one straddling it.
        let ring = rectangle(0.0, 0.0, 300.0, 200.0);
        let beside = cut("паз в пласти", &rectangle(75.0, 0.0, 79.0, 7.0), &run([0.0, 200.0], [0.0, 0.0]), None);
        let straddling =
            cut("ПАЗ НАКЛАДНОЙ", &rectangle(-8.95, 0.0, 8.95, 8.0), &run([0.0, 100.0], [100.0, 100.0]), None);
        let board = panel("Боковина", 16.0, "ДСП 16", &ring, &[cuts(&[beside, straddling])]);
        let document = document(1, &[board], &[]);
        let plan = document.plan().expect("a scene plans");
        let machining = machining_of(&plan);
        let [
            PlannedMachining::FaceChannel { ring: beside, depth: first, side: first_side },
            PlannedMachining::FaceChannel { ring: straddling, depth: second, side: second_side },
        ] = machining
        else {
            panic!("two channels: {machining:?}");
        };
        assert_eq!(*first, mm(7), "the band is the section's own thickness");
        assert_eq!(*first_side, model::FaceSide::B, "and opens at the face its `y` starts from");
        assert_eq!(beside.bounds_micrometres(), ([75_000, 0], [79_000, 200_000]), "the band it sweeps");
        assert_eq!(*second, mm(8));
        assert_eq!(*second_side, model::FaceSide::B);
        assert_eq!(
            straddling.bounds_micrometres(),
            ([0, 91_050], [100_000, 108_950]),
            "a section that straddles its run is centred on it, as `ДНО 3` states the groove of `ДНО 2`"
        );
        assert!(plan.kinds().is_empty(), "nothing was left behind: {:?}", plan.kinds());
        assert!(plan.refused().is_empty(), "{:?}", plan.refused());
    }

    #[test]
    fn a_slot_cut_into_a_panel_end_imports_as_a_groove_on_that_end() {
        // `Четв. 2х10`: a rebate that opens at the end face, 2 mm deep and 10 mm across a 16 mm
        // board from face B. Our `Groove` is that shape — it opens at the end and measures its
        // width up the thickness from face B — and the end it opens at is the outline segment the
        // run lies on, which is the ring's fourth segment (I6).
        let ring = rectangle(0.0, 0.0, 300.0, 200.0);
        let section = rectangle(0.0, 0.0, 2.0, 10.0);
        let board = panel(
            "Стойка",
            16.0,
            "ДСП 16",
            &ring,
            &[cuts(&[cut("Четв. 2х10", &section, &run([0.0, 200.0], [0.0, 0.0]), None)])],
        );
        let document = document(1, &[board], &[]);
        let plan = document.plan().expect("a scene plans");
        let [PlannedMachining::EndGroove { edge, width, depth, offset, span }] = machining_of(&plan) else {
            panic!("one slot: {:?}", machining_of(&plan));
        };
        assert_eq!(
            (*edge, *width, *depth, *offset),
            (PlannedEdge::End(RectEdge::Left.id()), mm(10), mm(2), Length::ZERO)
        );
        assert_eq!(*span, model::GrooveSpan::Through, "and it runs the whole end");
        assert!(plan.kinds().is_empty(), "nothing was left behind: {:?}", plan.kinds());
    }

    #[test]
    fn a_slot_stated_the_other_way_round_is_the_same_slot() {
        // The run may travel either way along a ring, and a section is stated in the run's own
        // frame: the same slot drawn upwards states its numbers mirrored in `x`, and the reader
        // tells the two apart by the outline segment's own inward side (I6).
        let ring = rectangle(0.0, 0.0, 300.0, 200.0);
        for (from, to, section) in [
            ([0.0, 200.0], [0.0, 0.0], rectangle(0.0, 0.0, 2.0, 10.0)),
            ([0.0, 0.0], [0.0, 200.0], rectangle(-2.0, 0.0, 0.0, 10.0)),
        ] {
            let board = panel("Стойка", 16.0, "ДСП 16", &ring, &[cuts(&[cut("Паз", &section, &run(from, to), None)])]);
            let document = document(1, &[board], &[]);
            let plan = document.plan().expect("a scene plans");
            let [PlannedMachining::EndGroove { width, depth, .. }] = machining_of(&plan) else {
                panic!("one slot: {:?}", machining_of(&plan));
            };
            assert_eq!((*width, *depth), (mm(10), mm(2)), "from {from:?} to {to:?}");
        }
    }

    #[test]
    fn a_mitre_of_a_panel_end_imports_as_an_end_bevel() {
        // A 45° end: the wedge's full thickness stands on the run line and the far corner is on
        // face A, which is exactly the wedge our end bevel removes (I6).
        let ring = rectangle(0.0, 0.0, 300.0, 200.0);
        let section = profile(&[[0.0, 0.0], [0.0, 16.0], [16.0, 16.0]]);
        let board = panel(
            "Планка",
            16.0,
            "ДСП 16",
            &ring,
            &[cuts(&[cut("Скос", &section, &run([0.0, 200.0], [0.0, 0.0]), None)])],
        );
        let document = document(1, &[board], &[]);
        let plan = document.plan().expect("a scene plans");
        let [PlannedMachining::EndBevel { edge, angle }] = machining_of(&plan) else {
            panic!("one mitre: {:?}", machining_of(&plan));
        };
        assert_eq!(*edge, PlannedEdge::End(RectEdge::Left.id()));
        assert_eq!(*angle, units::Degrees::from_millidegrees(45_000), "a 16 mm setback on a 16 mm board");
    }

    #[test]
    fn a_board_lands_with_the_bands_and_the_slot_the_file_states() {
        // The parametric layer of a panel is why a Basis scene is worth importing: four bands on the
        // four segments, each with the file's own material, thickness and width — a width of `0` is
        // a file that leaves the number out, which is the panel's thickness (K11) — and a slot cut
        // into the first end with its width, depth and offset (I6).
        let ring = rectangle(0.0, 0.0, 300.0, 200.0);
        let bands: Vec<Vec<u8>> = [(0, 0.8, 0.0), (1, 0.8, 22.0), (2, 2.0, 19.0), (3, 0.8, 22.0)]
            .iter()
            .map(|(elem, thickness, width)| {
                object(
                    at("Butts"),
                    &[
                        fixtures::int(at("Elem"), *elem),
                        text(at("Mat"), "ПВХ 08/23\r1"),
                        real(at("Thick"), *thickness),
                        real(at("Width"), *width),
                    ],
                )
            })
            .collect();
        let slot = cut("Паз в торце", &rectangle(0.0, 7.0, 8.0, 11.0), &run([0.0, 200.0], [0.0, 0.0]), None);
        let board = panel("Стойка", 18.0, "ДСП 18", &ring, &[cuts(&[slot]), object(at("Butts"), &bands)]);
        let document = document(1, &[board], &[]);
        let plan = document.plan().expect("a scene plans");
        let PlannedKind::Panel { outline_bands, machining, .. } = &plan.nodes().first().expect("a board").kind else {
            panic!("the file states a panel");
        };
        let ends = [RectEdge::Bottom, RectEdge::Right, RectEdge::Top, RectEdge::Left];
        let stated: Vec<(RectEdge, f64, f64)> = outline_bands
            .iter()
            .map(|band| match band.edge {
                PlannedEdge::End(edge) => (
                    RectEdge::ALL.iter().copied().find(|side| side.id() == edge).expect("a rectangle's end"),
                    band.thickness.millimetres_f64(),
                    band.width.millimetres_f64(),
                ),
                PlannedEdge::Segment(position) => panic!("a rectangle names its ends, not segment {position}"),
            })
            .collect();
        assert_eq!(stated, vec![(ends[0], 0.8, 0.0), (ends[1], 0.8, 22.0), (ends[2], 2.0, 19.0), (ends[3], 0.8, 22.0)]);
        assert!(outline_bands.iter().all(|band| band.material.name() == "ПВХ 08/23"));
        let [PlannedMachining::EndGroove { edge, width, depth, offset, span }] = machining.as_slice() else {
            panic!("one slot: {machining:?}");
        };
        assert_eq!((*edge, *width, *depth, *offset), (PlannedEdge::End(RectEdge::Left.id()), mm(4), mm(8), mm(7)));
        assert_eq!(*span, model::GrooveSpan::Through);
    }

    #[test]
    fn a_cut_this_build_has_no_operation_for_is_counted_and_named() {
        // A countersink is a cone about a hole — 165 of them in the corpus — and a rounded corner is
        // an arc: no operation of ours holds either, so both are counted under their own words and
        // named by the name the file gives them, and the board arrives with whatever did land (I6).
        let ring = rectangle(0.0, 0.0, 300.0, 200.0);
        let countersink = profile(&[[0.0, 3.4], [0.0, 0.4], [3.0, 3.4]]);
        let rounded = vec![
            ContourRecord::Line([120.0, 0.0], [124.0, 0.0]),
            ContourRecord::Arc([124.0, 4.0], [124.0, 0.0], [120.0, 4.0], false),
            ContourRecord::Line([120.0, 4.0], [120.0, 0.0]),
        ];
        let board = panel(
            "Пл-ка",
            3.4,
            "сталь",
            &ring,
            &[cuts(&[
                cut("Зенковка", &countersink, &run([0.0, 200.0], [0.0, 0.0]), Some(5)),
                cut("R3", &rounded, &run([0.0, 200.0], [0.0, 0.0]), None),
            ])],
        );
        let document = document(1, &[board], &[]);
        let plan = document.plan().expect("a scene plans");
        assert!(machining_of(&plan).is_empty(), "neither shape is an operation of ours");
        assert_eq!(
            kinds(&plan),
            vec![("an end profile this build cannot cut", 1), ("a cut profile with an arc in it", 1)],
            "each shape is counted once, under the words that say what it is"
        );
        let named: Vec<&str> = plan.refused().iter().map(String::as_str).collect();
        assert!(named.iter().any(|sentence| sentence.contains("Зенковка")), "{named:?}");
        assert!(named.iter().any(|sentence| sentence.contains("R3")), "{named:?}");
    }
}

#[cfg(test)]
mod owner_tests {
    #![allow(clippy::expect_used)]

    use super::*;

    /// The owner's own scene, when the session has it: `Z3L_B3D` or the gitignored copy.
    fn owner_file() -> Option<Vec<u8>> {
        const SHKAF: &str = "../../local/basis/b3d/шкаф.b3d";
        let path = match std::env::var("Z3L_B3D") {
            Ok(path) => path,
            Err(_) if std::path::Path::new(SHKAF).is_file() => SHKAF.to_owned(),
            Err(_) => return None,
        };
        std::fs::read(&path).ok()
    }

    #[test]
    fn the_owner_s_scene_plans_and_says_what_it_holds() {
        // The owner's own cabinet, checked by hand when a session has the collection: 19 model roots
        // over 17 blocks, 11 panels and 32 instances of 17 components, measured by the research
        // script (`basis_read.py --scene`) before this test existed.
        let Some(bytes) = owner_file() else { return };
        let document = crate::basis::read(&bytes).expect("the scene frames");
        let plan = document.plan().expect("the scene plans");
        let panels: Vec<&Planned> =
            plan.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Panel { .. })).collect();
        let bodies = plan.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Body { .. })).count();
        let groups = plan.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Component)).count();
        // The roots alone: a child's placement is its parent's axes, so only a root stands in the
        // document's world.
        let mut low = [f64::MAX; 3];
        let mut high = [f64::MIN; 3];
        for node in plan.nodes().iter().filter(|node| node.parent.is_none()) {
            let at = node.placement.translation();
            for (axis, value) in [at.x, at.y, at.z].into_iter().enumerate() {
                if let Some(slot) = low.get_mut(axis) {
                    *slot = slot.min(value);
                }
                if let Some(slot) = high.get_mut(axis) {
                    *slot = slot.max(value);
                }
            }
        }
        println!(
            "the owner's scene: {} nodes, {} panels, {bodies} bodies, {groups} blocks, \
             x {}..{}, y {}..{}, z {}..{}",
            plan.nodes().len(),
            panels.len(),
            low[0],
            high[0],
            low[1],
            high[1],
            low[2],
            high[2]
        );
        assert_eq!(panels.len(), 11, "the cabinet's boards");
        assert_eq!(groups, 17, "the blocks the file draws its fittings in");
        assert_eq!(bodies, 16, "the two-part Rastex, eight times over");
        // Every board is thicker than nothing and named, which is what the import makes of 812 panels
        // whose thickness the file states.
        for panel in &panels {
            let PlannedKind::Panel { size, thickness, .. } = &panel.kind else { continue };
            assert!(*thickness > Length::ZERO, "{:?} states no board", panel.name);
            assert!(size.length() > Length::ZERO && size.width() > Length::ZERO, "{:?} is a panel", panel.name);
        }
        // The back panel is the file's one 4 mm sheet, and it is 551 × 2 324 as the contour says.
        let back =
            panels.iter().find(|panel| panel.name.as_deref() == Some("Фронтальная1")).expect("the cabinet's back");
        let PlannedKind::Panel { size, thickness, .. } = &back.kind else { panic!("a panel") };
        assert_eq!(*thickness, Length::from_millimetres(4).expect("4 mm"));
        assert_eq!(size.length(), Length::from_millimetres(551).expect("551 mm"));
        assert_eq!(size.width(), Length::from_millimetres(2324).expect("2 324 mm"));
        // A scene's component may state no mesh at all: the confirmat's 16 components carry their
        // bounds and their holes and no triangles, because the program draws them from its library.
        let kinds: Vec<(&str, usize)> = plan.kinds().iter().map(|(name, count)| (name.as_str(), *count)).collect();
        assert!(kinds.contains(&("1001 dimension frame", 16)), "{kinds:?}");
        assert!(kinds.contains(&("body with no mesh", 16)), "{kinds:?}");
        assert!(plan.refused().is_empty(), "nothing in the cabinet is a shape this build refuses");
        // The piece stands: the file's height runs along its own Y and lands on the document's Z,
        // where it is the largest of the three, and its depth lands on Y (the board origins alone, so
        // these are the spread of the parts and not the outermost millimetre).
        let height = high[2] - low[2];
        let depth = high[1] - low[1];
        let width = high[0] - low[0];
        assert!(height > depth && height > width, "the cabinet stands: {width} × {depth} × {height}");
        // Its own datum hangs the piece below the file's origin (`Y` runs −2 328…−18), so the whole
        // cabinet arrives under `z = 0`; that is the file's LSK, not the turn (UNITS.ru.md §3).
        assert!(high[2] < 0.0, "the file's own origin sits above the piece: {high:?}");
    }
}
