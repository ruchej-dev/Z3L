//! The shell's one frame, asserted without a window.
//!
//! `App::frame` is the whole interface: the header, the ribbon, the floating panels, the
//! scene, the cluster and the modals. These tests drive it with an [`egui::Context`] and
//! [`egui::RawInput`] — no window, no device, no adapter — and assert what a live session used to
//! check by eye: the scene rectangle and its camera aspect in every panel and ribbon state, the fact
//! that the chrome keeps the presses it covers, that the split views tile the scene and their
//! borders stay grabbable, that a modal keeps the keys, and that no chrome gesture writes a revision
//! (U78).
//!
//! Changes when: the frame's order, a chrome gesture, a split layout or the shell's key handling
//! changes.

#![allow(clippy::expect_used)]

use crate::file_picker::{Order, PickMode};
use eframe::egui;
use geom::DVec2;
use model::SnapKind;
use model::{ClassCode, ContourSegment, Envelope, Id};
use scene::Camera;
use text::{Lang, Message};
use ui::settings::{MAX_HANDLE_POINTS, MAX_RING_PERCENT, MIN_HANDLE_POINTS, MIN_RING_PERCENT};
use ui::{DrawIntent, DrawTool, FieldParam, MeasureStage, Orientation, TransformMode};
use units::Length;

use super::*;
use crate::document::WHEEL_NOTCH_POINTS;
use crate::scene_build::home_camera;

/// The window a headless frame is drawn into: the default launch size (M2).
fn screen() -> egui::Rect {
    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 840.0))
}

/// Ctrl+Shift, the modifier pair the panel fold takes.
fn ctrl_shift() -> egui::Modifiers {
    egui::Modifiers { shift: true, ..egui::Modifiers::CTRL }
}

#[test]
fn the_loft_tool_collects_sections_shows_order_and_caps_and_commits_one_undo_entry() {
    // F2, ADR 0360: press Loft, pick closed section drawings in click order; the bar names every
    // step, the preview replaces the first section, the card lists the order and closures, and
    // Enter stores one body in one undo entry while Escape spends nothing.
    let mut session = crate::scene_build::empty_session().expect("an empty scene");
    let root = session.project().root().id();
    let square = |size: i64| {
        model::Path::rectangle(
            [units::Length::ZERO, units::Length::ZERO],
            [testkit::millimetres(size), testkit::millimetres(size)],
        )
        .expect("a closed square")
    };
    let base = session
        .dispatch(
            "object.path.create",
            &serde_json::json!({
                "parent": root,
                "name": "Base",
                "placement": model::Placement::IDENTITY,
                "path": square(20),
            }),
        )
        .expect("base drawing")
        .created_id()
        .expect("base id");
    let placed =
        model::Placement::new(geom::DVec3::new(0.0, 0.0, 100.0), geom::DQuat::IDENTITY).expect("a placed section");
    let top = session
        .dispatch(
            "object.path.create",
            &serde_json::json!({
                "parent": root,
                "name": "Top",
                "placement": placed,
                "path": square(10),
            }),
        )
        .expect("top drawing")
        .created_id()
        .expect("top id");

    let mut harness = Harness::with_session("loft-tool", session);
    if let Some(tab) = ui::toolbars::spec::tab("model") {
        harness.app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    harness.settle();
    let before = harness.revision();
    assert!(!harness.drew(Message::LoftStepSections.text(Lang::En)), "an idle bar asks nothing: {:?}", harness.drawn);

    let cell = harness.face(Message::ToolLoft.text(Lang::En)).expect("the Loft cell is on the Model strip");
    harness.click(cell, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().editor.loft_arm().is_some(), "the cell arms the loft mode");
    assert_eq!(harness.revision(), before, "arming writes nothing");
    assert!(
        harness.drew(Message::LoftStepSections.text(Lang::En)),
        "step 1 asks for closed sections: {:?}",
        harness.drawn
    );

    // The selection order is the section order.
    harness.app.tabs.active_mut().editor.select_nodes(vec![base, top]);
    harness.settle();
    let document = harness.app.tabs.active();
    let arm = document.editor.loft_arm().expect("still armed").clone();
    assert_eq!(arm.sections(), &[base, top], "the click order is the section order");
    assert!(arm.is_ready(), "two sections build the loft");
    assert!(document.session.preview().geometry(base).is_some(), "the preview replaces the first section");
    assert_eq!(harness.revision(), before, "a preview is not an edit");
    assert!(harness.drew(Message::LoftStepReady.text(Lang::En)), "the bar asks for the check: {:?}", harness.drawn);

    let view = document.card_view(Lang::En).expect("the loft card shows once a body is ready");
    assert_eq!(view.title, Some(Message::ToolLoft));
    assert_eq!(view.choices.len(), 2, "the card shows both end closures");
    assert_eq!(view.choices[0].label, Some(Message::ProfileStart));
    assert_eq!(view.choices[1].label, Some(Message::ProfileEnd));
    assert_eq!(view.choices[0].options, vec![Message::SweepEndCap, Message::SweepEndCollapse]);
    let note = view.note.as_deref().expect("the card lists the sections in order");
    assert!(note.contains("1 Base") && note.contains("2 Top"), "the card note lists the order: {note}");
    let body = document.session.drawn_geometry(base).expect("the preview geometry");
    let body = body.as_constructive().expect("a constructive body");
    let mesh = param::build_loft_mesh(body).expect("the preview mesh");
    let (min, max) = mesh.bounds_micrometres();
    assert_eq!(max[2] - min[2], 100_000, "the preview spans both section frames");

    // Choosing a collapsed end updates the card and the arm.
    harness
        .app
        .tabs
        .active_mut()
        .editor
        .set_loft_ends(model::SweepEnds { start: model::SweepEnd::Cap, end: model::SweepEnd::Collapse });
    harness.settle();
    let document = harness.app.tabs.active();
    let view = document.card_view(Lang::En).expect("the card reflects the ends");
    assert_eq!(view.choices[1].chosen, 1, "the collapsed option is the chosen one");

    // Escape drops the arm and the preview for free.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    let document = harness.app.tabs.active();
    assert!(document.editor.loft_arm().is_none(), "Escape drops the arm");
    assert!(document.session.preview().is_empty(), "Escape drops the preview");
    assert_eq!(harness.revision(), before, "and writes nothing");
    assert!(document.session.project().object(base).is_some() && document.session.project().object(top).is_some());

    // Re-arm, collapse the far end and commit with Enter: one body, one undo entry, sources spent.
    harness.app.tabs.active_mut().editor.select_nodes(vec![base, top]);
    {
        let document = harness.app.tabs.active_mut();
        document.editor.start_loft(document.session.project());
    }
    harness.settle();
    harness
        .app
        .tabs
        .active_mut()
        .editor
        .set_loft_ends(model::SweepEnds { start: model::SweepEnd::Cap, end: model::SweepEnd::Collapse });
    harness.settle();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    let document = harness.app.tabs.active();
    assert!(document.editor.loft_arm().is_none(), "the tool ended with its command");
    assert!(document.session.preview().is_empty(), "the overlay goes with the mode");
    let selected = document.editor.selected_nodes().to_vec();
    let [object] = selected.as_slice() else {
        panic!("the committed loft is the selection: {selected:?}");
    };
    let project = document.session.project();
    assert!(project.object(base).is_none() && project.object(top).is_none(), "both sections are consumed");
    let loft = project.object_loft(*object).expect("a loft body");
    assert_eq!(loft.sections().len(), 2);
    assert_eq!(loft.ends().end, model::SweepEnd::Collapse);
    assert!(harness.revision() != before, "the command moved the revision");
    harness.app.tabs.active_mut().session.undo().expect("one undo entry");
    let project = harness.app.tabs.active().session.project();
    assert!(project.object(*object).is_none(), "undo removes the body");
    assert!(project.object(base).is_some() && project.object(top).is_some(), "undo restores both drawings");
}

/// A headless application, the context that stands in for its window, and the workspace file it
/// would write to.
///
/// Everything below it is the real interface: [`App::headless`] composes the same shell the
/// window composes, and [`Harness::run`] draws the same frame `eframe::App::ui` draws (U77).
struct Harness {
    ctx: egui::Context,
    app: App,
    /// The window rectangle the headless frame draws into, normally the launch size (M2).
    screen: egui::Rect,
    /// Where the workspace would be written; the tests never write it, but a headless run must not
    /// be able to reach the file in the OS config directory.
    path: std::path::PathBuf,
    /// The text the last frame drew, so a test reads what the user would see.
    drawn: Vec<String>,
    /// Where the last frame drew each text, so a test can press a row by the name on it.
    drawn_rects: Vec<(egui::Rect, String)>,
    /// The cursor the last frame asked the window for: the one place a cursor is decided (X37).
    cursor: egui::CursorIcon,
    /// The named controls of the last frame with the rectangle each one took and the role it says it
    /// is.
    ///
    /// The ribbon's faces are not on a pitch a test can count — a split cell adds its caret column
    /// and a group its divider — so a test is told where the frame put a control instead of
    /// recomputing the strip's metrics. The role tells a row's caption from the button beside it
    /// when both say the same words (U146).
    faces: Vec<(egui::accesskit::Role, String, egui::Rect)>,
    /// The scene rectangle the frame before the last one gave the split views, so [`Harness::settle`]
    /// can tell a settled frame from one whose layout is still moving.
    last_scene: Option<egui::Rect>,
    /// Text the last frame asked the window to put on the clipboard (J42).
    copied: Vec<String>,
    /// The accessible role and label of the last frame's keyboard focus, if one was named (Y73).
    focus: Option<(egui::accesskit::Role, String)>,
}

impl Harness {
    fn new(name: &str) -> Self {
        Self::with_session(name, crate::scene_build::demo_session().expect("the sample session builds"))
    }

    /// A headless application around one session, for a test that wants a document of its own.
    fn with_session(name: &str, session: engine::Session) -> Self {
        Self::in_folder(name, session, |_| {})
    }

    /// The same, with `plant` called on the fresh workspace folder before the shell reads it.
    ///
    /// A scratch folder is wiped when it is named, so a file the shell must find at start — the
    /// workshop's standards — has to be written after the folder exists and before the app is built.
    fn with_standards(name: &str, session: engine::Session, body: &str) -> Self {
        Self::in_folder(name, session, |folder| {
            std::fs::write(folder.join("standards.json"), body).expect("the standards file a workshop edits");
        })
    }

    fn in_folder(name: &str, session: engine::Session, plant: impl FnOnce(&std::path::Path)) -> Self {
        let folder = testkit::scratch_dir(name);
        plant(&folder);
        let path = folder.join("settings.json");
        let ctx = egui::Context::default();
        // The accessible tree names every ribbon face with the rectangle it took, which is how a test
        // aims at a caret without repeating the strip's layout.
        ctx.enable_accesskit();
        let app = App::headless(&ctx, path.clone(), Settings::default(), session)
            .expect("the application builds with no device, no adapter and no window");
        Self {
            ctx,
            app,
            screen: screen(),
            path,
            drawn: Vec::new(),
            drawn_rects: Vec::new(),
            cursor: egui::CursorIcon::Default,
            faces: Vec::new(),
            last_scene: None,
            copied: Vec::new(),
            focus: None,
        }
    }

    /// Runs one real frame with `events` and returns the chrome it gave the window.
    ///
    /// A window hands the frame's texture deltas to the renderer; a test has none, and epaint asserts
    /// on drop that a delta was applied, so the frame is closed here.
    fn run(&mut self, events: Vec<egui::Event>) -> Chrome {
        self.run_with(egui::Modifiers::NONE, events)
    }

    /// Runs one real frame with `modifiers` held, the way the window reports them.
    ///
    /// `egui` learns the held modifiers from a modifier event, not from the keys or the pointer
    /// press that carries them, so a test that shifts a click reports the pair it holds.
    fn run_with(&mut self, modifiers: egui::Modifiers, mut events: Vec<egui::Event>) -> Chrome {
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        let mut chrome = None;
        let mut output =
            self.ctx.run_ui(egui::RawInput { screen_rect: Some(self.screen), events, ..Default::default() }, |ui| {
                chrome = Some(self.app.frame(ui));
            });
        self.drawn = crate::test_support::drawn_text(&output.shapes);
        self.drawn_rects = crate::test_support::drawn_text_rects(&output.shapes);
        self.cursor = output.platform_output.cursor_icon;
        self.faces = accessible_faces(&output);
        self.focus = accessible_focus(&output);
        self.copied.extend(output.platform_output.commands.iter().filter_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        }));
        self.last_scene = self.app.tabs.active().scene_rect();
        // A window applies the viewport commands it is given; a headless run has to play that part,
        // or a carry that asks the pointer back onto its piece never gets an answer (ADR 0156).
        output.textures_delta.clear();
        chrome.expect("the frame drew the interface")
    }

    /// Runs one idle frame, with no input at all.
    fn frame(&mut self) -> Chrome {
        self.run(Vec::new())
    }

    /// How many repaint requests the shell's own code made in the frame before the last one.
    ///
    /// `egui` names a frame's causes one pass later, and its own widgets ask for frames of their own
    /// (a scroll area that follows its content, a fading hover), so a delay is no evidence: the
    /// file that asked is. The shell's own file is where a frame asks for the frame after it, and a
    /// call that landed is the reason it does (X111).
    fn shell_requests(&self) -> usize {
        self.ctx.repaint_causes().iter().filter(|cause| cause.file.ends_with("app/src/main.rs")).count()
    }

    /// Draws idle frames until the scene rectangle stops moving.
    ///
    /// A gesture leaves work for the frame after it: the side panels narrow over
    /// [`ANIMATION_SECONDS`], and the status bar grows for the one frame that announces a rebuild.
    /// The measurement is read after both have settled, so a test compares the layout and not the
    /// middle of an animation.
    fn settle(&mut self) -> Chrome {
        let mut chrome = self.frame();
        let mut stable = 0;
        for _ in 0..12 {
            let previous = self.last_scene;
            chrome = self.frame();
            stable = if self.last_scene == previous { stable + 1 } else { 0 };
            if stable >= 2 {
                return chrome;
            }
        }
        chrome
    }

    /// Moves the pointer to `pos` and presses `button` there, without releasing it.
    fn press_at(&mut self, pos: egui::Pos2, button: egui::PointerButton) {
        self.run(vec![egui::Event::PointerMoved(pos)]);
        self.run(vec![Self::button(pos, button, true)]);
    }

    /// Releases `button` at `pos`.
    fn release_at(&mut self, pos: egui::Pos2, button: egui::PointerButton) {
        self.run(vec![Self::button(pos, button, false)]);
    }

    fn button(pos: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE }
    }

    /// Clicks `pos` with `button`: the pointer arrives, the button goes down and comes back up.
    ///
    /// The first frame lets egui lay the area or the widget out, so the press lands on the rectangle
    /// the user is looking at instead of on last frame's.
    fn click(&mut self, pos: egui::Pos2, button: egui::PointerButton) -> Chrome {
        self.run(vec![egui::Event::PointerMoved(pos)]);
        self.press_at(pos, button);
        self.release_at(pos, button);
        self.settle()
    }

    /// Clicks `pos` with the primary button while `modifiers` are held.
    ///
    /// The scene tree builds a multi-selection from a shifted click, so a test that needs two
    /// selected nodes presses the way a person does.
    fn click_with(&mut self, pos: egui::Pos2, modifiers: egui::Modifiers) -> Chrome {
        self.run_with(modifiers, vec![egui::Event::PointerMoved(pos)]);
        self.run_with(modifiers, vec![Self::button(pos, egui::PointerButton::Primary, true)]);
        self.run_with(modifiers, vec![Self::button(pos, egui::PointerButton::Primary, false)]);
        let chrome = self.settle();
        // The window reports the release of the modifier too, so the next press is a plain one.
        self.run_with(egui::Modifiers::NONE, Vec::new());
        chrome
    }

    /// Moves the pointer to `pos` and lets the frame settle, so the ghost is measured before a click.
    fn hover(&mut self, pos: egui::Pos2) {
        self.run(vec![egui::Event::PointerMoved(pos)]);
        self.settle();
    }

    /// Drags `button` from `from` by `delta`, one frame per step.
    fn drag(&mut self, from: egui::Pos2, delta: egui::Vec2, button: egui::PointerButton) -> Chrome {
        self.press_at(from, button);
        self.run(vec![egui::Event::PointerMoved(from + delta)]);
        self.release_at(from + delta, button);
        self.settle()
    }

    /// Takes the piece under `at` with a click, carries it by `travel` and puts it down.
    ///
    /// The object move holds nothing (ADR 0151), so its gesture is two clicks with the pointer
    /// travelling in between: the first takes the piece by its body, the second drops it.
    fn carry(&mut self, at: egui::Pos2, travel: egui::Vec2) -> Chrome {
        self.click(at, egui::PointerButton::Primary);
        self.hover(at + travel);
        self.click(at + travel, egui::PointerButton::Primary)
    }

    /// Presses and releases `key`, the way a window reports one shortcut.
    fn press(&mut self, key: egui::Key, modifiers: egui::Modifiers) -> Chrome {
        let event = |pressed: bool| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.run(vec![event(true)]);
        self.run(vec![event(false)]);
        self.settle()
    }

    /// The `egui` context the harness drives, for a test that hands a surface one frame of it.
    fn context(&self) -> egui::Context {
        self.ctx.clone()
    }

    /// The scene rectangle the last frame gave the split views.
    fn scene(&self) -> egui::Rect {
        self.app.tabs.active().scene_rect().expect("a drawn frame gives the scene a rectangle")
    }

    /// The camera the last frame looked through.
    fn camera(&self) -> Camera {
        self.app.tabs.active().camera()
    }

    /// The document revision the active scene is at.
    fn revision(&self) -> model::Revision {
        self.app.tabs.active().session.project().revision()
    }

    /// The nodes the viewport selection holds.
    fn selected(&self) -> Vec<Id> {
        self.app.tabs.active().editor.selected_nodes().to_vec()
    }

    /// The nodes the frame last uploaded draws as selected.
    fn highlighted(&self) -> Vec<Id> {
        self.app.tabs.active().highlighted_nodes().to_vec()
    }

    /// Whether the last frame drew `text`.
    fn drew(&self, text: &str) -> bool {
        self.drawn.iter().any(|line| line.contains(text))
    }

    /// The rectangle the last frame drew exactly `text` in, wherever it landed.
    ///
    /// A row the list has scrolled is still a shape with a position even where the panel clips it,
    /// so a test reads the row's place by the name on it rather than by what lies inside the panel.
    fn text_rect(&self, text: &str) -> egui::Rect {
        self.drawn_rects
            .iter()
            .find(|(_, drawn)| drawn == text)
            .map(|(rect, _)| *rect)
            .unwrap_or_else(|| panic!("the last frame drew no {text}"))
    }

    /// The screen point at the middle of `node`'s own frame, so a test right-clicks that node.
    ///
    /// A panel is measured from its base corner — its nominal size and thickness — and any other
    /// node from its origin, which is what the pick resolves on the model the test built.
    fn node_point(&self, node: Id) -> egui::Pos2 {
        let document = self.app.tabs.active();
        let project = document.session.project();
        let world = project.world_placement(node).expect("the node has a world frame");
        let local = project.panel(node).map_or(geom::DVec3::ZERO, |panel| {
            let size = panel.nominal_size();
            geom::DVec3::new(
                size.length().millimetres_f64() / 2.0,
                size.width().millimetres_f64() / 2.0,
                panel.last_known_thickness().millimetres_f64() / 2.0,
            )
        });
        let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
        gizmo_math::screen_point(document.camera(), rect, world.transform_point(local)).expect("the node is on screen")
    }

    /// The first text the last frame drew inside `rect`, read top to bottom.
    ///
    /// A menu is a list, so the first entry is the topmost label inside the surface it drew: the
    /// test reads the order the person sees instead of the order the list was built in.
    fn first_text_in(&self, rect: egui::Rect) -> Option<(egui::Pos2, String)> {
        self.drawn_rects
            .iter()
            .filter(|(at, _)| rect.contains_rect(*at))
            .min_by(|left, right| left.0.top().total_cmp(&right.0.top()))
            .map(|(at, text)| (at.center(), text.clone()))
    }

    /// The middle of the scene tree's row whose name the last frame drew.
    ///
    /// A tree row is not a button: it is an interact region with a painted name, so the press lands
    /// on the name the test read, inside the left panel and nowhere else.
    fn tree_row(&self, chrome: &Chrome, name: &str) -> egui::Pos2 {
        let tree = chrome.panels.left.expect("the scene tree is up");
        self.drawn_rects
            .iter()
            .find(|(rect, text)| tree.contains_rect(*rect) && text.contains(name))
            .map(|(rect, _)| rect.center())
            .unwrap_or_else(|| panic!("the tree drew no row named {name}"))
    }

    /// The middle of the bottom bar's cell for `mode`.
    ///
    /// The five gestures are one band in the viewport cluster (U153), and a cell's face is its key,
    /// which is short enough to read as more than itself — so a test presses the control the frame
    /// published by the name it gave it: the gesture's own sentence and its key.
    fn mode_cell(&self, mode: TransformMode) -> egui::Pos2 {
        self.face(&mode_hint(mode, Lang::En)).unwrap_or_else(|| panic!("the bottom bar draws no cell for {mode:?}"))
    }

    /// Runs frames until `done` holds, the way a window left open does while something outside it
    /// finishes.
    ///
    /// A hot reload is a worker thread's answer, so a test waits for the frame it lands in instead
    /// of assuming one. The wait is bounded and returns whether the condition holds, so a condition
    /// that never holds fails the assertion the test already wrote instead of hanging the suite.
    fn until(&mut self, mut done: impl FnMut(&App) -> bool) -> bool {
        for _ in 0..400 {
            if done(&self.app) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            self.frame();
        }
        done(&self.app)
    }

    /// The thickness the session resolves for `panel`: what the last rebuild cut the panel from.
    fn thickness(&self, panel: Id) -> Length {
        self.app.tabs.active().session.panel_geometry(panel).expect("a panel resolves").thickness()
    }

    /// Whether the last frame painted `value` as a whole number inside `panel`.
    ///
    /// An inspector field paints its number as text at the field's own decimals, so a test reads what
    /// the person sees instead of asking the card what it holds (U137).
    fn prints_whole(&self, panel: egui::Rect, value: f64) -> bool {
        let text = format!("{}", value.round() as i64);
        self.drawn_rects.iter().any(|(at, painted)| panel.contains_rect(*at) && *painted == text)
    }

    /// The number the last frame painted inside `panel` that falls in `range`, read back from its text.
    ///
    /// A field paints its number at its own decimals, so reading the text says what the person sees
    /// and not what the card holds (U137).
    fn shown_in(&self, panel: egui::Rect, range: std::ops::RangeInclusive<f64>) -> Option<f64> {
        self.drawn_rects.iter().filter(|(at, _)| panel.contains_rect(*at)).find_map(|(_, text)| {
            text.trim().replace(',', ".").parse::<f64>().ok().filter(|value| range.contains(value))
        })
    }

    /// The middle of the field inside `panel` that the last frame painted as `text`.
    ///
    /// A field is a box with its number painted right-aligned inside it, so the number's own
    /// rectangle is a place the press lands on the field (U137).
    fn field_at(&self, panel: egui::Rect, text: &str) -> Option<egui::Pos2> {
        self.drawn_rects
            .iter()
            .find(|(at, painted)| panel.contains_rect(*at) && painted == text)
            .map(|(at, _)| at.center())
    }

    /// The middle of the number a settings row drew beside the label `label`, inside `panel`.
    ///
    /// A numeric field publishes its number and not its name, so a test finds a row the way a person
    /// reads it: the label on the left and the box on the same line (U156).
    fn field_beside(&self, panel: egui::Rect, label: &str) -> egui::Pos2 {
        let line = self
            .drawn_rects
            .iter()
            .find(|(at, text)| panel.contains_rect(*at) && text == label)
            .map(|(at, _)| at.center().y)
            .unwrap_or_else(|| panic!("the surface draws no row named {label}"));
        self.drawn_rects
            .iter()
            .filter(|(at, text)| {
                panel.contains_rect(*at) && (at.center().y - line).abs() < 2.0 && text.trim().parse::<f64>().is_ok()
            })
            .map(|(at, _)| at.center())
            .next()
            .unwrap_or_else(|| panic!("the row named {label} drew no number beside it"))
    }

    /// The middle of the control the last frame published as `label`.
    ///
    /// A test presses the middle of a face, so the point is what it asks for and the rectangle stays
    /// the frame's own business.
    fn face(&self, label: &str) -> Option<egui::Pos2> {
        self.faces.iter().find_map(|(_, name, rect)| (name == label).then_some(rect.center()))
    }

    /// The rectangle the last frame published for the control with `role` and `label`.
    fn control_rect(&self, role: egui::accesskit::Role, label: &str) -> Option<egui::Rect> {
        self.faces.iter().find_map(|(drawn, name, rect)| (*drawn == role && name == label).then_some(*rect))
    }

    /// The middle of the control the last frame published with `role` and `label`.
    fn control(&self, role: egui::accesskit::Role, label: &str) -> Option<egui::Pos2> {
        self.control_rect(role, label).map(|rect| rect.center())
    }

    /// Presses Tab until the focus names `label`, bounded so a missing control fails cleanly (Y73).
    fn tab_to(&mut self, label: &str) {
        let role = egui::accesskit::Role::Button;
        for _ in 0..400 {
            if self.focus.as_ref().is_some_and(|(drawn, name)| *drawn == role && name == label) {
                return;
            }
            self.press(egui::Key::Tab, egui::Modifiers::NONE);
        }
        panic!("Tab never reached the `{label}` button; last focus was {:?}", self.focus);
    }

    /// The first quick-render camera badge rectangle the last frame drew, if any (Y73).
    fn quick_render_rect(&self) -> egui::Rect {
        *self
            .app
            .tabs
            .active()
            .quick_render_rects()
            .first()
            .expect("the authored camera view draws a quick-render badge")
    }
}

/// The named controls of one frame with the rectangle each one took.
///
/// A control's name is its accessible label, which is the hint a ribbon face is drawn with, so the
/// frame itself says where it put the control a test wants to press.
fn accessible_faces(output: &egui::FullOutput) -> Vec<(egui::accesskit::Role, String, egui::Rect)> {
    let Some(update) = output.platform_output.accesskit_update.as_ref() else { return Vec::new() };
    update
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            let label = node.label()?;
            let bounds = node.bounds()?;
            let rect = egui::Rect::from_min_max(
                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
            );
            Some((node.role(), label.to_owned(), rect))
        })
        .collect()
}

/// The role and label of the control the last frame gave keyboard focus, if any (Y73).
fn accessible_focus(output: &egui::FullOutput) -> Option<(egui::accesskit::Role, String)> {
    let update = output.platform_output.accesskit_update.as_ref()?;
    let node = update.nodes.iter().find_map(|(id, node)| (*id == update.focus).then_some(node))?;
    Some((node.role(), node.label()?.to_owned()))
}

/// The name a mode cell publishes: the gesture's sentence and the key that arms it (U153).
///
/// The face is the key alone, so the words a person needs to tell `Move` from `Object` are the
/// accessible name and the hover, and a test reads the same pair the frame handed to a screen reader.
fn mode_hint(mode: TransformMode, lang: Lang) -> String {
    ui::icons::tool_hint(mode.hint(lang), mode.key())
}

/// The aspect ratio the renderer derives from a rectangle: each view's own, not the target's.
fn aspect(rect: egui::Rect) -> f64 {
    f64::from(rect.width()) / f64::from(rect.height())
}

#[test]
fn the_whole_interface_frames_without_a_gpu_and_without_a_window() {
    let mut harness = Harness::new("frame-headless");
    let revision = harness.revision();
    let chrome = harness.frame();
    assert!(chrome.ribbon.height() > 0.0, "the frame gives the ribbon a band");
    assert!(chrome.panels.left.is_some() && chrome.panels.right.is_some(), "and both panels a rectangle");
    assert!(!harness.drawn.is_empty(), "the frame draws the header, the ribbon and the scene");
    harness.frame();
    assert!(!harness.drawn.is_empty(), "a second frame draws the same interface again");
    assert_eq!(harness.revision(), revision, "drawing a frame writes no document");
    assert_eq!(harness.app.tabs.len(), 1, "and opens no tab");
    assert!(harness.app.tabs.active().last_error.is_none(), "nothing failed");
}

#[test]
fn the_window_shows_the_build_marker_and_settings_about_shows_the_full_line() {
    // U234: the header beside the wordmark names the running build, and Settings -> About prints
    // the full build_info::line() in both languages without touching the document.
    let mut harness = Harness::new("frame-build-info");
    harness.settle();
    assert!(
        harness.drew(&crate::build_info::short()),
        "the header shows the running build marker: {:?}",
        harness.drawn
    );
    let revision = harness.revision();
    harness.app.settings_open = true;
    harness.app.settings_section = SettingsSection::About;
    for (language, lang) in [(ui::settings::Language::English, Lang::En), (ui::settings::Language::Russian, Lang::Ru)] {
        harness.app.settings.appearance.language = language;
        harness.settle();
        assert!(harness.drew(Message::SectionAbout.text(lang)), "{lang:?}: the page is named: {:?}", harness.drawn);
        assert!(harness.drew(Message::AboutBuild.text(lang)), "{lang:?}: the build row is named: {:?}", harness.drawn);
        assert!(
            harness.drew(&crate::build_info::line()),
            "{lang:?}: the full build line is drawn: {:?}",
            harness.drawn
        );
    }
    assert_eq!(harness.revision(), revision, "showing the build writes no document revision");
}

#[test]
fn a_headless_run_leaves_the_workspace_file_alone() {
    // The store the headless application is built with points at a scratch file, never at the
    // workspace in the OS config directory, and a frame that changes no setting writes nothing.
    let mut harness = Harness::new("frame-settings");
    let before = b"{\"version\": 1}\n";
    std::fs::write(&harness.path, before).expect("the test writes the workspace file");
    harness.frame();
    harness.frame();
    let after = std::fs::read(&harness.path).expect("the file is still there");
    assert_eq!(after, before, "a headless run leaves the workspace file byte-identical");
    assert!(!harness.path.with_extension("json.tmp").exists(), "and leaves no temporary sibling behind");
}

#[test]
fn the_floor_switch_is_the_workspace_and_costs_no_undo_entry() {
    // The floor sits with the snapping boxes because it answers the same question — where a dragged
    // body may come to rest — but it is a workspace value and not document data: turning it off
    // applies to the next drag, writes no placement and leaves no undo entry (ADR 0146, ADR 0177).
    let mut harness = Harness::new("frame-floor");
    harness.frame();
    let revision = harness.revision();
    let can_undo = harness.app.tabs.active().session.can_undo();
    harness.app.settings.snaps.floor = false;
    harness.frame();
    assert_eq!(harness.revision(), revision, "a workspace switch writes no document");
    assert_eq!(harness.app.tabs.active().session.can_undo(), can_undo, "and pushes no undo entry");
}

#[test]
fn the_scene_rectangle_and_its_camera_hold_in_every_panel_and_ribbon_state() {
    // The regression U72 fixed: a fold, a hide or a restore moved the scene rectangle and therefore
    // the camera aspect, so the model panned when a panel was folded. Only the frame can prove it:
    // the rectangle the viewport really used, and the camera it really drew with.
    let mut harness = Harness::new("frame-scene-rect");
    harness.frame();
    let mut scenes = Vec::new();
    for ribbon_open in [true, false] {
        if !ribbon_open {
            harness.app.handle_header_action(HeaderAction::ToggleRibbon, &harness.ctx.clone());
            harness.settle();
        }
        let chrome = harness.settle();
        let reference = harness.scene();
        let camera = harness.camera();
        assert!((reference.top() - chrome.ribbon.bottom()).abs() < f32::EPSILON, "the band sets the scene's top");
        assert!(chrome.panels.left.is_some() && chrome.panels.right.is_some(), "both panels are up");
        // The panels float over the scene, so it runs under them: their rectangles sit inside its
        // horizontal span. That is what makes a fold unable to widen or narrow it.
        let left = chrome.panels.left.expect("the scene tree is up");
        let right = chrome.panels.right.expect("the inspector is up");
        assert!(
            reference.left() <= left.left() && reference.right() >= right.right(),
            "the scene runs under both panels"
        );
        scenes.push(reference);

        // Both panels folded, then both hidden, then back: the cycle the header buttons and the
        // shortcuts run. Every state keeps the rectangle and the camera the ribbon fold fixes.
        for (state, keys) in [
            ("folded", (egui::Key::Num0, ctrl_shift())),
            ("hidden", (egui::Key::Num0, egui::Modifiers::CTRL)),
            ("restored", (egui::Key::Num0, egui::Modifiers::CTRL)),
            ("unfolded", (egui::Key::Num0, ctrl_shift())),
        ] {
            let geometry = harness.press(keys.0, keys.1);
            let scene = harness.scene();
            let context = format!("{state}, ribbon open = {ribbon_open}");
            assert_eq!(geometry.ribbon, chrome.ribbon, "{context}: the band does not move");
            assert_eq!(scene, reference, "{context}: no edge of the scene moves");
            assert!((aspect(scene) - aspect(reference)).abs() < f64::EPSILON, "{context}: the aspect is the same");
            assert_eq!(harness.camera(), camera, "{context}: and the camera is the same");
            let panels = harness.app.shell.panels;
            let (hidden, collapsed) = (!panels.any_visible(), panels.all_collapsed());
            match state {
                "folded" => assert!(collapsed && !hidden, "{context}: the fold shortcut folds both panels"),
                "hidden" => assert!(hidden, "{context}: the hide shortcut hides both panels"),
                "restored" => assert!(!hidden && collapsed, "{context}: a second press brings the folded pair back"),
                _ => assert!(!hidden && !collapsed, "{context}: the fold shortcut unfolds them again"),
            }
        }
    }
    // The ribbon's own fold is the one thing that may move the scene: it gives the band back.
    let (open, folded) = (scenes[0], scenes[1]);
    assert!(folded.height() > open.height(), "a folded ribbon gives the scene its band");
    assert!((folded.width() - open.width()).abs() < f32::EPSILON, "and never a column of it");
}

#[test]
fn the_two_panels_draw_one_width_and_the_tree_reads_a_long_name_by_scrolling() {
    // U157: the owner found the scene tree's panel a different width from the inspector's and a long
    // name still cut. The pair draws at the workspace's one width, and a name wider than the panel
    // is read by dragging the list sideways — never by growing the panel, which would repaint the
    // scene the chrome told picking is free.
    const LONG: &str = "Back panel, cut to the wall's slope and scribed to the skirting board";
    let mut session = crate::scene_build::demo_session().expect("the sample session builds");
    let back = {
        let project = session.project();
        let mut panels = Vec::new();
        collect_panels(project.root().children(), &mut panels);
        panels
            .iter()
            .find(|panel| panel.name() == "Back panel")
            .map(|panel| panel.id())
            .expect("the sample draws a back panel")
    };
    let params = serde_json::json!({ "panel": back.get(), "name": LONG });
    session.dispatch("panel.rename", &params).expect("the maker's own name");
    let mut harness = Harness::with_session("frame-tree-scroll", session);

    let chrome = harness.settle();
    let left = chrome.panels.left.expect("the scene tree is up");
    let right = chrome.panels.right.expect("the inspector is up");
    assert!(
        (left.width() - right.width()).abs() < f32::EPSILON,
        "the two panels draw at one width: {left:?}, {right:?}"
    );
    assert!(
        (left.width() - harness.app.settings.panels.width as f32).abs() < f32::EPSILON,
        "and the width is the workspace's one value: {left:?}"
    );

    // The workspace names the width for both, so neither follows a value of its own. A panel's width
    // is animated, and the scene rectangle does not move with it, so the test waits the animation out
    // rather than reading the middle of it: [`settle`] watches the scene, not the chrome.
    harness.app.settings.panels.width = 240;
    let mut narrowed = harness.frame();
    for _ in 0..20 {
        narrowed = harness.frame();
    }
    let left = narrowed.panels.left.expect("the scene tree is up");
    let right = narrowed.panels.right.expect("the inspector is up");
    assert!((left.width() - 240.0).abs() < f32::EPSILON, "the tree takes the width the workspace names: {left:?}");
    assert!((right.width() - left.width()).abs() < f32::EPSILON, "and so does the inspector: {right:?}");

    // The row is wider than the panel, so the list is what moves: a drag takes it sideways and no
    // edge of the panel moves with it.
    let before = harness.text_rect(LONG);
    let dragged = harness.drag(before.center(), egui::vec2(-80.0, 0.0), egui::PointerButton::Primary);
    let after = harness
        .drawn_rects
        .iter()
        .find(|(rect, drawn)| drawn == LONG && (rect.center().y - before.center().y).abs() < 1.0)
        .map(|(rect, _)| *rect)
        .expect("the tree still draws the row it scrolled");
    assert!(after.left() < before.left() - 40.0, "the drag scrolled the list: {} → {}", before.left(), after.left());
    let tree = dragged.panels.left.expect("the scene tree is up");
    assert!(tree.width() <= left.width(), "no row grew the panel: {tree:?} against {left:?}");
    assert!(tree.left() >= left.left(), "and the panel kept its edge, so the scene beside it is chrome-free: {tree:?}");

    // A tree that comes back opens at its leftmost level, not where it was left: the list is named by
    // the tab, the root and the unfolding, so the next unfolding is another offset (U157).
    harness.press(egui::Key::Num0, ctrl_shift());
    harness.press(egui::Key::Num0, ctrl_shift());
    for _ in 0..20 {
        harness.frame();
    }
    let reopened = harness
        .drawn_rects
        .iter()
        .find(|(rect, drawn)| drawn == LONG && (rect.center().y - before.center().y).abs() < 1.0)
        .map(|(rect, _)| *rect)
        .expect("the tree draws the row again once its panel is back");
    assert!(
        (reopened.left() - before.left()).abs() < 1.0,
        "a reopened tree starts at its left again: {} against {}",
        reopened.left(),
        before.left()
    );
}

#[test]
fn a_press_on_a_panel_is_chrome_and_a_press_beside_it_reaches_the_scene() {
    // U66 and U72 were accepted with "a click on a panel selects nothing"; this is that sentence as
    // an assertion on the real frame, with a navigation mode armed so a camera gesture would show.
    let mut harness = Harness::new("frame-chrome-press");
    let chrome = harness.settle();
    let tree = chrome.panels.left.expect("the scene tree is up");
    // A point in the empty body below the tree's rows: the panel's chrome, not a row and not the
    // header's fold button.
    let on_panel = egui::pos2(tree.center().x, tree.bottom() - 12.0);
    assert!(chrome.covers(on_panel), "the whole panel is chrome");

    let selected = harness.selected();
    let camera = harness.camera();
    harness.click(on_panel, egui::PointerButton::Primary);
    assert_eq!(harness.selected(), selected, "a click on a panel is chrome and starts no pick");
    assert!(!harness.app.shell.divider_dragging, "and grabs no border");
    assert_eq!(harness.camera(), camera, "and starts no camera gesture");

    // A drag across the same panel is chrome too, and being chrome is what stops the orbit.
    harness.app.shell.cluster.navigation = Some(crate::view_cluster::NavigationMode::Orbit);
    harness.drag(on_panel, egui::vec2(60.0, 40.0), egui::PointerButton::Primary);
    assert_eq!(harness.camera(), camera, "a drag on a panel orbits nothing");

    // The scene keeps the presses the panels do not cover: one point past the panel's inner edge.
    let beside = egui::pos2(tree.right() + 2.0, tree.center().y);
    assert!(!chrome.covers(beside), "one point past the panel is the scene");
    assert!(harness.scene().contains(beside), "and inside the scene rectangle");
    harness.drag(beside, egui::vec2(60.0, 40.0), egui::PointerButton::Primary);
    assert_ne!(harness.camera(), camera, "the same drag there orbits the view");

    // And a press there selects whatever is under it, so the guard above cannot pass by refusing
    // every pick in the workspace.
    harness.app.shell.cluster.navigation = None;
    let selected = harness.selected();
    harness.click(harness.scene().center(), egui::PointerButton::Primary);
    let after = harness.selected();
    assert!(!after.is_empty() && after != selected, "a click in the middle of the scene selects the model there");
}

#[test]
fn an_open_method_list_owns_the_cursor_across_its_whole_rectangle() {
    // The list hangs under the ribbon band and over the scene, so an armed tool used to take the
    // pointer back across the key label and the reserved pin column — the parts of a row no control
    // of its own was drawn over — while the name kept the list's cursor (X37).
    let mut harness = Harness::new("frame-list-cursor");
    harness.settle();
    // The circle is armed by its key, so the viewport has a pointer to lose to the list.
    harness.press(egui::Key::C, egui::Modifiers::NONE);
    harness.hover(harness.scene().center());
    assert_eq!(harness.cursor, egui::CursorIcon::None, "the armed tool keeps the shell's square");

    // The caret face publishes its name, so the frame says where it put the control to press.
    let caret = harness.face(Message::ToolMethods.text(Lang::En)).expect("the split cell publishes its caret face");
    harness.click(caret, egui::PointerButton::Primary);
    let chrome = harness.settle();
    let list = chrome.list.expect("an open list is chrome over the scene");
    assert!(list.width() >= ui::toolbars::list::WIDTH, "the popup is drawn at the approved width");

    // Four points across the open list: the header, a row's name, its key and its pin. Every one of
    // them is the list, so every one of them shows the list's cursor.
    let row = list.top() + ui::toolbars::list::HEADER_HEIGHT + ui::toolbars::list::ROW_HEIGHT / 2.0;
    let probes = [
        ("the header", egui::pos2(list.center().x, list.top() + 8.0)),
        ("the name", egui::pos2(list.left() + list.width() * 0.35, row)),
        ("the key", egui::pos2(list.left() + list.width() * 0.80, row)),
        ("the pin", egui::pos2(list.left() + list.width() * 0.93, row)),
    ];
    for (column, point) in probes {
        harness.hover(point);
        assert_eq!(harness.cursor, egui::CursorIcon::Default, "the list owns the pointer over {column}");
        assert!(harness.app.shell.work_cursor.is_none(), "the list is a menu: no square covers {column}");
        assert!(chrome.covers(point), "{column} is inside the list's rectangle");
    }

    // The caret closes the list again, and the frame after it gives the pointer back to the tool.
    harness.click(caret, egui::PointerButton::Primary);
    let chrome = harness.settle();
    assert!(chrome.list.is_none(), "the question the caret asked is answered and the list is gone");
    assert!(harness.face(Message::ToolMethods.text(Lang::En)).is_some(), "the caret is still there");
    harness.hover(harness.scene().center());
    assert_eq!(harness.cursor, egui::CursorIcon::None, "the armed tool gets the shell's square back");
}

#[test]
fn two_columns_and_quad_tile_the_scene_rect_and_their_borders_stay_grabbable() {
    use crate::view_layout::LayoutKind;

    let mut harness = Harness::new("frame-layout");
    harness.settle();
    for kind in [LayoutKind::TwoColumns, LayoutKind::TwoRows, LayoutKind::Quad] {
        harness.app.tabs.active_mut().set_layout(kind);
        let chrome = harness.settle();
        let scene = harness.scene();
        let layout = harness.app.tabs.active().layout();
        let regions = layout.regions(scene);
        assert_eq!(regions.len(), kind.leaves(), "{kind:?} draws one view per leaf");
        let mut tiled = 0.0;
        for (_, view) in &regions {
            assert!(scene.contains_rect(*view), "{kind:?}: every view stays inside the scene: {view:?}");
            assert!(view.width() > 0.0 && view.height() > 0.0, "{kind:?}: a view has an area");
            tiled += view.width() * view.height();
        }
        assert!(
            (tiled - scene.width() * scene.height()).abs() < 1.0,
            "{kind:?} tiles the scene rect exactly: {tiled} against {}",
            scene.width() * scene.height()
        );

        // A border is inside the scene, outside the chrome, and a press there grabs it.
        let divider = harness.app.tabs.active().layout().dividers(scene).into_iter().next().expect("a border");
        let handle = divider.hit_rect().center();
        assert!(scene.contains(handle), "{kind:?}: the border band is inside the scene");
        assert!(!chrome.covers(handle), "{kind:?}: and not under a panel");
        // A border is not the work area: it keeps the system resize arrow and the square is not
        // painted over it (X41).
        harness.hover(handle);
        assert!(
            matches!(harness.cursor, egui::CursorIcon::ResizeHorizontal | egui::CursorIcon::ResizeVertical),
            "{kind:?}: the border keeps the system resize cursor, not {:?}",
            harness.cursor
        );
        assert!(harness.app.shell.work_cursor.is_none(), "{kind:?}: and draws no square over the border");
        let selected = harness.selected();
        harness.press_at(handle, egui::PointerButton::Primary);
        assert!(harness.app.shell.divider_dragging, "{kind:?}: a press there grabs the border");
        assert_eq!(harness.selected(), selected, "{kind:?}: and selects nothing");
        harness.release_at(handle, egui::PointerButton::Primary);
        harness.settle();
        assert!(!harness.app.shell.divider_dragging, "{kind:?}: and the release ends the drag");
    }
}

#[test]
fn a_modal_owns_the_keys() {
    // The sentence ADR 0076 makes: a modal keeps the keys for the frame it is up. Before U78 this was
    // re-verified by hand, and the drawing-tool table was not gated at all.
    let mut harness = Harness::new("frame-modal");
    harness.settle();
    let revision = harness.revision();

    // One real edit, through the keyboard and the pointer, so undo and redo have something to do:
    // the rectangle tool and two corners of the work plane.
    harness.press(egui::Key::R, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.drawing().is_some(), "R starts the rectangle tool");
    let scene = harness.scene();
    harness.click(scene.center() - egui::vec2(120.0, 90.0), egui::PointerButton::Primary);
    harness.click(scene.center() + egui::vec2(120.0, 90.0), egui::PointerButton::Primary);
    let edited = harness.revision();
    assert_ne!(edited, revision, "the two clicks commit one path");
    assert!(harness.app.tabs.active().editor.drawing().is_none(), "and the tool ends with the figure");
    assert!(harness.app.tabs.active().can_undo(), "the edit is undoable");
    // A committed drawing hands over to the corner grips; leave them, so a tool key has room to run.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.contour_edit().is_none(), "Escape leaves the contour edit");

    // A camera the fit would change, so a reframe under the modal would show.
    let resting = harness.camera();
    harness.drag(harness.scene().center(), egui::vec2(50.0, 0.0), egui::PointerButton::Middle);
    let orbited = harness.camera();
    assert_ne!(orbited, resting, "a middle drag orbits the view");

    harness.app.handle_header_action(HeaderAction::Settings, &harness.ctx.clone());
    harness.settle();
    assert!(harness.drew(Message::SettingsTitle.text(Lang::En)), "the Settings window is up: {:?}", harness.drawn);

    harness.press(egui::Key::Z, egui::Modifiers::CTRL);
    assert_eq!(harness.revision(), edited, "Ctrl+Z under a modal undoes nothing");
    assert!(harness.app.tabs.active().can_undo(), "the edit is still there to undo");
    harness.press(egui::Key::F, egui::Modifiers::NONE);
    assert_eq!(harness.camera(), orbited, "F under a modal does not reframe");
    harness.press(egui::Key::R, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.drawing().is_none(), "and no tool starts under it");
    // The save is a pick now, so the assertion is the pick and not a drawn title: no dialog is
    // asked for while a modal owns the keys (X91).
    let picks = harness.app.picker.produced();
    harness.press(egui::Key::S, egui::Modifiers::CTRL);
    assert_eq!(harness.app.picker.produced(), picks, "Ctrl+S under a modal starts no pick");

    // The gate is the modal and not a dead key: with it closed, the same press undoes the edit.
    harness.app.settings_open = false;
    harness.settle();
    harness.press(egui::Key::Z, egui::Modifiers::CTRL);
    assert!(!harness.app.tabs.active().can_undo(), "the undo ran once the modal was gone");
    assert!(harness.app.tabs.active().can_redo(), "and one edit was one undo entry");
}

#[test]
fn a_cancelled_pick_opens_and_writes_nothing() {
    // X91: the file manager is another process, so its answer lands at the frame boundary. A cancel
    // is an answer — the person closed the dialog — and it must leave every tab exactly as it was.
    let mut harness = Harness::new("frame-pick-cancel");
    harness.settle();
    let tabs = harness.app.tabs.iter().count();
    let revision = harness.revision();
    let path = harness.app.tabs.active().path().map(|path| path.to_owned());

    let ctx = harness.ctx.clone();
    let order = Order { mode: PickMode::Open, folder: None, name: None, lang: Lang::En };
    harness.app.handle_file_action(FileAction::Pick(order), &ctx);
    assert_eq!(harness.app.picker.produced(), 1, "the frame asked the file manager");
    assert!(harness.app.picker.answer(None), "and the person closed the dialog");
    harness.settle();

    assert_eq!(harness.app.tabs.iter().count(), tabs, "a cancelled pick opens no tab");
    assert_eq!(harness.revision(), revision, "and writes no document");
    assert_eq!(harness.app.tabs.active().path().map(|path| path.to_owned()), path, "the open file is unchanged");
    assert!(harness.app.tabs.active().last_error.is_none(), "a cancel is not a failure to report");
}

#[test]
fn a_picked_name_saves_a_scene_the_next_open_can_see() {
    // The dialog filters by the scene extension but does not append it, so `cabinet` typed into the
    // field is written as `cabinet.z3l`: a file the next Open lists (X91).
    let mut harness = Harness::new("frame-pick-save");
    harness.settle();
    let directory = testkit::scratch_dir("frame-pick-save-scene");
    let typed = directory.join("cabinet");
    let ctx = harness.ctx.clone();
    let order = Order {
        mode: PickMode::Save,
        folder: Some(directory.clone()),
        name: Some("cabinet".to_owned()),
        lang: Lang::En,
    };
    harness.app.handle_file_action(FileAction::Pick(order), &ctx);
    assert!(harness.app.picker.answer(Some(typed.clone())), "the person confirmed the name");
    harness.settle();

    let written = directory.join("cabinet.z3l");
    assert_eq!(harness.app.tabs.active().path().map(|path| path.to_owned()), Some(written.clone()));
    assert!(written.is_file(), "the scene is on disk under the name the next Open filters for");
    assert!(!harness.app.tabs.active().is_dirty(), "a save leaves the scene saved");
}

#[test]
fn a_pick_belongs_to_the_tab_that_asked_for_it() {
    // ADR 0081: the pick is the tab's, not the window's. The file manager draws its own window, so a
    // person can activate another tab behind it; the picked path must still land in the tab whose
    // gesture asked for it.
    let mut harness = Harness::new("frame-pick-tab");
    harness.settle();
    let asking = harness.app.tabs.active_id();
    let directory = testkit::scratch_dir("frame-pick-tab-scene");
    let ctx = harness.ctx.clone();
    let order = Order { mode: PickMode::Save, folder: Some(directory.clone()), name: None, lang: Lang::En };
    harness.app.handle_file_action(FileAction::Pick(order), &ctx);
    harness.app.handle_file_action(FileAction::New, &ctx);
    let elsewhere = harness.app.tabs.active_id();
    assert_ne!(elsewhere, asking, "the new scene took the front while the pick was up");

    let path = directory.join("cabinet.z3l");
    assert!(harness.app.picker.answer(Some(path.clone())));
    harness.settle();

    assert_eq!(harness.app.tabs.active_id(), asking, "the tab that asked is in front again");
    let saved = harness.app.tabs.active();
    assert_eq!(saved.path(), Some(path.as_path()), "and it is the tab that took the picked path");
    assert!(path.is_file(), "the scene was written");
    let other = harness.app.tabs.document(elsewhere).expect("the new tab is still open");
    assert_eq!(other.path(), None, "the scene that was in front took nothing");
}

#[test]
fn the_render_button_turns_the_workspace_into_this_scene_s_render_place_and_back() {
    // The render place is a mode of the scene in front, not a replacement for it (ADR 0211): the
    // header's button opens it, the page draws instead of the viewport and the ribbon, nothing floats
    // over it, Escape and the document tab both go back, and no document revision moves either way.
    let mut harness = Harness::new("frame-render-place");
    let chrome = harness.settle();
    let revision = harness.revision();
    assert!(chrome.ribbon.is_positive(), "the document draws its ribbon band");
    assert!(chrome.panels.left.is_some(), "and its panels");
    assert!(!chrome.covers(harness.last_scene.expect("the viewport").center()), "the scene is drawn");

    harness.app.handle_header_action(crate::header::HeaderAction::Render, &harness.ctx);
    assert!(harness.app.tabs.active().render_open, "the button opens the place");
    let chrome = harness.frame();
    let words = harness.drawn.clone();
    let title = Message::RenderTitle.text(text::Lang::En);
    assert!(words.iter().any(|word| word == title), "the page names itself: {words:?}");
    assert!(words.iter().any(|word| word == Message::RenderCardShot.text(text::Lang::En)), "{words:?}");
    assert_eq!(chrome.ribbon, egui::Rect::NOTHING, "no ribbon band is drawn behind the place");
    assert!(chrome.panels.left.is_none() && chrome.panels.right.is_none(), "and no panel floats over it");
    assert_eq!(harness.revision(), revision, "opening the place writes no document");

    // The same tab again goes back to the document, which is what a pressed tab does.
    harness.app.handle_header_action(crate::header::HeaderAction::Render, &harness.ctx);
    assert!(!harness.app.tabs.active().render_open);
    let chrome = harness.settle();
    assert!(chrome.ribbon.is_positive() && chrome.panels.left.is_some(), "the viewport and its chrome are back");
    assert_eq!(harness.revision(), revision, "and still no document was written");
}

#[test]
fn the_render_place_opens_on_setup_and_adjust_waits_for_a_picture() {
    // Y60: the Render place opens on the Setup tab, Adjust stays visible with the localized
    // Render first reason, the fixed Save/Render row is on it, and none of this edits the document.
    let mut harness = Harness::new("frame-render-tabs");
    harness.screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 1800.0));
    harness.settle();
    let revision = harness.revision();
    harness.app.handle_header_action(crate::header::HeaderAction::Render, &harness.ctx);
    harness.settle();
    for label in [
        Message::RenderTabSetup.text(Lang::En),
        Message::RenderTabAdjust.text(Lang::En),
        Message::RenderAdjustDisabled.text(Lang::En),
        Message::RenderCardShot.text(Lang::En),
        Message::RenderSaveButton.text(Lang::En),
        Message::RenderStart.text(Lang::En),
    ] {
        assert!(
            harness.drawn.iter().any(|word| word == label),
            "the Render place draws `{label}`: {:?}",
            harness.drawn
        );
    }
    assert!(!harness.drawn.iter().any(|word| word == Message::RenderExposure.text(Lang::En)));
    assert_eq!(harness.revision(), revision, "opening the tabs writes no document");
}

#[test]
fn a_running_background_render_asks_for_a_timer_not_a_full_rate_repaint() {
    // Y64: with a render run in flight, the shell's poll must not ask for an immediate frame every
    // frame. The poll timer (~30 ms) is the only wake-up until a snapshot or a finished answer
    // arrives; the old `is_running` OR into `animating` requested a repaint at ~0 ms every frame.
    let mut harness = Harness::new("frame-render-idle-repaint");
    harness.settle();
    harness.app.handle_header_action(crate::header::HeaderAction::Render, &harness.ctx);
    harness.settle();
    // Let any workspace animation settle before the measured frames, so only the render's own
    // poll can ask for a repaint.
    for _ in 0..12 {
        harness.frame();
    }
    harness.app.tabs.active_mut().render_place.hold_test_job();
    assert!(harness.app.tabs.active().render_place.is_running());
    // Causes lag one frame in egui: run one job frame, then one more, and read the job frame's causes.
    harness.frame();
    harness.frame();
    let causes = harness.ctx.repaint_causes();
    assert!(
        !causes.iter().any(|cause| cause.file.ends_with("app/src/main.rs")),
        "the shell must not request an immediate repaint for a running render: {causes:?}"
    );
    assert!(
        causes.iter().any(|cause| cause.file.ends_with("app/src/render_place.rs")),
        "the running render asks for its own poll timer: {causes:?}"
    );
    let ctx = harness.ctx.clone();
    let document = harness.app.tabs.active_mut();
    document.render_place.cancel();
    document.render_place.wait(&ctx, None);
    assert!(!document.render_place.is_running());
}

#[test]
fn the_performance_mode_row_lives_in_the_workspace_and_never_moves_the_document() {
    // Y68: the Advanced GPU load row is replaced by the preview Performance selector; the
    // workspace remembers Balanced by default and a chosen mode, every live place follows it,
    // and neither the frame nor saving the workspace touches the document revision or undo.
    let mut harness = Harness::new("frame-render-performance");
    harness.screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 3600.0));
    harness.settle();
    let revision = harness.revision();
    harness.app.handle_header_action(crate::header::HeaderAction::Render, &harness.ctx);
    harness.settle();
    let advanced = drawn_point(&harness, Message::RenderCardAdvanced.text(Lang::En));
    harness.click(advanced, egui::PointerButton::Primary);
    harness.settle();
    for removed in ["GPU load", "Нагрузка GPU"] {
        assert!(
            !harness.drawn.iter().any(|text| text == removed),
            "the removed GPU load row is not drawn: {:?}",
            harness.drawn
        );
    }
    for label in [Message::RenderPerformanceMode.text(Lang::En), Message::RenderPerformanceBalanced.text(Lang::En)] {
        assert!(
            harness.drawn.iter().any(|text| text == label),
            "the Performance row draws `{label}`: {:?}",
            harness.drawn
        );
    }
    assert_eq!(harness.app.settings.render_performance, ui::render_page::PerformanceMode::Balanced);
    assert_eq!(harness.app.tabs.active().render_place.performance(), ui::render_page::PerformanceMode::Balanced);

    // The page's selector edits the active place; the shell carries it into the workspace file
    // and every other render place/pane on the next frame without writing the document.
    harness.app.tabs.active_mut().render_place.set_performance(ui::render_page::PerformanceMode::Maximum);
    harness.frame();
    assert_eq!(harness.app.settings.render_performance, ui::render_page::PerformanceMode::Maximum);
    let written = std::fs::read_to_string(&harness.path).unwrap_or_default();
    assert!(
        written.contains("\"render_performance\": \"maximum\""),
        "the workspace file carries the chosen performance mode: {written}"
    );
    assert_eq!(harness.revision(), revision, "the performance mode writes no document");
}

#[test]
fn the_render_place_status_strip_ends_above_the_window_status_bar_at_both_sizes() {
    // Y59: the window status bar is reserved before the render page, so the page's own bottom strip
    // (progress, readings, Cancel/stale note) stays inside the area above it at 1280 x 840 and 640 x 480.
    for size in [egui::vec2(1280.0, 840.0), egui::vec2(640.0, 480.0)] {
        let mut harness = Harness::new("frame-render-strip");
        harness.screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        harness.settle();
        harness.app.handle_header_action(crate::header::HeaderAction::Render, &harness.ctx);
        harness.settle();
        let hint = Message::RenderViewHint.text(Lang::En);
        let ready = Message::StatusReady.text(Lang::En);
        let render = Message::RenderStart.text(Lang::En);
        let rect_of = |words: &str| {
            harness
                .drawn_rects
                .iter()
                .find(|(_, text)| text == words)
                .map(|(rect, _)| *rect)
                .unwrap_or_else(|| panic!("`{words}` is not drawn at {size:?}: {:?}", harness.drawn))
        };
        let hint_rect = rect_of(hint);
        let ready_rect = rect_of(ready);
        let render_rect = rect_of(render);
        assert!(harness.screen.contains_rect(hint_rect), "the render status hint is on screen: {hint_rect:?}");
        assert!(harness.screen.contains_rect(ready_rect), "the window status bar is on screen: {ready_rect:?}");
        assert!(
            hint_rect.bottom() < ready_rect.top(),
            "the render status strip at {hint_rect:?} stays above the window status bar at {ready_rect:?} for {size:?}"
        );
        assert!(
            render_rect.bottom() < ready_rect.top(),
            "the fixed Render row at {render_rect:?} stays above the status bar at {ready_rect:?} for {size:?}"
        );
    }
}

#[test]
fn a_render_pane_switcher_returns_to_scene_and_changes_layout_without_a_document_edit() {
    // U233: a leaf showing a live render keeps its view-content switch and layout menu, and both
    // are view state only — no document revision and no undo entry.
    let mut harness = Harness::new("frame-render-switcher");
    harness.settle();
    let revision = harness.revision();
    let undo_before = harness.app.tabs.active().session.can_undo();
    harness.app.tabs.active_mut().set_active_content(crate::view_layout::LeafContent::Render);
    harness.settle();
    assert_eq!(
        harness.app.tabs.active().layout.active_content(),
        crate::view_layout::LeafContent::Render,
        "the leaf is a live render pane"
    );
    // Several surfaces name Scene; the switcher's own button is the bottom one over the render
    // pane, not the header's tab.
    let scene = harness
        .faces
        .iter()
        .rfind(|(role, name, _)| {
            *role == egui::accesskit::Role::Button && name == Message::ViewContentScene.text(Lang::En)
        })
        .map(|(_, _, rect)| rect.center())
        .expect("the render switcher draws its Scene choice");
    harness.click(scene, egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(
        harness.app.tabs.active().layout.active_content(),
        crate::view_layout::LeafContent::Scene,
        "the switcher returns the render pane to the scene view"
    );
    assert_eq!(harness.revision(), revision, "switching content is view state");
    assert_eq!(harness.app.tabs.active().session.can_undo(), undo_before, "and leaves no undo entry");

    harness.app.tabs.active_mut().set_active_content(crate::view_layout::LeafContent::Render);
    harness.settle();
    let layout = harness
        .faces
        .iter()
        .rfind(|(role, name, _)| *role == egui::accesskit::Role::Button && name == Message::Layout.text(Lang::En))
        .map(|(_, _, rect)| rect.center())
        .expect("the render switcher draws its Layout cell");
    harness.click(layout, egui::PointerButton::Primary);
    harness.settle();
    harness.click(drawn_point(&harness, Message::LayoutTwoVertical.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(
        harness.app.tabs.active().layout.kind(),
        crate::view_layout::LayoutKind::TwoColumns,
        "the layout menu changes the layout from a render pane"
    );
    assert_eq!(harness.revision(), revision, "changing layout is view state too");
    assert_eq!(harness.app.tabs.active().session.can_undo(), undo_before, "and still no undo entry");

    // A render pane also keeps its switcher in a split, and it works while the pane is not the
    // active leaf: pressing Scene returns that leaf to the scene without changing the split.
    let (first, second) = {
        let document = harness.app.tabs.active();
        let area = document.scene_rect().expect("the workspace laid out the views");
        let mut ids = document.layout.regions(area).into_iter().map(|(leaf, _)| leaf);
        (ids.next().expect("first view"), ids.next().expect("second view"))
    };
    let key = crate::view_layout::PaneKey { layout: crate::view_layout::LayoutKind::TwoColumns, leaf: first };
    harness.app.tabs.active_mut().set_pane_content(key, crate::view_layout::LeafContent::Render);
    harness.app.tabs.active_mut().layout.set_active(second);
    harness.settle();
    let left_scene = harness
        .faces
        .iter()
        .rfind(|(role, name, rect)| {
            *role == egui::accesskit::Role::Button
                && name == Message::ViewContentScene.text(Lang::En)
                && rect.center().x < screen().center().x
                && rect.center().y > screen().center().y
        })
        .map(|(_, _, rect)| rect.center())
        .expect("the inactive render pane still draws its Scene switch");
    harness.click(left_scene, egui::PointerButton::Primary);
    harness.settle();
    let document = harness.app.tabs.active();
    assert_eq!(document.layout.leaf(first).map(|leaf| leaf.content()), Some(crate::view_layout::LeafContent::Scene));
    assert_eq!(document.layout.kind(), crate::view_layout::LayoutKind::TwoColumns, "the split stays");
    assert_eq!(document.layout.active(), first, "pressing a pane's switch makes that pane active");
    assert_eq!(harness.revision(), revision, "the split switch writes no document");
}

#[test]
fn camera_mode_fits_the_render_place_and_live_pane_to_the_camera_aspect() {
    // Y61: choosing Camera 1 turns both the full Render window and a live render pane to the
    // camera's 4500 x 3000 (3:2) film field, not the 16:9 window room.
    let mut project = testkit::sample_project();
    let root = project.root().id();
    let camera = project
        .add_camera(root, "Camera 1", model::Placement::IDENTITY, model::CameraProjection::DEFAULT)
        .expect("a camera");
    let size = model::CameraSize::new(4_500, 3_000).expect("Camera 1's frame");
    project.set_camera_size(camera, size).expect("the camera frame size");
    project.set_active_camera(Some(camera)).expect("the active camera");
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut harness = Harness::with_session("frame-camera-aspect", session);
    harness.settle();

    harness.app.tabs.active_mut().render_open = true;
    harness.settle();
    {
        let document = harness.app.tabs.active_mut();
        let (settings, _, _, _) = document.render_place.page_parts();
        assert!(settings.auto_size, "the draft follows the window");
        assert_eq!(
            settings.width * size.height(),
            settings.height * size.width(),
            "the full Render place draft is 3:2: {}x{}",
            settings.width,
            settings.height
        );
        assert_ne!(
            (settings.width as u64) * 9,
            (settings.height as u64) * 16,
            "the draft is not the 16:9 window aspect"
        );
    }

    harness.app.tabs.active_mut().render_open = false;
    harness.app.tabs.active_mut().set_active_content(crate::view_layout::LeafContent::Render);
    harness.settle();
    {
        let document = harness.app.tabs.active_mut();
        let slot = document.render_pane_slots()[0];
        let (settings, _, _, _) = document.render_slot_mut(slot).page_parts();
        assert!(settings.auto_size, "the live pane draft also follows its room");
        assert_eq!(
            settings.width * size.height(),
            settings.height * size.width(),
            "the live pane draft is 3:2: {}x{}",
            settings.width,
            settings.height
        );
        assert_ne!(
            (settings.width as u64) * 9,
            (settings.height as u64) * 16,
            "the live pane is not the 16:9 leaf aspect"
        );
    }
}

#[test]
fn a_live_render_pane_settings_button_opens_the_full_render_place() {
    // Y49: the live pane's compact bar carries the gear to the full Render place instead of
    // duplicating the full settings in the preview leaf.
    let mut harness = Harness::new("frame-pane-settings");
    harness.settle();
    harness.app.tabs.active_mut().set_active_content(crate::view_layout::LeafContent::Render);
    harness.settle();
    assert!(!harness.app.tabs.active().render_open, "the pane is a viewport leaf, not the place");
    harness.click(drawn_point(&harness, Message::RenderPaneSettings.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.tabs.active().render_open, "the pane's Settings button opens the full render place");
}

#[test]
fn the_wheel_zoom_reaches_both_the_full_render_place_and_a_live_pane_camera() {
    // Y58: the shell applies a render-camera wheel move through one path for the full Render place
    // and a live render pane; both create their own free camera with the wheeled projection, and
    // camera_for keeps it instead of restoring the document lens.
    let mut harness = Harness::new("frame-render-wheel-paths");
    harness.settle();
    let base = harness.app.tabs.active().camera();
    let base_projection = base.projection();
    {
        let document = harness.app.tabs.active_mut();
        document.render_open = true;
        document.render_place.set_mode(ui::render_page::PictureMode::Camera);
    }
    harness.app.apply_render_camera_move(
        crate::render_place::RenderSlot::Place,
        base,
        ui::render_page::CameraMove::Zoom { points: 40.0 },
    );
    let place_camera = harness.app.tabs.active().render_place.camera_for(base);
    assert_ne!(place_camera.projection(), base_projection, "the wheel zoomed the full Render place camera");

    harness.app.tabs.active_mut().set_active_content(crate::view_layout::LeafContent::Render);
    let slot = harness.app.tabs.active_mut().render_pane_slots()[0];
    harness.app.apply_render_camera_move(slot, base, ui::render_page::CameraMove::Zoom { points: 40.0 });
    let pane_camera =
        harness.app.tabs.active().render_slot(slot).expect("the live pane has its place").camera_for(base);
    assert_ne!(pane_camera.projection(), base_projection, "the wheel zoomed the live pane camera");
    assert_eq!(pane_camera.projection(), place_camera.projection(), "both paths give the same wheel zoom");
}

#[test]
fn a_modifier_click_in_the_viewport_builds_the_selection_order() {
    // U102: a viewport click reads the same two modifiers a tree row does — Shift appends the node
    // the click resolved to and takes it back out on a second click, Ctrl removes one member, and a
    // plain click replaces the order. The uploaded frame highlights every member, so an added node
    // is drawn selected and not only remembered (ADR 0029: the selection is view state).
    let mut harness = Harness::new("frame-selection-order");
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    let chrome = harness.settle();
    let revision = harness.revision();

    let (group, drawer, shelf, front) = {
        let project = harness.app.tabs.active().session.project();
        let mut panels = Vec::new();
        collect_panels(project.root().children(), &mut panels);
        let id_named = |name: &str| {
            panels
                .iter()
                .find(|panel| panel.name() == name)
                .map(|panel| panel.id())
                .expect("the sample draws that panel")
        };
        let shelf = id_named("Loose shelf");
        let front = id_named("Drawer front");
        (
            project.parent_of(shelf).expect("the shelf sits in the group"),
            project.parent_of(front).expect("the front sits in the component"),
            shelf,
            front,
        )
    };
    let shelf_point = harness.node_point(shelf);
    let drawer_point = harness.node_point(front);
    for at in [shelf_point, drawer_point] {
        assert!(!chrome.covers(at), "the panel the test presses is in the scene, not under chrome: {at:?}");
    }

    harness.click(shelf_point, egui::PointerButton::Primary);
    assert_eq!(harness.selected(), vec![group], "a plain click picks the closed group above the shelf");
    harness.click_with(drawer_point, egui::Modifiers::SHIFT);
    assert_eq!(harness.selected(), vec![group, drawer], "Shift appends the picked node");
    assert_eq!(harness.highlighted(), vec![group, drawer], "and the frame draws both as selected");

    harness.click_with(shelf_point, egui::Modifiers::SHIFT);
    assert_eq!(harness.selected(), vec![drawer], "a second Shift-click on the same node toggles it out");

    harness.click_with(drawer_point, egui::Modifiers::CTRL);
    assert!(harness.selected().is_empty(), "Ctrl removes the one member and nothing else");
    assert!(harness.highlighted().is_empty(), "the scene drops the highlight with it");

    harness.click_with(shelf_point, egui::Modifiers::SHIFT);
    harness.click_with(drawer_point, egui::Modifiers::SHIFT);
    assert_eq!(harness.selected(), vec![group, drawer], "Shift builds the order again");
    harness.click_with(drawer_point, egui::Modifiers::CTRL);
    assert_eq!(harness.selected(), vec![group], "Ctrl takes one member and keeps the rest in order");

    harness.click(drawer_point, egui::PointerButton::Primary);
    assert_eq!(harness.selected(), vec![drawer], "a plain click replaces the order");
    assert_eq!(harness.revision(), revision, "a selection writes no document");
    assert!(!harness.app.tabs.active().can_undo(), "and no undo entry");
}

#[test]
fn the_tree_reads_by_meaning_and_a_part_inside_a_group_still_picks() {
    // U158: the root row said *Scene* and held everything, which tells a maker nothing while there
    // is one root. The top level now reads by the meaning of an object — what stands on the floor,
    // what hangs on a wall, what is cut from linear stock — and the grouping is presentation only:
    // opening one writes no revision and leaves no undo entry (ADR 0287).
    let size =
        model::PanelNominalSize::new(testkit::millimetres(600), testkit::millimetres(560)).expect("a panel size");
    let thickness = testkit::millimetres(18);
    let envelope = |height| {
        model::Envelope::new(testkit::millimetres(600), testkit::millimetres(560), height).expect("a valid box")
    };
    let root = model::Container::new(Id::new(1).expect("an id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty document");
    let root_id = project.root().id();
    let floor = project
        .add_product(
            root_id,
            "Base cabinet",
            "10.01.01".parse().expect("a base cabinet"),
            envelope(testkit::millimetres(720)),
            model::Placement::IDENTITY,
        )
        .expect("a product on the floor");
    let wall = project
        .add_product(
            root_id,
            "Wall cabinet",
            "10.01.02".parse().expect("a wall cabinet"),
            envelope(testkit::millimetres(600)),
            model::Placement::IDENTITY,
        )
        .expect("a product on a wall");
    let worktop = project
        .add_panel(root_id, "Worktop", size, None, thickness, model::Placement::IDENTITY)
        .expect("a length of stock at the root");
    project
        .set_property(worktop, model::SYSTEM_CLASS, model::PropertyValue::class("20.01".parse().expect("a worktop")))
        .expect("the worktop's class");
    let shelf = project
        .add_panel(floor, "Shelf", size, None, thickness, model::Placement::IDENTITY)
        .expect("a part inside the product");
    let mut harness =
        Harness::with_session("frame-tree-groups", engine::Session::with_directory(project, testkit::sample_catalog()));
    let chrome = harness.settle();

    // The three rows the document earns, each with its count, and no row for the root or for a
    // group nothing landed in.
    assert!(!harness.drew("Root"), "the document's root draws no row: {:?}", harness.drawn);
    assert!(harness.drew("Elements of the bottom  (1)"), "the floor product is under the bottom: {:?}", harness.drawn);
    assert!(harness.drew("Elements of the top  (1)"), "the wall product is under the top: {:?}", harness.drawn);
    assert!(harness.drew("Long parts  (1)"), "the worktop is a long part: {:?}", harness.drawn);
    assert!(!harness.drew("Other"), "an empty group draws no row: {:?}", harness.drawn);

    // A group opens and closes by its own row, and the document does not hear about it.
    let before = harness.revision();
    harness.click(harness.tree_row(&chrome, "Long parts"), egui::PointerButton::Primary);
    // The collapse animates, so the frames after the click are what settles it.
    for _ in 0..10 {
        harness.frame();
    }
    assert!(!harness.drew("Worktop"), "a closed group hides its members: {:?}", harness.drawn);
    assert_eq!(harness.revision(), before, "opening or closing a group writes no revision");
    assert!(!harness.app.tabs.active().can_undo(), "and leaves no undo entry");
    let closed = harness.settle();
    harness.click(harness.tree_row(&closed, "Long parts"), egui::PointerButton::Primary);
    for _ in 0..10 {
        harness.frame();
    }
    assert!(harness.drew("Worktop"), "and opens them again: {:?}", harness.drawn);

    // A part inside a group is still a document node: the row selects it.
    let opened = harness.settle();
    harness.click(harness.tree_row(&opened, "Shelf"), egui::PointerButton::Primary);
    assert_eq!(harness.selected(), vec![shelf], "a part inside a group still selects");
    assert_eq!(harness.revision(), before, "and picking it writes no revision either");
    assert!(harness.drew("Wall cabinet"), "the wall product keeps its own row under the top: {:?}", harness.drawn);
    assert!(wall != floor, "the two products are two nodes");
}

#[test]
fn find_in_tree_shows_and_unfolds_the_tree_and_keeps_the_revision() {
    // U187: with the tree panel hidden, Ctrl+F brings the panel back, unfolds it and leaves the
    // document alone.
    let session = engine::Session::with_directory(model::testing::sample_project(), testkit::sample_catalog());
    let front = Id::new(4).expect("sample front panel");
    let mut harness = Harness::with_session("frame-find-in-tree", session);
    harness.app.tabs.active_mut().editor.select_node(Some(front));
    let before = harness.revision();
    harness.app.shell.panels.scene.visible = false;
    harness.frame();
    assert_eq!(harness.settle().panels.left, None, "the tree is hidden to start");
    harness.press(egui::Key::F, egui::Modifiers::CTRL);
    for _ in 0..20 {
        harness.frame();
    }
    assert!(
        harness.app.shell.panels.scene.visible && harness.app.shell.panels.scene.expanded,
        "the tree comes back unfolded"
    );
    let chrome = harness.frame();
    let row = harness.tree_row(&chrome, "Front");
    let left = chrome.panels.left.expect("the tree is up");
    assert!(left.contains(row), "the selected row is inside the tree panel: {row:?} in {left:?}");
    assert_eq!(harness.revision(), before, "revealing writes no document revision");
}

#[test]
fn the_delete_key_asks_before_it_removes_a_multi_selection() {
    // U85: Shift-click builds a multi-selection but nothing removed it, and looping `node.delete`
    // left one undo entry per node. The key takes the whole set in one command and asks first,
    // because a batch of rows goes in one step and a row the person did not mean to take is easy to
    // miss (ADR 0112).
    let mut harness = Harness::new("frame-delete-many");
    let chrome = harness.settle();
    let before = harness.revision();

    // Two nodes, picked the way a person picks them: a plain click, then a shifted one.
    harness.click(harness.tree_row(&chrome, "Back panel"), egui::PointerButton::Primary);
    harness.click_with(harness.tree_row(&chrome, "Loose shelf"), egui::Modifiers::SHIFT);
    let selected = harness.selected();
    assert_eq!(selected.len(), 2, "the shifted click adds a row to the selection: {selected:?}");

    harness.press(egui::Key::Delete, egui::Modifiers::NONE);
    assert_eq!(harness.revision(), before, "the key asks before the document changes");
    assert_eq!(harness.selected(), selected, "and the selection is still there");
    let question =
        Message::counted(2, Message::DeleteNodesTitleOne, Message::DeleteNodesTitleFew, Message::DeleteNodesTitleMany)
            .text(Lang::En);
    assert!(harness.drew(&question), "one question names the whole selection: {:?}", harness.drawn);

    // Escape is the way out: the question owns the keys, so it has to answer the key that cancels.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!harness.drew(&question), "Escape cancels the question: {:?}", harness.drawn);
    assert_eq!(harness.revision(), before, "and nothing was removed");
    assert_eq!(harness.selected(), selected, "the selection is still there to act on");

    harness.press(egui::Key::Delete, egui::Modifiers::NONE);
    assert!(harness.drew(&question), "the key asks again: {:?}", harness.drawn);
    let proceed = harness.face(Message::CmdDelete.text(Lang::En)).expect("the question publishes its answer");
    harness.click(proceed, egui::PointerButton::Primary);
    let project = harness.app.tabs.active().session.project();
    assert!(project.panel(selected[0]).is_none() && project.panel(selected[1]).is_none(), "both rows are gone");
    assert!(harness.app.tabs.active().can_undo(), "the batch is one undo entry");

    harness.press(egui::Key::Z, egui::Modifiers::CTRL);
    let project = harness.app.tabs.active().session.project();
    assert!(
        project.panel(selected[0]).is_some() && project.panel(selected[1]).is_some(),
        "one undo brings the whole selection back"
    );
}

#[test]
fn the_delete_key_removes_one_node_without_a_question() {
    // Undo covers a single row, so the key takes it at once: only a batch is worth a question.
    let mut harness = Harness::new("frame-delete-one");
    let chrome = harness.settle();
    let before = harness.revision();
    harness.click(harness.tree_row(&chrome, "Loose shelf"), egui::PointerButton::Primary);
    let [selected] = harness.selected()[..] else {
        panic!("the click selects exactly one row: {:?}", harness.selected());
    };

    harness.press(egui::Key::Delete, egui::Modifiers::NONE);
    let project = harness.app.tabs.active().session.project();
    assert!(project.panel(selected).is_none(), "one row goes at once");
    assert!(!harness.drew(Message::DeleteNodesBody.text(Lang::En)), "and it asks nothing: {:?}", harness.drawn);
    assert_ne!(harness.revision(), before, "the removal is a document change");
    assert!(harness.app.tabs.active().can_undo(), "that undo brings it back");
}

#[test]
fn the_delete_key_removes_a_node_while_the_assistant_panel_is_open() {
    // X123: the chat is a window, not a modal. Counting it as one stopped Delete, Save and Undo
    // whenever the panel was open, so a person who had just chatted could not remove the object they
    // clicked. The field still owns its keys; the panel does not own the shell's.
    let mut harness = Harness::new("frame-delete-chat-open");
    let chrome = harness.settle();
    harness.click(harness.tree_row(&chrome, "Loose shelf"), egui::PointerButton::Primary);
    let [selected] = harness.selected()[..] else {
        panic!("the click selects exactly one row: {:?}", harness.selected());
    };
    harness.app.assistant_open = true;
    harness.settle();

    harness.press(egui::Key::Delete, egui::Modifiers::NONE);

    assert!(
        harness.app.tabs.active().session.project().panel(selected).is_none(),
        "the panel is open and the row still goes"
    );
}

#[test]
fn a_locked_node_refuses_the_delete_key_and_names_itself() {
    // The lock is a guard on a gesture, not a document rule (ADR 0065): the key refuses the whole
    // selection before anything is dispatched, and the status bar says which node is locked.
    let mut harness = Harness::new("frame-delete-locked");
    let chrome = harness.settle();
    let before = harness.revision();
    harness.click(harness.tree_row(&chrome, "Loose shelf"), egui::PointerButton::Primary);
    let selected = harness.selected();
    harness.app.tabs.active_mut().editor.set_locked(selected[0], true);

    harness.press(egui::Key::Delete, egui::Modifiers::NONE);
    let error = harness.app.tabs.active().last_error.clone().unwrap_or_default();
    assert!(error.contains("Loose shelf") && error.contains("locked"), "the refusal names the row: {error}");
    assert_eq!(harness.revision(), before, "and the document is untouched");
    assert!(harness.app.tabs.active().session.project().panel(selected[0]).is_some());
}

#[test]
fn the_grid_key_turns_the_workspaces_snap_and_nothing_else() {
    // The switch is the workspace's set of kinds and not a tool's, so the key works with no draft in
    // front and the value survives a restart; it writes no revision and leaves no undo entry (U96,
    // U116).
    let mut harness = Harness::new("frame-grid-key");
    harness.settle();
    let idle = harness.app.tabs.active().snaps().grid;
    harness.press(egui::Key::G, egui::Modifiers::NONE);
    assert_ne!(harness.app.tabs.active().snaps().grid, idle, "the key turns the grid with no draft");
    harness.press(egui::Key::G, egui::Modifiers::NONE);
    assert_eq!(harness.app.tabs.active().snaps().grid, idle, "and turns it back");

    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::Line);
    harness.settle();
    let revision = harness.revision();
    harness.press(egui::Key::G, egui::Modifiers::NONE);
    assert_ne!(harness.app.tabs.active().snaps().grid, idle, "the key runs with a draft too");
    assert_eq!(harness.revision(), revision, "the grid is view state");
}

#[test]
fn the_master_snap_switch_turns_the_whole_set_and_writes_no_revision() {
    // U116: one cell of the View tab's Snaps group turns every kind off, and a press from a mixed set
    // turns them all on again; the value is the workspace's, so no revision and no undo entry move.
    let mut harness = Harness::new("frame-snap-master");
    harness.settle();
    let document = harness.app.tabs.active();
    assert!(document.snaps().all_on(), "a fresh workspace snaps everything");
    let revision = harness.revision();
    let document = harness.app.tabs.active_mut();
    document.set_all_snaps(false);
    assert!(!document.snaps().any(), "the master turns every kind off");
    assert_eq!(
        document.take_snaps_change(),
        Some(crate::document::SnapChoice { kinds: model::SnapKinds::none(), mode: model::SnapMode::Foot }),
        "and the shell is told once"
    );
    assert_eq!(document.take_snaps_change(), None, "once, not every frame");

    // One kind back on is a mixed set, and the master turns the rest on.
    document.set_snap_kind(model::SnapKind::Vertex, true);
    document.set_all_snaps(true);
    assert!(document.snaps().all_on(), "a mixed set comes back whole");
    assert_eq!(harness.revision(), revision, "the snap set is view state");
}

#[test]
fn the_snap_mode_cell_switches_the_reading_and_the_workspace_keeps_it() {
    // U119: one press switches the reading every snap answers with. It is view state, so no revision
    // moves, and the workspace file carries it into the next run exactly as it carries the kinds.
    let mut harness = Harness::new("frame-snap-mode");
    harness.settle();
    let revision = harness.revision();
    let opening = harness.app.tabs.active().snap_mode();
    harness.app.tabs.active_mut().toggle_snap_mode();
    let switched = harness.app.tabs.active().snap_mode();
    assert_ne!(switched, opening, "the press switches the reading");

    harness.run(Vec::new());
    assert_eq!(harness.app.settings.snaps.mode, switched, "and the shell carries it into the workspace");
    let written = std::fs::read_to_string(&harness.path).expect("the workspace file is written");
    let restored = ui::settings::Settings::from_json(&written).expect("the file parses");
    assert_eq!(restored.snaps.mode, switched, "the next run opens in the same reading");
    assert_eq!(harness.revision(), revision, "the mode is view state");
}

#[test]
fn no_chrome_gesture_writes_a_revision() {
    // A fold, a hide, a ribbon fold and a camera move are view state: the document must not gain an
    // undo entry, a dirty marker or a rebuild from any of them.
    let mut harness = Harness::new("frame-view-state");
    harness.settle();
    let revision = harness.revision();
    let camera = harness.camera();

    harness.press(egui::Key::Num0, ctrl_shift());
    assert!(harness.app.shell.panels.all_collapsed(), "the fold shortcut folded both panels");
    harness.press(egui::Key::Num0, egui::Modifiers::CTRL);
    assert!(!harness.app.shell.panels.any_visible(), "the hide shortcut hid both panels");
    harness.app.handle_header_action(HeaderAction::ToggleRibbon, &harness.ctx.clone());
    harness.settle();
    assert!(!harness.app.tabs.active().ribbon_open(), "the ribbon folded");
    harness.drag(harness.scene().center(), egui::vec2(40.0, 0.0), egui::PointerButton::Middle);
    assert_ne!(harness.camera(), camera, "the drag orbited the view");

    assert_eq!(harness.revision(), revision, "no chrome gesture writes the document");
    assert!(!harness.app.tabs.active().is_dirty(), "and none of them marks the scene unsaved");
    assert!(!harness.app.tabs.active().can_undo(), "and none of them adds an undo entry");
}

#[test]
fn the_gizmo_size_is_view_state_and_writes_no_revision() {
    // A handle length and a ring radius are workspace settings: moving them between the two ends
    // of the range redraws the gizmos but adds no undo entry and marks no scene unsaved (U86).
    let mut harness = Harness::new("frame-gizmo-size");
    harness.settle();
    let revision = harness.revision();

    harness.app.settings.gizmo.handle_points = MIN_HANDLE_POINTS;
    harness.app.settings.gizmo.ring_percent = MIN_RING_PERCENT;
    harness.settle();
    harness.app.settings.gizmo.handle_points = MAX_HANDLE_POINTS;
    harness.app.settings.gizmo.ring_percent = MAX_RING_PERCENT;
    harness.settle();

    assert_eq!(harness.revision(), revision, "a gizmo size is view state, never an edit");
    assert!(!harness.app.tabs.active().is_dirty(), "and it does not mark the scene unsaved");
    assert!(!harness.app.tabs.active().can_undo(), "and it adds no undo entry");
}

/// An empty scene holding one wide panel at the origin, and the panel's id.
///
/// The panel is wide enough that a point on a transform handle stays over its face, so one point can
/// be a handle in `Move` and a pick of the same part in `Select` (U87).
fn one_wide_panel() -> (engine::Session, Id) {
    let mm = testkit::millimetres;
    let root = model::Container::new(Id::new(1).expect("an id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let size = model::PanelNominalSize::new(mm(2000), mm(1500)).expect("a panel size");
    let panel = project
        .add_panel(project.root().id(), "Board", size, None, mm(18), model::Placement::IDENTITY)
        .expect("a panel at the origin");
    (engine::Session::with_directory(project, testkit::sample_catalog()), panel)
}

/// A point on a translate handle of `node`, with the screen direction the handle points in.
///
/// The point sits past the dead zone around the origin and well inside the scene rectangle, so the
/// same point can be a handle in `Move` and a press in `Select`; picking the axis by where it lands
/// keeps the fixture's camera out of the test.
fn handle_point(harness: &Harness, node: Id) -> (egui::Pos2, egui::Vec2) {
    handle_point_on(harness, node, gizmo_math::ALL_AXES, None).expect("a handle runs inside the scene rectangle")
}

/// A point on the handle of `node` along `axis`, for a tool that offers `axes`.
///
/// The `axes` are the ones the mode draws, so a test can ask where a handle *would* be in a mode that
/// does not draw it: that is how the object move's refused directions are pressed (N22).
fn handle_point_on(
    harness: &Harness,
    node: Id,
    axes: [bool; 3],
    only: Option<gizmo_math::Axis>,
) -> Option<(egui::Pos2, egui::Vec2)> {
    handle_point_in(harness, node, axes, only, gizmo_math::AxisFrame::WORLD)
}

/// The same point in the frame a drag would draw its handles in (U152).
fn handle_point_in(
    harness: &Harness,
    node: Id,
    axes: [bool; 3],
    only: Option<gizmo_math::Axis>,
    frame: gizmo_math::AxisFrame,
) -> Option<(egui::Pos2, egui::Vec2)> {
    let pivot = harness.app.tabs.active().session.project().pivot_world(node)?;
    let rect = harness.scene();
    let camera = harness.camera();
    let length = harness.app.settings.gizmo.handle_length();
    let origin = gizmo_math::screen_point(camera, rect, pivot)?;
    let spec = gizmo_math::HandleSpec { axes, length, frame };
    gizmo_math::axis_handles(camera, rect, pivot, origin, spec)
        .into_iter()
        .filter(|handle| only.is_none_or(|axis| handle.axis == axis))
        .map(|handle| (origin + handle.direction * (length * 0.6), handle.direction))
        .find(|(at, _)| rect.contains(*at))
}

/// A cube 300 mm on a side at the origin, turned about Z and X, in an empty scene.
///
/// The turn is what makes the piece's axes differ from the world's: none of its three coincides
/// with a world axis, so a handle or a ring that leans with the piece cannot be mistaken for a world
/// one (U152).
fn a_turned_cube(turn: f64) -> (engine::Session, Id) {
    let mm = testkit::millimetres;
    let root = model::Container::new(Id::new(1).expect("an id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let half = [150_i64, 150, 150];
    let block = model::Mesh::cuboid(half.map(|value| mm(-value)), half.map(mm)).expect("a box");
    let rotation = geom::DQuat::from_rotation_z(turn) * geom::DQuat::from_rotation_x(turn * 0.6);
    let place = model::Placement::new(geom::DVec3::ZERO, rotation).expect("a placement");
    let cube = project.add_object(project.root().id(), "Cube", place, model::Geometry::mesh(block)).expect("a cube");
    (engine::Session::with_directory(project, testkit::sample_catalog()), cube)
}

/// The frame a piece's own axes are, for a test that has to draw them (U152).
fn piece_frame(harness: &Harness, node: Id) -> gizmo_math::AxisFrame {
    let world = harness.app.tabs.active().session.project().world_placement(node).expect("a frame");
    gizmo_math::AxisFrame::from_rotation(world.rotation())
}

#[test]
fn a_turned_cube_drags_along_its_own_axes_and_shift_q_gives_the_world_back() {
    // U152: with the switch on `Local`, a cube turned 30° about Z draws its handles along its own
    // faces, a drag along one travels along that face, and the rings turn about the piece's own
    // axes; `Shift+Q` hands the world's axes back and the same handle drags along world X. The
    // object tools never follow the switch, because their rule answers world slots (ADR 0280).
    let turn = 30.0_f64.to_radians();
    let (session, cube) = a_turned_cube(turn);
    let mut harness = Harness::with_session("frame-local-axes", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(cube));
    harness.settle();
    harness.press(egui::Key::W, egui::Modifiers::NONE);
    assert_eq!(harness.app.shell.mode, TransformMode::Move, "`W` arms the free move");
    assert_eq!(harness.app.shell.orientation, Orientation::Global, "a fresh window keeps the world's axes");
    assert!(harness.drew(Message::Axes.text(Lang::En)), "the picker names the axes it switches");
    assert!(harness.drew(Message::AxesGlobal.text(Lang::En)), "and prints the frame in force");

    harness.press(egui::Key::Q, egui::Modifiers::SHIFT);
    assert_eq!(harness.app.shell.orientation, Orientation::Local, "`Shift+Q` leans the handles with the piece");
    assert_eq!(harness.app.settings.gizmo.orientation, Orientation::Local, "and the workspace remembers it");
    assert!(harness.drew(Message::AxesLocal.text(Lang::En)), "the cell prints the frame it follows");

    let frame = piece_frame(&harness, cube);
    let project =
        |harness: &Harness| harness.app.tabs.active().session.project().object(cube).expect("the cube").placement();
    let before = project(&harness);
    let (at, direction) = handle_point_in(&harness, cube, gizmo_math::ALL_AXES, Some(gizmo_math::Axis::X), frame)
        .expect("the piece's X draws a handle");
    let revision = harness.revision();
    harness.drag(at, direction * 40.0, egui::PointerButton::Primary);
    assert_eq!(harness.revision().get(), revision.get() + 1, "the release is one placement");
    let landed = project(&harness);
    let delta = landed.translation() - before.translation();
    assert!(delta.length() > 10.0, "the drag moved the piece: {delta:?}");
    assert!(frame.component(gizmo_math::Axis::Y, delta).abs() < 0.5, "along the piece's X only: {delta:?}");
    assert!(frame.component(gizmo_math::Axis::Z, delta).abs() < 0.5, "and never off its face: {delta:?}");
    assert_eq!(landed.rotation(), before.rotation(), "a move keeps the turn");

    // The ring's own frame is the same value, and it is the free turn's: the picker stays while the
    // turn is armed, and it is gone for the two tools the document measures.
    harness.app.tabs.active_mut().session.undo().expect("one undo step");
    harness.press(egui::Key::E, egui::Modifiers::NONE);
    assert_eq!(harness.app.shell.mode, TransformMode::Rotate, "`E` arms the free turn");
    assert!(harness.drew(Message::Axes.text(Lang::En)), "the free turn draws the picker too");

    // The world's frame is one key away and the same handle then travels along world X.
    harness.press(egui::Key::Q, egui::Modifiers::SHIFT);
    assert_eq!(harness.app.shell.orientation, Orientation::Global, "the key toggles back");
    assert_eq!(harness.app.settings.gizmo.orientation, Orientation::Global, "and the workspace follows");
    harness.press(egui::Key::W, egui::Modifiers::NONE);
    let (at, direction) = handle_point_on(&harness, cube, gizmo_math::ALL_AXES, Some(gizmo_math::Axis::X))
        .expect("world X draws a handle");
    harness.drag(at, direction * 40.0, egui::PointerButton::Primary);
    let delta = project(&harness).translation() - before.translation();
    assert!(delta.length() > 10.0, "the world drag moved the piece: {delta:?}");
    assert!(delta.y.abs() < 0.5 && delta.z.abs() < 0.5, "along world X alone: {delta:?}");

    // The object move keeps the world's axes, so its cell draws no picker: a switch that changed
    // nothing would be a switch that lies.
    harness.press(egui::Key::W, egui::Modifiers::SHIFT);
    assert_eq!(harness.app.shell.mode, TransformMode::Object, "`Shift+W` arms the object move");
    assert!(!harness.drew(Message::Axes.text(Lang::En)), "the object move draws no axes picker");
}

#[test]
fn a_window_opens_in_select_and_the_same_press_moves_only_where_a_handle_is_drawn() {
    // U87: `Select` is the third state and the one a window opens in, so a person who only wants to
    // look, pick and read is never handed a handle. The press is the same point throughout, which is
    // what makes the assertion about the mode and not about the pointer: it picks in `Select` and it
    // starts a drag in `Move`.
    let (session, panel) = one_wide_panel();
    let mut harness = Harness::with_session("frame-select-mode", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    assert_eq!(harness.app.shell.mode, TransformMode::Select, "a fresh window opens in Select");
    assert!(
        TransformMode::ALL.iter().all(|mode| harness.face(&mode_hint(*mode, Lang::En)).is_some()),
        "the bottom bar offers all five gestures"
    );

    harness.app.tabs.active_mut().editor.select_node(Some(panel));
    harness.settle();
    let (at, direction) = handle_point(&harness, panel);

    // Select: nothing is drawn, so nothing consumes the press and the click picks the part.
    harness.app.tabs.active_mut().editor.select_node(None);
    harness.settle();
    harness.click(at, egui::PointerButton::Primary);
    assert_eq!(harness.selected(), vec![panel], "in Select a press where a handle would be picks the part");

    let revision = harness.revision();
    harness.drag(at, direction * 40.0, egui::PointerButton::Primary);
    assert_eq!(harness.revision(), revision, "and a drag there moves nothing: no gizmo is armed");

    // The bottom bar's own cell changes the mode, and the same drag now moves the part.
    let cell = harness.mode_cell(TransformMode::Move);
    harness.click(cell, egui::PointerButton::Primary);
    assert_eq!(harness.app.shell.mode, TransformMode::Move, "the bottom bar's cell changes the mode");
    let revision = harness.revision();
    harness.drag(at, direction * 40.0, egui::PointerButton::Primary);
    assert_eq!(harness.revision().get(), revision.get() + 1, "Move draws the handle, so the press starts one drag");
}

/// A board and a wall across its sweep, both boxes at the root: no furniture, so the turn is
/// measured by the contact port on two bodies (X88).
fn board_beside_a_wall() -> (model::Project, Id) {
    let mm = testkit::millimetres;
    let root = model::Container::new(Id::new(1).expect("an id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let root_id = project.root().id();
    let place =
        |x: i64, y: i64, z: i64| model::Placement::IDENTITY.with_translation(mm(x), mm(y), mm(z)).expect("a placement");
    let cuboid = |size: (i64, i64, i64)| {
        let half = [size.0 / 2, size.1 / 2, size.2 / 2];
        model::Mesh::cuboid(half.map(|value| mm(-value)), half.map(mm)).expect("a box")
    };
    let board = project
        .add_object(root_id, "Board", place(250, 10, 350), model::Geometry::mesh(cuboid((500, 20, 700))))
        .expect("a board");
    project
        .add_object(root_id, "Wall", place(0, 210, 350), model::Geometry::mesh(cuboid((3000, 20, 700))))
        .expect("a wall");
    (project, board)
}

/// The screen point on the node's Z ring at 45 degrees, and the travel to the turn `turn` radians on.
///
/// The ring is the gizmo's own: the pivot of the anchor, `ring_factor` of the camera distance, in the
/// plane the world Z axis turns in. The press sits at 45 degrees because the ring crosses its
/// neighbours at the axes: there one point is two rings, and the grab would take whichever came first
/// in the axis order.
fn ring_drag(harness: &Harness, node: Id, turn: f64) -> (egui::Pos2, egui::Vec2) {
    let document = harness.app.tabs.active();
    let project = document.session.project();
    let pivot = project.pivot_world(node).expect("a pivot");
    let radius = document.camera().distance() * harness.app.settings.gizmo.ring_factor();
    let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
    let at = |angle: f64| {
        let offset = geom::DVec3::new(radius * angle.cos(), radius * angle.sin(), 0.0);
        gizmo_math::screen_point(document.camera(), rect, pivot + offset).expect("the ring is on screen")
    };
    let start = std::f64::consts::FRAC_PI_4;
    let (from, to) = (at(start), at(start + turn));
    (from, to - from)
}

/// How far the node's own frame has turned about the world Z axis, in radians.
fn turned_by(harness: &Harness, node: Id) -> f64 {
    let rotation = harness.app.tabs.active().session.project().world_placement(node).expect("a frame").rotation();
    2.0 * rotation.z.atan2(rotation.w)
}

#[test]
fn the_object_turn_stops_on_the_face_where_the_free_turn_passes_through() {
    // X88 at the frame: one ring drag, two rules. The free turn takes the hand's angle and lets the
    // board through the wall; the object turn is cut where the board's own face meets the wall's, and
    // the release writes that smaller turn as one measured placement (ADR 0180, ADR 0179).
    let (project, board) = board_beside_a_wall();
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut harness = Harness::with_session("frame-object-turn", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(board));
    harness.settle();

    let turn = std::f64::consts::FRAC_PI_3;
    let (from, delta) = ring_drag(&harness, board, turn);

    harness.press(egui::Key::E, egui::Modifiers::NONE);
    assert_eq!(harness.app.shell.mode, TransformMode::Rotate, "`E` arms the free turn");
    let revision = harness.revision();
    harness.drag(from, delta, egui::PointerButton::Primary);
    let free = turned_by(&harness, board);
    assert!((free - turn).abs() < 0.05, "the free turn keeps the hand's angle: {free}");
    assert_eq!(harness.revision().get(), revision.get() + 1, "and the release is one placement");
    harness.app.tabs.active_mut().session.undo().expect("one undo step");

    harness.press(egui::Key::E, egui::Modifiers::SHIFT);
    assert_eq!(harness.app.shell.mode, TransformMode::ObjectRotate, "`Shift+E` arms the object turn");
    harness.drag(from, delta, egui::PointerButton::Primary);
    let measured = turned_by(&harness, board);
    assert!(measured > 0.1, "the turn still makes headway: {measured}");
    assert!(measured < free - 0.1, "and it stops short of the wall: {measured} against the hand's {turn}");
    // The stopped turn is a placement the document accepts: the wall is a face, not an overlap.
    let landed = harness.app.tabs.active().session.project().object(board).expect("the board").placement();
    assert_eq!(
        harness.app.tabs.active().session.project().resting_conflict(&[(board, landed)], Some(&contact_parry::Parry)),
        None,
        "the turn the ring showed is the turn the write takes"
    );
}

#[test]
fn a_move_lands_on_the_workspaces_step_and_alt_hands_it_back() {
    // U151, ADR 0279: a step is what a hand lands on, so it is the workspace's and it holds for both
    // move tools. The ramp is five millimetres; Alt is the exact hand, the modifier the drawing tools
    // already read to ignore the pointer's snaps.
    let (session, shelf) = a_shelf_at(0, 0, 1200);
    let mut harness = Harness::with_session("frame-move-step", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    harness.app.settings.snaps.move_step_mm = 5;
    harness.settle();
    let axes = harness.app.tabs.active().session.project().move_axes(&[shelf]);
    let (_, up) = handle_point_on(&harness, shelf, axes, Some(gizmo_math::Axis::Z))
        .expect("the direction Z runs in is on screen");
    let body = harness.node_point(shelf);
    let travel = -up * 33.0;
    // Takes the piece, carries it by the same travel and answers the distance the drag resolved.
    let carry = |harness: &mut Harness, modifiers: egui::Modifiers| {
        harness.click(body, egui::PointerButton::Primary);
        assert!(harness.app.tabs.active().holding_piece(), "the shelf is in hand");
        harness.run_with(modifiers, vec![egui::Event::PointerMoved(body + travel)]);
        let carried = harness.app.tabs.active().carried_delta();
        harness.press(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(!harness.app.tabs.active().holding_piece(), "Escape puts the piece back");
        carried
    };

    let stepped = carry(&mut harness, egui::Modifiers::NONE).z;
    assert!(stepped.abs() > 0.0, "the hand carried the shelf down: {stepped}");
    assert_eq!(stepped % 5.0, 0.0, "the ramp of 5 mm is what the drag landed on: {stepped}");
    let exact = carry(&mut harness, egui::Modifiers::ALT).z;
    assert!(exact.abs() > 0.0, "Alt still carries the shelf: {exact}");
    assert_ne!(exact, stepped, "Alt hands the pointer's own distance back: {exact} against {stepped}");

    // A zero in the row is no step at all: the same travel is the hand's own distance again.
    harness.app.settings.snaps.move_step_mm = 0;
    harness.settle();
    let free = carry(&mut harness, egui::Modifiers::NONE).z;
    assert_eq!(free, exact, "with no step the gesture is the exact hand: {free} against {exact}");
}

#[test]
fn a_turn_lands_on_the_workspaces_step() {
    // U151, ADR 0279: the ring asks for the angle in whole steps while the workspace sets one, and the
    // hand's own angle still accumulates between them, so a slow hand carries its travel to the next
    // step instead of losing it.
    let (project, board) = board_beside_a_wall();
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut harness = Harness::with_session("frame-turn-step", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(board));
    harness.settle();
    harness.press(egui::Key::E, egui::Modifiers::NONE);
    assert_eq!(harness.app.shell.mode, TransformMode::Rotate, "`E` arms the free turn");
    let turn = std::f64::consts::FRAC_PI_3;
    let turned = |harness: &Harness| {
        harness
            .app
            .tabs
            .active()
            .session
            .project()
            .object(board)
            .expect("the board")
            .placement()
            .rotation_euler()
            .z
            .degrees_f64()
    };
    // One ring drag under this workspace's step, released the way a hand releases it.
    let turn_by = |harness: &mut Harness, modifiers: egui::Modifiers| {
        let (from, delta) = ring_drag(harness, board, turn);
        harness.press_at(from, egui::PointerButton::Primary);
        harness.run_with(modifiers, vec![egui::Event::PointerMoved(from + delta)]);
        harness.run_with(modifiers, vec![Harness::button(from + delta, egui::PointerButton::Primary, false)]);
        harness.settle();
        turned(harness)
    };

    let whole = turn_by(&mut harness, egui::Modifiers::NONE);
    assert_eq!(whole, 60.0, "a whole degree is what the ring lands on");

    harness.app.tabs.active_mut().session.undo().expect("one undo step");
    harness.app.settings.snaps.turn_step_degrees = 7;
    harness.settle();
    let ramp = turn_by(&mut harness, egui::Modifiers::NONE);
    assert_eq!(ramp, 63.0, "the ramp of 7 degrees rounds the hand's 60 up to 63: {ramp}");

    harness.app.tabs.active_mut().session.undo().expect("one undo step");
    let exact = turn_by(&mut harness, egui::Modifiers::ALT);
    assert!((exact - 60.0).abs() < 0.05, "Alt turns the ring by the hand's own angle: {exact}");
    assert_ne!(exact, ramp, "and not by the step: {exact} against {ramp}");
}

#[test]
fn the_display_popovers_two_steps_are_the_workspaces_and_reach_the_next_drag() {
    // U156: the two numbers a drag lands on are three pages deep in the workspace settings, while the
    // hand that needs them is at the model, so the bottom bar's display popover draws the same two
    // rows the Settings page draws — one field, one range, one hint, one stored value. Typing here is
    // typing there, and the number reaches the next frame's `Target` without a restart.
    let (session, _shelf) = a_shelf_at(0, 0, 1200);
    let mut harness = Harness::with_session("frame-popover-steps", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.cluster.settings_open = true;
    harness.settle();
    let popover = harness.app.shell.cluster.popup_rect().expect("the display popover is open");
    assert!(harness.drew(Message::MoveStep.text(Lang::En)), "the popover draws the move step");
    assert!(harness.drew(Message::TurnStep.text(Lang::En)), "and the turn step beside it");

    let typed = |harness: &mut Harness, label: &str, text: &str| {
        let at = harness.field_beside(popover, label);
        assert!(popover.contains(at), "the field of {label} is inside the popover: {at:?} in {popover:?}");
        harness.click(at, egui::PointerButton::Primary);
        type_into_field(harness, text);
    };

    typed(&mut harness, Message::MoveStep.text(Lang::En), "7");
    assert_eq!(harness.app.settings.snaps.move_step_mm, 7, "typing the row writes the workspace's move step");
    assert_eq!(
        harness.app.tabs.active().target_steps().0,
        Length::from_millimetres(7).expect("a length"),
        "and the next frame hands the drag the number the row holds"
    );

    typed(&mut harness, Message::TurnStep.text(Lang::En), "15");
    assert_eq!(harness.app.settings.snaps.turn_step_degrees, 15, "typing the second row writes the turn step");
    assert_eq!(
        harness.app.tabs.active().target_steps().1,
        Some(units::Degrees::from_millidegrees(15_000)),
        "and the turn reads the same number"
    );

    // A zero in either row is the maker's answer "do not step me": the field keeps the zero and the
    // gesture gets the exact hand back (ADR 0279).
    typed(&mut harness, Message::MoveStep.text(Lang::En), "0");
    typed(&mut harness, Message::TurnStep.text(Lang::En), "0");
    assert_eq!(harness.app.settings.snaps.move_step_mm, 0, "zero is a step the row offers");
    let (step, turn) = harness.app.tabs.active().target_steps();
    assert_eq!(step, Length::ZERO, "and no step is what the drag is handed");
    assert_eq!(turn, None, "the turn hands the hand's own angle back");
}

#[test]
fn a_turn_under_the_hand_prints_the_angle_the_release_writes() {
    // U137, ADR 0278: the card shows the placement a drag would write, and the turn is the second
    // gizmo that previews one. The angle a maker reads mid-turn is the angle the release stores, and
    // the document has not moved while the ring is under the hand.
    let (project, board) = board_beside_a_wall();
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut harness = Harness::with_session("frame-turn-live", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(board));
    harness.settle();
    harness.press(egui::Key::E, egui::Modifiers::NONE);
    assert_eq!(harness.app.shell.mode, TransformMode::Rotate, "`E` arms the free turn");

    let turn = std::f64::consts::FRAC_PI_3;
    let (from, delta) = ring_drag(&harness, board, turn);
    harness.press_at(from, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(from + delta)]);
    let chrome = harness.settle();
    let inspector = chrome.panels.right.expect("the inspector is up");
    // The ring turns the board about world Z, and this board starts square, so the Z field is the one
    // number of the card inside the hand's turn.
    let printed = harness.shown_in(inspector, 40.0..=75.0).expect("the card prints the turn it shows");
    assert_eq!(turned_by(&harness, board), 0.0, "the document has not moved while the hand turns");

    harness.release_at(from + delta, egui::PointerButton::Primary);
    harness.settle();
    let landed = harness
        .app
        .tabs
        .active()
        .session
        .project()
        .object(board)
        .expect("the board")
        .placement()
        .rotation_euler()
        .z
        .degrees_f64();
    assert!(
        (landed - printed).abs() < 0.002,
        "the release writes the angle the card showed: {printed} against {landed}"
    );
}

#[test]
fn each_of_the_five_gestures_answers_its_key_and_the_bar_shows_only_the_gesture() {
    // U113: the mode is the window's view state, so a key arms it for the whole window and writes no
    // document (X88 adds the shifted pair of the turn). U157: the cell is the gesture's drawing and
    // nothing else — the key is what the hover and the accessible name carry, because a letter in the
    // cell competes with the glyph beside it (ADR 0284).
    let mut harness = Harness::new("frame-mode-keys");
    harness.settle();
    assert_eq!(harness.app.shell.mode, TransformMode::Select, "a window opens in Select");
    let revision = harness.revision();
    for (key, modifiers, mode) in [
        (egui::Key::W, egui::Modifiers::NONE, TransformMode::Move),
        (egui::Key::W, egui::Modifiers::SHIFT, TransformMode::Object),
        (egui::Key::E, egui::Modifiers::NONE, TransformMode::Rotate),
        (egui::Key::E, egui::Modifiers::SHIFT, TransformMode::ObjectRotate),
        (egui::Key::Q, egui::Modifiers::NONE, TransformMode::Select),
    ] {
        harness.press(key, modifiers);
        assert_eq!(harness.app.shell.mode, mode, "`{key:?}` with {modifiers:?} arms {mode:?}");
        assert_eq!(harness.revision(), revision, "a mode key writes no document");
    }
    // The band's cell is the gesture's own drawing: no key is printed in it, and the cell still
    // answers to the name that carries the key, so a screen reader keeps the keymap (U157).
    for mode in TransformMode::ALL {
        let hint = mode_hint(mode, Lang::En);
        let cell = harness
            .faces
            .iter()
            .find(|(_, name, _)| *name == hint)
            .map(|(_, _, rect)| *rect)
            .unwrap_or_else(|| panic!("the bar draws no cell for {mode:?}"));
        let key = mode.key().expect("every mode is bound to a key");
        assert!(
            !harness.drawn_rects.iter().any(|(at, text)| text == key && cell.contains_rect(*at)),
            "the cell of {mode:?} prints no `{key}`: {:?}",
            harness.drawn
        );
    }
}

#[test]
fn each_cell_of_the_bottom_bar_arms_its_gesture() {
    // U153: the five gestures are the bottom bar's, in the row beside the axes picker, so the hand
    // that transforms reaches them without leaving the model. Every cell arms its own mode and
    // writes no document; the picker comes and goes with the two free gestures it reaches.
    let mut harness = Harness::new("frame-mode-cells");
    harness.settle();
    let revision = harness.revision();
    for mode in TransformMode::ALL {
        let cell = harness.mode_cell(mode);
        assert!(
            harness.scene().contains(cell),
            "the cell of {mode:?} stands in the bottom cluster over the scene: {cell:?}"
        );
        harness.click(cell, egui::PointerButton::Primary);
        assert_eq!(harness.app.shell.mode, mode, "the cell arms the gesture it names");
        assert_eq!(harness.revision(), revision, "a mode is view state: no revision, no undo entry");
        assert_eq!(
            harness.drew(Message::Axes.text(Lang::En)),
            matches!(mode, TransformMode::Move | TransformMode::Rotate),
            "the axes picker stands beside the band only for the two free gestures: {:?}",
            harness.drawn
        );
    }
}

#[test]
fn the_shading_cell_opens_the_list_and_a_row_changes_the_views_style() {
    // U155: a fill is one setting with a chosen value, so the bottom bar draws one cell that names
    // the style in force and the five styles wait behind it. A press on the cell opens the list and
    // changes nothing; a press on a row changes the active leaf's style, closes the list and is no
    // pick — a style is frame data, so the document's revision never moves.
    let mut harness = Harness::new("frame-shading-cell");
    harness.settle();
    let lang = Lang::En;
    let revision = harness.revision();
    let selected = harness.selected();
    let style = harness.app.tabs.active().layout().active_style();
    let cell = harness
        .face(ui::display::shading_label(style, lang))
        .unwrap_or_else(|| panic!("the cluster draws no cell for {style:?}: {:?}", harness.faces));
    assert!(harness.scene().contains(cell), "the shading cell stands in the cluster over the scene: {cell:?}");
    assert!(
        !harness.drew(ui::display::shading_label(ui::display::ShadingStyle::Shaded, lang)),
        "the styles that are not in force are nowhere in the row before the list opens: {:?}",
        harness.drawn
    );

    harness.click(cell, egui::PointerButton::Primary);
    assert_eq!(
        harness.app.tabs.active().layout().active_style(),
        style,
        "the press opens the list and changes nothing"
    );
    assert_eq!(harness.revision(), revision, "opening a list is view state");
    // The rows are read the way a person reads them: top to bottom, in the table's order.
    let mut rows: Vec<(egui::Pos2, &str)> = Vec::new();
    for entry in ui::display::ShadingStyle::ALL {
        let label = ui::display::shading_label(entry, lang);
        let at = harness
            .drawn_rects
            .iter()
            .filter(|(_, text)| text == label)
            .min_by(|left, right| left.0.top().total_cmp(&right.0.top()))
            .map(|(rect, _)| rect.center())
            .unwrap_or_else(|| panic!("the list draws no row for {entry:?}: {:?}", harness.drawn));
        rows.push((at, label));
    }
    let mut top_down = rows.clone();
    top_down.sort_by(|left, right| left.0.y.total_cmp(&right.0.y));
    assert_eq!(
        top_down.iter().map(|(_, label)| *label).collect::<Vec<_>>(),
        ui::display::ShadingStyle::ALL.iter().map(|entry| ui::display::shading_label(*entry, lang)).collect::<Vec<_>>(),
        "the list runs in the style table's order"
    );

    let chosen = ui::display::ShadingStyle::ALL
        .iter()
        .copied()
        .find(|entry| *entry != style)
        .expect("the table holds more than one style");
    let row = rows
        .iter()
        .find(|(_, label)| *label == ui::display::shading_label(chosen, lang))
        .map(|(at, _)| *at)
        .expect("the row of the style the test chooses");
    harness.click(row, egui::PointerButton::Primary);
    assert_eq!(harness.app.tabs.active().layout().active_style(), chosen, "the row changes the active leaf's style");
    assert_eq!(harness.revision(), revision, "and writes no document: the style is frame data");
    assert_eq!(
        harness.selected(),
        selected,
        "a press on a row is the list's, never a pick through it: {:?}",
        harness.selected()
    );
    assert!(
        !harness.drew(ui::display::shading_label(
            ui::display::ShadingStyle::ALL[ui::display::ShadingStyle::ALL.len() - 1],
            lang
        )) || chosen == ui::display::ShadingStyle::ALL[ui::display::ShadingStyle::ALL.len() - 1],
        "the choice closes the list: {:?}",
        harness.drawn
    );
    let cell = harness
        .face(ui::display::shading_label(chosen, lang))
        .unwrap_or_else(|| panic!("the cell names the style in force after the choice: {:?}", harness.faces));
    assert!(harness.scene().contains(cell), "and it is still the cluster's own cell: {cell:?}");
    assert!(
        harness.drew(ui::display::shading_caption(chosen, lang)),
        "the cell prints the chosen style's short word: {:?}",
        harness.drawn
    );

    // Clicking away dismisses the list and picks nothing: the press that closes a list is the
    // list's, exactly as the node menu answers one (U92, U155).
    let selected = harness.selected();
    harness.click(cell, egui::PointerButton::Primary);
    assert!(harness.app.shell.cluster.style_open, "the cell opens the list again");
    let away = harness.scene().right_top() + egui::vec2(-40.0, 120.0);
    harness.click(away, egui::PointerButton::Primary);
    assert!(!harness.app.shell.cluster.style_open, "a press on the model closes the list");
    assert_eq!(harness.selected(), selected, "and picks nothing: the dismissal owns the press");
    assert_eq!(harness.app.tabs.active().layout().active_style(), chosen, "no style changed on the way out");
}

#[test]
fn the_tool_card_stays_where_it_opened_so_the_hand_reaches_it() {
    // U115: the card is the only surface that finishes a draft and applies a contour edit, so it has
    // to be reachable. A card anchored to the pointer every frame could never be reached, because the
    // hand that chases it is what moves it: the owner saw exactly that. It opens where the hand was
    // and then stays, and the hand walks onto it.
    let (session, _object) = one_sketch_path();
    let mut harness = Harness::with_session("frame-card-reach", session);
    harness.settle();
    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::Polyline);
    harness.settle();
    let scene = harness.scene();
    harness.click(scene.center() - egui::vec2(120.0, 0.0), egui::PointerButton::Primary);
    harness.click(scene.center() + egui::vec2(120.0, 0.0), egui::PointerButton::Primary);
    let opened = harness.app.tabs.active().tool_card_rect().expect("the draft draws its card");
    let mut at = scene.center() + egui::vec2(120.0, 0.0);
    for _ in 0..16 {
        at += egui::vec2(6.0, 6.0);
        harness.run(vec![egui::Event::PointerMoved(at)]);
        if opened.contains(at) {
            break;
        }
    }
    let now = harness.app.tabs.active().tool_card_rect().expect("the card is still up");
    assert_eq!(now, opened, "the card stays where it opened instead of following the hand");
    let pointer = harness.ctx.input(|input| input.pointer.hover_pos()).expect("the frame has a pointer");
    assert!(now.contains(pointer), "the hand reaches the card it was chasing: {pointer:?} is not in {now:?}");
}

#[test]
fn a_draft_and_a_contour_edit_commit_from_their_tool_card() {
    // U115: the status bar's *Finish*, *Apply*, *Cancel* and the along/free switch are the armed
    // tool's card — the one row that names the tool and holds its two buttons. The card writes
    // nothing itself: it reports the press and the shell runs the path that already owns it.
    let (session, object) = one_sketch_path();
    let mut harness = Harness::with_session("frame-card-commit", session);
    harness.settle();
    let ctx = harness.ctx.clone();

    // A running draft draws one row: its tool's name, no number, the finish pair.
    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::Polyline);
    harness.settle();
    let scene = harness.scene();
    // Two points, so the draft can be finished: the card's check appears only for a draft the commit
    // would accept, which is the draft's own word (ADR 0077).
    harness.click(scene.center() - egui::vec2(120.0, 0.0), egui::PointerButton::Primary);
    harness.click(scene.center() + egui::vec2(120.0, 0.0), egui::PointerButton::Primary);
    let view = harness.app.tabs.active().card_view(ui::language(&harness.ctx)).expect("a running draft draws its card");
    assert!(view.rows.is_empty(), "a draft asks for no number");
    assert_eq!(view.title, Some(Message::ToolPolyline), "the row names the tool");
    assert!(matches!(view.commit, ui::ToolCommit::Pair { .. }), "and holds its two buttons");
    // The cross is the bar's old *Cancel*: the draft is dropped and the document never changed.
    let revision = harness.revision();
    harness.app.tabs.active_mut().apply_tool_outcome(
        &ctx,
        ui::ToolOutcome { action: Some(ui::ToolAction::Cancel), ..ui::ToolOutcome::default() },
    );
    assert!(harness.app.tabs.active().editor.drawing().is_none(), "the card's cross drops the draft");
    assert_eq!(harness.revision(), revision, "and writes nothing");

    // A live contour edit draws its own row: the ring's name, its one switch and the pair.
    {
        let document = harness.app.tabs.active_mut();
        document.editor.select_node(Some(object));
        assert!(
            document.editor.start_contour_edit(document.session.project(), ui::ContourTarget::Path(object)),
            "an open chain is editable"
        );
    }
    let view = harness.app.tabs.active().card_view(ui::language(&harness.ctx)).expect("a contour edit draws its card");
    assert_eq!(view.title, Some(Message::ContourEdit), "the row names the edit");
    let toggle = view.toggle.expect("the corner motion is one switch on the card");
    assert_eq!(toggle.words, Message::FreeMove, "free movement is the default");
    harness
        .app
        .tabs
        .active_mut()
        .apply_tool_outcome(&ctx, ui::ToolOutcome { toggle: true, ..ui::ToolOutcome::default() });
    let view = harness.app.tabs.active().card_view(ui::language(&harness.ctx)).expect("the card stays up");
    assert_eq!(view.toggle.expect("the switch is still there").words, Message::AlongContour, "the press flips it");
    // The check is the edit's one command: it ends the mode and leaves one undo entry.
    harness.app.tabs.active_mut().apply_tool_outcome(
        &ctx,
        ui::ToolOutcome { action: Some(ui::ToolAction::Apply), ..ui::ToolOutcome::default() },
    );
    assert!(harness.app.tabs.active().editor.contour_edit().is_none(), "the check applies and leaves the edit");
    assert!(harness.app.tabs.active().last_error.is_none(), "and the applied working copy is accepted");
}

#[test]
fn the_viewport_menu_arms_a_gesture_and_writes_nothing() {
    // The same four are in the node menu, beside the eye and the padlock: they are view state, so
    // the tab records the wish, the shell takes it after the menus have drawn, and no revision moves.
    let (project, product, panel) = product_with_a_side_panel();
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let mut harness = Harness::with_session("frame-mode-menu", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();

    let at = harness.node_point(panel);
    let revision = harness.revision();
    harness.click(at, egui::PointerButton::Secondary);
    harness.settle();
    let menu = harness.app.tabs.active().menu_rect().expect("a right click opens the node's actions");
    let rotate = TransformMode::Rotate.label(Lang::En);
    let entry = harness
        .drawn_rects
        .iter()
        .find(|(rect, text)| menu.contains_rect(*rect) && text == rotate)
        .map(|(rect, _)| rect.center())
        .unwrap_or_else(|| panic!("the menu offers `{rotate}`: {:?}", harness.drawn));
    harness.click(entry, egui::PointerButton::Primary);
    assert_eq!(harness.app.shell.mode, TransformMode::Rotate, "the menu entry arms the gesture it names");
    assert_eq!(harness.revision(), revision, "and a gesture is view state: no undo entry, no revision");
    assert!(harness.app.tabs.active().menu_rect().is_none(), "the menu closes when an entry runs");
}

#[test]
fn the_furniture_move_takes_a_panel_by_its_body_and_slides_it_its_own_way() {
    // N24: the object move draws no handle. A click anywhere on the board takes it, the pointer
    // carries it with no button held, and the next click puts it down as one undo entry; what it may
    // travel is still the document's answer, so the board never moves across its own faces (ADR 0147).
    let (session, panel) = one_wide_panel();
    let mut harness = Harness::with_session("frame-furniture-panel", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(None);
    harness.settle();

    let cell = harness.mode_cell(TransformMode::Object);
    harness.click(cell, egui::PointerButton::Primary);
    assert_eq!(harness.app.shell.mode, TransformMode::Object, "the bottom bar's cell arms the object move");
    harness.settle();

    let axes = harness.app.tabs.active().session.project().move_axes(&[panel]);
    assert_eq!(axes, [false, false, true], "a board offers its own thickness and nothing else");
    // The middle of the board's face is no handle: the body is what a click takes.
    let body = harness.node_point(panel);
    let revision = harness.revision();
    let before = harness.app.tabs.active().session.project().world_box(panel).expect("the board has a box").0;
    harness.click(body, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().holding_piece(), "a click on the board takes it");
    assert_eq!(harness.selected(), vec![panel], "and the selected piece is what the pointer carries");
    assert_eq!(harness.revision(), revision, "taking a piece writes nothing");

    // The pointer carries it: up and to the side, which the board may only partly obey.
    harness.hover(body + egui::vec2(60.0, -80.0));
    assert_eq!(harness.revision(), revision, "carrying it is a preview, not a revision");
    let carried = harness.app.tabs.active().carried_delta();
    assert!(carried.z > 0.0, "the board rises in its thickness direction: {carried:?}");

    harness.click(body + egui::vec2(60.0, -80.0), egui::PointerButton::Primary);
    assert!(!harness.app.tabs.active().holding_piece(), "the second click puts it down");
    assert_eq!(harness.revision().get(), revision.get() + 1, "one carried piece is one undo entry");
    let after = harness.app.tabs.active().session.project().world_box(panel).expect("a box").0;
    assert!(after.z > before.z, "the board moved along its thickness: {after:?} from {before:?}");
    assert!(
        (after.x - before.x).abs() < 1.0e-6 && (after.y - before.y).abs() < 1.0e-6,
        "and never across its own faces: {after:?} from {before:?}"
    );
}

#[test]
fn a_floor_frame_is_carried_across_the_floor_in_one_gesture() {
    // X74: a frame is not a board. A floor-bound product may travel on both horizontal axes at
    // once, so one diagonal hand move carries it across the floor, and the vertical stays the
    // class's to refuse. The single-axis latch belongs to a panel (N22).
    let (session, frame) = one_floor_frame("10.01.01");
    let mut harness = Harness::with_session("frame-carry-floor", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();

    let project = harness.app.tabs.active().session.project();
    let before = project.world_box(frame).expect("the frame has a box");
    let pivot = project.pivot_world(frame).expect("a pivot");
    let target = pivot + geom::DVec3::new(200.0, 150.0, 0.0);
    let body = piece_middle(&harness, frame);
    let travel =
        gizmo_math::screen_point(harness.camera(), harness.scene(), target).expect("the target is on screen") - body;
    let revision = harness.revision();
    harness.carry(body, travel);

    let after = harness.app.tabs.active().session.project().world_box(frame).expect("a box");
    assert!(
        (after.0.x - before.0.x).abs() > 1.0,
        "the frame crossed the floor in X: {:?} from {:?}",
        after.0,
        before.0
    );
    assert!((after.0.y - before.0.y).abs() > 1.0, "and in Y in the same gesture: {:?} from {:?}", after.0, before.0);
    assert!(
        (after.0.z - before.0.z).abs() < 1.0e-6,
        "while its class kept its height: {:?} from {:?}",
        after.0,
        before.0
    );
    assert_eq!(harness.revision().get(), revision.get() + 1, "one carry is one undo entry");
}

#[test]
fn a_frame_stops_on_the_axis_it_meets_and_slides_on_the_other() {
    // X74: contact is resolved per axis. Two floor frames 100 mm apart: a diagonal carry stops the
    // first frame's face on the second's and keeps carrying it along that face instead of freezing
    // the whole gesture the way a one-axis drag did.
    let (session, mover, neighbour) = two_floor_frames();
    let mut harness = Harness::with_session("frame-carry-slide", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();

    let project = harness.app.tabs.active().session.project();
    let before = project.world_box(mover).expect("the frame has a box");
    let contact = project.world_box(neighbour).expect("the neighbour has a box").0.x;
    let middle = (before.0 + before.1) * 0.5;
    let target = middle + geom::DVec3::new(400.0, 400.0, 0.0);
    let body = piece_middle(&harness, mover);
    let travel =
        gizmo_math::screen_point(harness.camera(), harness.scene(), target).expect("the target is on screen") - body;
    harness.carry(body, travel);

    let after = harness.app.tabs.active().session.project().world_box(mover).expect("a box");
    assert!(
        (after.1.x - contact).abs() < 1.0e-6,
        "the frame's face landed on the neighbour at {contact}: {} ",
        after.1.x
    );
    assert!(
        after.0.y > before.0.y + 1.0,
        "and the same gesture slid it along the face: {:?} from {:?}",
        after.0,
        before.0
    );
    assert!((after.0.z - before.0.z).abs() < 1.0e-6, "while the floor kept its height");
}

#[test]
fn a_frames_class_decides_whether_it_may_be_hung() {
    // The owner's report: changing the class in the inspector seemed to change nothing. The rule
    // is read at the take, so the same node follows its new class on the next take (X74): a floor
    // cabinet may not rise and a wall cabinet may.
    let (session, frame) = one_floor_frame("10.01.01");
    let mut harness = Harness::with_session("frame-carry-class", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();

    let body = piece_middle(&harness, frame);
    let pivot = harness.app.tabs.active().session.project().pivot_world(frame).expect("a pivot");
    let upward = gizmo_math::screen_point(harness.camera(), harness.scene(), pivot + geom::DVec3::new(0.0, 0.0, 300.0))
        .expect("the target is on screen")
        - body;

    harness.click(body, egui::PointerButton::Primary);
    harness.hover(body + upward);
    assert!(harness.app.tabs.active().holding_piece(), "the cabinet is in hand");
    let carried = harness.app.tabs.active().carried_delta();
    assert!(carried.z.abs() < 1.0e-6, "a base cabinet keeps its height: {carried:?}");
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!harness.app.tabs.active().holding_piece(), "Escape puts the cabinet back");

    // The inspector's own command assigns the class: one `node.property.set` on the same node.
    let value = serde_json::to_value(model::PropertyValue::class("10.01.02".parse().expect("a wall cabinet")))
        .expect("the class value");
    harness
        .app
        .tabs
        .active_mut()
        .session
        .dispatch(
            engine::node_cmds::NODE_PROPERTY_SET_ID,
            &serde_json::json!({ "node": frame, "key": model::SYSTEM_CLASS, "value": value }),
        )
        .expect("the class changes");
    harness.settle();

    let body = piece_middle(&harness, frame);
    harness.click(body, egui::PointerButton::Primary);
    harness.hover(body + upward);
    assert!(harness.app.tabs.active().holding_piece(), "the hung cabinet is in hand");
    let carried = harness.app.tabs.active().carried_delta();
    assert!(carried.z > 1.0, "a wall cabinet hangs where the hand puts it: {carried:?}");
    // X75: and it keeps the hand while it rises, because a piece no axis holds back is met on the
    // camera's own plane and that plane is the one it travels in.
    let shown = carried_screen(&harness, pivot);
    assert!((shown - upward).length() < 1.5, "the hung cabinet keeps the hand: {shown:?} vs {upward:?}");
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
}

/// Two floor-bound product frames with no parts, 100 mm apart on X, so a diagonal carry can meet
/// the neighbour on one axis while the other keeps travelling.
fn two_floor_frames() -> (engine::Session, Id, Id) {
    let mm = testkit::millimetres;
    let root = model::Container::new(Id::new(1).expect("an id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let envelope = Envelope::new(mm(600), mm(560), mm(720)).expect("a frame");
    let class: ClassCode = "10.01.01".parse().expect("a base cabinet");
    let mover = project
        .add_product(project.root().id(), "Case", class, envelope.clone(), model::Placement::IDENTITY)
        .expect("the moving frame");
    let beside = model::Placement::IDENTITY.with_translation(mm(700), Length::ZERO, Length::ZERO).expect("a placement");
    let neighbour = project.add_product(project.root().id(), "Next", class, envelope, beside).expect("the neighbour");
    (engine::Session::with_directory(project, testkit::sample_catalog()), mover, neighbour)
}

/// A product frame with no parts, so a press lands on its own envelope.
fn one_floor_frame(code: &str) -> (engine::Session, Id) {
    let mm = testkit::millimetres;
    let root = model::Container::new(Id::new(1).expect("an id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let envelope = Envelope::new(mm(600), mm(560), mm(720)).expect("a frame");
    let class: ClassCode = code.parse().expect("a product class");
    let frame =
        project.add_product(project.root().id(), "Case", class, envelope, model::Placement::IDENTITY).expect("a frame");
    (engine::Session::with_directory(project, testkit::sample_catalog()), frame)
}

#[test]
fn a_piece_in_hand_goes_back_on_escape_and_a_click_that_never_moved_writes_nothing() {
    // The two ways a hold ends without a placement: Escape puts the piece back, and a click that
    // never travelled commits a zero delta, which is no command at all (ADR 0151).
    let (session, panel) = one_wide_panel();
    let mut harness = Harness::with_session("frame-furniture-cancel", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    // The carry is the hand's: the workspace's snaps would catch the piece at round millimetres and
    // the test is about the hand, not about them (U116).
    harness.app.tabs.active_mut().set_snap_kind(SnapKind::Centre, false);
    harness.settle();

    let body = harness.node_point(panel);
    let revision = harness.revision();
    let start = harness.app.tabs.active().session.project().world_box(panel).expect("a box").0;
    harness.click(body, egui::PointerButton::Primary);
    harness.hover(body + egui::vec2(40.0, -90.0));
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!harness.app.tabs.active().holding_piece(), "Escape puts the piece back");
    assert_eq!(harness.revision(), revision, "and writes nothing");
    let restored = harness.app.tabs.active().session.project().world_box(panel).expect("a box").0;
    assert!((restored - start).length() < 1.0e-6, "the board is where it was: {restored:?} from {start:?}");

    // A click that takes the piece and a click that puts it back without travelling: no command.
    harness.click(body, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().holding_piece(), "the board is taken again");
    harness.click(body, egui::PointerButton::Primary);
    assert!(!harness.app.tabs.active().holding_piece(), "and put down without moving");
    assert_eq!(harness.revision(), revision, "a zero move is no undo entry");
}

#[test]
fn the_object_move_answers_the_place_the_board_lands_and_never_inside_its_neighbour() {
    // X72 gave the object move its contact, and X77 makes it a rule about the place the board lands:
    // a drag whose destination is inside the neighbour stops flush on its face, and a drag whose
    // destination is beyond the neighbour carries the board past it and lands in the free place
    // there. What it may not do is come to rest inside. The free move is not measured at all
    // (ADR 0180), so it is not asked here.
    let mode = TransformMode::Object;
    let (ended, low, _high, revisions) = moved_divider(mode, 60.0, "frame-object-flush");
    assert!(
        (ended - low).abs() < 1.0e-6,
        "{mode:?} stops the board flush against the neighbour at {low}: it ends at {ended}"
    );
    assert_eq!(revisions, 1, "{mode:?} costs one undo entry");
    let (ended, low, high, revisions) = moved_divider(mode, 400.0, "frame-carry-beyond");
    assert!(
        ended >= high - 1.0e-6,
        "{mode:?} lands the board in the free place beyond the neighbour at {high}: it ends at {ended} (low {low})"
    );
    assert_eq!(revisions, 1, "{mode:?} costs one undo entry");
}

#[test]
fn the_free_move_carries_the_board_through_its_neighbour() {
    // The free move is the maker's own hand: no snap, no stop and no refusal, so the board goes
    // where the pointer puts it and its write is not turned back (ADR 0180). The drag that would
    // stop the object move flush on the neighbour's face passes it here, and one undo entry is what
    // it costs.
    let (ended, low, _high, revisions) = moved_divider(TransformMode::Move, 60.0, "frame-free-through");
    assert!(ended > low + 1.0, "the free move passes the face the object move stops on ({low}): it ends at {ended}");
    assert_eq!(revisions, 1, "and costs one undo entry");
}

/// Moves the divider of [`divider_beside_a_panel`] `points` along world X and answers the face it
/// ends on, the neighbour's two faces and how many revisions the gesture cost.
///
/// The drag is the same question the two tools are asked with their own gesture: the free move takes
/// the handle and drags it, the object move takes the board by its body and carries it (N24).
fn moved_divider(mode: TransformMode, points: f32, name: &str) -> (f64, f64, f64, u64) {
    let (session, divider, beside) = divider_beside_a_panel();
    let mut harness = Harness::with_session(name, session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(divider));
    harness.app.shell.mode = mode;
    harness.settle();
    let project = harness.app.tabs.active().session.project();
    let axes = project.move_axes(&[divider]);
    assert_eq!(axes, [true, false, false], "a divider crosses the case, so X is the only way it travels");
    let (handle, direction) = handle_point_on(&harness, divider, axes, Some(gizmo_math::Axis::X))
        .expect("the direction X runs in is on screen");
    let revision = harness.revision();
    match mode {
        TransformMode::Object => {
            // Any part of the body takes it; the travel names the axis it may move along.
            let body = harness.node_point(divider);
            harness.carry(body, direction * points);
        }
        _ => {
            harness.drag(handle, direction * points, egui::PointerButton::Primary);
        }
    }
    let project = harness.app.tabs.active().session.project();
    let ended = project.world_box(divider).expect("the divider has a box").1.x;
    let (low, high) = project.world_box(beside).expect("the neighbour has a box");
    (ended, low.x, high.x, harness.revision().get() - revision.get())
}

/// A `3000 x 600 x 720` frame holding a divider and the panel beside it, 50 mm apart.
///
/// The divider is turned a quarter about Y, so its thickness — and with it the only axis the
/// object move offers it — runs along world X and the gap is measured across it (N22).
fn divider_beside_a_panel() -> (engine::Session, Id, Id) {
    let mm = testkit::millimetres;
    let root = model::Container::new(Id::new(1).expect("an id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let class: ClassCode = "10.01.01".parse().expect("a base cabinet");
    let envelope = Envelope::new(mm(3000), mm(600), mm(720)).expect("a frame");
    let frame = project
        .add_product(project.root().id(), "Case", class, envelope, model::Placement::IDENTITY)
        .expect("a product");
    let size = model::PanelNominalSize::new(mm(600), mm(560)).expect("a panel size");
    let quarter = model::EulerAngles { y: units::Degrees::from_millidegrees(90_000), ..model::EulerAngles::default() };
    let turned = model::Placement::IDENTITY
        .with_rotation_euler(quarter)
        .and_then(|placement| placement.with_translation(mm(1000), Length::ZERO, Length::ZERO))
        .expect("a quarter-turned placement");
    let divider = project.add_panel(frame, "Divider", size, None, mm(18), turned).expect("a divider");
    let beside_at = model::Placement::IDENTITY
        .with_translation(mm(1068), Length::ZERO, mm(-600))
        .expect("a placement beside the divider");
    let beside = project.add_panel(frame, "Beside", size, None, mm(18), beside_at).expect("a panel beside the divider");
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    // The product is open, so a click lands on the part and not on the frame around it: the
    // object move takes the piece the click named (N24).
    assert!(session.open_product(frame), "the fixture product opens");
    (session, divider, beside)
}

#[test]
fn a_carried_piece_measures_its_gaps_in_the_scene_and_a_press_over_one_puts_it_down() {
    // N26: a carried piece's two gaps are dimensioned where they are measured, so the object move
    // draws no card at all — the numbers are one field in the middle of each arrow and the words are
    // the inspector's. X66 still holds: a field that sits in the scene covers the very press that
    // puts the piece down, so it takes the keyboard and never the pointer.
    let (session, shelf) = a_raised_shelf();
    let mut harness = Harness::with_session("frame-carry-gaps", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();
    let axes = harness.app.tabs.active().session.project().move_axes(&[shelf]);
    let (_, up) = handle_point_on(&harness, shelf, axes, Some(gizmo_math::Axis::Z))
        .expect("the direction Z runs in is on screen");
    let body = harness.node_point(shelf);

    // The hand travels down, so the gap to the floor is the field beside it.
    harness.click(body, egui::PointerButton::Primary);
    harness.hover(body - up * 10.0);
    assert!(harness.app.tabs.active().holding_piece(), "the shelf is in hand");
    assert!(!harness.app.tabs.active().tool_card_is_up(), "a carried piece draws no card");
    let _chrome = harness.settle();
    let fields: Vec<egui::Rect> = harness.app.tabs.active().distance_plate_rects().into_iter().flatten().collect();
    assert_eq!(fields.len(), 2, "one field per gap, drawn in the scene: {fields:?}");
    // The two rows the inspector used to mirror are gone with the card they belonged to (ADR 0278):
    // the words stayed on the plates that measure the gaps, and the inspector now shows the piece's
    // own live placement instead (U137).
    assert!(!harness.drew(Message::ToolGapLow.text(Lang::En)), "the inspector draws no low-gap row");
    assert!(!harness.drew(Message::ToolGapHigh.text(Lang::En)), "and no high-gap row");

    // The press over a field is the scene's, not the plate's: the piece is put down where the hand
    // holds it, as one undo entry, rather than the number under it being scrubbed.
    let revision = harness.revision();
    harness.click(fields[0].center(), egui::PointerButton::Primary);
    assert!(!harness.app.tabs.active().holding_piece(), "the press over a field puts the piece down");
    assert_eq!(harness.revision().get(), revision.get() + 1, "and commits it as one undo entry");
}

#[test]
fn a_gap_typed_into_a_scene_field_lands_where_it_was_typed_as_one_undo_entry() {
    // The Done of N26: the arrow's own field is the typed path to the gap. A number pins the face
    // against the pointer, the opposite face follows, and the click that puts the piece down is the
    // one command — one undo entry for the whole gesture (ADR 0103).
    let (session, shelf) = a_raised_shelf();
    let mut harness = Harness::with_session("frame-carry-typed-gap", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();
    let start = harness.app.tabs.active().session.project().world_placement(shelf).expect("a world frame");
    let axes = harness.app.tabs.active().session.project().move_axes(&[shelf]);
    let (_, up) = handle_point_on(&harness, shelf, axes, Some(gizmo_math::Axis::Z))
        .expect("the direction Z runs in is on screen");
    let body = harness.node_point(shelf);
    // The document still holds the shelf where it was taken, so a reading of the gap adds the
    // carry's own preview to the stored face (a drag previews and the click commits it).
    let gap = |harness: &Harness| {
        let document = harness.app.tabs.active();
        let stored = document.session.project().world_box(shelf).expect("a box").0.z;
        stored + document.carried_delta().z
    };

    // The hand travels down, so the field that opens is the gap to the floor.
    harness.click(body, egui::PointerButton::Primary);
    harness.hover(body - up * 10.0);
    assert!(harness.app.tabs.active().holding_piece(), "the shelf is in hand");
    let revision = harness.revision();
    type_text(&mut harness, "5");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(
        (gap(&harness) - 5.0).abs() < 1.0,
        "the typed number pinned the face 5 mm off the floor: {}",
        gap(&harness)
    );
    assert_eq!(harness.revision(), revision, "typing writes nothing on its own");

    harness.click(body - up * 10.0, egui::PointerButton::Primary);
    assert!(!harness.app.tabs.active().holding_piece(), "the click puts the piece down");
    assert_eq!(harness.revision().get(), revision.get() + 1, "one carried piece is one undo entry");
    let landed = harness.app.tabs.active().session.project().world_box(shelf).expect("a box").0.z;
    assert!((landed - 5.0).abs() < 1.0, "and the document holds the gap that was typed: {landed}");
    harness.press(egui::Key::Z, egui::Modifiers::CTRL);
    assert_eq!(
        harness.app.tabs.active().session.project().world_placement(shelf),
        Some(start),
        "one undo takes the whole gesture back"
    );
}

/// A cabinet holding one shelf raised 100 mm off its floor: a piece with a gap on both sides.
///
/// The shelf's thickness runs along world Z, so the object move offers it that one axis and both
/// of its gaps have a surface to measure against (N26).
fn a_raised_shelf() -> (engine::Session, Id) {
    let mm = testkit::millimetres;
    let root = model::Container::new(Id::new(1).expect("an id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let envelope = Envelope::new(mm(600), mm(560), mm(720)).expect("a frame");
    let frame = project
        .add_product(project.root().id(), "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, model::Placement::IDENTITY)
        .expect("a product");
    let size = model::PanelNominalSize::new(mm(500), mm(400)).expect("a panel size");
    let raised = model::Placement::IDENTITY.with_translation(mm(50), mm(80), mm(100)).expect("a raised placement");
    let shelf = project.add_panel(frame, "Shelf", size, None, mm(18), raised).expect("a shelf");
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(frame), "the fixture product opens");
    (session, shelf)
}

/// The same cabinet, with the shelf at a placement nothing else on the card prints.
///
/// A test reads a field by the number it paints, so the coordinates are the one thing on the panel
/// that says them (U137).
fn a_shelf_at(x: i64, y: i64, z: i64) -> (engine::Session, Id) {
    let mm = testkit::millimetres;
    let root = model::Container::new(Id::new(1).expect("an id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let envelope = Envelope::new(mm(3000), mm(2000), mm(1500)).expect("a frame");
    let frame = project
        .add_product(project.root().id(), "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, model::Placement::IDENTITY)
        .expect("a product");
    let size = model::PanelNominalSize::new(mm(500), mm(400)).expect("a panel size");
    let placed = model::Placement::IDENTITY.with_translation(mm(x), mm(y), mm(z)).expect("a placement");
    let shelf = project.add_panel(frame, "Shelf", size, None, mm(18), placed).expect("a shelf");
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(frame), "the fixture product opens");
    (session, shelf)
}

#[test]
fn a_carried_piece_shows_its_live_placement_and_the_inspector_keeps_no_gaps() {
    // U137, after the owner's report: moving a board put two gap fields into the inspector, which is
    // useless while the same two numbers are drawn on their own arrows in the scene (ADR 0161), and
    // the coordinates and the angles are what a maker wants to read there. What replaces them is the
    // piece's own placement — and it follows the hand, although the document does not move until the
    // drop, which is why the shell hands the card the placement the drag would write (ADR 0278).
    let (session, shelf) = a_shelf_at(1234, 456, 789);
    let mut harness = Harness::with_session("frame-carry-live", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();
    let axes = harness.app.tabs.active().session.project().move_axes(&[shelf]);
    assert_eq!(axes, [false, false, true], "a board moves in its own thickness direction");
    let (_, up) = handle_point_on(&harness, shelf, axes, Some(gizmo_math::Axis::Z))
        .expect("the direction Z runs in is on screen");
    let body = harness.node_point(shelf);
    // The card draws the placement local to the parent, and this fixture's parents are the identity,
    // so the numbers it prints are the stored translation plus the distance the hand has carried.
    let stored = harness.app.tabs.active().session.project().panel(shelf).expect("the shelf").placement().translation();

    harness.click(body, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().holding_piece(), "the shelf is in hand");
    let chrome = harness.settle();
    let inspector = chrome.panels.right.expect("the inspector is up");
    assert!(harness.prints_whole(inspector, stored.x), "the X field holds the piece's own coordinate");
    assert!(harness.prints_whole(inspector, stored.y), "and so does Y");
    assert!(harness.prints_whole(inspector, stored.z), "and Z");
    assert!(!harness.drew(Message::ToolGapLow.text(Lang::En)), "no low-gap row is mirrored");
    assert!(!harness.drew(Message::ToolGapHigh.text(Lang::En)), "and no high-gap row");

    // Four frames of the carry: the three numbers are the ones the release will write, every frame.
    // The object move lands on the millimetre grid, so the fraction the field rounds away is shown by
    // the last assertion of this test instead of here.
    let mut zs = Vec::new();
    for step in 1..=4 {
        harness.run(vec![egui::Event::PointerMoved(body - up * (10.0 * step as f32))]);
        let live = stored + harness.app.tabs.active().carried_delta();
        assert!(
            harness.prints_whole(inspector, live.z),
            "frame {step}: the Z field says {} while the piece is at {:.3}",
            live.z.round(),
            live.z
        );
        assert!(harness.prints_whole(inspector, stored.x), "frame {step}: X did not move, and the field says so");
        assert!(harness.prints_whole(inspector, stored.y), "frame {step}: nor did Y");
        zs.push(live.z.round());
    }
    assert!(zs.windows(2).any(|pair| pair[0] != pair[1]), "the numbers follow the hand: {zs:?}");

    // The drop writes what the card showed, and the card then reads the document again.
    harness.click(body - up * 40.0, egui::PointerButton::Primary);
    assert!(!harness.app.tabs.active().holding_piece(), "the press puts the piece down");
    let chrome = harness.settle();
    let inspector = chrome.panels.right.expect("the inspector is up");
    let landed = harness.app.tabs.active().session.project().panel(shelf).expect("the shelf").placement().translation();
    assert!(
        (landed.z - *zs.last().expect("four frames")).abs() < 1.0,
        "the document holds the number the card showed: {landed:?} after {zs:?}"
    );

    // One point of a scrub is one millimetre, and the field prints whole millimetres (U137): the
    // shortest drag a window registers is seven points, and the point after it adds exactly one.
    let x_text = format!("{}", landed.x.round() as i64);
    let field = harness.field_at(inspector, &x_text).expect("the X field prints the piece's X");
    harness.press_at(field, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(field + egui::vec2(7.0, 0.0))]);
    harness.run(vec![egui::Event::PointerMoved(field + egui::vec2(8.0, 0.0))]);
    harness.release_at(field + egui::vec2(8.0, 0.0), egui::PointerButton::Primary);
    let chrome = harness.settle();
    let inspector = chrome.panels.right.expect("the inspector is up");
    let scrubbed =
        harness.app.tabs.active().session.project().panel(shelf).expect("the shelf").placement().translation();
    assert!(
        (scrubbed.x - (landed.x + 8.0)).abs() < 0.001,
        "eight points of the drag are eight millimetres: {:.3} from {:.3}",
        scrubbed.x,
        landed.x
    );
    assert_eq!(scrubbed.y, landed.y, "and the other fields are untouched");
    assert!(harness.prints_whole(inspector, scrubbed.x), "the field prints whole millimetres: {scrubbed:?}");

    // Whole millimetres is what the field reads, and the document keeps what it measured: a place the
    // document holds as a fraction — a typed 12.5, an imported board — prints as the millimetre it
    // rounds to, and no field shows a thousandth (U137, ADR 0278).
    let fraction = model::Placement::new(
        geom::DVec3::new(scrubbed.x + 0.4, scrubbed.y, scrubbed.z),
        model::Placement::IDENTITY.rotation(),
    )
    .expect("a placement");
    harness
        .app
        .tabs
        .active_mut()
        .session
        .dispatch(
            engine::node_cmds::NODE_PLACEMENT_SET_ID,
            &serde_json::json!({ "node": shelf, "placement": fraction, "unmeasured": false }),
        )
        .expect("the placement writes");
    let chrome = harness.settle();
    let inspector = chrome.panels.right.expect("the inspector is up");
    assert!(
        harness.prints_whole(inspector, fraction.translation().x),
        "the field prints the millimetre a fractional place rounds to: {}",
        fraction.translation().x
    );
    assert!(!harness.drew(&format!("{:.1}", fraction.translation().x)), "and never the fraction beside it");
}

#[test]
fn a_sideways_hand_never_carries_a_piece_away() {
    // The defect a maker reported: the panel ran away from the cursor. The distance was the ray's
    // projection onto the axis line, and a pointer that strayed sideways from that line met it at an
    // arbitrary place. A carry is measured by the hand's own travel along the axis, so a move across
    // it is no move at all (N25).
    let (session, divider, _beside) = divider_beside_a_panel();
    let mut harness = Harness::with_session("frame-carry-sideways", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();
    let axes = harness.app.tabs.active().session.project().move_axes(&[divider]);
    assert_eq!(axes, [true, false, false], "the divider crosses the case, so X is the only way it travels");
    let (_, along) = handle_point_on(&harness, divider, axes, Some(gizmo_math::Axis::X))
        .expect("the direction X runs in is on screen");
    let across = egui::vec2(-along.y, along.x);
    let body = harness.node_point(divider);

    harness.click(body, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().holding_piece(), "the divider is in hand");
    // Away from the neighbour, so the rule does not clamp either measurement.
    harness.hover(body - along * 40.0);
    let carried = harness.app.tabs.active().carried_delta();
    assert!(carried.length() > 0.0, "the hand along the axis carried it: {carried:?}");

    for step in [40.0_f32, 120.0, 240.0] {
        harness.hover(body - along * 40.0 + across * step);
        let sideways = harness.app.tabs.active().carried_delta();
        assert!(
            (sideways - carried).length() < 1.0,
            "a hand {step} points across the axis moves nothing: {sideways:?} from {carried:?}"
        );
    }
}

#[test]
fn a_carried_piece_keeps_the_hand_through_a_long_move_and_a_zoom() {
    // X65, in perspective: the scale of the axis changes as the piece travels (a perspective camera)
    // and again when the view is zoomed, so the hand's travel is integrated frame by frame. A piece
    // measured against one anchor held for the whole carry lags behind the hand and looks like it
    // ran away as soon as the camera moves.
    let (project, product, panel) = product_with_a_side_panel();
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let mut harness = Harness::with_session("frame-carry-perspective", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    // The carry is the hand's: the workspace's snaps would catch the piece at round millimetres and
    // the test is about the hand, not about them (U116).
    harness.app.tabs.active_mut().set_snap_kind(SnapKind::Centre, false);
    harness.settle();

    let body = harness.node_point(panel);
    let piece = |harness: &Harness| {
        let project = harness.app.tabs.active().session.project();
        let moved = project.pivot_world(panel).expect("a pivot") + harness.app.tabs.active().carried_delta();
        gizmo_math::screen_point(harness.camera(), harness.scene(), moved).expect("the piece is on screen")
    };
    harness.click(body, egui::PointerButton::Primary);
    let start = piece(&harness);
    let mut fingers = Vec::new();
    for step in 1..=3 {
        let at = body - egui::vec2(0.0, 40.0 * step as f32);
        harness.hover(at);
        fingers.push((at, piece(&harness)));
    }
    for (index, (at, moved)) in fingers.iter().enumerate() {
        let hand = (at.y - body.y).abs();
        let travelled = (moved.y - start.y).abs();
        assert!(
            (travelled - hand).abs() < hand * 0.2,
            "step {}: the hand moved {hand} pt and the piece {travelled} pt",
            index + 1
        );
    }

    // A zoom under the carry is the eye's and not the hand's: the wheel zooms towards the pointer, the
    // piece keeps its millimetres, and the pointer is what comes back to it (X67, ADR 0156).
    let at = fingers.last().expect("three steps").0;
    let carried = harness.app.tabs.active().carried_delta();
    let wheel = |points: f32| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, points),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    };
    for _ in 0..2 {
        harness.run(vec![egui::Event::PointerMoved(at), wheel(-80.0)]);
        harness.settle();
    }
    assert_eq!(harness.app.tabs.active().carried_delta(), carried, "a zoom carries nothing");
    // The wheel smooths itself over a few frames; then the carry puts its hand back on the piece and
    // the mouse carries it again from there.
    for _ in 0..16 {
        harness.run(Vec::new());
    }
    assert_eq!(harness.app.tabs.active().carried_delta(), carried, "and the piece still stands where it was");
    let hand = harness.app.tabs.active().carry_hand().expect("the carry has its own hand after a zoom");
    let back = hand - piece_middle(&harness, panel);
    assert!(back.length() < 3.0, "the hand is back in the middle of the board: {back:?}");

    let before = harness.app.tabs.active().carried_delta();
    harness.hover(at - egui::vec2(0.0, 40.0));
    assert!(
        (harness.app.tabs.active().carried_delta() - before).length() > 1.0,
        "after the zoom the mouse carries the piece again from the hand"
    );
}

/// The wheel event a mouse sends: one notch is [`WHEEL_NOTCH_POINTS`] points.
fn wheel(points: f32) -> egui::Event {
    egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, points),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    }
}

#[test]
fn the_wheel_brings_a_camera_left_a_kilometre_back_to_the_model() {
    // X120, the owner's report: from a kilometre the wheel moved the camera by a share of a
    // kilometre — a millimetre on screen — so coming back to a wardrobe took thirty notches and read
    // as movement by micrometres. The step now takes a share of the gap to the scene's own frame.
    let (session, panel) = one_wide_panel();
    let mut harness = Harness::with_session("frame-wheel-far", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    // The pointer sits on the model, which is the middle of the view and where the anchor of a zoom
    // under it is: the wheel keeps what is under the pointer, so a pointer beside the model would
    // rightly carry the view after itself.
    harness.hover(harness.node_point(panel));

    // Wind out to the distance cap: a kilometre from a two metre board, which is where the report
    // left the camera.
    harness.run(vec![wheel(-(WHEEL_NOTCH_POINTS as f32) * 25.0)]);
    harness.settle();
    let far = harness.camera();
    assert!(
        (far.distance() - scene::MAX_DISTANCE_MM).abs() < 1.0e-6,
        "the wheel stops at the cap, a kilometre out: {}",
        far.distance()
    );

    let fit = home_camera(harness.app.tabs.active().scene_bounds()).expect("the scene fits a camera");
    let mut notches = 0;
    while notches < 20 && harness.camera().visible_height() > fit.visible_height() * 1.05 {
        harness.run(vec![wheel(WHEEL_NOTCH_POINTS as f32)]);
        // One event is one notch, and `egui` spreads it over the frames after it: the test delivers
        // a whole notch before it counts one.
        for _ in 0..12 {
            harness.frame();
        }
        notches += 1;
    }
    // The gap from the cap to the scene's own frame is `ln(828427 / 3125)` — 5.6 — and a notch takes
    // half of what is left, so six notches close it and the seventh is the frame the first event
    // lands on. Thirty notches were the old answer and are the defect the report names.
    assert!(notches <= 8, "the model comes back in a handful of notches, not {notches}");
    assert!(
        harness.camera().visible_height() <= fit.visible_height() * 1.05,
        "and it fills the frame: {} against {}",
        harness.camera().visible_height(),
        fit.visible_height()
    );
}

#[test]
fn a_piece_in_hand_blocks_no_view_and_the_view_moves_no_piece() {
    // N25, X67: the hold owns no button, so nothing about it may own the viewport. The camera keeps
    // orbiting, panning and zooming under a piece in hand — and none of that moves the piece: a view
    // gesture writes nothing, and the pointer is what comes back to the piece afterwards (ADR 0156).
    let (session, panel) = one_wide_panel();
    let mut harness = Harness::with_session("frame-furniture-view", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    // The carry is the hand's: the workspace's snaps would catch the piece at round millimetres and
    // the test is about the hand, not about them (U116).
    harness.app.tabs.active_mut().set_snap_kind(SnapKind::Centre, false);
    harness.settle();

    let body = harness.node_point(panel);
    harness.click(body, egui::PointerButton::Primary);
    // The pointer carries the piece, so every move of the test's pointer is a move of the piece: the
    // camera gestures below start from where the hand already is.
    let at = body + egui::vec2(50.0, -70.0);
    harness.hover(at);
    assert!(harness.app.tabs.active().holding_piece(), "the board is in hand");
    let carried = harness.app.tabs.active().carried_delta();
    assert!(carried.z > 0.0, "the pointer carried it along its thickness: {carried:?}");
    let placed = harness.app.tabs.active().session.project().world_placement(panel).expect("a world frame");

    // Orbit: the camera moves, the piece does not.
    let camera = harness.camera();
    let orbit = egui::vec2(60.0, 25.0);
    harness.drag(at, orbit, egui::PointerButton::Middle);
    assert_ne!(harness.camera(), camera, "the camera orbits under a piece in hand");
    let kept = harness.app.tabs.active().carried_delta();
    assert!((kept - carried).length() < 1.0e-3, "and the piece is not dragged along: {kept:?} from {carried:?}");
    assert!(harness.app.tabs.active().holding_piece(), "the piece is still in hand after the orbit");

    // Zoom: the same answer for the wheel.
    let camera = harness.camera();
    let wheel = |points: f32| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, points),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    };
    // The wheel goes through the scene, so the pointer stays clear of the card the carry draws.
    let wheel_at = at + orbit + egui::vec2(60.0, 40.0);
    harness.run(vec![egui::Event::PointerMoved(wheel_at), wheel(-40.0)]);
    harness.settle();
    assert_ne!(harness.camera(), camera, "the wheel zooms under a piece in hand");
    let kept = harness.app.tabs.active().carried_delta();
    assert!((kept - carried).length() < 1.0e-3, "and the piece keeps its distance: {kept:?}");
    assert_eq!(
        harness.app.tabs.active().session.project().world_placement(panel),
        Some(placed),
        "no view gesture moved the board in the room"
    );

    // The gesture is over — the wheel smooths itself out over a few frames — so the carry's hand
    // comes back to the piece instead of the piece to it.
    for _ in 0..12 {
        harness.run(Vec::new());
    }
    let hand = harness.app.tabs.active().carry_hand().expect("the carry has its own hand after a gesture");
    let back = hand - piece_middle(&harness, panel);
    assert!(back.length() < 3.0, "the hand is back on the piece: {back:?}");
    assert!((harness.app.tabs.active().carried_delta() - carried).length() < 1.0e-3, "and the piece has not moved");

    // The click that puts it down commits the distance the hand added, and only that.
    let revision = harness.revision();
    harness.click(hand, egui::PointerButton::Primary);
    assert!(!harness.app.tabs.active().holding_piece(), "the click puts it down");
    assert_eq!(harness.revision().get(), revision.get() + 1, "one carried piece is one undo entry");
}

#[test]
fn a_tool_or_a_command_under_the_hand_puts_the_piece_back() {
    // N25: a hold is not a mode. A tool that takes the pointer, or a command that lands under the
    // hand, ends it and writes nothing — the same answer Escape gives.
    let (session, panel) = one_wide_panel();
    let mut harness = Harness::with_session("frame-furniture-not-a-mode", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();
    let body = harness.node_point(panel);
    let revision = harness.revision();

    // The ruler takes the pointer, so the piece goes back.
    harness.click(body, egui::PointerButton::Primary);
    harness.hover(body + egui::vec2(40.0, -60.0));
    assert!(harness.app.tabs.active().holding_piece());
    harness.press(egui::Key::M, egui::Modifiers::NONE);
    assert!(!harness.app.tabs.active().holding_piece(), "the ruler puts the piece back");
    assert_eq!(harness.revision(), revision, "and writes nothing");
    harness.press(egui::Key::M, egui::Modifiers::NONE);

    // A command under the hand does the same: the document the rule was read from is gone. One piece
    // is put down first, so the undo has a placement to take back.
    harness.carry(body, egui::vec2(40.0, -60.0));
    let placed = harness.revision();
    assert_eq!(placed.get(), revision.get() + 1, "the first piece landed");
    let at = harness.node_point(panel);
    harness.click(at, egui::PointerButton::Primary);
    harness.hover(at + egui::vec2(40.0, -60.0));
    assert!(harness.app.tabs.active().holding_piece(), "the board is in hand again");
    harness.press(egui::Key::Z, egui::Modifiers::CTRL);
    assert!(!harness.app.tabs.active().holding_piece(), "an undo puts the piece back");
    assert!(harness.revision() != placed, "and the undo is the one the key asked for");
}

#[test]
fn each_tab_keeps_its_own_open_product() {
    // Openness is session view state (ADR 0098), and a tab owns its session: a new tab starts with
    // every product closed, and the first tab still works in the frame it opened.
    // Openness is session view state (ADR 0098), and a tab owns its session: a new tab starts with
    // every product closed, and the first tab still works in the frame it opened.
    let mut harness = Harness::new("frame-product-tabs");
    harness.settle();
    let first_tab = harness.app.tabs.active_id();
    let draft = ui::product_card::ProductDraft {
        envelope: Envelope::new(testkit::millimetres(600), testkit::millimetres(560), testkit::millimetres(720))
            .expect("a valid box"),
        class: ClassCode::GENERAL_PRODUCT,
    };
    harness.app.tabs.active_mut().create_product(draft, Lang::En).expect("create the frame");
    let first = harness.app.tabs.active().session.active_product().expect("the first tab works in it");

    harness.app.new_tab().expect("a new tab");
    let second_tab = harness.app.tabs.active_id();
    assert_ne!(first_tab, second_tab);
    assert_eq!(harness.app.tabs.active().session.active_product(), None, "a new tab opens no product");

    assert!(harness.app.tabs.activate(first_tab));
    assert_eq!(harness.app.tabs.active().session.active_product(), Some(first), "the first tab kept it");
    assert!(harness.app.tabs.activate(second_tab));
    assert_eq!(harness.app.tabs.active().session.active_product(), None);
}

#[test]
fn the_product_card_creates_a_frame_that_is_open_and_receives_the_next_part() {
    let mut harness = Harness::new("frame-product-card");
    harness.settle();
    let before = harness.revision();
    harness.app.product_card.start();
    harness.settle();
    assert!(harness.app.product_card.is_open(), "the card is up");

    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    let document = harness.app.tabs.active();
    let product = document.session.active_product().expect("the card created a frame and opened it");
    assert!(document.session.project().container(product).is_some_and(|product| product.is_product()));
    assert_eq!(harness.revision().get(), before.get() + 1, "a frame is one command");
    assert!(!harness.app.product_card.is_open(), "the confirmed card closed");
    assert_eq!(
        document.editor.creation_target(document.session.project()),
        product,
        "the next part lands inside the new frame"
    );
}

#[test]
fn the_contour_cell_cuts_a_panel_to_the_ring_the_pointer_drew() {
    // One cell, one gesture, one part: *Panel from contour* arms the free-outline tool and the close
    // is the one command that cuts the board, so no path object is left beside it (ADR 0114).
    let mut harness = Harness::new("frame-contour-panel");
    harness.settle();
    let draft = ui::product_card::ProductDraft {
        envelope: Envelope::new(testkit::millimetres(600), testkit::millimetres(560), testkit::millimetres(720))
            .expect("a valid box"),
        class: ClassCode::GENERAL_PRODUCT,
    };
    harness.app.tabs.active_mut().create_product(draft, Lang::En).expect("create the frame");
    let product = harness.app.tabs.active().session.active_product().expect("the frame is open");
    let before = harness.revision();

    // The cell lives on the Furniture tab, and a fresh workspace opens another one.
    if let Some(tab) = ui::toolbars::spec::tab("furniture") {
        harness.app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    harness.settle();
    let hint = Message::PanelContourDraw.with(Lang::En, [Message::ToolContourPanel.text(Lang::En)]);
    let cell = harness.face(&hint).expect("the contour cell is on the strip");
    harness.click(cell, egui::PointerButton::Primary);
    assert_eq!(
        harness.app.tabs.active().editor.drawing_intent(),
        ui::DrawIntent::Panel,
        "the cell arms a draft that becomes a board, not a path"
    );

    // Three clicks on the work plane, then the one *Close* every surface shares.
    let centre = harness.scene().center();
    for corner in [egui::vec2(-160.0, -90.0), egui::vec2(160.0, -90.0), egui::vec2(0.0, 140.0)] {
        harness.click(centre + corner, egui::PointerButton::Primary);
    }
    harness.app.tabs.active_mut().close_draft(Lang::En).expect("the ring closes into a panel");
    assert!(harness.app.tabs.active().editor.drawing().is_none(), "the tool ends with the panel");

    let document = harness.app.tabs.active();
    let project = document.session.project();
    let children = project.container(product).expect("the product is a container").children();
    assert_eq!(children.len(), 1, "the gesture wrote one node and left no path beside it: {children:?}");
    let panel = children.first().and_then(|node| node.as_panel()).expect("the node the ring cut is a panel");
    assert!(panel.is_contour(), "the panel's outline is the drawn ring, not the rectangle around it");
    let ring = panel.outline_contour().expect("a contour panel stores its ring");
    assert_eq!(ring.segments().count(), 3, "three clicks enclose a triangle");
    assert_eq!(harness.revision().get(), before.get() + 1, "the board is one command after the frame");
    assert_eq!(document.editor.selected_node(), Some(panel.id()), "the new board is selected");
}

/// Every panel in `children`, depth first, for a test that names one instead of an id.
fn collect_panels<'a>(children: &'a [model::Node], panels: &mut Vec<&'a model::Panel>) {
    for child in children {
        match child {
            model::Node::Panel(panel) => panels.push(panel),
            model::Node::Container(container) => collect_panels(container.children(), panels),
            model::Node::Object(_)
            | model::Node::Camera(_)
            | model::Node::Light(_)
            | model::Node::Instance(_)
            | model::Node::Drilling(_) => {}
        }
    }
}

/// A product of 600 x 560 x 720 mm holding one 500 x 400 mm side panel, and both ids.
/// The middle of a piece's world box, in the points the viewport draws it at.
/// The screen point on one top edge of a node's world box, where an open frame's own line is.
///
/// X162: an open frame is transparent for picking, so a test that takes it by the body of the box
/// must click one of its drawn edges instead of its middle.
fn frame_edge_point(harness: &Harness, node: Id) -> egui::Pos2 {
    let document = harness.app.tabs.active();
    let (low, high) = document.session.project().world_box(node).expect("the node has a box");
    let point = geom::DVec3::new((low.x + high.x) * 0.5, low.y, high.z);
    let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
    gizmo_math::screen_point(document.camera(), rect, point).expect("the frame's edge is on screen")
}

fn piece_middle(harness: &Harness, node: Id) -> egui::Pos2 {
    let project = harness.app.tabs.active().session.project();
    let (low, high) = project.world_box(node).expect("the piece has a box");
    let moved = (low + high) * 0.5 + harness.app.tabs.active().carried_delta();
    gizmo_math::screen_point(harness.camera(), harness.scene(), moved).expect("the piece is on screen")
}

fn product_with_a_side_panel() -> (model::Project, Id, Id) {
    let mm = testkit::millimetres;
    let root = model::Container::new(Id::new(1).expect("an id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let envelope = Envelope::new(mm(600), mm(560), mm(720)).expect("a box");
    let product = project
        .add_product(project.root().id(), "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, model::Placement::IDENTITY)
        .expect("a product");
    let size = model::PanelNominalSize::new(mm(500), mm(400)).expect("a panel size");
    let panel = project
        .add_panel(product, "Side", size, None, mm(18), model::Placement::IDENTITY)
        .expect("a part inside the product");
    (project, product, panel)
}

#[test]
fn a_click_inside_an_open_product_selects_the_part_under_the_pointer() {
    // X38: the tree selected the part and the viewport selected the whole product, because the
    // product's openness is the session's view state and the pick rule read only the editor's open
    // set. Once a level is open, a click has to reach the part the pointer is on.
    let (project, product, panel) = product_with_a_side_panel();
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let mut harness = Harness::with_session("frame-open-product-pick", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();

    let at = {
        let document = harness.app.tabs.active_mut();
        let world = document.session.project().world_placement(panel).expect("a part has a placement");
        let thickness = document
            .session
            .project()
            .panel(panel)
            .map(|panel| panel.last_known_thickness().millimetres_f64())
            .expect("the part is a panel");
        let centre = world.transform_point(geom::DVec3::new(250.0, 200.0, thickness * 0.5));
        let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
        let at = gizmo_math::screen_point(document.camera(), rect, centre).expect("the part is on screen");
        assert!(rect.contains(at), "the press lands on the scene: {at:?} in {rect:?}");
        at
    };
    harness.click(at, egui::PointerButton::Primary);

    assert_eq!(harness.selected(), vec![panel], "a click lands on the part, not on the product around it");
    assert!(
        harness.drawn.iter().any(|line| line.contains("Side") && line.contains("Panel")),
        "the status bar names the part: {:?}",
        harness.drawn
    );
}

#[test]
fn a_post_created_by_its_type_is_picked_where_its_board_stands() {
    // U139: the typed post stores an identity placement and its stance stands the board, so the
    // world box, the drawable and the pick agree and a click on the board selects it.
    let mm = testkit::millimetres;
    let root = model::Container::new(Id::new(1).expect("an id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let envelope = Envelope::new(mm(800), mm(600), mm(800)).expect("a box");
    let product = project
        .add_product(project.root().id(), "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, model::Placement::IDENTITY)
        .expect("a product");
    let size = model::PanelNominalSize::new(mm(600), mm(400)).expect("a panel size");
    let placement =
        model::Placement::new(geom::DVec3::new(100.0, 100.0, 100.0), geom::DQuat::IDENTITY).expect("a placement");
    let post = project
        .add_panel_of_kind(product, "Post", size, None, mm(18), placement, model::PanelType::Post)
        .expect("a post inside the product");
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let mut harness = Harness::with_session("frame-post-pick", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();

    let at = {
        let document = harness.app.tabs.active_mut();
        let world = document.session.project().world_placement(post).expect("a post has a frame");
        let (low, high) = document.session.project().world_box(post).expect("a post has a box");
        let centre = (low + high) * 0.5;
        assert!(
            world.transform_point(geom::DVec3::new(0.0, 0.0, 0.0)).distance(centre) > 0.0,
            "the frame is not a point"
        );
        let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
        let at = gizmo_math::screen_point(document.camera(), rect, centre).expect("the post is on screen");
        assert!(rect.contains(at), "the press lands on the scene: {at:?} in {rect:?}");
        at
    };
    harness.click(at, egui::PointerButton::Primary);

    assert_eq!(harness.selected(), vec![post], "a click lands on the upright board");
    let panel = harness.app.tabs.active().session.project().panel(post).expect("the post");
    assert_eq!(panel.kind(), model::PanelType::Post, "the board kept its type");
    assert_eq!(panel.placement().rotation(), geom::DQuat::IDENTITY, "and its placement reads zero");
}

#[test]
fn a_right_click_opens_the_actions_of_the_panel_under_the_pointer_and_writes_nothing() {
    // U92: the tree row menu was the only context menu in the program, so the actions of the piece
    // under the hand were three clicks away. A right click over the scene now opens the same list,
    // and the right *drag* stays the camera pan it already was.
    let (project, product, panel) = product_with_a_side_panel();
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let mut harness = Harness::with_session("frame-context-menu", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();

    let at = harness.node_point(panel);
    let revision = harness.revision();
    let selected = harness.selected();
    harness.click(at, egui::PointerButton::Secondary);

    let scene = harness.scene();
    let menu = harness.app.tabs.active().menu_rect().expect("a right click opens the actions under it");
    assert!(menu.width() > 0.0 && menu.height() > 0.0, "the menu took a rectangle: {menu:?}");
    assert!(scene.contains_rect(menu), "and it hangs over the scene it was opened on");
    let (first, label) = harness.first_text_in(menu).expect("the menu drew its entries");
    assert_eq!(label, Message::TreeHide.text(Lang::En), "the first entry of a panel is its eye");
    assert_eq!(harness.revision(), revision, "opening a menu writes no document");
    assert_eq!(harness.selected(), selected, "and the selection is untouched: the menu acts on what it names");

    // The entry under the pointer runs: hiding is view state, so it closes the menu and moves no
    // revision either. The press is chrome, so nothing behind the menu is picked.
    harness.click(first, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().menu_rect().is_none(), "choosing an entry closes the menu");
    assert!(harness.app.tabs.active().editor.flags().is_hidden(panel), "the eye hid the panel");
    assert_eq!(harness.revision(), revision, "a view entry writes no document");

    // A right drag is the pan the viewport already owned, so it opens nothing.
    let camera = harness.camera();
    let centre = harness.scene().center();
    harness.drag(centre, egui::vec2(60.0, 30.0), egui::PointerButton::Secondary);
    assert_ne!(harness.camera(), camera, "a right drag still pans the view");
    assert!(harness.app.tabs.active().menu_rect().is_none(), "and opens no menu on the way");
}

#[test]
fn a_group_and_empty_space_each_open_the_list_they_own() {
    // The same right click answers with what the pointer names: a closed group offers the view
    // entries and its structural edits, and a corner of the scene offers the one document action.
    let mut harness = Harness::new("frame-context-menu-groups");
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();

    let (group, part) = {
        let project = harness.app.tabs.active().session.project();
        let mut panels = Vec::new();
        collect_panels(project.root().children(), &mut panels);
        let part = panels
            .iter()
            .find(|panel| panel.name() == "Loose shelf")
            .map(|panel| panel.id())
            .expect("the sample shelf");
        let group = project.parent_of(part).expect("the shelf sits in the group");
        (group, part)
    };
    let at = harness.node_point(part);
    harness.click(at, egui::PointerButton::Secondary);
    let menu = harness.app.tabs.active().menu_rect().expect("a closed group opens its own actions");
    assert_eq!(
        harness.first_text_in(menu).map(|(_, text)| text),
        Some(Message::TreeHide.text(Lang::En).to_owned()),
        "the group's menu is a node's menu too"
    );
    for label in [Message::TreeAddChild, Message::CmdUngroup, Message::CmdDelete] {
        assert!(
            harness.drawn_rects.iter().any(|(rect, text)| menu.contains_rect(*rect) && *text == label.text(Lang::En)),
            "the group owns `{}`: {:?}",
            label.text(Lang::En),
            harness.drawn
        );
    }
    assert!(harness.app.tabs.active().session.project().contains_node(group), "the menu only read the tree");
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().menu_rect().is_none(), "Escape closes it");

    // Nothing is drawn at the middle of the scene once the group is hidden, so the menu there is
    // the document's: it offers *Show all* and nothing that would delete a node the pointer does
    // not name. The entry then brings the model back, which is the reason the entry exists.
    harness.app.tabs.active_mut().editor.set_hidden(group, true);
    harness.settle();
    let at = harness.scene().center();
    let revision = harness.revision();
    harness.click(at, egui::PointerButton::Secondary);
    let menu = harness.app.tabs.active().menu_rect().expect("empty space opens the document action");
    assert_eq!(
        harness.first_text_in(menu).map(|(_, text)| text),
        Some(Message::TreeShowAll.text(Lang::En).to_owned()),
        "empty space owns one entry: {menu:?}"
    );
    assert!(
        !harness
            .drawn_rects
            .iter()
            .any(|(rect, text)| menu.contains_rect(*rect) && *text == Message::CmdDelete.text(Lang::En)),
        "and nothing destructive"
    );
    assert_eq!(harness.revision(), revision, "no menu writes a document");
}

#[test]
fn an_open_level_brackets_its_eight_corners_and_a_closed_one_draws_none() {
    // U89: over the scene an open level and a closed one look identical, so the level the next
    // click works in draws a bracket on each corner of its box, and only while it is open.
    use model::{NodeQuery, StructuralKind};

    let mut harness = Harness::new("frame-open-brackets");
    harness.settle();
    assert!(harness.app.tabs.active().brackets.is_empty(), "nothing is open, so nothing is bracketed");

    let group = {
        let project = harness.app.tabs.active().session.project();
        project
            .query(&NodeQuery::any().with_kind(StructuralKind::Container))
            .into_iter()
            .find(|id| project.container(*id).is_some_and(|container| container.name() == "Loose parts"))
            .expect("the sample has a group")
    };
    let revision = harness.revision();
    let document = harness.app.tabs.active_mut();
    document.editor.enter_viewport_level(&mut document.session, Some(group));
    harness.settle();

    let document = harness.app.tabs.active();
    assert_eq!(document.session.project().revision(), revision, "opening a level writes no document");
    assert_eq!(document.brackets.len(), 8, "one bracket per corner of the open level");
    let scene = harness.scene();
    for bracket in &document.brackets {
        assert!(scene.contains(bracket.corner), "the bracket of an open level is in the picture: {:?}", bracket.corner);
        assert!((6.0..=18.0).contains(&bracket.length), "an arm stays between 6 and 18 points");
    }

    // Closing the same level takes the brackets with it, on the next frame, still without a write.
    let document = harness.app.tabs.active_mut();
    document.editor.exit_level(&mut document.session);
    harness.settle();
    let document = harness.app.tabs.active();
    assert!(document.brackets.is_empty(), "a closed level draws no bracket");
    assert_eq!(document.session.project().revision(), revision, "and closing writes no document either");

    // A product is opened by the session rather than by the open set, and brackets its envelope.
    let (project, product, _panel) = product_with_a_side_panel();
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let mut harness = Harness::with_session("frame-open-product-brackets", session);
    harness.settle();
    assert_eq!(harness.app.tabs.active().brackets.len(), 8, "the open product brackets its authored box");

    let document = harness.app.tabs.active_mut();
    document.editor.close_product(&mut document.session);
    harness.settle();
    assert!(harness.app.tabs.active().brackets.is_empty(), "a closed product draws no bracket");
}

#[test]
fn the_drawn_frame_lands_as_one_product_of_exactly_the_ghost_size() {
    // The frame is created and edited like a box (ADR 0101, N19): the frame cell arms the sketch's
    // rectangle, the figure is the reserved space's base, and the height pull dispatches
    // `product.create` instead of a body's extrude.
    let mut harness = Harness::new("frame-drawn-product");
    harness.settle();
    let before = harness.revision();
    let mm = testkit::millimetres;
    {
        let document = harness.app.tabs.active_mut();
        document.editor.start_product_box_drawing(DrawTool::Rectangle);
        document.editor.drawing_point([mm(0), mm(0)]).expect("the anchor");
        document.editor.drawing_point([mm(600), mm(560)]).expect("the opposite corner");
        assert_eq!(document.session.project().revision(), before, "the base is a draft, not a node");
        document.editor.start_product_pull(Lang::En).expect("the finished rectangle is the base");
        document.editor.pull_box_height(mm(720)).expect("the pull");
        let ghost = document.editor.box_draft().and_then(ui::BoxDraft::sizes).expect("the ghost sizes");
        assert_eq!(ghost, [mm(600), mm(560), mm(720)]);
        document.finish_box(Lang::En).expect("the gesture commits the drawn frame");
    }
    let document = harness.app.tabs.active();
    let frame = document.session.active_product().expect("the drawn frame is opened for its parts");
    let container = document.session.project().container(frame).expect("a container");
    assert!(container.is_product(), "a drawn frame is a product");
    let envelope = container.envelope().expect("an envelope");
    assert_eq!(envelope.components(), [mm(600), mm(560), mm(720)], "the frame keeps exactly the ghost's sides");
    assert!(envelope.footprint().is_rectangle(), "a drawn rectangle reserves the plain box the card writes");
    assert_eq!(container.class(), ClassCode::GENERAL_PRODUCT, "the drawn gesture takes the placeholder class");
    assert_eq!(harness.revision().get(), before.get() + 1, "the whole gesture is one command");
    assert!(document.session.can_undo(), "and one undo entry");
    assert_eq!(document.editor.selected_nodes(), [frame], "the new frame is selected, so its grips show");
    assert_eq!(document.editor.creation_target(document.session.project()), frame, "the next part lands inside");
}

#[test]
fn a_contour_frame_stores_its_ring_and_pulls_its_height() {
    // A frame drawn from a closed outline (ADR 0159): the sketch ring is the reserved space's base,
    // and the height is pulled from it exactly as the drawn box's is. Nothing is written until the
    // pull is accepted, so the ring and the height are one command and one undo entry.
    let mut harness = Harness::new("frame-contour-product");
    harness.settle();
    let before = harness.revision();
    let mm = testkit::millimetres;
    let ring = [[0, 0], [600, 0], [600, 400], [0, 400]];
    {
        let document = harness.app.tabs.active_mut();
        document.editor.start_product_drawing();
        for [x, y] in ring {
            document.editor.drawing_point([mm(x), mm(y)]).expect("a point of the outline");
        }
        assert_eq!(document.session.project().revision(), before, "the ring is a draft, not a node");
        document.commit_drawing(Lang::En).expect("the ring becomes the base and the pull starts");
        assert_eq!(
            document.session.project().revision(),
            before,
            "the height is still being pulled, so nothing is written"
        );
        assert!(document.editor.box_draft().is_some(), "the pull owns the pointer once the outline is finished");
        document.editor.pull_box_height(mm(500)).expect("the pull");
        document.finish_box(Lang::En).expect("the gesture commits the drawn frame");
    }
    let document = harness.app.tabs.active();
    let frame = document.session.active_product().expect("the drawn frame is opened for its parts");
    let envelope = document.session.project().container(frame).expect("a container").envelope().expect("an envelope");
    assert!(envelope.footprint().is_ring(), "the reserved space keeps the ring it was drawn from");
    assert_eq!(
        envelope.components(),
        [mm(600), mm(400), mm(500)],
        "the height is the pull's, the sides the ring's bounds"
    );
    assert_eq!(harness.revision().get(), before.get() + 1, "the whole gesture is one command");
    assert_eq!(document.editor.selected_nodes(), [frame], "the new frame is selected");
}

#[test]
fn the_frame_cell_and_the_box_cell_draw_one_base_with_one_set_of_plates() {
    // N19: the frame's reserved box is drawn by the tool a solid's profile is drawn with, so the two
    // cells arm the same sketch method and the plates that name the base's two sides are one set of
    // rows read from one draft (ADR 0101).
    use ui::toolbars::spec::{GroupSpec, ToolKind};

    /// The cell one id names, in the map's own order.
    fn cell(tab: &'static str, tool: &str) -> &'static ui::toolbars::spec::ToolSpec {
        ui::toolbars::spec::tab(tab)
            .expect("the tab is on the map")
            .live_groups()
            .flat_map(GroupSpec::live_tools)
            .find(|candidate| candidate.id == tool)
            .expect("the cell is on the map")
    }

    /// The sketch method the cell's `method` row draws its base with.
    fn drawn(cell: &'static ui::toolbars::spec::ToolSpec, method: &str) -> DrawTool {
        match cell.methods().find(|spec| spec.id == method).and_then(|spec| spec.run) {
            Some(ToolKind::ProductBox(tool) | ToolKind::Body(tool)) => tool,
            other => panic!("`{method}` does not draw a base: {other:?}"),
        }
    }

    let frame_tool = drawn(cell("furniture", "furniture.product.frame"), "furniture.product.frame.draw");
    let box_tool = drawn(cell("model", "model.primitives.cuboid"), "model.primitives.cuboid");
    assert_eq!(frame_tool, box_tool, "the frame and the box are drawn by one method");

    // The plates of the base: the same rows, in the same order, with the same letters.
    let mm = testkit::millimetres;
    let mut editor = ui::Editor::new();
    let plates = |editor: &ui::Editor| {
        ui::PointState::live(editor.drawing().expect("the base is being drawn"), DVec2::new(600.0, 400.0))
            .expect("the second corner takes its numbers")
            .rows
    };
    editor.start_product_box_drawing(frame_tool);
    editor.drawing_point([mm(0), mm(0)]).expect("the anchor");
    let frame_plates = plates(&editor);
    editor.start_body_drawing(box_tool);
    editor.drawing_point([mm(0), mm(0)]).expect("the anchor");
    let box_plates = plates(&editor);
    assert_eq!(frame_plates, box_plates, "the frame cell and the box cell draw the same base plates");
    assert_eq!(
        frame_plates.iter().map(|row| row.param).collect::<Vec<_>>(),
        [FieldParam::Width, FieldParam::Height],
        "and the two sides are the width and the depth the frame reserves"
    );
}

#[test]
fn the_frame_pull_draws_the_plate_the_solid_pull_draws() {
    // N19, U104: the frame's height and a solid's height are one number on one plate — `H`, no unit,
    // no word above it, no button pair, and the gesture's own Enter and Escape as its commit and its
    // cancel — so the two gestures that build one document read as one tool.
    let mm = testkit::millimetres;
    let without_the_number = |view: &ui::ToolView| {
        let mut view = view.clone();
        for row in &mut view.rows {
            row.value = 0.0;
        }
        view
    };

    let mut frame = Harness::with_session("frame-plate-frame", crate::scene_build::empty_session().expect("empty"));
    frame.settle();
    {
        let document = frame.app.tabs.active_mut();
        document.editor.start_product_box_drawing(DrawTool::Rectangle);
        document.editor.drawing_point([mm(0), mm(0)]).expect("the anchor");
        document.editor.drawing_point([mm(600), mm(400)]).expect("the base");
        document.editor.start_product_pull(Lang::En).expect("the base is fixed");
        document.editor.pull_box_height(mm(720)).expect("the pull");
    }
    let frame_view = frame.app.tabs.active().tool_view(Lang::En).expect("the frame's pull draws a plate");
    assert_eq!(frame_view.rows.first().map(|row| row.value), Some(720.0), "the plate shows the pull");

    let (session, body) = one_body();
    let mut solid = Harness::with_session("frame-plate-solid", session);
    solid.settle();
    {
        let document = solid.app.tabs.active_mut();
        document.editor.select_node(Some(body));
        document.extrude_gizmo.start(body, mm(40));
    }
    let solid_view = solid.app.tabs.active().tool_view(Lang::En).expect("the solid's pull draws a plate");

    assert_eq!(without_the_number(&frame_view), without_the_number(&solid_view), "one plate, one tool");
    assert_eq!(frame_view.title, None, "no word stands above the number");
    assert_eq!(frame_view.commit, ui::ToolCommit::Keys, "the gesture's own keys are the commit");
    let [row] = frame_view.rows.as_slice() else { panic!("a pull's plate holds one field") };
    assert_eq!(row.label, Some(ui::FieldLabel::Symbol("H")), "the letter names the height");
    assert_eq!(row.unit, "", "and no unit repeats what the letter says");
}

#[test]
fn the_frames_drawn_box_is_drawn_by_the_sketch_and_committed_by_one_click() {
    // The whole gesture through the real shell, as the hand makes it (N19): two clicks of the
    // sketch's rectangle fix the base, the pointer pulls the height, and the click that accepts it is
    // one `product.create` and one undo entry.
    let mut harness = Harness::with_session("frame-drawn-gesture", crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    let before = harness.revision();
    let (anchor, corner) = {
        let document = harness.app.tabs.active();
        let rect = document.scene_rect().expect("the settled frame gives the scene a rectangle");
        let camera = document.camera();
        let project = |x: f64, y: f64, z: f64| {
            crate::gizmo_math::screen_point(camera, rect, geom::DVec3::new(x, y, z)).expect("the plane is on screen")
        };
        (project(-300.0, -200.0, 0.0), project(300.0, 200.0, 0.0))
    };
    harness.app.tabs.active_mut().editor.start_product_box_drawing(DrawTool::Rectangle);
    harness.hover(anchor);
    harness.click(anchor, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().editor.drawing().is_some(), "the first click anchors the base");
    harness.hover(corner);
    harness.click(corner, egui::PointerButton::Primary);
    {
        let document = harness.app.tabs.active();
        assert!(document.editor.drawing().is_none(), "the second click finishes the figure");
        let draft = document.editor.box_draft().expect("the finished figure is the frame's base");
        let sizes = draft.sizes().expect("a rectangle base has three sides");
        assert_eq!((sizes[0].millimetres_f64(), sizes[1].millimetres_f64()), (600.0, 400.0), "the size the hand drew");
        assert_eq!(document.session.project().revision(), before, "the base is a draft and writes nothing");
    }

    // The pointer rises 200 mm along the plane's normal, which is where the ghost's vertical runs.
    let raised = {
        let document = harness.app.tabs.active();
        let rect = document.scene_rect().expect("the scene rectangle");
        crate::gizmo_math::screen_point(document.camera(), rect, geom::DVec3::new(-300.0, -200.0, 200.0))
            .expect("the pull is on screen")
    };
    harness.hover(raised);
    let pulled = {
        let draft = harness.app.tabs.active().editor.box_draft().cloned().expect("the pull is running");
        let height = draft.height().millimetres_f64();
        assert!((height - 200.0).abs() <= 2.0, "the pull reads the axis under the pointer, was {height}");
        draft.height()
    };
    harness.click(raised, egui::PointerButton::Primary);

    let document = harness.app.tabs.active();
    assert!(document.editor.box_draft().is_none(), "the click accepts the height");
    let frame = document.session.active_product().expect("the drawn frame is opened for its parts");
    let envelope = document.session.project().container(frame).and_then(|node| node.envelope()).expect("an envelope");
    assert_eq!(envelope.z(), pulled, "the frame keeps the height the pull showed");
    assert!(envelope.footprint().is_rectangle(), "and the plain base a rectangle reserves");
    assert_eq!(harness.revision().get(), before.get() + 1, "one click, one command");
    assert_eq!(document.editor.selected_nodes(), [frame], "the new frame is selected");

    // One undo takes the whole frame back: the base and the height were never two entries.
    let document = harness.app.tabs.active_mut();
    document.session.undo().expect("one undo");
    assert!(document.session.project().container(frame).is_none(), "the frame is gone as one entry");
    assert!(!document.session.can_undo(), "the gesture wrote nothing else to undo");
}

/// The signed volume of a closed polygon mesh, in cubic millimetres.
fn solid_volume(mesh: &model::Mesh) -> f64 {
    let corner = |index: u32| {
        let position = mesh.positions()[index as usize];
        (position[0].millimetres_f64(), position[1].millimetres_f64(), position[2].millimetres_f64())
    };
    let mut total = 0.0;
    for face in mesh.faces() {
        for index in 1..face.len().saturating_sub(1) {
            let a = corner(face[0]);
            let b = corner(face[index]);
            let c = corner(face[index + 1]);
            let cross = (b.1 * c.2 - b.2 * c.1, b.2 * c.0 - b.0 * c.2, b.0 * c.1 - b.1 * c.0);
            total += (a.0 * cross.0 + a.1 * cross.1 + a.2 * cross.2) / 6.0;
        }
    }
    total
}

/// Arms a body cell and draws its profile with `tool`, then returns the profile's node.
///
/// The cell and the sketch share one draft: `start_body_drawing` is what the box and cylinder cells
/// run, and the points are the ones a sketch stage places (ADR 0138).
fn draw_body_profile(harness: &mut Harness, tool: DrawTool) -> Id {
    let points = stage_samples(tool);
    let document = harness.app.tabs.active_mut();
    document.editor.start_body_drawing(tool);
    for point in points {
        document.editor.drawing_point([mesh(point[0]), mesh(point[1])]).expect("a valid point of the body's profile");
    }
    document.commit_drawing(Lang::En).expect("the profile commits");
    let object = document.extrude_gizmo.object().expect("the pull holds the profile");
    assert!(document.extrude_gizmo.is_growing(), "a drawn profile awaits its height");
    assert_eq!(
        document.session.project().object(object).map(|node| node.geometry().as_path().is_some()),
        Some(true),
        "the profile is a path for the length of the pull"
    );
    object
}

/// A scene with one swept body and one ball, placed apart: the shapes a snap must read.
fn body_and_ball_session() -> engine::Session {
    let root = model::Container::new(Id::new(1).expect("a root id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let root = project.root().id();
    let square = model::Path::rectangle([mesh(-100), mesh(-75)], [mesh(100), mesh(75)]).expect("a rectangle");
    let body = model::Constructive::extrude(square, mesh(300)).expect("a body");
    project.add_object(root, "Box", model::Placement::IDENTITY, model::Geometry::Constructive(body)).expect("a box");
    let ball = model::Primitive::sphere(mesh(100), 16, 8).expect("a ball");
    let placed = model::Placement::new(geom::DVec3::new(600.0, 0.0, 150.0), model::Placement::IDENTITY.rotation())
        .expect("a place");
    project.add_object(root, "Ball", placed, model::Geometry::Primitive(ball)).expect("a ball");
    engine::Session::with_directory(project, testkit::sample_catalog())
}

/// Arms the sketch and installs the workspace's snap mode, then lets the viewport settle.
fn sketch_in_mode(harness: &mut Harness, mode: model::SnapMode) {
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    for _ in 0..24 {
        harness.run(Vec::new());
    }
    {
        let document = harness.app.tabs.active_mut();
        let kinds = document.snaps();
        document.set_snaps(crate::document::SnapChoice { kinds, mode });
        document.editor.start_drawing(ui::DrawTool::Line);
    }
    for _ in 0..24 {
        harness.run(Vec::new());
    }
}

#[test]
fn a_body_and_a_ball_answer_a_snap_on_every_corner_edge_face_and_centre() {
    // The owner's report: a drawn cube snapped only to the profile it was drawn from, the marker
    // stood away from the place the click would take, and a ball snapped nowhere. Every corner of
    // the body, the middle of every edge and the middle of every face is a candidate; a ball answers
    // at its own centre and at its quadrants.
    //
    // The table is walked in both modes, because the mode is what decides what the answer *is*
    // (U119, U121). In 2.5D the sketch draws where the view says, so the click stores the candidate's
    // foot on that plane. In 3D the sketch takes the plane of the face under the pointer: a candidate
    // lying on that face — the middle of the face, the middle of one of its edges — is in the sketch
    // plane and captures where it is, while a place off the face the hand is on, the far corner
    // hidden behind the body or anything of a ball, is not a place the sketch can store and the grid
    // answers instead. In both modes the marker stands on the point the click stores.
    for mode in [model::SnapMode::Foot, model::SnapMode::Space] {
        let mut harness = Harness::with_session("snap-body", body_and_ball_session());
        sketch_in_mode(&mut harness, mode);

        let project = harness.app.tabs.active().session.project();
        let boxed = project
            .object(Id::new(2).expect("the box id"))
            .expect("the box")
            .geometry()
            .as_constructive()
            .expect("a body");
        let [x, y] = boxed.contour().expect("a ring").bounds_micrometres().0.map(|value| value as f64 / 1000.0);
        // Each place, and whether the sketch's plane must be the face the hand points at: the middle
        // of a visible face is where the plane is answered; the middle of an edge draws no plane of
        // its own — a ray exactly along it stops at nothing — the far vertical edge is behind the
        // body, and a ball's surface names the plane that touches it, which holds no place of the
        // ball.
        let spots = [
            ("top face", geom::DVec3::new(x + 100.0, y + 75.0, 300.0), true),
            ("side face", geom::DVec3::new(x + 200.0, y + 75.0, 150.0), true),
            ("top edge", geom::DVec3::new(x + 100.0, y, 300.0), false),
            ("vertical edge", geom::DVec3::new(x, y, 150.0), false),
            ("ball centre", geom::DVec3::new(600.0, 0.0, 150.0), false),
            ("ball pole", geom::DVec3::new(600.0, 0.0, 250.0), false),
        ];
        for (name, world, on_the_face) in spots {
            let at = gizmo_math::screen_point(harness.camera(), harness.scene(), world).expect("the spot is on screen");
            harness.run(vec![egui::Event::PointerMoved(at)]);
            let document = harness.app.tabs.active();
            let kind = document.draw_gizmo.snap_kind();
            let point = document.draw_gizmo.hover_point().expect("the pointer places a point");
            let marker = document.draw_gizmo.hover_screen().expect("a marker at the point it stores");
            let plane = document.draw_gizmo.plane(harness.camera());
            let stored = plane.world(geom::DVec2::new(point[0].millimetres_f64(), point[1].millimetres_f64()));
            match mode {
                model::SnapMode::Foot => {
                    assert_eq!(
                        plane,
                        gizmo_math::WorkPlane::from_camera(harness.camera()),
                        "2.5D draws where the view says"
                    );
                    assert!(kind.is_some(), "the {name} captures the pointer: {world:?} at {at:?}");
                    assert_ne!(kind, Some(SnapKind::Grid), "the {name} answers from the scene, not the plane's grid");
                    assert!(
                        (stored.x - world.x).abs() < 0.01 && (stored.y - world.y).abs() < 0.01,
                        "the {name} reads a candidate above the plane by its perpendicular foot: {stored:?} \
                         against {world:?}"
                    );
                }
                model::SnapMode::Space => {
                    if on_the_face {
                        assert_ne!(
                            plane,
                            gizmo_math::WorkPlane::from_camera(harness.camera()),
                            "the {name} gives the sketch the plane of the face under the pointer"
                        );
                    }
                    // A place of the plane the pointer named captures it and is stored where it is,
                    // because in 3D the sketch takes no candidate that stands off its plane.
                    let foot = plane.world(plane.local(world));
                    if (world - foot).length() <= 1.0e-3 {
                        assert!(
                            kind.is_some_and(|kind| kind != SnapKind::Grid),
                            "the {name} is a place of the sketch plane: {kind:?}"
                        );
                        assert!(
                            (stored - world).length() < 0.01,
                            "the {name} is stored where it is: {stored:?} against {world:?}"
                        );
                    }
                }
            }
            let drawn =
                gizmo_math::screen_point(harness.camera(), harness.scene(), stored).expect("the point is on screen");
            assert!(
                (marker - drawn).length() < 0.5,
                "the {name} draws its marker at the point the click takes, in {mode:?}: {marker:?} against {drawn:?}"
            );
        }
    }
}

#[test]
fn a_round_body_answers_its_rim_and_its_axis_and_the_air_beside_it_captures_nothing() {
    // U120: a swept circle used to answer the eight corners of the square around its base, which are
    // points in the air, while its upper rim and its axis were nowhere. The body now answers its own
    // rims and axis ends, and the pointer over the corner of that square takes nothing of it.
    let mut harness = Harness::with_session("snap-round", round_bodies_session());
    sketch_in_mode(&mut harness, model::SnapMode::Foot);
    let spots = [
        ("base rim", geom::DVec3::new(60.0, 0.0, 0.0), Some(SnapKind::Vertex)),
        ("upper rim", geom::DVec3::new(0.0, 60.0, 200.0), Some(SnapKind::Vertex)),
        ("axis end", geom::DVec3::new(0.0, 0.0, 200.0), Some(SnapKind::Centre)),
        ("cone apex", geom::DVec3::new(240.0, 0.0, 160.0), Some(SnapKind::Vertex)),
        ("box corner", geom::DVec3::new(60.0, 60.0, 200.0), None),
    ];
    for (name, world, expected) in spots {
        let at = gizmo_math::screen_point(harness.camera(), harness.scene(), world).expect("the spot is on screen");
        harness.run(vec![egui::Event::PointerMoved(at)]);
        let document = harness.app.tabs.active();
        let kind = document.draw_gizmo.snap_kind();
        let point = document.draw_gizmo.hover_point().expect("the pointer places a point");
        match expected {
            Some(expected) => {
                assert_eq!(kind, Some(expected), "the {name} captures the pointer: {world:?} at {at:?}");
                let stored = geom::DVec3::new(point[0].millimetres_f64(), point[1].millimetres_f64(), 0.0);
                assert!(
                    (stored.x - world.x).abs() < 0.01 && (stored.y - world.y).abs() < 0.01,
                    "the {name} reads its own place by its perpendicular foot: {stored:?} against {world:?}"
                );
            }
            None => assert!(
                kind.is_none_or(|kind| kind == SnapKind::Grid),
                "the {name} names no place of the body, so nothing of it may capture: {kind:?}"
            ),
        }
    }
}

/// A scene with one swept circle and one cone, placed apart: the round bodies a snap must read.
fn round_bodies_session() -> engine::Session {
    let root = model::Container::new(Id::new(1).expect("a root id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let root = project.root().id();
    let ring = model::Path::circle([mesh(0), mesh(0)], mesh(60)).expect("a circle");
    let cylinder = model::Constructive::extrude(ring, mesh(200)).expect("a cylinder");
    project
        .add_object(root, "Cylinder", model::Placement::IDENTITY, model::Geometry::Constructive(cylinder))
        .expect("a cylinder");
    let cone = model::Primitive::cone(mesh(60), mesh(0), mesh(160), 24).expect("a cone");
    let placed = model::Placement::new(geom::DVec3::new(240.0, 0.0, 0.0), model::Placement::IDENTITY.rotation())
        .expect("a place");
    project.add_object(root, "Cone", placed, model::Geometry::Primitive(cone)).expect("a cone");
    engine::Session::with_directory(project, testkit::sample_catalog())
}

#[test]
fn a_box_is_drawn_by_any_rectangle_method_and_swept_on_z() {
    // V4 (ADR 0138): the box cell carries the sketch's four rectangle methods, and the body it
    // builds is the solid the retired cuboid primitive drew — eight corners, six faces, and the
    // profile's own area swept along Z.
    for tool in [
        DrawTool::Rectangle,
        DrawTool::RectangleFromCenter,
        DrawTool::RectangleFromCenterDirected,
        DrawTool::RectangleTilted,
    ] {
        let mut harness =
            Harness::with_session("body-box-profile", crate::scene_build::empty_session().expect("an empty session"));
        harness.settle();
        let object = draw_body_profile(&mut harness, tool);
        let before = harness.revision();
        {
            let document = harness.app.tabs.active_mut();
            document.finish_extrude(object, mesh(300), None, Lang::En).expect("the check sweeps the body");
        }
        let document = harness.app.tabs.active();
        let project = document.session.project();
        let node = project.object(object).expect("the drawn box is in the document");
        let body = node.geometry().as_constructive().expect("the profile became a constructive body");
        assert_eq!(body.height(), Some(mesh(300)), "{tool:?}: the height is the pulled one");
        assert_eq!(body.path().shape(), Some(model::PathShape::Rectangle), "{tool:?}: a box keeps its rectangle");
        let ([min_x, min_y], [max_x, max_y]) = body.contour().expect("a ring").bounds_micrometres();
        let area = (max_x - min_x) as f64 * (max_y - min_y) as f64 / 1.0e6;
        assert!(area > 0.0, "{tool:?}: the profile encloses space");
        let solid = param::build_constructive_mesh(body).expect("the body builds");
        assert_eq!(
            (solid.positions().len(), solid.faces().len()),
            (8, 6),
            "{tool:?}: a box keeps eight corners and six faces, as the retired primitive did"
        );
        let volume = solid_volume(&solid);
        assert!(
            (volume - area * 300.0).abs() < area * 300.0 * 1.0e-6,
            "{tool:?}: the swept volume is the profile's area times the height, got {volume}"
        );
        assert_eq!(project.revision().get(), before.get() + 1, "{tool:?}: the check is one command");
        // The whole gesture — the profile and the body — is one undo entry.
        let document = harness.app.tabs.active_mut();
        document.session.undo().expect("undo the drawn body");
        assert!(
            document.session.project().object(object).is_none(),
            "{tool:?}: one undo takes the profile and the body it became"
        );
    }
}

#[test]
fn a_cylinder_is_drawn_by_any_circle_method_and_swept_on_z() {
    // The cylinder cell carries the sketch's circle methods, so the rim can be drawn by its centre,
    // by a diameter, through three points or tangent to two lines; the body is the one the retired
    // cylinder primitive drew, swept to the pulled height.
    for tool in [DrawTool::Circle, DrawTool::CircleDiameter, DrawTool::CircleThreePoints, DrawTool::CircleTangent] {
        let mut harness = Harness::with_session(
            "body-cylinder-profile",
            crate::scene_build::empty_session().expect("an empty session"),
        );
        harness.settle();
        let object = draw_body_profile(&mut harness, tool);
        {
            let document = harness.app.tabs.active_mut();
            document.finish_extrude(object, mesh(300), None, Lang::En).expect("the check sweeps the body");
        }
        let document = harness.app.tabs.active();
        let project = document.session.project();
        let node = project.object(object).expect("the drawn cylinder is in the document");
        let body = node.geometry().as_constructive().expect("the profile became a constructive body");
        assert_eq!(body.height(), Some(mesh(300)), "{tool:?}: the height is the pulled one");
        assert_eq!(body.path().shape(), Some(model::PathShape::Circle), "{tool:?}: a cylinder keeps its circle");
        let ([min_x, min_y], [max_x, max_y]) = body.contour().expect("a ring").bounds_micrometres();
        let radius = (max_x - min_x) as f64 / 2.0 / 1_000.0;
        assert!((radius - (max_y - min_y) as f64 / 2.0 / 1_000.0).abs() < 0.001, "{tool:?}: the ring is round");
        let solid = param::build_constructive_mesh(body).expect("the body builds");
        let expected = std::f64::consts::PI * radius * radius * 300.0;
        let volume = solid_volume(&solid);
        assert!(
            (volume - expected).abs() < expected * 5.0e-3,
            "{tool:?}: the swept volume is the circle's area times the height, got {volume} of {expected}"
        );
        // One undo takes the rim and the body it became.
        let document = harness.app.tabs.active_mut();
        document.session.undo().expect("undo the drawn cylinder");
        assert!(document.session.project().object(object).is_none(), "{tool:?}: one undo takes the gesture");
    }
}

/// Starts a sphere cell's round and places the points of its stage, then commits it.
///
/// The cell and the sketch share one draft: `start_primitive_drawing` is what the sphere cell runs,
/// and the points are the ones the stage declares (ADR 0139).
fn draw_sphere(harness: &mut Harness, tool: DrawTool) -> Id {
    let points = stage_samples(tool);
    let document = harness.app.tabs.active_mut();
    document.editor.start_primitive_drawing(tool).expect("the sphere cell draws a round");
    assert_eq!(document.editor.drawing_intent(), DrawIntent::Primitive(model::PrimitiveKind::Sphere));
    for point in points {
        document.editor.drawing_point([mesh(point[0]), mesh(point[1])]).expect("a valid point of the round");
    }
    assert!(document.editor.drawing().is_some_and(ui::DrawDraft::is_finished), "{tool:?}: the round is complete");
    document.commit_drawing(Lang::En).expect("the sphere commits");
    document.editor.selected_node().expect("the new sphere is selected")
}

/// Starts a cone cell's base round, places the points of its stage, and commits it.
///
/// The commit writes the cone sharp at the ribbon's height and hands the pointer to the pull, which
/// is where its height and its top circle are chosen (ADR 0141).
fn draw_cone(harness: &mut Harness, tool: DrawTool) -> Id {
    let points = stage_samples(tool);
    let document = harness.app.tabs.active_mut();
    document.editor.start_primitive_drawing(tool).expect("the cone cell draws a base round");
    assert_eq!(document.editor.drawing_intent(), DrawIntent::Primitive(model::PrimitiveKind::Cone));
    for point in points {
        document.editor.drawing_point([mesh(point[0]), mesh(point[1])]).expect("a valid point of the round");
    }
    assert!(document.editor.drawing().is_some_and(ui::DrawDraft::is_finished), "{tool:?}: the round is complete");
    document.commit_drawing(Lang::En).expect("the cone's base commits");
    document.editor.selected_node().expect("the new cone is selected")
}

#[test]
fn a_cone_is_drawn_by_its_base_circle_and_finished_by_its_pull() {
    // The cone cell carries the sketch's circle methods for the round it stands on; the commit stores
    // the shape sharp at the ribbon's height inside the pull's edit scope. The pull walks height
    // first, then top radius, and the second step's Enter writes both numbers in one undo entry.
    for (tool, base, centre) in [
        (DrawTool::Cone, 250.0, [0.0, 0.0]),
        (DrawTool::ConeDiameter, 250.0, [0.0, 0.0]),
        (DrawTool::ConeThreePoints, 125.0, [100.0, 75.0]),
    ] {
        let mut harness =
            Harness::with_session("cone-drawn", crate::scene_build::empty_session().expect("an empty session"));
        harness.settle();
        let before = harness.revision();
        let object = draw_cone(&mut harness, tool);
        {
            let document = harness.app.tabs.active();
            let project = document.session.project();
            assert_eq!(project.revision().get(), before.get() + 1, "{tool:?}: the base is one command");
            let node = project.object(object).expect("{tool:?}: the cone is in the document");
            assert_eq!(node.name(), "Cone", "{tool:?}: the node is what the cell places");
            let stored = node.geometry().as_primitive().expect("{tool:?}: the parameters are stored");
            assert_eq!(stored.kind(), model::PrimitiveKind::Cone, "{tool:?}: a cone");
            let model::PrimitiveShape::Cone(cone) = stored.base() else {
                panic!("{tool:?}: the shape is a cone");
            };
            let measured = cone.base_radius().millimetres_f64();
            assert!((measured - base).abs() < 0.001, "{tool:?}: the base radius is {base}, got {measured}");
            assert!(cone.is_sharp(), "{tool:?}: a fresh cone ends in the apex the pull may taper");
            assert_eq!(cone.height(), document.editor.extrude_height(), "{tool:?}: the ribbon's height");
            let world = project.world_placement(object).expect("{tool:?}: a world placement");
            assert!(
                (world.translation() - geom::DVec3::new(centre[0], centre[1], 0.0)).length() < 1e-9,
                "{tool:?}: the base circle's centre is the origin, was {:?}",
                world.translation()
            );
        }
        // Step 1 is height: one lettered H field, the live preview sharp at the ribbon height.
        let ctx = harness.context();
        {
            let document = harness.app.tabs.active_mut();
            assert!(document.extrude_gizmo.is_active(), "{tool:?}: the pull is open");
            assert_eq!(document.extrude_gizmo.object(), Some(object));
            assert_eq!(
                document.extrude_gizmo.cone_step(),
                Some(crate::extrude_gizmo::ConeStep::Height),
                "{tool:?}: the cone starts on the height step"
            );
            assert_eq!(document.extrude_gizmo.top(), Some(Length::ZERO), "{tool:?}: the taper starts at the apex");
            assert_eq!(document.extrude_gizmo.hint(), Some(Message::ConeStepHeight));
            let view = document.tool_view(Lang::En).expect("{tool:?}: the pull draws a card");
            assert_eq!(view.rows.len(), 1, "{tool:?}: only one active plate at a time");
            assert_eq!(view.rows[0].param, ui::ToolParam::Height, "{tool:?}: the active step is H");
        }
        let revision = harness.revision();
        {
            let document = harness.app.tabs.active_mut();
            document.preview_extrude(object, mesh(300), Some(Length::ZERO)).expect("{tool:?}: the preview builds");
            assert_eq!(document.session.project().revision(), revision, "{tool:?}: a height preview writes nothing");
            let preview = document.session.preview().geometry(object).expect("{tool:?}: a previewed solid");
            let model::Geometry::Primitive(body) = preview else { panic!("a cone body") };
            let model::PrimitiveShape::Cone(previewed) = body.base() else { panic!("a cone") };
            assert_eq!(previewed.height(), mesh(300), "{tool:?}: the height step previews its height");
            assert_eq!(previewed.top_radius(), mesh(0), "{tool:?}: still sharp while only the height is chosen");
        }
        // Typing 300 in H and pressing Enter advances to R without committing the node yet.
        {
            let document = harness.app.tabs.active_mut();
            document.apply_tool_outcome(
                &ctx,
                ui::ToolOutcome {
                    edits: vec![ui::ToolEdit { param: ui::ToolParam::Height, value: 300.0, scope: None }],
                    action: Some(ui::ToolAction::Apply),
                    ..ui::ToolOutcome::default()
                },
            );
        }
        {
            let document = harness.app.tabs.active();
            assert_eq!(
                document.extrude_gizmo.cone_step(),
                Some(crate::extrude_gizmo::ConeStep::TopRadius),
                "{tool:?}: Enter on H advances to the top radius"
            );
            assert_eq!(document.extrude_gizmo.height(), Some(mesh(300)));
            assert_eq!(document.extrude_gizmo.top(), Some(Length::ZERO));
            assert_eq!(
                document.session.project().revision().get(),
                revision.get(),
                "{tool:?}: advancing writes nothing"
            );
            assert_eq!(document.extrude_gizmo.hint(), Some(Message::ConeStepRadius));
            let view = document.tool_view(Lang::En).expect("{tool:?}: the top-radius plate draws");
            assert_eq!(view.rows.len(), 1, "{tool:?}: the R plate replaces H in place");
            assert_eq!(view.rows[0].param, ui::ToolParam::TopRadius, "{tool:?}: the active step is R");
            assert_eq!(*view.rows[0].range.start(), 0.0, "{tool:?}: R reaches zero for the apex");
            let stored = document.session.project().object_primitive(object).expect("still stored");
            let model::PrimitiveShape::Cone(stored) = stored.base() else { panic!("a cone") };
            assert_eq!(stored.height(), document.editor.extrude_height(), "{tool:?}: the document waits for R");
            let preview = document.session.preview().geometry(object).expect("{tool:?}: the live preview");
            let model::Geometry::Primitive(body) = preview else { panic!("a cone body") };
            let model::PrimitiveShape::Cone(previewed) = body.base() else { panic!("a cone") };
            assert_eq!(previewed.height(), mesh(300), "{tool:?}: the chosen height stays in the preview");
            assert_eq!(previewed.top_radius(), mesh(0), "{tool:?}: a sharp cone until R changes");
        }
        // Typing 40 in R and pressing Enter commits height and top radius in the one create scope.
        {
            let document = harness.app.tabs.active_mut();
            document.apply_tool_outcome(
                &ctx,
                ui::ToolOutcome {
                    edits: vec![ui::ToolEdit { param: ui::ToolParam::TopRadius, value: 40.0, scope: None }],
                    action: Some(ui::ToolAction::Apply),
                    ..ui::ToolOutcome::default()
                },
            );
        }
        {
            let document = harness.app.tabs.active();
            let stored = document.session.project().object_primitive(object).expect("{tool:?}: still a cone");
            let model::PrimitiveShape::Cone(cone) = stored.base() else { panic!("a cone") };
            assert_eq!(cone.height(), mesh(300), "{tool:?}: the height typed in step 1");
            assert_eq!(cone.top_radius(), mesh(40), "{tool:?}: the top radius typed in step 2");
            assert!(!document.extrude_gizmo.is_active(), "{tool:?}: the second Enter closes the pull");
            assert_eq!(
                document.session.project().revision().get(),
                before.get() + 2,
                "{tool:?}: base create then one replace"
            );
        }
        harness.app.tabs.active_mut().session.undo().expect("undo the drawn cone");
        assert!(
            harness.app.tabs.active().session.project().object(object).is_none(),
            "{tool:?}: one undo takes the base circle and the taper"
        );
    }
}

#[test]
fn the_cone_pull_takes_typed_height_then_top_radius_with_enter() {
    // The pull takes the keyboard on H, Enter on the field advances to R, and Enter on R commits the
    // whole cone in the base's one edit scope (ADR 0141 amended, V7).
    let mut harness =
        Harness::with_session("cone-typed", crate::scene_build::empty_session().expect("an empty session"));
    harness.settle();
    let object = draw_cone(&mut harness, DrawTool::Cone);
    harness.settle();
    type_text(&mut harness, "300");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    {
        let document = harness.app.tabs.active();
        assert_eq!(
            document.extrude_gizmo.cone_step(),
            Some(crate::extrude_gizmo::ConeStep::TopRadius),
            "typing H and pressing Enter advances to R"
        );
        assert_eq!(document.extrude_gizmo.height(), Some(mesh(300)), "H kept the typed height");
        assert_eq!(document.extrude_gizmo.top(), Some(Length::ZERO), "R starts sharp");
    }
    harness.settle();
    type_text(&mut harness, "40");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    {
        let document = harness.app.tabs.active();
        let stored = document.session.project().object_primitive(object).expect("the cone is stored");
        let model::PrimitiveShape::Cone(cone) = stored.base() else { panic!("a cone") };
        assert_eq!(cone.height(), mesh(300), "the typed height is committed with the cone");
        assert_eq!(cone.top_radius(), mesh(40), "the typed top radius is committed");
        assert!(!document.extrude_gizmo.is_active(), "the second Enter closes the pull");
    }
    harness.app.tabs.active_mut().session.undo().expect("one undo takes the cone");
    assert!(harness.app.tabs.active().session.project().object(object).is_none());
}

#[test]
fn a_cancelled_cone_pull_leaves_no_cone() {
    // The base circle wrote the node inside the pull's scope, so Escape rolls that scope back from
    // either step: no node, no undo entry (ADR 0141).
    for top_step in [false, true] {
        let mut harness =
            Harness::with_session("cone-cancelled", crate::scene_build::empty_session().expect("an empty session"));
        harness.settle();
        let object = draw_cone(&mut harness, DrawTool::Cone);
        let document = harness.app.tabs.active_mut();
        if top_step {
            assert!(document.extrude_gizmo.advance_cone_step(), "the height step advances to R");
        }
        let top = if top_step { mesh(20) } else { mesh(0) };
        document.preview_extrude(object, mesh(500), Some(top)).expect("a preview");
        document.cancel_extrude();
        assert!(document.session.project().object(object).is_none(), "the cancelled cone is gone");
        assert!(!document.extrude_gizmo.is_active(), "and the pull is closed");
        assert_eq!(document.editor.selected_node(), None, "nothing is left to name");
        assert!(!document.session.can_undo(), "the base circle it wrote is not an entry to undo");
    }
}

#[test]
fn a_sphere_is_drawn_by_any_of_its_three_rounds() {
    // The sphere cell carries three methods of one circle: the centre and a rim point, the same pair
    // typed as a diameter, and three points whose circumcircle it wraps. Each one stores a sphere —
    // the centre is its placement and the round its radius — in one command (ADR 0139).
    for (tool, radius, centre) in [
        (DrawTool::Sphere, 250.0, [0.0, 0.0]),
        (DrawTool::SphereDiameter, 250.0, [0.0, 0.0]),
        (DrawTool::SphereThreePoints, 125.0, [100.0, 75.0]),
    ] {
        let mut harness =
            Harness::with_session("sphere-drawn", crate::scene_build::empty_session().expect("an empty session"));
        harness.settle();
        let before = harness.revision();
        let object = draw_sphere(&mut harness, tool);
        let document = harness.app.tabs.active();
        let project = document.session.project();
        assert_eq!(project.revision().get(), before.get() + 1, "{tool:?}: one gesture is one command");
        let node = project.object(object).expect("{tool:?}: the sphere is in the document");
        assert_eq!(node.name(), "Sphere", "{tool:?}: the node is what the cell places");
        let stored = node.geometry().as_primitive().expect("{tool:?}: the parameters are stored");
        assert_eq!(stored.kind(), model::PrimitiveKind::Sphere, "{tool:?}: a sphere");
        let ([min_x, min_y, min_z], [max_x, max_y, max_z]) = stored.bounds_micrometres();
        let measured = (max_x - min_x) as f64 / 2_000.0;
        assert!((measured - radius).abs() < 0.001, "{tool:?}: the radius is {radius}, got {measured}");
        assert_eq!((min_y + max_y) as f64 / 2_000.0, 0.0, "{tool:?}: the ball is centred in its local frame");
        assert_eq!((min_z + max_z) as f64 / 2_000.0, 0.0, "{tool:?}: the ball is centred in its local frame");
        let world = project.world_placement(object).expect("{tool:?}: a world placement");
        assert!(
            (world.translation() - geom::DVec3::new(centre[0], centre[1], 0.0)).length() < 1e-9,
            "{tool:?}: the round's centre is the origin, was {:?}",
            world.translation()
        );
        // One undo takes the whole drawn sphere, because the round wrote nothing of its own.
        let document = harness.app.tabs.active_mut();
        document.session.undo().expect("undo the drawn sphere");
        assert!(document.session.project().object(object).is_none(), "{tool:?}: one undo takes the sphere");
    }
}

#[test]
fn escape_during_the_height_pull_leaves_the_drawn_profile_behind() {
    // The profile is in the document for the length of the pull so the shaded preview can show the
    // body; the pull's edit scope is what makes Escape leave nothing at all (ADR 0138).
    let mut harness =
        Harness::with_session("body-pull-cancel", crate::scene_build::empty_session().expect("an empty session"));
    harness.settle();
    let object = draw_body_profile(&mut harness, DrawTool::Rectangle);
    assert!(harness.app.tabs.active().session.project().object(object).is_some(), "the profile is drawn");
    harness.app.tabs.active_mut().cancel_extrude();
    let document = harness.app.tabs.active();
    assert!(document.session.project().object(object).is_none(), "Escape takes the profile back");
    assert!(!document.extrude_gizmo.is_active(), "and drops the pull");
    assert!(!document.session.can_undo(), "a cancelled create leaves no history entry");
    assert!(!document.session.can_redo(), "and no redo entry for a gesture nobody finished");
}

#[test]
fn a_drag_on_a_frame_corner_resizes_the_envelope_in_one_undo_step() {
    // The grips read a frame exactly as they read a solid (ADR 0101): a press mints the edit scope,
    // every move writes `product.envelope.set`, and the release leaves one undo entry.
    let mut harness = Harness::with_session("frame-grip-drag", crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    harness.app.product_card.start();
    harness.settle();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    // The new frame is the only object, so the fit frames its reserved box and every grip is on the
    // scene rectangle.
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    // The view controls float over the scene's bottom centre, so the fit is wound two notches back:
    // the bar now covers more of the bottom edge than a one-line cluster did, and the press this
    // test asserts is a corner grip's rather than a mode cell's (U153).
    let centre = harness.scene().center();
    harness.hover(centre);
    harness.run(vec![wheel(-(WHEEL_NOTCH_POINTS as f32) * 2.0)]);
    let chrome = harness.settle();
    let rect = harness.app.tabs.active().scene_rect().expect("a scene rectangle");
    let (frame, grip, reached, start, before) = {
        let document = harness.app.tabs.active_mut();
        let frame = document.session.active_product().expect("the card opened a frame");
        let project = document.session.project();
        let envelope = project.container(frame).and_then(|frame| frame.envelope()).expect("an envelope");
        let start = envelope.components().map(|side| side.millimetres_f64());
        let [width, depth, _height] = start;
        let world = project.world_placement(frame).expect("the frame's world placement");
        let camera = document.camera();
        let at = |x: f64, y: f64| {
            gizmo_math::screen_point(camera, rect, world.transform_point(geom::DVec3::new(x, y, 0.0)))
                .expect("the frame's base is on screen")
        };
        // The far corner is the one whose drag writes the envelope and no placement, so the whole
        // gesture is one command.
        (frame, at(width, depth), at(width - 100.0, depth - 100.0), start, harness.revision())
    };
    assert!(harness.app.tabs.active().editor.selected_node() == Some(frame), "the new frame is selected");
    assert!(rect.contains(grip) && rect.contains(reached), "the drag stays on the scene: {grip:?} {reached:?}");
    assert!(!chrome.covers(grip), "the corner grip is clear of the floating bar: {grip:?}");

    harness.press_at(grip, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(reached)]);
    harness.release_at(reached, egui::PointerButton::Primary);
    harness.settle();

    let envelope_sides = |harness: &Harness| {
        harness
            .app
            .tabs
            .active()
            .session
            .project()
            .container(frame)
            .and_then(|frame| frame.envelope())
            .expect("the envelope is still there")
            .components()
            .map(|side| side.millimetres_f64())
    };
    let sides = envelope_sides(&harness);
    for side in 0..2 {
        let moved = (sides[side] - start[side]).abs();
        assert!((moved - 100.0).abs() <= 5.0, "side {side} followed the corner by the drag: {sides:?} from {start:?}");
    }
    assert_eq!(harness.revision().get(), before.get() + 1, "the whole drag is one command");
    harness.app.tabs.active_mut().session.undo().expect("one undo takes the drag back");
    let sides = envelope_sides(&harness);
    for side in 0..2 {
        assert!((sides[side] - start[side]).abs() < 1.0e-9, "the frame is back: {sides:?}");
    }
}

#[test]
fn the_empty_space_tool_creates_the_ghost_as_one_classed_part_in_one_undo_step() {
    // An empty scene: the sample session's loose parts stand inside a frame created at the
    // origin, and a void holding a part is refused by the niche (ADR 0106).
    let mut harness = Harness::with_session("frame-fill", crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    harness.app.product_card.start();
    harness.settle();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);

    let (product, before, pointer) = {
        let document = harness.app.tabs.active_mut();
        let product = document.session.active_product().expect("the card opens the frame");
        let project = document.session.project();
        let envelope = project.container(product).and_then(|product| product.envelope()).expect("an envelope");
        let size = geom::DVec3::new(
            envelope.x().millimetres_f64(),
            envelope.y().millimetres_f64(),
            envelope.z().millimetres_f64(),
        );
        let placement = project.world_placement(product).expect("a frame");
        let centre = placement.transform_point(size * 0.5);
        let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
        let camera = document.camera();
        let pointer = gizmo_math::screen_point(camera, rect, centre).expect("the frame is on screen");
        assert!(rect.contains(pointer), "the press lands on the scene: {pointer:?} in {rect:?}");
        document
            .editor
            .arm_fill(&document.session, ClassCode::HORIZONTAL_PANEL, model::FillMode::Fit, Lang::En)
            .expect("the shelf fill arms inside the open frame");
        (product, harness.revision(), pointer)
    };

    harness.hover(pointer);
    harness.press_at(pointer, egui::PointerButton::Primary);
    let planned = harness.app.tabs.active().fill_gizmo.ghost().cloned().expect("the pointer measures a ghost");
    harness.release_at(pointer, egui::PointerButton::Primary);
    harness.settle();

    let created = {
        let document = harness.app.tabs.active();
        // The click wrote the ghost that was on screen; the tool stays armed and measures the next
        // part from the face under the pointer, which moved onto the part just created.
        let created = document.editor.selected_node().expect("the new part is selected");
        let panel = document.session.project().panel(created).expect("the click created a panel");
        assert_eq!(panel.nominal_size(), planned.nominal_size, "the part is exactly the ghost's size");
        assert_eq!(panel.placement(), planned.placement, "and exactly the ghost's placement");
        assert_eq!(document.session.project().parent_of(created), Some(product), "it lands in the open frame");
        assert_eq!(
            document.session.project().class(created),
            Some(ClassCode::HORIZONTAL_PANEL),
            "the tool's class travels with the same command"
        );
        created
    };
    assert!(harness.revision() > before, "the click writes the document once");

    // One undo takes the whole fill back, class and all: the click was one entry, not two.
    let document = harness.app.tabs.active_mut();
    assert!(document.session.can_undo());
    document.session.undo().expect("one undo step");
    assert!(document.session.project().panel(created).is_none(), "one undo removes the part");
}

#[test]
fn the_wall_cell_creates_the_frontal_board_in_one_undo_step() {
    // N28: the wall is the first fill whose free axis is the depth, so it is the first board the
    // carriage carries towards and away from the maker. The click is still one `panel.create` and
    // one undo entry, and the part stands in the frontal plane (ADR 0105, ADR 0200).
    let mut harness = Harness::with_session("frame-fill-wall", crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    harness.app.product_card.start();
    harness.settle();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);

    let before = harness.revision();
    let (product, pointer, envelope_size) = {
        let document = harness.app.tabs.active_mut();
        let product = document.session.active_product().expect("the card opens the frame");
        let project = document.session.project();
        let envelope = project.container(product).and_then(|product| product.envelope()).expect("an envelope");
        let size = geom::DVec3::new(
            envelope.x().millimetres_f64(),
            envelope.y().millimetres_f64(),
            envelope.z().millimetres_f64(),
        );
        let placement = project.world_placement(product).expect("a frame");
        let centre = placement.transform_point(size * 0.5);
        let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
        let pointer = gizmo_math::screen_point(document.camera(), rect, centre).expect("the frame is on screen");
        assert!(rect.contains(pointer), "the press lands on the scene: {pointer:?} in {rect:?}");
        document
            .editor
            .arm_fill(&document.session, ClassCode::BACK_PANEL, model::FillMode::Fit, Lang::En)
            .expect("the wall arms inside the open frame");
        (product, pointer, (envelope.x(), envelope.y(), envelope.z()))
    };

    harness.hover(pointer);
    harness.press_at(pointer, egui::PointerButton::Primary);
    let planned = harness.app.tabs.active().fill_gizmo.ghost().cloned().expect("the pointer measures a ghost");
    harness.release_at(pointer, egui::PointerButton::Primary);
    harness.settle();

    let created = {
        let document = harness.app.tabs.active();
        let created = document.editor.selected_node().expect("the new part is selected");
        let panel = document.session.project().panel(created).expect("the click created a panel");
        assert_eq!(panel.nominal_size(), planned.nominal_size, "the part is exactly the ghost's size");
        assert_eq!(panel.placement(), planned.placement, "and exactly the ghost's placement");
        // The wall is the niche's height by its width, and its material runs along the depth.
        assert_eq!(panel.nominal_size().length(), envelope_size.2, "the length is the niche's height");
        assert_eq!(panel.nominal_size().width(), envelope_size.0, "the width is the niche's width");
        assert_eq!(panel.kind(), model::PanelType::Wall, "the filled board carries its type");
        assert_eq!(panel.placement().rotation(), geom::DQuat::IDENTITY, "a fresh wall is born at zero");
        let rotation = panel.frame_placement().expect("the wall's frame").rotation();
        let close = |first: geom::DVec3, second: geom::DVec3| (first - second).length() <= 1.0e-9;
        assert!(close(rotation.mul_vec3(geom::DVec3::X), geom::DVec3::Z), "the length runs up the case");
        assert!(close(rotation.mul_vec3(geom::DVec3::Y), geom::DVec3::X), "the width runs across the front");
        assert!(close(rotation.mul_vec3(geom::DVec3::Z), geom::DVec3::Y), "and the material faces the maker");
        assert_eq!(document.session.project().parent_of(created), Some(product), "it lands in the open frame");
        assert_eq!(
            document.session.project().class(created),
            Some(ClassCode::BACK_PANEL),
            "the wall cell's class travels with the same command"
        );
        created
    };
    assert!(harness.revision() > before, "the click writes the document once");

    let document = harness.app.tabs.active_mut();
    assert!(document.session.can_undo());
    document.session.undo().expect("one undo step");
    assert!(document.session.project().panel(created).is_none(), "one undo removes the board");
}

/// A harness whose open product holds two posts standing at an angle, plus the pointer at the
/// void's centre and the product's id.
///
/// The posts' inner faces run from `(100, 0)` to `(200, 560)` and from `(500, 0)` to `(400, 560)`,
/// so the free section is a trapezoid: 400 mm wide at the floor and 200 mm wide at the back.
fn splayed_shelf_harness(name: &str) -> (Harness, model::Id, egui::Pos2) {
    // An empty scene: the sample session's loose parts stand inside a frame created at the
    // origin, and a void holding a part is refused by the niche (ADR 0106).
    let mut harness = Harness::with_session(name, crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    harness.app.product_card.start();
    harness.settle();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    let document = harness.app.tabs.active_mut();
    let product = document.session.active_product().expect("the card opens the frame");
    let slant = 100.0 / 560.0_f64.hypot(100.0);
    let drop = 560.0 / 560.0_f64.hypot(100.0);
    for (through, normal) in [((100.0, 0.0), (drop, -slant)), ((500.0, 0.0), (-drop, -slant))] {
        let direction = (-normal.1, normal.0);
        let start_y = 280.0 - 600.0 * direction.1;
        let start_x = through.0 + (start_y - through.1) * (direction.0 / direction.1);
        let rotation = geom::DQuat::from_rotation_z(normal.1.atan2(normal.0))
            * geom::DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
        let translation = geom::DVec3::new(start_x, start_y, 720.0) - geom::DVec3::new(normal.0, normal.1, 0.0) * 18.0;
        let placement = model::Placement::new(translation, rotation).expect("a placement");
        let nominal =
            model::PanelNominalSize::new(testkit::millimetres(720), testkit::millimetres(1200)).expect("a post size");
        document
            .editor
            .create_panel_sized(
                &mut document.session,
                product,
                "Post".to_owned(),
                nominal,
                ui::PanelShape::default(),
                placement,
                None,
            )
            .expect("add a post");
    }
    // The two posts stand outside the frame the tab opened on, so the view fitted itself to them.
    // The maker then looks into the niche from the front: a standard view is orthographic, so its
    // rays are parallel and the pointer names the same cell and the same place down the section
    // whatever the fit did to the distance (X119).
    harness.app.tabs.active_mut().apply_view_preset(ui::display::OpeningView::Front);
    harness.settle();
    let document = harness.app.tabs.active();
    let project = document.session.project();
    let envelope = project.container(product).and_then(|product| product.envelope()).expect("an envelope");
    let size = geom::DVec3::new(
        envelope.x().millimetres_f64(),
        envelope.y().millimetres_f64(),
        envelope.z().millimetres_f64(),
    );
    // The pointer aims at the middle of the frame, which the front view enters through the back
    // wall: a pointer names the cell it *enters* the frame by, so the aim is the space the maker
    // means rather than the face the eye can see over (X119).
    let aim = geom::DVec3::new(size.x * 0.5, size.y * 0.5, size.z * 0.5);
    let centre = project.world_placement(product).expect("a frame").transform_point(aim);
    let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
    let pointer = gizmo_math::screen_point(document.camera(), rect, centre).expect("the frame is on screen");
    assert!(rect.contains(pointer), "the press lands on the scene: {pointer:?} in {rect:?}");
    (harness, product, pointer)
}

/// A harness whose open product holds a back wall leaned 10 degrees, plus the pointer in the void
/// and the product's id.
///
/// The wall's inner face passes through `y = 560` at the floor and comes forward as it rises, so a
/// shelf cut to the wide face meets it with a bevel rather than a square end (N12).
fn leaned_shelf_harness(name: &str) -> (Harness, model::Id, egui::Pos2) {
    let mut harness = Harness::with_session(name, crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    harness.app.product_card.start();
    harness.settle();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    let document = harness.app.tabs.active_mut();
    let product = document.session.active_product().expect("the card opens the frame");
    let wall = geom::DQuat::from_rotation_z(-std::f64::consts::FRAC_PI_2)
        * geom::DQuat::from_rotation_y(-std::f64::consts::FRAC_PI_2);
    let rotation = geom::DQuat::from_rotation_x(10.0_f64.to_radians()) * wall;
    let placement = model::Placement::new(geom::DVec3::new(0.0, 560.0, 0.0), rotation).expect("a placement");
    let nominal =
        model::PanelNominalSize::new(testkit::millimetres(1600), testkit::millimetres(600)).expect("a wall size");
    document
        .editor
        .create_panel_sized(
            &mut document.session,
            product,
            "Wall".to_owned(),
            nominal,
            ui::PanelShape::default(),
            placement,
            None,
        )
        .expect("add the leaned wall");
    let project = document.session.project();
    let envelope = project.container(product).and_then(|product| product.envelope()).expect("an envelope");
    let size = geom::DVec3::new(
        envelope.x().millimetres_f64(),
        envelope.y().millimetres_f64(),
        envelope.z().millimetres_f64(),
    );
    // A point inside the void: the wall's face is at 560 - z tan 10, so 300 mm back is free.
    let inside = geom::DVec3::new(size.x * 0.5, size.y * 0.5, size.z * 0.5);
    let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
    let pointer = gizmo_math::screen_point(document.camera(), rect, inside).expect("the frame is on screen");
    assert!(rect.contains(pointer), "the press lands on the scene: {pointer:?} in {rect:?}");
    (harness, product, pointer)
}

#[test]
fn a_beveled_fill_is_one_click_and_one_undo() {
    // The wall leans, so the shaped shelf meets it with an end bevel. The bevels travel in the same
    // `panel.create` as the outline, so the click is one part and one undo entry, not a create
    // followed by one edit per edge (ADR 0107, ADR 0108).
    let (mut harness, product, pointer) = leaned_shelf_harness("frame-fill-beveled");
    let document = harness.app.tabs.active_mut();
    document
        .editor
        .arm_fill(&document.session, ClassCode::HORIZONTAL_PANEL, model::FillMode::Shape, Lang::En)
        .expect("the shelf fill arms inside the open frame");
    let before = harness.revision();
    harness.hover(pointer);
    harness.press_at(pointer, egui::PointerButton::Primary);
    let planned = harness.app.tabs.active().fill_gizmo.ghost().cloned().expect("the leaned void took a ghost");
    assert_eq!(planned.bevels.len(), 1, "the wall asks for one bevel: {:?}", planned.bevels);
    harness.release_at(pointer, egui::PointerButton::Primary);
    harness.settle();

    let document = harness.app.tabs.active();
    let created = document.editor.selected_node().expect("the new part is selected");
    let panel = document.session.project().panel(created).expect("the click created a panel");
    assert!(panel.is_contour(), "a beveled part is a contour panel");
    assert_eq!(panel.bevels(), planned.bevels.as_slice(), "the stored bevels are the ghost's");
    assert_eq!(panel.placement().rotation(), planned.placement.rotation(), "and its orientation");
    let (stored, planned_at) = (panel.placement().translation(), planned.placement.translation());
    assert!((stored - planned_at).length() < 1.0, "the free axis follows the pointer: {stored:?} vs {planned_at:?}");
    assert_eq!(document.session.project().parent_of(created), Some(product), "it lands in the open frame");
    assert!(harness.revision() > before, "the click writes the document once");

    let document = harness.app.tabs.active_mut();
    document.session.undo().expect("one undo step");
    assert!(document.session.project().panel(created).is_none(), "one undo removes the beveled part");
}

#[test]
fn the_shape_mode_creates_the_whole_section_as_the_ghost_draws_it() {
    // Two posts stand at an angle, so the free section is a trapezoid: in the shape mode the ghost
    // draws the polygon and the click stores exactly that ring, not the rectangle around it
    // (ADR 0099).
    let (mut harness, product, pointer) = splayed_shelf_harness("frame-fill-shaped");
    let document = harness.app.tabs.active_mut();
    document
        .editor
        .arm_fill(&document.session, ClassCode::HORIZONTAL_PANEL, model::FillMode::Shape, Lang::En)
        .expect("the shelf fill arms inside the open frame");

    harness.hover(pointer);
    harness.press_at(pointer, egui::PointerButton::Primary);
    let planned = harness.app.tabs.active().fill_gizmo.ghost().cloned().expect("the splayed void took a ghost");
    harness.release_at(pointer, egui::PointerButton::Primary);
    harness.settle();

    let document = harness.app.tabs.active();
    let outline = planned.outline.contour().cloned().expect("the ghost carries the measured polygon");
    let created = document.editor.selected_node().expect("the new part is selected");
    let panel = document.session.project().panel(created).expect("the click created a panel");
    assert!(panel.is_contour(), "the shelf takes the polygon, not the rectangle around it");
    assert_eq!(Some(&outline), panel.outline_contour(), "the stored ring is the ghost's ring");
    assert_eq!(panel.placement(), planned.placement, "and the ghost's placement");
    assert_eq!(panel.nominal_size(), planned.nominal_size, "and the ghost's size");
    assert_eq!(document.session.project().parent_of(created), Some(product), "it lands in the open frame");

    let document = harness.app.tabs.active_mut();
    document.session.undo().expect("one undo step");
    assert!(document.session.project().panel(created).is_none(), "one undo removes the shaped part");
}

#[test]
fn the_fit_mode_keeps_a_standard_panel_in_a_splayed_niche() {
    // The same trapezoid, read the other way: the part is the largest rectangle inside it, so it
    // keeps the rectangle panel, its card and its resize (ADR 0042, N10).
    let (mut harness, product, pointer) = splayed_shelf_harness("frame-fill-fitted");
    let document = harness.app.tabs.active_mut();
    document
        .editor
        .arm_fill(&document.session, ClassCode::HORIZONTAL_PANEL, model::FillMode::Fit, Lang::En)
        .expect("the shelf fill arms inside the open frame");
    let before = harness.revision();
    harness.hover(pointer);
    harness.press_at(pointer, egui::PointerButton::Primary);
    let planned = harness.app.tabs.active().fill_gizmo.ghost().cloned().expect("the splayed void took a ghost");
    assert!(planned.outline.contour().is_none(), "a fit is a standard rectangle");
    assert_eq!(planned.nominal_size.length(), testkit::millimetres(200), "the narrowest width fits");
    assert_eq!(planned.nominal_size.width(), testkit::millimetres(560), "and the whole depth");
    harness.release_at(pointer, egui::PointerButton::Primary);
    harness.settle();

    let document = harness.app.tabs.active();
    let created = document.editor.selected_node().expect("the new part is selected");
    let panel = document.session.project().panel(created).expect("the click created a panel");
    assert!(!panel.is_contour(), "the part is the standard panel the fit chose");
    assert_eq!(panel.nominal_size(), planned.nominal_size, "and the ghost's size");
    assert_eq!(panel.placement(), planned.placement, "and the ghost's placement");
    assert_eq!(document.session.project().parent_of(created), Some(product), "it lands in the open frame");
    assert!(harness.revision() > before, "the click writes the document once");

    let document = harness.app.tabs.active_mut();
    document.session.undo().expect("one undo step");
    assert!(document.session.project().panel(created).is_none(), "one undo removes the fitted part");
}

/// A case whose four members leave an opening, and the pointer on that opening.
///
/// Each member stands flush with the front plane and runs back through the case, so a front laid
/// over the frame has a part behind every one of its ends to lap over (U124, ADR 0240).
fn framed_front_harness(name: &str) -> (Harness, model::Id, egui::Pos2, model::PanelNominalSize) {
    let mut harness = Harness::with_session(name, crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    harness.app.product_card.start();
    harness.settle();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    let document = harness.app.tabs.active_mut();
    let product = document.session.active_product().expect("the card opens the frame");
    let envelope =
        document.session.project().container(product).and_then(|product| product.envelope()).expect("an envelope");
    let (width, depth, height) =
        (envelope.x().millimetres_f64(), envelope.y().millimetres_f64(), envelope.z().millimetres_f64());
    let board = 18.0;
    // A side member's thickness is across the case, a rail's is up it: one rotation stands a board
    // on its edge, the other lays it flat.
    let upright = geom::DQuat::from_rotation_axes(geom::DVec3::Y, geom::DVec3::Z, geom::DVec3::X);
    let flat = geom::DQuat::IDENTITY;
    for (translation, rotation, length, panel_width) in [
        (geom::DVec3::ZERO, upright, depth, height),
        (geom::DVec3::new(width - board, 0.0, 0.0), upright, depth, height),
        (geom::DVec3::new(board, 0.0, 0.0), flat, width - 2.0 * board, depth),
        (geom::DVec3::new(board, 0.0, height - board), flat, width - 2.0 * board, depth),
    ] {
        let placement = model::Placement::new(translation, rotation).expect("a member placement");
        let nominal = model::PanelNominalSize::new(
            units::Length::from_millimetres(length as i64).expect("a length"),
            units::Length::from_millimetres(panel_width as i64).expect("a width"),
        )
        .expect("a member size");
        document
            .editor
            .create_panel_sized(
                &mut document.session,
                product,
                "Member".to_owned(),
                nominal,
                ui::PanelShape::default(),
                placement,
                None,
            )
            .expect("the member lands in the open frame");
    }
    let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
    let inside = geom::DVec3::new(width * 0.5, depth * 0.5, height * 0.5);
    let pointer = gizmo_math::screen_point(document.camera(), rect, inside).expect("the opening is on screen");
    assert!(rect.contains(pointer), "the press lands on the scene: {pointer:?} in {rect:?}");
    // The frame is the opening itself; the fourteen millimetre laps are the material's, and the
    // board that comes out is the opening plus a lap at each of its four ends (ADR 0240).
    let opening = model::PanelNominalSize::new(
        units::Length::from_millimetres((height - 2.0 * board) as i64).expect("a length"),
        units::Length::from_millimetres((width - 2.0 * board) as i64).expect("a width"),
    )
    .expect("an opening size");
    (harness, product, pointer, opening)
}

#[test]
fn an_overlay_click_is_one_front_one_create_and_one_undo() {
    // U124, ADR 0240: with the mounting key on, the click lays the front over the frame's face —
    // the opening plus the laps the members allow — and the whole of it is one `panel.create` and
    // one undo entry.
    let (mut harness, product, pointer, front) = framed_front_harness("frame-fill-overlay");
    let document = harness.app.tabs.active_mut();
    document.editor.set_panel_build(ui::PanelBuild {
        class: ClassCode::BACK_PANEL,
        mode: model::FillMode::Fit,
        overlay: true,
        spread: ui::FillSpread::One,
    });
    document
        .editor
        .arm_fill(&document.session, ClassCode::BACK_PANEL, model::FillMode::Fit, Lang::En)
        .expect("the front fill arms inside the open frame");
    let before = harness.revision();
    harness.hover(pointer);
    harness.press_at(pointer, egui::PointerButton::Primary);
    let planned = harness.app.tabs.active().fill_gizmo.ghost().cloned().expect("the opening took a ghost");
    assert_eq!(planned.nominal_size, front, "the ghost's frame is the opening");
    assert_eq!(planned.trims.as_array(), [testkit::millimetres(-14); 4], "and its board carries the laps it took");
    assert!((planned.size_mm.x - 712.0).abs() < 1.0e-9, "the board is the opening plus a lap at each end");
    assert!((planned.size_mm.y - 592.0).abs() < 1.0e-9, "and across too");
    harness.release_at(pointer, egui::PointerButton::Primary);
    harness.settle();

    let document = harness.app.tabs.active();
    let created = document.editor.selected_node().expect("the new part is selected");
    let panel = document.session.project().panel(created).expect("the click created a panel");
    assert_eq!(panel.nominal_size(), planned.nominal_size, "the stored frame is the ghost's");
    assert_eq!(panel.placement(), planned.placement, "and its placement");
    assert_eq!(panel.trims().as_array(), planned.trims.as_array(), "and the trims it was laid with");
    assert!(!panel.is_contour(), "a front is the rectangle the opening is");
    assert_eq!(document.session.project().parent_of(created), Some(product), "it lands in the open frame");
    assert!(harness.revision() > before, "the click writes the document once");

    let document = harness.app.tabs.active_mut();
    document.session.undo().expect("one undo step");
    assert!(document.session.project().panel(created).is_none(), "one undo removes the whole front");
    // The frame is where it was: the click wrote one entry and not one per trims, size or place.
    assert_eq!(
        document.session.project().query(&model::NodeQuery::any()).len(),
        1 + 4,
        "the four members and the product are still there"
    );
}

/// An empty frame opened by the product card, a shelf fill armed with the evenly spread and the two
/// screen points the row gesture uses: the anchor's board low in the void and a hand above it.
fn evenly_harness(name: &str) -> (Harness, egui::Pos2, egui::Pos2) {
    let mut harness = Harness::with_session(name, crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    harness.app.product_card.start();
    harness.settle();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    let (pointer, higher) = {
        let document = harness.app.tabs.active_mut();
        let product = document.session.active_product().expect("the card opens the frame");
        let project = document.session.project();
        let envelope = project.container(product).and_then(|product| product.envelope()).expect("an envelope");
        let size = geom::DVec3::new(
            envelope.x().millimetres_f64(),
            envelope.y().millimetres_f64(),
            envelope.z().millimetres_f64(),
        );
        let placement = project.world_placement(product).expect("a frame");
        let low = placement.transform_point(geom::DVec3::new(size.x * 0.25, size.y * 0.3, size.z * 0.1));
        let high = placement.transform_point(geom::DVec3::new(size.x * 0.25, size.y * 0.3, size.z * 0.55));
        let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
        let camera = document.camera();
        let pointer = gizmo_math::screen_point(camera, rect, low).expect("the low board is on screen");
        let higher = gizmo_math::screen_point(camera, rect, high).expect("the high hand is on screen");
        assert!(rect.contains(pointer) && rect.contains(higher), "both presses land on the scene");
        document.editor.set_panel_build(ui::PanelBuild {
            class: ClassCode::HORIZONTAL_PANEL,
            spread: ui::FillSpread::Even,
            ..ui::PanelBuild::default()
        });
        document
            .editor
            .arm_fill(&document.session, ClassCode::HORIZONTAL_PANEL, model::FillMode::Fit, Lang::En)
            .expect("the shelf fill arms inside the open frame");
        (pointer, higher)
    };
    (harness, pointer, higher)
}

#[test]
fn the_evenly_fill_spreads_its_boards_and_one_click_writes_them_all() {
    // U128, X135: the row is live — as soon as the pointer names a void its boards are spread through
    // it, with the count riding beside the hand — and one click lays them as one batch: one revision,
    // one undo entry, and the boards are the ones the ghosts drew.
    let (mut harness, pointer, higher) = evenly_harness("frame-fill-row");
    let before = harness.revision();
    harness.hover(pointer);
    harness.settle();
    let single = {
        let document = harness.app.tabs.active();
        let row = document.fill_gizmo.row().expect("the pointer spread the row with no click");
        row.plan.clone().expect("the row is a model answer")
    };
    assert_eq!(single.count, 1, "a hand in the calm near half keeps the row at one board");
    assert!(single.start > 0.0 && (single.low - single.high).abs() <= 1.0, "the one board splits the void");
    // The hand has to travel past the first board before the count moves.
    harness.hover(higher);
    harness.settle();
    {
        let document = harness.app.tabs.active();
        assert_eq!(harness.revision(), before, "the ghosts write nothing");
        let row = document.fill_gizmo.row().expect("the pointer spread the row with no click");
        let plan = row.plan.clone().expect("the row is a model answer");
        assert!(plan.count > 1, "a hand past the first board grows the row: {}", plan.count);
        assert!(
            plan.low <= plan.high,
            "the row keeps its air and lets the far one take the leftover: {} and {}",
            plan.low,
            plan.high
        );
        assert!(plan.low.fract() == 0.0 && plan.high.fract() == 0.0, "every distance is whole millimetres");
        // The count is not a distance, so it rides beside the hand instead of on a run.
        let plate = document.count_plate_rect().expect("the row's count drew beside the hand");
        assert!(screen().contains_rect(plate), "the count is on screen: {plate:?}");
        assert!(
            plate.center().x > higher.x && plate.center().y > higher.y,
            "the count sits below and right of the hand: {plate:?} against {higher:?}"
        );
        assert!(
            plate.center().distance(higher) < 80.0,
            "the count stays within a glance of the hand: {plate:?} against {higher:?}"
        );
        let shown = texts_inside(&harness, plate);
        assert!(
            shown.iter().any(|text| text == &plan.count.to_string()),
            "the plate shows the row's count: {shown:?} against {}",
            plan.count
        );
        // The pitch between two neighbours is drawn as a quiet run of its own: no field owns it, so
        // it reads without a plate and its number sits on the line (X135).
        let (from, to, text) = document.pitch_dimension().expect("the row drew its pitch");
        assert_eq!(text, format!("{}", plan.gap.round() as i64), "the pitch run reads the gap in whole millimetres");
        assert!(from.distance(to) > 1.0, "the run has a length on screen: {from:?} to {to:?}");
    }
    let boards = {
        let document = harness.app.tabs.active();
        document.fill_gizmo.row().and_then(|row| row.plan.as_ref().ok()).map(|plan| plan.count).expect("a row")
    };
    harness.click(higher, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.revision() > before, "one click writes the row");
    let document = harness.app.tabs.active_mut();
    let shelves = document
        .session
        .project()
        .query(&model::NodeQuery::any())
        .into_iter()
        .filter(|id| document.session.project().panel(*id).is_some())
        .count();
    assert_eq!(shelves, boards, "the click wrote the boards the ghosts drew");
    document.session.undo().expect("one undo step");
    assert_eq!(
        document.session.project().query(&model::NodeQuery::any()).len(),
        1,
        "one undo takes the whole row back"
    );
}

#[test]
fn both_ends_of_a_row_stay_alive_whichever_was_typed_first() {
    // X135: the owner pinned the near air at 80 mm, tabbed to the far field, pinned that at 80 mm too
    // and found the near field dead. A row is not one rigid part: its two ends are two independent
    // numbers of the same gesture, so whichever was typed last, the other still moves the row.
    let (mut harness, _lower, higher) = evenly_harness("frame-fill-row-ends");
    harness.hover(higher);
    harness.settle();
    let ctx = harness.context();
    let type_gap = |harness: &mut Harness, param: ui::ToolParam, value: f64| {
        harness.app.tabs.active_mut().apply_tool_outcome(
            &ctx,
            ui::ToolOutcome { edits: vec![ui::ToolEdit { param, value, scope: None }], ..ui::ToolOutcome::default() },
        );
        harness.settle();
        harness.app.tabs.active().gap_rows().filter(|rows| rows.len() == 2).map(|rows| [rows[0].value, rows[1].value])
    };
    let near = type_gap(&mut harness, ui::ToolParam::LowGap, 80.0).expect("two rows");
    assert_eq!(near[0], 80.0, "the near air is the number that was typed: {near:?}");
    // Tab to the far field, as the owner did, and type the same number there.
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    harness.settle();
    let far = type_gap(&mut harness, ui::ToolParam::HighGap, 80.0).expect("two rows");
    assert_eq!(far[1], 80.0, "the far air is the second number: {far:?}");
    // The near field is still live: a new number there moves the row again.
    let again = type_gap(&mut harness, ui::ToolParam::LowGap, 120.0).expect("two rows");
    assert_eq!(again[0], 120.0, "the near field still acts after the far one was typed: {again:?}");
    // And a zero in a field gives that end back to the model, which spreads the row out again.
    let released = type_gap(&mut harness, ui::ToolParam::LowGap, 0.0).expect("two rows");
    assert_ne!(released[0], 120.0, "a zero releases the pinned end: {released:?}");
}

#[test]
fn a_rows_two_ends_keep_the_keyboard_through_enter_tab_and_escape() {
    // X137: the owner laid a row of shelves with «Равномерно» on, typed an air into each end field
    // and lost the keyboard. Enter moved the row and left no field able to take a number, and
    // Escape suspended the plates for the rest of the gesture. Both ends are the maker's numbers,
    // and Tab, Enter and Escape are read here in one sequence: every step must leave a plate that
    // takes the number typed into it.
    let (mut harness, lower, _higher) = evenly_harness("frame-fill-row-keys");
    let context = harness.context();
    let owns = |harness: &Harness| harness.app.tabs.active().distance_fields.owns_the_keyboard(&context);
    let active = |harness: &Harness| harness.app.tabs.active().distances.as_ref().and_then(|state| state.active());
    let airs = |harness: &Harness| {
        let rows = harness.app.tabs.active().gap_rows().expect("the row measures two airs");
        [rows[0].value, rows[1].value]
    };
    let scene = harness.scene();
    assert!(scene.contains(lower), "the pointer works inside the work area: {lower:?} in {scene:?}");

    // The pointer names the near air and that plate takes the keyboard with no click.
    harness.hover(lower);
    assert!(owns(&harness), "the near plate takes the keyboard from the pointer");
    assert_eq!(active(&harness), Some(ui::Side::Low));

    // A number in the near field, a Tab and a number in the far field: both airs are what was
    // typed, with the row re-planned around each one.
    type_into_field(&mut harness, "80");
    assert_eq!(airs(&harness)[0], 80.0, "the near air is the number typed into it: {:?}", airs(&harness));
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    assert!(owns(&harness), "Tab hands the keyboard to the far plate");
    assert_eq!(active(&harness), Some(ui::Side::High), "and the far air is the active field");
    type_into_field(&mut harness, "120");
    assert_eq!(airs(&harness), [80.0, 120.0], "both ends keep the numbers typed into them");

    // Enter locks the far end where it stands: the glyph comes, the row does not move, and the
    // keyboard stays in the field that took the key.
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(airs(&harness), [80.0, 120.0], "a lock fixes the face and never moves the boards");
    assert!(owns(&harness), "the locked field still owns the keyboard");
    // A Tab after the lock still walks to the other end, where a number lands.
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    assert!(owns(&harness), "the Tab after a lock still hands the keyboard over");
    assert_eq!(active(&harness), Some(ui::Side::Low), "to the other end");
    type_into_field(&mut harness, "90");
    assert_eq!(airs(&harness), [90.0, 120.0], "and the number typed there is the near air");

    // Escape gives the part back to the pointer: no plate holds the keyboard and the row is the
    // hand's again. Tab brings the fields back — the next one walks to the other end — so the
    // gesture never leaves a plate nobody can type into.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!owns(&harness), "Escape hands the part back to the pointer");
    assert_eq!(active(&harness), None, "and no end is active");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    assert!(owns(&harness), "a Tab after Escape returns the keyboard to a plate");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    assert!(owns(&harness), "and the second Tab too, on the other end");
    assert_eq!(active(&harness), Some(ui::Side::High));
    type_into_field(&mut harness, "70");
    assert_eq!(airs(&harness)[1], 70.0, "a number typed after Escape lands: {:?}", airs(&harness));
    assert!(scene.contains(lower), "the whole sequence ran without the pointer leaving the work area");

    // A hand that moves again is the maker back at the gesture: the pointer gives the keyboard
    // back without a key at all.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!owns(&harness), "the second Escape gives the part back again");
    harness.hover(lower + egui::vec2(2.0, 0.0));
    assert!(owns(&harness), "a pointer move hands the keyboard to the end the pointer names");
    type_into_field(&mut harness, "60");
    assert_eq!(airs(&harness)[0], 60.0, "and the number typed after it lands: {:?}", airs(&harness));
}

#[test]
fn a_typed_count_spreads_the_live_row() {
    // U128: the count is the row's third number. It stands beside the hand as a reading and is typed
    // in the inspector's row, where the words are, so both surfaces show one number and neither
    // writes until the click.
    let (mut harness, pointer, _higher) = evenly_harness("frame-fill-row-count");
    harness.hover(pointer);
    harness.settle();
    let before = harness.revision();
    assert!(harness.app.tabs.active().count_plate_rect().is_some(), "the count drew beside the hand");
    let ctx = harness.context();
    {
        let document = harness.app.tabs.active_mut();
        document.apply_tool_outcome(
            &ctx,
            ui::ToolOutcome {
                edits: vec![ui::ToolEdit { param: ui::ToolParam::Count, value: 4.0, scope: None }],
                ..ui::ToolOutcome::default()
            },
        );
    }
    harness.settle();
    let (count, boards, air) = {
        let document = harness.app.tabs.active();
        let row = document.fill_gizmo.row().expect("the row is still live");
        let plan = row.plan.as_ref().expect("the row is a model answer");
        (row.count, plan.count, (plan.low, plan.high))
    };
    assert_eq!(count, Some(4), "the field kept the typed count");
    assert_eq!(boards, 4, "the row spread four boards");
    // Whole millimetres, one pitch, and the leftover of the division in the far air (X135).
    assert!(air.0.fract() == 0.0 && air.1.fract() == 0.0, "both airs are whole millimetres: {air:?}");
    assert!(air.1 >= air.0 && air.1 - air.0 < 4.0, "the far air takes the leftover: {air:?}");
    assert_eq!(harness.revision(), before, "a typed count writes nothing until the click");
}

#[test]
fn the_hand_names_the_count_and_a_zero_gives_it_back() {
    // U128: the count follows the hand — one board at the middle of the void and every board that
    // fits at its wall — and a twitch of the mouse moves nothing. A typed number wins, and a typed
    // zero hands the count back to the hand, the rule every field of this editor keeps.
    let (mut harness, middle, _higher) = evenly_harness("frame-fill-row-hand");
    let (product, near_wall, mid) = {
        let document = harness.app.tabs.active();
        let project = document.session.project();
        let product = document.session.active_product().expect("the frame is open");
        let envelope = project.container(product).and_then(|product| product.envelope()).expect("an envelope");
        let size = geom::DVec3::new(
            envelope.x().millimetres_f64(),
            envelope.y().millimetres_f64(),
            envelope.z().millimetres_f64(),
        );
        let placement = project.world_placement(product).expect("a frame");
        let rect = document.scene_rect().expect("the scene has a rectangle");
        let camera = document.camera();
        let mid = placement.transform_point(geom::DVec3::new(size.x * 0.5, size.y * 0.5, size.z * 0.5));
        let wall = placement.transform_point(geom::DVec3::new(size.x * 0.5, size.y * 0.5, size.z * 0.95));
        let at = |point| gizmo_math::screen_point(camera, rect, point).expect("the void is on screen");
        (product, at(wall), at(mid))
    };
    let _ = (product, middle);
    let count_at = |harness: &mut Harness, at: egui::Pos2| {
        harness.hover(at);
        harness.settle();
        harness.app.tabs.active().fill_gizmo.row().and_then(|row| row.plan.as_ref().ok()).map(|plan| plan.count)
    };
    let at_middle = count_at(&mut harness, mid).expect("the middle of the void spreads a row");
    let at_wall = count_at(&mut harness, near_wall).expect("the wall spreads a row");
    assert!(at_wall > at_middle, "the hand asks for more towards the wall: {at_middle} then {at_wall}");

    // A move of a few points moves nothing: the count in force stays until the hand crosses a step.
    let steady = harness.app.tabs.active().fill_gizmo.row().and_then(|row| row.plan.as_ref().ok()).map(|p| p.count);
    let nudge = count_at(&mut harness, near_wall + egui::vec2(0.0, 2.0));
    assert_eq!(nudge, steady, "a twitch of the mouse leaves the count alone");

    // A typed number wins, and a zero gives the hand back.
    let ctx = harness.context();
    let type_count = |harness: &mut Harness, value: f64| {
        harness.app.tabs.active_mut().apply_tool_outcome(
            &ctx,
            ui::ToolOutcome {
                edits: vec![ui::ToolEdit { param: ui::ToolParam::Count, value, scope: None }],
                ..ui::ToolOutcome::default()
            },
        );
        harness.settle();
        harness.app.tabs.active().fill_gizmo.row().and_then(|row| row.count)
    };
    assert_eq!(type_count(&mut harness, 4.0), Some(4), "a typed count is the row's number");
    assert_eq!(type_count(&mut harness, 0.0), None, "a zero gives the count back to the hand");
    let back = harness.app.tabs.active().fill_gizmo.row().and_then(|row| row.plan.as_ref().ok()).map(|p| p.count);
    assert_eq!(back, steady, "and the row is the hand's number again");
}

#[test]
fn an_escape_leaves_the_live_row_and_writes_nothing() {
    // U128, X143: a row that was never clicked into being has no draft to drop. The plate took the
    // keyboard from the pointer but no number was typed, so it is not a promise: one Escape leaves
    // the tool, and the ghosts it drew wrote nothing — no node, no revision, no undo entry.
    let (mut harness, pointer, _higher) = evenly_harness("frame-fill-row-escape");
    let before = harness.revision();
    harness.hover(pointer);
    harness.settle();
    assert!(harness.app.tabs.active().fill_gizmo.row().is_some(), "the pointer spread a live row");
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.settle();

    let document = harness.app.tabs.active();
    assert!(document.editor.fill_arm().is_none(), "one Escape leaves the tool");
    assert!(document.distances.is_none(), "and drops the field it took the keyboard in");
    assert_eq!(harness.revision(), before, "a cancelled row writes no revision");
    let product = document.session.active_product().expect("the frame is still open");
    assert!(
        document.session.project().container(product).expect("the frame").children().is_empty(),
        "a cancelled row leaves no node"
    );
}

#[test]
fn the_panel_tools_menu_offers_finish_and_the_row_leaves_the_tool() {
    // X143: the panel cell keeps the tool armed after a board, so a maker who is done needs a way
    // out that is not the keyboard. The fill's own menu carries it as its last row, and the press
    // leaves the tool exactly as Escape does: no node, no revision, no undo entry.
    let (mut harness, pointer, _higher) = evenly_harness("frame-fill-menu-finish");
    let before = harness.revision();
    let undo = harness.app.tabs.active().can_undo();
    harness.hover(pointer);
    harness.settle();
    assert!(harness.app.tabs.active().editor.fill_arm().is_some(), "the fill is armed");

    harness.click(pointer, egui::PointerButton::Secondary);
    let menu = harness.app.tabs.active().menu_rect().expect("a right click opens the operation's menu");
    let finish = harness
        .drawn_rects
        .iter()
        .find(|(rect, text)| menu.contains_rect(*rect) && *text == Message::FillFinish.text(Lang::En))
        .map(|(rect, _)| rect.center())
        .expect("the menu draws the way out");

    harness.click(finish, egui::PointerButton::Primary);
    let document = harness.app.tabs.active();
    assert!(document.editor.fill_arm().is_none(), "the row leaves the tool");
    assert!(document.distances.is_none(), "and takes the plates and the ghost with it");
    assert!(document.menu_rect().is_none(), "the press closes the menu it was chosen from");
    assert_eq!(harness.revision(), before, "leaving the tool writes nothing");
    assert_eq!(document.can_undo(), undo, "and adds no undo entry");
}

#[test]
fn a_typed_gap_returns_to_the_pointer_before_escape_leaves_the_panel_tool() {
    // ADR 0103 keeps its order for a number the maker typed: it is a promise, so the first Escape
    // gives that direction back and the tool stays armed; the second Escape leaves it, whether or
    // not the hand moved in between (X143). Nothing was written on either press.
    let (mut harness, pointer, _higher) = evenly_harness("frame-fill-typed-escape");
    let before = harness.revision();
    let undo = harness.app.tabs.active().can_undo();
    harness.hover(pointer);
    harness.settle();
    type_into_field(&mut harness, "80");
    assert!(
        harness.app.tabs.active().distances.as_ref().is_some_and(|measured| measured.has_number()),
        "the typed air is pinned"
    );

    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.settle();
    let document = harness.app.tabs.active();
    assert!(document.editor.fill_arm().is_some(), "the typed number goes back to the pointer first");
    assert!(
        document.distances.as_ref().is_some_and(|measured| !measured.has_number()),
        "and the pin is gone, so the hand drives the row again"
    );

    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.settle();
    assert!(harness.app.tabs.active().editor.fill_arm().is_none(), "the next Escape leaves the tool");
    assert_eq!(harness.revision(), before, "neither press wrote anything");
    assert_eq!(harness.app.tabs.active().can_undo(), undo, "and neither added an undo entry");
}

#[test]
fn a_typed_distance_places_the_fill_exactly_and_the_click_creates_it() {
    // An empty scene: the sample session's loose parts stand inside a frame created at the
    // origin, and a void holding a part is refused by the niche (ADR 0106).
    let mut harness = Harness::with_session("frame-fill-typed", crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    harness.app.product_card.start();
    harness.settle();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);

    let (product, pointer, away) = {
        let document = harness.app.tabs.active_mut();
        let product = document.session.active_product().expect("the card opens the frame");
        let project = document.session.project();
        let envelope = project.container(product).and_then(|product| product.envelope()).expect("an envelope");
        let size = geom::DVec3::new(
            envelope.x().millimetres_f64(),
            envelope.y().millimetres_f64(),
            envelope.z().millimetres_f64(),
        );
        let placement = project.world_placement(product).expect("a frame");
        let centre = placement.transform_point(size * 0.5);
        // A point inside the void, off the centre line the two distance fields sit on, so the
        // creating click never lands on a plate.
        let away = placement.transform_point(geom::DVec3::new(size.x * 0.2, size.y * 0.2, size.z * 0.5));
        let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
        let camera = document.camera();
        let pointer = gizmo_math::screen_point(camera, rect, centre).expect("the frame is on screen");
        let away = gizmo_math::screen_point(camera, rect, away).expect("the left face is on screen");
        assert!(rect.contains(pointer) && rect.contains(away), "{away:?} in {rect:?}");
        document
            .editor
            .arm_fill(&document.session, ClassCode::HORIZONTAL_PANEL, model::FillMode::Fit, Lang::En)
            .expect("the shelf fill arms inside the open frame");
        (product, pointer, away)
    };
    assert_eq!(product, harness.app.tabs.active().session.active_product().expect("the open frame"));

    // The pointer measures the void and the low row takes the keyboard without a click, so the
    // maker types into the number the gesture is driving.
    harness.run(vec![egui::Event::PointerMoved(pointer)]);
    harness.settle();
    let plates = harness.app.tabs.active().distance_plate_rects();
    let low = plates[0].expect("the low gap's field drew in the middle of its run");
    assert!(screen().contains_rect(low), "the field is on screen: {low:?}");
    assert!(!texts_at(&harness, low.center()).is_empty(), "the field shows the number it holds");
    harness.run(vec![egui::Event::Text("120".to_owned())]);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);

    // Typing and Enter pinned the low face at 120 mm: no document write has happened yet.
    let (before, ghost) = {
        let document = harness.app.tabs.active();
        let ghost = document.fill_gizmo.ghost().cloned().expect("the ghost is still measured");
        assert!((ghost.placement.translation().z - 120.0).abs() < 1.0e-9, "{:?}", ghost.placement);
        (harness.revision(), ghost)
    };
    let document = harness.app.tabs.active();
    assert_eq!(document.session.project().revision(), before, "the overlay writes nothing");

    // Moving the pointer away does not follow it: the pinned face stays where the number put it.
    harness.run(vec![egui::Event::PointerMoved(away)]);
    let still = harness.app.tabs.active().fill_gizmo.ghost().cloned().expect("the ghost stays");
    assert!((still.placement.translation().z - 120.0).abs() < 1.0e-9, "{:?}", still.placement);
    assert_eq!(still.placement, ghost.placement, "a pinned distance holds the pointer out");

    harness.click(away, egui::PointerButton::Primary);
    let document = harness.app.tabs.active();
    let created = document.editor.selected_node().expect("the click created a part");
    let panel = document.session.project().panel(created).expect("it is a panel");
    assert!((panel.placement().translation().z - 120.0).abs() < 1.0e-9, "{:?}", panel.placement());
    assert_eq!(panel.placement(), ghost.placement, "the click writes exactly the pinned ghost");
    assert_eq!(document.session.project().parent_of(created), Some(product));
    assert!(harness.revision() > before, "the click is the one write of the gesture");

    let document = harness.app.tabs.active_mut();
    document.session.undo().expect("one undo step");
    assert!(document.session.project().panel(created).is_none(), "one undo removes the pinned part");
}

/// The on-screen display is one switch and one block: the corner names the camera and the scene's
/// cost only while the switch is on, and the block outlives the cube above it (U106).
#[test]
fn the_display_block_hangs_in_the_corner_while_its_switch_is_on() {
    let mut harness = Harness::new("osd_block");
    let chrome = harness.settle();
    let scene = harness.app.tabs.active().scene_rect().expect("the frame gave the views a rectangle");
    assert!(crate::gizmo::widget_rect(scene, &chrome).is_some(), "the corner has room for the block");
    assert!(
        !harness.drawn.iter().any(|text| text.contains(" objects · ")),
        "the block is off until the switch is turned on: {:?}",
        harness.drawn
    );

    harness.app.shell.cluster.show_osd = true;
    harness.settle();
    let text = harness.drawn.join("\n");
    assert!(text.contains("Pitch "), "the block names the camera the view draws with: {text}");
    assert!(text.contains(" objects · "), "and what the frame costs to draw: {text}");
    assert!(text.contains(" triangles"), "including the triangle count: {text}");

    // The cube and the block are two switches: a maker who wants the corner free for the model can
    // keep the numbers and drop the widget, which is the whole point of the second switch.
    harness.app.shell.cluster.show_widget = false;
    harness.settle();
    let text = harness.drawn.join("\n");
    assert!(text.contains("Pitch "), "the block stays when the cube goes: {text}");
}

#[test]
fn the_square_marks_the_work_area_only() {
    // The owner's rule: the custom square is the pointer of the scene rectangle, and the system
    // cursor is the affordance of every panel, widget, field and resizing border. A menu keeps the
    // arrow too, because the square would cover the row it is meant to pick (X41).
    let mut harness = Harness::new("frame-work-cursor");
    let chrome = harness.settle();
    let scene = harness.scene();
    let centre = scene.center();
    assert_eq!(
        harness.ctx.layer_id_at(centre).map(|layer| layer.order),
        Some(egui::Order::Background),
        "the scene is the background layer the square belongs to"
    );
    harness.hover(centre);
    assert_eq!(harness.cursor, egui::CursorIcon::None, "the scene hides the system arrow");
    let cursor = harness.app.shell.work_cursor.expect("the shell drew its own cursor");
    assert_eq!(cursor.square.center(), centre, "the square sits on the point the click lands on");
    assert_eq!(cursor.dot.center(), centre, "and so does its centre dot");
    assert!(cursor.crosshair.is_none(), "a fresh workspace draws the square alone");

    // A side panel is a system surface: the arrow comes back and no square is painted on it.
    let tree = chrome.panels.left.expect("the scene tree is up");
    let on_panel = egui::pos2(tree.center().x, tree.bottom() - 12.0);
    harness.hover(on_panel);
    assert_eq!(harness.cursor, egui::CursorIcon::Default, "a panel keeps the system arrow");
    assert!(harness.app.shell.work_cursor.is_none(), "and draws no square over its widgets");

    // The floating cluster is a toolbar, not the work area, even though it hangs over the scene.
    let on_cluster = egui::pos2(scene.center().x, scene.bottom() - ui::theme::FLOATING_OFFSET - 8.0);
    assert_eq!(
        harness.ctx.layer_id_at(on_cluster).map(|layer| layer.order),
        Some(egui::Order::Middle),
        "the point is on the floating cluster, not on the scene behind it"
    );
    harness.hover(on_cluster);
    assert_eq!(harness.cursor, egui::CursorIcon::Default, "the cluster keeps the system arrow");
    assert!(harness.app.shell.work_cursor.is_none(), "and draws no square over the toolbar");

    // The corner orientation widget is a widget drawn inside the work area: it keeps the arrow too.
    let widget = crate::gizmo::widget_rect(scene, &chrome).expect("the corner widget has a free corner");
    let on_widget = widget.center();
    harness.hover(on_widget);
    assert_eq!(harness.cursor, egui::CursorIcon::Default, "the corner widget keeps the system arrow");
    assert!(harness.app.shell.work_cursor.is_none(), "and draws no square over the widget");

    // An armed drawing tool keeps the square inside the work area; a contour is drawn at the point
    // the square names.
    harness.press(egui::Key::C, egui::Modifiers::NONE);
    harness.hover(centre);
    assert_eq!(harness.cursor, egui::CursorIcon::None, "a contour tool keeps the shell's square");
    assert!(harness.app.shell.work_cursor.is_some(), "and the square is painted");

    // A frame's own gesture does the same: its base is the sketch's figure, so the square marks the
    // work area for it and for the pull that follows.
    {
        let document = harness.app.tabs.active_mut();
        document.editor.start_product_box_drawing(DrawTool::Rectangle);
        document.editor.drawing_point([testkit::millimetres(0), testkit::millimetres(0)]).expect("the anchor");
        document.editor.drawing_point([testkit::millimetres(600), testkit::millimetres(400)]).expect("the base");
        document.editor.start_product_pull(Lang::En).expect("the pull starts");
    }
    harness.hover(centre);
    assert_eq!(harness.cursor, egui::CursorIcon::None, "a frame tool keeps the shell's square");
    assert!(harness.app.shell.work_cursor.is_some(), "and the square is painted");

    // A modal is a system surface: the arrow comes back and no square covers its fields.
    harness.app.product_card.start();
    harness.frame();
    harness.hover(screen().center());
    assert_eq!(harness.cursor, egui::CursorIcon::Default, "a modal keeps the system arrow");
    assert!(harness.app.shell.work_cursor.is_none(), "and draws no square over its fields");

    // Closing the card gives the square back to the scene.
    harness.app.product_card.close();
    harness.hover(centre);
    assert_eq!(harness.cursor, egui::CursorIcon::None, "the scene gets the square back");
    assert!(harness.app.shell.work_cursor.is_some(), "and the square is painted again");
}

#[test]
fn the_render_place_keeps_the_system_arrow_over_its_own_surfaces() {
    // X138: the render place draws no scene, but the document still carries the scene rectangle of
    // the viewport the place replaced, so the shell painted its square and crosshair over the rail
    // of numbers and the air beside the picture. A place that picks, drags and draws nothing is not
    // a work surface: the system arrow stays everywhere in it, the picture included.
    let mut harness = Harness::new("frame-render-place-cursor");
    harness.settle();
    let scene = harness.scene();
    harness.hover(scene.center());
    assert_eq!(harness.cursor, egui::CursorIcon::None, "the viewport draws the shell's square");

    harness.app.handle_header_action(crate::header::HeaderAction::Render, &harness.ctx);
    harness.frame();
    let save = harness
        .drawn_rects
        .iter()
        .find(|(_, word)| word.as_str() == Message::RenderCardShot.text(text::Lang::En))
        .map(|(rect, _)| rect.center())
        .expect("the rail draws its Shot section inside the old work area");
    // The rail's cards are a column on the right of the place, and the air beside the picture is
    // the place's own. Both stand inside the rectangle the viewport had before the place opened:
    // the rail's right gutter is air no card covers.
    let rail = egui::pos2(scene.right() - 4.0, save.y);
    let air = egui::pos2(scene.left() + 20.0, save.y);
    for (at, surface) in [(rail, "the rail"), (air, "the air beside the picture")] {
        assert!(scene.contains(at), "{surface} stands inside the old work area: {at:?} in {scene:?}");
        assert!(screen().contains(at), "and on screen: {at:?}");
        harness.hover(at);
        assert_eq!(harness.cursor, egui::CursorIcon::Default, "{surface} keeps the system arrow");
        assert!(harness.app.shell.work_cursor.is_none(), "and draws no square over {surface}");
    }

    // The document tab goes back to the viewport, and the square marks the work area again.
    harness.app.handle_header_action(crate::header::HeaderAction::Render, &harness.ctx);
    harness.settle();
    harness.hover(harness.scene().center());
    assert_eq!(harness.cursor, egui::CursorIcon::None, "the viewport gets the shell's square back");
    assert!(harness.app.shell.work_cursor.is_some(), "and the square is painted again");
}

#[test]
fn the_work_cursor_is_sized_by_the_settings_and_its_crosshair_spans_the_view() {
    // The size is a hand's preference with two ends that must both work (U88): the smallest square
    // a hand can still grab, and the largest that does not hide the part under the pointer.
    let mut harness = Harness::new("frame-work-cursor-size");
    harness.settle();
    let centre = harness.scene().center();
    harness.app.settings.pointer.cursor_size = ui::settings::MIN_CURSOR_POINTS;
    harness.hover(centre);
    let small = harness.app.shell.work_cursor.expect("the scene draws its cursor");
    let smallest = f32::from(u16::try_from(ui::settings::MIN_CURSOR_POINTS).expect("a small constant"));
    assert_eq!(small.square.width(), smallest, "the setting is the square's side, in points");
    assert_eq!(small.square.center(), centre, "the smallest square is still centred");

    harness.app.settings.pointer.cursor_size = ui::settings::MAX_CURSOR_POINTS;
    harness.app.settings.pointer.crosshair = true;
    let view = harness.scene();
    harness.hover(view.center());
    let large = harness.app.shell.work_cursor.expect("the scene draws its cursor");
    let largest = f32::from(u16::try_from(ui::settings::MAX_CURSOR_POINTS).expect("a small constant"));
    assert_eq!(large.square.width(), largest, "the largest square is the setting, not a multiple of it");
    assert_eq!(large.square.center(), view.center(), "and it is centred on the pointer");
    let [horizontal, vertical] = large.crosshair.expect("the switch draws both arms");
    assert_eq!((horizontal.left(), horizontal.right()), (view.left(), view.right()), "one hairline spans the width");
    assert_eq!(horizontal.center().y, view.center().y, "and it passes through the pointer");
    assert!(horizontal.height() > 0.0, "an arm is a stroke wide, or the view would carry no line at all");
    assert_eq!((vertical.top(), vertical.bottom()), (view.top(), view.bottom()), "the other spans the height");
    assert_eq!(vertical.center().x, view.center().x, "and passes through the pointer too");
    assert!(vertical.width() > 0.0, "and both arms are painted, not only the horizontal one");
}

/// Every text the last frame drew inside `rect`.
/// The words drawn within one plate's own reach of `at`, in points.
///
/// A plate is a frame around one number, and the frame's rectangle is laid out a frame after the
/// field it holds, so a test reads the words where the number is drawn and not where the frame was
/// reported (U128).
fn texts_at(harness: &Harness, at: egui::Pos2) -> Vec<String> {
    const REACH: f32 = 60.0;
    harness
        .drawn_rects
        .iter()
        .filter(|(rect, _)| rect.center().distance(at) <= REACH)
        .map(|(_, text)| text.clone())
        .collect()
}

fn texts_inside(harness: &Harness, rect: egui::Rect) -> Vec<String> {
    harness.drawn_rects.iter().filter(|(at, _)| rect.contains_rect(*at)).map(|(_, text)| text.clone()).collect()
}

/// The armed tool's card and the inspector show one draft (U97, ADR 0119).
///
/// Every word the card drew must appear in the inspector: both read the same values, so a number
/// that disagreed would be a second source of truth rather than a copy.
fn assert_the_card_and_the_inspector_agree(harness: &Harness, chrome: &Chrome) {
    let document = harness.app.tabs.active();
    let card = document.tool_card_rect().expect("the armed tool drew its card");
    let inspector = chrome.panels.right.expect("the inspector is on");
    assert!(screen().contains_rect(card), "the card is on screen: {card:?}");
    let in_card = texts_inside(harness, card);
    let in_inspector = texts_inside(harness, inspector);
    assert!(!in_card.is_empty(), "the card drew its rows: {card:?}");
    for text in &in_card {
        assert!(
            in_inspector.contains(text),
            "the inspector mirrors {text:?}: card {in_card:?}, inspector {in_inspector:?}"
        );
    }
}

#[test]
fn a_frame_shows_its_height_in_the_card_and_the_inspector_and_they_never_disagree() {
    let mut harness = Harness::with_session("frame-tool-card-box", crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    let mm = testkit::millimetres;
    {
        let document = harness.app.tabs.active_mut();
        document.editor.start_product_box_drawing(DrawTool::Rectangle);
        document.editor.drawing_point([mm(0), mm(0)]).expect("the anchor");
        document.editor.drawing_point([mm(300), mm(200)]).expect("the base");
        document.editor.start_product_pull(Lang::En).expect("the pull starts");
        document.editor.pull_box_height(mm(120)).expect("the pull");
    }
    let chrome = harness.settle();
    let document = harness.app.tabs.active();
    let card = document.tool_card_rect().expect("the height pull draws its card");
    let in_card = texts_inside(&harness, card);
    assert!(in_card.iter().any(|text| text == "120"), "the card shows the pulled height: {in_card:?}");
    assert!(
        in_card.iter().any(|text| text == "H"),
        "and the one letter names it, exactly as the solid's pull does: {in_card:?}"
    );
    assert_the_card_and_the_inspector_agree(&harness, &chrome);
}

#[test]
fn a_fill_shows_its_two_gaps_on_their_arrows_and_the_inspector_never_disagrees() {
    let mut harness =
        Harness::with_session("frame-tool-card-fill", crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    harness.app.product_card.start();
    harness.settle();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);

    let pointer = {
        let document = harness.app.tabs.active_mut();
        let product = document.session.active_product().expect("the card opens the frame");
        let project = document.session.project();
        let envelope = project.container(product).and_then(|product| product.envelope()).expect("an envelope");
        let size = geom::DVec3::new(
            envelope.x().millimetres_f64(),
            envelope.y().millimetres_f64(),
            envelope.z().millimetres_f64(),
        );
        let centre = project.world_placement(product).expect("a frame").transform_point(size * 0.5);
        let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
        let pointer = gizmo_math::screen_point(document.camera(), rect, centre).expect("the frame is on screen");
        document
            .editor
            .arm_fill(&document.session, ClassCode::HORIZONTAL_PANEL, model::FillMode::Fit, Lang::En)
            .expect("the shelf fill arms inside the open frame");
        pointer
    };
    harness.hover(pointer);
    let chrome = harness.settle();
    let document = harness.app.tabs.active();
    // U128: no card at the pointer — each gap is one number in the middle of the arrow that
    // measures it, and the arrow itself says which gap it is.
    assert!(document.tool_card_rect().is_none(), "the fill draws no card");
    let plates = document.distance_plate_rects();
    for (index, plate) in plates.iter().enumerate() {
        let plate = plate.unwrap_or_else(|| panic!("gap {index} drew its field"));
        assert!(screen().contains_rect(plate), "the field is on screen: {plate:?}");
    }
    // The two numbers the inspector writes are the two the scene draws: one source of truth, two
    // surfaces (ADR 0103, U128).
    let inspector = chrome.panels.right.expect("the inspector is on");
    let in_inspector = texts_inside(&harness, inspector);
    let scene = texts_inside(&harness, screen());
    for word in ["Low gap", "High gap"] {
        let at = in_inspector.iter().position(|text| text == word).unwrap_or_else(|| panic!("{word} is listed"));
        let value = in_inspector.get(at + 1).unwrap_or_else(|| panic!("{word} shows a number"));
        assert!(scene.contains(value), "the scene draws {value:?} where the inspector writes it: {scene:?}");
    }
}

/// A scene holding one extruded body: a 600 x 400 mm rectangle pulled 18 mm, and its id.
fn one_body() -> (engine::Session, Id) {
    use model::{Constructive, Container, Geometry, Path, Placement, Project};
    let mm = testkit::millimetres;
    let root = Container::new(Id::new(1).expect("an id"), "Scene", Placement::IDENTITY, Vec::new());
    let mut project = Project::new(root).expect("an empty project");
    let ring = Path::rectangle([mm(0), mm(0)], [mm(600), mm(400)]).expect("a rectangle");
    let body = Constructive::extrude(ring, mm(18)).expect("a body");
    let id = project
        .add_object(project.root().id(), "Body", Placement::IDENTITY, Geometry::Constructive(body))
        .expect("the body is added");
    (engine::Session::with_directory(project, testkit::sample_catalog()), id)
}

#[test]
fn a_pull_shows_its_height_in_the_card_and_the_inspector_and_they_never_disagree() {
    let (session, body) = one_body();
    let mut harness = Harness::with_session("frame-tool-card-pull", session);
    harness.settle();
    {
        let document = harness.app.tabs.active_mut();
        document.editor.select_node(Some(body));
        document.extrude_gizmo.start(body, testkit::millimetres(40));
    }
    harness.run(vec![egui::Event::PointerMoved(harness.scene().center())]);
    let chrome = harness.settle();
    let document = harness.app.tabs.active();
    let card = document.tool_card_rect().expect("the pull draws its card");
    let in_card = texts_over(&harness, card);
    assert!(in_card.iter().any(|text| text == "40"), "the card shows the pulled height: {in_card:?}");
    assert_the_card_and_the_inspector_agree(&harness, &chrome);
}

/// A harness holding one extruded body with its pull open at `height`, and the body's id.
fn pulling(name: &str, height: units::Length) -> (Harness, Id) {
    let (session, body) = one_body();
    let mut harness = Harness::with_session(name, session);
    harness.settle();
    {
        let document = harness.app.tabs.active_mut();
        document.editor.select_node(Some(body));
        document.extrude_gizmo.start(body, height);
    }
    harness.run(vec![egui::Event::PointerMoved(harness.scene().center())]);
    harness.settle();
    (harness, body)
}

/// Every text the last frame drew over `rect`, by where its middle landed.
///
/// A focused field paints its number through a text edit, whose glyph rectangle can overhang the
/// card by a point or two, so a test that asks what a card *shows* reads the words over it rather
/// than the shapes wholly inside it.
fn texts_over(harness: &Harness, rect: egui::Rect) -> Vec<String> {
    harness.drawn_rects.iter().filter(|(at, _)| rect.contains(at.center())).map(|(_, text)| text.clone()).collect()
}

/// The height the document holds for an extruded body.
fn body_height(harness: &Harness, body: Id) -> Option<units::Length> {
    harness
        .app
        .tabs
        .active()
        .session
        .project()
        .object(body)
        .and_then(|node| node.geometry().as_constructive())
        .and_then(model::Constructive::height)
}

#[test]
fn the_extrusion_card_is_one_lettered_field_with_no_tick_or_cross() {
    // U104: the owner wants the pull's plate to be a number, not a dialog. `H` names it, no unit
    // repeats it, no word sits above it, and the gesture's own keys are its commit and its cancel —
    // so the card draws no ✓ and no ✕ and the field is the only control it holds.
    let (harness, _) = pulling("frame-tool-card-pull-lettered", testkit::millimetres(40));
    let card = harness.app.tabs.active().tool_card_rect().expect("the pull draws its card");
    let mut texts = texts_over(&harness, card);
    texts.sort();
    assert_eq!(texts, ["40", "H"], "one field, lettered and without a unit or a title");
    let buttons: Vec<&str> = harness
        .faces
        .iter()
        .filter(|(_, _, rect)| card.contains_rect(*rect))
        .map(|(_, name, _)| name.as_str())
        .collect();
    assert!(buttons.is_empty(), "the card offers no tick and no cross: {buttons:?}");
}

#[test]
fn the_extrusion_field_commits_with_enter_and_cancels_with_escape() {
    // The field is the only control, so the keys are the whole commit path: Enter writes the height
    // once and Escape drops the pull without touching the document.
    let (mut harness, body) = pulling("frame-tool-card-pull-enter", testkit::millimetres(40));
    let revision = harness.revision();
    harness.run(vec![egui::Event::Text("55".to_owned())]);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    let document = harness.app.tabs.active();
    assert!(!document.extrude_gizmo.is_active(), "Enter commits the pull");
    assert_eq!(body_height(&harness, body), Some(testkit::millimetres(55)), "at the typed height");
    assert_eq!(
        document.session.project().revision(),
        revision.checked_next().expect("a revision"),
        "one command, not one per frame"
    );
    assert!(document.session.can_undo(), "and one undo entry");

    let (mut harness, body) = pulling("frame-tool-card-pull-escape", testkit::millimetres(40));
    let document = harness.app.tabs.active();
    let committed = body_height(&harness, body);
    let revision = document.session.project().revision();
    harness.run(vec![egui::Event::Text("55".to_owned())]);
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    let document = harness.app.tabs.active();
    assert!(!document.extrude_gizmo.is_active(), "Escape cancels the pull");
    assert_eq!(harness.revision(), revision, "and writes nothing");
    assert_eq!(body_height(&harness, body), committed, "the body keeps the height the document holds");
}

#[test]
fn a_press_inside_the_card_is_chrome_and_never_a_pick_or_a_finish() {
    let (session, body) = one_body();
    let mut harness = Harness::with_session("frame-tool-card-chrome", session);
    harness.settle();
    {
        let document = harness.app.tabs.active_mut();
        document.editor.select_node(Some(body));
        document.extrude_gizmo.start(body, testkit::millimetres(40));
    }
    harness.run(vec![egui::Event::PointerMoved(harness.scene().center())]);
    harness.settle();
    let (card, revision) = {
        let document = harness.app.tabs.active();
        (document.tool_card_rect().expect("the pull draws its card"), harness.revision())
    };
    // The card floats over the scene, so the press belongs to its field: the pull stays open and
    // the document keeps its revision (ADR 0080, ADR 0119).
    harness.click(card.center(), egui::PointerButton::Primary);
    let document = harness.app.tabs.active();
    assert!(document.extrude_gizmo.is_active(), "a press on the card never finishes the pull");
    assert_eq!(harness.revision(), revision, "and never writes a document");
    assert!(document.tool_card_rect().is_some(), "the card is still there, holding the keyboard");
}

#[test]
fn escape_closes_the_card_and_writes_nothing() {
    let mut harness =
        Harness::with_session("frame-tool-card-escape", crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    let mm = testkit::millimetres;
    {
        let document = harness.app.tabs.active_mut();
        document.editor.start_product_box_drawing(DrawTool::Rectangle);
        document.editor.drawing_point([mm(0), mm(0)]).expect("the anchor");
        document.editor.drawing_point([mm(300), mm(200)]).expect("the base");
        document.editor.start_product_pull(Lang::En).expect("the pull starts");
        document.editor.pull_box_height(mm(120)).expect("the pull");
    }
    harness.run(vec![egui::Event::PointerMoved(harness.scene().center())]);
    harness.settle();
    let before = harness.revision();
    assert!(harness.app.tabs.active().tool_card_rect().is_some(), "the card is up before the key");
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    let document = harness.app.tabs.active();
    assert!(document.editor.box_draft().is_none(), "Escape drops the draft");
    assert!(document.tool_card_rect().is_none(), "and its card goes with it");
    assert_eq!(harness.revision(), before, "a cancelled draft writes nothing");
}

#[test]
fn the_ruler_measures_two_points_and_writes_nothing() {
    // U98, ADR 0118: the ruler is an atom. Two clicks fix a length, a third starts a new
    // measurement, and Escape leaves it — with no revision, no undo entry and no document field.
    let session = crate::scene_build::empty_session().expect("an empty scene builds");
    let mut harness = Harness::with_session("frame-measure", session);
    harness.settle();
    let revision = harness.revision();
    assert!(!harness.app.tabs.active().can_undo(), "an empty scene has no history");

    harness.press(egui::Key::M, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.measure().is_some(), "M arms the ruler");
    assert!(
        harness.drew(Message::MeasureFirstPoint.text(Lang::En)),
        "the bar says what to click first: {:?}",
        harness.drawn
    );

    let scene = harness.scene();
    harness.click(scene.center() - egui::vec2(120.0, 40.0), egui::PointerButton::Primary);
    let first = {
        let measure = harness.app.tabs.active().editor.measure().expect("the ruler is armed");
        assert_eq!(measure.stage(), MeasureStage::Second, "the first click places the first point");
        measure.first().expect("the first click is stored")
    };
    assert_eq!(first[2], Length::ZERO, "an empty scene measures on the work plane");
    for axis in first {
        assert_eq!(axis.micrometres() % 10_000, 0, "the grid snapped the point: {axis}");
    }
    assert!(
        matches!(harness.app.tabs.active().measure_gizmo.hover().and_then(|hover| hover.kind), Some(SnapKind::Grid)),
        "the marker says the grid captured the pointer"
    );

    harness.click(scene.center() + egui::vec2(140.0, 40.0), egui::PointerButton::Primary);
    let value = {
        let measure = harness.app.tabs.active().editor.measure().expect("the ruler is armed");
        assert_eq!(measure.stage(), MeasureStage::Measured, "the second click fixes the value");
        measure.value().expect("two points make a length")
    };
    assert!(value.is_positive(), "the two clicks are a real distance: {value}");
    assert!(harness.drew(&value.to_string()), "the status bar shows the length: {:?}", harness.drawn);
    assert!(
        harness.drew(Message::MeasureAgain.text(Lang::En)),
        "and says the next click starts over: {:?}",
        harness.drawn
    );

    // The third click starts a new measurement instead of extending the last one.
    harness.click(scene.center() + egui::vec2(30.0, 100.0), egui::PointerButton::Primary);
    let measure = harness.app.tabs.active().editor.measure().expect("the ruler is still armed");
    assert_eq!(measure.stage(), MeasureStage::Second, "the third click starts a new measurement");
    assert_eq!(measure.value(), Some(Length::ZERO), "and it begins at its own point");
    assert_eq!(harness.revision(), revision, "the ruler writes no document");
    assert!(!harness.app.tabs.active().can_undo(), "and no undo entry");

    // Escape leaves the tool; nothing was written, so there is nothing to undo.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.measure().is_none(), "Escape leaves the ruler");
    assert!(harness.app.tabs.active().measure_gizmo.hover().is_none(), "and drops its point");
    assert_eq!(harness.revision(), revision, "Escape writes nothing");
    assert!(!harness.app.tabs.active().can_undo(), "and the history stays empty");
}

#[test]
fn the_niche_is_a_tool_the_ribbon_arms_and_the_fill_reads() {
    // U99, ADR 0118: the niche is a tool of its own. The Furniture cell arms it, the pointer names the
    // cell the status bar prints, Escape leaves it without a document change — and the fill, armed at
    // the same pointer, plans its part from the very cell the niche tool named.
    let mut harness = Harness::with_session("frame-niche", crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    let draft = ui::product_card::ProductDraft {
        envelope: Envelope::new(testkit::millimetres(600), testkit::millimetres(560), testkit::millimetres(720))
            .expect("a valid box"),
        class: ClassCode::GENERAL_PRODUCT,
    };
    harness.app.tabs.active_mut().create_product(draft, Lang::En).expect("create the frame");
    let revision = harness.revision();

    // The pointer sits on the middle of the reserved box, which is the whole void of an empty piece.
    let product = harness.app.tabs.active().session.active_product().expect("the frame is open");
    let pointer = {
        let document = harness.app.tabs.active();
        let project = document.session.project();
        let envelope = project.container(product).and_then(|product| product.envelope()).expect("an envelope");
        let size = geom::DVec3::new(
            envelope.x().millimetres_f64(),
            envelope.y().millimetres_f64(),
            envelope.z().millimetres_f64(),
        );
        let centre = project.world_placement(product).expect("a frame").transform_point(size * 0.5);
        let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
        gizmo_math::screen_point(document.camera(), rect, centre).expect("the frame is on screen")
    };

    // The ribbon has no niche cell any more (U123): the empty space is an atom, armed by its key and
    // by the open product's own context menu.
    harness.press(egui::Key::V, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.void_armed(), "the niche key arms the tool");
    assert_eq!(harness.revision(), revision, "arming it writes nothing");

    harness.hover(pointer);
    let measured = {
        let document = harness.app.tabs.active();
        let void = document.editor.void();
        assert_eq!(void.product(), Some(product), "the pointer names the open product's void");
        let size = ["600", "560", "720"].map(|side| format!("{side} mm"));
        let text = Message::VoidSize.with(Lang::En, [Message::StatusSize.with(Lang::En, size)]);
        assert!(harness.drew(&text), "the status bar names the cell the pointer holds: {:?}", harness.drawn);
        assert!(harness.drew(Message::VoidHint.text(Lang::En)), "and says what to do next: {:?}", harness.drawn);
        void.niche().cloned().expect("the pointer names a cell")
    };
    assert_eq!(harness.revision(), revision, "measuring the void writes nothing");

    // Escape leaves the tool and drops the cell it named; the document never changed.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!harness.app.tabs.active().editor.void_armed(), "Escape leaves the niche tool");
    assert!(harness.app.tabs.active().editor.void().niche().is_none(), "and drops its cell");
    assert_eq!(harness.revision(), revision, "Escape writes nothing");

    // The fill tool arms the same atom, so its ghost is built from the cell the niche tool named.
    {
        let document = harness.app.tabs.active_mut();
        document
            .editor
            .arm_fill(&document.session, ClassCode::HORIZONTAL_PANEL, model::FillMode::Fit, Lang::En)
            .expect("the shelf fill arms inside the open frame");
    }
    harness.hover(pointer);
    let ghost = harness.app.tabs.active().fill_gizmo.ghost().cloned().expect("the fill plans a part");
    assert_eq!(ghost.niche, measured, "one pointer, one cell: the fill reads the niche tool's value");
    assert_eq!(harness.revision(), revision, "and the fill wrote nothing before its click");
}

#[test]
fn a_hidden_facade_lets_the_shelf_fill_measure_the_case_behind_it() {
    // X73: the owner switched a frame's facades off, armed the shelf fill, and the ghost stuck in
    // the phantom planes. A switched-off part is invisible to the eye and to the pointer, so the
    // cell is the case's own void, and the part still stops at the facade's inner face.
    let mm = testkit::millimetres;
    let root = model::Container::new(Id::new(1).expect("an id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let envelope = Envelope::new(mm(600), mm(560), mm(720)).expect("a box");
    let product = project
        .add_product(project.root().id(), "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, model::Placement::IDENTITY)
        .expect("a product");
    // A wall stance: the part's length runs up the case, its width across it, its thickness along +Y.
    let wall = geom::DQuat::from_rotation_z(-std::f64::consts::FRAC_PI_2)
        * geom::DQuat::from_rotation_y(-std::f64::consts::FRAC_PI_2);
    let size = model::PanelNominalSize::new(mm(720), mm(600)).expect("a wall size");
    let mut shell = |at: f64, name: &str| {
        let placement = model::Placement::new(geom::DVec3::new(0.0, at, 0.0), wall).expect("a panel placement");
        project.add_panel(product, name, size, None, mm(18), placement).expect("a panel")
    };
    let far_side = shell(0.0, "Far");
    let near_side = shell(542.0, "Near");
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let mut harness = Harness::with_session("frame-hidden-facade-fill", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();

    // The panel the camera looks at is the one a maker would switch off; the case's other side
    // stays drawn, so the ray has a surface to rest on behind it.
    let facade = {
        let document = harness.app.tabs.active();
        if document.camera().eye().y > 280.0 { near_side } else { far_side }
    };
    let pointer = {
        let document = harness.app.tabs.active();
        let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
        gizmo_math::screen_point(document.camera(), rect, geom::DVec3::new(300.0, 280.0, 360.0))
            .expect("the case is on screen")
    };

    {
        let document = harness.app.tabs.active_mut();
        document
            .editor
            .arm_fill(&document.session, ClassCode::HORIZONTAL_PANEL, model::FillMode::Fit, Lang::En)
            .expect("the shelf fill arms inside the open frame");
    }
    harness.hover(pointer);
    let revision = harness.revision();
    let shown = harness.app.tabs.active().fill_gizmo.ghost().cloned().expect("the fill plans a shelf");

    harness.app.tabs.active_mut().editor.set_hidden(facade, true);
    harness.hover(pointer);
    let hidden = harness.app.tabs.active().fill_gizmo.ghost().cloned().expect("the hidden facade plans a shelf");

    assert!(
        hidden.niche.size.y > shown.niche.size.y,
        "the hidden facade is no wall of the void: {:?} against {:?}",
        hidden.niche.size,
        shown.niche.size
    );
    assert_eq!(
        hidden.niche.size,
        geom::DVec3::new(600.0, 542.0, 720.0),
        "the cell is the case's own space between its two sides"
    );
    assert_eq!(hidden.nominal_size.length(), mm(600), "the shelf spans the case");
    assert_eq!(
        hidden.nominal_size.width(),
        mm(524),
        "and its depth stops at the facade's inner face: the facade is 18 thick and the case 542 deep"
    );
    assert!(
        (hidden.placement.translation().y - 18.0).abs() < 1.0e-3,
        "its near face rests on the far side's own face, never inside the facade: {:?}",
        hidden.placement
    );
    assert_eq!(harness.revision(), revision, "the flag never reaches the document");
}

#[test]
fn the_ruler_snaps_to_the_board_under_the_pointer() {
    // The probe is the ruler's point resolver (ADR 0103, 0118): a click lands on the face the
    // person points at, not on the work plane behind it and not on the reserved box around a part.
    let mut harness = Harness::new("frame-measure-surface");
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    let node = *harness.selected().first().expect("the demo selects its first panel");
    let at = harness.node_point(node);
    assert!(harness.scene().contains(at), "the pointer lands on the scene: {at:?}");

    harness.press(egui::Key::M, egui::Modifiers::NONE);
    harness.hover(at);
    let hover = harness.app.tabs.active().measure_gizmo.hover().expect("the pointer resolves a point");
    assert_ne!(
        hover.kind,
        Some(SnapKind::Grid),
        "a scene point captures the pointer and not the work plane's grid: {:?}",
        hover.kind
    );
    let revision = harness.revision();
    harness.click(at, egui::PointerButton::Primary);

    let document = harness.app.tabs.active();
    let measure = document.editor.measure().expect("the ruler is armed");
    assert_eq!(measure.stage(), MeasureStage::Second, "the click places the first point");
    let first = measure.first().expect("the first click is stored");
    let project = document.session.project();
    let panel = project.panel(node).expect("the selected node is a panel");
    let world = project.world_placement(node).expect("the panel has a world frame");
    let inverse = world.inverse().expect("a rigid placement inverts");
    let local = inverse.transform_point(geom::DVec3::new(
        first[0].millimetres_f64(),
        first[1].millimetres_f64(),
        first[2].millimetres_f64(),
    ));
    let thickness = panel.last_known_thickness().millimetres_f64();
    assert!(
        local.z.abs() < 0.01 || (local.z - thickness).abs() < 0.01,
        "the point is on the panel's A or B face: {local:?} of thickness {thickness}"
    );
    assert_eq!(harness.revision(), revision, "measuring on a surface writes nothing");
}

#[test]
fn the_ruler_answers_the_candidate_the_eye_sees_in_either_snap_mode() {
    // U119: the ruler stores a point in space, so it declares `Free` and the workspace's mode makes
    // no difference to it. A surface is not above or below a plane the tool draws on — it is the
    // place the click takes — so the same click answers the same point in 2.5D and in 3D.
    let mut answers = Vec::new();
    for mode in [model::SnapMode::Foot, model::SnapMode::Space] {
        let mut harness = Harness::new("frame-measure-mode");
        harness.settle();
        harness.app.tabs.active_mut().frame_all();
        harness.settle();
        {
            let document = harness.app.tabs.active_mut();
            let kinds = document.snaps();
            document.set_snaps(crate::document::SnapChoice { kinds, mode });
        }
        let node = *harness.selected().first().expect("the demo selects its first panel");
        let at = harness.node_point(node);
        harness.press(egui::Key::M, egui::Modifiers::NONE);
        harness.hover(at);
        let hover = harness.app.tabs.active().measure_gizmo.hover().expect("the pointer resolves a point");
        answers.push((hover.point, hover.kind));
    }
    assert_eq!(answers[0], answers[1], "one point in both modes: the ruler has no plane to drop a foot onto");
}

/// A scene holding one baked body — a 200 mm cube at the world origin — and nothing else.
///
/// A supplier's model lands in the scene as a baked mesh (H1), and the body's own corners are what
/// U130 made a place a pointer can catch: the box around a body is not.
fn baked_body_session() -> (engine::Session, Id) {
    let mm = testkit::millimetres;
    let root = model::Container::new(Id::new(1).expect("a root id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let root = project.root().id();
    let cube = model::Mesh::cuboid([mm(-100), mm(-100), mm(-100)], [mm(100), mm(100), mm(100)]).expect("a cube");
    let body =
        project.add_object(root, "Hinge", model::Placement::IDENTITY, model::Geometry::mesh(cube)).expect("a hinge");
    (engine::Session::with_directory(project, testkit::sample_catalog()), body)
}

/// The screen point of a baked body's own vertex, and that vertex in world micrometres.
///
/// The vertex nearest the eye is taken, because a ruler's capture must not be a corner hidden behind
/// the body: the test aims at the corner the person would point at.
fn baked_body_vertex(harness: &Harness, node: Id) -> (egui::Pos2, [Length; 3]) {
    let document = harness.app.tabs.active();
    let project = document.session.project();
    let object = project.object(node).expect("the body");
    let mesh = object.geometry().as_mesh().expect("a baked mesh");
    let world = project.world_placement(node).expect("the body has a world frame");
    let eye = document.camera().eye();
    let corner = mesh
        .positions()
        .iter()
        .map(|position| {
            world.transform_point(geom::DVec3::new(
                position[0].millimetres_f64(),
                position[1].millimetres_f64(),
                position[2].millimetres_f64(),
            ))
        })
        .min_by(|left, right| (*left - eye).length().total_cmp(&(*right - eye).length()))
        .expect("a mesh has a vertex");
    let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
    let at = gizmo_math::screen_point(document.camera(), rect, corner).expect("the corner is on screen");
    let point = [corner.x, corner.y, corner.z].map(|value| Length::from_micrometres((value * 1_000.0).round() as i64));
    (at, point)
}

#[test]
fn the_ruler_lands_on_a_vertex_of_a_baked_body() {
    // U130: an imported body answers its own corners, so the ruler's click names the corner of the
    // part and not the work plane behind it or a corner of the box around it.
    let (session, body) = baked_body_session();
    let mut harness = Harness::with_session("frame-mesh-ruler", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    let (at, corner) = baked_body_vertex(&harness, body);

    harness.press(egui::Key::M, egui::Modifiers::NONE);
    harness.hover(at);
    let hover = harness.app.tabs.active().measure_gizmo.hover().expect("the pointer resolves a point");
    assert_eq!(hover.kind, Some(SnapKind::Vertex), "the corner captures the pointer");
    assert_eq!(hover.point, corner, "the point stored is the corner of the material");
    assert!(!hover.coarse, "a body inside the budget offers every place and says nothing");

    let revision = harness.revision();
    harness.click(at, egui::PointerButton::Primary);
    let document = harness.app.tabs.active();
    let first = document.editor.measure().and_then(ui::Measure::first).expect("the click places the point");
    assert_eq!(first, corner, "the ruler measured from the corner of the body");
    assert_eq!(harness.revision(), revision, "measuring writes nothing");
}

#[test]
fn the_by_points_board_lands_on_a_vertex_of_a_baked_body() {
    // U130: the board drawn by points names the same places the ruler does — a baked body's own
    // corner — so a board can be started from the corner of an imported part.
    let (session, body) = baked_body_session();
    let mut harness = Harness::with_session("frame-mesh-points", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    {
        let document = harness.app.tabs.active_mut();
        let kinds = document.snaps();
        document.set_snaps(crate::document::SnapChoice { kinds, mode: model::SnapMode::Space });
        document.editor.start_points(ui::PanelPoints::Three);
    }
    harness.settle();
    let (at, corner) = baked_body_vertex(&harness, body);

    harness.run(vec![egui::Event::PointerMoved(at)]);
    let document = harness.app.tabs.active();
    let point = document.points_gizmo.hover_point().expect("the pointer names a place");
    assert_eq!(point, corner, "the board starts from the corner of the material");
    assert_eq!(document.points_gizmo.snap_kind(), Some(SnapKind::Vertex), "a corner, not the plane's grid");
    let marker = document.points_gizmo.hover_screen().expect("the marker draws where the click lands");
    assert!((marker - at).length() < 0.5, "the marker stands on the corner: {marker:?} against {at:?}");
}

#[test]
fn the_ruler_measures_the_board_inside_a_product_not_its_reserved_box() {
    // The reserved box is a probe surface (ADR 0103) and the first thing the ray meets from
    // outside, so the ruler steps past its near face: the person points at the board inside.
    let (project, product, panel) = product_with_a_side_panel();
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let mut harness = Harness::with_session("frame-measure-product", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();

    let at = harness.node_point(panel);
    harness.press(egui::Key::M, egui::Modifiers::NONE);
    harness.hover(at);
    let hover = harness.app.tabs.active().measure_gizmo.hover().expect("the pointer resolves a point");
    assert_ne!(
        hover.kind,
        Some(SnapKind::Grid),
        "a face of the board captures the pointer and not the envelope or the plane: {:?}",
        hover.kind
    );
    harness.click(at, egui::PointerButton::Primary);

    let document = harness.app.tabs.active();
    let first = document.editor.measure().and_then(ui::Measure::first).expect("the point is stored");
    let project = document.session.project();
    let piece = project.panel(panel).expect("the node is a panel");
    let world = project.world_placement(panel).expect("the panel has a world frame");
    let local = world.inverse().expect("a rigid placement inverts").transform_point(geom::DVec3::new(
        first[0].millimetres_f64(),
        first[1].millimetres_f64(),
        first[2].millimetres_f64(),
    ));
    let nominal = piece.nominal_size();
    let faces = [
        (local.x, 0.0, nominal.length().millimetres_f64()),
        (local.y, 0.0, nominal.width().millimetres_f64()),
        (local.z, 0.0, piece.last_known_thickness().millimetres_f64()),
    ];
    assert!(
        faces.iter().any(|(value, low, high)| (*value - low).abs() < 0.01 || (*value - high).abs() < 0.01),
        "the point lies on a face of the board: {local:?}"
    );
}

/// Types `text` into the plate that holds the keyboard, one frame per character.
fn type_text(harness: &mut Harness, text: &str) {
    for character in text.chars() {
        harness.run(vec![egui::Event::Text(character.to_string())]);
    }
}

/// Types `text` and lets the field commit it, the way a maker pauses after the last digit.
///
/// A field hands its number over once the typing stops ([`crate::DEBOUNCE_SECONDS`] of quiet), so
/// the frames are run out here instead of reading the measurement in the middle of an edit.
fn type_into_field(harness: &mut Harness, text: &str) {
    type_text(harness, text);
    for _ in 0..12 {
        harness.frame();
    }
}

/// The points the running draft has placed so far.
fn draft_points(harness: &Harness) -> Vec<[Length; 2]> {
    harness.app.tabs.active().editor.drawing().map(|draft| draft.points().to_vec()).unwrap_or_default()
}

/// The point the running draft's plates would place under the pointer.
fn placed_point(harness: &Harness) -> [Length; 2] {
    harness.app.tabs.active().draw_gizmo.point_preview().expect("the plates name a point")
}

/// A work-plane point as the geometry boundary reads it.
fn offset(from: [Length; 2], to: [Length; 2]) -> DVec2 {
    DVec2::new(to[0].millimetres_f64() - from[0].millimetres_f64(), to[1].millimetres_f64() - from[1].millimetres_f64())
}

#[test]
fn a_typed_length_and_angle_place_a_sketch_point_exactly() {
    // The plates of the point being placed are the point's own numbers (ADR 0126): a line drawn to
    // 600 mm at 30 degrees is typed, not aimed, and the preview follows the numbers rather than the
    // pointer. A fixed tool commits on its last point, so the whole figure is one undo entry.
    let mut harness = Harness::new("frame-sketch-numbers");
    harness.settle();
    let before = harness.revision();
    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::Line);
    harness.settle();
    let scene = harness.scene();
    harness.click(scene.center() - egui::vec2(120.0, 60.0), egui::PointerButton::Primary);
    let anchor = draft_points(&harness).first().copied().expect("the click places the first point");
    // The plates rebuild for the segment's numbers, and the pointer is somewhere else entirely.
    harness.hover(scene.center() + egui::vec2(40.0, 160.0));
    assert!(harness.app.tabs.active().draw_gizmo.field_rect().is_some(), "the point shows its plates");

    type_text(&mut harness, "600");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "30");
    // Tab handed the length over, so the plate locks it and the preview already follows it; the
    // angle that is still being typed is the promise Enter makes.
    let previewed = offset(anchor, placed_point(&harness));
    assert!((previewed.length() - 600.0).abs() < 0.002, "the preview follows the typed length: {previewed:?}");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);

    assert!(harness.app.tabs.active().editor.drawing().is_none(), "Enter places the last point and commits");
    let document = harness.app.tabs.active();
    let object = harness.selected().first().copied().expect("the line is selected");
    let project = document.session.project();
    let path = project.object_path(object).expect("the node is a path");
    let segment = path.segments().next().expect("a line is one segment");
    let (start, end) = (segment.start().expect("a start"), segment.end().expect("an end"));
    let drawn = offset(start, end);
    assert!((drawn.length() - 600.0).abs() < 0.002, "the typed length: {drawn:?}");
    assert!((drawn.y.atan2(drawn.x).to_degrees() - 30.0).abs() < 0.01, "the typed angle: {drawn:?}");
    // The command re-anchors the figure at its creation pivot, so the world start is the placement.
    let world = project.world_placement(object).expect("the line has a world frame");
    let at = world.transform_point(geom::DVec3::new(start[0].millimetres_f64(), start[1].millimetres_f64(), 0.0));
    let anchor_at = geom::DVec3::new(anchor[0].millimetres_f64(), anchor[1].millimetres_f64(), 0.0);
    assert!((at - anchor_at).length() < 0.01, "the line starts where the first click placed it: {at:?}");
    assert_eq!(harness.revision().get(), before.get() + 1, "one click, one point, one path, one undo entry");
    assert!(document.can_undo());
}

#[test]
fn the_by_angle_line_is_placed_entirely_from_its_plates() {
    // X53: the line list's second method is the typed pair. No click places anything: X and Y name
    // the start, the length and the angle name the end, and Enter commits the one open line.
    let mut harness = Harness::new("frame-sketch-line-angle");
    harness.settle();
    let before = harness.revision();
    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::LineByAngle);
    harness.settle();
    let scene = harness.scene();
    harness.hover(scene.center());
    type_text(&mut harness, "100");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "100");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    let start = draft_points(&harness).first().copied().expect("the typed start point");
    assert_eq!(start, [mesh(100), mesh(100)], "X and Y placed the start the person typed");

    type_text(&mut harness, "600");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "30");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.drawing().is_none(), "the pair finishes the line and commits");

    let object = harness.selected().first().copied().expect("the line is selected");
    let project = harness.app.tabs.active().session.project();
    let path = project.object_path(object).expect("the node is a path");
    assert!(!path.is_closed(), "a line is open");
    let segment = path.segments().next().expect("a line is one segment");
    assert_eq!(path.entries().len(), 1, "one segment, not two");
    let drawn = offset(segment.start().expect("a start"), segment.end().expect("an end"));
    assert!((drawn.length() - 600.0).abs() < 0.002, "the typed length: {drawn:?}");
    assert!((drawn.y.atan2(drawn.x).to_degrees() - 30.0).abs() < 0.01, "the typed angle: {drawn:?}");
    // The command anchors an open path at its first point, so the placement is where it starts.
    let world = project.world_placement(object).expect("the line has a world frame");
    let at = world.transform_point(geom::DVec3::ZERO);
    assert!((at - geom::DVec3::new(100.0, 100.0, 0.0)).length() < 0.01, "it starts at the typed point: {at:?}");
    assert_eq!(harness.revision().get(), before.get() + 1, "one line, one undo entry");
}

#[test]
fn a_typed_number_outlives_the_pointer_and_escape_gives_the_keys_back() {
    // A typed number is a promise: the pointer and its snap cannot move it. Escape drops the promise
    // first and ends the tool second, so one key never means two things in one frame (ADR 0126).
    let mut harness = Harness::new("frame-sketch-lock");
    harness.settle();
    let before = harness.revision();
    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::Line);
    harness.settle();
    let scene = harness.scene();
    harness.click(scene.center() - egui::vec2(100.0, 80.0), egui::PointerButton::Primary);
    let anchor = draft_points(&harness).first().copied().expect("the first point");
    harness.hover(scene.center() + egui::vec2(120.0, 90.0));
    type_text(&mut harness, "300");
    // Tab hands the number over, which is what locks it; a field still being typed is not yet a
    // promise and the pointer keeps driving it (ADR 0126).
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    assert!((offset(anchor, placed_point(&harness)).length() - 300.0).abs() < 0.002, "the typed length holds");

    // The pointer moves onto a different grid point; the promise still holds.
    harness.hover(scene.center() + egui::vec2(-40.0, 200.0));
    assert!((offset(anchor, placed_point(&harness)).length() - 300.0).abs() < 0.002, "a snap cannot move it");

    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.drawing().is_some(), "the first Escape keeps the tool");
    assert_eq!(draft_points(&harness).len(), 1, "and places no point");
    assert!(
        (offset(anchor, placed_point(&harness)).length() - 300.0).abs() > 1.0,
        "the released length follows the pointer again"
    );
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.drawing().is_none(), "the second Escape ends the tool");
    assert_eq!(harness.revision().get(), before.get(), "neither Escape wrote anything");
}

#[test]
fn chrome_that_takes_the_keys_takes_nothing_from_the_live_point() {
    // X54: a plate shows the live number rounded to its own decimal, and losing the keyboard is not
    // a promise. A press on a panel or on the corner axes widget used to commit that rounding and
    // lock the parameter, so the next point froze where the pointer happened to be when the person
    // pressed the chrome. Both surfaces the owner named are pressed here, each on a fresh draft
    // because a new stage is what puts the keyboard back in a plate.
    let mut harness = Harness::new("frame-sketch-blur");
    harness.settle();
    let scene = harness.scene();
    let start = scene.center() - egui::vec2(120.0, 60.0);
    let near = scene.center() + egui::vec2(160.0, 96.0);
    let elsewhere = scene.center() - egui::vec2(240.0, 150.0);
    let arm = |harness: &mut Harness| {
        harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::Line);
        harness.settle();
        harness.click(start, egui::PointerButton::Primary);
    };

    // The corner axes widget: a press on the cube takes the keyboard and the view stays the one it
    // already showed, so the number the plate was showing is left to the pointer.
    arm(&mut harness);
    let camera = harness.camera();
    let widget = harness.app.shell.orientation_rect.expect("the axes widget draws in the corner");
    a_press_leaves_the_live_length(&mut harness, near, elsewhere, widget.min + egui::vec2(2.0, 2.0), "the axes widget");
    assert_eq!(harness.camera(), camera, "pressing the axes widget changed no view");

    // The left panel: the press lands on its empty body, which is chrome.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    arm(&mut harness);
    let chrome = harness.settle();
    let tree = chrome.panels.left.expect("the scene tree is up");
    let on_panel = egui::pos2(tree.center().x, tree.bottom() - 12.0);
    a_press_leaves_the_live_length(&mut harness, near, elsewhere, on_panel, "the left panel");
    assert_eq!(draft_points(&harness).len(), 1, "and no press placed a second point");
}

/// Measures the live length at two pointer places, presses `at`, and measures again.
///
/// The plate shows its number rounded, so the second reading is what the pointer names only while a
/// press on chrome stays out of the numbers (X54).
fn a_press_leaves_the_live_length(
    harness: &mut Harness,
    near: egui::Pos2,
    elsewhere: egui::Pos2,
    at: egui::Pos2,
    surface: &str,
) {
    let length_at = |harness: &Harness| {
        let from = draft_points(harness).last().copied().expect("the draft has a point to measure from");
        offset(from, placed_point(harness)).length()
    };
    harness.hover(near);
    let live = length_at(harness);
    assert!((live * 10.0).round() / 10.0 != live, "{surface}: the live length must not round-trip: {live}");
    harness.hover(elsewhere);
    let promised = length_at(harness);
    assert!((promised - live).abs() > 1.0, "{surface}: the two pointer places name two lengths: {live} and {promised}");
    harness.hover(near);
    harness.click(at, egui::PointerButton::Primary);
    harness.hover(elsewhere);
    let after = length_at(harness);
    assert!(
        (after - promised).abs() < 0.01,
        "{surface}: the pointer still drives the point after the press: {promised} -> {after}"
    );
}

#[test]
fn the_polyline_segment_kind_comes_from_the_right_click_menu() {
    // Tab belongs to the plates now, so a polyline's line/arc switch moved to the right-click menu;
    // the menu is a chrome surface, so choosing a row never places a point behind it (ADR 0126,
    // 0128).
    let mut harness = Harness::new("frame-sketch-menu");
    harness.settle();
    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::Polyline);
    harness.settle();
    let scene = harness.scene();
    harness.click(scene.center() - egui::vec2(120.0, 0.0), egui::PointerButton::Primary);
    harness.click(scene.center() + egui::vec2(120.0, 0.0), egui::PointerButton::Primary);
    let points = draft_points(&harness).len();
    assert_eq!(points, 2, "two clicks, two points");

    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    assert!(
        !harness.app.tabs.active().editor.drawing().is_some_and(|draft| draft.arc_mode()),
        "Tab moves the keyboard between the plates instead of switching the segment kind"
    );

    harness.click(scene.center() + egui::vec2(0.0, 120.0), egui::PointerButton::Secondary);
    assert!(harness.app.tabs.active().draft_menu_rect().is_some(), "the right button opens the draft menu");
    assert_eq!(draft_points(&harness).len(), points, "and places no point");
    let row = harness
        .drawn_rects
        .iter()
        .find(|(_, text)| text.contains(Message::DraftSegmentArc.text(Lang::En)))
        .map(|(rect, _)| rect.center())
        .expect("the menu drew its arc row");
    harness.click(row, egui::PointerButton::Primary);
    assert!(
        harness.app.tabs.active().editor.drawing().is_some_and(|draft| draft.arc_mode()),
        "the menu chose the arc segment"
    );
    assert_eq!(draft_points(&harness).len(), points, "and still wrote no point");
    assert!(harness.app.tabs.active().draft_menu_rect().is_none(), "the choice closes the menu");
}

#[test]
fn a_typed_diameter_builds_a_circle_of_half_its_number() {
    // C4: the circle's second method is typed, not aimed. Two plates, X and Y, place the centre
    // exactly; the third is the diameter, and the document stores half of it as the radius of the
    // four quarter arcs.
    let mut harness = Harness::new("frame-sketch-diameter");
    harness.settle();
    let before = harness.revision();
    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::CircleDiameter);
    harness.settle();
    let scene = harness.scene();
    harness.hover(scene.center());
    type_text(&mut harness, "100");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "100");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(draft_points(&harness), vec![[mesh(100), mesh(100)]], "the centre the plates named");

    // One plate is no choice to move to: Enter commits the typed number and places the point, which
    // is the same key order the two-plate stage needed a Tab for.
    harness.hover(scene.center() + egui::vec2(80.0, 0.0));
    type_text(&mut harness, "200");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.drawing().is_none(), "Enter places the last point and commits");

    let object = harness.selected().first().copied().expect("the circle is selected");
    let project = harness.app.tabs.active().session.project();
    let ContourSegment::Arc { center, radius, .. } = project
        .object_path(object)
        .expect("the drawn figure is a path")
        .entries()
        .first()
        .expect("a circle is four arcs")
        .segment()
    else {
        panic!("a circle is four arcs");
    };
    assert_eq!(center, [Length::ZERO, Length::ZERO], "the command anchors a closed figure at its bounds centre");
    assert_eq!(radius, mesh(100), "a 200 mm diameter is a 100 mm radius");
    assert_eq!(
        project.object_path(object).expect("the path").bounds_micrometres(),
        ([-100_000, -100_000], [100_000, 100_000]),
        "the circle is the 200 mm one that was asked for"
    );
    let world = project.world_placement(object).expect("the circle has a world frame");
    let at = world.transform_point(geom::DVec3::ZERO);
    assert!((at - geom::DVec3::new(100.0, 100.0, 0.0)).length() < 0.01, "centred where the plates said: {at:?}");
    assert_eq!(harness.revision().get(), before.get() + 1, "one circle, one undo entry");
}

#[test]
fn a_tangent_circle_is_built_from_its_corner_two_lines_and_a_radius() {
    // X52: the circle cell's fourth method. The corner is typed as a point, each line as the
    // direction of a click on it, and the radius as the last number, so the committed ring touches
    // both lines whatever the pointer was over.
    let mut harness = Harness::new("frame-sketch-tangent");
    harness.settle();
    let before = harness.revision();
    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::CircleTangent);
    harness.settle();
    let scene = harness.scene();
    harness.hover(scene.center());
    type_text(&mut harness, "100");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "100");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    // A line is named by its direction alone: the distance the plate does not read stays the
    // pointer's own and never reaches the figure.
    type_text(&mut harness, "90");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    type_text(&mut harness, "180");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(draft_points(&harness).len(), 3, "the corner and one point on each line");
    type_text(&mut harness, "50");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.drawing().is_none(), "Enter places the radius and commits");

    let object = harness.selected().first().copied().expect("the circle is selected");
    let project = harness.app.tabs.active().session.project();
    let path = project.object_path(object).expect("the drawn figure is a path");
    assert!(path.is_closed(), "a tangent circle is a ring");
    let ContourSegment::Arc { center, radius, .. } = path.entries().first().expect("a circle is four arcs").segment()
    else {
        panic!("a circle is four arcs");
    };
    assert_eq!(radius, mesh(50), "the typed radius is the stored one");
    assert_eq!(center, [Length::ZERO, Length::ZERO], "the command anchors a closed figure at its bounds centre");
    // The corner is at 100, 100 on the work plane and the two lines run through it, so the centre is
    // one radius to the side of each: the wedge it went into is the one the pointer was in.
    let world = project.world_placement(object).expect("the circle has a world frame");
    let at = world.transform_point(geom::DVec3::new(center[0].millimetres_f64(), center[1].millimetres_f64(), 0.0));
    assert!(((at.x - 100.0).abs() - 50.0).abs() < 0.01, "the centre stands one radius off the vertical line: {at:?}");
    assert!(((at.y - 100.0).abs() - 50.0).abs() < 0.01, "and one radius off the horizontal one: {at:?}");
    assert_eq!(harness.revision().get(), before.get() + 1, "one circle, one undo entry");
}

#[test]
fn an_arc_from_a_typed_radius_takes_the_side_the_pointer_chose() {
    // C4: an arc from its start, end and radius. The two ends are typed, so the chord is exact; the
    // radius is typed and the pointer only names the side the centre sits on.
    let mut harness = Harness::new("frame-sketch-arc-radius");
    harness.settle();
    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::ArcByRadius);
    harness.settle();
    let scene = harness.scene();
    harness.hover(scene.center());
    type_text(&mut harness, "100");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "100");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    type_text(&mut harness, "200");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "90");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(draft_points(&harness), vec![[mesh(100), mesh(100)], [mesh(100), mesh(300)]], "a 200 mm chord");

    // The pointer names the side; the number it would place is the distance the typed radius
    // replaces, and the direction both share is the one the third point keeps.
    harness.hover(scene.center() + egui::vec2(0.0, -150.0));
    let probe = placed_point(&harness);
    type_text(&mut harness, "150");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.drawing().is_none(), "Enter places the radius and commits");

    let object = harness.selected().first().copied().expect("the arc is selected");
    let project = harness.app.tabs.active().session.project();
    let path = project.object_path(object).expect("the drawn figure is a path");
    assert!(!path.is_closed(), "an arc is open");
    let ContourSegment::Arc { center, radius, .. } = path.entries().first().expect("one arc").segment() else {
        panic!("the figure is one arc");
    };
    assert_eq!(radius, mesh(150), "the typed radius is the stored one");
    // The stored chain is local to the object, so the side is read in the world frame where the
    // pointer named it.
    let world = project.world_placement(object).expect("the arc has a world frame");
    let to_world = |point: DVec2| {
        let at = world.transform_point(geom::DVec3::new(point.x, point.y, 0.0));
        DVec2::new(at.x, at.y)
    };
    let settled = path.entries().first().expect("one arc").segment();
    let (start, end) = (settled.start().expect("a start"), settled.end().expect("an end"));
    let (start, end) = (
        to_world(DVec2::new(start[0].millimetres_f64(), start[1].millimetres_f64())),
        to_world(DVec2::new(end[0].millimetres_f64(), end[1].millimetres_f64())),
    );
    let centre_at = to_world(DVec2::new(center[0].millimetres_f64(), center[1].millimetres_f64()));
    let probe_at = DVec2::new(probe[0].millimetres_f64(), probe[1].millimetres_f64());
    let middle = (start + end) / 2.0;
    let chord = end - start;
    let side = |point: DVec2| chord.x * (point.y - middle.y) - chord.y * (point.x - middle.x);
    assert!(side(centre_at).abs() > 1.0, "the centre is off the chord");
    assert!(side(centre_at) * side(probe_at) > 0.0, "the centre is on the side the pointer chose");
}

#[test]
fn an_arc_radius_under_half_its_chord_is_refused_and_the_draft_keeps_its_points() {
    // C4: the refusal is the model's own sentence, it reaches the status line, and the draft keeps
    // the two clicks so the radius can be named again.
    let mut harness = Harness::new("frame-sketch-arc-short");
    harness.settle();
    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::ArcByRadius);
    harness.settle();
    let scene = harness.scene();
    harness.hover(scene.center());
    type_text(&mut harness, "100");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "100");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    type_text(&mut harness, "200");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "90");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);

    // The radius is the distance from the arc's start, so 100 mm is the smallest a 200 mm chord takes.
    harness.hover(scene.center() + egui::vec2(0.0, -60.0));
    type_text(&mut harness, "50");
    let before = harness.revision();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.drawing().is_some(), "the draft keeps its points");
    assert_eq!(draft_points(&harness).len(), 2, "the refused click wrote nothing");
    let error = harness.app.tabs.active().last_error.clone().unwrap_or_default();
    assert!(error.contains("half its chord"), "the status line names the refusal: {error}");
    assert_eq!(harness.revision(), before, "and nothing was written");
}

#[test]
fn a_typed_apothem_builds_the_polygon_round_its_circle() {
    // C5: the circumscribed method names the distance from the centre to a side. The two numbers are
    // typed, so the ring is exact: the apothem is the side's own distance and the rim is that over
    // cos(pi/6), which is what the stored bounds measure.
    let mut harness = Harness::new("frame-sketch-apothem");
    harness.settle();
    let before = harness.revision();
    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::PolygonApothem);
    harness.settle();
    let scene = harness.scene();
    harness.hover(scene.center());
    type_text(&mut harness, "100");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "100");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(draft_points(&harness), vec![[mesh(100), mesh(100)]], "the centre the plates named");

    harness.hover(scene.center() + egui::vec2(0.0, 120.0));
    type_text(&mut harness, "80");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "90");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.drawing().is_none(), "Enter places the side and commits");

    let object = harness.selected().first().copied().expect("the polygon is selected");
    let project = harness.app.tabs.active().session.project();
    let path = project.object_path(object).expect("the drawn figure is a path");
    assert_eq!(path.entries().len(), 6, "the count the ribbon started with");
    let (min, max) = path.bounds_micrometres();
    assert_eq!((min[1], max[1]), (-80_000, 80_000), "the apothem typed is the distance to the two sides");
    let rim = 80.0 / (std::f64::consts::PI / 6.0).cos();
    let across = max[0] as f64 / 1_000.0;
    assert!((across - rim).abs() < 0.002, "the rim is the apothem over cos(pi/6): {across} against {rim}");
    assert_eq!(harness.revision().get(), before.get() + 1, "one polygon, one undo entry");
}

#[test]
fn a_typed_edge_builds_the_polygon_from_that_side() {
    // C5: the polygon by an edge starts at the corner the person clicked and turns
    // counter-clockwise, so the clicked corner and the clicked direction are the ring's own.
    let mut harness = Harness::new("frame-sketch-polygon-edge");
    harness.settle();
    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::PolygonByEdge);
    harness.settle();
    let scene = harness.scene();
    harness.hover(scene.center());
    type_text(&mut harness, "100");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "100");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(draft_points(&harness), vec![[mesh(100), mesh(100)]], "the corner the plates named");

    type_text(&mut harness, "100");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "30");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.drawing().is_none(), "Enter places the edge and commits");

    let object = harness.selected().first().copied().expect("the polygon is selected");
    let project = harness.app.tabs.active().session.project();
    let path = project.object_path(object).expect("the drawn figure is a path");
    assert!(path.is_closed(), "a polygon is a ring");
    assert_eq!(path.entries().len(), 6);
    let world = project.world_placement(object).expect("the polygon has a world frame");
    let vertices = ring_vertices(path, world);
    let corner = DVec2::new(100.0, 100.0);
    let start = nearest(&vertices, corner);
    let direction = DVec2::new(30f64.to_radians().cos(), 30f64.to_radians().sin());
    assert!((vertices[start] - corner).length() < 0.002, "the clicked corner is a vertex: {:?}", vertices[start]);
    let next = vertices.get(start + 1).copied().unwrap_or(vertices[0]);
    let edge = next - vertices[start];
    assert!((edge.length() - 100.0).abs() < 0.002, "the typed edge is one side: {edge:?}");
    assert!((edge.normalize() - direction).length() < 1e-4, "it runs the way the angle said: {edge:?}");
    // The rest of the ring is on the left of that edge, which is the winding the tool promises.
    let middle = (vertices[start] + next) / 2.0;
    let center = vertices.iter().fold(DVec2::ZERO, |sum, vertex| sum + *vertex) / vertices.len() as f64;
    assert!((center - middle).dot(DVec2::new(-direction.y, direction.x)) > 0.0, "the ring grows on the left");
}

#[test]
fn a_typed_height_builds_the_rectangle_on_its_edge() {
    // C5: a rectangle on an angled base edge. The edge is the width, so the third plate is the height
    // and nothing else — and it stands square to an edge that is not on an axis.
    let mut harness = Harness::new("frame-sketch-rectangle-edge");
    harness.settle();
    let before = harness.revision();
    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::RectangleTilted);
    harness.settle();
    let scene = harness.scene();
    harness.hover(scene.center());
    type_text(&mut harness, "100");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "100");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    type_text(&mut harness, "200");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "30");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(draft_points(&harness).len(), 2, "a 200 mm edge at 30 degrees");

    harness.hover(scene.center() + egui::vec2(0.0, -120.0));
    let probe = placed_point(&harness);
    type_text(&mut harness, "60");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.drawing().is_none(), "Enter places the height and commits");

    let object = harness.selected().first().copied().expect("the rectangle is selected");
    let project = harness.app.tabs.active().session.project();
    let path = project.object_path(object).expect("the drawn figure is a path");
    assert_eq!(path.entries().len(), 4, "four sides");
    assert!(path.is_closed());
    let world = project.world_placement(object).expect("the rectangle has a world frame");
    let vertices = ring_vertices(path, world);
    let corner = DVec2::new(100.0, 100.0);
    let start = nearest(&vertices, corner);
    let direction = DVec2::new(30f64.to_radians().cos(), 30f64.to_radians().sin());
    let next = vertices.get(start + 1).copied().unwrap_or(vertices[0]);
    let edge = next - vertices[start];
    assert!((vertices[start] - corner).length() < 0.002, "the first corner is the click: {:?}", vertices[start]);
    assert!((edge.length() - 200.0).abs() < 0.002, "the typed edge is one side: {edge:?}");
    assert!((edge.normalize() - direction).length() < 1e-4, "it turns by the typed 30 degrees: {edge:?}");
    // The height is the pointer's side and the typed number: the side after the edge is square to it.
    let third = vertices.get(start + 2).copied().unwrap_or(vertices[0]);
    let rise = third - next;
    assert!((rise.length() - 60.0).abs() < 0.002, "the typed height is the next side: {rise:?}");
    assert!(rise.normalize().dot(direction).abs() < 1e-4, "square to the edge: {rise:?}");
    // The far corner is the point the plates showed before the Enter, on the side the pointer was on.
    let probe = DVec2::new(probe[0].millimetres_f64(), probe[1].millimetres_f64());
    let left = DVec2::new(-direction.y, direction.x);
    let side = |point: DVec2| (point - vertices[start]).dot(left);
    assert!(
        side(third) * side(probe) > 0.0,
        "the rectangle grows on the side the pointer was on: {third:?} against {probe:?}"
    );
    assert_eq!(harness.revision().get(), before.get() + 1, "one rectangle, one undo entry");
}

#[test]
fn the_side_count_plate_rebuilds_the_polygon() {
    // C5: the count is live at the cursor. A typed 8 is the draft's own number, so the ring previews and
    // commits as an octagon without a point being placed for it.
    let mut harness = Harness::new("frame-sketch-polygon-sides");
    harness.settle();
    let before = harness.revision();
    harness.app.tabs.active_mut().editor.start_drawing(ui::DrawTool::RegularPolygon);
    harness.settle();
    let scene = harness.scene();
    harness.hover(scene.center());
    type_text(&mut harness, "100");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "100");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(draft_points(&harness), vec![[mesh(100), mesh(100)]], "the centre");
    assert_eq!(harness.app.tabs.active().editor.drawing().map(|draft| draft.sides()), Some(6));

    // The plates of the shaping stage are the radius, the direction and the count.
    harness.hover(scene.center() + egui::vec2(150.0, 0.0));
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "8");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    assert_eq!(
        harness.app.tabs.active().editor.drawing().map(|draft| draft.sides()),
        Some(8),
        "the typed count reached the draft"
    );
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.drawing().is_none(), "Enter commits the octagon");

    let object = harness.selected().first().copied().expect("the polygon is selected");
    let project = harness.app.tabs.active().session.project();
    assert_eq!(project.object_path(object).expect("a path").entries().len(), 8, "eight sides, as typed");
    assert_eq!(harness.revision().get(), before.get() + 1, "one polygon, one undo entry");
}

/// The corners of a closed ring in the world frame, in travel order. The stored chain is local to the
/// object, so a test that names where a person clicked reads them through the world placement.
fn ring_vertices(path: &model::Path, world: model::Placement) -> Vec<DVec2> {
    path.entries()
        .iter()
        .filter_map(|entry| entry.segment().start().ok())
        .map(|point| {
            let at =
                world.transform_point(geom::DVec3::new(point[0].millimetres_f64(), point[1].millimetres_f64(), 0.0));
            DVec2::new(at.x, at.y)
        })
        .collect()
}

/// The index of the ring corner nearest `point`.
fn nearest(vertices: &[DVec2], point: DVec2) -> usize {
    let mut best = (usize::MAX, f64::INFINITY);
    for (index, vertex) in vertices.iter().enumerate() {
        let distance = (*vertex - point).length();
        if distance < best.1 {
            best = (index, distance);
        }
    }
    best.0
}

/// `value` whole millimetres, as the drawing plates name a length.
fn mesh(value: i64) -> Length {
    Length::from_millimetres(value).expect("whole millimetres fit a length")
}

/// A session whose root holds one open chain: (0,0) → (120,0) → (120,80) mm.
fn one_sketch_path() -> (engine::Session, Id) {
    let mm = testkit::millimetres;
    let mut project = testkit::sample_project();
    let root = project.root().id();
    let path = model::Path::new(
        vec![
            model::ContourSegment::line([mm(0), mm(0)], [mm(120), mm(0)]).expect("the first side"),
            model::ContourSegment::line([mm(120), mm(0)], [mm(120), mm(80)]).expect("the second side"),
        ],
        false,
    )
    .expect("an open chain");
    let object = project
        .add_object(root, "Sketch", model::Placement::IDENTITY, model::Geometry::Path(path))
        .expect("a path object");
    (engine::Session::with_directory(project, testkit::sample_catalog()), object)
}

#[test]
fn an_along_contour_drag_grows_the_side_across_frames() {
    // X96: with the card's *Along contour* switch on, a corner travels both ways along its segment.
    // It used to stop one micrometre inside its own end, so a ring could be shortened and never
    // lengthened; the pointer now walks past the corner along the segment's own line and the side
    // grows frame by frame.
    let (mut harness, object, corner) = sketching("frame-contour-along-grow");
    let ctx = harness.ctx.clone();
    harness
        .app
        .tabs
        .active_mut()
        .apply_tool_outcome(&ctx, ui::ToolOutcome { toggle: true, ..ui::ToolOutcome::default() });
    let start = node_point_mm(&harness, object, [0.0, 0.0]);
    let far = node_point_mm(&harness, object, [120.0, 0.0]);
    // The screen direction that leaves the corner away from the far end, so the side can only grow.
    let outward = (start - far).normalized();
    let first_frame = drafted_corner(&harness, corner);

    harness.press_at(start, egui::PointerButton::Primary);
    let mut corners = Vec::new();
    for step in 1..=6 {
        // The hand walks away along the side's own line and a little off it, so a free move would
        // carry the corner off that line and an along move cannot.
        let at = start + outward * (24.0 * step as f32) + egui::vec2(0.0, 6.0 * step as f32);
        harness.run(vec![egui::Event::PointerMoved(at)]);
        corners.push(drafted_corner(&harness, corner));
    }
    harness.release_at(start + outward * 144.0 + egui::vec2(0.0, 36.0), egui::PointerButton::Primary);
    harness.settle();

    let grown = drafted_corner(&harness, corner);
    assert_eq!(grown[1], Length::ZERO, "the corner stays on its segment's line: {grown:?}");
    assert!(grown[0] < Length::ZERO, "the corner passed its own end: {grown:?}");
    assert!(
        corners.windows(2).all(|pair| pair[1][0] <= pair[0][0]),
        "the side grows frame after frame instead of stopping: {corners:?}"
    );
    assert!(first_frame[0] >= Length::ZERO, "the corner starts at its own end: {first_frame:?}");
    assert!(corners.last().is_some_and(|last| last[0] < Length::ZERO), "the last frame is past the start: {corners:?}");
}

/// A headless frame in contour edit mode on the open chain, framed so its corners are grabbable.
///
/// The mode is entered the way the inspector card enters it, and the chain's first corner is the one
/// every latch test moves.
fn sketching(name: &str) -> (Harness, Id, model::PathCorner) {
    let (session, object) = one_sketch_path();
    let mut harness = Harness::with_session(name, session);
    harness.settle();
    let corner = {
        let document = harness.app.tabs.active();
        let path = document.session.project().object_path(object).expect("the path");
        model::PathCorner::Start(path.id_at(0).expect("the first segment"))
    };
    {
        let document = harness.app.tabs.active_mut();
        // These tests are about the gesture, not about the pointer's captures: the sample scene puts
        // a candidate a few millimetres from the points they drag to, so a snap would answer instead
        // of the pointer and the assertions below would measure the resolver, not the gesture (U119).
        let mode = document.snap_mode();
        document.set_snaps(crate::document::SnapChoice { kinds: model::SnapKinds::none(), mode });
        document.editor.select_node(Some(object));
        assert!(
            document.editor.start_contour_edit(document.session.project(), ui::ContourTarget::Path(object)),
            "an open chain is editable"
        );
    }
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    (harness, object, corner)
}

#[test]
fn a_contour_corner_answers_the_workspace_mode_and_the_marker_stands_on_the_point_it_takes() {
    // U119: the contour editor asks the one resolver, on the ring's own plane. The sample scene
    // offers a face centre whose foot on this plane is (60, 40); in 2.5D it captures the dragged
    // corner and the corner lands on that foot, and in 3D it stands off the plane and captures
    // nothing, so the corner keeps the pointer's own point. In both modes the marker is painted at
    // the corner the working copy holds, which is exactly the point the drop writes.
    for mode in [model::SnapMode::Foot, model::SnapMode::Space] {
        let name = match mode {
            model::SnapMode::Foot => "frame-contour-snap-foot",
            model::SnapMode::Space => "frame-contour-snap-space",
        };
        let (mut harness, object, corner) = sketching(name);
        {
            let document = harness.app.tabs.active_mut();
            document.set_snaps(crate::document::SnapChoice { kinds: model::SnapKinds::ALL, mode });
        }
        // The candidate is a face centre of the sample scene that stands above the ring's plane, and
        // the pointer goes to where the eye sees it: the plane is the question, not the screen.
        let marks = {
            let document = harness.app.tabs.active();
            document.session.project().snap_marks(document.editor.flags().sight())
        };
        let mark = marks
            .iter()
            .find(|mark| mark.kind == model::SnapKind::Centre && mark.point.z > 1.0)
            .expect("the sample scene has a face centre above the plane")
            .point;
        let at = gizmo_math::screen_point(harness.camera(), harness.scene(), mark).expect("on screen");
        let from = node_point_mm(&harness, object, [0.0, 0.0]);
        harness.click(from, egui::PointerButton::Primary);
        harness.click(from, egui::PointerButton::Primary);
        harness.hover(at);

        let drafted = drafted_corner(&harness, corner);
        let capture = harness.app.tabs.active().contour_gizmo.snap().map(|(_, kind)| kind);
        match mode {
            model::SnapMode::Foot => {
                assert!(
                    same_point(
                        drafted,
                        [
                            Length::from_micrometres((mark.x * 1_000.0).round() as i64),
                            Length::from_micrometres((mark.y * 1_000.0).round() as i64),
                        ]
                    ),
                    "2.5D lands the corner on the candidate's foot on the ring's plane: {drafted:?} from {mark:?}"
                );
                assert!(
                    capture.is_some_and(|kind| kind != model::SnapKind::Grid),
                    "and names the scene place that took it: {capture:?}"
                );
            }
            model::SnapMode::Space => {
                // 3D takes only a candidate that really lies in the ring's plane; the face centre the
                // pointer points at stands above it, so it never captures, and whatever does capture
                // is a candidate of the plane itself.
                let pointer = node_point_under(&harness, object, at);
                match capture {
                    None => assert!(
                        same_point(drafted, pointer),
                        "nothing captured, so the corner keeps the pointer's point: {drafted:?} against {pointer:?}"
                    ),
                    Some(kind) => {
                        let coplanar = marks.iter().any(|mark| {
                            mark.point.z.abs() <= 1.0e-3
                                && same_point(
                                    drafted,
                                    [
                                        Length::from_micrometres((mark.point.x * 1_000.0).round() as i64),
                                        Length::from_micrometres((mark.point.y * 1_000.0).round() as i64),
                                    ],
                                )
                        });
                        assert!(coplanar, "3D captures only a candidate in the plane: {drafted:?} ({kind:?})");
                    }
                }
            }
        }

        // The marker reads the working copy's corner, so the point it draws is the point the drop
        // writes: one place, and no second decision about where the marker stands.
        harness.click(at, egui::PointerButton::Primary);
        assert!(same_point(stored_corner(&harness, object, corner), drafted), "the drop writes the marker's point");
    }
}

/// The screen point of one point of a node's own plane, in millimetres.
fn node_point_mm(harness: &Harness, node: Id, local: [f64; 2]) -> egui::Pos2 {
    let document = harness.app.tabs.active();
    let world = document.session.project().world_placement(node).expect("the node has a world frame");
    let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
    let at = geom::DVec3::new(local[0], local[1], 0.0);
    gizmo_math::screen_point(document.camera(), rect, world.transform_point(at)).expect("the point is on screen")
}

/// The point of a node's own plane under a viewport position, in the units the gizmo resolves.
fn node_point_under(harness: &Harness, node: Id, pointer: egui::Pos2) -> [Length; 2] {
    let document = harness.app.tabs.active();
    let project = document.session.project();
    let placement = project.world_placement(node).expect("the node has a world frame");
    let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
    let ray = gizmo_math::ray_to(pointer, rect, document.camera());
    let origin = placement.transform_point(geom::DVec3::ZERO);
    let normal = placement.transform_vector(geom::DVec3::Z);
    let hit = gizmo_math::ray_plane(ray, origin, normal).expect("the pointer meets the node's plane");
    let local = placement.rotation().inverse() * (hit - origin);
    [
        Length::from_micrometres((local.x * 1_000.0).round() as i64),
        Length::from_micrometres((local.y * 1_000.0).round() as i64),
    ]
}

/// Whether two document points are the same within the one-micrometre joint tolerance.
fn same_point(first: [Length; 2], second: [Length; 2]) -> bool {
    first.iter().zip(second.iter()).all(|(a, b)| (a.micrometres() - b.micrometres()).abs() <= 1)
}

/// The corner of the live working copy.
fn drafted_corner(harness: &Harness, corner: model::PathCorner) -> [Length; 2] {
    harness
        .app
        .tabs
        .active()
        .editor
        .contour_edit()
        .expect("a live contour edit")
        .draft()
        .grip_position(ui::ContourGrip::Corner(corner))
        .expect("the corner is on the draft")
}

/// The corner the document stores.
fn stored_corner(harness: &Harness, object: Id, corner: model::PathCorner) -> [Length; 2] {
    let path = harness.app.tabs.active().session.project().object_path(object).expect("the path");
    ui::ContourDraft::Chain(path.clone())
        .grip_position(ui::ContourGrip::Corner(corner))
        .expect("the corner is on the stored path")
}

#[test]
fn a_latched_corner_move_writes_one_command_and_one_revision() {
    // C3: a click selects, a click on the selected corner latches the move, a ghost and the two
    // guides follow the pointer, and the next click drops it as one command (ADR 0129).
    let (mut harness, object, corner) = sketching("frame-contour-latch");
    let before = harness.revision();
    let from = node_point_mm(&harness, object, [0.0, 0.0]);
    let to = node_point_mm(&harness, object, [60.0, 45.0]);
    let scene = harness.scene();
    assert!(scene.contains(from) && scene.contains(to), "the whole move is on screen: {from:?} {to:?}");

    // The first click only selects the corner: a selection is view state.
    harness.click(from, egui::PointerButton::Primary);
    assert_eq!(harness.revision(), before, "selecting a corner writes nothing");
    assert!(harness.app.tabs.active().editor.contour_edit().is_some(), "the mode stays live");

    // The second click latches the move, and the pointer then carries the corner.
    harness.click(from, egui::PointerButton::Primary);
    assert_eq!(harness.revision(), before, "a latch writes nothing");
    harness.hover(to);
    assert_eq!(harness.revision(), before, "following the pointer writes nothing");
    let expected = node_point_under(&harness, object, to);
    let drafted = drafted_corner(&harness, corner);
    assert!(same_point(drafted, expected), "the working copy follows the pointer: {drafted:?} vs {expected:?}");

    // The next click drops it: one command, one revision, one undo entry.
    harness.click(to, egui::PointerButton::Primary);
    assert_eq!(harness.revision().get(), before.get() + 1, "the drop is one command");
    let stored = stored_corner(&harness, object, corner);
    assert!(same_point(stored, expected), "the document holds the dropped corner: {stored:?} vs {expected:?}");
    assert!(harness.app.tabs.active().can_undo(), "the drop is one undo entry");
    assert!(
        harness.app.tabs.active().editor.contour_edit().is_some(),
        "the mode keeps reshaping the contour, so the next corner takes one click to latch"
    );

    harness.app.tabs.active_mut().session.undo().expect("the drop undoes in one entry");
    let back = stored_corner(&harness, object, corner);
    assert!(same_point(back, [Length::ZERO, Length::ZERO]), "one undo takes the move back: {back:?}");
}

#[test]
fn a_drop_without_motion_writes_nothing() {
    // The latch promises a move; a click that names the corner's own position has nothing to write,
    // so the document keeps its revision and the mode keeps its clean draft.
    let (mut harness, object, corner) = sketching("frame-contour-latch-still");
    let before = harness.revision();
    let corner_at = node_point_mm(&harness, object, [0.0, 0.0]);
    harness.click(corner_at, egui::PointerButton::Primary);
    harness.click(corner_at, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().contour_gizmo.is_latched(), "the second click latched the move");

    harness.click(corner_at, egui::PointerButton::Primary);
    assert!(!harness.app.tabs.active().contour_gizmo.is_latched(), "the third click dropped it");
    assert_eq!(harness.revision(), before, "a drop that moved nothing writes nothing");
    assert!(same_point(drafted_corner(&harness, corner), [Length::ZERO, Length::ZERO]), "the corner stayed put");
    assert!(!harness.app.tabs.active().can_undo(), "and no undo entry was minted");
}

#[test]
fn escape_after_a_latch_puts_the_corner_back_and_leaves_the_document_untouched() {
    // Escape gives up the move before it gives up the mode: the corner returns to where it was
    // latched, the working copy is clean, and nothing was written.
    let (mut harness, object, corner) = sketching("frame-contour-latch-escape");
    let before = harness.revision();
    let from = node_point_mm(&harness, object, [0.0, 0.0]);
    let to = node_point_mm(&harness, object, [70.0, 50.0]);
    harness.click(from, egui::PointerButton::Primary);
    harness.click(from, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().contour_gizmo.is_latched(), "latched");
    harness.hover(to);
    assert!(harness.app.tabs.active().contour_gizmo.is_latched(), "the hover did not drop it");
    assert!(
        !same_point(drafted_corner(&harness, corner), [Length::ZERO, Length::ZERO]),
        "the corner moved: {:?}",
        drafted_corner(&harness, corner)
    );

    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(harness.revision(), before, "Escape writes nothing");
    assert!(same_point(drafted_corner(&harness, corner), [Length::ZERO, Length::ZERO]), "the corner is back");
    assert!(!harness.app.tabs.active().contour_gizmo.is_latched(), "the latch is given up");
    assert!(harness.app.tabs.active().editor.contour_edit().is_some(), "the mode is still reshaping");
    assert!(!harness.app.tabs.active().can_undo(), "nothing was written to undo");
}

#[test]
fn a_press_and_drag_still_moves_a_corner_in_one_gesture() {
    // The latch adds a path, it does not replace the one-gesture move: a press that becomes a drag
    // takes the corner with it and arms no latch.
    let (mut harness, object, corner) = sketching("frame-contour-drag");
    let before = harness.revision();
    let from = node_point_mm(&harness, object, [0.0, 0.0]);
    let delta = egui::vec2(70.0, -40.0);
    harness.drag(from, delta, egui::PointerButton::Primary);
    assert_eq!(harness.revision(), before, "a drag edits the working copy, not the document");
    assert!(!harness.app.tabs.active().contour_gizmo.is_latched(), "a drag is not a latch");
    let expected = node_point_under(&harness, object, from + delta);
    let drafted = drafted_corner(&harness, corner);
    assert!(same_point(drafted, expected), "one gesture moves the corner: {drafted:?} vs {expected:?}");
    assert!(harness.app.tabs.active().editor.contour_edit().is_some(), "the mode is still live");
}

#[test]
fn a_typed_distance_and_angle_move_the_latched_corner() {
    // The two plates of a latched move are the delta of the move, so a corner moved to 50 mm at
    // 120° is typed, not aimed: the same grammar the point being placed has (ADR 0126, 0129).
    let (mut harness, object, corner) = sketching("frame-contour-latch-typed");
    let before = harness.revision();
    let from = node_point_mm(&harness, object, [0.0, 0.0]);
    harness.click(from, egui::PointerButton::Primary);
    harness.click(from, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().contour_gizmo.is_latched(), "the second click latched the move");

    type_text(&mut harness, "50");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    type_text(&mut harness, "120");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);

    assert_eq!(harness.revision().get(), before.get() + 1, "Enter drops the move as one command");
    let stored = stored_corner(&harness, object, corner);
    let radians = 120f64.to_radians();
    let expected = [
        Length::from_micrometres((50.0 * radians.cos() * 1_000.0).round() as i64),
        Length::from_micrometres((50.0 * radians.sin() * 1_000.0).round() as i64),
    ];
    assert!(same_point(stored, expected), "the typed distance and angle moved the corner: {stored:?}");
}

/// Every drawing tool the Sketch tab ships, in the order the ribbon declares them.
fn sketch_tools() -> [DrawTool; 17] {
    [
        DrawTool::Line,
        DrawTool::LineByAngle,
        DrawTool::Polyline,
        DrawTool::Arc,
        DrawTool::ArcFromCenter,
        DrawTool::ArcByRadius,
        DrawTool::Rectangle,
        DrawTool::RectangleFromCenter,
        DrawTool::RectangleFromCenterDirected,
        DrawTool::RectangleTilted,
        DrawTool::Circle,
        DrawTool::CircleDiameter,
        DrawTool::CircleThreePoints,
        DrawTool::CircleTangent,
        DrawTool::RegularPolygon,
        DrawTool::PolygonApothem,
        DrawTool::PolygonByEdge,
    ]
}

/// The three rounds the sphere cell offers, which share the sketch's stages but not its intent.
fn sphere_tools() -> [DrawTool; 3] {
    [DrawTool::Sphere, DrawTool::SphereDiameter, DrawTool::SphereThreePoints]
}

/// Starts `tool` the way a ribbon cell does: a fresh draft and no pointer state from the old one.
fn arm_sketch(harness: &mut Harness, tool: DrawTool) {
    harness.app.tabs.active_mut().editor.start_drawing_with(tool, 6);
    harness.app.tabs.active_mut().draw_gizmo.reset();
}

/// The points a tool takes, chosen so every stage but the last can still be continued.
///
/// A second point of a rectangle must leave a height, while a third point of an arc must leave the
/// two before it non-collinear, so the sequence follows the count the tool declares.
fn stage_samples(tool: DrawTool) -> &'static [[i64; 2]] {
    match tool.points() {
        Some(3) => &[[0, 0], [200, 0], [200, 150]],
        // The corner, a point on each of its two lines, then a centre inside the wedge: every stage
        // of a tangent circle leaves the next one something to be measured against.
        Some(4) => &[[0, 0], [200, 0], [0, 200], [100, 100]],
        Some(_) => &[[0, 0], [200, 150]],
        None => &[[0, 0], [200, 150], [0, 200]],
    }
}

/// Places a point of a stage directly, so a test does not depend on where a click lands.
fn push_stage_point(harness: &mut Harness, point: [i64; 2]) {
    harness
        .app
        .tabs
        .active_mut()
        .editor
        .drawing_point([mesh(point[0]), mesh(point[1])])
        .expect("a valid point of the stage");
}

/// The screen positions a stage is read at: the middle, both diagonals and the four corners.
fn sketch_hovers(scene: egui::Rect) -> [egui::Pos2; 7] {
    let inset = egui::vec2(40.0, 40.0);
    [
        scene.center(),
        scene.center() + egui::vec2(scene.width() * 0.3, 0.0),
        scene.center() + egui::vec2(0.0, scene.height() * 0.3),
        scene.left_top() + inset,
        scene.right_top() + egui::vec2(-inset.x, inset.y),
        scene.left_bottom() + egui::vec2(inset.x, -inset.y),
        scene.right_bottom() - inset,
    ]
}

/// Every plate of the stage is drawn, stays inside the view and covers no other plate.
fn assert_plates_apart(plates: &[(FieldParam, egui::Rect)], scene: egui::Rect, context: &str) {
    assert!(!plates.is_empty(), "{context}: the stage shows its numbers");
    for (param, rect) in plates {
        assert!(rect.is_positive(), "{context}: {param:?} drew a plate: {rect:?}");
        assert!(scene.contains_rect(*rect), "{context}: {param:?} stays in the view: {rect:?}");
    }
    for (index, (param, rect)) in plates.iter().enumerate() {
        for (other, other_rect) in &plates[index + 1..] {
            assert!(!rect.intersects(*other_rect), "{context}: {param:?} covers {other:?}: {rect:?} vs {other_rect:?}");
        }
    }
}

/// No plate reaches the pointer.
///
/// A field that settles under the cursor is a field the pointer has to fight: the sketch stops
/// following the hand until the pointer leaves the plate again. The clearance the layout keeps is
/// measured here, one point inside it, so a plate that merely touches the rim still passes.
fn assert_plates_clear_of(plates: &[(FieldParam, egui::Rect)], pointer: egui::Pos2, context: &str) {
    for (param, rect) in plates {
        assert!(
            !rect.expand(ui::CURSOR_CLEARANCE - 1.0).contains(pointer),
            "{context}: {param:?} sits under the pointer: {rect:?} holds {pointer:?}"
        );
    }
}

#[test]
fn every_sketch_stage_draws_every_plate_apart() {
    // The reclamation behind X43: the first point showed one plate because X and Y shared an anchor,
    // and a length and its angle covered each other when their anchors came close. Every tool and
    // every stage it can measure is read at seven positions of the view; at each one the whole set
    // is on screen, no plate covers another, and the first point always shows both coordinates.
    let mut harness = Harness::new("frame-sketch-plates");
    harness.settle();
    let scene = harness.scene();
    let hovers = sketch_hovers(scene);
    let samples = [[0_i64, 0_i64], [200, 0], [200, 150]];
    // The sphere's three rounds are stages of the same table, so their plates are read here too.
    for tool in sketch_tools().into_iter().chain(sphere_tools()) {
        let need = tool.points().unwrap_or(3);
        for placed in 0..need {
            if tool.primitive_kind().is_some() {
                harness.app.tabs.active_mut().editor.start_primitive_drawing(tool).expect("a sphere round");
                harness.app.tabs.active_mut().draw_gizmo.reset();
            } else {
                arm_sketch(&mut harness, tool);
            }
            for point in &samples[..placed] {
                push_stage_point(&mut harness, *point);
            }
            for (index, hover) in hovers.iter().enumerate() {
                harness.hover(*hover);
                let plates = harness.app.tabs.active().draw_gizmo.plate_rects();
                let context = format!("{tool:?} after {placed} points at hover {index}");
                assert_plates_apart(&plates, scene, &context);
                assert_plates_clear_of(&plates, *hover, &context);
                if placed == 0 {
                    assert!(plates.iter().any(|(param, _)| *param == FieldParam::X), "{context}: X is drawn");
                    assert!(plates.iter().any(|(param, _)| *param == FieldParam::Y), "{context}: Y is drawn");
                }
            }
        }
    }

    // The polyline has a stage no other tool has: an arc armed at the chain's end, which the next
    // click finishes. It measures the same length and angle from the stored end and must lay out.
    arm_sketch(&mut harness, DrawTool::Polyline);
    push_stage_point(&mut harness, [0, 0]);
    push_stage_point(&mut harness, [200, 0]);
    harness.app.tabs.active_mut().editor.set_drawing_arc_mode(true);
    harness.app.tabs.active_mut().editor.drawing_arc_through([mesh(200), mesh(150)]).expect("an arc is armed");
    for (index, hover) in hovers.iter().enumerate() {
        harness.hover(*hover);
        let plates = harness.app.tabs.active().draw_gizmo.plate_rects();
        let context = format!("a pending arc at hover {index}");
        assert_plates_apart(&plates, scene, &context);
        assert_plates_clear_of(&plates, *hover, &context);
        assert!(plates.iter().any(|(param, _)| *param == FieldParam::Length), "{context}: the chord is read");
        assert!(plates.iter().any(|(param, _)| *param == FieldParam::Angle), "{context}: the angle is read");
    }
}

#[test]
fn switching_a_sketch_tool_mid_draft_starts_a_clean_stage() {
    // A tool change is one gesture, not "cancel, then start" (ADR 0076, X12): the draft, the arc
    // mode, the typed locks and the plates of the old tool go with it, and the new tool's first
    // point is its own X and Y. Every pair of neighbouring tools is switched after zero, one and
    // two points, and the pending arc and the panel intent are checked on their own.
    let mut harness = Harness::new("frame-sketch-switch");
    harness.settle();
    let scene = harness.scene();
    let hover = scene.center() + egui::vec2(32.0, 24.0);
    let tools = sketch_tools();
    for (index, from) in tools.iter().enumerate() {
        let to = tools[(index + 1) % tools.len()];
        let need = from.points().unwrap_or(2);
        let samples = stage_samples(*from);
        for placed in 0..=need {
            arm_sketch(&mut harness, *from);
            for point in &samples[..placed] {
                push_stage_point(&mut harness, *point);
            }
            arm_sketch(&mut harness, to);
            harness.hover(hover);
            let context = format!("{from:?} with {placed} points switched to {to:?}");
            let draft = harness.app.tabs.active().editor.drawing().expect("the new tool runs");
            assert_eq!(draft.tool(), to, "{context}: the new tool owns the draft");
            assert!(draft.points().is_empty(), "{context}: no point of the old draft survives");
            assert!(!draft.arc_mode(), "{context}: the old arc mode is gone");
            assert!(draft.pending_arc().is_none(), "{context}: the old arc is gone");
            assert_eq!(harness.app.tabs.active().editor.drawing_intent(), DrawIntent::Path, "{context}: a sketch");
            let plates = harness.app.tabs.active().draw_gizmo.plate_rects();
            assert_plates_apart(&plates, scene, &context);
            assert!(plates.iter().any(|(param, _)| *param == FieldParam::X), "{context}: X is the new point");
            assert!(plates.iter().any(|(param, _)| *param == FieldParam::Y), "{context}: Y is the new point");
        }
    }

    // A tool change that bypasses the shell's pointer reset still rebuilds the plates: a typed lock
    // promises one number of one point of one tool, so the new tool's first point is its own X and Y.
    arm_sketch(&mut harness, DrawTool::Circle);
    harness.hover(hover);
    let expected = harness.app.tabs.active().draw_gizmo.point_preview().expect("the circle's first point");
    arm_sketch(&mut harness, DrawTool::Line);
    harness.hover(hover);
    type_text(&mut harness, "999");
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    harness.app.tabs.active_mut().editor.start_drawing_with(DrawTool::Circle, 6);
    harness.hover(hover);
    assert!(
        harness.app.tabs.active().editor.drawing().is_some_and(|draft| draft.tool() == DrawTool::Circle),
        "the circle owns the draft"
    );
    let previewed = harness.app.tabs.active().draw_gizmo.point_preview().expect("the circle's first point");
    assert_eq!(previewed, expected, "the line's typed X does not reach the circle's first point");

    // Choosing the same cell again restarts it, so a double click does not keep a half figure.
    arm_sketch(&mut harness, DrawTool::Line);
    push_stage_point(&mut harness, [0, 0]);
    arm_sketch(&mut harness, DrawTool::Line);
    harness.hover(hover);
    assert!(
        harness.app.tabs.active().editor.drawing().is_some_and(|draft| draft.points().is_empty()),
        "the same tool starts from its first point"
    );

    // A pending arc is part of the old draft and cannot leak into the new tool.
    arm_sketch(&mut harness, DrawTool::Polyline);
    push_stage_point(&mut harness, [0, 0]);
    push_stage_point(&mut harness, [200, 0]);
    harness.app.tabs.active_mut().editor.set_drawing_arc_mode(true);
    harness.app.tabs.active_mut().editor.drawing_arc_through([mesh(200), mesh(150)]).expect("an arc is armed");
    assert!(harness.app.tabs.active().editor.drawing().is_some_and(|draft| draft.pending_arc().is_some()));
    arm_sketch(&mut harness, DrawTool::Circle);
    harness.hover(hover);
    let draft = harness.app.tabs.active().editor.drawing().expect("the circle runs");
    assert_eq!(draft.tool(), DrawTool::Circle, "the circle replaced the chain");
    assert!(draft.pending_arc().is_none(), "the armed arc went with the chain");
    assert!(!draft.arc_mode(), "a circle has no arc mode");

    // The panel-from-contour intent is the draft's, so a sketch cell after it is a path again.
    harness.app.tabs.active_mut().editor.start_panel_drawing();
    push_stage_point(&mut harness, [0, 0]);
    push_stage_point(&mut harness, [200, 0]);
    assert_eq!(harness.app.tabs.active().editor.drawing_intent(), DrawIntent::Panel);
    arm_sketch(&mut harness, DrawTool::Circle);
    assert_eq!(
        harness.app.tabs.active().editor.drawing_intent(),
        DrawIntent::Path,
        "a sketch cell never inherits the board intent"
    );

    // Another pointer mode leaves the drawing and its plates; a later sketch starts clean.
    arm_sketch(&mut harness, DrawTool::Rectangle);
    push_stage_point(&mut harness, [0, 0]);
    harness.hover(hover);
    assert!(!harness.app.tabs.active().draw_gizmo.plate_rects().is_empty(), "the rectangle shows its plates");
    harness.app.tabs.active_mut().editor.arm_measure();
    harness.hover(hover);
    assert!(harness.app.tabs.active().editor.drawing().is_none(), "the ruler left the drawing");
    assert!(harness.app.tabs.active().draw_gizmo.plate_rects().is_empty(), "and its plates went with it");
    arm_sketch(&mut harness, DrawTool::Arc);
    harness.hover(hover);
    let plates = harness.app.tabs.active().draw_gizmo.plate_rects();
    assert_plates_apart(&plates, scene, "an arc after the ruler");
    assert!(plates.iter().any(|(param, _)| *param == FieldParam::X), "the arc starts at a point");
    assert!(plates.iter().any(|(param, _)| *param == FieldParam::Y), "the arc starts at a point");
}

/// The screen rectangle the frame's whole model covers, projected from its own vertices.
///
/// A test aims a band at the model the way the person does — by looking at it — instead of repeating
/// where the camera put it.
fn model_screen_rect(harness: &Harness) -> egui::Rect {
    let document = harness.app.tabs.active();
    let frame = document.frame();
    let scene = harness.scene();
    let mut rect = egui::Rect::NOTHING;
    for drawable in frame.drawables() {
        for position in drawable.mesh.positions.iter() {
            let world = drawable.world_transform.transform_point3(geom::DVec3::new(
                f64::from(position[0]),
                f64::from(position[1]),
                f64::from(position[2]),
            ));
            if let Some(point) = gizmo_math::screen_point(frame.camera, scene, world) {
                rect = rect.union(egui::Rect::from_min_max(point, point));
            }
        }
    }
    rect
}

/// A point of the scene with nothing drawn under it and no chrome over it.
///
/// The sample scene is fitted into the view with a margin, so the points just outside the model's
/// own screen rectangle are empty space; which of the four the floating panels leave free is the
/// frame's business, so the search asks the chrome instead of repeating a layout.
fn free_scene_point(harness: &mut Harness, model: egui::Rect) -> egui::Pos2 {
    let chrome = harness.settle();
    let scene = harness.scene();
    let offset = 40.0;
    let candidates = [
        egui::pos2(model.left() - offset, model.bottom() + offset),
        egui::pos2(model.right() + offset, model.bottom() + offset),
        egui::pos2(model.left() - offset, model.top() - offset),
        egui::pos2(model.right() + offset, model.top() - offset),
    ];
    for candidate in candidates {
        if !scene.contains(candidate) || chrome.covers(candidate) {
            continue;
        }
        let document = harness.app.tabs.active();
        if crate::mesh_pick::pick_surface(scene, document.frame(), candidate).is_none() {
            return candidate;
        }
    }
    panic!("the sample scene leaves no empty corner")
}

#[test]
fn a_band_is_drawn_only_while_the_pointer_drags_on_empty_space() {
    // U103: a press on the scene with nothing under it can become a rubber band, and nothing else
    // can. The band is drawn between the press and the release and never after it, a press on the
    // model is still a pick, and the release is what selects.
    let mut harness = Harness::new("frame-rubber-band");
    harness.settle();
    let model = model_screen_rect(&harness);
    let empty = free_scene_point(&mut harness, model);
    // The corner holds no shape, so a click there is the plain click that takes nothing.
    harness.click(empty, egui::PointerButton::Primary);
    assert!(harness.selected().is_empty(), "the empty corner takes nothing");
    assert!(harness.app.tabs.active().rubber_band().is_none(), "a click leaves no band behind");

    // A press on the model picks it, and the drag that follows draws no band.
    harness.click(harness.scene().center(), egui::PointerButton::Primary);
    let picked = harness.selected();
    assert_eq!(picked.len(), 1, "the middle of the scene holds one object");
    let on_model = harness.node_point(picked[0]);
    harness.press_at(on_model, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(on_model + egui::vec2(40.0, 20.0))]);
    assert!(harness.app.tabs.active().rubber_band().is_none(), "a drag from the model is not a band");
    harness.release_at(on_model + egui::vec2(40.0, 20.0), egui::PointerButton::Primary);
    harness.settle();

    // A drag on empty space draws the band around the whole model, and the release selects with it.
    let model = model_screen_rect(&harness);
    let from = egui::pos2(model.left() - 60.0, model.bottom() + 60.0);
    let to = egui::pos2(model.right() + 60.0, model.top() - 60.0);
    let chrome = harness.settle();
    assert!(!chrome.covers(from) && !chrome.covers(to), "both corners of the band are the scene");
    let revision = harness.revision();
    harness.press_at(from, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(to)]);
    let band = harness.app.tabs.active().rubber_band().expect("the drag draws the band");
    assert_eq!(band.from, from, "the band starts where the press landed");
    assert_eq!(band.to, to, "and follows the pointer");
    assert!(harness.selected().is_empty() || harness.selected() == picked, "drawing a band selects nothing yet");
    harness.release_at(to, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.tabs.active().rubber_band().is_none(), "the released band is gone");
    let taken = harness.selected();
    assert!(taken.contains(&picked[0]), "a window around the model takes what a click on it takes");
    assert!(taken.len() > 1, "and the sample scene gives the band several objects");
    assert_eq!(harness.revision(), revision, "selecting is view state, never a document edit");

    // Escape drops a live band: the release that follows selects nothing and closes no level.
    let level = harness.selected();
    harness.press_at(from, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(to)]);
    assert!(harness.app.tabs.active().rubber_band().is_some(), "the band is live before the key");
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().rubber_band().is_none(), "Escape drops the band");
    harness.release_at(to, egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(harness.selected(), level, "the dropped band selects nothing and changes no level");
}

#[test]
fn a_board_changed_in_the_directory_reaches_the_open_scene() {
    // The directory is edited in its own application, so the window has to apply a new revision by
    // itself: the panel is cut from the new board, the card names it, and the history is the one the
    // person left, because a directory is not the document (ADR 0148, `nomenclature.md` §13, O5).
    let size = model::PanelNominalSize::new(testkit::millimetres(600), testkit::millimetres(400)).expect("a panel");
    let root = model::Container::new(Id::new(1).expect("id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("a project");
    let root = project.root().id();
    let panel = project
        .add_panel(
            root,
            "Side",
            size,
            Some(testkit::sample_material_id()),
            testkit::millimetres(18),
            model::Placement::IDENTITY,
        )
        .expect("a panel cut from the sample board");
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    session
        .dispatch("panel.rename", &serde_json::json!({ "panel": panel, "name": "Side 2" }))
        .expect("one edit, so the history has something to lose");
    let mut harness = Harness::with_session("frame-directory-row", session);
    harness.app.tabs.active_mut().editor.select_node(Some(panel));
    harness.settle();
    assert!(harness.drew("Chipboard"), "the card names the board the panel is cut from");
    assert_eq!(harness.thickness(panel), testkit::millimetres(18), "and the panel is 18 mm thick");

    // Another application writes the workshop's folder while the window is open.
    let folder =
        harness.path.parent().expect("the settings file has a folder").join(crate::catalogue_watch::CATALOGUE_DIR);
    crate::test_support::write_sample_folder(&folder, testkit::millimetres(25), "Graphite oak");
    let board = testkit::sample_material_id();
    let reloaded = harness
        .until(|app| app.tabs.active().session.catalogue().board(board).is_some_and(|row| row.name == "Graphite oak"));
    assert!(reloaded, "the window reads the new rows without a restart");

    harness.settle();
    assert!(harness.drew("Graphite oak"), "the card names the board the directory now holds");
    assert_eq!(harness.thickness(panel), testkit::millimetres(25), "and the panel is cut again, from it");
    assert!(harness.app.tabs.active().can_undo(), "the history is the one the person left");
    harness.app.tabs.active_mut().undo();
    assert_eq!(
        harness.app.tabs.active().session.project().panel(panel).expect("panel").name(),
        "Side",
        "and it takes back the person's edit, not the directory's"
    );
}

#[test]
fn a_carried_piece_gives_its_hand_back_when_the_mouse_leaves_the_work_area() {
    // X70's follow-up: while the carry's hand is displaced the square is not where the system pointer
    // is, and everything hit-tested at the system pointer would disagree with what the maker sees.
    // The wheel works under the hand all the same, and leaving the work area hands the pointer back.
    let (session, panel) = one_wide_panel();
    let mut harness = Harness::with_session("frame-hand-leaves", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    // The carry is the hand's: the workspace's snaps would catch the piece at round millimetres and
    // the test is about the hand, not about them (U116).
    harness.app.tabs.active_mut().set_snap_kind(SnapKind::Centre, false);
    harness.settle();

    let body = harness.node_point(panel);
    harness.click(body, egui::PointerButton::Primary);
    // The pointer under the carry must stay in the work area: the wheel is read where the system
    // pointer is, and a panel that floats over that point owns it (U136 widened the inspector).
    let scene = harness.scene();
    let at = egui::pos2(
        (body.x + 40.0).clamp(scene.left() + 20.0, scene.right() - 20.0),
        (body.y - 60.0).clamp(scene.top() + 20.0, scene.bottom() - 20.0),
    );
    harness.hover(at);
    assert!(harness.app.tabs.active().holding_piece(), "the panel is in hand");
    let carried = harness.app.tabs.active().carried_delta();

    // A pan puts the hand on the piece; it is not where the system pointer is any more. The pan is
    // kept short enough that the pointer it leaves behind stays in the work area: the wheel is read
    // where the system pointer is, and the widened inspector owns the right edge (U136).
    let pan = egui::vec2(200.0, 20.0);
    harness.drag(at, pan, egui::PointerButton::Secondary);
    harness.run(Vec::new());
    assert!(harness.app.tabs.active().carry_hand().is_some(), "the hand came back to the piece");

    // The wheel still zooms under that hand, and it zooms about it.
    let camera = harness.camera();
    let wheel = |points: f32| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, points),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    };
    harness.run(vec![wheel(-60.0)]);
    harness.settle();
    assert_ne!(harness.camera(), camera, "the wheel zooms with a carried piece in hand");
    let kept = harness.app.tabs.active().carried_delta();
    assert!((kept - carried).length() < 1.0e-3, "and the piece keeps its gaps: {kept:?} from {carried:?}");

    // The mouse leaves the work area for a panel: the hand goes back to the pointer, and the piece
    // stays where it is rather than jumping to it.
    let chrome = harness.settle();
    // Any point outside the work area will do: the ribbon's own band is one, and it is always up.
    let panel_row = chrome.panels.left.map_or_else(|| egui::pos2(60.0, 60.0), |tree| tree.center());
    let panel_row = if harness.scene().contains(panel_row) { egui::pos2(60.0, 60.0) } else { panel_row };
    harness.hover(panel_row);
    assert!(!harness.scene().contains(panel_row), "the tree is outside the work area");
    assert!(harness.app.tabs.active().carry_hand().is_none(), "the hand is the pointer again");
    let kept = harness.app.tabs.active().carried_delta();
    assert!((kept - carried).length() < 1.0e-3, "the piece did not jump to it: {kept:?}");
}

#[test]
fn a_view_preset_and_home_leave_the_piece_where_it_stands() {
    // X67: the owner moved a panel, switched the view to *Front* and then pressed Home, and the panel
    // was nowhere near the pointer. A view preset is the eye's, not the hand's: the panel keeps its
    // distance to its neighbour, and the pointer is what comes back onto the panel (ADR 0156).
    let (project, product, panel) = product_with_a_side_panel();
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let mut harness = Harness::with_session("frame-view-preset-carry", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    // The carry is the hand's: the workspace's snaps would catch the piece at round millimetres and
    // the test is about the hand, not about them (U116).
    harness.app.tabs.active_mut().set_snap_kind(SnapKind::Centre, false);
    harness.settle();

    let body = harness.node_point(panel);
    harness.click(body, egui::PointerButton::Primary);
    let at = body + egui::vec2(70.0, -90.0);
    harness.hover(at);
    assert!(harness.app.tabs.active().holding_piece(), "the board is in hand");
    let carried = harness.app.tabs.active().carried_delta();
    let placed = harness.app.tabs.active().session.project().world_placement(panel).expect("a world frame");

    for name in ["Front", "Home"] {
        if name == "Front" {
            harness.app.tabs.active_mut().apply_view_preset(ui::display::OpeningView::Front);
        } else {
            harness.app.tabs.active_mut().home_view();
        }
        harness.settle();
        assert!(harness.app.tabs.active().holding_piece(), "{name} does not end the carry");
        let kept = harness.app.tabs.active().carried_delta();
        assert!((kept - carried).length() < 1.0e-3, "{name} moves no piece: {kept:?} from {carried:?}");
        assert_eq!(
            harness.app.tabs.active().session.project().world_placement(panel),
            Some(placed),
            "{name} leaves the board where it stands in the room"
        );

        // The hand comes back onto the piece, which is what the maker sees as "still in hand".
        harness.run(Vec::new());
        let hand =
            harness.app.tabs.active().carry_hand().unwrap_or_else(|| panic!("the carry has its own hand after {name}"));
        let back = hand - piece_middle(&harness, panel);
        assert!(back.length() < 3.0, "the hand is back in the middle of the board after {name}: {back:?}");
    }

    assert!(harness.app.tabs.active().holding_piece(), "the piece is still in hand");
}

#[test]
fn a_pan_under_a_carried_piece_leaves_the_piece_where_it_was() {
    // X67, the owner's own sequence: take a panel, pan the view a long way with the right button, and
    // come back to the panel. The pan must not move the panel — its distance to its neighbour is a
    // document value and a view gesture writes nothing — so the *pointer* is what comes back to the
    // piece, on the frame the gesture ends (ADR 0156).
    let (session, panel) = one_wide_panel();
    let mut harness = Harness::with_session("frame-pan-carry", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();

    let screen = |harness: &Harness| {
        let project = harness.app.tabs.active().session.project();
        let moved = project.pivot_world(panel).expect("a pivot") + harness.app.tabs.active().carried_delta();
        gizmo_math::screen_point(harness.camera(), harness.scene(), moved).expect("the piece is on screen")
    };
    let body = harness.node_point(panel);
    harness.click(body, egui::PointerButton::Primary);
    // The pointer under the carry must stay in the work area: the wheel is read where the system
    // pointer is, and a panel that floats over that point owns it (U136 widened the inspector).
    let scene = harness.scene();
    let at = egui::pos2(
        (body.x + 40.0).clamp(scene.left() + 20.0, scene.right() - 20.0),
        (body.y - 60.0).clamp(scene.top() + 20.0, scene.bottom() - 20.0),
    );
    harness.hover(at);
    assert!(harness.app.tabs.active().holding_piece(), "the panel is in hand");
    let carried = harness.app.tabs.active().carried_delta();
    let placed = harness.app.tabs.active().session.project().world_placement(panel).expect("a world frame");

    // A long sideways pan with the right button: the view slides under the hand, the piece does not.
    let pan = egui::vec2(420.0, 30.0);
    harness.press_at(at, egui::PointerButton::Secondary);
    for step in 1..=8 {
        harness.run(vec![egui::Event::PointerMoved(at + pan * (step as f32 / 8.0))]);
        // While the gesture runs the pointer is hidden: a cursor standing still while the world
        // slides under it is the picture of a piece being left behind, and it is not what happens.
        if step == 4 {
            // The work area draws its own square, so hiding the pointer is not drawing it: a square
            // standing still over the scene sliding under it is the picture of a piece left behind.
            assert!(harness.app.tabs.active().hides_pointer(), "the pointer is hidden for the pan");
            assert!(harness.app.shell.work_cursor.is_none(), "and its square is not drawn");
            assert_eq!(harness.cursor, egui::CursorIcon::None, "and no system arrow shows in its place");
        }
    }
    harness.release_at(at + pan, egui::PointerButton::Secondary);
    harness.run(Vec::new());
    assert!(harness.app.tabs.active().holding_piece(), "the pan leaves the move mode alone");
    let after_pan = harness.app.tabs.active().carried_delta();
    assert!((after_pan - carried).length() < 1.0e-3, "the pan carried nothing: {after_pan:?} from {carried:?}");
    assert_eq!(
        harness.app.tabs.active().session.project().world_placement(panel),
        Some(placed),
        "and it moved the panel nowhere"
    );
    // The pan slides the world under the pointer, so the piece slides on screen with it; what the
    // pan must not do is move the piece in the room, which the two lines above check.
    let apart = (screen(&harness) - (at + pan)).length();
    assert!(apart.is_finite(), "the piece is still on screen: {apart}");

    // The gesture is over, so the carry puts its own hand back on the piece: the square is drawn in
    // the middle of the board, which is where a maker reaches for it, and the piece has not moved.
    harness.run(Vec::new());
    assert!(!harness.app.tabs.active().hides_pointer(), "the pointer comes back when the gesture ends");
    assert!(harness.app.tabs.active().holding_piece(), "the panel is still in hand");
    let after_home = harness.app.tabs.active().carried_delta();
    assert!((after_home - carried).length() < 1.0e-3, "and has not moved: {after_home:?}");
    let middle = piece_middle(&harness, panel);
    let hand = harness.app.tabs.active().carry_hand().expect("the carry has its own hand after a pan");
    let back = hand - middle;
    assert!(back.length() < 3.0, "the hand is back in the middle of the board: {back:?} from {middle:?}");

    // Carrying on from there: the mouse moves the hand by its own movement, and the hand carries the
    // piece 1:1 — the pointer never jumped, so the piece does not either.
    let before = harness.app.tabs.active().carried_delta();
    harness.hover(at + pan + egui::vec2(0.0, -30.0));
    let carried_on = (harness.app.tabs.active().carried_delta() - before).length();
    assert!(carried_on > 1.0, "the mouse carries the piece again from the hand: {carried_on} mm");
}

/// The empty-space ghost passes the board its ray meets and holds at the frame's envelope (N23).
///
/// The point under the pointer cannot read the hand's place on a face square to the free axis — a
/// shelf's top names one height for the whole face — so the tool carries the part from the place
/// that face named and moves it with every millimetre the hand goes. A pointer that leaves the
/// piece keeps the ghost, so the click still creates what was drawn.
#[test]
fn the_fill_ghost_passes_the_board_it_meets_and_holds_at_the_frame_envelope() {
    // An empty scene: the sample session's loose parts stand inside a frame created at the origin,
    // and a void holding a part is refused by the niche (ADR 0106).
    let mut harness = Harness::with_session("frame-fill-passes", crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    harness.app.product_card.start();
    harness.settle();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    let (product, rect, camera) = {
        let document = harness.app.tabs.active_mut();
        let product = document.session.active_product().expect("the card opens the frame");
        // A shelf 350 mm above the frame's floor, spanning the whole footprint the card made.
        let nominal =
            model::PanelNominalSize::new(testkit::millimetres(600), testkit::millimetres(560)).expect("a shelf size");
        let placement = model::Placement::IDENTITY
            .with_translation(Length::ZERO, Length::ZERO, testkit::millimetres(350))
            .expect("a placement");
        document
            .editor
            .create_panel_sized(
                &mut document.session,
                product,
                "Shelf".to_owned(),
                nominal,
                ui::PanelShape::default(),
                placement,
                Some(ClassCode::HORIZONTAL_PANEL),
            )
            .expect("the shelf lands in the open frame");
        document
            .editor
            .arm_fill(&document.session, ClassCode::HORIZONTAL_PANEL, model::FillMode::Fit, Lang::En)
            .expect("the shelf fill arms inside the open frame");
        (product, document.scene_rect().expect("a scene rectangle"), document.camera())
    };
    let pointer_at = |world: geom::DVec3| {
        let pointer = gizmo_math::screen_point(camera, rect, world).expect("the frame is on screen");
        assert!(rect.contains(pointer), "{pointer:?} is on the scene");
        pointer
    };
    let ghost = |harness: &Harness| harness.app.tabs.active().fill_gizmo.ghost().cloned();

    // Under the shelf the ray meets the frame's near wall, which runs along the height, so the point
    // itself reads the hand: the part stands where the pointer is.
    harness.hover(pointer_at(geom::DVec3::new(300.0, 520.0, 250.0)));
    let below = ghost(&harness).expect("the void under the shelf takes a ghost").free_low;
    assert!((120.0..350.0).contains(&below), "the part stands under the shelf where the hand is: {below}");

    // Over the shelf's own top face the point names one height for the whole face; the hand carries
    // the part past the board instead of sticking it there.
    harness.hover(pointer_at(geom::DVec3::new(300.0, 500.0, 368.0)));
    let near = ghost(&harness).expect("the cell above the shelf takes a ghost").free_low;
    assert!(near >= 367.5, "the part jumps into the cell above the shelf: {near}");
    harness.hover(pointer_at(geom::DVec3::new(300.0, 260.0, 368.0)));
    let far = ghost(&harness).expect("the ghost stays in the cell above the shelf").free_low;
    assert!(far > near + 50.0, "the part passes the board as the hand does: {near} then {far}");
    let carried = ghost(&harness).expect("the ghost holds a measurement");

    // A pointer past the frame's envelope names no cell: the ghost holds the last part it could
    // place, and the click writes exactly that part.
    let model = model_screen_rect(&harness);
    let outside = free_scene_point(&mut harness, model);
    harness.hover(outside);
    assert_eq!(ghost(&harness).map(|ghost| ghost.placement), Some(carried.placement), "the ghost holds");
    let before = harness.revision();
    harness.click(outside, egui::PointerButton::Primary);

    let document = harness.app.tabs.active();
    let created = document.editor.selected_node().expect("the click created a part");
    let panel = document.session.project().panel(created).expect("it is a panel");
    assert_eq!(panel.placement(), carried.placement, "the click writes the ghost that was drawn");
    assert_eq!(panel.nominal_size(), carried.nominal_size, "and its size");
    assert_eq!(document.session.project().parent_of(created), Some(product), "it lands in the open frame");
    assert!(harness.revision() > before, "the click is the one write of the gesture");

    let document = harness.app.tabs.active_mut();
    document.session.undo().expect("one undo step");
    assert!(document.session.project().panel(created).is_none(), "one undo removes the part");
}

/// The screen places the eight corners of `node`'s world box would take, plus `delta`.
///
/// The bit order is the one the brackets promise: bit 0 picks the `x` maximum, bit 1 the `y` and bit
/// 2 the `z`, so a box's own bracket and its corner are read in one order in a test and in the shell.
fn box_corners(harness: &Harness, node: Id, delta: geom::DVec3) -> Vec<egui::Pos2> {
    let (low, high) = harness.app.tabs.active().session.project().world_box(node).expect("the node has a box");
    let camera = harness.camera();
    let scene = harness.scene();
    (0..8)
        .filter_map(|index| {
            let pick = |bit: usize, low: f64, high: f64| if index & bit == 0 { low } else { high };
            let corner = geom::DVec3::new(pick(1, low.x, high.x), pick(2, low.y, high.y), pick(4, low.z, high.z));
            gizmo_math::screen_point(camera, scene, corner + delta)
        })
        .collect()
}

/// The screen travel a carried piece has shown, measured from the pivot at the take.
fn carried_screen(harness: &Harness, pivot: geom::DVec3) -> egui::Vec2 {
    let delta = harness.app.tabs.active().carried_delta();
    let at =
        gizmo_math::screen_point(harness.camera(), harness.scene(), pivot + delta).expect("the pivot is on screen");
    at - gizmo_math::screen_point(harness.camera(), harness.scene(), pivot).expect("the pivot was on screen")
}

#[test]
fn a_floor_frame_keeps_the_hand_on_both_floor_directions() {
    // X75: the owner's report. A floor frame was sluggish under the hand — the cursor ran away from
    // it — because a multi-axis carry met the pointer on the camera's plane and the rule then kept
    // only the horizontal part of that delta: 120 points across the screen and 80 up moved the piece
    // 113 and 21. The plane a carried piece is met on is now the one its class allows (ADR 0164), so
    // the piece keeps the screen offset the click gave it on both directions of the floor.
    let (session, frame) = one_floor_frame("10.01.01");
    let mut harness = Harness::with_session("frame-carry-under-hand", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();

    let pivot = harness.app.tabs.active().session.project().pivot_world(frame).expect("a pivot");
    let body = piece_middle(&harness, frame);
    harness.click(body, egui::PointerButton::Primary);
    // The hand travels in steps, the way a person's does, and the piece keeps it at every one.
    let mut travel = egui::Vec2::ZERO;
    for step in [egui::vec2(40.0, -30.0), egui::vec2(60.0, 20.0), egui::vec2(-25.0, -45.0)] {
        travel += step;
        harness.hover(body + travel);
        let shown = carried_screen(&harness, pivot);
        assert!((shown - travel).length() < 1.5, "the frame keeps the hand at {travel:?}: it moved {shown:?}");
        let height = harness.app.tabs.active().session.project().pivot_world(frame).expect("a pivot").z;
        assert!(height.abs() < 1.0e-6, "and its class keeps it on the floor: {height}");
    }
    assert!(harness.app.tabs.active().holding_piece(), "the frame is still in hand");
    assert!(
        (harness.app.tabs.active().session.project().revision()).get() == harness.revision().get(),
        "a carry writes nothing before the click that puts it down"
    );
}

#[test]
fn a_frames_brackets_travel_with_the_piece_in_hand() {
    // X75: the level that is open brackets its box from the frame the document still holds, so a
    // carried frame left its eight corner marks at the old place. The overlay reads the drag's
    // preview now, as the renderer does, and the marks come back with the piece on Escape.
    let (mut session, frame) = one_floor_frame("10.01.01");
    assert!(session.open_product(frame), "the frame opens");
    let mut harness = Harness::with_session("frame-carry-brackets", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();
    assert_eq!(harness.app.tabs.active().brackets.len(), 8, "the open frame brackets its authored box");

    let body = frame_edge_point(&harness, frame);
    harness.click(body, egui::PointerButton::Primary);
    harness.hover(body + egui::vec2(90.0, -60.0));
    let delta = harness.app.tabs.active().carried_delta();
    assert!(delta.length() > 1.0, "the frame is in hand and moved: {delta:?}");

    let moved = box_corners(&harness, frame, delta);
    let brackets = harness.app.tabs.active().brackets.clone();
    assert_eq!(brackets.len(), moved.len(), "every corner of the box keeps its bracket");
    for (bracket, corner) in brackets.iter().zip(&moved) {
        assert!(
            (bracket.corner - *corner).length() < 0.5,
            "a bracket sits on the carried corner: {:?} vs {corner:?}",
            bracket.corner
        );
    }

    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    let home = box_corners(&harness, frame, geom::DVec3::ZERO);
    let brackets = harness.app.tabs.active().brackets.clone();
    for (bracket, corner) in brackets.iter().zip(&home) {
        assert!(
            (bracket.corner - *corner).length() < 0.5,
            "Escape puts the marks back too: {:?} vs {corner:?}",
            bracket.corner
        );
    }
}

/// The sides of the frame's reserved box, for a test that watches a grip write nothing.
fn frame_sides(harness: &Harness, frame: Id) -> Option<[units::Length; 3]> {
    let project = harness.app.tabs.active().session.project();
    project.container(frame).and_then(|container| container.envelope()).map(|envelope| envelope.components())
}

#[test]
fn a_carried_frames_old_grip_is_no_target() {
    // X76: the frame's fourteen grip rings were read from the document, so a carried frame left them
    // behind and a press that landed in one of them started a grip drag on the piece the furniture
    // move was carrying. The grips ride with the piece now, and a piece in hand is no grip's target:
    // the press belongs to the carry.
    let (mut session, frame) = one_floor_frame("10.01.01");
    assert!(session.open_product(frame), "the frame is the one open product, the level its grips edit");
    let mut harness = Harness::with_session("frame-carry-grip", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();

    let high = harness.app.tabs.active().session.project().world_box(frame).expect("the frame has a box").1;
    let grip = gizmo_math::screen_point(harness.camera(), harness.scene(), high).expect("the top grip is on screen");
    let sides = frame_sides(&harness, frame);
    let body = frame_edge_point(&harness, frame);
    harness.click(body, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().holding_piece(), "the click took the frame");
    harness.hover(body + egui::vec2(70.0, -40.0));

    // The press lands in a ring of the old place and drags: the piece keeps its sides.
    harness.press_at(grip, egui::PointerButton::Primary);
    harness.hover(grip + egui::vec2(45.0, 0.0));
    harness.release_at(grip + egui::vec2(45.0, 0.0), egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(frame_sides(&harness, frame), sides, "a carried piece's stale grip resizes nothing");
    assert!(harness.app.tabs.active().holding_piece(), "and the piece is still in the hand");
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
}

/// A scene holding a slab 100 x 100 x 18 and a cutter 50 x 50 x 200 that passes through it, both
/// constructive, with the cutter's id and the slab's.
fn slab_and_cutter() -> (engine::Session, Id, Id) {
    use model::{Constructive, Container, Geometry, Path, Placement, Project};
    let mm = testkit::millimetres;
    let root = Container::new(Id::new(1).expect("an id"), "Scene", Placement::IDENTITY, Vec::new());
    let mut project = Project::new(root).expect("an empty project");
    let slab = Constructive::extrude(Path::rectangle([mm(0), mm(0)], [mm(100), mm(100)]).expect("a slab"), mm(18))
        .expect("a slab");
    let cutter = Constructive::extrude(Path::rectangle([mm(0), mm(0)], [mm(50), mm(50)]).expect("a cutter"), mm(200))
        .expect("a cutter");
    let cutter_at =
        Placement::new(geom::DVec3::new(25.0, 25.0, -10.0), geom::DQuat::IDENTITY).expect("a cutter placement");
    let slab = project
        .add_object(project.root().id(), "Slab", Placement::IDENTITY, Geometry::Constructive(slab))
        .expect("the slab is added");
    let cutter = project
        .add_object(project.root().id(), "Cutter", cutter_at, Geometry::Constructive(cutter))
        .expect("the cutter is added");
    (engine::Session::with_directory(project, testkit::sample_catalog()), slab, cutter)
}

/// The same scene with the cutter standing clear of the slab, so a difference removes nothing.
fn slab_and_away_cutter() -> (engine::Session, Id, Id) {
    let (session, slab, cutter) = slab_and_cutter();
    let mut project = session.project().clone();
    let away = model::Placement::new(geom::DVec3::new(-800.0, 0.0, 0.0), geom::DQuat::IDENTITY).expect("a placement");
    project.set_node_placement(cutter, away).expect("the cutter stands away");
    (engine::Session::with_directory(project, testkit::sample_catalog()), slab, cutter)
}

/// The ids the frame draws a body for, one per drawable.
fn drawn_bodies(harness: &Harness) -> Vec<Id> {
    harness.app.tabs.active().frame().drawables().iter().map(|drawable| drawable.id).collect()
}

#[test]
fn an_armed_body_boolean_cuts_the_frame_and_the_commit_spends_the_cutter() {
    // W2: the mode appends a step that carries the cutter's shape, and the ✓ spends the cutter — so
    // the scene is one body with a hole instead of a body and the shape that cut it (ADR 0197).
    let (session, slab, cutter) = slab_and_cutter();
    let mut harness = Harness::with_session("frame-body-boolean", session);
    harness.settle();
    let revision = harness.revision();
    assert_eq!(drawn_bodies(&harness), vec![slab, cutter], "both bodies draw before the mode");

    {
        let document = harness.app.tabs.active_mut();
        // The last selected node is the primary, so the target is picked last.
        document.editor.select_nodes(vec![cutter, slab]);
        assert!(
            document.editor.arm_body_boolean(engine::ContourOp::Subtract, document.session.project()),
            "the selected body arms the mode"
        );
    }
    harness.settle();
    {
        let document = harness.app.tabs.active();
        assert!(document.editor.boolean_arm().is_some_and(ui::BooleanArm::is_ready), "the cut is on screen");
        assert_eq!(drawn_bodies(&harness), vec![slab, cutter], "a preview is drawn in place of the target");
        assert_eq!(harness.revision(), revision, "a preview is not an edit");
        assert!(!document.can_undo(), "a preview is not an undo entry");
    }

    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    let document = harness.app.tabs.active();
    assert!(document.editor.boolean_arm().is_none(), "the mode leaves with its command");
    assert_eq!(harness.revision().get(), revision.get() + 1, "one command, one revision");
    let project = document.session.project();
    let body = project.object(slab).expect("the slab").geometry().as_constructive().expect("a body");
    let step = body.booleans().next().expect("one step");
    assert_eq!(step.tool().name(), "Cutter", "the step froze the cutter's shape and its name");
    assert!(project.object(cutter).is_none(), "the cutter is spent, so one body is left");
    assert_eq!(drawn_bodies(&harness), vec![slab], "the frame draws the cut body alone");
}

#[test]
fn a_boolean_that_leaves_no_solid_is_a_diagnostic_and_not_a_frozen_frame() {
    // The owner's report: a cut whose tool missed the body left the whole picture frozen at the
    // last frame that built, so a move showed only its handles. A node the kernel refuses is a
    // diagnostic on that node and the rest of the scene keeps drawing and following the pointer
    // (geometry.md §8). W2: a marked cutter survives the operation, so it is still there to see.
    let (session, slab, cutter) = slab_and_away_cutter();
    let mut harness = Harness::with_session("frame-boolean-empty", session);
    {
        let document = harness.app.tabs.active_mut();
        document
            .session
            .dispatch(engine::OBJECT_TOOL_SET_ID, &serde_json::json!({ "object": cutter.get(), "tool": true }))
            .expect("the cutter is a tool");
        document
            .session
            .dispatch(
                engine::OBJECT_BOOLEAN_SET_ID,
                &serde_json::json!({ "object": slab.get(), "op": "difference", "tool": cutter.get() }),
            )
            .expect("the step is stored");
    }
    harness.settle();

    let document = harness.app.tabs.active();
    assert_eq!(drawn_bodies(&harness), vec![cutter], "the body that cannot be built draws nothing");
    assert_eq!(document.scene_failures.len(), 1, "the node reports its own failure");
    assert_eq!(document.scene_failures.first().expect("one failure").id, slab);
    let reported = document.last_error.clone().unwrap_or_default();
    assert!(reported.starts_with("Slab:"), "the status bar names the body: {reported}");

    // The picture is live: the cutter still follows the pointer, which is what was frozen before.
    {
        let document = harness.app.tabs.active_mut();
        let away =
            model::Placement::new(geom::DVec3::new(-900.0, 0.0, 0.0), geom::DQuat::IDENTITY).expect("a placement");
        document
            .session
            .dispatch(
                engine::node_cmds::NODE_PLACEMENT_SET_ID,
                &serde_json::json!({ "node": cutter.get(), "placement": away }),
            )
            .expect("a tool moves freely");
    }
    harness.settle();
    assert_eq!(drawn_bodies(&harness), vec![cutter], "the rest of the scene still follows an edit");

    // Dropping the step brings the body back and takes the sentence with it.
    {
        let document = harness.app.tabs.active_mut();
        document
            .session
            .dispatch(engine::OBJECT_BOOLEAN_REMOVE_ID, &serde_json::json!({ "object": slab.get(), "index": 1 }))
            .expect("the step goes");
    }
    harness.settle();
    let document = harness.app.tabs.active();
    assert_eq!(drawn_bodies(&harness), vec![slab, cutter], "the body builds again");
    assert!(document.scene_failures.is_empty(), "the scene builds");
    assert!(document.last_error.is_none(), "the sentence goes with the failure: {:?}", document.last_error);
}

#[test]
fn an_armed_boolean_whose_result_is_not_a_solid_refuses_its_enter() {
    // The preview asks the kernel the same question the ✓ will: a cut that leaves nothing has no
    // result to store, so the card drops its check and Enter keeps the mode without writing.
    let (session, slab, cutter) = slab_and_cutter();
    let mut project = session.project().clone();
    project
        .set_node_placement(
            cutter,
            model::Placement::new(geom::DVec3::new(-800.0, 0.0, 0.0), geom::DQuat::IDENTITY).expect("a placement"),
        )
        .expect("the cutter moves away");
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut harness = Harness::with_session("frame-boolean-empty-armed", session);
    harness.settle();
    let revision = harness.revision();
    {
        let document = harness.app.tabs.active_mut();
        document.editor.select_nodes(vec![cutter, slab]);
        assert!(
            document.editor.arm_body_boolean(engine::ContourOp::Subtract, document.session.project()),
            "the mode arms on the body"
        );
    }
    harness.settle();

    {
        let document = harness.app.tabs.active();
        let arm = document.editor.boolean_arm().expect("the mode is armed");
        assert!(!arm.is_ready(), "a cut that leaves no solid is not a result");
        assert!(arm.refusal().is_some(), "the arm says why");
        assert_eq!(harness.revision(), revision, "nothing was written");
    }

    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    let document = harness.app.tabs.active();
    assert!(document.editor.boolean_arm().is_some(), "a refused commit keeps the mode alive");
    assert_eq!(harness.revision(), revision, "a refused commit writes nothing");
    let body = document.session.project().object(slab).expect("the slab").geometry().as_constructive().expect("a body");
    assert_eq!(body.booleans().count(), 0, "the body keeps its history");
}

/// A headless window whose root holds one closed ring object per rectangle, named `Ring 1`, `Ring
/// 2`, …, and their ids in that order.
///
/// A ring object is a drawn path, which is what a contour boolean combines (ADR 0194, revised by
/// W2): the arm's base and its operands are `Geometry::Path` and not a body.
fn rings_session(name: &str, rings: Vec<([i64; 2], [i64; 2])>) -> (Harness, Vec<Id>) {
    let mm = testkit::millimetres;
    let root = model::Container::new(Id::new(1).expect("id"), "Scene", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("a project");
    let root = project.root().id();
    let mut ids = Vec::new();
    for (index, (low, high)) in rings.into_iter().enumerate() {
        let path = model::Path::rectangle([mm(low[0]), mm(low[1])], [mm(high[0]), mm(high[1])]).expect("a ring");
        let id = project
            .add_object(root, format!("Ring {}", index + 1), model::Placement::IDENTITY, model::Geometry::Path(path))
            .expect("a drawn ring");
        ids.push(id);
    }
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    (Harness::with_session(name, session), ids)
}

/// The ink the frame last uploaded gave each ring it draws as a picked line chain.
fn chain_inks(harness: &Harness) -> Vec<(Id, Option<[f32; 4]>)> {
    harness.app.tabs.active().highlighted_chains().iter().map(|chain| (chain.id, chain.color)).collect()
}

#[test]
fn a_picked_panel_carries_the_selection_ink_on_its_silhouette() {
    // X161, X168: selecting a panel marks it for a screen-space outline, and that outline is the
    // silhouette of the shape under the current camera rather than every form edge of it.
    let (session, shelf) = a_shelf_at(1234, 456, 789);
    let mut harness = Harness::with_session("frame-panel-pick", session);
    harness.settle();

    harness.app.tabs.active_mut().editor.select_nodes(vec![shelf]);
    harness.settle();
    let edges = harness.app.tabs.active().highlighted_edges();
    assert_eq!(edges.len(), 1, "the picked panel's silhouette is kept for the outline");
    assert_eq!(edges[0].color, scene::SELECTION_LINE_COLOR, "and takes the selection ink");
    assert!(!edges[0].edges.is_empty(), "the panel has fold and boundary edges to read a silhouette from");
    let placed = edges[0].world_transform.transform_point3(geom::DVec3::ZERO);
    let matrix = harness.app.tabs.active().session.project().world_matrix(shelf).expect("the shelf's transform");
    assert_eq!(
        [placed.x, placed.y, placed.z],
        [matrix[0][3], matrix[1][3], matrix[2][3]],
        "the outline reads the transform the uploaded frame gave the drawable"
    );

    harness.app.tabs.active_mut().editor.select_nodes(Vec::new());
    harness.settle();
    assert!(harness.app.tabs.active().highlighted_edges().is_empty(), "clearing the pick drops the outline");
}

#[test]
fn an_armed_boolean_marks_its_base_ring_and_drops_the_mark_with_the_mode() {
    // X99: the base is the frame the result is born in. A plain click on the tool replaces the
    // selection, so the base used to lose its highlight while it was still an operand, and two
    // rings looked like one selection. The base now takes an ink of its own and the operand keeps
    // the selection ink, in the frame's own shape list.
    let (mut harness, rings) =
        rings_session("frame-ring-boolean-base", vec![([0, 0], [160, 80]), ([80, 0], [240, 80])]);
    let (base, operand) = (rings[0], rings[1]);
    harness.settle();

    // Both picked, no boolean: the two rings are one selection, drawn in one ink.
    harness.app.tabs.active_mut().editor.select_nodes(vec![base, operand]);
    harness.settle();
    for (id, ink) in chain_inks(&harness) {
        assert_eq!(ink, Some(scene::SELECTION_LINE_COLOR), "ring {id:?} is picked and carries the selection ink");
    }

    let base_ink = harness.app.tabs.active().frame().boolean_base;
    assert_ne!(base_ink, scene::SELECTION_LINE_COLOR, "the two roles are two inks");

    // Arming marks the base before anything else is picked: the mode is view state the frame has to
    // follow, so the picture changes with it.
    {
        let document = harness.app.tabs.active_mut();
        document.editor.select_nodes(vec![base]);
        assert!(
            document.editor.arm_boolean(engine::ContourOp::Subtract, document.session.project()),
            "the selected ring arms the mode"
        );
    }
    harness.settle();
    let inks = chain_inks(&harness);
    assert_eq!(
        inks.iter().find(|(id, _)| *id == base).map(|(_, ink)| *ink),
        Some(Some(base_ink)),
        "arming the mode marks the base at once"
    );

    // A plain click picks the tool: the base leaves the selection, stays an operand and keeps its ink.
    harness.app.tabs.active_mut().editor.select_nodes(vec![operand]);
    harness.settle();
    let inks = chain_inks(&harness);
    assert_eq!(
        inks.iter().find(|(id, _)| *id == base).map(|(_, ink)| *ink),
        Some(Some(base_ink)),
        "the base ring takes the base ink"
    );
    assert_eq!(
        inks.iter().find(|(id, _)| *id == operand).map(|(_, ink)| *ink),
        Some(Some(scene::SELECTION_LINE_COLOR)),
        "the operand keeps the selection ink"
    );

    // Dropping the mode returns every ring to the selection ink: the mark belongs to the mode.
    harness.app.tabs.active_mut().cancel_boolean();
    harness.app.tabs.active_mut().editor.select_nodes(vec![base, operand]);
    harness.settle();
    let inks = chain_inks(&harness);
    assert_eq!(inks.len(), 2, "both rings are picked again: {inks:?}");
    for (id, ink) in inks {
        assert_eq!(ink, Some(scene::SELECTION_LINE_COLOR), "ring {id:?} keeps no base ink once the mode is gone");
    }
}

#[test]
fn an_armed_boolean_names_its_base_on_the_card() {
    // The picture marks the base and the card names it, so the words and the rings agree (X99).
    let (mut harness, rings) =
        rings_session("frame-ring-boolean-note", vec![([0, 0], [160, 80]), ([80, 0], [240, 80])]);
    let (base, operand) = (rings[0], rings[1]);
    harness.settle();
    {
        let document = harness.app.tabs.active_mut();
        document.editor.select_nodes(vec![base]);
        assert!(document.editor.arm_boolean(engine::ContourOp::Subtract, document.session.project()));
        document.editor.select_nodes(vec![operand]);
    }
    harness.settle();

    let lang = ui::language(&harness.ctx);
    let view = harness.app.tabs.active().card_view(lang).expect("a result on screen draws the card");
    let expected = Message::BooleanBase.with(lang, ["Ring 1"]);
    assert_eq!(view.note.as_deref(), Some(expected.as_str()), "the card names the base the rings mark");
}

/// A headless window whose scene root holds one drawing of the given rings, and the drawing's id.
fn drawing_session(name: &str, rings: Vec<model::Path>) -> (Harness, model::Id) {
    let root = model::Container::new(model::Id::new(1).expect("id"), "Scene", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("a project");
    let root = project.root().id();
    let set = model::Contours::new(rings).expect("a contour set");
    let drawing = project
        .add_object(root, "Union", model::Placement::IDENTITY, model::Geometry::Contours(set))
        .expect("a drawing");
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    (Harness::with_session(name, session), drawing)
}

/// The rectangle ring a drawing fixture is built from, in millimetres.
fn frame_ring(x0: i64, y0: i64, x1: i64, y1: i64) -> model::Path {
    model::Path::rectangle(
        [testkit::millimetres(x0), testkit::millimetres(y0)],
        [testkit::millimetres(x1), testkit::millimetres(y1)],
    )
    .expect("a rectangle ring")
}

#[test]
fn the_area_pull_creates_the_face_under_the_pointer_in_one_undo_step() {
    // A drawing of two nested rings: the opening inside the frame is its own area (G4).
    let (mut harness, drawing) =
        drawing_session("frame-area", vec![frame_ring(0, 0, 100, 50), frame_ring(20, 10, 60, 30)]);
    harness.settle();
    let (pointer, rect, before) = {
        let document = harness.app.tabs.active_mut();
        document.editor.select_node(Some(drawing));
        document.editor.arm_area_pull(drawing);
        let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
        let camera = document.camera();
        let pointer = gizmo_math::screen_point(camera, rect, geom::DVec3::new(40.0, 20.0, 0.0))
            .expect("the opening is on screen");
        assert!(rect.contains(pointer), "the press lands on the scene: {pointer:?} in {rect:?}");
        (pointer, rect, harness.revision())
    };

    harness.hover(pointer);
    let measured = harness
        .app
        .tabs
        .active()
        .editor
        .area()
        .region()
        .map(|area| area.area())
        .expect("the pointer names the opening");
    assert!((measured - 800.0).abs() < 1e-3, "the opening is 40 x 20 mm, got {measured}");
    assert!(
        harness.drawn.iter().any(|text| text.contains("Pull an area")),
        "the status bar says what the next click does"
    );

    harness.press_at(pointer, egui::PointerButton::Primary);
    harness.release_at(pointer, egui::PointerButton::Primary);
    harness.settle();

    let created = {
        let document = harness.app.tabs.active();
        let created = document.editor.selected_node().expect("the new body is selected");
        let body = document
            .session
            .project()
            .object(created)
            .and_then(|object| object.geometry().as_constructive())
            .expect("the click created a body");
        assert_eq!(
            body.contour().expect("a ring").bounds_micrometres(),
            ([20_000, 10_000], [60_000, 30_000]),
            "the body stands where the opening stood"
        );
        assert!(document.extrude_gizmo.is_active(), "the pull arrow took the body");
        assert!(document.session.project().object(drawing).is_some(), "the drawing keeps its rings");
        created
    };
    assert!(harness.revision() > before, "the click writes the body once");

    // The ✓ closes the gesture: one entry for the body and its height, and the drawing stays.
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(!harness.app.tabs.active().extrude_gizmo.is_active(), "the ✓ ends the pull");
    let document = harness.app.tabs.active_mut();
    document.session.undo().expect("one undo step");
    assert!(document.session.project().object(created).is_none(), "one undo removes the body");
    assert!(document.session.project().object(drawing).is_some(), "and leaves the drawing");
    assert!(!document.session.can_undo(), "the pull was one entry, not two");
    let _ = rect;
}

#[test]
fn the_frame_between_two_nested_rings_pulls_into_one_body_carrying_the_hole() {
    // The frame is material, not the outline of an opening: pointing at it pulls the frame, and the
    // opening is the body's hole, so dragging the body taller keeps the opening open (G5, ADR 0206).
    let (mut harness, drawing) =
        drawing_session("frame-area-hole", vec![frame_ring(0, 0, 100, 50), frame_ring(20, 10, 60, 30)]);
    harness.settle();
    let pointer = {
        let document = harness.app.tabs.active_mut();
        document.editor.select_node(Some(drawing));
        document.editor.arm_area_pull(drawing);
        let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
        gizmo_math::screen_point(document.camera(), rect, geom::DVec3::new(5.0, 5.0, 0.0))
            .expect("the frame is on screen")
    };

    harness.hover(pointer);
    let frame = harness.app.tabs.active().editor.area().region().cloned().expect("the pointer rests on the frame");
    assert_eq!(frame.holes().len(), 1, "the opening is the face's hole");
    assert!((frame.area() - 4_200.0).abs() < 1e-3, "the frame's material, got {}", frame.area());
    assert!(
        harness.drawn.iter().any(|text| text.contains("Pull an area")),
        "the status bar offers the pull instead of a refusal"
    );

    harness.press_at(pointer, egui::PointerButton::Primary);
    harness.release_at(pointer, egui::PointerButton::Primary);
    harness.settle();

    let document = harness.app.tabs.active();
    let created = document.editor.selected_node().expect("the new body is selected");
    let body = document
        .session
        .project()
        .object(created)
        .and_then(|object| object.geometry().as_constructive())
        .expect("the click created a body");
    assert_eq!(
        body.contour().expect("a ring").bounds_micrometres(),
        ([0, 0], [100_000, 50_000]),
        "the body's outline is the outer ring of the frame"
    );
    assert_eq!(body.holes().len(), 1, "the opening travels with the body as its hole");
    assert!(document.extrude_gizmo.is_active(), "the pull arrow took the body");
    assert!(document.last_error.is_none(), "the preview drew the frame: {:?}", document.last_error);
}

#[test]
fn escaping_the_area_pull_takes_the_body_back_and_leaves_no_entry() {
    let (mut harness, drawing) = drawing_session("frame-area-cancel", vec![frame_ring(0, 0, 100, 50)]);
    harness.settle();
    let pointer = {
        let document = harness.app.tabs.active_mut();
        document.editor.select_node(Some(drawing));
        document.editor.arm_area_pull(drawing);
        let rect = document.scene_rect().expect("a scene rectangle");
        let camera = document.camera();
        let pointer = gizmo_math::screen_point(camera, rect, geom::DVec3::new(50.0, 25.0, 0.0)).expect("on screen");
        assert!(rect.contains(pointer));
        pointer
    };
    let before = harness.revision();
    harness.hover(pointer);
    harness.click(pointer, egui::PointerButton::Primary);
    assert!(harness.revision() > before, "the click wrote the body");
    assert!(harness.app.tabs.active().extrude_gizmo.is_active());

    harness.press(egui::Key::Escape, egui::Modifiers::NONE);

    let document = harness.app.tabs.active();
    assert!(!document.extrude_gizmo.is_active(), "Escape drops the pull");
    assert_eq!(
        document.session.project().geometry_ids_under(document.session.project().root().id()).map(|ids| ids.len()),
        Some(1),
        "the body went with the scope: the drawing is the only geometry left"
    );
    assert!(document.session.project().object(drawing).is_some(), "the drawing is untouched");
    assert!(!document.session.can_undo(), "a cancelled pull leaves no entry");
    assert_eq!(document.editor.area_pull(), Some(drawing), "the tool stays armed for the next click");
}

#[test]
fn a_channel_call_is_answered_at_the_frame_boundary() {
    // An agent's call is taken at the top of the frame, before anything the frame derives: the
    // answer is the registry's own listing and the window's own report, and the window is exactly
    // the one the test is looking at (ADR 0187, ADR 0188).
    let mut harness = Harness::new("frame-channel");
    let (listed, listed_answer) = mcp::queued(mcp::Call::List(mcp::CommandListRequest::default()));
    let (inspected, inspected_answer) = mcp::queued(mcp::Call::Inspect);
    harness.app.queued.push(listed);
    harness.app.queued.push(inspected);
    harness.frame();

    let listed = listed_answer.take().expect("the frame answered the list");
    assert!(!listed.failed(), "the listing is not a refusal: {:?}", listed.body());
    assert!(
        listed.body()["commands"].as_array().is_some_and(|rows| rows.len() > 50),
        "the whole registry reaches a caller: {:?}",
        listed.body()
    );
    let reported = inspected_answer.take().expect("the frame answered the report");
    let window: mcp::Window = serde_json::from_value(reported.body().clone()).expect("the report is a window");
    assert_eq!(window.tabs.len(), 1, "one scene is open in the window");
    assert_eq!(window.active, 0, "and it is the one in front");
    assert!(!window.mode.is_empty(), "the armed gesture is named: {window:?}");
    assert!(!window.busy, "an idle frame is not a gesture");
}

#[test]
fn a_channel_ui_open_opens_the_window_surfaces_as_view_state() {
    // J36: an attached agent asks the window to open the Materials window, the Render place or
    // Settings, and the window answers with view state only: no revision, no undo entry.
    let mut harness =
        Harness::with_session("frame-channel-open", crate::scene_build::empty_session().expect("an empty scene"));
    assert!(!harness.app.material_window.is_open());
    assert!(!harness.app.settings_open);
    assert!(!harness.app.tabs.active().render_open);
    let before = harness.revision();
    let (materials, materials_answer) =
        mcp::queued(mcp::Call::Open(mcp::OpenRequest { surface: mcp::Surface::Materials }));
    let (render, render_answer) = mcp::queued(mcp::Call::Open(mcp::OpenRequest { surface: mcp::Surface::Render }));
    let (settings, settings_answer) =
        mcp::queued(mcp::Call::Open(mcp::OpenRequest { surface: mcp::Surface::Settings }));
    harness.app.queued.extend([materials, render, settings]);
    harness.frame();
    for (answer, surface) in
        [(materials_answer.take(), "materials"), (render_answer.take(), "render"), (settings_answer.take(), "settings")]
    {
        let answer = answer.expect("the frame answered the open");
        assert!(!answer.failed(), "the surface opens: {:?}", answer.body());
        assert_eq!(answer.body()["surface"], surface);
        assert_eq!(answer.body()["view_state"], true);
    }
    assert!(harness.app.material_window.is_open(), "the Materials window is up");
    assert!(harness.app.tabs.active().render_open, "the active tab shows its Render place");
    assert!(harness.app.settings_open, "the Settings window is up");
    assert_eq!(harness.revision(), before, "opening a surface moves no revision");
    assert!(!harness.app.tabs.active().session.can_undo(), "and leaves no undo entry");
}

#[test]
fn saving_the_viewport_picture_without_a_device_is_a_readable_refusal() {
    // U180: the shell's save row draws the viewport picture through the preview port, so a window
    // built with no device (App::headless) answers the refusal in a sentence and writes no file.
    let mut harness = Harness::new("frame-viewport-picture-no-device");
    let out = testkit::scratch_dir("frame-viewport-picture-no-device-out").join("view.png");
    harness.app.save_viewport_picture(&out);
    let sentence = harness.app.tabs.active().last_error.clone().expect("the refusal reaches the status bar");
    assert!(sentence.contains("device"), "the sentence names the missing device: {sentence}");
    assert!(!out.exists(), "a refusal writes no picture");
}

#[test]
fn a_picture_asked_of_a_window_with_no_device_is_a_refusal_and_the_other_calls_answer() {
    // A window built with no device (`App::headless`) still routes the call: the picture is the one
    // thing that needs a GPU, and it says so instead of failing the protocol or drawing nothing
    // (ADR 0228). The rest of the surface is untouched, which is what a caller that only reads the
    // scene depends on.
    let mut harness = Harness::new("frame-channel-preview");
    let (previewed, preview_answer) = mcp::queued(mcp::Call::Preview(mcp::PreviewRequest::default()));
    let (listed, listed_answer) = mcp::queued(mcp::Call::List(mcp::CommandListRequest::default()));
    harness.app.queued.push(previewed);
    harness.app.queued.push(listed);
    harness.frame();

    let refused = preview_answer.take().expect("the frame answered the preview");
    assert!(refused.failed(), "a window with no device cannot draw: {:?}", refused.body());
    assert!(refused.image().is_none(), "and it sends no picture");
    let sentence = refused.body()["error"].as_str().unwrap_or_default().to_owned();
    assert!(sentence.contains("device"), "{sentence}");
    let listed = listed_answer.take().expect("the frame answered the listing");
    assert!(!listed.failed(), "the commands still list: {:?}", listed.body());
}

#[test]
fn a_call_that_lands_answers_in_the_frame_it_asks_for_with_no_input_at_all() {
    // The window paints on input, so a call from the channel used to wait for a pointer only a
    // person brings: the document moved, the tab was dirty, and the frame the person saw was the old
    // one (X111, ADR 0225). A call now rings the window the moment it is queued — the mailbox the
    // window watches is told what to do — and the frame that lands it asks for the frame that shows
    // it. Nothing in this test touches the pointer or a key.
    let folder = testkit::scratch_dir("frame-channel-landed");
    let (mut harness, _panel) = chat_fixture("frame-channel-landed-doc");
    let product = harness.app.tabs.active().session.active_product().expect("the fixture product is open");
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.settle();
    assert!(harness.app.attach_channel(&folder, &harness.ctx), "the channel opens in a folder of its own");
    assert_eq!(harness.shell_requests(), 0, "an idle window asks for no frame of its own");

    let before = harness.revision();
    let mailbox = harness.app.mailbox.as_ref().expect("the mailbox comes with the channel");
    let answering = mailbox.post(mcp::Call::Dispatch(shelf_request(product))).expect("the call queues");
    assert_eq!(harness.revision(), before, "a queued call has not been answered yet: it waits for a frame");

    harness.frame();
    let answer = answering.take().expect("the frame answered the call");
    assert!(!answer.failed(), "the batch landed: {:?}", answer.body());
    assert_ne!(harness.revision(), before, "the frame that answered the call landed it, and the window is awake");
    let created = answer.body()["created"][0].as_u64().expect("the answer names the part it created");
    let shelf = Id::new(created).expect("an id is never zero");
    assert!(
        harness.app.tabs.active().frame().drawables().iter().any(|drawable| drawable.id == shelf),
        "the scene was rebuilt in the frame the call returned, so the part is in it"
    );

    // `egui` names a frame's causes one pass later, so the request the call's own frame made is read
    // here: one ask, from the shell, with no pointer behind it.
    harness.frame();
    assert_eq!(harness.shell_requests(), 1, "the frame that landed the call asked for the frame that shows it");
}

#[test]
fn a_call_waits_for_the_gesture_and_then_lands_with_the_ids_it_created() {
    // A call that moves the document is not refused because a gesture holds the window: it waits for
    // the first frame that has the window to itself and answers with the report of what landed. A
    // refusal here would say nothing about the edit a late frame performs — the answer a caller read
    // as "nothing landed" while the document held the node (X107, ADR 0223). Reads are answered in
    // the busy frame, because a question about the document moves nothing.
    let (mut harness, _panel) = chat_fixture("frame-channel-holds");
    let product = harness.app.tabs.active().session.active_product().expect("the fixture product is open");
    // Plan mode is the state a window's document is born in, and this test is about what a call that
    // is allowed to write answers, so the person has turned the switch to build (ADR 0190).
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.settle();
    let before = harness.revision();

    harness.app.pending_question =
        Some(PendingQuestion { gesture: Gesture::Quit, question: Confirm::quit(1, Lang::En) });
    let (dispatched, answered) = mcp::queued(mcp::Call::Dispatch(shelf_request(product)));
    let (listed, listing_answer) = mcp::queued(mcp::Call::List(mcp::CommandListRequest::default()));
    harness.app.queued.push(dispatched);
    harness.app.queued.push(listed);
    harness.frame();

    assert!(
        !listing_answer.take().expect("a read is answered in the busy frame").failed(),
        "a question about the document is not held back by a gesture in hand"
    );
    assert_eq!(harness.app.queued.len(), 1, "the dispatch waits for a frame that has the window");
    assert_eq!(harness.revision(), before, "and nothing moves under the hand that holds the window");
    assert_eq!(harness.app.tabs.active().session.active_product(), Some(product));

    // The person answers the question: the next frame has the window to itself.
    harness.app.pending_question = None;
    harness.frame();

    let answer = answered.take().expect("the frame that had the window answered the call");
    assert!(harness.app.queued.is_empty(), "nothing is left waiting");
    assert!(!answer.failed(), "the batch landed: {:?}", answer.body());
    assert_eq!(answer.body()["effect"], serde_json::json!("landed"), "{:?}", answer.body());
    let created: Vec<u64> = answer.body()["created"]
        .as_array()
        .expect("the answer lists what it created")
        .iter()
        .filter_map(serde_json::Value::as_u64)
        .collect();
    assert_eq!(created.len(), 1, "the answer names the shelf it created: {:?}", answer.body());
    let shelf = Id::new(created.first().copied().expect("one created id")).expect("an id is never zero");
    let project = harness.app.tabs.active().session.project();
    assert!(project.panel(shelf).is_some(), "the panel the answer named is in the document");
    assert_ne!(harness.revision(), before, "the frame that landed it moved the revision");
}

#[test]
fn a_call_whose_caller_gave_up_is_never_performed() {
    // A caller stops waiting at the channel's deadline. Performing the call then would change the
    // person's document for a caller that will never hear of it, and the retry that follows builds
    // the part twice (X107).
    let (mut harness, _panel) = chat_fixture("frame-channel-abandoned");
    let product = harness.app.tabs.active().session.active_product().expect("the fixture product is open");
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.settle();
    let before = harness.revision();
    let nodes = geometry_count(&harness);

    let (pending, answering) = mcp::queued(mcp::Call::Dispatch(shelf_request(product)));
    drop(answering);
    harness.app.queued.push(pending);
    harness.frame();

    assert!(harness.app.queued.is_empty(), "the dropped call leaves nothing waiting");
    assert_eq!(harness.revision(), before, "a caller that is gone moves nothing");
    assert_eq!(geometry_count(&harness), nodes, "and adds no node to the document");
}

/// How many geometry nodes the active document holds, so a test can tell a part was added.
fn geometry_count(harness: &Harness) -> usize {
    let project = harness.app.tabs.active().session.project();
    project.geometry_ids_under(project.root().id()).map(|ids| ids.len()).unwrap_or_default()
}

#[test]
fn a_refused_batch_answers_the_command_sentence_and_no_created_ids() {
    // The other half of the same promise: a call that moved nothing says so with the command's own
    // sentence and names no node, so an empty answer is never read as a landed batch (X107).
    let mut harness = Harness::new("frame-channel-refused");
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.settle();
    let before = harness.revision();
    // A parent the document does not hold is the command's own refusal: no copy of the document is
    // installed, so neither the revision nor the history moves.
    let request = mcp::BatchRequest {
        steps: vec![mcp::StepRequest::new(
            "panel.create",
            serde_json::json!({
                "parent": 9_999,
                "name": "Shelf",
                "nominal_size": {"length": 700_000, "width": 500_000},
                "material": "1-1",
                "placement": {"translation": [0, 0, 0], "rotation": [0, 0, 0, 1]},
            }),
        )],
        product: None,
        atomic: true,
        dry_run: false,
        save: false,
    };
    let (pending, answering) = mcp::queued(mcp::Call::Dispatch(request));
    harness.app.queued.push(pending);
    harness.frame();

    let answer = answering.take().expect("the frame answered the call");
    assert!(answer.failed(), "the command refused: {:?}", answer.body());
    assert_eq!(answer.body()["created"], serde_json::json!([]), "{:?}", answer.body());
    assert_eq!(answer.body()["effect"], serde_json::json!("rolled_back"), "{:?}", answer.body());
    let refusal = answer.body()["refusal"]["error"].as_str().expect("the command's own sentence");
    assert!(!refusal.trim().is_empty(), "a refusal says why");
    assert_eq!(harness.revision(), before, "and the document did not move");
}

/// One batch that creates a shelf inside `product`, as an agent would send it.
fn shelf_request(product: Id) -> mcp::BatchRequest {
    mcp::BatchRequest {
        steps: vec![mcp::StepRequest::new(
            "panel.create",
            serde_json::json!({
                "parent": product.get(),
                "name": "Shelf",
                "nominal_size": {"length": 700_000, "width": 500_000},
                "material": "1-1",
                "placement": {"translation": [0, 0, 0], "rotation": [0, 0, 0, 1]},
            }),
        )],
        product: None,
        atomic: true,
        dry_run: false,
        save: false,
    }
}

/// The scene file a harness's active tab was saved to, written once, as a person's *Save* would.
fn saved_tab(harness: &mut Harness, folder: &std::path::Path) -> std::path::PathBuf {
    let path = folder.join("cabinet.z3l");
    harness.app.tabs.active_mut().save(&path).expect("the fixture scene is written once");
    assert!(!harness.app.tabs.active().is_dirty(), "the save leaves the scene clean");
    path
}

/// Answers one dispatched batch in the frame after it was queued, as the window's frame does.
fn answered(harness: &mut Harness, request: mcp::BatchRequest) -> mcp::Answer {
    let (pending, answering) = mcp::queued(mcp::Call::Dispatch(request));
    harness.app.queued.push(pending);
    harness.frame();
    answering.take().expect("the frame answered the call")
}

#[test]
fn a_save_a_caller_asks_for_writes_the_scene_and_marks_the_tab_saved() {
    // X114: an agent that built a wardrobe owned nothing it made, because the document lived in one
    // dirty tab and the person's own *Save* was the only write. A caller may now ask for the save,
    // which goes to the file the scene came from and is the person's *Save* performed for them.
    let folder = testkit::scratch_dir("frame-channel-save");
    let (mut harness, _panel) = chat_fixture("frame-channel-save-doc");
    let product = harness.app.tabs.active().session.active_product().expect("the fixture product is open");
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.settle();
    let path = saved_tab(&mut harness, &folder);
    let saved = project::SceneFile::read(&path).expect("the fixture scene reads back");
    let saved_revision = saved.document().revision().get();
    assert!(harness.app.attach_channel(&folder, &harness.ctx), "the channel opens in a folder of its own");

    let mut request = shelf_request(product);
    request.save = true;
    let answer = answered(&mut harness, request);
    assert!(!answer.failed(), "the batch landed and the save reached the file: {:?}", answer.body());
    assert_eq!(answer.body()["write"], serde_json::json!("written"), "{:?}", answer.body());
    assert_eq!(answer.body()["written"], serde_json::json!(true), "{:?}", answer.body());
    let reported = answer.body()["revision"].as_u64().expect("the answer names the revision it left");
    assert_ne!(reported, saved_revision, "the batch moved the document the file now holds");
    assert!(!harness.app.tabs.active().is_dirty(), "the file holds the document, so the tab is no longer dirty");

    let written = project::SceneFile::read(&path).expect("the file is a scene");
    assert_eq!(written.document().revision().get(), reported, "the file reads back with the revision the answer named");
}

#[test]
fn a_save_a_scene_with_no_path_cannot_take_is_refused_and_writes_no_file() {
    // The other half: a caller never chooses a path (ADR 0188), so a scene that was never saved
    // answers with the sentence that names the person's act — and nothing is written into a file
    // nobody asked for.
    let folder = testkit::scratch_dir("frame-channel-save-nopath");
    let (mut harness, _panel) = chat_fixture("frame-channel-save-nopath-doc");
    let product = harness.app.tabs.active().session.active_product().expect("the fixture product is open");
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.settle();
    assert_eq!(harness.app.tabs.active().path(), None, "the fixture scene was never saved");
    let before = harness.revision();
    assert!(harness.app.attach_channel(&folder, &harness.ctx), "the channel opens in a folder of its own");

    let mut request = shelf_request(product);
    request.save = true;
    let answer = answered(&mut harness, request);
    assert!(answer.failed(), "the ask was not honoured: {:?}", answer.body());
    assert_eq!(answer.body()["effect"], serde_json::json!("landed"), "{:?}", answer.body());
    assert_eq!(answer.body()["write"], serde_json::json!("no_path"), "{:?}", answer.body());
    let sentence = answer.body()["write_error"].as_str().expect("the answer says what a person can do");
    assert!(sentence.contains("Save as"), "it names the person's own act: {sentence}");
    assert_ne!(harness.revision(), before, "the document moved and no file holds it");
    assert!(harness.app.tabs.active().is_dirty(), "which is exactly what a dirty tab means");

    let scenes: Vec<std::path::PathBuf> = std::fs::read_dir(&folder)
        .expect("the folder the channel published into")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == project::EXTENSION))
        .collect();
    assert!(scenes.is_empty(), "no scene was written into a path nobody chose: {scenes:?}");
}

#[test]
fn a_batch_that_did_not_ask_for_the_save_leaves_the_file_alone() {
    // The window's rule survives the new one: the tab is a person's, and a landed batch that nobody
    // asked to keep is in the document and not on disk.
    let folder = testkit::scratch_dir("frame-channel-unsaved");
    let (mut harness, _panel) = chat_fixture("frame-channel-unsaved-doc");
    let product = harness.app.tabs.active().session.active_product().expect("the fixture product is open");
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.settle();
    let path = saved_tab(&mut harness, &folder);
    let saved = project::SceneFile::read(&path).expect("the fixture scene reads back");
    let saved_revision = saved.document().revision().get();
    assert!(harness.app.attach_channel(&folder, &harness.ctx), "the channel opens in a folder of its own");

    let answer = answered(&mut harness, shelf_request(product));
    assert!(!answer.failed(), "the batch landed: {:?}", answer.body());
    assert_eq!(answer.body()["write"], serde_json::json!("window"), "{:?}", answer.body());
    assert_eq!(answer.body()["written"], serde_json::json!(false), "{:?}", answer.body());
    assert!(harness.app.tabs.active().is_dirty(), "the change is in the document and not on disk");

    let written = project::SceneFile::read(&path).expect("the file is a scene");
    assert_eq!(written.document().revision().get(), saved_revision, "the file still holds what was saved");
    assert_ne!(harness.revision().get(), saved_revision, "and the document moved past it");
}

#[test]
fn a_closed_window_removes_the_token_it_published() {
    // A clean exit leaves nothing behind: a reader that cannot connect reads "no window is open
    // here", never a token nobody answers (ADR 0188).
    let folder = testkit::scratch_dir("frame-channel-token");
    let file = mcp::Channel::file(&folder);
    {
        let mut harness = Harness::new("frame-channel-window");
        assert!(harness.app.attach_channel(&folder, &harness.ctx), "the channel opens in a folder of its own");
        assert!(file.exists(), "the port and the token are published");
        harness.frame();
    }
    assert!(!file.exists(), "a window that closes removes its own token file");
}

#[test]
fn the_assistant_switch_closes_and_reopens_the_channel() {
    // The settings page is the door: the switch pressed on one frame closes or opens the channel,
    // so the token file always describes the window that is there (ADR 0188, ADR 0207).
    let mut harness = Harness::new("frame-channel-switch");
    let file = mcp::Channel::file(&testkit::scratch_dir("frame-channel-switch"));
    assert!(harness.app.settings.assistant.attach, "a fresh workspace offers the channel");

    harness.app.apply_channel(&harness.ctx);
    assert!(file.exists(), "the channel publishes its token while the switch is on");

    harness.app.settings.assistant.attach = false;
    harness.app.apply_channel(&harness.ctx);
    assert!(harness.app.channel.is_none(), "the switch closes the door");
    assert!(!file.exists(), "and the token goes with it");

    harness.app.settings.assistant.attach = true;
    harness.app.apply_channel(&harness.ctx);
    assert!(file.exists(), "turning it back on publishes a new token");
}

#[test]
fn the_settings_window_offers_the_assistant_switch() {
    // The switch is drawn where a person looks for it: its own page, named, with the sentence that
    // says what it closes (ADR 0188, ADR 0207).
    let mut harness = Harness::new("frame-channel-page");
    harness.app.settings_open = true;
    harness.app.settings_section = SettingsSection::Assistant;
    harness.settle();
    assert!(harness.drew(Message::SectionAssistant.text(Lang::En)), "the page is named: {:?}", harness.drawn);
    assert!(harness.drew(Message::AttachChannel.text(Lang::En)), "and the switch is on it: {:?}", harness.drawn);
    assert!(harness.drew(Message::AttachChannelHint.text(Lang::En)), "with the sentence that says what it is");
    assert!(harness.app.settings.assistant.attach, "a fresh workspace leaves the door open");
}

#[test]
fn the_assistant_settings_page_edits_optional_limits_that_default_off() {
    // J46: Limits and control lives in Settings › Assistant, is off by default, and the reply
    // checkbox enables the default 12-reply allowance; the idle timeout row is bound here too.
    let mut harness = Harness::new("frame-assistant-limits-page");
    harness.app.settings_open = true;
    harness.app.settings_section = SettingsSection::Assistant;
    harness.settle();
    let address_header = harness.text_rect(Message::AssistantByAddress.text(Lang::En)).center();
    harness.click(address_header, egui::PointerButton::Primary);
    harness.settle();
    let process_header = harness.text_rect(Message::AssistantByProcess.text(Lang::En)).center();
    harness.click(process_header, egui::PointerButton::Primary);
    harness.settle();

    assert_eq!(harness.app.settings.assistant.turn_reply_limit, None, "reply limit is off by default");
    assert_eq!(harness.app.settings.assistant.soft_token_limit, None, "token warning is off by default");
    assert_eq!(harness.app.settings.assistant.soft_cost_limit, None, "cost warning is off by default");
    for label in [
        Message::AssistantLimitsHeading.text(Lang::En),
        Message::AssistantLimitReplies.text(Lang::En),
        Message::AssistantLimitTokens.text(Lang::En),
        Message::AssistantLimitCost.text(Lang::En),
        Message::AssistantIdleTimeout.text(Lang::En),
    ] {
        assert!(harness.drew(label), "the limits section draws `{label}`: {:?}", harness.drawn);
    }
    let reply_toggle = harness.text_rect(Message::AssistantLimitReplies.text(Lang::En)).center();
    harness.click(reply_toggle, egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(
        harness.app.settings.assistant.turn_reply_limit,
        Some(ui::settings::DEFAULT_TURN_REPLY_LIMIT),
        "enabling the checkbox writes the default 12-reply limit"
    );
    let reply_toggle = harness.text_rect(Message::AssistantLimitReplies.text(Lang::En)).center();
    harness.click(reply_toggle, egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(harness.app.settings.assistant.turn_reply_limit, None, "unchecking returns to unlimited");
}

#[test]
fn the_settings_scene_page_edits_the_active_scenes_factory_material_defaults() {
    // U225, ADR 0391: the scene page edits the active scene's board, edge and finish defaults. They
    // are saved with the scene (marking it dirty), never in the workspace settings, and Reset clears
    // all three in one click.
    let mut harness = Harness::new("frame-settings-scene-page");
    harness.settle();
    let catalogue = harness.app.tabs.active().session.catalogue_shared();
    let board = catalogue.boards().next().expect("a board for the fixture");
    let edge = catalogue.bandings().next().expect("an edge band for the fixture");
    let finish = harness
        .app
        .tabs
        .active()
        .session
        .materials()
        .records()
        .next()
        .and_then(|record| model::MaterialRef::new(record.id().get()))
        .expect("a render finish for the fixture");
    let defaults = model::PanelMaterialDefaults { board: Some(board.id), edge: Some(edge.id), finish: Some(finish) };
    let mut scene = harness.app.tabs.active().scene_settings();
    scene.panel = defaults;
    harness.app.tabs.active_mut().set_scene_settings(scene);
    assert!(harness.app.tabs.active().is_dirty(), "a scene default edit marks the scene dirty");

    harness.app.settings_open = true;
    harness.app.settings_section = ui::settings::SettingsSection::Scene;
    harness.settle();
    for text in ["Scene", "New panel materials", "Board", "Edge band", "Finish"] {
        assert!(harness.drew(text), "the Scene page draws `{text}`: {:?}", harness.drawn);
    }
    assert!(harness.drew(board.name.as_str()), "the configured board is named");
    assert!(harness.drew(edge.name.as_str()), "the configured edge band is named");
    let reset = harness
        .control(egui::accesskit::Role::Button, Message::ResetSceneDefaults.text(Lang::En))
        .expect("the Scene page offers the reset action as an icon button");
    harness.click(reset, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.tabs.active().scene_settings().panel.is_empty(), "Reset clears all three defaults");
    assert!(!harness.drew(edge.name.as_str()), "the cleared edge name is no longer selected");

    // The board row is a real picker: open it on the first *No default* and choose the fixture board.
    let combo = harness
        .drawn_rects
        .iter()
        .filter(|(_, text)| text == "No default")
        .map(|(rect, _)| rect.center())
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .expect("the cleared board row shows No default");
    harness.click(combo, egui::PointerButton::Primary);
    harness.frame();
    let choice = harness.drawn_rects.iter().find(|(_, text)| text == &board.name).map(|(rect, _)| rect.center());
    let choice = choice.expect("the board combo lists the catalogue board");
    harness.click(choice, egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(
        harness.app.tabs.active().scene_settings().panel.board,
        Some(board.id),
        "picking the board row writes the active scene's factory board"
    );
    let path = harness.path.with_extension("z3l");
    harness.app.tabs.active_mut().save(&path).expect("the scene saves");
    assert!(!harness.app.tabs.active().is_dirty(), "saving clears the dirty marker a scene default set");
    let saved = project::SceneFile::read(&path).expect("the scene reads back");
    assert_eq!(saved.settings().panel.board, Some(board.id), "the factory board persists with the scene");

    // A stale id is shown with a readable sentence instead of silently becoming another record.
    let mut stale = harness.app.tabs.active().scene_settings();
    stale.panel.board = Some(model::ItemId::new(1, 999_999).expect("a missing board id"));
    harness.app.tabs.active_mut().set_scene_settings(stale);
    harness.settle();
    assert!(
        harness.drawn.iter().any(|line| line.contains("999") && line.contains("catalogue")),
        "a stale board id is named with its fallback: {:?}",
        harness.drawn
    );
}

/// A headless window around one session with a product open and one panel it can rename.
///
/// The assistant's turn needs something to change, and a part is born only inside an open product
/// (ADR 0098), so the fixture builds the product and the panel the way the tool server's own test
/// does and hands back the panel's id.
fn chat_fixture(name: &str) -> (Harness, Id) {
    let (project, product) = testkit::sample_product_project();
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let panel = session
        .dispatch(
            "panel.create",
            &serde_json::json!({
                "parent": product.get(),
                "name": "Side",
                "nominal_size": {"length": 700_000, "width": 500_000},
                "material": "1-1",
                "placement": {"translation": [0, 0, 0], "rotation": [0, 0, 0, 1]},
            }),
        )
        .expect("the fixture panel is created")
        .created_id()
        .expect("a panel id");
    (Harness::with_session(name, session), panel)
}

/// The name the document gives `panel`, or `None` when it is gone.
fn panel_name(harness: &Harness, panel: Id) -> Option<String> {
    harness.app.tabs.active().session.project().node(panel).map(|node| node.name().to_owned())
}

/// One batch step that renames `panel`.
fn rename_step(panel: Id, name: &str) -> engine::BatchStep {
    engine::BatchStep::new("node.rename", serde_json::json!({"node": panel.get(), "name": name}))
}

/// Drives the frame until the panel's turn is over, or `frames` frames have run.
fn drive_turn(harness: &mut Harness, frames: usize) {
    for _ in 0..frames {
        harness.frame();
        if !harness.app.chat_mut().is_busy() {
            return;
        }
    }
}

#[test]
fn each_tab_holds_its_own_conversation_and_its_own_backend() {
    // J24: the conversation and the backend belonged to the window, so a second scene inherited the
    // first one's transcript and could take its turn. Both are the tab's now: what one tab said is
    // not in the other, and coming back finds both where they were left.
    let (mut harness, panel) = chat_fixture("frame-chat-tabs");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![
        mcp::Reply::calling(vec![rename_step(panel, "Left")]),
        mcp::Reply::saying("the first scene's answer"),
    ])));
    harness.app.send_chat("rename the side".to_owned(), Lang::En);
    drive_turn(&mut harness, 24);
    let first_tab = harness.app.tabs.active_id();
    let first_lines = harness.app.chat_mut().conversation.lines().len();
    assert!(first_lines > 2, "the first tab holds a whole turn: {first_lines}");

    harness.app.new_tab().expect("a second scene");
    let second_tab = harness.app.tabs.active_id();
    assert_ne!(first_tab, second_tab);
    assert!(harness.app.chat_mut().conversation.is_empty(), "the new scene starts with nothing said");
    assert!(harness.app.chat_mut().backend.is_none(), "and with no backend of the first one's");
    assert!(!harness.app.chat_mut().is_busy(), "and no turn of its own");

    harness.app.chat_mut().note("the second scene's line".to_owned());
    harness.frame();
    let first = harness.app.tabs.document(first_tab).expect("the first tab is still open");
    assert_eq!(first.chat.conversation.lines().len(), first_lines, "the first tab's transcript is untouched");
    assert!(
        !first.chat.conversation.lines().iter().any(|line| line.text == "the second scene's line"),
        "and it never sees what the front tab said"
    );

    assert!(harness.app.tabs.activate(first_tab));
    harness.frame();
    assert_eq!(harness.app.chat_mut().conversation.lines().len(), first_lines, "coming back finds the transcript");
    assert!(harness.app.chat_mut().backend.is_some(), "and the backend that answered it");
}

#[test]
fn a_turn_pauses_when_its_tab_leaves_and_finishes_when_it_comes_back() {
    // The turn is the tab's too: leaving the scene keeps the reply in flight and lands no step
    // behind the person's back, and coming back carries on instead of losing the answer (J24).
    let (mut harness, panel) = chat_fixture("frame-chat-tabs-paused");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![
        mcp::Reply::calling(vec![rename_step(panel, "Left")]),
        mcp::Reply::saying("the side is renamed"),
    ])));
    let first_tab = harness.app.tabs.active_id();
    harness.app.send_chat("rename the side".to_owned(), Lang::En);
    // The first frame asks, the second lands the batch: the turn is half done when the tab leaves.
    harness.frame();
    harness.frame();
    assert!(harness.app.chat_mut().is_busy(), "the turn is in flight");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Left"), "the half that arrived landed");
    let said = harness.app.chat_mut().conversation.lines().len();

    harness.app.new_tab().expect("a second scene");
    for _ in 0..12 {
        harness.frame();
    }
    let first = harness.app.tabs.document(first_tab).expect("the first tab is still open");
    assert!(first.chat.is_busy(), "the turn is paused, not dropped");
    assert_eq!(first.chat.conversation.lines().len(), said, "and it advanced no step out of sight");
    assert!(harness.app.chat_mut().conversation.is_empty(), "nothing of it appears in the front scene");

    assert!(harness.app.tabs.activate(first_tab));
    drive_turn(&mut harness, 24);
    assert_eq!(
        harness.app.chat_mut().conversation.lines().last().map(|line| line.text.as_str()),
        Some("the side is renamed"),
        "the answer closes the turn in the scene it was asked in"
    );
}

#[test]
fn the_panel_says_how_long_the_agent_has_worked_and_what_it_is_doing() {
    // J26: the owner's complaint was that a simple request takes long and the panel says nothing
    // while it does. A waiting person now reads the seconds, the request count and the step the
    // agent is on, and the answer grows in one line as it is written instead of appearing whole.
    let (mut harness, panel) = chat_fixture("frame-chat-progress");
    harness.app.assistant_open = true;
    harness.settle();
    assert!(harness.drew("Plan"), "the panel is on screen before the message: {:?}", harness.drawn);
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![
        mcp::Reply::calling(vec![rename_step(panel, "Left")]),
        mcp::Reply::saying_so_far("Renaming"),
        mcp::Reply::saying_so_far("Renaming the side"),
        mcp::Reply::saying("Renaming the side now."),
    ])));
    harness.app.send_chat("rename the side".to_owned(), Lang::En);

    // The first frame only asks, so the panel says it is working and names no step yet.
    harness.frame();
    assert!(harness.app.chat_mut().is_busy());
    assert!(
        harness.drew(Message::AssistantStatusWaiting.text(Lang::En)),
        "the live strip names the waiting state: {:?}",
        harness.drawn
    );
    assert!(
        harness.drawn.iter().any(|text| text.contains("0 s") && text.contains("1 replies")),
        "and shows elapsed seconds and the request count: {:?}",
        harness.drawn
    );

    // The batch lands, so the next frame names the step it dispatched. `repaint_causes` names the
    // frame before the last one, so the ask the panel made is read a frame later.
    harness.frame();
    assert!(
        harness.ctx.repaint_causes().iter().any(|cause| cause.file.ends_with("app/src/chat.rs")),
        "the panel asks for the frames that keep its clock and its answer moving (J26): {:?}",
        harness.ctx.repaint_causes()
    );
    assert!(harness.app.chat_mut().is_busy(), "the turn asks again after the batch");
    assert!(harness.drew("now: node.rename"), "the panel names the step: {:?}", harness.drawn);

    // The answer arrives in pieces and is drawn as one line that grows.
    harness.frame();
    harness.frame();
    // One more frame lets the taller dialogue block scroll its newest line into view.
    harness.frame();
    assert!(harness.drew("Renaming"), "the words appear as they arrive: {:?}", harness.drawn);
    harness.frame();
    harness.frame();
    assert!(harness.drew("Renaming the side"), "the same line grew: {:?}", harness.drawn);
    assert!(
        !harness.drawn_rects.iter().any(|(_, text)| text == "Renaming"),
        "and the shorter piece is not drawn beside it: {:?}",
        harness.drawn
    );

    drive_turn(&mut harness, 8);
    assert!(!harness.app.chat_mut().is_busy(), "the whole answer ends the turn");
    harness.frame();
    assert!(harness.drew(Message::AssistantStatusReady.text(Lang::En)), "the strip returns to Ready when done");
    assert!(!harness.drew(Message::AssistantStatusWaiting.text(Lang::En)), "the working state is gone");
}

#[test]
fn the_settings_view_page_scrolls_to_the_selection_group_and_offers_its_controls() {
    // U196: the View page outgrew the modal, so its right column scrolls; the Selection group's
    // width, colour and reset are reachable there and reading them writes no document.
    let mut harness = Harness::new("frame-settings-selection");
    harness.settle();
    let revision = harness.revision();
    harness.app.settings_open = true;
    harness.app.settings_section = ui::settings::SettingsSection::Viewport;
    harness.settle();
    let title = harness.text_rect("Settings");
    assert!(title.top() >= 0.0 && title.bottom() <= screen().bottom(), "the modal header is on screen: {title:?}");

    let wheel = |points: f32| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, points),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    };
    let page = egui::pos2(760.0, 480.0);
    for _ in 0..4 {
        harness.run(vec![egui::Event::PointerMoved(page), wheel(-240.0)]);
        harness.settle();
    }
    // The Selection group is one of the rare groups folded at the bottom of the View page.
    let header = harness.text_rect(Message::SelectionHeading.text(Lang::En)).center();
    harness.click(header, egui::PointerButton::Primary);
    harness.settle();
    for _ in 0..4 {
        harness.run(vec![egui::Event::PointerMoved(page), wheel(-240.0)]);
        harness.settle();
    }
    for text in ["Outline width", "Selection colour"] {
        assert!(harness.drew(text), "the opened Selection group draws `{text}`");
        let rect = harness.text_rect(text);
        assert!(screen().contains_rect(rect), "`{text}` is on screen after scrolling: {rect:?}");
    }
    assert!(
        harness.control(egui::accesskit::Role::Button, Message::ResetSelection.text(Lang::En)).is_some(),
        "the Selection reset is an icon button with an accessible label"
    );
    assert!(harness.drew("1.5"), "the default outline width is shown in its field");
    assert_eq!(harness.revision(), revision, "reading the Selection group writes no document");
}

#[test]
fn an_open_frame_is_picked_by_its_edges_alone_and_selects_no_parts() {
    // X162: the open frame is transparent for picking — its empty space selects nothing and the
    // parts inside are picked on their own — while its own drawn edges pick the frame, and the frame
    // reads as selected by its outline without any part highlighted with it.
    let (project, product, panel) = product_with_a_side_panel();
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let mut harness = Harness::with_session("frame-open-frame-edges", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();

    let at = |harness: &Harness, point: geom::DVec3| {
        let document = harness.app.tabs.active();
        let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
        let screen = gizmo_math::screen_point(document.camera(), rect, point).expect("the point is on screen");
        assert!(rect.contains(screen), "the point lands in the scene: {point:?} at {screen:?} in {rect:?}");
        screen
    };
    // The product was opened before the shell built; nothing is selected when a click starts.
    harness.app.tabs.active_mut().editor.select_nodes(Vec::new());
    harness.settle();
    assert!(harness.selected().is_empty(), "the fixture starts with no selection");
    let inside = at(&harness, geom::DVec3::new(300.0, 280.0, 360.0));
    harness.click(inside, egui::PointerButton::Primary);
    assert!(
        harness.selected().is_empty(),
        "a click on the empty space inside an open frame selects nothing: {:?}",
        harness.selected()
    );

    let edge = at(&harness, geom::DVec3::new(300.0, 0.0, 720.0));
    harness.click(edge, egui::PointerButton::Primary);
    assert_eq!(harness.selected(), vec![product], "a click on the frame's own edge picks the frame");
    assert!(
        harness.app.tabs.active().highlighted_edges().is_empty(),
        "no part inside is highlighted with the open frame"
    );
    let envelopes = harness.app.tabs.active().highlighted_envelopes();
    assert_eq!(envelopes.len(), 1, "the frame's own envelope carries the selection outline");
    assert_eq!(envelopes[0].color, scene::SELECTION_LINE_COLOR);
    assert!(!envelopes[0].lines.is_empty(), "the envelope has its rings and verticals to outline");
    let _ = panel;
}

#[test]
fn a_closed_frame_selects_everything_inside_it() {
    // X162 kept ADR 0100's closed rule: the whole box picks the piece and every part below it is
    // highlighted with it.
    let (project, product, _panel) = product_with_a_side_panel();
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut harness = Harness::with_session("frame-closed-frame", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    let inside = {
        let document = harness.app.tabs.active();
        let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
        gizmo_math::screen_point(document.camera(), rect, geom::DVec3::new(300.0, 280.0, 600.0))
            .expect("the empty top of the box is on screen")
    };
    harness.click(inside, egui::PointerButton::Primary);
    assert_eq!(harness.selected(), vec![product], "a closed frame picks as one object");
    assert_eq!(harness.app.tabs.active().highlighted_edges().len(), 1, "its part is highlighted with the closed frame");
    assert_eq!(harness.app.tabs.active().highlighted_edges()[0].color, scene::SELECTION_LINE_COLOR);
    assert!(
        harness.app.tabs.active().highlighted_envelopes().is_empty(),
        "a closed frame with parts draws no envelope lines to outline"
    );
}

#[test]
fn the_workspace_selection_colour_reaches_every_open_tabs_picked_outlines() {
    // U196: a selection colour chosen in the workspace is drawn by both the renderer and the shell
    // over every open tab, so a change reaches each document and its picked outline takes the ink.
    let (session, shelf) = a_shelf_at(1234, 456, 789);
    let mut harness = Harness::with_session("frame-selection-settings", session);
    harness.settle();
    harness.app.tabs.active_mut().editor.select_nodes(vec![shelf]);
    harness.settle();
    assert_eq!(
        harness.app.tabs.active().highlighted_edges()[0].color,
        scene::SELECTION_LINE_COLOR,
        "the default cyan is the frame's selection ink"
    );

    let before = harness.app.settings.clone();
    harness.app.settings.selection = ui::settings::SelectionSettings { width_points: 3.0, color: Some([255, 32, 48]) };
    let ctx = harness.ctx.clone();
    harness.app.apply_settings(&before, &ctx);
    harness.settle();
    assert_eq!(
        harness.app.tabs.active().highlighted_edges()[0].color,
        [1.0, 32.0 / 255.0, 48.0 / 255.0, 1.0],
        "the chosen colour reaches the picked panel's silhouette"
    );
    assert_eq!(harness.app.tabs.active().highlighted_chains().len(), 0, "the shelf is a body and carries no chain");
}

#[test]
fn the_camera_figure_size_setting_rebuilds_the_drawn_camera() {
    // U212: the camera figure's fixed world size is a workspace setting, so a slider change reaches
    // the frame and the drawn wireframe grows or shrinks without touching the document.
    let mut project = testkit::sample_project();
    let root = project.root().id();
    let camera = project
        .add_camera(root, "Camera", model::Placement::IDENTITY, model::CameraProjection::DEFAULT)
        .expect("a camera");
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut harness = Harness::with_session("frame-camera-size", session);
    harness.settle();
    let revision = harness.revision();
    let width = |document: &crate::document::Document| -> f64 {
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for line in document.drawn_frame().polylines() {
            if line.id != camera {
                continue;
            }
            for point in line.points.iter() {
                let world = line.world_transform.transform_point3(*point);
                min = min.min(world.x);
                max = max.max(world.x);
            }
        }
        max - min
    };
    let drawn = width(harness.app.tabs.active());
    assert!(
        (drawn - f64::from(ui::settings::DEFAULT_CAMERA_SIZE_MM)).abs() < 1.0e-6,
        "the default camera figure is 200 mm wide across the lens: {drawn}"
    );

    let before = harness.app.settings.clone();
    harness.app.settings.viewport.camera_size_mm = 400.0;
    let ctx = harness.ctx.clone();
    harness.app.apply_settings(&before, &ctx);
    harness.settle();
    let enlarged = width(harness.app.tabs.active());
    assert!((enlarged - 400.0).abs() < 1.0e-6, "the slider reaches the drawn figure: {enlarged}");
    assert_eq!(harness.revision(), revision, "the size is view state, never a document edit");
}

#[test]
fn a_selected_camera_gets_the_selection_halo_and_its_wireframe_stays_drawn() {
    // U232: a camera draws as line chains, which geometry_ids_under leaves out, so the pick must
    // add the camera's own chains to the highlight and the screen-space halo. The figure stays in
    // the drawn frame before, during and after the selection.
    let mut project = testkit::sample_project();
    let root = project.root().id();
    let camera = project
        .add_camera(root, "Camera", model::Placement::IDENTITY, model::CameraProjection::DEFAULT)
        .expect("a camera");
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut harness = Harness::with_session("frame-camera-halo", session);
    harness.settle();
    let camera_chains = |document: &crate::document::Document| -> usize {
        document.drawn_frame().polylines().iter().filter(|line| line.id == camera).count()
    };
    assert_eq!(camera_chains(harness.app.tabs.active()), 6, "the camera wireframe is drawn in the free view");

    harness.app.tabs.active_mut().editor.select_nodes(vec![camera]);
    harness.settle();
    let chains = harness.app.tabs.active().highlighted_chains();
    assert_eq!(chains.len(), 6, "the selected camera's six chains carry the halo");
    assert!(chains.iter().all(|chain| chain.id == camera), "every halo chain belongs to the camera");
    assert!(
        chains.iter().all(|chain| chain.color == Some(scene::SELECTION_LINE_COLOR)),
        "the camera wireframe takes the selection ink"
    );
    assert_eq!(camera_chains(harness.app.tabs.active()), 6, "the camera figure stays drawn while selected");

    harness.app.tabs.active_mut().editor.select_nodes(Vec::new());
    harness.settle();
    assert!(harness.app.tabs.active().highlighted_chains().is_empty(), "clearing the selection drops the halo");
    assert_eq!(camera_chains(harness.app.tabs.active()), 6, "and the camera figure remains in the scene");
}

#[test]
fn focusing_the_still_life_spheres_reaches_its_lens_and_a_free_render_camera() {
    // U232: reproduce on the still life. Picking the glass ball (sphere 2) and the brass ball
    // (sphere 1) writes two different focal depths, the frame camera carries the new focus, and a
    // render place that has been orbited re-reads that lens instead of keeping its old focus.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("recipes")
        .join("studio")
        .join("studio-still-life.z3l");
    let scene = project::SceneFile::read(&path).expect("the still life reads");
    let project = scene.into_document();
    let camera = project
        .camera_ids()
        .into_iter()
        .find(|id| project.camera(*id).is_some_and(|camera| camera.name() == "Still life"))
        .expect("the still life camera");
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut harness = Harness::with_session("frame-still-life-focus", session);
    {
        let document = harness.app.tabs.active_mut();
        let active = document.layout.active();
        document
            .layout
            .leaf_mut(active)
            .expect("the active leaf exists")
            .set_camera_mode(crate::view_layout::CameraMode::Authored(camera));
        document.editor.select_nodes(vec![camera]);
    }
    harness.settle();
    let rect = harness.app.tabs.active().scene_rect().expect("the settled frame gives a scene rectangle");
    let (brass, glass, camera_at_start) = {
        let document = harness.app.tabs.active();
        let camera_scene = crate::scene_build::camera_by_id(document.session.project(), camera).expect("the camera");
        // The upper part of each ball is clear of the block in front of it, so the ray reaches
        // the sphere exactly as the maker sees it.
        let brass = crate::gizmo_math::screen_point(camera_scene, rect, geom::DVec3::new(360.0, 520.0, 330.0))
            .expect("the brass ball projects");
        let glass = crate::gizmo_math::screen_point(camera_scene, rect, geom::DVec3::new(760.0, 620.0, 250.0))
            .expect("the glass ball projects");
        (brass, glass, camera_scene)
    };
    assert_eq!(camera_at_start.focus(), 1_900.0, "the still life starts focused on the glass ball");

    // Pick focus on the glass ball (sphere 2).
    {
        let document = harness.app.tabs.active_mut();
        assert!(
            document.pick_focus_in_view(camera, rect, glass, Lang::En).expect("the glass ball is hit"),
            "the glass ball answers the ray"
        );
    }
    let glass_focus =
        harness.app.tabs.active().session.project().camera(camera).expect("camera").lens().focus().millimetres_f64();
    assert!(
        (1_400.0..1_900.0).contains(&glass_focus),
        "the pick lands on the glass sphere's surface in front of the camera: {glass_focus}"
    );
    let camera_after_glass =
        crate::scene_build::camera_by_id(harness.app.tabs.active().session.project(), camera).expect("the camera");
    assert_eq!(camera_after_glass.focus(), glass_focus, "the render camera carries the picked focus");

    // Pick focus on the brass ball (sphere 1): it sits nearer, so focus comes closer than the glass.
    {
        let document = harness.app.tabs.active_mut();
        assert!(
            document.pick_focus_in_view(camera, rect, brass, Lang::En).expect("the brass ball is hit"),
            "the brass ball answers the ray"
        );
    }
    let brass_focus =
        harness.app.tabs.active().session.project().camera(camera).expect("camera").lens().focus().millimetres_f64();
    assert!(
        brass_focus < glass_focus - 80.0,
        "the brass ball is well outside the glass sphere's plane: {brass_focus} vs {glass_focus}"
    );
    let camera_after_brass =
        crate::scene_build::camera_by_id(harness.app.tabs.active().session.project(), camera).expect("the camera");
    assert_eq!(camera_after_brass.focus(), brass_focus);

    // A render place that orbited before the focus edit still renders the new focus next time.
    let mut place = crate::render_place::RenderPlace::new();
    place.orbit(camera_at_start, 12.0, 4.0);
    let rendered = place.camera_for(camera_after_brass);
    assert_eq!(rendered.focus(), brass_focus, "the free render camera follows the document's new focus");
    assert_ne!(rendered.eye(), camera_after_brass.eye(), "while keeping the orbit the person gave it");
}

/// The still-life scene with its authored camera selected and the active view looking through it.
fn still_life_camera_harness(name: &str) -> (Harness, Id) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("recipes")
        .join("studio")
        .join("studio-still-life.z3l");
    let scene = project::SceneFile::read(&path).expect("the still life reads");
    let project = scene.into_document();
    let camera = project.camera_ids().into_iter().next().expect("the still life camera");
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut harness = Harness::with_session(name, session);
    {
        let document = harness.app.tabs.active_mut();
        let active = document.layout.active();
        document
            .layout
            .leaf_mut(active)
            .expect("the active leaf exists")
            .set_camera_mode(crate::view_layout::CameraMode::Authored(camera));
        document.editor.select_nodes(vec![camera]);
    }
    harness.settle();
    (harness, camera)
}

#[test]
fn dragging_the_aim_cube_turns_the_camera_and_keeps_its_view_and_selection() {
    // U235: in the camera view the centre cube turns the camera around its eye and catches focus
    // on the surface under the reticle. Releasing it must not fall back to the free view or drop
    // the selected camera, even when a navigation mode is armed.
    let (mut harness, camera) = still_life_camera_harness("frame-camera-aim-drag");
    let centre = harness.scene().center();
    let before_revision = harness.revision();
    let before_camera =
        crate::scene_build::camera_by_id(harness.app.tabs.active().session.project(), camera).expect("the camera");
    let before_focus = before_camera.focus();
    harness.app.shell.cluster.navigation = Some(crate::view_cluster::NavigationMode::Orbit);

    harness.press_at(centre, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(centre + egui::vec2(18.0, 0.0))]);
    harness.release_at(centre + egui::vec2(18.0, 0.0), egui::PointerButton::Primary);
    harness.settle();

    let document = harness.app.tabs.active();
    assert_eq!(
        document.layout.active_camera_mode(),
        crate::view_layout::CameraMode::Authored(camera),
        "the camera view stays the authored camera view after the drag"
    );
    assert_eq!(harness.selected(), vec![camera], "the selected camera stays selected");
    assert!(harness.revision().get() > before_revision.get(), "the aim drag wrote the camera");
    let after_camera = crate::scene_build::camera_by_id(document.session.project(), camera).expect("the camera");
    assert_eq!(after_camera.eye(), before_camera.eye(), "the camera turned about its eye");
    assert!((after_camera.forward() - before_camera.forward()).length() > 1.0e-3, "dragging the cube turned the aim");
    assert_ne!(after_camera.focus(), before_focus, "the aim caught the surface under the reticle");
    // Leave the armed navigation mode; the camera card and viewport stay usable.
    harness.app.shell.cluster.navigation = None;

    // In the free view the selected camera still draws its figure and halo after the drag.
    harness.app.tabs.active_mut().apply_view_camera_request(ui::ViewCameraRequest::Free);
    harness.settle();
    let document = harness.app.tabs.active();
    let drawn = document.drawn_frame().polylines().iter().filter(|line| line.id == camera).count();
    assert_eq!(drawn, 6, "the camera figure is still drawn in the free view");
    assert_eq!(document.highlighted_chains().len(), 6, "and its selection halo remains");

    // The whole drag is one undo entry restoring both aim and focus.
    harness.app.tabs.active_mut().session.undo().expect("one undo returns the aim drag");
    let restored =
        crate::scene_build::camera_by_id(harness.app.tabs.active().session.project(), camera).expect("the camera");
    assert!((restored.forward() - before_camera.forward()).length() < 1.0e-6, "undo restores the camera aim");
    assert_eq!(restored.focus(), before_focus, "and the focus distance");
}

#[test]
fn escape_rolls_back_a_live_aim_drag_and_keeps_the_camera_view() {
    let (mut harness, camera) = still_life_camera_harness("frame-camera-aim-escape");
    let centre = harness.scene().center();
    let before_camera =
        crate::scene_build::camera_by_id(harness.app.tabs.active().session.project(), camera).expect("the camera");
    let before_focus = before_camera.focus();
    assert!(!harness.app.tabs.active().session.can_undo(), "the scene starts with no edit history");

    harness.press_at(centre, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(centre + egui::vec2(18.0, 0.0))]);
    assert!(harness.revision().get() > 0, "the live drag wrote inside its scope");
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.release_at(centre + egui::vec2(18.0, 0.0), egui::PointerButton::Primary);
    harness.settle();

    let document = harness.app.tabs.active();
    assert!(!document.session.can_undo(), "Escape leaves no undo entry");
    let restored = crate::scene_build::camera_by_id(document.session.project(), camera).expect("the camera");
    assert!((restored.forward() - before_camera.forward()).length() < 1.0e-6, "Escape restores the camera aim");
    assert_eq!(restored.focus(), before_focus, "Escape restores the focus distance");
    assert_eq!(
        document.layout.active_camera_mode(),
        crate::view_layout::CameraMode::Authored(camera),
        "the camera view remains"
    );
    assert_eq!(harness.selected(), vec![camera], "the camera stays selected");
}

#[test]
fn camera_card_lens_and_focal_drags_update_the_viewport_mid_gesture_and_commit_one_undo() {
    // U239: focal length and lens fields on the camera card follow the drag live in the viewport
    // while the whole gesture remains one undo entry; Escape rolls a live drag back and keeps the
    // camera view and its selection (U213, U235, U238).
    let mut project = testkit::sample_project();
    let root = project.root().id();
    let projection = model::CameraProjection::DEFAULT;
    let camera = project.add_camera(root, "Camera", model::Placement::IDENTITY, projection).expect("a camera");
    let lens = model::CameraLens::with_sensor_height(
        testkit::millimetres(5),
        testkit::millimetres(2_000),
        testkit::millimetres(24),
    )
    .expect("a lens");
    project.set_camera_lens(camera, lens).expect("the lens is set");
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut harness = Harness::with_session("frame-camera-card-live", session);
    harness.screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 1400.0));
    {
        let document = harness.app.tabs.active_mut();
        let active = document.layout.active();
        document
            .layout
            .leaf_mut(active)
            .expect("the active leaf exists")
            .set_camera_mode(crate::view_layout::CameraMode::Authored(camera));
        document.editor.select_nodes(vec![camera]);
    }
    harness.settle();
    for section in [Message::SectionProjection, Message::SectionLens] {
        let header = harness.face(section.text(Lang::En)).expect("the camera card draws its section header");
        harness.click(header, egui::PointerButton::Primary);
        harness.settle();
    }
    let inspector = harness.settle().panels.right.expect("the inspector is up");

    // Focal length: the viewport looking through the camera takes the new projection before release.
    let before_projection = harness.camera().projection();
    let before_revision = harness.revision();
    let focal = harness.field_beside(inspector, Message::LensFocalLength.text(Lang::En));
    let moved = focal + egui::vec2(20.0, 0.0);
    harness.press_at(focal, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(focal + egui::vec2(10.0, 0.0))]);
    harness.run(vec![egui::Event::PointerMoved(moved)]);
    assert_ne!(harness.revision(), before_revision, "the live focal drag wrote the projection mid-gesture");
    harness.frame();
    assert_ne!(harness.camera().projection(), before_projection, "the viewport projection changes during the drag");
    assert_eq!(
        harness.camera().projection(),
        crate::scene_build::camera_by_id(harness.app.tabs.active().session.project(), camera)
            .expect("the camera")
            .projection(),
        "the viewport draws the document camera's new projection"
    );
    harness.release_at(moved, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.tabs.active().session.can_undo(), "the focal gesture made one undo entry");
    harness.app.tabs.active_mut().session.undo().expect("one undo returns the focal drag");
    assert!(!harness.app.tabs.active().session.can_undo(), "the focal gesture was exactly one undo entry");
    assert_eq!(
        harness.app.tabs.active().session.project().camera(camera).expect("camera").projection(),
        projection,
        "the focal undo restores the projection"
    );

    // Focus: the viewport camera's lens follows the drag before release, and the release is one undo.
    let before_focus = harness.camera().focus();
    let before_revision = harness.revision();
    let focus = harness.field_beside(inspector, Message::LensFocus.text(Lang::En));
    let nearer = focus + egui::vec2(-20.0, 0.0);
    harness.press_at(focus, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(focus + egui::vec2(-10.0, 0.0))]);
    harness.run(vec![egui::Event::PointerMoved(nearer)]);
    assert_ne!(harness.revision(), before_revision, "the live focus drag wrote the lens mid-gesture");
    harness.frame();
    assert_ne!(harness.camera().focus(), before_focus, "the viewport lens focus changes during the drag");
    assert_eq!(
        harness.camera().focus(),
        harness.app.tabs.active().session.project().camera(camera).expect("camera").lens().focus().millimetres_f64(),
        "the viewport draws the document camera's new focus"
    );
    harness.release_at(nearer, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.tabs.active().session.can_undo(), "the focus gesture made one undo entry");
    harness.app.tabs.active_mut().session.undo().expect("one undo returns the focus drag");
    assert!(!harness.app.tabs.active().session.can_undo(), "the focus gesture was exactly one undo entry");
    assert_eq!(harness.app.tabs.active().session.project().camera(camera).expect("camera").lens().focus(), {
        let millimetres = before_focus;
        Length::from_millimetres_f64(millimetres).expect("the before focus")
    });

    // Escape during a live focus drag rolls the document back, leaves no undo entry, and keeps the
    // camera view and its selection.
    let before_escape = harness.revision();
    let focus = harness.field_beside(inspector, Message::LensFocus.text(Lang::En));
    let nearer = focus + egui::vec2(-20.0, 0.0);
    harness.press_at(focus, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(focus + egui::vec2(-10.0, 0.0))]);
    harness.run(vec![egui::Event::PointerMoved(nearer)]);
    assert_ne!(harness.revision(), before_escape, "the escaping live drag wrote inside its scope");
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.release_at(nearer, egui::PointerButton::Primary);
    harness.settle();
    let document = harness.app.tabs.active();
    assert!(!document.session.can_undo(), "Escape leaves no undo entry");
    assert_eq!(
        document.session.project().camera(camera).expect("camera").lens().focus(),
        Length::from_millimetres_f64(before_focus).expect("the before focus"),
        "Escape restores the focus distance"
    );
    assert_eq!(
        document.layout.active_camera_mode(),
        crate::view_layout::CameraMode::Authored(camera),
        "the camera view remains"
    );
    assert_eq!(harness.selected(), vec![camera], "the camera stays selected");
}

#[test]
fn the_ring_stays_at_the_picked_point_and_clears_on_view_change() {
    // U238: a completed ring focus drag keeps the ring at the chosen screen point; leaving the
    // camera view resets the marker, while the focus stays written.
    let (mut harness, camera) = still_life_camera_harness("frame-focus-ring-persist");
    let rect = harness.app.tabs.active().scene_rect().expect("a scene rectangle");
    let centre = rect.center();
    let started = centre + egui::vec2(0.0, 25.0);
    let picked = {
        let document = harness.app.tabs.active();
        let project = document.session.project();
        let panel = project
            .query(&model::NodeQuery::any().with_kind(model::StructuralKind::Panel))
            .into_iter()
            .next()
            .expect("the sample scene has a panel");
        let (min, max) = project.bounds_world(panel).expect("the panel has a world box");
        let scene_camera = crate::scene_build::camera_by_id(project, camera).expect("the camera");
        crate::gizmo_math::screen_point(scene_camera, rect, (min + max) * 0.5).expect("the panel is on screen")
    };
    let before = harness.app.tabs.active().session.project().camera(camera).expect("camera").lens().focus();
    harness.press_at(started, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(picked)]);
    harness.release_at(picked, egui::PointerButton::Primary);
    harness.settle();
    let document = harness.app.tabs.active();
    assert_ne!(
        document.session.project().camera(camera).expect("camera").lens().focus(),
        before,
        "the ring picked focus"
    );
    assert_eq!(
        document.focus_gizmo.target_pointer(),
        Some(picked),
        "the ring stays at the chosen screen point after release"
    );
    harness.app.tabs.active_mut().apply_view_camera_request(ui::ViewCameraRequest::Free);
    harness.settle();
    assert_eq!(
        harness.app.tabs.active().focus_gizmo.target_pointer(),
        None,
        "leaving the camera view resets the picked ring marker"
    );
}

#[test]
fn the_f_key_in_the_camera_view_focuses_the_surface_under_the_pointer_in_one_undo() {
    // U238: F in the camera view reuses the focus pick and writes one undo entry; in the free view
    // F still fits the active view to the scene.
    let (mut harness, camera) = still_life_camera_harness("frame-focus-under-cursor");
    let rect = harness.app.tabs.active().scene_rect().expect("a scene rectangle");
    let target = {
        let document = harness.app.tabs.active();
        let camera_scene = crate::scene_build::camera_by_id(document.session.project(), camera).expect("the camera");
        crate::gizmo_math::screen_point(camera_scene, rect, geom::DVec3::new(360.0, 520.0, 330.0))
            .expect("the brass ball projects")
    };
    let before = harness.app.tabs.active().session.project().camera(camera).expect("camera").lens().focus();
    harness.run(vec![egui::Event::PointerMoved(target)]);
    harness.settle();
    harness.press(egui::Key::F, egui::Modifiers::NONE);
    harness.settle();
    let document = harness.app.tabs.active();
    let after = document.session.project().camera(camera).expect("camera").lens().focus();
    assert_ne!(after, before, "F focused the surface under the pointer");
    assert_eq!(document.focus_gizmo.target_pointer(), Some(target), "the ring marks the point the quick focus chose");
    assert!(document.session.can_undo(), "the quick focus is one undo entry");
    // One undo returns the whole focus write.
    harness.app.tabs.active_mut().session.undo().expect("undo the quick focus");
    assert_eq!(
        harness.app.tabs.active().session.project().camera(camera).expect("camera").lens().focus(),
        before,
        "one undo restores the focus distance"
    );
    // A miss leaves the document untouched and reports the missing surface.
    let empty = egui::pos2(rect.left() + 5.0, rect.top() + 5.0);
    harness.run(vec![egui::Event::PointerMoved(empty)]);
    harness.settle();
    let revision = harness.revision();
    harness.press(egui::Key::F, egui::Modifiers::NONE);
    harness.settle();
    assert_eq!(harness.revision(), revision, "a miss writes nothing");
    assert_eq!(
        harness.app.tabs.active().last_error.as_deref(),
        Some(Message::FocusNoSurface.text(Lang::En)),
        "a miss names the missing surface"
    );
}

/// The number of live focus-distance overlay labels drawn in one frame.
fn focus_label_count(harness: &Harness) -> usize {
    harness.drawn.iter().filter(|line| line.starts_with("Focus ") && line.contains(" mm")).count()
}

/// The screen point of an authored camera's aim cube as seen through the active view.
fn aim_cube_point(harness: &Harness, camera: Id) -> egui::Pos2 {
    let document = harness.app.tabs.active();
    let project = document.session.project();
    let authored = crate::scene_build::camera_by_id(project, camera).expect("the camera");
    let target = authored.eye() + authored.forward() * authored.focus();
    let view = document.camera();
    let rect = harness.scene();
    let point = crate::gizmo_math::screen_point(view, rect, target).expect("the aim cube projects");
    assert!(rect.contains(point), "the aim cube is inside the viewport: {point:?} in {rect:?}");
    point
}

#[test]
fn the_depth_of_field_preview_switch_is_view_state_and_keeps_camera_overlays() {
    // U240: the viewport camera card's Depth-of-field preview switch turns the leaf's view state on
    // without a revision or an undo entry; the U213 dashed frame and the U235/U238 focus overlay stay
    // painted, and a U239 live lens drag still updates the camera mid-gesture in one undo scope.
    let mut project = testkit::sample_project();
    let root = project.root().id();
    let camera = project
        .add_camera(root, "Camera", model::Placement::IDENTITY, model::CameraProjection::DEFAULT)
        .expect("a camera");
    let lens = model::CameraLens::with_sensor_height(
        testkit::millimetres(45),
        testkit::millimetres(1_200),
        testkit::millimetres(24),
    )
    .expect("a lens");
    project.set_camera_lens(camera, lens).expect("the lens");
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut harness = Harness::with_session("frame-camera-dof-preview", session);
    harness.screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 1400.0));
    {
        let document = harness.app.tabs.active_mut();
        let active = document.layout.active();
        document
            .layout
            .leaf_mut(active)
            .expect("the active leaf exists")
            .set_camera_mode(crate::view_layout::CameraMode::Authored(camera));
        document.editor.select_nodes(vec![camera]);
    }
    harness.settle();
    for section in [Message::SectionProjection, Message::SectionLens] {
        let header = harness.face(section.text(Lang::En)).expect("the camera card draws its section header");
        harness.click(header, egui::PointerButton::Primary);
        harness.settle();
    }
    let before_revision = harness.revision();
    let before_undo = harness.app.tabs.active().session.can_undo();
    let label = Message::DepthOfFieldPreview.text(Lang::En);
    let at = harness.face(label).expect("the viewport camera card draws the Depth-of-field preview row");
    harness.click(at, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().layout.active_dof_preview(), "the switch turns the leaf's preview on");
    assert_eq!(harness.revision(), before_revision, "the preview switch writes no document revision");
    assert_eq!(harness.app.tabs.active().session.can_undo(), before_undo, "and leaves no undo entry");

    // U213 and U235/U238 overlays are painted after the image and stay present with the preview on.
    let rect = harness.scene();
    let camera_size = harness.app.tabs.active().session.project().camera(camera).expect("the camera").size();
    assert!(
        crate::scene_gizmo::camera_render_frame(rect, camera_size).is_some(),
        "the U213 dashed camera frame stays in placeholder"
    );
    assert_eq!(focus_label_count(&harness), 1, "the U235/U238 focus overlay stays painted");
    assert_eq!(
        harness.app.tabs.active().layout.active_camera_mode(),
        crate::view_layout::CameraMode::Authored(camera),
        "the authored camera view stays"
    );

    // U239: a live focus scrub still updates the viewport camera mid-gesture and is one undo entry.
    let inspector = harness.settle().panels.right.expect("the inspector is up");
    let before_focus = harness.camera().focus();
    let before_revision = harness.revision();
    let focus = harness.field_beside(inspector, Message::LensFocus.text(Lang::En));
    let nearer = focus + egui::vec2(-20.0, 0.0);
    harness.press_at(focus, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(focus + egui::vec2(-10.0, 0.0))]);
    harness.run(vec![egui::Event::PointerMoved(nearer)]);
    assert_ne!(harness.revision(), before_revision, "the live focus drag wrote mid-gesture with preview on");
    harness.frame();
    assert_ne!(harness.camera().focus(), before_focus, "the viewport lens focus follows the live drag");
    harness.release_at(nearer, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.tabs.active().layout.active_dof_preview(), "the preview switch survives the lens edit");
    assert!(harness.app.tabs.active().session.can_undo(), "the lens drag made one undo entry");
    harness.app.tabs.active_mut().session.undo().expect("one undo returns the lens drag");
    assert!(!harness.app.tabs.active().session.can_undo(), "the lens drag was exactly one undo entry");
    assert!(harness.app.tabs.active().layout.active_dof_preview(), "the preview remains view state after undo");

    // Leaving the authored view makes the preview inactive while the leaf keeps its flag.
    let before_free = harness.revision();
    harness.app.tabs.active_mut().apply_view_camera_request(ui::ViewCameraRequest::Free);
    harness.settle();
    assert!(harness.app.tabs.active().layout.active_dof_preview(), "the leaf keeps its view-state flag in free view");
    assert_eq!(harness.revision(), before_free, "leaving the camera view writes nothing");
}

#[test]
fn the_free_view_draws_the_aim_marker_only_for_a_selected_camera() {
    // U242: in the ordinary/free view the selected camera shows its aim-target cube, ray and live
    // label; clearing selection, selecting another node or only marking the camera active hides it
    // and leaves no draggable handle.
    let mut project = testkit::sample_project();
    let root = project.root().id();
    let other = project
        .query(&model::NodeQuery::any().with_kind(model::StructuralKind::Panel))
        .into_iter()
        .next()
        .expect("the sample scene has a non-camera node");
    let placement = model::Placement::new(geom::DVec3::new(0.0, 0.0, 1_000.0), geom::DQuat::IDENTITY)
        .expect("a camera above the origin");
    let camera = project.add_camera(root, "Camera", placement, model::CameraProjection::DEFAULT).expect("a camera");
    project
        .set_camera_lens(
            camera,
            model::CameraLens::new(testkit::millimetres(45), testkit::millimetres(1_200)).expect("a lens"),
        )
        .expect("the lens is set");
    assert_eq!(project.active_camera(), None, "the camera starts unselected and inactive");
    let active_project = {
        let mut active_project = project.clone();
        active_project.set_active_camera(Some(camera)).expect("the camera is active");
        active_project
    };
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut harness = Harness::with_session("frame-free-aim-marker", session);
    harness.settle();
    assert_eq!(focus_label_count(&harness), 0, "no selected camera draws no free-view marker");
    let cube = aim_cube_point(&harness, camera);
    let before =
        crate::scene_build::camera_by_id(harness.app.tabs.active().session.project(), camera).expect("the camera");
    harness.press_at(cube, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(cube + egui::vec2(24.0, 0.0))]);
    harness.release_at(cube + egui::vec2(24.0, 0.0), egui::PointerButton::Primary);
    harness.settle();
    let after =
        crate::scene_build::camera_by_id(harness.app.tabs.active().session.project(), camera).expect("the camera");
    assert_eq!(after.forward(), before.forward(), "an unselected free-view marker takes no drag");
    assert_eq!(after.focus(), before.focus(), "and writes no focus");

    harness.app.tabs.active_mut().editor.select_nodes(vec![camera]);
    harness.settle();
    assert_eq!(focus_label_count(&harness), 1, "the selected camera draws its free-view aim marker");
    let cube = aim_cube_point(&harness, camera);
    assert!(harness.scene().contains(cube), "the selected camera marker is inside the viewport");

    // Selecting another node or clearing the selection removes the marker and its hit target.
    harness.app.tabs.active_mut().editor.select_nodes(vec![other]);
    harness.settle();
    assert_eq!(focus_label_count(&harness), 0, "selecting another node removes the free-view marker");
    harness.app.tabs.active_mut().editor.select_nodes(Vec::new());
    harness.settle();
    assert_eq!(focus_label_count(&harness), 0, "clearing the selection removes the free-view marker");

    // Marking the camera active is not selection: it still shows no marker and no handle.
    let active_session = engine::Session::with_directory(active_project, testkit::sample_catalog());
    let mut active_harness = Harness::with_session("frame-active-aim-marker", active_session);
    active_harness.settle();
    assert_eq!(
        focus_label_count(&active_harness),
        0,
        "the active render camera without selection draws no free-view aim marker"
    );
    let active_cube = aim_cube_point(&active_harness, camera);
    let before_active =
        crate::scene_build::camera_by_id(active_harness.app.tabs.active().session.project(), camera).expect("camera");
    active_harness.press_at(active_cube, egui::PointerButton::Primary);
    active_harness.run(vec![egui::Event::PointerMoved(active_cube + egui::vec2(24.0, 0.0))]);
    active_harness.release_at(active_cube + egui::vec2(24.0, 0.0), egui::PointerButton::Primary);
    active_harness.settle();
    let after_active =
        crate::scene_build::camera_by_id(active_harness.app.tabs.active().session.project(), camera).expect("camera");
    assert_eq!(after_active.forward(), before_active.forward(), "an active but unselected camera takes no drag");
    assert_eq!(after_active.focus(), before_active.focus(), "and writes no focus");
}

#[test]
fn the_camera_view_draws_its_target_marker_only_while_that_camera_is_selected() {
    // U242: a view looking through an authored camera shows the focus marker and takes its handles
    // only while that camera is selected; clearing selection or selecting another node hides it and
    // turning the view still leaves the U213 passepartout frame in place.
    let (mut harness, camera) = still_life_camera_harness("frame-camera-marker-selected-only");
    let rect = harness.scene();
    let centre = rect.center();
    assert_eq!(focus_label_count(&harness), 1, "the selected look-through camera draws one marker");
    let camera_size = harness.app.tabs.active().session.project().camera(camera).expect("the camera").size();
    assert!(
        crate::scene_gizmo::camera_render_frame(rect, camera_size).is_some(),
        "the U213 camera view keeps its dashed passepartout frame with the marker"
    );

    // Clear the selection: the marker vanishes and a drag on the old cube turns nothing.
    harness.app.tabs.active_mut().editor.select_nodes(Vec::new());
    harness.settle();
    assert_eq!(focus_label_count(&harness), 0, "deselecting the camera removes the look-through marker");
    let before =
        crate::scene_build::camera_by_id(harness.app.tabs.active().session.project(), camera).expect("the camera");
    let before_revision = harness.revision();
    harness.press_at(centre, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(centre + egui::vec2(24.0, 0.0))]);
    harness.release_at(centre + egui::vec2(24.0, 0.0), egui::PointerButton::Primary);
    harness.settle();
    let after =
        crate::scene_build::camera_by_id(harness.app.tabs.active().session.project(), camera).expect("the camera");
    assert_eq!(after.forward(), before.forward(), "an unselected look-through marker takes no drag");
    assert_eq!(harness.revision(), before_revision, "and writes nothing");
    assert_eq!(
        harness.app.tabs.active().layout.active_camera_mode(),
        crate::view_layout::CameraMode::Authored(camera),
        "the view still looks through the camera"
    );
    assert!(
        crate::scene_gizmo::camera_render_frame(harness.scene(), camera_size).is_some(),
        "and the passepartout frame stays"
    );

    // Selecting another node keeps the marker hidden; selecting the camera again brings it back.
    let other = harness
        .app
        .tabs
        .active()
        .session
        .project()
        .query(&model::NodeQuery::any().with_kind(model::StructuralKind::Panel))
        .into_iter()
        .next()
        .expect("the still life has a panel");
    harness.app.tabs.active_mut().editor.select_nodes(vec![other]);
    harness.settle();
    assert_eq!(focus_label_count(&harness), 0, "selecting another node keeps the look-through marker hidden");
    harness.app.tabs.active_mut().editor.select_nodes(vec![camera]);
    harness.settle();
    assert_eq!(focus_label_count(&harness), 1, "selecting the camera again restores its marker");
}

#[test]
fn the_camera_view_does_not_draw_a_second_aim_marker_beside_the_u235_overlay() {
    // U236: the look-through view keeps the single U235 cube/ray/label; the free-view marker is not
    // drawn on top of it.
    let (mut harness, _camera) = still_life_camera_harness("frame-camera-view-single-marker");
    assert_eq!(focus_label_count(&harness), 1, "the camera view draws one focus overlay");
    harness.app.tabs.active_mut().apply_view_camera_request(ui::ViewCameraRequest::Free);
    harness.settle();
    assert_eq!(focus_label_count(&harness), 1, "the free view draws one aim marker for the selected camera");
}

#[test]
fn dragging_the_aim_cube_in_the_free_view_turns_the_camera_and_catches_focus_in_one_undo() {
    // U236: the free-view marker is a live handle. Dragging its cube pans/tilts the selected camera
    // around its eye and catches focus on the aimed surface in one edit scope; Escape rolls back,
    // and one undo restores both aim and focus.
    let (mut harness, camera) = still_life_camera_harness("frame-free-aim-drag");
    harness.app.tabs.active_mut().apply_view_camera_request(ui::ViewCameraRequest::Free);
    harness.settle();
    assert_eq!(
        harness.app.tabs.active().layout.active_camera_mode(),
        crate::view_layout::CameraMode::Free,
        "the free view is active"
    );
    let cube = aim_cube_point(&harness, camera);
    let before =
        crate::scene_build::camera_by_id(harness.app.tabs.active().session.project(), camera).expect("the camera");
    let before_focus = before.focus();
    assert!(!harness.app.tabs.active().session.can_undo(), "the scene starts with no edit history");

    // Escape during a live free-view drag rolls back and leaves no undo entry.
    harness.press_at(cube, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(cube + egui::vec2(18.0, 0.0))]);
    assert!(harness.revision().get() > 0, "the live drag wrote inside its scope");
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.release_at(cube + egui::vec2(18.0, 0.0), egui::PointerButton::Primary);
    harness.settle();
    assert!(!harness.app.tabs.active().session.can_undo(), "Escape leaves no undo entry");
    let restored =
        crate::scene_build::camera_by_id(harness.app.tabs.active().session.project(), camera).expect("the camera");
    assert!((restored.forward() - before.forward()).length() < 1.0e-6, "Escape restores the aim");
    assert_eq!(restored.focus(), before_focus, "Escape restores the focus");

    // A completed free-view drag keeps the selected camera and free view, turns the camera, catches
    // the surface under the new aim ray, and keeps its projected cube under the cursor at several
    // pointer positions.
    let cube = aim_cube_point(&harness, camera);
    harness.press_at(cube, egui::PointerButton::Primary);
    let mut final_pointer = cube;
    for offset in [egui::vec2(24.0, 0.0), egui::vec2(-30.0, 18.0), egui::vec2(40.0, -22.0)] {
        final_pointer = cube + offset;
        harness.run(vec![egui::Event::PointerMoved(final_pointer)]);
        let document = harness.app.tabs.active();
        let authored = crate::scene_build::camera_by_id(document.session.project(), camera).expect("the camera");
        let checked = authored.eye() + authored.forward() * authored.focus();
        let rect = document.scene_rect().expect("the settled frame gives a scene rectangle");
        let projected =
            crate::gizmo_math::screen_point(document.camera(), rect, checked).expect("the dragged aim cube projects");
        assert!(
            projected.distance(final_pointer) < 0.5,
            "the aim cube follows the cursor at {final_pointer:?}, got {projected:?} (offset {offset:?})"
        );
        let target = authored.eye() + authored.forward() * authored.focus();
        assert!(target.is_finite(), "the followed target stays finite");
    }
    harness.release_at(final_pointer, egui::PointerButton::Primary);
    harness.settle();
    let document = harness.app.tabs.active();
    assert_eq!(
        document.layout.active_camera_mode(),
        crate::view_layout::CameraMode::Free,
        "dragging the free-view marker does not enter the camera view"
    );
    assert_eq!(harness.selected(), vec![camera], "the selected camera stays selected");
    let after = crate::scene_build::camera_by_id(document.session.project(), camera).expect("the camera");
    assert_eq!(after.eye(), before.eye(), "the camera turned around its own eye");
    assert!((after.forward() - before.forward()).length() > 1.0e-3, "dragging the marker turned the aim");
    assert_ne!(after.focus(), before_focus, "the drag caught focus on the aimed surface");

    harness.app.tabs.active_mut().session.undo().expect("one undo returns the aim drag");
    let undone =
        crate::scene_build::camera_by_id(harness.app.tabs.active().session.project(), camera).expect("the camera");
    assert!((undone.forward() - before.forward()).length() < 1.0e-6, "undo restores the camera aim");
    assert_eq!(undone.focus(), before_focus, "undo restores the focus distance");
}

#[test]
fn the_workspace_settings_reach_every_open_tab() {
    // The backend is the tab's, so a settings change is applied to every tab and not only to the one
    // in front: a scene that comes forward is already able to send (J24).
    let (mut harness, _panel) = chat_fixture("frame-chat-tabs-settings");
    harness.app.new_tab().expect("a second scene");
    harness.settle();
    assert_eq!(harness.app.tabs.iter().count(), 2, "two scenes are open");
    assert!(
        harness.app.tabs.iter().all(|(_, document)| !document.chat.asks_an_endpoint()),
        "no model is configured yet"
    );

    harness.app.settings.assistant.endpoint = "https://example.invalid/v1".to_owned();
    harness.app.settings.assistant.model = "a-model".to_owned();
    harness.frame();
    assert!(
        harness.app.tabs.iter().all(|(_, document)| document.chat.asks_an_endpoint()),
        "every open tab took the endpoint, not only the one in front"
    );
}

#[test]
fn the_panel_draws_the_conversation_of_the_tab_in_front() {
    // One window over the workspace, one transcript: what it says is the front scene's, and every
    // other scene keeps its own words for the moment it comes forward (J24).
    let (mut harness, _panel) = chat_fixture("frame-chat-tabs-panel");
    harness.app.assistant_open = true;
    let first_tab = harness.app.tabs.active_id();
    harness.app.chat_mut().conversation.push(mcp::Speaker::Agent, "the first scene's answer");
    harness.settle();
    assert!(harness.drew("the first scene's answer"), "the panel draws the scene in front");

    harness.app.new_tab().expect("a second scene");
    harness.settle();
    assert!(!harness.drew("the first scene's answer"), "and only that one");

    harness.app.chat_mut().conversation.push(mcp::Speaker::Agent, "the second scene's answer");
    harness.settle();
    assert!(harness.drew("the second scene's answer"), "the second scene's words are drawn now");
    assert!(!harness.drew("the first scene's answer"), "and the first one's are not");

    assert!(harness.app.tabs.activate(first_tab));
    harness.settle();
    assert!(harness.drew("the first scene's answer"), "coming back draws its own transcript again");
    assert!(!harness.drew("the second scene's answer"));
}

/// Writes a minimal valid PNG header and returns its path inside a scratch folder (J38).
fn chat_image_file(name: &str, width: u32, height: u32) -> std::path::PathBuf {
    let folder = testkit::scratch_dir("frame-chat-attach-image");
    let path = folder.join(name);
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(&13u32.to_be_bytes());
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
    std::fs::write(&path, bytes).expect("the scratch PNG is written");
    path
}

#[test]
fn chat_message_actions_copy_retry_show_timestamps_and_open_settings_from_the_model_badge() {
    // J42: messages carry a clock and a copy action, a failed turn is recoverable with Retry, the
    // quick model badge opens Settings › Assistant, and the scroll affordance returns to the newest
    // line — all chat state only, no document edit or undo entry.
    let (mut harness, _panel) = chat_fixture("frame-chat-actions");
    harness.app.assistant_open = true;
    let before = harness.revision();
    harness.app.chat_mut().backend =
        Some(Box::new(mcp::Scripted::with_failure(Vec::new(), mcp::BackendError::new("the provider refused"))));
    harness.app.send_chat("first try".to_owned(), Lang::En);
    drive_turn(&mut harness, 24);
    harness.settle();
    assert!(harness.drawn.iter().any(|line| line.contains("UTC")), "messages carry a timestamp: {:?}", harness.drawn);
    assert!(harness.drew("the provider refused"), "the error block is framed and readable: {:?}", harness.drawn);
    assert!(
        harness
            .app
            .chat()
            .conversation
            .lines()
            .iter()
            .any(|line| { line.speaker == mcp::Speaker::Error && line.text == "the provider refused" }),
        "a backend failure is its own error speaker, not a neutral note"
    );

    let copy = harness.text_rect(Message::AssistantCopyMessage.text(Lang::En)).center();
    harness.click(copy, egui::PointerButton::Primary);
    assert!(
        harness.copied.iter().any(|text| text == "first try"),
        "copy puts the message on the clipboard: {:?}",
        harness.copied
    );

    // Retry resends the last prompt; the next backend answers and the conversation keeps both turns.
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![mcp::Reply::saying("second answer")])));
    harness.settle();
    let retry = harness.face(Message::AssistantRetry.text(Lang::En)).expect("the Retry button is published");
    harness.click(retry, egui::PointerButton::Primary);
    drive_turn(&mut harness, 24);
    harness.settle();
    assert_eq!(harness.app.chat().turns(), 2, "retry ran a second turn");
    assert!(harness.drew("second answer"), "the retried answer is drawn: {:?}", harness.drawn);
    assert_eq!(
        harness.app.chat().conversation.lines().iter().filter(|line| line.speaker == mcp::Speaker::Person).count(),
        2,
        "the retried message is sent again"
    );

    // A long transcript scrolled up shows the jump affordance, and clicking it returns to the end.
    for n in 0..30 {
        harness.app.chat_mut().conversation.push(mcp::Speaker::Agent, format!("long message {n}"));
    }
    harness.settle();
    let point = harness.text_rect("long message 29").center();
    harness.run(vec![
        egui::Event::PointerMoved(point),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 400.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        },
    ]);
    harness.frame();
    assert!(!harness.app.chat().is_at_bottom(), "the transcript scrolled away from the bottom");
    assert!(harness.drew(Message::AssistantJumpLatest.text(Lang::En)), "the jump button appears: {:?}", harness.drawn);
    let jump = harness.face(Message::AssistantJumpLatest.text(Lang::En)).expect("jump button published");
    harness.click(jump, egui::PointerButton::Primary);
    for _ in 0..4 {
        harness.frame();
    }
    assert!(harness.drew("long message 29"), "the newest line is visible after jumping");
    assert!(harness.app.chat().is_at_bottom(), "clicking Latest returns to the bottom");

    let badge = harness.face(Message::AssistantQuickNone.text(Lang::En)).expect("the quick model badge is published");
    harness.click(badge, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.settings_open, "the badge opens Settings");
    assert_eq!(harness.app.settings_section, ui::settings::SettingsSection::Assistant);
    assert_eq!(harness.revision(), before, "chat convenience actions write no document");
    harness.app.tabs.active_mut().session.undo().expect("the fixture creation is still the only entry");
}

/// A finding fixture for the findings-panel tests: 100 repeated errors, 20 warnings in two codes
/// and 3 info findings, all naming the real panel plus a distinct second node.
fn findings_fixture(panel: Id) -> Vec<engine::Finding> {
    let mut findings = Vec::new();
    for _ in 0..100 {
        findings.push(engine::Finding {
            code: engine::Code::ConnectionLost,
            severity: engine::Severity::Error,
            nodes: vec![panel, Id::new(999).expect("id")],
            message: Message::FindingConnectionLost,
            args: vec!["7".to_owned(), "8".to_owned()],
            suggested_commands: Vec::new(),
        });
    }
    for n in 0..15 {
        findings.push(engine::Finding {
            code: engine::Code::ShelfFit,
            severity: engine::Severity::Warning,
            nodes: vec![panel, Id::new(1_000 + n).expect("id")],
            message: Message::FindingShelfWide,
            args: vec!["Shelf".to_owned(), "1".to_owned(), "600".to_owned()],
            suggested_commands: Vec::new(),
        });
    }
    for n in 0..5 {
        findings.push(engine::Finding {
            code: engine::Code::EdgeBand,
            severity: engine::Severity::Warning,
            nodes: vec![panel, Id::new(2_000 + n).expect("id")],
            message: Message::FindingEdgeMissing,
            args: vec!["Panel".to_owned(), "1".to_owned()],
            suggested_commands: Vec::new(),
        });
    }
    for n in 0..3 {
        findings.push(engine::Finding {
            code: engine::Code::CoplanarFaces,
            severity: engine::Severity::Info,
            nodes: vec![panel, Id::new(3_000 + n).expect("id")],
            message: Message::FindingCoplanarFaces,
            args: vec!["A".to_owned(), "B".to_owned(), "0".to_owned(), "1".to_owned()],
            suggested_commands: Vec::new(),
        });
    }
    findings
}

/// The middle of the first drawn text containing `fragment`.
fn drawn_containing(harness: &Harness, fragment: &str) -> egui::Pos2 {
    harness
        .drawn_rects
        .iter()
        .find(|(_, text)| text.contains(fragment))
        .map(|(rect, _)| rect.center())
        .unwrap_or_else(|| panic!("the frame drew no text containing `{fragment}`: {:?}", harness.drawn))
}

#[test]
fn chat_findings_are_hidden_by_default_behind_a_severity_counted_header_button() {
    // U243: the footer list is gone; the header button carries severity counts and opens a bounded
    // scrollable panel. The panel groups and filters 123 findings, aggregates 100 connection_lost
    // rows into one expandable "100 connections" row, and a row click selects/reveals/highlights
    // the real node with no document change. Close and Escape close the panel before the chat.
    let (mut harness, panel) = chat_fixture("frame-chat-findings-panel");
    harness.app.assistant_open = true;
    let before = harness.revision();
    let revision = before.get();
    harness.app.chat_mut().set_findings_for_test(findings_fixture(panel), revision);
    harness.settle();

    assert!(!harness.app.chat().findings_open(), "the findings panel starts hidden");
    assert!(!harness.drew(Message::AssistantFindingsTitle.text(Lang::En)), "no findings panel is drawn yet");
    assert!(!harness.drew("Joint 7 names panel 8"), "and no finding row is in the footer");
    let button = harness.app.chat().findings_button_text(Lang::En);
    assert!(
        button.contains("123") && button.contains("100E") && button.contains("20W") && button.contains("3I"),
        "{button}"
    );
    assert!(harness.drew(&button), "the header button shows the severity counts: {:?}", harness.drawn);

    harness.click(drawn_point(&harness, &button), egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.chat().findings_open(), "the header button opens the findings panel");
    assert!(harness.drew(&Message::AssistantFindingsTitle.with(Lang::En, ["123"])), "the panel names its total");
    assert!(harness.drew("Error · 100"), "the severity groups name their counts");
    assert!(harness.drew("connection_lost · 100 connections"), "100 repeated findings are one aggregate row");
    let scroll = harness.app.chat().findings_scroll_rect().expect("the list has a scroll rectangle");
    let panel_rect = harness.app.chat().findings_panel_rect().expect("the panel has a rectangle");
    assert!(scroll.height() <= 152.0, "the list is bounded and scrolls: {scroll:?}");
    assert!(panel_rect.height() <= 280.0, "the whole panel leaves the chat readable: {panel_rect:?}");
    assert!(harness.app.chat().last_field_rect().is_some_and(|rect| rect.height() > 0.0), "the input stays drawn");
    assert!(
        harness.drew(Message::AssistantInputHint.text(Lang::En)),
        "and its hint stays readable: {:?}",
        harness.drawn
    );

    // Severity and rule-code filters both narrow the list and keep their counts.
    harness.click(drawn_point(&harness, "Warning (20)"), egui::PointerButton::Primary);
    harness.settle();
    assert!(
        harness.drew("Shelf is 1 mm wider than its 600 mm opening"),
        "warning rows are listed: {:?}",
        harness.drawn
    );
    assert!(!harness.drew("Error · 100"), "the error group is filtered out");
    harness.click(drawn_point(&harness, "edge_band (5)"), egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.drew("Panel has no banding on the visible edge 1"), "the chosen rule code is listed");
    assert!(!harness.drew("Shelf is 1 mm wider than its 600 mm opening"), "the other rule code is filtered out");
    assert!(harness.drew("Warning · 5"), "the visible severity count follows the filter");
    harness.click(drawn_point(&harness, "All (123)"), egui::PointerButton::Primary);
    harness.settle();
    harness
        .click(drawn_point(&harness, Message::AssistantFindingsRuleAll.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();

    // The aggregate row starts collapsed; clicking it expands the children and selects the node.
    assert!(!harness.drew("Joint 7 names panel 8"), "children stay hidden until the aggregate row expands");
    harness.app.shell.panels.scene.visible = false;
    harness.app.shell.panels.scene.expanded = false;
    harness.settle();
    harness.click(drawn_containing(&harness, "connection_lost · 100 connections"), egui::PointerButton::Primary);
    harness.settle();
    assert!(
        harness.drew("Joint 7 names panel 8"),
        "clicking the aggregate row expands its children: {:?}",
        harness.drawn
    );
    assert_eq!(harness.selected(), vec![panel], "clicking the row selects the existing node");
    assert!(harness.highlighted().contains(&panel), "the node is highlighted in the viewport");
    assert!(
        harness.app.shell.panels.scene.visible && harness.app.shell.panels.scene.expanded,
        "the scene tree is shown and unfolded to reveal the node"
    );

    // Close button closes the panel; Escape closes the panel before the chat window.
    harness.click(drawn_point(&harness, Message::Close.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    assert!(!harness.app.chat().findings_open(), "Close hides the findings panel");
    assert!(harness.app.assistant_open, "the chat stays open");
    harness.click(drawn_point(&harness, &button), egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.chat().findings_open());
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!harness.app.chat().findings_open(), "Escape closes the findings panel");
    assert!(harness.app.assistant_open, "and not the chat on the first press");
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!harness.app.assistant_open, "the second Escape closes the chat");
    assert_eq!(harness.revision(), before, "opening, filtering, selecting and closing findings wrote nothing");
}

#[test]
fn chat_findings_empty_state_and_suggested_fix_confirm_in_plan_and_build() {
    // U243: no findings says so; a suggested fix never auto-writes, Plan runs it as a dry run and
    // Build applies it only after the confirmation click as one undo entry.
    let (mut harness, panel) = chat_fixture("frame-chat-findings-fix");
    harness.app.assistant_open = true;
    let before = harness.revision();
    harness.app.chat_mut().set_findings_for_test(Vec::new(), before.get());
    harness.settle();
    let button = harness.app.chat().findings_button_text(Lang::En);
    harness.click(drawn_point(&harness, &button), egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.drew(Message::AssistantFindingsNone.text(Lang::En)), "the empty state is a sentence");

    let fix = engine::Finding {
        code: engine::Code::ShelfFit,
        severity: engine::Severity::Warning,
        nodes: vec![panel],
        message: Message::FindingShelfWide,
        args: vec!["Shelf".to_owned(), "1".to_owned(), "600".to_owned()],
        suggested_commands: vec![engine::SuggestedCommand {
            command: "node.rename".to_owned(),
            params: serde_json::json!({"node": panel.get(), "name": "Fixed"}),
        }],
    };
    harness.app.chat_mut().set_findings_for_test(vec![fix], before.get());
    harness.settle();
    let button = harness.app.chat().findings_button_text(Lang::En);
    harness.click(drawn_point(&harness, &button), egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.drew("Commands: node.rename"), "the suggested command is readable text");
    harness.click(
        drawn_point(&harness, Message::AssistantFindingsSuggestFix.text(Lang::En)),
        egui::PointerButton::Primary,
    );
    harness.settle();
    assert!(
        harness.drew(&Message::AssistantFindingsFixPlan.with(Lang::En, ["1"])),
        "Plan shows the confirmation and says nothing is written: {:?}",
        harness.drawn
    );
    assert_eq!(harness.revision(), before, "Suggest fix alone writes nothing");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"), "and the panel keeps its name");
    harness.click(
        drawn_point(&harness, Message::AssistantFindingsFixConfirmPlan.text(Lang::En)),
        egui::PointerButton::Primary,
    );
    harness.settle();
    assert_eq!(harness.revision(), before, "the confirmed Plan is a dry run");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"));
    assert!(
        harness
            .app
            .chat()
            .conversation
            .lines()
            .iter()
            .any(|line| line.text.starts_with("Plan:") && line.text.contains("Nothing is written")),
        "the plan report lands in the conversation: {:?}",
        harness.app.chat().conversation.lines()
    );

    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.settle();
    harness.click(
        drawn_point(&harness, Message::AssistantFindingsSuggestFix.text(Lang::En)),
        egui::PointerButton::Primary,
    );
    harness.settle();
    assert!(
        harness.drew(&Message::AssistantFindingsFixBuild.with(Lang::En, ["1"])),
        "Build asks for confirmation as one undo entry: {:?}",
        harness.drawn
    );
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"), "still nothing written before confirm");
    harness.click(
        drawn_point(&harness, Message::AssistantFindingsFixConfirmBuild.text(Lang::En)),
        egui::PointerButton::Primary,
    );
    harness.settle();
    assert_ne!(harness.revision(), before, "the confirmed Build applies the fix");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Fixed"), "the command did its work");
    assert!(
        harness.app.chat().conversation.lines().iter().any(|line| line.text.contains("as one undo entry")),
        "the landed report names the one undo entry"
    );
    harness.app.tabs.active_mut().session.undo().expect("the fix is one undo entry");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"), "one undo takes the fix back");
}

#[test]
fn the_chat_input_is_multiline_grows_bounded_and_sends_on_enter_but_not_shift_enter() {
    // J41: Shift+Enter adds a line, plain Enter sends, the draft survives a running turn, and the
    // auto-growing field stops at its row cap instead of pushing the panel off screen.
    let (mut harness, _panel) = chat_fixture("frame-chat-multiline");
    harness.app.chat_mut().backend =
        Some(Box::new(mcp::Scripted::new(vec![mcp::Reply::saying("ok"), mcp::Reply::saying("still ok")])));
    harness.press(egui::Key::J, egui::Modifiers::CTRL);
    assert!(harness.app.assistant_open && harness.ctx.text_edit_focused());
    assert!(harness.drew(Message::AssistantInputHint.text(Lang::En)), "the keyboard hint is visible");

    harness.run(vec![egui::Event::Text("first".to_owned())]);
    harness.press(egui::Key::Enter, egui::Modifiers::SHIFT);
    harness.run(vec![egui::Event::Text("second".to_owned())]);
    assert_eq!(harness.app.chat().input, "first\nsecond", "Shift+Enter adds a line without sending");
    assert!(!harness.app.chat().is_busy());

    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    drive_turn(&mut harness, 24);
    assert_eq!(
        harness.app.chat().conversation.lines().first().map(|line| line.text.as_str()),
        Some("first\nsecond"),
        "plain Enter sent the multi-line message and kept its line break"
    );

    let many = (0..12).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
    harness.app.chat_mut().input = many;
    harness.settle();
    let field = harness.app.chat().last_field_rect().expect("the multiline field has a rectangle");
    assert!(field.height() > 30.0, "the field grew for several lines: {field:?}");
    assert!(field.height() < 260.0, "the field is capped and scrolls inside: {field:?}");
    assert!(harness.drew("line 0"), "the draft is drawn: {:?}", harness.drawn);

    // While a turn runs the draft stays in the field.
    harness.app.chat_mut().backend = Some(Box::new(Silent));
    harness.app.chat_mut().input = "next draft".to_owned();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(harness.app.chat().is_busy());
    harness.run(vec![egui::Event::Text(" in progress".to_owned())]);
    assert_eq!(harness.app.chat().input, " in progress", "the field stays typable while the turn runs");
}

#[test]
fn chat_input_stays_pinned_visible_with_long_aux_content_and_both_languages() {
    // U247: a long checklist, consent card and attachment chips stay inside a bounded scrolling
    // auxiliary block; the framed input zone keeps its place at the bottom and inside the panel in
    // English and Russian at 420x520 and at a smaller resized window.
    let id = egui::Id::unique("assistant_panel");
    for (lang, settings_lang) in
        [(Lang::En, ui::settings::Language::English), (Lang::Ru, ui::settings::Language::Russian)]
    {
        let (mut harness, _panel) =
            chat_fixture(if lang == Lang::En { "frame-chat-input-aux-en" } else { "frame-chat-input-aux-ru" });
        harness.app.settings.appearance.language = settings_lang;
        harness.app.assistant_open = true;
        harness.settle();
        let panel0 = harness.ctx.memory(|memory| memory.area_rect(id)).expect("the assistant panel drew");
        let zone0 = harness.app.chat().last_input_zone_rect().expect("the input zone drew");
        let field0 = harness.app.chat().last_field_rect().expect("the field drew");
        assert!(field0.height() >= 55.0, "{lang:?}: the field opens tall enough: {field0:?}");
        assert!(panel0.contains_rect(zone0), "{lang:?}: the input zone sits inside the panel");

        harness.app.chat_mut().set_checklist_for_test(
            (0..30).map(|n| format!("checklist step {n} with a longer instruction for the shelf")).collect(),
        );
        harness.app.chat_mut().request_consent("https://example.invalid/v1".to_owned());
        for n in 0..mcp::MAX_ATTACHMENTS {
            let path = chat_image_file(&format!("long-{lang:?}-{n}.png"), 32, 24);
            harness.app.attach_chat_path(&path);
        }
        harness.settle();
        let panel = harness.ctx.memory(|memory| memory.area_rect(id)).expect("the assistant panel drew");
        let zone = harness.app.chat().last_input_zone_rect().expect("the input zone drew");
        let field = harness.app.chat().last_field_rect().expect("the field drew");
        assert!((panel.width() - panel0.width()).abs() < 0.5, "{lang:?}: the panel did not widen for aux content");
        assert!((panel.height() - panel0.height()).abs() < 0.5, "{lang:?}: the panel did not grow for aux content");
        assert_eq!(zone.top(), zone0.top(), "{lang:?}: the input zone did not move for aux content");
        assert_eq!(field.top(), field0.top(), "{lang:?}: the field was not squeezed by aux content");
        assert!(panel.contains_rect(zone), "{lang:?}: the input zone stays inside the panel: {zone:?} {panel:?}");
        assert!(panel.contains_rect(field) && field.height() >= 55.0, "{lang:?}: the field stays visible: {field:?}");
        for text in [
            Message::AssistantInputHint.text(lang),
            Message::AssistantSend.text(lang),
            Message::AssistantCopy.text(lang),
        ] {
            assert!(harness.drew(text), "{lang:?}: the input row draws `{text}`: {:?}", harness.drawn);
        }
        assert!(
            harness.face(Message::AssistantAttach.text(lang)).is_some(),
            "{lang:?}: the attach button is published"
        );

        // Shrink the assistant window by its bottom-right corner and verify the same field stays
        // inside the smaller panel with the long aux block still present.
        let corner = egui::pos2(panel.right() - 2.0, panel.bottom() - 2.0);
        harness.drag(corner, egui::vec2(-60.0, -100.0), egui::PointerButton::Primary);
        let small = harness.ctx.memory(|memory| memory.area_rect(id)).expect("the assistant panel drew");
        assert!(
            small.width() < panel.width() - 30.0 && small.height() < panel.height() - 60.0,
            "{lang:?}: the panel shrank: {panel:?} -> {small:?}"
        );
        let small_zone = harness.app.chat().last_input_zone_rect().expect("the input zone drew");
        let small_field = harness.app.chat().last_field_rect().expect("the field drew");
        assert!(small.contains_rect(small_zone), "{lang:?}: the zone stays inside the smaller panel: {small_zone:?}");
        assert!(
            small.contains_rect(small_field) && small_field.height() >= 55.0,
            "{lang:?}: the field stays visible at the smaller size: {small_field:?} in {small:?}"
        );
        assert!(
            harness.drew(Message::AssistantInputHint.text(lang)),
            "{lang:?}: the hint stays readable at the smaller size: {:?}",
            harness.drawn
        );
    }
}

#[test]
fn chat_input_resize_handle_drags_clamps_persists_and_coexists_with_auto_growth() {
    // U247: the handle on the top edge of the input zone grows and shrinks the field, remembers
    // the chosen height across frames, clamps to 60–320 pt, never fights the 12-row auto-growth,
    // leaves the document and undo history untouched and the field can still take focus.
    let (mut harness, _panel) = chat_fixture("frame-chat-input-resize");
    harness.app.assistant_open = true;
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(Vec::new())));
    harness.settle();
    let before = harness.revision();
    let handle = harness.app.chat().last_input_handle_rect().expect("the resize handle drew");
    assert!(handle.width() > 200.0 && handle.height() >= 10.0, "the handle is grabbable: {handle:?}");
    let field0 = harness.app.chat().last_field_rect().expect("the field drew");
    let zone0 = harness.app.chat().last_input_zone_rect().expect("the input zone drew");
    harness.hover(handle.center());
    assert_eq!(harness.cursor, egui::CursorIcon::ResizeVertical, "the handle asks for the vertical resize cursor");

    // Pull the top edge up 60 pt: the view-state height grows and the field with it.
    harness.drag(handle.center(), egui::vec2(0.0, -60.0), egui::PointerButton::Primary);
    let chosen = harness.app.chat().input_height();
    assert!((chosen - 144.0).abs() <= 2.0, "the drag stored the new height: {chosen}");
    let field1 = harness.app.chat().last_field_rect().expect("the field drew");
    let zone1 = harness.app.chat().last_input_zone_rect().expect("the input zone drew");
    assert!(field1.height() > field0.height() + 40.0, "the field grew with the drag: {field0:?} -> {field1:?}");
    assert!(zone1.top() < zone0.top() - 40.0, "the input zone's top edge moved up: {zone0:?} -> {zone1:?}");
    for _ in 0..6 {
        harness.frame();
        assert!((harness.app.chat().input_height() - chosen).abs() < 0.01, "the chosen height persists");
        let field = harness.app.chat().last_field_rect().expect("the field drew");
        assert!((field.height() - field1.height()).abs() < 0.5, "the field keeps its height between frames");
    }

    // Tapping 12 lines grows past the chosen floor; dragging the handle down while the draft is
    // long stores the minimum but the auto-height still keeps every line readable.
    let many = (0..12).map(|n| format!("draft line {n}")).collect::<Vec<_>>().join("\n");
    harness.app.chat_mut().input = many;
    harness.settle();
    let tall = harness.app.chat().last_field_rect().expect("the field drew");
    assert!(tall.height() > chosen + 20.0, "the field auto-grows over the chosen height: {tall:?}");
    assert!(tall.height() <= 260.0, "the auto-growth stays bounded: {tall:?}");
    let handle = harness.app.chat().last_input_handle_rect().expect("the resize handle drew");
    harness.drag(handle.center(), egui::vec2(0.0, 180.0), egui::PointerButton::Primary);
    assert!((harness.app.chat().input_height() - 60.0).abs() <= 2.0, "the handle clamps at the minimum");
    let auto_field = harness.app.chat().last_field_rect().expect("the field drew");
    assert!(auto_field.height() > 150.0, "auto-growth still wins over the minimum floor: {auto_field:?}");

    // Clearing the draft returns the field to the stored minimum, then dragging past the ceiling
    // clamps to 320 pt (making the window taller first so the whole height fits the budget).
    harness.app.chat_mut().input.clear();
    harness.settle();
    let small = harness.app.chat().last_field_rect().expect("the field drew");
    assert!((small.height() - 60.0).abs() <= 3.0, "the cleared field takes the stored 60 pt floor: {small:?}");
    let id = egui::Id::unique("assistant_panel");
    let panel = harness.ctx.memory(|memory| memory.area_rect(id)).expect("the assistant panel drew");
    let bottom = egui::pos2(panel.center().x, panel.bottom() - 2.0);
    harness.drag(bottom, egui::vec2(0.0, 150.0), egui::PointerButton::Primary);
    let handle = harness.app.chat().last_input_handle_rect().expect("the resize handle drew");
    harness.drag(handle.center(), egui::vec2(0.0, -500.0), egui::PointerButton::Primary);
    assert!((harness.app.chat().input_height() - 320.0).abs() <= 2.0, "the handle clamps at the maximum");
    let largest = harness.app.chat().last_field_rect().expect("the field drew");
    assert!((largest.height() - 320.0).abs() <= 3.0, "the tallest field draws at 320 pt: {largest:?}");

    // The field keeps keyboard focus by click and typing still edits the draft, not the document.
    harness.click(largest.center(), egui::PointerButton::Primary);
    assert!(harness.ctx.text_edit_focused(), "a click in the field takes focus");
    harness.run(vec![egui::Event::Text("hi".to_owned())]);
    assert_eq!(harness.app.chat().input, "hi", "typing reaches the focused field");
    assert_eq!(harness.revision(), before, "resizing, clearing and focusing wrote no document");
    harness.app.tabs.active_mut().session.undo().expect("the fixture creation is still the only entry");
    assert!(panel_name(&harness, _panel).is_none(), "the resize controls left no undo entry");
}

#[test]
fn chat_blocks_have_role_captions_visible_gaps_compact_tools_and_no_document_change() {
    // U247: Person, Agent, Tool and Note blocks carry their own role caption, keep a readable gap
    // between blocks and draw tool calls compact and secondary without touching the document.
    let (mut harness, panel) = chat_fixture("frame-chat-blocks");
    harness.app.assistant_open = true;
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(Vec::new())));
    harness.settle();
    let id = egui::Id::unique("assistant_panel");
    let opened = harness.ctx.memory(|memory| memory.area_rect(id)).expect("the assistant panel drew");
    let bottom = egui::pos2(opened.center().x, opened.bottom() - 2.0);
    harness.drag(bottom, egui::vec2(0.0, 100.0), egui::PointerButton::Primary);
    let before = harness.revision();
    {
        let chat = harness.app.chat_mut();
        chat.conversation.push(mcp::Speaker::Person, "person body");
        chat.conversation.push(mcp::Speaker::Agent, "agent body");
        chat.conversation.push(mcp::Speaker::Tool, "tool body");
        chat.conversation.push(mcp::Speaker::Note, "note body");
    }
    harness.settle();
    let window = harness.ctx.memory(|memory| memory.area_rect(id)).expect("the assistant panel drew");
    let rect_of = |text: &str| {
        harness
            .drawn_rects
            .iter()
            .find(|(rect, drawn)| window.contains_rect(*rect) && drawn == text)
            .map(|(rect, _)| *rect)
            .unwrap_or_else(|| panic!("the panel drew no `{text}`: {:?}", harness.drawn))
    };
    let person_role = rect_of(Message::AssistantYou.text(Lang::En));
    let person_body = rect_of("person body");
    let agent_role = rect_of(Message::AssistantAgent.text(Lang::En));
    let agent_body = rect_of("agent body");
    let tool_role = rect_of(Message::AssistantTool.text(Lang::En));
    let tool_body = rect_of("tool body");
    let note_role = rect_of(Message::AssistantNote.text(Lang::En));
    let note_body = rect_of("note body");
    assert!(person_body.top() > person_role.top(), "the role caption sits above its body");
    assert!(
        agent_role.top() - person_body.bottom() >= 16.0,
        "an 8–12 pt gap plus padding separates blocks: person body {person_body:?}, agent role {agent_role:?}"
    );
    assert!(
        tool_role.top() - agent_body.bottom() >= 16.0,
        "agent and tool blocks are visibly separated: {agent_body:?}, {tool_role:?}"
    );
    assert!(
        note_role.top() - tool_body.bottom() >= 16.0,
        "tool and note blocks are visibly separated: {tool_body:?}, {note_role:?}"
    );
    assert!(
        tool_body.height() < person_body.height(),
        "tool calls are compact secondary type: tool {tool_body:?}, person {person_body:?}"
    );
    assert!(note_body.height() >= tool_body.height(), "notes stay readable beside compact tools");
    assert_eq!(harness.revision(), before, "drawing the conversation wrote no document");
    harness.app.tabs.active_mut().session.undo().expect("the fixture creation is the only entry");
    assert!(panel_name(&harness, panel).is_none(), "the conversation blocks left no undo entry");
}

#[test]
fn assistant_reasoning_is_a_collapsible_block_separate_from_the_answer() {
    // J40: reasoning streams into its own block, collapsed by default, toggled per turn; the answer
    // stays separate and the document is untouched.
    let (mut harness, panel) = chat_fixture("frame-chat-reasoning");
    harness.app.assistant_open = true;
    let before = harness.revision();
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![mcp::Reply::with_reasoning(
        "The shelf fits.",
        "Measured the opening first.",
    )])));
    harness.app.send_chat("does the shelf fit?".to_owned(), Lang::En);
    drive_turn(&mut harness, 24);
    harness.settle();
    assert!(harness.drew("The shelf fits."), "the answer is drawn: {:?}", harness.drawn);
    assert!(harness.drew("Thinking"), "the reasoning block has its toggle: {:?}", harness.drawn);
    assert!(!harness.drew("Measured the opening first."), "reasoning starts collapsed");
    let toggle = harness.text_rect(&format!("▸ {}", Message::AssistantReasoning.text(Lang::En))).center();
    harness.click(toggle, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.drew("Measured the opening first."), "the toggle opens the reasoning block");
    assert!(harness.drew(&format!("▾ {}", Message::AssistantReasoning.text(Lang::En))));
    let collapse = harness.text_rect(&format!("▾ {}", Message::AssistantReasoning.text(Lang::En))).center();
    harness.click(collapse, egui::PointerButton::Primary);
    harness.settle();
    assert!(!harness.drew("Measured the opening first."), "the toggle closes it again");
    assert_eq!(harness.revision(), before, "reasoning display writes no document");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"));
    harness.app.tabs.active_mut().session.undo().expect("the fixture creation is the only entry");
    assert!(panel_name(&harness, panel).is_none(), "reasoning left no undo entry");
}

/// A streamed reasoning reply carrying the text so far (U246).
fn reasoning_chunk(lines: usize) -> mcp::Reply {
    let reasoning = (0..lines)
        .map(|n| format!("reasoning line {n}: checking the shelf opening and door gap"))
        .collect::<Vec<_>>()
        .join("\n");
    mcp::Reply { reasoning, more: true, ..Default::default() }
}

/// Waits, bounded, until the streamed reasoning block has drawn its first text (U246).
fn wait_for_reasoning(harness: &mut Harness) {
    for _ in 0..16 {
        harness.frame();
        if harness.app.chat().conversation.lines().iter().any(|line| line.speaker == mcp::Speaker::Reasoning)
            && harness.drew(&format!("▸ {}", Message::AssistantReasoning.text(Lang::En)))
        {
            return;
        }
    }
    panic!("the streamed reasoning block never appeared: {:?}", harness.drawn);
}

/// Waits, bounded, until the inner reasoning scroll offset stops changing (U246).
fn settle_reasoning_scroll(harness: &mut Harness) -> f32 {
    let mut previous = harness.app.chat().reasoning_scroll_offset();
    let mut stable = 0;
    for _ in 0..24 {
        harness.frame();
        let current = harness.app.chat().reasoning_scroll_offset();
        if (current - previous).abs() < 0.01 {
            stable += 1;
            if stable >= 3 {
                return current;
            }
        } else {
            stable = 0;
        }
        previous = current;
    }
    previous
}

#[test]
fn streaming_reasoning_leaves_chat_and_inner_offsets_put_while_reading_above() {
    // U246: a long streaming reasoning block is bounded, has its own non-following scroll area,
    // and neither the chat nor the reasoning body moves while the person reads above. Jump latest
    // returns the chat to the bottom and resumes follow.
    let (mut harness, _panel) = chat_fixture("frame-chat-reasoning-scroll");
    harness.app.assistant_open = true;
    let before = harness.revision();
    for n in 0..30 {
        harness.app.chat_mut().conversation.push(mcp::Speaker::Agent, format!("history line {n}"));
    }
    let mut script = Vec::new();
    for n in 0..80 {
        script.push(reasoning_chunk(80 + n * 3));
    }
    script.push(mcp::Reply::with_reasoning("The shelf fits.", "Checked the opening and the door."));
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(script)));
    harness.app.send_chat("does the shelf fit?".to_owned(), Lang::En);
    wait_for_reasoning(&mut harness);
    assert!(harness.app.chat().is_busy(), "the reasoning stream is still running");

    // Expand while the turn is in flight; the block is capped to its bounded inner viewport.
    let toggle = harness.text_rect(&format!("▸ {}", Message::AssistantReasoning.text(Lang::En))).center();
    harness.click(toggle, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.drew("reasoning line 0:"), "the reasoning body is expanded during the stream");
    let inner = harness.app.chat().reasoning_scroll_rect().expect("the reasoning body has a scroll viewport");
    assert!(inner.height() <= super::chat::REASONING_MAX_HEIGHT + 0.5, "bounded reasoning height: {inner:?}");
    assert!(harness.drew(&format!("▾ {}", Message::AssistantReasoning.text(Lang::En))));
    assert!(harness.app.chat().is_busy(), "still streaming after expanding");

    // Scroll the inner reasoning body down to a middle offset, then let chunks keep arriving:
    // the offset must stay put instead of following the growing tail.
    let point = inner.center();
    harness.run(vec![
        egui::Event::PointerMoved(point),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -90.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        },
    ]);
    let inner_offset = settle_reasoning_scroll(&mut harness);
    assert!(inner_offset > 0.0, "the reasoning body scrolled down: {inner_offset}");
    let header_toggle = harness.text_rect(&format!("▾ {}", Message::AssistantReasoning.text(Lang::En))).center();
    let header_copy = harness
        .drawn_rects
        .iter()
        .filter(|(_, text)| text == Message::AssistantCopyMessage.text(Lang::En))
        .map(|(rect, _)| rect.center())
        .min_by(|a, b| (a.y - header_toggle.y).abs().total_cmp(&(b.y - header_toggle.y).abs()))
        .expect("the reasoning header keeps its copy action");
    assert!((header_copy.y - header_toggle.y).abs() < 20.0, "copy stays in the pinned header");
    for _ in 0..6 {
        harness.frame();
        let current = harness.app.chat().reasoning_scroll_offset();
        assert!((current - inner_offset).abs() < 0.5, "streaming moved the inner offset: {inner_offset} -> {current}");
    }
    assert!(harness.drew(&format!("▾ {}", Message::AssistantReasoning.text(Lang::En))), "the header stays visible");
    assert!(harness.app.chat().is_busy(), "the stream still runs after the offset checks");

    // Scroll the whole chat up over the reasoning header (outside the inner body) and keep streaming:
    // follow pauses and new chunks do not pull the transcript back to the bottom.
    harness.run(vec![
        egui::Event::PointerMoved(header_toggle),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 400.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        },
    ]);
    harness.frame();
    assert!(!harness.app.chat().is_at_bottom(), "the chat scrolled away from the bottom");
    let mut outer_offset = harness.app.chat().scroll_offset();
    let mut stable = 0;
    for _ in 0..24 {
        harness.frame();
        let current = harness.app.chat().scroll_offset();
        if (current - outer_offset).abs() < 0.01 {
            stable += 1;
            if stable >= 3 {
                break;
            }
        } else {
            stable = 0;
        }
        outer_offset = current;
    }
    outer_offset = harness.app.chat().scroll_offset();
    assert!(!harness.app.chat().is_at_bottom(), "the chat stayed away from the bottom while settling");
    for _ in 0..6 {
        harness.frame();
        let current = harness.app.chat().scroll_offset();
        assert!((current - outer_offset).abs() < 0.5, "new chunks moved the chat offset: {outer_offset} -> {current}");
        assert!(!harness.app.chat().is_at_bottom(), "follow stays paused while the person reads above");
    }
    assert!(harness.drew(Message::AssistantJumpLatest.text(Lang::En)), "Jump latest is offered");

    let jump = harness.face(Message::AssistantJumpLatest.text(Lang::En)).expect("Jump latest is published");
    harness.click(jump, egui::PointerButton::Primary);
    for _ in 0..4 {
        harness.frame();
    }
    assert!(harness.app.chat().is_at_bottom(), "Jump latest returns the chat to the bottom");
    assert!(!harness.drew(Message::AssistantJumpLatest.text(Lang::En)), "the jump affordance hides at bottom");
    assert_eq!(harness.revision(), before, "scrolling and jumping write no document");
}

#[test]
fn reasoning_block_collapses_and_expands_during_streaming() {
    // U246: the header with Collapse/Expand and Copy stays pinned and usable while reasoning
    // streams; collapsing hides the bounded body and expanding brings it back mid-turn.
    let (mut harness, _panel) = chat_fixture("frame-chat-reasoning-toggle");
    harness.app.assistant_open = true;
    let before = harness.revision();
    let mut script = Vec::new();
    for n in 0..80 {
        script.push(reasoning_chunk(40 + n * 2));
    }
    script.push(mcp::Reply::with_reasoning("Done.", "All checked."));
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(script)));
    harness.app.send_chat("check it".to_owned(), Lang::En);
    wait_for_reasoning(&mut harness);
    assert!(harness.app.chat().is_busy());

    let expand = harness.text_rect(&format!("▸ {}", Message::AssistantReasoning.text(Lang::En))).center();
    harness.click(expand, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.chat().is_busy(), "still streaming after expanding");
    assert!(harness.drew("reasoning line 0:"), "expanded during streaming");
    let inner = harness.app.chat().reasoning_scroll_rect().expect("bounded inner viewport");
    assert!(inner.height() <= super::chat::REASONING_MAX_HEIGHT + 0.5, "bounded height: {inner:?}");

    let collapse = harness.text_rect(&format!("▾ {}", Message::AssistantReasoning.text(Lang::En))).center();
    harness.click(collapse, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.chat().is_busy(), "still streaming after collapsing");
    assert!(!harness.drew("reasoning line 0:"), "collapsed hides the reasoning body");
    assert!(harness.app.chat().reasoning_scroll_rect().is_none(), "no inner viewport is drawn collapsed");

    let expand_again = harness.text_rect(&format!("▸ {}", Message::AssistantReasoning.text(Lang::En))).center();
    harness.click(expand_again, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.chat().is_busy(), "still streaming after expanding again");
    assert!(harness.drew("reasoning line 0:"), "re-expanded during the same stream");
    assert!(harness.app.chat().reasoning_scroll_rect().is_some_and(|rect| rect.height() <= 200.5));

    // The reasoning header's own Copy action works mid-stream and copies its reasoning text.
    let toggle_y = harness.text_rect(&format!("▾ {}", Message::AssistantReasoning.text(Lang::En))).center().y;
    let reasoning_copy = harness
        .drawn_rects
        .iter()
        .filter(|(_, text)| text == Message::AssistantCopyMessage.text(Lang::En))
        .min_by(|(a, _), (b, _)| (a.center().y - toggle_y).abs().total_cmp(&(b.center().y - toggle_y).abs()))
        .map(|(rect, _)| rect.center())
        .expect("a copy button on the reasoning header row");
    harness.click(reasoning_copy, egui::PointerButton::Primary);
    assert!(
        harness.copied.iter().any(|text| text.starts_with("reasoning line 0:")),
        "Copy on the pinned reasoning header copies the reasoning: {:?}",
        harness.copied
    );
    assert_eq!(harness.revision(), before, "reasoning controls write no document");
}

#[test]
fn the_chat_header_opens_session_info_and_clears_the_chat_safely() {
    // J39: a turn with reported usage accumulates it; the info button opens the session panel and
    // the clear button starts a fresh session without touching the document or settings.
    let (mut harness, panel) = chat_fixture("frame-chat-session-info");
    harness.app.assistant_open = true;
    let before = harness.revision();
    let mut reply = mcp::Reply::saying("done");
    reply.usage = Some(mcp::Usage {
        prompt_tokens: Some(11),
        completion_tokens: Some(7),
        total_tokens: Some(18),
        cached_tokens: Some(3),
        ..Default::default()
    });
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![reply])));
    harness.app.send_chat("hello".to_owned(), Lang::En);
    drive_turn(&mut harness, 24);
    assert_eq!(harness.app.chat().turns(), 1);
    assert_eq!(harness.app.chat().session_usage().prompt_tokens, Some(11));
    let old_session = harness.app.chat().session_id().to_owned();
    harness.settle();

    let details = assistant_button(&harness, Message::AssistantDetailsExpand);
    harness.click(details, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.drew(Message::AssistantDetails.text(Lang::En)), "the detail panel is open: {:?}", harness.drawn);
    assert!(
        harness.drew("Session tokens: 11 prompt, 7 completion, 18 total, 3 cached"),
        "the panel shows the reported usage: {:?}",
        harness.drawn
    );
    assert!(harness.drew("Session id: "), "and the session id");

    let clear = harness.face(Message::AssistantClear.text(Lang::En)).expect("the clear button is published");
    harness.click(clear, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.chat().conversation.is_empty(), "clearing empties the conversation");
    assert_eq!(harness.app.chat().turns(), 0);
    assert!(harness.app.chat().session_usage().is_empty());
    assert_ne!(harness.app.chat().session_id(), old_session, "a new session id is minted");
    assert_eq!(harness.revision(), before, "clearing the chat writes no document");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"));
    harness.app.tabs.active_mut().session.undo().expect("the fixture creation is still the only entry");
    assert!(panel_name(&harness, panel).is_none(), "clearing the chat left no undo entry");
}

#[test]
fn the_assistant_attaches_a_picked_image_removes_nothing_from_the_document_and_sends_it() {
    // J38: the paperclip button asks the file manager, the answer becomes a removable chip above
    // the field, and sending sends the multimodal message with no document revision or undo entry.
    let (mut harness, panel) = chat_fixture("frame-chat-attach");
    harness.app.assistant_open = true;
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![mcp::Reply::saying("I see it")])));
    let before = harness.revision();
    harness.settle();

    let attach = harness.face(Message::AssistantAttach.text(Lang::En)).expect("the attach button is published");
    harness.click(attach, egui::PointerButton::Primary);
    assert_eq!(harness.app.picker.produced(), 1, "the paperclip asks the file manager once");
    let path = chat_image_file("cabinet.png", 32, 24);
    assert!(harness.app.picker.answer(Some(path.clone())));
    harness.frame();
    harness.settle();
    assert_eq!(harness.app.chat().attachments().len(), 1, "the picked image is an attachment chip");
    assert!(harness.drew("cabinet.png (32 x 24)"), "the chip names the file and its size: {:?}", harness.drawn);
    let remove = harness.text_rect("×").center();
    harness.click(remove, egui::PointerButton::Primary);
    assert!(harness.app.chat().attachments().is_empty(), "the chip's cross removes the attachment");
    harness.app.attach_chat_path(&path);
    harness.settle();

    // Sending with only the attachment is allowed and carries a multimodal content part.
    harness.app.send_chat(String::new(), Lang::En);
    drive_turn(&mut harness, 24);
    assert!(harness.app.chat().attachments().is_empty(), "a sent attachment leaves the input");
    let line = harness.app.chat().conversation.lines().first().expect("the person line");
    assert!(line.text.contains("[images: cabinet.png]"), "the transcript names the attachment: {}", line.text);
    let message = harness.app.chat().conversation.messages().first().expect("the wire message");
    let parts = message["content"].as_array().expect("multimodal content");
    assert_eq!(parts[0]["type"], "image_url");
    assert!(
        parts[0]["image_url"]["url"].as_str().is_some_and(|url| url.starts_with("data:image/png;base64,")),
        "the wire carries the image as a data URL"
    );
    assert_eq!(harness.revision(), before, "attaching and sending a picture writes no document");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"), "the document is untouched");
    harness.app.tabs.active_mut().session.undo().expect("the fixture creation is still the only entry");
    assert!(panel_name(&harness, panel).is_none(), "sending an attachment left no undo entry");
}

#[test]
fn a_bad_attachment_is_a_readable_refusal_and_a_full_list_refuses_the_next_one() {
    // J38: malformed files and a fifth image are refused in sentences the panel shows, and nothing
    // leaks into the document.
    let (mut harness, _panel) = chat_fixture("frame-chat-attach-bad");
    harness.app.assistant_open = true;
    let folder = testkit::scratch_dir("frame-chat-attach-bad-file");
    let bad = folder.join("notes.txt");
    std::fs::write(&bad, b"not an image").expect("the scratch text is written");
    harness.app.attach_chat_path(&bad);
    harness.settle();
    assert!(harness.app.chat().attachments().is_empty(), "an unknown file is not attached");
    assert!(harness.drew("not a PNG, JPEG or WebP"), "the panel shows the format refusal: {:?}", harness.drawn);
    for n in 0..mcp::MAX_ATTACHMENTS {
        let path = chat_image_file(&format!("shot{n}.png"), 8, 8);
        harness.app.attach_chat_path(&path);
    }
    harness.settle();
    assert_eq!(harness.app.chat().attachments().len(), mcp::MAX_ATTACHMENTS);
    let extra = chat_image_file("extra.png", 8, 8);
    harness.app.attach_chat_path(&extra);
    harness.settle();
    assert_eq!(harness.app.chat().attachments().len(), mcp::MAX_ATTACHMENTS, "the fifth image is refused");
    assert!(
        harness.drew(&Message::AssistantAttachmentLimit.with(Lang::En, [mcp::MAX_ATTACHMENTS.to_string()])),
        "the count limit is shown: {:?}",
        harness.drawn
    );
}

#[test]
fn the_assistant_opens_the_materials_window_without_an_undo_entry() {
    // J36: the wire's `ui_open` reaches the shell through the chat door and opens the surface the
    // same way the interface control does, with no revision change and no undo entry.
    let (mut harness, panel) = chat_fixture("frame-chat-open-materials");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    let before = harness.revision();
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![
        mcp::Reply::reading(mcp::TOOL_OPEN, serde_json::json!({"surface": "materials"})),
        mcp::Reply::saying("the Materials window is open"),
    ])));
    harness.app.send_chat("open the materials window".to_owned(), Lang::En);
    drive_turn(&mut harness, 24);
    assert!(harness.app.material_window.is_open(), "the turn opened the Materials window");
    assert_eq!(harness.revision(), before, "opening a surface moves no revision");
    assert!(
        harness.app.chat().conversation.lines().iter().any(|line| line.text.contains("ui_open")),
        "the transcript records the view call: {:?}",
        harness.app.chat().conversation.lines()
    );
    harness.app.tabs.active_mut().session.undo().expect("the fixture creation is the only entry");
    assert!(panel_name(&harness, panel).is_none(), "opening a surface left no undo entry");
}

#[test]
fn assistant_ui_actions_navigate_in_plan_mode_and_leave_the_document_untouched() {
    // J37: view operations work in plan mode — opening surfaces, panels, tabs, selecting and
    // finding a node, focusing and typing — and none moves a revision or leaves an undo entry.
    let (mut harness, panel) = chat_fixture("frame-assistant-ui-plan");
    let before = harness.revision();
    assert_eq!(harness.app.tabs.active().session.agent_mode(), engine::AgentMode::Plan, "the tab starts in plan");

    // Open and close each surface, including the assistant through the attached channel call.
    for surface in mcp::Surface::ALL {
        let answer = harness.app.apply_ui_action(mcp::UiRequest::Open { surface });
        assert!(!answer.failed(), "plan may open {}: {:?}", surface.word(), answer.body());
        harness.settle();
        let open = match surface {
            mcp::Surface::Materials => harness.app.material_window.is_open(),
            mcp::Surface::Render => harness.app.tabs.active().render_open,
            mcp::Surface::Settings => harness.app.settings_open,
            mcp::Surface::Assistant => harness.app.assistant_open,
        };
        assert!(open, "{} opened", surface.word());
        let rect = harness.app.assistant_ui.highlighted_rect().expect("the opened surface has a highlight");
        assert!(rect.is_positive(), "{} has a visible highlight: {rect:?}", surface.word());
        let answer = harness.app.apply_ui_action(mcp::UiRequest::Close { surface });
        assert!(!answer.failed(), "plan may close {}", surface.word());
        harness.settle();
    }
    let answer = harness.app.answer_channel(&mcp::Call::Open(mcp::OpenRequest { surface: mcp::Surface::Assistant }));
    assert!(!answer.failed(), "the attached channel opens the assistant panel: {:?}", answer.body());
    harness.settle();
    assert!(harness.app.assistant_open);
    assert_eq!(harness.revision(), before, "opening surfaces wrote nothing");

    // Panels show, hide, fold and unfold; selecting and finding in the tree are view state.
    for (panel_kind, state) in [
        (mcp::UiPanel::Scene, mcp::UiPanelState::Hide),
        (mcp::UiPanel::Scene, mcp::UiPanelState::Show),
        (mcp::UiPanel::Scene, mcp::UiPanelState::Fold),
        (mcp::UiPanel::Scene, mcp::UiPanelState::Unfold),
        (mcp::UiPanel::Inspector, mcp::UiPanelState::Hide),
        (mcp::UiPanel::Inspector, mcp::UiPanelState::Show),
        (mcp::UiPanel::Inspector, mcp::UiPanelState::Fold),
        (mcp::UiPanel::Inspector, mcp::UiPanelState::Unfold),
    ] {
        let answer = harness.app.apply_ui_action(mcp::UiRequest::Panel { panel: panel_kind, state });
        assert!(!answer.failed(), "{state:?} {panel_kind:?}: {:?}", answer.body());
    }
    harness.settle();
    assert!(harness.app.shell.panels.scene.visible && harness.app.shell.panels.scene.expanded);
    assert!(harness.app.shell.panels.inspector.visible && harness.app.shell.panels.inspector.expanded);

    let answer = harness.app.apply_ui_action(mcp::UiRequest::Select { nodes: vec![panel] });
    assert!(!answer.failed(), "selecting a node in plan is view state: {:?}", answer.body());
    harness.settle();
    assert_eq!(harness.selected(), vec![panel]);
    assert_eq!(harness.revision(), before);

    harness.app.shell.panels.scene.visible = false;
    let answer =
        harness.app.apply_ui_action(mcp::UiRequest::FindInTree { node: Some(panel), text: Some("Side".to_owned()) });
    assert!(!answer.failed(), "finding a node reveals the tree: {:?}", answer.body());
    harness.settle();
    assert!(harness.app.shell.panels.scene.visible && harness.app.shell.panels.scene.expanded);
    assert_eq!(harness.app.tabs.active().editor.tree_filter().search, "Side");
    assert_eq!(harness.revision(), before);

    // Focus and type into the assistant field: the caret and the typed text are visibly there.
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(Vec::new())));
    let answer = harness
        .app
        .apply_ui_action(mcp::UiRequest::Type { field: mcp::UiField::AssistantInput, text: "make a box".to_owned() });
    assert!(!answer.failed(), "typing into the assistant field works in plan: {:?}", answer.body());
    harness.settle();
    assert!(harness.app.assistant_open);
    assert_eq!(harness.app.chat().input, "make a box");
    assert!(harness.ctx.text_edit_focused(), "the assistant field took the keyboard focus");
    assert!(
        harness.drew(&Message::AssistantUiAction.with(Lang::En, ["type into assistant_input: make a box".to_owned()])),
        "the panel/status names the typed action: {:?}",
        harness.drawn
    );
    let field = harness.app.assistant_ui.highlighted_rect().expect("the typed field is highlighted");
    assert!(field.is_positive(), "the field highlight has geometry: {field:?}");
    assert_eq!(
        harness.app.assistant_ui.log().last().map(|line| line.action.as_str()),
        Some("type into assistant_input")
    );

    // Focus and type into the tree filter without opening any window to edit a document.
    let answer =
        harness.app.apply_ui_action(mcp::UiRequest::Type { field: mcp::UiField::TreeFilter, text: "Front".to_owned() });
    assert!(!answer.failed(), "{:?}", answer.body());
    harness.settle();
    assert_eq!(harness.app.tabs.active().editor.tree_filter().search, "Front");
    assert!(harness.app.assistant_ui.highlighted_rect().is_some_and(|rect| rect.is_positive()));

    // A new tab switches back by index; an index out of range is refused, never clamped.
    harness.app.new_tab().expect("a second scene");
    let first = {
        let mut ids = harness.app.tabs.iter().map(|(id, _)| id);
        ids.next().expect("the first tab")
    };
    harness.settle();
    let answer = harness.app.apply_ui_action(mcp::UiRequest::SwitchTab { index: 0 });
    assert!(!answer.failed(), "switching to tab 0: {:?}", answer.body());
    assert_eq!(harness.app.tabs.active_id(), first);
    let refused = harness.app.apply_ui_action(mcp::UiRequest::SwitchTab { index: 99 });
    assert!(refused.failed(), "a missing tab index is refused");
    let refused = harness.app.apply_ui_action(mcp::UiRequest::Select { nodes: vec![Id::new(999).expect("an id")] });
    assert!(refused.failed(), "a node not in the tree is refused");

    // The click controls press the existing controls: find in tree and the assistant toggle.
    let answer = harness.app.apply_ui_action(mcp::UiRequest::Click { control: mcp::UiControl::FindInTree });
    assert!(!answer.failed(), "a selected node can be found in the tree: {:?}", answer.body());
    let answer = harness.app.apply_ui_action(mcp::UiRequest::Click { control: mcp::UiControl::AssistantToggle });
    assert!(!answer.failed(), "the assistant toggle is a view action: {:?}", answer.body());
    harness.settle();

    assert_eq!(harness.revision(), before, "no view action moved the document");
    // A plan-mode document command is still refused while the UI actions were allowed.
    let report = harness
        .app
        .tabs
        .active_mut()
        .session
        .agent_batch(&[rename_step(panel, "Left")], engine::BatchOptions::ALL_OR_NOTHING);
    assert_eq!(report.effect(), engine::BatchEffect::Planned, "plan still refuses a document change");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"), "the name did not change");
    // The fixture's creation is the only undo entry: every UI action left none.
    harness.app.tabs.active_mut().session.undo().expect("the fixture creation");
    assert!(panel_name(&harness, panel).is_none(), "the view actions left no undo entry");
}

#[test]
fn assistant_ui_show_material_reveals_selects_and_reports_the_materials_state() {
    // U244: show_material opens the Materials window on a chosen tab and reveals/selects a material
    // by stable id or exact name (workspace or standard), scroll/highlight via AssistantUi, reports
    // its state to ui_inspect, refuses a missing material readably in EN/RU and writes nothing.
    let mut harness = Harness::new("frame-assistant-show-material");
    let store = library_with_nested_folder(&mut harness);
    let before_revision = harness.revision();
    let before_library = std::fs::read(store.library_path()).expect("the workspace library file");
    let before_undo = harness.app.tabs.active().session.can_undo();

    let answer =
        harness.app.apply_ui_action(mcp::UiRequest::ShowMaterial { id: Some(1), name: None, materials_tab: None });
    assert!(!answer.failed(), "a workspace material reveals by id: {:?}", answer.body());
    assert_eq!(answer.body()["surface"], "materials");
    assert_eq!(answer.body()["tab"], "materials");
    assert_eq!(answer.body()["selected"]["id"], 1);
    assert_eq!(answer.body()["selected"]["name"], "Oak");
    assert_eq!(answer.body()["materials"]["open"], true);
    assert!(
        answer.body()["visible_rows"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["id"] == 1 && row["name"] == "Oak")),
        "the answer lists the visible material rows: {:?}",
        answer.body()
    );
    harness.settle();
    assert!(harness.app.material_window.is_open(), "the window is up");
    assert_eq!(harness.app.material_window.tab(), ui::material_window::Tab::Materials);
    assert_eq!(
        harness.app.material_window.selected_material().map(materials::MaterialId::get),
        Some(1),
        "the workspace record is selected"
    );
    assert_eq!(harness.app.material_window.editing().map(materials::MaterialId::get), Some(1));
    assert!(harness.drew("Oak"), "the revealed row is drawn on screen");
    let row = harness.app.assistant_ui.highlighted_rect().expect("the selected row has a highlight");
    assert!(row.is_positive(), "the highlight has visible geometry: {row:?}");
    assert!(harness.app.material_window.material_rect().is_some_and(|rect| rect.is_positive()));
    assert_eq!(harness.app.assistant_ui.log().last().map(|line| line.action.as_str()), Some("show material 1"));

    // ui_inspect reports the same Materials state.
    let (inspected, inspected_answer) = mcp::queued(mcp::Call::Inspect);
    harness.app.queued.push(inspected);
    harness.frame();
    let reported = inspected_answer.take().expect("the frame answered ui_inspect");
    let window: mcp::Window = serde_json::from_value(reported.body().clone()).expect("the report is a window");
    assert!(window.materials.open, "the inspect state says the window is open");
    assert_eq!(window.materials.tab, "materials");
    assert_eq!(window.materials.selected.as_ref().map(|row| (row.id, row.name.as_str())), Some((1, "Oak")));
    assert!(
        window.materials.visible_rows.iter().any(|row| row.id == 1 && row.name == "Oak"),
        "visible rows come from the window tree: {:?}",
        window.materials.visible_rows
    );

    // A standard record reveals by exact name too, read-only or editable in a workspace.
    let answer = harness.app.apply_ui_action(mcp::UiRequest::ShowMaterial {
        id: None,
        name: Some("Gold".to_owned()),
        materials_tab: Some(mcp::MaterialsTab::Materials),
    });
    assert!(!answer.failed(), "a standard material reveals by exact name: {:?}", answer.body());
    assert_eq!(answer.body()["selected"]["name"], "Gold");
    let standard_id = answer.body()["selected"]["id"].as_u64().expect("the standard id") as u32;
    assert_ne!(standard_id, 1, "Gold is a standard record, not the workspace Oak");
    harness.settle();
    assert_eq!(
        harness.app.material_window.selected_material().map(materials::MaterialId::get),
        Some(standard_id),
        "the standard record is selected"
    );
    assert_eq!(harness.app.material_window.editing().map(materials::MaterialId::get), Some(standard_id));
    let gold_rect = harness.app.assistant_ui.highlighted_rect().expect("the standard row is highlighted");
    assert!(gold_rect.is_positive());

    // A bare tab request opens that tab and lists no material rows on Textures/Procedural.
    let answer = harness.app.apply_ui_action(mcp::UiRequest::ShowMaterial {
        id: None,
        name: None,
        materials_tab: Some(mcp::MaterialsTab::Textures),
    });
    assert!(!answer.failed(), "the Textures tab opens: {:?}", answer.body());
    assert_eq!(answer.body()["tab"], "textures");
    assert_eq!(answer.body()["visible_rows"].as_array().map(Vec::len), Some(0));
    harness.settle();
    assert_eq!(harness.app.material_window.tab(), ui::material_window::Tab::Textures);
    assert_eq!(harness.app.material_window.selected_material(), None);
    let answer = harness.app.apply_ui_action(mcp::UiRequest::ShowMaterial {
        id: None,
        name: None,
        materials_tab: Some(mcp::MaterialsTab::Procedural),
    });
    assert!(!answer.failed());
    harness.settle();
    assert_eq!(harness.app.material_window.tab(), ui::material_window::Tab::Procedural);
    let answer = harness.app.apply_ui_action(mcp::UiRequest::ShowMaterial {
        id: None,
        name: None,
        materials_tab: Some(mcp::MaterialsTab::Materials),
    });
    assert!(!answer.failed());
    harness.settle();
    assert_eq!(harness.app.material_window.tab(), ui::material_window::Tab::Materials);

    // Missing material refusals are readable in both languages and leave the window unchanged.
    let selected_before = harness.app.material_window.selected_material();
    for (language, missing_id, missing_name) in [
        (
            ui::settings::Language::English,
            "No material with id 999 is in the library.",
            "No material is named \"No Such Oak\" in the library.",
        ),
        (
            ui::settings::Language::Russian,
            "В библиотеке нет материала с номером 999.",
            "В библиотеке нет материала с именем «No Such Oak».",
        ),
    ] {
        harness.app.settings.appearance.language = language;
        let missing = harness.app.apply_ui_action(mcp::UiRequest::ShowMaterial {
            id: Some(999),
            name: None,
            materials_tab: None,
        });
        assert!(missing.failed(), "a missing id is refused");
        assert!(missing.body()["error"].as_str().is_some_and(|text| text.contains(missing_id)), "{:?}", missing.body());
        let missing = harness.app.apply_ui_action(mcp::UiRequest::ShowMaterial {
            id: None,
            name: Some("No Such Oak".to_owned()),
            materials_tab: None,
        });
        assert!(missing.failed(), "a missing exact name is refused");
        assert!(
            missing.body()["error"].as_str().is_some_and(|text| text.contains(missing_name)),
            "{:?}",
            missing.body()
        );
        assert_eq!(
            harness.app.material_window.selected_material(),
            selected_before,
            "a refusal leaves the selected material alone in {language:?}"
        );
    }
    harness.app.settings.appearance.language = ui::settings::Language::English;

    // View state only: no document revision, no undo entry, no library write.
    assert_eq!(harness.revision(), before_revision, "show_material moves no document revision");
    assert_eq!(harness.app.tabs.active().session.can_undo(), before_undo, "and leaves no undo entry");
    assert_eq!(
        std::fs::read(store.library_path()).expect("the workspace library file"),
        before_library,
        "show_material never writes the material library"
    );
}

#[test]
fn a_chat_turns_ui_action_is_visible_and_clears_on_stop() {
    // J37 through the real turn and frame: the model calls `ui_action`, the target is selected and
    // highlighted, the action sentence reaches the panel/status, and Stop clears the highlight. The
    // turn runs in build mode so both modes are exercised across the two tests.
    let (mut harness, panel) = chat_fixture("frame-assistant-ui-build");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    let before = harness.revision();
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![
        mcp::Reply::reading(mcp::TOOL_ACTION, serde_json::json!({"action": "select", "nodes": [panel.get()]})),
        mcp::Reply::saying("the side is selected"),
    ])));
    harness.app.send_chat("select the side".to_owned(), Lang::En);
    drive_turn(&mut harness, 24);
    harness.frame();
    assert_eq!(harness.selected(), vec![panel], "the view action selected the node");
    assert_eq!(harness.revision(), before, "the view action wrote no document");
    assert_eq!(
        harness.app.assistant_ui.log().last().map(|line| line.action.as_str()),
        Some("select 1 node(s)"),
        "the event log names the action"
    );
    assert!(
        harness.drew(&Message::AssistantUiAction.with(Lang::En, ["select 1 node(s)".to_owned()])),
        "the person sees the action named in the panel/status: {:?}",
        harness.drawn
    );
    assert!(harness.app.assistant_ui.highlighted_rect().is_some_and(|rect| rect.is_positive()));

    let answer = harness.app.apply_ui_action(mcp::UiRequest::Click { control: mcp::UiControl::AssistantStop });
    assert!(!answer.failed(), "{:?}", answer.body());
    assert!(!harness.app.assistant_ui.is_live(std::time::Instant::now()), "Stop cleared the highlight");
    harness.frame();
    assert!(
        !harness.drew(&Message::AssistantUiAction.with(Lang::En, ["select 1 node(s)".to_owned()])),
        "the action sentence is gone after the clear: {:?}",
        harness.drawn
    );
}

#[test]
fn the_assistant_creates_and_attaches_a_procedural_decor_through_the_materials_tool() {
    // J36: the in-app assistant has the same `materials` tool the CLI and the MCP door share, so it
    // generates a tileable decor and attaches it to a Surface in one validated request; the
    // library write is not a document edit.
    let (mut harness, _panel) = chat_fixture("frame-chat-materials-tool");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    let before = harness.revision();
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![
        mcp::Reply::reading(
            mcp::TOOL_MATERIALS,
            serde_json::json!({
                "action": "texture_generate",
                "target": "procedural/oak.png",
                "settings": {"family": "wood", "width": 32, "height": 32, "seed": 5},
                "material": 1_000_001,
            }),
        ),
        mcp::Reply::saying("the procedural oak decor is attached"),
    ])));
    harness.app.send_chat("create and attach a procedural oak texture".to_owned(), Lang::En);
    drive_turn(&mut harness, 24);
    assert_eq!(harness.revision(), before, "the material library write is not a document edit");
    let folder = harness.path.parent().expect("the scratch folder").to_path_buf();
    let store = materials::Store::at(folder);
    let library = store.read().expect("the workshop library reads");
    let id = materials::MaterialId::new(1_000_001).expect("a positive id");
    let record = library.get(id).expect("the workspace override record");
    assert_eq!(
        record.base().and_then(materials::Base::decor).map(materials::Decor::picture),
        Some("textures/procedural/oak.png")
    );
    assert!(store.root().join("textures/procedural/oak.png").is_file(), "the generated picture landed");
    assert_eq!(
        harness.app.chat().conversation.lines().last().map(|line| line.text.as_str()),
        Some("the procedural oak decor is attached"),
        "the model's words close the turn"
    );
}

#[test]
fn a_chat_turn_lands_one_undo_entry_and_the_panel_draws_what_it_did() {
    // ADR 0187 through the real frame: the answer of one message is one entry, and the panel says so
    // in its own note line, which is the sentence a person reads instead of reading the history.
    let (mut harness, panel) = chat_fixture("frame-chat-turn");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![
        mcp::Reply::calling(vec![rename_step(panel, "Left")]),
        mcp::Reply::saying("the side is renamed"),
    ])));

    harness.app.send_chat("rename the side".to_owned(), Lang::En);
    drive_turn(&mut harness, 24);

    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Left"), "the answer landed");
    assert_eq!(
        harness.app.chat_mut().conversation.lines().last().map(|line| line.text.as_str()),
        Some("the side is renamed"),
        "the model's own words close the turn"
    );
    harness.app.tabs.active_mut().session.undo().expect("the whole message is one undo entry");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"));
    harness.app.tabs.active_mut().session.undo().expect("the fixture's creation is the entry under it");
    assert!(panel_name(&harness, panel).is_none(), "the turn left exactly one entry");
}

#[test]
fn the_first_message_to_an_endpoint_asks_once_and_a_forgotten_answer_asks_again() {
    // ADR 0189 through the real window, the real wire and a stub on this machine's loopback: the
    // message stops at the question, nothing leaves until the person says yes, the agreement is in
    // the workspace file, and clearing it asks again. No provider, no network, no key in the tree.
    let (mut harness, panel) = chat_fixture("frame-chat-consent");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    let (url, requests) = testkit::stub_endpoint(testkit::batch_answer(panel, "Left"));
    let folder = harness.path.parent().expect("the fixture's settings folder").to_path_buf();
    write_agent_key(&folder);
    harness.app.settings.assistant.endpoint = url.clone();
    harness.app.settings.assistant.model = "stub-model".to_owned();
    harness.settle();
    assert_eq!(
        harness.app.chat().unconsented(&harness.app.settings.assistant),
        Some(url.clone()),
        "the endpoint is installed and nothing has been agreed to yet"
    );

    // The first message stops at the question: the panel holds the words and the stub hears nothing.
    harness.app.chat_mut().input = "rename the side".to_owned();
    harness.settle();
    let field_send = assistant_send_points(&harness).into_iter().next().expect("the field draws Send");
    harness.click(field_send, egui::PointerButton::Primary);
    assert_eq!(harness.app.chat_mut().consent_pending(), Some(url.as_str()), "the message waits for the answer");
    assert_eq!(harness.app.chat_mut().input, "rename the side", "and stays in the field");
    harness.frame();
    assert!(harness.drew(Message::AssistantConsentTitle.text(Lang::En)), "the card is drawn");
    assert!(
        harness.drew(&Message::AssistantConsentBody.with(Lang::En, [url.clone()])),
        "and it names the endpoint the words would leave for"
    );
    assert!(
        requests.recv_timeout(std::time::Duration::from_millis(50)).is_err(),
        "nothing left the machine before the person answered"
    );

    // Saying yes remembers the endpoint for the workspace and sends the message it held.
    let card_send = assistant_send_points(&harness).into_iter().next().expect("the card draws its own Send");
    harness.click(card_send, egui::PointerButton::Primary);
    assert!(harness.app.settings.assistant.consents(&url), "the answer is remembered");
    assert_eq!(harness.app.chat_mut().consent_pending(), None, "and the card is gone");
    for _ in 0..400 {
        harness.frame();
        if !harness.app.chat_mut().is_busy() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let request = requests.recv_timeout(std::time::Duration::from_secs(5)).expect("the stub was asked");
    assert_eq!(request["model"], "stub-model", "the settings' model reaches the endpoint: {request}");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Left"), "the answer landed");
    let written = std::fs::read_to_string(&harness.path).expect("the workspace file is written");
    assert!(written.contains(&url), "the agreement survives the run: {written}");
    harness.app.tabs.active_mut().session.undo().expect("the answer is one entry");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"));

    // Clearing the answer asks again: the question is the workspace's, not the tab's.
    harness.app.settings.assistant.forget_consent(&url);
    harness.app.chat_mut().input = "rename it once more".to_owned();
    harness.settle();
    let field_send = assistant_send_points(&harness).into_iter().next().expect("the field draws Send");
    harness.click(field_send, egui::PointerButton::Primary);
    assert_eq!(harness.app.chat_mut().consent_pending(), Some(url.as_str()), "a cleared consent asks again");
}

#[test]
fn the_request_carries_the_live_root_id_and_the_house_conventions() {
    // X125: the model asked the person for an id, a side order and the units because the request held
    // only the static guide. The brief is the live scene; the conventions are the house rule. Both
    // reach the system message through the page, the shell and the backend.
    let (mut harness, panel) = chat_fixture("frame-chat-brief");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    let (url, requests) = testkit::stub_endpoint(testkit::batch_answer(panel, "Left"));
    let folder = harness.path.parent().expect("the fixture's settings folder").to_path_buf();
    write_agent_key(&folder);
    harness.app.settings.assistant.endpoint = url.clone();
    harness.app.settings.assistant.model = "stub-model".to_owned();
    harness.app.settings.assistant.remember_consent(&url);
    harness.settle();

    harness.app.chat_mut().input = "куб 100 на 200 на 300".to_owned();
    harness.settle();
    let send = assistant_send_points(&harness).into_iter().next().expect("the field draws Send");
    harness.click(send, egui::PointerButton::Primary);
    for _ in 0..400 {
        harness.frame();
        if !harness.app.chat_mut().is_busy() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }

    let request = requests.recv_timeout(std::time::Duration::from_secs(5)).expect("the stub was asked");
    let system = request["messages"][0]["content"].as_str().expect("a system message");
    let root = harness.app.tabs.active().session.project().root().id().get();
    assert!(system.contains(&format!("root container id = {root}")), "the root id is in the brief");
    assert!(system.contains("a free body belongs under the root"), "a product is not required");
    assert!(system.contains("width × depth × height"), "the side order is stated");
    assert!(system.contains("never show micrometres"), "the person sees millimetres");
}

#[test]
fn a_message_to_a_typed_but_unusable_address_answers_the_clause_and_sends_nothing() {
    // J22: a URL pasted into the URL that was already in the field is not an endpoint. The panel
    // names the clause instead of saying "no model", and no backend is installed to ask anything.
    let (mut harness, _panel) = chat_fixture("frame-chat-endpoint-problem");
    harness.app.assistant_open = true;
    harness.app.settings.assistant.endpoint =
        "https://opencode.ai/inference/openaihttps://opencode.ai/inference/openai/v1/v1".to_owned();
    harness.app.settings.assistant.model = "a-model".to_owned();
    harness.settle();
    assert!(!harness.app.chat_mut().asks_an_endpoint(), "an unusable address installs no backend");

    harness.app.chat_mut().input = "hello".to_owned();
    harness.settle();
    let send = assistant_send_points(&harness).into_iter().next().expect("the field draws Send");
    harness.click(send, egui::PointerButton::Primary);
    harness.frame();
    let clause = harness.app.settings.assistant.problem().expect("the address is still wrong").sentence(Lang::En);
    let sentence = Message::AssistantProblemFix.with(Lang::En, [clause]);
    assert!(harness.drew(&sentence), "the panel names the doubled address");
}

#[test]
fn the_settings_page_names_the_wrong_clause_beside_the_address() {
    // The same rule, in the place the person fixes it: a sentence under the field before the panel
    // has to say anything.
    let (mut harness, _panel) = chat_fixture("frame-settings-endpoint-problem");
    harness.app.settings.assistant.endpoint =
        "https://opencode.ai/inference/openaihttps://opencode.ai/inference/openai/v1/v1".to_owned();
    harness.app.settings_open = true;
    harness.app.settings_section = ui::settings::SettingsSection::Assistant;
    harness.settle();
    let sentence = Message::AssistantEndpointProblem.with(Lang::En, [Message::AssistantEndpointDoubled.text(Lang::En)]);
    assert!(harness.drew(&sentence), "the page names the doubled address beside the field");
}

#[test]
fn a_remembered_address_is_one_click_away_from_the_settings_page() {
    // The beginner help that needs no provider name in code (ADR 0189): the workspace already holds
    // the addresses it agreed to, so a mistyped field is repaired from the list instead of retyped.
    let (mut harness, _panel) = chat_fixture("frame-settings-use-again");
    let remembered = "https://api.example.com/v1".to_owned();
    harness.app.settings.assistant.endpoint = "https://api.example".to_owned();
    harness.app.settings.assistant.consent = vec![remembered.clone()];
    harness.app.settings_open = true;
    harness.app.settings_section = ui::settings::SettingsSection::Assistant;
    harness.settle();
    // The settings page scrolls inside the modal, and the remembered list stands at its bottom.
    let wheel = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -400.0),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    };
    for _ in 0..6 {
        harness.run(vec![egui::Event::PointerMoved(egui::pos2(760.0, 420.0)), wheel.clone()]);
        harness.settle();
    }
    // The consent list is a rare group, folded at the bottom of the Assistant page (U231).
    let header = harness.text_rect(Message::AssistantConsentList.text(Lang::En)).center();
    harness.click(header, egui::PointerButton::Primary);
    harness.settle();
    for _ in 0..4 {
        harness.run(vec![egui::Event::PointerMoved(egui::pos2(760.0, 420.0)), wheel.clone()]);
        harness.settle();
    }
    let point = harness
        .control(egui::accesskit::Role::Button, Message::AssistantConsentUse.text(Lang::En))
        .expect("the remembered list draws *Use again* as an icon button");
    harness.click(point, egui::PointerButton::Primary);
    harness.frame();
    assert_eq!(harness.app.settings.assistant.endpoint, remembered, "the remembered address is back in the field");
}

#[test]
fn a_provider_preset_fills_the_address_and_the_field_stays_the_persons() {
    // ADR 0235: a preset writes one base URL and nothing else. The field is still typed by hand, and
    // *Other address* keeps whatever is in it, so a workshop with an address nobody lists is not
    // pushed out by the table.
    let (mut harness, _panel) = chat_fixture("frame-settings-preset");
    harness.app.settings.assistant.endpoint.clear();
    harness.app.settings_open = true;
    harness.app.settings_section = ui::settings::SettingsSection::Assistant;
    harness.settle();
    let combo = harness
        .drawn_rects
        .iter()
        .find(|(_, text)| text == Message::AssistantProviderCustom.text(Lang::En))
        .map(|(rect, _)| rect.center())
        .expect("the provider row shows what the field holds");
    harness.click(combo, egui::PointerButton::Primary);
    let row = harness
        .drawn_rects
        .iter()
        .find(|(rect, text)| {
            text == Message::AssistantProviderOpenCodeGo.text(Lang::En) && combo.distance(rect.center()) > 4.0
        })
        .map(|(rect, _)| rect.center())
        .expect("the presets are listed under the row");
    harness.click(row, egui::PointerButton::Primary);
    assert_eq!(
        harness.app.settings.assistant.endpoint,
        ui::settings::PRESETS[0].base_url,
        "the preset filled the address"
    );
    harness.app.settings.assistant.endpoint = "https://api.example.com/v1".to_owned();
    harness.settle();
    assert!(harness.drew(Message::AssistantProviderCustom.text(Lang::En)), "a typed address reads as the person's own");
    assert_eq!(harness.app.settings.assistant.endpoint, "https://api.example.com/v1", "and it is still there");
}

#[test]
fn a_model_the_endpoint_listed_fills_the_model_field() {
    // The picker is the endpoint's answer, so a person chooses an id they cannot misspell. The field
    // keeps what was typed until a row is chosen (ADR 0235).
    let (mut harness, _panel) = chat_fixture("frame-settings-models");
    let address = "https://api.example.com/v1";
    harness.app.settings.assistant.endpoint = address.to_owned();
    harness.app.settings.assistant.model = "typed-model".to_owned();
    harness.app.assistant_models.land(ui::settings::ListedModels {
        address: address.to_owned(),
        rows: vec![
            ui::settings::ModelRow { id: "gpt-6-luna".to_owned(), name: "GPT 6 Luna".to_owned() },
            ui::settings::ModelRow { id: "glm-5.3".to_owned(), name: "glm-5.3".to_owned() },
        ],
        ..ui::settings::ListedModels::default()
    });
    harness.app.settings_open = true;
    harness.app.settings_section = ui::settings::SettingsSection::Assistant;
    harness.settle();
    let picker = harness
        .drawn_rects
        .iter()
        .find(|(_, text)| text == Message::AssistantModelsPick.text(Lang::En))
        .map(|(rect, _)| rect.center())
        .expect("the picker is drawn once the endpoint answered");
    harness.click(picker, egui::PointerButton::Primary);
    // A row that names its model shows both: the word a person reads and the id a request sends.
    let named = Message::AssistantModelNamed.with(Lang::En, ["GPT 6 Luna".to_owned(), "gpt-6-luna".to_owned()]);
    let row = harness
        .drawn_rects
        .iter()
        .find(|(_, text)| text == &named)
        .map(|(rect, _)| rect.center())
        .expect("every listed model is a row");
    harness.click(row, egui::PointerButton::Primary);
    assert_eq!(harness.app.settings.assistant.model, "gpt-6-luna", "the id a request sends is what was chosen");
}

#[test]
fn the_list_models_button_asks_the_address_and_the_page_reads_the_answer() {
    // The whole path of ADR 0235 in one frame test: the button reports the address, the shell asks it
    // off the frame, and the page draws what came back. A closed port answers at once, so the test is
    // a refusal — the sentence a workshop reads when an address is down — and no network is touched.
    let (mut harness, _panel) = chat_fixture("frame-settings-list-models");
    harness.app.settings.assistant.endpoint = "http://127.0.0.1:1/v1".to_owned();
    harness.app.settings_open = true;
    harness.app.settings_section = ui::settings::SettingsSection::Assistant;
    harness.settle();
    let button = harness
        .drawn_rects
        .iter()
        .find(|(_, text)| text == Message::AssistantModelsList.text(Lang::En))
        .map(|(rect, _)| rect.center())
        .expect("the page offers the button beside the model field");
    harness.click(button, egui::PointerButton::Primary);
    for _ in 0..200 {
        harness.frame();
        if harness.drew("The models could not be listed") {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the answer reached the page: {:?}", harness.drawn);
}

/// The Send buttons the last frame drew, topmost first.
///
/// The consent card sits above the field, so the card's own Send is the first one while the card is
/// drawn; a frame with no card draws exactly one, the field's.
fn assistant_send_points(harness: &Harness) -> Vec<egui::Pos2> {
    let mut points: Vec<egui::Pos2> = harness
        .drawn_rects
        .iter()
        .filter(|(_, text)| text == Message::AssistantSend.text(Lang::En))
        .map(|(rect, _)| rect.center())
        .collect();
    points.sort_by(|left, right| left.y.total_cmp(&right.y));
    points
}

/// The middle of the panel's button that prints `message`.
///
/// The panel is a window over the scene, so the button is found where the frame drew its label
/// instead of at a coordinate the field's row would have to repeat (X122).
fn assistant_button(harness: &Harness, message: Message) -> egui::Pos2 {
    let label = message.text(Lang::En);
    harness
        .drawn_rects
        .iter()
        .find(|(_, text)| text == label)
        .map(|(rect, _)| rect.center())
        .unwrap_or_else(|| panic!("the panel draws no `{label}`: {:?}", harness.drawn))
}

/// A model that never answers, so a test can hold a turn in flight for as long as it looks.
///
/// A scripted backend that runs out answers with a sentence and ends the turn; this one leaves the
/// request in flight, which is the state the panel's Stop and its working line are drawn for (X122).
#[derive(Debug)]
struct Silent;

impl mcp::ChatBackend for Silent {
    fn ask(&mut self, _transcript: &mcp::Conversation) {}

    fn take(&mut self) -> Option<Result<mcp::Reply, mcp::BackendError>> {
        None
    }
}

/// A backend that hands over one streamed piece and then stays waiting, so a live-usage/warning
/// state can be inspected for as many frames as a test needs (J46).
#[derive(Debug)]
struct Reporting(Option<mcp::Reply>);

impl mcp::ChatBackend for Reporting {
    fn ask(&mut self, _transcript: &mcp::Conversation) {}

    fn take(&mut self) -> Option<Result<mcp::Reply, mcp::BackendError>> {
        self.0.take().map(Ok)
    }

    fn waiting(&self) -> bool {
        self.0.is_none()
    }
}

/// Writes the key's second home into `folder` with owner-only permissions.
fn write_agent_key(folder: &std::path::Path) {
    let path = folder.join(mcp::KEY_FILE);
    std::fs::create_dir_all(folder).expect("the settings folder");
    std::fs::write(&path, "sk-test-secret").expect("the key file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("mode");
    }
}

#[test]
fn the_assistant_panel_lists_what_the_rules_found() {
    // ADR 0191 in the window: the rules find the mistake, the panel shows it and the model only
    // explains it. The fixture's panel is 700 mm wide in a 600 mm envelope, so the one finding is
    // the envelope rule and it names the panel the person can select.
    let (mut harness, panel) = chat_fixture("frame-findings");
    // The sample's own shelf and front stand at the origin in the same plane as the new side panel,
    // and two broad faces in one plane are a `coplanar_faces` finding of their own; move them apart
    // so the envelope is the one mistake the fixture carries.
    for (node, x) in [(2_u64, 1000.0), (4, 2000.0)] {
        harness
            .app
            .tabs
            .active_mut()
            .session
            .dispatch(
                "node.placement.set",
                &serde_json::json!({
                    "node": node,
                    "placement": {"translation": [x, 0, 0], "rotation": [0, 0, 0, 1]},
                }),
            )
            .expect("the sample panel moves aside");
    }
    harness.app.assistant_open = true;
    harness.frame();
    let findings = harness.app.chat_mut().findings();
    assert!(
        findings.iter().any(|finding| finding.code == engine::Code::EnvelopeOut && finding.nodes.contains(&panel)),
        "the panel lists the envelope finding: {findings:?}"
    );

    // The panel re-reads the rules when the document moves: a part that fits leaves no finding.
    harness
        .app
        .tabs
        .active_mut()
        .session
        .dispatch(
            "panel.resize",
            &serde_json::json!({
                "panel": panel.get(),
                "nominal_size": {"length": 500_000, "width": 400_000},
            }),
        )
        .expect("the panel fits the envelope");
    harness.frame();
    assert!(
        harness.app.chat_mut().findings().is_empty(),
        "a clean scene reports nothing: {:?}",
        harness.app.chat_mut().findings()
    );
}

#[test]
fn the_panel_in_plan_mode_draws_the_plan_and_writes_nothing() {
    // ADR 0190: the first mode is plan, the answer runs with writing off, and what a person sees is
    // the same dispatch the command line's dry run measured — not prose the model imagined.
    let (mut harness, panel) = chat_fixture("frame-chat-plan");
    harness.app.assistant_open = true;
    harness.app.chat_mut().backend =
        Some(Box::new(mcp::Scripted::new(vec![mcp::Reply::calling(vec![rename_step(panel, "Left")])])));

    harness.app.send_chat("rename the side".to_owned(), Lang::En);
    drive_turn(&mut harness, 24);

    assert_eq!(harness.app.tabs.active().session.agent_mode(), engine::AgentMode::Plan, "a tab is born in plan");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"), "plan wrote nothing");
    harness.app.tabs.active_mut().session.undo().expect("the fixture's creation is the only entry");
    assert!(panel_name(&harness, panel).is_none(), "plan added no entry of its own");
    assert!(harness.drawn.iter().any(|line| line.starts_with("Plan:")), "the panel drew the plan: {:?}", harness.drawn);
}

#[test]
fn a_running_turn_draws_stop_in_the_live_status_strip() {
    // J46: the live status strip owns the single Stop; the field row keeps Send disabled with its
    // reason while the turn runs.
    let (mut harness, panel) = chat_fixture("frame-chat-stop-button");
    harness.app.assistant_open = true;
    harness.app.chat_mut().backend =
        Some(Box::new(mcp::Scripted::new(vec![mcp::Reply::calling(vec![rename_step(panel, "Left")])])));

    harness.settle();
    assert!(!harness.app.chat_mut().is_busy(), "no turn has started");
    assert!(harness.drew(Message::AssistantSend.text(Lang::En)), "an idle panel offers Send: {:?}", harness.drawn);
    assert!(!harness.drew(Message::AssistantStop.text(Lang::En)), "and draws no Stop");

    harness.app.send_chat("rename the side".to_owned(), Lang::En);
    harness.frame();
    // The first busy frame lays the taller status strip out; the next frame settles the field row.
    harness.frame();
    assert!(
        harness.drew(Message::AssistantStop.text(Lang::En)),
        "the strip draws Stop while busy: {:?}",
        harness.drawn
    );
    assert!(
        harness.drew(Message::AssistantSend.text(Lang::En)),
        "Send stays in the input row disabled: {:?}",
        harness.drawn
    );
    assert!(
        harness.drawn.iter().any(|text| text.contains("Waiting for model") || text.contains("Executing")),
        "and the strip names the live state: {:?}",
        harness.drawn
    );
}

#[test]
fn an_unlimited_turn_runs_past_twelve_replies_by_default() {
    // J46: the old MAX_CALLS=12 default is gone; a turn runs past twelve replies until the model
    // stops asking or the person presses Stop.
    let (mut harness, panel) = chat_fixture("frame-chat-unlimited");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    let mut answers = Vec::new();
    for _ in 0..14 {
        answers.push(mcp::Reply::calling(vec![rename_step(panel, "Left")]));
    }
    answers.push(mcp::Reply::saying("done"));
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(answers)));
    assert_eq!(harness.app.settings.assistant.turn_reply_limit, None, "a fresh workspace has no reply limit");

    harness.app.send_chat("rename past twelve".to_owned(), Lang::En);
    drive_turn(&mut harness, 80);
    assert!(!harness.app.chat().is_busy(), "the turn ended on its final answer");
    assert!(!harness.app.chat().is_paused_at_limit(), "never paused by an artificial limit");
    assert_eq!(harness.app.chat().turns(), 1, "one turn completed");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Left"), "the repeated rename landed");
    assert!(
        !harness.drawn.iter().any(|text| text.contains("Turn paused at the")),
        "the old default budget note never appeared: {:?}",
        harness.drawn
    );
    assert!(
        harness.drew(Message::AssistantStatusReady.text(Lang::En)),
        "the strip is ready again: {:?}",
        harness.drawn
    );
}

#[test]
fn an_enabled_reply_limit_pauses_with_a_note_and_continue_keeps_history_and_one_undo() {
    // J46: an explicitly enabled limit pauses between calls, shows the notice and Continue, and
    // Continue resumes the same message's edit scope without duplicating the Person line.
    let (mut harness, panel) = chat_fixture("frame-chat-limit-continue");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.app.settings.assistant.turn_reply_limit = Some(2);
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![
        mcp::Reply::calling(vec![rename_step(panel, "Left")]),
        mcp::Reply::calling(vec![rename_step(panel, "Right")]),
        mcp::Reply::saying("done"),
    ])));
    let before = harness.revision();
    harness.app.send_chat("rename twice".to_owned(), Lang::En);

    for _ in 0..8 {
        harness.frame();
        if harness.app.chat().is_paused_at_limit() {
            break;
        }
    }
    assert!(harness.app.chat().is_paused_at_limit(), "the enabled limit paused the turn");
    assert_eq!(harness.app.chat().turn_calls(), 2, "the configured reply allowance was consumed");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Right"), "both allowed replies landed");
    assert!(!harness.app.chat().is_busy(), "a paused turn draws Continue instead of Stop");
    assert!(
        harness.drew(&Message::AssistantLimitNotice.with(Lang::En, ["2"])),
        "the notice names the reply limit: {:?}",
        harness.drawn
    );
    assert!(harness.drew(Message::AssistantContinue.text(Lang::En)), "Continue is offered");
    assert!(!harness.drew(Message::AssistantStop.text(Lang::En)), "Stop is not offered while paused");
    let person_before =
        harness.app.chat().conversation.lines().iter().filter(|l| l.speaker == mcp::Speaker::Person).count();
    assert_eq!(person_before, 1, "history holds the one Person message");

    let cont = assistant_button(&harness, Message::AssistantContinue);
    harness.click(cont, egui::PointerButton::Primary);
    drive_turn(&mut harness, 12);
    harness.settle();
    assert!(!harness.app.chat().is_busy() && !harness.app.chat().is_paused_at_limit(), "the resumed turn finished");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Right"), "the continued answer finished");
    assert_eq!(
        harness.app.chat().conversation.lines().iter().filter(|l| l.speaker == mcp::Speaker::Person).count(),
        1,
        "Continue added no duplicate Person message"
    );
    assert!(
        harness.app.chat().conversation.lines().iter().any(|l| l.text == "done"),
        "the history kept the continued final answer"
    );
    assert_ne!(harness.revision(), before);
    harness.app.tabs.active_mut().session.undo().expect("one undo takes both renames");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"), "both renames shared the message's undo scope");
}

#[test]
fn the_live_strip_shows_usage_cost_warning_and_detail_without_inventing_absent_values() {
    // J46: a streaming piece that reports tokens and cost updates the live strip and soft
    // warnings; the detail lists prompt/completion/total/cached and the reported cost.
    let (mut harness, _panel) = chat_fixture("frame-chat-live-status");
    harness.app.assistant_open = true;
    harness.app.settings.assistant.soft_token_limit = Some(150);
    harness.app.settings.assistant.soft_cost_limit = Some(0.20);
    let usage = mcp::Usage {
        prompt_tokens: Some(120),
        completion_tokens: Some(40),
        total_tokens: Some(160),
        cached_tokens: Some(30),
        cost: Some(mcp::Cost { amount: 0.25, currency: "USD".to_owned() }),
    };
    let piece = mcp::Reply {
        text: "working".to_owned(),
        checklist: vec!["create sides".to_owned(), "fit shelf".to_owned()],
        more: true,
        usage: Some(usage),
        ..Default::default()
    };
    harness.app.chat_mut().backend = Some(Box::new(Reporting(Some(piece))));
    harness.app.send_chat("do the long job".to_owned(), Lang::En);
    harness.frame();
    harness.frame();

    assert!(harness.app.chat().is_busy(), "the streaming piece keeps the turn running");
    assert!(harness.drew(Message::AssistantStatusThinking.text(Lang::En)), "strip says thinking: {:?}", harness.drawn);
    assert!(harness.drew("160"), "strip shows the turn total tokens: {:?}", harness.drawn);
    assert!(harness.drew("USD 0.25"), "strip shows the backend-reported cost: {:?}", harness.drawn);
    assert!(
        harness.drew(&Message::AssistantStatusWarning.with(Lang::En, ["tokens".to_owned(), "150".to_owned()])),
        "soft token warning is shown without stopping: {:?}",
        harness.drawn
    );
    assert!(harness.drew(Message::AssistantStop.text(Lang::En)), "Stop stays available");

    assert!(harness.drew("checklist 2"), "the compact strip summarises the checklist: {:?}", harness.drawn);
    let details = assistant_button(&harness, Message::AssistantDetailsExpand);
    harness.click(details, egui::PointerButton::Primary);
    assert!(harness.drew("Turn tokens: 120 prompt, 40 completion, 160 total, 30 cached"), "{:?}", harness.drawn);
    assert!(harness.drew("Turn cost: USD 0.25"), "{:?}", harness.drawn);
    assert!(harness.drew("create sides"), "the expanded detail lists the checklist: {:?}", harness.drawn);
    let detail_rect = harness
        .ctx
        .memory(|memory| memory.area_rect(egui::Id::unique("assistant_detail")))
        .expect("the detail overlay has a rectangle");
    assert!(detail_rect.height() <= 150.0, "the detail panel stays bounded: {detail_rect:?}");
    let field = harness.app.chat().last_field_rect().expect("the field stays drawn");
    assert!(detail_rect.bottom() <= field.top() + 1.0, "the detail never covers the field: {detail_rect:?} {field:?}");
    assert_eq!(
        harness.app.chat().conversation.lines().len(),
        2,
        "no answer line invented beyond Person and streaming Agent"
    );
}

#[test]
fn a_soft_cost_warning_fires_only_when_the_backend_reports_cost_over_the_threshold() {
    // J46: cost is optional and never estimated; only a reported amount+currency over the enabled
    // threshold shows the warning, and the warning does not stop the turn.
    let (mut harness, _panel) = chat_fixture("frame-chat-cost-warning");
    harness.app.assistant_open = true;
    harness.app.settings.assistant.soft_cost_limit = Some(0.20);
    let usage = mcp::Usage {
        prompt_tokens: Some(10),
        cost: Some(mcp::Cost { amount: 0.25, currency: "EUR".to_owned() }),
        ..Default::default()
    };
    let piece = mcp::Reply { text: "working".to_owned(), more: true, usage: Some(usage), ..Default::default() };
    harness.app.chat_mut().backend = Some(Box::new(Reporting(Some(piece))));
    harness.app.send_chat("costly job".to_owned(), Lang::En);
    harness.frame();
    harness.frame();
    assert!(harness.app.chat().is_busy(), "the warning never stops the turn");
    assert!(harness.drew(Message::AssistantStop.text(Lang::En)), "Stop stays available");
    assert!(
        harness.drew(&Message::AssistantStatusWarning.with(Lang::En, ["cost".to_owned(), "0.20".to_owned()])),
        "the reported cost crossing the threshold warns: {:?}",
        harness.drawn
    );
    assert!(harness.drew("EUR 0.25"), "the reported amount and currency are shown: {:?}", harness.drawn);
    let details = assistant_button(&harness, Message::AssistantDetailsExpand);
    harness.click(details, egui::PointerButton::Primary);
    assert!(harness.drew("Turn cost: EUR 0.25"), "{:?}", harness.drawn);
}

#[test]
fn a_stopped_turn_leaves_the_document_as_its_last_answer_did() {
    // The stop is between calls (ADR 0187): the second answer is never asked for, so the document
    // holds the first answer and one undo entry — never a batch cut in half.
    let (mut harness, panel) = chat_fixture("frame-chat-stop");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![
        mcp::Reply::calling(vec![rename_step(panel, "Left")]),
        mcp::Reply::calling(vec![rename_step(panel, "Right")]),
    ])));

    harness.app.send_chat("rename twice".to_owned(), Lang::En);
    // Two frames carry the first answer: one asks the model, one takes the answer and dispatches it.
    for _ in 0..6 {
        harness.frame();
        if panel_name(&harness, panel).as_deref() == Some("Left") {
            break;
        }
    }
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Left"), "the first answer landed");
    harness.app.chat_mut().stop();
    drive_turn(&mut harness, 12);
    // The transcript block scrolls the newest line into view on the following frame.
    harness.frame();

    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Left"), "the stopped answer never ran");
    assert!(
        harness.drawn.iter().any(|line| line == Message::AssistantStoppedLine.text(Lang::En)),
        "the panel says the turn was stopped: {:?}",
        harness.drawn
    );
    harness.app.tabs.active_mut().session.undo().expect("the landed answer is one entry");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"), "and it was all one entry");
}

#[test]
fn the_panel_opens_with_the_caret_in_its_field() {
    // X122: opening the panel is opening a field. The field holds the keyboard on the frame the
    // window comes up, so the first key a person types is the message and not a viewport shortcut;
    // and the key that opened the panel still closes it, because a field that owns the keys would
    // otherwise leave a window only the pointer can put away.
    let (mut harness, _panel) = chat_fixture("frame-chat-caret");
    harness.settle();
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![mcp::Reply::saying("ok")])));

    harness.press(egui::Key::J, egui::Modifiers::CTRL);
    assert!(harness.app.assistant_open, "Ctrl+J opens the panel");
    assert!(harness.ctx.text_edit_focused(), "and the caret stands in the panel's field");

    harness.run(vec![egui::Event::Text("rename the side".to_owned())]);
    assert_eq!(harness.app.chat().input, "rename the side", "the first key typed reached the field");

    harness.press(egui::Key::J, egui::Modifiers::CTRL);
    assert!(!harness.app.assistant_open, "and the key that opened it closes it");
}

#[test]
fn a_running_turn_keeps_its_field_and_a_click_on_stop_ends_it() {
    // X122: a turn in flight draws Stop where Send was, the field stays typable — the owner's
    // decision of 2026-11-23: a person composes the next message while the agent works — and the
    // panel's own Stop ends the turn between two calls and says so. The backend never answers, so
    // the turn is in flight for the whole test instead of ending on a scripted reply.
    let (mut harness, _panel) = chat_fixture("frame-chat-stop-click");
    harness.app.chat_mut().backend = Some(Box::new(Silent));
    harness.press(egui::Key::J, egui::Modifiers::CTRL);
    assert!(harness.app.assistant_open, "Ctrl+J opens the panel");

    harness.run(vec![egui::Event::Text("rename the side".to_owned())]);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(harness.app.chat().is_busy(), "Enter sent the field as one turn");
    assert!(harness.drew(Message::AssistantStop.text(Lang::En)), "the strip draws Stop: {:?}", harness.drawn);
    assert!(
        harness.drew(Message::AssistantSend.text(Lang::En)),
        "Send stays in the input row disabled: {:?}",
        harness.drawn
    );

    harness.run(vec![egui::Event::Text("the next message".to_owned())]);
    assert_eq!(harness.app.chat().input, "the next message", "the field stays typable while the agent works");

    let stop = assistant_button(&harness, Message::AssistantStop);
    harness.click(stop, egui::PointerButton::Primary);
    assert!(!harness.app.chat().is_busy(), "the click on Stop ended the turn");
    assert!(
        harness.drew(Message::AssistantStoppedLine.text(Lang::En)),
        "and the panel says the turn was stopped: {:?}",
        harness.drawn
    );
    assert!(harness.drew(Message::AssistantSend.text(Lang::En)), "the row offers Send again");
}

#[test]
fn a_carried_piece_leaves_the_panel_offering_send() {
    // X122: a gesture postpones the next message and never chooses the button. With no turn in
    // flight, a carried piece draws Send and no Stop — the row has one meaning at a time.
    let (session, panel) = one_wide_panel();
    let mut harness = Harness::with_session("frame-chat-carried", session);
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(None);
    harness.settle();

    let cell = harness.mode_cell(TransformMode::Object);
    harness.click(cell, egui::PointerButton::Primary);
    assert_eq!(harness.app.shell.mode, TransformMode::Object, "the bottom bar's cell arms the object move");
    harness.settle();
    let body = harness.node_point(panel);
    harness.click(body, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().holding_piece(), "a click on the board takes it");

    harness.app.chat_mut().backend = Some(Box::new(Silent));
    harness.app.assistant_open = true;
    harness.settle();
    assert!(!harness.app.chat().is_busy(), "no turn is in flight");
    assert!(harness.drew(Message::AssistantSend.text(Lang::En)), "the row still offers Send: {:?}", harness.drawn);
    assert!(!harness.drew(Message::AssistantStop.text(Lang::En)), "and draws no Stop");
}

#[test]
fn the_assistant_panel_opens_on_its_key_and_draws_its_two_modes() {
    // The panel's key is the inventory's row, and the switch a person turns is drawn with the
    // sentence that stands for it.
    let (mut harness, _panel) = chat_fixture("frame-chat-panel");
    harness.settle();
    assert!(!harness.app.assistant_open, "the panel starts closed");

    harness.press(egui::Key::J, egui::Modifiers::CTRL);
    assert!(harness.app.assistant_open, "Ctrl+J opens it");
    harness.settle();
    assert!(harness.drew(Message::AssistantPlanMode.text(Lang::En)), "the plan segment is drawn");
    assert!(harness.drew(Message::AssistantBuildMode.text(Lang::En)), "and the build segment beside it");
    assert!(harness.drew(Message::AssistantPlanHint.text(Lang::En)), "with the sentence plan means");
    assert!(harness.drew(Message::AssistantInfoNone.text(Lang::En)), "the status strip says no model is connected");
    let details = assistant_button(&harness, Message::AssistantDetailsExpand);
    harness.click(details, egui::PointerButton::Primary);
    harness.settle();
    assert!(
        harness.drew(Message::AssistantNotConfigured.text(Lang::En)),
        "and the expanded detail explains that no model is connected"
    );
}

/// The header hint that names the assistant's cell: the panel's word and the inventory's key.
///
/// The test reads the spelling from the tables instead of writing `Ctrl+J` a second time, so a
/// remapped key moves the cell and the test with it.
fn assistant_cell_hint() -> String {
    let key = ui::inventory::key_label(ui::inventory::ASSISTANT_OPEN).expect("the panel has a key");
    crate::icons::tool_hint(Message::ShortcutAssistant.text(Lang::En), Some(key))
}

#[test]
fn the_plan_answer_names_the_key_the_header_cell_prints() {
    // The wire's sentence is English and lives in `mcp`, which may not read `ui`'s key table, so the
    // spelling of the key is asserted here — the one crate that sees both — and a remapped binding
    // fails a test instead of leaving a model to tell a person about a key that no longer exists
    // (ADR 0186, X106).
    let key = ui::inventory::key_label(ui::inventory::ASSISTANT_OPEN).expect("the panel has a key");
    assert!(mcp::PLAN_NOTE.contains(key), "the plan note names `{key}`: {}", mcp::PLAN_NOTE);
    assert!(mcp::PLAN_NOTE.contains("a person"), "and says the switch is a person's: {}", mcp::PLAN_NOTE);
}

#[test]
fn the_header_cell_opens_the_assistant_and_the_panel_draws_its_two_modes() {
    // X106: the owner could not find the plan/build switch, because the panel that holds it had no
    // entry in the interface. The header's cell is that entry: a person presses it where the window's
    // own surfaces are, and the switch is inside the panel it opens (ADR 0209, ADR 0222).
    let (mut harness, _panel) = chat_fixture("frame-chat-header-cell");
    harness.settle();
    assert!(!harness.app.assistant_open, "the panel starts closed");

    let at = harness.face(&assistant_cell_hint()).unwrap_or_else(|| {
        panic!(
            "the header draws the assistant's cell: {:?}",
            harness.faces.iter().map(|(_, name, _)| name).collect::<Vec<_>>()
        )
    });
    harness.click(at, egui::PointerButton::Primary);
    assert!(harness.app.assistant_open, "the header's cell opens the panel");
    assert!(harness.drew(Message::AssistantPlanMode.text(Lang::En)), "the plan segment is drawn: {:?}", harness.drawn);
    assert!(harness.drew(Message::AssistantBuildMode.text(Lang::En)), "the build segment is beside it");
    assert!(harness.drew(Message::AssistantPlanHint.text(Lang::En)), "and the sentence plan means");

    // The same cell closes it, so one press is one toggle whichever door asked for it.
    harness.click(at, egui::PointerButton::Primary);
    assert!(!harness.app.assistant_open, "a second press closes the panel");
}

#[test]
fn the_assistant_panel_keeps_the_size_it_opens_at() {
    // X108: a person saw the panel widen by itself, a little every frame, until it filled the
    // screen. Measured: the field row left its button a guessed `available - 72` points, and the
    // Russian «Отправить» is wider than that, so the row asked the window for 9.4 more points on
    // every frame — 420, 476, 486 … 1289 on a 1280-point screen, in both modes and for any content.
    // The row now measures the button and gives the field the rest, so the width it opens at is the
    // width it keeps, in either language.
    for lang in [ui::settings::Language::English, ui::settings::Language::Russian] {
        let (mut harness, _panel) = chat_fixture("frame-chat-size");
        harness.settle();
        harness.app.settings.appearance.language = lang;
        harness.app.assistant_open = true;
        harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![])));
        harness.app.chat_mut().conversation.push(
            mcp::Speaker::Agent,
            "an answer long enough to wrap over several lines, which is what the transcript is for ".repeat(3),
        );
        harness.app.chat_mut().input =
            "a message the person is typing that is longer than the field that holds it ".repeat(3);
        let id = egui::Id::unique("assistant_panel");
        let mut first = None;
        let mut last = None;
        for _ in 0..100 {
            harness.frame();
            let rect = harness.ctx.memory(|m| m.area_rect(id)).expect("the panel drew");
            first.get_or_insert(rect);
            last = Some(rect);
        }
        let (first, last) = (first.expect("the panel drew"), last.expect("the panel drew"));
        assert_eq!(first, last, "{lang:?}: the panel kept the size it opened at, first {first:?}, last {last:?}");
    }
}

#[test]
fn the_assistant_window_takes_the_height_a_drag_gives_it() {
    // X131: the transcript stopped at TRANSCRIPT_HEIGHT whatever the window did, and the window
    // follows its content, so the bottom edge could move neither way — inward it hit the transcript
    // cap, outward it ran off the screen. A long answer stayed cut off. The transcript now takes the
    // height the window has left, so the drag is the person's and the answer follows it.
    let (mut harness, _panel) = chat_fixture("frame-chat-resize");
    harness.settle();
    harness.app.assistant_open = true;
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![])));
    for n in 0..14 {
        harness.app.chat_mut().conversation.push(mcp::Speaker::Agent, format!("line {n} of the answer"));
    }
    harness.settle();
    let id = egui::Id::unique("assistant_panel");
    let last_line = |harness: &Harness| {
        harness
            .drawn_rects
            .iter()
            .find(|(_, text)| text.contains("line 13 of the answer"))
            .map(|(rect, _)| *rect)
            .expect("the answer's last line is drawn")
    };
    let opened = harness.ctx.memory(|m| m.area_rect(id)).expect("the panel drew");
    let opened_line = last_line(&harness);

    // Pull the bottom edge up: the window shrinks and the transcript with it.
    let bottom = egui::pos2(opened.center().x, opened.bottom() - 2.0);
    harness.drag(bottom, egui::vec2(0.0, -100.0), egui::PointerButton::Primary);
    let shrunk = harness.ctx.memory(|m| m.area_rect(id)).expect("the panel drew");
    let shrunk_line = last_line(&harness);
    assert!(
        shrunk.height() < opened.height() - 80.0,
        "the window shrinks with the drag: opened {opened:?}, shrunk {shrunk:?}"
    );
    assert!(
        shrunk_line.top() < opened_line.top() - 80.0,
        "the transcript shrinks with it: opened {opened_line:?}, shrunk {shrunk_line:?}"
    );

    // And push it back down: the window grows and the transcript takes the height it gained.
    let bottom = egui::pos2(shrunk.center().x, shrunk.bottom() - 2.0);
    harness.drag(bottom, egui::vec2(0.0, 100.0), egui::PointerButton::Primary);
    let grown = harness.ctx.memory(|m| m.area_rect(id)).expect("the panel drew");
    let grown_line = last_line(&harness);
    assert!(
        grown.height() > shrunk.height() + 80.0,
        "the window grows with the drag: shrunk {shrunk:?}, grown {grown:?}"
    );
    assert_eq!(grown.width(), opened.width(), "the width stays as it was");
    assert!(
        grown_line.top() > shrunk_line.top() + 80.0,
        "the transcript takes the height it gained: shrunk {shrunk_line:?}, grown {grown_line:?}"
    );
}

/// Drives frames until the panel's turn is over, with the real time a process needs to answer.
///
/// A scripted agent is a thread on the other end of two pipes, so a loop that ran as fast as it
/// could would outrun it: the turn ends when the process has spoken, not when the frames run out.
fn drive_agent_turn(harness: &mut Harness) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        harness.frame();
        if !harness.app.chat_mut().is_busy() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// One scripted agent process and the record of what it saw, over the shared peer in `testkit`.
fn agent_process(
    script: impl FnOnce(&mut testkit::acp::Peer) + Send + 'static,
) -> (Box<dyn mcp::Spawner>, std::sync::Arc<testkit::acp::Seen>) {
    let running = std::sync::Arc::new(std::sync::Mutex::new(testkit::acp::scripted(script)));
    let seen = match running.lock() {
        Ok(held) => held.seen(),
        Err(poisoned) => poisoned.into_inner().seen(),
    };
    let held = std::sync::Arc::clone(&running);
    let spawner = mcp::ScriptedProcess::new(move || {
        let mut running = match held.lock() {
            Ok(held) => held,
            Err(poisoned) => poisoned.into_inner(),
        };
        let (reader, writer) = running.start().map_err(mcp::BackendError::new)?;
        Ok(mcp::Started { reader, writer, ending: Box::new(|| {}) })
    });
    (Box::new(spawner), seen)
}

/// One batch the window is asked to run over its own channel, and the answer it gave.
fn call_channel(harness: &mut Harness, step: mcp::StepRequest) -> mcp::Answer {
    let mailbox = harness.app.mailbox.as_ref().expect("the mailbox comes with the channel");
    let answering = mailbox
        .post(mcp::Call::Dispatch(mcp::BatchRequest {
            steps: vec![step],
            product: None,
            atomic: true,
            dry_run: false,
            save: false,
        }))
        .expect("the channel takes the call");
    harness.frame();
    answering.take().expect("the frame answered the call")
}

/// One rename step, as a caller over the channel sends it.
fn rename_call(panel: Id, name: &str) -> mcp::StepRequest {
    mcp::StepRequest::new("node.rename", serde_json::json!({ "node": panel.get(), "name": name }))
}

#[test]
fn an_agent_process_turn_lands_one_undo_entry_and_the_panel_draws_its_calls() {
    // The door of ADR 0230 through the real frame: a configured agent process is started, told the
    // person's message, and it edits the document through the window's channel. Two batches arrive
    // while the turn is open — one lands, one is refused by the window — and the message is one undo
    // entry, because a batch that reaches the window inside a turn lands in the turn's scope. The
    // panel draws the calls and the refusal from the protocol's own messages, not from prose.
    let (mut harness, panel) = chat_fixture("frame-acp-turn");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    let folder = testkit::scratch_dir("frame-acp-turn-channel");
    assert!(harness.app.attach_channel(&folder, &harness.ctx), "the channel opens in a folder of its own");

    let (asking, want) = std::sync::mpsc::channel::<u8>();
    let (told, refuses) = std::sync::mpsc::channel::<String>();
    let (spawner, seen) = agent_process(move |peer| {
        let Some(session) = peer.open() else { return };
        let Some(prompt) = peer.read() else { return };
        peer.say(&session, "Renaming the side.");
        peer.update(
            &session,
            serde_json::json!({
                "sessionUpdate": "tool_call",
                "toolCallId": "t1",
                "title": "command_batch · node.rename",
                "kind": "edit",
                "status": "pending",
            }),
        );
        // The test performs the calls the agent is asking for, over the same channel a real process
        // would use, and hands back the sentence the window answered the second one with.
        if asking.send(1).is_err() {
            return;
        }
        if asking.send(2).is_err() {
            return;
        }
        let Ok(refusal) = refuses.recv_timeout(std::time::Duration::from_secs(5)) else { return };
        peer.update(
            &session,
            serde_json::json!({
                "sessionUpdate": "tool_call",
                "toolCallId": "t2",
                "title": "command_batch · node.rename",
                "kind": "edit",
                "status": "pending",
            }),
        );
        peer.update(
            &session,
            serde_json::json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": "t2",
                "status": "failed",
                "content": [{ "type": "content", "content": { "type": "text", "text": refusal } }],
            }),
        );
        peer.answer(&prompt, serde_json::json!({ "stopReason": "end_turn" }));
        let _ = told;
    });
    harness.app.chat_mut().backend = Some(Box::new(mcp::Acp::with_spawner(spawner)));

    harness.app.send_chat("rename the side".to_owned(), Lang::En);
    harness.frame();
    want.recv_timeout(std::time::Duration::from_secs(5)).expect("the process was given the message");
    let landed = call_channel(&mut harness, rename_call(panel, "Left"));
    assert!(!landed.failed(), "the first call landed: {:?}", landed.body());
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Left"), "the window did what the process asked");

    // A call that names no node is refused by the window, and the sentence it answered with is what
    // the process reports and the panel draws.
    let refused = call_channel(
        &mut harness,
        mcp::StepRequest::new("node.rename", serde_json::json!({ "node": 999_999, "name": "Ghost" })),
    );
    assert!(refused.failed(), "a call that names no node is refused: {:?}", refused.body());
    let sentence = refused.body()["refusal"]["error"].as_str().unwrap_or_default().to_owned();
    assert!(!sentence.is_empty(), "a refusal carries its own sentence: {:?}", refused.body());
    told.send(sentence.clone()).expect("the process hears what the window said");

    drive_agent_turn(&mut harness);
    assert!(!harness.app.chat_mut().is_busy(), "the turn ended with the process's answer");
    assert_eq!(seen.complaint(), None, "the process did what it was written to do");
    assert!(seen.method("session/prompt").is_some(), "the message reached the process as one prompt");

    let drawn: Vec<(mcp::Speaker, String)> =
        harness.app.chat_mut().conversation.lines().iter().map(|line| (line.speaker, line.text.clone())).collect();
    assert!(
        drawn.contains(&(mcp::Speaker::Tool, "command_batch · node.rename".to_owned())),
        "the panel drew the tool call: {drawn:?}"
    );
    assert!(
        drawn.iter().any(|(speaker, text)| *speaker == mcp::Speaker::Note && text.contains(&sentence)),
        "the panel drew the refusal the window gave: {drawn:?}"
    );

    // One message, one entry: the landed call is the whole of it, and the refused one wrote nothing.
    harness.app.tabs.active_mut().session.undo().expect("the whole message is one undo entry");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"), "one undo took the message back");
    harness.app.tabs.active_mut().session.undo().expect("the fixture's creation is the entry under it");
    assert!(panel_name(&harness, panel).is_none(), "the turn left exactly one entry");
}

#[test]
fn a_process_that_dies_mid_turn_leaves_the_document_as_the_last_batch_left_it() {
    // A process that exits with a turn open is a turn that stops: the batch that already landed is
    // the document, the panel says the process ended, and the history is one entry — a batch is all
    // or nothing in the window, so nothing is ever cut in half (ADR 0187, ADR 0230).
    let (mut harness, panel) = chat_fixture("frame-acp-dies");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    let folder = testkit::scratch_dir("frame-acp-dies-channel");
    assert!(harness.app.attach_channel(&folder, &harness.ctx), "the channel opens in a folder of its own");

    let (asking, want) = std::sync::mpsc::channel::<u8>();
    let (spawner, seen) = agent_process(move |peer| {
        let Some(session) = peer.open() else { return };
        let Some(_prompt) = peer.read() else { return };
        peer.say(&session, "Working.");
        // The process dies here, with the turn open and the prompt unanswered.
        let _ = asking.send(1);
    });
    harness.app.chat_mut().backend = Some(Box::new(mcp::Acp::with_spawner(spawner)));

    harness.app.send_chat("rename the side".to_owned(), Lang::En);
    harness.frame();
    want.recv_timeout(std::time::Duration::from_secs(5)).expect("the process was given the message");
    let landed = call_channel(&mut harness, rename_call(panel, "Left"));
    assert!(!landed.failed(), "the call landed before the process died: {:?}", landed.body());

    drive_agent_turn(&mut harness);
    assert!(!harness.app.chat_mut().is_busy(), "the turn ended when the process did");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Left"), "the document keeps the completed batch");
    let last = harness.app.chat_mut().conversation.lines().last().expect("the panel said something last");
    assert_eq!(last.speaker, mcp::Speaker::Error, "the ending is the panel's own backend error: {last:?}");
    assert!(last.text.contains("ended"), "and it says the process ended: {}", last.text);
    assert_eq!(seen.complaint(), None, "the client itself broke nothing");

    harness.app.tabs.active_mut().session.undo().expect("the landed batch is one entry");
    assert_eq!(panel_name(&harness, panel).as_deref(), Some("Side"), "one undo takes it back");
    harness.app.tabs.active_mut().session.undo().expect("the fixture's creation is the entry under it");
    assert!(panel_name(&harness, panel).is_none(), "the dead turn left no second entry");
}

/// A session with a root and a catalogue and nothing built, so a tab opens on an empty scene.
///
/// It is the scene the owner's report starts from: the fit has no bounds to work with, so the view
/// opens 1.2 m from the document's corner and cannot know where the model will be (X119).
fn empty_session() -> engine::Session {
    let root = model::Container::new(Id::new(1).expect("an id"), "Root", model::Placement::IDENTITY, Vec::new());
    let project = model::Project::new(root).expect("an empty project");
    engine::Session::with_directory(project, testkit::sample_catalog())
}

/// Builds one board whose base corner stands at `at` millimetres, through the typed create.
///
/// The command is the maker's own door (`panel.create.standard`), so the part arrives the way the
/// ribbon's build arrives: one revision, one rebuild and no gesture in flight (X119).
fn build_a_board(session: &mut engine::Session, name: &str, at: [f64; 3]) {
    let mm = testkit::millimetres;
    session
        .dispatch(
            engine::panel_cmds::CREATE_STANDARD_ID,
            &serde_json::json!({
                "parent": session.project().root().id(),
                "name": name,
                "material": testkit::sample_material_id(),
                "type": "wall",
                "at": at,
                "length": mm(600),
                "width": mm(720),
            }),
        )
        .expect("the typed create builds the board");
}

/// The world centre of everything the last rebuild drew.
fn scene_centre(harness: &Harness) -> geom::DVec3 {
    harness.app.tabs.active().scene_bounds().center().expect("the scene has geometry")
}

/// The cluster's own *Frame all* cell, which floats over the scene, not the View tab's copy.
fn cluster_frame_all(harness: &Harness) -> egui::Pos2 {
    let scene = harness.scene();
    harness
        .faces
        .iter()
        .filter(|(_, name, _)| name.starts_with(Message::ToolFrameAll.text(Lang::En)))
        .map(|(_, _, rect)| rect.center())
        .find(|at| scene.contains(*at))
        .unwrap_or_else(|| panic!("the view cluster offers Frame all: {:?}", harness.faces))
}

#[test]
fn a_view_nobody_framed_follows_the_model_it_was_built_into() {
    // X119, the owner's report: the view is fitted once, when the tab opens, and an empty scene has
    // no bounds — so a wardrobe built afterwards is drawn from 1.2 m at its base corner and the
    // orbit turns about a point that is not the model. A view nobody has framed follows the scene,
    // and the bar says that it moved.
    let mut harness = Harness::with_session("frame-fit-follows", empty_session());
    harness.settle();
    let opened = harness.camera();
    assert_eq!(opened.target(), geom::DVec3::ZERO, "an empty scene opens at the document's corner");
    assert!((opened.distance() - 1_200.0).abs() < 1.0e-6, "from the default 1.2 m: {}", opened.distance());
    assert!(!harness.drew(Message::StatusFitted.text(Lang::En)), "and nothing was fitted, so the bar is quiet");

    build_a_board(&mut harness.app.tabs.active_mut().session, "Side", [5_000.0, 0.0, 0.0]);
    harness.settle();

    let fitted = harness.camera();
    let centre = scene_centre(&harness);
    assert_ne!(fitted, opened, "the view followed the part built far outside it");
    assert!((fitted.target() - centre).length() < 1.0, "the orbit target is the framed centre: {fitted:?}");
    assert!(fitted.distance() > 1_200.0, "and the camera stands back far enough to hold it: {}", fitted.distance());
    assert!(
        harness.drew(Message::StatusFitted.text(Lang::En)),
        "the bar says the view was fitted: {:?}",
        harness.drawn
    );
}

#[test]
fn a_standard_view_centres_the_model_that_stands_away_from_the_origin() {
    // X121, the owner's report: «когда жму на виджете вид сверху или сбоку, то вид не центрируется
    // на центр сцены» — top and side kept the target the view happened to have, so a model standing
    // away from the empty scene's origin was framed at a corner. A standard view writes the target,
    // the projection and the distance that holds the scene, so the model lands in the middle.
    let mut harness = Harness::with_session("frame-view-standard-centres", empty_session());
    harness.settle();
    // Two boards: a near one that is the model, and a far one that the automatic fit (X119) has to
    // reach. Removing the far one leaves a model the view already holds, so nothing centres the view
    // on the person's behalf and the target stays where the union of the two was.
    build_a_board(&mut harness.app.tabs.active_mut().session, "Side", [600.0, 200.0, 0.0]);
    build_a_board(&mut harness.app.tabs.active_mut().session, "Far", [6_000.0, 4_000.0, 0.0]);
    harness.settle();
    harness.app.tabs.active_mut().session.undo().expect("the far board is one entry");
    harness.settle();

    let centre = scene_centre(&harness);
    assert!(
        (harness.camera().target() - centre).length() > 100.0,
        "the view still looks at the union the far board left: {:?} against {centre:?}",
        harness.camera().target()
    );

    harness.app.tabs.active_mut().apply_view_preset(ui::display::OpeningView::Top);
    harness.settle();

    let document = harness.app.tabs.active();
    let camera = document.camera();
    let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
    let aspect = f64::from(rect.width()) / f64::from(rect.height());
    let corners = document.scene_bounds().corners().expect("the board has eight corners");
    assert!((camera.target() - centre).length() < 1.0, "the top view looks at the model: {:?}", camera.target());
    assert!(camera.holds(&corners, aspect), "and holds the whole of it in {rect:?}");
    let ndc = camera.project_ndc(centre, aspect).expect("the model's centre is in front of the top view");
    assert!(ndc.x.abs() < 1.0e-6 && ndc.y.abs() < 1.0e-6, "the model's centre lands on the view's centre: {ndc:?}");
    assert!(matches!(camera.projection(), scene::Projection::Orthographic { .. }), "a top view is a plan");
}

#[test]
fn a_view_the_person_framed_is_left_alone_until_frame_all_asks_again() {
    // The other half of X119: the following fit is the tool's, not the person's. An orbit, a pan, a
    // zoom or *Frame all* makes the view theirs, and a part built outside it thereafter is drawn
    // from where they left the camera. *Frame all* stays the explicit act, reachable from the view
    // cluster and by its key.
    let mut harness = Harness::with_session("frame-fit-claimed", empty_session());
    harness.settle();
    build_a_board(&mut harness.app.tabs.active_mut().session, "Side", [5_000.0, 0.0, 0.0]);
    harness.settle();
    let fitted = harness.camera();
    assert!(fitted.distance() > 1_200.0, "the view followed the first part: {}", fitted.distance());

    // A middle drag orbits, which is the person's own act and claims the view.
    harness.drag(harness.scene().center(), egui::vec2(80.0, 0.0), egui::PointerButton::Middle);
    let orbited = harness.camera();
    assert_ne!(orbited, fitted, "the drag orbited the view");
    build_a_board(&mut harness.app.tabs.active_mut().session, "Back", [5_000.0, 4_000.0, 0.0]);
    harness.settle();
    assert_eq!(harness.camera(), orbited, "a part built outside a claimed view does not move it");

    // The key is the explicit act: it fits the claimed view on the whole scene, keeping the
    // direction the person left it in.
    harness.press(egui::Key::F, egui::Modifiers::NONE);
    let keyed = harness.camera();
    let centre = scene_centre(&harness);
    assert_ne!(keyed, orbited, "F reframed the claimed view");
    assert!((keyed.target() - centre).length() < 1.0, "on the scene's centre: {keyed:?}");
    assert!((keyed.yaw() - orbited.yaw()).abs() < 1.0e-9, "and kept the direction the drag left");

    // The cluster's own cell is the same act, so the control a person looks for among the view
    // controls is the one the key runs.
    harness.drag(harness.scene().center(), egui::vec2(-60.0, 20.0), egui::PointerButton::Middle);
    let turned = harness.camera();
    build_a_board(&mut harness.app.tabs.active_mut().session, "Top", [5_000.0, 4_000.0, 3_000.0]);
    harness.settle();
    assert_eq!(harness.camera(), turned, "the claimed view still does not follow");
    let cell = cluster_frame_all(&harness);
    harness.click(cell, egui::PointerButton::Primary);
    let clicked = harness.camera();
    assert_ne!(clicked, turned, "the cluster's Frame all reframed the view");
    let centre = scene_centre(&harness);
    assert!((clicked.target() - centre).length() < 1.0, "on the scene's centre: {clicked:?}");
}

#[test]
fn the_by_points_cell_takes_its_clicks_from_the_face_under_the_pointer() {
    // U126: the points are the snap resolver's own, so the first click may stand on a face, an edge
    // or a corner and no work plane is chosen before it. Three clicks on one face give a board whose
    // plane that face is, which is what the contour cell cannot do.
    let mut harness = Harness::with_session("points-face", body_and_ball_session());
    sketch_in_mode(&mut harness, model::SnapMode::Space);
    {
        let document = harness.app.tabs.active_mut();
        document.editor.cancel_drawing();
        document.editor.start_points(ui::PanelPoints::Three);
    }
    harness.settle();
    let project = harness.app.tabs.active().session.project();
    let boxed =
        project.object(Id::new(2).expect("the box id")).expect("the box").geometry().as_constructive().expect("a body");
    let [x, y] = boxed.contour().expect("a ring").bounds_micrometres().0.map(|value| value as f64 / 1000.0);
    // Three places on the body's top face: the first edge and the width the third fixes.
    let spots = [(x, y, 300.0), (x + 150.0, y, 300.0), (x, y + 120.0, 300.0)];
    for spot in spots {
        let at = gizmo_math::screen_point(harness.camera(), harness.scene(), geom::DVec3::from(spot))
            .expect("the spot is on screen");
        harness.run(vec![egui::Event::PointerMoved(at)]);
        let document = harness.app.tabs.active();
        let point = document.points_gizmo.hover_point().expect("the pointer names a place");
        assert!(
            (point[2].millimetres_f64() - 300.0).abs() < 0.01,
            "the point is on the face, not on the view plane: {point:?}"
        );
        assert!(
            document.points_gizmo.snap_kind().is_some_and(|kind| kind != model::SnapKind::Grid),
            "a face is a place of the scene, not the plane's grid"
        );
        let marker = document.points_gizmo.hover_screen().expect("the marker draws where the click lands");
        assert!((marker - at).length() < 0.5, "the marker stands on the point: {marker:?} against {at:?}");
        harness.click(at, egui::PointerButton::Primary);
        harness.settle();
    }
    // The third click finished the rectangle and asked for the commit; the commit is refused only
    // because this scene has no open frame to receive a part, and a refusal keeps the draft so the
    // maker can open one instead of drawing the board again.
    let document = harness.app.tabs.active();
    let draft = document.editor.points().expect("a refused commit keeps the points");
    assert_eq!(draft.points().len(), 3, "three clicks fixed the rectangle");
    assert!(draft.is_complete(), "and the rectangle is finished");
    assert_eq!(
        document.last_error.as_deref(),
        Some(Message::CreationNeedsProduct.text(Lang::En)),
        "a part is offered inside the open piece alone"
    );
}

/// One 700 x 500 x 18 board at the scene origin, with a catalogue: the drill's own scene.
///
/// A drilling needs a panel to cross before the engine will store it, so the sample scene — a shelf and
/// a front stacked on one box — is replaced by one board whose faces a test can aim at (K10).
fn drilled_board_session() -> engine::Session {
    let size = model::PanelNominalSize::new(testkit::millimetres(700), testkit::millimetres(500)).expect("a size");
    let board = model::Panel::new(
        Id::new(2).expect("id"),
        "Board",
        size,
        None,
        testkit::millimetres(18),
        model::Placement::IDENTITY,
    )
    .expect("a board");
    let root = model::Container::new(Id::new(1).expect("id"), "Root", model::Placement::IDENTITY, vec![board.into()]);
    let project = model::Project::new(root).expect("a project");
    engine::Session::with_directory(project, testkit::sample_catalog())
}

#[test]
fn the_drill_cell_takes_two_clicks_from_the_faces_under_the_pointer() {
    // K10: the first click names the hole's centre on a face and the second a point along its axis,
    // and the pair becomes one segment in one command. The mouth is the segment's origin and the
    // vector between the two clicked places is its axis, so neither is typed on a work plane. Ctrl
    // holds the free segment: a plain click on a panel names the face's phantom instead (U132).
    let mut harness = Harness::with_session("drill-face", drilled_board_session());
    harness.settle();
    let draft = ui::product_card::ProductDraft {
        envelope: Envelope::new(testkit::millimetres(900), testkit::millimetres(600), testkit::millimetres(720))
            .expect("a valid box"),
        class: ClassCode::GENERAL_PRODUCT,
    };
    harness.app.tabs.active_mut().create_product(draft, Lang::En).expect("create the frame");
    let before = harness.revision();
    if let Some(tab) = ui::toolbars::spec::tab("furniture") {
        harness.app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    harness.settle();
    // The points are the scene's own: 2.5D would put them on the drawing plane, and the second click
    // names a place on a side face that lies below it (ADR 0103, U119).
    {
        let document = harness.app.tabs.active_mut();
        // The side face of an 18 mm board is never far from one of its edges, and an edge capture
        // would answer a place on that edge instead of the face the hand means; the test turns it off
        // so the two clicks name the two faces it aimed at.
        let kinds = model::SnapKinds { edge: false, ..document.snaps() };
        document.set_snaps(crate::document::SnapChoice { kinds, mode: model::SnapMode::Space });
    }
    harness.settle();
    let cell = harness.face(Message::DrillingHint.text(Lang::En)).expect("the drill cell is on the strip");
    harness.click(cell, egui::PointerButton::Primary);
    {
        let document = harness.app.tabs.active();
        assert!(document.editor.drilling().is_some(), "the cell arms the drill");
        assert_eq!(document.session.project().revision(), before, "arming writes nothing");
    }
    // The mouth on the board's top face and a second place on its own end: one two-click gesture.
    let mouth = geom::DVec3::new(350.0, 250.0, 18.0);
    // Off the face's own midpoints and corners, so the snap names the face and not a place on its edge.
    let along = geom::DVec3::new(700.0, 120.0, 9.0);
    for (index, spot) in [mouth, along].into_iter().enumerate() {
        let at = gizmo_math::screen_point(harness.camera(), harness.scene(), spot).expect("the spot is on screen");
        harness.run_with(egui::Modifiers::CTRL, vec![egui::Event::PointerMoved(at)]);
        let hovered = harness
            .app
            .tabs
            .active()
            .drilling_gizmo
            .hover_point()
            .unwrap_or_else(|| panic!("click {index}: the pointer names a place"));
        let kind = harness.app.tabs.active().drilling_gizmo.snap_kind();
        assert!(
            (crate::scene_snap::world_point(hovered) - spot).length() < 0.5,
            "click {index}: the face under the pointer, not the view plane: {hovered:?} kind {kind:?}"
        );
        harness.click_with(at, egui::Modifiers::CTRL);
        harness.settle();
    }
    let document = harness.app.tabs.active();
    assert!(document.editor.drilling().is_none(), "the second click commits and ends the tool");
    assert_eq!(harness.revision().get(), before.get() + 1, "the segment is one command");
    let segment = document.session.project().drillings().first().map(|at| at.id()).expect("a segment");
    assert_eq!(document.editor.selected_nodes().first().copied(), Some(segment), "the new segment is selected");
    let stored = document.session.project().drilling(segment).expect("a drilling segment");
    assert_eq!(stored.placement().translation(), geom::DVec3::new(350.0, 250.0, 18.0), "the mouth is the origin");
    assert_eq!(
        stored.far().map(model::Bore::diameter),
        Some(testkit::millimetres(5)),
        "the card's default bore is the main one"
    );
    let axis = stored.placement().transform_vector(geom::DVec3::Z);
    assert!(
        geom::DVec3::new(350.0, -130.0, -9.0).normalize().abs_diff_eq(axis, 1.0e-6),
        "the axis is the vector between the two clicked places: {axis:?}"
    );
    let holes = engine::drilled_holes(document.session.project(), document.session.catalogue(), segment);
    assert_eq!(holes.len(), 1, "the axis crosses the board once");
    assert!(holes[0].is_through(), "the default card drills through, and the board's material is its reach");
}

#[test]
fn the_drills_shift_locks_the_axis_to_the_world_axis_the_hand_points_along() {
    // The drill's axis is a world direction, so Shift is not the work plane's lock: the second click
    // lands on the world axis through the mouth the hand points along, and the surface under the
    // pointer never overrides it (K10). Before this, the face candidate answered unchanged and a held
    // Shift did nothing at all — the axis stayed in the face's own plane.
    let mut harness = Harness::with_session("drill-lock", drilled_board_session());
    harness.settle();
    let mm = testkit::millimetres;
    let mouth = geom::DVec3::new(350.0, 250.0, 18.0);
    let mouth_at = gizmo_math::screen_point(harness.camera(), harness.scene(), mouth).expect("on screen");
    harness.app.tabs.active_mut().editor.start_drilling();
    harness.settle();
    // Ctrl keeps the free segment, whose axis is the second click's; without it the face's normal
    // would name the axis and there would be nothing to lock (U132).
    harness.click_with(mouth_at, egui::Modifiers::CTRL);
    harness.settle();
    assert_eq!(
        harness.app.tabs.active().editor.drilling().map(|draft| draft.points().len()),
        Some(1),
        "the first click names the mouth"
    );

    // The hand points down into the board, so the lock names the world axis the hole must take: the
    // mouth sits on the top face and the bore runs into the material below it.
    let over = mouth - geom::DVec3::new(0.0, 0.0, 120.0);
    let at = gizmo_math::screen_point(harness.camera(), harness.scene(), over).expect("on screen");
    harness.run_with(egui::Modifiers::SHIFT, vec![egui::Event::PointerMoved(at)]);
    let hovered = harness.app.tabs.active().drilling_gizmo.hover_point().expect("a locked place");
    let world = crate::scene_snap::world_point(hovered);
    let held = [world.x == mouth.x, world.y == mouth.y, world.z == mouth.z];
    assert_eq!(
        held.iter().filter(|same| **same).count(),
        2,
        "the lock keeps two of the mouth's coordinates: {world:?}"
    );
    assert!((world - mouth).length() > 1.0, "and the hand's own distance along the third: {world:?}");

    harness.click_with(at, egui::Modifiers::SHIFT);
    harness.settle();
    let document = harness.app.tabs.active();
    assert!(document.editor.drilling().is_none(), "the second click commits the segment");
    let segment = document.session.project().drillings().first().map(|at| at.id()).expect("a segment");
    let stored = document.session.project().drilling(segment).expect("a drilling segment");
    assert_eq!(stored.placement().translation(), mouth, "the mouth is the origin");
    let axis = stored.placement().transform_vector(geom::DVec3::Z);
    assert!(
        axis.abs_diff_eq(geom::DVec3::NEG_Z, 1.0e-9),
        "the locked axis is the world axis the hand named, exactly: {axis:?}"
    );
    assert_eq!(
        stored.far().map(model::Bore::diameter),
        Some(mm(5)),
        "the card's default bore is the main one and still drills"
    );
    let holes = engine::drilled_holes(document.session.project(), document.session.catalogue(), segment);
    assert_eq!(holes.len(), 1, "the perpendicular hole crosses the board once");
    assert!(holes[0].is_through(), "and leaves it, because the card's default bore is through");
}

#[test]
fn a_click_on_an_end_names_the_plane_and_the_phantom_runs_into_the_board() {
    // U132: the maker is asked nothing about the plane. The face under the click is a plate or an
    // end, the model knows which, and the line runs into the material along that face's normal for
    // the main bore's depth; the hand then slides the mouth on the face, the card prints the
    // offsets from its two edges, and the second click is the one undo entry.
    let mut harness = Harness::with_session("drill-phantom", drilled_board_session());
    harness.settle();
    let draft = ui::product_card::ProductDraft {
        envelope: Envelope::new(testkit::millimetres(900), testkit::millimetres(600), testkit::millimetres(720))
            .expect("a valid box"),
        class: ClassCode::GENERAL_PRODUCT,
    };
    harness.app.tabs.active_mut().create_product(draft, Lang::En).expect("create the frame");
    let before = harness.revision();
    {
        let document = harness.app.tabs.active_mut();
        // The end is 18 mm wide, so an edge capture would answer a place on its border instead of
        // the face the hand means; the test turns it off and aims at the middle of the end.
        let kinds = model::SnapKinds { edge: false, ..document.snaps() };
        document.set_snaps(crate::document::SnapChoice { kinds, mode: model::SnapMode::Space });
    }
    harness.settle();
    harness.app.tabs.active_mut().editor.start_drilling();
    {
        let draft = harness.app.tabs.active_mut().editor.drilling_mut().expect("the drill is armed");
        // The main bore's own depth is the phantom's length when the bore is blind (U132).
        draft.far_mut().set_kind(ui::BoreKind::Blind);
        draft.far_mut().set_depth(testkit::millimetres(30)).expect("a depth");
        draft.refresh_axis();
    }
    harness.settle();
    let end = geom::DVec3::new(700.0, 120.0, 9.0);
    let at = gizmo_math::screen_point(harness.camera(), harness.scene(), end).expect("the end is on screen");
    harness.click(at, egui::PointerButton::Primary);
    harness.settle();
    {
        let document = harness.app.tabs.active();
        let phantom = document.editor.drilling().expect("the click named the plane");
        assert!(phantom.plane().is_some(), "a click on a panel names its face");
        assert_eq!(phantom.points().len(), 2, "the line is drawn from the face's own normal");
        assert!(!phantom.is_finished(), "the next click is the commit, not a second point");
        let mouth = crate::scene_snap::world_point(phantom.points()[0]);
        let tip = crate::scene_snap::world_point(phantom.points()[1]);
        assert!((mouth - end).length() < 0.5, "the mouth is the clicked place: {mouth:?}");
        assert!(
            (tip - geom::DVec3::new(670.0, 120.0, 9.0)).length() < 0.5,
            "the line runs into the board along the end's inward normal for the main bore's depth: {tip:?}"
        );
    }

    // The hand slides the mouth on the face; the card prints where it stands from the two edges.
    let moved = geom::DVec3::new(700.0, 200.0, 9.0);
    let elsewhere = gizmo_math::screen_point(harness.camera(), harness.scene(), moved).expect("on screen");
    harness.hover(elsewhere);
    {
        let document = harness.app.tabs.active();
        let phantom = document.editor.drilling().expect("the phantom is still live");
        let offsets = phantom.offsets().expect("the mouth stands on a face");
        assert_eq!(offsets[0], testkit::millimetres(200), "the mouth's distance from the width's edge");
        assert_eq!(offsets[1], testkit::millimetres(9), "and from the face B it was clicked on");
        let view = document.tool_view(Lang::En).expect("the drill's card");
        let printed = |param: ui::ToolParam| view.rows.iter().find(|row| row.param == param).map(|row| row.value);
        assert_eq!(printed(ui::ToolParam::FirstOffset), Some(200.0), "the card reports the same place");
        assert_eq!(printed(ui::ToolParam::SecondOffset), Some(9.0));
    }

    harness.click(elsewhere, egui::PointerButton::Primary);
    harness.settle();
    let document = harness.app.tabs.active();
    assert!(document.editor.drilling().is_none(), "the second click commits and ends the tool");
    assert_eq!(harness.revision().get(), before.get() + 1, "the phantom is one command");
    let segment = document.session.project().drillings().first().map(|at| at.id()).expect("a segment");
    let stored = document.session.project().drilling(segment).expect("a drilling segment");
    assert_eq!(stored.placement().translation(), moved, "the mouth is where the hand left it");
    let axis = stored.placement().transform_vector(geom::DVec3::Z);
    assert!(axis.abs_diff_eq(geom::DVec3::NEG_X, 1.0e-9), "the axis is the end's own inward normal: {axis:?}");
    let holes = engine::drilled_holes(document.session.project(), document.session.catalogue(), segment);
    assert_eq!(holes.len(), 1, "the line crosses the board it starts on");
}

/// One board with one drilling line through it: the copy gesture's own scene (U132).
fn drilled_line_session() -> engine::Session {
    let size = model::PanelNominalSize::new(testkit::millimetres(700), testkit::millimetres(500)).expect("a size");
    let board = model::Panel::new(
        Id::new(2).expect("id"),
        "Board",
        size,
        None,
        testkit::millimetres(18),
        model::Placement::IDENTITY,
    )
    .expect("a board");
    let spec = model::DrillingSpec::new(
        None,
        Some(model::Bore::through(testkit::millimetres(5)).expect("a bore")),
        testkit::millimetres(10),
        true,
    )
    .expect("a line's numbers");
    let down = geom::DQuat::from_rotation_arc(geom::DVec3::Z, geom::DVec3::NEG_Z);
    let line = model::DrillingSegment::new(
        Id::new(3).expect("id"),
        "Drill",
        model::Placement::new(geom::DVec3::new(350.0, 250.0, 18.0), down).expect("a line"),
        spec,
    )
    .expect("a line");
    let root = model::Container::new(
        Id::new(1).expect("id"),
        "Root",
        model::Placement::IDENTITY,
        vec![board.into(), line.into()],
    );
    let project = model::Project::new(root).expect("a project");
    engine::Session::with_directory(project, testkit::sample_catalog())
}

#[test]
fn alt_drag_copies_a_drilling_line_as_one_edit() {
    // U132: Alt+drag on a line carries a copy of it, the copy follows the hand, and the release
    // writes the duplicate and its place together — one operation, one undo entry. The copy keeps
    // every attribute of the original, because it is the original duplicated.
    let mut harness = Harness::with_session("drill-copy", drilled_line_session());
    harness.settle();
    let before = harness.revision();
    let mouth = geom::DVec3::new(350.0, 250.0, 18.0);
    let target = geom::DVec3::new(400.0, 300.0, 18.0);
    let from = gizmo_math::screen_point(harness.camera(), harness.scene(), mouth).expect("the line is on screen");
    let to = gizmo_math::screen_point(harness.camera(), harness.scene(), target).expect("the place is on screen");
    let alt = egui::Modifiers::ALT;
    harness.run_with(alt, vec![egui::Event::PointerMoved(from)]);
    harness.run_with(
        alt,
        vec![egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: alt,
        }],
    );
    harness.run_with(alt, vec![egui::Event::PointerMoved(to)]);
    // A frame or two of travel so the drag is the gesture and not a click on the line.
    harness.run_with(alt, vec![egui::Event::PointerMoved(to + egui::vec2(6.0, 0.0))]);
    harness.run_with(alt, vec![egui::Event::PointerMoved(to)]);
    assert!(harness.app.tabs.active().drill_copy.is_active(), "the drag carries a copy");
    assert_eq!(harness.revision(), before, "nothing is written while the hand moves");
    harness.run(vec![egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    harness.settle();
    let document = harness.app.tabs.active();
    assert!(!document.drill_copy.is_active(), "the release ends the copy");
    let lines: Vec<_> = document.session.project().drillings().into_iter().map(|at| at.id()).collect();
    assert_eq!(lines.len(), 2, "the original stands and its copy joins it");
    let copy = *lines.iter().find(|id| **id != Id::new(3).expect("id")).expect("the copy");
    let stored = document.session.project().drilling(copy).expect("a drilling segment");
    assert_eq!(stored.placement().translation(), target, "the copy stands where the hand left it");
    assert_eq!(stored.far().map(model::Bore::diameter), Some(testkit::millimetres(5)), "the same main bore");
    assert_eq!(stored.length(), testkit::millimetres(10), "and the same line length");
    assert_eq!(document.editor.selected_nodes().first().copied(), Some(copy), "the copy is what is selected");

    // One operation, one undo entry: the duplicate and its place were written inside one edit.
    let original = document.session.project().drilling(Id::new(3).expect("id")).expect("the original");
    let at = original.placement().translation();
    let document = harness.app.tabs.active_mut();
    document.session.undo().expect("undo the copy");
    let left: Vec<_> = document.session.project().drillings().into_iter().map(|at| at.id()).collect();
    assert_eq!(left, [Id::new(3).expect("id")], "the copy went and the original stands");
    let original = document.session.project().drilling(Id::new(3).expect("id")).expect("the original");
    assert_eq!(original.placement().translation(), at, "and the original never left its place");
    assert!(!document.session.can_undo(), "the whole copy was one entry");
}

#[test]
fn a_refused_drilling_commit_keeps_the_mouth_and_re_opens_the_axis() {
    // A refusal is the axis' own — it crossed no panel, or left no panel behind the first — so the
    // tool keeps the mouth and the card's numbers and asks for the direction again. Before this the
    // draft stayed finished, no further click changed it and the tool card sat there spent (K10).
    let mut harness = Harness::with_session("drill-refused", drilled_board_session());
    harness.settle();
    let before = harness.revision();
    let mouth = [testkit::millimetres(100), testkit::millimetres(100), testkit::millimetres(-5)];
    let axis = [testkit::millimetres(100), testkit::millimetres(100), testkit::millimetres(40)];
    let refusal = {
        let document = harness.app.tabs.active_mut();
        document.editor.start_drilling();
        assert!(document.editor.selected_nodes().is_empty(), "the drill tool clears the previous selection");
        document.editor.drilling_push(mouth).expect("the mouth under the board");
        document.editor.drilling_push(axis).expect("a point up the axis");
        // A response bore behind a start under the board: nothing stands there to drill.
        let draft = document.editor.drilling_mut().expect("an armed drill");
        draft.far_mut().set_kind(ui::BoreKind::Absent);
        draft.near_mut().set_kind(ui::BoreKind::Through);
        document.commit_drilling(Lang::En).expect_err("a response bore with nothing behind is refused")
    };
    assert!(refusal.contains("response bore"), "the sentence names the bore that points at nothing: {refusal}");
    assert!(refusal.contains("crosses no panel"), "{refusal}");
    assert_eq!(harness.revision(), before, "the refusal wrote nothing");
    {
        let document = harness.app.tabs.active();
        let draft = document.editor.drilling().expect("the tool is still armed");
        assert_eq!(draft.points(), [mouth], "the mouth is kept and the axis is re-opened");
        assert!(document.editor.selected_nodes().is_empty(), "and a refusal selects nothing");
    }

    // The next click names the direction again, and the same board can be drilled through.
    {
        let document = harness.app.tabs.active_mut();
        document.editor.drilling_mut().expect("an armed drill").near_mut().set_kind(ui::BoreKind::Absent);
        document.editor.drilling_mut().expect("an armed drill").far_mut().set_kind(ui::BoreKind::Through);
        document.editor.drilling_push(axis).expect("a point up the axis");
    }
    harness.app.tabs.active_mut().commit_drilling(Lang::En).expect("the corrected segment commits");
    assert!(harness.revision() > before, "one command stores it");
    let document = harness.app.tabs.active();
    assert!(document.editor.drilling().is_none(), "the commit ends the tool");
    let segment = document.session.project().drillings().first().map(|at| at.id()).expect("a segment");
    assert_eq!(document.editor.selected_nodes(), [segment], "the new segment is selected");
}

#[test]
fn a_drilling_is_drawn_as_one_depth_tested_axis_and_a_wire_cylinder_per_bore() {
    // A drilling draws no body (ADR 0272), so the frame draws its picture: the segment's axis and, per
    // bore, a wire cylinder of two rings and four walls. They are chains of the frame's batched line
    // pass, which the GPU depth-tests, so a bore inside a board is hidden by the board and a kitchen
    // of hundreds of lines costs one draw call. Screen-space polygons built per frame were 31 444
    // shapes and a scribble of half-transparent hoops over the boards (I4, measured 2026-12-12).
    let session = crate::scene_build::confirmat_session();
    let mut harness = Harness::with_session("drilled-scene", session);
    harness.settle();
    let project = harness.app.tabs.active().session.project();
    let line = project.drillings().first().map(|at| at.id()).expect("a segment");
    let length = project.drilling(line).expect("the line").length().millimetres_f64();
    let frame = harness.app.tabs.active().frame();
    let chains: Vec<&scene::Polyline> = frame.polylines().iter().filter(|polyline| polyline.id == line).collect();
    // The axis, then two bores of two rings and four walls each.
    assert_eq!(chains.len(), 1 + 2 * 6, "the axis and one wire cylinder per bore");
    let axis = chains.first().expect("the axis chain");
    assert_eq!(axis.points.len(), 2, "the axis is the segment's own ends");
    let mm = testkit::millimetres;
    let start = project.world_placement(line).expect("a world frame").translation();
    let end = axis.world_transform.transform_point3(axis.points[1]);
    let drawn = (end - start).length();
    assert!(
        (drawn - length).abs() < 1.0e-9,
        "the axis is the line the document stores and not stretched to a board it reaches: {drawn}"
    );
    let ring = chains.get(1).expect("the main bore's mouth ring");
    assert_eq!(ring.points.len(), crate::scene_build::BORE_RING_STEPS, "a bore ring is drawn as a circle");
    for point in ring.points.iter() {
        let radius = ring.world_transform.transform_point3(*point).distance(start);
        assert!((radius - mm(5).millimetres_f64() / 2.0).abs() < 1.0e-6, "the ring is the bore's radius: {radius}");
    }
}

#[test]
fn a_click_on_the_line_picks_it_and_the_placement_command_moves_it() {
    // U131, refined by X157: a drilling draws no body, so the line's own projection is what a click
    // picks where the line is visible — here at its mouth on the board's top face, where U131 used
    // to pick a line hidden inside the material and take the click from the surface. Once selected
    // it is a node like any other: the ordinary placement command moves the line, and the picture
    // and the derived holes follow it.
    let mut harness = Harness::with_session("drill-pick", drilled_line_session());
    harness.settle();
    // The tree selects a node when the tab opens; the click below is what must select the line.
    harness.app.tabs.active_mut().editor.select_node(None);
    harness.settle();
    let line = {
        let document = harness.app.tabs.active();
        assert!(document.editor.selected_nodes().is_empty(), "nothing is selected to begin with");
        let shape = document.drilling_shapes.first().expect("the scene draws its line");
        let start = shape.placement.translation();
        let at = gizmo_math::screen_point(harness.camera(), harness.scene(), start).expect("the line is on screen");
        let line = shape.id;
        harness.click(at, egui::PointerButton::Primary);
        line
    };
    harness.settle();
    assert_eq!(harness.selected(), vec![line], "a click on the visible line selects the line");

    let before = harness.revision();
    let placement = harness.app.tabs.active().session.project().world_placement(line).expect("a world frame");
    let moved = model::Placement::new(placement.translation() + geom::DVec3::new(40.0, 0.0, 0.0), placement.rotation())
        .expect("a rigid frame");
    let params = engine::NodePlacementSetMany {
        placements: vec![engine::NodePlacement { node: line, placement: moved }],
        unmeasured: true,
    };
    harness
        .app
        .tabs
        .active_mut()
        .session
        .dispatch(engine::node_cmds::NODE_PLACEMENT_SET_MANY_ID, &serde_json::to_value(params).expect("params"))
        .expect("the placement command moves the line");
    assert_eq!(harness.revision(), before.checked_next().expect("a revision"), "one undo entry");
    harness.settle();
    let document = harness.app.tabs.active();
    assert_eq!(document.session.project().world_placement(line), Some(moved), "the line moved");
    let shape = document.drilling_shapes.first().expect("the picture follows the line");
    assert!(
        shape.placement.translation().abs_diff_eq(moved.translation(), 1.0e-9),
        "the overlay is drawn where the document puts the line"
    );
}

#[test]
fn the_by_points_card_offers_the_class_and_the_rings_finish_and_commits_one_board() {
    // U126: the class is chosen on the card before the first click, the ring's finish appears once
    // the ring holds enough points, and one finish is one `panel.create`.
    let mut harness = Harness::new("points-card");
    harness.settle();
    let draft = ui::product_card::ProductDraft {
        envelope: Envelope::new(testkit::millimetres(900), testkit::millimetres(600), testkit::millimetres(720))
            .expect("a valid box"),
        class: ClassCode::GENERAL_PRODUCT,
    };
    harness.app.tabs.active_mut().create_product(draft, Lang::En).expect("create the frame");
    let product = harness.app.tabs.active().session.active_product().expect("the frame is open");
    let before = harness.revision();
    let mm = testkit::millimetres;
    // The cell lives on the Furniture tab and its first method is the three-point board.
    if let Some(tab) = ui::toolbars::spec::tab("furniture") {
        harness.app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    harness.settle();
    let hint = Message::ToolMethodName
        .with(Lang::En, [Message::ToolPanelPoints.text(Lang::En), Message::PanelPointsThree.text(Lang::En)]);
    let cell = harness.face(&hint).expect("the by-points cell is on the strip");
    harness.click(cell, egui::PointerButton::Primary);
    let document = harness.app.tabs.active();
    assert_eq!(
        document.editor.points().map(ui::PointsDraft::method),
        Some(ui::PanelPoints::Three),
        "the cell arms the three-point method"
    );
    assert_eq!(document.session.project().revision(), before, "arming writes nothing");
    harness.app.tabs.active_mut().editor.cancel_points();
    let ctx = harness.context();
    {
        let document = harness.app.tabs.active_mut();
        document.editor.start_points(ui::PanelPoints::Ring);
        let view = document.card_view(Lang::En).expect("the ring's card");
        assert_eq!(view.choices.len(), 1, "the class row");
        assert_eq!(
            view.choices[0].options,
            vec![Message::PanelPointsFromPlane, Message::ToolPost, Message::ToolShelf, Message::ToolWall],
            "the plane's role first, then the three roles by name"
        );
        assert_eq!(view.commit, ui::ToolCommit::Gesture, "no finish before the ring can be closed");
        for corner in [(0, 0, 0), (600, 0, 0), (0, 400, 0)] {
            document.editor.points_push([mm(corner.0), mm(corner.1), mm(corner.2)]).expect("a corner");
        }
        let view = document.card_view(Lang::En).expect("the ring's card");
        assert!(
            matches!(view.commit, ui::ToolCommit::Pair { apply: Message::FinishEnter, .. }),
            "three points are enough for the finish"
        );
        // The class row is a menu key: a press chooses a role instead of the plane's own answer.
        document.apply_tool_outcome(
            &ctx,
            ui::ToolOutcome { pick: Some(ui::ToolPick { row: 0, option: 3 }), ..Default::default() },
        );
        assert_eq!(document.editor.points().and_then(ui::PointsDraft::class), Some(ClassCode::BACK_PANEL));
        document.commit_points(Lang::En).expect("the finish cuts the board");
    }
    let document = harness.app.tabs.active();
    assert!(document.editor.points().is_none(), "the commit ends the tool");
    assert_eq!(harness.revision().get(), before.get() + 1, "the board is one command");
    let board = *document.editor.selected_nodes().first().expect("the board is selected");
    assert_eq!(document.session.project().parent_of(board), Some(product), "it lands in the open frame");
    let panel = document.session.project().panel(board).expect("a panel");
    assert!(panel.is_contour(), "the ring is the outline");
    assert_eq!(panel.outline_contour().expect("ring").segments().count(), 3, "three points enclose a triangle");
    assert_eq!(
        document.session.project().class(board),
        Some(ClassCode::BACK_PANEL),
        "the card's class is the one the board carries"
    );
    assert!(document.session.can_undo(), "and one undo entry");
}

// ── The material window (Y14) ────────────────────────────────────────────────

/// The library the harness's workspace folder holds: the file the material window writes.
fn material_store(harness: &Harness) -> materials::Store {
    let folder = harness.path.parent().expect("the workspace file has a folder");
    materials::Store::at(folder.to_path_buf())
}

/// The middle of the text the last frame drew for `label`, so a test presses what a person reads.
fn drawn_point(harness: &Harness, label: &str) -> egui::Pos2 {
    harness
        .drawn_rects
        .iter()
        .find(|(_, text)| text == label)
        .map(|(rect, _)| rect.center())
        .unwrap_or_else(|| panic!("the frame never drew `{label}`"))
}

/// The point of a label inside the material window: the window is drawn after the chrome, so the
/// last matching text is its own when a header label shares the word.
fn material_point(harness: &Harness, label: &str) -> egui::Pos2 {
    harness
        .drawn_rects
        .iter()
        .rev()
        .find(|(_, text)| text == label)
        .map(|(rect, _)| rect.center())
        .unwrap_or_else(|| panic!("the frame never drew `{label}` in the material window"))
}

/// The middle of an accessible button inside the material window, for an icon-only action (U204).
fn material_control(harness: &Harness, label: &str) -> egui::Pos2 {
    harness
        .control(egui::accesskit::Role::Button, label)
        .unwrap_or_else(|| panic!("the frame never drew the material control `{label}`"))
}

/// Creates one Surface draft through the typed Create asset menu, the way a person does.
fn create_surface(harness: &mut Harness) {
    harness.settle();
    harness.click(
        drawn_point(harness, &format!("{} ▾", Message::MaterialsCreateAsset.text(Lang::En))),
        egui::PointerButton::Primary,
    );
    harness.settle();
    harness.click(material_point(harness, Message::SectionSurface.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
}

/// Writes one opaque texel as a PNG, so a chosen picture is a file the library reads.
fn write_scan(path: &std::path::Path, texel: [u8; 4]) {
    let file = std::fs::File::create(path).expect("a fresh file");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("a PNG header");
    writer.write_image_data(&texel).expect("the texel");
}

/// A record of one matte board, built the way the crate builds one.
fn board(id: u32, name: &str, colour: [f32; 3]) -> materials::Material {
    let id = materials::MaterialId::new(id).expect("a non-zero id");
    let base = materials::Base::matte(colour).expect("a board");
    materials::Material::of_base(id, name, base).expect("a record")
}

/// A session whose one panel wears `material`, so a record's fate is read off the frame.
fn session_wearing(material: u32, library: materials::Library) -> engine::Session {
    let mut project = testkit::sample_project();
    let panel = Id::new(2).expect("the fixture's panel");
    let worn = model::MaterialRef::new(material).expect("a non-zero material");
    project.set_node_material(panel, Some(model::Appearance::base_only(worn))).expect("a panel wears one record");
    engine::Session::new(project).with_materials(library)
}

/// The colour the frame drew `panel` with, which is the record it names or the placeholder.
fn panel_colour(harness: &Harness, panel: Id) -> [f32; 4] {
    harness
        .app
        .tabs
        .active()
        .drawn_frame()
        .drawables()
        .iter()
        .find(|drawable| drawable.id == panel)
        .map(|drawable| drawable.color)
        .expect("the panel is drawn")
}

/// Writes a small workspace library with a nested folder and a decor picture, then reloads it.
fn library_with_nested_folder(harness: &mut Harness) -> materials::Store {
    let store = material_store(harness);
    std::fs::create_dir_all(store.textures()).expect("the textures folder");
    write_scan(&store.textures().join("oak.png"), [0x6d, 0x4b, 0x2a, 0xff]);
    let decor = materials::Decor::new(
        "textures/oak.png",
        units::Length::from_millimetres(600).expect("a length"),
        materials::Turns::ALONG,
    )
    .expect("a decor");
    let base = materials::Base::matte([0.62, 0.42, 0.22]).expect("a board").with_decor(Some(decor));
    let oak = materials::Material::of_base(materials::MaterialId::new(1).expect("id"), "Oak", base)
        .expect("a record")
        .with_group("Wood/Veneer")
        .expect("a folder");
    let steel = board(2, "Steel", [0.7, 0.72, 0.74]);
    let library = materials::Library::new([oak, steel])
        .expect("two records")
        .with_folder("Wood/Veneer/Unused")
        .expect("an empty nested folder");
    store.write(&library).expect("the workspace library writes");
    harness.app.reload_materials();
    store
}

/// Folds the standard library in the tree so the workspace library is in view.
fn collapse_standard_library(harness: &mut Harness) {
    let rect = harness
        .drawn_rects
        .iter()
        .rev()
        .find(|(_, text)| text.starts_with("Standard library ("))
        .map(|(rect, _)| *rect)
        .expect("the standard library header is drawn");
    let chevron = egui::pos2(rect.left() - 10.0, rect.center().y);
    harness.click(chevron, egui::PointerButton::Primary);
    harness.settle();
}

/// Removes `chars` characters before the caret, then types `text` into the focused field.
fn replace_focused_text(harness: &mut Harness, chars: usize, text: &str) {
    for _ in 0..chars {
        harness.press(egui::Key::Backspace, egui::Modifiers::NONE);
    }
    type_text(harness, text);
    harness.settle();
}

#[test]
fn the_tree_renames_a_nested_folder_and_writes_it_with_a_backup() {
    let mut harness = Harness::new("frame-materials-rename-folder");
    let store = library_with_nested_folder(&mut harness);
    let revision = harness.revision();
    harness.app.material_window.open();
    harness.settle();
    collapse_standard_library(&mut harness);
    assert!(harness.drew("Veneer (1)"), "the nested folder is listed: {:?}", harness.drawn);
    let veneer = material_point(&harness, "Veneer (1)");
    harness.click(veneer, egui::PointerButton::Primary);
    assert!(
        harness.drew("Create in: Workspace library / Wood / Veneer"),
        "selecting the folder scopes creation to it: {:?}",
        harness.drawn
    );
    let rename = material_control(&harness, Message::MaterialsRenameNode.text(Lang::En));
    harness.click(rename, egui::PointerButton::Primary);
    harness.settle();
    replace_focused_text(&mut harness, "Wood/Veneer".chars().count(), "Panels");
    harness
        .click(material_point(&harness, Message::MaterialsRenameConfirm.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();

    let library = store.read().expect("the renamed library reads");
    assert_eq!(
        library.get(materials::MaterialId::new(1).expect("id")).and_then(materials::Material::group),
        Some("Wood/Panels")
    );
    assert!(library.folders().iter().any(|folder| folder == "Wood/Panels/Unused"), "nested empty folders move too");
    assert!(store.library_path().with_file_name("library.json.bak").is_file(), "the old library is kept");
    assert_eq!(harness.revision(), revision, "renaming a folder moves no document");
    assert!(harness.drew("Panels (1)"), "the tree lists the renamed folder: {:?}", harness.drawn);
    let status = harness.app.material_window.status().expect("the window says where it landed");
    assert!(status.contains("Wood/Panels"), "target feedback names the new path: {status}");
    assert!(!store.root().join(".library.json.tmp").exists(), "no temporary file is left behind");
}

#[test]
fn the_tree_renames_a_material_and_refuses_a_duplicate_name() {
    let mut harness = Harness::new("frame-materials-rename-material");
    let store = library_with_nested_folder(&mut harness);
    harness.app.material_window.open();
    harness.settle();
    collapse_standard_library(&mut harness);
    let oak = material_point(&harness, "Oak");
    harness.click(oak, egui::PointerButton::Primary);
    harness.settle();
    harness
        .click(material_control(&harness, Message::MaterialsRenameNode.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    replace_focused_text(&mut harness, "Oak".chars().count(), "Golden Oak");
    harness
        .click(material_point(&harness, Message::MaterialsRenameConfirm.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    let library = store.read().expect("the renamed library reads");
    assert_eq!(
        library.get(materials::MaterialId::new(1).expect("id")).map(materials::Material::name),
        Some("Golden Oak")
    );
    assert_eq!(
        harness.app.material_window.draft().map(|record| record.name().to_owned()),
        Some("Golden Oak".to_owned()),
        "the open draft takes the renamed name"
    );
    let status = harness.app.material_window.status().expect("target feedback");
    assert!(status.contains("Golden Oak"), "{status}");

    // A duplicate name is refused with a sentence and the library is not written again.
    let before = std::fs::read(store.library_path()).expect("the library file");
    harness
        .click(material_control(&harness, Message::MaterialsRenameNode.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    replace_focused_text(&mut harness, "Golden Oak".chars().count(), "Steel");
    harness
        .click(material_point(&harness, Message::MaterialsRenameConfirm.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.drew("Steel"), "the refusal names the duplicate");
    assert!(
        harness.app.material_window.notice().is_some_and(|notice| notice.contains("Steel")),
        "the sentence names the record: {:?}",
        harness.app.material_window.notice()
    );
    assert_eq!(std::fs::read(store.library_path()).expect("the file is untouched"), before, "a refusal writes nothing");
}

#[test]
fn an_external_library_is_renamed_from_the_tree_and_rewritten_in_its_manifest() {
    let mut harness = Harness::new("frame-materials-rename-library");
    let folder = harness.path.parent().expect("the workspace folder").join("Kitchen Set");
    let external = materials::Store::at(&folder);
    external
        .write(&materials::Library::new([board(1, "External oak", [0.45, 0.30, 0.15])]).expect("one record"))
        .expect("the external library");
    harness.app.take_material_library(folder);
    harness.settle();
    harness.app.material_window.open();
    harness.settle();
    collapse_standard_library(&mut harness);
    assert!(harness.drew("Kitchen Set (1)"), "the connected library is listed: {:?}", harness.drawn);
    harness.click(material_point(&harness, "Kitchen Set (1)"), egui::PointerButton::Primary);
    harness.settle();
    harness
        .click(material_control(&harness, Message::MaterialsRenameNode.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    replace_focused_text(&mut harness, "Kitchen Set".chars().count(), "Oak set");
    harness
        .click(material_point(&harness, Message::MaterialsRenameConfirm.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    let connections = material_store(&harness).read_connections().expect("connections read");
    assert_eq!(connections.len(), 1);
    assert_eq!(connections[0].name(), "Oak set");
    assert!(harness.drew("Oak set (1)"), "the tree shows the new name: {:?}", harness.drawn);
    let status = harness.app.material_window.status().expect("target feedback");
    assert!(status.contains("Oak set"), "{status}");
}

#[test]
fn save_library_as_writes_a_package_from_the_window_and_refuses_a_conflicting_target() {
    let mut harness = Harness::new("frame-materials-save-as");
    let store = library_with_nested_folder(&mut harness);
    harness.app.material_window.open();
    harness.settle();
    let out = testkit::scratch_dir("frame-materials-save-as-out").join("shared");
    harness.click(
        material_control(&harness, Message::MaterialsSaveLibraryAs.text(Lang::En)),
        egui::PointerButton::Primary,
    );
    assert!(harness.app.picker.answer(Some(out.clone())), "the folder picker is up");
    harness.settle();
    assert!(
        out.join("library.json").is_file() && out.join("textures/oak.png").is_file(),
        "the package is a folder with the same layout"
    );
    assert_eq!(
        material_store(&harness).read().expect("the workspace library is not changed"),
        store.read().expect("the workspace library"),
        "save-as leaves the workspace library alone"
    );
    let status = harness.app.material_window.status().expect("target feedback names the package");
    assert!(status.contains("shared"), "{status}");

    let before = std::fs::read(out.join("library.json")).expect("the package manifest");
    harness.click(
        material_control(&harness, Message::MaterialsSaveLibraryAs.text(Lang::En)),
        egui::PointerButton::Primary,
    );
    assert!(harness.app.picker.answer(Some(out.clone())));
    harness.settle();
    assert!(
        harness.app.material_window.notice().is_some_and(|notice| notice.contains("library.json")),
        "a conflicting target is refused: {:?}",
        harness.app.material_window.notice()
    );
    assert_eq!(std::fs::read(out.join("library.json")).expect("the package manifest"), before);
}

#[test]
fn library_archive_export_and_import_use_the_menu_and_the_same_layout() {
    let mut harness = Harness::new("frame-materials-archive");
    let store = library_with_nested_folder(&mut harness);
    let revision = harness.revision();
    harness.app.material_window.open();
    harness.settle();
    let out_dir = testkit::scratch_dir("frame-materials-archive-out");
    harness.click(
        material_control(&harness, Message::MaterialsLibraryMenu.text(Lang::En).trim_end_matches(" ▾")),
        egui::PointerButton::Primary,
    );
    harness.settle();
    assert!(harness.drew(Message::MaterialsExportArchive.text(Lang::En)), "the menu lists export: {:?}", harness.drawn);
    harness
        .click(material_point(&harness, Message::MaterialsExportArchive.text(Lang::En)), egui::PointerButton::Primary);
    let typed = out_dir.join("shop");
    assert!(harness.app.picker.answer(Some(typed)), "the save picker is up");
    harness.settle();
    let archive = out_dir.join("shop.zip");
    assert!(archive.is_file(), "the archive carries the .zip extension");
    let status = harness.app.material_window.status().expect("target feedback");
    assert!(status.contains("shop.zip"), "{status}");
    assert_eq!(harness.revision(), revision, "exporting moves no document");

    harness.click(
        material_control(&harness, Message::MaterialsLibraryMenu.text(Lang::En).trim_end_matches(" ▾")),
        egui::PointerButton::Primary,
    );
    harness.settle();
    harness
        .click(material_point(&harness, Message::MaterialsImportArchive.text(Lang::En)), egui::PointerButton::Primary);
    assert!(harness.app.picker.answer(Some(archive)), "the import picker is up");
    harness.settle();
    let connections = store.read_connections().expect("connections read");
    assert_eq!(connections.len(), 1, "the imported archive is connected as an external library");
    let catalog = harness.app.tabs.active().session.materials().clone();
    assert!(
        catalog.records().any(|record| record.name() == "Oak" && record.id().get() >= 2_000_000),
        "the imported package's records reach the catalog read-only"
    );
    let status = harness.app.material_window.status().expect("target feedback");
    assert!(status.contains("imported"), "{status}");
    assert_eq!(harness.revision(), revision, "importing moves no document");
}

#[test]
fn a_texture_is_renamed_from_the_textures_tab_and_records_follow() {
    let mut harness = Harness::new("frame-materials-rename-texture");
    let store = library_with_nested_folder(&mut harness);
    harness.app.material_window.open();
    harness.settle();
    harness.click(material_point(&harness, Message::MaterialsTabTextures.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    harness.click(material_point(&harness, "oak.png"), egui::PointerButton::Primary);
    harness.settle();
    assert!(
        harness.control(egui::accesskit::Role::Button, Message::MaterialsTextureRename.text(Lang::En)).is_some(),
        "the texture action is drawn"
    );
    harness.click(
        material_control(&harness, Message::MaterialsTextureRename.text(Lang::En)),
        egui::PointerButton::Primary,
    );
    harness.settle();
    replace_focused_text(&mut harness, "oak.png".chars().count(), "oak-natural");
    harness
        .click(material_point(&harness, Message::MaterialsRenameConfirm.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    assert!(store.textures().join("oak-natural.png").is_file(), "the picture is renamed under textures/");
    assert!(!store.textures().join("oak.png").exists(), "the old file is gone");
    let library = store.read().expect("the library reads");
    let record = library.get(materials::MaterialId::new(1).expect("id")).expect("the record");
    assert_eq!(
        record.base().and_then(materials::Base::decor).map(materials::Decor::picture),
        Some("textures/oak-natural.png"),
        "the record was rewritten to the new relative path"
    );
    assert!(store.library_path().with_file_name("library.json.bak").is_file(), "the old library is kept");
    let status = harness.app.material_window.status().expect("target feedback");
    assert!(status.contains("oak-natural.png"), "{status}");
}

#[test]
fn the_emboss_card_turns_relief_on_in_the_draft_and_never_writes_by_itself() {
    // U201: the Surface inspector's Emboss card edits the draft (preset, depth, tile, angle, seed,
    // roughness, contrast, custom settings); nothing is written until Save.
    let mut harness = Harness::new("frame-material-emboss-card");
    let _store = library_with_nested_folder(&mut harness);
    let revision = harness.revision();
    harness.app.material_window.open();
    harness.settle();
    collapse_standard_library(&mut harness);
    harness.click(material_point(&harness, "Oak"), egui::PointerButton::Primary);
    harness.settle();
    // The Emboss card sits under the base, decor, relief and coat cards: scroll the field column
    // to its end (the scroll is bounded and the pointer stays over the fields).
    let over_fields = material_point(&harness, Message::MaterialDecor.text(Lang::En));
    for _ in 0..8 {
        harness.run(vec![egui::Event::PointerMoved(over_fields), wheel(-600.0)]);
        harness.settle();
    }
    assert!(harness.drew(Message::MaterialEmboss.text(Lang::En)), "the Emboss card is drawn: {:?}", harness.drawn);
    assert!(!harness.drew(Message::MaterialEmbossPattern.text(Lang::En)), "the emboss is off at first");
    harness.click(material_point(&harness, Message::MaterialEmboss.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    let draft = harness.app.material_window.draft().expect("the draft is valid");
    let emboss = draft.emboss().expect("turning the checkbox on gives the record an emboss");
    assert_eq!(emboss.kind().preset(), Some(materials::EmbossPreset::St10), "it starts from a built-in preset");
    assert!(harness.drew(Message::MaterialEmbossPattern.text(Lang::En)), "the pattern row appears");
    assert!(harness.drew("ST10"), "the preset is named: {:?}", harness.drawn);
    assert_eq!(harness.revision(), revision, "the emboss card edits the draft and moves no document");
}

#[test]
fn the_preview_swatch_controls_are_view_state_and_move_no_document() {
    // U203: Live/Paused, Render once and the preview resolution are the window's own view state;
    // clicking them traces or defers the swatch and leaves the document's revision alone.
    let mut harness = Harness::new("frame-material-preview-controls");
    let _store = library_with_nested_folder(&mut harness);
    let revision = harness.revision();
    harness.app.material_window.open();
    harness.settle();
    collapse_standard_library(&mut harness);
    harness.click(material_point(&harness, "Oak"), egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.drew(Message::MaterialPreviewLive.text(Lang::En)), "the preview starts live: {:?}", harness.drawn);
    harness.click(material_point(&harness, Message::MaterialPreviewLive.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    assert!(!harness.app.material_window.preview_live(), "Live pauses the preview");
    assert!(
        harness.drew(Message::MaterialPreviewPaused.text(Lang::En)),
        "the button names the paused state: {:?}",
        harness.drawn
    );
    harness.click(
        material_point(&harness, Message::MaterialPreviewRenderOnce.text(Lang::En)),
        egui::PointerButton::Primary,
    );
    harness.settle();
    assert!(harness.drew("512 px") && harness.drew("1024 px") && harness.drew("2048 px"), "three visible resolutions");
    harness.click(material_point(&harness, "2048 px"), egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(harness.app.material_window.preview_resolution(), 2048, "the clicked resolution is chosen directly");
    harness.click(material_control(&harness, "4"), egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(harness.app.material_window.preview_samples(), 4, "the sample count is chosen directly");
    assert_eq!(harness.app.material_window.preview_model(), &ui::material_window::PreviewModel::Pozitano);
    assert_eq!(harness.revision(), revision, "no preview control moves the document");
}

#[test]
fn a_texture_is_created_duplicated_moved_replaced_and_deleted_from_the_textures_tab() {
    // U202: the Textures tab is an asset list over the library's `textures/` folder: a texture is
    // created (imported), duplicated, moved between folders, replaced in place and deleted while
    // unreferenced, with the records that name a moved file following it.
    let mut harness = Harness::new("frame-materials-texture-ops");
    let store = library_with_nested_folder(&mut harness);
    let revision = harness.revision();
    harness.app.material_window.open();
    harness.settle();
    harness.click(material_point(&harness, Message::MaterialsTabTextures.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.drew("oak.png"), "the workspace texture is listed: {:?}", harness.drawn);
    harness.click(material_point(&harness, "oak.png"), egui::PointerButton::Primary);
    harness.settle();
    assert!(
        harness.control(egui::accesskit::Role::Button, Message::MaterialsTextureReplace.text(Lang::En)).is_some(),
        "the details draw the actions"
    );

    // Create: an imported picture is listed as a new asset the moment the store copies it.
    let scan = testkit::scratch_dir("frame-materials-texture-ops-scan").join("stripes.png");
    write_scan(&scan, [9, 8, 7, 255]);
    harness.app.pick_texture = true;
    harness.app.take_material_picture(scan);
    harness.settle();
    assert!(store.textures().join("stripes.png").is_file(), "the imported picture lands in textures/");
    assert_eq!(harness.app.material_window.texture_selected(), Some("textures/stripes.png"), "and is selected");

    // Duplicate: a copy under a fresh name in the same folder, selected next.
    harness.click(
        material_control(&harness, Message::MaterialsTextureDuplicate.text(Lang::En)),
        egui::PointerButton::Primary,
    );
    harness.settle();
    assert!(store.textures().join("stripes-copy.png").is_file(), "the copy is written");
    assert_eq!(harness.app.material_window.texture_selected(), Some("textures/stripes-copy.png"));

    // Move between folders: the inline rename row takes a `folder/name.png` path under textures/.
    harness.click(
        material_control(&harness, Message::MaterialsTextureRename.text(Lang::En)),
        egui::PointerButton::Primary,
    );
    harness.settle();
    replace_focused_text(&mut harness, "stripes-copy.png".chars().count(), "wallpaper/stripes-copy");
    harness
        .click(material_point(&harness, Message::MaterialsRenameConfirm.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    assert!(store.textures().join("wallpaper/stripes-copy.png").is_file(), "the file moved into the new folder");
    assert!(!store.textures().join("stripes-copy.png").exists(), "and left its old one");
    assert_eq!(harness.app.material_window.texture_selected(), Some("textures/wallpaper/stripes-copy.png"));

    // Replace: the same path keeps its links and the bytes change, with the old picture kept.
    let newer = testkit::scratch_dir("frame-materials-texture-ops-newer").join("newer.png");
    write_scan(&newer, [200, 150, 100, 255]);
    harness.app.pick_texture_replace = Some("textures/wallpaper/stripes-copy.png".to_owned());
    harness.app.take_material_picture(newer.clone());
    harness.settle();
    assert_eq!(
        std::fs::read(store.textures().join("wallpaper/stripes-copy.png")).expect("the replaced picture"),
        std::fs::read(&newer).expect("the source"),
        "the picture's bytes are replaced in place"
    );
    assert!(
        store.textures().join("wallpaper/stripes-copy.png.bak").is_file(),
        "the old picture is kept as a backup beside the file"
    );

    // Delete: the unreferenced copy is removed from the listing and its bytes kept as a backup.
    harness.click(
        material_control(&harness, Message::MaterialsTextureDelete.text(Lang::En)),
        egui::PointerButton::Primary,
    );
    harness.settle();
    assert_eq!(harness.app.material_window.texture_selected(), None, "the deleted texture leaves the selection");
    assert!(!store.textures().join("wallpaper/stripes-copy.png").exists(), "the file is gone from the listing");
    assert!(
        store.textures().join("wallpaper/stripes-copy.png.2.bak").is_file(),
        "the deleted bytes are kept as a backup: {:?}",
        std::fs::read_dir(store.textures().join("wallpaper"))
            .ok()
            .map(|entries| entries.flatten().map(|e| e.file_name()).collect::<Vec<_>>())
    );
    assert_eq!(harness.revision(), revision, "no texture operation moves the document");
}

#[test]
fn the_material_window_keeps_the_size_it_opens_at() {
    // X164, the owner's report: the material window widened by itself on every mouse move until it
    // filled the screen. A resizable egui window follows its content (`desired_size.max(last_content_size)`),
    // so any row/column that asks for the window's available size plus its sibling spacing or a
    // frame's stroke asks for more room on every repaint. The whole rect must stay put over 100
    // pointer frames, in both languages, with the standard catalog, the schema-5 upgrade banner and
    // an external library header, while a real corner drag still resizes the window both ways.
    let window_id = egui::Id::unique("material_window");
    let old = r#"{ "version": 5, "materials": [ { "id": 1, "name": "EGGER H1277 ST9 Light Oak", "base": { "colour": [0.62, 0.45, 0.26], "roughness": 0.55 } } ] }"#;
    for state in ["standard", "banner", "external"] {
        for lang in [ui::settings::Language::English, ui::settings::Language::Russian] {
            let name = format!("frame-materials-size-{state}-{lang:?}");
            let mut harness = if state == "banner" {
                Harness::in_folder(&name, crate::scene_build::demo_session().expect("the sample session"), |folder| {
                    std::fs::write(folder.join("library.json"), old).expect("the old library");
                })
            } else {
                Harness::new(&name)
            };
            harness.app.settings.appearance.language = lang;
            harness.app.material_window.open();
            if state == "external" {
                let folder = harness.path.parent().expect("the workspace folder").join("external");
                let store = materials::Store::at(&folder);
                store
                    .write(
                        &materials::Library::new([board(1, "External oak", [0.45, 0.30, 0.15])]).expect("one record"),
                    )
                    .expect("the external library");
                harness.app.take_material_library(folder);
                harness.settle();
            }
            harness.frame();
            let opened = harness.ctx.memory(|m| m.area_rect(window_id)).expect("the material window drew");
            for frame in 0..100 {
                let phase = frame as f32 * 0.13;
                let at = opened.min
                    + egui::vec2(
                        opened.width() * (0.5 + 0.42 * phase.sin()),
                        opened.height() * (0.5 + 0.42 * (phase * 1.7).cos()),
                    );
                harness.run(vec![egui::Event::PointerMoved(at)]);
                let rect = harness.ctx.memory(|m| m.area_rect(window_id)).expect("the material window drew");
                assert_eq!(
                    rect, opened,
                    "{lang:?}, state={state}, frame {frame}: the window keeps the rect it opened at"
                );
            }
            let grab = opened.right_bottom() - egui::vec2(4.0, 4.0);
            harness.drag(grab, egui::vec2(-80.0, -60.0), egui::PointerButton::Primary);
            let smaller = harness.ctx.memory(|m| m.area_rect(window_id)).expect("the material window drew");
            assert!(
                smaller.width() < opened.width() - 40.0 && smaller.height() < opened.height() - 30.0,
                "{lang:?}, state={state}: the corner drag shrinks the window: opened {opened:?}, smaller {smaller:?}"
            );
            let grab = smaller.right_bottom() - egui::vec2(4.0, 4.0);
            harness.drag(grab, egui::vec2(80.0, 60.0), egui::PointerButton::Primary);
            let grown = harness.ctx.memory(|m| m.area_rect(window_id)).expect("the material window drew");
            assert!(
                grown.width() > smaller.width() + 40.0 && grown.height() > smaller.height() + 30.0,
                "{lang:?}, state={state}: the corner drag grows it back: smaller {smaller:?}, grown {grown:?}"
            );
        }
    }
}

#[test]
fn the_render_menu_opens_the_material_window() {
    // The Render menu carries the third door to the material window, beside the render itself and
    // the render place's rail.
    let mut harness = Harness::new("frame-render-menu-materials");
    harness.settle();
    harness.click(drawn_point(&harness, Message::Render.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    harness.click(drawn_point(&harness, Message::MaterialsOpen.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.material_window.is_open(), "Render > Materials opens the material window");
}

#[test]
fn the_render_place_opens_the_material_window_and_a_new_record_lands_in_the_library() {
    // The place is where a person says "this board is wrong", so its rail is the window's only door
    // (ADR 0251). A record made in it is one atomic write of `library.json` and the snapshot every
    // open tab then draws with — no revision moves, because a material is not the document.
    let mut harness = Harness::new("frame-materials-new");
    let store = material_store(&harness);
    let revision = harness.revision();

    harness.app.tabs.active_mut().render_open = true;
    harness.settle();
    // The Materials section sits below the fold of the collapsible rail: scroll it into view the
    // way a person does, then press the row (U219).
    let area = screen();
    let over_rail = egui::pos2(area.right() - 80.0, area.center().y);
    harness.hover(over_rail);
    for _ in 0..4 {
        harness.run(vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -600.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        }]);
    }
    harness.settle();
    harness.click(drawn_point(&harness, Message::MaterialsOpen.text(Lang::En)), egui::PointerButton::Primary);
    assert!(harness.app.material_window.is_open(), "the rail's row opens the window");

    create_surface(&mut harness);
    assert!(store.read().expect("the library reads").is_empty(), "Create asset makes a draft, not a file");
    harness.click(material_point(&harness, Message::MaterialSave.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();

    let library = store.read().expect("the file this build wrote");
    assert_eq!(library.len(), 1, "Save writes the record into the workshop's library");
    let record = library.records().next().expect("the record");
    assert_eq!(record.name(), "Material 1");
    assert!(record.base().is_some(), "a new record is a board, not a hole");
    assert!(
        harness.app.tabs.active().session.materials().get(materials::MaterialId::new(1).expect("an id")).is_some(),
        "and the frame draws from it"
    );
    assert_eq!(harness.revision(), revision, "a material moves no document");
    assert_eq!(harness.app.material_window.notice(), None, "nothing refused it");
}

#[test]
fn a_light_asset_is_created_from_the_menu_and_saved_with_its_kind() {
    let mut harness = Harness::new("frame-materials-light");
    let store = material_store(&harness);
    harness.app.material_window.open();
    harness.settle();
    harness.click(
        drawn_point(&harness, &format!("{} ▾", Message::MaterialsCreateAsset.text(Lang::En))),
        egui::PointerButton::Primary,
    );
    harness.settle();
    harness.click(material_point(&harness, Message::SectionLight.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.drew(Message::MaterialEmission.text(Lang::En)), "a Light draft shows its emission card");
    assert!(!harness.drew(Message::MaterialBase.text(Lang::En)), "and no Base card");
    harness.click(material_point(&harness, Message::MaterialSave.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    let library = store.read().expect("the workshop library reads");
    let record = library.records().next().expect("the Light record is saved");
    assert_eq!(record.kind(), materials::MaterialKind::Light, "the saved record keeps its type");
}

#[test]
fn a_folder_created_in_the_workspace_library_is_written_and_listed() {
    let mut harness = Harness::new("frame-materials-folder");
    let store = material_store(&harness);
    harness.app.material_window.open();
    harness.settle();
    harness.app.create_material_folder("", "Wood");
    harness.app.create_material_folder("Wood", "Veneer");
    harness.settle();
    let library = store.read().expect("the workshop library reads");
    assert_eq!(
        library.folders(),
        ["Wood".to_owned(), "Wood/Veneer".to_owned()],
        "the folder paths are written into library.json"
    );
    let catalog = harness.app.tabs.active().session.materials().clone();
    assert_eq!(
        catalog.folders_of(1),
        ["Wood".to_owned(), "Wood/Veneer".to_owned()],
        "the reloaded catalog lists the empty folders for the tree"
    );
    assert!(!harness.app.material_window.is_dirty(), "creating a folder moves no draft");
}

#[test]
fn the_scene_tree_searches_and_filters_rows_with_a_match_count_and_no_revision() {
    // U182: the tree's search field and filters are view state: a search keeps the matches and
    // their path to them, a kind or material filter narrows the same way, the count equals the
    // matched nodes, and no filter moves the document.
    let mut harness = Harness::new("frame-tree-search");
    harness.settle();
    let revision = harness.revision();
    assert!(harness.drew(Message::TreeSearchHint.text(Lang::En)), "the search field is drawn");
    harness.app.tabs.active_mut().editor.tree_filter_mut().search = "drawer".to_owned();
    harness.settle();
    assert_eq!(harness.revision(), revision, "a search moves no document");
    assert!(harness.drew("2 of 5 nodes"), "Drawer and Drawer front match");
    assert!(harness.drew("Drawer front"), "the matching child is drawn");
    assert!(harness.drew("Drawer  [component]"), "its container stays as the path to it");
    assert!(!harness.drew("Loose shelf"), "a non-matching row leaves the tree");

    harness.app.tabs.active_mut().editor.tree_filter_mut().search.clear();
    harness.app.tabs.active_mut().editor.tree_filter_mut().kind = Some(model::StructuralKind::Panel);
    harness.settle();
    assert!(harness.drew("3 of 5 nodes"), "three panels match");
    assert!(harness.drew("Back panel") && harness.drew("Loose shelf") && harness.drew("Drawer front"));
    assert_eq!(harness.revision(), revision, "a kind filter moves no document");
}

#[test]
fn a_schema_two_library_opens_the_window_with_its_upgrade_and_declining_writes_nothing() {
    // U181 and X163: an older workshop library is met by the material window opened on a clear
    // upgrade banner naming the file, both schemas and the backup path — never a raw refusal
    // stranded in the status bar; declining keeps the file byte for byte and no backup is written.
    let old = r#"{ "version": 2, "materials": [ { "id": 1, "name": "EGGER oak", "base": { "colour": [0.55, 0.4, 0.25] } } ] }"#;
    let mut harness = Harness::in_folder(
        "frame-materials-upgrade-decline",
        crate::scene_build::demo_session().expect("the sample session"),
        |folder| {
            std::fs::write(folder.join("library.json"), old).expect("the old library");
        },
    );
    harness.settle();
    assert!(!harness.app.material_window.is_open(), "the window does not open on its own at the start");
    assert!(
        harness.drew(Message::MaterialsUpgradeNeedsAct.text(Lang::En)),
        "the status bar names the library that needs its explicit upgrade"
    );
    harness.app.material_window.open();
    harness.settle();
    let sentence = harness.app.material_window.upgrade_notice(Lang::En).expect("the window offers the upgrade");
    assert!(
        sentence.contains("schema 2") && sentence.contains(&format!("reads {}", materials::LIBRARY_VERSION)),
        "{sentence}"
    );
    assert!(sentence.contains("library.json.v2.bak"), "{sentence}");
    assert_eq!(
        harness.app.tabs.active().last_error.as_deref(),
        Some(Message::MaterialsUpgradeNeedsAct.text(Lang::En)),
        "the status bar names the condition in a sentence, never the raw store refusal"
    );
    assert!(harness.drew(Message::MaterialsUpgradeHeading.text(Lang::En)), "the offer heading is drawn");
    assert!(harness.drew(Message::MaterialsUpgradeLibrary.text(Lang::En)), "the upgrade button is drawn");
    assert!(harness.drew(Message::MaterialsKeepStandard.text(Lang::En)), "the standard-set button is drawn");

    let keep = Message::MaterialsKeepStandard.text(Lang::En);
    harness.click(drawn_point(&harness, keep), egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(harness.app.material_window.upgrade_notice(Lang::En), None, "declining closes the offer");
    assert_eq!(harness.app.tabs.active().last_error, None, "declining clears the status-bar sentence");
    assert_eq!(std::fs::read_to_string(material_store(&harness).library_path()).expect("the old file"), old);
    assert!(!material_store(&harness).library_path().with_file_name("library.json.v2.bak").exists());
}

#[test]
fn a_schema_five_workshop_library_offers_its_upgrade_when_the_window_opens() {
    // X163/U198: a schema-5 library keeps its upgrade offer on the material window without opening
    // the window at the start; the explicit Upgrade library act writes the current schema, keeps
    // the record and keeps the old bytes as library.json.v5.bak without touching the document.
    let old = r#"{ "version": 5, "materials": [ { "id": 1, "name": "EGGER H1277 ST9 Light Oak", "base": { "colour": [0.62, 0.45, 0.26], "roughness": 0.55 } } ] }"#;
    let mut harness = Harness::in_folder(
        "frame-materials-upgrade-five",
        crate::scene_build::demo_session().expect("the sample session"),
        |folder| {
            std::fs::write(folder.join("library.json"), old).expect("the old library");
        },
    );
    harness.settle();
    assert!(!harness.app.material_window.is_open(), "the material window does not open on its own");
    harness.app.material_window.open();
    harness.settle();
    let offer = harness.app.material_window.upgrade_offer().cloned().expect("the offer stands");
    assert_eq!((offer.found, offer.expected), (5, materials::LIBRARY_VERSION));
    let sentence = harness.app.material_window.upgrade_notice(Lang::En).expect("the offer sentence");
    assert!(
        sentence.contains("schema 5") && sentence.contains(&format!("reads {}", materials::LIBRARY_VERSION)),
        "{sentence}"
    );
    assert!(sentence.contains("library.json.v5.bak"), "{sentence}");
    assert_eq!(
        harness.app.tabs.active().last_error.as_deref(),
        Some(Message::MaterialsUpgradeNeedsAct.text(Lang::En)),
        "the status bar carries the short upgrade sentence, not the raw refusal"
    );
    assert!(harness.drew(Message::MaterialsUpgradeHeading.text(Lang::En)));
    assert!(harness.drew(Message::MaterialsUpgradeLibrary.text(Lang::En)));
    assert!(harness.drew(Message::MaterialsKeepStandard.text(Lang::En)));
    let store = material_store(&harness);
    assert_eq!(store.declared_version().expect("the version probes"), Some(5), "nothing upgraded before the act");
    let revision = harness.revision();

    let upgrade = Message::MaterialsUpgradeLibrary.text(Lang::En);
    harness.click(drawn_point(&harness, upgrade), egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(
        store.declared_version().expect("the version probes"),
        Some(materials::LIBRARY_VERSION),
        "the file is the current schema"
    );
    let library = store.read().expect("the upgraded file reads");
    let record = library.records().next().expect("the record is kept");
    assert_eq!((record.id().get(), record.name()), (1, "EGGER H1277 ST9 Light Oak"));
    assert_eq!(
        std::fs::read_to_string(store.library_path().with_file_name("library.json.v5.bak")).expect("the backup"),
        old
    );
    assert_eq!(harness.app.material_window.upgrade_notice(Lang::En), None, "the offer is gone");
    assert_eq!(harness.app.material_window.notice(), None, "the upgrade is not refused");
    assert!(
        harness
            .app
            .tabs
            .active()
            .session
            .materials()
            .records()
            .any(|record| record.name() == "EGGER H1277 ST9 Light Oak"),
        "the upgraded record reaches the frame"
    );
    assert_eq!(harness.app.tabs.active().last_error, None, "the status bar stays clean");
    assert_eq!(harness.revision(), revision, "a library upgrade moves no document");
}

#[test]
fn the_material_window_picks_a_panel_to_assign_its_material_and_escape_cancels() {
    let mut harness = Harness::new("frame-material-pick");
    let _store = library_with_nested_folder(&mut harness);
    harness.app.material_window.open();
    harness.settle();
    collapse_standard_library(&mut harness);
    harness.click(material_point(&harness, "Oak"), egui::PointerButton::Primary);
    harness.settle();
    let material = harness.app.material_window.editing().expect("Oak is open");
    let panel = Id::new(2).expect("the sample shelf");
    let before = harness.revision();

    // Arm the pick: the window steps aside for the viewport and the hint strip says what to click.
    harness.click(material_control(&harness, Message::MaterialAssign.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(harness.app.material_window.assign_armed(), Some(material), "the button arms the open record");
    assert_eq!(harness.app.shell.material_pick, Some(material), "the shell mirrors the armed record into the viewport");
    assert!(
        harness.drew(&Message::MaterialAssignArmed.with(Lang::En, ["Oak"])),
        "the hint strip names the material: {:?}",
        harness.drawn
    );
    assert!(!harness.drew(Message::MaterialAssign.text(Lang::En)), "the material window is hidden while picking");

    // Click the shelf in the viewport: one node.material.set and one undo entry.
    let point = harness.node_point(panel);
    harness.click(point, egui::PointerButton::Primary);
    let reference = model::MaterialRef::new(material.get()).expect("a material reference");
    assert_eq!(
        harness.app.tabs.active().session.project().panel(panel).expect("panel").render_material(),
        Some(reference),
        "the clicked panel wears the open material"
    );
    assert_eq!(harness.revision().get(), before.get() + 1, "one assignment is one revision");
    assert_eq!(harness.selected(), vec![panel], "the assigned node is selected for feedback");
    assert_eq!(harness.app.material_window.assign_armed(), None, "a successful pick disarms");
    assert!(harness.app.material_window.is_open(), "the material window returns after the pick");
    let node_name =
        harness.app.tabs.active().session.project().node(panel).expect("the picked panel").name().to_owned();
    let status = harness.app.material_window.status().expect("the window reports the assigned node");
    assert!(status.contains("Oak") && status.contains(&node_name), "{status}");
    harness.app.tabs.active_mut().session.undo().expect("one undo entry");
    assert_eq!(
        harness.app.tabs.active().session.project().panel(panel).expect("panel").render_material(),
        None,
        "undo restores the previous appearance"
    );

    // Arm again and cancel with Escape: the window returns and the scene keeps its revision.
    harness.app.material_window.open();
    harness.settle();
    harness.click(material_control(&harness, Message::MaterialAssign.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(harness.app.material_window.assign_armed(), Some(material));
    let revision = harness.revision();
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(harness.app.material_window.assign_armed(), None, "Escape cancels the pick first");
    assert_eq!(harness.app.shell.material_pick, None, "the viewport pick is cleared");
    assert!(harness.app.material_window.is_open(), "Escape cancels the pick, not the window");
    assert!(harness.drew(Message::MaterialAssign.text(Lang::En)), "the material window is back");
    assert_eq!(harness.revision(), revision, "cancelling the pick writes nothing");
}

#[test]
fn the_material_window_scene_filter_follows_assignments_and_removal() {
    let mut harness = Harness::new("frame-material-scene-filter");
    let _store = library_with_nested_folder(&mut harness);
    let panel = Id::new(2).expect("the sample shelf");
    let set = |harness: &mut Harness, material: Option<u32>| {
        let params = serde_json::json!({ "node": panel, "material": material });
        harness
            .app
            .tabs
            .active_mut()
            .session
            .dispatch("node.material.set", &params)
            .expect("assign the fixture material");
    };
    set(&mut harness, Some(1));
    harness.settle();
    harness.app.material_window.open();
    harness.settle();
    collapse_standard_library(&mut harness);
    harness.click(material_point(&harness, Message::MaterialsSceneFilter.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.material_window.scene_only(), "the scene filter is on");
    assert!(harness.drew("Oak"), "the panel's material is listed: {:?}", harness.drawn);
    assert!(!harness.drew("Steel"), "an unused record is hidden");

    // Assigning another record moves the revision and the filter follows without a reopen.
    set(&mut harness, Some(2));
    harness.settle();
    assert!(harness.drew("Steel"), "the new assignment appears in the scene list");
    assert!(harness.drew("1 material"), "the scene list holds the one assigned record: {:?}", harness.drawn);

    // Clearing the panel's material leaves the scene using none: the empty sentence explains it.
    set(&mut harness, None);
    harness.settle();
    assert!(
        harness.drew(Message::MaterialsSceneEmpty.text(Lang::En)),
        "the empty scene is explained: {:?}",
        harness.drawn
    );
    assert!(!harness.drew("Steel"), "no record is listed in an empty scene");
}

#[test]
fn the_material_window_saves_deletes_a_procedural_map_and_moves_a_record_with_backups() {
    let mut harness = Harness::new("frame-materials-procedural-save");
    let store = library_with_nested_folder(&mut harness);
    let revision = harness.revision();
    let emboss = materials::Emboss::preset(materials::EmbossPreset::St10).expect("a preset");
    harness.app.save_procedural_map("Shop relief", &emboss);
    let library = store.read().expect("the library reads");
    assert_eq!(
        library.procedural_named("Shop relief").map(|saved| saved.kind().preset()),
        Some(Some(materials::EmbossPreset::St10)),
        "the saved relief lands in the workspace library"
    );
    assert!(store.library_path().with_file_name("library.json.bak").is_file(), "the old library is backed up");
    assert!(
        harness.app.tabs.active().session.materials().procedural_named("Shop relief").is_some(),
        "the catalog snapshot carries the saved map"
    );
    assert_eq!(harness.revision(), revision, "saving a library map moves no document revision");
    let stronger = materials::Emboss::preset(materials::EmbossPreset::St28).expect("a preset");
    harness.app.save_procedural_map("Shop relief", &stronger);
    assert_eq!(
        store
            .read()
            .expect("the library reads")
            .procedural_named("Shop relief")
            .and_then(|saved| saved.kind().preset()),
        Some(materials::EmbossPreset::St28),
        "saving the same name replaces it"
    );
    harness.app.delete_procedural_map("Shop relief");
    let library = store.read().expect("the library reads");
    assert!(library.procedural_named("Shop relief").is_none(), "Delete removes the workspace map");
    assert_eq!(library.len(), 2, "the materials stay untouched");
    harness.app.move_material(materials::MaterialId::new(1).expect("id"), "Archived");
    let library = store.read().expect("the library reads");
    assert_eq!(
        library.get(materials::MaterialId::new(1).expect("id")).and_then(materials::Material::group),
        Some("Archived"),
        "a move files the record in its new folder"
    );
    assert!(store.library_path().with_file_name("library.json.bak").is_file(), "the move keeps a backup");
}

#[test]
fn the_material_window_upgrades_an_older_library_from_its_button() {
    // U181 and X163: the button rewrites the workshop's library in the current schema with the
    // record preserved and the old bytes kept as the named backup; the records reach the frame and
    // the refusal leaves the status bar.
    let old = r#"{ "version": 2, "materials": [ { "id": 1, "name": "EGGER oak", "base": { "colour": [0.55, 0.4, 0.25] } } ] }"#;
    let mut harness = Harness::in_folder(
        "frame-materials-upgrade-click",
        crate::scene_build::demo_session().expect("the sample session"),
        |folder| {
            std::fs::write(folder.join("library.json"), old).expect("the old library");
        },
    );
    harness.settle();
    assert!(!harness.app.material_window.is_open(), "the window does not open on its own at the start");
    harness.app.material_window.open();
    harness.settle();
    let upgrade = Message::MaterialsUpgradeLibrary.text(Lang::En);
    harness.click(drawn_point(&harness, upgrade), egui::PointerButton::Primary);
    harness.settle();
    let store = material_store(&harness);
    let library = store.read().expect("the upgraded file loads");
    let record = library.records().next().expect("the record is kept");
    assert_eq!((record.id().get(), record.name()), (1, "EGGER oak"));
    assert_eq!(
        std::fs::read_to_string(store.library_path().with_file_name("library.json.v2.bak")).expect("the backup"),
        old
    );
    assert_eq!(store.declared_version().expect("the version probes"), Some(materials::LIBRARY_VERSION));
    assert_eq!(harness.app.material_window.upgrade_notice(Lang::En), None, "the offer is gone");
    assert_eq!(harness.app.material_window.notice(), None, "the upgrade is not refused");
    assert!(
        harness.app.tabs.active().session.materials().records().any(|record| record.name() == "EGGER oak"),
        "the upgraded records reach the frame"
    );
    assert_eq!(harness.app.tabs.active().last_error, None, "the refusal left the status bar");
}

#[test]
fn a_record_the_library_refuses_leaves_the_file_untouched_and_says_which_field() {
    // The page's own ranges are the crate's, so the only record a person can build is one the crate
    // accepts; the refusal that is reachable is the library's (two records one name), and it leaves
    // `library.json` byte for byte as it was. A hostile channel — an index below one, a coverage of
    // zero — is refused where it is built, and `ui::material_window`'s own test names those fields.
    let mut harness = Harness::new("frame-materials-refused");
    let store = material_store(&harness);
    harness.app.material_window.open();
    harness.frame();
    harness.app.file_material(board(1, "Oak", [0.30, 0.55, 0.20]));
    let written = std::fs::read(store.library_path()).expect("the first record is written");
    harness.app.file_material(board(2, " oak ", [0.5, 0.4, 0.3]));

    assert_eq!(std::fs::read(store.library_path()).expect("the file is still there"), written, "nothing was written");
    let notice = harness.app.material_window.notice().expect("the window says why");
    assert!(notice.contains("second material named"), "the sentence names the record: {notice}");
}

#[test]
fn a_record_edited_in_the_window_changes_the_frame_and_no_revision() {
    // The same scene, before and after one record lands: a panel that names material 1 draws the
    // placeholder tone while the library is empty and the record's own albedo once it is filed.
    let mut harness = Harness::with_session("frame-materials-edit", session_wearing(1, materials::Library::default()));
    let panel = Id::new(2).expect("the fixture's panel");
    harness.settle();
    let placeholder = panel_colour(&harness, panel);
    let revision = harness.revision();

    harness.app.material_window.open();
    harness.frame();
    harness.app.file_material(board(1, "Oak", [0.30, 0.55, 0.20]));
    harness.settle();

    assert_eq!(
        panel_colour(&harness, panel),
        [0.30, 0.55, 0.20, 1.0],
        "the frame is rebuilt from the record the library now holds"
    );
    assert_ne!(panel_colour(&harness, panel), placeholder, "which is not the tone a missing record draws");
    assert_eq!(harness.revision(), revision, "and the document did not move");
    assert!(harness.app.tabs.active().session.materials().get(materials::MaterialId::new(1).expect("an id")).is_some());
}

#[test]
fn a_picture_chosen_for_a_record_lands_in_the_textures_folder_and_is_named_relatively() {
    // A decor is a file beside the library, named by a relative path (`materials::Decor`): the picker
    // chooses it, the store copies it, and the record carries `textures/…` and never a disk.
    let mut harness = Harness::new("frame-materials-picture");
    let store = material_store(&harness);
    harness.app.material_window.open();
    create_surface(&mut harness);

    let scan = harness.path.parent().expect("the workspace folder").join("oak.png");
    write_scan(&scan, [0x6d, 0x4b, 0x2a, 0xff]);
    harness.app.take_material_picture(scan);
    harness.settle();
    let draft_id = harness.app.material_window.editing().expect("a draft is open");
    assert!(
        harness.app.material_thumbnails.contains_key(&(draft_id.get(), "textures/oak.png".to_owned())),
        "the draft's new picture is decoded for the map slot thumbnail before Save"
    );
    assert!(store.read().expect("the library reads").is_empty(), "a chosen picture is a draft until Save");
    harness.click(material_point(&harness, Message::MaterialSave.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();

    let library = store.read().expect("the file this build wrote");
    let record = library.records().next().expect("the record");
    let decor = record.base().and_then(materials::Base::decor).expect("the window switched the decor on");
    assert_eq!(decor.picture(), "textures/oak.png", "the record names a path inside the folder");
    assert!(store.textures().join("oak.png").exists(), "and the scan is there to be read");
    assert_eq!(
        store.picture(record).expect("the picture reads").expect("a decor").texel(0, 0),
        Some([0x6d, 0x4b, 0x2a, 0xff]),
        "the copy is the file the person chose"
    );
}

#[test]
fn a_standard_record_is_copied_into_the_workspace_from_the_window() {
    let mut harness = Harness::new("frame-materials-duplicate");
    let store = material_store(&harness);
    harness.app.material_window.open();
    harness.settle();
    assert!(harness.drew("Gold"), "the window opens on the first standard record");
    assert!(harness.drew(Message::MaterialSave.text(Lang::En)), "the standard record is editable in a workspace");
    assert!(!harness.drew(Message::MaterialsReadOnly.text(Lang::En)), "and is not called read-only there");
    harness.click(material_control(&harness, Message::MaterialsDuplicate.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    let library = store.read().expect("the workspace library writes");
    let copy = library.records().next().expect("the copy is in the workspace");
    assert_eq!(copy.name(), "Gold copy");
    assert!(copy.base().and_then(materials::Base::roughness_noise).is_some(), "the copy keeps the noise");
    assert!(copy.id().get() < 1_000_000, "the copy takes a workspace id, never the reserved standard range");
}

#[test]
fn a_standard_record_saves_as_a_workspace_override_and_reset_restores_the_embedded_one() {
    let mut harness = Harness::new("frame-materials-standard-override");
    let store = material_store(&harness);
    let id = materials::MaterialId::new(1_000_001).expect("the first standard id");
    let original = harness
        .app
        .tabs
        .active()
        .session
        .materials()
        .standard_record(id)
        .cloned()
        .expect("the standard set holds Gold");
    harness.app.material_window.open();
    harness.settle();
    assert_eq!(harness.app.material_window.editing(), Some(id), "the window opens on Gold");

    let scan = harness.path.parent().expect("the workspace folder").join("gold.png");
    write_scan(&scan, [0xd4, 0xb0, 0x60, 0xff]);
    harness.app.take_material_picture(scan);
    harness.settle();
    harness.click(material_point(&harness, Message::MaterialSave.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();

    let catalog = harness.app.tabs.active().session.materials().clone();
    assert!(catalog.overridden(id), "Save writes a workspace override under the standard id");
    assert!(catalog.get(id).and_then(|record| record.base()).and_then(materials::Base::decor).is_some());
    assert_eq!(catalog.standard_record(id), Some(&original), "the embedded default is kept for Reset");
    assert!(store.read().expect("the workshop library reads").get(id).is_some(), "the override is in library.json");
    assert_eq!(store.read().expect("the workshop library reads").len(), 1, "and no copy took a workspace id");

    harness.click(material_point(&harness, Message::MaterialReset.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();
    let catalog = harness.app.tabs.active().session.materials().clone();
    assert!(!catalog.overridden(id), "Reset removes the override");
    assert_eq!(catalog.get(id), Some(&original), "and the embedded Gold returns");
    assert!(store.read().expect("the workshop library reads").is_empty(), "the workspace file loses the override");
}

#[test]
fn an_external_material_library_connects_and_disconnects_without_touching_the_scene() {
    let mut harness = Harness::new("frame-materials-connect");
    let folder = harness.path.parent().expect("the workspace folder").join("external");
    let external = materials::Store::at(&folder);
    let record = board(1, "External oak", [0.45, 0.30, 0.15]);
    external.write(&materials::Library::new([record]).expect("one record")).expect("the external library");
    let revision = harness.revision();
    harness.app.material_window.open();
    harness.app.take_material_library(folder.clone());
    harness.settle();
    let catalog = harness.app.tabs.active().session.materials().clone();
    assert!(
        catalog.records().any(|record| record.name() == "External oak"),
        "the connected library's records join the window"
    );
    assert_eq!(harness.revision(), revision, "connecting a library is not a document edit");
    assert_eq!(
        material_store(&harness).read_connections().expect("connections").len(),
        1,
        "the connection is written beside the workspace library"
    );
    harness.app.material_window.close();
    let path = std::fs::canonicalize(&folder).unwrap_or(folder);
    harness.app.disconnect_library(&path);
    harness.settle();
    assert!(
        !harness.app.tabs.active().session.materials().records().any(|record| record.name() == "External oak"),
        "a disconnected library leaves the catalog"
    );
}

#[test]
fn a_deleted_record_leaves_the_reference_and_the_window_names_the_id_it_left_behind() {
    // Deleting is allowed and the document keeps the reference: the object is drawn with the default
    // material, and the id it still names stands in the window's danger ink so a shop can put a
    // record back under that number (ADR 0251). Nothing rewrites a placement, a panel or an id.
    let library = materials::Library::new([board(1, "Oak", [0.30, 0.55, 0.20])]).expect("one record");
    let mut harness = Harness::with_session("frame-materials-delete", session_wearing(1, library));
    let panel = Id::new(2).expect("the fixture's panel");
    let store = material_store(&harness);
    harness.settle();
    assert_eq!(panel_colour(&harness, panel), [0.30, 0.55, 0.20, 1.0], "the record is what the panel wears");
    let revision = harness.revision();

    harness.app.material_window.open();
    harness.settle();
    harness.click(material_control(&harness, Message::MaterialDelete.text(Lang::En)), egui::PointerButton::Primary);
    harness.settle();

    assert!(store.read().expect("the library reads").is_empty(), "the file lost the record");
    let project = harness.app.tabs.active().session.project();
    let worn = model::MaterialRef::new(1).expect("a non-zero material");
    assert!(project.nodes_by_material().contains_key(&worn), "the panel still names it");
    assert_eq!(project.panel(panel).expect("the panel").render_material(), Some(worn));
    assert_eq!(harness.revision(), revision, "and the reference costs no revision");
    assert_ne!(
        panel_colour(&harness, panel),
        [0.30, 0.55, 0.20, 1.0],
        "the frame draws the record it can no longer find with the default material"
    );
    let missing = Message::MaterialMissing.with(Lang::En, [1]);
    assert!(harness.drew(&missing), "the id the scene still names is listed: {:?}", harness.drawn);
}

#[test]
fn the_standards_file_seeds_the_profile_of_the_session_the_window_opens() {
    let body =
        format!(r#"{{"version": {}, "profile": {{"door_gap": 3000, "rail_drop": 45000}}}}"#, model::STANDARDS_VERSION);
    let harness = Harness::with_standards(
        "frame-standards-seed",
        crate::scene_build::demo_session().expect("the sample session builds"),
        &body,
    );
    let profile = harness.app.tabs.active().session.profile();
    assert_eq!(
        profile.door_gap,
        Length::from_millimetres(3).expect("a gap"),
        "the session measures by the shop's file, not by the record"
    );
    assert_eq!(profile.rail_drop, Length::from_millimetres(45).expect("a drop"));
    assert_eq!(&harness.app.standards.profile, profile, "and the shell keeps the same value for the next tab");
}

#[test]
fn a_stale_standards_file_is_a_sentence_in_the_status_bar_and_the_record_numbers_stay() {
    let body = format!(r#"{{"version": {}, "profile": {{"door_gap": 3000}}}}"#, model::STANDARDS_VERSION + 1);
    let mut harness = Harness::with_standards(
        "frame-standards-stale",
        crate::scene_build::demo_session().expect("the sample session builds"),
        &body,
    );
    assert_eq!(
        harness.app.tabs.active().session.profile(),
        &model::WorkshopProfile::default(),
        "a file this build does not read moves nothing"
    );
    assert!(
        matches!(harness.app.settings_notice, Some(crate::settings_store::Notice::StandardsUnusable(_))),
        "a stale file is a fact the shop must see, not a silent start"
    );
    harness.settle();
    let bar = recolorless(&harness.drawn);
    assert!(
        bar.iter().any(|line| line.contains("workshop standards") && line.contains("version")),
        "the status bar says which version it found and which it reads: {:?}",
        harness.drawn
    );
}

/// The drawn text with its whitespace kept as one space, so a sentence that wraps still matches.
fn recolorless(drawn: &[String]) -> Vec<String> {
    drawn.iter().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).collect()
}

/// The ASCII spelling of one triangle 40 x 30 mm, the way a supplier's program writes it.
const HINGE_STL: &str = "solid hinge
  facet normal 0 0 1
    outer loop
      vertex 0 0 0
      vertex 40 0 0
      vertex 40 30 0
    endloop
  endfacet
endsolid hinge
";

#[test]
fn a_supplier_model_lands_in_the_scene_as_one_object_and_one_undo_entry() {
    // H1: the File menu asks the system file manager for a model, the shell reads it, and the scene
    // in front gains the objects the file holds. The whole import is one entry, so a person who
    // imported the wrong hinge presses Ctrl+Z once and the scene is what it was.
    let mut harness = Harness::new("frame-import-model");
    harness.settle();
    let directory = testkit::scratch_dir("frame-import-model-file");
    let model = directory.join("hinge.stl");
    std::fs::write(&model, HINGE_STL).expect("the fixture is written");
    let before = harness.app.tabs.active().session.project().root().children().len();
    let revision = harness.revision();

    let ctx = harness.ctx.clone();
    let order = Order { mode: PickMode::Model, folder: Some(directory.clone()), name: None, lang: Lang::En };
    harness.app.handle_file_action(FileAction::Pick(order), &ctx);
    assert!(harness.app.picker.answer(Some(model.clone())), "the person chose the file");
    harness.settle();

    let document = harness.app.tabs.active();
    assert!(document.last_error.is_none(), "a good model imports: {:?}", document.last_error);
    assert_eq!(harness.revision().get(), revision.get() + 1, "one import, one revision");
    let project = document.session.project();
    let children = project.root().children();
    assert_eq!(children.len(), before + 1, "one file, one object");
    let node = children.last().and_then(model::Node::as_object).expect("the imported object is last");
    assert_eq!(node.name(), "hinge", "the object is named by the file when the file names nothing else");
    let mesh = node.geometry().as_mesh().expect("the object is a baked mesh");
    assert_eq!(mesh.faces().len(), 1);
    let first = mesh.positions().first().copied().expect("a vertex");
    assert_eq!(first.map(Length::micrometres), [0, 0, 0]);
    assert_eq!(harness.selected(), vec![node.id()], "the object that was imported is what the card acts on");

    // The scene is one container file and the mesh is one asset inside it, named by its own digest:
    // the hinge is written once, and opening the file again gives the object its surface back (K7,
    // K8). A hinge in twenty doors would still be one entry.
    let scene = directory.join("hinge.z3l");
    harness.app.handle_file_action(FileAction::Save(scene.clone()), &harness.ctx.clone());
    harness.settle();
    assert!(scene.is_file(), "the scene is on disk");
    let reopened = project::SceneFile::read(&scene).expect("the file this build wrote");
    let saved = reopened.document();
    let hinge = saved
        .root()
        .children()
        .iter()
        .filter_map(model::Node::as_object)
        .find(|object| object.name() == "hinge")
        .expect("the imported object survives the file");
    assert_eq!(hinge.geometry().as_mesh().expect("and its mesh").faces().len(), 1);

    harness.app.tabs.active_mut().undo();
    harness.settle();
    let children = harness.app.tabs.active().session.project().root().children().len();
    assert_eq!(children, before, "one press takes the whole import back");
}

#[test]
fn a_model_that_is_not_a_model_is_a_sentence_in_the_status_bar_and_writes_nothing() {
    // The other half of H1: a file with the right name and the wrong insides is refused in words,
    // and the scene it was aimed at is exactly what it was.
    let mut harness = Harness::new("frame-import-broken");
    harness.settle();
    let directory = testkit::scratch_dir("frame-import-broken-file");
    let model = directory.join("hinge.stl");
    std::fs::write(&model, b"solid hinge\n  facet normal 0 0 1\n    outer loop\n      vertex 0 0\n")
        .expect("the fixture is written");
    let revision = harness.revision();

    let ctx = harness.ctx.clone();
    let order = Order { mode: PickMode::Model, folder: Some(directory.clone()), name: None, lang: Lang::En };
    harness.app.handle_file_action(FileAction::Pick(order), &ctx);
    assert!(harness.app.picker.answer(Some(model)));
    harness.settle();

    let document = harness.app.tabs.active();
    assert!(document.last_error.is_some(), "a broken model is a sentence");
    assert_eq!(harness.revision(), revision, "and writes no document");
}

#[test]
fn an_armed_record_places_one_instance_where_the_click_lands_and_keeps_the_tool() {
    // O14: the insertion is one gesture — a record chosen on the card, a click on the scene, one
    // `catalogue.insert` — and the tool stays in the hand, because a workshop hangs four hinges in a
    // run. The ghost the pointer draws is the box the directory measured, and the node keeps it.
    let mut harness = Harness::new("frame-insert-record");
    harness.settle();
    let pointer = {
        let document = harness.app.tabs.active_mut();
        let rect = document.scene_rect().expect("the scene has a rectangle");
        let item = document.session.catalogue().items().next().expect("the sample directory carries a record").id();
        document.editor.arm_insertion();
        document.editor.set_insert_item(item);
        assert!(document.editor.insert_arm().is_some_and(|arm| arm.item == Some(item)), "the arm holds the record");
        rect.center()
    };
    let before = harness.revision();
    harness.hover(pointer);
    harness.settle();
    let ghost = harness.app.tabs.active().insert_gizmo.ghost().expect("the pointer names a place");
    harness.press_at(pointer, egui::PointerButton::Primary);
    harness.release_at(pointer, egui::PointerButton::Primary);
    harness.settle();

    let document = harness.app.tabs.active();
    let root = document.session.project().root().id();
    let placed: Vec<Id> = document
        .session
        .project()
        .root()
        .children()
        .iter()
        .map(|child| child.id())
        .filter(|id| document.session.project().is_instance(*id))
        .collect();
    assert_eq!(placed.len(), 1, "one click places one instance");
    let instance = document.session.project().instance(placed[0]).expect("an instance");
    assert_eq!(Some(instance.item()), Some(ghost.item), "the node is the record the ghost showed");
    assert_eq!(instance.placement(), ghost.placement, "and it stands exactly where the ghost stood");
    assert_eq!(document.session.project().parent_of(placed[0]), Some(root), "it lands in the armed container");
    assert_eq!(harness.revision().get(), before.get() + 1, "one click, one revision");
    assert!(document.editor.insert_arm().is_some(), "the tool stays in the hand for the next one");

    // One press of undo takes it away, and Escape is what ends the tool.
    harness.app.tabs.active_mut().undo();
    harness.settle();
    let document = harness.app.tabs.active();
    assert!(!document.session.project().is_instance(placed[0]), "one undo removes the instance");
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.settle();
    assert!(harness.app.tabs.active().editor.insert_arm().is_none(), "Escape leaves the insertion");
}

#[test]
fn a_click_with_no_record_chosen_says_so_and_writes_nothing() {
    // O14: the tool is armed before the card has a record — the arm is what opens the card — so the
    // first click has nothing to place. It says so in words instead of writing a node or a revision.
    let mut harness = Harness::new("frame-insert-no-record");
    harness.settle();
    let pointer = {
        let document = harness.app.tabs.active_mut();
        let rect = document.scene_rect().expect("the scene has a rectangle");
        document.editor.arm_insertion();
        assert!(document.editor.insert_arm().is_some_and(|arm| arm.item.is_none()), "the arm holds no record");
        rect.center()
    };
    let before = harness.revision();
    harness.hover(pointer);
    harness.settle();
    harness.press_at(pointer, egui::PointerButton::Primary);
    harness.release_at(pointer, egui::PointerButton::Primary);
    harness.settle();

    let document = harness.app.tabs.active();
    assert_eq!(harness.revision(), before, "an empty arm writes nothing");
    assert!(document.insert_gizmo.ghost().is_none(), "and draws no ghost");
    let instances = document
        .session
        .project()
        .root()
        .children()
        .iter()
        .filter(|child| document.session.project().is_instance(child.id()));
    assert_eq!(instances.count(), 0, "no instance appeared");
    assert_eq!(
        document.last_error.as_deref(),
        Some(Message::InsertNothingToPlace.text(Lang::En)),
        "the click says what it waits for instead of refusing quietly"
    );
}

/// The worst frame the shell can be asked for: a kitchen with every node selected.
///
/// The owner's report (K19) is one frame a second after an import, and the measurement names the
/// scene: `72.z3l`, 7 868 nodes, 10 ms with a whole kitchen selected against a 745 ms frame before
/// the document kept an id → parent index. The file is nineteen megabytes and belongs to the owner,
/// so the probe runs only when `Z3L_SCENE` names a scene or the gitignored copy is checked out, and
/// asserts the budget only in release: a debug build is ten times slower and no invariant is about
/// a machine's absolute speed.
#[test]
#[ignore = "the owner's scene: run with Z3L_SCENE or local/scenes/72.z3l, in release"]
fn a_frame_of_a_selected_kitchen_costs_the_selection_and_not_the_document() {
    use std::time::Instant;
    const SCENE: &str = "../local/scenes/72.z3l";
    let path = match std::env::var("Z3L_SCENE") {
        Ok(path) => path,
        Err(_) if std::path::Path::new(SCENE).is_file() => SCENE.to_owned(),
        Err(_) => return,
    };
    let scene = project::SceneFile::read(std::path::Path::new(&path)).expect("the owner's scene reads");
    let session = engine::Session::with_directory(scene.into_document(), testkit::sample_catalog())
        .with_contact(crate::scene_build::contact_engine())
        .with_shapes(crate::contact_shapes::contact_shapes_engine())
        .with_mesh_boolean(crate::mesh_boolean::mesh_boolean_engine());
    let mut harness = Harness::in_folder("frame-selected-kitchen", session, |_| {});
    harness.settle();
    let ctx = harness.ctx.clone();
    // The best of five, as every probe here reads a machine: a busy one then reports its best case
    // instead of nothing.
    let best = |app: &mut App| {
        let mut fastest = f64::MAX;
        for _ in 0..5 {
            let started = Instant::now();
            let mut output = ctx.run_ui(
                egui::RawInput { screen_rect: Some(screen()), events: Vec::new(), ..Default::default() },
                |ui| {
                    app.frame(ui);
                },
            );
            output.textures_delta.clear();
            fastest = fastest.min(started.elapsed().as_secs_f64());
        }
        fastest * 1000.0
    };
    let empty = best(&mut harness.app);
    let nodes = {
        let document = harness.app.tabs.active();
        document.session.project().query(&model::NodeQuery::any())
    };
    // A rubber band takes a band of parts, not the whole document, and none of them contains
    // another: the deepest level of the tree is that selection at its worst, because every member
    // then needs its whole branch for a world placement and none is covered by an ancestor (K19).
    let deepest = {
        fn level(children: &[model::Node], depth: usize, found: &mut Vec<(usize, Id)>) {
            for child in children {
                found.push((depth, child.id()));
                if let Some(children) = child.children() {
                    level(children, depth.saturating_add(1), found);
                }
            }
        }
        let document = harness.app.tabs.active();
        let mut found = Vec::new();
        level(document.session.project().root().children(), 1, &mut found);
        let deepest = found.iter().map(|(depth, _)| *depth).max().unwrap_or(0);
        found.into_iter().filter(|(depth, _)| *depth == deepest).map(|(_, id)| id).collect::<Vec<Id>>()
    };
    let mut curve = |picks: &[Vec<Id>]| {
        let mut measured = Vec::new();
        for chosen in picks {
            let count = chosen.len();
            harness.app.tabs.active_mut().editor.select_nodes(chosen.clone());
            measured.push((count, best(&mut harness.app)));
        }
        measured
    };
    let total = nodes.len();
    let every = curve(
        &[1_000, 3_000, total]
            .iter()
            .map(|count| nodes.get(..(*count).min(total)).map(<[Id]>::to_vec).unwrap_or_default())
            .collect::<Vec<_>>(),
    );
    let deepest_only = curve(std::slice::from_ref(&deepest));
    println!(
        "{path}: {total} nodes, a frame is {empty:.1} ms with nothing selected, {every:?} with a \
         selection taken from the top of the tree and {deepest_only:?} with every node at the deepest \
         level selected"
    );
    let all = every.last().map(|(_, ms)| *ms).unwrap_or(f64::MAX);
    let deep = deepest_only.first().map(|(_, ms)| *ms).unwrap_or(f64::MAX);
    if !cfg!(debug_assertions) {
        for (cost, what) in [(all, "every node"), (deep, "every deepest node")] {
            assert!(
                cost < 50.0,
                "a frame with {what} of {total} nodes selected cost {cost:.1} ms: the selection is \
                 paying the document again (K19)"
            );
        }
    }
}

#[test]
fn a_fastener_line_is_one_row_and_its_parameter_card_writes_one_undo_entry() {
    // U147: the fastener section is a row per line — the end, the record's name button and the delete
    // — and the numbers live in the parameter card over the scene. The section adds a blank card
    // from the header's `+`, Escape cancels without a write, and every confirmed act is one undo.
    let catalogue = catalog::default_catalogue().expect("the starter catalogue");
    let mut session = engine::Session::with_directory(testkit::sample_project(), catalogue);
    let panel = model::Id::new(2).expect("the shelf");
    let fastener = model::ItemId::new(1, 302).expect("the dowel");
    let anchor = model::MachiningAnchor::edge(model::EdgeRef::Rect { edge: model::EdgeId::new(1).expect("edge 1") });
    let bounded = model::FastenSpan::Bounded {
        from: model::FastenEnd::Start,
        inset: testkit::millimetres(37),
        length: testkit::millimetres(200),
    };
    let params = model::MachiningParams::Fasten(model::Fastening::new(fastener, bounded));
    let request = engine::PanelMachiningAdd { panel, anchor, params };
    let line = session
        .dispatch(engine::panel_cmds::MACHINING_ADD_ID, &serde_json::to_value(request).expect("params"))
        .expect("seed the fastener line")
        .created_machining_id()
        .expect("a record id");

    let mut harness = Harness::with_session("frame-fastener-card", session);
    let chrome = harness.settle();
    // Select the shelf from the tree so the inspector is the panel's card.
    let shelf_row = harness.tree_row(&chrome, "Shelf");
    harness.click(shelf_row, egui::PointerButton::Primary);
    harness.settle();
    let header = harness.face(Message::SectionFasteners.text(Lang::En)).expect("the Fasteners header");
    harness.click(header, egui::PointerButton::Primary);
    harness.settle();

    // The main card has one row per line: its end and the record's name, with no numbers or combos.
    for text in ["End Rear", "Dowel 8 x 30"] {
        assert!(harness.drew(text), "the fastener row draws `{text}`: {:?}", harness.drawn);
    }
    for gone in ["Inset", "Length", "Measured from"] {
        assert!(!harness.drew(gone), "the row is not the inline editor: `{gone}`");
    }
    assert!(harness.drew(Message::AddFastenerLine.text(Lang::En)), "the family names its add button");
    let line_points =
        harness.faces.iter().filter(|(role, name, _)| *role == egui::accesskit::Role::Button && name == "−").count();
    assert_eq!(line_points, 1, "one delete button for the one line");

    // The name button opens the parameter card with the line's four values.
    let button = harness.control(egui::accesskit::Role::Button, "Dowel 8 x 30").expect("the name button");
    harness.click(button, egui::PointerButton::Primary);
    let chrome = harness.settle();
    assert!(harness.app.tabs.active().operation_card_is_open(), "the name button opens the card");
    let card = chrome.operation.expect("the open card is chrome");
    assert!(chrome.covers(card.center()), "the card is chrome over the scene");
    for text in ["Fastener line", "Dowel 8 x 30", "A length", "37", "200"] {
        assert!(harness.drew(text), "the card draws `{text}`: {:?}", harness.drawn);
    }

    // Escape closes the card without writing anything.
    let revision = harness.revision();
    let before = harness.app.tabs.active().session.project().panel(panel).expect("the shelf").clone();
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!harness.app.tabs.active().operation_card_is_open(), "Escape closes the card");
    assert_eq!(harness.revision(), revision, "and writes nothing");
    assert_eq!(harness.app.tabs.active().session.project().panel(panel), Some(&before));

    // The `+` in the section header opens the same card blank; Apply appends one line in one undo.
    let plus = harness
        .control(egui::accesskit::Role::Button, Message::AddFastenerLine.text(Lang::En))
        .expect("the Fasteners header draws the `+` button");
    harness.click(plus, egui::PointerButton::Primary);
    let chrome = harness.settle();
    assert!(harness.app.tabs.active().operation_card_is_open(), "`+` opens the blank card");
    let card = chrome.operation.expect("the blank card is chrome");
    assert!(chrome.covers(card.center()), "and is chrome too");
    let apply =
        harness.control(egui::accesskit::Role::Button, Message::Apply.text(Lang::En)).expect("the card draws Apply");
    let before_count = harness.app.tabs.active().session.project().panel(panel).expect("the shelf").machining().len();
    harness.click(apply, egui::PointerButton::Primary);
    harness.settle();
    assert!(!harness.app.tabs.active().operation_card_is_open(), "Apply closes the card");
    let after_count = harness.app.tabs.active().session.project().panel(panel).expect("the shelf").machining().len();
    assert_eq!(after_count, before_count + 1, "Apply appends one line");
    harness.press(egui::Key::Z, egui::Modifiers::CTRL);
    assert_eq!(
        harness.app.tabs.active().session.project().panel(panel).expect("the shelf").machining().len(),
        before_count,
        "one undo takes the appended line back"
    );

    // The delete button removes one line, and one undo brings it back.
    let row_before = harness.app.tabs.active().session.project().panel(panel).expect("the shelf").clone();
    assert!(row_before.machining().iter().any(|record| record.id() == line));
    let deletes: Vec<egui::Pos2> = harness
        .faces
        .iter()
        .filter(|(role, name, _)| *role == egui::accesskit::Role::Button && name == "−")
        .map(|(_, _, rect)| rect.center())
        .collect();
    assert_eq!(deletes.len(), 1, "one delete button for the one line");
    harness.click(deletes[0], egui::PointerButton::Primary);
    harness.settle();
    assert!(
        harness.app.tabs.active().session.project().panel(panel).is_some_and(|panel| panel.machining().is_empty()),
        "the delete removes the line"
    );
    harness.press(egui::Key::Z, egui::Modifiers::CTRL);
    assert!(
        harness
            .app
            .tabs
            .active()
            .session
            .project()
            .panel(panel)
            .is_some_and(|panel| panel.machining().iter().any(|record| record.id() == line)),
        "one undo brings the line back"
    );
}

#[test]
fn the_panel_material_is_chosen_in_a_browser_window_that_owns_the_pointer() {
    // U141: the panel's material row is a button that opens a browser over the scene; the family
    // list and search narrow the rows the directory holds, Escape closes without a write, a press
    // on the browser is chrome and selecting a row writes one `panel.material.set`.
    let mut harness = Harness::new("frame-material-picker");
    let chrome = harness.settle();
    // The demo session's loose shelf carries the white board; select it from the tree.
    let shelf = harness.tree_row(&chrome, "Loose shelf");
    harness.click(shelf, egui::PointerButton::Primary);
    let panel = harness.selected().first().copied().expect("the shelf is selected");
    let current = harness.app.tabs.active().session.project().panel(panel).expect("a panel");
    let current_name = current
        .material()
        .and_then(|id| harness.app.tabs.active().session.catalogue().board(id))
        .map(|board| board.name)
        .expect("the shelf's material resolves");
    // The Material section starts folded (U143), so its header is the first press.
    harness.settle();
    let header = harness.face(Message::SectionMaterial.text(Lang::En)).expect("the Material header is drawn");
    harness.click(header, egui::PointerButton::Primary);
    harness.settle();

    let button = harness
        .control(egui::accesskit::Role::Button, &current_name)
        .unwrap_or_else(|| panic!("the material row is a button named `{current_name}`: {:?}", harness.drawn));
    harness.click(button, egui::PointerButton::Primary);
    let chrome = harness.settle();
    assert!(harness.app.tabs.active().material_picker_is_open(), "the material button opens the browser");
    let picker = chrome.picker.expect("the open browser is chrome");
    assert!(chrome.covers(picker.center()), "the browser is chrome over the scene");
    let title = Message::MaterialPickerFor.with(Lang::En, ["Loose shelf"]);
    assert!(harness.drew(&title), "the browser names the panel it chooses for: {:?}", harness.drawn);
    for word in [Message::MaterialPickerAll.text(Lang::En), "Oak veneered chipboard"] {
        assert!(harness.drew(word), "the browser draws `{word}`: {:?}", harness.drawn);
    }

    // A press inside the browser picks nothing from the scene and writes nothing.
    let before = harness.revision();
    let selected = harness.selected();
    let camera = harness.camera();
    harness.click(picker.left_top() + egui::vec2(14.0, 14.0), egui::PointerButton::Primary);
    assert_eq!(harness.selected(), selected, "a press on the browser picks nothing");
    assert_eq!(harness.camera(), camera, "and starts no camera gesture");
    assert_eq!(harness.revision(), before, "and writes no revision");

    // Search narrows the rows to the matching board; a board that does not match is no longer drawn
    // inside the browser. The field takes the text, then the row is one press.
    let search = harness.text_rect(Message::MaterialPickerSearch.text(Lang::En)).center();
    harness.click(search, egui::PointerButton::Primary);
    harness.settle();
    type_text(&mut harness, "oak");
    harness.settle();
    assert!(
        !harness.drawn_rects.iter().any(|(rect, text)| picker.contains_rect(*rect) && text == "HDF back sheet"),
        "the search hides a non-matching board: {:?}",
        harness.drawn
    );
    let row = harness
        .control(egui::accesskit::Role::Button, "Oak veneered chipboard")
        .expect("the filtered row is a button in the browser");
    harness.click(row, egui::PointerButton::Primary);
    harness.settle();
    assert!(!harness.app.tabs.active().material_picker_is_open(), "choosing a row closes the browser");
    let project = harness.app.tabs.active().session.project();
    assert_eq!(
        project.panel(panel).expect("the shelf").material(),
        Some(model::ItemId::new(1, 1).expect("the oak board")),
        "the row wrote the board it names"
    );
    assert!(harness.drew("Oak veneered chipboard"), "the card names the new material: {:?}", harness.drawn);
    assert!(harness.app.tabs.active().can_undo(), "the pick is one undo entry");

    // Reopening and pressing Escape closes the browser without writing anything.
    let button = harness
        .control(egui::accesskit::Role::Button, "Oak veneered chipboard")
        .expect("the material row names the new record");
    harness.click(button, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.tabs.active().material_picker_is_open(), "the browser opens again");
    let revision = harness.revision();
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!harness.app.tabs.active().material_picker_is_open(), "Escape closes the browser");
    assert_eq!(harness.revision(), revision, "and writes nothing");
}

#[test]
fn the_corner_parameter_card_floats_over_the_scene_as_chrome() {
    // U146: the corner's treatment list and its numbers live in a card over the scene. The card is
    // chrome, so a press on it is never a pick, and Escape closes it without a write.
    let mut harness = Harness::new("frame-corner-card");
    harness.settle();
    // The Shape section starts folded (U143), so its header is the first press.
    let shape = harness.face(Message::SectionShape.text(Lang::En)).expect("the inspector draws the Shape header");
    harness.click(shape, egui::PointerButton::Primary);
    harness.settle();
    let corner =
        harness.control(egui::accesskit::Role::Button, "Corner 1").expect("the outline row draws its corner button");
    harness.click(corner, egui::PointerButton::Primary);
    let chrome = harness.settle();
    assert!(harness.app.tabs.active().operation_card_is_open(), "the press opens the parameter card");
    let card = chrome.operation.expect("the frame hands the card to the chrome");
    assert!(chrome.covers(card.center()), "the card is chrome, not scene: {card:?}");

    // A press on the card's own padding selects nothing and starts no camera gesture.
    let revision = harness.revision();
    let selected = harness.selected();
    let padding = card.left_top() + egui::vec2(4.0, 4.0);
    harness.click(padding, egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(harness.selected(), selected, "a press on the card picks nothing");
    assert_eq!(harness.revision(), revision, "and writes nothing");

    // Escape closes the card and leaves the document alone.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!harness.app.tabs.active().operation_card_is_open(), "Escape takes the card down");
    assert_eq!(harness.revision(), revision, "without an edit");
}

#[test]
fn the_drill_names_the_click_it_waits_for_and_the_keys_that_click_takes() {
    // U133, the owner's «Не хватает подсказок, что надо делать, когда ты выбрал какой-то инструмент»:
    // the drill's draft owns its own words, so the row follows the gesture — a mouth, then an axis —
    // and a repeat of the mouth is refused where the step was, not only in the log.
    let mut harness = Harness::with_session("frame-drill-hint", crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    assert!(harness.drew(Message::ViewportHint.text(Lang::En)), "an idle bar names no tool: {:?}", harness.drawn);

    harness.app.tabs.active_mut().editor.start_drilling();
    harness.settle();
    assert!(
        harness.drew(Message::DrillingStepMouth.text(Lang::En)),
        "an armed drill wants the mouth first: {:?}",
        harness.drawn
    );

    let scene = harness.scene();
    harness.click(scene.center() - egui::vec2(120.0, 40.0), egui::PointerButton::Primary);
    {
        let document = harness.app.tabs.active();
        let draft = document.editor.drilling().expect("the drill is still armed");
        assert_eq!(draft.points().len(), 1, "the click placed the mouth");
    }
    assert!(
        harness.drew(Message::DrillingStepAxis.text(Lang::En)),
        "the next click names the axis: {:?}",
        harness.drawn
    );

    // The same place twice names no axis, so the click is refused and the row says why.
    harness.click(scene.center() - egui::vec2(120.0, 40.0), egui::PointerButton::Primary);
    assert!(
        harness.drew(Message::DrillingNeedTwoPoints.text(Lang::En)),
        "a refused click says so where the step was: {:?}",
        harness.drawn
    );
    assert!(
        harness.drew(Message::DrillingStepAxis.text(Lang::En)),
        "and the tool keeps asking for its axis: {:?}",
        harness.drawn
    );
    assert_eq!(
        harness.app.tabs.active().editor.drilling().map(|draft| draft.points().len()),
        Some(1),
        "a refusal drops the point it refused and keeps the mouth"
    );

    // Escape drops the tool, and the row goes back to what it says with nothing armed.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.settle();
    assert!(harness.app.tabs.active().editor.drilling().is_none(), "Escape drops the drill");
    assert!(
        harness.drew(Message::ViewportHint.text(Lang::En)),
        "and the bar goes back to its idle sentence: {:?}",
        harness.drawn
    );
}

#[test]
fn a_finished_frame_asks_for_its_height_and_says_how_to_place_it() {
    // U133: the base's figure is the sketch's, whose own sentence the bar already carries; once the
    // figure is finished the draft is a pull, and the pull owns the words for its height.
    let mut harness = Harness::with_session("frame-box-hint", crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    {
        let document = harness.app.tabs.active_mut();
        document.editor.start_product_box_drawing(ui::DrawTool::Rectangle);
    }
    harness.settle();
    assert!(
        harness.drew("Click point 1 of 2") && harness.drew("Esc cancels"),
        "the sketch names its next point, count and cancel: {:?}",
        harness.drawn
    );

    {
        let document = harness.app.tabs.active_mut();
        document.editor.drawing_point([testkit::millimetres(0), testkit::millimetres(0)]).expect("the anchor");
        document.editor.drawing_point([testkit::millimetres(300), testkit::millimetres(200)]).expect("the base");
        document.editor.start_product_pull(Lang::En).expect("the pull starts from the finished figure");
    }
    harness.run(vec![egui::Event::PointerMoved(harness.scene().center())]);
    harness.settle();
    assert!(harness.app.tabs.active().editor.box_draft().is_some(), "the figure is a pull now");
    assert!(
        harness.drew(Message::BoxStepHeight.text(Lang::En)),
        "the pull asks for its height and names Enter and Escape: {:?}",
        harness.drawn
    );

    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.settle();
    assert!(harness.app.tabs.active().editor.box_draft().is_none(), "Escape drops the pull");
    assert!(harness.drew(Message::ViewportHint.text(Lang::En)), "and the idle sentence returns: {:?}", harness.drawn);
}

#[test]
fn an_extrude_pull_says_what_the_arrow_sets_and_how_to_accept_it() {
    // U133: the pull is one height with two ways to give it — the arrow and the card's field — and the
    // row names both and the key that accepts them.
    let (mut harness, body) = pulling("frame-extrude-hint", testkit::millimetres(40));
    assert!(
        harness.drew(Message::ExtrudeStepHeight.text(Lang::En)),
        "the pull says what it sets and how to accept it: {:?}",
        harness.drawn
    );
    assert!(harness.app.tabs.active().extrude_gizmo.is_active(), "the pull is the tool in hand");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(!harness.app.tabs.active().extrude_gizmo.is_active(), "Enter applies the height");
    assert!(harness.app.tabs.active().session.project().object(body).is_some(), "the body stays");
    assert!(
        harness.drew(Message::ViewportHint.text(Lang::En)),
        "a finished pull leaves the idle sentence: {:?}",
        harness.drawn
    );
}

#[test]
fn the_contour_edit_says_how_a_corner_drags_and_what_applies_it() {
    // U133: the working copy owns its sentence, and the card's one switch chooses between the two
    // motions, so the row and the card never tell the hand two different things about a drag (U115).
    let (mut harness, _object, _corner) = sketching("frame-contour-hint");
    assert!(
        harness.drew(Message::ContourFreeHint.text(Lang::En)),
        "a contour edit says how a corner moves and how it ends: {:?}",
        harness.drawn
    );

    harness.app.tabs.active_mut().contour_gizmo.toggle_along();
    harness.settle();
    assert!(
        harness.drew(Message::ContourAlongHint.text(Lang::En)),
        "the switch changes the sentence with the motion: {:?}",
        harness.drawn
    );

    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.settle();
    assert!(harness.app.tabs.active().editor.contour_edit().is_none(), "Escape leaves the edit");
    assert!(harness.drew(Message::ViewportHint.text(Lang::En)), "and the idle sentence returns: {:?}", harness.drawn);
}

#[test]
fn a_model_less_record_warns_before_the_click_and_a_phantom_places_one_undo_entry() {
    // O33: a record whose library holds no model says so before the click — a row on the card and a
    // sentence in the status line — and the click places the phantom as one undo entry.
    let mut harness = Harness::new("frame-insert-missing-phantom");
    harness.settle();
    let (pointer, item, name) = {
        let document = harness.app.tabs.active_mut();
        let rect = document.scene_rect().expect("the scene has a rectangle");
        let record = document.session.catalogue().items().next().expect("a record");
        assert!(record.part().is_none(), "the sample record carries no model");
        let item = record.id();
        let name = record.name().to_owned();
        document.editor.arm_insertion();
        document.editor.set_insert_item(item);
        (rect.center(), item, name)
    };
    harness.hover(pointer);
    harness.settle();
    let document = harness.app.tabs.active();
    assert!(document.editor.insert_missing_model(), "the arm knows the record carries no model");
    assert_eq!(document.editor.insert_on_missing(), Some(engine::OnMissingModel::Phantom));
    assert!(
        harness.drawn.iter().any(|text| text.contains("has no model in the library")),
        "the card and the status line state the missing model: {:?}",
        harness.drawn
    );
    assert!(
        harness.drawn.iter().any(|text| text == "Place the phantom"),
        "the card offers the phantom: {:?}",
        harness.drawn
    );
    assert!(harness.drawn.iter().any(|text| text == "Wait for a model"), "and the wait: {:?}", harness.drawn);
    let before = harness.revision();
    harness.press_at(pointer, egui::PointerButton::Primary);
    harness.release_at(pointer, egui::PointerButton::Primary);
    harness.settle();
    let document = harness.app.tabs.active();
    let placed: Vec<Id> = document
        .session
        .project()
        .root()
        .children()
        .iter()
        .map(|child| child.id())
        .filter(|id| document.session.project().is_instance(*id))
        .collect();
    assert_eq!(placed.len(), 1, "the phantom click placed one instance of `{name}` ({item})");
    assert_eq!(harness.revision().get(), before.get() + 1, "one click, one revision");
    harness.app.tabs.active_mut().undo();
    harness.settle();
    let document = harness.app.tabs.active();
    assert!(!document.session.project().is_instance(placed[0]), "one undo takes the phantom away");
}

#[test]
fn waiting_for_a_model_refuses_the_click_naming_the_record_and_writes_nothing() {
    let mut harness = Harness::new("frame-insert-missing-refuse");
    harness.settle();
    let (pointer, name) = {
        let document = harness.app.tabs.active_mut();
        let rect = document.scene_rect().expect("the scene has a rectangle");
        let record = document.session.catalogue().items().next().expect("a record");
        let name = record.name().to_owned();
        document.editor.arm_insertion();
        document.editor.set_insert_item(record.id());
        (rect.center(), name)
    };
    let ctx = harness.ctx.clone();
    harness.app.tabs.active_mut().apply_tool_outcome(
        &ctx,
        ui::ToolOutcome { pick: Some(ui::ToolPick { row: 0, option: 1 }), ..ui::ToolOutcome::default() },
    );
    harness.hover(pointer);
    harness.settle();
    let document = harness.app.tabs.active();
    assert_eq!(document.editor.insert_on_missing(), Some(engine::OnMissingModel::Refuse));
    let before = harness.revision();
    harness.press_at(pointer, egui::PointerButton::Primary);
    harness.release_at(pointer, egui::PointerButton::Primary);
    harness.settle();
    let document = harness.app.tabs.active();
    assert_eq!(harness.revision(), before, "waiting for a model writes nothing");
    let instances = document
        .session
        .project()
        .root()
        .children()
        .iter()
        .filter(|child| document.session.project().is_instance(child.id()))
        .count();
    assert_eq!(instances, 0, "no phantom was placed");
    let error = document.last_error.as_deref().unwrap_or_default();
    assert!(error.contains(&name), "the refusal names the record `{name}`: {error}");
}

#[test]
fn a_record_with_a_part_document_draws_no_missing_model_warning() {
    use catalog::{ContentHash, PartPath, PartRef};
    let base = testkit::sample_catalog();
    let target = base.items().next().expect("a record").id();
    let part =
        PartRef::new(PartPath::new("parts/hinge.z3l").expect("a part path"), ContentHash::of_bytes(b"hinge"), None);
    let items: Vec<catalog::NomenclatureItem> = base
        .items()
        .cloned()
        .map(|item| if item.id() == target { item.with_part(part.clone()) } else { item })
        .collect();
    let registries = catalog::Registries {
        kinds: base.kinds().clone(),
        properties: base.properties().clone(),
        families: base.families().clone(),
        systems: base.systems().clone(),
        sets: base.sets().clone(),
        units: base.units().clone(),
        folders: base.folders().clone(),
        axes: base.axes().clone(),
    };
    let catalogue = catalog::Catalogue::new(items, registries)
        .expect("the catalogue builds")
        .with_rules(base.rules().iter().cloned())
        .expect("its rules build");
    let mut session = engine::Session::with_directory(testkit::sample_project(), catalogue);
    let _ = &mut session;
    let mut harness = Harness::with_session("frame-insert-has-model", session);
    harness.settle();
    let pointer = {
        let document = harness.app.tabs.active_mut();
        let rect = document.scene_rect().expect("the scene has a rectangle");
        document.editor.arm_insertion();
        document.editor.set_insert_item(target);
        rect.center()
    };
    harness.hover(pointer);
    harness.settle();
    let document = harness.app.tabs.active();
    assert!(!document.editor.insert_missing_model(), "the record names its model");
    assert!(
        !harness.drawn.iter().any(|text| text.contains("no model in the library") || text == "Place the phantom"),
        "no warning row or sentence is drawn: {:?}",
        harness.drawn
    );
}

/// K22: how long the click, a drag frame and the drop of one imported part cost.
#[test]
#[ignore = "the owner's scene: run with Z3L_SCENE or local/scenes/72.z3l, in release"]
fn a_drag_of_one_part_in_the_imported_kitchen_holds_the_frame_budget() {
    use std::time::Instant;
    const SCENE: &str = "../local/scenes/72.z3l";
    let path = match std::env::var("Z3L_SCENE") {
        Ok(path) => path,
        Err(_) if std::path::Path::new(SCENE).is_file() => SCENE.to_owned(),
        Err(_) => return,
    };
    let scene = project::SceneFile::read(std::path::Path::new(&path)).expect("the owner's scene reads");
    let session = engine::Session::with_directory(scene.into_document(), testkit::sample_catalog())
        .with_contact(crate::scene_build::contact_engine())
        .with_shapes(crate::contact_shapes::contact_shapes_engine())
        .with_mesh_boolean(crate::mesh_boolean::mesh_boolean_engine());
    let mut harness = Harness::in_folder("frame-drag-kitchen", session, |_| {});
    harness.settle();
    let ctx = harness.ctx.clone();
    let time = |harness: &mut Harness, events: Vec<egui::Event>| -> f64 {
        let started = Instant::now();
        let mut output =
            ctx.run_ui(egui::RawInput { screen_rect: Some(screen()), events, ..Default::default() }, |ui| {
                harness.app.frame(ui);
            });
        output.textures_delta.clear();
        started.elapsed().as_secs_f64() * 1000.0
    };
    let part = {
        let document = harness.app.tabs.active();
        let project = document.session.project();
        let names: Vec<(model::Id, String)> = project
            .query(&model::NodeQuery::any())
            .into_iter()
            .filter(|id| project.panel(*id).is_some())
            .map(|id| (id, project.node(id).map(|node| node.name().to_owned()).unwrap_or_default()))
            .collect();
        names
            .iter()
            .find(|(_, name)| name.contains("Стойка"))
            .or_else(|| names.first())
            .map(|(id, _)| *id)
            .expect("the kitchen holds a board")
    };
    let count = harness.app.tabs.active().session.project().query(&model::NodeQuery::any()).len();
    harness.app.tabs.active_mut().frame_all();
    let _ = time(&mut harness, Vec::new());
    // Best of five, as every probe here reads a machine.
    let idle = (0..5).map(|_| time(&mut harness, Vec::new())).fold(f64::MAX, f64::min);
    let button = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    // The click that selects the part, as a hand makes it: pointer, press, release, then the frame
    // that draws its handles. Five cycles, best of five.
    let at = harness.node_point(part);
    let mut clicks = Vec::new();
    let mut picked = Vec::new();
    for _ in 0..5 {
        harness.app.tabs.active_mut().editor.select_nodes(Vec::new());
        let _ = time(&mut harness, Vec::new());
        let start = Instant::now();
        let _ = time(&mut harness, vec![egui::Event::PointerMoved(at)]);
        let _ = time(&mut harness, vec![button(at, true)]);
        let _ = time(&mut harness, vec![button(at, false)]);
        let _ = time(&mut harness, Vec::new());
        clicks.push(start.elapsed().as_secs_f64() * 1000.0);
        picked = harness.selected();
    }
    let click = clicks.iter().copied().fold(f64::MAX, f64::min);
    if !picked.contains(&part) {
        harness.app.tabs.active_mut().editor.select_nodes(vec![part]);
        let _ = time(&mut harness, Vec::new());
    }
    // The selection frame itself, best of five selections.
    let mut selections = Vec::new();
    for _ in 0..5 {
        harness.app.tabs.active_mut().editor.select_nodes(Vec::new());
        let _ = time(&mut harness, Vec::new());
        harness.app.tabs.active_mut().editor.select_nodes(vec![part]);
        selections.push(time(&mut harness, Vec::new()));
    }
    let selected = selections.iter().copied().fold(f64::MAX, f64::min);
    // A drag of the X arrow: press, pointer moves and the release. The press is repeated with no
    // movement and released at the same point, so its `measure_move` is measured without writing.
    harness.app.shell.mode = TransformMode::Move;
    let _ = time(&mut harness, Vec::new());
    let (handle, direction) = handle_point_on(&harness, part, gizmo_math::ALL_AXES, Some(gizmo_math::Axis::X))
        .expect("the part draws an X handle");
    let _ = time(&mut harness, vec![egui::Event::PointerMoved(handle)]);
    let mut presses = Vec::new();
    for _ in 0..5 {
        presses.push(time(&mut harness, vec![button(handle, true)]));
        let _ = time(&mut harness, vec![button(handle, false)]);
        let _ = time(&mut harness, Vec::new());
    }
    let press = presses.iter().copied().fold(f64::MAX, f64::min);
    let _ = time(&mut harness, vec![button(handle, true)]);
    let drag_revision = harness.revision();
    let drag_refreshes = harness.app.tabs.active().refreshes();
    let mut drags = Vec::new();
    for step in 1..=8 {
        let point = handle + direction * (step as f32 * 6.0);
        drags.push(time(&mut harness, vec![egui::Event::PointerMoved(point)]));
    }
    assert_eq!(harness.revision(), drag_revision, "no drag frame writes a revision");
    assert_eq!(harness.app.tabs.active().refreshes(), drag_refreshes, "no drag frame evaluates the scene");
    let drop_at = handle + direction * 48.0;
    let before = harness.revision();
    let before_at = harness.app.tabs.active().session.project().node(part).map(|node| node.placement());
    let before_refreshes = harness.app.tabs.active().refreshes();
    assert_eq!(harness.app.tabs.active().refreshes(), before_refreshes, "no drag frame evaluated the scene");
    let drop = time(&mut harness, vec![button(drop_at, false)]);
    let _ = time(&mut harness, Vec::new());
    let after_refreshes = harness.app.tabs.active().refreshes();
    assert_eq!(after_refreshes, before_refreshes + 1, "the release evaluated the scene once");
    let after = harness.revision();
    let after_at = harness.app.tabs.active().session.project().node(part).map(|node| node.placement());
    assert_eq!(after.get(), before.get() + 1, "the released drag commits one revision");
    let moved = after.get() > before.get() && after_at != before_at;
    let drag_best = drags.iter().copied().fold(f64::MAX, f64::min);
    let drag_worst = drags.iter().copied().fold(0.0_f64, f64::max);
    println!(
        "{path}: {count} nodes, idle {idle:.1} ms, click {click:.1} ms (picked {picked:?}), \
         selection frame {selected:.1} ms, press {press:.1} ms, drag frames best {drag_best:.1} ms \
         worst {drag_worst:.1} ms {drags:?}, drop {drop:.1} ms, moved {moved}"
    );
    if !cfg!(debug_assertions) {
        assert!(click < 100.0, "the click that selects a part cost {click:.1} ms");
        assert!(selected < 100.0, "the selection frame cost {selected:.1} ms");
        assert!(
            drag_best <= idle + 8.0,
            "a drag frame cost {drag_best:.1} ms against a still frame's {idle:.1} ms: {drags:?}"
        );
        assert!(drag_best < 16.7, "a drag frame cost {drag_best:.1} ms: {drags:?}");
    }
    assert!(harness.app.tabs.active().can_undo(), "the released drag is one undo entry");
    let landed = harness.app.tabs.active().session.project().node(part).map(|node| node.placement());
    harness.app.tabs.active_mut().session.undo().expect("one undo takes the drag back");
    assert_eq!(
        harness.app.tabs.active().session.project().node(part).map(|node| node.placement()),
        before_at,
        "undo restores the placement the drag started from"
    );
    assert_ne!(landed, before_at, "the drag moved the part before it was undone");
}

/// A reader the test drives: it names a stage and waits for the next command, so the opening state
/// can be looked at between two steps instead of racing a real file (X156).
enum ReaderStep {
    /// Report these bytes against a hundred-byte file.
    Reading(u64),
    /// Report the decoding stage and let the reader return the real scene at `source`.
    Finish,
    /// Put the decoding stage on screen and then hand the scene over to evaluate.
    Decoding,
}

fn driven_reader(
    source: std::path::PathBuf,
) -> (crate::opening::SceneReader, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<ReaderStep>) {
    use std::sync::mpsc;

    let (started, started_rx) = mpsc::channel();
    let (steps, steps_rx) = mpsc::channel::<ReaderStep>();
    let steps_rx = std::sync::Arc::new(std::sync::Mutex::new(steps_rx));
    let reader: crate::opening::SceneReader = std::sync::Arc::new(
        move |path: &std::path::Path, progress: &mut dyn FnMut(project::ReadStage), cancel: &dyn Fn() -> bool| {
            progress(project::ReadStage::Reading { bytes: 25, total: Some(100) });
            let _ = started.send(());
            loop {
                if cancel() {
                    return Err("cancelled".to_owned());
                }
                let next = match steps_rx.lock() {
                    Ok(inbox) => inbox.try_recv(),
                    Err(_) => return Err("the test reader's lock was poisoned".to_owned()),
                };
                match next {
                    Ok(ReaderStep::Reading(bytes)) => {
                        progress(project::ReadStage::Reading { bytes, total: Some(100) });
                    }
                    Ok(ReaderStep::Decoding) => {
                        progress(project::ReadStage::Decoding);
                    }
                    Ok(ReaderStep::Finish) => break,
                    Err(mpsc::TryRecvError::Empty) => {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    Err(mpsc::TryRecvError::Disconnected) => break,
                }
            }
            if path != source.as_path() {
                return Err("the reader was asked for another file".to_owned());
            }
            project::SceneFile::read(path).map_err(|error| error.to_string())
        },
    );
    (reader, started_rx, steps)
}

#[test]
fn a_delayed_reader_paints_the_opening_state_and_cancel_keeps_the_old_tab() {
    use std::time::Duration;

    let mut harness = Harness::new("frame-open-cancel");
    harness.settle();
    let directory = testkit::scratch_dir("frame-open-cancel-scene");
    let path = directory.join("delayed.z3l");
    project::SceneFile::new(testkit::sample_project()).write(&path).expect("the fixture scene writes");
    let (reader, started, steps) = driven_reader(path.clone());
    harness.app.scene_reader = reader;
    let previous = harness.app.tabs.active_id();
    let tabs = harness.app.tabs.iter().count();
    let ctx = harness.ctx.clone();

    harness.app.handle_file_action(FileAction::Open(path.clone()), &ctx);
    assert!(started.recv_timeout(Duration::from_secs(5)).is_ok(), "the worker started reading");
    // A modal measures its content on one pass and paints it on the next, exactly as the live window
    // does when the frame asks for the repaint the loading state requests (X156).
    harness.frame();
    harness.frame();
    assert!(harness.drew(Message::OpeningScene.text(Lang::En)), "the surface names itself: {:?}", harness.drawn);
    assert!(harness.drew("delayed.z3l"), "the surface names the file: {:?}", harness.drawn);
    assert!(harness.drew(Message::OpeningReading.text(Lang::En)), "the reading stage is drawn: {:?}", harness.drawn);
    assert!(harness.drew("25%"), "the determinate bar shows the bytes read: {:?}", harness.drawn);

    steps.send(ReaderStep::Reading(75)).expect("the delayed reader takes the next step");
    assert!(
        harness.until(|app| {
            app.opening
                .as_ref()
                .and_then(crate::opening::Opening::stage)
                .is_some_and(|stage| stage == ui::home::OpeningStage::Reading { done: 75, total: Some(100) })
        }),
        "the stage follows the worker's progress"
    );
    harness.frame();
    harness.frame();
    assert!(harness.drew("75%"), "the bar moves with the bytes: {:?}", harness.drawn);

    // Esc cancels the wait at once and leaves the tab that was in front as it was.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(harness.app.opening.is_none(), "Escape clears the opening state");
    assert_eq!(harness.app.tabs.iter().count(), tabs, "a cancelled open adds no tab");
    assert_eq!(harness.app.tabs.active_id(), previous, "the old tab stays in front");
    assert!(harness.app.tabs.active().last_error.is_none(), "a cancel is not a failure");
    drop(steps);
}

#[test]
fn a_delayed_reader_shows_the_stage_and_installs_the_tab_when_ready() {
    use std::time::Duration;

    let mut harness = Harness::new("frame-open-ready");
    harness.settle();
    let directory = testkit::scratch_dir("frame-open-ready-scene");
    let path = directory.join("ready.z3l");
    project::SceneFile::new(testkit::sample_project()).write(&path).expect("the fixture scene writes");
    let (reader, started, steps) = driven_reader(path.clone());
    harness.app.scene_reader = reader;
    let tabs = harness.app.tabs.iter().count();
    let ctx = harness.ctx.clone();

    harness.app.handle_file_action(FileAction::Open(path.clone()), &ctx);
    assert!(started.recv_timeout(Duration::from_secs(5)).is_ok(), "the worker started reading");
    harness.frame();
    steps.send(ReaderStep::Decoding).expect("the delayed reader names decoding");
    assert!(
        harness.until(|app| {
            app.opening
                .as_ref()
                .and_then(crate::opening::Opening::stage)
                .is_some_and(|stage| stage == ui::home::OpeningStage::Decoding)
        }),
        "the decoding stage is reported"
    );
    harness.frame();
    assert!(harness.drew(Message::OpeningDecoding.text(Lang::En)), "the surface names decoding: {:?}", harness.drawn);
    steps.send(ReaderStep::Finish).expect("the delayed reader finishes");
    assert!(
        harness.until(|app| app.tabs.iter().count() == tabs + 1 && app.opening.is_none()),
        "the prepared tab lands when the worker is ready"
    );
    assert_eq!(harness.app.tabs.active().path(), Some(path.as_path()), "the new tab is in front");
    assert!(harness.app.settings.recent.contains(&path), "a successful open is remembered");
}

#[test]
fn a_failed_open_keeps_its_sentence_in_the_opening_surface() {
    let mut harness = Harness::new("frame-open-failed");
    harness.settle();
    let directory = testkit::scratch_dir("frame-open-failed-scene");
    let path = directory.join("missing.z3l");
    let tabs = harness.app.tabs.iter().count();
    let ctx = harness.ctx.clone();

    harness.app.handle_file_action(FileAction::Open(path.clone()), &ctx);
    assert!(
        harness.until(|app| app
            .opening
            .as_ref()
            .is_some_and(|opening| matches!(opening, crate::opening::Opening::Failed { .. }))),
        "the missing file stops the open with a sentence"
    );
    harness.frame();
    harness.frame();
    assert!(harness.drew("missing.z3l"), "the failed surface names the file: {:?}", harness.drawn);
    assert!(harness.drew(Message::OpeningFailed.text(Lang::En)), "{:?}", harness.drawn);
    assert_eq!(harness.app.tabs.iter().count(), tabs, "the failed open adds no tab");

    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(harness.app.opening.is_none(), "Escape dismisses the sentence");
    assert!(harness.app.tabs.active().last_error.is_none(), "the old tab is untouched");
}

/// X156: how long a large scene takes to show its opening state and how long the whole open takes.
///
/// The owner's kitchen is 13 MB and thousands of nodes; the probe drives the real window frame, the
/// disk reader and the worker, and prints the time to the first frame that painted the opening state
/// and the total until the tab landed. It runs only when `Z3L_SCENE` names a scene, because the file
/// belongs to the owner.
#[test]
#[ignore = "the owner's scene: run with Z3L_SCENE, in release"]
fn opening_a_large_scene_paints_first_and_keeps_the_window_drawing() {
    use std::time::{Duration, Instant};

    let Ok(path) = std::env::var("Z3L_SCENE") else {
        println!("Z3L_SCENE names no saved scene");
        return;
    };
    let mut harness = Harness::new("frame-open-kitchen");
    harness.settle();
    let tabs = harness.app.tabs.iter().count();
    let ctx = harness.ctx.clone();
    let started = Instant::now();
    harness.app.handle_file_action(FileAction::Open(std::path::PathBuf::from(&path)), &ctx);
    harness.frame();
    harness.frame();
    let first_paint = started.elapsed();
    assert!(
        harness.drew(Message::OpeningScene.text(Lang::En)),
        "the opening state painted before the scene was ready: {:?}",
        harness.drawn
    );
    while harness.app.opening.is_some() {
        std::thread::sleep(Duration::from_millis(2));
        harness.frame();
    }
    let total = started.elapsed();
    assert_eq!(harness.app.tabs.iter().count(), tabs + 1, "the kitchen opened as a new tab");
    let nodes = harness.app.tabs.active().session.project().query(&model::NodeQuery::any()).len();
    println!(
        "opening a {nodes}-node scene: first paint {:.1} ms, total open {:.1} ms",
        first_paint.as_secs_f64() * 1000.0,
        total.as_secs_f64() * 1000.0
    );
}

/// X157: a click on the visible kitchen countertop selects that countertop, not a light, a
/// drilling line or a part behind the light's pane.
#[test]
#[ignore = "the owner's scene: run with Z3L_SCENE, in release"]
fn the_kitchen_camera_probe_selects_the_countertop_on_the_first_click() {
    let Ok(path) = std::env::var("Z3L_SCENE") else {
        println!("Z3L_SCENE names no saved scene");
        return;
    };
    let scene = project::SceneFile::read(std::path::Path::new(&path)).expect("the owner's scene reads");
    let session = engine::Session::with_directory(scene.into_document(), testkit::sample_catalog())
        .with_contact(crate::scene_build::contact_engine())
        .with_shapes(crate::contact_shapes::contact_shapes_engine())
        .with_mesh_boolean(crate::mesh_boolean::mesh_boolean_engine());
    let mut kernel = kernel_truck::TruckKernel::new();
    let mut cache = mesh::EvaluationCache::new();
    let mut evaluated =
        crate::scene_build::evaluate(&mut cache, &mut kernel, &session, &ui::ViewFlags::default(), None)
            .expect("the kitchen evaluates");
    evaluated.frame.camera = crate::scene_build::scene_camera(session.project(), scene::Camera::default());
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
    let shapes = crate::drilling_paint::shapes_of(&session, &ui::ViewFlags::default());
    let project = session.project();
    let points = [(687u64, geom::DVec3::new(685.2, 60.0, 858.0)), (689u64, geom::DVec3::new(60.0, 966.0, 858.0))];
    for (id, centre) in points {
        let pointer = gizmo_math::screen_point(evaluated.frame.camera, rect, centre).expect("on screen");
        assert_eq!(
            crate::drilling_paint::pick(&shapes, &evaluated.frame, rect, pointer),
            None,
            "no hidden line takes the countertop's click"
        );
        assert_eq!(
            crate::scene_gizmo::pick(evaluated.frame.camera, rect, project, pointer, &[], &ui::ViewFlags::default()),
            None,
            "no light glyph takes the countertop's click"
        );
        assert_eq!(
            crate::mesh_pick::pick_scene(rect, &evaluated.frame, pointer),
            Some(model::Id::new(id).expect("id")),
            "the first click selects the visible countertop"
        );
    }
}

/// X158: scrubbing a placement field in the inspector previews the number without evaluating the
/// kitchen per frame, and commits one command, one revision and one undo entry on release.
#[test]
#[ignore = "the owner's scene: run with Z3L_SCENE, in release"]
fn a_kitchen_parameter_scrub_evaluates_once_on_release_and_not_per_frame() {
    use std::time::Instant;
    let Ok(path) = std::env::var("Z3L_SCENE") else {
        println!("Z3L_SCENE names no saved scene");
        return;
    };
    let scene = project::SceneFile::read(std::path::Path::new(&path)).expect("the owner's scene reads");
    let session = engine::Session::with_directory(scene.into_document(), testkit::sample_catalog())
        .with_contact(crate::scene_build::contact_engine())
        .with_shapes(crate::contact_shapes::contact_shapes_engine())
        .with_mesh_boolean(crate::mesh_boolean::mesh_boolean_engine());
    let mut harness = Harness::in_folder("frame-kitchen-scrub", session, |_| {});
    harness.settle();
    let panel = model::Id::new(687).expect("the worktop");
    harness.app.tabs.active_mut().editor.select_node(Some(panel));
    let chrome = harness.settle();
    let inspector = chrome.panels.right.expect("the inspector is up");
    let header = harness
        .drawn_rects
        .iter()
        .find(|(rect, text)| inspector.contains_rect(*rect) && text == "Dimensions")
        .map(|(rect, _)| rect.center())
        .expect("the Dimensions section header");
    harness.click(header, egui::PointerButton::Primary);
    let chrome = harness.settle();
    let inspector = chrome.panels.right.expect("the inspector is up");
    let before = harness.app.tabs.active().session.project().panel(panel).expect("the worktop").nominal_size();
    let field = harness
        .field_at(inspector, &before.length().millimetres_f64().round().to_string())
        .expect("the Length field prints the nominal length");
    let revision = harness.revision();
    let refreshes = harness.app.tabs.active().refreshes();

    // Press and drag: the field shows its running number, the document stays still.
    let started = Instant::now();
    harness.press_at(field, egui::PointerButton::Primary);
    let press = started.elapsed().as_secs_f64() * 1000.0;
    let mut moves = Vec::new();
    for step in 7..=8 {
        let started = Instant::now();
        harness.run(vec![egui::Event::PointerMoved(field + egui::vec2(step as f32, 0.0))]);
        moves.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    assert_eq!(harness.revision(), revision, "a scrub previews without writing a revision per frame");
    assert_eq!(harness.app.tabs.active().refreshes(), refreshes, "a scrub frame evaluates no scene");

    // Release commits the number once and the next frame evaluates the scene once.
    let started = Instant::now();
    harness.release_at(field + egui::vec2(8.0, 0.0), egui::PointerButton::Primary);
    let release_frame = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(harness.revision().get(), revision.get() + 1, "release is one command and one revision");
    let started = Instant::now();
    harness.frame();
    let first_frame = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(harness.app.tabs.active().refreshes(), refreshes + 1, "release evaluates the scene once");
    let after = harness.app.tabs.active().session.project().panel(panel).expect("the worktop").nominal_size();
    assert!(
        (after.length().millimetres_f64() - before.length().millimetres_f64() - 4.0).abs() < 0.001,
        "eight points move the field four millimetres: {} from {}",
        after.length().millimetres_f64(),
        before.length().millimetres_f64()
    );
    assert!(harness.app.tabs.active().can_undo(), "the scrub is one undo entry");
    println!(
        "scrub: press {press:.1} ms, move frames {moves:?}, release frame {release_frame:.1} ms, first frame {first_frame:.1} ms"
    );
    harness.app.tabs.active_mut().session.undo().expect("one undo takes the scrub back");
    assert_eq!(
        harness.app.tabs.active().session.project().panel(panel).expect("the worktop").nominal_size(),
        before,
        "undo restores the nominal size"
    );
    if !cfg!(debug_assertions) {
        assert!(moves.iter().all(|ms| *ms < 16.7), "every scrub frame stays inside the frame budget: {moves:?}");
        assert!(release_frame < 16.7, "the release frame stays inside the frame budget: {release_frame:.1} ms");
        assert!(first_frame < 16.7, "the one evaluation frame stays inside the budget: {first_frame:.1} ms");
    }
}

/// X159/N40: the owner's 687 worktop takes the profile on its banded front and end edges, trims
/// those bands and meshes a smooth arc; the contour worktop 689 takes one whole-contour roundover
/// on its rounded plan ring and builds without a missing panel.
#[test]
#[ignore = "the owner's scene: run with Z3L_SCENE, in release"]
fn the_kitchen_worktops_take_the_profile_and_trim_their_bands() {
    let Ok(path) = std::env::var("Z3L_SCENE") else {
        println!("Z3L_SCENE names no saved scene");
        return;
    };
    let scene = project::SceneFile::read(std::path::Path::new(&path)).expect("the owner's scene reads");
    let mut project = scene.into_document();
    let worktop = model::Id::new(687).expect("the worktop");
    let ring = model::Id::new(689).expect("the contour worktop");
    assert!(!project.panel(worktop).expect("worktop").is_contour());
    assert!(project.panel(ring).expect("ring worktop").is_contour());
    let right = model::EdgeRef::Rect { edge: model::RectEdge::Right.id() };
    let top = model::EdgeRef::Rect { edge: model::RectEdge::Top.id() };
    for (edge, radius) in [(right, 6), (top, 6)] {
        let profile = model::EdgeProfile::roundover(edge, testkit::millimetres(radius)).expect("profile");
        project.set_panel_profile(worktop, profile).expect("the banded worktop edge takes the profile");
    }
    let panel = project.panel(worktop).expect("worktop");
    assert!(panel.profile_at(right).is_some() && panel.profile_at(top).is_some());
    assert!(!panel.has_band_on(right), "the end band is trimmed");
    assert!(!panel.has_band_on(top), "the front band is trimmed");
    assert!(panel.edge_banding().is_empty(), "both bands of 687 were on the profiled edges");
    let ring_profile = model::EdgeProfile::postform(
        model::ProfileTarget::WholeContour,
        testkit::millimetres(6),
        units::Length::ZERO,
        model::ThicknessShift::ZERO,
    )
    .expect("whole-contour ring profile");
    project.set_panel_profile(ring, ring_profile).expect("the contour worktop takes the whole-contour profile");
    assert!(
        project.panel(ring).expect("ring worktop").profile_on(model::ProfileTarget::WholeContour).is_some(),
        "689 carries the whole-contour profile"
    );

    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut kernel = kernel_truck::TruckKernel::new();
    let mut cache = mesh::EvaluationCache::new();
    let evaluated = crate::scene_build::evaluate(&mut cache, &mut kernel, &session, &ui::ViewFlags::default(), None)
        .expect("the profiled kitchen evaluates");
    assert!(evaluated.failures.is_empty(), "no profile failure: {:?}", evaluated.failures);
    assert!(
        evaluated.frame.drawables().iter().any(|drawable| drawable.id == ring),
        "the rounded contour worktop 689 is still drawn"
    );
    let drawable =
        evaluated.frame.drawables().iter().find(|drawable| drawable.id == worktop).expect("the worktop body draws");
    let mut arc: std::collections::BTreeSet<(i64, i64)> = std::collections::BTreeSet::new();
    for position in &drawable.mesh.positions {
        let (y, z) = (f64::from(position[1]), f64::from(position[2]));
        if y > 600.0 - 6.0 + 0.05 && y < 600.0 - 0.05 && z > 32.05 && z < 37.95 {
            let distance = (y - 594.0).hypot(z - 32.0);
            if (distance - 6.0).abs() < 0.02 {
                arc.insert(((y * 1000.0).round() as i64, (z * 1000.0).round() as i64));
            }
        }
    }
    println!("kitchen worktop arc points {}", arc.len());
    assert!(arc.len() >= 10, "the front roundover is a smooth sampled arc: {} points", arc.len());
}

#[test]
fn the_sweep_tool_hints_every_step_previews_the_picked_drawings_and_commits_one_undo_entry() {
    // F3, ADR 0358, the owner's 3ds Max rule: press Sweep, pick the closed profile drawing, then
    // the open trajectory path; the bar names every step, the body replaces the profile drawing in
    // the preview, and Enter stores it in one undo entry.
    let mut session = crate::scene_build::empty_session().expect("an empty scene");
    let root = session.project().root().id();
    let profile_path = model::Path::polyline(
        vec![
            [testkit::millimetres(0), testkit::millimetres(12)],
            [testkit::millimetres(5), testkit::millimetres(3)],
            [testkit::millimetres(4), testkit::millimetres(-6)],
            [testkit::millimetres(0), testkit::millimetres(-8)],
            [testkit::millimetres(-4), testkit::millimetres(-6)],
            [testkit::millimetres(-5), testkit::millimetres(3)],
        ],
        true,
    )
    .expect("a teardrop profile");
    let profile = session
        .dispatch(
            "object.path.create",
            &serde_json::json!({
                "parent": root,
                "name": "Profile",
                "placement": model::Placement::IDENTITY,
                "path": profile_path,
            }),
        )
        .expect("profile node")
        .created_id()
        .expect("profile id");
    let spine_path = model::Path::polyline(
        vec![
            [testkit::millimetres(0), testkit::millimetres(0)],
            [testkit::millimetres(14), testkit::millimetres(52)],
            [testkit::millimetres(-2), testkit::millimetres(118)],
        ],
        false,
    )
    .expect("an S-shaped spine");
    let upright = model::Placement::new(geom::DVec3::ZERO, geom::DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2))
        .expect("upright");
    let trajectory = session
        .dispatch(
            "object.path.create",
            &serde_json::json!({
                "parent": root,
                "name": "Spine",
                "placement": upright,
                "path": spine_path,
            }),
        )
        .expect("trajectory node")
        .created_id()
        .expect("trajectory id");

    let mut harness = Harness::with_session("sweep-tool", session);
    if let Some(tab) = ui::toolbars::spec::tab("model") {
        harness.app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    harness.settle();
    let before = harness.revision();
    assert!(
        !harness.drew(Message::SweepStepProfile.text(Lang::En)),
        "an idle bar does not ask for a profile: {:?}",
        harness.drawn
    );

    // Step 1: the ribbon cell arms the mode and the bar asks for the closed profile.
    let cell = harness.face(Message::ToolSweep.text(Lang::En)).expect("the Sweep cell is on the Model strip");
    harness.click(cell, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().editor.sweep_arm().is_some(), "the cell arms the sweep mode");
    assert_eq!(harness.revision(), before, "arming writes nothing");
    assert!(harness.drew(Message::SweepStepProfile.text(Lang::En)), "step 1 names the profile: {:?}", harness.drawn);

    // Step 2: the profile pick moves the bar on to the trajectory.
    harness.app.tabs.active_mut().editor.select_node(Some(profile));
    harness.settle();
    let arm = harness.app.tabs.active().editor.sweep_arm().expect("still armed").clone();
    assert_eq!(arm.profile(), Some(profile));
    assert_eq!(arm.hint(), Message::SweepStepPath);
    assert!(harness.drew(Message::SweepStepPath.text(Lang::En)), "step 2 names the trajectory: {:?}", harness.drawn);
    assert!(harness.app.tabs.active().session.preview().is_empty(), "one drawing is not a sweep yet");

    // Step 3: the trajectory pick builds the body in the overlay without writing a revision, the
    // bar asks for the check, and the card names both drawings.
    harness.app.tabs.active_mut().editor.select_node(Some(trajectory));
    harness.settle();
    let document = harness.app.tabs.active();
    let arm = document.editor.sweep_arm().expect("still armed").clone();
    assert_eq!(arm.profile(), Some(profile), "the profile pick survives the second click");
    assert_eq!(arm.trajectory(), Some(trajectory));
    assert_eq!(arm.hint(), Message::SweepStepReady);
    assert!(arm.is_ready(), "both drawings build the swept body");
    assert!(document.session.preview().geometry(profile).is_some(), "the preview replaces the profile drawing");
    assert_eq!(harness.revision(), before, "a preview is not an edit");
    assert!(
        harness.drew(Message::SweepStepReady.text(Lang::En)),
        "step 3 names the check and the keys: {:?}",
        harness.drawn
    );
    let view = document.card_view(Lang::En).expect("the sweep card shows once a body is ready");
    assert_eq!(view.title, Some(Message::ToolSweep));
    let note = view.note.as_deref().expect("the card names the picked drawings");
    assert!(note.contains("Profile") && note.contains("Spine"), "the card note names both: {note}");
    let body = document.session.drawn_geometry(profile).expect("the preview geometry");
    let body = body.as_constructive().expect("a constructive body");
    let mesh = param::build_sweep_mesh(body).expect("the preview mesh");
    let (min, max) = mesh.bounds_micrometres();
    assert!(max[2] - min[2] >= 118_000, "the body reaches the spine's tip: {:?}..{:?}", min, max);

    // Enter commits the previewed body in one undo entry and selects it; both drawings are spent.
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    let document = harness.app.tabs.active();
    assert!(document.editor.sweep_arm().is_none(), "the tool ended with its command");
    assert!(document.session.preview().is_empty(), "the overlay goes with the mode");
    let selected = document.editor.selected_nodes().to_vec();
    let [object] = selected.as_slice() else {
        panic!("the committed sweep is the selection: {selected:?}");
    };
    let project = document.session.project();
    assert!(project.object(profile).is_none() && project.object(trajectory).is_none(), "both drawings are consumed");
    let sweep = project.object_sweep(*object).expect("a sweep body").clone();
    assert_eq!(sweep.stations().len(), 3, "two line legs are three stations");
    assert_eq!(sweep.stations()[2].at[2].micrometres(), 118_000, "the guide reaches the spine's tip in the body frame");
    assert!(harness.revision() != before, "the command moved the revision");
    harness.app.tabs.active_mut().session.undo().expect("one undo entry");
    let project = harness.app.tabs.active().session.project();
    assert!(project.object(*object).is_none(), "undo removes the body");
    assert!(project.object(profile).is_some() && project.object(trajectory).is_some(), "undo restores both drawings");
    harness.app.tabs.active_mut().session.redo().expect("one redo brings the one entry back");
    let project = harness.app.tabs.active().session.project();
    assert!(project.object_sweep(*object).is_ok(), "redo restores the body");
    assert!(project.object(profile).is_none() && project.object(trajectory).is_none(), "and consumes both drawings");
    harness.app.tabs.active_mut().session.undo().expect("undo again for the tail of the test");

    // Escape drops the next preview for free: no revision and no node.
    let revision = harness.revision();
    harness.app.tabs.active_mut().editor.select_nodes(vec![profile, trajectory]);
    {
        let document = harness.app.tabs.active_mut();
        document.editor.start_sweep(document.session.project());
    }
    harness.settle();
    assert!(harness.app.tabs.active().editor.sweep_arm().is_some_and(ui::SweepArm::is_ready));
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    let document = harness.app.tabs.active();
    assert!(document.editor.sweep_arm().is_none(), "Escape drops the arm");
    assert!(document.session.preview().is_empty(), "Escape drops the preview");
    assert_eq!(harness.revision(), revision, "and writes nothing");
}

/// A box object of `edge` millimetres centred on its own origin, placed at `placement`.
fn box_object(project: &mut model::Project, name: &str, edge: i64, placement: model::Placement) -> Id {
    let mesh = testkit::cube_mesh(testkit::millimetres(edge));
    let root = project.root().id();
    project.add_object(root, name, placement, model::Geometry::mesh(mesh)).expect("a box object")
}

fn pid(value: u32) -> model::ContactPlaneId {
    model::ContactPlaneId::new(value).expect("plane id")
}

/// A session with the real contact and shape adapters around `project`, for the frame's probes.
fn probe_session(project: model::Project) -> engine::Session {
    engine::Session::with_directory(project, testkit::sample_catalog())
        .with_contact(crate::scene_build::contact_engine())
        .with_shapes(crate::contact_shapes::contact_shapes_engine())
}

/// The visible face of `node` facing the camera: a world point and its outward world normal.
fn visible_face(harness: &Harness, node: Id) -> (model::Placement, (geom::DVec3, geom::DVec3)) {
    let document = harness.app.tabs.active();
    let project = document.session.project();
    let world = project.world_placement(node).expect("the node has a world frame");
    let (min, max) = project.bounds_local(node).expect("the node has a box");
    let centre = (min + max) * 0.5;
    let toward = world.rotation().conjugate() * (harness.camera().eye() - world.transform_point(centre));
    let axis =
        [0usize, 1, 2].into_iter().max_by(|a, b| toward[*a].abs().total_cmp(&toward[*b].abs())).expect("three axes");
    let positive = toward[axis] >= 0.0;
    let mut local = centre;
    let mut normal = geom::DVec3::ZERO;
    let fixed = if positive { max[axis] } else { min[axis] };
    let sign = if positive { 1.0 } else { -1.0 };
    match axis {
        0 => {
            local.x = fixed;
            normal.x = sign;
        }
        1 => {
            local.y = fixed;
            normal.y = sign;
        }
        _ => {
            local.z = fixed;
            normal.z = sign;
        }
    }
    (world, (world.transform_point(local), world.rotation() * normal))
}

/// A screen point on `host`'s top face where the probe really meets `host` and the point is visible.
fn visible_top_face_of(harness: &Harness, host: Id) -> (geom::DVec3, geom::DVec3, egui::Pos2) {
    let document = harness.app.tabs.active();
    let project = document.session.project();
    let (min, max) = project.bounds_local(host).expect("the host has a box");
    let world = project.world_placement(host).expect("the host has a world frame");
    let rect = harness.scene();
    let camera = harness.camera();
    let sight = model::Sight::none();
    let mut candidates = Vec::new();
    for ix in 1..=5 {
        for iy in 1..=5 {
            let a = f64::from(ix) / 6.0;
            let b = f64::from(iy) / 6.0;
            let local = geom::DVec3::new(min.x + (max.x - min.x) * a, min.y + (max.y - min.y) * b, max.z);
            candidates.push(world.transform_point(local));
        }
    }
    for point in candidates {
        let Some(at) = gizmo_math::screen_point(camera, rect, point) else { continue };
        if !rect.contains(at) {
            continue;
        }
        let ray = gizmo_math::ray_to(at, rect, camera);
        if let Some(probe) =
            crate::gizmo_math::surface_under(project, document.session.contact(), ray.origin(), ray.direction(), sight)
            && probe.hit.id == host
        {
            return (probe.face.point, probe.face.normal, at);
        }
    }
    panic!("no visible top-face point of {host:?} was under the probe");
}

#[test]
fn the_contact_plane_is_picked_on_the_object_surface_in_one_undo() {
    // U214: the ribbon draws the contact authoring cells (H5 moved them out of the placement
    // card); the click on the object sets the local origin and outward normal, a hover previews
    // it without a revision, the ribbon clears it and one undo restores it.
    let mut project = model::Project::new(model::Container::new(
        Id::new(1).expect("root"),
        "Root",
        model::Placement::IDENTITY,
        Vec::new(),
    ))
    .expect("an empty project");
    let prop = box_object(&mut project, "Prop", 100, model::Placement::IDENTITY);
    let mut harness = Harness::with_session("contact-plane-pick", probe_session(project));
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(prop));
    if let Some(tab) = ui::toolbars::spec::tab("furniture") {
        harness.app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    harness.settle();
    let revision = harness.revision();
    let set_cell =
        harness.face(Message::CmdSetContactPlane.text(Lang::En)).expect("the ribbon draws the Set contact plane cell");
    harness.click(set_cell, egui::PointerButton::Primary);
    assert_eq!(harness.revision(), revision, "arming the plane pick writes nothing");
    let arm = harness.app.tabs.active().editor.contact_arm().expect("the plane pick is armed");
    assert_eq!((arm.node, arm.target), (prop, ui::ContactTarget::Plane));
    assert!(
        harness.drew(Message::ContactPlaneArmed.text(Lang::En)),
        "the bar names the plane step: {:?}",
        harness.drawn
    );

    let (world, (world_point, world_normal)) = visible_face(&harness, prop);
    let rect = harness.scene();
    let camera = harness.camera();
    let at = gizmo_math::screen_point(camera, rect, world_point).expect("the face is on screen");
    let document = harness.app.tabs.active();
    let ray = gizmo_math::ray_to(at, rect, camera);
    let probe = document
        .session
        .project()
        .probe(ray.origin(), ray.direction(), model::Sight::none(), Some(document.session.contact()))
        .expect("the pointer meets the box");
    assert_eq!(probe.hit.id, prop);
    let _ = world_normal;
    harness.hover(at);
    assert_eq!(harness.revision(), revision, "the preview draws the plane without an edit");
    harness.click(at, egui::PointerButton::Primary);

    let project = harness.app.tabs.active().session.project();
    let plane = project.primary_contact_plane(prop).expect("the click wrote the plane");
    let inverse = world.inverse().expect("rigid frame inverse");
    let expected_origin = inverse.transform_point(probe.face.point);
    let expected_normal =
        inverse.transform_vector(probe.face.normal).try_normalize().expect("the probe normal has a direction");
    for (actual, expected) in plane.origin().into_iter().zip([expected_origin.x, expected_origin.y, expected_origin.z])
    {
        assert!(
            (actual.millimetres_f64() - expected).abs() < 0.001,
            "origin round-trips: {actual:?} against {expected}"
        );
    }
    assert!(plane.normal().dot(expected_normal) > 0.999_999, "the local normal round-trips");
    assert_eq!(harness.revision().get(), revision.get() + 1, "one plane pick is one revision");
    assert!(harness.app.tabs.active().editor.contact_arm().is_none(), "the pick ends with its click");
    harness.app.tabs.active_mut().session.undo().expect("one undo clears the plane");
    assert!(harness.app.tabs.active().session.project().contact_planes(prop).is_none());
    assert!(!harness.app.tabs.active().can_undo(), "one undo restores the node without a plane");

    // Arming again from the ribbon and picking the face writes the plane back.
    harness.settle();
    let set_cell = harness.face(Message::CmdSetContactPlane.text(Lang::En)).expect("Set contact plane again");
    harness.click(set_cell, egui::PointerButton::Primary);
    harness.settle();
    harness.hover(at);
    harness.click(at, egui::PointerButton::Primary);
    let plane = harness.app.tabs.active().session.project().primary_contact_plane(prop).expect("the picked plane");
    assert!(plane.normal().dot(expected_normal) > 0.999_999, "the outward face normal is the plane's");

    // The ribbon's clear cell writes the clear command, and one undo restores the plane.
    harness.settle();
    let before_clear = harness.revision();
    let clear =
        harness.face(Message::CmdClearContactPlane.text(Lang::En)).expect("the ribbon draws Clear contact plane");
    harness.click(clear, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().session.project().contact_planes(prop).is_none(), "clear removes the plane");
    assert_eq!(harness.revision().get(), before_clear.get() + 1, "one clear is one revision");
    harness.app.tabs.active_mut().session.undo().expect("one undo restores the plane");
    let restored = harness.app.tabs.active().session.project().primary_contact_plane(prop).expect("restored plane");
    assert_eq!(restored, plane, "the plane comes back bit for bit");

    // Escape leaves an armed pick without writing anything.
    harness.settle();
    let set_cell = harness.face(Message::CmdSetContactPlane.text(Lang::En)).expect("Set contact plane once more");
    harness.click(set_cell, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().editor.contact_arm().is_some());
    let revision = harness.revision();
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.contact_arm().is_none(), "Escape leaves the armed pick");
    assert_eq!(harness.revision(), revision, "and writes nothing");
}

#[test]
fn the_contact_attach_picks_an_opposing_host_face_and_writes_one_binding() {
    let mut project = model::Project::new(model::Container::new(
        Id::new(1).expect("root"),
        "Root",
        model::Placement::IDENTITY,
        Vec::new(),
    ))
    .expect("an empty project");
    let host = box_object(&mut project, "Worktop", 200, model::Placement::IDENTITY);
    project
        .add_contact_plane(
            host,
            model::ContactPlane::new(
                pid(1),
                [
                    units::Length::from_millimetres(0).expect("0"),
                    units::Length::from_millimetres(0).expect("0"),
                    units::Length::from_millimetres(100).expect("100"),
                ],
                geom::DVec3::Z,
            )
            .expect("host target plane"),
        )
        .expect("host target plane");
    let far = model::Placement::new(geom::DVec3::new(-350.0, -250.0, 280.0), geom::DQuat::IDENTITY).expect("place");
    let prop = box_object(&mut project, "Prop", 40, far);
    project
        .add_contact_plane(
            prop,
            model::ContactPlane::new(pid(1), [units::Length::ZERO; 3], -geom::DVec3::Z).expect("plane"),
        )
        .expect("the prop's plane");
    let mut harness = Harness::with_session("contact-host-pick", probe_session(project));
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(prop));
    if let Some(tab) = ui::toolbars::spec::tab("furniture") {
        harness.app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    harness.settle();
    let revision = harness.revision();
    let before = harness.app.tabs.active().session.project().world_placement(prop).expect("prop world");
    let place_cell =
        harness.face(Message::CmdPlaceOnContact.text(Lang::En)).expect("the ribbon draws the Place on contact cell");
    harness.click(place_cell, egui::PointerButton::Primary);
    assert_eq!(harness.revision(), revision, "arming the host pick writes nothing");
    assert_eq!(
        harness.app.tabs.active().editor.contact_arm().map(|arm| (arm.node, arm.target)),
        Some((prop, ui::ContactTarget::Host))
    );
    assert!(harness.drew(Message::ContactHostArmed.text(Lang::En)), "the bar names the host step: {:?}", harness.drawn);
    let (point, normal, at) = visible_top_face_of(&harness, host);
    assert!(normal.z > 0.99, "the top face is the opposing host face: {normal:?}");
    harness.hover(at);
    assert_eq!(harness.revision(), revision, "the host preview writes nothing");
    harness.click(at, egui::PointerButton::Primary);
    let project = harness.app.tabs.active().session.project();
    let binding = project.contact_host(prop).expect("the click bound the item");
    assert_eq!(binding.host(), host);
    let placed = project.world_placement(prop).expect("attached world");
    assert!((placed.translation() - point).length() < 0.01, "the item landed on the picked face point");
    assert_eq!(harness.revision().get(), revision.get() + 1, "one attach is one revision");
    assert!(harness.app.tabs.active().editor.contact_arm().is_none());
    harness.app.tabs.active_mut().session.undo().expect("one undo removes the binding");
    let project = harness.app.tabs.active().session.project();
    assert!(project.contact_host(prop).is_none(), "the binding is gone");
    assert_eq!(project.world_placement(prop), Some(before), "and the placement returns");
    assert!(!harness.app.tabs.active().can_undo(), "one undo removed the whole attach");

    // Attaching again and detaching from the ribbon's Detach cell keeps the placement and spends
    // one undo entry; the undo restores the binding.
    harness.settle();
    let place_cell = harness.face(Message::CmdPlaceOnContact.text(Lang::En)).expect("Place on contact again");
    harness.click(place_cell, egui::PointerButton::Primary);
    let (_, _, at) = visible_top_face_of(&harness, host);
    harness.hover(at);
    harness.click(at, egui::PointerButton::Primary);
    let bound_world = harness.app.tabs.active().session.project().world_placement(prop).expect("bound world");
    harness.settle();
    let revision = harness.revision();
    let detach_cell =
        harness.face(Message::CmdDetachContact.text(Lang::En)).expect("the ribbon draws Detach from host");
    harness.click(detach_cell, egui::PointerButton::Primary);
    let project = harness.app.tabs.active().session.project();
    assert!(project.contact_host(prop).is_none(), "detach clears the binding");
    assert!(project.primary_contact_plane(prop).is_some(), "the plane stays on the item");
    assert_eq!(project.world_placement(prop), Some(bound_world), "detach keeps the placement");
    assert_eq!(harness.revision().get(), revision.get() + 1, "one detach is one revision");
    harness.app.tabs.active_mut().session.undo().expect("one undo restores the binding");
    let project = harness.app.tabs.active().session.project();
    assert_eq!(project.contact_host(prop).map(|binding| binding.host()), Some(host), "the binding returns");

    // Deleting the host through the engine detaches the surviving item in the same revision.
    let before_remove = harness.app.tabs.active().session.project().world_placement(prop).expect("bound placement");
    let revision = harness.revision();
    harness
        .app
        .tabs
        .active_mut()
        .session
        .dispatch(engine::node_cmds::NODE_DELETE_ID, &serde_json::json!({ "node": host }))
        .expect("remove the host");
    harness.settle();
    let project = harness.app.tabs.active().session.project();
    assert!(project.contact_host(prop).is_none(), "the host removal detaches its item");
    assert_eq!(project.world_placement(prop), Some(before_remove), "and keeps its placement");
    assert_eq!(harness.revision().get(), revision.get() + 1, "the removal and detach are one revision");
}

#[test]
fn a_bound_item_slides_on_its_host_jumps_to_another_and_refuses_a_lift() {
    let mut project = model::Project::new(model::Container::new(
        Id::new(1).expect("root"),
        "Root",
        model::Placement::IDENTITY,
        Vec::new(),
    ))
    .expect("an empty project");
    let host_one = box_object(&mut project, "Host One", 200, model::Placement::IDENTITY);
    let host_two_place =
        model::Placement::new(geom::DVec3::new(400.0, 0.0, 0.0), geom::DQuat::IDENTITY).expect("the second host");
    let host_two = box_object(&mut project, "Host Two", 200, host_two_place);
    let item_place = model::Placement::new(geom::DVec3::new(0.0, 0.0, 120.0), geom::DQuat::IDENTITY).expect("item");
    let item = box_object(&mut project, "Handle", 40, item_place);
    let plane = model::ContactPlane::new(
        pid(1),
        [
            units::Length::from_millimetres(0).expect("0"),
            units::Length::from_millimetres(0).expect("0"),
            units::Length::from_millimetres(-20).expect("-20"),
        ],
        -geom::DVec3::Z,
    )
    .expect("the item's bottom plane");
    project.add_contact_plane(item, plane).expect("set the plane");
    project
        .add_contact_plane(
            host_one,
            model::ContactPlane::new(
                pid(1),
                [units::Length::ZERO, units::Length::ZERO, units::Length::from_millimetres(100).expect("100")],
                geom::DVec3::Z,
            )
            .expect("host one top plane"),
        )
        .expect("host one target");
    project
        .add_contact_plane(
            host_two,
            model::ContactPlane::new(
                pid(1),
                [
                    units::Length::from_millimetres(400).expect("400"),
                    units::Length::ZERO,
                    units::Length::from_millimetres(100).expect("100"),
                ],
                geom::DVec3::Z,
            )
            .expect("host two top plane"),
        )
        .expect("host two target");
    project
        .attach_contact(item, pid(1), host_one, pid(1), [units::Length::ZERO; 2], units::Degrees::from_millidegrees(0))
        .expect("attach");
    let mut harness = Harness::with_session("contact-bound-drag", probe_session(project));
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(item));
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();

    // Slide along the host face: the preview stays on the plane and one drop is one revision.
    let before = harness.app.tabs.active().session.project().world_placement(item).expect("bound item world");
    let body = piece_middle(&harness, item);
    let pivot = harness.app.tabs.active().session.project().pivot_world(item).expect("item pivot");
    let slide_target = pivot + geom::DVec3::new(40.0, 0.0, 0.0);
    let travel =
        gizmo_math::screen_point(harness.camera(), harness.scene(), slide_target).expect("target on screen") - body;
    let revision = harness.revision();
    harness.carry(body, travel);
    let project = harness.app.tabs.active().session.project();
    let slid = project.world_placement(item).expect("slid item world");
    assert_eq!(project.contact_host(item).map(|binding| binding.host()), Some(host_one));
    assert!((slid.translation().z - before.translation().z).abs() < 0.01, "the item stayed on the face: {slid:?}");
    assert!(slid.translation().x > before.translation().x + 1.0, "and slid along it: {slid:?}");
    assert_eq!(harness.revision().get(), revision.get() + 1, "one slide is one undo entry");

    // Jump to the second opposing host: the pointer names its face and the release writes one binding.
    let project = harness.app.tabs.active().session.project();
    let (other_min, other_max) = project.bounds_local(host_two).expect("second host box");
    let _ = (other_min, other_max);
    let other_top = geom::DVec3::new(400.0, 0.0, 100.0);
    let from_body = piece_middle(&harness, item);
    let to_screen =
        gizmo_math::screen_point(harness.camera(), harness.scene(), other_top).expect("other top on screen");
    let revision = harness.revision();
    harness.click(from_body, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().holding_piece(), "the bound item is in hand");
    harness.hover(to_screen);
    assert_eq!(harness.revision(), revision, "the rehost preview writes nothing");
    harness.click(to_screen, egui::PointerButton::Primary);
    let project = harness.app.tabs.active().session.project();
    let binding = project.contact_host(item).expect("still bound");
    assert_eq!(binding.host(), host_two, "the drop moved the binding to the second host");
    let jumped = project.world_placement(item).expect("rehosted world");
    assert!((jumped.translation().x - 400.0).abs() < 0.5, "the item landed under the pointer: {jumped:?}");
    assert!((jumped.translation().z - 120.0).abs() < 0.5, "and sits on the second face: {jumped:?}");
    assert_eq!(harness.revision().get(), revision.get() + 1, "one rehost is one undo entry");
    harness.app.tabs.active_mut().session.undo().expect("one undo returns the binding");
    let project = harness.app.tabs.active().session.project();
    assert_eq!(project.contact_host(item).map(|binding| binding.host()), Some(host_one));
    let restored = project.world_placement(item).expect("restored world");
    assert!((restored.translation().x - slid.translation().x).abs() < 0.01);

    // Lifting with the free move's normal handle is refused with the reason, and writes nothing.
    harness.app.shell.mode = TransformMode::Move;
    harness.settle();
    let axes = harness.app.tabs.active().session.project().move_axes(&[item]);
    assert_eq!(axes, [true, true, true], "an unclassified box offers all three handles");
    let (handle, direction) =
        handle_point_on(&harness, item, axes, Some(gizmo_math::Axis::Z)).expect("the Z handle runs inside the scene");
    let before_lift = harness.app.tabs.active().session.project().world_placement(item).expect("world");
    let revision = harness.revision();
    harness.drag(handle, direction * 60.0, egui::PointerButton::Primary);
    let error = harness.app.tabs.active().last_error.clone().expect("the lift is refused with a sentence");
    assert!(error.contains("host face"), "the reason names the host face: {error}");
    let project = harness.app.tabs.active().session.project();
    assert_eq!(project.world_placement(item), Some(before_lift), "a refused lift moves nothing");
    assert_eq!(harness.revision(), revision, "and writes no revision");
}

/// The screen point on the ring about world `axis` at `start` radians, and the travel to turn `turn`.
///
/// The start angle sits in the widest gap between the projected rings: the default isometric view
/// can bring two rings within a few points of one another at 45 degrees.
fn ring_drag_about(harness: &Harness, node: Id, axis: geom::DVec3, start: f64, turn: f64) -> (egui::Pos2, egui::Vec2) {
    let document = harness.app.tabs.active();
    let project = document.session.project();
    let pivot = project.pivot_world(node).expect("a pivot");
    let radius = document.camera().distance() * harness.app.settings.gizmo.ring_factor();
    let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
    let seed = if axis.x.abs() < 0.9 { geom::DVec3::X } else { geom::DVec3::Y };
    let u = (seed - axis * seed.dot(axis)).try_normalize().expect("a ring basis tangent");
    let v = axis.cross(u).try_normalize().expect("a ring basis tangent");
    let at = |angle: f64| {
        let offset = (u * angle.cos() + v * angle.sin()) * radius;
        gizmo_math::screen_point(document.camera(), rect, pivot + offset).expect("the ring is on screen")
    };
    let (from, to) = (at(start), at(start + turn));
    (from, to - from)
}

#[test]
fn an_object_carry_lands_on_an_opposing_host_face_by_contact() {
    // U214: carrying an item that carries a contact plane (no binding yet) highlights the opposing
    // allowed host face under the pointer live, states the step, and a drop writes one
    // `node.contact.place` — placement and binding in one undo entry.
    let mut project = model::Project::new(model::Container::new(
        Id::new(1).expect("root"),
        "Root",
        model::Placement::IDENTITY,
        Vec::new(),
    ))
    .expect("an empty project");
    let host = box_object(&mut project, "Host", 200, model::Placement::IDENTITY);
    project
        .add_contact_plane(
            host,
            model::ContactPlane::new(
                pid(1),
                [units::Length::ZERO, units::Length::ZERO, units::Length::from_millimetres(100).expect("100")],
                geom::DVec3::Z,
            )
            .expect("host top plane"),
        )
        .expect("host target");
    let item_place =
        model::Placement::new(geom::DVec3::new(-300.0, -260.0, 150.0), geom::DQuat::IDENTITY).expect("item");
    let item = box_object(&mut project, "Handle", 40, item_place);
    let plane = model::ContactPlane::new(
        pid(1),
        [units::Length::ZERO, units::Length::ZERO, units::Length::from_millimetres(-20).expect("-20")],
        -geom::DVec3::Z,
    )
    .expect("the item's bottom plane");
    project.add_contact_plane(item, plane).expect("set the plane");

    let mut harness = Harness::with_session("contact-carry-land", probe_session(project));
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(item));
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();

    let revision = harness.revision();
    let body = piece_middle(&harness, item);
    harness.click(body, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().holding_piece(), "the item is in hand");
    assert!(
        harness.drew(Message::ContactStepCarry.text(Lang::En)),
        "the bar names the carry step: {:?}",
        harness.drawn
    );

    let (point, normal, at) = visible_top_face_of(&harness, host);
    assert!(normal.z > 0.99, "the top face is an opposing host face: {normal:?}");
    harness.hover(at);
    assert_eq!(harness.revision(), revision, "the landing preview writes nothing");
    {
        let document = harness.app.tabs.active();
        let face = document.translate_gizmo.contact_face().expect("the landing face is highlighted live");
        assert_eq!(face.0, host, "the highlighted face is the host under the pointer");
        assert!(face.2.z > 0.99, "and its normal is the host face's: {:?}", face.2);
    }
    assert!(
        harness.drew(Message::ContactStepDrop.text(Lang::En)),
        "the bar asks for the drop click: {:?}",
        harness.drawn
    );

    harness.click(at, egui::PointerButton::Primary);
    let project = harness.app.tabs.active().session.project();
    let binding = project.contact_host(item).expect("the drop bound the item");
    assert_eq!(binding.host(), host, "the binding names the host face under the pointer");
    let landed = project.world_placement(item).expect("landed world");
    let expected = point + geom::DVec3::new(0.0, 0.0, 20.0);
    assert!(
        (landed.translation() - expected).length() < 0.5,
        "the contact plane's origin landed on the picked face point: {:?} against {expected:?}",
        landed.translation()
    );
    assert_eq!(harness.revision().get(), revision.get() + 1, "one landing is one undo entry");
    assert!(!harness.app.tabs.active().holding_piece(), "the drop ended the carry");

    harness.app.tabs.active_mut().session.undo().expect("one undo restores the unbound item");
    let project = harness.app.tabs.active().session.project();
    assert!(project.contact_host(item).is_none(), "undo removes the binding");
    assert_eq!(project.world_placement(item), Some(item_place), "and puts the item back where it was taken");
    assert!(!harness.app.tabs.active().can_undo(), "the landing was one undo entry");
}

#[test]
fn a_bound_item_turns_only_about_its_contact_normal_with_the_host_face_highlighted() {
    // U214: the object rotate tool turns a bound item about its host face normal; any other ring
    // is held at zero with a step sentence, and the host face is highlighted while the ring drags.
    let mut project = model::Project::new(model::Container::new(
        Id::new(1).expect("root"),
        "Root",
        model::Placement::IDENTITY,
        Vec::new(),
    ))
    .expect("an empty project");
    let host = box_object(&mut project, "Host", 200, model::Placement::IDENTITY);
    project
        .add_contact_plane(
            host,
            model::ContactPlane::new(
                pid(1),
                [units::Length::ZERO, units::Length::ZERO, units::Length::from_millimetres(100).expect("100")],
                geom::DVec3::Z,
            )
            .expect("host top plane"),
        )
        .expect("host target");
    let item_place = model::Placement::new(geom::DVec3::new(0.0, 0.0, 120.0), geom::DQuat::IDENTITY).expect("item");
    let item = box_object(&mut project, "Handle", 40, item_place);
    let plane = model::ContactPlane::new(
        pid(1),
        [units::Length::ZERO, units::Length::ZERO, units::Length::from_millimetres(-20).expect("-20")],
        -geom::DVec3::Z,
    )
    .expect("the item's bottom plane");
    project.add_contact_plane(item, plane).expect("set the plane");
    project
        .attach_contact(item, pid(1), host, pid(1), [units::Length::ZERO; 2], units::Degrees::from_millidegrees(0))
        .expect("attach the item");

    let mut harness = Harness::with_session("contact-turn", probe_session(project));
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(item));
    harness.app.shell.mode = TransformMode::ObjectRotate;
    harness.settle();

    // Turning about an in-plane axis would lift the contact point off the face: the ring is held
    // at zero, the bar says why, and the host face is highlighted live.
    let revision = harness.revision();
    let (from, delta) =
        ring_drag_about(&harness, item, geom::DVec3::X, 25.0_f64.to_radians(), std::f64::consts::FRAC_PI_3);
    harness.press_at(from, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(from + delta)]);
    harness.frame();
    {
        let document = harness.app.tabs.active();
        let face = document.rotate_gizmo.contact_face().expect("the host face is highlighted live");
        assert_eq!(face.0, host, "the highlighted face is the bound host");
        assert!(face.2.z > 0.99, "and its outward normal is the contact normal: {:?}", face.2);
    }
    assert!(
        harness.drew(Message::ContactStepSpinLocked.text(Lang::En)),
        "the bar says a bound item turns only about its contact normal: {:?}",
        harness.drawn
    );
    harness.release_at(from + delta, egui::PointerButton::Primary);
    harness.settle();
    assert_eq!(harness.revision(), revision, "a ring that would leave the contact normal writes nothing");

    // Turning about the contact normal spins the item on its host face in one undo entry.
    let before = harness.app.tabs.active().session.project().world_placement(item).expect("bound world");
    let drag_revision = harness.revision();
    let (from, delta) =
        ring_drag_about(&harness, item, geom::DVec3::Z, 70.0_f64.to_radians(), std::f64::consts::FRAC_PI_3);
    harness.press_at(from, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(from + delta)]);
    harness.frame();
    assert!(harness.drew(Message::ContactStepSpin.text(Lang::En)), "the bar names the spin step: {:?}", harness.drawn);
    harness.release_at(from + delta, egui::PointerButton::Primary);
    harness.settle();
    let project = harness.app.tabs.active().session.project();
    let after = project.world_placement(item).expect("turned world");
    assert!(
        (after.translation() - before.translation()).length() < 0.05,
        "the spin keeps the contact point: {:?} against {:?}",
        after.translation(),
        before.translation()
    );
    let turned = 2.0 * after.rotation().z.atan2(after.rotation().w);
    assert!(turned.abs() > 0.2, "the spin turned about the contact normal: {turned}");
    let binding = project.contact_host(item).expect("still bound");
    assert_eq!(binding.host(), host, "the binding stays on the host");
    assert_eq!(harness.revision().get(), drag_revision.get() + 1, "one spin is one undo entry");

    harness.app.tabs.active_mut().session.undo().expect("undo restores the bound frame");
    let project = harness.app.tabs.active().session.project();
    let restored = project.world_placement(item).expect("restored world");
    assert!((restored.translation() - before.translation()).length() < 0.05);
    assert!(2.0 * restored.rotation().z.atan2(restored.rotation().w) < 0.05);
}

#[test]
fn the_render_frame_is_shared_until_the_document_or_visibility_moves() {
    // Y43: the render frame is the tracer's input, shared across camera moves and draft passes
    // until a document fact in its key moves.
    let mut harness = Harness::new("frame-render-cache");
    let document = harness.app.tabs.active_mut();
    let revision = document.session.project().revision();
    let first = document.render_frame().expect("the render frame evaluates");
    let second = document.render_frame().expect("the second call reuses it");
    assert!(std::sync::Arc::ptr_eq(&first, &second), "an unchanged document shares one render frame");
    assert_eq!(document.session.project().revision(), revision, "reading the frame writes no revision");

    let root = document.session.project().root().id();
    let some = document
        .session
        .project()
        .query(&model::NodeQuery::any())
        .into_iter()
        .find(|id| *id != root)
        .expect("the demo scene has a node");
    document.editor.set_hidden(some, true);
    let hidden = document.render_frame().expect("visibility builds another frame");
    assert!(!std::sync::Arc::ptr_eq(&first, &hidden), "a hidden node is a new tracer input");
    assert_eq!(document.session.project().revision(), revision, "hiding is session view state");
}

#[test]
fn the_contact_panel_highlights_quiet_planes_and_names_the_hidden_ones() {
    // U216: the selected body's planes are quiet source geometry; a plane on the far face is hidden
    // by depth and named in the status bar, and turning the highlight off clears both for free.
    let mut project = model::Project::new(model::Container::new(
        Id::new(1).expect("root"),
        "Root",
        model::Placement::IDENTITY,
        Vec::new(),
    ))
    .expect("an empty project");
    let block = box_object(&mut project, "Block", 200, model::Placement::IDENTITY);
    let mut harness = Harness::with_session("contact-panel-highlight", probe_session(project));
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    let (world, (point_world, normal_world)) = visible_face(&harness, block);
    let inverse = world.inverse().expect("a rigid frame");
    let (min, max) = harness.app.tabs.active().session.project().bounds_local(block).expect("a box");
    let centre = (min + max) * 0.5;
    let near = inverse.transform_point(point_world);
    let near_normal = inverse.transform_vector(normal_world).try_normalize().expect("a normal");
    let far = centre * 2.0 - near;
    let to_lengths = |point: geom::DVec3| -> [units::Length; 3] {
        [
            units::Length::from_millimetres_f64(point.x).expect("x"),
            units::Length::from_millimetres_f64(point.y).expect("y"),
            units::Length::from_millimetres_f64(point.z).expect("z"),
        ]
    };
    for plane in [
        model::ContactPlane::new(pid(1), to_lengths(near), near_normal).expect("the visible plane"),
        model::ContactPlane::new(pid(2), to_lengths(far), -near_normal).expect("the hidden plane"),
    ] {
        let params = serde_json::to_value(engine::NodeContactPlaneAdd { node: block, plane }).expect("params");
        harness
            .app
            .tabs
            .active_mut()
            .session
            .dispatch(engine::NODE_CONTACT_PLANE_ADD_ID, &params)
            .expect("add a contact plane");
    }
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(block));
    harness.settle();
    let document = harness.app.tabs.active();
    assert_eq!(
        document.occluded_contact_planes(Lang::En),
        vec!["Plane 2".to_owned()],
        "the far plane is hidden by its own body, the near one is visible"
    );
    assert!(
        harness.drew("Hidden behind geometry: Plane 2"),
        "the status bar names the hidden plane: {:?}",
        harness.drawn
    );
    let revision = harness.revision();
    let can_undo = harness.app.tabs.active().can_undo();
    harness.app.tabs.active_mut().editor.set_contact_highlight(false);
    harness.settle();
    assert!(harness.app.tabs.active().occluded_contact_planes(Lang::En).is_empty());
    assert!(!harness.drew("Hidden behind geometry"));
    assert_eq!(harness.revision(), revision, "the highlight switch writes no revision");
    assert_eq!(harness.app.tabs.active().can_undo(), can_undo, "and leaves no undo entry");
}

#[test]
fn tab_cycles_the_target_plane_of_one_host_face() {
    // U216: the status step promises Tab changes plane; two planes on one host face cycle with Tab.
    let mut project = model::Project::new(model::Container::new(
        Id::new(1).expect("root"),
        "Root",
        model::Placement::IDENTITY,
        Vec::new(),
    ))
    .expect("an empty project");
    let host = box_object(&mut project, "Worktop", 200, model::Placement::IDENTITY);
    for id in [1, 2] {
        project
            .add_contact_plane(
                host,
                model::ContactPlane::new(
                    pid(id),
                    [units::Length::ZERO, units::Length::ZERO, units::Length::from_millimetres(100).expect("100")],
                    geom::DVec3::Z,
                )
                .expect("a target plane"),
            )
            .expect("add the target plane");
    }
    let far = model::Placement::new(geom::DVec3::new(-350.0, -250.0, 280.0), geom::DQuat::IDENTITY).expect("place");
    let prop = box_object(&mut project, "Prop", 40, far);
    project
        .add_contact_plane(
            prop,
            model::ContactPlane::new(pid(1), [units::Length::ZERO; 3], -geom::DVec3::Z).expect("plane"),
        )
        .expect("the prop's plane");
    let mut harness = Harness::with_session("contact-tab-cycle", probe_session(project));
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(prop));
    harness.app.tabs.active_mut().editor.arm_contact_host(prop);
    harness.settle();
    assert!(harness.drew(Message::ContactHostArmed.text(Lang::En)), "the bar promises Tab: {:?}", harness.drawn);
    let (_, normal, at) = visible_top_face_of(&harness, host);
    assert!(normal.z > 0.99, "the top face is the target: {normal:?}");
    harness.hover(at);
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    harness.hover(at);
    harness.click(at, egui::PointerButton::Primary);
    let project = harness.app.tabs.active().session.project();
    let binding = project.contact_host(prop).expect("the click bound the prop");
    assert_eq!(binding.host(), host);
    assert_eq!(binding.target_plane(), pid(2), "Tab moved the target to the second plane on the face");
}

#[test]
fn the_explicit_mate_tool_aligns_same_direction_planes_with_a_deterministic_flip_and_one_undo() {
    // U217: explicit Mate by contact picks a source plane on the moving piece, then a target plane
    // on another piece, previews the anti-parallel mate and writes one binding in one undo entry.
    let mut project = model::Project::new(model::Container::new(
        Id::new(1).expect("root"),
        "Root",
        model::Placement::IDENTITY,
        Vec::new(),
    ))
    .expect("an empty project");
    let host = box_object(&mut project, "Worktop", 200, model::Placement::IDENTITY);
    let mm = units::Length::from_millimetres;
    project
        .add_contact_plane(
            host,
            model::ContactPlane::new(
                pid(1),
                [units::Length::ZERO, units::Length::ZERO, mm(100).expect("100")],
                geom::DVec3::Z,
            )
            .expect("host top plane"),
        )
        .expect("host plane");
    let far = model::Placement::new(geom::DVec3::new(-350.0, -250.0, 280.0), geom::DQuat::IDENTITY).expect("place");
    let prop = box_object(&mut project, "Prop", 40, far);
    project
        .add_contact_plane(
            prop,
            model::ContactPlane::new(
                pid(1),
                [units::Length::ZERO, units::Length::ZERO, mm(-20).expect("-20")],
                geom::DVec3::Z,
            )
            .expect("same-direction source plane"),
        )
        .expect("prop plane");
    let mut harness = Harness::with_session("contact-mate-explicit", probe_session(project));
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(prop));
    if let Some(tab) = ui::toolbars::spec::tab("furniture") {
        harness.app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    harness.settle();
    let revision = harness.revision();
    let mate_cell = harness.face(Message::ToolMateContact.text(Lang::En)).expect("the ribbon draws Mate by contact");
    harness.click(mate_cell, egui::PointerButton::Primary);
    let arm = harness.app.tabs.active().editor.contact_arm().expect("mate is armed");
    assert_eq!((arm.node, arm.target), (prop, ui::ContactTarget::MateSource));
    assert_eq!(harness.revision(), revision, "arming the mate writes nothing");
    assert!(harness.drew(Message::ContactMateSourceArmed.text(Lang::En)), "the bar names the source step");

    let project = harness.app.tabs.active().session.project();
    let world = project.world_placement(prop).expect("prop world");
    let source = project.contact_plane(prop, pid(1)).expect("the source plane");
    let source_world = world.transform_point(source.origin_mm());
    let at = gizmo_math::screen_point(harness.camera(), harness.scene(), source_world).expect("source plane on screen");
    harness.hover(at);
    let overlays = harness.app.tabs.active().contact_gizmo.overlay_specs();
    assert!(
        overlays.iter().any(|(node, plane, style)| *node == prop
            && *plane == pid(1)
            && *style == crate::contact_gizmo::PlaneOverlayStyle::Source),
        "the hovered source plane is highlighted quietly: {overlays:?}"
    );
    harness.click(at, egui::PointerButton::Primary);
    let arm = harness.app.tabs.active().editor.contact_arm().expect("mate waits for its target");
    assert_eq!((arm.node, arm.target, arm.source), (prop, ui::ContactTarget::MateTarget, Some(pid(1))));
    assert_eq!(harness.revision(), revision, "picking the source writes nothing");
    assert!(harness.drew(Message::ContactMateTargetArmed.text(Lang::En)), "the bar asks for the target");

    let (point, normal, target_at) = visible_top_face_of(&harness, host);
    assert!(normal.z > 0.99, "the target is the top plane: {normal:?}");
    harness.hover(target_at);
    assert_eq!(harness.revision(), revision, "the aligned ghost writes nothing");
    assert!(
        harness.drew("Click to mate, Esc cancels — Worktop · Plane 1"),
        "the step names the chosen body and plane: {:?}",
        harness.drawn
    );
    let candidates = harness.app.tabs.active().contact_gizmo.candidate_keys();
    assert!(candidates.iter().any(|key| key.host == host && key.target_plane == pid(1)), "the target is a candidate");
    harness.click(target_at, egui::PointerButton::Primary);
    let project = harness.app.tabs.active().session.project();
    let binding = project.contact_host(prop).expect("the mate wrote a binding");
    assert_eq!(binding.host(), host);
    assert_eq!(binding.source_plane(), pid(1));
    assert_eq!(binding.target_plane(), pid(1));
    assert_eq!(harness.revision().get(), revision.get() + 1, "one mate is one revision");
    assert!(harness.app.tabs.active().editor.contact_arm().is_none(), "the mate ends with its confirm");

    let placed = project.world_placement(prop).expect("mated world");
    let placed_source = project.contact_plane(prop, pid(1)).expect("source plane");
    let source_normal = placed.rotation() * placed_source.normal();
    assert!(
        source_normal.dot(-geom::DVec3::Z) > 0.999_999,
        "the source normal is anti-parallel to the target: {source_normal:?}"
    );
    let placed_origin = placed.transform_point(placed_source.origin_mm());
    assert!((placed_origin.z - 100.0).abs() < 0.01, "the source origin sits on the target plane: {placed_origin:?}");
    let host_world = project.world_placement(host).expect("host world");
    let target = project.contact_plane(host, pid(1)).expect("target plane");
    let target_u = host_world.rotation() * target.u();
    let target_v = host_world.rotation() * target.v();
    let delta = point - host_world.transform_point(target.origin_mm());
    let slide = [
        units::Length::from_millimetres_f64(delta.dot(target_u)).expect("slide u"),
        units::Length::from_millimetres_f64(delta.dot(target_v)).expect("slide v"),
    ];
    let expected = model::mate_planes(world, &source, host_world, &target, slide, units::Degrees::default())
        .expect("the deterministic mate frame");
    assert!(
        placed.rotation().dot(expected.rotation()).abs() > 0.999_999,
        "the flip is the deterministic mate frame about the plane's u axis: {:?} against {:?}",
        placed.rotation(),
        expected.rotation()
    );
    // The same-direction pair flipped half a turn about X, the deterministic u axis of a +Z normal.
    let q = placed.rotation();
    assert!(
        (q.x.abs() - 1.0).abs() < 1.0e-6 && q.y.abs() < 1.0e-6 && q.z.abs() < 1.0e-6 && q.w.abs() < 1.0e-6,
        "a same-direction pair flips 180 degrees about the plane frame axis: {q:?}"
    );

    harness.app.tabs.active_mut().session.undo().expect("one undo restores the mate");
    let project = harness.app.tabs.active().session.project();
    assert!(project.contact_host(prop).is_none(), "undo removes the binding");
    assert_eq!(project.world_placement(prop), Some(world), "and puts the piece back");
    assert!(!harness.app.tabs.active().can_undo(), "the mate was one undo entry");
}

#[test]
fn a_carried_cube_chooses_its_contact_plane_cycles_the_second_with_tab_and_breaks_the_catch() {
    // U217: carrying a cube near a surface with several target planes previews the chosen pair,
    // slides on its plane, cycles to the second plane with Tab, and leaves the catch at a distance.
    let mut project = model::Project::new(model::Container::new(
        Id::new(1).expect("root"),
        "Root",
        model::Placement::IDENTITY,
        Vec::new(),
    ))
    .expect("an empty project");
    let host = box_object(&mut project, "Worktop", 200, model::Placement::IDENTITY);
    let mm = units::Length::from_millimetres;
    for id in [1, 2] {
        project
            .add_contact_plane(
                host,
                model::ContactPlane::new(
                    pid(id),
                    [units::Length::ZERO, units::Length::ZERO, mm(100).expect("100")],
                    geom::DVec3::Z,
                )
                .expect("a target plane"),
            )
            .expect("host target plane");
    }
    let far = model::Placement::new(geom::DVec3::new(-350.0, -250.0, 280.0), geom::DQuat::IDENTITY).expect("place");
    let item = box_object(&mut project, "Prop", 40, far);
    project
        .add_contact_plane(
            item,
            model::ContactPlane::new(
                pid(1),
                [units::Length::ZERO, units::Length::ZERO, mm(-20).expect("-20")],
                -geom::DVec3::Z,
            )
            .expect("the item's bottom plane"),
        )
        .expect("item plane");
    let mut harness = Harness::with_session("contact-move-candidates", probe_session(project));
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(item));
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();
    let revision = harness.revision();
    let before = harness.app.tabs.active().session.project().world_placement(item).expect("item world");
    let body = piece_middle(&harness, item);
    harness.click(body, egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().holding_piece(), "the item is in hand");
    let (point, _normal, target_at) = visible_top_face_of(&harness, host);
    harness.hover(target_at);
    {
        let document = harness.app.tabs.active();
        let keys = document.translate_gizmo.contact_keys();
        assert!(
            keys.iter().any(|(key, _, _)| key.host == host && key.target_plane == pid(1)),
            "plane 1 is a candidate: {keys:?}"
        );
        assert!(
            keys.iter().any(|(key, _, _)| key.host == host && key.target_plane == pid(2)),
            "plane 2 is a candidate: {keys:?}"
        );
        let active = document.translate_gizmo.contact_active_key().expect("a candidate is active");
        assert_eq!(active.target_plane, pid(1), "scoring selects the first plane on a tie of identical planes");
        let overlays = document.translate_gizmo.contact_overlays();
        assert!(
            overlays.iter().any(|(node, plane, style)| *node == host
                && *plane == pid(1)
                && *style == crate::contact_gizmo::PlaneOverlayStyle::Active),
            "the active target is an outline/highlight: {overlays:?}"
        );
        assert!(
            overlays.iter().any(|(node, plane, style)| *node == host
                && *plane == pid(2)
                && *style == crate::contact_gizmo::PlaneOverlayStyle::Candidate),
            "the other candidate is a quiet outline: {overlays:?}"
        );
        assert!(
            overlays.iter().any(|(node, plane, style)| *node == item
                && *plane == pid(1)
                && *style == crate::contact_gizmo::PlaneOverlayStyle::Source),
            "the moving source plane is highlighted: {overlays:?}"
        );
        let preview = document.translate_gizmo.live_placement(item).expect("an aligned preview");
        let source = document.session.project().contact_plane(item, pid(1)).expect("source");
        let origin = preview.transform_point(source.origin_mm());
        assert!((origin.z - 100.0).abs() < 0.01, "the preview snaps flush to the target plane: {origin:?}");
        assert!(
            (origin.x - point.x).abs() < 0.5 && (origin.y - point.y).abs() < 0.5,
            "and slides under the pointer: {origin:?} against {point:?}"
        );
    }
    assert_eq!(harness.revision(), revision, "the preview writes nothing");
    // Tab cycles to the second plane on the same face.
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    {
        let document = harness.app.tabs.active();
        let active = document.translate_gizmo.contact_active_key().expect("a candidate is active");
        assert_eq!(active.target_plane, pid(2), "Tab cycles to the second plane");
    }
    // Sliding along the plane: a pointer move changes the in-plane position while the normal stays.
    let centre_at = gizmo_math::screen_point(harness.camera(), harness.scene(), geom::DVec3::new(0.0, 0.0, 100.0))
        .expect("the target plane centre is on screen");
    let slid_at = target_at + (centre_at - target_at) * 0.35;
    harness.hover(slid_at);
    {
        let document = harness.app.tabs.active();
        let preview = document.translate_gizmo.live_placement(item).expect("the slide preview");
        let source = document.session.project().contact_plane(item, pid(1)).expect("source");
        let origin = preview.transform_point(source.origin_mm());
        assert!((origin.z - 100.0).abs() < 0.01, "the slide stays on the target plane: {origin:?}");
    }
    // Leaving the catch radius clears the candidates and the preview without a revision.
    let empty = egui::pos2(harness.scene().left() + 20.0, harness.scene().top() + 120.0);
    harness.hover(empty);
    {
        let document = harness.app.tabs.active();
        assert!(document.translate_gizmo.contact_keys().is_empty(), "the catch breaks away from the planes");
        assert!(document.translate_gizmo.contact_active_key().is_none(), "no candidate stays active");
        assert!(document.translate_gizmo.contact_overlays().is_empty(), "no overlay remains");
    }
    assert_eq!(harness.revision(), revision, "leaving the catch zone writes nothing");
    // Escape cancels the carry with no revision.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(harness.revision(), revision, "Escape cancels the carry without a write");
    assert!(!harness.app.tabs.active().holding_piece(), "the piece is back where it was taken");
    // The default drop binds the first plane in one undo; then undo restores the item.
    harness.click(piece_middle(&harness, item), egui::PointerButton::Primary);
    harness.hover(target_at);
    harness.click(target_at, egui::PointerButton::Primary);
    let project = harness.app.tabs.active().session.project();
    let binding = project.contact_host(item).expect("the drop wrote a binding");
    assert_eq!(binding.host(), host);
    assert_eq!(binding.target_plane(), pid(1), "the chosen plane is bound");
    assert_eq!(harness.revision().get(), revision.get() + 1, "one drop is one undo entry");
    harness.app.tabs.active_mut().session.undo().expect("one undo restores the item");
    assert_eq!(harness.app.tabs.active().session.project().world_placement(item), Some(before));
    // With Consider contact planes off, carrying near the host previews no contact pair at all.
    harness.app.settings.gizmo.contact_move = false;
    harness.settle();
    harness.click(piece_middle(&harness, item), egui::PointerButton::Primary);
    harness.hover(target_at);
    {
        let document = harness.app.tabs.active();
        assert!(document.translate_gizmo.contact_keys().is_empty(), "the toggle off ignores contact planes");
        assert!(document.translate_gizmo.contact_overlays().is_empty(), "and draws no contact highlight");
    }
    let revision = harness.revision();
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(harness.revision(), revision, "cancelling writes nothing");
}

#[test]
fn a_free_body_magnetically_snaps_its_contact_plane_to_a_nearby_target_plane() {
    // U217: while turning an unbound piece with Consider contact planes on, a source plane that
    // becomes opposing a nearby target plane snaps to the exact anti-parallel orientation, shows both
    // planes and names the target; the release writes one placement and one undo entry.
    let mut project = model::Project::new(model::Container::new(
        Id::new(1).expect("root"),
        "Root",
        model::Placement::IDENTITY,
        Vec::new(),
    ))
    .expect("an empty project");
    let host = box_object(&mut project, "Worktop", 200, model::Placement::IDENTITY);
    let mm = units::Length::from_millimetres;
    project
        .add_contact_plane(
            host,
            model::ContactPlane::new(
                pid(1),
                [mm(-100).expect("-100"), units::Length::ZERO, units::Length::ZERO],
                -geom::DVec3::X,
            )
            .expect("host side plane"),
        )
        .expect("host plane");
    let item_place = model::Placement::new(geom::DVec3::new(-220.0, 0.0, 50.0), geom::DQuat::IDENTITY).expect("place");
    let item = box_object(&mut project, "Prop", 40, item_place);
    project
        .add_contact_plane(
            item,
            model::ContactPlane::new(
                pid(1),
                [units::Length::ZERO, units::Length::ZERO, mm(-20).expect("-20")],
                -geom::DVec3::Z,
            )
            .expect("item bottom plane"),
        )
        .expect("item plane");
    let mut harness = Harness::with_session("contact-rotate-magnetic", probe_session(project));
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(item));
    harness.app.shell.mode = TransformMode::Rotate;
    harness.settle();
    let revision = harness.revision();
    // The Y ring is turned to -80°, ten degrees short of the exact -90° that opposes the -X target.
    let (from, delta) = {
        let document = harness.app.tabs.active();
        let project = document.session.project();
        let pivot = project.pivot_world(item).expect("a pivot");
        let radius = document.camera().visible_height() * harness.app.settings.gizmo.ring_factor();
        let axis = geom::DVec3::Y;
        let u = geom::DVec3::X;
        let v = axis.cross(u);
        let rect = document.scene_rect().expect("a settled frame");
        let at = |angle: f64| {
            let offset = (u * angle.cos() + v * angle.sin()) * radius;
            gizmo_math::screen_point(document.camera(), rect, pivot + offset).expect("the ring is on screen")
        };
        let start = 45.0_f64.to_radians();
        let turn = -80.0_f64.to_radians();
        let (from, to) = (at(start), at(start + turn));
        (from, to - from)
    };
    assert!(harness.scene().contains(from) && harness.scene().contains(from + delta), "the ring drag is on screen");
    harness.press_at(from, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(from + delta)]);
    harness.frame();
    {
        let document = harness.app.tabs.active();
        let snap = document.rotate_gizmo.magnetic().expect("the ring magnetic-snaps near the target");
        assert_eq!((snap.0, snap.1, snap.2, snap.3), (item, host, pid(1), pid(1)));
        let overlays = document.rotate_gizmo.contact_overlays();
        assert!(
            overlays.iter().any(|(node, plane, style)| *node == item
                && *plane == pid(1)
                && *style == crate::contact_gizmo::PlaneOverlayStyle::Source),
            "the source plane is highlighted: {overlays:?}"
        );
        assert!(
            overlays.iter().any(|(node, plane, style)| *node == host
                && *plane == pid(1)
                && *style == crate::contact_gizmo::PlaneOverlayStyle::Active),
            "the target plane is highlighted: {overlays:?}"
        );
        assert_eq!(document.session.project().revision(), revision, "the magnetic preview writes nothing");
        assert!(
            harness.drew("Snapped to Worktop · Plane 1"),
            "the bar names the snapped body and plane: {:?}",
            harness.drawn
        );
    }
    harness.release_at(from + delta, egui::PointerButton::Primary);
    harness.settle();
    let project = harness.app.tabs.active().session.project();
    let after = project.world_placement(item).expect("turned world");
    let source = project.contact_plane(item, pid(1)).expect("source plane");
    let normal = after.rotation() * source.normal();
    assert!(normal.dot(geom::DVec3::X) > 0.999_999, "the snap lands the source exactly anti-parallel: {normal:?}");
    assert_eq!(harness.revision().get(), revision.get() + 1, "one release is one undo entry");
    harness.app.tabs.active_mut().session.undo().expect("one undo restores the turn");
    assert_eq!(harness.app.tabs.active().session.project().world_placement(item), Some(item_place));
    // With the Rotate toggle off the same nearby gesture does not snap or highlight.
    harness.app.settings.gizmo.contact_rotate = false;
    harness.settle();
    let (from, delta) = {
        let document = harness.app.tabs.active();
        let project = document.session.project();
        let pivot = project.pivot_world(item).expect("a pivot");
        let radius = document.camera().visible_height() * harness.app.settings.gizmo.ring_factor();
        let axis = geom::DVec3::Y;
        let u = geom::DVec3::X;
        let v = axis.cross(u);
        let rect = document.scene_rect().expect("a settled frame");
        let at = |angle: f64| {
            let offset = (u * angle.cos() + v * angle.sin()) * radius;
            gizmo_math::screen_point(document.camera(), rect, pivot + offset).expect("the ring is on screen")
        };
        let start = 45.0_f64.to_radians();
        let turn = -80.0_f64.to_radians();
        let (from, to) = (at(start), at(start + turn));
        (from, to - from)
    };
    harness.press_at(from, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(from + delta)]);
    harness.frame();
    {
        let document = harness.app.tabs.active();
        assert!(document.rotate_gizmo.magnetic().is_none(), "the toggle off disables magnetic snapping");
        assert!(document.rotate_gizmo.contact_overlays().is_empty(), "and its highlight");
    }
    let before_cancel = harness.revision();
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(harness.revision(), before_cancel, "Escape cancels with no write");
}

#[test]
fn a_carried_cube_chooses_between_bottom_and_side_planes_with_hysteresis_and_commits_one() {
    // U217: a surface with a bottom and a side target plane and a cube with its own plane: the
    // scoring picks the plane under the pointer, keeps it near the seam until a rival beats it by
    // more than the hysteresis band, and the drop writes one binding for the active plane.
    let mut project = model::Project::new(model::Container::new(
        Id::new(1).expect("root"),
        "Root",
        model::Placement::IDENTITY,
        Vec::new(),
    ))
    .expect("an empty project");
    let host = box_object(&mut project, "Surface", 200, model::Placement::IDENTITY);
    let mm = units::Length::from_millimetres;
    project
        .add_contact_plane(
            host,
            model::ContactPlane::new(
                pid(1),
                [units::Length::ZERO, units::Length::ZERO, mm(-100).expect("-100")],
                -geom::DVec3::Z,
            )
            .expect("bottom target plane"),
        )
        .expect("bottom plane");
    project
        .add_contact_plane(
            host,
            model::ContactPlane::new(
                pid(2),
                [mm(100).expect("100"), units::Length::ZERO, units::Length::ZERO],
                geom::DVec3::X,
            )
            .expect("side target plane"),
        )
        .expect("side plane");
    let start = model::Placement::new(geom::DVec3::new(-320.0, -250.0, 120.0), geom::DQuat::IDENTITY).expect("place");
    let item = box_object(&mut project, "Cube", 40, start);
    project
        .add_contact_plane(
            item,
            model::ContactPlane::new(
                pid(1),
                [mm(-20).expect("-20"), units::Length::ZERO, units::Length::ZERO],
                -geom::DVec3::X,
            )
            .expect("cube left plane"),
        )
        .expect("cube plane");
    let mut harness = Harness::with_session("contact-move-hysteresis", probe_session(project));
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(item));
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();

    let side_key = crate::contact_mate::MateKey { host, source_plane: pid(1), target_plane: pid(2) };
    let bottom_key = crate::contact_mate::MateKey { host, source_plane: pid(1), target_plane: pid(1) };
    // Find pointer places in the open viewport where both planes are candidates and the raw score
    // order crosses the hysteresis band.
    let (mut side_point, mut edge_point, mut bottom_point) = (None, None, None);
    {
        let document = harness.app.tabs.active();
        let project = document.session.project();
        let camera = document.camera();
        let rect = document.scene_rect().expect("a settled scene");
        let start_world = project.world_placement(item).expect("item world");
        let x0 = (rect.left() + 330.0).max(rect.left());
        let x1 = (rect.right() - 380.0).min(rect.right());
        let y0 = (rect.top() + 170.0).max(rect.top());
        let y1 = (rect.bottom() - 160.0).min(rect.bottom());
        let mut y = y0;
        while y <= y1 && (side_point.is_none() || edge_point.is_none() || bottom_point.is_none()) {
            let mut x = x0;
            while x <= x1 && (side_point.is_none() || edge_point.is_none() || bottom_point.is_none()) {
                let pointer = egui::pos2(x, y);
                let candidates = crate::contact_mate::collect_candidates(
                    project,
                    camera,
                    rect,
                    pointer,
                    item,
                    None,
                    None,
                    start_world,
                );
                let side = candidates.iter().find(|c| c.key == side_key).map(|c| c.score);
                let bottom = candidates.iter().find(|c| c.key == bottom_key).map(|c| c.score);
                if let (Some(side), Some(bottom)) = (side, bottom) {
                    if side < bottom && side_point.is_none() {
                        side_point = Some(pointer);
                    } else if bottom < side
                        && bottom >= side * (1.0 - crate::contact_mate::CONTACT_HYSTERESIS)
                        && edge_point.is_none()
                    {
                        edge_point = Some(pointer);
                    } else if bottom < side * (1.0 - crate::contact_mate::CONTACT_HYSTERESIS) && bottom_point.is_none()
                    {
                        bottom_point = Some(pointer);
                    }
                }
                x += 14.0;
            }
            y += 14.0;
        }
    }
    let (side_point, edge_point, bottom_point) = (
        side_point.expect("a pointer place where the side plane scores best"),
        edge_point.expect("a pointer place where the bottom plane is a little better"),
        bottom_point.expect("a pointer place where the bottom plane is much better"),
    );
    harness.click(piece_middle(&harness, item), egui::PointerButton::Primary);
    assert!(harness.app.tabs.active().holding_piece(), "the cube is in hand");
    harness.hover(side_point);
    assert_eq!(
        harness.app.tabs.active().translate_gizmo.contact_active_key(),
        Some(side_key),
        "the side plane is active"
    );
    harness.hover(edge_point);
    {
        let document = harness.app.tabs.active();
        let keys = document.translate_gizmo.contact_keys();
        let bottom =
            keys.iter().find(|(key, _, _)| *key == bottom_key).map(|(_, score, _)| *score).expect("bottom candidate");
        let side =
            keys.iter().find(|(key, _, _)| *key == side_key).map(|(_, score, _)| *score).expect("side candidate");
        assert!(bottom < side, "the rival scores a little better here");
        assert!(bottom >= side * (1.0 - crate::contact_mate::CONTACT_HYSTERESIS), "but inside the hysteresis band");
        assert_eq!(
            document.translate_gizmo.contact_active_key(),
            Some(side_key),
            "hysteresis keeps the side plane active"
        );
    }
    harness.hover(bottom_point);
    assert_eq!(
        harness.app.tabs.active().translate_gizmo.contact_active_key(),
        Some(bottom_key),
        "a rival past the hysteresis band takes over"
    );
    let overlays = harness.app.tabs.active().translate_gizmo.contact_overlays();
    assert!(
        overlays.iter().any(|(node, plane, style)| *node == host
            && *plane == pid(1)
            && *style == crate::contact_gizmo::PlaneOverlayStyle::Active),
        "the active bottom target is highlighted: {overlays:?}"
    );
    assert!(
        overlays.iter().any(|(node, plane, style)| *node == host
            && *plane == pid(2)
            && *style == crate::contact_gizmo::PlaneOverlayStyle::Candidate),
        "the other side candidate is a quiet outline: {overlays:?}"
    );
    let revision = harness.revision();
    harness.click(bottom_point, egui::PointerButton::Primary);
    let project = harness.app.tabs.active().session.project();
    let binding = project.contact_host(item).expect("the drop wrote one binding");
    assert_eq!(binding.host(), host);
    assert_eq!(binding.target_plane(), pid(1), "the active bottom plane is the one bound");
    assert_eq!(harness.revision().get(), revision.get() + 1, "one drop is one undo entry");
    harness.app.tabs.active_mut().session.undo().expect("one undo restores the cube");
    assert_eq!(harness.app.tabs.active().session.project().world_placement(item), Some(start));
}

#[test]
fn a_multi_selection_refuses_contact_snapping_with_a_sentence_and_writes_nothing() {
    // U217: contact planes snap one piece at a time; a multi-selection that enters a catch says so
    // and the refused drop writes no revision and no binding.
    let mut project = model::Project::new(model::Container::new(
        Id::new(1).expect("root"),
        "Root",
        model::Placement::IDENTITY,
        Vec::new(),
    ))
    .expect("an empty project");
    let host = box_object(&mut project, "Worktop", 200, model::Placement::IDENTITY);
    let mm = units::Length::from_millimetres;
    project
        .add_contact_plane(
            host,
            model::ContactPlane::new(
                pid(1),
                [units::Length::ZERO, units::Length::ZERO, mm(100).expect("100")],
                geom::DVec3::Z,
            )
            .expect("host target plane"),
        )
        .expect("host plane");
    let far = model::Placement::new(geom::DVec3::new(-350.0, -250.0, 280.0), geom::DQuat::IDENTITY).expect("place");
    let item = box_object(&mut project, "Prop", 40, far);
    let other = box_object(
        &mut project,
        "Other",
        40,
        model::Placement::new(geom::DVec3::new(-450.0, -250.0, 280.0), geom::DQuat::IDENTITY).expect("other place"),
    );
    for node in [item, other] {
        project
            .add_contact_plane(
                node,
                model::ContactPlane::new(
                    pid(1),
                    [units::Length::ZERO, units::Length::ZERO, mm(-20).expect("-20")],
                    -geom::DVec3::Z,
                )
                .expect("piece plane"),
            )
            .expect("piece plane");
    }
    let mut harness = Harness::with_session("contact-move-multi", probe_session(project));
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_nodes(vec![other, item]);
    harness.app.shell.mode = TransformMode::Object;
    harness.settle();
    let revision = harness.revision();
    // The object move starts its carry on the frame after the click that took the piece, so the
    // multi-selection is installed between the take and that next frame.
    let body = piece_middle(&harness, item);
    harness.run(vec![egui::Event::PointerMoved(body)]);
    harness.run(vec![Harness::button(body, egui::PointerButton::Primary, true)]);
    harness.run(vec![Harness::button(body, egui::PointerButton::Primary, false)]);
    harness.app.tabs.active_mut().editor.select_nodes(vec![other, item]);
    harness.frame();
    assert!(harness.app.tabs.active().holding_piece(), "the multi-selection is in hand");
    let (_, _, target_at) = visible_top_face_of(&harness, host);
    harness.hover(target_at);
    {
        let document = harness.app.tabs.active();
        assert!(document.translate_gizmo.contact_multi_near(), "the pointer entered the catch zone");
        assert!(
            harness.drew(Message::ContactMultiRefused.text(Lang::En)),
            "the bar says contact planes snap one piece at a time: {:?}",
            harness.drawn
        );
    }
    harness.click(target_at, egui::PointerButton::Primary);
    let document = harness.app.tabs.active();
    let error = document.last_error.clone().expect("the drop is refused with a sentence");
    assert!(error.contains("one piece"), "the refusal names the multi-selection rule: {error}");
    assert_eq!(harness.revision(), revision, "the refused drop writes nothing");
    assert!(document.session.project().contact_host(item).is_none(), "no binding was written");
    assert!(document.session.project().contact_host(other).is_none(), "and none for the other piece");
}

#[test]
fn the_consider_contact_planes_switches_sit_on_the_move_and_rotate_tools() {
    // U217: the two toggles are view state on the floating cluster, one for a move tool and one for
    // a rotate tool; pressing them changes the workspace setting and no revision or undo entry.
    let mut harness = Harness::new("contact-toggles");
    harness.settle();
    let revision = harness.revision();
    let can_undo = harness.app.tabs.active().can_undo();
    harness.app.shell.mode = TransformMode::Move;
    harness.settle();
    let label = Message::ContactConsider.text(Lang::En);
    let toggle = harness
        .control(egui::accesskit::Role::CheckBox, label)
        .unwrap_or_else(|| panic!("the Move tool draws the `{label}` switch: {:?}", harness.faces));
    harness.click(toggle, egui::PointerButton::Primary);
    assert!(!harness.app.settings.gizmo.contact_move, "pressing the Move switch turns contact planes off");
    assert_eq!(harness.revision(), revision, "the switch is view state");
    assert_eq!(harness.app.tabs.active().can_undo(), can_undo, "and writes no undo entry");
    harness.app.shell.mode = TransformMode::Rotate;
    harness.settle();
    let toggle = harness
        .control(egui::accesskit::Role::CheckBox, label)
        .unwrap_or_else(|| panic!("the Rotate tool draws the `{label}` switch: {:?}", harness.faces));
    harness.click(toggle, egui::PointerButton::Primary);
    assert!(!harness.app.settings.gizmo.contact_rotate, "pressing the Rotate switch turns contact planes off");
    assert_eq!(harness.revision(), revision, "and writes no document revision");
    assert_eq!(harness.app.tabs.active().can_undo(), can_undo, "and no undo entry");
}

#[test]
fn the_explicit_mate_tool_takes_the_shortest_arc_for_a_quarter_turn_pair() {
    // U217: a source normal +X mated to a target normal +Z takes the 90° shortest arc to -Z, not a
    // longer turn, and writes one undo entry through the explicit tool.
    let mut project = model::Project::new(model::Container::new(
        Id::new(1).expect("root"),
        "Root",
        model::Placement::IDENTITY,
        Vec::new(),
    ))
    .expect("an empty project");
    let host = box_object(&mut project, "Worktop", 200, model::Placement::IDENTITY);
    let mm = units::Length::from_millimetres;
    project
        .add_contact_plane(
            host,
            model::ContactPlane::new(
                pid(1),
                [units::Length::ZERO, units::Length::ZERO, mm(100).expect("100")],
                geom::DVec3::Z,
            )
            .expect("host top plane"),
        )
        .expect("host plane");
    let far = model::Placement::new(geom::DVec3::new(-350.0, -250.0, 280.0), geom::DQuat::IDENTITY).expect("place");
    let prop = box_object(&mut project, "Prop", 40, far);
    project
        .add_contact_plane(
            prop,
            model::ContactPlane::new(
                pid(1),
                [mm(20).expect("20"), units::Length::ZERO, units::Length::ZERO],
                geom::DVec3::X,
            )
            .expect("source +X plane"),
        )
        .expect("prop plane");
    let mut harness = Harness::with_session("contact-mate-quarter", probe_session(project));
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(prop));
    if let Some(tab) = ui::toolbars::spec::tab("furniture") {
        harness.app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    harness.settle();
    let revision = harness.revision();
    let mate_cell = harness.face(Message::ToolMateContact.text(Lang::En)).expect("Mate by contact cell");
    harness.click(mate_cell, egui::PointerButton::Primary);
    let at = {
        let document = harness.app.tabs.active();
        let project = document.session.project();
        let world = project.world_placement(prop).expect("prop world");
        let source = project.contact_plane(prop, pid(1)).expect("source plane");
        let source_world = world.transform_point(source.origin_mm());
        gizmo_math::screen_point(harness.camera(), harness.scene(), source_world).expect("source on screen")
    };
    harness.click(at, egui::PointerButton::Primary);
    let (_, _, target_at) = visible_top_face_of(&harness, host);
    harness.click(target_at, egui::PointerButton::Primary);
    let project = harness.app.tabs.active().session.project();
    let binding = project.contact_host(prop).expect("the mate wrote a binding");
    assert_eq!((binding.host(), binding.target_plane()), (host, pid(1)));
    assert_eq!(harness.revision().get(), revision.get() + 1, "one mate is one revision");
    let placed = project.world_placement(prop).expect("mated world");
    let source = project.contact_plane(prop, pid(1)).expect("source plane");
    let normal = placed.rotation() * source.normal();
    assert!(normal.dot(-geom::DVec3::Z) > 0.999_999, "the shortest arc lands anti-parallel: {normal:?}");
    let q = placed.rotation();
    assert!(
        q.y.abs() > 0.707 && q.w.abs() > 0.707 && q.x.abs() < 1.0e-6 && q.z.abs() < 1.0e-6,
        "a quarter turn about the plane-frame axis is 90°, not 270°: {q:?}"
    );
    harness.app.tabs.active_mut().session.undo().expect("one undo restores the pair");
    assert!(harness.app.tabs.active().session.project().contact_host(prop).is_none());
    assert!(!harness.app.tabs.active().can_undo(), "the mate was one undo entry");
}

#[test]
fn the_bent_tool_shows_step_hints_and_clears_the_previous_selection_on_arm() {
    // U224: activating a tool that takes a fresh scene pick clears the previous selection, and the
    // by-points bent tool names every click of its four-point sequence in the status bar.
    let (project, product) = testkit::sample_product_project();
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the product opens for the bent tool");
    let panel = model::Id::new(2).expect("the sample shelf");
    let mut harness = Harness::with_session("frame-bent-selection-hint", session);
    if let Some(tab) = ui::toolbars::spec::tab("furniture") {
        harness.app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    harness.settle();
    harness.app.tabs.active_mut().editor.select_node(Some(panel));
    harness.settle();
    assert_eq!(harness.selected(), vec![panel], "the shelf is selected before the tool is chosen");
    let bent = harness
        .faces
        .iter()
        .find_map(|(_, name, rect)| name.contains("Bent panel").then_some(rect.center()))
        .expect("the Furniture ribbon draws the bent panel cell");
    harness.click(bent, egui::PointerButton::Primary);
    {
        let document = harness.app.tabs.active();
        assert_eq!(document.editor.points().map(ui::PointsDraft::method), Some(ui::PanelPoints::Bent));
        assert!(document.editor.selected_nodes().is_empty(), "the old post is no longer selected");
        let hint = document.editor.points().expect("draft").step_hint(Lang::En);
        assert!(hint.contains(Message::BentStepStart.text(Lang::En)), "{hint}");
        assert!(hint.contains("Points left: 4"), "{hint}");
        assert!(hint.contains("Esc cancels"), "{hint}");
    }
    assert!(
        harness.drew(Message::BentStepStart.text(Lang::En)),
        "the status bar prints the first bent step: {:?}",
        harness.drawn
    );
    // One placed point advances the sequence and the remaining count.
    harness.app.tabs.active_mut().editor.points_push([Length::ZERO; 3]).expect("start corner");
    harness.settle();
    {
        let hint = harness.app.tabs.active().editor.points().expect("draft").step_hint(Lang::En);
        assert!(hint.contains(Message::BentStepHeight.text(Lang::En)), "{hint}");
        assert!(hint.contains("Points left: 3"), "{hint}");
    }
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().editor.points().is_none(), "Escape leaves the tool");
}

#[test]
fn snapping_at_a_frame_corner_with_the_point_tool_never_resizes_the_frame() {
    // U224: a point tool owns the pointer, so a frame grip under the pointer never starts a resize
    // even when that frame is selected; the point pick wins and the envelope stays as it was.
    let (session, frame) = one_floor_frame("10.01.01");
    let mut harness = Harness::with_session("frame-point-grip", session);
    assert!(harness.app.tabs.active_mut().session.open_product(frame), "the frame opens");
    harness.settle();
    harness.app.tabs.active_mut().frame_all();
    harness.settle();
    let centre = harness.scene().center();
    harness.hover(centre);
    harness.run(vec![wheel(-(WHEEL_NOTCH_POINTS as f32) * 2.0)]);
    harness.settle();
    let (grip, reached, start) = {
        let document = harness.app.tabs.active();
        let project = document.session.project();
        let envelope = project.container(frame).and_then(|frame| frame.envelope()).expect("envelope");
        let [width, depth, _height] = envelope.components().map(|side| side.millimetres_f64());
        let start = envelope.components().map(|side| side.millimetres_f64());
        let world = project.world_placement(frame).expect("world placement");
        let camera = document.camera();
        let at = |x: f64, y: f64| {
            gizmo_math::screen_point(
                camera,
                document.scene_rect().expect("scene"),
                world.transform_point(geom::DVec3::new(x, y, 0.0)),
            )
            .expect("corner on screen")
        };
        (at(width, depth), at(width - 100.0, depth - 100.0), start)
    };
    // Arm the bent point tool, then put the frame back as the selection so the guards, not only the
    // selection policy, are exercised.
    {
        let document = harness.app.tabs.active_mut();
        document.editor.start_points(ui::PanelPoints::Bent);
        document.editor.select_node(Some(frame));
    }
    harness.settle();
    let before = harness.revision();
    harness.press_at(grip, egui::PointerButton::Primary);
    harness.run(vec![egui::Event::PointerMoved(reached)]);
    harness.release_at(reached, egui::PointerButton::Primary);
    harness.settle();
    let sides = harness
        .app
        .tabs
        .active()
        .session
        .project()
        .container(frame)
        .and_then(|frame| frame.envelope())
        .expect("the envelope is still there")
        .components()
        .map(|side| side.millimetres_f64());
    assert_eq!(sides, start, "the frame was not resized by the point pick");
    assert_eq!(harness.revision(), before, "and no command wrote the envelope");
    assert!(harness.app.tabs.active().editor.points().is_some(), "the point tool stays armed");
}

#[test]
fn a_new_action_clears_the_stale_status_error_and_fit_notice() {
    // U224: the status bar replaces its message after every action instead of keeping an old error
    // or notice on the row when the next action succeeds.
    let mut harness =
        Harness::with_session("frame-status-refresh", crate::scene_build::empty_session().expect("empty"));
    harness.settle();
    harness.app.tabs.active_mut().last_error = Some("old failure".to_owned());
    harness.settle();
    assert!(harness.drew("old failure"), "the stale error is on the row: {:?}", harness.drawn);

    harness.press(egui::Key::G, egui::Modifiers::NONE);
    assert!(harness.app.tabs.active().last_error.is_none(), "the next action clears the old error");
    assert!(!harness.drew("old failure"), "and the bar no longer shows it: {:?}", harness.drawn);

    // A fit notice is also an old message: a model built outside the follow-fit view raises it, and
    // the next action drops it.
    build_a_board(&mut harness.app.tabs.active_mut().session, "Far", [5_000.0, 0.0, 0.0]);
    harness.settle();
    assert!(harness.drew(Message::StatusFitted.text(Lang::En)), "the fit notice is on the row: {:?}", harness.drawn);
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!harness.drew(Message::StatusFitted.text(Lang::En)), "the next action clears the fit notice");
}

#[test]
fn a_chat_turn_is_saved_with_its_transcript_restored_and_continued_without_extra_revision() {
    let (mut harness, panel) = chat_fixture("frame-sessions-save");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    let reply = mcp::Reply {
        text: "Renaming the side".to_owned(),
        reasoning: "The person asked for a rename".to_owned(),
        calls: vec![rename_step(panel, "Left")],
        tool_calls: vec![mcp::ToolCall::new("c1", "command_batch", serde_json::json!({"steps": []}))],
        ..Default::default()
    };
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![reply, mcp::Reply::saying("Done")])));
    harness.app.send_chat("Rename the side please".to_owned(), Lang::En);
    drive_turn(&mut harness, 24);
    harness.frame();

    let store = mcp::SessionStore::at(harness.path.parent().expect("folder").join("assistant-sessions"));
    let list = store.list().expect("list saved sessions");
    assert_eq!(list.len(), 1, "one turn saved one session: {list:?}");
    let id = list[0].id.clone();
    let loaded = store.load(&id).expect("load saved session");
    assert_eq!(loaded.meta.turns, 1);
    assert!(loaded.meta.display_name().starts_with("Rename the side"), "{}", loaded.meta.display_name());
    let text = store.export(&id, mcp::ExportFormat::Markdown).expect("export");
    assert!(text.contains("Reasoning") && text.contains("Renaming the side"), "{text}");
    assert!(loaded.records.iter().any(|record| matches!(record.event, mcp::Event::ToolCall { .. })));

    // Naming priority: project stem follows save/rename until a manual name is set; clearing the
    // manual name returns to the project stem.
    harness.app.chat_mut().set_project_path(Some(std::path::Path::new("/tmp/Saved-project.z3l")));
    assert_eq!(harness.app.chat().session_name().as_deref(), Some("Saved-project"));
    harness.app.chat_mut().rename_active(Some("My chat"));
    assert_eq!(harness.app.chat().session_name().as_deref(), Some("My chat"));
    harness.app.chat_mut().rename_active(None);
    assert_eq!(harness.app.chat().session_name().as_deref(), Some("Saved-project"));
    harness.app.chat_mut().set_session_pinned(&id, true);
    assert!(store.load(&id).expect("pin saved").meta.pinned);

    let settings_path = harness.path.clone();
    let store_root = harness.path.parent().expect("folder").join("assistant-sessions");
    drop(harness);
    let store = mcp::SessionStore::at(store_root);
    let id = store.list().expect("list after restart").first().expect("one saved session").id.clone();
    let ctx = egui::Context::default();
    let mut fresh = App::headless(
        &ctx,
        settings_path,
        Settings::default(),
        crate::scene_build::demo_session().expect("a fresh scene"),
    )
    .expect("a second run restores the shell");
    let fresh_session = crate::scene_build::demo_session().expect("a fresh scene");
    assert_eq!(
        fresh_session.project().revision().get(),
        fresh.tabs.active().session.project().revision().get(),
        "restoring a chat moves no document revision"
    );
    assert!(fresh.chat().conversation.lines().len() >= 3, "the restored transcript is visible");
    assert_eq!(fresh.chat().session_name().as_deref(), Some("Saved-project"));
    assert_eq!(fresh.chat().session().turns, 1, "the restored metadata is the one saved");

    // Continuing the restored endpoint conversation appends a second turn to the same session,
    // with the reconstructed wire history and no new active id.
    fresh.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![mcp::Reply::saying("continued answer")])));
    let before_revision = fresh.tabs.active().session.project().revision().get();
    fresh.send_chat("one more thing".to_owned(), Lang::En);
    for _ in 0..4 {
        fresh.serve_chat(Lang::En);
    }
    assert_eq!(fresh.tabs.active().session.project().revision().get(), before_revision, "chat writes no document");
    let loaded = store.load(&id).expect("continued session loads");
    assert_eq!(loaded.meta.turns, 2, "the continued turn is appended to the same saved session");
    assert!(mcp::display_lines(&loaded.records).iter().any(|line| line.text == "continued answer"));
    assert_eq!(store.list().expect("list").len(), 1, "no second session was created");
}

#[test]
fn the_saved_chats_list_and_settings_controls_draw_and_rename_delete_confirm_inline() {
    let (mut harness, panel) = chat_fixture("frame-sessions-ui");
    harness.app.assistant_open = true;
    harness.app.tabs.active_mut().session.set_agent_mode(engine::AgentMode::Build);
    harness.app.chat_mut().backend = Some(Box::new(mcp::Scripted::new(vec![
        mcp::Reply::calling(vec![rename_step(panel, "Left")]),
        mcp::Reply::saying("first chat"),
    ])));
    harness.app.send_chat("First saved chat".to_owned(), Lang::En);
    drive_turn(&mut harness, 24);
    harness.frame();

    // The header's Chats button opens the inline list.
    let chats = harness.text_rect("Chats");
    harness.click(chats.center(), egui::PointerButton::Primary);
    harness.frame();
    assert!(harness.drew("First saved chat"), "the list draws the saved title: {:?}", harness.drawn);
    assert!(harness.drew("Current"), "the active session is marked current");
    assert!(harness.drew("Rename") && harness.drew("Delete"), "row actions are labelled");

    // Search with no match shows the no-match sentence.
    harness.app.chat_mut().search_sessions_for_test("no-such-chat-anywhere");
    harness.frame();
    assert!(harness.drew("No chats match"), "search says no chats match");

    // Clear the search; click Rename, then Escape cancels the inline field.
    harness.app.chat_mut().search_sessions_for_test("");
    harness.frame();
    let rename = harness.text_rect("Rename");
    harness.click(rename.center(), egui::PointerButton::Primary);
    harness.frame();
    assert!(harness.drew("Enter saves"), "inline rename hint is drawn");
    harness.run(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    harness.frame();
    assert!(!harness.drew("Enter saves"), "Escape cancels the inline rename");

    // Click Delete, confirm is inline, Escape cancels without deleting.
    let delete = harness.text_rect("Delete");
    harness.click(delete.center(), egui::PointerButton::Primary);
    harness.frame();
    assert!(harness.drew("Delete “First saved chat”?"), "the confirmation names the chat: {:?}", harness.drawn);
    harness.run(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    harness.frame();
    assert!(!harness.drew("Delete “First saved chat”?"), "Escape cancels delete");
    let store = mcp::SessionStore::at(harness.path.parent().expect("folder").join("assistant-sessions"));
    assert_eq!(store.list().expect("list").len(), 1, "the cancelled delete kept the chat");

    // Settings -> Assistant -> Saved chats draws the new retention controls and path.
    harness.app.settings_open = true;
    harness.app.settings_section = ui::settings::SettingsSection::Assistant;
    harness.settle();
    for header in ["Connect by address", "Run an agent process (advanced)", "Limits and control"] {
        let at = harness.text_rect(header).center();
        harness.click(at, egui::PointerButton::Primary);
        harness.settle();
    }
    assert!(harness.drew("Saved chats"), "{:?}", harness.drawn);
    assert!(harness.drew("Keep chats for"));
    assert!(harness.drew("Limit saved chats to"));
    assert!(harness.drew("Limit stored size to"));
    assert!(harness.drew("Prune now"));
    assert!(harness.drew("Stored in"));
}

#[test]
fn the_fast_render_overlay_lives_inside_the_camera_frame_and_writes_nothing() {
    // Y73: the top-centre camera badge is a clickable Quick render button with an accessible name
    // and a compact pinned lock; idle has no text strip. A headless click refuses cleanly with a
    // sentence and no document edit, and the refusal keeps the badge available for retry.
    let (mut harness, camera) = still_life_camera_harness("frame-overlay-idle");
    let scene = harness.scene();
    let camera_size = harness.app.tabs.active().session.project().camera(camera).expect("camera").size();
    let frame = crate::scene_gizmo::camera_render_frame(scene, camera_size).expect("the U213 frame");
    assert!(harness.app.tabs.active().render_overlay_rect().is_none(), "idle draws no text strip");
    let badge = harness.quick_render_rect();
    assert!(badge.width() >= 24.0 && badge.height() >= 24.0, "the badge is a real target: {badge:?}");
    assert!(scene.contains(badge.center()), "the badge stays inside its camera view: {badge:?}");
    assert!(frame.contains(badge.center()), "and inside the authored camera frame: {badge:?} vs {frame:?}");
    let quick = Message::RenderOverlayQuick.text(Lang::En);
    let chrome = harness.settle();
    assert!(chrome.covers(badge.center()), "the badge is chrome and never picks the scene underneath");
    let quick_at = harness.control(egui::accesskit::Role::Button, quick).expect("the badge is an accessible button");
    let badge_rect = harness.control_rect(egui::accesskit::Role::Button, quick).expect("badge rect");
    assert!(badge_rect.width() >= 24.0 && badge_rect.height() >= 24.0, "a 28 pt target: {badge_rect:?}");
    let selected_before = harness.selected();
    assert!(!harness.drew(Message::RenderOverlayQuick.text(Lang::En)), "idle offers no duplicate text Fast render");
    assert!(!harness.drew(Message::RenderCancel.text(Lang::En)), "idle draws no strip controls");

    let revision = harness.revision();
    harness.click(quick_at, egui::PointerButton::Primary);
    {
        let document = harness.app.tabs.active();
        assert_eq!(harness.revision(), revision, "starting a preview writes no document revision");
        assert!(!document.session.can_undo(), "and no undo entry");
        assert_eq!(harness.selected(), selected_before, "and the badge picks no scene node");
        assert!(
            document.render_overlay.error().is_some(),
            "a headless run without a device refuses the preview with a sentence"
        );
        assert!(document.render_overlay_rect().is_some(), "the refusal status stays reachable");
        assert!(harness.drew("The preview stopped:"), "the failure sentence is drawn");
    }
    let after = harness.control(egui::accesskit::Role::Button, quick).expect("Quick render stays offered for retry");
    assert!(after.x == quick_at.x && (after.y - quick_at.y).abs() < 2.0, "the badge stays put after a refusal");

    // Pinned keeps a compact lock indicator beside the camera glyph and the same quick action.
    harness.app.tabs.active_mut().apply_view_camera_request(ui::ViewCameraRequest::LookFrom { camera, pinned: true });
    harness.settle();
    let pinned = harness.quick_render_rect();
    assert!(pinned.width() > badge.width(), "the pinned badge widens for its lock indicator: {pinned:?}");
    assert!(harness.control(egui::accesskit::Role::Button, quick).is_some(), "the pinned badge stays named");

    // A free view is not an authored camera view: no strip, no badge.
    harness.app.tabs.active_mut().apply_view_camera_request(ui::ViewCameraRequest::Free);
    harness.settle();
    assert!(harness.app.tabs.active().render_overlay_rect().is_none(), "a free view draws no overlay strip");
    assert!(harness.app.tabs.active().quick_render_rects().is_empty(), "and no quick-render badge");
    assert!(!harness.drew(quick), "and offers no Quick render text");
}

#[test]
fn the_fast_render_overlay_hides_shows_cancels_and_clears_without_touching_the_scene() {
    // Y73: the running/kept strip is icon-only with accessible names and 28 pt hit rects; Hide keeps
    // the result/run and leaves Show, Cancel/Escape clear the run and state, and no document write.
    let (mut harness, _camera) = still_life_camera_harness("frame-overlay-controls");
    harness.app.tabs.active_mut().hold_test_render_overlay();
    harness.settle();
    let role = egui::accesskit::Role::Button;
    {
        let document = harness.app.tabs.active();
        assert!(document.render_overlay.is_active(), "the placeholder overlay is active");
        assert!(document.render_overlay.place().overlay_is_running(), "and running");
        assert!(!harness.drew(Message::RenderCancel.text(Lang::En)), "Cancel is an icon, never a text button");
        assert!(!harness.drew(Message::RenderOverlayHide.text(Lang::En)), "Hide is an icon, never text");
        let cancel = harness.control_rect(role, Message::RenderCancel.text(Lang::En)).expect("accessible Cancel");
        let hide = harness.control_rect(role, Message::RenderOverlayHide.text(Lang::En)).expect("accessible Hide");
        for rect in [cancel, hide] {
            assert!(rect.width() >= 24.0 && rect.height() >= 24.0, "strip controls keep a 24 pt target: {rect:?}");
            assert!(cancel.width() >= 28.0 - 0.5 && cancel.height() >= 28.0 - 0.5, "28 pt cells: {cancel:?}");
        }
        let quick = harness.control_rect(role, Message::RenderOverlayQuick.text(Lang::En)).expect("badge");
        assert!(quick.width() >= 24.0, "the top badge stays visible while its strip owns the controls");
    }
    let revision = harness.revision();
    // A press on the disabled badge while the strip owns the preview changes nothing.
    let badge = harness.control(role, Message::RenderOverlayQuick.text(Lang::En)).expect("badge");
    harness.click(badge, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.tabs.active().render_overlay.is_active(), "a press on the busy badge keeps the overlay");
    assert!(harness.app.tabs.active().render_overlay.place().overlay_is_running(), "and its run");

    let hide = harness.control(role, Message::RenderOverlayHide.text(Lang::En)).expect("Hide");
    harness.click(hide, egui::PointerButton::Primary);
    harness.settle();
    {
        let document = harness.app.tabs.active();
        assert!(!document.render_overlay.is_visible(), "Hide hides the plate and badge");
        assert!(document.render_overlay.is_active(), "without dropping the kept result");
        assert!(document.render_overlay.place().overlay_is_running(), "and without cancelling the run");
        assert!(
            harness.control(role, Message::RenderOverlayShow.text(Lang::En)).is_some(),
            "Show is the eye action while hidden"
        );
        assert!(!harness.drew(Message::RenderOverlayShow.text(Lang::En)), "Show is an icon");
    }

    let show = harness.control(role, Message::RenderOverlayShow.text(Lang::En)).expect("Show");
    harness.click(show, egui::PointerButton::Primary);
    harness.settle();
    assert!(harness.app.tabs.active().render_overlay.is_visible(), "Show returns the plate");

    let cancel = harness.control(role, Message::RenderCancel.text(Lang::En)).expect("Cancel");
    harness.click(cancel, egui::PointerButton::Primary);
    harness.settle();
    {
        let document = harness.app.tabs.active();
        assert!(!document.render_overlay.is_active(), "Cancel drops the overlay");
        assert!(!document.render_overlay.place().overlay_is_running(), "and its run");
        assert_eq!(harness.revision(), revision, "no document revision moved");
        assert!(!document.session.can_undo(), "no undo entry was written");
        assert!(document.render_overlay_rect().is_none(), "the strip returns to idle (no text strip)");
        assert!(
            harness.control(role, Message::RenderOverlayQuick.text(Lang::En)).is_some(),
            "the top badge is the idle Quick render entry again"
        );
    }

    // Escape owns the overlay only when nothing else does: it clears a running overlay likewise.
    harness.app.tabs.active_mut().hold_test_render_overlay();
    harness.settle();
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!harness.app.tabs.active().render_overlay.is_active(), "Escape cancels or clears the overlay");
    assert!(!harness.app.tabs.active().render_overlay.place().overlay_is_running());
    assert_eq!(harness.revision(), revision, "and still writes nothing");
}

#[test]
fn the_fast_render_overlay_clears_on_view_and_scene_actions_and_marks_out_of_date() {
    // Y69/Y73: a viewport/leaf/camera/tool action clears and cancels; a document change from another
    // surface marks the kept plate Out of date with an icon-only Render again control.
    let (mut harness, camera) = still_life_camera_harness("frame-overlay-autoclear");
    harness.app.tabs.active_mut().hold_test_render_overlay();
    harness.settle();
    assert!(harness.app.tabs.active().render_overlay.is_active());

    // A render-setting change from another surface marks it out of date without a document edit.
    {
        let document = harness.app.tabs.active_mut();
        let (settings, _, _, _) = document.render_place.page_parts();
        settings.samples = settings.samples.saturating_add(1);
    }
    harness.settle();
    {
        let document = harness.app.tabs.active();
        assert!(document.render_overlay.is_active());
        assert!(document.render_overlay.is_outdated(), "a Render place setting change marks the plate out of date");
    }

    // A document edit from another surface (a direct command dispatch) marks it out of date too.
    let value =
        serde_json::to_value(engine::NodeRename { node: camera, name: "Renamed".to_owned() }).expect("rename params");
    harness
        .app
        .tabs
        .active_mut()
        .session
        .dispatch(engine::node_cmds::NODE_RENAME_ID, &value)
        .expect("the camera renames");
    harness.settle();
    {
        let document = harness.app.tabs.active();
        assert!(document.render_overlay.is_active(), "a document edit marks the kept overlay out of date");
        assert!(document.render_overlay.is_outdated(), "Out of date is the state");
        assert!(harness.drew(Message::RenderOutOfDate.text(Lang::En)), "the strip prints Out of date");
        assert!(
            harness.control(egui::accesskit::Role::Button, Message::RenderOverlayAgain.text(Lang::En)).is_some(),
            "and offers an icon-only Render again"
        );
        assert!(!harness.drew(Message::RenderOverlayAgain.text(Lang::En)), "Render again is an icon, never text");
    }

    // A camera/view action clears it and cancels the run.
    harness.app.tabs.active_mut().apply_view_camera_request(ui::ViewCameraRequest::Free);
    harness.settle();
    {
        let document = harness.app.tabs.active();
        assert!(!document.render_overlay.is_active(), "leaving the camera view clears the overlay");
        assert!(!document.render_overlay.place().overlay_is_running(), "and cancels its run");
        assert!(!document.render_overlay.is_outdated(), "the cleared overlay has no stale state");
    }

    // A click in the scene performs its normal action and clears the overlay (no wasted click).
    harness.app.tabs.active_mut().apply_view_camera_request(ui::ViewCameraRequest::LookFrom { camera, pinned: false });
    harness.settle();
    harness.app.tabs.active_mut().hold_test_render_overlay();
    harness.settle();
    let scene = harness.scene();
    harness.click(scene.center(), egui::PointerButton::Primary);
    assert!(!harness.app.tabs.active().render_overlay.is_active(), "a scene click clears the overlay");
    assert!(!harness.app.tabs.active().render_overlay.place().overlay_is_running());

    // A view action through the document methods clears it as well.
    harness.app.tabs.active_mut().hold_test_render_overlay();
    harness.settle();
    harness.app.tabs.active_mut().home_view();
    harness.settle();
    assert!(!harness.app.tabs.active().render_overlay.is_active(), "a view action clears the overlay");

    // A camera size/lens/aim edit clears the overlay because its alignment no longer holds.
    harness.app.tabs.active_mut().apply_view_camera_request(ui::ViewCameraRequest::LookFrom { camera, pinned: false });
    harness.settle();
    harness.app.tabs.active_mut().hold_test_render_overlay();
    harness.settle();
    {
        let size = model::CameraSize::new(2400, 1600).expect("a camera size");
        let params = serde_json::to_value(engine::scene_cmds::CameraSizeSet { camera, size }).expect("size params");
        let document = harness.app.tabs.active_mut();
        document
            .session
            .dispatch(engine::scene_cmds::CAMERA_SIZE_SET_ID, &params)
            .expect("the camera frame size changes");
    }
    harness.settle();
    assert!(!harness.app.tabs.active().render_overlay.is_active(), "a camera size edit clears the overlay");
}

#[test]
fn the_fast_render_overlay_strip_fits_both_languages_inside_the_frame() {
    // Y73: the badge and the icon-only strip stay inside the camera view/frame in EN and RU, and
    // switching the language changes no camera, revision or overlay state. The hit rects are real
    // chrome and do not leak a press into the scene or clear the overlay.
    let (mut harness, camera) = still_life_camera_harness("frame-overlay-languages");
    let camera_size = harness.app.tabs.active().session.project().camera(camera).expect("camera").size();
    let revision = harness.revision();
    let camera_before = harness.camera();
    let role = egui::accesskit::Role::Button;
    for (language, lang) in [(ui::settings::Language::English, Lang::En), (ui::settings::Language::Russian, Lang::Ru)] {
        harness.app.settings.appearance.language = language;
        harness.settle();
        let scene = harness.scene();
        let frame = crate::scene_gizmo::camera_render_frame(scene, camera_size).expect("the U213 frame");
        let quick =
            harness.control_rect(role, Message::RenderOverlayQuick.text(lang)).expect("accessible Quick render");
        assert!(scene.contains(quick.center()) && frame.contains(quick.center()), "the {lang:?} badge stays in frame");
        assert!(!harness.drew(Message::RenderOverlayQuick.text(lang)), "the badge is an icon, tooltip only");

        harness.app.tabs.active_mut().hold_test_render_overlay();
        harness.settle();
        for label in [Message::RenderCancel.text(lang), Message::RenderOverlayHide.text(lang)] {
            let rect = harness.control_rect(role, label).unwrap_or_else(|| panic!("{lang:?}: accessible {label}"));
            assert!(rect.width() >= 24.0 && rect.height() >= 24.0, "{label} target too small: {rect:?}");
            assert!(scene.contains(rect.center()), "{lang:?} {label} stays inside the view");
            assert!(!harness.drew(label), "{lang:?} {label} is an icon, not text");
        }
        assert_eq!(harness.revision(), revision, "a language switch writes no document revision");
        assert_eq!(harness.camera().eye(), camera_before.eye(), "and moves no camera");
        assert!(harness.app.tabs.active().render_overlay_rect().is_some(), "the strip stays recorded for chrome");
        harness.app.tabs.active_mut().clear_render_overlay();
        harness.settle();
    }

    // Keyboard: the badge can take focus and start the same Quick render action with Enter.
    harness.app.settings.appearance.language = ui::settings::Language::English;
    harness.settle();
    let quick = harness.control(role, Message::RenderOverlayQuick.text(Lang::En)).expect("Quick render");
    harness.click(quick, egui::PointerButton::Primary);
    harness.app.tabs.active_mut().clear_render_overlay();
    harness.settle();
    assert_eq!(harness.revision(), revision, "UI clicks and language switches never edit the document");
}

#[test]
fn the_fast_render_badge_and_strip_work_from_the_keyboard() {
    // Y73: the top badge and the icon-only strip are in the Tab order, Enter/Space activate the
    // focused control, and Escape keeps Y69's cancel/clear rule.
    let (mut harness, _camera) = still_life_camera_harness("frame-overlay-keyboard");
    let role = egui::accesskit::Role::Button;
    let quick = Message::RenderOverlayQuick.text(Lang::En);
    harness.tab_to(quick);
    let revision = harness.revision();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(
        harness.app.tabs.active().render_overlay.error().is_some(),
        "Enter on the focused Quick render badge starts the same action as a click"
    );
    assert_eq!(harness.revision(), revision, "and writes no document revision");
    harness.app.tabs.active_mut().clear_render_overlay();
    harness.settle();

    harness.app.tabs.active_mut().hold_test_render_overlay();
    harness.settle();
    let cancel = Message::RenderCancel.text(Lang::En);
    harness.tab_to(cancel);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(!harness.app.tabs.active().render_overlay.is_active(), "Enter on Cancel stops the overlay");
    assert!(!harness.app.tabs.active().render_overlay.place().overlay_is_running());

    harness.app.tabs.active_mut().hold_test_render_overlay();
    harness.settle();
    let hide = Message::RenderOverlayHide.text(Lang::En);
    harness.tab_to(hide);
    harness.press(egui::Key::Space, egui::Modifiers::NONE);
    harness.settle();
    assert!(!harness.app.tabs.active().render_overlay.is_visible(), "Space on Hide hides the plate");
    let show = Message::RenderOverlayShow.text(Lang::En);
    assert!(harness.control(role, show).is_some(), "the focused cell becomes Show while hidden");
    harness.tab_to(show);
    harness.press(egui::Key::Space, egui::Modifiers::NONE);
    harness.settle();
    assert!(harness.app.tabs.active().render_overlay.is_visible(), "Space on Show returns the plate");

    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!harness.app.tabs.active().render_overlay.is_active(), "Escape clears the kept overlay");
    assert_eq!(harness.revision(), revision, "keyboard paths write no document revision");
}
