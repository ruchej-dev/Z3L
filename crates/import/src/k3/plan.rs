//! The conversion: a K3 project as the tree of nodes a document would create.
//!
//! Four things are decided here and nowhere else.
//!
//! **The tree is the file's tree.** A group becomes a container and its children live under it, in
//! the order the file stores them, so the nesting a maker knows in K3 is the nesting they get here.
//! The group that carries a carcass is the product, and the carcass's own children — the segments,
//! the text and the linear dimensions that draw it — are its definition rather than objects, so they
//! are counted and left out; the project's top group is the product when the file states none. A
//! unit that states a board's position *is* a board: its blank's own ring and thickness become one
//! [`Panel`], the banded edges the file draws beside the blank are counted and left behind, and
//! whatever else K3 nested under the board — a hinge, a rail — stays in the container the board
//! stands in.
//!
//! [`Panel`]: crate::k3::plan::PlannedKind::Panel
//!
//! **A world matrix becomes a placement.** Every matrix in a K3 tree is world, and a placement is
//! rigid and composed from the root, so a node's placement is `inverse(parent) * this`. A matrix
//! whose determinant is −1 is a mirror, and a mirror has no placement to live in: the reflection is
//! taken out of that node's own turn (`R · diag(1, 1, −1)`) and baked into the mesh of every body it
//! draws, so the pair still draws exactly the world the file did. A matrix also carries a **scale** —
//! a catalogue model fitted into the shop's world — as the length of its columns; a placement cannot
//! hold one either, so the scale is baked into the same vertices ([`placed_mesh`], K25).
//!
//! **A thing gets the class the file states.** A board's unit block states its position code, which
//! names the classifier's type and the registry's class; a prototype-created object is matched to its
//! recipe by its own three numbers. A unit of another kind keeps its kind and no class: the shop's
//! catalogue, which is where its type lives, is not in the project.
//!
//! **The product's frame is the carcass.** K3 designs to the carcass and lets a door stand outside
//! it, so the product's authored envelope is the box the carcass states, and the root group's own
//! box — the union of everything the dimensions stretch — is never the envelope.

use geom::{DMat3, DQuat, DVec3};
use model::{
    Bore, BoreDepth, ClassCode, DrillingSpec, EndCut, EndTreatment, Envelope, Mesh, Path, Placement, ProfileEnds,
    ProfileGuide, ProfileMember, SectionPlacement,
};
use units::{Degrees, Length};

use crate::error::ImportError;
use crate::k3::class::{PanelType, Recipe};
use crate::k3::element::{self, Record};
use crate::k3::scene::{Kind, Node, Unit};
use crate::k3::{Part, Project, board, body, malformed, shape};
use crate::plan::PlannedConnection;
use crate::plan::{Contents, Plan, Planned, PlannedKind, Skipped};

/// How far a group's size may be from an element's and still be that element, in millimetres.
const SIZE_TOLERANCE: f64 = 0.5;

/// The unit kind K3 writes on the object that is a product's carcass — its own «Изделие».
///
/// The object holds the product's box, its matrix and its element name, and everything under it is
/// its definition rather than the shop's objects: segments that draw the carcass's skeleton, a text
/// and the linear dimensions beside it. The kind is `66` in every sample this build has, and a
/// carcass is the only unit the tree gives that kind.
const KIND_CARCASS: u16 = 66;

/// Turns a read project into the nodes a document would create.
pub(crate) fn plan(project: &Project) -> Result<Plan, ImportError> {
    let bodies = project.bodies()?;
    // The board records leave the pool the other nodes are named from: a board is named by its
    // product's block of the list (K20), and a group, a product and a body are named by size only
    // from the elements whose columns proved their rows (K29, `element::read`).
    let (records, spent) = element::records(project.elements());
    let mut names: Vec<(bool, String, Option<[f64; 3]>)> = project
        .elements()
        .iter()
        .zip(&spent)
        .filter(|(_, spent)| !**spent)
        .map(|(element, _)| (false, element.name.clone(), element.size))
        .collect();
    let mut skipped = Skipped { milling: project.milling(), ..Skipped::default() };
    let mut builder = Builder {
        project,
        bodies: &bodies,
        names: &mut names,
        nodes: Vec::new(),
        boards: Vec::new(),
        root: 0,
        fixing: None,
        skipped: &mut skipped,
    };
    builder.walk()?;
    let unnamed = bind_boards(&mut builder.nodes, &builder.boards, &records);
    let mut nodes = builder.nodes;
    let corrected = check_source_names(&mut nodes);
    let mut skipped = *builder.skipped;
    skipped.unnamed = unnamed;
    // K29: a placed part the file's element columns do not prove a row for keeps the shell's own
    // name and is counted, so the log says how many `Part N` a scene holds and why.
    skipped.unnamed_parts = nodes
        .iter()
        .filter(|node| {
            node.name.is_none() && matches!(node.kind, PlannedKind::Body { .. } | PlannedKind::Primitive { .. })
        })
        .count();
    // A banding type states the file's material for an edge band. When the scene states more than one
    // material this build cannot tell which band uses which, so it answers none rather than one of
    // them (K11).
    let materials: std::collections::BTreeSet<u32> =
        project.scene().bandings.iter().map(|banding| banding.material).collect();
    let banding = (materials.len() == 1).then(|| materials.into_iter().next()).flatten();
    let connections = plan_connections(&nodes);
    Ok(Plan::new(nodes, skipped, Vec::new(), Vec::new(), banding)
        .with_connections(connections)
        .with_corrected_names(corrected))
}

/// Replaces every stored name that cannot be its node's identity with the name its geometry gives
/// it and keeps the stored string on the node as the alias (I8); names an unnamed first-level group
/// from what it holds. Answers how many stored names were corrected.
///
/// A name is untrusted when it reads as a machine tag ([`model::naming::machine_like`]) or when
/// [`super::name::contradicts`] finds it claims what the geometry refuses. A truthful name outside
/// the claimed vocabulary stays exactly as the file wrote it.
fn check_source_names(nodes: &mut [Planned]) -> usize {
    // What each node holds, counted bottom-up. Parents always precede their children in the plan.
    let mut contents = vec![Contents::default(); nodes.len()];
    for (index, node) in nodes.iter().enumerate().rev() {
        let own = Contents::of(node);
        if let Some(slot) = contents.get_mut(index) {
            slot.add(own);
        }
        let carried = contents.get(index).copied().unwrap_or_default();
        if let Some(parent) = node.parent
            && let Some(slot) = contents.get_mut(parent)
        {
            slot.add(carried);
        }
    }
    let mut corrected = 0usize;
    for (index, node) in nodes.iter_mut().enumerate() {
        let counts = contents.get(index).copied().unwrap_or_default();
        let source = node.name.clone().filter(|name| !name.trim().is_empty());
        let contradicted = source
            .as_deref()
            .is_some_and(|name| model::naming::machine_like(name) || super::name::contradicts(name, node));
        let replacement = match source.as_deref() {
            Some(_) if contradicted => Some(node.geometry_name(&counts)),
            None if node.parent.is_none()
                && matches!(
                    node.kind,
                    PlannedKind::Component | PlannedKind::Panel { .. } | PlannedKind::Profile { .. }
                ) =>
            {
                Some(node.geometry_name(&counts))
            }
            _ => None,
        };
        let Some(derived) = replacement else { continue };
        if let Some(old) = source {
            node.source_name = Some(old);
            corrected = corrected.saturating_add(1);
        }
        node.name = Some(derived);
    }
    corrected
}

/// The state one walk of the tree keeps: the bodies, the element names not yet used, and the nodes
/// planned so far.
struct Builder<'a> {
    project: &'a Project,
    bodies: &'a [crate::k3::Body],
    names: &'a mut Vec<(bool, String, Option<[f64; 3]>)>,
    nodes: Vec<Planned>,
    /// Every board the walk met, in the order it met them, so its names can be bound afterwards.
    boards: Vec<Board>,
    /// Which top-level root the walk stands in: a product's boards are one block of the list.
    root: usize,
    /// The fixing record of the fixing unit we are inside, when we are inside one (K31).
    fixing: Option<u32>,
    /// What the conversion replaced instead of creating.
    skipped: &'a mut Skipped,
}

/// One board the walk met: where it stands and what the file says about its edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Board {
    /// The top-level root the board is under, so one product's boards are matched as one block.
    root: usize,
    /// The byte the board's node starts at, relative to section six.
    offset: usize,
    /// The parts beside the blank the file calls bands: `3` or `4` in most samples, `14` in others.
    band_parts: usize,
    /// The board's own position code, which is what a tie by part name is decided by (K23).
    position: Option<PanelType>,
}

impl Builder<'_> {
    /// Plans the whole tree, with the project's own top node as the product.
    fn walk(&mut self) -> Result<(), ImportError> {
        let scene = self.project.scene();
        let Some(root) = scene.roots.first() else {
            return Err(malformed(0, "a K3 project holds no scene tree"));
        };
        // A project may hold several top nodes: a shop that saved a set of parts, or a scene whose
        // product was never grouped. Then the file states no product, and inventing one — with a
        // frame around parts that lie apart in the shop's own layout — would be a box nobody drew.
        // The roots land at the document's root and keep the tree they have.
        let identity = Transform { at: DVec3::ZERO, turn: DMat3::IDENTITY, scale: [1.0; 3], mirrored: false };
        if scene.roots.len() > 1 {
            for (index, node) in scene.roots.iter().enumerate() {
                self.root = index;
                self.at_root(node, identity)?;
            }
            return Ok(());
        }
        // A carcass is the product: the group that carries one is the product's own group, and its
        // other children — the boards, the fixings — are planned under it. This is the shape a
        // project saved by K3's own product constructor has, and the one a 7.4 project has.
        if self.product(root, None, identity)? {
            return Ok(());
        }
        // The product is the whole project: its class and its frame come from the object the file
        // calls a product, which is a carcass somewhere under the top node. A project whose top node
        // is not a group — a single part drawn in K3 — is one product with the file's own box.
        let (envelope, class) = match &root.kind {
            Kind::Group { .. } => {
                let product = self.product_of(root);
                let envelope = match product {
                    Some(found) => self.envelope_of(found)?,
                    None => self.envelope_of(root)?,
                };
                (envelope, product.and_then(|found| self.states_class(found)).filter(|class| class.is_product_class()))
            }
            _ => (self.envelope_of_world()?, None),
        };
        let transform = world_of(root)?;
        let placement = match &root.kind {
            Kind::Group { .. } => placement_of(transform, DMat3::IDENTITY, DVec3::ZERO)?,
            _ => Placement::IDENTITY,
        };
        let node = Planned {
            offset: root.offset,
            parent: None,
            name: None,
            source_name: None,
            class,
            placement,
            kind: PlannedKind::Product { envelope },
        };
        let index = self.push(node);
        match &root.kind {
            Kind::Group { children, .. } => self.children_planned(children, index, transform),
            _ => self.node(
                root,
                Some(index),
                Transform { at: DVec3::ZERO, turn: DMat3::IDENTITY, scale: [1.0; 3], mirrored: false },
            ),
        }
    }

    /// Plans one node and everything under it.
    ///
    /// `parent` is `None` only for a project that states no product: those roots land at the
    /// document's own root and keep the tree they have.
    fn node(&mut self, node: &Node, parent: Option<usize>, parent_world: Transform) -> Result<(), ImportError> {
        let world = world_of(node)?;
        let placement = placement_of(world, parent_world.turn, parent_world.at)?;
        match &node.kind {
            Kind::Group { unit, children, .. } => {
                // A linear member (kind 75) wraps the panel or profile entity it is; the wrapper is
                // not a node of its own, and the child member becomes the object the file states.
                if unit.as_ref().is_some_and(|unit| unit.kind == 75) {
                    return self.long_member(node, children, parent, parent_world);
                }
                // A unit that states a board's position is a board: its blank's ring and thickness
                // become one panel, and the solid the file drew for it is replaced rather than made.
                if unit.as_ref().is_some_and(Unit::is_board)
                    && self.board(node, children, parent, parent_world, None)?
                {
                    return Ok(());
                }
                if matches!(node.kind, Kind::Group { panel: true, .. }) {
                    self.skipped.unconverted = self.skipped.unconverted.saturating_add(1);
                }
                let class = self.class_of(node);
                let name = self.name_of(&node.kind);
                let index = self.push(Planned {
                    offset: node.offset,
                    parent,
                    name,
                    source_name: None,
                    class,
                    placement,
                    kind: PlannedKind::Component,
                });
                let fixing = match &node.kind {
                    Kind::Group { unit: Some(unit), .. } if matches!(unit.kind, 69..=71) => Some(unit.record),
                    _ => self.fixing,
                };
                let previous = self.fixing;
                self.fixing = fixing;
                let outcome = self.children_planned(children, index, world);
                self.fixing = previous;
                outcome
            }
            Kind::Instance { block, .. } => {
                let Some(body) = self.bodies.get(*block as usize) else {
                    return Err(malformed(
                        0,
                        format!("a placed part names prototype {block} and the geometry holds {}", self.bodies.len()),
                    ));
                };
                let reflected = world.mirrored;
                let mesh = placed_mesh(body.mesh.clone(), reflected, world.scale)?;
                if mesh_area_mm2(&mesh) <= DEGENERATE_AREA_MM2 {
                    self.skipped.degenerate = self.skipped.degenerate.saturating_add(1);
                    return Ok(());
                }
                if self.fixing.is_some() {
                    self.skipped.symbols = self.skipped.symbols.saturating_add(1);
                    return Ok(());
                }
                let name = self.name_of_mesh(&mesh);
                let (kind, placement) = part(mesh, reflected, placement)?;
                self.count_primitive(&kind);
                self.push(Planned {
                    offset: node.offset,
                    parent,
                    name,
                    source_name: None,
                    class: None,
                    placement,
                    kind,
                });
                Ok(())
            }
            // A prototype the file states as parameters is the solid those parameters name: the mesh
            // is built here and placed exactly as a block's body is.
            Kind::Solid { shape, .. } => {
                self.skipped.solids = self.skipped.solids.saturating_add(1);
                if self.fixing.is_some() {
                    self.skipped.symbols = self.skipped.symbols.saturating_add(1);
                    return Ok(());
                }
                let solid = shape::mesh(shape)?;
                let reflected = world.mirrored;
                let mesh = placed_mesh(solid, reflected, world.scale)?;
                let name = self.name_of_mesh(&mesh);
                let (kind, placement) = part(mesh, reflected, placement)?;
                self.count_primitive(&kind);
                self.push(Planned {
                    offset: node.offset,
                    parent,
                    name,
                    source_name: None,
                    class: None,
                    placement,
                    kind,
                });
                Ok(())
            }
            Kind::Line { from, to, drilling } => {
                if let Some(drill) = drilling
                    && let Some(planned) =
                        drilling_of(node.offset, *from, *to, drill, parent_world, parent, self.fixing)
                {
                    self.push(planned);
                    return Ok(());
                }
                // A guide is drawn in the frame of the container it is created in: the file writes
                // world points, and the node's own placement is the container's.
                let from = local_point(*from, parent_world)?;
                let to = local_point(*to, parent_world)?;
                self.push(Planned {
                    offset: node.offset,
                    parent,
                    name: None,
                    source_name: None,
                    class: None,
                    placement: Placement::IDENTITY,
                    kind: PlannedKind::Guide { from, to },
                });
                Ok(())
            }
            // A node of a type this build does not read is counted and left out: it is a board's
            // machining in the surfaces measured so far, and a part of it is not a node of ours.
            // A type this build does not read is counted and left out. Types 0 and 8 are the
            // machining K3 nests under a board — a groove, a milling pass — and they are named apart
            // from a node of a type nobody has decoded, because the first is a feature the shop asked
            // for and this build does not have.
            Kind::Opaque { kind } => {
                self.skipped.nodes = self.skipped.nodes.saturating_add(1);
                if matches!(kind, 0 | 8) {
                    self.skipped.machining = self.skipped.machining.saturating_add(1);
                }
                Ok(())
            }
        }
    }

    /// Plans one node at the document's own root, for a project that states no product.
    fn at_root(&mut self, node: &Node, world: Transform) -> Result<(), ImportError> {
        if self.product(node, None, world)? {
            return Ok(());
        }
        self.node(node, None, world)
    }

    /// Plans a group that carries a carcass as one product, and answers whether it did.
    ///
    /// K3's own object for a product is a unit of kind [`KIND_CARCASS`] whose children are the
    /// carcass's skeleton — segments, a text, the linear dimensions drawn beside it. None of that is
    /// an object of the shop's: the product is the object itself, so its box is the product's
    /// envelope, its matrix the placement, the element list its name, and its children are counted
    /// and never created. The group's other children are planned under the product.
    fn product(&mut self, node: &Node, parent: Option<usize>, parent_world: Transform) -> Result<bool, ImportError> {
        let Kind::Group { children, .. } = &node.kind else { return Ok(false) };
        let Some((carcass_at, carcass)) = children.iter().enumerate().find(|(_, child)| is_carcass(child)) else {
            return Ok(false);
        };
        let envelope = self.envelope_of(carcass)?;
        let class = self.states_class(carcass).filter(|class| class.is_product_class());
        let name = self.name_of_product(&carcass.kind);
        let world = world_of(carcass)?;
        let placement = placement_of(world, parent_world.turn, parent_world.at)?;
        let index = self.push(Planned {
            offset: carcass.offset,
            parent,
            name,
            source_name: None,
            class,
            placement,
            kind: PlannedKind::Product { envelope },
        });
        if let Kind::Group { children: skeleton, .. } = &carcass.kind {
            self.skipped.nodes = self.skipped.nodes.saturating_add(skeleton.len());
        }
        for (at, child) in children.iter().enumerate() {
            if at == carcass_at {
                continue;
            }
            self.node(child, Some(index), world)?;
        }
        Ok(true)
    }

    /// Plans a linear member (unit kind `75`): the panel or profile it wraps becomes the entity
    /// the file states, and the wrapper itself is not a node.
    fn long_member(
        &mut self,
        node: &Node,
        children: &[Node],
        parent: Option<usize>,
        parent_world: Transform,
    ) -> Result<(), ImportError> {
        let long = match &node.kind {
            Kind::Group { unit: Some(unit), .. } => unit.long,
            _ => None,
        };
        let Some(long) = long else {
            for child in children {
                self.node(child, parent, parent_world)?;
            }
            return Ok(());
        };
        for child in children {
            match &child.kind {
                Kind::Group { unit: Some(unit), children: grand, .. } if unit.kind == 61 => {
                    if self.board(child, grand, parent, parent_world, Some(long.kind))? {
                        continue;
                    }
                }
                Kind::Group { unit: Some(unit), .. }
                    if unit.kind == 65 && self.profile_member(child, parent, parent_world, long.kind)? =>
                {
                    continue;
                }
                _ => {}
            }
            self.node(child, parent, parent_world)?;
        }
        Ok(())
    }

    /// Plans a K3 profile linear member (child unit kind `65`) as the document's furniture
    /// profile: its section is the rectangle its prototype solid occupies across the member, its
    /// guide the length the unit states, and its end cuts the angles the profile block states.
    fn profile_member(
        &mut self,
        node: &Node,
        parent: Option<usize>,
        parent_world: Transform,
        long_type: u32,
    ) -> Result<bool, ImportError> {
        let Some(unit) = (match &node.kind {
            Kind::Group { unit: Some(unit), .. } => Some(*unit),
            _ => None,
        }) else {
            return Ok(false);
        };
        let Some(profile) = unit.profile else { return Ok(false) };
        let Some(instance) = first_instance(node) else { return Ok(false) };
        let Kind::Instance { block, .. } = &instance.kind else { return Ok(false) };
        let Some(body) = self.bodies.get(*block as usize) else { return Ok(false) };
        let (low, high) = body.mesh().bounds_micrometres();
        let span = |axis: usize| -> f64 {
            high.get(axis).copied().unwrap_or(0).saturating_sub(low.get(axis).copied().unwrap_or(0)) as f64 / 1_000.0
        };
        let world = world_of(instance)?;
        let length_mm = if profile.length.is_finite() && profile.length > 0.0 { profile.length } else { span(0) };
        let width_mm = span(1) * world.scale[1];
        let height_mm = span(2) * world.scale[2];
        if !(length_mm > 0.0 && width_mm > 0.0 && height_mm > 0.0) {
            return Ok(false);
        }
        let length = Length::from_millimetres_f64(length_mm);
        let width = Length::from_millimetres_f64(width_mm);
        let height = Length::from_millimetres_f64(height_mm);
        let (Some(length), Some(width), Some(height)) = (
            length.filter(|length| length.is_positive()),
            width.filter(|width| width.is_positive()),
            height.filter(|height| height.is_positive()),
        ) else {
            return Ok(false);
        };
        let Ok(section) = Path::rectangle([Length::ZERO, Length::ZERO], [width, height]) else { return Ok(false) };
        let Ok(guide) = ProfileGuide::straight(length) else { return Ok(false) };
        let ends = ProfileEnds {
            start: EndTreatment { trim: Length::ZERO, cut: end_cut(profile.start) },
            end: EndTreatment { trim: Length::ZERO, cut: end_cut(profile.end) },
        };
        let Ok(member) = ProfileMember::new(section, None, guide, SectionPlacement::IDENTITY, ends) else {
            return Ok(false);
        };
        let origin = DVec3::new(
            low.first().copied().unwrap_or(0) as f64 / 1_000.0 * world.scale[0],
            low.get(1).copied().unwrap_or(0) as f64 / 1_000.0 * world.scale[1],
            low.get(2).copied().unwrap_or(0) as f64 / 1_000.0 * world.scale[2],
        );
        // The profile's local section `XY` and guide `Z` correspond to K3's local `(Y, Z, X)`.
        let perm = DMat3::from_cols(DVec3::Y, DVec3::Z, DVec3::X);
        let at = world.at + world.turn * origin;
        let turn = world.turn * perm;
        let placement = placement_of(
            Transform { at, turn, scale: [1.0; 3], mirrored: world.mirrored },
            parent_world.turn,
            parent_world.at,
        )?;
        let name = self.name_of(&node.kind);
        self.push(Planned {
            offset: node.offset,
            parent,
            name,
            source_name: None,
            class: long_member_class(long_type),
            placement,
            kind: PlannedKind::Profile { member },
        });
        Ok(true)
    }

    /// Plans a board's panel in place of the parametric solid K3 draws for it.
    ///
    /// Answers whether the node became a panel. The blank is the first part of the board's own solid
    /// that reads as a board; every other part of it — the banded edges glued to the blank — is
    /// counted and left behind, and whatever else the file nested under the board (a hinge that
    /// hangs a door, a rail) is planned in the container the board stands in, right after it.
    fn board(
        &mut self,
        node: &Node,
        children: &[Node],
        parent: Option<usize>,
        parent_world: Transform,
        long_type: Option<u32>,
    ) -> Result<bool, ImportError> {
        // The board is written down before it can be refused: a product's block of the element list
        // holds one record per board the tree states, so a board that does not become a panel still
        // keeps its place in the block and the other boards' names (K20).
        let at = self.boards.len();
        let position = match &node.kind {
            Kind::Group { unit: Some(unit), .. } => unit.position,
            _ => None,
        };
        self.boards.push(Board { root: self.root, offset: node.offset, band_parts: 0, position });
        let Some(solid) = children.iter().position(|child| matches!(child.kind, Kind::Group { panel: true, .. }))
        else {
            return Ok(false);
        };
        let parts = match children.get(solid).map(|child| &child.kind) {
            Some(Kind::Group { children, .. }) => children,
            _ => return Ok(false),
        };
        // What the file calls this board's banded edges, in its own word: a part beside the blank
        // whose prefix byte is a band. The element list states one `Кромка` per such part, which is
        // the one content a board and its record share, so it is counted even where the geometry
        // refuses a strip.
        let mut band_parts = parts
            .iter()
            .filter(|part| {
                matches!(&part.kind, Kind::Instance { part: what, .. } if matches!(what, Part::Band | Part::Other(14)))
            })
            .count();
        // Kept even where the rest of the board does not read: a product's block is matched on these
        // counts, so a board this build cannot make a panel still states its own edges.
        if let Some(entry) = self.boards.get_mut(at) {
            entry.band_parts = band_parts;
        }
        let blocks = self.project.blocks();
        // The blank is the part the file calls one when it says so — the prefix byte is its own
        // word for what a part is — and otherwise the largest part that reads as a board: a strip
        // lies along one of the blank's ends and is a sliver of its volume, and the 7.6 room writes
        // the blank's byte as 14 while the cabinet writes 1.
        let mut blank: Option<(board::Board, usize)> = None;
        let mut largest: Option<(f64, board::Board, usize)> = None;
        for (index, part) in parts.iter().enumerate() {
            let Kind::Instance { block, part: what, .. } = &part.kind else { continue };
            let read = match blocks.get(*block as usize) {
                Some(block) => board::of(block)?,
                None => None,
            };
            let Some(found) = read else { continue };
            let volume = found.size.length().micrometres() as f64
                * found.size.width().micrometres() as f64
                * found.thickness.micrometres() as f64;
            if *what == Part::Blank {
                blank = Some((found, index));
                break;
            }
            if largest.as_ref().is_none_or(|(best, _, _)| *best < volume) {
                largest = Some((volume, found, index));
            }
        }
        let blank = blank.or_else(|| largest.map(|(_, found, index)| (found, index)));
        let Some((found, blank_at)) = blank else { return Ok(false) };
        let Some(instance) = parts.get(blank_at) else { return Ok(false) };
        // A sample that writes the blank with a band's byte must not count it as one of its edges.
        let blank_is_band =
            matches!(&instance.kind, Kind::Instance { part: what, .. } if matches!(what, Part::Band | Part::Other(14)));
        if blank_is_band {
            band_parts = band_parts.saturating_sub(1);
        }
        // The file places the board's bands beside the blank as parts of their own, and each strip's
        // own box names the end it lies against (K11). A strip this build cannot place names no edge
        // and is counted rather than guessed at.
        let mut bands = Vec::new();
        let mut unplaced = 0usize;
        for (index, part) in parts.iter().enumerate() {
            if index == blank_at {
                continue;
            }
            let Kind::Instance { local_box, part: what, .. } = &part.kind else { continue };
            // Every part beside the blank is a strip of the board's own solid; the geometry says
            // which end each covers, and a strip this build cannot place is counted rather than
            // guessed at. The prefix byte names a band in most samples and is 14 in others, so it is
            // the geometry that places a strip and the byte that counts it for the element list.
            let hinted = matches!(what, Part::Band | Part::Other(14));
            match board::banded(&found, *local_box) {
                Some(band) => {
                    bands.push(band);
                    if !hinted {
                        band_parts = band_parts.saturating_add(1);
                    }
                }
                None => unplaced = unplaced.saturating_add(1),
            }
        }
        if let Some(entry) = self.boards.get_mut(at) {
            entry.band_parts = band_parts;
        }
        // The panel's own frame is the blank's: its turn, moved to the outline's base corner and
        // turned by the axes the blank's cap was read in, so the panel is where the file put the
        // board without a world matrix ever entering the document.
        let world = world_of(instance)?;
        let axes = DMat3::from_cols(
            DVec3::from_array(found.axes[0]),
            DVec3::from_array(found.axes[1]),
            DVec3::from_array(found.axes[2]),
        );
        let at = world.at + world.turn * DVec3::from_array(found.corner);
        let panel_world = Transform { at, turn: world.turn * axes, scale: world.scale, mirrored: world.mirrored };
        let placement = placement_of(panel_world, parent_world.turn, parent_world.at)?;
        let class = long_type
            .and_then(long_member_class)
            .or_else(|| self.states_class(node).filter(|class| !class.is_product_class()));
        self.skipped.panels = self.skipped.panels.saturating_add(1);
        self.skipped.bands = self.skipped.bands.saturating_add(unplaced);
        self.skipped.bores = self.skipped.bores.saturating_add(found.bores);
        if found.boxed {
            self.skipped.boxed = self.skipped.boxed.saturating_add(1);
        }
        self.push(Planned {
            offset: node.offset,
            parent,
            name: None,
            source_name: None,
            class,
            placement,
            kind: PlannedKind::Panel {
                outline: Some(found.outline),
                bands,
                outline_bands: Vec::new(),
                size: found.size,
                thickness: found.thickness,
                holes: found.holes,
                machining: Vec::new(),
                material: None,
                decor_direction: None,
                bend: None,
            },
        });
        for (at, child) in children.iter().enumerate() {
            if at == solid {
                continue;
            }
            self.node(child, parent, parent_world)?;
        }
        Ok(true)
    }

    /// Plans a list of children under `parent`, whose world transform is `world`.
    fn children_planned(&mut self, children: &[Node], parent: usize, world: Transform) -> Result<(), ImportError> {
        for child in children {
            self.node(child, Some(parent), world)?;
        }
        Ok(())
    }

    /// Plans the nodes and returns the index of the node they were created under.
    fn push(&mut self, node: Planned) -> usize {
        let index = self.nodes.len();
        self.nodes.push(node);
        index
    }

    /// Counts a placed part the fit carried as the primitive its surface states (K15).
    fn count_primitive(&mut self, kind: &PlannedKind) {
        if matches!(kind, PlannedKind::Primitive { .. }) {
            self.skipped.primitives = self.skipped.primitives.saturating_add(1);
        }
    }

    /// The node the file's own classifier calls a product: a recipe-matched box whose class is a
    /// product's. The first one met wins, because a project holds one product.
    fn product_of<'a>(&self, node: &'a Node) -> Option<&'a Node> {
        if self.states_class(node).is_some_and(ClassCode::is_product_class) {
            return Some(node);
        }
        if let Kind::Group { children, .. } = &node.kind {
            for child in children {
                if let Some(found) = self.product_of(child) {
                    return Some(found);
                }
            }
        }
        None
    }

    /// The class the file states about one node, whatever that class is.
    fn states_class(&self, node: &Node) -> Option<ClassCode> {
        let Kind::Group { unit, raw_box, .. } = &node.kind else { return None };
        unit_class(unit.as_ref()).or_else(|| {
            let sides = sides_of(raw_box)?;
            self.project.recipes().iter().find(|recipe| recipe.matches(sides)).and_then(Recipe::class)
        })
    }

    /// The class a node *under* the product carries.
    ///
    /// A product's class belongs to the product alone: the registry refuses to put one inside a
    /// container, and a carcass's class is what the product already states.
    fn class_of(&self, node: &Node) -> Option<ClassCode> {
        self.states_class(node).filter(|class| !class.is_product_class())
    }

    /// The element the file names this node with, when one of its own size is left.
    fn name_of(&mut self, kind: &Kind) -> Option<String> {
        let Kind::Group { raw_box, .. } = kind else { return None };
        let sides = sides_of(raw_box)?;
        self.take_element(|size| size.is_some_and(|own| agrees(own, sides)))
    }

    /// The element a carcass is named after.
    ///
    /// A product is never a panel's blank or one of its bands, so those are not candidates. The size
    /// alone is often not enough — the room sample holds a band and a product of the same size — and
    /// then the file states no name this build can prove, so the product keeps `None` and the shell
    /// names it after the file rather than after the wrong thing.
    fn name_of_product(&mut self, kind: &Kind) -> Option<String> {
        let Kind::Group { raw_box, .. } = kind else { return None };
        let sides = sides_of(raw_box)?;
        let mut found: Option<(usize, String)> = None;
        for (index, (used, name, size)) in self.names.iter().enumerate() {
            if *used || !size.is_some_and(|own| agrees(own, sides)) {
                continue;
            }
            match &found {
                Some((_, first)) if first != name => return None,
                Some(_) => {}
                None => found = Some((index, name.clone())),
            }
        }
        let (index, name) = found?;
        if let Some((used, _, _)) = self.names.get_mut(index) {
            *used = true;
        }
        Some(name)
    }

    /// The element a body is named after, when one of its own size is left.
    fn name_of_mesh(&mut self, mesh: &Mesh) -> Option<String> {
        let sides = self.sides_of_mesh(mesh)?;
        self.take_element(|size| size.is_some_and(|own| agrees(own, sides)))
    }

    /// Takes the first unused element whose size the predicate accepts.
    fn take_element(&mut self, accept: impl Fn(Option<[f64; 3]>) -> bool) -> Option<String> {
        let found = self.names.iter().position(|(used, _, size)| !*used && accept(*size))?;
        let (used, name, _) = self.names.get_mut(found)?;
        *used = true;
        Some(name.clone())
    }

    /// The three sides of a body's own box, sorted so that a turned board still matches its element.
    fn sides_of_mesh(&self, mesh: &Mesh) -> Option<[f64; 3]> {
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for position in mesh.positions() {
            for (axis, value) in position.iter().enumerate() {
                let value = value.micrometres() as f64 / 1_000.0;
                if let Some(slot) = low.get_mut(axis) {
                    *slot = slot.min(value);
                }
                if let Some(slot) = high.get_mut(axis) {
                    *slot = slot.max(value);
                }
            }
        }
        let mut sides = [high[0] - low[0], high[1] - low[1], high[2] - low[2]];
        if !sides.iter().all(|side| side.is_finite()) {
            return None;
        }
        sides.sort_by(f64::total_cmp);
        Some(sides)
    }

    /// The box the file states for the whole project, when its top node is not a group.
    fn envelope_of_world(&self) -> Result<Envelope, ImportError> {
        let box_ = self.project.world_box();
        envelope_of_sides([box_[3] - box_[0], box_[4] - box_[1], box_[5] - box_[2]])
    }

    /// The box a group's own raw numbers state, as three sides.
    fn envelope_of(&self, node: &Node) -> Result<Envelope, ImportError> {
        let Kind::Group { raw_box, .. } = &node.kind else {
            return Err(malformed(0, "the project's top node is not a group"));
        };
        let Some(sides) = sides_of(raw_box) else {
            return Err(malformed(0, "the product's box holds a number that is not finite"));
        };
        envelope_of_sides(sides)
    }
}

/// The authored box three sides of a K3 box make, in the product frame.
///
/// The file states three sides in its own frame: the tallest is the height of a piece that stands on
/// the floor, and the shortest is the depth — which is the order a cabinet is described in. A side
/// that is not a positive length inside the document's own limit is a refusal and not a box.
fn envelope_of_sides(sides: [f64; 3]) -> Result<Envelope, ImportError> {
    let mut sides = sides;
    sides.sort_by(f64::total_cmp);
    let side = |value: f64| -> Result<Length, ImportError> {
        let micrometres = (value * 1_000.0).round();
        if !micrometres.is_finite() || micrometres < 1.0 || micrometres > 1.0e12_f64 {
            return Err(malformed(0, format!("the product's box states {value} mm, which is no box")));
        }
        #[allow(clippy::cast_possible_truncation)]
        let micrometres = micrometres as i64;
        Ok(Length::from_micrometres(micrometres))
    };
    Envelope::new(side(sides[1])?, side(sides[0])?, side(sides[2])?)
        .map_err(|error| malformed(0, format!("the product's box is not a box: {error}")))
}

/// Whether a node is the carcass object of a product.
fn is_carcass(node: &Node) -> bool {
    matches!(&node.kind, Kind::Group { unit: Some(unit), .. } if unit.kind == KIND_CARCASS)
}

/// The class a unit states, when the unit is a board with a position code.
fn unit_class(unit: Option<&Unit>) -> Option<ClassCode> {
    unit.and_then(|unit| unit.position).and_then(|position| position.class())
}

/// The class a K3 long member's `LongType` names, when the registry has one.
fn long_member_class(kind: u32) -> Option<ClassCode> {
    let code = match kind {
        0 => 200_100, // worktop
        1 => 200_300, // cornice
        2 => 200_400, // wall panel
        4 => 200_300, // cornice profile
        5 => 200_200, // plinth
        6 => 200_200, // bottom profile
        _ => return None,
    };
    ClassCode::from_code(code)
}

/// A K3 profile end cut from its stored kind (`0` none, `1` width, `2` height) and radian angle.
fn end_cut((kind, angle): (u32, f64)) -> EndCut {
    if !angle.is_finite() {
        return EndCut::None;
    }
    let degrees = Degrees::from_millidegrees((angle.to_degrees() * 1_000.0).round() as i64);
    match kind {
        1 => EndCut::Width { angle: degrees },
        2 => EndCut::Height { angle: degrees },
        _ => EndCut::None,
    }
}

/// The first placed prototype under a node.
fn first_instance(node: &Node) -> Option<&Node> {
    match &node.kind {
        Kind::Instance { .. } => Some(node),
        Kind::Group { children, .. } => children.iter().find_map(first_instance),
        _ => None,
    }
}

/// A node's world transform: its translation, its turn with any mirror taken out, the scale the
/// matrix states, and whether it draws a reflected surface.
///
/// A K3 matrix is not always rigid: a catalogue part — a screw, a hinge, a fitting — carries the
/// factor that fits its model into the shop's world in the matrix's own columns (`0.082` on
/// `110.k3`'s screws, `1000` on two of `72.k3`'s fittings, `2.138` on a catalogue hinge). A
/// placement cannot hold a scale, so [`world_of`] takes the scale out of the rotation and the mesh
/// carries it ([`placed_mesh`], K25).
#[derive(Clone, Copy)]
struct Transform {
    at: DVec3,
    turn: DMat3,
    scale: [f64; 3],
    mirrored: bool,
}

/// The world transform a node's matrix states, or the sentence a matrix with no length on an axis
/// gets.
fn world_of(node: &Node) -> Result<Transform, ImportError> {
    let matrix = match &node.kind {
        Kind::Group { matrix, .. } | Kind::Instance { matrix, .. } | Kind::Solid { matrix, .. } => *matrix,
        Kind::Line { .. } | Kind::Opaque { .. } => {
            [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]
        }
    };
    let at = DVec3::new(matrix[3], matrix[7], matrix[11]);
    let columns = [
        DVec3::new(matrix[0], matrix[4], matrix[8]),
        DVec3::new(matrix[1], matrix[5], matrix[9]),
        DVec3::new(matrix[2], matrix[6], matrix[10]),
    ];
    let mut scale = [0.0f64; 3];
    let mut unit = [DVec3::ZERO; 3];
    for (index, column) in columns.iter().enumerate() {
        let length = column.length();
        if !length.is_finite() || length <= 0.0 {
            return Err(malformed(0, "a placement's matrix has no length on one of its axes"));
        }
        if let Some(slot) = scale.get_mut(index) {
            *slot = length;
        }
        if let Some(slot) = unit.get_mut(index) {
            *slot = *column / length;
        }
    }
    let turn = DMat3::from_cols(unit[0], unit[1], unit[2]);
    let mirrored = turn.determinant() < 0.0;
    // With the reflection taken out of the rotation what is left is a proper turn, and the surface
    // carried instead — the pair together still draws the world the file did.
    let turn = if mirrored { DMat3::from_cols(turn.x_axis, turn.y_axis, -turn.z_axis) } else { turn };
    Ok(Transform { at, turn, scale, mirrored })
}

/// One K3 line that states a `FixHole` value as a drilling segment (K30).
///
/// The line's two world points span the two bores, and the start both bores are measured from stands
/// `start` millimetres along the line's own direction (the response bore behind it, the main bore
/// ahead). The frame becomes the segment's placement in its parent, its `+Z` the axis.
fn drilling_of(
    offset: usize,
    from: [f64; 3],
    to: [f64; 3],
    drill: &crate::k3::scene::LineDrill,
    parent_world: Transform,
    parent: Option<usize>,
    fastener: Option<u32>,
) -> Option<Planned> {
    let delta = DVec3::new(to[0] - from[0], to[1] - from[1], to[2] - from[2]);
    let length = delta.length();
    if !length.is_finite() || length <= 1.0e-6 {
        return None;
    }
    let direction = delta / length;
    let start_mm = drill.start.millimetres_f64();
    let origin = DVec3::new(from[0], from[1], from[2]) + direction * start_mm;
    let parent_turn = parent_world.turn.transpose();
    let local_at = parent_turn * (origin - parent_world.at);
    let local_axis = parent_turn * direction;
    if !local_at.is_finite() || !local_axis.is_finite() || local_axis.length() <= 1.0e-9 {
        return None;
    }
    let placement = Placement::new(local_at, DQuat::from_rotation_arc(DVec3::Z, local_axis.normalize())).ok()?;
    let bore = |pair: Option<(Length, Length)>| -> Option<Bore> {
        let (depth, diameter) = pair?;
        Bore::new(diameter, BoreDepth::Blind(depth)).ok()
    };
    let near = bore(drill.near);
    let far = bore(drill.far);
    if near.is_none() && far.is_none() {
        return None;
    }
    let spec = DrillingSpec::new(near, far, drill.length, true).ok()?;
    Some(Planned {
        offset,
        parent,
        name: None,
        source_name: None,
        class: None,
        placement,
        kind: PlannedKind::Drilling { spec, fastener, drill_mode: None },
    })
}

/// The placement that puts a node where its world transform says, relative to its parent's.
fn placement_of(world: Transform, parent_turn: DMat3, parent_at: DVec3) -> Result<Placement, ImportError> {
    let inverse = parent_turn.transpose();
    let at = inverse * (world.at - parent_at);
    let turn = DQuat::from_mat3(&(inverse * world.turn)).normalize();
    Placement::new(at, turn).map_err(|error| malformed(0, format!("a placement is not a placement: {error}")))
}

/// A world point in the frame of a container, mirror included.
fn local_point(point: [f64; 3], parent: Transform) -> Result<[f64; 3], ImportError> {
    let world = DVec3::new(point[0], point[1], point[2]);
    let local = parent.turn.transpose() * (world - parent.at);
    [local.x, local.y, local.z]
        .iter()
        .all(|value| value.is_finite())
        .then_some([local.x, local.y, local.z])
        .ok_or_else(|| malformed(0, "a guide's point is not a point"))
}

/// Three sides of a raw box, `[xmin, ymin, zmin, xmax, ymax, zmax]`.
fn sides_of(raw_box: &[f64; 6]) -> Option<[f64; 3]> {
    let sides = [raw_box[3] - raw_box[0], raw_box[4] - raw_box[1], raw_box[5] - raw_box[2]];
    sides.iter().all(|side| side.is_finite()).then_some(sides)
}

/// Whether two sets of three sides are the same length, whichever way round either is.
fn agrees(left: [f64; 3], right: [f64; 3]) -> bool {
    let mut left = left;
    let mut right = right;
    left.sort_by(f64::total_cmp);
    right.sort_by(f64::total_cmp);
    left.iter().zip(right).all(|(one, other)| (one - other).abs() <= SIZE_TOLERANCE)
}

/// The node one placed part becomes, and where it stands: a primitive with its own creation frame, or
/// the mesh the file drew.
///
/// The fit is measured on the placed surface, never on the block's own: the scale a catalogue model is
/// fitted by is baked into those vertices, so a ball squeezed into an ellipsoid is no ball and a box is
/// measured by the three sides it really occupies (K15, ADR 0270). The class is untouched either way —
/// a shape the maker can type does not make the file's object one the classifier recognises (K9).
fn part(mesh: Mesh, mirrored: bool, placement: Placement) -> Result<(PlannedKind, Placement), ImportError> {
    let Some(fitted) = body::fitted(&mesh) else {
        return Ok((PlannedKind::Body { mesh, mirrored, material: None }, placement));
    };
    // A primitive is built from its own frame — a box's base corner, a ball's centre, a cone's base
    // circle — so the node's placement moves to that frame and every world point stays where the file
    // drew it.
    let anchor =
        DVec3::new(fitted.at[0].millimetres_f64(), fitted.at[1].millimetres_f64(), fitted.at[2].millimetres_f64());
    let offset = Placement::new(anchor, DQuat::IDENTITY)
        .map_err(|error| malformed(0, format!("a measured shape has no frame: {error}")))?;
    let placed = Placement::compose(placement, offset)
        .map_err(|error| malformed(0, format!("a measured shape is not placed: {error}")))?;
    Ok((PlannedKind::Primitive { solid: fitted.shape }, placed))
}

/// The surface a leaf draws: its prototype with a mirror and the matrix's scale baked in.
///
/// A placement is rigid, so a matrix that states a scale cannot live in it. The scale is the length
/// of the matrix's own columns, uniform in every sample this build has measured but taken per axis
/// because the mesh can carry one; a mirror is the z-reflection the placement's turn had removed,
/// and the surface is wound back the other way because a reflection turns it inside out. The pair
/// of the rigid placement and this surface still draws exactly the world the file stated (K25).
fn placed_mesh(mesh: Mesh, mirrored: bool, scale: [f64; 3]) -> Result<Mesh, ImportError> {
    let unit = scale.iter().all(|factor| (factor - 1.0).abs() <= 1.0e-9);
    if !mirrored && unit {
        return Ok(mesh);
    }
    let mut positions = Vec::with_capacity(mesh.positions().len());
    for position in mesh.positions() {
        let source = [
            position[0].micrometres() as f64 / 1_000.0,
            position[1].micrometres() as f64 / 1_000.0,
            if mirrored {
                position[2].micrometres().saturating_neg() as f64 / 1_000.0
            } else {
                position[2].micrometres() as f64 / 1_000.0
            },
        ];
        let mut scaled = [Length::ZERO; 3];
        for (axis, slot) in scaled.iter_mut().enumerate() {
            let factor = scale.get(axis).copied().unwrap_or(1.0);
            *slot = Length::from_millimetres_f64(source[axis] * factor)
                .ok_or_else(|| malformed(0, "a placed part stands outside the lengths a document holds"))?;
        }
        positions.push(scaled);
    }
    let faces = mesh.faces().iter().map(|face| {
        // A reflection turns the surface inside out, so every triangle is wound back the other way.
        let mut face = face.clone();
        if mirrored {
            face.reverse();
        }
        face
    });
    // The indices still name vertices the mesh held, and every coordinate was checked above; a
    // refusal here would be a mesh the document itself does not accept.
    Mesh::new(positions, faces.collect()).map_err(|error| malformed(0, format!("a placed part is not a mesh: {error}")))
}

/// How large a triangle may be and still count as a degenerate prototype, in square millimetres.
///
/// A few microns on a side is a ten-thousandth of a square millimetre; a part a shop can hold is
/// hundreds of times larger, so the cut is far inside both.
const DEGENERATE_AREA_MM2: f64 = 1.0e-4;

/// The total area of a mesh's faces, in square millimetres.
fn mesh_area_mm2(mesh: &Mesh) -> f64 {
    let mut area = 0.0;
    let point = |index: u32| -> Option<DVec3> {
        let position = mesh.positions().get(index as usize)?;
        Some(DVec3::new(
            position[0].micrometres() as f64 / 1_000.0,
            position[1].micrometres() as f64 / 1_000.0,
            position[2].micrometres() as f64 / 1_000.0,
        ))
    };
    for face in mesh.faces() {
        let Some(first) = face.first().copied().and_then(point) else { continue };
        for pair in face.windows(2) {
            let (Some(b), Some(c)) = (point(pair[0]), point(pair[1])) else { continue };
            area += (b - first).cross(c - first).length() * 0.5;
        }
    }
    area
}

/// The world placement of one planned node, composed from its parents up.
fn world_placement_of(nodes: &[Planned], index: usize) -> Option<Placement> {
    let node = nodes.get(index)?;
    let Some(parent) = node.parent else { return Some(node.placement) };
    let parent_world = world_placement_of(nodes, parent)?;
    Placement::compose(parent_world, node.placement).ok().or(Some(node.placement))
}

/// The planned joints of a K3 import: one per drilling segment under a fixing unit (K31).
///
/// The panels a segment crosses are the panels whose world boxes meet its line; the first is the
/// host whose end carries the run and the first other is the face the fastener bites into. A
/// segment that meets no panel is left as the drilling line alone, with no joint.
fn plan_connections(nodes: &[Planned]) -> Vec<PlannedConnection> {
    let mut out = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        let PlannedKind::Drilling { spec, fastener: Some(record), .. } = &node.kind else { continue };
        let world = world_placement_of(nodes, index).unwrap_or(node.placement);
        let origin = world.translation();
        let axis = world.rotation() * DVec3::Z;
        let near = spec.near.and_then(|bore| bore.depth().blind()).map_or(0.0, |depth| depth.millimetres_f64());
        let far = spec.far.and_then(|bore| bore.depth().blind()).map_or(0.0, |depth| depth.millimetres_f64());
        let length = spec.length.millimetres_f64().max(near + far);
        let start = origin - axis * near;
        let end = origin + axis * far.max(length - near);
        let mut panels: Vec<(usize, DVec3)> = Vec::new();
        for (other, candidate) in nodes.iter().enumerate() {
            let PlannedKind::Panel { size, thickness, .. } = &candidate.kind else { continue };
            let Some(panel_world) = world_placement_of(nodes, other) else { continue };
            let corners = [
                DVec3::ZERO,
                DVec3::new(size.length().millimetres_f64(), 0.0, 0.0),
                DVec3::new(0.0, size.width().millimetres_f64(), 0.0),
                DVec3::new(size.length().millimetres_f64(), size.width().millimetres_f64(), 0.0),
                DVec3::new(0.0, 0.0, thickness.millimetres_f64()),
                DVec3::new(size.length().millimetres_f64(), 0.0, thickness.millimetres_f64()),
                DVec3::new(0.0, size.width().millimetres_f64(), thickness.millimetres_f64()),
                DVec3::new(
                    size.length().millimetres_f64(),
                    size.width().millimetres_f64(),
                    thickness.millimetres_f64(),
                ),
            ];
            let mut low = DVec3::splat(f64::INFINITY);
            let mut high = DVec3::splat(f64::NEG_INFINITY);
            for corner in corners {
                let world_corner = panel_world.transform_point(corner);
                low = low.min(world_corner);
                high = high.max(world_corner);
            }
            let mut met = false;
            for step in 0..=24 {
                let point = start + (end - start) * (f64::from(step) / 24.0);
                if (0..3).all(|i| point[i] >= low[i] - 2.0 && point[i] <= high[i] + 2.0) {
                    met = true;
                    break;
                }
            }
            if met {
                panels.push((other, panel_world.transform_point(DVec3::ZERO)));
            }
            if panels.len() == 2 {
                break;
            }
        }
        let Some((host, _)) = panels.first().copied() else { continue };
        let second = panels.get(1).copied().map(|(panel, _)| (panel, model::FaceSide::B));
        let fastener = model::ItemId::new(1, (*record).max(1)).unwrap_or(model::ItemId::FIRST);
        out.push(PlannedConnection { fastener, host, host_edge: model::RectEdge::Top.id(), second });
    }
    out
}

/// Names every panel after the part its product's block of the element list states, and answers how
/// many panels the list named nothing.
///
/// The list is one block per product, written in the shop's stored order rather than the scene's, so a
/// block is found by the one content a board and its record share: how many edges it bands (K20). A
/// root takes a window of records whose band counts are its boards' own; inside the window a board
/// takes the next part with its own count, because parts the file makes identical — `Дно` and `Крышка`
/// of one carcass — are told apart by nothing else.
///
/// The window may hold one record more or one fewer than the root has boards: the room sample states
/// a board the element list does not hold, and the owner's kitchen states an element for a board the
/// tree does not hold (both measured, K20). A window is chosen by the *fewest* candidates first, so a
/// product whose content is unique never loses its block to one of several identical products.
fn bind_boards(nodes: &mut [Planned], boards: &[Board], records: &[Record]) -> usize {
    let mut roots: Vec<Vec<&Board>> = Vec::new();
    for board in boards {
        match roots.iter_mut().find(|root| root.first().is_some_and(|first| first.root == board.root)) {
            Some(root) => root.push(board),
            None => roots.push(vec![board]),
        }
    }
    let mut named = vec![false; roots.len()];
    let mut at = 0usize;
    while at < records.len() {
        // The block the list states here, for the first product whose boards it is.
        let mut taken = None;
        for (index, root) in roots.iter().enumerate() {
            if named.get(index).copied().unwrap_or(true) {
                continue;
            }
            let Some(window) = records.get(at..at.saturating_add(root.len())) else { continue };
            if same_band_counts(window, root) {
                taken = Some((index, root.len()));
                break;
            }
        }
        // Then one record fewer or one more, which is how a sample whose element tree and scene
        // disagree by one board reads: the room lists one board less, the kitchen one more (K20).
        if taken.is_none() {
            for (index, root) in roots.iter().enumerate() {
                if named.get(index).copied().unwrap_or(true) {
                    continue;
                }
                for length in [root.len().saturating_sub(1), root.len().saturating_add(1)] {
                    let Some(window) = records.get(at..at.saturating_add(length)) else { continue };
                    if window.len() == root.len() || window.len() <= 1 {
                        continue;
                    }
                    if band_distance(window, root).is_some_and(|distance| distance == 1) {
                        taken = Some((index, length));
                        break;
                    }
                }
                if taken.is_some() {
                    break;
                }
            }
        }
        let Some((index, length)) = taken else {
            at = at.saturating_add(1);
            continue;
        };
        let Some(root) = roots.get(index) else { break };
        let Some(window) = records.get(at..at.saturating_add(length)) else { break };
        bind_root(nodes, root, window);
        if let Some(slot) = named.get_mut(index) {
            *slot = true;
        }
        at = at.saturating_add(length);
    }
    nodes.iter().filter(|node| matches!(node.kind, PlannedKind::Panel { .. }) && node.name.is_none()).count()
}

/// Whether a block and a product's boards state the same band counts, in any order.
fn same_band_counts(window: &[Record], boards: &[&Board]) -> bool {
    window.len() == boards.len() && band_distance(window, boards) == Some(0)
}

/// How far apart a block of records and a product's boards are, within one record, in any order.
fn band_distance(window: &[Record], boards: &[&Board]) -> Option<usize> {
    let mut stated: Vec<usize> = window.iter().map(|record| record.bands).collect();
    let mut banded: Vec<usize> = boards.iter().map(|board| board.band_parts).collect();
    stated.sort_unstable();
    banded.sort_unstable();
    if stated == banded {
        return Some(0);
    }
    let (longer, shorter) = if stated.len() >= banded.len() { (stated, banded) } else { (banded, stated) };
    if longer.len() != shorter.len().saturating_add(1) {
        return None;
    }
    for skip in 0..longer.len() {
        let mut rest = longer.clone();
        rest.remove(skip);
        if rest == shorter {
            return Some(1);
        }
    }
    None
}

/// What a standard K3 part name says the board's position is, when the name says one (K23).
///
/// The element list carries no position code and no TElems rows reach this file: the one fact a
/// record and a unit share besides its band count is the programme's own standard part vocabulary.
/// A `Полка`, `Дно` or `Крышка` is a shelf (12), a `Стойка` is an upright (11), and a `Задняя стенка`
/// is a wall (13 or 14). A shop's own name says nothing and keeps the stored order.
fn named_position(name: &str) -> Option<&'static [PanelType]> {
    const UPRIGHT: &[PanelType] = &[PanelType::Upright];
    const SHELF: &[PanelType] = &[PanelType::Shelf];
    const WALL: &[PanelType] = &[PanelType::OverlayWall, PanelType::InsetWall];
    match name.trim() {
        "Стойка" => Some(UPRIGHT),
        "Полка" | "Дно" | "Крышка" | "Горизонт" => Some(SHELF),
        "Задняя стенка" => Some(WALL),
        _ => None,
    }
}

/// Binds one product's boards to its block.
///
/// A tie is decided by the board's own position code where the part's standard name states one
/// (K23): a `Стойка` is never put on a shelf board and a `Полка` never on an upright, whichever
/// order the shop stored its element list in. What is left takes the next part with its own band
/// count in the stored order, the fallback K20 landed.
fn bind_root(nodes: &mut [Planned], boards: &[&Board], block: &[Record]) {
    let mut remaining: Vec<usize> = (0..block.len()).collect();
    let mut assigned: Vec<Option<&str>> = vec![None; boards.len()];
    for (index, board) in boards.iter().enumerate() {
        let Some(position) = board.position else { continue };
        let Some(slot) = remaining.iter().position(|at| {
            block.get(*at).is_some_and(|record| {
                record.bands == board.band_parts
                    && named_position(&record.part).is_some_and(|allowed| allowed.contains(&position))
            })
        }) else {
            continue;
        };
        let at = remaining.remove(slot);
        assigned[index] = block.get(at).map(|record| record.part.as_str());
    }
    for (index, board) in boards.iter().enumerate() {
        if assigned[index].is_some() {
            continue;
        }
        let Some(slot) =
            remaining.iter().position(|at| block.get(*at).is_some_and(|record| record.bands == board.band_parts))
        else {
            continue;
        };
        let at = remaining.remove(slot);
        assigned[index] = block.get(at).map(|record| record.part.as_str());
    }
    for (board, name) in boards.iter().zip(assigned) {
        let Some(name) = name.filter(|name| !name.is_empty()) else { continue };
        // The list may state an empty name for a part the shop never named; that is no name at all,
        // and the panel keeps `None` so the shell does not label it with an empty string.
        let panel =
            nodes.iter_mut().find(|node| node.offset == board.offset && matches!(node.kind, PlannedKind::Panel { .. }));
        if let Some(node) = panel {
            node.name = Some(name.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::k3::element::{BAND, BLANK};

    const CUBE: &[u8] = include_bytes!("../../tests/fixtures/k3/215.k3");
    const CABINET: &[u8] = include_bytes!("../../tests/fixtures/k3/214.k3");
    const ROOM: &[u8] = include_bytes!("../../tests/fixtures/k3/1.k3");
    const SMALL_74: &[u8] = include_bytes!("../../tests/fixtures/k3/1-74.k3");
    const WARDROBE: &[u8] = include_bytes!("../../tests/fixtures/k3/80_7.k3");
    const HINGE: &[u8] = include_bytes!("../../tests/fixtures/k3/Накладная.k3");
    const MISNAMED: &[u8] = include_bytes!("../../tests/fixtures/k3/misnamed.k3");

    fn plan_of(bytes: &[u8]) -> Plan {
        crate::k3::read(bytes).expect("a K3 project").plan().expect("a plan")
    }

    #[test]
    fn the_wardrobes_parts_that_are_boxes_arrive_as_boxes() {
        // K15, ADR 0270: the fit is measured on the placed surface, so a part whose own triangles are a
        // box becomes the primitive that box states. The wardrobe draws two 1 x 1 x 2 047 strips six times
        // each, so those twelve placements are boxes; the other 618 parts are the surfaces the file drew.
        let plan = plan_of(WARDROBE);
        let mut sides: Vec<[i64; 3]> = Vec::new();
        let mut meshes = 0;
        for node in plan.nodes() {
            match &node.kind {
                PlannedKind::Primitive { solid: crate::plan::PlannedSolid::Cuboid { width, depth, height } } => {
                    sides.push([width.micrometres(), depth.micrometres(), height.micrometres()]);
                }
                PlannedKind::Primitive { .. } => panic!("the wardrobe states no ball and no cone"),
                PlannedKind::Body { .. } => meshes += 1,
                _ => {}
            }
        }
        assert_eq!(plan.skipped().primitives, 12, "the parts whose own surface is a box");
        assert_eq!(meshes, 182, "the parts that stay the surfaces the file drew");
        assert_eq!(sides.len(), 12);
        for side in &sides {
            assert_eq!(side, &[2_047_000, 1_000, 1_000], "the strips the wardrobe draws as boxes");
        }
    }

    #[test]
    fn a_part_that_is_no_shape_of_ours_stays_the_mesh_it_is() {
        // The other half of the rule: the cube is a 100 mm box with a 40 mm bore through it, so its own
        // surface is no box, and a hinge is a set of open shells. Both are measured and refused, which
        // is what keeps "it looks like a box" out of the document.
        let cube = plan_of(CUBE);
        assert_eq!(cube.skipped().primitives, 0, "a box with a bore through it is no box");
        assert_eq!(
            cube.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Body { .. })).count(),
            1,
            "the cube stays the mesh the file drew"
        );
        let hinge = plan_of(HINGE);
        assert_eq!(hinge.skipped().primitives, 0, "a fitting is no shape this editor builds");
        assert_eq!(
            hinge.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Body { .. })).count(),
            8,
            "every one of the hinge's parts is a mesh"
        );
    }

    #[test]
    fn a_parent_is_always_planned_before_its_children() {
        for bytes in [CUBE, CABINET] {
            let plan = plan_of(bytes);
            for (index, node) in plan.nodes().iter().enumerate() {
                if let Some(parent) = node.parent {
                    assert!(parent < index, "node {index} names its parent {parent} after itself");
                }
            }
            assert_eq!(plan.nodes().first().and_then(|node| node.parent), None, "the product comes first");
        }
    }

    #[test]
    fn the_cube_is_one_product_holding_one_body() {
        let plan = plan_of(CUBE);
        let product = plan.nodes().first().expect("the product");
        let PlannedKind::Product { envelope } = &product.kind else { panic!("the top node is the product") };
        assert_eq!(
            (envelope.x().micrometres(), envelope.y().micrometres(), envelope.z().micrometres()),
            (100_000, 100_000, 100_000),
            "the cube's own box is the product's frame"
        );
        assert_eq!(product.class, None, "the cube states no class");
        let bodies: Vec<&Planned> =
            plan.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Body { .. })).collect();
        assert_eq!(bodies.len(), 1, "one placed part");
        assert_eq!(bodies[0].name.as_deref(), None, "the cube's element list is empty, so the shell names it");
    }

    #[test]
    fn a_board_is_named_by_the_block_its_product_states() {
        // 214.k3's element list is one block for the whole product: a blank, one `Кромка` per banded
        // edge, then the part. The seven boards take the seven parts, and the parts the file makes
        // identical — the two uprights, and the shelf and the top, whose band counts are their own —
        // are told apart by nothing but the block's order (K20).
        let plan = plan_of(CABINET);
        let mut names: Vec<&str> = plan
            .nodes()
            .iter()
            .filter_map(|node| match &node.kind {
                PlannedKind::Panel { .. } => node.name.as_deref(),
                _ => None,
            })
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            vec!["Дно", "Задняя стенка", "Крышка", "Полка", "Стойка", "Стойка", "фсГл"],
            "every board wears a part's name from its product's block, and none wears a fixing's"
        );
        assert_eq!(plan.skipped().unnamed, 0, "the block names every board");
    }

    #[test]
    fn a_board_the_element_list_states_no_record_for_keeps_the_shells_name() {
        // The room states eighty-six boards and the element list eighty-five records: one board has
        // no part to take, so it keeps the shell's own name and is counted, rather than wearing a
        // neighbour's name (K20).
        let plan = plan_of(ROOM);
        let panels: Vec<&Planned> =
            plan.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Panel { .. })).collect();
        assert_eq!(panels.len(), 86, "the room's boards");
        assert_eq!(plan.skipped().unnamed, 1, "the board the list holds no record for");
        assert_eq!(panels.iter().filter(|node| node.name.is_none()).count(), 1);
        for panel in panels {
            let name = panel.name.as_deref().unwrap_or_default();
            assert!(
                name != BLANK && name != BAND && !name.starts_with("Группа") && !name.starts_with("Линия"),
                "a board is never named after a blank, a band or a fixing: {name:?}"
            );
        }
    }

    #[test]
    fn a_room_of_products_lands_as_its_products_and_their_boards() {
        // 1.k3 is a room and seven products standing in it. The room is one node of a type this
        // build does not model — read as opaque, it is what lets the stream frame at all — and each
        // product is a group carrying its carcass: the product takes the carcass's own box and name,
        // the skeleton K3 holds under it (segments, text and linear dimensions) is counted rather
        // than drawn, and the boards beside it are panels — 86 in all.
        let plan = plan_of(ROOM);
        let count = |want: &dyn Fn(&Planned) -> bool| plan.nodes().iter().filter(|node| want(node)).count();
        assert_eq!(count(&|node| matches!(node.kind, PlannedKind::Panel { .. })), 86, "the boards of seven products");
        // Every strip of a board's own solid lands on the end it covers, whatever byte the file
        // writes for the blank: this sample writes 14 where the cabinet writes 1, and reading the
        // part byte alone lost six boards and their strips (K12).
        let bands: usize = plan
            .nodes()
            .iter()
            .filter_map(|node| match &node.kind {
                PlannedKind::Panel { bands, .. } => Some(bands.len()),
                _ => None,
            })
            .sum();
        assert_eq!(bands, 120, "the strips of the room's eighty-six boards");
        assert_eq!(count(&|node| matches!(node.kind, PlannedKind::Product { .. })), 7, "seven carcasses");
        // A product is named by the element the list states for it at its own size, and never after a
        // board: a blank, a band and a part are records of the list and not candidates (K20).
        for product in plan.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Product { .. })) {
            assert!(
                product.name.as_deref().is_none_or(|name| name != BLANK && name != BAND),
                "a product is named after a part or not at all: {:?}",
                product.name
            );
        }
        assert_eq!(
            plan.skipped().nodes,
            148,
            "the room, and the seven carcasses' own skeletons of segments, text and dimensions"
        );
    }

    #[test]
    fn a_74_carcass_is_the_product_and_its_skeleton_is_not_objects() {
        // The sample is a 7.4.1659 project: an upright and a shelf joined by two confirmats, drawn
        // under a carcass object whose own children are the segments and the linear dimensions that
        // draw it. The carcass *is* the product — its box, its matrix and its name — and its
        // skeleton is counted rather than imported, so no segment becomes a guide.
        let plan = plan_of(SMALL_74);
        let product = plan.nodes().first().expect("the product");
        let PlannedKind::Product { envelope } = &product.kind else { panic!("the carcass is the product") };
        assert_eq!(
            (envelope.x().micrometres(), envelope.y().micrometres(), envelope.z().micrometres()),
            (1_200_000, 600_000, 2_200_000),
            "the product's frame is the carcass's own box and not the top group's union box"
        );
        assert_eq!(product.name.as_deref(), Some("Изделие № 1"), "the element list names the carcass");
        let count = |want: &dyn Fn(&Planned) -> bool| plan.nodes().iter().filter(|node| want(node)).count();
        assert_eq!(count(&|node| matches!(node.kind, PlannedKind::Panel { .. })), 2, "two boards");
        assert_eq!(count(&|node| matches!(node.kind, PlannedKind::Product { .. })), 1, "one carcass");
        assert_eq!(
            count(&|node| matches!(node.kind, PlannedKind::Guide { .. })),
            2,
            "the two confirmats' own lines, and none of the carcass's fourteen segments"
        );
        let mut panels: Vec<(String, Option<ClassCode>, i64, i64, i64)> = plan
            .nodes()
            .iter()
            .filter_map(|node| match &node.kind {
                PlannedKind::Panel { size, thickness, .. } => Some((
                    node.name.clone().unwrap_or_default(),
                    node.class,
                    size.length().micrometres(),
                    size.width().micrometres(),
                    thickness.micrometres(),
                )),
                _ => None,
            })
            .collect();
        panels.sort_unstable();
        let class = |code: u32| Some(ClassCode::from_code(code).expect("a class code"));
        assert_eq!(
            panels,
            vec![
                ("Полка".to_owned(), class(101_100), 1_183_500, 599_900, 16_500),
                ("Стойка".to_owned(), class(101_000), 2_200_000, 599_900, 16_500),
            ],
            "the shelf and the upright, at the file's own sizes and positions"
        );
        assert_eq!(plan.skipped().nodes, 21, "the carcass's fourteen segments, its text and its six linear dimensions");
    }

    #[test]
    fn the_cabinet_is_a_product_whose_frame_is_the_carcass_and_whose_tree_is_k3s() {
        let plan = plan_of(CABINET);
        let product = plan.nodes().first().expect("the product");
        let PlannedKind::Product { envelope } = &product.kind else { panic!("the top node is the product") };
        assert_eq!(
            (envelope.x().micrometres(), envelope.y().micrometres(), envelope.z().micrometres()),
            (300_000, 298_000, 720_000),
            "the frame is the carcass, and the door stands outside it"
        );
        assert_eq!(product.class, ClassCode::from_code(100_100), "a chipboard carcass names the product's class");
        let count = |want: &dyn Fn(&Planned) -> bool| plan.nodes().iter().filter(|node| want(node)).count();
        assert_eq!(
            count(&|node| matches!(node.kind, PlannedKind::Component)),
            55,
            "the file's own groups, with the boards' solids and blanks replaced by panels"
        );
        assert_eq!(count(&|node| matches!(node.kind, PlannedKind::Panel { .. })), 7, "the cabinet is seven boards");
        assert_eq!(
            count(&|node| matches!(node.kind, PlannedKind::Body { .. })),
            20,
            "every part that is neither a board nor a band of one"
        );
        assert_eq!(plan.skipped().symbols, 16, "the fixing symbols arrive as joints and no body");
        assert!(!plan.connections().is_empty(), "the fasteners arrive as joints");
        assert_eq!(
            count(&|node| matches!(node.kind, PlannedKind::Drilling { .. })),
            14,
            "the fourteen fixing lines that state a FixHole value"
        );
        assert_eq!(count(&|node| matches!(node.kind, PlannedKind::Guide { .. })), 18, "the remaining guides");
        // A board's unit states its position, and the position names its class: the shelf's is a
        // horizontal panel, the upright's a vertical one, the back's the wall.
        let class_of = |code: u32| Some(ClassCode::from_code(code).expect("a class code"));
        let panel = |code: u32| {
            let want = class_of(code);
            move |node: &Planned| matches!(node.kind, PlannedKind::Panel { .. }) && node.class == want
        };
        assert_eq!(count(&panel(101_100)), 3, "the shelf, the top and the bottom are horizontal panels");
        assert_eq!(count(&panel(101_000)), 2, "the two uprights");
        assert_eq!(count(&panel(101_200)), 2, "the two backs");
        // A board is the panel its blank draws, at the size the file states and not at the nominal
        // one, and the banded edges the file glued to it are counted rather than made into parts.
        let mut sizes: Vec<(i64, i64, i64)> = plan
            .nodes()
            .iter()
            .filter_map(|node| match &node.kind {
                PlannedKind::Panel { size, thickness, .. } => {
                    Some((size.length().micrometres(), size.width().micrometres(), thickness.micrometres()))
                }
                _ => None,
            })
            .collect();
        sizes.sort_unstable();
        assert_eq!(
            sizes,
            vec![
                (263_200, 269_200, 16_000),
                (268_000, 297_600, 16_000),
                (268_000, 297_600, 16_000),
                (703_000, 283_000, 3_000),
                (717_000, 297_000, 16_000),
                (719_200, 297_600, 16_000),
                (719_200, 297_600, 16_000),
            ],
            "the seven blanks, with the back at three millimetres"
        );
        // Every band the file glued to a board is on the end its own strip lies against, so the
        // shelf carries all four, an upright three (its bottom is bare) and the top and bottom one.
        let mut bands: Vec<Vec<u32>> = plan
            .nodes()
            .iter()
            .filter_map(|node| match &node.kind {
                PlannedKind::Panel { bands, .. } => {
                    let mut edges: Vec<u32> = bands.iter().map(|band| band.edge.id().get()).collect();
                    edges.sort_unstable();
                    Some(edges)
                }
                _ => None,
            })
            .collect();
        bands.sort();
        assert_eq!(
            bands,
            vec![vec![], vec![], vec![1, 2, 3, 4], vec![2, 3, 4], vec![2, 3, 4], vec![3], vec![3]],
            "the shelf's four ends, the uprights' three, the top and bottom one, and the door and back none"
        );
        // K21: a strip's own box carries the band's thickness and width, not the catalogue record's.
        let band_sizes: Vec<(i64, i64)> = plan
            .nodes()
            .iter()
            .filter_map(|node| match &node.kind {
                PlannedKind::Panel { bands, .. } => {
                    Some(bands.iter().map(|band| (band.thickness.micrometres(), band.width.micrometres())))
                }
                _ => None,
            })
            .flatten()
            .collect();
        assert!(!band_sizes.is_empty(), "the cabinet carries bands");
        assert!(
            band_sizes.iter().all(|(thickness, width)| *thickness == 400 && *width == 16_000),
            "every strip states 0.4 mm thick and 16 mm wide: {band_sizes:?}"
        );
        let skipped = plan.skipped();
        assert_eq!(skipped.panels, 7, "seven parametric solids became panels");
        assert_eq!(skipped.bands, 0, "every band the file drew names an edge of its board");
        assert_eq!(skipped.bores, 1, "the door's hinge cup, which stops inside the board");
        assert_eq!(skipped.boxed, 0, "every board states the whole outline of its blank");
        // The product is placed where the file put it, and the panel's unit is inside it.
        // A placement is stated in millimetres at the geometry boundary, where the file states it.
        let at = product.placement.translation();
        assert!(
            (at - DVec3::new(230.0, 456.0, 1438.0)).length() < 1.0e-6,
            "the product stands where the file put it: {at:?}"
        );
    }

    #[test]
    fn a_matrix_scale_leaves_the_turn_and_the_surface_carries_the_factor() {
        // A catalogue model is fitted into the shop's world by a scale in the leaf's own matrix:
        // 110.k3's screws state 0.082, 72.k3's fittings 1000 and a catalogue hinge 2.138. The turn
        // is the matrix with its columns made unit; the scale is their length and belongs to the
        // surface, because a placement is rigid (K25).
        let matrix = [
            0.0, 10.0, 0.0, 1.0, //
            -10.0, 0.0, 0.0, 2.0, //
            0.0, 0.0, 10.0, 3.0, //
            0.0, 0.0, 0.0, 1.0,
        ];
        let node = Node {
            offset: 0,
            kind: Kind::Group { panel: false, unit: None, matrix, raw_box: [0.0; 6], children: Vec::new() },
        };
        let world = world_of(&node).expect("a matrix with a scale");
        assert_eq!(world.scale, [10.0, 10.0, 10.0], "the columns' lengths are the scale");
        assert!((world.turn.determinant() - 1.0).abs() < 1.0e-12, "the turn is proper: {:?}", world.turn);
        assert_eq!(world.at, DVec3::new(1.0, 2.0, 3.0), "the translation is the fourth column");
    }

    #[test]
    fn a_scaled_parent_does_not_shrink_its_children_off_their_world_point() {
        // Every matrix in the tree is world, so a child's offset from its parent is the parent's
        // rotation applied to the difference — never divided by the parent's scale. 110.k3's screw
        // group states 0.082, and using its transpose as the inverse moved its screws by 0.082².
        let parent = Transform { at: DVec3::ZERO, turn: DMat3::IDENTITY, scale: [0.082; 3], mirrored: false };
        let child =
            Transform { at: DVec3::new(20.0, 0.0, 0.0), turn: DMat3::IDENTITY, scale: [0.082; 3], mirrored: false };
        let placement = placement_of(child, parent.turn, parent.at).expect("a placement under a scaled parent");
        assert_eq!(placement.translation(), DVec3::new(20.0, 0.0, 0.0), "the world point keeps its distance");
    }

    #[test]
    fn a_placed_surface_carries_the_scale_and_the_mirror_of_its_leaf() {
        let triangle = || {
            let positions = vec![
                [Length::ZERO, Length::ZERO, Length::ZERO],
                [Length::from_micrometres(1_000), Length::ZERO, Length::ZERO],
                [Length::ZERO, Length::from_micrometres(1_000), Length::from_micrometres(1_000)],
            ];
            Mesh::new(positions, vec![vec![0, 1, 2]]).expect("a triangle")
        };
        let scaled = placed_mesh(triangle(), false, [2.0, 3.0, 4.0]).expect("a scaled surface");
        assert_eq!(scaled.positions()[1][0].micrometres(), 2_000, "the x axis takes its factor");
        assert_eq!(scaled.positions()[2][1].micrometres(), 3_000, "the y axis takes its factor");
        assert_eq!(scaled.positions()[2][2].micrometres(), 4_000, "the z axis takes its factor");
        assert_eq!(scaled.faces(), &[vec![0, 1, 2]], "a scale does not change the winding");

        let mirrored = placed_mesh(triangle(), true, [1.0; 3]).expect("a mirrored surface");
        assert_eq!(mirrored.positions()[2][2].micrometres(), -1_000, "the mirror is the z reflection");
        assert_eq!(mirrored.faces(), &[vec![2, 1, 0]], "the reflection winds the surface back");
    }
    #[test]
    fn a_mispaired_size_column_names_no_placed_part_and_counts_the_rest() {
        // K29: the wardrobe's 662 names stand beside 222 sizes and the rows drift — a band's row
        // carries three sides and a blank's carries none. The guard drops every size, so no placed
        // part is named after a shifted element, the shell's `Part N` stands, and the reader counts
        // the rest: 618 bodies and the 12 boxes the fit drew.
        let plan = plan_of(WARDROBE);
        assert_eq!(plan.skipped().unnamed_parts, 194, "every placed part keeps the shell's own name");
        for node in plan.nodes() {
            if matches!(node.kind, PlannedKind::Body { .. } | PlannedKind::Primitive { .. }) {
                assert!(node.name.is_none(), "a part is never named after a shifted size row: {:?}", node.name);
            }
        }
        assert_eq!(plan.skipped().unnamed, 1, "the board the block rule leaves unnamed is counted apart");
    }
    #[test]
    fn a_tie_in_one_band_count_binds_the_standard_name_to_its_position() {
        // K23: a product block in the studio order holds a Стойка and a Полка with the same band
        // count; the board's own position code decides, never the stored order.
        let record = |bands: usize, part: &str| Record { bands, part: part.to_owned() };
        let block = vec![record(4, "Стойка"), record(4, "Полка")];
        let board =
            |offset: usize, position: PanelType| Board { root: 0, offset, band_parts: 4, position: Some(position) };
        let panel = |offset: usize| Planned {
            offset,
            parent: None,
            name: None,
            source_name: None,
            class: None,
            placement: model::Placement::IDENTITY,
            kind: PlannedKind::Panel {
                outline: None,
                bands: Vec::new(),
                outline_bands: Vec::new(),
                size: model::PanelNominalSize::new(
                    units::Length::from_micrometres(600_000),
                    units::Length::from_micrometres(300_000),
                )
                .expect("a panel's size"),
                thickness: units::Length::from_micrometres(16_000),
                holes: Vec::new(),
                machining: Vec::new(),
                material: None,
                decor_direction: None,
                bend: None,
            },
        };
        let mut nodes = vec![panel(1), panel(2)];
        let boards = [board(1, PanelType::Shelf), board(2, PanelType::Upright)];
        // In the stored order the upright name stands first, and the shelf board stands first.
        bind_root(&mut nodes, &[&boards[0], &boards[1]], &block);
        assert_eq!(nodes[0].name.as_deref(), Some("Полка"), "the shelf takes the shelf's name");
        assert_eq!(nodes[1].name.as_deref(), Some("Стойка"), "the upright takes the upright's name");
    }

    #[test]
    fn the_owners_kitchen_binds_every_standard_part_to_its_position() {
        // K23: measured on the owner's 3.k3 and 72.k3 when they are checked out; the probe skips
        // on a machine without the gitignored originals.
        let upright = model::ClassCode::from_code(101_000).expect("upright class");
        let shelf = model::ClassCode::from_code(101_100).expect("shelf class");
        for name in ["3.k3", "72.k3"] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../local/k3").join(name);
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let plan = crate::k3::read(&bytes).expect("the kitchen reads").plan().expect("the kitchen plans");
            let mut uprights = 0usize;
            let mut shelves = 0usize;
            for node in plan.nodes() {
                let Some(part) = node.name.as_deref() else { continue };
                if part == "Стойка" {
                    assert_eq!(node.class, Some(upright), "{name}: Стойка on {:?}", node.class);
                    uprights += 1;
                }
                if part == "Полка" {
                    assert_eq!(node.class, Some(shelf), "{name}: Полка on {:?}", node.class);
                    shelves += 1;
                }
            }
            assert_eq!(uprights, 36, "{name}: every Стойка is an upright");
            assert!(shelves >= 8, "{name}: every Полка is a shelf, {shelves} found");
        }
    }
    #[test]
    fn the_owners_kitchen_imports_its_fixing_segments_as_drillings() {
        // K30: measured on the owner's 81_1.k3 when it is checked out. The nine FixHole strings are
        // all read, the segments under the fixing units that match one become drilling lines, and
        // the segments that state no parameters stay guides.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../local/k3/81_1.k3");
        let Ok(bytes) = std::fs::read(&path) else { return };
        let project = crate::k3::read(&bytes).expect("the kitchen reads");
        let plan = project.plan().expect("the kitchen plans");
        let drills: Vec<&Planned> =
            plan.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Drilling { .. })).collect();
        let guides = plan.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Guide { .. })).count();
        assert_eq!(drills.len(), 513, "the fixing segments whose length matches a FixHole rule");
        assert_eq!(guides, 2_594, "the paths that state no drilling parameters stay guides");
        assert_eq!(plan.skipped().symbols, 1_477, "the fixing symbols are left behind as joints");
        assert_eq!(plan.skipped().degenerate, 2, "a prototype with no surface area became no object");
        assert_eq!(plan.connections().len(), 439, "the fixing segments whose line crosses a panel carry a joint");
        type Bores = (i64, i64, Option<(i64, i64)>, Option<(i64, i64)>);
        let mut bores: std::collections::BTreeSet<Bores> = std::collections::BTreeSet::new();
        for node in &drills {
            let PlannedKind::Drilling { spec, .. } = &node.kind else { continue };
            let pair = |bore: Option<Bore>| {
                bore.map(|bore| {
                    (bore.depth().blind().map_or(0, |depth| depth.micrometres()), bore.diameter().micrometres())
                })
            };
            bores.insert((spec.length.micrometres(), 0, pair(spec.near), pair(spec.far)));
        }
        let expect = |near: Option<(i64, i64)>, far: Option<(i64, i64)>, length: i64| {
            assert!(bores.contains(&(length, 0, near, far)), "missing {near:?} {far:?} {length}");
        };
        expect(None, Some((12_000, 2_000)), 12_000);
        expect(None, Some((12_000, 35_000)), 12_000);
        expect(None, Some((14_000, 3_000)), 14_000);
        expect(Some((16_000, 7_000)), Some((35_000, 5_000)), 51_000);
        expect(Some((13_000, 35_000)), None, 13_000);
        expect(Some((20_000, 2_000)), None, 20_000);
        expect(Some((3_000, 3_000)), Some((14_000, 2_000)), 17_000);
        expect(None, Some((38_000, 5_000)), 38_000);
    }
    #[test]
    fn a_false_stored_name_is_replaced_by_geometry_and_kept_as_the_alias() {
        // I8: `misnamed.k3` is the 214 cabinet with two element names changed in place: the group
        // `Корпус прямой` is called `81_1` and the shelf `Полка` is called `Стол`. The group's
        // machine-like name and the panel's product word both contradict the node's geometry, so
        // each takes the geometry's name and keeps the file's word beside it; every truthful name
        // of the cabinet is unchanged.
        let plan = plan_of(MISNAMED);
        assert_eq!(plan.corrected_names(), 2, "the group and the one panel are corrected");
        let group = plan
            .nodes()
            .iter()
            .find(|node| node.source_name() == Some("81_1"))
            .expect("the group that was called 81_1");
        assert!(matches!(group.kind, PlannedKind::Component), "a group is still a group");
        assert_eq!(group.name.as_deref(), Some("Group · 5 panels, 8 guides"), "its role is what it holds");
        let panel = plan
            .nodes()
            .iter()
            .find(|node| node.source_name() == Some("Стол"))
            .expect("the panel that was called Стол");
        assert_eq!(panel.name.as_deref(), Some("Panel 263.2 × 269.2 × 16 mm"), "the panel's own size names it");
        // A truthful name is untouched and carries no alias: the six other boards keep their words,
        // and the cabinet's own product keeps its file-derived name.
        let mut names: Vec<&str> = plan
            .nodes()
            .iter()
            .filter(|node| matches!(node.kind, PlannedKind::Panel { .. }))
            .filter_map(|node| node.name.as_deref())
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            vec!["Panel 263.2 × 269.2 × 16 mm", "Дно", "Задняя стенка", "Крышка", "Стойка", "Стойка", "фсГл",],
            "the truthful names stay and only the false one is replaced"
        );
        assert!(
            plan.nodes().iter().filter(|node| node.source_name.is_some()).count() == 2,
            "only the two replaced names carry a source alias"
        );
    }

    #[test]
    fn a_mesh_with_no_area_is_degenerate() {
        use model::Mesh;
        let point = |x: i64| units::Length::from_micrometres(x);
        let flat = Mesh::new(
            vec![
                [point(0), point(0), point(0)],
                [point(1_000), point(0), point(0)],
                [point(2_000), point(0), point(0)],
            ],
            vec![vec![0, 1, 2]],
        )
        .expect("a flat triangle");
        assert!(mesh_area_mm2(&flat) <= DEGENERATE_AREA_MM2, "a collinear triangle has no area");
        let real = Mesh::new(
            vec![
                [point(0), point(0), point(0)],
                [point(10_000), point(0), point(0)],
                [point(0), point(10_000), point(0)],
            ],
            vec![vec![0, 1, 2]],
        )
        .expect("a real triangle");
        assert!(mesh_area_mm2(&real) > DEGENERATE_AREA_MM2, "a ten millimetre triangle is a surface");
    }
}
