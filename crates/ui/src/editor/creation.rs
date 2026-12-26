//! Creation: the armed container, the frame tool and the five `create` commands.
//!
//! Every creation lands in the container armed here, or at the scene root when nothing is armed
//! (ADR 0056). A product frame is drawn: the frame cell arms the sketch's own rectangle tool, whose
//! figure fixes the base, and the height pulled from it becomes one `product.create` (ADR 0101). A
//! solid body is a profile drawn in the sketch and swept on Z (ADR 0138), and a sphere is the circle
//! drawn in the sketch whose centre and radius become its parameters (ADR 0139), so none of them waits
//! for a bare work-plane click. A create command's node becomes the selection.
//!
//! Refuses an arm for the root or for a node that cannot own children, and a panel creation without a
//! panel material in the catalogue; each reason is a sentence for the user. An arm whose container
//! left the document is dropped by `retain_creation_parent`.
//!
//! Changes when: a creation tool, its command or the rule that places it changes.

use engine::node_cmds::ASSEMBLY_CREATE_ID;
use engine::object_cmds::{OBJECT_PRIMITIVE_CREATE_ID, OBJECT_PRIMITIVE_REPLACE_ID, ObjectPrimitiveReplace};
use engine::panel_cmds::CREATE_ID as PANEL_CREATE_ID;
use engine::product_cmds::{PRODUCT_CREATE_ID, ProductCreate};
use engine::profile_cmds::{OBJECT_PROFILE_CREATE_ID, ObjectProfileCreate};

use engine::scene_cmds::{CAMERA_CREATE_ID, LIGHT_CREATE_ID};
use engine::{
    AssemblyCreate, CameraCreate, EditScope, LightCreate, OBJECT_PLINTH_CREATE_ID, ObjectPlinthCreate,
    ObjectPrimitiveCreate, PanelCreate, Session,
};
use model::{
    AreaShape, BentForm, CameraProjection, ClassCode, EdgeBevel, Envelope, Id, ItemId, LightKind, LightNode, LightSize,
    PanelNominalSize, PanelOutline, PanelType, Path, Placement, PlinthKind, PlinthSource, PrimitiveShape, ProfileEnds,
    ProfileGuide, Project, SectionPlacement,
};
use text::{Lang, Message};
use units::Length;

use super::Editor;
use crate::box_tool::{BoxDraft, BoxDraftError};
use crate::command::{dispatch, dispatch_in, json};
use crate::product_card::ProductDraft;
use crate::target::creation_target;

/// What a created part is cut to: the outline it is born with, its end bevels and its end trims.
///
/// One value because the three are one measure of one click: a fill reads them off the plan beside
/// the size and the placement, and a creation that carried them apart would let a ghost and a part
/// disagree about a bevel or a lap (ADR 0107, ADR 0240).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelShape {
    /// The standard type the part is born as; a shelf when the caller names none (U139).
    pub kind: PanelType,
    /// The outline the part is born with; `None` keeps the plain rectangle.
    pub outline: Option<PanelOutline>,
    /// The end bevels a shaped fill measured, one per outline edge.
    pub bevels: Vec<EdgeBevel>,
    /// The end trims a front was laid with, one per nominal edge.
    pub trims: model::PanelTrims,
    /// The bend operation the board is born with, for a bent construction method.
    pub bend: Option<BentForm>,
}

impl Editor {
    /// The container armed to receive the next created nodes, if any.
    pub fn creation_parent(&self) -> Option<Id> {
        self.creation_parent
    }

    /// Arms `parent` to receive the next created nodes.
    ///
    /// The scene root is the default and cannot be armed, because clearing the arm would return to
    /// the same place; a node that cannot own children cannot be armed either. Returns whether the
    /// arm took.
    pub fn arm_creation(&mut self, project: &Project, parent: Id) -> bool {
        if parent == project.root().id() || !project.is_container(parent) {
            return false;
        }
        self.creation_parent = Some(parent);
        true
    }

    /// Drops the arm; the next creation lands at the scene root again.
    pub fn clear_creation_parent(&mut self) {
        self.creation_parent = None;
    }

    /// Opens a product as the session's working product and arms it for the next creation.
    ///
    /// Opening is a session view operation, never a document edit (ADR 0098); the arm is the
    /// editor's own view state, so the next panel, assembly or fitting lands inside the product
    /// without another gesture. Returns whether the id was a product at all.
    pub fn open_product(&mut self, session: &mut Session, id: Id) -> bool {
        if !session.open_product(id) {
            return false;
        }
        self.arm_creation(session.project(), id);
        true
    }

    /// Leaves the open product and drops the arm, so nothing is armed to receive a part.
    ///
    /// Closing when no frame is open is a no-op, so a stale menu row or a direct action cannot
    /// drop an armed tool outside the level it would leave (U254).
    pub fn close_product(&mut self, session: &mut Session) {
        if session.active_product().is_none() {
            return;
        }
        session.close_product();
        self.clear_creation_parent();
        self.cancel_fill();
        self.cancel_void();
    }

    /// Drops an arm whose container no longer exists.
    ///
    /// Deleting the container, deleting an ancestor, or undoing the container's creation all take
    /// the armed id out of the document; the editor must not keep pointing at a dead node.
    pub fn retain_creation_parent(&mut self, project: &Project) {
        let root = project.root().id();
        if self.creation_parent.is_some_and(|id| id == root || !project.is_container(id)) {
            self.creation_parent = None;
        }
    }

    /// The container every creation tool lands in: the armed one while it exists, else the root.
    pub fn creation_target(&self, project: &Project) -> Id {
        creation_target(project, self.creation_parent)
    }

    /// The armed container's name, for the strip chip; `None` when nothing is armed.
    pub fn creation_parent_name<'a>(&self, project: &'a Project) -> Option<&'a str> {
        let armed = self.creation_parent?;
        if armed == project.root().id() || !project.is_container(armed) {
            return None;
        }
        project.container(armed).map(|container| container.name())
    }

    /// Dispatches `panel.create` for a part of exactly this size, placement and class.
    ///
    /// The empty-space tool measures the void and hands the answer here, so the panel that is
    /// created is exactly the ghost the maker saw; the class travels with the same command, so the
    /// click is one undo entry rather than a create followed by an assignment. The material stays
    /// the catalogue's first, as it is for every created panel.
    ///
    /// The outline is what the part is born with: a ring makes it a contour panel (ADR 0042), a
    /// rectangle may carry the corner cuts the fill tool classified, and `None` keeps the plain
    /// rectangle. A shelf in a splayed niche takes the trapezoid it was measured against that way
    /// (ADR 0099). The bevels travel in the same command as the outline, so a board cut to meet a
    /// leaned wall is one part and one undo entry too (ADR 0107, ADR 0108).
    ///
    /// The created part becomes the selection and is returned, so a caller that drew it can name the
    /// node it just cut without reading the selection back.
    ///
    /// The interface's own rule is asked here, before the command: a part is offered only inside the
    /// open piece (ADR 0098). The command itself writes wherever its parameters name, because a
    /// caller that is not a person has no open piece to speak of (ADR 0226).
    #[allow(clippy::too_many_arguments)]
    pub fn create_panel_sized(
        &mut self,
        session: &mut Session,
        parent: Id,
        name: String,
        nominal_size: PanelNominalSize,
        shape: PanelShape,
        placement: Placement,
        class: Option<ClassCode>,
    ) -> Result<Id, String> {
        engine::allow_creation(session.project(), parent, session.active_product())
            .map_err(|refusal| refusal.to_string())?;
        let material = Self::panel_material(session)?;
        let edge_band = session.default_panel_edge().map(|edge| edge.id);
        let finish = session.default_panel_finish();
        let name = Self::free_name(session, parent, &name);
        let params = json(&PanelCreate {
            parent,
            name,
            nominal_size,
            material,
            kind: shape.kind,
            placement,
            class,
            outline: shape.outline,
            bevels: shape.bevels,
            trims: shape.trims,
            bend: shape.bend,
            edge_band,
            finish,
        })?;
        let outcome = dispatch(session, PANEL_CREATE_ID, &params)?;
        let created = outcome.created_id();
        self.select_created(created);
        created.ok_or_else(|| "the panel command created no node".to_owned())
    }

    /// Arms the existing Panel tool to create the next part in `parent` (U262).
    ///
    /// The open frame/group menu uses the same empty-space fill arm the ribbon's Panel cell uses:
    /// the tool card offers the class and build, the next click measures the void and writes one
    /// `panel.create` inside `parent`. Nothing is written and no undo entry is made by arming.
    pub fn arm_panel_creation(&mut self, session: &Session, parent: Id, lang: Lang) -> Result<(), String> {
        engine::allow_creation(session.project(), parent, session.active_product())
            .map_err(|refusal| refusal.message().text(lang).to_owned())?;
        let build = self.panel_build();
        let previous = self.creation_parent;
        self.arm_creation(session.project(), parent);
        if let Err(error) = self.arm_fill(session, build.class, build.mode, lang) {
            self.creation_parent = previous;
            return Err(error);
        }
        Ok(())
    }

    /// A default name no sibling already carries: the word, then its number (X63).
    ///
    /// The creation paths here name a node after what it is — a sphere, a panel, a camera — and a
    /// scene of five identical spheres would otherwise hold five rows with one name. The number is
    /// read from the document as it stands, so a rename or a delete leaves the rest untouched.
    pub(super) fn free_name(session: &Session, parent: Id, base: &str) -> String {
        session.project().unique_child_name(parent, base)
    }

    /// The material every created panel takes: the scene's configured board, or the first board in
    /// catalogue id order when the scene selects none or its record went stale (U225, ADR 0391).
    fn panel_material(session: &Session) -> Result<ItemId, String> {
        session
            .default_panel_board()
            .map(|material| material.id)
            .ok_or_else(|| "Add a panel material to the catalogue first.".to_owned())
    }

    /// Creates the product frame the card describes and opens it, in one user action.
    ///
    /// The command is `product.create`, and the session opens the frame it makes in the same act
    /// (ADR 0100, X112), so this method arms and selects it and nothing here opens a product. The
    /// frame lands at the deterministic product placement — the origin in an empty scene, else
    /// beside the nearest piece and clear of every envelope — and the container is armed, so the
    /// next part is born inside it without another gesture. A frame is a top-level piece, so its
    /// parent is the scene root.
    pub fn create_product(&mut self, session: &mut Session, draft: ProductDraft, lang: Lang) -> Result<(), String> {
        let project = session.project();
        let root = project.root().id();
        let placement = project.product_placement(draft.envelope.clone());
        let base = draft.class.label().map(|label| label.text(lang)).unwrap_or(Message::CmdCreateProduct.text(lang));
        let name = project.unique_child_name(root, base);
        let params =
            json(&ProductCreate { parent: root, name, class: Some(draft.class), envelope: draft.envelope, placement })?;
        let outcome = dispatch(session, PRODUCT_CREATE_ID, &params)?;
        let Some(id) = outcome.created_id() else {
            return Ok(());
        };
        self.arm_creation(session.project(), id);
        self.selection.replace(id);
        self.initialized = true;
        Ok(())
    }

    /// Dispatches `assembly.create`.
    pub(super) fn create_assembly(&mut self, session: &mut Session, parent: Id) -> Result<(), String> {
        let name = Self::free_name(session, parent, "Assembly");
        let params = json(&AssemblyCreate { parent, name, placement: Placement::IDENTITY })?;
        let outcome = dispatch(session, ASSEMBLY_CREATE_ID, &params)?;
        self.select_created(outcome.created_id());
        Ok(())
    }

    /// Drops every pointer mode a creation tool replaces.
    pub(super) fn leave_pointer_modes(&mut self) {
        self.mesh_edit = None;
        self.contour_edit = None;
        self.drawing = None;
        self.fill = None;
        self.insert = None;
        self.contact = None;
        self.measure = None;
        self.dimension = None;
        self.points = None;
        self.drilling = None;
        // The niche is a measurement of a mode that no longer owns the pointer, so the value goes
        // with the arm: a report row never names a space the pointer left (ADR 0118).
        self.void_armed = false;
        self.void.clear();
        // The area under the pointer belongs to the pull that armed it, so a mode that no longer
        // owns the pointer drops the highlighted face too (G4).
        self.area_pull = None;
        self.area.clear();
        self.box_draft = None;
        self.boolean = None;
        self.sweep = None;
        self.loft = None;
        self.array = None;
    }

    /// The base being pulled, once the sketch has drawn it.
    ///
    /// The draft exists only after a figure fixed the base, so a frame is never waiting for a click of
    /// its own: the rectangle and the ring are the sketch's (N19, ADR 0101, ADR 0159).
    pub fn box_draft(&self) -> Option<&BoxDraft> {
        self.box_draft.as_ref()
    }

    /// Sets the height the box pull shows.
    pub fn pull_box_height(&mut self, height: Length) -> Result<(), BoxDraftError> {
        self.box_draft.as_mut().ok_or(BoxDraftError::NotStarted)?.set_height(height)
    }

    /// Drops a box draft without creating anything.
    pub fn cancel_box(&mut self) {
        self.box_draft = None;
    }

    /// Creates the frame the draft describes through one command.
    ///
    /// `placement` is the work plane's *world* frame with its origin on the base rectangle's minimum
    /// corner, so the frame's own zero is that corner; the command stores the placement relative to
    /// the root. The frame goes to `product.create` with the placeholder class, exactly as the card's
    /// create does, and is opened for its parts (ADR 0098, ADR 0101). The whole gesture is one undo
    /// entry.
    pub fn commit_box(&mut self, session: &mut Session, placement: Placement, lang: Lang) -> Result<Id, String> {
        let Some(draft) = self.box_draft.clone() else {
            return Err(BoxDraftError::NotStarted.to_string());
        };
        // A rectangle base and a drawn ring both arrive as one envelope, so the command never learns
        // which method drew the frame (ADR 0101, ADR 0159).
        let envelope = draft.envelope().map_err(|error| error.to_string())?;
        // A frame is a top-level piece: its parent is the root whatever container is armed.
        let parent = session.project().root().id();
        let placement = session.project().placement_in_parent(parent, placement).map_err(|error| error.to_string())?;
        self.create_drawn_product(session, parent, envelope, placement, lang)?;
        self.box_draft = None;
        self.selection.primary().ok_or_else(|| "The box command created no node.".to_owned())
    }

    /// Dispatches `product.create` for a frame drawn in the viewport, then opens it.
    ///
    /// The class is the registry's general-product placeholder, because a drawn gesture names no
    /// type; the card is the entry that does. The name is that class's label in the current
    /// language, the same name the card gives when its class is left alone, so the card and the
    /// gesture produce the same document. The command opens the frame it makes, in the same act
    /// (ADR 0100, X112), as it does from the card.
    fn create_drawn_product(
        &mut self,
        session: &mut Session,
        parent: Id,
        envelope: Envelope,
        placement: Placement,
        lang: Lang,
    ) -> Result<(), String> {
        let class = ProductCreate::PLACEHOLDER_CLASS;
        let name = class.label().map_or_else(|| Message::CmdCreateProduct.text(lang), |label| label.text(lang));
        let params = json(&ProductCreate { parent, name: name.to_owned(), class: Some(class), envelope, placement })?;
        let outcome = dispatch(session, PRODUCT_CREATE_ID, &params)?;
        let Some(id) = outcome.created_id() else {
            return Ok(());
        };
        self.arm_creation(session.project(), id);
        self.selection.replace(id);
        self.initialized = true;
        Ok(())
    }

    /// Dispatches `object.primitive.create` for one validated primitive at `placement`.
    ///
    /// The drawn sphere's and cone's commit is the caller: the click that placed a primitive by one
    /// gesture retired with the arm, because both shapes are drawn and not placed (ADR 0139, 0141).
    /// `scope` is the open gesture a cone's create belongs to; a sphere passes `None` and is its own
    /// undo entry.
    pub(super) fn create_primitive_node(
        &mut self,
        session: &mut Session,
        parent: Id,
        primitive: PrimitiveShape,
        placement: Placement,
        scope: Option<EditScope>,
    ) -> Result<Id, String> {
        let name = Self::free_name(session, parent, primitive.kind().label());
        let params = json(&ObjectPrimitiveCreate { parent, name, primitive, placement })?;
        let outcome = dispatch_in(scope, session, OBJECT_PRIMITIVE_CREATE_ID, &params)?;
        let created = outcome.created_id();
        self.select_created(created);
        created.ok_or_else(|| "The primitive command created no node.".to_owned())
    }

    /// Writes a primitive's parameters, in the open scope a gesture created it in.
    ///
    /// The cone's pull is the caller: the node entered the document in the scope, so the ✓ replaces
    /// its numbers in the same entry and its ✕ takes the node back (ADR 0141).
    pub fn replace_primitive_in(
        &mut self,
        scope: Option<EditScope>,
        session: &mut Session,
        object: Id,
        primitive: PrimitiveShape,
    ) -> Result<(), String> {
        let params = json(&ObjectPrimitiveReplace { object, primitive })?;
        dispatch_in(scope, session, OBJECT_PRIMITIVE_REPLACE_ID, &params).map(|_| ())
    }

    /// Dispatches `camera.create`.
    pub(super) fn create_camera(&mut self, session: &mut Session, parent: Id) -> Result<(), String> {
        let params = json(&CameraCreate {
            parent,
            name: Self::free_name(session, parent, "Camera"),
            placement: Placement::IDENTITY,
            projection: CameraProjection::DEFAULT,
            look_at: None,
        })?;
        let outcome = dispatch(session, CAMERA_CREATE_ID, &params)?;
        self.select_created(outcome.created_id());
        Ok(())
    }

    /// Dispatches `light.create` with a sun light.
    pub(super) fn create_light(&mut self, session: &mut Session, parent: Id) -> Result<(), String> {
        let params = json(&LightCreate {
            parent,
            name: Self::free_name(session, parent, "Light"),
            placement: Placement::IDENTITY,
            kind: LightKind::Sun,
            color: [1.0, 0.97, 0.92],
            intensity: 1.0,
            size: LightSize::DEFAULT,
            look_at: None,
            temperature: LightNode::DEFAULT_TEMPERATURE,
            use_temperature: false,
            exposure: 0.0,
            cast_shadow: true,
            diffuse_factor: 1.0,
            specular_factor: 1.0,
            volume_factor: 1.0,
            volume_scatter: true,
            angle: LightNode::CREATION_ANGLE,
            radius: LightNode::CREATION_RADIUS,
            spot_size: LightNode::DEFAULT_SPOT_SIZE,
            spot_blend: LightNode::DEFAULT_SPOT_BLEND,
            area_shape: AreaShape::Rectangle,
            spread: LightNode::DEFAULT_SPREAD,
            normalize: false,
            portal: false,
        })?;
        let outcome = dispatch(session, LIGHT_CREATE_ID, &params)?;
        self.select_created(outcome.created_id());
        Ok(())
    }

    /// Dispatches `object.profile.create` with the default section and guide.
    ///
    /// The button creates a profile member a maker can immediately edit on the card: a 40 × 20 mm
    /// section swept 600 mm along a straight guide, in the armed container or the scene root (N42,
    /// X169). One command, one revision and one undo entry; the new node becomes the selection.
    pub(super) fn create_profile(&mut self, session: &mut Session, parent: Id, lang: Lang) -> Result<(), String> {
        let params = default_profile_create(parent, Self::free_name(session, parent, Message::ToolProfile.text(lang)))?;
        let outcome = dispatch(session, OBJECT_PROFILE_CREATE_ID, &json(&params)?)?;
        self.select_created(outcome.created_id());
        Ok(())
    }

    /// Dispatches `object.plinth.create` for K3's automatic 100 mm panel plinth: along the lower
    /// edges of every floor-standing product's facade panels, in the first catalogue board when one
    /// exists. One command, one undo entry; the new plinth becomes the selection (N43, ADR 0355).
    pub(super) fn create_plinth(&mut self, session: &mut Session, parent: Id, lang: Lang) -> Result<(), String> {
        let material = session.default_panel_board().map(|board| board.id);
        let name = Self::free_name(session, parent, Message::ToolPlinth.text(lang));
        let params = default_plinth_create(parent, name, material)?;
        let outcome = dispatch(session, OBJECT_PLINTH_CREATE_ID, &json(&params)?)?;
        self.select_created(outcome.created_id());
        Ok(())
    }

    /// Selects the node a create command returned and marks the editor as initialised.
    pub(super) fn select_created(&mut self, id: Option<Id>) {
        let Some(id) = id else {
            return;
        };
        self.selection.replace(id);
        self.initialized = true;
    }
}

/// The profile member the ribbon cell creates: a 40 × 20 mm section swept 600 mm straight.
///
/// One definition serves the editor and the command palette, so the button and the palette row
/// create the same object. The section is a closed contour at the local zero and the guide runs
/// along `+Z` from the origin, ready to edit on the object card (N42, X169).
pub(crate) fn default_profile_create(parent: Id, name: String) -> Result<ObjectProfileCreate, String> {
    let section = Path::rectangle(
        [Length::ZERO, Length::ZERO],
        [Length::from_micrometres(40_000), Length::from_micrometres(20_000)],
    )
    .map_err(|error| error.to_string())?;
    let guide = ProfileGuide::straight(Length::from_micrometres(600_000)).map_err(|error| error.to_string())?;
    Ok(ObjectProfileCreate {
        parent,
        name,
        placement: Placement::IDENTITY,
        section: Some(section),
        record: None,
        guide,
        section_placement: SectionPlacement::IDENTITY,
        orientation: units::Degrees::ZERO,
        ends: ProfileEnds::NONE,
    })
}

/// The plinth the ribbon cell and the palette create: K3's automatic 100 mm panel plinth along
/// every floor-standing product's facade lower edges, in the first catalogue board when one exists.
pub(crate) fn default_plinth_create(
    parent: Id,
    name: String,
    material: Option<ItemId>,
) -> Result<ObjectPlinthCreate, String> {
    Ok(ObjectPlinthCreate {
        parent,
        name,
        source: PlinthSource::Automatic,
        kind: PlinthKind::Panel { height: Length::from_micrometres(100_000) },
        section: None,
        material,
        thickness: None,
    })
}
