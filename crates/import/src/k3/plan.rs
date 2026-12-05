//! The conversion: a K3 project as the tree of nodes a document would create.
//!
//! Four things are decided here and nowhere else.
//!
//! **The tree is the file's tree.** A group becomes a container and its children live under it, in
//! the order the file stores them, so the nesting a maker knows in K3 is the nesting they get here.
//! The project's own top group is the product; a group inside it is a component. A unit that states
//! a board's position wraps one board, and the board's container is K3's own parametric solid — its
//! children are the blank and the banded edges, which a panel replaces once the document can hold one
//! (O36).
//!
//! **A world matrix becomes a placement.** Every matrix in a K3 tree is world, and a placement is
//! rigid and composed from the root, so a node's placement is `inverse(parent) * this`. A matrix
//! whose determinant is −1 is a mirror, and a mirror has no placement to live in: the reflection is
//! taken out of that node's own turn (`R · diag(1, 1, −1)`) and baked into the mesh of every body it
//! draws, so the pair still draws exactly the world the file did.
//!
//! **A thing gets the class the file states.** A board's unit block states its position code, which
//! names the classifier's type and the registry's class; a prototype-created object is matched to its
//! recipe by its own three numbers. A unit of another kind keeps its kind and no class: the shop's
//! catalogue, which is where its type lives, is not in the project.
//!
//! **The product's frame is the carcass.** K3 designs to the carcass and lets a door stand outside
//! it, so the product's authored envelope is the box of the object the file calls a product, and the
//! root group's own box — the content's box — is never the envelope.

use geom::{DMat3, DQuat, DVec3};
use model::{ClassCode, Envelope, Mesh, Placement};
use units::Length;

use crate::error::ImportError;
use crate::k3::class::Recipe;
use crate::k3::scene::{Kind, Node, Unit};
use crate::k3::{Project, malformed};

/// How far a group's size may be from an element's and still be that element, in millimetres.
const SIZE_TOLERANCE: f64 = 0.5;

/// What the element list calls a panel's blank, and what it calls one of its banded edges.
const BLANK: &str = "Полотно панели";
const BAND: &str = "Кромка";

/// One conversion: what a document would create, parents before their children.
#[derive(Clone, Debug)]
pub struct Plan {
    nodes: Vec<Planned>,
}

impl Plan {
    /// The nodes, in the order a document can create them: a parent always precedes its children.
    pub fn nodes(&self) -> &[Planned] {
        &self.nodes
    }
}

/// One node the document should hold.
#[derive(Clone, Debug)]
pub struct Planned {
    /// What it is created in: the document's root when this is the product.
    pub parent: Option<usize>,
    /// What the file calls it, or `None` when the file states no name for it.
    pub name: Option<String>,
    /// The class the file states, when it states one this build knows.
    pub class: Option<ClassCode>,
    /// Where it stands, relative to the container it is created in.
    pub placement: Placement,
    /// What it is.
    pub kind: PlannedKind,
}

/// What a planned node is.
#[derive(Clone, Debug)]
pub enum PlannedKind {
    /// The project itself: one product, with the frame its carcass reserves.
    Product {
        /// The authored box of the product.
        envelope: Envelope,
    },
    /// A container: a group the file nests, or a board's parametric solid.
    Component,
    /// A placed prototype, as the surface the document draws.
    Body {
        /// Its surface, in micrometres and its own frame.
        mesh: Mesh,
        /// Whether the file mirrors this instance, so its vertices were reflected to keep the world.
        mirrored: bool,
    },
    /// A guide line, in the frame of the container it is created in.
    Guide {
        /// The first end.
        from: [f64; 3],
        /// The second end.
        to: [f64; 3],
    },
}

/// Turns a read project into the nodes a document would create.
pub(crate) fn plan(project: &Project) -> Result<Plan, ImportError> {
    let bodies = project.bodies()?;
    let mut names: Vec<(bool, String, Option<[f64; 3]>)> =
        project.elements().iter().map(|element| (false, element.name.clone(), element.size)).collect();
    let mut builder = Builder { project, bodies: &bodies, names: &mut names, nodes: Vec::new() };
    builder.walk()?;
    Ok(Plan { nodes: builder.nodes })
}

/// The state one walk of the tree keeps: the bodies, the element names not yet used, and the nodes
/// planned so far.
struct Builder<'a> {
    project: &'a Project,
    bodies: &'a [crate::k3::Body],
    names: &'a mut Vec<(bool, String, Option<[f64; 3]>)>,
    nodes: Vec<Planned>,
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
        if scene.roots.len() > 1 {
            let world = Transform { at: DVec3::ZERO, turn: DMat3::IDENTITY, mirrored: false };
            for node in &scene.roots {
                self.at_root(node, world)?;
            }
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
        let transform = world_of(root);
        let placement = match &root.kind {
            Kind::Group { .. } => placement_of(transform, DMat3::IDENTITY, DVec3::ZERO)?,
            _ => Placement::IDENTITY,
        };
        let node = Planned { parent: None, name: None, class, placement, kind: PlannedKind::Product { envelope } };
        let index = self.push(node);
        match &root.kind {
            Kind::Group { children, .. } => self.children_planned(children, index, transform),
            _ => self.one(root, index, Transform { at: DVec3::ZERO, turn: DMat3::IDENTITY, mirrored: false }),
        }
    }

    /// Plans one node and everything under it.
    fn one(&mut self, node: &Node, parent: usize, parent_world: Transform) -> Result<(), ImportError> {
        let world = world_of(node);
        let placement = placement_of(world, parent_world.turn, parent_world.at)?;
        match &node.kind {
            Kind::Group { unit, children, .. } => {
                let class = self.class_of(node);
                let name = self.name_of(&node.kind);
                let index =
                    self.push(Planned { parent: Some(parent), name, class, placement, kind: PlannedKind::Component });
                let _ = unit;
                self.children_planned(children, index, world)
            }
            Kind::Instance { block, .. } => {
                let Some(body) = self.bodies.get(*block as usize) else {
                    return Err(malformed(
                        0,
                        format!("a placed part names prototype {block} and the geometry holds {}", self.bodies.len()),
                    ));
                };
                let reflected = world.mirrored;
                let mesh = if reflected { reflect(&body.mesh) } else { body.mesh.clone() };
                let name = self.name_of_mesh(&mesh);
                self.push(Planned {
                    parent: Some(parent),
                    name,
                    class: None,
                    placement,
                    kind: PlannedKind::Body { mesh, mirrored: reflected },
                });
                Ok(())
            }
            Kind::Line { from, to } => {
                // A guide is drawn in the frame of the container it is created in: the file writes
                // world points, and the node's own placement is the container's.
                let from = local_point(*from, parent_world)?;
                let to = local_point(*to, parent_world)?;
                self.push(Planned {
                    parent: Some(parent),
                    name: None,
                    class: None,
                    placement: Placement::IDENTITY,
                    kind: PlannedKind::Guide { from, to },
                });
                Ok(())
            }
        }
    }

    /// Plans one node at the document's own root, for a project that states no product.
    fn at_root(&mut self, node: &Node, world: Transform) -> Result<(), ImportError> {
        let placement = placement_of(world_of(node), world.turn, world.at)?;
        match &node.kind {
            Kind::Group { children, .. } => {
                let class = self.class_of(node);
                let name = self.name_of(&node.kind);
                let index = self.push(Planned { parent: None, name, class, placement, kind: PlannedKind::Component });
                self.children_planned(children, index, world_of(node))
            }
            _ => self.one_root_node(node, placement),
        }
    }

    /// Plans one non-group top node — a placed part or a guide — at the document's own root.
    fn one_root_node(&mut self, node: &Node, placement: Placement) -> Result<(), ImportError> {
        match &node.kind {
            Kind::Instance { block, .. } => {
                let Some(body) = self.bodies.get(*block as usize) else {
                    return Err(malformed(0, format!("a placed part names prototype {block}")));
                };
                let world = world_of(node);
                let mesh = if world.mirrored { reflect(&body.mesh) } else { body.mesh.clone() };
                let name = self.name_of_mesh(&mesh);
                self.push(Planned {
                    parent: None,
                    name,
                    class: None,
                    placement,
                    kind: PlannedKind::Body { mesh, mirrored: world.mirrored },
                });
                Ok(())
            }
            Kind::Line { from, to } => {
                let world = Transform { at: DVec3::ZERO, turn: DMat3::IDENTITY, mirrored: false };
                let from = local_point(*from, world)?;
                let to = local_point(*to, world)?;
                self.push(Planned {
                    parent: None,
                    name: None,
                    class: None,
                    placement: Placement::IDENTITY,
                    kind: PlannedKind::Guide { from, to },
                });
                Ok(())
            }
            Kind::Group { .. } => Ok(()),
        }
    }

    /// Plans a list of children under `parent`, whose world transform is `world`.
    fn children_planned(&mut self, children: &[Node], parent: usize, world: Transform) -> Result<(), ImportError> {
        for child in children {
            self.one(child, parent, world)?;
        }
        Ok(())
    }

    /// Plans the nodes and returns the index of the node they were created under.
    fn push(&mut self, node: Planned) -> usize {
        let index = self.nodes.len();
        self.nodes.push(node);
        index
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

    /// The element a body is named after: its blank, then the part the blank carries.
    fn name_of_mesh(&mut self, mesh: &Mesh) -> Option<String> {
        let sides = self.sides_of_mesh(mesh)?;
        let found =
            self.names.iter().position(|(used, _, size)| !*used && size.is_some_and(|own| agrees(own, sides)))?;
        if let Some((used, _, _)) = self.names.get_mut(found) {
            *used = true;
        }
        let blank = self.names.get(found).is_some_and(|(_, name, _)| name == BLANK);
        if !blank {
            return self.names.get(found).map(|(_, name, _)| name.clone());
        }
        // Past the blank come its bands, then the part: a banded edge is never a part of its own.
        for (used, name, size) in self.names.iter_mut().skip(found.saturating_add(1)) {
            if *used {
                continue;
            }
            if name == BAND {
                *used = true;
                continue;
            }
            if size.is_some() {
                *used = true;
                return Some(name.clone());
            }
            break;
        }
        self.names.get(found).map(|(_, name, _)| name.clone())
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

/// The class a unit states, when the unit is a board with a position code.
fn unit_class(unit: Option<&Unit>) -> Option<ClassCode> {
    unit.and_then(|unit| unit.position).and_then(|position| position.class())
}

/// A node's world transform: its translation, its turn with any mirror taken out, and whether it
/// draws a reflected surface.
#[derive(Clone, Copy)]
struct Transform {
    at: DVec3,
    turn: DMat3,
    mirrored: bool,
}

/// The world transform a node's matrix states.
fn world_of(node: &Node) -> Transform {
    let matrix = match &node.kind {
        Kind::Group { matrix, .. } | Kind::Instance { matrix, .. } => *matrix,
        Kind::Line { .. } => [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
    };
    let at = DVec3::new(matrix[3], matrix[7], matrix[11]);
    let turn = DMat3::from_cols(
        DVec3::new(matrix[0], matrix[4], matrix[8]),
        DVec3::new(matrix[1], matrix[5], matrix[9]),
        DVec3::new(matrix[2], matrix[6], matrix[10]),
    );
    let mirrored = turn.determinant() < 0.0;
    // With the reflection taken out of the rotation what is left is a proper turn, and the surface
    // carried instead — the pair together still draws the world the file did.
    let turn = if mirrored { DMat3::from_cols(turn.x_axis, turn.y_axis, -turn.z_axis) } else { turn };
    Transform { at, turn, mirrored }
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

/// The same surface with one axis reflected, which is what a mirror instance needs.
fn reflect(mesh: &Mesh) -> Mesh {
    let positions = mesh
        .positions()
        .iter()
        .map(|position| {
            [position[0], position[1], Length::from_micrometres(position[2].micrometres().saturating_neg())]
        })
        .collect();
    let faces = mesh.faces().iter().map(|face| {
        // A reflection turns the surface inside out, so every triangle is wound back the other way.
        let mut face = face.clone();
        face.reverse();
        face
    });
    // The mesh was valid before the reflection and every index still names a vertex, so the only
    // reason this could fail is a mesh the document itself refused on the way in.
    Mesh::new(positions, faces.collect()).unwrap_or_else(|_| mesh.clone())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    const CUBE: &[u8] = include_bytes!("../../tests/fixtures/k3/215.k3");
    const CABINET: &[u8] = include_bytes!("../../tests/fixtures/k3/214.k3");

    fn plan_of(bytes: &[u8]) -> Plan {
        crate::k3::read(bytes).expect("a K3 project").plan().expect("a plan")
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
            69,
            "the file holds 63 groups and 7 panel containers besides the project itself"
        );
        assert_eq!(count(&|node| matches!(node.kind, PlannedKind::Body { .. })), 55, "every placed part");
        assert_eq!(count(&|node| matches!(node.kind, PlannedKind::Guide { .. })), 32, "every guide");
        // A board's unit states its position, and the position names its class: the shelf's is a
        // horizontal panel, the upright's a vertical one, the back's the wall.
        let class_of = |code: u32| Some(ClassCode::from_code(code).expect("a class code"));
        assert_eq!(
            count(&|node| node.class == class_of(101_100)),
            3,
            "the shelf, the top and the bottom are horizontal panels"
        );
        assert_eq!(count(&|node| node.class == class_of(101_000)), 2, "the two uprights");
        assert_eq!(count(&|node| node.class == class_of(101_200)), 2, "the two backs");
        // The product is placed where the file put it, and the panel's unit is inside it.
        // A placement is stated in millimetres at the geometry boundary, where the file states it.
        let at = product.placement.translation();
        assert!(
            (at - DVec3::new(230.0, 456.0, 1438.0)).length() < 1.0e-6,
            "the product stands where the file put it: {at:?}"
        );
    }
}
