//! The nodes a document would create from another program's file.
//!
//! Two containers a workshop's other programs write are read in this crate, and both answer the same
//! question: which objects, in which container, where, with what outline. [`crate::k3`] answers it for
//! a K3-Mebel project and [`crate::basis`] for a Basis-Mebelshchik document, and both answer it in
//! these types rather than in their own, so the shell has one applier: the plan is the whole file's
//! answer, decided before the first node is created, and a command that refuses ends the import
//! instead of leaving a quarter of a kitchen in the scene (K18, ADR 0264).
//!
//! What a reader may not do here: invent. The plan states what the file states — a material by the
//! words and the code the file writes, a thickness in the file's own number, a band on the segment the
//! file names — and it counts what this build does not create, under the words the report prints. The
//! shell is what turns a name into a catalogue record, because the catalogue is the shell's.

use model::{
    BentForm, BooleanOp, ClassCode, Contour, DrillingSpec, EdgeId, Envelope, FaceSide, GrooveSpan, ItemId, Mesh,
    PanelNominalSize, PanelOutline, Placement, ProfileMember,
};
use units::{Degrees, Length};

use crate::k3::Band;

/// One conversion: what a document would create, parents before their children.
#[derive(Clone, Debug)]
pub struct Plan {
    nodes: Vec<Planned>,
    skipped: Skipped,
    kinds: Vec<(String, usize)>,
    refused: Vec<String>,
    banding: Option<u32>,
    connections: Vec<PlannedConnection>,
    corrected_names: usize,
}

impl Plan {
    /// The nodes, in the order a document can create them: a parent always precedes its children.
    pub fn nodes(&self) -> &[Planned] {
        &self.nodes
    }

    /// What the conversion left behind, so a caller can say what it did not carry.
    pub const fn skipped(&self) -> Skipped {
        self.skipped
    }

    /// What a reader left behind by the name of the kind it left, in the order it first met it.
    ///
    /// A document states dozens of object kinds and this build makes objects of a handful of them, so
    /// the count a person reads names the kinds — `1001 dimension frame`, `2004 extrusion` — instead
    /// of one number that says an import was partial without saying what of.
    pub fn kinds(&self) -> &[(String, usize)] {
        &self.kinds
    }

    /// The objects the conversion named and did not create, one sentence each.
    ///
    /// A count says an import was partial; a sentence says which object the shop will not find, by
    /// the name and the id the file itself gives it. A reader that refuses nothing leaves this empty.
    pub fn refused(&self) -> &[String] {
        &self.refused
    }

    /// How many things the conversion left behind, its typed counts and its named kinds together.
    pub fn not_carried(&self) -> usize {
        self.kinds.iter().fold(self.skipped.total(), |sum, (_, count)| sum.saturating_add(*count))
    }

    /// The banding material the file states by its own number, when it states one and states it once.
    ///
    /// It is the file's own number, not a catalogue record: the workshop's map turns it into a band.
    pub const fn banding(&self) -> Option<u32> {
        self.banding
    }

    /// The fastener joints the file states, each naming planned panel nodes by their index (K31).
    pub fn connections(&self) -> &[PlannedConnection] {
        &self.connections
    }

    /// Installs the joints a reader planned over its own panel nodes.
    pub(crate) fn with_connections(mut self, connections: Vec<PlannedConnection>) -> Self {
        self.connections = connections;
        self
    }

    /// How many nodes took a name from their geometry because the source's own name was empty,
    /// machine-like or contradicted the geometry (I8).
    ///
    /// The source string of each is kept beside the node as the `source.name` property, so the
    /// count is what the import report says and the alias keeps the shop's own word.
    pub const fn corrected_names(&self) -> usize {
        self.corrected_names
    }

    /// Records how many source names the reader replaced with a geometry-derived one.
    pub(crate) fn with_corrected_names(mut self, corrected_names: usize) -> Self {
        self.corrected_names = corrected_names;
        self
    }

    /// A plan built by a reader: its nodes, its typed counts, its named kinds and the banding number.
    pub(crate) fn new(
        nodes: Vec<Planned>,
        skipped: Skipped,
        kinds: Vec<(String, usize)>,
        refused: Vec<String>,
        banding: Option<u32>,
    ) -> Self {
        Self { nodes, skipped, kinds, refused, banding, connections: Vec::new(), corrected_names: 0 }
    }
}

/// What a container's subtree holds, counted by geometry, for a name derived from it (I8).
///
/// The counts are taken from the plan's own nodes below the container: boards, placed parts (a mesh,
/// a primitive or a constructive body), drilling lines and guide lines. Nesting is flattened, so a
/// group of groups reports the panels and parts of all of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Contents {
    /// Boards and panels below the container.
    pub panels: usize,
    /// Placed parts below the container.
    pub parts: usize,
    /// Drilling lines below the container.
    pub drillings: usize,
    /// Guide lines below the container.
    pub guides: usize,
}

impl Contents {
    /// Adds another subtree's counts into these.
    pub fn add(&mut self, other: Self) {
        self.panels = self.panels.saturating_add(other.panels);
        self.parts = self.parts.saturating_add(other.parts);
        self.drillings = self.drillings.saturating_add(other.drillings);
        self.guides = self.guides.saturating_add(other.guides);
    }

    /// What one node itself contributes to its container's counts.
    pub fn of(node: &Planned) -> Self {
        match &node.kind {
            PlannedKind::Panel { .. } => Self { panels: 1, ..Self::default() },
            PlannedKind::Body { .. }
            | PlannedKind::Primitive { .. }
            | PlannedKind::Constructive { .. }
            | PlannedKind::Profile { .. } => Self { parts: 1, ..Self::default() },
            PlannedKind::Drilling { .. } => Self { drillings: 1, ..Self::default() },
            PlannedKind::Guide { .. } => Self { guides: 1, ..Self::default() },
            PlannedKind::Product { .. } | PlannedKind::Component => Self::default(),
        }
    }
}

/// The parts of a file the conversion replaced rather than created.
///
/// A board is a panel and not a solid, so the sub-meshes K3 draws around it never become nodes: the
/// panel solid itself, the banded edges glued to its ends, and the bores drilled into one face. The
/// counts are what the shell says in one line, so a shop is told what it did not get instead of
/// meeting a board without its edge banding and guessing why.
///
/// The counters here are the ones both readers share a meaning for; a count that exists in one file
/// format alone travels in [`Plan::kinds`], where its own words say what it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skipped {
    /// The number of boards the file gave as a parametric solid and the conversion made panels of.
    pub panels: usize,
    /// The band strips the file drew beside those boards that name no outline edge this build can
    /// place, and which therefore leave their edge bare.
    pub bands: usize,
    /// The boards whose own cap did not cover the blank, laid down as the box they occupy.
    pub boxed: usize,
    /// The bores drilled into one face of a board and not through it: a cup, a blind hole.
    pub bores: usize,
    /// The nodes of a type this build does not read, kept counts rather than made into objects.
    pub nodes: usize,
    /// The machining records a file nests under a board — a groove, a milling pass — which a panel has
    /// no field for and which are therefore counted and not drawn.
    pub machining: usize,
    /// The file's own milling records: a board's outline is a panel's, but the toolpaths that cut it
    /// are not, so they are counted and not carried.
    pub milling: usize,
    /// The panel containers the conversion could not turn into a panel, which stay as containers
    /// holding whatever parts of them read.
    pub unconverted: usize,
    /// The panels whose part no element list names: a board the shop's element tree holds no entry
    /// for, so the shell's own name is the honest one.
    pub unnamed: usize,
    /// The placed parts (a body or a primitive) whose element no list the file proves gives them:
    /// the columns carry no key to the node, so the shell's own `Part N` is the honest name (K29).
    pub unnamed_parts: usize,
    /// The placed parts drawn as the solid their prototype states (a cylinder or a box) rather than
    /// as a block of meshes, so a shop knows how many parts are the file's parameters and not its own
    /// surface.
    pub solids: usize,
    /// The bodies carried as the primitive their own surface states instead of as a mesh (K15).
    ///
    /// It is a count of what the fit found, not of what was left behind, so it is outside
    /// [`Self::total`]: a box that arrives as a box is carried whole, with sides a maker can type.
    pub primitives: usize,
    /// The mesh symbols of fixing units left behind as joints instead (K31).
    pub symbols: usize,
    /// The prototypes whose surface has no area and became no object (K31).
    pub degenerate: usize,
}

impl Skipped {
    /// How many things the conversion left behind, for one sentence that says the import was partial.
    pub const fn total(&self) -> usize {
        self.bands
            .saturating_add(self.boxed)
            .saturating_add(self.bores)
            .saturating_add(self.nodes)
            .saturating_add(self.machining)
            .saturating_add(self.milling)
            .saturating_add(self.unconverted)
            .saturating_add(self.degenerate)
    }
}

/// A material as a file names it: the words a person reads and the code the base sells it by.
///
/// The two are one field in every document this crate reads — `name\rcode`, as a panel's `Mat` or a
/// component's `Name` writes it — and resolving either to a record is the shell's job, because only
/// the shell holds the catalogue and the render library (§4.6: a file names, a workshop decides).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Material {
    name: String,
    code: Option<String>,
}

impl Material {
    /// The material a file's field states, split at the `\r` between its words and its code.
    ///
    /// A field that states one part states words alone, which is 3 509 of the 3 644 measured parts.
    pub fn of(stated: &str) -> Self {
        match stated.split_once('\r') {
            Some((name, code)) => Self { name: name.trim().to_owned(), code: Some(code.trim().to_owned()) },
            None => Self { name: stated.trim().to_owned(), code: None },
        }
    }

    /// The words a person reads.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The code the base sells it by, when the file states one.
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }
}

/// The end of a board an operation is anchored to.
///
/// A board born as the nominal rectangle names one of its four ends, in the document's own order; a
/// board whose outline is a stored ring names the position of the segment in the ring the outline
/// was built from, in travel order, which is what the shell turns into the segment id the document
/// hands out. Which of the two a file's panel is belongs to the reader, not to the shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlannedEdge {
    /// One of the nominal rectangle's four ends, by its stable id.
    End(EdgeId),
    /// The position of a segment in the ring the outline was built from.
    Segment(usize),
}

/// A band on one end of a board, as the file states it.
///
/// The numbers are the file's own: a width of zero is a file that leaves it out, and the panel's
/// thickness is what it means (K11).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedBand {
    /// The end the band covers.
    pub edge: PlannedEdge,
    /// The band's own thickness.
    pub thickness: Length,
    /// The width the band is cut from, `0` when the file states none.
    pub width: Length,
    /// The band's material as the file names it.
    pub material: Material,
}

/// One fastener joint a file states, as planned panel indices and the surfaces they contribute (K31).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlannedConnection {
    /// The catalogue record the joint is bought as, as the file's own number in package 1.
    pub fastener: ItemId,
    /// The panel whose end carries the run, as its index in [`Plan::nodes`].
    pub host: usize,
    /// The end of the host the run is laid on.
    pub host_edge: EdgeId,
    /// The panel the fastener crosses or bites into, with the face it contributes.
    pub second: Option<(usize, FaceSide)>,
}

/// One node the document should hold.
#[derive(Clone, Debug)]
pub struct Planned {
    /// The byte of the node this was planned from, relative to its file's own geometry section, or
    /// zero when the file states no node for it (a product's own frame). A diagnostic, never a
    /// coordinate.
    pub offset: usize,
    /// What it is created in: the document's root when this is the product.
    pub parent: Option<usize>,
    /// The name the node is created with, or `None` when the shell's geometry fallback names it.
    pub name: Option<String>,
    /// The file's own name for the node when geometry contradicted it (I8), kept as the
    /// `source.name` property the shell writes beside the geometry-derived name.
    pub source_name: Option<String>,
    /// The class the file states, when it states one this build knows.
    pub class: Option<ClassCode>,
    /// Where it stands, relative to the container it is created in.
    pub placement: Placement,
    /// What it is.
    pub kind: PlannedKind,
}

impl Planned {
    /// The name this node is created with: what the file calls it when it states a readable name,
    /// otherwise [`Planned::fallback_name`] (U182).
    pub fn resolved_name(&self, file: &str) -> String {
        match self.name.as_deref().map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => name.to_owned(),
            None => self.fallback_name(file),
        }
    }

    /// The name this node takes when the source named it with no readable name (U182): what its
    /// geometry is and the size that tells two of them apart. The words stay geometric — never a
    /// brand or an appliance guess — and a name the file states is kept because the source named
    /// it. A product or a top-level group with no name answers `file`, the name of the file it
    /// came from.
    pub fn fallback_name(&self, file: &str) -> String {
        // A top-level node with no source name is the document or the solid the file is about, so
        // it takes the file's own name; everything under it takes its geometry's.
        if self.parent.is_none() {
            return file.to_owned();
        }
        self.geometry_name(&Contents::default())
    }

    /// The file's own name for this node when its geometry contradicted it, or `None`.
    pub fn source_name(&self) -> Option<&str> {
        self.source_name.as_deref()
    }

    /// The name this node takes from its own geometry (I8), with the counts of what it holds.
    ///
    /// A panel is its nominal size and thickness, a part the shape its surface states, a guide its
    /// length and a container the counts of the geometry below it ([`Contents`]). No word comes
    /// from a brand or an appliance.
    pub fn geometry_name(&self, contents: &Contents) -> String {
        match &self.kind {
            PlannedKind::Product { .. } => {
                model::naming::product(contents.panels, contents.parts, contents.drillings, contents.guides)
            }
            PlannedKind::Component => {
                model::naming::group(contents.panels, contents.parts, contents.drillings, contents.guides)
            }
            PlannedKind::Panel { size, thickness, .. } => model::naming::panel(*size, *thickness),
            PlannedKind::Body { mesh, .. } => model::naming::mesh(mesh),
            PlannedKind::Primitive { solid } => match solid {
                PlannedSolid::Cuboid { width, depth, height } => {
                    format!("Board {}", model::naming::size3(*width, *depth, *height))
                }
                PlannedSolid::Sphere { radius } => {
                    format!("Sphere Ø{} mm", model::naming::millimetres(model::naming::diameter(*radius)))
                }
                PlannedSolid::Cone { base_radius, height, .. } => format!(
                    "Cone Ø{} × {} mm",
                    model::naming::millimetres(model::naming::diameter(*base_radius)),
                    model::naming::millimetres(*height)
                ),
            },
            PlannedKind::Guide { from, to } => model::naming::guide(*from, *to),
            PlannedKind::Drilling { .. } => "Drilling".to_owned(),
            PlannedKind::Constructive { profile, .. } => {
                let (min, max) = profile.path.bounds_micrometres();
                let width = Length::from_micrometres(max[0].saturating_sub(min[0]));
                let depth = Length::from_micrometres(max[1].saturating_sub(min[1]));
                model::naming::extruded(width, depth, profile.height)
            }
            PlannedKind::Profile { member } => model::naming::profile_member(member),
        }
    }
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
        /// The material the file states for this part, when it states one.
        material: Option<Material>,
    },
    /// A placed part whose own surface is a shape the editor builds from numbers (K15, ADR 0270).
    ///
    /// The reader measures the fit instead of assuming it, and the shell creates the shape with the
    /// command that already builds it, so a plinth or a spacer arrives with three typed sides rather
    /// than a triangle soup. The class is untouched: a shape we can type does not make the file's
    /// object something the classifier recognises (K9).
    Primitive {
        /// The shape and its measured parameters.
        solid: PlannedSolid,
    },
    /// A board: the panel its blank draws, with the holes that go through it and the edges it bands.
    Panel {
        /// The outline the panel is born with: `None` for the nominal rectangle — which is what a
        /// file's plain board is, and how it gets the four ends, the corner treatments and the
        /// trims a rectangle has — or the ring the file drew, anchored at the panel's zero corner.
        outline: Option<PanelOutline>,
        /// The edge bands the file glued to it, each on the end its own strip lies against.
        bands: Vec<Band>,
        /// The bands a file glues to the ends of the board's own outline, each by the end it names.
        outline_bands: Vec<PlannedBand>,
        /// The outline's length and width.
        size: PanelNominalSize,
        /// The board's thickness: the panel is authored by this number and names no catalogue record.
        thickness: Length,
        /// The through holes, each a closed ring in the panel's own frame.
        holes: Vec<Contour>,
        /// The machining the file states, in the order it states it.
        machining: Vec<PlannedMachining>,
        /// The board's material as the file names it, when it names one.
        material: Option<Material>,
        /// The texture direction the file states for the board, when it states one.
        decor_direction: Option<model::DecorDirection>,
        /// The bend the file applies to the panel's developed body, when it states one.
        bend: Option<BentForm>,
    },
    /// A guide line, in the frame of the container it is created in.
    Guide {
        /// The first end.
        from: [f64; 3],
        /// The second end.
        to: [f64; 3],
    },
    /// A drilling line: the point, the axis and the bores a file states, and nothing else.
    ///
    /// A hole in a file is a ray, not a body (I4, the owner's ruling of 2026-12-12): the point and
    /// the axis are a frame, and the diameter and the depth are the bore the panels derive their own
    /// hole from. The frame is the planned node's [`Planned::placement`], so the line stands where the
    /// file draws it and its local `+Z` is the axis.
    Drilling {
        /// The bores, the line's own length and whether the machining is applied.
        spec: DrillingSpec,
        /// The fixing record the line's unit named, when a fixing unit carried it (K31).
        fastener: Option<u32>,
        /// The program's own `DrillMode` as the file states it, when it states one.
        ///
        /// It is kept as a property of the node and never interpreted: I1 could not prove what `1`
        /// and `2` mean (mode 1 holds 16 and 18 mm depths, mode 2 holds 1 mm), and a guess would
        /// change what the shop drills.
        drill_mode: Option<i64>,
    },
    /// A solid body the file states as a history: a profile swept by a height, then cut or joined.
    ///
    /// A `.f3d` states its fitting as a constructive tree — an extrusion per profile and a boolean
    /// step per operation — so the node this becomes carries the whole history at once, with every
    /// step's cutter frozen as the shape the file wrote (I5, ADR 0197).
    Constructive {
        /// The first shape: the profile and the height it is swept by.
        profile: Swept,
        /// The steps applied to it, in the order the file applies them.
        steps: Vec<Step>,
        /// The body's material as the file names it, when it names one.
        material: Option<Material>,
        /// Whether the file mirrors this body, so its vertices were reflected to keep the world.
        mirrored: bool,
    },
    /// A furniture profile linear member: its section swept along a straight or bent guide.
    Profile {
        /// The member the file's numbers describe.
        member: ProfileMember,
    },
}

/// A shape a body's own surface states, in the numbers the command that builds it takes.
///
/// The parameters are the surface's, measured in the document's micrometres: a box's three sides, a
/// ball's radius, a cone's two circles and its height. Each variant is the payload of one creation
/// command, so the shell never guesses which shape a node is from a mesh it no longer holds. What no
/// command builds — a cylinder, a torus — is no variant here, and a body that is one stays the mesh
/// it is (`plan/debt.md`, `[import]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlannedSolid {
    /// A box, its base corner on the node's placement (`object.cuboid.create`).
    Cuboid {
        /// The extent along the node's local `+X`.
        width: Length,
        /// The extent along the node's local `+Y`.
        depth: Length,
        /// The extent along the node's local `+Z`, which is the extrusion's height.
        height: Length,
    },
    /// A ball, its centre on the node's placement (`object.primitive.create`).
    Sphere {
        /// The radius in every direction.
        radius: Length,
    },
    /// A cone or a truncated cone, standing on its base circle at the node's placement.
    Cone {
        /// The radius of the base circle, on the node's local `z = 0`.
        base_radius: Length,
        /// The radius of the top circle, zero for a sharp cone.
        top_radius: Length,
        /// The distance from the base circle to the top along the local `+Z`.
        height: Length,
    },
}

/// One panel operation a file states, recognised from its geometry and named as our own record.
///
/// A Basis `Cut` is a section carried along a run, and the program calls every one of them «паз».
/// Our model keeps the operations apart, so the reader decides which one the geometry is (I6): a
/// section that opens at the run line is a slot cut into an end, one that is closed to it and opens
/// at a face is a channel cut into that face, and a full-thickness wedge standing on the line is an
/// end mitre. A shape that is none of them is counted and named, never guessed.
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedMachining {
    /// A slot cut into one end of the board: a `Groove` on that end.
    EndGroove {
        /// The end it opens at.
        edge: PlannedEdge,
        /// How wide the slot is across the board's thickness.
        width: Length,
        /// How far the slot reaches in from the end face.
        depth: Length,
        /// How far the slot's near side sits from face B.
        offset: Length,
        /// How much of the end the slot runs along.
        span: GrooveSpan,
    },
    /// A channel cut into one face, away from the line it runs along: a blind cutout of the band.
    FaceChannel {
        /// The band the section sweeps, in the panel's own frame.
        ring: Contour,
        /// How deep the channel reaches into the board from the face it opens at.
        depth: Length,
        /// The face it opens at.
        side: FaceSide,
    },
    /// An end mitre whose face A is set back: an end bevel of `angle` on that end.
    EndBevel {
        /// The end face that tilts.
        edge: PlannedEdge,
        /// The tilt across the thickness.
        angle: Degrees,
    },
}

/// One profile swept by one height: the shape a file's extrusion states.
///
/// The rings are in the shape's own frame and are the file's own numbers: an outer ring, and the
/// holes it leaves. A negative thickness is the other side of the plane, and the caller has already
/// moved the frame so the solid stands where the file drew it, so `height` here is always positive.
#[derive(Clone, Debug)]
pub struct Swept {
    /// The outer ring, as the file draws it.
    pub path: Contour,
    /// The holes the profile leaves, each a closed ring inside the outer one.
    pub holes: Vec<Contour>,
    /// The height the profile is swept by, along the shape's own `+Z`.
    pub height: Length,
}

/// One step of a constructive body's history, as a file states it.
#[derive(Clone, Debug)]
pub struct Step {
    /// The operation the step applies.
    pub op: BooleanOp,
    /// The cutter's name, as the file names it.
    pub name: String,
    /// The cutter's placement in the frame of the body it cuts.
    pub placement: Placement,
    /// The shape it cuts with.
    pub shape: StepShape,
}

/// The shape one step cuts with: a profile the file sweeps, or a surface the reader baked.
#[derive(Clone, Debug)]
pub enum StepShape {
    /// A swept profile the document stores as a feature.
    Swept(Swept),
    /// A baked surface: a revolution this document has no feature for, so it is triangles.
    Mesh(Mesh),
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use model::{Contour, ContourSegment, Envelope, Mesh, PanelNominalSize, Placement};

    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    fn planned(name: Option<&str>, parent: Option<usize>, kind: PlannedKind) -> Planned {
        Planned {
            offset: 0,
            parent,
            name: name.map(str::to_owned),
            source_name: None,
            class: None,
            placement: Placement::IDENTITY,
            kind,
        }
    }

    /// A mesh of one triangle with three different sides: no box, ball, cylinder or cone fits it.
    fn irregular_mesh() -> Mesh {
        Mesh::new(vec![[mm(0), mm(0), mm(0)], [mm(300), mm(0), mm(0)], [mm(0), mm(200), mm(0)]], vec![vec![0, 1, 2]])
            .expect("a mesh")
    }

    #[test]
    fn an_unnamed_panel_a_profile_and_a_mesh_take_readable_names_while_a_named_node_keeps_its_own() {
        // U182: the shell's fallback names come from what the geometry is, never a `Part N` index
        // and never an invented brand or appliance; a name the source states is kept.
        let size = PanelNominalSize::new(mm(600), mm(400)).expect("a size");
        let panel = planned(
            None,
            Some(0),
            PlannedKind::Panel {
                outline: None,
                bands: Vec::new(),
                outline_bands: Vec::new(),
                size,
                thickness: mm(18),
                holes: Vec::new(),
                machining: Vec::new(),
                material: None,
                decor_direction: None,
                bend: None,
            },
        );
        assert_eq!(panel.fallback_name("kitchen.k3"), "Panel 600 × 400 × 18 mm");

        let profile = planned(None, Some(0), PlannedKind::Guide { from: [0.0; 3], to: [300.0, 400.0, 0.0] });
        assert_eq!(profile.fallback_name("kitchen.k3"), "Profile 500 mm");

        let mesh =
            planned(None, Some(0), PlannedKind::Body { mesh: irregular_mesh(), mirrored: false, material: None });
        assert_eq!(mesh.fallback_name("kitchen.k3"), "Mesh 300 × 200 × 0 mm");

        let boxed = planned(
            None,
            Some(0),
            PlannedKind::Primitive { solid: PlannedSolid::Cuboid { width: mm(600), depth: mm(400), height: mm(18) } },
        );
        assert_eq!(boxed.fallback_name("kitchen.k3"), "Board 600 × 400 × 18 mm");

        let named = planned(
            Some("Холодильник"),
            Some(0),
            PlannedKind::Body { mesh: irregular_mesh(), mirrored: false, material: None },
        );
        assert_eq!(named.resolved_name("kitchen.k3"), "Холодильник", "the source's own name is kept");

        let product = planned(
            None,
            None,
            PlannedKind::Product { envelope: Envelope::new(mm(600), mm(560), mm(720)).expect("a box") },
        );
        assert_eq!(product.fallback_name("kitchen.k3"), "kitchen.k3", "a product is named after the file");
    }

    #[test]
    fn an_unnamed_extrusion_names_its_profile_and_height() {
        let contour = Contour::new(vec![
            ContourSegment::line([mm(0), mm(0)], [mm(500), mm(0)]).expect("a line"),
            ContourSegment::line([mm(500), mm(0)], [mm(500), mm(300)]).expect("a line"),
            ContourSegment::line([mm(500), mm(300)], [mm(0), mm(300)]).expect("a line"),
            ContourSegment::line([mm(0), mm(300)], [mm(0), mm(0)]).expect("a line"),
        ])
        .expect("a ring");
        let swept = Swept { path: contour, holes: Vec::new(), height: mm(18) };
        let node = planned(
            None,
            Some(0),
            PlannedKind::Constructive { profile: swept, steps: Vec::new(), material: None, mirrored: false },
        );
        assert_eq!(node.fallback_name("part.f3d"), "Profile 500 × 300 × 18 mm");
    }
}
