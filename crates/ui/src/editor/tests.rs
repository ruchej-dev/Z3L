#![allow(clippy::expect_used)]

use super::*;

use std::sync::Arc;

use geom::{DMat4, DQuat, DVec3, MeshData};
use scene::{Camera, Drawable, SceneFrame};

use crate::toolbars::{RibbonView, RibbonViewAction};

use crate::contour_edit::ContourTarget;
use crate::contour_grips::ContourGrip;
use crate::draw::{DEFAULT_POLYGON_SIDES, DrawDraftError, DrawIntent, DrawTool};
use crate::mesh_edit::MeshElement;
use crate::node_actions::{FillPick, NodeAction};
use crate::scene_tree::Pick;
use crate::toolbars::{ToolAction, spec};
use engine::{PanelCreate, PrimitiveKind, Session};
use model::Contour;
use model::{
    Bore, BoreDepth, ClassCode, Container, Cutout, CutoutDepth, CutoutShape, DEFAULT_BANDS, DEFAULT_SEGMENTS,
    DrillingSpec, Envelope, EulerAngles, FaceSide, FillMode, Geometry, MachiningAnchor, MachiningParams, Panel,
    PanelNominalSize, PivotLocal, Placement, Sight,
};
use model::{Path, PathCorner, Project};
use testkit::{cube_mesh, millimetres, open_path, sample_catalog, sample_panel_thickness, sample_project};
use units::Degrees;
use units::Length;

/// Draws a sphere the way its cell does: a centre, a rim point, then the commit.
///
/// The plane is the world XY frame, so the sphere's own origin is the centre in world millimetres
/// and its radius is the distance to the rim point (ADR 0139).
fn draw_sphere(editor: &mut Editor, session: &mut Session, centre: [Length; 2], rim: [Length; 2]) -> Id {
    editor.start_primitive_drawing(DrawTool::Sphere).expect("the sphere cell draws a round");
    editor.drawing_point(centre).expect("the centre");
    editor.drawing_point(rim).expect("a rim point");
    editor.commit_drawing(session, Placement::IDENTITY, crate::Lang::En).expect("the sphere commits").object
}

fn cube_project() -> (Project, Id) {
    let mut project = sample_project();
    let root = project.root().id();
    let mesh = cube_mesh(Length::from_millimetres(100).expect("length"));
    let id = project.add_object(root, "Cube", Placement::IDENTITY, Geometry::mesh(mesh)).expect("add object");
    (project, id)
}

/// A project whose root holds one contour panel with a 700 x 500 ring.
fn contour_panel_project() -> (Project, Id) {
    let width = Length::from_millimetres(700).expect("width");
    let height = Length::from_millimetres(500).expect("height");
    let ring = Contour::from_polygon(vec![
        [Length::ZERO, Length::ZERO],
        [width, Length::ZERO],
        [width, height],
        [Length::ZERO, height],
    ])
    .expect("ring");
    let panel =
        Panel::new_contour(Id::new(2).expect("id"), "Shelf", ring, None, sample_panel_thickness(), Placement::IDENTITY)
            .expect("contour panel");
    let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![panel.into()]);
    (Project::new(root).expect("project"), Id::new(2).expect("id"))
}

/// A project whose root holds one open path object.
fn open_path_project() -> (Project, Id) {
    let mut project = sample_project();
    let root = project.root().id();
    let path = open_path(vec![
        [millimetres(0), millimetres(0)],
        [millimetres(600), millimetres(0)],
        [millimetres(600), millimetres(400)],
    ]);
    let id = project.add_object(root, "Sketch", Placement::IDENTITY, Geometry::Path(path)).expect("path object");
    (project, id)
}

/// Adds the plain panel the ribbon's removed cell used to make: the default size, no outline.
///
/// A test that only needs a part in the tree asks for it here instead of repeating the
/// eight-argument command wrapper; the cell that draws a ring is covered on its own (U90).
fn plain_panel(editor: &mut Editor, session: &mut Session, parent: Id) -> Result<Id, String> {
    editor.create_panel_sized(
        session,
        parent,
        "Panel".to_owned(),
        PanelCreate::default_nominal_size().map_err(|error| error.to_string())?,
        PanelShape::default(),
        Placement::IDENTITY,
        None,
    )
}

#[test]
fn a_created_panel_takes_the_scene_material_defaults_in_one_undo_entry() {
    // U225, ADR 0391: the editor's creation path reads the scene's configured board, edge band and
    // finish, so a panel made by a tool carries the same defaults an engine fill does.
    let (project, product) = testkit::sample_product_project();
    let directory = sample_catalog();
    let board = directory.boards().next().expect("a board").id;
    let edge = directory.bandings().next().expect("an edge band").id;
    let finish = model::MaterialRef::new(1).expect("a render finish");
    let base = materials::Base::matte([0.6, 0.4, 0.2]).expect("a matte finish");
    let record = materials::Material::of_base(materials::MaterialId::new(1).expect("finish id"), "Oak finish", base)
        .expect("a finish record");
    let mut session = Session::with_directory(project, directory);
    assert!(session.open_product(product), "the fixture product opens");
    session.set_materials(Arc::new(materials::Catalog::from(materials::Library::new([record]).expect("one finish"))));
    session.set_panel_defaults(model::PanelMaterialDefaults {
        board: Some(board),
        edge: Some(edge),
        finish: Some(finish),
    });
    let mut editor = Editor::new();
    let before = session.project().revision();
    let id = plain_panel(&mut editor, &mut session, product).expect("the panel is created");
    let panel = session.project().panel(id).expect("a panel");
    assert_eq!(panel.material(), Some(board), "the configured board is used");
    assert_eq!(panel.edge_banding().len(), 4, "the configured edge bands all four ends");
    assert_eq!(panel.render_material(), Some(finish), "the configured finish is assigned");
    assert_eq!(session.project().revision().get(), before.get() + 1, "one revision for the creation");
    session.undo().expect("one undo removes the panel");
    assert!(session.project().panel(id).is_none());
}

#[test]
fn mesh_edit_starts_only_on_a_single_mesh_object() {
    let (project, cube) = cube_project();
    let mut editor = Editor::new();

    assert!(!editor.start_mesh_edit(&project), "nothing is selected");
    editor.select_node(Some(cube));
    assert!(editor.start_mesh_edit(&project));
    assert_eq!(editor.mesh_edit().map(MeshEdit::object), Some(cube));
    assert_eq!(editor.mesh_edit().map(|edit| edit.vertices().len()), Some(0));

    editor.end_mesh_edit();
    assert!(editor.mesh_edit().is_none());

    editor.select_node(Some(Id::new(2).expect("panel")));
    assert!(!editor.start_mesh_edit(&project), "a panel has no editable mesh");
    editor.select_node(Some(project.root().id()));
    assert!(!editor.start_mesh_edit(&project), "the root is a container");
}

#[test]
fn a_multi_selection_cannot_enter_mesh_edit() {
    let (project, cube) = cube_project();
    let mut editor = Editor::new();
    editor.selection.replace_all(vec![cube, Id::new(2).expect("panel")]);
    assert!(!editor.start_mesh_edit(&project));

    editor.select_node(Some(cube));
    assert!(editor.start_mesh_edit(&project));
    editor.selection.replace_all(vec![cube, Id::new(2).expect("panel")]);
    editor.retain_mesh_edit(&project);
    assert!(editor.mesh_edit().is_none(), "a selection change leaves the mode");
}

#[test]
fn a_mesh_edit_ends_when_its_object_disappears() {
    let (mut project, cube) = cube_project();
    let mut editor = Editor::new();
    editor.select_node(Some(cube));
    assert!(editor.start_mesh_edit(&project));

    editor.select_node(Some(project.root().id()));
    editor.retain_mesh_edit(&project);
    assert!(editor.mesh_edit().is_none());

    editor.select_node(Some(cube));
    assert!(editor.start_mesh_edit(&project));
    project.remove_node(cube).expect("remove the object");
    editor.selection.clear();
    editor.retain_mesh_edit(&project);
    assert!(editor.mesh_edit().is_none());
}

#[test]
fn contour_edit_starts_only_on_a_single_contour_node() {
    let (project, panel) = contour_panel_project();
    let mut editor = Editor::new();
    assert!(!editor.start_contour_edit(&project, ContourTarget::Panel(panel)), "nothing is selected");

    editor.select_node(Some(panel));
    assert!(editor.start_contour_edit(&project, ContourTarget::Panel(panel)));
    assert_eq!(editor.contour_edit().map(ContourEdit::target), Some(ContourTarget::Panel(panel)));
    assert!(!editor.start_contour_edit(&project, ContourTarget::Panel(panel)), "one edit at a time");

    editor.end_contour_edit();
    assert!(editor.contour_edit().is_none());

    let sample = sample_project();
    let rectangle = Id::new(2).expect("id");
    editor.select_node(Some(rectangle));
    assert!(!editor.start_contour_edit(&sample, ContourTarget::Panel(rectangle)), "a rectangle panel has no ring");

    editor.selection.replace_all(vec![panel, project.root().id()]);
    assert!(
        !editor.start_contour_edit(&project, ContourTarget::Panel(panel)),
        "a multi-selection cannot enter contour editing"
    );
}

#[test]
fn a_ring_typed_along_length_moves_the_corner_and_collapses_at_zero() {
    let (project, panel) = contour_panel_project();
    let mut editor = Editor::new();
    editor.select_node(Some(panel));
    assert!(editor.start_contour_edit(&project, ContourTarget::Panel(panel)));
    let (bottom, right) = {
        let draft = editor.contour_edit().expect("edit").draft();
        (draft.id_at(0).expect("bottom"), draft.id_at(1).expect("right"))
    };
    // The corner at the start of the right side is the end of the bottom side.
    let corner = ContourGrip::Corner(PathCorner::Start(right));
    let length = Length::from_millimetres(200).expect("length");
    editor.contour_edit_along_length(corner, bottom, length).expect("a typed length");
    let ring = editor.contour_edit().expect("edit").draft().as_ring().expect("ring").clone();
    let end = ring.segment(bottom).expect("bottom").end().expect("end");
    assert_eq!(end[0], length, "the corner moved 200 mm from the far start");
    // A zero length records a collapse for Apply.
    editor.contour_edit_along_length(corner, bottom, Length::ZERO).expect("zero length");
    assert_eq!(editor.contour_edit().expect("edit").collapse(), Some(bottom));
}

#[test]
fn contour_edit_ends_on_a_selection_change_or_a_removed_target() {
    let (mut project, panel) = contour_panel_project();
    let mut editor = Editor::new();
    editor.select_node(Some(panel));
    assert!(editor.start_contour_edit(&project, ContourTarget::Panel(panel)));

    editor.select_node(Some(project.root().id()));
    editor.retain_contour_edit(&project);
    assert!(editor.contour_edit().is_none(), "a selection change leaves the mode");

    editor.select_node(Some(panel));
    assert!(editor.start_contour_edit(&project, ContourTarget::Panel(panel)));
    project.remove_node(panel).expect("remove the panel");
    editor.retain_contour_edit(&project);
    assert!(editor.contour_edit().is_none(), "a removed target leaves the mode");
}

#[test]
fn a_cutout_ring_enters_the_edit_mode_on_the_panel_selection() {
    let (mut project, panel) = contour_panel_project();
    let ring = Contour::from_polygon(vec![
        [Length::from_millimetres(100).expect("x"), Length::from_millimetres(100).expect("y")],
        [Length::from_millimetres(300).expect("x"), Length::from_millimetres(100).expect("y")],
        [Length::from_millimetres(300).expect("x"), Length::from_millimetres(200).expect("y")],
        [Length::from_millimetres(100).expect("x"), Length::from_millimetres(200).expect("y")],
    ])
    .expect("cutout ring");
    let machining = project
        .add_machining(
            panel,
            MachiningAnchor::face(FaceSide::A),
            MachiningParams::Cutout(Cutout::new(CutoutShape::Contour(ring), CutoutDepth::Through)),
        )
        .expect("cutout");
    let target = ContourTarget::Cutout { panel, machining };
    let mut editor = Editor::new();
    assert!(!editor.start_contour_edit(&project, target), "nothing is selected");

    editor.select_node(Some(panel));
    assert!(editor.start_contour_edit(&project, target), "the panel selection frames the cutout");
    assert_eq!(editor.contour_edit().map(ContourEdit::target), Some(target));

    editor.select_node(Some(project.root().id()));
    editor.retain_contour_edit(&project);
    assert!(editor.contour_edit().is_none(), "a selection change leaves the mode");

    editor.select_node(Some(panel));
    assert!(editor.start_contour_edit(&project, target));
    project.remove_machining(panel, machining).expect("remove the cutout");
    editor.retain_contour_edit(&project);
    assert!(editor.contour_edit().is_none(), "a removed cutout leaves the mode");
}

#[test]
fn cancelling_a_path_edit_leaves_the_stored_chain() {
    let (project, object) = open_path_project();
    let session = Session::with_directory(project, sample_catalog());
    let stored = session.project().object_path(object).expect("path").clone();
    let revision = session.project().revision();
    let mut editor = Editor::new();
    editor.select_node(Some(object));
    assert!(editor.start_contour_edit(session.project(), ContourTarget::Path(object)));

    let first = editor.contour_edit().and_then(|edit| edit.draft().id_at(0)).expect("first segment");
    editor
        .contour_edit_move_corner(first, [Length::ZERO, Length::from_millimetres(-50).expect("y")])
        .expect("move the free start");
    editor.end_contour_edit();

    assert!(editor.contour_edit().is_none());
    assert_eq!(session.project().object_path(object).expect("path"), &stored, "cancel keeps the stored chain");
    assert_eq!(session.project().revision(), revision, "a cancelled edit changes no document");
    assert!(!session.can_undo(), "a cancelled edit leaves no undo entry");
}

#[test]
fn a_path_edit_ends_when_its_target_disappears() {
    let (mut project, object) = open_path_project();
    let mut editor = Editor::new();
    editor.select_node(Some(object));
    assert!(editor.start_contour_edit(&project, ContourTarget::Path(object)));

    project.remove_node(object).expect("remove the path");
    editor.retain_contour_edit(&project);
    assert!(editor.contour_edit().is_none(), "a removed target ends the mode");
}

#[test]
fn applying_a_contour_edit_is_one_undoable_command() {
    let (project, panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_node(Some(panel));
    assert!(editor.start_contour_edit(session.project(), ContourTarget::Panel(panel)));
    let segment = editor.contour_edit().and_then(|edit| edit.draft().id_at(1)).expect("right edge");
    editor
        .contour_edit_move_corner(segment, [Length::from_millimetres(800).expect("x"), Length::ZERO])
        .expect("move the corner");
    let revision = session.project().revision();
    editor.apply_contour_edit(&mut session).expect("apply the outline");
    assert!(editor.contour_edit().is_none(), "a successful apply leaves the mode");
    assert_eq!(session.project().revision(), revision.checked_next().expect("revision"));
    session.undo().expect("one undo restores the ring");
    assert_eq!(
        session.project().panel(panel).expect("panel").nominal_size().length(),
        Length::from_millimetres(700).expect("length")
    );
}

#[test]
fn applying_an_untouched_contour_edit_changes_nothing() {
    let (project, panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_node(Some(panel));
    assert!(editor.start_contour_edit(session.project(), ContourTarget::Panel(panel)));
    let revision = session.project().revision();
    editor.apply_contour_edit(&mut session).expect("leave the mode");
    assert!(editor.contour_edit().is_none());
    assert_eq!(session.project().revision(), revision, "an untouched draft dispatches nothing");
    assert!(!session.can_undo(), "no empty undo entry is left behind");
}

#[test]
fn another_tool_replaces_the_running_draft_and_writes_nothing() {
    // A tool switch is one gesture, not "cancel, then start" (ADR 0076): the running draft is
    // dropped and the new tool starts empty, and because no draft ever reached the document
    // undo gains no half figure.
    let (project, _panel) = contour_panel_project();
    let session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let revision = session.project().revision();

    editor.start_drawing(DrawTool::Polyline);
    editor.drawing_point([Length::ZERO, Length::ZERO]).expect("start");
    editor.drawing_point([Length::from_millimetres(600).expect("x"), Length::ZERO]).expect("end");
    assert_eq!(editor.drawing().map(DrawDraft::len), Some(1));
    editor
        .start_primitive_drawing(DrawTool::Sphere)
        .expect("the sphere cell draws a round, which a drawing tool must drop");
    assert_eq!(editor.drawing_intent(), DrawIntent::Primitive(PrimitiveKind::Sphere), "the sphere owns the draft");

    editor.start_drawing(DrawTool::Rectangle);
    let draft = editor.drawing().expect("the rectangle tool is live");
    assert_eq!(draft.tool(), DrawTool::Rectangle);
    assert!(draft.points().is_empty(), "the new tool starts with an empty draft");
    assert!(draft.segments().is_empty(), "the old chain is gone");
    assert_eq!(editor.drawing_intent(), DrawIntent::Path, "a sketch tool drops the sphere's intent");
    assert_eq!(session.project().revision(), revision, "the switch writes nothing");
    assert!(!session.can_undo(), "no half figure entered the undo history");
}

#[test]
fn a_drawing_draft_is_view_state_until_it_is_committed() {
    let (project, _panel) = contour_panel_project();
    let session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    assert!(editor.drawing().is_none());
    assert_eq!(
        editor.drawing_point([Length::ZERO; 2]),
        Err(DrawDraftError::NotStarted),
        "a point needs a running draft"
    );

    let revision = session.project().revision();
    editor.start_drawing(DrawTool::Polyline);
    editor.start_drawing(DrawTool::Line);
    assert_eq!(editor.drawing().map(DrawDraft::tool), Some(DrawTool::Line), "another tool replaces the running draft");
    editor.start_drawing(DrawTool::Polyline);
    editor.drawing_point([Length::ZERO, Length::ZERO]).expect("first point");
    editor.drawing_point([Length::from_millimetres(600).expect("x"), Length::ZERO]).expect("second point");
    assert_eq!(editor.drawing().map(DrawDraft::len), Some(1), "one straight segment");
    assert_eq!(session.project().revision(), revision, "the draft changes no document");
    assert!(!session.can_undo(), "the draft leaves no undo entry behind");

    assert!(editor.undo_drawing());
    assert_eq!(editor.drawing().map(DrawDraft::len), Some(0));
    assert!(editor.close_drawing().is_err(), "one click encloses nothing");

    editor.cancel_drawing();
    assert!(editor.drawing().is_none());
    assert_eq!(session.project().revision(), revision);
    assert!(!session.can_undo());
}

#[test]
fn starting_a_drawing_leaves_the_other_pointer_modes() {
    let (project, panel) = contour_panel_project();
    let mut editor = Editor::new();
    editor.select_node(Some(panel));
    assert!(editor.start_contour_edit(&project, ContourTarget::Panel(panel)));
    editor.start_drawing(DrawTool::Polyline);
    assert!(editor.contour_edit().is_none(), "a drawing owns the pointer");
    assert!(editor.selected_nodes().is_empty(), "a fresh drawing tool clears the previous selection");
    editor.select_node(Some(panel));

    assert!(editor.start_contour_edit(&project, ContourTarget::Panel(panel)));
    assert!(editor.drawing().is_none(), "a contour edit takes the pointer back");
}

#[test]
fn a_committed_drawing_is_one_path_object_and_one_undo_entry() {
    let (project, panel) = contour_panel_project();
    let root = project.root().id();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_node(Some(panel));
    editor.start_drawing(DrawTool::Rectangle);
    editor.drawing_point([Length::ZERO, Length::ZERO]).expect("first corner");
    editor
        .drawing_point([Length::from_millimetres(600).expect("x"), Length::from_millimetres(400).expect("y")])
        .expect("opposite corner");

    let revision = session.project().revision();
    let drawn = editor.commit_drawing(&mut session, Placement::IDENTITY, text::Lang::En).expect("commit the rectangle");
    assert_eq!(drawn.tool, DrawTool::Rectangle);
    assert!(editor.drawing().is_none(), "the tool ends with the commit");
    assert_eq!(editor.selected_nodes(), [drawn.object], "the new node is selected");
    assert_eq!(
        editor.contour_edit().map(ContourEdit::target),
        Some(ContourTarget::Path(drawn.object)),
        "the committed figure opens its own edit mode"
    );
    assert_eq!(session.project().revision(), revision.checked_next().expect("revision"));

    let path = session.project().object_path(drawn.object).expect("a path object");
    assert!(path.is_closed());
    assert_eq!(path.entries().len(), 4);
    assert_eq!(session.project().parent_of(drawn.object), Some(root), "the selection never decides the parent");

    session.undo().expect("one undo removes the drawing");
    assert!(session.project().object(drawn.object).is_none());
    assert!(!session.can_undo(), "the drawing was the only undo entry");
}

#[test]
fn a_drawing_in_a_turned_container_is_stored_in_the_parents_frame() {
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let root = session.project().root().id();
    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");
    let parent_world = Placement::IDENTITY
        .with_translation(mm(-320), mm(150), mm(700))
        .expect("translation")
        .with_rotation_euler(EulerAngles { z: Degrees::from_millidegrees(40_000), ..EulerAngles::default() })
        .expect("rotation");
    let parent = create_assembly_placed_under(&mut session, root, "Frame", parent_world);

    let mut editor = Editor::new();
    assert!(editor.arm_creation(session.project(), parent), "the drawing lands in the container");
    editor.start_drawing(DrawTool::Polyline);
    editor.drawing_point([mm(600), mm(400)]).expect("first point");
    editor.drawing_point([mm(700), mm(450)]).expect("second point");

    let world = Placement::IDENTITY.with_translation(mm(200), mm(100), mm(900)).expect("the work plane");
    let before = session.project().revision();
    let drawn = editor.commit_drawing(&mut session, world, text::Lang::En).expect("commit into the container");
    assert_eq!(session.project().revision(), before.checked_next().expect("revision"));
    assert_eq!(session.project().parent_of(drawn.object), Some(parent), "the node lands in the armed container");

    let object = session.project().object(drawn.object).expect("object");
    assert!(!object.placement().same_transform(world), "the stored placement is relative to the turned parent");
    let world_placement = session.project().world_placement(drawn.object).expect("world placement");
    let clicked = Placement::IDENTITY.with_translation(mm(800), mm(500), mm(900)).expect("the clicked point");
    assert!(
        (world_placement.translation() - clicked.translation()).length() < 1e-9,
        "the first clicked point is still on the pointer: {:?}",
        world_placement.translation()
    );
    assert!(world_placement.rotation().dot(Placement::IDENTITY.rotation()).abs() >= 1.0 - 1e-12);
    assert_eq!(session.project().pivot_local(drawn.object), Some(PivotLocal::ZERO), "the local zero is the pivot");
    assert_eq!(session.project().object_path(drawn.object).expect("path").bounds_micrometres().0, [0, 0]);

    session.undo().expect("one undo removes the drawing");
    assert!(session.project().object(drawn.object).is_none());
    assert!(session.project().container(parent).is_some(), "the container is its own undo entry");
}

/// Creates an assembly under `parent` and returns its id.
fn create_assembly_under(session: &mut Session, parent: Id, name: &str) -> Id {
    create_assembly_placed_under(session, parent, name, Placement::IDENTITY)
}

/// Creates an assembly with a given placement under `parent` and returns its id.
fn create_assembly_placed_under(session: &mut Session, parent: Id, name: &str, placement: Placement) -> Id {
    let params =
        serde_json::to_value(engine::AssemblyCreate { parent, name: name.to_owned(), placement }).expect("params");
    session
        .dispatch(engine::node_cmds::ASSEMBLY_CREATE_ID, &params)
        .expect("create the assembly")
        .created_id()
        .expect("the assembly id")
}

#[test]
fn closing_through_a_pending_arc_commits_a_closed_path() {
    // The whole gesture the *Close* button runs: a chain of two lines, Tab into arc mode, the
    // arc's midpoint placed, then Close. The arc finishes the ring and the commit writes one
    // closed path — one undo entry — so the button the user pressed is the command that ran
    // (ADR 0077).
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");
    editor.start_drawing(DrawTool::Polyline);
    editor.drawing_point([mm(0), mm(0)]).expect("start");
    editor.drawing_point([mm(600), mm(0)]).expect("bottom run");
    editor.drawing_point([mm(600), mm(400)]).expect("right run");
    assert_eq!(editor.toggle_drawing_arc_mode(), Some(true));
    editor.drawing_arc_through([mm(300), mm(300)]).expect("arm the closing arc");

    assert!(editor.drawing().is_some_and(DrawDraft::can_close), "Close is offered and will work");
    let revision = session.project().revision();
    let drawn = editor
        .close_and_commit_drawing(&mut session, Placement::IDENTITY, text::Lang::En)
        .expect("close through the pending arc and commit");
    assert!(editor.drawing().is_none(), "the close ends the tool");
    assert_eq!(session.project().revision(), revision.checked_next().expect("revision"));

    let path = session.project().object_path(drawn.object).expect("a path object");
    assert!(path.is_closed(), "the closed ring reached the document");
    assert!(path.entries().iter().any(|entry| entry.segment().is_arc()), "the arc survived the close");
    assert!(path.to_contour().is_ok(), "the ring converts, so the figure can extrude");
    session.undo().expect("one undo removes the whole drawing");
    assert!(session.project().object(drawn.object).is_none());
    assert!(!session.can_undo(), "the drawing was one undo entry");
}

#[test]
fn a_panel_draft_refuses_an_open_ring_and_cuts_the_board_on_close() {
    // One draft, two outcomes: the sketch tools commit the figure as a path, and the contour cell
    // cuts a board to the same ring and leaves nothing beside it (ADR 0114).
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();
    editor.create_product(&mut session, product_draft(), crate::Lang::En).expect("create the frame");
    let product = session.active_product().expect("the frame is open");
    let opened = session.project().revision();
    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");

    editor.start_panel_drawing();
    assert_eq!(editor.drawing_intent(), DrawIntent::Panel, "the cell arms a board, not a path");
    editor.drawing_point([mm(0), mm(0)]).expect("first corner");
    editor.drawing_point([mm(700), mm(0)]).expect("second corner");
    editor.drawing_point([mm(700), mm(500)]).expect("third corner");
    let refusal = editor
        .commit_drawing(&mut session, Placement::IDENTITY, crate::Lang::En)
        .expect_err("an open chain encloses no outline");
    assert!(refusal.contains(text::Message::PanelContourOpen.text(crate::Lang::En)), "got {refusal}");
    assert!(editor.drawing().is_some(), "the refusal keeps the draft editable");
    let revision = session.project().revision();
    assert_eq!(revision, opened, "the refusal writes nothing");
    let drawn = editor
        .close_and_commit_drawing(&mut session, Placement::IDENTITY, crate::Lang::En)
        .expect("the close cuts the panel");
    assert_eq!(drawn.intent, DrawIntent::Panel);
    assert!(editor.drawing().is_none(), "the close ends the tool");
    assert_eq!(session.project().revision(), revision.checked_next().expect("revision"));
    assert_eq!(session.project().parent_of(drawn.object), Some(product), "the board lands in the open product");
    let panel = session.project().panel(drawn.object).expect("the node the ring cut is a panel");
    assert!(panel.is_contour(), "the outline is the drawn ring, not the rectangle around it");
    assert_eq!(panel.outline_contour().expect("ring").segments().count(), 3, "three corners enclose a triangle");
    assert!(session.project().object_path(drawn.object).is_err(), "no path is left beside the board");
    session.undo().expect("one undo removes the board");
    assert!(session.project().panel(drawn.object).is_none());
    assert!(session.project().container(product).is_some(), "the one undo entry took the board alone");
}

/// A work plane tipped `degrees` away from the horizontal about `Y`, which is how a board drawn
/// on a leaned face reaches the commit.
fn leaned_plane(degrees: f64) -> Placement {
    Placement::new(DVec3::ZERO, geom::DQuat::from_rotation_y(degrees.to_radians())).expect("a unit rotation")
}

/// The frontal plane: tipped 90 degrees about `X`, so its normal is the parent's `Y` axis.
fn frontal_plane() -> Placement {
    Placement::new(DVec3::ZERO, geom::DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2)).expect("a unit rotation")
}

/// Draws a 700 × 500 board on `plane` and answers the panel it cut.
fn commit_board_on(session: &mut Session, editor: &mut Editor, plane: Placement) -> Id {
    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");
    editor.start_panel_drawing();
    editor.drawing_point([mm(0), mm(0)]).expect("first corner");
    editor.drawing_point([mm(700), mm(0)]).expect("second corner");
    editor.drawing_point([mm(700), mm(500)]).expect("third corner");
    let drawn = editor.close_and_commit_drawing(session, plane, text::Lang::En).expect("the close cuts the board");
    drawn.object
}

#[test]
fn a_board_drawn_on_a_plane_is_born_with_the_role_that_plane_implies() {
    // ADR 0238: the ring has no niche to name a class, so the plane under it does — the work
    // plane's own board is a shelf, a ring on a leaned face is a post once it passes 45 degrees,
    // and the frontal plane is a wall.
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();
    editor.create_product(&mut session, product_draft(), crate::Lang::En).expect("create the frame");
    let roles = [
        (Placement::IDENTITY, model::ClassCode::HORIZONTAL_PANEL, "a board on the work plane is a shelf"),
        (leaned_plane(60.0), model::ClassCode::VERTICAL_PANEL, "a board on a 60 degree face is a post"),
        (frontal_plane(), model::ClassCode::BACK_PANEL, "a board on the frontal plane is a wall"),
    ];
    for (plane, expected, why) in roles {
        let board = commit_board_on(&mut session, &mut editor, plane);
        assert_eq!(session.project().class(board), Some(expected), "{why}");
    }
    let panel = commit_board_on(&mut session, &mut editor, Placement::IDENTITY);
    assert_eq!(session.project().class(panel), Some(model::ClassCode::HORIZONTAL_PANEL));
    // The role is a node property like any other, so the picker overrides it through
    // `node.property.set` in one undo entry — the unclassified row is the picker's own first row,
    // and it needs no host rule to be assigned here (a furniture class would name its host first).
    let revision = session.project().revision();
    let params = serde_json::to_value(engine::node_cmds::NodePropertySet {
        node: panel,
        key: model::SYSTEM_CLASS.to_owned(),
        value: model::PropertyValue::class(model::ClassCode::UNCLASSIFIED),
    })
    .expect("class parameters");
    session.dispatch(engine::node_cmds::NODE_PROPERTY_SET_ID, &params).expect("clear the class");
    assert_eq!(session.project().class(panel), Some(model::ClassCode::UNCLASSIFIED));
    assert_eq!(session.project().revision(), revision.checked_next().expect("revision"), "one undo entry");
    session.undo().expect("undo the assignment");
    assert_eq!(
        session.project().class(panel),
        Some(model::ClassCode::HORIZONTAL_PANEL),
        "the role the plane implied comes back with the one undo entry"
    );
}

/// The project with its revision counter at the end of its range, so the next command is refused.
fn exhausted_revision(project: Project) -> Project {
    let mut wire = serde_json::to_value(&project).expect("the project serialises");
    wire["revision"] = serde_json::Value::from(u64::MAX);
    serde_json::from_value(wire).expect("the project loads with a full revision counter")
}

#[test]
fn the_ribbon_reports_a_close_instead_of_running_it() {
    // The ribbon has no work plane, no gizmo and no scene, so it cannot close on its own: it
    // reports the close and the shell runs the one path that closes and commits (X23). A ring
    // closed here and never committed was the bug — the document has to stay untouched until
    // the shell acts.
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");
    editor.start_drawing(DrawTool::Polyline);
    editor.drawing_point([mm(0), mm(0)]).expect("start");
    editor.drawing_point([mm(600), mm(0)]).expect("bottom run");
    editor.drawing_point([mm(600), mm(400)]).expect("right run");
    let revision = session.project().revision();

    let outcome = editor
        .apply_ribbon_actions(&mut session, vec![ToolAction::CloseDrawing], text::Lang::En)
        .expect("the ribbon runs");
    assert!(outcome.close_draft, "the ribbon asks the shell for the close and its commit");
    assert_eq!(session.project().revision(), revision, "reporting a close writes nothing");
    assert!(!session.can_undo(), "and leaves no undo entry behind");
    let draft = editor.drawing().expect("the draft stays");
    assert!(!draft.is_closed(), "the ribbon never closes the ring itself");
    assert_eq!(draft.len(), 2, "every segment is still there");
}

#[test]
fn a_refused_close_leaves_the_ring_open_and_the_document_untouched() {
    // The revision counter is full, so the close succeeds and the commit that belongs to it is
    // refused. The ring reopens: the shape the user drew stays editable instead of becoming a
    // finished draft nothing can change (ADR 0052, "a refused path keeps the draft").
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(exhausted_revision(project), sample_catalog());
    let mut editor = Editor::new();
    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");
    editor.start_drawing(DrawTool::Polyline);
    editor.drawing_point([mm(0), mm(0)]).expect("start");
    editor.drawing_point([mm(600), mm(0)]).expect("bottom run");
    editor.drawing_point([mm(600), mm(400)]).expect("right run");
    let revision = session.project().revision();

    editor
        .close_and_commit_drawing(&mut session, Placement::IDENTITY, text::Lang::En)
        .expect_err("the document refuses the commit");
    assert_eq!(session.project().revision(), revision, "a refused close writes nothing");
    assert!(!session.can_undo(), "and leaves no undo entry behind");
    let draft = editor.drawing().expect("the draft survives a refusal");
    assert!(!draft.is_closed(), "the ring reopens, so the shape stays editable");
    assert_eq!(draft.len(), 2, "and keeps every segment");
}

#[test]
fn every_new_tool_commits_its_path_and_opens_the_edit() {
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");
    let cases: [(DrawTool, &[(i64, i64)]); 8] = [
        (DrawTool::ArcFromCenter, &[(0, 0), (50, 0), (0, 50)]),
        (DrawTool::RectangleFromCenter, &[(0, 0), (60, 40)]),
        (DrawTool::RectangleFromCenterDirected, &[(0, 0), (50, 0), (40, 30)]),
        (DrawTool::RectangleTilted, &[(0, 0), (80, 40), (0, 60)]),
        (DrawTool::CircleThreePoints, &[(0, 0), (100, 0), (50, 80)]),
        (DrawTool::RegularPolygon, &[(0, 0), (80, 0)]),
        (DrawTool::PolygonApothem, &[(0, 0), (0, 60)]),
        (DrawTool::PolygonByEdge, &[(0, 0), (80, 0)]),
    ];
    for (tool, points) in cases {
        let mut editor = Editor::new();
        editor.start_drawing_with(tool, 6);
        for point in points {
            editor.drawing_point([mm(point.0), mm(point.1)]).expect("a tool point");
        }
        let drawn =
            editor.commit_drawing(&mut session, Placement::IDENTITY, text::Lang::En).expect("the figure commits");
        assert_eq!(drawn.tool, tool);
        let path = session.project().object_path(drawn.object).expect("a path object");
        assert_eq!(path.is_closed(), tool.is_closed(), "{} keeps its closure", tool.label().text(text::Lang::En));
        assert_eq!(
            editor.contour_edit().map(ContourEdit::target),
            Some(ContourTarget::Path(drawn.object)),
            "{} opens its edit mode",
            tool.label().text(text::Lang::En)
        );
        editor.end_contour_edit();
    }
}

#[test]
fn free_creation_tools_land_at_the_root_beside_a_selected_nested_assembly() {
    let (project, panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let root = session.project().root().id();
    let outer = create_assembly_under(&mut session, root, "Outer");
    let inner = create_assembly_under(&mut session, outer, "Inner");
    let mut editor = Editor::new();

    editor.select_node(Some(inner));
    assert_eq!(editor.creation_target(session.project()), root, "the scene root is the default parent");
    editor.start_drawing(DrawTool::Line);
    editor.drawing_point([Length::ZERO, Length::ZERO]).expect("start");
    editor.drawing_point([Length::from_millimetres(300).expect("x"), Length::ZERO]).expect("end");
    let drawn = editor.commit_drawing(&mut session, Placement::IDENTITY, text::Lang::En).expect("commit the line");
    assert_eq!(session.project().parent_of(drawn.object), Some(root), "a drawing lands at the root");

    editor.select_node(Some(inner));
    editor.create_assembly(&mut session, root).expect("create the assembly");
    let created_assembly = editor.selected_node().expect("the new assembly");
    assert_eq!(session.project().parent_of(created_assembly), Some(root), "an assembly lands at the root");

    editor.select_node(Some(inner));
    let created_primitive = draw_sphere(
        &mut editor,
        &mut session,
        [Length::ZERO, Length::ZERO],
        [Length::from_millimetres(100).expect("radius"), Length::ZERO],
    );
    assert_eq!(session.project().parent_of(created_primitive), Some(root), "a primitive lands at the root");

    editor.select_node(Some(inner));
    editor.create_camera(&mut session, root).expect("create the camera");
    let created_camera = editor.selected_node().expect("the new camera");
    assert_eq!(session.project().parent_of(created_camera), Some(root), "a camera lands at the root");

    editor.select_node(Some(inner));
    editor.create_light(&mut session, root).expect("create the light");
    let created_light = editor.selected_node().expect("the new light");
    assert_eq!(session.project().parent_of(created_light), Some(root), "a light lands at the root");

    for created in [created_assembly, created_primitive, created_camera, created_light] {
        assert_ne!(session.project().parent_of(created), Some(inner), "the selected container receives nothing");
    }
    assert!(session.project().panel(panel).is_some(), "the rest of the document is untouched");
}

#[test]
fn identical_created_objects_take_numbers_of_their_own() {
    // Three spheres in one root: the tree, the card and the undo history read their names, so the
    // second and the third cannot be the first one's (X63).
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let radius = Length::from_millimetres(100).expect("radius");
    let mut names = Vec::new();
    for _ in 0..3 {
        let id = draw_sphere(&mut editor, &mut session, [Length::ZERO, Length::ZERO], [radius, Length::ZERO]);
        names.push(session.project().node(id).map(|node| node.name().to_owned()).expect("the sphere is a node"));
    }
    assert_eq!(names, ["Sphere", "Sphere 2", "Sphere 3"], "a sphere names itself and its number: {names:?}");
}

#[test]
fn a_panel_at_the_root_is_refused_because_no_product_is_open() {
    let (project, panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let root = session.project().root().id();
    let mut editor = Editor::new();

    let refusal = plain_panel(&mut editor, &mut session, root).expect_err("a panel needs an open product");
    assert!(
        refusal.contains(text::Message::CreationNeedsProduct.text(crate::Lang::En)),
        "the refusal names the missing product: {refusal}"
    );
    assert_eq!(session.project().root().children().len(), 1, "nothing is written");
    assert!(!session.can_undo(), "a refusal records no history");
    assert!(session.project().panel(panel).is_some(), "the rest of the document is untouched");
}

#[test]
fn an_armed_container_receives_a_path_a_panel_and_a_primitive() {
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.create_product(&mut session, product_draft(), crate::Lang::En).expect("create the frame");
    let product = session.active_product().expect("the frame is open");
    let assembly = create_assembly_under(&mut session, product, "Frame");
    assert!(editor.arm_creation(session.project(), assembly), "a container can be armed");
    assert_eq!(editor.creation_parent_name(session.project()), Some("Frame"));
    assert_eq!(editor.creation_target(session.project()), assembly, "the armed container is the target");

    editor.start_drawing(DrawTool::Line);
    editor.drawing_point([Length::ZERO, Length::ZERO]).expect("start");
    editor.drawing_point([Length::from_millimetres(300).expect("x"), Length::ZERO]).expect("end");
    let drawn = editor.commit_drawing(&mut session, Placement::IDENTITY, text::Lang::En).expect("commit the line");
    assert_eq!(session.project().parent_of(drawn.object), Some(assembly), "the path lands in the arm");

    let target = editor.creation_target(session.project());
    plain_panel(&mut editor, &mut session, target).expect("create the panel");
    let created_panel = editor.selected_node().expect("the new panel");
    assert_eq!(session.project().parent_of(created_panel), Some(assembly), "the panel lands in the arm");

    assert!(
        !editor.arm_creation(session.project(), created_panel),
        "a panel cannot own children, so it cannot be armed"
    );
    assert_eq!(editor.creation_target(session.project()), assembly, "a refused arm changes nothing");

    let created_primitive = draw_sphere(
        &mut editor,
        &mut session,
        [Length::ZERO, Length::ZERO],
        [Length::from_millimetres(100).expect("radius"), Length::ZERO],
    );
    assert_eq!(session.project().parent_of(created_primitive), Some(assembly), "the primitive lands in the arm");
}

#[test]
fn clearing_the_arm_returns_creation_to_the_scene_root() {
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let root = session.project().root().id();
    let assembly = create_assembly_under(&mut session, root, "Frame");
    let mut editor = Editor::new();

    assert!(editor.arm_creation(session.project(), assembly));
    editor.clear_creation_parent();
    assert!(editor.creation_parent().is_none());
    assert!(editor.creation_parent_name(session.project()).is_none());
    assert_eq!(editor.creation_target(session.project()), root, "✕ restores the root");

    assert!(!editor.arm_creation(session.project(), root), "the root cannot be armed");
    assert_eq!(editor.creation_target(session.project()), root);
}

#[test]
fn deleting_the_armed_container_clears_the_arm() {
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let root = session.project().root().id();
    let outer = create_assembly_under(&mut session, root, "Outer");
    let inner = create_assembly_under(&mut session, outer, "Inner");
    let mut editor = Editor::new();

    assert!(editor.arm_creation(session.project(), inner));
    editor
        .apply_node_action(&mut session, NodeAction::Delete { node: outer }, text::Lang::En)
        .expect("delete the outer assembly");
    assert!(editor.creation_parent().is_none(), "deleting an ancestor of the arm clears it");
    assert_eq!(editor.creation_target(session.project()), root);
}

#[test]
fn a_refused_drawing_keeps_the_draft_and_the_selection() {
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_node(Some(Id::new(1).expect("root")));
    editor.start_drawing(DrawTool::Rectangle);
    editor.drawing_point([Length::ZERO, Length::ZERO]).expect("one corner");

    let revision = session.project().revision();
    assert!(editor.commit_drawing(&mut session, Placement::IDENTITY, text::Lang::En).is_err(), "one point is no path");
    assert!(editor.drawing().is_some(), "the draft stays");
    assert_eq!(session.project().revision(), revision);
    assert!(!session.can_undo());
}

#[test]
fn committing_without_a_draft_reports_it() {
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    assert!(editor.commit_drawing(&mut session, Placement::IDENTITY, text::Lang::En).is_err());
}

#[test]
fn an_open_polyline_commits_as_drawn() {
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.start_drawing(DrawTool::Polyline);
    editor.drawing_point([Length::ZERO, Length::ZERO]).expect("start");
    editor.drawing_point([Length::from_millimetres(400).expect("x"), Length::ZERO]).expect("middle");
    editor
        .drawing_point([Length::from_millimetres(400).expect("x"), Length::from_millimetres(300).expect("y")])
        .expect("end");
    let drawn = editor.commit_drawing(&mut session, Placement::IDENTITY, text::Lang::En).expect("commit the chain");
    let path = session.project().object_path(drawn.object).expect("a path object");
    assert!(!path.is_closed());
    assert_eq!(path.entries().len(), 2);
}

#[test]
fn a_sphere_is_drawn_as_its_round_and_keeps_the_radius() {
    // The sphere cell opens the sketch's circle method, so the first click is the centre and the
    // second the rim; the commit stores no path, because the circle's centre and radius are the
    // primitive's placement and its own number (ADR 0139).
    let (project, panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");

    editor.start_primitive_drawing(DrawTool::Sphere).expect("the sphere cell draws a round");
    assert_eq!(editor.drawing_intent(), DrawIntent::Primitive(PrimitiveKind::Sphere));
    assert!(editor.drawing().is_some_and(|draft| draft.tool() == DrawTool::Sphere), "the draft draws a circle");

    editor.drawing_point([mm(100), mm(50)]).expect("the centre");
    assert!(!editor.drawing().is_some_and(DrawDraft::is_finished), "one click is only the centre");
    editor.drawing_point([mm(400), mm(50)]).expect("a rim point 300 mm away");
    let drawn = editor.commit_drawing(&mut session, Placement::IDENTITY, crate::Lang::En).expect("the sphere commits");

    assert!(editor.drawing().is_none(), "the figure became the primitive and is not stored as a path");
    assert_eq!(editor.selected_node(), Some(drawn.object));
    let object = session.project().object(drawn.object).expect("object");
    assert_eq!(object.name(), "Sphere");
    assert_eq!(object.placement().translation(), DVec3::new(100.0, 50.0, 0.0), "the centre is the origin");
    let stored = object.geometry().as_primitive().expect("the parameters are stored");
    assert_eq!(stored.kind(), PrimitiveKind::Sphere);
    assert_eq!(stored.bounds_micrometres(), ([-300_000; 3], [300_000; 3]), "the radius is the drawn one");
    assert!(session.project().object_path(drawn.object).is_err(), "no circle is left beside the sphere");
    assert_eq!(session.project().revision().get(), 1, "one gesture is one command");
    assert!(session.project().panel(panel).is_some(), "the rest of the document is untouched");
}

#[test]
fn a_drawn_sphere_lands_on_its_centre_at_the_root_and_in_a_turned_container() {
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let root = session.project().root().id();
    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");
    // A container turned about Z and moved, so a parent-frame placement is not a world one.
    let parent_world = Placement::IDENTITY
        .with_translation(mm(-320), mm(150), mm(700))
        .expect("translation")
        .with_rotation_euler(EulerAngles { z: Degrees::from_millidegrees(40_000), ..EulerAngles::default() })
        .expect("rotation");
    let parent = create_assembly_placed_under(&mut session, root, "Frame", parent_world);
    // The work plane the sphere is drawn on: lifted above the floor and turned about Z.
    let plane = Placement::IDENTITY
        .with_translation(mm(200), mm(100), mm(900))
        .expect("translation")
        .with_rotation_euler(EulerAngles { z: Degrees::from_millidegrees(90_000), ..EulerAngles::default() })
        .expect("rotation");
    let centre = [mm(30), mm(40)];
    let rim = [mm(130), mm(40)];

    for armed in [None, Some(parent)] {
        let mut editor = Editor::new();
        if let Some(container) = armed {
            assert!(editor.arm_creation(session.project(), container), "the primitive lands in the container");
        }
        editor.start_primitive_drawing(DrawTool::Sphere).expect("the sphere cell draws a round");
        editor.drawing_point(centre).expect("the centre");
        editor.drawing_point(rim).expect("the rim");
        let before = session.project().revision();
        let drawn = editor.commit_drawing(&mut session, plane, crate::Lang::En).expect("the sphere commits");
        let what = if armed.is_some() { "in the container" } else { "at the root" };
        assert_eq!(session.project().revision(), before.checked_next().expect("revision"), "{what}: one command");
        assert_eq!(session.project().parent_of(drawn.object), Some(armed.unwrap_or(root)), "{what}: the parent");
        assert_eq!(session.project().pivot_local(drawn.object), Some(PivotLocal::ZERO), "{what}: the local zero");

        let object = session.project().object(drawn.object).expect("object");
        let stored = object.geometry().as_primitive().expect("the parameters are stored");
        assert_eq!(stored.bounds_micrometres(), ([-100_000; 3], [100_000; 3]), "{what}: the rim's distance");

        let world = session.project().world_placement(drawn.object).expect("world placement");
        // The plane's own rotation carries the centre into the world, so the sphere sits where the
        // person clicked rather than at the plane's origin.
        let expected = plane.transform_point(DVec3::new(30.0, 40.0, 0.0));
        assert!(
            (world.translation() - expected).length() < 1e-9,
            "{what}: the centre is under the pointer, was {:?}",
            world.translation()
        );
        assert!(world.rotation().dot(plane.rotation()).abs() >= 1.0 - 1e-12, "{what}: the plane rotation");
        if armed.is_none() {
            assert_eq!(object.placement().translation(), world.translation(), "at the root the placement is world");
        } else {
            assert!(!object.placement().same_transform(plane), "the container stores a relative placement");
        }

        session.undo().expect("one undo removes the sphere");
        assert!(session.project().object(drawn.object).is_none(), "{what}: the undo removed the sphere");
    }
    assert!(session.project().container(parent).is_some(), "the container is its own undo entry");
}

#[test]
fn only_a_tool_that_places_a_primitive_starts_one() {
    // A map row is data, so a tool the sphere cell does not carry is refused instead of starting a
    // draft that would commit somewhere else.
    let mut editor = Editor::new();
    assert!(editor.start_primitive_drawing(DrawTool::Circle).is_err(), "a sketch circle places no sphere");
    assert!(editor.drawing().is_none(), "a refused arm starts no draft");
    assert_eq!(DrawTool::Sphere.primitive_kind(), Some(PrimitiveKind::Sphere));
    assert_eq!(DrawTool::SphereDiameter.primitive_kind(), Some(PrimitiveKind::Sphere));
    assert_eq!(DrawTool::SphereThreePoints.primitive_kind(), Some(PrimitiveKind::Sphere));
    assert_eq!(DrawTool::Rectangle.primitive_kind(), None);
}

#[test]
fn the_sphere_cell_writes_nothing_until_the_round_is_committed() {
    let session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();
    let revision = session.project().revision();
    editor.start_primitive_drawing(DrawTool::Sphere).expect("the sphere cell draws a round");
    editor.drawing_point([Length::ZERO, Length::ZERO]).expect("the centre");
    assert_eq!(session.project().revision(), revision, "the round is view state");
    assert!(!session.can_undo(), "no half figure entered the undo history");
    editor.cancel_drawing();
    assert!(editor.drawing().is_none(), "Escape drops the round");
    assert_eq!(session.project().revision(), revision, "and leaves the document as it was");
}

#[test]
fn a_drawn_sphere_names_and_shapes_itself() {
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");
    let id = draw_sphere(&mut editor, &mut session, [mm(0), mm(0)], [mm(100), mm(0)]);
    let object = session.project().object(id).expect("object");
    assert_eq!(object.name(), "Sphere");
    let stored = object.geometry().as_primitive().expect("the parameters are stored");
    assert_eq!(stored.kind(), PrimitiveKind::Sphere);
    assert_eq!(
        stored.vertex_count() as u32,
        2 + DEFAULT_SEGMENTS * (DEFAULT_BANDS - 1),
        "the counts follow the default tessellation the card edits"
    );
    assert!(object.geometry().as_mesh().is_none(), "the mesh is derived");
}

/// A project whose root holds one closed path object.
fn path_project(closed: bool) -> (Project, Id) {
    let mut project = sample_project();
    let root = project.root().id();
    let millimetres = |value: i64| Length::from_millimetres(value).expect("length");
    let path = Path::rectangle([millimetres(0), millimetres(0)], [millimetres(600), millimetres(400)])
        .expect("a rectangle path");
    let path = if closed {
        path
    } else {
        let segments = path.segments().take(2).collect::<Vec<_>>();
        Path::new(segments, false).expect("an open chain")
    };
    let id = project.add_object(root, "Drawing", Placement::IDENTITY, Geometry::Path(path)).expect("path object");
    (project, id)
}

#[test]
fn the_extrude_action_turns_a_closed_path_into_the_body_that_owns_it() {
    let (project, path) = path_project(true);
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_node(Some(path));
    let height = Length::from_millimetres(18).expect("height");
    let children_before = session.project().root().children().len();

    editor.extrude(&mut session, path, height, text::Lang::En).expect("extrude the path");
    assert_eq!(editor.selected_node(), Some(path), "the node becomes the body in place");
    let object = session.project().object(path).expect("object");
    assert_eq!(object.name(), "Drawing", "the node keeps its name");
    let constructive = object.geometry().as_constructive().expect("a constructive body");
    assert_eq!(constructive.height(), Some(height));
    assert!(constructive.path().is_closed(), "the body owns the closed drawing");
    assert_eq!(session.project().root().children().len(), children_before, "no sibling body is left behind");
    assert!(session.project().object_path(path).is_err(), "the drawing is the body now");
    let revision = session.project().revision();
    assert!(
        editor.extrude(&mut session, path, height, text::Lang::En).is_err(),
        "a body is not extruded a second time"
    );
    assert_eq!(session.project().revision(), revision, "the refused extrusion changes nothing");
}

#[test]
fn the_extrude_action_turns_a_drawing_of_two_rings_into_two_bodies_in_one_entry() {
    // The Extrude cell is one press for the whole drawing: a set of two pieces becomes two bodies,
    // the node the maker selected keeps the first of them, and the sibling lands beside it — one
    // undo entry for the pair (X100).
    let mut project = sample_project();
    let root = project.root().id();
    let left = Path::rectangle([millimetres(0), millimetres(0)], [millimetres(40), millimetres(20)]).expect("ring");
    let right = Path::rectangle([millimetres(60), millimetres(0)], [millimetres(100), millimetres(20)]).expect("ring");
    let set = model::Contours::new(vec![left, right]).expect("a drawing of two rings");
    let drawing = project.add_object(root, "Union", Placement::IDENTITY, Geometry::Contours(set)).expect("a set");
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_node(Some(drawing));
    let height = Length::from_millimetres(18).expect("height");

    editor.extrude(&mut session, drawing, height, text::Lang::En).expect("extrude the drawing");

    assert_eq!(editor.selected_node(), Some(drawing), "the selection stays on the node it was on");
    let body = session
        .project()
        .object(drawing)
        .and_then(|object| object.geometry().as_constructive())
        .expect("the first ring is a body");
    assert_eq!(body.height(), Some(height));
    let bodies = session
        .project()
        .root()
        .children()
        .iter()
        .filter_map(|child| child.as_object())
        .filter(|object| object.geometry().as_constructive().is_some())
        .count();
    assert_eq!(bodies, 2, "one body per ring");
    session.undo().expect("one entry takes both bodies back");
    assert_eq!(
        session.project().object_contours(drawing).map(model::Contours::len),
        Ok(2),
        "the drawing is back, whole"
    );
}

#[test]
fn a_pulled_height_becomes_the_next_extrusions_default() {
    let (project, path) = path_project(true);
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_node(Some(path));
    editor
        .extrude(&mut session, path, Length::from_millimetres(100).expect("height"), text::Lang::En)
        .expect("extrude the path");
    assert_eq!(
        editor.extrude_height(),
        Length::from_millimetres(crate::toolbars::DEFAULT_EXTRUDE_HEIGHT_MM).expect("height"),
        "the ribbon starts at the default"
    );

    let height = Length::from_millimetres(240).expect("height");
    editor.set_extrude_height(&mut session, path, height).expect("raise the body");
    assert_eq!(editor.extrude_height(), height, "the next extrusion starts at the pulled height");
    let body = session.project().object(path).and_then(|object| object.geometry().as_constructive()).expect("a body");
    assert_eq!(body.height(), Some(height));

    let revision = session.project().revision();
    assert!(editor.set_extrude_height(&mut session, path, Length::ZERO).is_err(), "a zero height is refused");
    assert_eq!(session.project().revision(), revision, "a refused height changes nothing");
    assert_eq!(editor.extrude_height(), height, "a refused height leaves the default alone");
}

#[test]
fn one_undo_restores_the_drawing_a_body_came_from() {
    let (project, path) = path_project(true);
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_node(Some(path));
    editor
        .extrude(&mut session, path, Length::from_millimetres(18).expect("height"), text::Lang::En)
        .expect("extrude the path");

    undo(&mut session, &mut editor);
    assert!(session.project().object_path(path).is_ok(), "undo restores the drawing");
    assert_eq!(editor.selected_node(), Some(path), "the node never left the tree");
    assert!(!session.can_undo(), "one extrusion is one undo step");
}

#[test]
fn an_open_path_is_refused_with_a_readable_reason() {
    let (project, path) = path_project(false);
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let revision = session.project().revision();
    let error = editor
        .extrude(&mut session, path, Length::from_millimetres(18).expect("height"), text::Lang::En)
        .expect_err("an open chain is no ring");
    assert!(error.contains("open path"), "the message names the problem: {error}");
    assert_eq!(session.project().revision(), revision, "a refused extrusion changes nothing");
    assert!(!session.can_undo());
}

#[test]
fn a_body_keeps_the_paths_placement_and_frame() {
    let (project, path) = path_project(true);
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let placement = Placement::IDENTITY
        .with_translation(
            Length::from_millimetres(100).expect("x"),
            Length::from_millimetres(50).expect("y"),
            Length::ZERO,
        )
        .expect("placement");
    let params =
        crate::command::json(&engine::NodePlacementSet { node: path, placement, unmeasured: false }).expect("params");
    session.dispatch(engine::node_cmds::NODE_PLACEMENT_SET_ID, &params).expect("move the drawing");
    editor.extrude(&mut session, path, Length::from_millimetres(18).expect("height"), text::Lang::En).expect("extrude");
    let body = editor.selected_node().expect("the body");
    assert_eq!(session.project().node(body).expect("body node").placement(), placement);
}

#[test]
fn the_ribbon_hands_a_new_polygon_the_default_side_count() {
    // The side count is a typed default (U76): the ribbon starts the figure at six sides and the
    // object card's `Sides` field is the editor for the finished polygon.
    let mut editor = Editor::new();
    let sides = editor.polygon_sides();
    assert_eq!(sides, DEFAULT_POLYGON_SIDES);
    editor.start_shortcut(DrawTool::RegularPolygon, sides);
    assert_eq!(editor.drawing().map(|draft| draft.sides()), Some(DEFAULT_POLYGON_SIDES));
}

#[test]
fn the_toolbar_creates_the_primitive_at_the_scene_root() {
    let (project, panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let root = Id::new(1).expect("root");
    editor.select_node(Some(root));
    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");
    draw_sphere(&mut editor, &mut session, [mm(0), mm(0)], [mm(200), mm(0)]);
    let sphere = editor.selected_node().expect("the new primitive is selected");
    assert!(session.project().object(sphere).is_some());
    assert!(session.project().panel(panel).is_some());
    assert_eq!(session.project().parent_of(sphere), Some(root));
    assert!(editor.initialized, "the fresh selection survives the next frame");
}

#[test]
fn the_drawing_shortcuts_name_their_tool() {
    let cases = [
        (egui::Key::L, false, DrawTool::Line),
        (egui::Key::P, false, DrawTool::Polyline),
        (egui::Key::A, false, DrawTool::Arc),
        (egui::Key::A, true, DrawTool::ArcFromCenter),
        (egui::Key::R, false, DrawTool::Rectangle),
        (egui::Key::R, true, DrawTool::RectangleFromCenter),
        (egui::Key::D, true, DrawTool::RectangleFromCenterDirected),
        (egui::Key::C, false, DrawTool::Circle),
        (egui::Key::C, true, DrawTool::CircleThreePoints),
        (egui::Key::N, false, DrawTool::RegularPolygon),
    ];
    let mut editor = Editor::new();
    for (key, shift, tool) in cases {
        let shortcut = crate::toolbars::Shortcut { key, shift };
        assert_eq!(
            crate::toolbars::shortcut(tool),
            Some(shortcut),
            "{} starts {}",
            key.name(),
            tool.label().text(text::Lang::En)
        );
        editor.start_drawing(tool);
        assert_eq!(editor.drawing().map(DrawDraft::tool), Some(tool));
        editor.cancel_drawing();
    }
    assert!(editor.drawing().is_none());
}

#[test]
fn entering_one_edit_mode_leaves_the_other() {
    let (mut project, cube) = cube_project();
    let width = Length::from_millimetres(700).expect("width");
    let height = Length::from_millimetres(500).expect("height");
    let ring = Contour::from_polygon(vec![
        [Length::ZERO, Length::ZERO],
        [width, Length::ZERO],
        [width, height],
        [Length::ZERO, height],
    ])
    .expect("ring");
    let root = project.root().id();
    let panel = project
        .add_panel_contour(root, "Top", &ring, None, sample_panel_thickness(), Placement::IDENTITY)
        .expect("contour panel");

    let mut editor = Editor::new();
    editor.select_node(Some(cube));
    assert!(editor.start_mesh_edit(&project));
    editor.select_node(Some(panel));
    assert!(editor.start_contour_edit(&project, ContourTarget::Panel(panel)));
    assert!(editor.mesh_edit().is_none(), "contour editing replaces mesh editing");

    editor.select_node(Some(cube));
    assert!(editor.start_mesh_edit(&project));
    assert!(editor.contour_edit().is_none(), "mesh editing replaces contour editing");
}

#[test]
fn vertex_selection_replaces_toggles_and_prunes_stale_indices() {
    let (project, cube) = cube_project();
    let mut editor = Editor::new();
    assert!(!editor.select_mesh_vertex(0, false), "not in mesh mode");
    editor.clear_mesh_vertices();

    editor.select_node(Some(cube));
    assert!(editor.start_mesh_edit(&project));
    assert!(editor.select_mesh_vertex(3, false));
    assert!(editor.select_mesh_vertex(4, true));
    assert_eq!(editor.mesh_edit().map(MeshEdit::vertices), Some([3, 4].as_slice()));
    assert!(editor.select_mesh_vertex(3, true));
    assert_eq!(editor.mesh_edit().map(MeshEdit::vertices), Some([4].as_slice()));

    assert!(editor.select_mesh_vertex(8, true));
    assert_eq!(editor.mesh_edit().map(MeshEdit::vertices), Some([4, 8].as_slice()));
    editor.retain_mesh_edit(&project);
    assert_eq!(editor.mesh_edit().map(MeshEdit::vertices), Some([4].as_slice()), "vertex 8 is outside the cube");

    editor.clear_mesh_vertices();
    assert_eq!(editor.mesh_edit().map(MeshEdit::vertices), Some([].as_slice()));
}

#[test]
fn face_selection_replaces_toggles_and_prunes_stale_indices() {
    let (project, cube) = cube_project();
    let mut editor = Editor::new();
    assert!(!editor.select_mesh_face(0, false), "not in mesh mode");

    editor.select_node(Some(cube));
    assert!(editor.start_mesh_edit(&project));
    assert_eq!(editor.mesh_edit().map(MeshEdit::element), Some(MeshElement::Vertex));
    editor.set_mesh_element(MeshElement::Face);
    assert_eq!(editor.mesh_edit().map(MeshEdit::element), Some(MeshElement::Face));

    assert!(editor.select_mesh_face(2, false));
    assert!(editor.select_mesh_face(4, true));
    assert_eq!(editor.mesh_edit().map(MeshEdit::faces), Some([2, 4].as_slice()));
    assert!(editor.select_mesh_face(2, true));
    assert_eq!(editor.mesh_edit().map(MeshEdit::faces), Some([4].as_slice()));

    assert!(editor.select_mesh_face(6, true));
    assert_eq!(editor.mesh_edit().map(MeshEdit::faces), Some([4, 6].as_slice()));
    editor.retain_mesh_edit(&project);
    assert_eq!(editor.mesh_edit().map(MeshEdit::faces), Some([4].as_slice()), "face 6 is outside the cube");

    editor.clear_mesh_faces();
    assert_eq!(editor.mesh_edit().map(MeshEdit::faces), Some([].as_slice()));
}

#[test]
fn switching_element_clears_the_selection_of_the_other_kind() {
    let (project, cube) = cube_project();
    let mut editor = Editor::new();
    editor.select_node(Some(cube));
    assert!(editor.start_mesh_edit(&project));

    assert!(editor.select_mesh_vertex(1, false));
    editor.set_mesh_element(MeshElement::Face);
    assert_eq!(editor.mesh_edit().map(MeshEdit::vertices), Some([].as_slice()));

    assert!(editor.select_mesh_face(0, false));
    editor.set_mesh_element(MeshElement::Vertex);
    assert_eq!(editor.mesh_edit().map(MeshEdit::faces), Some([].as_slice()));
}

#[test]
fn picking_replaces_the_tree_selection_and_an_empty_click_clears_it() {
    let mut editor = Editor::new();
    assert_eq!(editor.selected_node(), None);
    assert!(editor.selected_nodes().is_empty());
    let node = Id::new(2).expect("id");
    editor.select_node(Some(node));
    assert_eq!(editor.selected_node(), Some(node));
    assert_eq!(editor.selected_nodes(), [node], "the primary is the only selected node");
    editor.select_node(None);
    assert_eq!(editor.selected_node(), None);
    assert!(editor.selected_nodes().is_empty());
}

/// The shell's undo, with the editor's view state pruned the way a frame prunes it.
///
/// The tree toolbar no longer carries undo; the header and the palette do, so a test that used
/// the tree action calls the session directly and keeps the selection consistent.
fn undo(session: &mut Session, editor: &mut Editor) {
    session.undo().expect("undo");
    editor.selection.retain_existing(session.project());
    editor.retain_open(session.project());
    editor.retain_creation_parent(session.project());
}

fn grouped_project() -> (Project, Id, Id, Id) {
    let mut project = sample_project();
    let shelf = Id::new(2).expect("shelf id");
    let drawer = Id::new(3).expect("drawer id");
    let group = project.group_nodes(&[shelf, drawer], "Group").expect("group siblings");
    (project, group, drawer, Id::new(4).expect("front id"))
}

#[test]
fn a_viewport_click_selects_the_outermost_closed_container() {
    let (project, group, _drawer, front) = grouped_project();
    let mut editor = Editor::new();

    editor.select_viewport_hit(&project, None, Some(front), Pick::Replace);
    assert_eq!(editor.selected_node(), Some(group));
    assert!(!editor.open.contains(&group));

    let mut project = project;
    let extra = project
        .add_panel(
            project.root().id(),
            "Top",
            PanelCreate::default_nominal_size().expect("size"),
            None,
            Length::from_millimetres(18).expect("thickness"),
            Placement::IDENTITY,
        )
        .expect("add top panel");
    editor.select_viewport_hit(&project, None, Some(extra), Pick::Replace);
    assert_eq!(editor.selected_node(), Some(extra));

    editor.select_viewport_hit(&project, None, None, Pick::Replace);
    assert_eq!(editor.selected_node(), None);

    editor.select_viewport_hit(&project, None, Some(Id::new(999).expect("id")), Pick::Replace);
    assert_eq!(editor.selected_node(), None);
}

#[test]
fn a_modified_viewport_click_builds_the_selection_order() {
    // U102: the viewport reads the same two modifiers the tree row does. Shift appends the node the
    // click resolved to — the closed container, not the board under the pointer — and a second
    // Shift-click on the same board toggles that container back out; Ctrl removes one member.
    let project = sample_project();
    let shelf = Id::new(2).expect("the sample shelf");
    let drawer = Id::new(3).expect("the sample drawer");
    let front = Id::new(4).expect("the panel inside the drawer");
    let mut editor = Editor::new();

    editor.select_viewport_hit(&project, None, Some(shelf), Pick::Replace);
    assert_eq!(editor.selected_nodes(), [shelf]);

    editor.select_viewport_hit(&project, None, Some(front), Pick::Add);
    assert_eq!(editor.selected_nodes(), [shelf, drawer], "Shift appends the container the click resolved to");
    assert_eq!(editor.selected_node(), Some(drawer), "and the added node is the primary");

    editor.select_viewport_hit(&project, None, Some(front), Pick::Add);
    assert_eq!(editor.selected_nodes(), [shelf], "a second Shift-click on the same board toggles it out");

    editor.select_viewport_hit(&project, None, Some(drawer), Pick::Remove);
    assert_eq!(editor.selected_nodes(), [shelf], "Ctrl on a node that is not selected changes nothing");

    editor.select_viewport_hit(&project, None, Some(front), Pick::Add);
    editor.select_viewport_hit(&project, None, Some(drawer), Pick::Remove);
    assert_eq!(editor.selected_nodes(), [shelf], "Ctrl removes one member and only it");

    editor.select_viewport_hit(&project, None, Some(drawer), Pick::Replace);
    editor.select_viewport_hit(&project, None, None, Pick::Add);
    assert_eq!(editor.selected_nodes(), [drawer], "a modified click on empty space changes nothing");

    editor.select_viewport_hit(&project, None, Some(shelf), Pick::Replace);
    assert_eq!(editor.selected_nodes(), [shelf], "a plain click replaces the order");

    editor.select_viewport_hit(&project, None, None, Pick::Replace);
    assert!(editor.selected_nodes().is_empty(), "and a plain click on empty space clears it");
}

/// A session whose shelf carries a joint that names the fixture's front.
fn jointed_session() -> (Session, Id, Id) {
    let mut project = sample_project();
    let shelf = Id::new(2).expect("the shelf");
    let front = Id::new(4).expect("the front");
    let edge = MachiningAnchor::Edge { edge: model::EdgeRef::Rect { edge: model::EdgeId::new(1).expect("an edge") } };
    let joint = project
        .add_connection(model::ConnectionDraft {
            fastener: model::ItemId::new(1, 302).expect("the starter's dowel"),
            joints: vec![model::Joint::new(shelf, edge), model::Joint::new(front, MachiningAnchor::face(FaceSide::B))],
            span: model::FastenSpan::Whole,
            rule: None,
            plug: model::Plug::Auto,
            patch: false,
        })
        .expect("a joint on the shelf");
    (Session::with_directory(project, catalog::default_catalogue().expect("the starter package")), joint, shelf)
}

#[test]
fn a_click_on_a_joints_fastener_selects_the_joint_alone() {
    // U159: a joint is a record and not a node, so the selection carries it beside the node list. The
    // fastener a joint places is drawn under the joint's own id, so the click names the record the
    // card edits instead of the board the fastener is drilled into.
    let (mut session, joint, shelf) = jointed_session();
    let mut editor = Editor::new();

    editor.select_viewport_hit(session.project(), None, Some(shelf), Pick::Replace);
    assert_eq!(editor.selected_node(), Some(shelf));

    editor.select_viewport_hit(session.project(), None, Some(joint), Pick::Replace);
    assert_eq!(editor.selection.joint(), Some(joint), "the click named the joint");
    assert_eq!(editor.selected_node(), None, "a joint is not a node and stands alone");
    assert!(editor.selected_nodes().is_empty());

    // The joint and the nodes are one selection: a click on a board takes the joint back out, and a
    // modified click on a joint still picks it alone, because it has no set to join.
    editor.select_viewport_hit(session.project(), None, Some(shelf), Pick::Replace);
    assert_eq!(editor.selection.joint(), None);
    assert_eq!(editor.selected_node(), Some(shelf));
    editor.select_viewport_hit(session.project(), None, Some(joint), Pick::Add);
    assert_eq!(editor.selection.joint(), Some(joint));
    assert!(editor.selected_nodes().is_empty(), "Shift does not add a joint to a node set");

    // The card's own row names the same joint, and a joint the document lost leaves the selection.
    editor.pick_node(shelf, Pick::Replace);
    editor.pick_joint(joint);
    assert_eq!(editor.selection.joint(), Some(joint));
    let params = engine::ConnectionRemove { connection: joint };
    session
        .dispatch(engine::CONNECTION_REMOVE_ID, &serde_json::to_value(params).expect("the parameters"))
        .expect("the joint is removed");
    editor.selection.retain_existing(session.project());
    assert_eq!(editor.selection.joint(), None, "a joint the document lost is not selected");
}

#[test]
fn the_card_of_a_selected_joint_is_the_host_boards_card() {
    // U159: a click on a joint's line reaches the card that lists it, so the card a person reads is
    // the host board's, with the joint named inside it.
    let (mut session, joint, _shelf) = jointed_session();
    let mut editor = Editor::new();
    editor.pick_joint(joint);
    editor.set_panel_category(crate::PanelCategory::Fasteners);
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    crate::set_language(&ctx, crate::Lang::En);
    // A card starts folded, so the helper presses every header the way a person opens it (U143).
    let output = crate::section::opening::card(
        &ctx,
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(340.0, 2600.0)),
        |ui| {
            ui.set_max_width(300.0);
            editor.show_card(ui, &mut session, None, None, egui::Rect::NOTHING);
        },
    );
    let texts = painted_texts(&output.shapes);
    assert!(
        texts.iter().any(|text| text.contains("Remove the joint")),
        "the host's card lists the joint a click named: {texts:?}"
    );
    assert!(texts.iter().any(|text| text.contains("Dowel")), "with the record it is bought as: {texts:?}");
}

/// Every text one frame painted, in draw order.
fn painted_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(shape, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in shapes {
        walk(&clipped.shape, &mut out);
    }
    out
}

/// A project holding one product with a shelf inside it.
fn product_project() -> (Project, Id, Id) {
    let mut project = sample_project();
    let root = project.root().id();
    let product = project
        .add_product(
            root,
            "Base cabinet",
            ClassCode::GENERAL_PRODUCT,
            Envelope::new(millimetres(600), millimetres(560), millimetres(720)).expect("a valid box"),
            Placement::IDENTITY,
        )
        .expect("add the product");
    let shelf = project
        .add_panel(
            product,
            "Shelf",
            PanelCreate::default_nominal_size().expect("a size"),
            None,
            sample_panel_thickness(),
            Placement::IDENTITY,
        )
        .expect("add the shelf");
    (project, product, shelf)
}

fn product_draft() -> crate::product_card::ProductDraft {
    crate::product_card::ProductDraft {
        envelope: Envelope::new(millimetres(600), millimetres(560), millimetres(720)).expect("a valid box"),
        class: ClassCode::GENERAL_PRODUCT,
    }
}

#[test]
fn creating_a_frame_opens_it_and_the_next_panel_lands_inside() {
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();

    editor.create_product(&mut session, product_draft(), crate::Lang::En).expect("create the frame");
    let product = session.active_product().expect("the new frame is open");
    assert_eq!(session.project().products(), vec![product]);
    let container = session.project().container(product).expect("the product is a container");
    assert_eq!(container.name(), "General product", "the placeholder class names the piece");
    assert_eq!(container.class(), ClassCode::GENERAL_PRODUCT);
    assert_eq!(container.placement().translation().length(), 0.0, "the first frame stands at the origin");
    assert_eq!(
        container.envelope(),
        Some(&Envelope::new(millimetres(600), millimetres(560), millimetres(720)).expect("a valid box"))
    );
    assert_eq!(editor.selected_node(), Some(product), "the new frame is selected");
    assert_eq!(editor.creation_target(session.project()), product, "the frame is armed for parts");

    let target = editor.creation_target(session.project());
    plain_panel(&mut editor, &mut session, target).expect("create the next panel");
    let panel = editor.selected_node().expect("the new panel is selected");
    assert_eq!(session.project().parent_of(panel), Some(product), "the part is born inside the open product");
}

#[test]
fn a_second_frame_stands_beside_the_first_one_and_opens_in_turn() {
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();
    editor.create_product(&mut session, product_draft(), crate::Lang::En).expect("the first frame");
    let first = session.active_product().expect("the first frame is open");
    editor.create_product(&mut session, product_draft(), crate::Lang::En).expect("the second frame");
    let second = session.active_product().expect("the second frame is open");
    assert_ne!(first, second);
    assert_eq!(session.active_product(), Some(second), "opening another product replaces the first");

    let first_box = session.project().container(first).and_then(Container::envelope).expect("the first box");
    let second_box = session.project().container(second).and_then(Container::envelope).expect("the second box");
    assert_eq!(first_box, second_box);
    assert_eq!(
        session.project().container(second).expect("the product").placement().translation().x,
        600.0,
        "the second frame stands beside the first, clear of it"
    );
}

#[test]
fn a_double_click_opens_the_product_that_owns_the_hit_and_a_loose_part_opens_none() {
    let (project, product, shelf) = product_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();

    assert!(editor.enter_viewport_level(&mut session, Some(shelf)), "a click in the product opens it");
    assert_eq!(session.active_product(), Some(product));
    assert_eq!(editor.creation_target(session.project()), product, "the product receives the next part");

    // A part that belongs to no product selects itself and opens nothing.
    let loose = Session::with_directory(sample_project(), sample_catalog());
    let mut loose = loose;
    let mut editor = Editor::new();
    assert!(!editor.enter_viewport_level(&mut loose, Some(Id::new(2).expect("the sample panel"))));
    assert_eq!(loose.active_product(), None, "a loose part never opens a product");
}

#[test]
fn the_tree_click_opens_and_closes_the_working_product() {
    let (project, product, _shelf) = product_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();

    editor.apply_node_action(&mut session, NodeAction::OpenProduct { node: product }, crate::Lang::En).expect("open");
    assert_eq!(session.active_product(), Some(product));
    assert_eq!(editor.creation_target(session.project()), product);

    editor.apply_node_action(&mut session, NodeAction::CloseProduct, crate::Lang::En).expect("close");
    assert_eq!(session.active_product(), None);
    assert_eq!(editor.creation_target(session.project()), session.project().root().id());
}

#[test]
fn double_click_enters_one_level_and_reveals_the_child_under_the_pointer() {
    let (project, group, drawer, front) = grouped_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();

    assert!(!editor.enter_viewport_level(&mut session, Some(front)), "a group opens no product");
    assert_eq!(editor.selected_node(), Some(drawer));
    assert!(editor.open.contains(&group));

    editor.enter_viewport_level(&mut session, Some(front));
    assert_eq!(editor.selected_node(), Some(front));
    assert!(editor.open.contains(&drawer));

    editor.enter_viewport_level(&mut session, Some(front));
    assert_eq!(editor.selected_node(), Some(front), "a panel has no level to enter");
}

#[test]
fn find_in_tree_clears_the_filter_and_asks_for_the_selection_without_a_revision() {
    let session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();
    let before = session.project().revision();
    let front = Id::new(4).expect("front id");

    assert!(!editor.find_in_tree(session.project()), "no selection does nothing");
    editor.tree_filter = crate::scene_tree::Filter {
        search: "nothing".to_owned(),
        kind: Some(model::StructuralKind::Panel),
        missing_material: true,
        ..crate::scene_tree::Filter::default()
    };
    editor.select_node(Some(front));
    assert!(editor.find_in_tree(session.project()), "a selected node asks the tree to reveal it");
    assert!(editor.tree_filter.is_empty(), "the search and filters are cleared");
    assert_eq!(editor.tree_reveal, Some(front), "the tree receives the target");
    assert_eq!(session.project().revision(), before, "finding in the tree writes no revision");

    editor.tree_reveal = None;
    editor.select_node(Some(Id::new(999).expect("id")));
    assert!(!editor.find_in_tree(session.project()), "a nonexistent node does nothing");
    assert_eq!(editor.tree_reveal, None);
    editor.select_node(Some(session.project().root().id()));
    assert!(!editor.find_in_tree(session.project()), "the root has no row to reveal");
}

#[test]
fn the_inspector_enter_group_opens_the_group_and_selects_its_first_child_without_a_revision() {
    let (project, group, _drawer, _front) = grouped_project();
    let first = project.container(group).and_then(|container| container.children().first()).map(|node| node.id());
    let mut session = Session::with_directory(project, sample_catalog());
    let before = session.project().revision();
    let mut editor = Editor::new();

    editor.enter_group(&mut session, group);
    assert!(editor.open.contains(&group), "the group opens as a viewport level");
    assert_eq!(editor.selected_node(), first, "its first child is selected");
    assert_eq!(session.project().revision(), before, "entering a group writes no document revision");
}

#[test]
fn escape_closes_one_level_and_returns_to_the_parent_container() {
    let (project, group, drawer, front) = grouped_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();

    assert!(!editor.exit_level(&mut session), "nothing is open yet");
    assert_eq!(editor.selected_node(), None, "nothing is open yet");

    editor.enter_viewport_level(&mut session, Some(front));
    editor.enter_viewport_level(&mut session, Some(front));
    assert_eq!(editor.selected_node(), Some(front));

    assert!(!editor.exit_level(&mut session));
    assert_eq!(editor.selected_node(), Some(drawer));
    assert!(!editor.open.contains(&drawer));
    assert!(editor.open.contains(&group));

    assert!(!editor.exit_level(&mut session));
    assert_eq!(editor.selected_node(), Some(group));
    assert!(!editor.open.contains(&group));

    assert!(!editor.exit_level(&mut session));
    assert_eq!(editor.selected_node(), Some(group), "the top level stays selected");
}

#[test]
fn escape_leaves_the_open_product_and_a_loose_node_never_closes_it() {
    // X38: an open product exposes its parts like an open group, so the key that leaves a group has
    // to leave the product too — and only when the selection is inside it.
    let (project, product, shelf) = product_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();

    assert!(editor.enter_viewport_level(&mut session, Some(shelf)), "a click in the product opens it");
    editor.select_viewport_hit(session.project(), session.active_product(), Some(shelf), Pick::Replace);
    assert_eq!(editor.selected_node(), Some(shelf), "an open product exposes its part to the click");

    let loose = Id::new(2).expect("the sample shelf beside the product");
    editor.select_node(Some(loose));
    assert!(!editor.exit_level(&mut session), "a node outside the product closes nothing");
    assert_eq!(session.active_product(), Some(product), "and the product stays open");

    editor.select_node(Some(shelf));
    assert!(editor.exit_level(&mut session), "the part closes the product it belongs to");
    assert_eq!(session.active_product(), None);
    assert_eq!(editor.selected_node(), Some(product), "the selection returns to the piece");
    assert_eq!(editor.creation_target(session.project()), session.project().root().id(), "and its arm is gone");
}

#[test]
fn creating_a_primitive_dispatches_the_primitive_command_and_selects_it() {
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();

    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");
    draw_sphere(&mut editor, &mut session, [mm(0), mm(0)], [mm(200), mm(0)]);

    let id = editor.selected_node().expect("the new object is selected");
    let object = session.project().object(id).expect("object");
    assert_eq!(object.name(), "Sphere", "the new object is named after its shape");
    let primitive = object.geometry().as_primitive().expect("the parameters are stored");
    assert_eq!(
        primitive.mesh_counts(),
        (
            2 + DEFAULT_SEGMENTS as usize * (DEFAULT_BANDS as usize - 1),
            DEFAULT_SEGMENTS as usize * DEFAULT_BANDS as usize
        )
    );
    assert_eq!(session.project().revision().get(), 1, "one command is one revision");

    undo(&mut session, &mut editor);
    assert_eq!(editor.selected_node(), None, "undo drops the selection of a vanished object");
    assert!(session.project().object(id).is_none());
}

#[test]
fn a_frame_draft_that_is_cancelled_writes_nothing() {
    let (project, _panel) = contour_panel_project();
    let session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    draw_the_frame_box(&mut editor);
    editor.cancel_box();
    assert!(editor.box_draft().is_none());
    assert_eq!(session.project().revision().get(), 0, "the draft never reached the document");
    assert!(!session.can_undo());
}

/// A session with nothing in it, so the card and the gesture both land at the origin.
fn empty_editor_session() -> Session {
    let root = Container::new(Id::new(1).expect("id"), "Scene", Placement::IDENTITY, Vec::new());
    Session::with_directory(Project::new(root).expect("a project"), sample_catalog())
}

/// Draw the frame's base with the sketch's rectangle tool and pull its height.
///
/// The frame cell arms the rectangle the box cell arms (N19), so the base is two points of the sketch
/// draft and the finished figure is the frame's own box: 600 x 560 mm from the plane origin, and the
/// height the pull holds is 720 mm.
fn draw_the_frame_box(editor: &mut Editor) {
    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");
    editor.start_product_box_drawing(DrawTool::Rectangle);
    assert!(editor.drawing().is_some(), "the frame cell arms the sketch's rectangle tool");
    editor.drawing_point([mm(0), mm(0)]).expect("the anchor");
    editor.drawing_point([mm(600), mm(560)]).expect("the opposite corner");
    editor.start_product_pull(text::Lang::En).expect("the finished rectangle is the base");
    assert!(editor.drawing().is_none(), "the base is drawn, so the sketch is over");
    editor.pull_box_height(mm(720)).expect("the pull");
}

#[test]
fn the_frame_tool_draws_the_box_the_ghost_shows_and_creates_it() {
    let mut session = empty_editor_session();
    let mut editor = Editor::new();
    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");
    draw_the_frame_box(&mut editor);
    assert_eq!(
        editor.box_draft().and_then(BoxDraft::sizes),
        Some([mm(600), mm(560), mm(720)]),
        "the ghost is exactly the frame the ✓ builds"
    );

    let id = editor.commit_box(&mut session, Placement::IDENTITY, text::Lang::En).expect("commit");
    assert!(editor.box_draft().is_none(), "the gesture is over");
    let frame = session.project().container(id).expect("the frame");
    assert!(frame.is_product(), "a drawn frame is a product, not a plain container");
    assert_eq!(frame.envelope().map(|envelope| envelope.components()), Some([mm(600), mm(560), mm(720)]));
    assert_eq!(frame.class(), ClassCode::GENERAL_PRODUCT, "a drawn frame takes the placeholder class");
    assert_eq!(frame.name(), "General product", "and the name the card gives that class");
    assert_eq!(session.project().parent_of(id), Some(session.project().root().id()));
    assert_eq!(session.active_product(), Some(id), "the new frame opens for its parts");
    assert_eq!(editor.creation_parent(), Some(id), "and receives the next part");
    assert_eq!(session.project().revision().get(), 1, "the whole gesture is one command");
}

#[test]
fn the_ribbons_drawn_frame_method_arms_the_sketchs_rectangle_tool() {
    let mut session = empty_editor_session();
    let mut editor = Editor::new();
    let outcome = editor
        .apply_ribbon_actions(
            &mut session,
            vec![ToolAction::DrawProductFrame { tool: DrawTool::Rectangle }],
            text::Lang::En,
        )
        .expect("the drawn method arms");
    assert_eq!(editor.drawing_intent(), crate::DrawIntent::ProductBox, "the figure is a frame's base");
    assert_eq!(editor.drawing().map(DrawDraft::tool), Some(DrawTool::Rectangle), "and the box cell's own method");
    assert!(editor.box_draft().is_none(), "the base does not exist before it is drawn");
    assert!(outcome.started_drawing, "the shell must expect the sketch's clicks");
    assert!(!outcome.open_product_card, "the drawn method opens no card");
    assert_eq!(session.project().revision().get(), 0, "arming writes nothing");
    editor.cancel_drawing();
    assert!(editor.drawing().is_none(), "Escape drops the draft");
    assert_eq!(session.project().revision().get(), 0);
}

#[test]
fn the_ribbons_contour_method_draws_a_base_outline_and_hands_it_to_the_height_pull() {
    let mut session = empty_editor_session();
    let mut editor = Editor::new();
    let outcome = editor
        .apply_ribbon_actions(&mut session, vec![ToolAction::DrawProductFrameContour], text::Lang::En)
        .expect("the contour method arms");
    assert_eq!(editor.drawing_intent(), crate::DrawIntent::Product, "the outline belongs to a product frame");
    assert!(outcome.started_drawing, "the shell must expect the sketch's clicks");
    assert!(editor.box_draft().is_none(), "the ring is drawn before any base exists");
    assert_eq!(session.project().revision().get(), 0, "arming writes nothing");

    for corner in [[0, 0], [600, 0], [600, 400], [0, 400]] {
        editor.drawing_point([millimetres(corner[0]), millimetres(corner[1])]).expect("a point of the ring");
    }
    editor.start_product_pull(text::Lang::En).expect("the closed ring becomes the base");
    assert!(editor.drawing().is_none(), "the sketch is finished");
    let draft = editor.box_draft().expect("the height is being pulled");
    assert!(draft.ring().is_some(), "the base is the drawn ring, not a rectangle");
    assert_eq!(session.project().revision().get(), 0, "the ring and its height are still a draft");
}

#[test]
fn the_card_and_the_drawn_gesture_produce_the_same_document() {
    let mm = |value: i64| Length::from_millimetres(value).expect("a whole millimetre");
    let mut carded = empty_editor_session();
    let mut card_editor = Editor::new();
    let envelope = Envelope::new(mm(600), mm(560), mm(720)).expect("an envelope");
    let draft = crate::product_card::ProductDraft { envelope, class: ClassCode::GENERAL_PRODUCT };
    card_editor.create_product(&mut carded, draft, text::Lang::En).expect("the card creates the frame");

    let mut drawn = empty_editor_session();
    let mut drawn_editor = Editor::new();
    draw_the_frame_box(&mut drawn_editor);
    drawn_editor.commit_box(&mut drawn, Placement::IDENTITY, text::Lang::En).expect("the gesture");

    assert_eq!(carded.project(), drawn.project(), "one command, one document, whichever entry was used");
}

#[test]
fn the_display_group_asks_the_shell_for_the_shadow_switch() {
    // U107, U110: the switch is the view's, so it leaves `ui` as a view action — a ribbon press
    // writes no document and moves no revision. The intensity is edited in Settings alone.
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();
    let toggled = editor
        .apply_ribbon_actions(&mut session, vec![ToolAction::ToggleShadows], text::Lang::En)
        .expect("the switch runs");
    assert_eq!(toggled.view, Some(RibbonViewAction::ToggleShadows));
    assert_eq!(session.project().revision().get(), 0, "a view switch writes no document");
}

#[test]
fn the_display_group_asks_the_shell_for_the_tiling_grid_switch() {
    // Y16: the grid is the second view switch beside the shadow's, so a press leaves `ui` as a view
    // action and writes no document.
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();
    let toggled = editor
        .apply_ribbon_actions(&mut session, vec![ToolAction::ToggleDecorGrid], text::Lang::En)
        .expect("the switch runs");
    assert_eq!(toggled.view, Some(RibbonViewAction::ToggleDecorGrid));
    assert_eq!(session.project().revision().get(), 0, "a view switch writes no document");
}

#[test]
fn the_ribbon_marks_the_tool_that_owns_the_next_click() {
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let ctx = egui::Context::default();
    let view = RibbonView {
        perspective: true,
        owns_view: true,
        snaps: model::SnapKinds::ALL,
        snap_mode: model::SnapMode::default(),
        shadows: true,
        decor_grid: false,
        lines_drawn: false,
    };

    let mut fill = None;
    let idle = ctx.run_ui(Default::default(), |ui| {
        fill = Some(ui.visuals().selection.bg_fill);
        editor.show_ribbon(ui, &mut session, view).expect("ribbon");
    });
    let fill = fill.expect("the ribbon ran");
    assert_eq!(pressed_fill(&idle.shapes, fill), 0, "an idle editor presses no tool");
    idle.drop_without_applying_deltas();

    editor.start_drawing(DrawTool::Line);
    let drawing = ctx.run_ui(Default::default(), |ui| {
        editor.show_ribbon(ui, &mut session, view).expect("ribbon");
    });
    assert_eq!(pressed_fill(&drawing.shapes, fill), 1, "the running draft presses its own tool");
    drawing.drop_without_applying_deltas();

    editor.cancel_drawing();
    editor.start_body_drawing(DrawTool::Circle);
    editor.set_ribbon_tab(spec::tab("model").expect("the map declares the model tab"));
    let body = ctx.run_ui(Default::default(), |ui| {
        editor.show_ribbon(ui, &mut session, view).expect("ribbon");
    });
    assert_eq!(pressed_fill(&body.shapes, fill), 1, "the body cell presses the method that drew its profile");
    body.drop_without_applying_deltas();

    editor.cancel_drawing();
    editor.start_primitive_drawing(DrawTool::Sphere).expect("the sphere cell draws a round");
    let primitive = ctx.run_ui(Default::default(), |ui| {
        editor.show_ribbon(ui, &mut session, view).expect("ribbon");
    });
    assert_eq!(pressed_fill(&primitive.shapes, fill), 1, "the waiting primitive presses its own button");
    primitive.drop_without_applying_deltas();
}

#[test]
fn the_ribbon_returns_the_view_action_it_was_asked_for() {
    // The ribbon draws the view buttons but never moves the camera: the action comes back and
    // the shell performs it with the same method the view cluster calls.
    let mut editor = Editor::new();
    let view = spec::tab("view").expect("the map declares the view tab");
    editor.set_ribbon_tab(view);
    assert_eq!(editor.ribbon_tab(), view);
    assert!(editor.ribbon_open());
    assert!(!editor.set_ribbon_open(false), "the body closes");
    assert!(!editor.ribbon_open());
    assert!(editor.set_ribbon_open(true), "the body opens again");
    assert!(editor.ribbon_open());
}

#[test]
fn the_common_panels_buttons_drill_the_lines_in_scope_and_leave_them() {
    // U131: a line is authored with its machining off; «Сверлить» applies it to the whole open piece
    // and «Удалить сверловку» takes it away from the selected line, one undo entry each, and the
    // line and its numbers stand through both.
    let (project, line, shelf) = stacked_boards_with_a_line(false);
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let holes = |session: &Session| session.panel_holes(shelf).expect("the shelf's holes").holes().len();
    assert_eq!(holes(&session), 0, "a line authored with its machining off drills nothing");
    assert!(!session.project().drilling(line).expect("the line").drilled(), "and says so");

    // Nothing is selected, so the press acts on every line of the open piece.
    let before = session.project().revision();
    editor
        .apply_ribbon_actions(&mut session, vec![ToolAction::DrillingMachining { apply: true }], crate::Lang::En)
        .expect("the piece's line is drilled");
    assert!(session.project().drilling(line).expect("the line").drilled());
    assert_eq!(holes(&session), 1, "the panel receives its hole");
    assert_eq!(session.project().revision(), before.checked_next().expect("a revision"), "one undo entry");

    // With the line selected the press acts on the selection.
    editor.select_node(Some(line));
    let before = session.project().revision();
    editor
        .apply_ribbon_actions(&mut session, vec![ToolAction::DrillingMachining { apply: false }], crate::Lang::En)
        .expect("the selected line's machining is removed");
    assert!(!session.project().drilling(line).expect("the line").drilled());
    assert_eq!(holes(&session), 0, "and the hole goes with it");
    assert_eq!(session.project().revision(), before.checked_next().expect("a revision"), "one entry");
    assert_eq!(
        session.project().drilling(line).expect("the line").far().map(|bore| bore.diameter()),
        Some(millimetres(5)),
        "the line keeps its numbers for the next pass"
    );
}

/// Two boards a millimetre apart with one drilling line standing in the gap.
///
/// The main bore runs forward into the upper board and the response backwards into the lower one:
/// the joint `scene_build::confirmat_session` builds, with the numbers a confirmat uses (U131).
fn stacked_boards_with_a_line(drilled: bool) -> (Project, Id, Id) {
    let size = PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a size");
    let shelf = Panel::new(Id::new(2).expect("id"), "Shelf", size, None, millimetres(16), Placement::IDENTITY)
        .expect("a shelf");
    let cover_at = Placement::new(DVec3::new(0.0, 0.0, 18.0), DQuat::IDENTITY).expect("a placed cover");
    let cover = Panel::new(Id::new(5).expect("id"), "Cover", size, None, millimetres(18), cover_at).expect("a cover");
    let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![shelf.into(), cover.into()]);
    let mut project = Project::new(root).expect("a project");
    let mouth = Placement::new(DVec3::new(100.0, 100.0, 17.0), DQuat::IDENTITY).expect("a line");
    let response = Bore::new(millimetres(8), BoreDepth::Blind(millimetres(10))).expect("a response bore");
    let main = Bore::through(millimetres(5)).expect("a main bore");
    let line = project
        .add_drilling(
            Id::new(1).expect("id"),
            "Line",
            mouth,
            DrillingSpec::new(Some(response), Some(main), millimetres(30), drilled).expect("a line spec"),
        )
        .expect("a line");
    (project, line, Id::new(2).expect("the shelf"))
}

/// Counts the painted rects filled with `fill`, the selection fill of a pressed button.
fn pressed_fill(shapes: &[egui::epaint::ClippedShape], fill: egui::Color32) -> usize {
    fn walk(shape: &egui::Shape, fill: egui::Color32, out: &mut usize) {
        match shape {
            egui::Shape::Rect(rect) if rect.fill == fill => *out += 1,
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(shape, fill, out);
                }
            }
            _ => {}
        }
    }

    let mut out = 0;
    for clipped in shapes {
        walk(&clipped.shape, fill, &mut out);
    }
    out
}

#[test]
fn creating_a_camera_or_a_light_selects_it_and_one_undo_removes_it() {
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();
    let root = session.project().root().id();

    editor.create_camera(&mut session, root).expect("create camera");
    let camera = editor.selected_node().expect("the camera is selected");
    assert_eq!(session.project().camera(camera).expect("camera").name(), "Camera");
    assert_eq!(session.project().revision().get(), 1);

    editor.create_light(&mut session, root).expect("create light");
    let light = editor.selected_node().expect("the light is selected");
    assert_eq!(session.project().light(light).expect("light").name(), "Light");
    assert_eq!(session.project().revision().get(), 2);

    undo(&mut session, &mut editor);
    assert!(session.project().light(light).is_none());
    assert!(editor.selected_node().is_none());
}

#[test]
fn a_created_camera_and_light_stay_selected_on_the_next_frame() {
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();
    let root = session.project().root().id();

    editor.create_camera(&mut session, root).expect("create camera");
    let camera = editor.selected_node().expect("the camera is selected");
    // The tree retains the selection at the start of every frame; a scene node must survive it.
    editor.selection.retain_existing(session.project());
    assert_eq!(editor.selected_node(), Some(camera));

    editor.create_light(&mut session, root).expect("create light");
    let light = editor.selected_node().expect("the light is selected");
    editor.selection.retain_existing(session.project());
    assert_eq!(editor.selected_node(), Some(light));
}

#[test]
fn a_locked_node_still_selects_and_refuses_a_destructive_command() {
    let (project, panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_node(Some(panel));
    editor.set_locked(panel, true);

    assert!(editor.is_locked(panel));
    assert_eq!(editor.selected_node(), Some(panel), "a lock never takes the selection away");
    assert_eq!(editor.locked_selection(session.project()), Some(panel), "the viewport sees the refusal");
    assert!(
        editor
            .locked_refusal(session.project(), panel, text::Lang::En)
            .is_some_and(|refusal| refusal.contains("locked"))
    );

    let revision = session.project().revision();
    let refusal = editor
        .apply_node_action(&mut session, NodeAction::Delete { node: panel }, text::Lang::En)
        .expect_err("a locked node refuses the delete");
    assert!(refusal.contains("locked"), "the refusal says why: {refusal}");
    assert_eq!(session.project().revision(), revision, "a refusal dispatches nothing");
    assert!(!session.can_undo(), "and leaves no undo entry");

    editor.set_locked(panel, false);
    assert_eq!(editor.locked_selection(session.project()), None, "unlocking ends the refusal");
    editor
        .apply_node_action(&mut session, NodeAction::Delete { node: panel }, text::Lang::En)
        .expect("the unlocked delete runs");
    assert!(!session.project().contains_node(panel));
}

#[test]
fn a_locked_container_refuses_a_group_and_an_ungroup() {
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let root = session.project().root().id();
    let first = create_assembly_under(&mut session, root, "First");
    let second = create_assembly_under(&mut session, root, "Second");
    let mut editor = Editor::new();
    editor.set_locked(first, true);

    let revision = session.project().revision();
    assert!(
        editor
            .apply_node_action(&mut session, NodeAction::Group { nodes: vec![first, second] }, text::Lang::En)
            .is_err(),
        "grouping a locked node would restructure it"
    );
    assert_eq!(session.project().revision(), revision);

    editor.set_locked(first, false);
    editor.set_locked(second, true);
    assert!(
        editor
            .apply_node_action(&mut session, NodeAction::Group { nodes: vec![first, second] }, text::Lang::En)
            .is_err(),
        "one locked node in the selection is enough"
    );
    assert_eq!(session.project().revision(), revision);
}

#[test]
fn a_reparent_action_dispatches_the_command_and_a_locked_source_refuses_it() {
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let shelf = Id::new(2).expect("shelf");
    let drawer = Id::new(3).expect("drawer");
    let before = session.project().world_placement(shelf).expect("shelf world");
    let mut editor = Editor::new();
    editor.select_node(Some(shelf));

    editor.set_locked(shelf, true);
    let revision = session.project().revision();
    assert!(
        editor
            .apply_node_action(
                &mut session,
                NodeAction::Reparent { nodes: vec![shelf], parent: drawer, index: None },
                crate::Lang::En,
            )
            .is_err(),
        "a locked node refuses to be reparented"
    );
    assert_eq!(session.project().revision(), revision, "the refusal writes nothing");

    editor.set_locked(shelf, false);
    editor
        .apply_node_action(
            &mut session,
            NodeAction::Reparent { nodes: vec![shelf], parent: drawer, index: None },
            crate::Lang::En,
        )
        .expect("the tree action dispatches node.reparent");
    assert_eq!(session.project().parent_of(shelf), Some(drawer));
    let after = session.project().world_placement(shelf).expect("shelf world after");
    assert!(after.same_transform(before), "the tree action keeps the world placement");
    session.undo().expect("one undo returns the node to its old group");
    assert_eq!(session.project().parent_of(shelf), Some(session.project().root().id()));
}

#[test]
fn a_deleted_node_drops_its_flags_and_an_undo_starts_clean() {
    let (project, panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_node(Some(panel));
    editor.set_hidden(panel, true);
    editor.set_locked(panel, true);
    // The delete goes through the editor, so the lock has to be lifted first; hiding is the flag
    // this test watches vanish with the node.
    editor.set_locked(panel, false);

    editor
        .apply_node_action(&mut session, NodeAction::Delete { node: panel }, text::Lang::En)
        .expect("delete the panel");
    assert!(!editor.flags().is_hidden(panel), "the flag goes with the node");
    assert!(!editor.flags().is_locked(panel));

    undo(&mut session, &mut editor);
    assert!(session.project().contains_node(panel), "the undo brings the node back");
    assert!(!editor.flags().is_hidden(panel), "an undone deletion starts visible");
    assert!(!editor.flags().is_locked(panel), "and unlocked");
}

#[test]
fn the_flags_survive_a_selection_change_and_die_with_the_editor() {
    let (project, panel) = contour_panel_project();
    let mut editor = Editor::new();
    editor.set_hidden(panel, true);
    editor.set_locked(panel, true);

    editor.select_node(Some(Id::new(1).expect("root")));
    assert!(editor.flags().is_hidden(panel), "a selection change is not a reset");
    assert!(editor.is_locked(panel));

    editor.show_all();
    assert!(!editor.flags().is_hidden(panel), "Show all clears the hidden set");
    assert!(editor.is_locked(panel), "and leaves the locks alone");

    // A new editor is a new session: no flag is carried over from the one that closed.
    let fresh = Editor::new();
    assert!(!fresh.flags().is_hidden(panel));
    assert!(!fresh.is_locked(panel));
    assert!(project.contains_node(panel));
}

#[test]
fn opening_a_variant_list_pins_nothing_and_writes_no_revision() {
    let (project, _) = cube_project();
    let mut session = Session::new(project);
    let mut editor = Editor::new();
    let revision = session.project().revision();
    let circle = spec::tool("sketch.create.circle").expect("the map declares the circle");
    let ctx = egui::Context::default();
    let output = ctx.run_ui(Default::default(), |ui| {
        assert!(editor.toolbars_mut().open_list(circle));
        let _ = editor.show_ribbon(ui, &mut session, RibbonView::default());
    });
    output.drop_without_applying_deltas();
    assert!(editor.toolbars_mut().list().is_some(), "the list is open");
    assert_eq!(session.project().revision(), revision, "opening the list is view state, not an edit");
    assert!(editor.pinned_variants().is_empty(), "opening the list pins nothing");
}

#[test]
fn a_pinned_method_is_view_state_the_document_never_sees() {
    let (project, _) = cube_project();
    let session = Session::new(project);
    let mut editor = Editor::new();
    let revision = session.project().revision();
    let circle = spec::tool("sketch.create.circle").expect("the map declares the circle");
    let three_points = circle.methods().nth(2).expect("the circle's third method");
    editor.toolbars_mut().pin(circle, three_points);
    assert_eq!(
        editor.pinned_variants().get(circle.id).map(String::as_str),
        Some("sketch.create.circle.three-points"),
        "the pin is remembered by tool id and method id"
    );
    assert_eq!(session.project().revision(), revision, "a pin is a workspace setting, not an edit");
}

#[test]
fn the_master_key_starts_the_pinned_method_with_the_list_closed() {
    let mut editor = Editor::new();
    let circle = spec::tool("sketch.create.circle").expect("the map declares the circle");
    editor.set_pinned_variants(std::collections::BTreeMap::from([(
        circle.id.to_owned(),
        "sketch.create.circle.three-points".to_owned(),
    )]));
    editor.start_shortcut(DrawTool::Circle, 6);
    assert_eq!(editor.drawing().map(DrawDraft::tool), Some(DrawTool::CircleThreePoints));
    assert!(editor.toolbars_mut().list().is_none(), "a shortcut never opens the list");
}

/// The middle of the first accessibility node labelled `label`, so a test can aim at a face.
///
/// The ribbon's faces are not on a pitch a test can count: a cell is split and the caption band and
/// the field take their own width, so the frame is asked where it put the control.
fn node_center(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
    let update = output.platform_output.accesskit_update.as_ref()?;
    update.nodes.iter().find_map(|(_, node)| {
        if node.label() != Some(label) {
            return None;
        }
        let bounds = node.bounds()?;
        Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
    })
}

#[test]
fn a_caret_click_opens_the_list_and_writes_no_revision() {
    // The split cell is two controls, and both are view state: opening the list can never reach the
    // document, so the caret is clicked through the real ribbon and the revision is compared (U74).
    let (project, _) = cube_project();
    let mut session = Session::new(project);
    let mut editor = Editor::new();
    let revision = session.project().revision();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let help = text::Message::ToolMethods.text(text::Lang::En);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 720.0));
    let mut caret = None;
    for press in [None, Some(true), Some(false)] {
        let events = match press {
            Some(pressed) => vec![egui::Event::PointerButton {
                pos: caret.unwrap_or(egui::pos2(20.0, 20.0)),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
            None => Vec::new(),
        };
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let output = ctx.run_ui(input, |ui| {
            let _ = editor.show_ribbon(ui, &mut session, RibbonView::default());
        });
        if caret.is_none() {
            caret = node_center(&output, help);
        }
        output.drop_without_applying_deltas();
    }
    assert!(caret.is_some(), "the caret face publishes its name");
    assert!(editor.variant_list_open(), "a click on the caret opens the list");
    assert_eq!(session.project().revision(), revision, "opening the list is view state, not an edit");
    assert!(editor.pinned_variants().is_empty(), "opening the list pins nothing");
}

/// A session whose only product is open, ready for a fill.
fn fill_session() -> (Session, Id) {
    let (project, _panel) = contour_panel_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.create_product(&mut session, product_draft(), crate::Lang::En).expect("create the frame");
    let product = session.active_product().expect("the frame is open");
    (session, product)
}

#[test]
fn the_overlay_key_belongs_to_the_wall_and_never_rides_on_a_shelf() {
    // X135: the owner chose a wall, pressed «накладная», then chose a shelf — and the click refused,
    // because the shelf carried a stance only a wall can take. The key is the wall's, so walking to
    // another class drops it instead of carrying it.
    let (session, _product) = fill_session();
    let mut editor = Editor::new();
    editor.arm_fill(&session, ClassCode::BACK_PANEL, FillMode::Fit, crate::Lang::En).expect("a wall fills a void");
    editor.apply_fill_pick(&session, FillPick::Mount(true), crate::Lang::En).expect("the wall goes over the frame");
    assert!(editor.panel_build().overlay, "a wall takes the overlay key");
    // Choosing a shelf keeps the class it was asked for and drops the key.
    editor
        .apply_fill_pick(&session, FillPick::Class(ClassCode::HORIZONTAL_PANEL), crate::Lang::En)
        .expect("a shelf fills a void");
    assert_eq!(editor.panel_build().class, ClassCode::HORIZONTAL_PANEL, "the shelf is what the menu chose");
    assert!(!editor.panel_build().overlay, "a shelf has no face over the frame, so the key goes");
    // And any surface that sets the build goes through the same rule.
    editor.set_panel_build(PanelBuild { class: ClassCode::VERTICAL_PANEL, overlay: true, ..PanelBuild::default() });
    assert!(!editor.panel_build().overlay, "the key is dropped whichever surface set the build");
}

#[test]
fn the_empty_space_tool_arms_only_a_class_whose_trait_fills_a_void() {
    let (session, _product) = fill_session();
    let mut editor = Editor::new();

    editor.arm_fill(&session, ClassCode::VERTICAL_PANEL, FillMode::Fit, crate::Lang::En).expect("a post fills a void");
    assert_eq!(
        editor.fill_arm(),
        Some(FillArm { class: ClassCode::VERTICAL_PANEL, fill: model::Fill::HeightAndDepth, mode: FillMode::Fit }),
        "a post takes the niche's height and depth, fitted by default"
    );

    editor
        .arm_fill(&session, ClassCode::HORIZONTAL_PANEL, FillMode::Shape, crate::Lang::En)
        .expect("a shelf fills a void");
    assert_eq!(
        editor.fill_arm().map(|arm| (arm.fill, arm.mode)),
        Some((model::Fill::WidthAndDepth, FillMode::Shape)),
        "a shelf takes the niche's width and depth in the mode it was asked for"
    );

    editor.arm_fill(&session, ClassCode::BACK_PANEL, FillMode::Fit, crate::Lang::En).expect("a wall fills a void");
    assert_eq!(
        editor.fill_arm(),
        Some(FillArm { class: ClassCode::BACK_PANEL, fill: model::Fill::WidthAndHeight, mode: FillMode::Fit }),
        "a wall takes the niche's width and height, so the back panel row fills a void (ADR 0200)"
    );

    // A class without the trait still has no axis pair to take: a drawer box part is machined, not
    // cut to a void.
    let drawer: ClassCode = "10.13".parse().expect("a drawer box part");
    let refusal = editor
        .arm_fill(&session, drawer, FillMode::Fit, crate::Lang::En)
        .expect_err("a drawer box part does not fill a void");
    assert!(refusal.contains(text::Message::FillNeedsFillTrait.text(crate::Lang::En)), "{refusal}");
    assert_eq!(editor.fill_arm().map(|arm| arm.class), Some(ClassCode::BACK_PANEL), "a refusal keeps the arm");
}

#[test]
fn the_empty_space_tool_refuses_without_an_open_product() {
    let (project, _panel) = contour_panel_project();
    let session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let refusal = editor
        .arm_fill(&session, ClassCode::HORIZONTAL_PANEL, FillMode::Fit, crate::Lang::En)
        .expect_err("no product offers no niche");
    assert!(refusal.contains(text::Message::FillNeedsProduct.text(crate::Lang::En)), "{refusal}");
    assert!(editor.fill_arm().is_none());
}

#[test]
fn arming_the_empty_space_tool_leaves_the_other_pointer_modes() {
    let (session, _product) = fill_session();
    let mut editor = Editor::new();
    editor.start_drawing(DrawTool::Line);
    editor.arm_fill(&session, ClassCode::VERTICAL_PANEL, FillMode::Fit, crate::Lang::En).expect("arm the post");
    assert!(editor.drawing().is_none(), "a fill replaces the running draft");
    editor.start_product_box_drawing(DrawTool::Rectangle);
    assert!(editor.fill_arm().is_none(), "the frame tool replaces the fill");
    assert!(editor.drawing().is_some(), "and draws its base with the sketch");
    editor.arm_fill(&session, ClassCode::VERTICAL_PANEL, FillMode::Shape, crate::Lang::En).expect("arm the post again");
    assert!(editor.drawing().is_none(), "the fill replaces the frame tool");
    assert_eq!(editor.fill_arm().map(|arm| arm.mode), Some(FillMode::Shape), "the mode switches with the method");
    editor.cancel_fill();
    assert!(editor.fill_arm().is_none());
}

#[test]
fn the_niche_is_armed_and_dropped_like_a_pointer_mode() {
    // U99, ADR 0118: the niche is an atom with its own arm. Arming it leaves a running draft, the
    // fill and its own measurement behind; dropping it writes nothing because it never wrote.
    let (session, _product) = fill_session();
    let mut editor = Editor::new();
    editor.start_drawing(DrawTool::Line);
    editor.arm_void();
    assert!(editor.void_armed(), "the niche owns the pointer");
    assert!(editor.drawing().is_none(), "arming it leaves the running draft");
    editor.arm_fill(&session, ClassCode::HORIZONTAL_PANEL, FillMode::Fit, crate::Lang::En).expect("arm the shelf");
    assert!(!editor.void_armed(), "a fill replaces the niche tool");
    assert!(editor.fill_arm().is_some());
    editor.toggle_void();
    assert!(editor.void_armed() && editor.fill_arm().is_none(), "the product's own entry toggles the tool");
    editor.toggle_void();
    assert!(!editor.void_armed(), "a second press drops it");
}

#[test]
fn a_part_switched_off_measures_the_void_behind_it_under_a_still_pointer() {
    // X73: hiding a part changes the space without moving the pointer, so the atom drops the cell it
    // held and measures the void the eye now reads.
    let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
    let mut project = Project::new(root).expect("an empty project");
    let root = project.root().id();
    let envelope = Envelope::new(millimetres(600), millimetres(560), millimetres(720)).expect("a box");
    let product = project
        .add_product(root, "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
        .expect("a product");
    let nominal = model::PanelNominalSize::new(millimetres(18), millimetres(560)).expect("a sheet size");
    let at =
        Placement::IDENTITY.with_translation(millimetres(291), millimetres(0), millimetres(0)).expect("a placement");
    let sheet = project.add_panel(product, "Sheet", nominal, None, millimetres(720), at).expect("a sheet");

    let mut editor = Editor::new();
    editor.arm_void();
    let point = geom::DVec3::new(100.0, 280.0, 360.0);
    assert!(editor.void_measure(&project, point, None));
    assert_eq!(editor.void().size(), Some([millimetres(291), millimetres(560), millimetres(720)]));

    editor.set_hidden(sheet, true);
    assert!(editor.void_measure(&project, point, None), "the still pointer re-measures the new void");
    assert_eq!(
        editor.void().size(),
        Some([millimetres(600), millimetres(560), millimetres(720)]),
        "the hidden sheet is no wall of the cell"
    );

    editor.set_hidden(sheet, false);
    assert!(editor.void_measure(&project, point, None), "and showing it again restores the reading");
    assert_eq!(editor.void().size(), Some([millimetres(291), millimetres(560), millimetres(720)]));
}

#[test]
fn one_measured_niche_serves_the_fill_plan_and_the_report_row() {
    // The atom is measured once and every consumer reads the same cell: the fill plan behind both
    // builds and the values a surface prints come from one answer, never a second probe (ADR 0118).
    // An empty product of 600 x 560 x 720 mm, so the cell's sides are the envelope's own numbers.
    let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
    let mut project = Project::new(root).expect("an empty project");
    let root = project.root().id();
    let envelope = Envelope::new(millimetres(600), millimetres(560), millimetres(720)).expect("a box");
    let product = project
        .add_product(root, "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
        .expect("a product");
    let mut editor = Editor::new();
    editor.arm_void();
    let point = geom::DVec3::new(300.0, 280.0, 360.0);
    assert!(editor.void_measure(&project, point, None), "the pointer measures the void");
    let niche = editor.void().niche().expect("the point is inside the open product").clone();
    assert_eq!(niche.product, product);
    assert_eq!(
        editor.void().size(),
        Some([millimetres(600), millimetres(560), millimetres(720)]),
        "the report row prints the cell's three sides"
    );

    // The fill plans its part from the cell the atom holds, and the plan names the same void.
    for (fill, mode) in [(model::Fill::WidthAndDepth, FillMode::Fit), (model::Fill::HeightAndDepth, FillMode::Shape)] {
        let plan = project
            .fill_plan_in(
                &niche,
                product,
                model::FillRequest::new(point, fill, mode, millimetres(18), None),
                editor.flags().sight(),
            )
            .expect("a part fills the measured cell");
        assert_eq!(plan.niche, niche, "the plan is built from the atom's cell, not a second measurement");
    }

    // The two entry points agree: the plan from the atom is the plan the direct query answers.
    let direct = project
        .fill_plan(
            product,
            model::FillRequest::new(point, model::Fill::WidthAndDepth, FillMode::Fit, millimetres(18), None),
            editor.flags().sight(),
            None,
        )
        .expect("the direct query plans the same part");
    let from_atom = project
        .fill_plan_in(
            &niche,
            product,
            model::FillRequest::new(point, model::Fill::WidthAndDepth, FillMode::Fit, millimetres(18), None),
            editor.flags().sight(),
        )
        .expect("the atom plans the same part");
    assert_eq!(direct, from_atom, "one cell, one plan");

    // The fill's own arm feeds the same atom: the pointer names one cell whichever of the two
    // tools owns it, which is what lets the ribbon's niche row and the fill cell disagree about
    // nothing.
    let (session, product) = fill_session();
    let mut editor = Editor::new();
    editor.arm_fill(&session, ClassCode::HORIZONTAL_PANEL, FillMode::Fit, crate::Lang::En).expect("arm the shelf");
    let project = session.project();
    let envelope = project.container(product).and_then(|product| product.envelope()).expect("an envelope");
    let half = geom::DVec3::new(
        envelope.x().millimetres_f64() / 2.0,
        envelope.y().millimetres_f64() / 2.0,
        envelope.z().millimetres_f64() / 2.0,
    );
    let point = project.world_placement(product).expect("a frame").transform_point(half);
    assert!(editor.void_measure(project, point, None), "the fill tool feeds the same atom");
    let fill_niche = editor.void().niche().expect("the fill's pointer names the void").clone();
    let plan = project
        .fill_plan_in(
            &fill_niche,
            product,
            model::FillRequest::new(point, model::Fill::WidthAndDepth, FillMode::Fit, millimetres(18), None),
            Sight::none(),
        )
        .expect("the fill plans from the cell its own pointer measured");
    assert_eq!(plan.niche, fill_niche, "the fill's ghost and the report row read one value");
}

#[test]
fn a_second_click_on_the_armed_cell_drops_the_empty_space_tool() {
    let (mut session, _product) = fill_session();
    let mut editor = Editor::new();
    let action = ToolAction::Fill { class: ClassCode::HORIZONTAL_PANEL, mode: FillMode::Fit };
    editor.apply_ribbon_actions(&mut session, vec![action], crate::Lang::En).expect("the first click arms");
    assert_eq!(editor.fill_arm().map(|arm| arm.class), Some(ClassCode::HORIZONTAL_PANEL));
    editor.apply_ribbon_actions(&mut session, vec![action], crate::Lang::En).expect("the second click drops");
    assert!(editor.fill_arm().is_none(), "the cell toggles the tool");
}

#[test]
fn the_other_method_of_the_cell_switches_the_mode_instead_of_dropping_the_tool() {
    let (mut session, _product) = fill_session();
    let mut editor = Editor::new();
    let fits = ToolAction::Fill { class: ClassCode::HORIZONTAL_PANEL, mode: FillMode::Fit };
    let shaped = ToolAction::Fill { class: ClassCode::HORIZONTAL_PANEL, mode: FillMode::Shape };
    editor.apply_ribbon_actions(&mut session, vec![fits], crate::Lang::En).expect("the fit method arms");
    editor.apply_ribbon_actions(&mut session, vec![shaped], crate::Lang::En).expect("the shape method switches");
    assert_eq!(
        editor.fill_arm().map(|arm| (arm.class, arm.mode)),
        Some((ClassCode::HORIZONTAL_PANEL, FillMode::Shape))
    );
    // The mode survives a tool switch: another tool takes the pointer, and picking the method again
    // brings back both the fill and the mode it was asked for.
    editor.start_drawing(DrawTool::Line);
    assert!(editor.fill_arm().is_none(), "another tool owns the pointer");
    editor.apply_ribbon_actions(&mut session, vec![shaped], crate::Lang::En).expect("the shape method arms again");
    assert_eq!(editor.fill_arm().map(|arm| arm.mode), Some(FillMode::Shape), "the same method, the same mode");
    editor.apply_ribbon_actions(&mut session, vec![shaped], crate::Lang::En).expect("the same method drops");
    assert!(editor.fill_arm().is_none());
}

#[test]
fn a_fill_creates_a_classed_panel_of_exactly_the_ghost_size() {
    let (mut session, product) = fill_session();
    let mut editor = Editor::new();
    let size = model::PanelNominalSize::new(millimetres(560), millimetres(500)).expect("a size");
    let placement =
        Placement::IDENTITY.with_translation(millimetres(20), millimetres(30), millimetres(350)).expect("a placement");

    editor
        .create_panel_sized(
            &mut session,
            product,
            "Shelf".to_owned(),
            size,
            PanelShape::default(),
            placement,
            Some(ClassCode::HORIZONTAL_PANEL),
        )
        .expect("create the shelf");
    let id = editor.selected_node().expect("the created panel is selected");
    let panel = session.project().panel(id).expect("a panel");
    assert_eq!(panel.nominal_size(), size, "the created part is exactly the ghost's size");
    assert_eq!(panel.placement(), placement, "and exactly the ghost's placement");
    assert_eq!(session.project().class(id), Some(ClassCode::HORIZONTAL_PANEL), "the class travels with it");

    session.undo().expect("one entry");
    assert!(session.project().panel(id).is_none(), "one undo takes the whole fill back");
}

/// The view a band test is drawn in: one viewport of the default camera.
fn band_viewport() -> egui::Rect {
    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 900.0))
}

/// The screen point of a world point in `viewport`, the mapping the shell's own gizmos use.
fn band_screen(camera: Camera, viewport: egui::Rect, world: DVec3) -> egui::Pos2 {
    let aspect = f64::from(viewport.width()) / f64::from(viewport.height());
    let ndc = camera.project_ndc(world, aspect).expect("the test point is in front of the camera");
    egui::Pos2::new(
        viewport.left() + (ndc.x as f32 + 1.0) * 0.5 * viewport.width(),
        viewport.top() + (1.0 - ndc.y as f32) * 0.5 * viewport.height(),
    )
}

/// The four screen corners of a flat square of half-side `half` standing at `at`.
fn band_square(camera: Camera, viewport: egui::Rect, at: DVec3, half: f64) -> Vec<egui::Pos2> {
    let mut corners = Vec::new();
    for (x, y) in [(-half, -half), (half, -half), (half, half), (-half, half)] {
        corners.push(band_screen(camera, viewport, at + DVec3::new(x, y, 0.0)));
    }
    corners
}

/// The two corners of the band around `corners`, grown by `margin`; drawn low to high it is a
/// window, and the caller swaps the corners to draw a crossing band instead.
fn band_around(corners: &[egui::Pos2], margin: f32) -> (egui::Pos2, egui::Pos2) {
    let mut min = egui::pos2(f32::INFINITY, f32::INFINITY);
    let mut max = egui::pos2(f32::NEG_INFINITY, f32::NEG_INFINITY);
    for corner in corners {
        min = egui::pos2(min.x.min(corner.x), min.y.min(corner.y));
        max = egui::pos2(max.x.max(corner.x), max.y.max(corner.y));
    }
    (min - egui::vec2(margin, margin), max + egui::vec2(margin, margin))
}

/// A product with two parts, the frame that draws one square per part and the camera both use.
///
/// The squares stand where the frame places them, not where the document's own geometry is: the
/// band resolves ids and measures silhouettes, and a kernel is not part of either.
fn band_product() -> (Session, Id, Id, Id, SceneFrame) {
    let (mut project, product) = testkit::sample_product_project();
    let left = project
        .add_panel(
            product,
            "Left",
            PanelCreate::default_nominal_size().expect("a panel size"),
            None,
            millimetres(18),
            Placement::IDENTITY,
        )
        .expect("a left part");
    let right = project
        .add_panel(
            product,
            "Right",
            PanelCreate::default_nominal_size().expect("a panel size"),
            None,
            millimetres(18),
            Placement::IDENTITY,
        )
        .expect("a right part");
    let session = Session::with_directory(project, testkit::sample_catalog());
    let mut frame = SceneFrame::default();
    for (id, at) in [(left, -300.0), (right, 300.0)] {
        let mesh = Arc::new(MeshData {
            positions: vec![[-100.0, -100.0, 0.0], [100.0, -100.0, 0.0], [100.0, 100.0, 0.0], [-100.0, 100.0, 0.0]],
            normals: Vec::new(),
            indices: vec![0, 1, 2, 0, 2, 3],
        });
        frame.push(Drawable::new(id, mesh, DMat4::from_translation(DVec3::new(at, 0.0, 0.0)), [1.0; 4]));
    }
    (session, product, left, right, frame)
}

#[test]
fn a_band_reads_its_rule_from_the_direction_it_is_dragged() {
    let origin = egui::pos2(100.0, 100.0);
    let band = |delta: egui::Vec2| SelectionBand::new(origin, origin + delta);
    assert_eq!(band(egui::vec2(50.0, 4.0)).rule(), BandRule::Window, "to the right encloses");
    assert_eq!(band(egui::vec2(-50.0, 4.0)).rule(), BandRule::Crossing, "to the left touches");
    assert_eq!(band(egui::vec2(3.0, 50.0)).rule(), BandRule::Window, "downward encloses");
    assert_eq!(band(egui::vec2(-3.0, -50.0)).rule(), BandRule::Crossing, "upward touches");
    assert_eq!(band(egui::vec2(40.0, -30.0)).rule(), BandRule::Window, "a diagonal is read along its dominant axis");
    assert_eq!(band(egui::vec2(-60.0, 20.0)).rule(), BandRule::Crossing, "and the other way round");
}

#[test]
fn a_band_encloses_a_closed_product_and_only_touches_it_when_it_crosses() {
    let (mut session, product, left, right, frame) = band_product();
    // The sample product project opens its piece; the first half is about the cabinet a closed one
    // is, so it is closed here (ADR 0098).
    session.close_product();
    let camera = Camera::default();
    let viewport = band_viewport();
    let left_corners = band_square(camera, viewport, DVec3::new(-300.0, 0.0, 0.0), 100.0);
    let right_corners = band_square(camera, viewport, DVec3::new(300.0, 0.0, 0.0), 100.0);
    let mut editor = Editor::new();
    let view = BandView { scene: &frame, camera, viewport };

    // A window over both parts encloses the product, which is the one object a closed cabinet is.
    let (from, to) = band_around(&[left_corners.clone(), right_corners.clone()].concat(), 4.0);
    editor.select_band(&session, view, SelectionBand::new(from, to), Pick::Replace);
    assert_eq!(editor.selected_nodes(), &[product], "the closed product is enclosed and selected");

    // A window over the left part alone does not enclose the product: it draws a second part.
    let (from, to) = band_around(&left_corners, 4.0);
    editor.select_band(&session, view, SelectionBand::new(from, to), Pick::Replace);
    assert!(editor.selected_nodes().is_empty(), "a part is not the cabinet");

    // The same rectangle dragged the other way is a crossing band and takes what it touches.
    editor.select_band(&session, view, SelectionBand::new(to, from), Pick::Replace);
    assert_eq!(editor.selected_nodes(), &[product], "a crossing band touches the cabinet");

    // An open product exposes its parts: the same window now encloses each one on its own.
    assert!(session.open_product(product), "the product opens");
    let (from, to) = band_around(&[left_corners, right_corners].concat(), 4.0);
    editor.select_band(&session, view, SelectionBand::new(from, to), Pick::Replace);
    assert_eq!(editor.selected_nodes(), &[left, right], "each part is its own object now");
}

#[test]
fn a_band_adds_and_removes_a_whole_set_rather_than_toggling_members() {
    let (session, product, _left, _right, frame) = band_product();
    let camera = Camera::default();
    let viewport = band_viewport();
    let corners = band_square(camera, viewport, DVec3::new(0.0, 0.0, 0.0), 700.0);
    let (from, to) = band_around(&corners, 4.0);
    let everything = SelectionBand::new(from, to);
    let mut editor = Editor::new();
    let view = BandView { scene: &frame, camera, viewport };

    editor.select_node(Some(product));
    // Shift over the same product takes nothing new: a band adds, it never takes a member back out.
    editor.select_band(&session, view, everything, Pick::Add);
    assert_eq!(editor.selected_nodes(), &[product], "a second Shift-band keeps the member");
    // Ctrl takes the member out and leaves nothing.
    editor.select_band(&session, view, everything, Pick::Remove);
    assert!(editor.selected_nodes().is_empty(), "Ctrl removes the covered set");
    // A plain band over empty space clears, like an empty click.
    editor.select_node(Some(product));
    let away = SelectionBand::new(egui::pos2(5.0, 5.0), egui::pos2(15.0, 15.0));
    editor.select_band(&session, view, away, Pick::Replace);
    assert!(editor.selected_nodes().is_empty(), "a band over nothing clears the selection");
}

/// A project whose root holds one closed rectangle ring per tuple, as path objects.
fn ring_project(rects: &[(i64, i64, i64, i64)]) -> (Project, Vec<Id>) {
    let mut project = sample_project();
    let root = project.root().id();
    let mut ids = Vec::with_capacity(rects.len());
    for (index, (x0, y0, x1, y1)) in rects.iter().enumerate() {
        let path = Path::rectangle([millimetres(*x0), millimetres(*y0)], [millimetres(*x1), millimetres(*y1)])
            .expect("a rectangle ring");
        let id = project
            .add_object(root, format!("Ring {index}"), Placement::IDENTITY, Geometry::Path(path))
            .expect("a path object");
        ids.push(id);
    }
    (project, ids)
}

#[test]
fn a_contour_boolean_arms_on_a_ring_and_previews_the_picks() {
    let (project, ids) = ring_project(&[(0, 0, 100, 50), (50, 25, 150, 75)]);
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_node(Some(ids[0]));

    assert!(editor.arm_boolean(engine::ContourOp::Union, session.project()), "a selected ring arms the mode");
    assert_eq!(editor.boolean_arm().map(BooleanArm::op), Some(engine::ContourOp::Union));
    assert!(!editor.boolean_arm().is_some_and(BooleanArm::is_ready), "one ring is not a boolean yet");

    // The picks are the selection, so a Shift-click adds an operand and the result appears in place
    // of the base ring without touching the document.
    let revision = session.project().revision();
    editor.select_nodes(vec![ids[0], ids[1]]);
    assert!(editor.update_boolean(&mut session), "the picks changed, so the preview rebuilds");
    assert!(editor.boolean_arm().is_some_and(BooleanArm::is_ready));
    assert_eq!(editor.boolean_arm().map(|arm| arm.operands().len()), Some(1));
    assert_eq!(session.project().revision(), revision, "a preview is not an edit");
    assert!(session.preview().geometry(ids[0]).is_some(), "the base ring draws the result instead");
    assert!(!editor.update_boolean(&mut session), "the same picks at the same revision rebuild nothing");
}

#[test]
fn a_contour_boolean_commits_one_object_and_one_undo_entry() {
    let (project, ids) = ring_project(&[(0, 0, 100, 50), (50, 25, 150, 75)]);
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_nodes(vec![ids[0], ids[1]]);
    assert!(editor.arm_boolean(engine::ContourOp::Union, session.project()));
    assert!(editor.update_boolean(&mut session));

    let created = editor.commit_boolean(&mut session, crate::Lang::En).expect("the result is stored");

    assert!(editor.boolean_arm().is_none(), "the mode leaves with its command");
    assert!(session.preview().is_empty(), "the overlay goes with the mode");
    let project = session.project();
    assert_eq!(project.object(created).map(|object| object.name()), Some("Union 1"));
    assert!(project.object(ids[0]).is_none() && project.object(ids[1]).is_none(), "the sources are consumed");
    assert_eq!(editor.selected_nodes(), &[created], "the result is selected");
    session.undo().expect("one undo entry");
    assert!(session.project().object(created).is_none());
    assert!(session.project().object(ids[0]).is_some(), "undo puts both sources back");
    assert!(!session.can_undo(), "the whole operation was one entry");
}

#[test]
fn the_contour_boolean_arms_on_a_drawn_ring_and_a_body_belongs_to_the_model_tab() {
    // W2, ADR 0194 revised: a contour boolean combines drawings. A body is a solid and is cut on the
    // Model tab; arming the ring mode on one turned it into a drawing and consumed it, which is what
    // the owner met when a subtraction left a contour instead of a body.
    let (mut project, ids) = ring_project(&[(0, 0, 100, 50), (50, 25, 150, 75)]);
    let mut body_project = project.clone();
    for id in &ids {
        body_project.extrude_object_path(*id, millimetres(18)).expect("the ring becomes a body");
    }
    let root = project.root().id();
    let ball = model::Primitive::sphere(millimetres(20), 16, 8).expect("a sphere");
    let sphere = project.add_object(root, "Ball", Placement::IDENTITY, Geometry::Primitive(ball)).expect("a ball");
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();

    editor.select_node(Some(sphere));
    assert!(!editor.arm_boolean(engine::ContourOp::Union, session.project()), "a primitive draws no ring");
    editor.select_node(Some(ids[0]));
    assert!(editor.arm_boolean(engine::ContourOp::Union, session.project()), "a drawn ring arms the mode");
    editor.cancel_boolean(&mut session);

    // The same two rings, extruded into bodies, arm the Model tab's mode instead.
    let mut body_session = Session::with_directory(body_project, sample_catalog());
    let mut body_editor = Editor::new();
    body_editor.select_nodes(vec![ids[0], ids[1]]);
    assert!(
        !body_editor.arm_boolean(engine::ContourOp::Union, body_session.project()),
        "a body is not a drawing to combine"
    );
    assert!(
        body_editor.arm_body_boolean(engine::ContourOp::Union, body_session.project()),
        "and the body mode takes it"
    );
    body_editor.cancel_boolean(&mut body_session);
}

/// A slab 100 x 100 x 18 at the origin and a cutter 50 x 50 x 200 that passes through it, both
/// constructive, so a difference leaves one body with a square hole and a union leaves one solid.
fn body_pair() -> (model::Project, model::Id, model::Id) {
    use model::{Constructive, Container, Path, Project};

    let slab = Constructive::extrude(
        Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(100), millimetres(100)]).expect("a slab"),
        millimetres(18),
    )
    .expect("a slab");
    let cutter = Constructive::extrude(
        Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(50), millimetres(50)]).expect("a cutter"),
        millimetres(200),
    )
    .expect("a cutter");
    let cutter_at =
        Placement::new(geom::DVec3::new(25.0, 25.0, -10.0), geom::DQuat::IDENTITY).expect("a cutter placement");
    let slab_id = model::Id::new(3).expect("id");
    let cutter_id = model::Id::new(4).expect("id");
    let root = Container::new(
        model::Id::new(1).expect("id"),
        "Root",
        Placement::IDENTITY,
        vec![
            model::Object::new(slab_id, "Slab", Placement::IDENTITY, Geometry::Constructive(slab)).into(),
            model::Object::new(cutter_id, "Cutter", cutter_at, Geometry::Constructive(cutter)).into(),
        ],
    );
    (Project::new(root).expect("a project"), slab_id, cutter_id)
}

#[test]
fn a_body_boolean_arms_on_one_body_and_previews_without_a_revision() {
    let (project, slab, cutter) = body_pair();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_node(Some(slab));

    assert!(editor.arm_body_boolean(engine::ContourOp::Subtract, session.project()), "a body arms the mode");
    let revision = session.project().revision();
    assert!(!editor.update_boolean(&mut session), "nothing was picked beside the target yet");
    assert!(!editor.boolean_arm().is_some_and(BooleanArm::is_ready), "one body waits for its tool");

    // The tool is the second picked body, exactly as the selection habit works elsewhere; the last
    // selected node is the primary, so the target is named last here.
    editor.select_nodes(vec![cutter, slab]);
    assert!(editor.update_boolean(&mut session), "the second body completes the pair");
    let arm = editor.boolean_arm().expect("the mode is armed");
    assert!(arm.is_ready(), "the cut is on screen: {:?}", arm.refusal());
    assert_eq!(arm.kind(), crate::editor::BooleanOperand::Bodies);
    assert_eq!(arm.operands(), &[cutter]);
    assert_eq!(session.preview().len(), 1, "the overlay holds the target's new body");
    assert_eq!(session.project().revision(), revision, "a preview writes no revision");
    assert_eq!(
        session
            .project()
            .object(slab)
            .expect("the slab")
            .geometry()
            .as_constructive()
            .expect("a body")
            .booleans()
            .count(),
        0,
        "the document keeps its history until the check"
    );
}

#[test]
fn a_body_boolean_commit_is_one_undo_entry_and_spends_the_cutter() {
    let (project, slab, cutter) = body_pair();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_nodes(vec![cutter, slab]);
    assert!(editor.arm_body_boolean(engine::ContourOp::Subtract, session.project()));
    assert!(editor.update_boolean(&mut session));

    let edited = editor.commit_boolean(&mut session, crate::Lang::En).expect("the step is stored");

    assert_eq!(edited, slab, "the target keeps its id and its name");
    assert!(editor.boolean_arm().is_none(), "the mode leaves with its command");
    assert!(session.preview().is_empty(), "the overlay goes with the mode");
    let project = session.project();
    assert_eq!(project.revision().get(), 1, "one command, one revision");
    let body = project.object(slab).expect("the slab").geometry().as_constructive().expect("a body");
    assert_eq!(body.booleans().count(), 1);
    let step = body.booleans().next().expect("a step");
    assert_eq!(step.tool().name(), "Cutter", "the step froze the cutter's shape and name");
    assert!(project.object(cutter).is_none(), "the cutter is spent, so one body is left");

    session.undo().expect("one undo entry");
    assert!(!session.can_undo(), "the whole operation was one entry");
    let body = session.project().object(slab).expect("the slab").geometry().as_constructive().expect("a body");
    assert_eq!(body.booleans().count(), 0, "undo takes the step back");
    assert!(session.project().object(cutter).is_some(), "and brings the cutter back");
}

#[test]
fn the_profile_cell_creates_a_profile_member_in_one_undo_entry() {
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();
    let before = session.project().revision();
    let children = session.project().root().children().len();
    editor
        .apply_ribbon_actions(&mut session, vec![ToolAction::CreateProfile], crate::Lang::En)
        .expect("the profile cell creates a profile member");
    assert_eq!(session.project().revision(), before.checked_next().expect("one revision"), "one undo entry");
    assert_eq!(session.project().root().children().len(), children + 1, "one profile object is added");
    let created = editor.selection.primary().expect("the new profile is selected");
    let member = session.project().object_profile(created).expect("the node is a profile member");
    assert!(member.guide().is_straight(), "the default guide is straight");
    assert_eq!(member.guide_length(), millimetres(600), "the default length");
    let (min, max) = member.section().bounds_micrometres();
    assert_eq!((max[0] - min[0], max[1] - min[1]), (40_000, 20_000), "a 40 × 20 mm section");
    let name = session.project().object(created).expect("the object").name().to_owned();
    assert_eq!(name, "Profile", "the first profile takes the tool's word");
    session.undo().expect("one undo removes the profile");
    assert!(session.project().object(created).is_none(), "the created profile is gone");
    assert_eq!(session.project().root().children().len(), children, "the tree is back");
    assert!(!session.can_undo(), "the creation was one undo entry");
}

#[test]
fn the_bent_panel_cell_arms_the_points_by_ends_and_creates_a_bent_panel_in_one_undo_entry() {
    let (project, product) = testkit::sample_product_project();
    let mut session = Session::with_directory(project, sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let mut editor = Editor::new();
    assert!(editor.arm_creation(session.project(), product), "the product is armed for the creation");
    editor
        .apply_ribbon_actions(
            &mut session,
            vec![ToolAction::DrawPanelPoints { method: crate::PanelPoints::Bent }],
            crate::Lang::En,
        )
        .expect("the bent panel cell arms the by-ends tool");
    assert_eq!(editor.points().map(crate::PointsDraft::method), Some(crate::PanelPoints::Bent));
    let before = session.project().revision();
    let children = session.project().container(product).expect("product").children().len();
    let point = |x: i64, y: i64, z: i64| {
        [Length::from_millimetres(x), Length::from_millimetres(y), Length::from_millimetres(z)]
            .map(|value| value.expect("a length"))
    };
    for p in [point(0, 0, 0), point(0, 0, 400), point(600, 0, 0), point(300, -120, 0)] {
        editor.points_push(p).expect("a snapped point lands");
    }
    assert!(editor.points().expect("the draft").is_complete(), "the fourth point completes the figure");
    let created = editor.commit_points(&mut session, crate::Lang::En).expect("the bent panel commits");
    assert_eq!(session.project().revision(), before.checked_next().expect("one revision"), "one undo entry");
    assert_eq!(
        session.project().container(product).expect("product").children().len(),
        children + 1,
        "one bent panel is added to the open product"
    );
    let panel = session.project().panel(created).expect("the panel is the one entity");
    let form = panel.bend().expect("the bend operation is applied");
    assert!(matches!(form, model::BentForm::Arc { .. }), "the ends make a chord-arc form");
    assert_eq!(session.project().class(created).and_then(|class| class.slug()), Some("bent-panel"));
    assert_eq!(panel.material(), Some(testkit::sample_material_id()));
    session.undo().expect("one undo removes the bent panel");
    assert!(session.project().panel(created).is_none(), "the created bent panel is gone");
    assert_eq!(session.project().container(product).expect("product").children().len(), children, "the tree is back");
    assert!(!session.can_undo(), "the creation was one undo entry");
}

#[test]
fn a_body_boolean_cell_arms_the_mode_and_a_second_press_drops_it() {
    let (project, slab, _cutter) = body_pair();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let revision = session.project().revision();

    // No body selected: the cell runs nothing and arms nothing.
    assert!(
        editor
            .apply_ribbon_actions(
                &mut session,
                vec![ToolAction::BodyBoolean(engine::ContourOp::Union)],
                crate::Lang::En
            )
            .is_err(),
        "a cell without a target refuses in words"
    );
    assert!(editor.boolean_arm().is_none());

    editor.select_node(Some(slab));
    editor
        .apply_ribbon_actions(&mut session, vec![ToolAction::BodyBoolean(engine::ContourOp::Union)], crate::Lang::En)
        .expect("the cell arms the mode");
    assert!(editor.boolean_arm().is_some_and(|arm| arm.op() == engine::ContourOp::Union));
    assert_eq!(session.project().revision(), revision, "arming writes nothing");

    editor
        .apply_ribbon_actions(&mut session, vec![ToolAction::BodyBoolean(engine::ContourOp::Union)], crate::Lang::En)
        .expect("a second press runs");
    assert!(editor.boolean_arm().is_none(), "a second press on the same operation drops the mode");
    assert_eq!(session.project().revision(), revision, "the cell wrote nothing either way");
}

#[test]
fn the_three_model_boolean_cells_arm_on_a_drawn_body_and_on_a_primitive() {
    let (mut project, slab, _cutter) = body_pair();
    let root = project.root().id();
    let ball = model::Primitive::sphere(millimetres(20), 16, 8).expect("a sphere");
    let sphere = project.add_object(root, "Ball", Placement::IDENTITY, Geometry::Primitive(ball)).expect("a ball");
    let mut session = Session::with_directory(project, sample_catalog());

    for (target, what) in [(slab, "a drawn body"), (sphere, "a primitive")] {
        for op in [engine::ContourOp::Union, engine::ContourOp::Subtract, engine::ContourOp::Intersect] {
            let mut editor = Editor::new();
            editor.select_node(Some(target));
            assert!(editor.arm_body_boolean(op, session.project()), "the {op:?} cell arms on {what}");
            assert_eq!(editor.boolean_arm().map(|arm| arm.base()), Some(target), "the target is the pressed body");
            editor.cancel_boolean(&mut session);
        }
    }

    // A node that is not a solid at all arms nothing: a drawn ring is a sketch, not a body.
    let mut editor = Editor::new();
    editor.select_node(Some(session.project().root().id()));
    assert!(!editor.arm_body_boolean(engine::ContourOp::Union, session.project()), "a container is not a body");
}

#[test]
fn a_ball_is_the_target_of_a_body_boolean_and_keeps_its_radius() {
    // The owner's gesture: select the ball, press *Subtract*, pick the block, Enter. The ball is a
    // solid, so the step lands on it and its radius is still editable afterwards.
    let (mut project, slab, cutter) = body_pair();
    let root = project.root().id();
    let ball = model::Primitive::sphere(millimetres(20), 16, 8).expect("a ball");
    let sphere = project.add_object(root, "Ball", Placement::IDENTITY, Geometry::Primitive(ball)).expect("a ball");
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();

    editor.select_nodes(vec![slab, sphere]);
    assert!(editor.arm_body_boolean(engine::ContourOp::Subtract, session.project()), "a primitive is a target");
    assert_eq!(editor.boolean_arm().map(|arm| arm.base()), Some(sphere), "the primary pick is the target");

    let revision = session.project().revision();
    editor.select_nodes(vec![slab, sphere]);
    assert!(editor.update_boolean(&mut session), "the block completes the pair");
    let arm = editor.boolean_arm().expect("the mode is armed");
    assert!(arm.is_ready(), "the notch is on screen: {:?}", arm.refusal());
    assert_eq!(arm.operands(), &[slab]);
    assert_eq!(session.preview().len(), 1, "the overlay holds the ball with its notch");
    assert_eq!(session.project().revision(), revision, "a preview writes nothing");

    let edited = editor.commit_boolean(&mut session, crate::Lang::En).expect("the step is stored");
    assert_eq!(edited, sphere, "the ball keeps its id");
    let project = session.project();
    let body = project.object(sphere).expect("the ball").geometry().as_primitive().expect("a primitive");
    assert_eq!(body.steps().len(), 1, "the ball carries the step");
    assert_eq!(body.base().kind(), model::PrimitiveKind::Sphere, "and its parameters are still there");
    assert!(project.object(slab).is_none(), "the block is spent, so one body is left");
    assert!(project.object(cutter).is_some(), "the other body is untouched");
}

#[test]
fn a_primitive_cuts_a_block_as_its_tool() {
    let (project, slab, _cutter) = body_pair();
    let mut project = project;
    let root = project.root().id();
    let ball = model::Primitive::sphere(millimetres(10), 16, 8).expect("a ball");
    let sphere = project.add_object(root, "Ball", Placement::IDENTITY, Geometry::Primitive(ball)).expect("a ball");
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();

    editor.select_nodes(vec![sphere, slab]);
    assert!(editor.arm_body_boolean(engine::ContourOp::Subtract, session.project()), "a drawn body is the target");
    assert!(editor.update_boolean(&mut session), "the ball completes the pair");
    assert!(editor.boolean_arm().is_some_and(BooleanArm::is_ready), "the cut is on screen");
    editor.commit_boolean(&mut session, crate::Lang::En).expect("the step is stored");

    let project = session.project();
    let body = project.object(slab).expect("the slab").geometry().as_constructive().expect("a body");
    let step = body.booleans().next().expect("one step");
    assert!(matches!(step.tool().body(), model::ToolBody::Primitive(_)), "the step froze the ball");
    assert!(project.object(sphere).is_none(), "the ball is spent");
}

#[test]
fn a_boolean_cell_without_a_ring_arms_nothing_and_a_second_press_drops_it() {
    let (project, ids) = ring_project(&[(0, 0, 100, 50), (50, 25, 150, 75)]);
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    // A panel is a node but not a drawn ring, so the cell refuses before a mode starts.
    let panel = session.project().root().children().first().map(|node| node.id()).expect("the shelf");
    editor.select_node(Some(panel));
    assert!(!editor.arm_boolean(engine::ContourOp::Union, session.project()));
    assert!(editor.boolean_arm().is_none());

    editor.select_node(Some(ids[0]));
    assert!(editor.arm_boolean(engine::ContourOp::Subtract, session.project()));
    let revision = session.project().revision();
    let actions = editor
        .apply_ribbon_actions(
            &mut session,
            vec![ToolAction::ContourBoolean(engine::ContourOp::Subtract)],
            crate::Lang::En,
        )
        .expect("a cell click runs");
    assert!(editor.boolean_arm().is_none(), "a second press on the same operation drops the mode");
    assert_eq!(session.project().revision(), revision, "the cell wrote nothing");
    assert!(!actions.started_drawing, "arming a boolean starts no draft");
}

#[test]
fn the_extrude_cell_arms_the_area_pull_on_a_drawing() {
    // A drawing of several rings has no one profile to sweep, so the cell arms the pointer instead
    // of extruding a selection (G4). The popup, the palette and the cell read one row, so the door
    // is the same wherever it is pressed.
    let mut project = sample_project();
    let root = project.root().id();
    let set = model::Contours::new(vec![
        Path::rectangle([millimetres(0), millimetres(0)], [millimetres(100), millimetres(50)]).expect("a ring"),
        Path::rectangle([millimetres(20), millimetres(10)], [millimetres(60), millimetres(30)]).expect("a ring"),
    ])
    .expect("a contour set");
    let drawing = project.add_object(root, "Union", Placement::IDENTITY, Geometry::Contours(set)).expect("a drawing");
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_node(Some(drawing));

    // The cell is live and hands the editor the drawing; the drawing is pullable, so the arm is set.
    editor
        .apply_ribbon_actions(&mut session, vec![ToolAction::AreaPull { object: drawing }], crate::Lang::En)
        .expect("the cell arms the pull");
    assert_eq!(editor.area_pull(), Some(drawing), "the pointer reads the selected drawing");

    let revision = session.project().revision();
    assert!(editor.area_measure(session.project(), [millimetres(40), millimetres(20)]), "the opening is measured");
    assert_eq!(editor.area_pick(), Some((drawing, [millimetres(40), millimetres(20)])));
    assert_eq!(editor.area_refusal(), None);
    assert_eq!(session.project().revision(), revision, "the hover writes nothing");

    assert!(editor.area_measure(session.project(), [millimetres(5), millimetres(5)]));
    assert_eq!(editor.area_refusal(), None, "the frame's area is pullable now");
    assert!(editor.area().region().is_some_and(|frame| frame.holes().len() == 1), "the frame carries its hole");
    assert_eq!(editor.area_pick(), Some((drawing, [millimetres(5), millimetres(5)])));

    // Another tool takes the pointer and drops the measured face with it.
    editor.arm_void();
    assert_eq!(editor.area_pull(), None);
    assert!(editor.area().region().is_none());
}

/// A world point in whole millimetres, the way the snap resolver hands a click to the by-points tool.
fn world(x: i64, y: i64, z: i64) -> [Length; 3] {
    [x, y, z].map(|value| Length::from_millimetres(value).expect("a whole millimetre"))
}

/// An open product with a catalogue material, which is where every part drawn by points lands.
fn points_session() -> (Session, Editor, Id) {
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();
    editor.create_product(&mut session, product_draft(), crate::Lang::En).expect("create the frame");
    let product = session.active_product().expect("the frame is open");
    (session, editor, product)
}

#[test]
fn the_three_point_cell_cuts_a_standard_board_and_one_undo_takes_it_back() {
    // U126: three points are an edge and a width, so the fourth corner is computed and the board is
    // a standard rectangle panel — the one way this program makes one out of a plane it was given.
    let (mut session, mut editor, product) = points_session();
    editor.start_points(crate::PanelPoints::Three);
    editor.points_push(world(0, 0, 0)).expect("the first point");
    editor.points_push(world(600, 0, 0)).expect("the edge");
    let revision = session.project().revision();
    editor.points_push(world(0, 400, 0)).expect("the width");
    assert!(editor.points().is_some_and(crate::PointsDraft::is_complete), "the third click finishes the board");
    let board = editor.commit_points(&mut session, crate::Lang::En).expect("the board commits");
    assert!(editor.points().is_none(), "the commit ends the tool");
    assert_eq!(session.project().revision(), revision.checked_next().expect("revision"));
    assert_eq!(session.project().parent_of(board), Some(product), "the board lands in the open product");

    let panel = session.project().panel(board).expect("a panel");
    assert!(!panel.is_contour(), "the board is a standard rectangle panel, not a contour");
    let size = panel.nominal_size();
    assert_eq!(size.length(), millimetres(600));
    assert_eq!(size.width(), millimetres(400));
    assert_eq!(session.project().class(board), Some(ClassCode::HORIZONTAL_PANEL), "a board on the floor is a shelf");
    // The fourth corner was never clicked: the plane and the two sides compute it.
    let frame = session.project().world_placement(board).expect("a world frame");
    let fourth = frame.transform_point(DVec3::new(600.0, 400.0, 0.0));
    assert!(fourth.abs_diff_eq(DVec3::new(600.0, 400.0, 0.0), 1.0e-6), "the computed corner: {fourth:?}");

    session.undo().expect("one undo removes the board");
    assert!(session.project().panel(board).is_none());
    assert!(session.project().container(product).is_some(), "the one undo entry took the board alone");
}

#[test]
fn a_board_drawn_by_points_stores_its_type_and_is_born_at_zero() {
    // U139: each standard type drawn through the by-points path stores the type and an identity
    // placement, so a post or a wall reads 0/0/0 and its stance stands the board in the product.
    let cases = [
        (model::PanelType::Shelf, world(0, 0, 0), world(600, 0, 0), world(0, 400, 0), ClassCode::HORIZONTAL_PANEL),
        (model::PanelType::Post, world(0, 0, 0), world(0, 0, 600), world(0, 400, 0), ClassCode::VERTICAL_PANEL),
        (model::PanelType::Wall, world(0, 0, 0), world(0, 0, 600), world(600, 0, 0), ClassCode::BACK_PANEL),
    ];
    for (kind, first, second, third, class) in cases {
        let (mut session, mut editor, _product) = points_session();
        editor.start_points(crate::PanelPoints::Three);
        for point in [first, second, third] {
            editor.points_push(point).expect("a point of the board");
        }
        let board = editor.commit_points(&mut session, crate::Lang::En).expect("the board commits");
        let panel = session.project().panel(board).expect("a panel");
        assert_eq!(panel.kind(), kind, "{}: the type is stored", kind.word());
        assert_eq!(panel.placement(), Placement::IDENTITY, "{}: identity placement", kind.word());
        let angles = panel.placement().rotation_euler();
        assert_eq!(
            (angles.x, angles.y, angles.z),
            (Degrees::ZERO, Degrees::ZERO, Degrees::ZERO),
            "{}: the inspector reads 0/0/0",
            kind.word()
        );
        assert_eq!(session.project().class(board), Some(class), "{}: the plane's role stays", kind.word());
        let frame = session.project().world_placement(board).expect("a world frame");
        assert!(
            frame.same_transform(Placement::new(DVec3::ZERO, kind.rotation()).expect("the stance")),
            "{}: the world frame is the type's stance",
            kind.word()
        );
    }
}

#[test]
fn the_ring_cell_takes_n_points_and_only_its_finish_commits() {
    // U126: the first three points fix the plane, every later point is projected onto it, and a
    // count above four reaches the document through the finish alone.
    let (mut session, mut editor, _product) = points_session();
    editor.start_points(crate::PanelPoints::Ring);
    // The fourth corner is clicked on a face 250 mm above the floor: the ring is measured where the
    // point projects, which is what makes a ring drawn across several faces flat.
    let corners = [world(0, 0, 0), world(600, 0, 0), world(800, 300, 0), world(300, 600, 250), world(-200, 300, 0)];
    for (index, corner) in corners.iter().enumerate() {
        editor.points_push(*corner).expect("a corner of the ring");
        assert!(
            !editor.points().is_some_and(crate::PointsDraft::is_complete),
            "point {index}: a ring never closes itself"
        );
    }
    assert_eq!(editor.points().expect("a draft").points().len(), 5);
    let board = editor.commit_points(&mut session, crate::Lang::En).expect("the finish cuts the board");
    let panel = session.project().panel(board).expect("a panel");
    assert!(panel.is_contour(), "the ring is the outline");
    assert_eq!(panel.outline_contour().expect("ring").segments().count(), 5, "n points make n sides");
    assert_eq!(session.project().class(board), Some(ClassCode::HORIZONTAL_PANEL), "a ring on the floor is a shelf");
}

#[test]
fn the_plane_names_the_role_and_the_makers_choice_overrides_it() {
    // ADR 0238 and U126: a board standing on its edge at 60 degrees is a post without being asked,
    // and the card's class row is the only thing that overrides the plane.
    let (mut session, mut editor, _product) = points_session();
    for (override_class, expected, why) in [
        (None, ClassCode::VERTICAL_PANEL, "a board on a leaned side is a post"),
        (Some(ClassCode::BACK_PANEL), ClassCode::BACK_PANEL, "the menu key wins"),
    ] {
        editor.start_points(crate::PanelPoints::Three);
        editor.points_push(world(0, 0, 0)).expect("the first point");
        editor.points_push(world(0, 600, 0)).expect("the edge along Y");
        editor.points_push(world(-18, 0, 400)).expect("a point on the leaned face");
        editor.set_points_class(override_class);
        let board = editor.commit_points(&mut session, crate::Lang::En).expect("the board commits");
        assert_eq!(session.project().class(board), Some(expected), "{why}");
    }
}

#[test]
fn an_unfinished_or_collinear_board_is_refused_and_writes_nothing() {
    let (mut session, mut editor, _product) = points_session();
    let revision = session.project().revision();
    editor.start_points(crate::PanelPoints::Three);
    editor.points_push(world(0, 0, 0)).expect("the first point");
    editor.points_push(world(600, 0, 0)).expect("the edge");
    let refusal = editor.commit_points(&mut session, crate::Lang::En).expect_err("two points are no board");
    assert!(refusal.contains(text::Message::PanelPointsNeedThree.text(crate::Lang::En)), "got {refusal}");
    let refusal = editor.points_push(world(300, 0, 0)).expect_err("the third point is on the edge's own line");
    assert_eq!(refusal.message(), text::Message::PanelPointsCollinear);
    assert_eq!(editor.points().expect("a draft").refusal(), Some(text::Message::PanelPointsCollinear));
    assert_eq!(session.project().revision(), revision, "a refusal writes nothing");
}

#[test]
fn escape_drops_the_points_and_leaves_no_node_and_no_revision() {
    let (mut session, mut editor, _product) = points_session();
    let revision = session.project().revision();
    let before = session.project().root().children().len();
    editor.start_points(crate::PanelPoints::Ring);
    for corner in [world(0, 0, 0), world(600, 0, 0), world(600, 400, 0)] {
        editor.points_push(corner).expect("a corner");
    }
    editor.cancel_points();
    assert!(editor.points().is_none(), "the tool ends");
    assert_eq!(session.project().revision(), revision, "no revision");
    assert_eq!(session.project().root().children().len(), before, "no node");
    // The product's creation is still the newest entry: the dropped points added none.
    session.undo().expect("the product's creation is on top of the stack");
    assert!(session.active_product().is_none(), "the undo took the frame, so the points added no entry");
}

#[test]
fn the_by_points_cell_arms_its_two_methods_and_a_second_press_drops_the_tool() {
    let (mut session, mut editor, _product) = points_session();
    editor
        .apply_ribbon_actions(
            &mut session,
            vec![ToolAction::DrawPanelPoints { method: crate::PanelPoints::Ring }],
            crate::Lang::En,
        )
        .expect("the cell arms the ring");
    assert_eq!(editor.points().map(crate::PointsDraft::method), Some(crate::PanelPoints::Ring));
    editor
        .apply_ribbon_actions(
            &mut session,
            vec![ToolAction::DrawPanelPoints { method: crate::PanelPoints::Ring }],
            crate::Lang::En,
        )
        .expect("a second press drops the mode");
    assert!(editor.points().is_none(), "the mode owns the pointer until it is pressed again");
    // The other method is its own row and replaces the running tool instead of adding to it.
    editor
        .apply_ribbon_actions(
            &mut session,
            vec![
                ToolAction::DrawPanelPoints { method: crate::PanelPoints::Ring },
                ToolAction::DrawPanelPoints { method: crate::PanelPoints::Three },
            ],
            crate::Lang::En,
        )
        .expect("the methods swap");
    assert_eq!(editor.points().map(crate::PointsDraft::method), Some(crate::PanelPoints::Three));
}

#[test]
fn the_insertion_arm_holds_one_record_and_leaves_every_other_tool() {
    // O14: the arm is view state — it names the record the next click places and writes nothing. A
    // second arming keeps the record, a second tool ends the arm, and dropping it costs no undo.
    let mut editor = Editor::new();
    editor.start_drawing_with(DrawTool::Line, 3);
    assert!(editor.drawing().is_some(), "a draft is running");

    editor.arm_insertion();
    assert!(editor.drawing().is_none(), "the insertion leaves every other pointer mode");
    assert_eq!(editor.insert_arm().map(|arm| arm.item), Some(None), "an arm holds no record yet");

    let item = model::ItemId::new(2, 7).expect("a record");
    editor.set_insert_item(item);
    assert_eq!(editor.insert_arm().map(|arm| arm.item), Some(Some(item)), "the card chooses the record");

    editor.arm_insertion();
    assert_eq!(editor.insert_arm().map(|arm| arm.item), Some(Some(item)), "a second arm keeps the record");

    editor.cancel_insertion();
    assert!(editor.insert_arm().is_none(), "Escape's own path drops the arm");
    assert!(editor.selected_nodes().is_empty(), "and touches no selection");
}

#[test]
fn the_fitting_arm_is_its_own_hand_and_commits_the_fitting_door() {
    // U251: the container's fitting row arms the same insertion gesture over the fitting records.
    // The arm is view state: re-arming the fitting tool keeps the record, every other tool ends it,
    // and switching back to the general catalogue arm drops a record the fitting list no longer
    // offers.
    let mut editor = Editor::new();
    editor.arm_fitting();
    assert!(editor.insert_arm().is_some_and(|arm| arm.fitting), "the fitting arm names its mode");
    let item = model::ItemId::new(2, 7).expect("a record");
    editor.set_insert_item(item);
    editor.arm_fitting();
    assert_eq!(editor.insert_arm().map(|arm| (arm.fitting, arm.item)), Some((true, Some(item))));
    editor.arm_insertion();
    assert_eq!(editor.insert_arm().map(|arm| (arm.fitting, arm.item)), Some((false, None)));
    editor.start_drawing_with(DrawTool::Line, 3);
    assert!(editor.insert_arm().is_none(), "one pointer mode at a time");
}

#[test]
fn the_add_accessory_row_arms_the_generic_insert_inside_the_container_it_names() {
    // U262: the menu row is the door. It arms the container first — the instance lands in the node
    // the menu was opened on — and then the generic insertion tool, whose card offers every
    // catalogue record and interior asset. A node that cannot own children, and the root, still arm
    // the tool: only the container is refused, and the instance lands at the scene root as every
    // creation does when nothing is armed (ADR 0056).
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let root = session.project().root().id();
    let drawer = Id::new(3).expect("the sample drawer");
    let panel = Id::new(2).expect("the sample shelf");
    let mut editor = Editor::new();
    let revision = session.project().revision();

    editor
        .apply_node_action(&mut session, NodeAction::AddAccessory { parent: drawer }, crate::Lang::En)
        .expect("the row arms nothing that writes");
    assert!(editor.insert_arm().is_some_and(|arm| !arm.fitting), "the generic insert is in the hand");
    assert_eq!(editor.creation_parent(), Some(drawer), "the instance lands in the container it was opened on");

    editor
        .apply_node_action(&mut session, NodeAction::AddAccessory { parent: panel }, crate::Lang::En)
        .expect("the row arms nothing that writes");
    assert!(editor.insert_arm().is_some(), "a panel still arms the tool");
    assert_eq!(editor.creation_parent(), Some(drawer), "a panel owns no children, so no container was armed");

    editor.clear_creation_parent();
    editor
        .apply_node_action(&mut session, NodeAction::AddAccessory { parent: root }, crate::Lang::En)
        .expect("the root takes no arm either");
    assert!(editor.insert_arm().is_some(), "the tool is still in the hand");
    assert_eq!(editor.creation_parent(), None, "the root is never armed");
    assert_eq!(editor.creation_target(session.project()), root, "so the instance lands at the scene root");
    assert_eq!(session.project().revision(), revision, "arming writes no document");
    assert!(!session.can_undo(), "and leaves no undo entry");
}

#[test]
fn the_add_panel_row_arms_the_panel_fill_inside_the_open_frame_or_group() {
    // U262: Add panel arms the existing Panel tool (the empty-space fill) with the container the
    // menu named as its creation parent. Arming writes nothing; the following click is the one
    // `panel.create` and one undo entry.
    let (mut project, product) = testkit::sample_product_project();
    let size = PanelNominalSize::new(millimetres(400), millimetres(300)).expect("a panel size");
    let first = project
        .add_panel(product, "First", size, None, millimetres(18), Placement::IDENTITY)
        .expect("a panel inside the product");
    let second = project
        .add_panel(product, "Second", size, None, millimetres(18), Placement::IDENTITY)
        .expect("a second panel inside the product");
    let group = project.group_nodes(&[first, second], "Group").expect("a group inside the product");
    let mut session = Session::with_directory(project, sample_catalog());
    assert!(session.open_product(product), "the frame opens");
    let mut editor = Editor::new();
    let revision = session.project().revision();

    editor
        .apply_node_action(&mut session, NodeAction::AddPanel { parent: group }, crate::Lang::En)
        .expect("the row arms the panel fill");
    assert!(editor.fill_arm().is_some(), "the Panel tool is in the hand");
    assert_eq!(editor.creation_parent(), Some(group), "the panel lands in the group the menu named");
    assert_eq!(session.project().revision(), revision, "arming writes no document");
    assert!(!session.can_undo(), "and leaves no undo entry");

    // Without an open frame the fill has no void to belong to, so the row refuses and leaves no arm.
    let mut closed = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();
    let refusal = editor
        .apply_node_action(
            &mut closed,
            NodeAction::AddPanel { parent: Id::new(3).expect("the sample drawer") },
            crate::Lang::En,
        )
        .expect_err("no open frame, no panel fill");
    assert!(refusal.contains("product") || refusal.contains("изделие"), "{refusal}");
    assert!(editor.fill_arm().is_none(), "a refused arm leaves no tool in the hand");
    assert_eq!(editor.creation_parent(), None, "and no parent armed");
}

#[test]
fn a_second_tool_ends_the_insertion_arm() {
    let mut editor = Editor::new();
    editor.arm_insertion();
    assert!(editor.insert_arm().is_some());
    editor.start_drawing_with(DrawTool::Line, 3);
    assert!(editor.insert_arm().is_none(), "one pointer mode at a time");
}

/// Two boards stacked on `Z` with a 2 mm gap: the shelf `0..16` and the cover `18..36`.
///
/// The drill's own fixture, because a segment needs two panels on one axis to have a near and a far
/// bore; the sample scene stacks nothing (K10).
fn drilling_session() -> (Session, Editor, Id, Id) {
    let size = model::PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size");
    let shelf = Panel::new(Id::new(2).expect("id"), "Shelf", size, None, millimetres(16), Placement::IDENTITY)
        .expect("a shelf");
    let cover_at = Placement::new(DVec3::new(0.0, 0.0, 18.0), geom::DQuat::IDENTITY).expect("a placed cover");
    let cover = Panel::new(Id::new(5).expect("id"), "Cover", size, None, millimetres(18), cover_at).expect("a cover");
    let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![shelf.into(), cover.into()]);
    let project = Project::new(root).expect("a project");
    let session = Session::with_directory(project, sample_catalog());
    (session, Editor::new(), Id::new(2).expect("shelf"), Id::new(5).expect("cover"))
}

#[test]
fn the_drill_cell_stores_the_mouth_the_axis_and_the_cards_bore_as_one_segment() {
    // K10, ADR 0272: the first click is the hole's centre, the second a point along the axis, and the
    // default card drills one through five millimetre bore — so the shortest hole is two clicks alone.
    let (mut session, mut editor, shelf, cover) = drilling_session();
    editor.start_drilling();
    // The card names both bores before the click: the main bore drills forward into the cover and the
    // response backwards into the shelf, each to its own thickness (U131).
    editor.drilling_mut().expect("the drill is armed").far_mut().set_kind(crate::BoreKind::Through);
    editor.drilling_mut().expect("the drill is armed").near_mut().set_kind(crate::BoreKind::Through);
    let revision = session.project().revision();
    editor.drilling_push(world(100, 100, 17)).expect("the line's start in the gap");
    assert!(editor.drilling().is_some_and(|draft| !draft.is_finished()), "one click names no axis");
    editor.drilling_push(world(100, 100, 40)).expect("a point up the axis");
    let id = editor.commit_drilling(&mut session, crate::Lang::En).expect("the segment commits");
    assert!(editor.drilling().is_none(), "the commit ends the tool");
    assert_eq!(session.project().revision(), revision.checked_next().expect("revision"), "one revision");

    let segment = session.project().drilling(id).expect("a segment");
    assert_eq!(segment.placement().translation(), DVec3::new(100.0, 100.0, 17.0), "the start is the origin");
    let axis = segment.placement().transform_vector(DVec3::Z);
    assert!(axis.abs_diff_eq(DVec3::Z, 1.0e-9), "the second click is the axis: {axis:?}");
    assert_eq!(segment.far().map(model::Bore::diameter), Some(millimetres(5)), "the card's main bore");
    assert_eq!(segment.far().map(model::Bore::depth), Some(model::BoreDepth::Through), "runs into the cover");
    assert_eq!(segment.near().map(model::Bore::depth), Some(model::BoreDepth::Through), "and the response is on");

    // One hole each way: the cover's takes its own 18 mm forward, the shelf's its 16 mm backwards.
    let holes = engine::drilled_holes(session.project(), session.catalogue(), id);
    assert_eq!(holes.len(), 2, "the line drills a panel each way");
    assert_eq!(holes[0].panel(), cover);
    assert_eq!(holes[0].depth(), millimetres(18));
    assert_eq!(holes[1].panel(), shelf);
    assert_eq!(holes[1].depth(), millimetres(16));

    session.undo().expect("one undo takes the segment back");
    assert!(session.project().drilling(id).is_none(), "the whole segment is one history entry");
}

#[test]
fn the_drill_card_names_both_bores_and_a_through_bore_types_no_depth() {
    // The card is the two chip rows and one number per bore that is wanted; a through bore draws no
    // depth row, because the panel's own thickness is its number (ADR 0272).
    let mut editor = Editor::new();
    editor.start_drilling();
    let Some(draft) = editor.drilling_mut() else {
        panic!("the drill is armed");
    };
    let view = draft.view(text::Message::ToolDrill, crate::Lang::En);
    assert_eq!(view.choices.len(), 2, "one row of chips per bore");
    assert_eq!(view.choices[0].chosen, 2, "the main bore starts through");
    assert_eq!(view.choices[1].chosen, 0, "the response bore starts absent");
    assert_eq!(view.rows.len(), 2, "an absent bore draws no number, a through bore no depth, and the line its length");
    assert_eq!(view.rows[0].param, crate::ToolParam::FarDiameter, "the card names the main bore first");
    assert_eq!(view.rows[1].param, crate::ToolParam::LineLength, "the line's own length is a row too (U131)");

    draft.far_mut().set_kind(crate::BoreKind::Blind);
    draft.near_mut().set_kind(crate::BoreKind::Blind);
    let view = draft.view(text::Message::ToolDrill, crate::Lang::En);
    assert_eq!(view.rows.len(), 5, "two blind bores hold two diameters, two depths and the line's length");
    assert_eq!(view.rows[1].param, crate::ToolParam::FarDepth, "the main bore's two numbers come first");
    assert_eq!(view.rows[3].param, crate::ToolParam::NearDepth, "then the response's");
    assert_eq!(view.rows[4].param, crate::ToolParam::LineLength);
}

#[test]
fn an_axis_that_crosses_nothing_is_refused_and_the_draft_stays_live() {
    // The engine measures the panels the axis crosses, so a hole in the air is a sentence and not an
    // invisible node; the two points stay so the maker corrects the second one (K10).
    let (mut session, mut editor, _shelf, _cover) = drilling_session();
    editor.start_drilling();
    let revision = session.project().revision();
    editor.drilling_push(world(5_000, 5_000, 40)).expect("the mouth in the air");
    editor.drilling_push(world(5_000, 5_000, 90)).expect("a point along the axis");
    let refusal = editor.commit_drilling(&mut session, crate::Lang::En).expect_err("nothing is drilled there");
    assert!(refusal.contains("Drill"), "the sentence names the segment: {refusal}");
    assert!(editor.drilling().is_some(), "the draft stays live");
    assert_eq!(session.project().revision(), revision, "a refusal writes nothing");
}

#[test]
fn escape_drops_the_drill_and_leaves_no_node_and_no_revision() {
    let (session, mut editor, _shelf, _cover) = drilling_session();
    let revision = session.project().revision();
    let before = session.project().root().children().len();
    editor.start_drilling();
    editor.drilling_push(world(100, 100, -5)).expect("the mouth");
    editor.cancel_drilling();
    assert!(editor.drilling().is_none(), "the tool ends");
    assert_eq!(session.project().revision(), revision, "no revision");
    assert_eq!(session.project().root().children().len(), before, "no node");
    assert!(session.project().drillings().is_empty(), "and no segment");
}

#[test]
fn a_support_previews_on_a_panel_face_slides_and_is_refused_on_an_edge() {
    // O31: the class names the surface; the arm clings to it, follows the pointer along it, and
    // refuses a surface the class does not name in words.
    let mut editor = Editor::new();
    editor.arm_insertion();
    let item = model::ItemId::new(2, 7).expect("a record");
    editor.set_insert_item(item);
    editor.set_insert_attach(model::Attach::Face);
    let face = crate::InsertSurface {
        attach: model::Attach::Face,
        point: DVec3::new(100.0, 50.0, 18.0),
        normal: DVec3::Z,
        walls: None,
        host: model::ClassCode::UNCLASSIFIED,
        host_id: None,
    };
    assert!(editor.offer_insert_surface(face), "a support takes a panel face");
    let first = editor.insert_preview().expect("a preview");
    assert_eq!(first.anchor, DVec3::new(100.0, 50.0, 18.0));
    assert_eq!(editor.insert_refusal(crate::Lang::En), None);

    let slid = crate::InsertSurface { point: DVec3::new(220.0, 130.0, 18.0), ..face };
    assert!(editor.offer_insert_surface(slid), "the next point slides along the same face");
    assert_eq!(editor.insert_preview().map(|preview| preview.anchor), Some(DVec3::new(220.0, 130.0, 18.0)));

    let edge = crate::InsertSurface { attach: model::Attach::Edge, point: DVec3::new(0.0, 0.0, 0.0), ..face };
    assert!(!editor.offer_insert_surface(edge), "a panel edge refuses a support");
    assert!(editor.insert_preview().is_none(), "and draws no preview");
    let refusal = editor.insert_refusal(crate::Lang::En).expect("a refusal in words");
    assert!(refusal.contains("face") && refusal.contains("edge"), "{refusal}");
    let russian = editor.insert_refusal(crate::Lang::Ru).expect("the refusal speaks the language");
    assert!(russian.contains("плоскости") && russian.contains("торцу"), "{russian}");
}

#[test]
fn an_inset_foot_previews_on_an_edge_a_rail_spans_a_niche_and_a_free_class_goes_anywhere() {
    let mut editor = Editor::new();
    editor.arm_insertion();
    let item = model::ItemId::new(2, 7).expect("a record");
    editor.set_insert_item(item);

    editor.set_insert_attach(model::Attach::Edge);
    let edge = crate::InsertSurface {
        attach: model::Attach::Edge,
        point: DVec3::new(0.0, 40.0, 10.0),
        normal: DVec3::X,
        walls: None,
        host: model::ClassCode::UNCLASSIFIED,
        host_id: None,
    };
    assert!(editor.offer_insert_surface(edge), "an inset foot takes an edge");
    assert_eq!(editor.insert_preview().map(|preview| preview.anchor), Some(DVec3::new(0.0, 40.0, 10.0)));

    editor.set_insert_attach(model::Attach::Niche);
    let no_walls = crate::InsertSurface { attach: model::Attach::Niche, walls: None, ..edge };
    assert!(!editor.offer_insert_surface(no_walls), "a niche fitting needs an opening");
    assert!(editor.insert_refusal(crate::Lang::En).is_some_and(|text| text.contains("walls")));
    let left = DVec3::new(0.0, 0.0, 500.0);
    let right = DVec3::new(800.0, 0.0, 500.0);
    let niche = crate::InsertSurface {
        attach: model::Attach::Niche,
        point: DVec3::new(400.0, 0.0, 500.0),
        normal: DVec3::Y,
        walls: Some((left, right)),
        host: model::ClassCode::UNCLASSIFIED,
        host_id: None,
    };
    assert!(editor.offer_insert_surface(niche), "a rail clings to the two side walls");
    let preview = editor.insert_preview().expect("a rail preview");
    assert_eq!(preview.walls, Some((left, right)), "the preview spans the two walls");
    assert_eq!(preview.anchor, DVec3::new(400.0, 0.0, 500.0), "and stands at their midpoint");

    editor.set_insert_attach(model::Attach::Free);
    let anywhere = crate::InsertSurface { attach: model::Attach::Edge, ..edge };
    assert!(editor.offer_insert_surface(anywhere), "a class naming no surface stays free");
    assert_eq!(editor.insert_preview().map(|preview| preview.attach), Some(model::Attach::Free));
}

#[test]
fn the_insertion_arm_reads_the_class_contact_set_and_host_classes() {
    // T22, ADR 0361: the record's class names both the contact surface and the hosts that may carry
    // it, so a handle clings only to a facade face, a sink sits only on a worktop and a pendant hangs
    // from the ceiling or a permitted panel underside.
    let mut editor = Editor::new();
    editor.arm_insertion();
    editor.set_insert_item(model::ItemId::new(2, 7).expect("a record"));

    editor.set_insert_class(Some("50.04".parse().expect("the handle class")));
    let facade = model::ClassCode::from_code(100_200).expect("10.20");
    let face = crate::InsertSurface {
        attach: model::Attach::Face,
        point: DVec3::new(100.0, 50.0, 18.0),
        normal: DVec3::X,
        walls: None,
        host: facade,
        host_id: None,
    };
    assert!(editor.offer_insert_surface(face), "a handle clings to a facade face");
    assert_eq!(editor.insert_refusal(crate::Lang::En), None);
    let edge = crate::InsertSurface { attach: model::Attach::Edge, ..face };
    assert!(!editor.offer_insert_surface(edge), "a handle does not cling to an edge");
    assert!(
        editor.insert_refusal(crate::Lang::En).is_some_and(|text| text.contains("face") && text.contains("edge")),
        "the refusal names the required and found surfaces"
    );
    let wrong_host = crate::InsertSurface { host: "20.01".parse().expect("worktop"), ..face };
    assert!(!editor.offer_insert_surface(wrong_host), "a handle is not hosted by a worktop");
    let refusal = editor.insert_refusal(crate::Lang::En).expect("a host refusal");
    assert!(refusal.contains("Handle") && refusal.contains("20.01"), "{refusal}");

    editor.set_insert_class(Some("60.01".parse().expect("the sink class")));
    let worktop = "20.01".parse().expect("worktop");
    let top_face = crate::InsertSurface {
        attach: model::Attach::Face,
        point: DVec3::new(200.0, 100.0, 900.0),
        normal: DVec3::Z,
        walls: None,
        host: worktop,
        host_id: None,
    };
    assert!(editor.offer_insert_surface(top_face), "a sink sits on a worktop top surface");
    let cabinet = crate::InsertSurface { host: "10.01.01".parse().expect("base cabinet"), ..top_face };
    assert!(!editor.offer_insert_surface(cabinet), "a sink refuses a cabinet host");

    editor.set_insert_class(Some("85.01".parse().expect("the pendant class")));
    let ceiling = crate::InsertSurface {
        attach: model::Attach::Free,
        point: DVec3::new(0.0, 0.0, 2500.0),
        normal: DVec3::Z,
        walls: None,
        host: model::ClassCode::UNCLASSIFIED,
        host_id: None,
    };
    assert!(editor.offer_insert_surface(ceiling), "a pendant hangs from the ceiling");
    let underside = crate::InsertSurface {
        attach: model::Attach::Underside,
        normal: -DVec3::Z,
        host: "10.11".parse().expect("horizontal panel"),
        host_id: None,
        ..ceiling
    };
    assert!(editor.offer_insert_surface(underside), "and under a permitted panel underside");
    let wrong_panel = crate::InsertSurface { host: "20.01".parse().expect("worktop"), ..underside };
    assert!(!editor.offer_insert_surface(wrong_panel), "a worktop underside is not permitted");
}

#[test]
fn the_insertion_arm_reads_a_contact_plane_and_refuses_a_non_opposing_face() {
    let mut editor = Editor::new();
    editor.arm_insertion();
    editor.set_insert_item(model::ItemId::new(2, 7).expect("a record"));
    editor.set_insert_class(Some("85.01".parse().expect("the pendant class")));
    let plane = model::ContactPlane::new(model::ContactPlaneId::new(1).expect("plane id"), [Length::ZERO; 3], DVec3::Z)
        .expect("contact plane");
    editor.set_insert_plane(Some(plane));
    let ceiling = crate::InsertSurface {
        attach: model::Attach::Free,
        point: DVec3::new(0.0, 0.0, 2400.0),
        normal: -DVec3::Z,
        walls: None,
        host: model::ClassCode::UNCLASSIFIED,
        host_id: None,
    };
    assert!(editor.offer_insert_surface(ceiling), "the +Z plane opposes a ceiling outward -Z face");
    assert_eq!(editor.insert_refusal(crate::Lang::En), None);
    assert!(editor.insert_preview().is_some_and(|preview| preview.plane.is_some()));

    let worktop = crate::InsertSurface { normal: DVec3::Z, point: DVec3::new(0.0, 0.0, 900.0), ..ceiling };
    assert!(!editor.offer_insert_surface(worktop), "a top face normal +Z does not oppose the pendant plane");
    let refusal = editor.insert_refusal(crate::Lang::En).expect("a refusal sentence");
    assert!(refusal.contains("contact plane"), "{refusal}");
    assert!(editor.insert_preview().is_none(), "a refused plane draws no preview");
}

#[test]
fn the_arm_holds_whether_the_record_has_a_model_and_what_a_click_does_about_it() {
    // O33: the warning and the choice live in the one InsertArm value, never in a second flag.
    let mut editor = Editor::new();
    editor.arm_insertion();
    let item = model::ItemId::new(2, 7).expect("a record");
    editor.set_insert_item(item);
    assert!(!editor.insert_missing_model(), "a new record is assumed measured until the shell says otherwise");
    assert_eq!(editor.insert_on_missing(), Some(engine::OnMissingModel::Phantom), "the phantom is the default");
    editor.set_insert_missing_model(true);
    editor.set_insert_on_missing(engine::OnMissingModel::Refuse);
    let arm = editor.insert_arm().expect("an arm");
    assert!(arm.missing_model && arm.on_missing_model == engine::OnMissingModel::Refuse);
    editor.arm_insertion();
    let arm = editor.insert_arm().expect("re-armed");
    assert!(arm.missing_model, "a second arm keeps the warning state of the record in hand");
    editor.cancel_insertion();
    assert!(editor.insert_arm().is_none());
}

#[test]
fn naming_a_node_by_geometry_writes_one_undo_entry() {
    // U182: `node.name.auto` names a placeholder from the panel's own geometry in one undo entry;
    // U253 removed the row from the context menu, so the command is reached from the palette.
    let project = sample_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let panel = Id::new(2).expect("the shelf");
    session
        .dispatch(
            engine::node_cmds::NODE_RENAME_ID,
            &serde_json::to_value(engine::NodeRename { node: panel, name: "Part 9".to_owned() }).expect("params"),
        )
        .expect("the placeholder name");
    session
        .dispatch(
            engine::node_cmds::NODE_NAME_AUTO_ID,
            &serde_json::to_value(engine::NodeNameAuto { nodes: vec![panel], ..Default::default() }).expect("params"),
        )
        .expect("the command names the node");
    assert_eq!(
        session.project().panel(panel).map(model::Panel::name),
        Some("Panel 700 × 500 × 18 mm"),
        "the panel's nominal size and thickness name it"
    );
    session.undo().expect("one undo");
    assert_eq!(session.project().panel(panel).map(model::Panel::name), Some("Part 9"));
}

#[test]
fn the_plinth_cell_builds_a_panel_plinth_along_floor_standing_facades_in_one_undo_entry() {
    use model::{ClassCode, Envelope, PanelNominalSize, PanelType, Placement, PropertyValue, SYSTEM_CLASS};

    fn floor_cabinet(project: &mut Project, name: &str, x: f64, width: i64) -> model::Id {
        let root = project.root().id();
        let class: ClassCode = "10.01".parse().expect("a cabinet class");
        let envelope = Envelope::new(millimetres(width), millimetres(500), millimetres(850)).expect("an envelope");
        let placement = Placement::new(DVec3::new(x, 0.0, 0.0), DQuat::IDENTITY).expect("a placement");
        let container = project.add_product(root, name, class, envelope, placement).expect("a floor cabinet");
        let facade_class: ClassCode = "10.20".parse().expect("a facade class");
        let rotation = geom::DMat3::from_cols(DVec3::X, DVec3::Z, DVec3::new(0.0, -1.0, 0.0));
        let facade_place =
            Placement::new(DVec3::ZERO, DQuat::from_mat3(&rotation)).expect("an upright facade placement");
        let facade = project
            .add_panel_of_kind(
                container,
                "Facade",
                PanelNominalSize::new(millimetres(width), millimetres(720)).expect("a facade size"),
                None,
                millimetres(18),
                facade_place,
                PanelType::Shelf,
            )
            .expect("a facade panel");
        project.set_property(facade, SYSTEM_CLASS, PropertyValue::class(facade_class)).expect("the facade class");
        facade
    }

    let mut project = sample_project();
    floor_cabinet(&mut project, "Cabinet A", 0.0, 400);
    floor_cabinet(&mut project, "Cabinet B", 400.0, 400);
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let before = session.project().revision();
    let children = session.project().root().children().len();
    editor
        .apply_ribbon_actions(&mut session, vec![ToolAction::CreatePlinth], crate::Lang::En)
        .expect("the plinth cell builds the automatic plinth");
    assert_eq!(session.project().revision(), before.checked_next().expect("one revision"), "one undo entry");
    assert_eq!(session.project().root().children().len(), children + 1, "the two runs joined into one node");
    let created = editor.selection.primary().expect("the new plinth is selected");
    let panel = session.project().panel(created).expect("a panel plinth");
    assert_eq!(panel.nominal_size().length(), millimetres(800), "the two facade lower edges joined");
    assert_eq!(panel.nominal_size().width(), millimetres(100), "K3's 100 mm panel plinth");
    assert_eq!(session.project().class(created), Some("20.02".parse().expect("the plinth class")));
    assert_eq!(panel.name(), "Plinth", "the first plinth takes the tool's word");
    session.undo().expect("one undo removes it");
    assert!(session.project().panel(created).is_none(), "the plinth is gone");
    assert_eq!(session.project().root().children().len(), children, "the tree is back");
    assert!(!session.can_undo(), "the build was one undo entry");
}

/// A drawn profile (20 x 10 mm rectangle at the origin) and an upright straight spine (100 mm
/// along world +Z) — the two drawings the sweep mode takes as operands (F3, ADR 0358).
fn sweep_pair_project() -> (Project, Id, Id) {
    let mut project = sample_project();
    let root = project.root().id();
    let profile = Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(20), millimetres(10)]).expect("profile");
    let profile_id =
        project.add_object(root, "Profile", Placement::IDENTITY, Geometry::Path(profile)).expect("profile node");
    let spine =
        Path::polyline(vec![[Length::ZERO, Length::ZERO], [Length::ZERO, millimetres(100)]], false).expect("spine");
    let placement = Placement::new(DVec3::ZERO, DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2)).expect("upright");
    let trajectory_id = project.add_object(root, "Spine", placement, Geometry::Path(spine)).expect("spine node");
    (project, profile_id, trajectory_id)
}

#[test]
fn the_sweep_mode_hints_each_step_and_previews_the_picked_drawings() {
    let (project, profile, trajectory) = sweep_pair_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let revision = session.project().revision();

    // Step 1: nothing picked, the bar asks for the closed profile.
    editor.start_sweep(session.project());
    assert_eq!(editor.sweep_arm().map(SweepArm::hint), Some(crate::Message::SweepStepProfile));
    assert!(!editor.sweep_arm().is_some_and(SweepArm::is_ready));
    assert_eq!(session.project().revision(), revision, "arming writes nothing");

    // Step 2: the profile is picked, the bar asks for the trajectory.
    editor.select_node(Some(profile));
    assert!(editor.update_sweep(&mut session), "the pick changed, so the arm reads it");
    assert_eq!(editor.sweep_arm().and_then(SweepArm::profile), Some(profile));
    assert_eq!(editor.sweep_arm().map(SweepArm::hint), Some(crate::Message::SweepStepPath));
    assert!(!editor.sweep_arm().is_some_and(SweepArm::is_ready), "one drawing is not a sweep yet");
    assert!(session.preview().is_empty(), "nothing is previewed before both picks");

    // Step 3: the trajectory is picked while the selection changes — the profile pick stays — and
    // the body replaces the profile drawing in the overlay before any command runs.
    editor.select_node(Some(trajectory));
    assert!(editor.update_sweep(&mut session), "the second pick builds the preview");
    assert_eq!(editor.sweep_arm().and_then(SweepArm::profile), Some(profile), "the profile pick survives the click");
    assert_eq!(editor.sweep_arm().and_then(SweepArm::trajectory), Some(trajectory));
    assert_eq!(editor.sweep_arm().map(SweepArm::hint), Some(crate::Message::SweepStepReady));
    assert!(editor.sweep_arm().is_some_and(SweepArm::is_ready));
    assert!(session.preview().geometry(profile).is_some(), "the body is drawn in place of the profile");
    assert_eq!(session.project().revision(), revision, "a preview is not an edit");
    let note = editor.sweep_arm().and_then(|arm| arm.note(session.project(), crate::Lang::En)).expect("a note");
    assert!(note.contains("Profile") && note.contains("Spine"), "the card names both drawings: {note}");
    assert!(!editor.update_sweep(&mut session), "the same picks at the same revision rebuild nothing");
}

#[test]
fn the_sweep_mode_commits_one_body_in_one_undo_entry_and_cancel_writes_nothing() {
    let (project, profile, trajectory) = sweep_pair_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_nodes(vec![profile, trajectory]);
    editor.start_sweep(session.project());
    assert_eq!(
        editor.sweep_arm().map(SweepArm::hint),
        Some(crate::Message::SweepStepReady),
        "the selection prefilled both"
    );
    assert!(editor.update_sweep(&mut session));

    let created = editor.commit_sweep(&mut session, crate::Lang::En).expect("the body is stored");
    assert!(editor.sweep_arm().is_none(), "the mode leaves with its command");
    assert!(session.preview().is_empty(), "the overlay goes with the mode");
    assert_eq!(editor.selected_nodes(), &[created], "the body is selected");
    let project = session.project();
    assert!(project.object(profile).is_none() && project.object(trajectory).is_none(), "both drawings are consumed");
    let sweep = project.object_sweep(created).expect("a sweep body");
    assert_eq!(sweep.stations().len(), 2);
    assert_eq!(sweep.stations()[1].at[2], millimetres(100), "the spine's length is the guide");
    session.undo().expect("one undo entry");
    assert!(session.project().object(created).is_none(), "undo removes the body");
    assert!(session.project().object(profile).is_some(), "undo puts the profile back");
    assert!(session.project().object(trajectory).is_some(), "undo puts the trajectory back");
    assert!(!session.can_undo(), "the whole operation was one entry");
    session.redo().expect("redo brings the body back");

    // Re-arming from the restored drawings and cancelling leaves the document and undo untouched.
    let (project2, profile2, trajectory2) = sweep_pair_project();
    let mut session2 = Session::with_directory(project2, sample_catalog());
    let mut editor2 = Editor::new();
    editor2.select_nodes(vec![profile2, trajectory2]);
    editor2.start_sweep(session2.project());
    assert!(editor2.update_sweep(&mut session2));
    let revision = session2.project().revision();
    editor2.cancel_sweep(&mut session2);
    assert!(editor2.sweep_arm().is_none(), "cancel ends the mode");
    assert!(session2.preview().is_empty(), "cancel clears the overlay");
    assert_eq!(session2.project().revision(), revision, "cancel writes nothing");
    assert!(session2.project().object(profile2).is_some() && session2.project().object(trajectory2).is_some());
    assert!(!session2.can_undo(), "cancel spends no undo entry");
}

#[test]
fn the_sweep_mode_refuses_a_crossing_trajectory_and_stays_armed() {
    let (mut project, profile, trajectory) = sweep_pair_project();
    let root = project.root().id();
    let crossed = Path::polyline(
        vec![
            [Length::ZERO, Length::ZERO],
            [millimetres(10), Length::ZERO],
            [millimetres(10), millimetres(10)],
            [Length::ZERO, millimetres(10)],
            [Length::ZERO, millimetres(-5)],
        ],
        false,
    )
    .expect("a crossing path");
    let placement = Placement::new(DVec3::ZERO, DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2)).expect("upright");
    let crossed_id = project.add_object(root, "Crossed", placement, Geometry::Path(crossed)).expect("crossed node");
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.start_sweep(session.project());
    editor.select_nodes(vec![profile, crossed_id]);
    assert!(editor.update_sweep(&mut session));
    assert!(!editor.sweep_arm().is_some_and(SweepArm::is_ready), "a crossing guide draws nothing");
    assert!(
        editor.sweep_arm().and_then(SweepArm::refusal).is_some_and(|reason| reason.contains("crosses itself")),
        "the refusal names the crossing: {:?}",
        editor.sweep_arm().and_then(SweepArm::refusal)
    );
    assert!(session.preview().is_empty(), "a refused preview leaves no stale body");
    assert!(editor.commit_sweep(&mut session, crate::Lang::En).is_err(), "a refused sweep is not stored");
    assert!(editor.sweep_arm().is_some(), "the arm stays live to fix the pick");

    // Replacing the trajectory with a valid path rebuilds the preview and the commit lands.
    editor.select_node(Some(trajectory));
    assert!(editor.update_sweep(&mut session));
    assert!(editor.sweep_arm().is_some_and(SweepArm::is_ready));
    assert!(editor.sweep_arm().and_then(SweepArm::refusal).is_none());
    assert!(editor.commit_sweep(&mut session, crate::Lang::En).is_ok());
}

/// Three closed section drawings at z = 0, 50 and 100 mm, the shapes of a tapered loft (F2).
fn loft_sections_project() -> (Project, Id, Id, Id) {
    let mut project = sample_project();
    let root = project.root().id();
    let square = |size: i64| {
        Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(size), millimetres(size)]).expect("a square")
    };
    let placed = |z: i64| Placement::new(DVec3::new(0.0, 0.0, z as f64), DQuat::IDENTITY).expect("a placement");
    let base = project.add_object(root, "Base", Placement::IDENTITY, Geometry::Path(square(20))).expect("base node");
    let waist = project.add_object(root, "Waist", placed(50), Geometry::Path(square(14))).expect("waist node");
    let tip = project.add_object(root, "Tip", placed(100), Geometry::Path(square(8))).expect("tip node");
    (project, base, waist, tip)
}

#[test]
fn the_loft_mode_collects_closed_sections_in_order_and_previews_the_body() {
    let (project, base, waist, tip) = loft_sections_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    let revision = session.project().revision();

    editor.start_loft(session.project());
    assert_eq!(editor.loft_arm().map(LoftArm::hint), Some(crate::Message::LoftStepSections));
    assert!(!editor.loft_arm().is_some_and(LoftArm::is_ready));
    assert_eq!(session.project().revision(), revision, "arming writes nothing");

    // Clicking a section drawing appends it in click order; one section is not a loft yet.
    editor.select_node(Some(waist));
    assert!(editor.update_loft(&mut session));
    assert_eq!(editor.loft_arm().map(LoftArm::sections), Some(&[waist][..]));
    assert_eq!(editor.loft_arm().map(LoftArm::hint), Some(crate::Message::LoftStepSections));
    assert!(!editor.loft_arm().is_some_and(LoftArm::is_ready), "one section builds nothing");
    assert!(session.preview().is_empty());

    // The second pick keeps the first and appends to the ordered list.
    editor.select_node(Some(base));
    assert!(editor.update_loft(&mut session));
    assert_eq!(editor.loft_arm().map(LoftArm::sections), Some(&[waist, base][..]));
    assert_eq!(editor.loft_arm().map(LoftArm::hint), Some(crate::Message::LoftStepReady));
    assert!(editor.loft_arm().is_some_and(LoftArm::is_ready));
    assert!(session.preview().geometry(waist).is_some(), "the preview replaces the first section");
    assert_eq!(session.project().revision(), revision, "a preview is not an edit");
    let note = editor.loft_arm().and_then(|arm| arm.note(session.project(), crate::Lang::En)).expect("a note");
    assert!(note.contains("1 Waist") && note.contains("2 Base"), "the card lists the order: {note}");
    assert!(!editor.update_loft(&mut session), "the same picks at the same revision rebuild nothing");

    // Toggling an end closure rebuilds the preview once and keeps the order.
    editor.set_loft_ends(model::SweepEnds { start: model::SweepEnd::Cap, end: model::SweepEnd::Collapse });
    assert!(editor.update_loft(&mut session), "a changed end closure rebuilds the preview");
    assert_eq!(
        editor.loft_arm().map(LoftArm::ends),
        Some(model::SweepEnds { start: model::SweepEnd::Cap, end: model::SweepEnd::Collapse })
    );
    assert!(editor.loft_arm().is_some_and(LoftArm::is_ready));
    let _ = tip;
}

#[test]
fn the_loft_mode_prefills_the_selection_order_commits_one_body_and_cancel_writes_nothing() {
    let (project, base, waist, tip) = loft_sections_project();
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_nodes(vec![base, waist, tip]);
    editor.start_loft(session.project());
    assert_eq!(editor.loft_arm().map(LoftArm::sections), Some(&[base, waist, tip][..]));
    assert!(editor.update_loft(&mut session));
    editor.set_loft_ends(model::SweepEnds { start: model::SweepEnd::Cap, end: model::SweepEnd::Collapse });
    assert!(editor.update_loft(&mut session));

    let created = editor.commit_loft(&mut session, crate::Lang::En).expect("the loft is stored");
    assert!(editor.loft_arm().is_none(), "the mode leaves with its command");
    assert!(session.preview().is_empty(), "the overlay goes with the mode");
    assert_eq!(editor.selected_nodes(), &[created]);
    let project = session.project();
    assert!(project.object(base).is_none() && project.object(waist).is_none() && project.object(tip).is_none());
    let loft = project.object_loft(created).expect("a loft body");
    assert_eq!(loft.sections().len(), 3);
    assert_eq!(loft.sections()[1].placement().translation().z, 50.0);
    assert_eq!(loft.sections()[2].placement().translation().z, 100.0);
    assert_eq!(loft.ends().end, model::SweepEnd::Collapse);
    session.undo().expect("one undo entry");
    assert!(session.project().object(created).is_none());
    assert!(session.project().object(base).is_some());
    assert!(session.project().object(waist).is_some());
    assert!(session.project().object(tip).is_some());
    assert!(!session.can_undo(), "the operation was one entry");
    session.redo().expect("redo brings the loft back");

    // Re-arming from the restored drawings and cancelling leaves the document untouched.
    let (project2, base2, waist2, tip2) = loft_sections_project();
    let mut session2 = Session::with_directory(project2, sample_catalog());
    let mut editor2 = Editor::new();
    editor2.select_nodes(vec![base2, waist2, tip2]);
    editor2.start_loft(session2.project());
    assert!(editor2.update_loft(&mut session2));
    let revision = session2.project().revision();
    editor2.cancel_loft(&mut session2);
    assert!(editor2.loft_arm().is_none());
    assert!(session2.preview().is_empty());
    assert_eq!(session2.project().revision(), revision, "cancel writes nothing");
    assert!(session2.project().object(base2).is_some() && session2.project().object(tip2).is_some());
    assert!(!session2.can_undo());
}

#[test]
fn the_loft_mode_refuses_an_opposite_winding_and_stays_armed() {
    let mut project = sample_project();
    let root = project.root().id();
    let counter = Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(10), millimetres(10)]).expect("square");
    let clockwise = Path::polyline(
        vec![
            [Length::ZERO, Length::ZERO],
            [Length::ZERO, millimetres(10)],
            [millimetres(10), millimetres(10)],
            [millimetres(10), Length::ZERO],
        ],
        true,
    )
    .expect("clockwise square");
    let first = project.add_object(root, "Counter", Placement::IDENTITY, Geometry::Path(counter)).expect("first node");
    let placed = Placement::new(DVec3::new(0.0, 0.0, 80.0), DQuat::IDENTITY).expect("a placement");
    let second = project.add_object(root, "Clockwise", placed, Geometry::Path(clockwise)).expect("second node");
    let mut session = Session::with_directory(project, sample_catalog());
    let mut editor = Editor::new();
    editor.select_nodes(vec![first, second]);
    editor.start_loft(session.project());
    assert!(editor.update_loft(&mut session));
    assert!(!editor.loft_arm().is_some_and(LoftArm::is_ready), "opposite windings build nothing");
    assert!(
        editor.loft_arm().and_then(LoftArm::refusal).is_some_and(|reason| reason.contains("winds opposite")),
        "the refusal names the winding: {:?}",
        editor.loft_arm().and_then(LoftArm::refusal)
    );
    assert!(session.preview().is_empty(), "a refused preview leaves no stale body");
    assert!(editor.commit_loft(&mut session, crate::Lang::En).is_err(), "a refused loft is not stored");
    assert!(editor.loft_arm().is_some(), "the arm stays live to fix the picks");
}

#[test]
fn a_cutout_drawn_on_a_panel_face_cuts_one_cutout_in_one_undo_entry() {
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();
    let panel = Id::new(2).expect("sample panel");
    editor.select_node(Some(panel));
    let revision = session.project().revision();
    editor.start_cutout_drawing(panel);
    let points = [(100, 100), (300, 100), (300, 250), (100, 250)];
    for (index, (x, y)) in points.into_iter().enumerate() {
        editor.drawing_point([millimetres(x), millimetres(y)]).expect("cutout point");
        if index == 3 {
            let refusal = editor
                .commit_drawing(&mut session, Placement::IDENTITY, crate::Lang::En)
                .expect_err("an open contour is refused");
            assert!(
                refusal.contains(text::Message::CutoutContourOpen.text(crate::Lang::En)),
                "the refusal names the open contour: {refusal}"
            );
            assert!(editor.drawing().is_some(), "the refusal keeps the draft editable");
        }
    }
    let drawn = editor
        .close_and_commit_drawing(&mut session, Placement::IDENTITY, crate::Lang::En)
        .expect("the closed contour cuts the panel");
    assert_eq!(drawn.intent, DrawIntent::Cutout(panel));
    assert!(editor.drawing().is_none(), "the close ends the tool");
    assert_eq!(session.project().revision(), revision.checked_next().expect("one revision"));
    let machining = session.project().panel(panel).expect("panel").machining();
    assert_eq!(machining.len(), 1, "one cutout");
    let CutoutShape::Contour(ring) = machining[0].cutout().expect("cutout").shape() else {
        panic!("a contour cutout");
    };
    assert_eq!(ring.bounds_micrometres(), ([100_000, 100_000], [300_000, 250_000]));
    session.undo().expect("one undo removes the cutout");
    assert!(session.project().panel(panel).expect("panel").machining().is_empty());
    assert!(!session.can_undo(), "the cutout was one undo entry");
}

#[test]
fn a_blind_cutout_drawn_on_a_panel_face_stores_the_chosen_depth_and_refuses_an_impossible_one() {
    let mut session = Session::with_directory(sample_project(), sample_catalog());
    let mut editor = Editor::new();
    let panel = Id::new(2).expect("sample panel");
    editor.select_node(Some(panel));
    let revision = session.project().revision();
    editor.start_cutout_drawing(panel);
    editor.set_cutout_depth(model::CutoutDepth::Blind { depth: millimetres(6) });
    let points = [(100, 100), (300, 100), (300, 250), (100, 250)];
    for (x, y) in points {
        editor.drawing_point([millimetres(x), millimetres(y)]).expect("cutout point");
    }
    let drawn = editor
        .close_and_commit_drawing(&mut session, Placement::IDENTITY, crate::Lang::En)
        .expect("the closed blind contour cuts the panel");
    assert_eq!(drawn.intent, DrawIntent::Cutout(panel));
    assert_eq!(session.project().revision(), revision.checked_next().expect("one revision"));
    let machining = session.project().panel(panel).expect("panel").machining();
    assert_eq!(machining.len(), 1, "one cutout");
    let CutoutShape::Contour(ring) = machining[0].cutout().expect("cutout").shape() else {
        panic!("a contour cutout");
    };
    assert_eq!(ring.bounds_micrometres(), ([100_000, 100_000], [300_000, 250_000]));
    assert_eq!(
        machining[0].cutout().expect("cutout").depth(),
        model::CutoutDepth::Blind { depth: millimetres(6) },
        "the chosen blind depth is stored on the cutout"
    );
    session.undo().expect("one undo removes the cutout");
    assert!(session.project().panel(panel).expect("panel").machining().is_empty());
    assert!(!session.can_undo(), "the cutout was one undo entry");

    // A depth at the panel thickness is refused with the readable sentence and leaves no record.
    editor.start_cutout_drawing(panel);
    editor.set_cutout_depth(model::CutoutDepth::Blind { depth: millimetres(18) });
    for (x, y) in points {
        editor.drawing_point([millimetres(x), millimetres(y)]).expect("cutout point");
    }
    let revision = session.project().revision();
    let refusal = editor
        .close_and_commit_drawing(&mut session, Placement::IDENTITY, crate::Lang::En)
        .expect_err("a blind cutout as deep as the board is refused");
    assert!(
        refusal.contains(&text::Message::CutoutDepthTooDeep.with(crate::Lang::En, ["18"])),
        "the refusal states the thickness limit: {refusal}"
    );
    assert_eq!(session.project().revision(), revision, "the refusal writes nothing");
    assert!(session.project().panel(panel).expect("panel").machining().is_empty());
    assert!(editor.drawing().is_some(), "the refused draft stays editable");
}

#[test]
fn the_interior_asset_section_saves_and_inserts_without_touching_the_document() {
    use catalog::{ContentHash, InteriorAsset, InteriorLibrary, PartPath, PartRef, Slug, default_folders};
    let project = sample_project();
    let panel = Id::new(2).expect("the sample panel");
    let hash = ContentHash::of_bytes(b"chair part");
    let part = PartRef::new(PartPath::new("parts/chair.z3l").expect("a path"), hash, None);
    let asset_id = model::ItemId::new(model::ItemId::INTERIOR_PACKAGE, 1).expect("an asset id");
    let asset = InteriorAsset::new(
        asset_id,
        "Chair",
        Slug::new("seating").expect("a folder"),
        Some("80.01".parse().expect("a class")),
        None,
        None,
        None,
        part,
        None,
    )
    .expect("an asset record");
    let library = InteriorLibrary::new(default_folders().expect("folders"), vec![asset], 2).expect("a library");
    let mut session = Session::with_directory(project, sample_catalog()).with_interior(library);
    let mut editor = Editor::new();
    editor.select_node(Some(panel));
    editor.asset_panel_mut().name = "Chair".to_owned();
    editor.asset_panel_mut().folder = Some("seating".to_owned());
    let revision = session.project().revision();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 720.0));
    let frame = |ctx: &egui::Context,
                 editor: &mut Editor,
                 session: &mut Session,
                 events: Vec<egui::Event>|
     -> egui::FullOutput {
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        ctx.run_ui(input, |ui| {
            editor.show_scene_tree(ui, session, &[]);
        })
    };
    let at = |output: &egui::FullOutput, label: &str| -> Option<egui::Pos2> { node_center(output, label) };
    let save = text::Message::AssetSaveSelection.text(text::Lang::En);
    let insert = text::Message::AssetInsert.text(text::Lang::En);
    let first = frame(&ctx, &mut editor, &mut session, Vec::new());
    let save_at = at(&first, save).expect("the save button is published");
    let insert_at = at(&first, insert).expect("the insert button is published");
    first.drop_without_applying_deltas();
    let click = |ctx: &egui::Context, editor: &mut Editor, session: &mut Session, pos: egui::Pos2| {
        let press = |pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [vec![egui::Event::PointerMoved(pos)], vec![press(true)], vec![press(false)]] {
            frame(ctx, editor, session, events).drop_without_applying_deltas();
        }
    };
    click(&ctx, &mut editor, &mut session, save_at);
    assert_eq!(
        editor.take_asset_request(),
        Some(crate::AssetAction::Save { name: "Chair".to_owned(), folder: "seating".to_owned() }),
        "the save button asks the shell for the selection"
    );
    click(&ctx, &mut editor, &mut session, insert_at);
    assert_eq!(
        editor.insert_arm().and_then(|arm| arm.item),
        Some(asset_id),
        "the insert button arms the insertion tool with the asset"
    );
    assert_eq!(session.project().revision(), revision, "the asset section writes no document");
}

#[test]
fn the_interior_asset_section_promotes_an_asset_with_the_chosen_package_and_kind() {
    use catalog::{ContentHash, InteriorAsset, InteriorLibrary, PartPath, PartRef, Slug, default_folders};
    let project = sample_project();
    let hash = ContentHash::of_bytes(b"sink part");
    let part = PartRef::new(PartPath::new("parts/sink.z3l").expect("a path"), hash, None);
    let asset_id = model::ItemId::new(model::ItemId::INTERIOR_PACKAGE, 1).expect("an asset id");
    let asset = InteriorAsset::new(
        asset_id,
        "Sink",
        Slug::new("fixtures").expect("a folder"),
        Some("60.01".parse().expect("a class")),
        None,
        None,
        None,
        part,
        None,
    )
    .expect("an asset record");
    let library = InteriorLibrary::new(default_folders().expect("folders"), vec![asset], 2).expect("a library");
    let catalogue = sample_catalog();
    let kind = catalogue.kinds().iter().next().expect("a kind").code();
    let mut session = Session::with_directory(project, catalogue).with_interior(library);
    let mut editor = Editor::new();
    editor.asset_panel_mut().promote_open = Some(asset_id);
    editor.asset_panel_mut().promote_package = Some("shop".to_owned());
    editor.asset_panel_mut().promote_kind = Some(kind.get());
    editor.asset_panel_mut().promote_name = "Sink".to_owned();
    editor.asset_panel_mut().promote_slug = "sink".to_owned();
    let revision = session.project().revision();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 720.0));
    let label = text::Message::AssetPromoteConfirm.text(text::Lang::En);
    let frame = |ctx: &egui::Context,
                 editor: &mut Editor,
                 session: &mut Session,
                 events: Vec<egui::Event>|
     -> egui::FullOutput {
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        ctx.run_ui(input, |ui| {
            editor.show_scene_tree(ui, session, &["shop".to_owned()]);
        })
    };
    let first = frame(&ctx, &mut editor, &mut session, Vec::new());
    let at = node_center(&first, label).expect("the promote confirm button is published");
    first.drop_without_applying_deltas();
    let press = |pressed: bool| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    for events in [vec![egui::Event::PointerMoved(at)], vec![press(true)], vec![press(false)]] {
        frame(&ctx, &mut editor, &mut session, events).drop_without_applying_deltas();
    }
    assert_eq!(
        editor.take_asset_request(),
        Some(crate::AssetAction::Promote {
            asset: asset_id,
            package: "shop".to_owned(),
            kind,
            name: "Sink".to_owned(),
            slug: "sink".to_owned(),
        })
    );
    assert_eq!(session.project().revision(), revision, "the promotion form writes no document");
}

#[test]
fn the_array_tool_arms_on_a_source_and_a_controller_and_drops_a_stale_arm() {
    use engine::{NODE_ARRAY_CREATE_ID, NodeArrayCreate};
    let mut session = Session::with_directory(sample_project(), testkit::sample_catalog());
    let panel = Id::new(2).expect("shelf");
    let mut editor = Editor::new();
    editor.arm_array(session.project(), panel).expect("a panel seeds an array");
    let arm = editor.array_arm().expect("the array tool is armed");
    assert!(!arm.is_editing(), "a plain node is a source waiting for Create");
    assert_eq!(arm.counts(), [2, 1, 1], "the project's default grid");
    assert_eq!(arm.hint(), text::Message::ArrayStepCreate);
    // The cell toggles the same arm off and keeps the tool on a second arming.
    editor.toggle_array(session.project(), panel).expect("toggle off");
    assert!(editor.array_arm().is_none(), "a second press drops the tool");
    editor.arm_array(session.project(), panel).expect("arm again");
    // Selecting another node clears the arm so the card never edits a node nobody selected.
    let other = Id::new(4).expect("front");
    editor.select_node(Some(other));
    assert!(editor.array_arm().is_none(), "a selection change retargets and clears the arm");

    let params = serde_json::to_value(NodeArrayCreate {
        node: panel,
        counts: [2, 3, 1],
        spacing: [testkit::millimetres(700), testkit::millimetres(600), Length::ZERO],
        mode: model::ArrayMode::Linked,
    })
    .expect("params");
    let controller = session
        .dispatch(NODE_ARRAY_CREATE_ID, &params)
        .expect("create the array")
        .created_id()
        .expect("a controller id");
    editor.arm_array(session.project(), controller).expect("a controller is editable");
    let arm = editor.array_arm().expect("armed on the controller");
    assert!(arm.is_editing());
    assert_eq!(arm.counts(), [2, 3, 1]);
    assert_eq!(arm.mode(), model::ArrayMode::Linked);
    assert_eq!(arm.hint(), text::Message::ArrayStepEdit);
    editor.cancel_array();
    assert!(editor.array_arm().is_none(), "Escape/Close drops the tool");

    // Undoing the creation removes the controller and retain_array drops the stale arm.
    editor.arm_array(session.project(), controller).expect("re-arm before undo");
    session.undo().expect("undo creation");
    editor.retain_array(session.project());
    assert!(editor.array_arm().is_none(), "a target that left the document clears the arm");
}
