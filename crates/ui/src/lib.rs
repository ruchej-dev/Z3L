//! The egui shell: panels, widgets and input wiring.
//!
//! Thin by design: actions are dispatched to the engine as commands, and the UI never mutates the
//! document directly. This file is the crate's surface — the modules and the re-exports — while the
//! editor's view state and its per-mode operations live in `editor/`. Which node a viewport click
//! selects and where a creation tool lands are the rules of `target.rs`.

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod area;
mod array_card;
mod banding_picker;
mod box_tool;
mod camera_card;
mod catalogue;
mod class_picker;
mod command;
mod contact_card;
mod container_card;
mod contour_edit;
mod contour_grips;
mod cutaway_row;
mod cutter_picker;
mod decor_mapping;
mod dimension;
mod dimension_card;
pub mod display;
mod distance;
mod draw;
mod draw_fields;
mod draw_menu;
mod drilling;
mod drilling_card;
mod editor;
mod fasten_picker;
mod form;
pub mod guides;
pub mod home;
pub mod icons;
mod inspector_header;
mod instance_card;
pub mod inventory;
mod item_picker;
mod joints;
mod light_card;
mod machining;
mod material_picker;
mod material_slot;
pub mod material_window;
mod measure;
pub mod menu;
mod mesh_edit;
mod name_field;
mod node_actions;
mod object_card;
mod operation_card;
mod palette;
mod panel_card;
mod panel_points;
mod pivot_card;
mod placement_card;
mod plinth_row;
mod point_fields;
pub mod product_card;
mod properties_card;
pub mod prototype_window;
pub mod render_page;
mod scene_tree;
mod scrub;
mod section;
pub mod settings;
pub mod snap;
mod target;
pub mod targets;
pub mod theme;
pub mod tool_card;
pub mod toolbars;
pub mod transform;
pub mod ui_scale;
mod view_flags;
mod void;

pub use area::{Area, AreaRefusal};
pub use box_tool::{BoxBase, BoxDraft, BoxDraftError, MIN_BOX_HEIGHT_MM};
pub use camera_card::{CameraCard, CameraCardOutcome, CameraFocusRequest, ViewCameraRequest, ViewCameraState};
pub use catalogue::CatalogueEditor;
pub use contour_edit::{ContourDraft, ContourEdit, ContourTarget};
pub use contour_grips::{ContourGrip, GripNumber, GripValue};
pub use dimension::{
    DimensionAction, DimensionDraft, DimensionEvent, DimensionOrientation, DimensionTool, placement_for,
    resolve_orientation,
};
pub use distance::{DistanceFields, DistanceOutcome, DistanceRefusal, Distances, FieldPlacement, Side};
pub use draw::{DrawDraft, DrawDraftError, DrawIntent, DrawTool, DrawnNode};
pub use draw_fields::{PointRow, PointState, Reference, SketchAngle, XEnd, field_row, sketch_angle};
pub use draw_menu::{DraftMenu, DraftMenuChoice};
pub use drilling::{BoreDraft, BoreKind, DrillPlane, DrillingDraft, DrillingDraftError, EDGE_STEP, EDGE_STEP_LARGE};
pub use editor::{
    ArrayArm, BandRule, BandView, BooleanArm, ContactArm, ContactTarget, DuplicateCarry, Editor, FILL_CLASSES, FillArm,
    FillSpread, InsertArm, InsertPreview, InsertRefusal, InsertSurface, LoftArm, PanelBuild, PanelShape, SelectionBand,
    SweepArm,
};
pub use inventory::{ActsOn, Applies, NodeKind, Place, Row};
pub use measure::{Measure, MeasureClick, MeasureStage};
pub use mesh_edit::{MeshEdit, MeshElement};
pub use node_actions::{ContextMenu, MenuRequest, MenuSource, NodeAction, Subject};
pub use object_card::alias_label;
pub use palette::{Palette, PaletteContext, PaletteKey};
pub use panel_card::{CATEGORY_STRIP_WIDTH, PanelCategory};
pub use panel_points::{PanelPoints, PointsDraft, PointsDraftError, PointsFigure};
pub use point_fields::{CURSOR_CLEARANCE, FieldAction, FieldEdit, FieldLabel, FieldParam, FieldRow, FieldSet};
pub use scene_tree::{AssetAction, AssetPanel, Pick, TREE_SEARCH_ID};
pub use targets::{Target, TargetKind};
pub use text::{Counted, Lang, Message};
pub use tool_card::{
    ToolAction, ToolChoice, ToolCommit, ToolEdit, ToolOutcome, ToolParam, ToolPick, ToolRecordRow, ToolRow, ToolToggle,
    ToolView,
};
pub use toolbars::{RibbonView, RibbonViewAction};
pub use transform::{Orientation, TransformMode};
pub use view_flags::ViewFlags;
pub use void::{FreePlace, PointerPoint, Void, VoidRefusal, free_place, pointer_face, pointer_point};

/// The `egui` memory key the shell publishes the workspace language under.
///
/// The language is workspace settings, not document data: the shell writes it once per frame and
/// every surface reads it, so a new panel never has to thread a `Lang` through five signatures to
/// draw one caption. A test publishes its own language the same way.
const LANGUAGE_KEY: &str = "z3l.language";

/// Publishes the language every surface draws in.
pub fn set_language(ctx: &egui::Context, lang: Lang) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique(LANGUAGE_KEY), lang));
}

/// The language every surface draws in.
pub fn language(ctx: &egui::Context) -> Lang {
    ctx.data(|data| data.get_temp(egui::Id::unique(LANGUAGE_KEY))).unwrap_or_default()
}

/// The `egui` memory key the shell publishes the workspace icon-colour mode under.
const ICON_COLOR_KEY: &str = "z3l.icon_color";

/// Publishes how the icon pipeline colours a glyph.
///
/// The mode is workspace settings, not document data, so the shell writes it once per frame and the
/// rasteriser reads it, exactly like the language: a new icon surface never threads a mode through
/// its signature. Before the shell publishes one, [`settings::IconColor::Auto`] applies.
pub fn set_icon_color(ctx: &egui::Context, mode: settings::IconColor) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique(ICON_COLOR_KEY), mode));
}

/// How the icon pipeline colours a glyph.
pub fn icon_color(ctx: &egui::Context) -> settings::IconColor {
    ctx.data(|data| data.get_temp(egui::Id::unique(ICON_COLOR_KEY))).unwrap_or_default()
}

/// The sentence for `message` in the language of this context.
pub fn text(ctx: &egui::Context, message: Message) -> &'static str {
    message.text(language(ctx))
}

/// The interface's words for a refused length, so a raw `thiserror` sentence never reaches the
/// screen. The error itself stays English for logs and tests.
pub fn length_error(error: units::LengthParseError) -> Message {
    use units::LengthParseError as Error;
    match error {
        Error::Empty => Message::LengthErrorEmpty,
        Error::Invalid => Message::LengthErrorInvalid,
        Error::TooPrecise => Message::LengthErrorTooPrecise,
        Error::OutOfRange => Message::LengthErrorOutOfRange,
    }
}

/// The interface's words for a refused angle, for the same reason as [`length_error`].
pub fn degrees_error(error: units::DegreesParseError) -> Message {
    use units::DegreesParseError as Error;
    match error {
        Error::Empty => Message::DegreesErrorEmpty,
        Error::Invalid => Message::DegreesErrorInvalid,
        Error::TooPrecise => Message::DegreesErrorTooPrecise,
        Error::OutOfRange => Message::DegreesErrorOutOfRange,
    }
}

/// The interface's words for a refused expression, so a numeric field and the assistant
/// calculator print the same sentence in the same language.
pub fn expression_error(error: &units::expression::ExpressionError) -> Message {
    use units::expression::ExpressionError as Error;
    match error {
        Error::Invalid => Message::NumberInvalid,
        Error::DivideByZero => Message::NumberDivideByZero,
        Error::Overflow => Message::NumberOverflow,
        Error::NonFinite => Message::NumberNonFinite,
        Error::UnknownFunction(_) => Message::ExpressionUnknownFunction,
        Error::UnknownVariable(_) => Message::ExpressionUnknownVariable,
        Error::UnknownUnit(_) => Message::ExpressionUnknownUnit,
        Error::UnitMismatch => Message::ExpressionUnitMismatch,
        Error::Arguments => Message::ExpressionArguments,
        Error::TooLong => Message::ExpressionTooLong,
        Error::TooDeep => Message::ExpressionTooDeep,
        Error::TooMany => Message::ExpressionTooMany,
        Error::Domain => Message::ExpressionDomain,
        Error::AngleUnitRequired => Message::ExpressionAngleUnit,
    }
}
