//! The viewport's five gestures, the axes their handles follow, and the key each one answers.
//!
//! The transform mode is view state: it belongs to the window rather than to a document, it is never
//! serialized and a change of mode writes no undo entry (ADR 0113). It is named here rather than in
//! the shell because three surfaces read it — the viewport cluster's band, the node menu the tree and
//! the viewport draw, and the Settings pages — and a value offered by two hand-written lists drifts
//! apart the moment either moves.
//!
//! The five are one band and five keys (U113): the mode answers its own row of the inventory's key
//! table, so the cell, the menu entry and the Settings row print one spelling and the shell consumes
//! the pair the table holds. Each free gesture has its measured pair on the shifted letter, because
//! the difference is the rule and not the tool (ADR 0147, X88).
//!
//! The band is the bottom cluster's, not the header's (U153): the hand that transforms is at the
//! model, and the header's right cluster has no room for five cells beside the mark, the file
//! actions and the tab row. A cell's face is its key, because a key is the one label that reads at
//! any width and in either language, and the gesture's words and its sentence are in the hover, in
//! the node menu and on the Settings page ([`TransformMode::cell`]).
//!
//! [`Orientation`] is the second value a hand chooses while transforming, and it is the same kind of
//! fact: view state, remembered by the workspace, drawn by the viewport's own row and reachable by a
//! key and by the node menu (U152, ADR 0280).
//!
//! Changes when: a gesture is added to or removed from the viewport, or a mode's words move.

use text::{Lang, Message};

use crate::icons;
use crate::inventory::{self, Binding};

/// Which frame the free handles and rings answer in.
///
/// The world's axes are the document's own frame: a turn is «90° about world Z» and a move lands on
/// the workspace's planes (ADR 0027). The piece's own axes are the frame its placement already
/// stores, so a cube turned 30° about Z draws its handles along its own faces and a drag along one
/// slides it along that face (U152, ADR 0280).
///
/// It governs the two free gestures. The object move and the object turn keep the document's world
/// axes, because `model::MoveRule` answers one distance per world axis slot; the picker is not drawn
/// for them, and ADR 0280 says why.
///
/// The value is window view state (ADR 0113) and the workspace remembers it between runs, so it is
/// serialized here rather than in the document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    /// The world's axes, which is what every gizmo drew before the switch existed.
    #[default]
    Global,
    /// The anchor node's own axes: the world rotation its placement composes to.
    Local,
}

impl Orientation {
    /// Both values, in the order the picker and the node menu list them.
    pub const ALL: [Self; 2] = [Self::Global, Self::Local];

    /// The words the picker's list and the menu entry print.
    pub const fn words(self) -> Message {
        match self {
            Self::Global => Message::AxesGlobal,
            Self::Local => Message::AxesLocal,
        }
    }

    /// The value's name in `lang`.
    pub const fn label(self, lang: Lang) -> &'static str {
        self.words().text(lang)
    }

    /// The sentence that says which axes the value draws the handles along.
    pub const fn hint_words(self) -> Message {
        match self {
            Self::Global => Message::AxesGlobalHint,
            Self::Local => Message::AxesLocalHint,
        }
    }

    /// That sentence in `lang`, which is what a hover shows.
    pub const fn hint(self, lang: Lang) -> &'static str {
        self.hint_words().text(lang)
    }

    /// The other value, which is what the key and a toggle switch to.
    pub const fn toggled(self) -> Self {
        match self {
            Self::Global => Self::Local,
            Self::Local => Self::Global,
        }
    }

    /// The inventory id the switch is filed under, and the id its key runs.
    pub const fn id(self) -> &'static str {
        inventory::ORIENTATION
    }

    /// The binding the key table files under the switch's id, if it is bound at all.
    pub fn binding(self) -> Option<&'static Binding> {
        inventory::binding(self.id())
    }

    /// The printed spelling of the key that switches it.
    pub fn key(self) -> Option<&'static str> {
        inventory::key_label(self.id())
    }
}

/// Which transform gesture the viewport offers, if any.
///
/// `Select` is the state a window opens in, so a person who only wants to look, pick and read is
/// never handed a handle they did not ask for (ADR 0113).
///
/// The two moves are two tools and not one tool that guesses (N22, ADR 0147): `Move` keeps the
/// pointer's own distance and applies no rule, and `Object` moves any body by the document's own
/// rules — the axes a furniture piece allows, the neighbours that stop it, and the workspace's
/// snapping (ADR 0165).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TransformMode {
    /// No transform: a click selects, shift adds, a double click enters a level.
    #[default]
    Select,
    /// Three world-axis arrows move the selection freely, with no rule and no snapping.
    Move,
    /// The arrows move a body by the document's own rules: a panel along its thickness, a floor-bound
    /// frame in its own plane, a solid body until its face meets a neighbour's, and every drag landing
    /// on the workspace's snaps (ADR 0165).
    Object,
    /// Three local-axis rings turn the selection about its origin.
    Rotate,
    /// The same rings, measured by the document: a turn stops where another body stops it, and the
    /// release is refused where it would put a body inside one (X88, ADR 0180).
    ObjectRotate,
}

impl TransformMode {
    /// Every mode, in the order the band and the menu list them.
    ///
    /// Each pair sits together: the free gesture first and its measured twin beside it, so a person
    /// who reaches for the shifted key of a mode finds it where the band drew it (U113, X88).
    pub const ALL: [Self; 5] = [Self::Select, Self::Move, Self::Object, Self::Rotate, Self::ObjectRotate];

    /// The inventory id the mode is filed under, and the id its key runs.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Select => inventory::TRANSFORM_SELECT,
            Self::Move => inventory::TRANSFORM_MOVE,
            Self::Object => inventory::TRANSFORM_OBJECT,
            Self::Rotate => inventory::TRANSFORM_ROTATE,
            Self::ObjectRotate => inventory::TRANSFORM_OBJECT_ROTATE,
        }
    }

    /// The words the band's cell, the menu entry and the Settings row print.
    pub const fn words(self) -> Message {
        match self {
            Self::Select => Message::Select,
            Self::Move => Message::Move,
            Self::Object => Message::Object,
            Self::Rotate => Message::Rotate,
            Self::ObjectRotate => Message::ObjectRotate,
        }
    }

    /// The mode's name in `lang`.
    pub const fn label(self, lang: Lang) -> &'static str {
        self.words().text(lang)
    }

    /// The words of the sentence that says which gesture the mode offers.
    ///
    /// Each of the five carries one, because two gestures side by side read as the same word: the
    /// difference between them is the rule, not the tool.
    pub const fn hint_words(self) -> Message {
        match self {
            Self::Select => Message::SelectHint,
            Self::Move => Message::MoveHint,
            Self::Object => Message::ObjectHint,
            Self::Rotate => Message::RotateHint,
            Self::ObjectRotate => Message::ObjectRotateHint,
        }
    }

    /// That sentence in `lang`, which is what a hover shows.
    pub const fn hint(self, lang: Lang) -> &'static str {
        self.hint_words().text(lang)
    }

    /// The icon the mode draws on its cell.
    ///
    /// The five are one band and one family, so every cell wears a glyph beside its key (U154): an
    /// arrow selects and a crosshair moves, a ring with its own head turns, and the two tools the
    /// document measures draw the body they act on beside a mark of their own — a straight arrow for
    /// the move and a ring for the turn (`assets/README.md`).
    pub const fn icon(self) -> icons::Icon {
        match self {
            Self::Select => icons::transform::SELECT,
            Self::Move => icons::transform::MOVE,
            Self::Object => icons::transform::OBJECT,
            Self::Rotate => icons::transform::ROTATE,
            Self::ObjectRotate => icons::transform::OBJECT_ROTATE,
        }
    }

    /// The binding the key table files under this mode's id.
    pub fn binding(self) -> Option<&'static Binding> {
        inventory::binding(self.id())
    }

    /// The printed spelling of the key that arms this mode.
    pub fn key(self) -> Option<&'static str> {
        inventory::key_label(self.id())
    }

    /// One cell of the bottom cluster's band: the mode's glyph, its key beside it.
    ///
    /// The key is the face and the words are in the hover, which is the opposite of the header band's
    /// rule (U115) and the reason the band could leave the header at all: a key reads at any width
    /// and in either language, while five words needed 290.5 points of the 300 the narrowest window
    /// allowed. The glyph stands beside the key rather than replacing it, because the key is what the
    /// cell teaches and the drawing is what makes the band readable before a hand has learned the
    /// five — the hover still keeps the sentence that tells the free gesture from its measured twin,
    /// because `Move` and `Object` are the same word for two different rules (ADR 0147, U153, U154).
    ///
    /// The accessible name is that same hint, because a screen reader reading `Shift+W` names a
    /// keymap and not a gesture.
    pub fn cell(self, ui: &mut egui::Ui, on: bool, lang: Lang) -> egui::Response {
        let hint = icons::tool_hint(self.hint(lang), self.key());
        let key = self.key().unwrap_or_default();
        let image = icons::icon_image(ui, self.icon(), icons::TOOL_ICON_POINT_SIZE);
        let button = match image {
            Some(image) => egui::Button::image_and_text(image, key),
            None => egui::Button::new(key),
        };
        let response = ui.add(button.selected(on));
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, hint.clone()));
        response.on_hover_text(hint)
    }
}

/// The mode a key press or a menu entry names, if `id` is one of the five.
///
/// A menu entry knows its mode, so this exists for the one direction a surface without the value
/// needs: the shell reads a key by id, and a test asks the table whether an id is a mode at all.
pub fn from_id(id: &str) -> Option<TransformMode> {
    TransformMode::ALL.into_iter().find(|mode| mode.id() == id)
}
#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn every_mode_carries_a_id_a_key_and_words_in_both_languages() {
        // The five are one band and five keys, so a mode with no id would be a cell that cannot be
        // bound and a mode with no key a cell that teaches nothing (U113).
        for mode in TransformMode::ALL {
            assert!(from_id(mode.id()) == Some(mode), "`{}` reads back as its mode", mode.id());
            let binding = mode.binding().expect("every mode is bound to a key");
            assert_eq!(binding.id, mode.id(), "a mode's key runs the mode's own id");
            assert_eq!(mode.key(), Some(binding.label), "the cell prints the table's spelling");
            for lang in [Lang::En, Lang::Ru] {
                assert!(!mode.label(lang).trim().is_empty(), "`{}` has no name", mode.id());
                assert!(!mode.hint(lang).trim().is_empty(), "`{}` has no hover sentence", mode.id());
            }
        }
    }

    #[test]
    fn the_axes_switch_carries_words_a_key_and_two_values() {
        // U152: the picker, the node menu and the Settings row print one spelling of one value, and
        // the key toggles it; a value with no words would be a cell nobody can read.
        for value in Orientation::ALL {
            assert_eq!(value.id(), inventory::ORIENTATION, "one id for the one switch");
            let binding = value.binding().expect("the switch is bound to a key");
            assert_eq!(binding.id, inventory::ORIENTATION, "the key runs the switch");
            assert_eq!(value.key(), Some(binding.label), "the hint prints the table's spelling");
            for lang in [Lang::En, Lang::Ru] {
                assert!(!value.label(lang).trim().is_empty(), "a value has a name");
                assert!(!value.hint(lang).trim().is_empty(), "and a hover sentence");
            }
        }
        assert_eq!(Orientation::default(), Orientation::Global, "a fresh workspace keeps the world's axes");
        assert_eq!(Orientation::Global.toggled(), Orientation::Local, "the toggle switches once");
        assert_eq!(Orientation::Local.toggled(), Orientation::Global, "and back");
        assert_ne!(Orientation::Global.label(Lang::En), Orientation::Local.label(Lang::En), "two names");
    }

    #[test]
    fn an_id_that_is_no_mode_is_no_mode() {
        assert!(from_id("node.delete").is_none());
        assert!(from_id("").is_none());
    }

    #[test]
    fn the_band_starts_in_select() {
        assert_eq!(TransformMode::default(), TransformMode::Select, "a window opens in Select (ADR 0113)");
        assert_eq!(TransformMode::ALL[0], TransformMode::Select, "and the band lists it first");
    }

    #[test]
    fn a_cell_wears_its_key_and_names_its_gesture() {
        // U153: the bottom bar's cell shows the mode's key, because a key is the one face that reads
        // at any width and in both languages, and the hover carries the sentence that tells the free
        // gesture from its measured twin. A cell whose face and hint disagreed would teach a person
        // a key that runs something else.
        for mode in TransformMode::ALL {
            for lang in [Lang::En, Lang::Ru] {
                let ctx = egui::Context::default();
                crate::theme::install(&ctx);
                ctx.enable_accesskit();
                crate::set_language(&ctx, lang);
                let output = ctx.run_ui(Default::default(), |ui| {
                    mode.cell(ui, true, lang);
                });
                let texts = painted_text(&output.shapes);
                let labels = named_controls(&output);
                output.drop_without_applying_deltas();
                let key = mode.key().expect("every mode is bound to a key");
                assert!(
                    texts.iter().any(|text| text == key),
                    "`{}` wears its key {key} in {lang:?}: {texts:?}",
                    mode.id()
                );
                let hint = icons::tool_hint(mode.hint(lang), mode.key());
                assert!(
                    labels.contains(&hint),
                    "`{}` is named by its gesture and its key in {lang:?}: {labels:?}",
                    mode.id()
                );
            }
        }
    }

    #[test]
    fn every_mode_draws_its_own_glyph_beside_its_key() {
        // U154: the five cells are one band and one value, so every cell wears a drawing and the
        // five drawings say five different gestures. A mode that pointed at a placeholder would
        // fall back to its key alone and leave the band half drawn, and two modes sharing a file
        // would be two gestures wearing one meaning.
        let mut seen = std::collections::HashSet::new();
        for mode in TransformMode::ALL {
            let icon = mode.icon();
            assert!(icon.is_drawn(), "`{}` points at the placeholder `{}`", mode.id(), icon.uri());
            assert_eq!(icon.theme(), icons::Theme::Transform, "the band draws one theme's artwork");
            assert!(seen.insert(icon.uri()), "`{}` shares its glyph with another mode", mode.id());
        }
        assert_eq!(seen.len(), TransformMode::ALL.len(), "five gestures own five glyphs");
        // The drawing reaches the cell: one raster per cell, drawn beside the key the cell prints.
        for mode in TransformMode::ALL {
            let ctx = egui::Context::default();
            crate::theme::install(&ctx);
            let output = ctx.run_ui(Default::default(), |ui| {
                mode.cell(ui, false, Lang::En);
            });
            let drawn: usize = output.shapes.iter().map(|clipped| glyphs(&clipped.shape)).sum();
            output.drop_without_applying_deltas();
            assert_eq!(drawn, 1, "`{}` draws one glyph beside its key", mode.id());
        }
    }

    /// The glyph rasters a frame stamped, wherever the painter nested them.
    ///
    /// An image reaches the painter two ways: `Painter::image` builds a mesh, and `egui`'s own
    /// `Image` paints a rectangle whose fill is a texture, which is what `Button::image_and_text`
    /// does. Both are one glyph, so a test counts both and reads no further.
    fn glyphs(shape: &egui::Shape) -> usize {
        match shape {
            egui::Shape::Mesh(_) => 1,
            egui::Shape::Rect(rect) if rect.brush.is_some() => 1,
            egui::Shape::Vec(shapes) => shapes.iter().map(glyphs).sum(),
            _ => 0,
        }
    }

    /// The text one frame painted, so a test reads what the person sees instead of what a widget holds.
    fn painted_text(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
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

    /// The accessible names one frame published, which is what a screen reader reads.
    fn named_controls(output: &egui::FullOutput) -> Vec<String> {
        output
            .platform_output
            .accesskit_update
            .as_ref()
            .map(|update| update.nodes.iter().filter_map(|(_, node)| node.label().map(str::to_owned)).collect())
            .unwrap_or_default()
    }
}
