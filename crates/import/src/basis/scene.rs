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
//! - **a `10000` is a body too**, because its blob is the same multi-material mesh a component's is.
//!
//! What this build cannot reproduce is counted and named, never used to refuse the file: the owner's
//! ruling of 2026-12-13 makes the content the rule (`plan/notes/I2.md`). A constructive body is I5's
//! work, a drill cylinder I4's, a cut I6's; a bent panel and a panel with no board are named because
//! no later task will invent them, and neither is flattened into a shape it is not.
//!
//! The file's stated type (`FileType`) is never consulted: the same program writes scenes, hardware
//! documents and fragments in one container, and the import follows what a document holds.

use std::collections::HashMap;

use std::f64::consts::FRAC_1_SQRT_2;

use geom::{DQuat, DVec3};
use model::{PanelNominalSize, PanelOutline, Placement};
use units::Length;

use crate::basis::contour::{self, Record};
use crate::basis::{Document, Node, malformed, mesh};
use crate::error::ImportError;
use crate::plan::{Material, Plan, Planned, PlannedKind, RingBand, Skipped};

/// The object kinds this module reads, as the file numbers them.
const K_CONTAINERS: &[i32] = &[1005, 4001, 4004, 10001];
const K_PANEL: i32 = 4002;
const K_INSTANCE: i32 = 3001;
const K_MESH_BODY: i32 = 10000;

/// The words a skipped kind is reported by, in the importer's own language.
///
/// The number stays in front, because it is what a person greps their file for; the words are what
/// makes the report readable without the domain file open beside it.
const KINDS: &[(i32, &str)] = &[
    (1001, "dimension frame"),
    (1004, "boolean"),
    (2001, "sweep"),
    (2002, "revolution"),
    (2004, "extrusion"),
    (3000, "drill body"),
    (4006, "cutout"),
    (6000, "marker"),
    (8001, "line"),
    (8002, "circle"),
    (8100, "contour set"),
    (9000, "annotation"),
];

/// How deep the tree may nest before the walk refuses it, so a hostile file cannot exhaust the stack.
const MAX_DEPTH: usize = 64;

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
            for root in objects(model) {
                builder.walk(root, None, 0)?;
            }
        }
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
    nodes: Vec<Planned>,
    kinds: Vec<(String, usize)>,
    refused: Vec<String>,
    skipped: Skipped,
}

impl<'a> Builder<'a> {
    /// Plans one object and, for a container, its children.
    fn walk(&mut self, node: &'a Node, parent: Option<usize>, depth: usize) -> Result<(), ImportError> {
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
        let placement = self.placement(node)?;
        // The file's up axis becomes the document's here and only here: a root's placement is the
        // world, and everything under it is stated in its parent's axes already.
        let placement = match parent {
            None => turn(placement),
            Some(_) => placement,
        };
        let name = node.text("Name").map(|name| name.trim().to_owned()).filter(|name| !name.is_empty());
        if K_CONTAINERS.contains(&kind) {
            let index = self.push(Planned {
                offset: node.at(),
                parent,
                name,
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
                self.walk(child, Some(index), depth.saturating_add(1))?;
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
                        class: None,
                        placement: panel.placement,
                        kind: panel.kind,
                    });
                }
                Ok(())
            }
            K_INSTANCE => self.instance(node, parent, placement, name),
            K_MESH_BODY => self.body(node, parent, placement, name, node.blob("TriData")),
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
        if node.flag("Bent") == Some(true) || node.child("BentContour").is_some() {
            // A bent board is a shape this document has no field for, and flattening it would be a
            // lie about what the shop must cut: the shape is named and not made (I1's question).
            self.count("bent panel");
            self.refuse("a bent panel", node);
            return Ok(None);
        }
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
        let Some((outline, holes)) = self.rings_of(&records, &rings) else {
            self.count("panel with no outline");
            return Ok(None);
        };
        let shift = outline.shift;
        let ring = contour::ring_contour(&records, &outline.ring, shift, self.block)?;
        let size = PanelNominalSize::new(
            micrometres(outline.bounds[2] - outline.bounds[0], self.block)?,
            micrometres(outline.bounds[3] - outline.bounds[1], self.block)?,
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
        let bands = self.bands(node, &outline.ring);
        let material = node.text("Mat").map(Material::of).filter(|material| !material.name().is_empty());
        Ok(Some(PlannedPanel {
            placement: anchored(placement, [outline.bounds[0], outline.bounds[1]]),
            kind: PlannedKind::Panel {
                outline: PanelOutline::Contour { contour: ring },
                bands: Vec::new(),
                ring_bands: bands,
                size,
                thickness,
                holes: carried,
                material,
            },
        }))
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

    /// The bands the file glues to the panel's segments, each on the segment its `Elem` names.
    ///
    /// `Elem` is an index into the contour's own record list, which is not the ring's travel order:
    /// the records of 51 of 252 measured panels are stored out of order and 30 of those carry bands,
    /// so the index is mapped onto the ring instead of taken as a position in it.
    fn bands(&mut self, node: &Node, ring: &[usize]) -> Vec<RingBand> {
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
            let thickness = butt.number("Thick").and_then(length).unwrap_or(Length::ZERO);
            let width = butt.number("Width").and_then(length).unwrap_or(Length::ZERO);
            out.push(RingBand { segment: seat, thickness, width, material });
        }
        out
    }

    /// A `3001`: one body per part of the component the instance names.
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
        let blob = component.blob("TriData");
        self.body(node, parent, placement, name, blob)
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
                class: None,
                placement,
                kind: PlannedKind::Body { mesh: part.mesh, mirrored: false, material },
            });
        }
        Ok(())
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
    use crate::basis::fixtures::{ContourRecord, MeshPart, blob, contour, object, raw, real, text, tridata, zlib};
    use crate::plan::PlannedKind;
    use model::ContourSegment;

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
        "Header",
        "Version",
        "Thumbnail",
        "FileType",
        "Article",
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

    /// A `3001` instance of the component `component`, placed at `placed`.
    fn instance(name: &str, component: i32, placed: [f64; 7]) -> Vec<u8> {
        node(3001, name, Some(placed), &[fixtures::int(at("FastID"), component)])
    }

    /// A `FurnList` component of `fast_id`, carrying `blob` as its mesh.
    fn component(fast_id: i32, name: &str, mesh: Vec<u8>) -> Vec<u8> {
        object(at("Obj"), &[fixtures::int(at("FastID"), fast_id), text(at("Name"), name), blob(at("TriData"), &mesh)])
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

        let PlannedKind::Panel { outline, ring_bands, size, thickness, holes, material, .. } = &nodes[1].kind else {
            panic!("the board is a panel, not a {:?}", nodes[1].kind);
        };
        assert_eq!(nodes[1].parent, Some(0), "the panel lives in the block");
        assert_eq!(*thickness, Length::from_millimetres(18).expect("18 mm"));
        assert_eq!(size.length(), Length::from_millimetres(528).expect("528 mm"));
        assert_eq!(size.width(), Length::from_millimetres(546).expect("546 mm"));
        assert_eq!(material.as_ref().map(|m| m.name()), Some("ДСП 18"));
        assert_eq!(material.as_ref().and_then(|m| m.code()), Some("ДСП 18"));
        assert_eq!(holes.len(), 1, "the circle is a hole through the board");
        assert_eq!(ring_bands.len(), 1, "the band is on the segment its Elem names");
        assert_eq!(ring_bands[0].segment, 0);
        assert_eq!(ring_bands[0].material.name(), "ПВХ 08/23");
        assert_eq!(ring_bands[0].thickness, Length::from_millimetres_f64(0.8).expect("a band"));
        // The outline owns the panel's zero corner and the placement moved onto it, so the board's
        // world corner is where the file drew it: the block's `(10, 20, 30)` plus the panel's own
        // `(18, -6, 0)`, which is the corner the file drew its contour at.
        let PanelOutline::Contour { contour } = outline else { panic!("the file states a contour") };
        let (low, high) = contour.bounds_micrometres();
        assert_eq!(low, [0, 0]);
        assert_eq!(high, [528_000, 546_000]);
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
    fn a_bent_panel_and_a_panel_of_no_board_are_named_and_never_flattened() {
        let bent =
            panel("Гнутая", 16.0, "ДВП\r1", &rectangle(0.0, 0.0, 100.0, 50.0), &[fixtures::flag(at("Bent"), true)]);
        let nothing = panel("Без доски", 0.0, "ДСП", &rectangle(0.0, 0.0, 100.0, 50.0), &[]);
        let document = document(1, &[bent, nothing], &[]);
        let plan = document.plan().expect("the document plans");
        assert!(plan.nodes().is_empty(), "neither board becomes a panel");
        let kinds: Vec<(&str, usize)> = plan.kinds().iter().map(|(name, count)| (name.as_str(), *count)).collect();
        assert_eq!(kinds, [("bent panel", 1), ("panel with no board", 1)]);
        assert_eq!(plan.not_carried(), 2);
        // The count says an import was partial; the sentence says which board the shop will not find.
        assert_eq!(
            plan.refused(),
            ["a bent panel `Гнутая`", "a panel of no board `Без доски`"],
            "each board is named by its own name"
        );
    }

    #[test]
    fn a_kind_this_build_does_not_make_an_object_of_is_counted_under_its_own_words() {
        let frame = node(1001, "Линия стыка", None, &[]);
        let drill = node(3000, "Сверло", None, &[]);
        let text = node(9000, "Размер", None, &[]);
        let document = document(1, &[frame.clone(), drill, text, frame], &[]);
        let plan = document.plan().expect("the document plans");
        assert!(plan.nodes().is_empty());
        let kinds: Vec<(&str, usize)> = plan.kinds().iter().map(|(name, count)| (name.as_str(), *count)).collect();
        assert_eq!(kinds, [("1001 dimension frame", 2), ("3000 drill body", 1), ("9000 annotation", 1)]);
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
        let PlannedKind::Panel { ring_bands, .. } = &plan.nodes().first().expect("a panel").kind else {
            panic!("the board is a panel");
        };
        assert_eq!(ring_bands.first().map(|band| band.segment), Some(2));
    }

    #[test]
    fn an_arc_and_a_circle_keep_their_shape_in_the_ring() {
        // A board with one rounded corner and a round hole: the ring is not a polygon, and a
        // converter that flattened the arc would draw a shape the shop must cut again.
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
        let PlannedKind::Panel { outline, holes, .. } = &plan.nodes().first().expect("a panel").kind else {
            panic!("the board is a panel");
        };
        let PanelOutline::Contour { contour } = outline else { panic!("the file states a contour") };
        assert_eq!(contour.segments().count(), 5, "four sides and one rounded corner");
        assert!(contour.segments().any(ContourSegment::is_arc), "the corner stays an arc");
        assert_eq!(holes.len(), 1, "the circle is a hole");
        assert!(holes[0].segments().all(ContourSegment::is_arc), "a circle is one arc");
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
