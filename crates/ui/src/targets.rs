//! The runtime UI target registry (U245).
//!
//! Every visible surface, panel, tab, section, control, field, row and item registers one [`Target`]
//! while it draws, under a stable id, with the facts an agent needs to see and act on it: a human
//! label, its kind, the current value, whether it is enabled and visible, a tooltip and its drawn
//! rectangle. The registry is bounded and lives per frame in the egui context, so it is view state
//! only: no document, no revision and no undo entry ever comes from here.
//!
//! The shell clears it at the start of a frame, the surfaces register while they draw, and the
//! shell snapshots it at the end for `ui_inspect` and the generalized `ui_action` targets. The
//! identifiers are the contract: a target id is never reused for a different meaning.

use std::collections::BTreeMap;

use egui::{Context, Rect};

/// The most targets one frame may register; further registrations are ignored, so a runaway loop
/// cannot grow the snapshot without bound.
pub const MAX_TARGETS: usize = 512;

/// The longest label the registry keeps, in characters.
pub const MAX_LABEL_CHARS: usize = 160;
/// The longest value the registry keeps, in characters.
pub const MAX_VALUE_CHARS: usize = 240;
/// The longest tooltip the registry keeps, in characters.
pub const MAX_TOOLTIP_CHARS: usize = 400;
/// The longest id the registry accepts, in characters.
pub const MAX_ID_CHARS: usize = 120;
/// The longest inspect filter the wire accepts, in characters.
pub const MAX_FILTER_CHARS: usize = 128;
/// The largest page `ui_inspect` returns in one answer.
pub const MAX_INSPECT_LIMIT: usize = 200;
/// The default page `ui_inspect` returns when no limit is named.
pub const DEFAULT_INSPECT_LIMIT: usize = 100;

/// The stable ids that existing `UiRequest` variants now resolve through (U245).
pub mod ids {
    /// The header surface.
    pub const HEADER: &str = "ui.header";
    /// The viewport surface.
    pub const VIEWPORT: &str = "ui.viewport";
    /// The ribbon surface.
    pub const RIBBON: &str = "ui.ribbon";
    /// The scene tree panel.
    pub const PANEL_SCENE: &str = "ui.panel.scene";
    /// The inspector panel.
    pub const PANEL_INSPECTOR: &str = "ui.panel.inspector";
    /// The Materials window surface.
    pub const SURFACE_MATERIALS: &str = "ui.surface.materials";
    /// The Prototypes window surface (Q4).
    pub const SURFACE_PROTOTYPES: &str = "ui.surface.prototypes";
    /// The Render place surface.
    pub const SURFACE_RENDER: &str = "ui.surface.render";
    /// The Settings window surface.
    pub const SURFACE_SETTINGS: &str = "ui.surface.settings";
    /// The assistant panel surface.
    pub const SURFACE_ASSISTANT: &str = "ui.assistant";
    /// The assistant message field.
    pub const FIELD_ASSISTANT_INPUT: &str = "ui.assistant.field";
    /// The scene tree search field.
    pub const FIELD_TREE_FILTER: &str = "ui.panel.scene.filter";
    /// The header assistant toggle.
    pub const CONTROL_ASSISTANT_TOGGLE: &str = "ui.header.assistant";
    /// The assistant Stop button.
    pub const CONTROL_ASSISTANT_STOP: &str = "ui.assistant.stop";
    /// The tree Find in tree button.
    pub const CONTROL_FIND_IN_TREE: &str = "ui.panel.scene.find";
    /// The header Settings button.
    pub const CONTROL_SETTINGS: &str = "ui.header.settings";
    /// The header Home button.
    pub const CONTROL_HOME: &str = "ui.header.home";
    /// The header Save button.
    pub const CONTROL_SAVE: &str = "ui.header.save";
    /// The header Undo button.
    pub const CONTROL_UNDO: &str = "ui.header.undo";
    /// The header Redo button.
    pub const CONTROL_REDO: &str = "ui.header.redo";
    /// The header New scene button.
    pub const CONTROL_NEW_TAB: &str = "ui.header.new_tab";
    /// The header ribbon fold button.
    pub const CONTROL_RIBBON_FOLD: &str = "ui.header.ribbon_fold";
    /// The header hide panels button.
    pub const CONTROL_HIDE_PANELS: &str = "ui.header.hide_panels";
    /// The header collapse panels button.
    pub const CONTROL_COLLAPSE_PANELS: &str = "ui.header.collapse_panels";
    /// The selected material row/card in the Materials window.
    pub const MATERIAL_ROW: &str = "ui.materials.material";
    /// The home surface.
    pub const HOME: &str = "ui.surface.home";
    /// The command palette surface.
    pub const PALETTE: &str = "ui.surface.palette";
    /// The operation parameter card.
    pub const OPERATION_CARD: &str = "ui.operation_card";
    /// The catalogue material picker.
    pub const MATERIAL_PICKER: &str = "ui.material_picker";
    /// The banding picker.
    pub const BANDING_PICKER: &str = "ui.banding_picker";
    /// The fastener picker.
    pub const FASTENER_PICKER: &str = "ui.fastener_picker";
    /// The cutter picker.
    pub const CUTTER_PICKER: &str = "ui.cutter_picker";
    /// The product frame card.
    pub const PRODUCT_CARD: &str = "ui.product_card";
    /// The status bar.
    pub const STATUS_BAR: &str = "ui.status_bar";
    /// The header Check scene action (U249).
    pub const CONTROL_CHECK_SCENE: &str = "ui.header.check_scene";
    /// The Findings panel surface (U249).
    pub const SURFACE_FINDINGS: &str = "ui.findings";
    /// The Findings panel's Check scene button (U249).
    pub const CONTROL_FINDINGS_CHECK: &str = "ui.findings.check";
}

/// What sort of UI target a registered entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    /// A window, panel, place or other whole surface.
    Surface,
    /// A side panel or a docked panel.
    Panel,
    /// A tab of a tabbed surface.
    Tab,
    /// A collapsible section inside a surface.
    Section,
    /// A pressable control: button, cell, checkbox, toggle.
    Control,
    /// A text or numeric input field.
    Field,
    /// One row of a list, tree or table.
    Row,
    /// One item of a choice or a list.
    Item,
    /// A modal dialog or question.
    Dialog,
    /// A floating popover or menu.
    Popover,
}

impl TargetKind {
    /// The stable wire word.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Surface => "surface",
            Self::Panel => "panel",
            Self::Tab => "tab",
            Self::Section => "section",
            Self::Control => "control",
            Self::Field => "field",
            Self::Row => "row",
            Self::Item => "item",
            Self::Dialog => "dialog",
            Self::Popover => "popover",
        }
    }

    /// Reads a wire word, or `None` for a word this build does not know.
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "surface" => Some(Self::Surface),
            "panel" => Some(Self::Panel),
            "tab" => Some(Self::Tab),
            "section" => Some(Self::Section),
            "control" => Some(Self::Control),
            "field" => Some(Self::Field),
            "row" => Some(Self::Row),
            "item" => Some(Self::Item),
            "dialog" => Some(Self::Dialog),
            "popover" => Some(Self::Popover),
            _ => None,
        }
    }

    /// Every kind, in the registry's order.
    pub const ALL: [Self; 10] = [
        Self::Surface,
        Self::Panel,
        Self::Tab,
        Self::Section,
        Self::Control,
        Self::Field,
        Self::Row,
        Self::Item,
        Self::Dialog,
        Self::Popover,
    ];
}

/// One live UI target, as surfaces register it while they draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// The stable id an action names; never reused for a different meaning.
    pub id: String,
    /// The human label the surface prints.
    pub label: String,
    /// What sort of target it is.
    pub kind: TargetKind,
    /// The current value, if the target carries one.
    pub value: Option<String>,
    /// Whether the target can be acted on now.
    pub enabled: bool,
    /// Whether the target is drawn now.
    pub visible: bool,
    /// The hover/tooltip sentence, when the surface has one.
    pub tooltip: Option<String>,
    /// The rectangle the target drew this frame, in screen points.
    pub rect: Option<Rect>,
    /// The document command the control dispatches, when it is command-backed.
    ///
    /// A generalized `ui_action` never runs such a command itself: it refuses and names the id, so
    /// document changes keep going through the explicit `command_run` / `command_batch` contract.
    pub command: Option<String>,
}

impl Target {
    /// A new target with the required facts; optional facts start empty.
    pub fn new(id: impl Into<String>, label: impl Into<String>, kind: TargetKind) -> Self {
        Self {
            id: clip(id.into(), MAX_ID_CHARS),
            label: clip(label.into(), MAX_LABEL_CHARS),
            kind,
            value: None,
            enabled: true,
            visible: true,
            tooltip: None,
            rect: None,
            command: None,
        }
    }

    /// Sets the current value.
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(clip(value.into(), MAX_VALUE_CHARS));
        self
    }

    /// Sets the current optional value, skipping an empty string.
    pub fn maybe_value(mut self, value: Option<String>) -> Self {
        self.value = value.map(|value| clip(value, MAX_VALUE_CHARS));
        self
    }

    /// Sets whether the target is enabled.
    pub const fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Sets whether the target is visible.
    pub const fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Sets the hover sentence.
    pub fn tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(clip(tooltip.into(), MAX_TOOLTIP_CHARS));
        self
    }

    /// Sets the optional hover sentence.
    pub fn maybe_tooltip(mut self, tooltip: Option<String>) -> Self {
        self.tooltip = tooltip.map(|tooltip| clip(tooltip, MAX_TOOLTIP_CHARS));
        self
    }

    /// Sets the drawn rectangle.
    pub const fn rect(mut self, rect: Option<Rect>) -> Self {
        self.rect = rect;
        self
    }

    /// Marks the document command this control dispatches, when it is command-backed.
    pub fn command(mut self, command: impl Into<String>) -> Self {
        self.command = Some(clip(command.into(), MAX_ID_CHARS));
        self
    }
}

/// The registry one frame fills.
#[derive(Clone, Debug, Default)]
struct Board {
    entries: BTreeMap<String, Target>,
}

fn board_id() -> egui::Id {
    egui::Id::unique("z3l.ui.targets")
}

/// Cuts `text` to at most `limit` characters, appending an ellipsis when it was longer.
fn clip(text: String, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text;
    }
    let mut out: String = text.chars().take(limit.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Starts a new frame's registry, dropping the last frame's targets.
pub fn begin_frame(ctx: &Context) {
    ctx.data_mut(|data| {
        data.insert_temp(board_id(), Board::default());
    });
}

/// Registers one target in this frame's registry, replacing a target with the same id.
pub fn register(ctx: &Context, target: Target) {
    if target.id.is_empty() {
        return;
    }
    ctx.data_mut(|data| {
        let board = data.get_temp_mut_or_default::<Board>(board_id());
        if !board.entries.contains_key(&target.id) && board.entries.len() >= MAX_TARGETS {
            return;
        }
        board.entries.insert(target.id.clone(), target);
    });
}

/// Registers a target with a rectangle, the common case for a surface or a control.
pub fn register_at(ctx: &Context, id: &str, label: impl Into<String>, kind: TargetKind, rect: Rect) {
    register(ctx, Target::new(id, label, kind).rect(rect.is_positive().then_some(rect)));
}

/// Convenience: registers a control from its egui response's rectangle.
pub fn register_control(
    ctx: &Context,
    id: &str,
    label: impl Into<String>,
    enabled: bool,
    tooltip: Option<String>,
    response: &egui::Response,
) {
    register(
        ctx,
        Target::new(id, label, TargetKind::Control)
            .enabled(enabled)
            .maybe_tooltip(tooltip)
            .rect(response.rect.is_positive().then_some(response.rect)),
    );
}

/// Convenience: registers a field from its egui response's rectangle and current value.
pub fn register_field(
    ctx: &Context,
    id: &str,
    label: impl Into<String>,
    value: impl Into<String>,
    enabled: bool,
    tooltip: Option<String>,
    response: &egui::Response,
) {
    register(
        ctx,
        Target::new(id, label, TargetKind::Field)
            .value(value)
            .enabled(enabled)
            .maybe_tooltip(tooltip)
            .rect(response.rect.is_positive().then_some(response.rect)),
    );
}

/// Every target registered in this frame, in stable id order.
pub fn snapshot(ctx: &Context) -> Vec<Target> {
    ctx.data(|data| {
        data.get_temp::<Board>(board_id()).map(|board| board.entries.into_values().collect()).unwrap_or_default()
    })
}

/// Looks up one target registered in this frame.
pub fn find(ctx: &Context, id: &str) -> Option<Target> {
    ctx.data(|data| data.get_temp::<Board>(board_id()).and_then(|board| board.entries.get(id).cloned()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_registry_clears_per_frame_dedupes_and_bounds_itself() {
        let ctx = Context::default();
        begin_frame(&ctx);
        let rect = Rect::from_min_size(egui::pos2(1.0, 2.0), egui::vec2(30.0, 10.0));
        register(&ctx, Target::new("a", "First", TargetKind::Control).rect(Some(rect)));
        register(&ctx, Target::new("a", "Replaced", TargetKind::Control));
        assert_eq!(snapshot(&ctx).len(), 1, "one id is one target");
        assert_eq!(find(&ctx, "a").expect("registered").label, "Replaced");

        for n in 0..(MAX_TARGETS + 20) {
            register(&ctx, Target::new(format!("bulk.{n}"), "Bulk", TargetKind::Item));
        }
        assert_eq!(snapshot(&ctx).len(), MAX_TARGETS, "the registry is bounded");
        begin_frame(&ctx);
        assert!(snapshot(&ctx).is_empty(), "a new frame starts empty");
    }

    #[test]
    fn long_texts_are_clipped_and_kinds_round_trip() {
        let target = Target::new("x", "a".repeat(MAX_LABEL_CHARS + 10), TargetKind::Row)
            .value("v".repeat(MAX_VALUE_CHARS + 10))
            .tooltip("t".repeat(MAX_TOOLTIP_CHARS + 10));
        assert_eq!(target.label.chars().count(), MAX_LABEL_CHARS);
        assert!(target.label.ends_with('…'));
        assert_eq!(target.value.as_deref().map(|value| value.chars().count()), Some(MAX_VALUE_CHARS));
        assert_eq!(target.tooltip.as_deref().map(|text| text.chars().count()), Some(MAX_TOOLTIP_CHARS));
        for kind in TargetKind::ALL {
            assert_eq!(TargetKind::parse(kind.word()), Some(kind));
        }
        assert_eq!(TargetKind::parse("nonsense"), None);
    }
}
