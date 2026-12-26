//! The inventory of capabilities: one row per command, and the places it appears in.
//!
//! The interface keeps three registers that do not know each other — the engine's registry, the
//! ribbon map and the palette's parameter builders — so a capability could be added with no home,
//! or with two homes that disagree. This module is the fourth register that ends that: a row is
//! keyed by the command's stable id and says where the capability appears, who it applies to, its
//! artwork and its words (ADR 0117), and [`KEYS`] beside it is the one table of keys.
//!
//! A surface filters this table instead of writing its own list: the palette shows every row that
//! has a place, and the context menu (`crate::node_actions`) shows the rows whose [`Applies`] matches
//! the node under the pointer, on the tree row and in the viewport alike (U92). The ribbon stays the
//! curated lexicon — a cell names a *method* (`sketch.create.line`) and draws its own words, because
//! two methods can share one command — so the ribbon reads this table for the rows that are one
//! button and keeps its cells for the rest.
//!
//! What the table does not carry is behaviour: a row names an id, a message, an icon and a key, and
//! the command itself stays in `engine`. The gate in `cargo xtask ui-rules` fails when a
//! registered command has no row, when a row names an id no command registered, when an id carries
//! two labels or two keys, when an `Api` row claims another place, and when a live ribbon cell has
//! no artwork.
//!
//! A key is data, not a match arm. [`KEYS`] holds every binding once — the modifiers, the key, the
//! spelling the interface prints and the id it runs — so the shell consumes a key by id
//! (`app/src/shortcuts.rs`), the ribbon prints the label of the method it belongs to, and
//! the Settings page lists the same rows. A user-assignable key would rewrite this table and nothing
//! else (U96); until then the defaults are what the table says.

use text::Message;

use crate::icons::Icon;

/// One surface a capability appears in, or the one place that says it appears nowhere.
///
/// The list is fixed by ADR 0117. A row carries the places that are true today; a place is added
/// when the surface starts to draw the capability, never in advance, so a row is a measurement
/// rather than a wish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The ribbon's curated map has a live cell that commits it.
    Ribbon,
    /// The context menu offers it for a matching selection (U92).
    ContextMenu,
    /// The armed tool shows and edits its parameters in the tool card, or commits a running draft
    /// and a contour edit from that card's one row (U97, U115).
    ToolCard,
    /// The palette can build its parameters and dispatch it.
    Palette,
    /// An inspector card, or the mode that card opens, dispatches it.
    Card,
    /// A header control: the scene tree's own Find button, which echoes the key's action (U253).
    Header,
    /// No surface draws it: it is meant for the API, the CLI and the assistant.
    Api,
}

/// Who a capability applies to, the column ADR 0117 calls the context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applies {
    /// It acts on the node under the pointer or on the selection, so a surface offers it only when
    /// a node of that kind is there.
    Context(ActsOn),
    /// It is a general action: a creation, a view toggle or a document-wide operation.
    Always,
}

/// The node a capability acts on.
///
/// The column is declared for every contextual row, not only for the ones a context menu draws
/// today, because the card (U93) and the tool card (U97) filter the same table by the node in front
/// of the person, and a second list of "what this acts on" is the defect ADR 0117 ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActsOn {
    /// Any node except the root frame, which is a frame rather than an object.
    Node,
    /// Two or more selected nodes: a batch the card and the palette offer once.
    Selection,
    /// A container: a group, a component or a product frame.
    Container,
    /// A first-class parametric array object (N49).
    Array,
    /// A panel, and only a panel.
    Panel,
    /// A mesh object: a primitive, a path, an extrusion or a collapsed body.
    Object,
    /// A camera the document owns.
    Camera,
    /// A light the document owns.
    Light,
    /// A drilling segment.
    Drilling,
    /// A catalogue record placed as one node (O39).
    Instance,
}

/// One capability: the id it is known by, and what every surface needs to draw and run it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// The stable id: a command's id, or an atom's id when the mechanism has no command (0118).
    pub id: &'static str,
    /// The words the interface prints, which is the command's own label.
    pub label: Message,
    /// Where the capability appears; [`Place::Api`] is exclusive.
    pub places: &'static [Place],
    /// Whether it acts on a selection.
    pub applies: Applies,
    /// The artwork of the one button that draws it, or `None` when it has no button of its own.
    pub icon: Option<Icon>,
}

/// The modifier pair a key is pressed with, named once so the printed label and the pair the shell
/// consumes are the same row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chord {
    /// The key alone.
    Plain,
    /// Shift and the key.
    Shift,
    /// Ctrl and the key.
    Ctrl,
    /// Ctrl, Shift and the key.
    CtrlShift,
    /// Alt and the key.
    Alt,
    /// The platform's command key: Ctrl on Windows and Linux, Command on macOS.
    Command,
}

impl Chord {
    /// The pair the shell hands to `egui` when it consumes the key.
    pub fn modifiers(self) -> egui::Modifiers {
        match self {
            Chord::Plain => egui::Modifiers::NONE,
            Chord::Shift => egui::Modifiers::SHIFT,
            Chord::Ctrl => egui::Modifiers::CTRL,
            Chord::CtrlShift => egui::Modifiers { shift: true, ..egui::Modifiers::CTRL },
            Chord::Alt => egui::Modifiers::ALT,
            Chord::Command => egui::Modifiers::COMMAND,
        }
    }

    /// The word the interface prints in front of the key, in the spelling the label column uses.
    pub const fn prefix(self) -> &'static str {
        match self {
            Chord::Plain => "",
            Chord::Shift => "Shift+",
            Chord::Ctrl => "Ctrl+",
            Chord::CtrlShift => "Ctrl+Shift+",
            Chord::Alt => "Alt+",
            // The label says Ctrl on every platform, which is what the interface printed before the
            // table existed; a macOS spelling is a wording decision, not a binding one.
            Chord::Command => "Ctrl+",
        }
    }
}

/// One key binding: the id it runs, the key itself and the words the interface prints for it.
///
/// The row is the one record of a binding: the shell consumes the key by [`Binding::id`], the ribbon
/// prints [`Binding::label`] and the Settings page lists the pair, so a remapped key is a data edit
/// rather than a hunt through three files (ADR 0117).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    /// What the key runs: a command's id, a method's id from the ribbon map, or an [`ACTIONS`] id.
    pub id: &'static str,
    /// The key that runs it.
    pub key: egui::Key,
    /// The modifier pair the key is pressed with.
    pub chord: Chord,
    /// The spelling the interface prints, checked against the pair by the inventory's own test.
    pub label: &'static str,
}

/// An interface action the shell runs from a key and no engine command answers for.
///
/// A file operation, an undo and a panel toggle belong to the shell rather than the document, so they
/// have no row in [`ROWS`] and no registry entry; they still need an id for a key to name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    /// The stable id, namespaced like a command's.
    pub id: &'static str,
    /// The words the Settings page prints, in both languages.
    pub words: Message,
}

/// The id of the file operation that opens an empty scene in a new tab.
pub const FILE_NEW: &str = "file.new";
/// The id of the operation that closes the active tab.
pub const FILE_CLOSE: &str = "file.close";
/// The id of the operation that saves the active scene.
pub const FILE_SAVE: &str = "file.save";
/// The id of the document undo.
pub const EDIT_UNDO: &str = "edit.undo";
/// The id of the document redo.
pub const EDIT_REDO: &str = "edit.redo";
/// The id of the command palette.
pub const PALETTE_OPEN: &str = "palette.open";
/// The id that opens the assistant panel, where a person talks to an agent (J7).
pub const ASSISTANT_OPEN: &str = "assistant.open";
/// The id that opens the render place and starts a run of the active scene (F12).
pub const RENDER_IMAGE: &str = "render.image";
/// The id that hides both side panels, or shows the pair the last press put away.
pub const PANELS_HIDE: &str = "view.panels.hide";
/// The id that folds both side panels to strips, or unfolds them again.
pub const PANELS_COLLAPSE: &str = "view.panels.collapse";
/// The id of the `Select` transform mode: view state, so no command answers for it.
pub const TRANSFORM_SELECT: &str = "view.transform.select";
/// The id of the free `Move` mode.
pub const TRANSFORM_MOVE: &str = "view.transform.move";
/// The id of the object move, which obeys the document's rules.
pub const TRANSFORM_OBJECT: &str = "view.transform.object";
/// The id of the `Rotate` mode.
pub const TRANSFORM_ROTATE: &str = "view.transform.rotate";
/// The id of the object turn, which stops where another body does.
pub const TRANSFORM_OBJECT_ROTATE: &str = "view.transform.object-rotate";
/// The id of the axes switch: which frame the free handles and rings answer in (U152).
///
/// One id for both values, because the key toggles one fact: the picker and the node menu list the
/// values, and a value is not a capability of its own.
pub const ORIENTATION: &str = "view.transform.orientation";
/// The id of *Find in tree*: view state only, so no engine command answers for it (U187).
pub const FIND_IN_TREE: &str = "view.tree.find";
/// The id of *Check scene*: runs the scene rules and opens the Findings list (U249).
pub const CHECK_SCENE: &str = "scene.check";

/// Every interface action the shell runs from a key, with no command behind it.
pub const ACTIONS: &[Action] = &[
    Action { id: FILE_NEW, words: Message::ShortcutNewScene },
    Action { id: FILE_CLOSE, words: Message::ShortcutCloseTab },
    Action { id: FILE_SAVE, words: Message::ShortcutSave },
    Action { id: EDIT_UNDO, words: Message::ShortcutUndo },
    Action { id: EDIT_REDO, words: Message::ShortcutRedo },
    Action { id: PALETTE_OPEN, words: Message::ShortcutPalette },
    Action { id: ASSISTANT_OPEN, words: Message::ShortcutAssistant },
    Action { id: RENDER_IMAGE, words: Message::ShortcutRenderImage },
    Action { id: PANELS_HIDE, words: Message::ShortcutHidePanels },
    Action { id: PANELS_COLLAPSE, words: Message::ShortcutCollapsePanels },
    // The five gestures the viewport offers are one band and five keys (U113, X88), and the band is
    // the bottom cluster's upper line (U153, ADR 0281). They write no document, so no command and no
    // undo entry answers for them; the words are the band's own, so the cell's hover, the menu entry
    // and the Settings row print one spelling.
    Action { id: TRANSFORM_SELECT, words: Message::Select },
    Action { id: TRANSFORM_MOVE, words: Message::Move },
    Action { id: TRANSFORM_OBJECT, words: Message::Object },
    Action { id: TRANSFORM_ROTATE, words: Message::Rotate },
    Action { id: TRANSFORM_OBJECT_ROTATE, words: Message::ObjectRotate },
    // The axes switch is the same kind of fact: view state with no command, no undo entry and no
    // document (U152, ADR 0280).
    Action { id: ORIENTATION, words: Message::Axes },
    // Scene check: reads the document, opens the Findings list and writes nothing (U249).
    Action { id: CHECK_SCENE, words: Message::FindingsCheckScene },
];

/// Every key the interface binds, in the order the Settings page lists them.
///
/// The table is the keymap: the shell consumes a key by looking its id up here, the ribbon prints the
/// label of the method it belongs to, and the Settings page walks the rows. The drawing tools' keys
/// are filed under the map's method ids, because a command reached by six methods has six keys and
/// the method is what a key starts (ADR 0117, 0118).
///
pub const KEYS: &[Binding] = &[
    Binding { id: FILE_NEW, key: egui::Key::N, chord: Chord::Ctrl, label: "Ctrl+N" },
    Binding { id: FILE_CLOSE, key: egui::Key::W, chord: Chord::Ctrl, label: "Ctrl+W" },
    Binding { id: FILE_SAVE, key: egui::Key::S, chord: Chord::Ctrl, label: "Ctrl+S" },
    Binding { id: EDIT_UNDO, key: egui::Key::Z, chord: Chord::Ctrl, label: "Ctrl+Z" },
    Binding { id: EDIT_REDO, key: egui::Key::Y, chord: Chord::Ctrl, label: "Ctrl+Y" },
    Binding { id: PALETTE_OPEN, key: egui::Key::K, chord: Chord::Command, label: "Ctrl+K" },
    Binding { id: ASSISTANT_OPEN, key: egui::Key::J, chord: Chord::Ctrl, label: "Ctrl+J" },
    Binding { id: RENDER_IMAGE, key: egui::Key::F12, chord: Chord::Plain, label: "F12" },
    Binding { id: PANELS_HIDE, key: egui::Key::Num0, chord: Chord::Ctrl, label: "Ctrl+0" },
    Binding { id: PANELS_COLLAPSE, key: egui::Key::Num0, chord: Chord::CtrlShift, label: "Ctrl+Shift+0" },
    Binding { id: "view.layout.maximize", key: egui::Key::W, chord: Chord::Alt, label: "Alt+W" },
    // The band's five keys: `Q`, `W` and `E`, each free tool beside its measured pair on the shifted
    // letter, on the letters the sketch, the view and the niche do not hold (U113, X88). The object
    // move and the object turn are the shifted pairs of the free ones because they are the same
    // decision made by the document's rules (ADR 0147). The key is what the cell prints, so the bar
    // teaches the pair a person needs (U153).
    Binding { id: TRANSFORM_SELECT, key: egui::Key::Q, chord: Chord::Plain, label: "Q" },
    Binding { id: TRANSFORM_MOVE, key: egui::Key::W, chord: Chord::Plain, label: "W" },
    Binding { id: TRANSFORM_OBJECT, key: egui::Key::W, chord: Chord::Shift, label: "Shift+W" },
    Binding { id: TRANSFORM_ROTATE, key: egui::Key::E, chord: Chord::Plain, label: "E" },
    Binding { id: TRANSFORM_OBJECT_ROTATE, key: egui::Key::E, chord: Chord::Shift, label: "Shift+E" },
    // The axes switch sits on the shifted letter of the band's leftmost key, so the two decisions a
    // hand makes while transforming — which gesture, and in which frame — are one reach apart (U152).
    Binding { id: ORIENTATION, key: egui::Key::Q, chord: Chord::Shift, label: "Shift+Q" },
    Binding { id: "node.delete", key: egui::Key::Delete, chord: Chord::Plain, label: "Delete" },
    // Find in tree: the shell clears the tree filter and asks the tree to reveal the selected row (U187).
    Binding { id: FIND_IN_TREE, key: egui::Key::F, chord: Chord::Ctrl, label: "Ctrl+F" },
    Binding { id: "view.projection.toggle", key: egui::Key::O, chord: Chord::Plain, label: "O" },
    Binding { id: "view.projection.frame-all", key: egui::Key::F, chord: Chord::Plain, label: "F" },
    Binding { id: "view.snaps.grid", key: egui::Key::G, chord: Chord::Plain, label: "G" },
    // The ground shadow is a view mode, not a tool: its switch is drawn by the View tab's Display
    // group and filed as an atom, because it writes no document (U107).
    Binding { id: "view.display.shadows", key: egui::Key::S, chord: Chord::Plain, label: "S" },
    Binding { id: "sketch.create.line", key: egui::Key::L, chord: Chord::Plain, label: "L" },
    Binding { id: "sketch.create.polyline", key: egui::Key::P, chord: Chord::Plain, label: "P" },
    Binding { id: "sketch.create.arc", key: egui::Key::A, chord: Chord::Plain, label: "A" },
    Binding { id: "sketch.create.arc.centre", key: egui::Key::A, chord: Chord::Shift, label: "Shift+A" },
    Binding { id: "sketch.create.rectangle", key: egui::Key::R, chord: Chord::Plain, label: "R" },
    Binding { id: "sketch.create.rectangle.centre", key: egui::Key::R, chord: Chord::Shift, label: "Shift+R" },
    Binding { id: "sketch.create.rectangle.centre-directed", key: egui::Key::D, chord: Chord::Shift, label: "Shift+D" },
    Binding { id: "sketch.create.circle", key: egui::Key::C, chord: Chord::Plain, label: "C" },
    Binding { id: "sketch.create.circle.three-points", key: egui::Key::C, chord: Chord::Shift, label: "Shift+C" },
    Binding { id: "sketch.create.polygon", key: egui::Key::N, chord: Chord::Plain, label: "N" },
    Binding { id: "sketch.measure.length", key: egui::Key::M, chord: Chord::Plain, label: "M" },
    // The niche is filed under the atom, not under a cell: the ribbon has no niche cell (U123), and
    // the empty space is one mechanism the fill plans from, the status bar names and the product's
    // own context menu arms (ADR 0117, ADR 0118).
    Binding { id: "probe.void", key: egui::Key::V, chord: Chord::Plain, label: "V" },
    // Check scene: the one key that runs the rules and opens their Findings list (U249).
    Binding { id: CHECK_SCENE, key: egui::Key::K, chord: Chord::CtrlShift, label: "Ctrl+Shift+K" },
];

/// The words a capability prints for one node, when they depend on what the node is now (U123).
///
/// A row carries one fixed label, which is the right name for a capability whose effect does not
/// depend on the subject. A part's build does: the row offers the build the board does *not* have, so
/// the table answers its words here instead of the entry inventing them, and the inventory stays the
/// one place that says what a capability is called.
pub fn live_words(id: &str, project: &model::Project, node: model::Id) -> Option<Message> {
    match id {
        "panel.build.set" => {
            let shaped = project.panel(node).is_some_and(|panel| panel.outline_contour().is_some());
            Some(if shaped { Message::FillMethodFit } else { Message::FillMethodShape })
        }
        _ => None,
    }
}

/// The binding with `id`, if a key runs it.
pub fn binding(id: &str) -> Option<&'static Binding> {
    KEYS.iter().find(|binding| binding.id == id)
}

/// The printed spelling of the key that runs `id`, for a hint or a list column.
pub fn key_label(id: &str) -> Option<&'static str> {
    binding(id).map(|binding| binding.label)
}

/// The interface action `id` names, if it is a shell action rather than a command or a method.
pub fn action(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|action| action.id == id)
}

/// The words the interface prints for a binding that has no command and no method of its own.
///
/// A command's words are its row's, a method's are the map's, and a shell action carries its own; the
/// Settings page walks [`KEYS`] and asks this function, so one id is never described twice.
pub fn words(id: &str) -> Option<Message> {
    if let Some(row) = row(id) {
        return Some(row.label);
    }
    if let Some(action) = action(id) {
        return Some(action.words);
    }
    crate::toolbars::spec::words(id)
}

/// What a node is, for the one question a surface asks the table: does this capability act on it?
///
/// It is the table's vocabulary rather than a module's, because the context menu, the card and the
/// tool card all filter the inventory and must name the same kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// The world frame: a frame rather than an object, so only view entries act on it.
    Root,
    Panel,
    Object,
    /// A group, a component or a product frame; the three are told apart by the node's own flags.
    Container,
    /// A parametric array object, its own node kind (N49).
    Array,
    Camera,
    Light,
    /// A drilling segment.
    Drilling,
    /// A catalogue record placed as one node: the record's contents and the placement's switch.
    Instance,
    /// No node under the pointer.
    Empty,
}

impl NodeKind {
    /// Whether the kind is a node an edit command can act on.
    pub fn is_node(self) -> bool {
        !matches!(self, NodeKind::Root | NodeKind::Empty)
    }
}

impl Row {
    /// Whether the capability appears in `place`.
    pub fn has(&self, place: Place) -> bool {
        self.places.contains(&place)
    }

    /// The key that runs this row, if the interface binds one.
    ///
    /// The key is not a column of the row: a key runs a *method*, and one command can have six, so
    /// the binding table is keyed by the same id and this is the row's reading of it.
    pub fn key(&self) -> Option<&'static Binding> {
        binding(self.id)
    }

    /// Whether a menu offers this capability for a node of `kind`.
    ///
    /// The selection and the container are separate columns rather than node kinds: a batch is
    /// offered only while two or more nodes are selected, and only a menu knows that count.
    pub fn offers(&self, kind: NodeKind, many_selected: bool) -> bool {
        match self.applies {
            Applies::Always => false,
            Applies::Context(ActsOn::Node) => kind.is_node(),
            Applies::Context(ActsOn::Selection) => kind.is_node() && many_selected,
            Applies::Context(ActsOn::Container) => kind == NodeKind::Container,
            Applies::Context(ActsOn::Array) => kind == NodeKind::Array,
            Applies::Context(ActsOn::Panel) => kind == NodeKind::Panel,
            Applies::Context(ActsOn::Object) => kind == NodeKind::Object,
            Applies::Context(ActsOn::Camera) => kind == NodeKind::Camera,
            Applies::Context(ActsOn::Light) => kind == NodeKind::Light,
            Applies::Context(ActsOn::Drilling) => kind == NodeKind::Drilling,
            Applies::Context(ActsOn::Instance) => kind == NodeKind::Instance,
        }
    }

    /// Whether any surface draws it. An [`Place::Api`] row is reached by an id, never by a click.
    pub fn on_a_surface(&self) -> bool {
        self.places.iter().any(|place| *place != Place::Api)
    }

    /// Whether one button draws it, which is what the artwork column records.
    pub fn draws_a_button(&self) -> bool {
        self.icon.is_some()
    }
}

/// The inventory: one row per registered command.
///
/// The order is the registry's own, so a reader can walk the two lists side by side. The three
/// rows that end in [`Place::Api`] are the orphan ids of ADR 0117, and each says in the audit note
/// (`plan/notes/U94.md`) why it has no surface.
pub const ROWS: &[Row] = &[
    Row {
        id: "panel.create",
        label: Message::CmdCreatePanel,
        places: &[Place::Ribbon, Place::Palette],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "panel.create.standard",
        // The typed create is the caller's door to a standard part: a maker's word and a base
        // corner instead of a quaternion, so the ribbon's own gesture keeps `panel.create` (X117).
        label: Message::CmdCreateStandardPanel,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "panel.fill",
        // The three ribbon cells arm the empty-space gesture, so the command they write through has
        // no button of its own: a caller that cannot point names the niche's point, its class and
        // its mode, and the same model answer makes the part (N37).
        label: Message::CmdFillNiche,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "panel.contour.create",
        label: Message::CmdCreateContourPanel,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "panel.outline.set",
        label: Message::CmdSetPanelOutline,
        // A contour edit commits from its card's one row as well as from the panel's card: the ✓ is
        // the same command, whichever surface the hand is nearest (U115).
        places: &[Place::Card, Place::ToolCard],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.outline.to_contour",
        label: Message::CmdBakePanelOutline,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "assembly.create",
        label: Message::CmdCreateAssembly,
        places: &[Place::Ribbon, Place::Palette],
        applies: Applies::Always,
        icon: Some(crate::icons::scene::ASSEMBLY),
    },
    Row {
        id: "product.create",
        label: Message::CmdCreateProduct,
        places: &[Place::Ribbon],
        applies: Applies::Always,
        icon: Some(crate::icons::scene::PRODUCT),
    },
    Row {
        id: "product.envelope.set",
        label: Message::CmdSetProductEnvelope,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Container),
        icon: None,
    },
    Row {
        id: "panel.rename",
        label: Message::CmdRenamePanel,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "node.rename",
        label: Message::CmdRename,
        places: &[Place::Palette, Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.name.auto",
        label: Message::CmdNameByGeometry,
        places: &[Place::Palette],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    // The build a part was made with is the one property its own menu rewrites; the row it draws is
    // named after the build it makes, so the table answers those words through `live_words` (U123).
    Row {
        id: "panel.build.set",
        label: Message::CmdSetPanelBuild,
        places: &[Place::ContextMenu, Place::Palette],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.resize",
        label: Message::CmdResizePanel,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.material.set",
        label: Message::CmdSetPanelMaterial,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        // The browser is the mechanism the panel card opens to choose one board; it writes no
        // document itself, so it is an atom of its own (U141, ADR 0297).
        id: "panel.material.pick",
        label: Message::MaterialPickerTitle,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.thickness.set",
        label: Message::CmdSetPanelThickness,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.edge_banding.set",
        label: Message::CmdSetEdgeBanding,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.edge_banding.set_many",
        label: Message::CmdSetEdgeBandingSelection,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "panel.edge_banding.clear",
        label: Message::CmdClearEdgeBanding,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.corner_banding.set",
        label: Message::CmdSetCornerBanding,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.corner_banding.clear",
        label: Message::CmdClearCornerBanding,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.ring_banding.set",
        label: Message::CmdSetContourBanding,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.ring_banding.clear",
        label: Message::CmdClearContourBanding,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.corner.set",
        label: Message::CmdSetCornerFeature,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.corner.clear",
        label: Message::CmdClearCornerFeature,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.bow.set",
        label: Message::CmdSetEdgeBow,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.bow.clear",
        label: Message::CmdClearEdgeBow,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.bevel.set",
        label: Message::CmdSetBevel,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.bend.set",
        label: Message::CmdSetPanelBend,
        places: &[Place::Card, Place::Palette],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.bend.clear",
        label: Message::CmdClearPanelBend,
        places: &[Place::Card, Place::Palette],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.bevel.clear",
        label: Message::CmdClearBevel,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.edge_profile.set",
        label: Message::CmdSetEdgeProfile,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.edge_profile.clear",
        label: Message::CmdClearEdgeProfile,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.trim.set",
        label: Message::CmdSetPanelTrim,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.machining.add",
        label: Message::CmdAddMachining,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.cutout.cut",
        label: Message::CmdCutPanelByContour,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.machining.update",
        label: Message::CmdUpdateMachining,
        // The ring of a contour cutout is edited in the viewport and committed by the tool card's
        // ✓, which is this command (U115).
        places: &[Place::Card, Place::ToolCard],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.machining.remove",
        label: Message::CmdRemoveMachining,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "panel.machining.move",
        label: Message::CmdMoveMachining,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    // A drilling segment is authored the way K3 authors one: a click at the mouth and a click along
    // the axis (K10, ADR 0272). The cell arms the gesture, the tool card holds its two bores, and the
    // command keeps the API door open for the assistant and the command line.
    Row {
        id: "drilling.create",
        label: Message::CmdCreateDrilling,
        places: &[Place::Ribbon, Place::ToolCard],
        applies: Applies::Always,
        icon: Some(crate::icons::scene::DRILL),
    },
    // The segment's own card edits its numbers: the same rows the tool card draws, committed as one
    // replacement of the bores that leaves the drawn axis where it is.
    Row {
        id: "drilling.replace",
        label: Message::CmdReplaceDrilling,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Drilling),
        icon: None,
    },
    // K3's two buttons of the common panel: «Сверлить» applies the machining of the lines a person
    // selected — or of the whole open piece when nothing is selected — and «Удалить сверловку» takes
    // it away and leaves every line standing (U131). They sit in the ribbon's machining group beside
    // the drill that authors a line. The apply borrows the drill's own drawing because it is the same
    // act; the remove carries a struck one, so the pair reads as a switch (ADR 0274).
    Row {
        id: "drilling.apply",
        label: Message::CmdApplyDrilling,
        places: &[Place::Ribbon],
        applies: Applies::Always,
        icon: Some(crate::icons::scene::DRILL),
    },
    Row {
        id: "drilling.remove",
        label: Message::CmdRemoveDrilling,
        places: &[Place::Ribbon],
        applies: Applies::Always,
        icon: Some(crate::icons::scene::DRILL_OFF),
    },
    // A fastener joint is a project record and not a node, so neither the tree nor a card draws it
    // yet: the seven rows below are the API's door until the card and the gesture that author one
    // land (K13, `plan/debt.md`).
    // Drafting dimensions and annotations are project-level records; their creation controls land
    // with Z2 and Z4, so until then the commands are the API's and the command line's door (Z1, ADR 0427).
    Row {
        id: "dimension.create",
        label: Message::CmdCreateDimension,
        places: &[Place::Ribbon],
        applies: Applies::Always,
        icon: Some(crate::icons::contour::DIMENSION_LINEAR),
    },
    Row {
        id: "dimension.set",
        label: Message::CmdSetDimension,
        places: &[Place::Card],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "dimension.remove",
        label: Message::CmdRemoveDimension,
        places: &[Place::Card],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "dimension.convert",
        label: Message::CmdConvertDimension,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "annotation.create",
        label: Message::CmdCreateAnnotation,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "annotation.set",
        label: Message::CmdSetAnnotation,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "annotation.remove",
        label: Message::CmdRemoveAnnotation,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "annotation.convert",
        label: Message::CmdConvertAnnotation,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "connection.create",
        label: Message::CmdCreateConnection,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    // A joint authored from the row a person already wrote: naming the board the line stands
    // against turns the line into the joint and removes it in the same act (U159).
    Row {
        id: "connection.join",
        label: Message::CmdJoinConnection,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "connection.fastener.set",
        label: Message::CmdSetConnectionFastener,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "connection.joints.set",
        label: Message::CmdSetConnectionJoints,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "connection.span.set",
        label: Message::CmdSetConnectionSpan,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "connection.rule.set",
        label: Message::CmdSetConnectionRule,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "connection.plug.set",
        label: Message::CmdSetConnectionPlug,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "connection.patch.set",
        label: Message::CmdSetConnectionPatch,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "connection.remove",
        label: Message::CmdRemoveConnection,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    // The factory's blank on the same card: one click writes the preset's numbers, its through flags
    // and the label it came from, as one undo entry (O38).
    Row {
        id: "drilling.blank.apply",
        label: Message::CmdApplyBlank,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Drilling),
        icon: None,
    },
    // An instance's model lines drill or stand still by this placement's own switch; the record
    // and the model are untouched (O39).
    Row {
        id: "instance.drill.set",
        label: Message::CmdSetInstanceDrill,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Instance),
        icon: None,
    },
    Row {
        id: "prototype.instantiate",
        label: Message::CmdInstantiatePrototype,
        places: &[Place::Card],
        applies: Applies::Always,
        icon: None,
    },
    // A workshop skill card supplies its materials and profile numbers, then instantiates the
    // recorded prototype it references in one undo entry (J12).
    Row {
        id: "skill_card.build",
        label: Message::CmdBuildSkillCard,
        places: &[Place::Card],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "node.delete",
        label: Message::CmdDelete,
        places: &[Place::ContextMenu, Place::Palette, Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.delete.many",
        label: Message::CmdDeleteSelection,
        places: &[Place::ContextMenu, Place::Palette],
        applies: Applies::Context(ActsOn::Selection),
        icon: None,
    },
    Row {
        id: "node.duplicate",
        label: Message::CmdDuplicate,
        places: &[Place::ContextMenu, Place::Palette, Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.array.create",
        label: Message::CmdCreateArray,
        // N49: the standalone Array tool creates the array object; its own card edits it.
        places: &[Place::Ribbon, Place::ToolCard, Place::Palette],
        applies: Applies::Context(ActsOn::Node),
        icon: Some(crate::icons::bodies::ARRAY),
    },
    Row {
        id: "node.array.set",
        label: Message::CmdSetArray,
        places: &[Place::ToolCard, Place::Card],
        applies: Applies::Context(ActsOn::Array),
        icon: None,
    },
    Row {
        id: "node.array.convert_to_objects",
        label: Message::CmdConvertArrayToObjects,
        places: &[Place::ToolCard, Place::Card],
        applies: Applies::Context(ActsOn::Array),
        icon: None,
    },
    Row {
        id: "node.group",
        label: Message::CmdGroup,
        places: &[Place::ContextMenu, Place::Palette, Place::Card],
        applies: Applies::Context(ActsOn::Selection),
        icon: None,
    },
    Row {
        id: "node.ungroup",
        label: Message::CmdUngroup,
        places: &[Place::ContextMenu, Place::Palette, Place::Card],
        applies: Applies::Context(ActsOn::Container),
        icon: None,
    },
    Row {
        id: "node.reparent",
        label: Message::CmdReparent,
        places: &[Place::ContextMenu],
        applies: Applies::Context(ActsOn::Container),
        icon: None,
    },
    Row {
        id: "node.contact_plane.add",
        label: Message::CmdAddContactPlane,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "contact.mate",
        label: Message::ToolMateContact,
        places: &[Place::Ribbon],
        applies: Applies::Context(ActsOn::Node),
        icon: Some(crate::icons::scene::CONTACT_MATE),
    },
    Row {
        id: "node.contact_plane.set",
        label: Message::CmdSetContactPlane,
        places: &[Place::Ribbon],
        applies: Applies::Context(ActsOn::Node),
        icon: Some(crate::icons::scene::CONTACT_PLANE),
    },
    Row {
        id: "node.contact_plane.remove",
        label: Message::CmdRemoveContactPlane,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.contact_plane.primary",
        label: Message::CmdPrimaryContactPlane,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.contact_plane.clear",
        label: Message::CmdClearContactPlane,
        places: &[Place::Ribbon],
        applies: Applies::Context(ActsOn::Node),
        icon: Some(crate::icons::scene::CONTACT_CLEAR),
    },
    Row {
        id: "node.contact.place",
        label: Message::CmdPlaceOnContact,
        places: &[Place::Ribbon, Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: Some(crate::icons::scene::CONTACT_PLACE),
    },
    Row {
        id: "node.contact.detach",
        label: Message::CmdDetachContact,
        places: &[Place::Ribbon, Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: Some(crate::icons::scene::CONTACT_DETACH),
    },
    Row {
        id: "node.placement.set",
        label: Message::CmdPlace,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.placement.world_zero",
        label: Message::CmdPlaceAtWorldZero,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.placement.set_many",
        label: Message::CmdPlaceSelection,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Selection),
        icon: None,
    },
    Row {
        id: "node.decor.set",
        label: Message::CmdSetDecor,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.decor_direction.set",
        label: Message::CmdSetTextureDirection,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Panel),
        icon: None,
    },
    Row {
        id: "node.cutaway.set",
        label: Message::CmdSetCutaway,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.material.set",
        label: Message::CmdSetMaterial,
        places: &[Place::Card, Place::Palette],
        applies: Applies::Context(ActsOn::Node),
        icon: Some(crate::icons::actions::MATERIAL),
    },
    Row {
        id: "node.material.set_many",
        label: Message::CmdSetMaterialSelection,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "node.pivot.set",
        label: Message::CmdSetPivot,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.pivot.center",
        label: Message::CmdCenterPivot,
        places: &[Place::Palette, Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.origin.rebase",
        label: Message::CmdRebaseOrigin,
        places: &[Place::Api],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.property.set",
        label: Message::CmdSetProperty,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.property.set_many",
        label: Message::CmdSetProperties,
        places: &[Place::Api],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.property.clear",
        label: Message::CmdClearProperty,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    Row {
        id: "node.component.convert_to_group",
        label: Message::CmdConvertToGroup,
        places: &[Place::Palette, Place::Card],
        applies: Applies::Context(ActsOn::Container),
        icon: None,
    },
    Row {
        id: "object.primitive.create",
        label: Message::CmdCreatePrimitive,
        places: &[Place::Ribbon],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "object.primitive.replace",
        label: Message::CmdReplacePrimitive,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.profile.create",
        label: Message::CmdCreateProfile,
        places: &[Place::Ribbon, Place::Palette],
        applies: Applies::Always,
        icon: Some(crate::icons::bodies::PROFILE),
    },
    Row {
        id: "object.profile.guide.set",
        label: Message::CmdSetProfileGuide,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.profile.section.set",
        label: Message::CmdSetProfileSection,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.profile.contour.set",
        label: Message::CmdSetProfileContour,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.profile.ends.set",
        label: Message::CmdSetProfileEnds,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.profile.orientation.set",
        label: Message::CmdSetProfileOrientation,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.plinth.create",
        label: Message::CmdCreatePlinth,
        places: &[Place::Ribbon, Place::Palette],
        applies: Applies::Always,
        icon: Some(crate::icons::scene::PLINTH),
    },
    Row {
        id: "object.plinth.type.set",
        label: Message::CmdSetPlinthType,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.sweep.from_paths",
        label: Message::CmdSweepFromPaths,
        places: &[Place::Ribbon, Place::ToolCard, Place::Palette],
        applies: Applies::Always,
        icon: Some(crate::icons::bodies::SWEEP),
    },
    Row {
        id: "object.sweep.create",
        // The explicit-data form of the same body: the armed mode drives
        // `object.sweep.from_paths`, and a caller that already holds the section and the stations
        // reaches this one by id (F3; `plan/debt.md`).
        label: Message::CmdCreateSweep,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "object.sweep.section.set",
        label: Message::CmdSetSweepSection,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.sweep.guide.set",
        label: Message::CmdSetSweepGuide,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.sweep.scale.set",
        label: Message::CmdSetSweepScale,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.sweep.twist.set",
        label: Message::CmdSetSweepTwist,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.sweep.orientation.set",
        label: Message::CmdSetSweepOrientation,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.sweep.ends.set",
        label: Message::CmdSetSweepEnds,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.loft.from_paths",
        label: Message::CmdLoftFromPaths,
        places: &[Place::Ribbon, Place::ToolCard, Place::Palette],
        applies: Applies::Always,
        icon: Some(crate::icons::bodies::LOFT),
    },
    Row {
        id: "object.loft.create",
        // The explicit-data form of the same body: the armed mode drives `object.loft.from_paths`,
        // and a caller that already holds the sections reaches this one by id (F2, ADR 0360).
        label: Message::CmdCreateLoft,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "object.loft.section.add",
        label: Message::CmdAddLoftSection,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.loft.section.remove",
        label: Message::CmdRemoveLoftSection,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.loft.section.reorder",
        label: Message::CmdReorderLoftSections,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.loft.section.set",
        label: Message::CmdSetLoftSection,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.loft.ends.set",
        label: Message::CmdSetLoftEnds,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.extrude.create",
        label: Message::CmdCreateExtrusion,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.cuboid.create",
        // The registry's own word is the ribbon cell's, so the id and the button print one shape
        // (X105). The box cell draws its profile (ADR 0138); callers that already have three sides
        // reach the constructive payload through this alias.
        label: Message::ToolBox,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "object.cylinder.create",
        // The cylinder alias: a tagged regular-polygon base swept on Z, labelled by the cylinder
        // cell's word, so command_list names the shape the cell prints.
        label: Message::ToolCylinder,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "object.extrude.height.set",
        label: Message::CmdSetExtrusionHeight,
        places: &[Place::Ribbon],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.contour.replace",
        label: Message::CmdReplaceContour,
        places: &[Place::Card, Place::ToolCard],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.path.create",
        label: Message::CmdCreatePath,
        places: &[Place::Ribbon],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "object.path.extrude",
        label: Message::CmdExtrudeDrawing,
        places: &[Place::Ribbon],
        applies: Applies::Context(ActsOn::Object),
        icon: Some(crate::icons::bodies::EXTRUDE),
    },
    // The area pull is the Extrude cell's second method: a drawing of several rings has no one
    // profile to sweep, so this method arms the pointer and the click names an area of the drawing
    // (G4, X100). The first method of the same cell extrudes the whole drawing, one body per ring.
    // The command creates a body and leaves the drawing where it was. The row carries no artwork of
    // its own: the cell draws the extrude glyph, and a second drawing for one gesture would say the
    // two are different tools.
    Row {
        id: "object.area.extrude",
        label: Message::CmdExtrudeArea,
        places: &[Place::Ribbon],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    // The contour booleans take a base ring and one or more rings beside it, so they act on a
    // selection rather than on the node under the pointer; the ribbon's three cells arm them and
    // the registered command behind each cell stores the result (G3, ADR 0194).
    Row {
        id: "contour.boolean.union",
        label: Message::ToolUnion,
        places: &[Place::Ribbon],
        applies: Applies::Context(ActsOn::Selection),
        icon: Some(crate::icons::contour::BOOLEAN_UNION),
    },
    Row {
        id: "contour.boolean.subtract",
        label: Message::ToolSubtract,
        places: &[Place::Ribbon],
        applies: Applies::Context(ActsOn::Selection),
        icon: Some(crate::icons::contour::BOOLEAN_SUBTRACT),
    },
    Row {
        id: "contour.boolean.intersect",
        label: Message::ToolIntersect,
        places: &[Place::Ribbon],
        applies: Applies::Context(ActsOn::Selection),
        icon: Some(crate::icons::contour::BOOLEAN_INTERSECT),
    },
    Row {
        id: "object.path.replace",
        label: Message::CmdReplacePath,
        places: &[Place::Card, Place::ToolCard],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    // A body boolean is a mode: the Model tab's three cells arm it, the target is the selected
    // body and the tool is the next body picked, so it acts on the selection rather than on the one
    // node under the pointer. Its artwork belongs to the cells, one operation each, which is why the
    // row carries none (W1).
    Row {
        id: "object.boolean.set",
        label: Message::CmdSetBoolean,
        places: &[Place::Ribbon],
        applies: Applies::Context(ActsOn::Selection),
        icon: None,
    },
    // The mark says a body is a tool: the card offers it, and it is what lets a cutter enter the
    // body it cuts and survive the operation that spends an unmarked one (W2, ADR 0197).
    Row {
        id: "object.tool.set",
        label: Message::CmdSetToolMark,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    // The object card lists the steps a body carries and removes one from its row.
    Row {
        id: "object.boolean.remove",
        label: Message::CmdRemoveBoolean,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "object.collapse",
        label: Message::CmdCollapseToMesh,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    // A mesh is made by importing a supplier's file, and the import is the shell's: the File menu's
    // row asks the system file manager for it and the answer becomes this command (H1). The closed
    // list of places has no row for a file operation — *Open* and *Save as* are shell actions too —
    // so the capability declares `Api` and `plan/debt.md` carries the gap.
    Row {
        id: "object.mesh.create",
        label: Message::CmdCreateMesh,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    // A constructive body read from a file's own history has the same one home as the mesh beside it:
    // the import is the shell's, and no surface builds a step the file already froze.
    Row {
        id: "object.constructive.create",
        label: Message::CmdCreateConstructive,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "mesh.vertices.move",
        label: Message::CmdMoveVertices,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Object),
        icon: None,
    },
    Row {
        id: "camera.create",
        label: Message::CmdCreateCamera,
        places: &[Place::Ribbon, Place::Palette, Place::Card],
        applies: Applies::Always,
        icon: Some(crate::icons::scene::CAMERA),
    },
    Row {
        id: "light.create",
        label: Message::CmdCreateLight,
        places: &[Place::Ribbon, Place::Palette, Place::Card],
        applies: Applies::Always,
        icon: Some(crate::icons::scene::LIGHT),
    },
    Row {
        id: "camera.aim.set",
        label: Message::CmdSetCameraAim,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Camera),
        icon: None,
    },
    Row {
        id: "light.aim.set",
        label: Message::CmdSetLightAim,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Light),
        icon: None,
    },
    Row {
        id: "light.rig.create",
        label: Message::CmdCreateLightRig,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "scene.room.create",
        label: Message::CmdCreateRoom,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    Row {
        id: "scene.active_camera.set",
        label: Message::CmdSetActiveCamera,
        places: &[Place::Palette, Place::Card],
        applies: Applies::Context(ActsOn::Camera),
        icon: None,
    },
    Row {
        id: "camera.projection.set",
        label: Message::CmdSetCameraProjection,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Camera),
        icon: None,
    },
    // A camera's lens is an inspector field like its projection, and its numbers are the camera's own
    // (Y11, ADR 0249). Its frame size is the same kind of field: the render place resets the picture
    // size to it (U167).
    Row {
        id: "camera.lens.set",
        label: Message::CmdSetCameraLens,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Camera),
        icon: None,
    },
    Row {
        id: "camera.size.set",
        label: Message::CmdSetCameraSize,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Camera),
        icon: None,
    },
    Row {
        id: "camera.look.set",
        label: Message::CmdSetCameraLook,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Camera),
        icon: None,
    },
    Row {
        id: "camera.look.clear",
        label: Message::CmdClearCameraLook,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Camera),
        icon: None,
    },
    Row {
        id: "light.params.set",
        label: Message::CmdSetLightParameters,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Light),
        icon: None,
    },
    Row {
        id: "light.ies.set",
        label: Message::CmdSetLightIes,
        places: &[Place::Card],
        applies: Applies::Context(ActsOn::Light),
        icon: None,
    },
    Row {
        id: "scene.environment.set",
        label: Message::CmdSetSceneEnvironment,
        places: &[Place::Card],
        applies: Applies::Always,
        icon: None,
    },
    // The atoms: the last rows are the mechanisms a surface draws with no command behind them, so
    // neither has an id in the engine registry and neither writes an undo entry (ADR 0118). The
    // ruler is two clicks and a length; the niche is the empty space the pointer holds, which the
    // fill tools, the report row and the assistant read from the same value.
    Row {
        id: "sketch.measure.length",
        label: Message::ToolMeasureLength,
        places: &[Place::Ribbon],
        applies: Applies::Always,
        icon: Some(crate::icons::contour::MEASURE),
    },
    Row {
        id: "probe.void",
        label: Message::ToolVoid,
        places: &[Place::Ribbon],
        applies: Applies::Context(ActsOn::Container),
        icon: Some(crate::icons::scene::VOID),
    },
    // The snap resolver is the canonical atom: it reads the pointer's ray and the document, answers
    // a point and a kind, and writes nothing. The View tab's Snaps group draws its ten switches, and
    // the drawing tool, the ruler and the object move consume it (ADR 0118, ADR 0199, U116).
    Row {
        id: "snap.scene",
        label: Message::GroupSnaps,
        places: &[Place::Ribbon],
        applies: Applies::Always,
        icon: Some(crate::icons::view::SNAP_VERTEX),
    },
    // The ground shadow's switch is view state: it writes no document, leaves no undo entry and the
    // renderer reads it per view (U107). Its intensity is one workspace value with no command of its
    // own — a field on the Settings page, not a capability (U110).
    Row {
        id: "view.display.shadows",
        label: Message::ToolShadows,
        places: &[Place::Ribbon],
        applies: Applies::Always,
        icon: Some(crate::icons::view::SHADOWS),
    },
    // The tiling grid is the second such switch: view state beside the ground shadow's, read by the
    // renderer per view, and the board's own picture says the step (Y16).
    Row {
        id: "view.display.decor_grid",
        label: Message::ToolDecorGrid,
        places: &[Place::Ribbon],
        applies: Applies::Always,
        icon: Some(crate::icons::view::DECOR_GRID),
    },
    // Inserting is the door a catalogue record reaches the scene by (O14): one node that names the
    // record and stores nothing the record owns, so a change to the item reaches every door at once
    // (ADR 0149). The open frame/group menu's Add accessory row arms this tool (U262) and the card
    // that opens with it offers the records, so this command has no button of its own — the click on
    // the scene writes it, exactly as `panel.fill` is written by the click of the empty-space tool.
    Row {
        id: "catalogue.insert",
        label: Message::CmdInsertRecord,
        places: &[Place::Api],
        applies: Applies::Always,
        icon: None,
    },
    // The fitting door is the insertion card that commits it and the palette's default record:
    // one command, two surfaces that create the same instance from a fitting catalogue record
    // (U251). U262 removed the container context-menu row so fittings are created by their card,
    // palette or insertion path, while the container menu offers Add accessory through the generic
    // insertion tool instead.
    Row {
        id: "catalogue.fitting.create",
        label: Message::CmdCreateFitting,
        places: &[Place::Palette, Place::ToolCard],
        applies: Applies::Context(ActsOn::Container),
        icon: None,
    },
    // Detaching is the deliberate copy of one instance into the document (O13). Its gesture is
    // designed with insertion (O14), because a person can place an instance only from there; until
    // then a command line or the assistant is the door that reaches this id (ADR 0117, ADR 0149).
    Row {
        id: "catalogue.detach",
        label: Message::CmdDetach,
        places: &[Place::Api],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
    // Promoting an interior asset to a commodity relinks the scene's instances from the asset id to
    // the catalogue item (N45): a shell promotion writes the package and then dispatches this one
    // command, so the scene moves in one undo entry.
    Row {
        id: "catalogue.relink",
        label: Message::CmdRelinkAsset,
        places: &[Place::Api],
        applies: Applies::Context(ActsOn::Instance),
        icon: None,
    },
    // Find in tree is view state: it clears the tree filter, opens the ancestors and scrolls to the
    // selected row without writing a revision. The row is an atom because no command answers for it.
    Row {
        id: "view.tree.find",
        label: Message::FindInTree,
        places: &[Place::Header],
        applies: Applies::Context(ActsOn::Node),
        icon: None,
    },
];

/// The row a command id names, if the inventory knows it.
pub fn row(id: &str) -> Option<&'static Row> {
    ROWS.iter().find(|row| row.id == id)
}

/// The atom ids a row may be keyed by when the mechanism has no command (ADR 0118).
///
/// An atom is a mechanism two tools need — the snap resolver, the probe, the measure — and it gets
/// its own row here when its first surface lands (U98, U99). The gate accepts an atom id as a key
/// only because it is written down here, so a typo in a command id is still a failure.
pub const ATOMS: &[&str] = &[
    "sketch.measure.length",
    "probe.void",
    "view.tree.find",
    "snap.scene",
    "view.display.shadows",
    "view.display.decor_grid",
    "panel.material.pick",
    "contact.mate",
];

/// Every row that appears in `place`.
pub fn in_place(place: Place) -> impl Iterator<Item = &'static Row> {
    ROWS.iter().filter(move |row| row.has(place))
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::CommandRegistry;
    use std::collections::BTreeMap;
    use text::Lang;

    #[test]
    fn every_registered_command_has_one_row() {
        let registry = CommandRegistry::new();
        for spec in registry.specs() {
            let row = row(spec.id()).unwrap_or_else(|| panic!("`{}` has no inventory row", spec.id()));
            assert_eq!(row.label, spec.label(), "`{}` prints two different labels", spec.id());
        }
        // An atom row is the one exception to "a row is a command": it is declared in `ATOMS`
        // and the registry has no entry for it (ADR 0118, U98).
        assert_eq!(ROWS.len(), registry.specs().len() + ATOMS.len(), "the inventory has a row for something else");
        for atom in ATOMS {
            let row = row(atom).unwrap_or_else(|| panic!("the atom `{atom}` has no row"));
            assert!(!row.places.is_empty(), "the atom `{atom}` appears nowhere");
            assert!(
                registry.specs().iter().all(|spec| spec.id() != *atom),
                "`{atom}` is both an atom and a registered command"
            );
        }
    }

    #[test]
    fn no_row_appears_twice() {
        let mut seen = BTreeMap::new();
        for row in ROWS {
            assert!(seen.insert(row.id, row.places).is_none(), "`{}` has two rows", row.id);
        }
    }

    #[test]
    fn the_api_is_the_one_place_that_excludes_the_others() {
        for row in ROWS {
            assert!(!row.places.is_empty(), "`{}` appears nowhere", row.id);
            if row.has(Place::Api) {
                assert_eq!(row.places, &[Place::Api], "`{}` claims the API and a surface", row.id);
                assert!(!row.on_a_surface(), "`{}` is drawn and declared API-only", row.id);
            } else {
                assert!(row.on_a_surface(), "`{}` has a place list with no surface", row.id);
            }
        }
    }

    #[test]
    fn the_array_commands_are_drawn_by_the_tool_and_the_array_card() {
        // N49: the Array tool creates the object; its own card edits and converts it.
        let create = row("node.array.create").expect("node.array.create has a row");
        assert!(create.has(Place::Ribbon), "the ribbon cell arms the array tool");
        assert!(create.has(Place::ToolCard), "the tool card draws its counts and action");
        assert!(create.has(Place::Palette), "the palette reaches array creation");
        assert!(!create.has(Place::Card), "no node card draws array creation");
        assert!(create.icon.is_some(), "the cell names its artwork");
        for id in ["node.array.set", "node.array.convert_to_objects"] {
            let row = row(id).unwrap_or_else(|| panic!("`{id}` has a row"));
            assert!(row.has(Place::ToolCard), "`{id}` is drawn by the array tool card");
            assert!(row.has(Place::Card), "`{id}` is drawn by the array card");
            assert!(!row.has(Place::Api), "`{id}` is reachable from the card, not API-only");
        }
    }

    #[test]
    fn the_contact_commands_are_drawn_by_the_ribbon_and_the_shared_card() {
        // U214 kept the authoring tools on the ribbon; U216 gives every body card the shared Contact
        // planes panel, so the commands that panel runs are Card places and no longer API-only.
        for id in ["node.contact_plane.set", "node.contact_plane.clear", "node.contact.place", "node.contact.detach"] {
            let row = row(id).unwrap_or_else(|| panic!("`{id}` has no row"));
            assert!(row.has(Place::Ribbon), "`{id}` is drawn by the ribbon");
            assert!(!row.has(Place::Api), "`{id}` is no longer API-only");
            assert!(row.icon.is_some(), "`{id}` names its cell's artwork");
        }
        for id in ["node.contact_plane.add", "node.contact_plane.remove", "node.contact_plane.primary"] {
            let row = row(id).unwrap_or_else(|| panic!("`{id}` has no row"));
            assert!(row.has(Place::Card), "`{id}` is drawn by the shared Contact planes card");
            assert!(!row.has(Place::Api), "`{id}` is no longer API-only");
        }
        for id in ["node.contact.place", "node.contact.detach"] {
            let row = row(id).unwrap_or_else(|| panic!("`{id}` has no row"));
            assert!(row.has(Place::Card), "`{id}` is also drawn by the shared Contact planes card");
        }
    }

    #[test]
    fn one_drawing_is_shared_only_by_the_pair_this_test_names() {
        // ADR 0117: one icon file shared by two related actions is reported for review, not refused.
        // The tree has one such pair — the drill — because the cell that authors a line and the
        // button that applies the machining of authored lines are the same act (U131). A second
        // sharing is a new decision, and this test is where it is declared.
        let mut icons: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for row in ROWS {
            if let Some(icon) = row.icon {
                icons.entry(icon.uri()).or_default().push(row.id);
            }
        }
        let shared: BTreeMap<&str, Vec<&str>> = icons.into_iter().filter(|(_, rows)| rows.len() > 1).collect();
        let expected = BTreeMap::from([("bytes://icons/scene/drill.svg", vec!["drilling.create", "drilling.apply"])]);
        assert_eq!(shared, expected, "a drawing shared by commands the review has not named");
    }

    #[test]
    fn a_key_runs_one_id_and_prints_its_own_pair() {
        // The label is the row's spelling and the pair is what the shell consumes, so the two are
        // checked against each other: a key moved without its label is a key the Settings page lies
        // about (U96).
        let mut keys = BTreeMap::new();
        let mut ids = BTreeMap::new();
        let mut labels = BTreeMap::new();
        for binding in KEYS {
            let pair = format!("{:?}+{}", binding.chord, binding.key.name());
            assert!(keys.insert(pair.clone(), binding.id).is_none(), "`{pair}` runs two ids");
            assert!(ids.insert(binding.id, binding.label).is_none(), "`{}` has two keys", binding.id);
            assert!(labels.insert(binding.label, binding.id).is_none(), "`{}` prints twice", binding.label);
            assert_eq!(
                binding.label,
                format!("{}{}", binding.chord.prefix(), binding.key.name()),
                "`{}` prints a label its pair does not spell",
                binding.id
            );
        }
    }

    #[test]
    fn every_key_runs_something_the_interface_knows() {
        // A binding names a command, a shell action or a method of the ribbon map; a typo would be a
        // key that reads as bound and runs nothing.
        for binding in KEYS {
            assert!(
                words(binding.id).is_some(),
                "`{}` is bound to `{}`, which no row, action or method names",
                binding.label,
                binding.id
            );
        }
    }

    #[test]
    fn every_action_answers_to_a_key() {
        for action in ACTIONS {
            assert!(binding(action.id).is_some(), "`{}` is an action no key runs", action.id);
            assert!(row(action.id).is_none(), "`{}` is an action and a command", action.id);
        }
    }

    #[test]
    fn every_binding_prints_its_words_in_both_languages() {
        for binding in KEYS {
            let Some(words) = words(binding.id) else { continue };
            assert!(!words.text(Lang::En).trim().is_empty(), "`{}` has no English words", binding.label);
            assert!(!words.text(Lang::Ru).trim().is_empty(), "`{}` has no Russian words", binding.label);
        }
    }

    #[test]
    fn the_palette_runs_exactly_the_commands_it_builds_parameters_for() {
        // The ids `Palette::params_for` answers for — with parameters or with a sentence naming the
        // surface that owns the value (rename and the material slot). The table is the record of
        // that set, so a builder that grows or shrinks has to change the column with it (U94).
        let answered = in_place(Place::Palette).count();
        assert_eq!(answered, 24, "the palette row count moved");
        for row in in_place(Place::Palette) {
            assert!(!row.has(Place::Api), "`{}` is not reachable from the palette", row.id);
        }
    }

    #[test]
    fn every_row_prints_words_in_both_languages() {
        for row in ROWS {
            let english = row.label.text(Lang::En);
            let russian = row.label.text(Lang::Ru);
            assert!(!english.trim().is_empty(), "`{}` has no English label", row.id);
            assert!(!russian.trim().is_empty(), "`{}` has no Russian label", row.id);
        }
    }

    #[test]
    fn a_button_row_carries_drawn_art() {
        for row in ROWS.iter().filter(|row| row.draws_a_button()) {
            let icon = row.icon.expect("filtered to rows with art");
            assert!(icon.is_drawn(), "`{}` points at the placeholder `{}`", row.id, icon.uri());
        }
    }
}
