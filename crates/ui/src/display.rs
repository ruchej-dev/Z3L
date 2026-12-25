//! Display choices that belong to the workspace, not to the document.
//!
//! These values describe how a viewport draws and which way it faces when it opens. The renderer
//! interprets them; this module only names them for the cluster and the settings window, so the two
//! surfaces cannot offer different words for one choice.

use crate::icons;
use text::{Lang, Message};

pub use scene::ShadingStyle;

/// The short face a style wears in the cluster's cell, beside its glyph.
///
/// The cell also has a list behind it, so its face is the word a maker reads at a glance and the full
/// name is the hover (U155).
pub const fn shading_caption(style: ShadingStyle, lang: Lang) -> &'static str {
    match style {
        ShadingStyle::ShadedWithEdges => Message::ShadingEdgesCaption,
        ShadingStyle::Shaded => Message::ShadingShadedCaption,
        ShadingStyle::Simple => Message::ShadingSimpleCaption,
        ShadingStyle::Wireframe => Message::ShadingWireCaption,
        ShadingStyle::ShadedWithHiddenEdges => Message::ShadingHiddenCaption,
        ShadingStyle::Translucent => Message::ShadingGhostCaption,
    }
    .text(lang)
}

/// The style's own name, as the message the table holds.
///
/// A list of styles is a list of messages with a tick, so the name is asked for as the message and not
/// only as the words: the list, the cell's hover and the settings page print one row of the table.
pub const fn shading_message(style: ShadingStyle) -> Message {
    match style {
        ShadingStyle::ShadedWithEdges => Message::ShadingShadedWithEdges,
        ShadingStyle::Shaded => Message::ShadingShaded,
        ShadingStyle::Simple => Message::ShadingSimple,
        ShadingStyle::Wireframe => Message::ShadingWireframe,
        ShadingStyle::ShadedWithHiddenEdges => Message::ShadingHiddenEdges,
        ShadingStyle::Translucent => Message::ShadingTranslucent,
    }
}

/// The full name, used as the tooltip and the accessible name.
pub const fn shading_label(style: ShadingStyle, lang: Lang) -> &'static str {
    shading_message(style).text(lang)
}

/// The icon asset that names the style once it is drawn.
pub const fn shading_icon(style: ShadingStyle) -> icons::Icon {
    match style {
        ShadingStyle::ShadedWithEdges => icons::view::SHADED_EDGES,
        ShadingStyle::Shaded => icons::view::SHADED,
        ShadingStyle::Simple => icons::view::SIMPLE,
        ShadingStyle::Wireframe => icons::view::WIREFRAME,
        ShadingStyle::ShadedWithHiddenEdges => icons::view::XRAY,
        ShadingStyle::Translucent => icons::view::TRANSLUCENT,
    }
}

/// A display strength as the frame reads it, from the workspace's whole percent.
///
/// One conversion for the grid, the form outlines and the ground shadow, so a hand-edited settings
/// file that skipped `sanitize` is clamped in one place and 55 % means the same thing everywhere.
pub fn display_strength(strength_percent: u32) -> f32 {
    strength_percent.min(crate::settings::MAX_DISPLAY_STRENGTH) as f32 / 100.0
}

/// The ground shadow one view draws with, from the workspace strength and the view's switch.
///
/// The strength is workspace data, the switch belongs to the view leaf (U107), and the colour comes
/// from the frame's own default: this is what a per-view spec carries.
pub fn contact_shadows(strength_percent: u32, visible: bool) -> scene::ContactShadows {
    scene::ContactShadows { visible, strength: display_strength(strength_percent), ..scene::ContactShadows::default() }
}

/// The floor plate's opacity as the frame reads it, from the workspace's whole percent.
/// Its own endpoints rather than [`display_strength`]'s: zero is a real answer for the plate — it and
/// its shadow are gone — while a zero strength means "draw nothing" for a pass that still exists
/// (U109).
pub fn floor_opacity(percent: u32) -> f32 {
    percent.clamp(crate::settings::MIN_FLOOR_OPACITY, crate::settings::MAX_FLOOR_OPACITY) as f32 / 100.0
}

/// The ink the tiling grid is drawn in: the frame's guide ink at the opacity the theme gives a guide
/// laid over the model (Y16).
///
/// The grid is a helper, not a selection and not a refusal, so it wears the guide amber every other
/// helper over the scene wears (ADR 0111) — and it is translucent, because the picture under it is
/// the thing the person is judging.
pub fn guide_ink(ink: [f32; 4]) -> [f32; 4] {
    [ink[0], ink[1], ink[2], crate::theme::DECOR_GRID_INK_ALPHA]
}

/// The preset a viewport opens with.
///
/// A preset only names an eye direction and, for the five standard views, the orthographic
/// projection. Applying one never moves the target or changes the distance, so choosing *Top*
/// never moves the model or changes its size. U42 wires the same presets to the split-view bar.
///
/// The standard directions follow the owner's eye convention: `Front` is the view from `+Y`
/// looking towards `-Y`, so screen right is `-X`; `Left` looks from `+X` to `-X`; `Right` looks from
/// `-X` to `+X`; `Top` looks down from `+Z`; `Bottom` looks up from `-Z`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpeningView {
    /// The familiar three-quarter view.
    #[default]
    Axonometric,
    /// Looking from `+Y` towards `-Y`.
    Front,
    /// Looking from `+X` towards `-X`.
    Left,
    /// Looking down from `+Z`.
    Top,
    /// Looking from `-X` towards `+X`.
    Right,
    /// Looking up from `-Z`.
    Bottom,
}

impl OpeningView {
    /// Every preset in the order the settings window lists them.
    pub const ALL: [Self; 6] = [Self::Axonometric, Self::Front, Self::Left, Self::Top, Self::Right, Self::Bottom];

    /// The user-visible name.
    pub const fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Axonometric => Message::Axonometric,
            Self::Front => Message::Front,
            Self::Left => Message::Left,
            Self::Top => Message::Top,
            Self::Right => Message::Right,
            Self::Bottom => Message::Bottom,
        }
        .text(lang)
    }

    /// The offset from the orbit target to the eye, in world millimetres.
    ///
    /// The shell turns this into its own vector type; keeping the preset as three plain numbers
    /// leaves this crate independent of the geometry crate. The axonometric direction is the one a
    /// fresh camera starts with.
    pub const fn direction(self) -> [f64; 3] {
        match self {
            Self::Axonometric => [0.393, 0.772, 0.500],
            Self::Front => [0.0, 1.0, 0.0],
            Self::Left => [1.0, 0.0, 0.0],
            Self::Top => [0.0, 0.0, 1.0],
            Self::Right => [-1.0, 0.0, 0.0],
            Self::Bottom => [0.0, 0.0, -1.0],
        }
    }

    /// Whether this is one of the five standard views rather than the axonometric default.
    ///
    /// A standard view is orthographic by default and a click on a world axis snap is the same
    /// kind of view; the axonometric view keeps the projection the camera already had.
    pub const fn is_standard(self) -> bool {
        !matches!(self, Self::Axonometric)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shadow_is_the_workspace_strength_under_the_views_own_switch() {
        // U107: one intensity for the whole workspace, one switch per view, and one conversion
        // between the two so the frame's fallback and a view's spec cannot disagree.
        let on = contact_shadows(55, true);
        let off = contact_shadows(55, false);
        assert!(on.visible && !off.visible, "the switch is the view's");
        assert!((on.strength - 0.55).abs() < 1.0e-6 && on.strength == off.strength, "the intensity is not");
        assert_eq!(display_strength(0), 0.0, "a zero display strength draws nothing");
        assert_eq!(display_strength(u32::MAX), 1.0, "a hand-edited percent is clamped");
        assert!(!contact_shadows(0, true).draws(), "a zero intensity draws nothing");
        assert_eq!(contact_shadows(u32::MAX, true).strength, 1.0, "a hand-edited strength is clamped");
        assert_eq!(floor_opacity(0), 0.0, "an empty floor is a percent too, not a fallback");
        assert_eq!(floor_opacity(40), 0.4, "forty percent is the plate a session asks for");
        assert_eq!(floor_opacity(u32::MAX), 1.0, "a hand-edited opacity is clamped to the solid floor");
    }

    #[test]
    fn every_preset_has_a_label_and_an_eye_direction() {
        assert_eq!(OpeningView::ALL.len(), 6, "the six views the owner names");
        let mut labels = Vec::new();
        for view in OpeningView::ALL {
            assert!(!view.label(Lang::En).is_empty(), "{view:?} has a name");
            assert!(!labels.contains(&view.label(Lang::En)), "{view:?} owns its name");
            labels.push(view.label(Lang::En));
            let [x, y, z] = view.direction();
            let length = (x * x + y * y + z * z).sqrt();
            // The axonometric direction is the three-quarter default, given to three decimals;
            // the standard views are exact axes.
            let tolerance = if view.is_standard() { 1.0e-9 } else { 1.0e-2 };
            assert!((length - 1.0).abs() < tolerance, "{view:?} names a unit direction: {length}");
        }
        assert_eq!(labels, ["Axonometric", "Front", "Left", "Top", "Right", "Bottom"]);
    }

    #[test]
    fn the_standard_views_follow_the_owner_eye_convention() {
        assert_eq!(OpeningView::Front.direction(), [0.0, 1.0, 0.0], "Front looks from +Y to -Y");
        assert_eq!(OpeningView::Left.direction(), [1.0, 0.0, 0.0], "Left looks from +X to -X");
        assert_eq!(OpeningView::Right.direction(), [-1.0, 0.0, 0.0], "Right looks from -X to +X");
        assert_eq!(OpeningView::Top.direction(), [0.0, 0.0, 1.0], "Top looks down from +Z");
        assert_eq!(OpeningView::Bottom.direction(), [0.0, 0.0, -1.0], "Bottom looks up from -Z");
        assert_eq!(OpeningView::Axonometric.direction(), [0.393, 0.772, 0.500]);
    }

    #[test]
    fn the_model_names_the_left_side_the_way_the_left_view_looks() {
        // U111: the side names live in the model and the eye convention in the presets. This is the
        // one place the two are compared, so the model cannot state a left the view disagrees with.
        assert_eq!(model::Side::Left.axis().to_array(), OpeningView::Left.direction());
        assert_eq!(model::Side::Front.axis().to_array(), OpeningView::Front.direction());
    }

    #[test]
    fn the_five_axis_views_are_standard_and_axonometric_is_not() {
        for view in OpeningView::ALL {
            assert_eq!(view.is_standard(), view != OpeningView::Axonometric);
        }
        assert_eq!(OpeningView::ALL.iter().filter(|view| view.is_standard()).count(), 5);
    }
}
