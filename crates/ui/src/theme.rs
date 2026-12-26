//! One visual standard for the whole window: palette, spacing, rounding and type.
//!
//! The editor is a CAD surface, not a form: it is dark, dense and quiet, and the accent appears
//! only where there is an action, a selection or a result (`assets/icons/STYLE_GUIDE.md` §1, §5.2).
//! Everything the shell draws — the header, the ribbon, the panels and the viewport bar — takes its
//! colour and its rhythm from here instead of the `egui` defaults, so a side panel and the ribbon
//! share one grid.
//!
//! The theme is presentation only. It stores nothing in the document and holds no widget state; a
//! colour change is a rebuild of the [`egui::Style`], not a document revision.

use egui::{
    Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Visuals, style::WidgetVisuals, style::Widgets, vec2,
};
use scene::SceneColors;
use serde::{Deserialize, Serialize};
use text::Message;

/// The darkest chrome: the window frame around the panels.
pub const CHROME: Color32 = Color32::from_rgb(0x14, 0x17, 0x1b);

/// A raised surface: the header, the ribbon body and the panel headers.
pub const SURFACE: Color32 = Color32::from_rgb(0x1a, 0x1e, 0x24);

/// The panel background, a shade above [`SURFACE`] where content sits.
pub const PANEL: Color32 = Color32::from_rgb(0x22, 0x27, 0x2e);

/// A control's resting fill.
pub const CONTROL: Color32 = Color32::from_rgb(0x2a, 0x30, 0x37);

/// A hovered control: [`CONTROL`] one step towards [`TEXT`].
///
/// Hover, press, the hairline and the disabled ink are not palette data of their own: they are one
/// step away from a base token, so six ramps stay eleven values each instead of seventeen.
pub const CONTROL_HOVER: Color32 = mix(CONTROL, TEXT, 6);

/// A pressed control: [`CONTROL`] sunk towards [`CHROME`].
pub const CONTROL_ACTIVE: Color32 = mix(CONTROL, CHROME, 55);

/// The translucent fill of a floating cluster over the viewport: [`SURFACE`] at about 88 %.
///
/// A floating cluster sits over the drawn scene, so it has to keep the scene readable behind it
/// without losing the contrast of its own controls. The alpha is premultiplied, which is what
/// `egui` expects from a `Color32`.
pub const FLOATING: Color32 = Color32::from_rgba_premultiplied(0x1e, 0x21, 0x26, 224);

/// Primary text.
pub const TEXT: Color32 = Color32::from_rgb(0xd8, 0xdd, 0xe3);

/// Secondary text: hints, units, group captions.
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x8b, 0x94, 0x9f);

/// Text that cannot be acted on: [`TEXT_DIM`] folded into the panel it sits on.
pub const TEXT_DISABLED: Color32 = mix(TEXT_DIM, PANEL, 45);

/// A hairline between sections: [`CONTROL`] one step towards [`TEXT`].
pub const LINE: Color32 = mix(CONTROL, TEXT, 8);

/// The smallest contrast the accent may have against the surface it is drawn on.
pub const ACCENT_CONTRAST: f32 = 3.0;

/// The smallest [`delta_e`] the accent may have from any role ink of an icon.
///
/// Contrast says two colours differ in brightness; a hue can collide at a perfect contrast, which is
/// what happened to the P2 azure against the model blue and the P4 mint against the scene green.
/// The accent is chrome and an icon ink is meaning, so they stay a visible distance apart in every
/// preset and both variants (ADR 0125, `plan/notes/T8.md`).
pub const ACCENT_HUE_DISTANCE: f32 = 20.0;

/// The action accent: the armed tool, the active tab, the selection.
pub const ACCENT: Color32 = Color32::from_rgb(0xe0, 0xa2, 0x4a);

/// Accent as a background, once it has to carry text or an icon.
pub const ACCENT_FILL: Color32 = Color32::from_rgb(0x8a, 0x5a, 0x1f);

/// A destructive action's text, only while it can be taken.
pub const DANGER: Color32 = Color32::from_rgb(0xd9, 0x5c, 0x5c);

/// A warning text.
pub const WARN: Color32 = Color32::from_rgb(0xd8, 0xa4, 0x3c);

/// The reference ink a drafting dimension or note draws in over the scene.
///
/// The dark ink is the role table's `reference` literal; the light one is the paper ink, so the
/// annotation reads above both workspace variants without borrowing the material or selection ink.
pub fn drafting(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(0xe8, 0xd4, 0x4d) } else { Color32::from_rgb(0x7a, 0x6a, 0x00) }
}

/// One step of the spacing scale, in points.
pub const STEP: f32 = 4.0;

/// The height of the header row, in points.
pub const HEADER_HEIGHT: f32 = 36.0;

/// The height of one control in the header row, in points.
///
/// A text button (`File`) and an icon button (`Save`, `Undo`, `Home`) are two faces of one control, so
/// they share a height and take their width from what they carry: the header then reads as one row of
/// equal chips instead of a text button that sits a few points lower than its neighbours.
pub const HEADER_CONTROL_HEIGHT: f32 = 26.0;

/// The width of a header text button, in points, so `File` is not wider than `Save`.
pub const HEADER_TEXT_WIDTH: f32 = 52.0;

/// The height of a ribbon group's tool row, in points.
///
/// One icon cell: a [`RIBBON_ICON_POINT_SIZE`] glyph with the air it needs around it. The row carries
/// the glyph only — the tools are named by their hints and by U67's list, and the group's caption
/// sits in the band under the row — so it is short enough for the ribbon to float over the scene
/// without taking a usable strip of it (U68, `plan/notes/U71.md`). The v2 language draws finer
/// annotation lines and a wider footprint than v1, so the row grew with the glyph: 34 points hold
/// the 26-point glyph with four points of air above and below (ADR 0124).
pub const RIBBON_ROW_HEIGHT: f32 = 34.0;

/// The width of one ribbon cell, in points.
///
/// Every tool of every group takes the same cell, so a row is one pitch and a tool never sizes itself
/// from its name (ADR 0067, revised by ADR 0091): 38 points hold the 26-point glyph with six points
/// of air on each side. A tool with more than one method keeps this cell as its main face and adds
/// [`crate::icons::RIBBON_CARET_WIDTH`] points beside it for its list, so the glyph is never squeezed
/// (X36).
pub const RIBBON_CELL_WIDTH: f32 = 38.0;

/// The narrowest a ribbon tab may be, so a short name does not become a stamp.
pub const RIBBON_TAB_MIN_WIDTH: f32 = 64.0;

/// The height of the ribbon's tab row, in points.
pub const RIBBON_TAB_HEIGHT: f32 = 28.0;

/// The height of the caption band under a ribbon group, in points.
///
/// The band is the strip under the tool row and carries the 9.5 pt group name in capitals; at 16
/// points the capitals keep at least three points of air above and below, so the name touches
/// neither the tool row nor the closing rule (U75). It is type-derived, so it is not a multiple of
/// [`STEP`]: a caption is a line of small type, not a control.
pub const RIBBON_CAPTION_HEIGHT: f32 = 16.0;

/// The thickness of the hairline that closes a chrome surface, in points.
///
/// The ribbon draws one under its tab row and one under its caption band, which is what makes
/// [`super::toolbars::height`] the 29 and 80 points of the approved metrics.
pub const RIBBON_RULE: f32 = 1.0;

/// The rest width of a guide the program draws for the person, in points.
///
/// A guide is screen paint over the model — the bracket of a group or a product that is open, the
/// outline of a work plane — so its widths are a rule in points and never a world size: a guide that
/// grew with the zoom would read as geometry (ADR 0111). The work cursor is not a guide: it is the
/// pointer, and it draws its own fixed pair (ADR 0121).
pub const HELPER_STROKE: f32 = 1.5;

/// The width of a guide that crosses the whole viewport, in points.
///
/// A point, the weight of a hairline, because a line that spans the view is long enough to read at
/// the quietest weight; a heavier line covers the form it is there to help measure.
pub const HELPER_CROSSHAIR_STROKE: f32 = 1.0;

/// The width of the rubber band's outline, in points.
///
/// A point, like a crosshair: the band is a rectangle over the model, and its fill is what makes the
/// covered area read, so the stroke only has to close it.
pub const BAND_STROKE: f32 = 1.0;

/// One dash and the gap after it, in points, for a crossing band's outline.
///
/// The solid outline and the dashed one are how the two rules of a band differ before the release:
/// a window encloses and draws solid, a crossing band touches and draws dashed (ADR 0137).
pub const BAND_DASH: f32 = 4.0;
pub const BAND_GAP: f32 = 3.0;

/// The alpha of the band's fill, out of 255.
///
/// Low enough that a board under the band keeps its own colour and high enough that a rectangle over
/// an empty workspace still reads as covered.
const BAND_FILL_ALPHA: u8 = 26;

/// The width of the bracket of the level that is open, in points.
///
/// Half a point over [`HELPER_STROKE`]: opening a level is what decides what the next click does, so
/// the container that owns the viewport says so at a glance instead of at a squint.
pub const HELPER_OPEN_STROKE: f32 = 2.0;

/// The weight of one line of the tiling grid a decorated board can show, in points.
///
/// The grid is a guide over the model, like a work plane, so its weight is the guide's and not a
/// world size: the renderer turns these points into the viewport's own pixels, and a line that grew
/// with the zoom would read as geometry on the board (ADR 0111, Y16).
///
/// A point and a half, the contour weight: the guide has to be read *through* the picture it is laid
/// over, so it carries the line register the form edges use and not the annotation one.
pub const DECOR_GRID_STROKE: f32 = 1.5;

/// How much of the guide ink one line of the tiling grid lays over the board.
///
/// Below one, so the decor under it still reads: the grid says where the picture repeats and the
/// picture stays the thing being judged. At the weight above this is the opaquest guide the model
/// carries, and it still leaves two thirds of every board untouched (Y16).
pub const DECOR_GRID_INK_ALPHA: f32 = 0.65;

/// The dark half of the work cursor's double outline.
///
/// The pointer is not a guide over the model: it must be found on a white board, a dark board and
/// the translucent chrome alike, so it cannot take the theme's guide ink (ADR 0121). The pair is
/// fixed rather than themed, because the surface under it is the scene, not the window.
pub const CURSOR_DARK: Color32 = Color32::from_rgb(0x0c, 0x0d, 0x10);

/// The light half of the work cursor's double outline.
///
/// Exactly one of the two strokes reads on any background: the dark one on a light board, the light
/// one on a dark board, and both on a midtone or a shaded face.
pub const CURSOR_LIGHT: Color32 = Color32::WHITE;

/// The two inks of the work cursor, dark first (ADR 0121).
pub const fn cursor_inks() -> (Color32, Color32) {
    (CURSOR_DARK, CURSOR_LIGHT)
}

/// The radius of one dot of a reference line, in points.
///
/// A dot is a mark, not a stroke: it has to be found on a dark board at a glance without reading as
/// a line either. At 0.4 the light centre vanished in antialiasing and the dark rim left nothing on
/// the workspace, so the pair grew to a dot and a half across (ADR 0133).
pub const REFERENCE_DOT: f32 = 0.7;

/// The radius of the light half of a reference dot, in points.
///
/// The light dot sits inside the dark one, so the pair reads as one mark with a bright centre on a
/// dark board and a dark rim on a light one. It is over half of the dark dot, so the light half is
/// a visible centre rather than a speck (ADR 0133).
pub const REFERENCE_DOT_LIGHT: f32 = 0.38;

/// The distance between two dots of a reference line, in points.
///
/// A small step: the line has to read as a dotted direction, not as a dashed border, and the step
/// leaves a gap between dots rather than a continuous mark (ADR 0127, 0133).
pub const REFERENCE_SPACING: f32 = 4.0;

/// The two inks of a reference line, dark first.
///
/// The reference is painted over the scene rather than on the window, so it takes the pointer's
/// fixed pair (ADR 0121) instead of the themed guide amber: one stroke reads on a white board and
/// the other on a dark one, and no themed ink can promise that. It is the second, and last,
/// exception to ADR 0111's one guide ink (ADR 0127).
pub const fn reference_inks() -> (Color32, Color32) {
    cursor_inks()
}

/// The height of the viewport bar at the bottom of the window, in points.
pub const STATUS_HEIGHT: f32 = 28.0;

/// The height of a side panel's header row, in points.
///
/// One control tall, like a header chip, so the title and the fold chevron sit on the same line the
/// header uses for its own buttons.
pub const PANEL_HEADER_HEIGHT: f32 = 26.0;

/// The width of a collapsed side panel's strip, in points.
///
/// Wide enough for a 14 pt glyph over a turned title; the floating panel and its fold animation
/// both start and end here (U66).
pub const COLLAPSED_PANEL_WIDTH: f32 = 34.0;

/// The air between a floating cluster and the edge of the surface it floats over, in points.
pub const FLOATING_OFFSET: f32 = 12.0;

/// The rounding of a control, in pixels.
pub const RADIUS: u8 = 4;

/// The title of the window, and the word the header draws.
///
/// The product is named for a zero and three laws — `Local`, `Literal`, `Lasting` — and the whole
/// statement is in `docs/philosophy.md`. This constant is the only place the words live; the window
/// title, the header and the error sentences read it (ADR 0135).
pub const PRODUCT_NAME: &str = "Z3L";

/// One theme variant: every chrome and text colour the window draws with.
///
/// The palette is the source of truth for both variants. [`DARK`] holds the values the consts above
/// name, so a widget never has to know which variant is active: the accessors below read the
/// [`egui::Visuals`] that [`apply_with`] installed, and the same call site draws correctly in dark
/// and light mode. The accent is data, so the settings window can replace it without a second
/// palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// Whether this is a dark variant, as `egui` records it.
    pub dark: bool,
    /// The window frame behind the panels.
    pub chrome: Color32,
    /// The header, the ribbon body and the panel headers.
    pub surface: Color32,
    /// The panel background where content sits.
    pub panel: Color32,
    /// A control at rest, hovered and pressed.
    pub control: Color32,
    /// A hovered control.
    pub control_hover: Color32,
    /// A pressed control.
    pub control_active: Color32,
    /// A translucent cluster over the viewport.
    pub floating: Color32,
    /// Primary text.
    pub text: Color32,
    /// Secondary text: hints, units and group captions.
    pub text_dim: Color32,
    /// Text that cannot be acted on.
    pub text_disabled: Color32,
    /// A hairline between sections.
    pub line: Color32,
    /// The action accent.
    pub accent: Color32,
    /// The accent used as a filled background.
    pub accent_fill: Color32,
    /// A destructive action's text.
    pub danger: Color32,
    /// A warning text.
    pub warn: Color32,
}

impl Palette {
    /// The same palette with the user's accent.
    ///
    /// The override is one colour for both variants, so it is first pushed away from the surface
    /// until it reads on it (a bright pick stays as it is on slate and is folded dark for a light
    /// variant), then the filled accent is derived from the result, so a pale accent still carries
    /// the body text it holds.
    pub fn with_accent(self, accent: Color32) -> Self {
        let accent = self.readable(accent);
        let accent_fill = if self.dark { mix(accent, Color32::BLACK, 34) } else { mix(accent, self.panel, 75) };
        Self { accent, accent_fill, ..self }
    }

    /// `accent` moved away from this palette's surface until it has [`ACCENT_CONTRAST`].
    ///
    /// A pick that already reads is kept exactly as chosen; one that does not is folded towards
    /// white on a dark palette and towards black on a light one, in 5 % steps.
    fn readable(self, accent: Color32) -> Color32 {
        let away = if self.dark { Color32::WHITE } else { Color32::BLACK };
        (0..=20)
            .map(|step| mix(accent, away, step * 5))
            .find(|candidate| contrast_ratio(*candidate, self.surface) >= ACCENT_CONTRAST)
            .unwrap_or(away)
    }

    /// The ink of a guide: a bracket, a work plane, a crosshair the program draws.
    ///
    /// The guide is derived, not chosen, so one rule serves every preset and the scene can carry the
    /// same value as a constant (ADR 0111).
    pub fn helper(self) -> Color32 {
        helper_ink(self.warn, self.dark)
    }
}

/// The base tokens of one variant of one preset.
///
/// A ramp names only what a designer chooses; the hover, press, line and disabled tokens are mixed
/// from these, so a preset is eleven values per variant and a new token costs one field here and one
/// per ramp. `plan/notes/U71.md` holds the measured tables these ramps come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ramp {
    /// The window frame behind the panels.
    pub chrome: Color32,
    /// The header, the ribbon body and the panel headers.
    pub surface: Color32,
    /// The panel background where content sits.
    pub panel: Color32,
    /// A control at rest.
    pub control: Color32,
    /// A translucent cluster over the viewport, alpha included.
    pub floating: Color32,
    /// Primary text.
    pub text: Color32,
    /// Secondary text.
    pub text_dim: Color32,
    /// The action accent.
    pub accent: Color32,
    /// The accent used as a filled background.
    pub accent_fill: Color32,
    /// A destructive action's text.
    pub danger: Color32,
    /// A warning text.
    pub warn: Color32,
}

impl Ramp {
    /// The full palette this ramp paints for `dark`.
    pub const fn palette(self, dark: bool) -> Palette {
        let (hover, active, line, disabled) = if dark {
            (
                mix(self.control, self.text, 6),
                mix(self.control, self.chrome, 55),
                mix(self.control, self.text, 8),
                mix(self.text_dim, self.panel, 45),
            )
        } else {
            (
                mix(self.control, self.text, 5),
                mix(self.control, self.text, 10),
                mix(self.control, self.text, 12),
                mix(self.text_dim, self.panel, 30),
            )
        };
        Palette {
            dark,
            chrome: self.chrome,
            surface: self.surface,
            panel: self.panel,
            control: self.control,
            control_hover: hover,
            control_active: active,
            floating: self.floating,
            text: self.text,
            text_dim: self.text_dim,
            text_disabled: disabled,
            line,
            accent: self.accent,
            accent_fill: self.accent_fill,
            danger: self.danger,
            warn: self.warn,
        }
    }
}

/// P1 graphite·copper, dark: the values the consts above name.
const GRAPHITE_COPPER_DARK: Ramp = Ramp {
    chrome: CHROME,
    surface: SURFACE,
    panel: PANEL,
    control: CONTROL,
    floating: FLOATING,
    text: TEXT,
    text_dim: TEXT_DIM,
    accent: ACCENT,
    accent_fill: ACCENT_FILL,
    danger: DANGER,
    warn: WARN,
};

/// P1 graphite·copper, light: the same rhythm on paper.
const GRAPHITE_COPPER_LIGHT: Ramp = Ramp {
    chrome: Color32::from_rgb(0xe7, 0xe9, 0xec),
    surface: Color32::from_rgb(0xf0, 0xf2, 0xf4),
    panel: Color32::from_rgb(0xf7, 0xf8, 0xf9),
    control: Color32::from_rgb(0xe4, 0xe7, 0xeb),
    floating: Color32::from_rgba_premultiplied(0xd4, 0xd6, 0xd8, 224),
    text: Color32::from_rgb(0x23, 0x27, 0x2d),
    text_dim: Color32::from_rgb(0x5f, 0x6a, 0x75),
    accent: Color32::from_rgb(0xa6, 0x62, 0x0f),
    accent_fill: Color32::from_rgb(0xf0, 0xd3, 0xa8),
    danger: Color32::from_rgb(0xb2, 0x3b, 0x3b),
    warn: Color32::from_rgb(0x8a, 0x5a, 0x0f),
};

/// P2 ink·magenta, dark.
const INK_MAGENTA_DARK: Ramp = Ramp {
    chrome: Color32::from_rgb(0x10, 0x13, 0x19),
    surface: Color32::from_rgb(0x17, 0x1b, 0x22),
    panel: Color32::from_rgb(0x1e, 0x23, 0x2b),
    control: Color32::from_rgb(0x27, 0x2e, 0x38),
    floating: Color32::from_rgba_premultiplied(0x1a, 0x1f, 0x27, 224),
    text: Color32::from_rgb(0xd7, 0xde, 0xe8),
    text_dim: Color32::from_rgb(0x87, 0x92, 0xa1),
    accent: Color32::from_rgb(0xed, 0x45, 0xba),
    accent_fill: Color32::from_rgb(0xa6, 0x30, 0x82),
    danger: DANGER,
    warn: WARN,
};

/// P2 ink·magenta, light.
const INK_MAGENTA_LIGHT: Ramp = Ramp {
    chrome: Color32::from_rgb(0xe7, 0xed, 0xf4),
    surface: Color32::from_rgb(0xf0, 0xf4, 0xf9),
    panel: Color32::from_rgb(0xf7, 0xf9, 0xfc),
    control: Color32::from_rgb(0xe2, 0xe9, 0xf2),
    floating: Color32::from_rgba_premultiplied(0xd4, 0xd7, 0xda, 224),
    text: Color32::from_rgb(0x1d, 0x25, 0x30),
    text_dim: Color32::from_rgb(0x58, 0x65, 0x76),
    accent: Color32::from_rgb(0xd1, 0x10, 0x97),
    accent_fill: Color32::from_rgb(0xef, 0xca, 0xe8),
    danger: Color32::from_rgb(0xb2, 0x3b, 0x3b),
    warn: Color32::from_rgb(0x8a, 0x5a, 0x0f),
};

/// P4 slate·violet, dark.
const SLATE_VIOLET_DARK: Ramp = Ramp {
    chrome: Color32::from_rgb(0x11, 0x17, 0x15),
    surface: Color32::from_rgb(0x18, 0x20, 0x1d),
    panel: Color32::from_rgb(0x22, 0x2b, 0x27),
    control: Color32::from_rgb(0x2a, 0x35, 0x30),
    floating: Color32::from_rgba_premultiplied(0x1b, 0x24, 0x20, 224),
    text: Color32::from_rgb(0xd9, 0xe3, 0xdd),
    text_dim: Color32::from_rgb(0x8a, 0x9a, 0x92),
    accent: Color32::from_rgb(0xad, 0x61, 0xef),
    accent_fill: Color32::from_rgb(0x7d, 0x46, 0xac),
    danger: DANGER,
    warn: WARN,
};

/// P4 slate·violet, light.
const SLATE_VIOLET_LIGHT: Ramp = Ramp {
    chrome: Color32::from_rgb(0xe8, 0xee, 0xea),
    surface: Color32::from_rgb(0xf1, 0xf6, 0xf3),
    panel: Color32::from_rgb(0xf8, 0xfb, 0xf9),
    control: Color32::from_rgb(0xe3, 0xeb, 0xe7),
    floating: Color32::from_rgba_premultiplied(0xd5, 0xd9, 0xd7, 224),
    text: Color32::from_rgb(0x1e, 0x2a, 0x25),
    text_dim: Color32::from_rgb(0x57, 0x6b, 0x62),
    accent: Color32::from_rgb(0x87, 0x0f, 0xf0),
    accent_fill: Color32::from_rgb(0xe1, 0xcc, 0xf7),
    danger: Color32::from_rgb(0xb2, 0x3b, 0x3b),
    warn: Color32::from_rgb(0x8a, 0x5a, 0x0f),
};

/// The dark palette the editor opens with: P1 graphite·copper.
pub const DARK: Palette = GRAPHITE_COPPER_DARK.palette(true);

/// The light palette of the default preset: P1 graphite·copper on paper.
pub const LIGHT: Palette = GRAPHITE_COPPER_LIGHT.palette(false);

/// One of the three looks the owner approved (`plan/notes/U71.md`).
///
/// A preset is data, not a code path: each variant is a [`Ramp`], and every other colour of the
/// palette is mixed from it. The stored name is the settings file's, so renaming a variant is a
/// migration rather than a refactor; P3 was designed and is deliberately not shipped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreset {
    /// P1 graphite·copper: a warm action accent on neutral slate. The default.
    #[default]
    GraphiteCopper,
    /// P2 ink·magenta: a magenta action accent on ink.
    InkMagenta,
    /// P4 slate·violet: a violet action accent on a green-grey slate.
    SlateViolet,
}

impl ThemePreset {
    /// Every preset, in the order the Appearance page draws them.
    pub const ALL: [Self; 3] = [Self::GraphiteCopper, Self::InkMagenta, Self::SlateViolet];

    /// The user-visible name.
    pub const fn label(self) -> Message {
        match self {
            Self::GraphiteCopper => Message::PaletteGraphiteCopper,
            Self::InkMagenta => Message::PaletteInkMagenta,
            Self::SlateViolet => Message::PaletteSlateViolet,
        }
    }

    /// The name the settings file stores.
    pub const fn stored_name(self) -> &'static str {
        match self {
            Self::GraphiteCopper => "graphite_copper",
            Self::InkMagenta => "ink_magenta",
            Self::SlateViolet => "slate_violet",
        }
    }

    /// A name an earlier build stored for one of the presets, and what it means now.
    ///
    /// T8 moved the P2 and P4 accents so they stop reading as the model and scene icon inks, and a
    /// preset is named after its accent: `ink_azure` and `slate_mint` are the same two looks under
    /// their old names. The settings file is the user's, not the document's, so a name it already
    /// holds keeps loading and is rewritten to the current one on the next save (ADR 0125).
    const RENAMED: [(&'static str, Self); 2] = [("ink_azure", Self::InkMagenta), ("slate_mint", Self::SlateViolet)];

    /// The preset a stored name means, or `None` for a name this build does not know.
    pub fn from_stored_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|preset| preset.stored_name() == name)
            .or_else(|| Self::RENAMED.iter().find(|(old, _)| *old == name).map(|(_, preset)| *preset))
    }

    /// This preset's dark palette.
    pub const fn dark(self) -> Palette {
        match self {
            Self::GraphiteCopper => GRAPHITE_COPPER_DARK.palette(true),
            Self::InkMagenta => INK_MAGENTA_DARK.palette(true),
            Self::SlateViolet => SLATE_VIOLET_DARK.palette(true),
        }
    }

    /// This preset's light palette.
    pub const fn light(self) -> Palette {
        match self {
            Self::GraphiteCopper => GRAPHITE_COPPER_LIGHT.palette(false),
            Self::InkMagenta => INK_MAGENTA_LIGHT.palette(false),
            Self::SlateViolet => SLATE_VIOLET_LIGHT.palette(false),
        }
    }

    /// This preset's palette for `dark`.
    ///
    /// The flag is the same one `egui` stores on its [`Visuals`], so a caller that has the variant
    /// never has to name a [`Palette`] itself.
    pub const fn palette(self, dark: bool) -> Palette {
        if dark { self.dark() } else { self.light() }
    }
}

/// The primary text colour of the active theme.
pub fn text(ui: &egui::Ui) -> Color32 {
    ui.visuals().override_text_color.unwrap_or(DARK.text)
}

/// The secondary text colour of the active theme.
pub fn text_dim(ui: &egui::Ui) -> Color32 {
    ui.visuals().weak_text_color.unwrap_or(DARK.text_dim)
}

/// The raised surface fill of the active theme.
pub fn surface(ui: &egui::Ui) -> Color32 {
    ui.visuals().window_fill
}

/// The ribbon's own shade: the surface lifted one step toward the panel.
///
/// The approved presets give the ribbon a value of its own, and it sits one step above `surface` in
/// both variants (lighter on paper and on graphite). Deriving it keeps `Palette` at the tokens `egui`
/// can carry; a fifth colour would need a second store for no visible gain
/// (`plan/notes/U71.md`, `plan/notes/U68.md`).
pub fn ribbon(ui: &egui::Ui) -> Color32 {
    mix(surface(ui), panel(ui), 40)
}

/// The darker strip a ribbon group is captioned in: the list and the band under the tool row.
pub fn band(ui: &egui::Ui) -> Color32 {
    chrome(ui)
}

/// The fill of a ribbon group's caption band: the control tone one quiet step toward [`band`].
///
/// The chrome itself is the darkest surface of the window, and a strip of it under every group read
/// as a hole cut through the ribbon. Mixing the control tone a third of the way to the chrome keeps
/// the band below the buttons it captions without taking it out of the strip (U75).
pub fn caption_band(ui: &egui::Ui) -> Color32 {
    mix(control(ui), band(ui), 30)
}

/// The panel fill of the active theme.
pub fn panel(ui: &egui::Ui) -> Color32 {
    ui.visuals().panel_fill
}

/// The darkest chrome of the active theme.
pub fn chrome(ui: &egui::Ui) -> Color32 {
    ui.visuals().extreme_bg_color
}

/// A control's resting fill.
pub fn control(ui: &egui::Ui) -> Color32 {
    ui.visuals().widgets.inactive.bg_fill
}

/// A hovered control's fill.
pub fn control_hover(ui: &egui::Ui) -> Color32 {
    ui.visuals().widgets.hovered.bg_fill
}

/// A pressed control's fill.
pub fn control_active(ui: &egui::Ui) -> Color32 {
    ui.visuals().widgets.active.bg_fill
}

/// The fill of a row under the pointer in a floating popup.
///
/// A popup rests on the translucent [`floating`] surface, not on an opaque [`control`], so the
/// control's hover token is almost the same colour as the light popup and reads as no highlight at
/// all. This token steps off the popup surface on its own variant: on paper it lifts to the opaque
/// [`surface`]; in the dark it moves 13% of the way to [`text`], the largest step that still keeps
/// the accent tick at 3:1. Both keep body text at 4.5:1 or better, and `menu::show` pairs the fill
/// with an accent hairline so the row still reads over a bright model behind the translucent popup.
pub fn menu_hover(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode { mix(floating(ui), text(ui), 13) } else { surface(ui) }
}

/// The translucent fill of a floating cluster.
pub fn floating(ui: &egui::Ui) -> Color32 {
    ui.visuals().faint_bg_color
}

/// A hairline between sections.
pub fn line(ui: &egui::Ui) -> Color32 {
    ui.visuals().widgets.noninteractive.bg_stroke.color
}

/// The action accent.
pub fn accent(ui: &egui::Ui) -> Color32 {
    ui.visuals().hyperlink_color
}

/// The accent as a filled background.
pub fn accent_fill(ui: &egui::Ui) -> Color32 {
    ui.visuals().selection.bg_fill
}

/// The gap between two conversation blocks, in points (U247).
///
/// Eight to twelve points separate one speaker from the next; a four-point step let the framed
/// blocks read as one merged column, which is what the owner reported.
pub const CHAT_BLOCK_GAP: f32 = 10.0;

/// The fill of a person's chat message block (J41, U247).
pub fn chat_person_fill(ui: &egui::Ui) -> Color32 {
    mix(accent(ui), panel(ui), 24)
}

/// The edge of a person's chat message block (J41, U247).
pub fn chat_person_edge(ui: &egui::Ui) -> Color32 {
    accent(ui)
}

/// The fill of the assistant's answer block (J41, U247).
pub fn chat_agent_fill(ui: &egui::Ui) -> Color32 {
    mix(surface(ui), control(ui), 25)
}

/// The edge of the assistant's answer block (J41, U247).
pub fn chat_agent_edge(ui: &egui::Ui) -> Color32 {
    mix(line(ui), text_dim(ui), 35)
}

/// The quiet fill of a work/tool/note chat block (J41, U247).
pub fn chat_work_fill(ui: &egui::Ui) -> Color32 {
    mix(control(ui), panel(ui), 25)
}

/// The edge of a work/tool/note chat block (J41, U247).
pub fn chat_work_edge(ui: &egui::Ui) -> Color32 {
    mix(line(ui), panel(ui), 25)
}

/// The fill of the reasoning block inside a chat turn (J41, U247).
pub fn chat_reasoning_fill(ui: &egui::Ui) -> Color32 {
    mix(accent_fill(ui), panel(ui), 82)
}

/// The edge of the reasoning block inside a chat turn (U247).
pub fn chat_reasoning_edge(ui: &egui::Ui) -> Color32 {
    mix(accent(ui), line(ui), 35)
}

/// The background of the pinned chat input zone (U247).
pub fn chat_input_fill(ui: &egui::Ui) -> Color32 {
    mix(chrome(ui), panel(ui), 30)
}

/// The resting border of the pinned chat input zone (U247).
pub fn chat_input_edge(ui: &egui::Ui) -> Color32 {
    mix(line(ui), text_dim(ui), 55)
}

/// The focused border of the pinned chat input zone (U247).
pub fn chat_input_focus(ui: &egui::Ui) -> Color32 {
    accent(ui)
}

/// The placeholder ink inside the chat field, brighter than a secondary caption (U247).
pub fn chat_input_placeholder(ui: &egui::Ui) -> Color32 {
    mix(text_dim(ui), text(ui), 25)
}

/// The fill of a failed-backend chat block (J45), tinted toward the danger ink.
pub fn chat_error_fill(ui: &egui::Ui) -> Color32 {
    mix(surface(ui), danger(ui), 14)
}

/// A destructive action's text.
pub fn danger(ui: &egui::Ui) -> Color32 {
    ui.visuals().error_fg_color
}

/// A warning text.
pub fn warn(ui: &egui::Ui) -> Color32 {
    ui.visuals().warn_fg_color
}

/// The semantic X axis ink of a transform handle at rest, in the active variant.
///
/// The three axes keep red, green and blue so a maker reads the handle without a label; the
/// light variant deepens them so they hold contrast on paper (U263).
pub fn gizmo_x_ink(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(232, 80, 80) } else { Color32::from_rgb(178, 38, 38) }
}

/// The semantic Y axis ink of a transform handle at rest, in the active variant.
pub fn gizmo_y_ink(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(92, 204, 116) } else { Color32::from_rgb(28, 122, 54) }
}

/// The semantic Z axis ink of a transform handle at rest, in the active variant.
pub fn gizmo_z_ink(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(92, 140, 255) } else { Color32::from_rgb(32, 86, 190) }
}

/// The neutral rest ink of a centre or plane handle: a quiet value above the palette's dim ink.
pub fn gizmo_rest_ink(ui: &egui::Ui) -> Color32 {
    mix(text_dim(ui), text(ui), 35)
}

/// A handle under the pointer: its rest ink lifted toward the primary text ink.
///
/// The hue of the handle stays readable while the lift says the pointer owns it; the active ink
/// is the theme's action accent instead, so hover and drag are two distinct states (U263).
pub fn gizmo_hover_ink(ui: &egui::Ui, rest: Color32) -> Color32 {
    mix(rest, text(ui), 40)
}

/// The handle being dragged: the action accent of the active palette.
pub fn gizmo_active_ink(ui: &egui::Ui) -> Color32 {
    accent(ui)
}

/// The rest ink of an axis label beside its handle.
pub fn gizmo_label_ink(ui: &egui::Ui) -> Color32 {
    mix(text(ui), text_dim(ui), 20)
}

/// Another handle while one is dragged: the same ink faded so the active one owns the eye.
pub fn gizmo_muted_ink(ink: Color32) -> Color32 {
    at_opacity(ink, 38)
}

/// The ink of a guide the active theme draws: a bracket, a work plane, a crosshair.
///
/// A guide is the program's own help over the model, so it is one warm amber that never takes the
/// accent of an action, the danger of a refusal or the cyan of a selection (ADR 0111, U83). The
/// work cursor is the exception: it is a pointer, not a guide, and draws the fixed pair of
/// [`cursor_inks`] (ADR 0121).
pub fn helper(ui: &egui::Ui) -> Color32 {
    helper_ink(warn(ui), ui.visuals().dark_mode)
}

/// The two inks of the rubber band: the outline first, then the fill under it (ADR 0137).
///
/// The band is a selection gesture, so it wears the scene's selection cyan rather than the guide
/// amber: the objects the release takes are highlighted in that same ink, and one colour says the
/// band and its result are one thing. The fill is that ink at [`BAND_FILL_ALPHA`], so a board under
/// the band keeps its own colour instead of being painted over.
///
/// The pair is a function of the selection ink rather than of the palette, because the selected
/// furniture is drawn by the renderer, and a band in a themed ink would not match it (ADR 0111):
/// [`selection_band`] is the default cyan, and [`selection_band_ink`] is the workspace's own colour
/// once U196 lets the maker choose it.
pub fn selection_band() -> (Color32, Color32) {
    selection_band_ink(selection_ink())
}

/// The rubber band's outline and fill for the selection `ink`, whatever the workspace chose.
pub fn selection_band_ink(ink: Color32) -> (Color32, Color32) {
    (ink, Color32::from_rgba_unmultiplied(ink.r(), ink.g(), ink.b(), BAND_FILL_ALPHA))
}

/// The tint of a picture drawn as it is.
///
/// A picture — a render, a decor photograph — carries its own colours and its own values, so the ink
/// it is drawn with is no ink at all: the page that shows one must not tint it, and `Color32::WHITE`
/// is a colour literal that a feature module may not name (ADR 0063, `cargo xtask ui-rules`).
pub fn picture(_ui: &egui::Ui) -> Color32 {
    Color32::WHITE
}

/// The ink of a picked shape: the renderer's selection cyan, read as chrome ink.
///
/// The renderer draws a picked chain and tints a picked body with it, so the chrome half of the
/// same pick — the band dragging over the model, the outline widened over a chain — repeats this
/// value instead of choosing one (ADR 0111, 0137).
pub fn selection_ink() -> Color32 {
    scene_ink(scene::SELECTION_LINE_COLOR)
}

/// The ink of the base an armed boolean is born in: the frame the result replaces.
///
/// A boolean is armed on a base and takes every other picked shape as an operand, and the base is
/// usually dropped from the selection by the click that picks the operand — so the two roles cannot
/// both be drawn in the selection cyan (X99). The base takes the frame's own
/// [`SceneColors::boolean_base`], which the chrome repeats here for the scene tree's row, exactly
/// as [`selection_ink`] repeats the cyan; the hue is the one no role claims (cyan is a pick, amber
/// is a guide and the unselected path, red is a refusal, the grid axes are red and green).
///
/// [`BOOLEAN_BASE_CONTRAST`] is the floor it keeps on both workspaces, and it stays
/// [`ACCENT_HUE_DISTANCE`] away from the selection, the guide and the grip inks (ADR 0219).
pub fn boolean_base(ui: &egui::Ui) -> Color32 {
    let colors = scene_colors(ui.ctx().theme());
    scene_ink(colors.boolean_base)
}

/// The smallest contrast [`boolean_base`] may have against the workspace it is drawn on.
///
/// The 3:1 a meaningful graphic gets (WCAG 2.2 1.4.11): the base ring is the operand the result
/// replaces, so a base the person cannot see is the bug this ink exists to fix. Unlike
/// [`original`], this ink is a selection role rather than context, so it takes the full floor.
pub const BOOLEAN_BASE_CONTRAST: f32 = 3.0;

/// The ink of the shape an edit started from: the quiet half of a working copy's pair.
///
/// An edit over the model draws the shape it started from behind the shape it is making, and the
/// two must not come out as one colour (X97). This is the quiet half: the dim text ink folded
/// [`ORIGINAL_FADE`] percent into the workspace, so it is quieter than any text the window draws,
/// has no hue of its own and never competes with the working copy. [`ORIGINAL_CONTRAST`] is the
/// end that bounds it — it has to read on the light workspace, which is the aperture the pair is
/// measured through — and the rest of the separation is the caller's: this ink is drawn thin and
/// dashed, so the pair differs in weight and rhythm as well.
pub fn original(ui: &egui::Ui) -> Color32 {
    mix(text_dim(ui), workspace(ui.visuals().dark_mode), ORIGINAL_FADE)
}

/// The ink of a working copy: the loud half of the pair, the action accent lifted off the board.
///
/// It is the accent because the tool that armed the edit wears it, so the ribbon cell, the tool
/// card and the shape being changed are one colour. A chrome ink is measured on a panel, and this
/// one lies on a board of any colour, so it takes the lift [`helper`] takes: [`WORKING_LIFT`]
/// percent away from the workspace makes it read over a bright board and a dark one. It can still
/// land on a material of its own value, which is why the caller cases it in [`casing`].
pub fn working_copy(ui: &egui::Ui) -> Color32 {
    lifted(accent(ui), WORKING_LIFT, ui.visuals().dark_mode)
}

/// The casing under a loud overlay ink: the workspace's own colour.
///
/// A line drawn over the model can land on the colour it was lifted away from — a copper stroke on
/// a beech face is nearly one colour with the wood — so the caller draws this wider than the ink
/// and under it. The casing is the surface behind the model, so whichever of the ink and the
/// casing a material does not match is the one the eye finds; that is the rule the work cursor's
/// two-tone outline follows (ADR 0121, 0123).
pub fn casing(ui: &egui::Ui) -> Color32 {
    workspace(ui.visuals().dark_mode)
}

/// How far [`helper`] is lifted away from the warning amber, in percent.
///
/// A guide is not a warning and must not be read as one: lifted a quarter of the way off the
/// surface it has a value of its own — brighter than a warning on slate, deeper on paper — and it
/// keeps the warm hue that says the program drew it.
const HELPER_LIFT: u32 = 25;

/// How far [`working_copy`] is lifted away from the workspace, in percent.
///
/// A quarter, the same lift a guide takes: enough that the accent has a value of its own over the
/// board, and little enough that it is still the accent of the tool that armed the edit.
const WORKING_LIFT: u32 = 25;

/// How far [`original`] is folded into the workspace, in percent.
///
/// The quiet end of the pair. Farther from the workspace and the shape the edit started from
/// competes with the working copy; closer and it disappears on paper, which is the variant that
/// bounds it: at a third of the way in it still reads at 2.35:1 on the light workspace and 3.1:1
/// on slate (`plan/notes/X97.md`).
const ORIGINAL_FADE: u32 = 35;

/// The smallest contrast [`original`] may have with the workspace it is drawn on.
///
/// Under 3:1, because the shape an edit started from is context and not an action, and over 2:1,
/// because a context the person cannot see is a shape the edit silently replaced (WCAG 2.2 1.4.11
/// is the floor a meaningful graphic gets; this one is deliberately below it, X97).
pub const ORIGINAL_CONTRAST: f32 = 2.2;

/// The smallest relative-luminance distance the two inks of a working copy keep from each other.
///
/// Colour alone carries the roles apart — the quiet one is a neutral, the loud one is the accent —
/// and a value distance is the floor under that: an ink that is dimmer and an ink that is brighter
/// never read as one line, whatever the palette does with the hues.
pub const ORIGINAL_VALUE_GAP: f32 = 0.15;

/// `warn` lifted [`HELPER_LIFT`] percent away from the surface, which is the guide ink.
///
/// The lift follows the variant rather than the preset — white on a dark palette, black on a light
/// one, the direction [`Palette::readable`] pushes an accent — so the ink is the same in all three
/// presets and the scene can carry it as a constant (`SceneColors::helper`). A test pins the
/// contrast on the surface, the panel and the workspace of every variant.
fn helper_ink(warn: Color32, dark: bool) -> Color32 {
    lifted(warn, HELPER_LIFT, dark)
}

/// `ink` moved `percent` away from the surface it lies on: toward white on a dark variant and
/// toward black on a light one, the direction [`Palette::readable`] pushes an accent.
///
/// A chrome ink is measured against a panel it always sits on; an ink drawn over the model lies on
/// a board of any colour, so it is pushed off the workspace before it is used over one (ADR 0121).
fn lifted(ink: Color32, percent: u32, dark: bool) -> Color32 {
    mix(ink, if dark { Color32::WHITE } else { Color32::BLACK }, percent)
}

/// The workspace behind the scene of one variant, as an eight-bit ink.
///
/// An overlay lies on the board, not on a panel, so its inks are mixed against this value instead
/// of against the palette's surface (ADR 0111, 0121).
fn workspace(dark: bool) -> Color32 {
    scene_ink(if dark { SceneColors::DARK } else { SceneColors::LIGHT }.background)
}

/// A scene colour as the eight-bit ink the chrome compares it with, and as the overlay draws it.
///
/// A frame carries its non-material colours as gamma-space floats; the chrome paints eight-bit
/// `egui` ink, and the two must be one colour. The inverse of this conversion is
/// [`SceneColors`]'s own literals, written as eight-bit steps divided by 255 for the same reason.
pub fn scene_ink(color: [f32; 4]) -> Color32 {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(channel(color[0]), channel(color[1]), channel(color[2]))
}

/// Applies the dark Z3L visuals and spacing to `style`.
pub fn apply(style: &mut egui::Style) {
    apply_with(style, DARK);
}

/// Applies one palette and the shared spacing and type scale to `style`.
pub fn apply_with(style: &mut egui::Style, palette: Palette) {
    style.visuals = visuals(palette);
    style.spacing.item_spacing = vec2(STEP * 1.5, STEP);
    style.spacing.button_padding = vec2(STEP * 2.0, STEP);
    style.spacing.window_margin = egui::Margin::same(8);
    style.spacing.menu_margin = egui::Margin::same(6);
    style.spacing.indent = 14.0;
    style.spacing.interact_size = vec2(0.0, 24.0);
    style.spacing.icon_width = 14.0;
    style.spacing.icon_width_inner = 8.0;
    style.spacing.slider_width = 120.0;
    style.spacing.combo_width = 120.0;
    style.spacing.text_edit_width = 96.0;
    style.text_styles = text_styles();
    // A tooltip is read once and should not look like a panel.
    style.visuals.window_shadow =
        egui::epaint::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(120) };
    style.visuals.popup_shadow =
        egui::epaint::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(120) };
}

/// The type scale: dense enough for a ribbon, readable at 100 %.
fn text_styles() -> std::collections::BTreeMap<TextStyle, FontId> {
    use TextStyle::{Body, Button, Heading, Monospace, Small};
    [
        (Heading, FontId::new(13.0, FontFamily::Proportional)),
        (Body, FontId::new(12.0, FontFamily::Proportional)),
        (Button, FontId::new(12.0, FontFamily::Proportional)),
        (Small, FontId::new(10.5, FontFamily::Proportional)),
        (Monospace, FontId::new(12.0, FontFamily::Monospace)),
    ]
    .into_iter()
    .collect()
}

/// The palette as `egui` expects it: one widget visual per interaction state.
fn visuals(palette: Palette) -> Visuals {
    let mut visuals = if palette.dark { Visuals::dark() } else { Visuals::light() };
    visuals.dark_mode = palette.dark;
    visuals.panel_fill = palette.panel;
    visuals.window_fill = palette.surface;
    visuals.window_stroke = Stroke::new(1.0, palette.line);
    visuals.window_corner_radius = CornerRadius::same(RADIUS);
    visuals.menu_corner_radius = CornerRadius::same(RADIUS);
    visuals.faint_bg_color = palette.floating;
    visuals.extreme_bg_color = palette.chrome;
    visuals.code_bg_color = palette.chrome;
    visuals.override_text_color = Some(palette.text);
    visuals.weak_text_color = Some(palette.text_dim);
    visuals.hyperlink_color = palette.accent;
    visuals.warn_fg_color = palette.warn;
    visuals.error_fg_color = palette.danger;
    visuals.selection = egui::style::Selection { bg_fill: palette.accent_fill, stroke: Stroke::new(1.0, palette.text) };
    // A dense editor draws its own separators; the default indent vline doubles them.
    visuals.indent_has_left_vline = false;
    visuals.striped = false;
    visuals.slider_trailing_fill = true;
    visuals.text_cursor = egui::style::TextCursorStyle { stroke: Stroke::new(1.0, palette.text), ..Default::default() };
    visuals.widgets = widgets(palette);
    visuals
}

/// The five widget states every control shares.
fn widgets(palette: Palette) -> Widgets {
    Widgets {
        noninteractive: WidgetVisuals {
            bg_fill: palette.panel,
            weak_bg_fill: palette.panel,
            bg_stroke: Stroke::new(1.0, palette.line),
            corner_radius: CornerRadius::same(RADIUS),
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
        inactive: WidgetVisuals {
            bg_fill: palette.control,
            weak_bg_fill: palette.control,
            bg_stroke: Stroke::NONE,
            corner_radius: CornerRadius::same(RADIUS),
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
        hovered: WidgetVisuals {
            bg_fill: palette.control_hover,
            weak_bg_fill: palette.control_hover,
            bg_stroke: Stroke::new(1.0, palette.line),
            corner_radius: CornerRadius::same(RADIUS),
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
        active: WidgetVisuals {
            bg_fill: palette.control_active,
            weak_bg_fill: palette.control_active,
            bg_stroke: Stroke::new(1.0, palette.accent),
            corner_radius: CornerRadius::same(RADIUS),
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
        open: WidgetVisuals {
            bg_fill: palette.control_active,
            weak_bg_fill: palette.control_active,
            bg_stroke: Stroke::new(1.0, palette.line),
            corner_radius: CornerRadius::same(RADIUS),
            fg_stroke: Stroke::new(1.0, palette.text),
            expansion: 0.0,
        },
    }
}

/// Installs the dark theme on `ctx` for both variants and returns nothing a caller must keep.
///
/// `egui` keeps a dark and a light style; the application installs both so a later theme switch
/// never finds half a window on the default colours. [`install_with`] is the settings-aware entry
/// point; this one keeps the pre-U41 behaviour for tests and the first frame.
pub fn install(ctx: &egui::Context) {
    ctx.all_styles_mut(apply);
}

/// Installs both variants of `preset` and the theme preference on `ctx`.
///
/// The active variant is `egui`'s business: it keeps the two styles apart and swaps them when the
/// preference changes, so the settings window only has to call this once per change. `accent` is the
/// user's override, or `None` to let each variant draw the accent its ramp names; an override is one
/// colour for both variants, so [`Palette::with_accent`] keeps it readable on each surface.
pub fn install_with(
    ctx: &egui::Context,
    preference: egui::ThemePreference,
    preset: ThemePreset,
    accent: Option<[u8; 3]>,
) {
    let (mut dark, mut light) = (preset.dark(), preset.light());
    if let Some(accent) = accent {
        let accent = Color32::from_rgb(accent[0], accent[1], accent[2]);
        dark = dark.with_accent(accent);
        light = light.with_accent(accent);
    }
    ctx.style_mut_of(egui::Theme::Dark, |style| apply_with(style, dark));
    ctx.style_mut_of(egui::Theme::Light, |style| apply_with(style, light));
    ctx.set_theme(preference);
}

/// The viewport colours of the active variant, for the `wgpu` frame.
///
/// The viewport is not an `egui` surface, so it cannot read the chrome palette at draw time; this is
/// the one bridge from the active [`egui::Theme`] to the scene's non-material colours. The shell
/// reads it once per frame, so a preference switch, including *System* following the OS, reaches the
/// background, the grid and the unlit ink on the next frame (X8).
///
/// The palette's `dark` flag is the same bit `egui` switches on, so the two can never disagree about
/// which variant is active.
pub fn scene_colors(theme: egui::Theme) -> SceneColors {
    match theme {
        egui::Theme::Dark => SceneColors::DARK,
        egui::Theme::Light => SceneColors::LIGHT,
    }
}

/// The fill alpha of a muted contact plane in the viewport.
pub const CONTACT_PLANE_FILL_ALPHA: f32 = 0.14;

/// The outline and normal-arrow alpha of a muted contact plane in the viewport.
pub const CONTACT_PLANE_STROKE_ALPHA: f32 = 0.52;

/// The fill alpha of the selected, hovered or active contact plane in the viewport.
pub const CONTACT_PLANE_ACTIVE_FILL_ALPHA: f32 = 0.28;

/// The outline and normal-arrow alpha of the selected, hovered or active contact plane.
pub const CONTACT_PLANE_ACTIVE_STROKE_ALPHA: f32 = 0.90;

/// The fill alpha of the chosen source contact plane of an explicit mate.
pub const CONTACT_PLANE_SOURCE_FILL_ALPHA: f32 = 0.18;

/// The outline and normal-arrow alpha of the chosen source contact plane of an explicit mate.
pub const CONTACT_PLANE_SOURCE_STROKE_ALPHA: f32 = 0.84;

/// The outline and normal-arrow alpha of another mate candidate.
pub const CONTACT_PLANE_CANDIDATE_STROKE_ALPHA: f32 = 0.68;

/// The role a contact plane reads in the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactPlaneRole {
    /// An ordinary plane of the selected body.
    Muted,
    /// The selected, hovered or active target plane.
    Active,
    /// The source plane of a mate (U217).
    Source,
    /// Another valid mate candidate, drawn as a quiet outline (U217).
    Candidate,
}

/// The ink of a contact plane in the viewport, in gamma-space RGB with alpha.
///
/// A plane is quiet geometry over the model: ordinary planes take the secondary text ink at a low
/// alpha, the active target takes the action accent, the source plane of a mate takes the selection
/// ink, and another candidate keeps a quiet outline (U216, U217). The colours are read from the
/// active chrome palette so both variants and all three presets stay one system; the frame carries
/// gamma floats because it is scene data, not `egui` paint.
pub fn contact_plane_role_ink(ctx: &egui::Context, role: ContactPlaneRole, fill: bool) -> [f32; 4] {
    let style = ctx.style_of(ctx.theme());
    let visuals = &style.visuals;
    let dim = visuals.weak_text_color.unwrap_or(if visuals.dark_mode { DARK.text_dim } else { LIGHT.text_dim });
    let (ink, alpha) = match (role, fill) {
        (ContactPlaneRole::Active, true) => (visuals.hyperlink_color, CONTACT_PLANE_ACTIVE_FILL_ALPHA),
        (ContactPlaneRole::Active, false) => (visuals.hyperlink_color, CONTACT_PLANE_ACTIVE_STROKE_ALPHA),
        (ContactPlaneRole::Source, true) => (visuals.selection.stroke.color, CONTACT_PLANE_SOURCE_FILL_ALPHA),
        (ContactPlaneRole::Source, false) => (visuals.selection.stroke.color, CONTACT_PLANE_SOURCE_STROKE_ALPHA),
        (ContactPlaneRole::Candidate, true) => (dim, CONTACT_PLANE_FILL_ALPHA * 0.5),
        (ContactPlaneRole::Candidate, false) => (dim, CONTACT_PLANE_CANDIDATE_STROKE_ALPHA),
        (ContactPlaneRole::Muted, true) => (dim, CONTACT_PLANE_FILL_ALPHA),
        (ContactPlaneRole::Muted, false) => (dim, CONTACT_PLANE_STROKE_ALPHA),
    };
    [f32::from(ink.r()) / 255.0, f32::from(ink.g()) / 255.0, f32::from(ink.b()) / 255.0, alpha]
}

/// The ink of a contact plane in the viewport, in gamma-space RGB with alpha.
pub fn contact_plane_ink(ctx: &egui::Context, active: bool, fill: bool) -> [f32; 4] {
    let role = if active { ContactPlaneRole::Active } else { ContactPlaneRole::Muted };
    contact_plane_role_ink(ctx, role, fill)
}

/// `a` moved `percent` of the way to `b`, channel by channel.
///
/// Integer arithmetic on purpose: a ramp is a constant, so a palette must never depend on the
/// rounding of a float at start-up, and `percent` above 100 is the same as 100.
pub const fn mix(a: Color32, b: Color32, percent: u32) -> Color32 {
    Color32::from_rgb(
        mix_channel(a.r(), b.r(), percent),
        mix_channel(a.g(), b.g(), percent),
        mix_channel(a.b(), b.b(), percent),
    )
}

/// One channel of [`mix`], rounded to the nearest step.
const fn mix_channel(a: u8, b: u8, percent: u32) -> u8 {
    let percent = if percent > 100 { 100 } else { percent };
    ((a as u32 * (100 - percent) + b as u32 * percent + 50) / 100) as u8
}

/// An opaque `fill` drawn at `percent` opacity.
///
/// `Color32` is premultiplied, so the alpha alone is scaled and the colour is rebuilt: a translucent
/// surface is the same colour with a smaller alpha, not a darker one. The input has to be opaque —
/// every chrome surface is.
/// The neutral veil a modal lays over the window.
///
/// It is black at about 63 %, the same in both variants: the veil dims what is behind it, it is not
/// a palette entry, so it has no light-theme value of its own (U80).
pub fn scrim() -> Color32 {
    Color32::from_black_alpha(160)
}

pub fn at_opacity(fill: Color32, percent: u32) -> Color32 {
    let alpha = (u16::from(fill.a()) * u16::from(percent.min(100) as u8) / 100) as u8;
    Color32::from_rgba_unmultiplied(fill.r(), fill.g(), fill.b(), alpha)
}

/// The WCAG contrast ratio between two opaque colours, from 1 (equal) to 21.
pub fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let (first, second) = (relative_luminance(a), relative_luminance(b));
    let (bright, dark) = if first > second { (first, second) } else { (second, first) };
    (bright + 0.05) / (dark + 0.05)
}

/// The relative luminance of an opaque colour, as WCAG defines it.
pub fn relative_luminance(color: Color32) -> f32 {
    0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
}

/// The CIE76 colour difference between two opaque colours: a distance in CIELAB from 0 to about 100.
///
/// Two colours with the same brightness can be far apart (a mint and a green at 1.9) or close (a
/// cyan and a blue at 7), so [`contrast_ratio`] cannot answer whether a hue collision exists. The
/// distance is the plain Euclidean one CIE76 defines, which is enough for a floor of 20 and does
/// not pull a colour-appearance model into the tree (ADR 0125).
pub fn delta_e(a: Color32, b: Color32) -> f32 {
    let (first, second) = (lab(a), lab(b));
    let (dl, da, db) = (first.0 - second.0, first.1 - second.1, first.2 - second.2);
    (dl * dl + da * da + db * db).sqrt()
}

/// The CIELAB coordinates of an opaque colour under the D65 white point.
fn lab(color: Color32) -> (f32, f32, f32) {
    let (r, g, b) = (linear(color.r()), linear(color.g()), linear(color.b()));
    let x = 0.4124 * r + 0.3576 * g + 0.1805 * b;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = 0.0193 * r + 0.1192 * g + 0.9505 * b;
    let curve = |value: f32| if value > 0.008_856 { value.cbrt() } else { 7.787 * value + 16.0 / 116.0 };
    let (fx, fy, fz) = (curve(x / 0.950_47), curve(y), curve(z / 1.088_83));
    (116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz))
}

/// One sRGB channel, undoing the transfer curve.
fn linear(channel: u8) -> f32 {
    let channel = f32::from(channel) / 255.0;
    if channel <= 0.04045 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) }
}

/// A frame for one chrome surface: the fill and the hairline that closes it.
pub fn surface_frame(fill: Color32) -> egui::Frame {
    egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(6, 2))
}

/// A vertical hairline that separates two meaning groups, with breathing room on both sides.
///
/// `ui.separator()` inside a horizontal row stretches to the row and takes the widget stroke; a
/// chrome divider is shorter and quieter, so the header and the ribbon draw this one.
pub fn divider(ui: &mut egui::Ui) {
    divider_of_height(ui, 16.0);
}

/// A divider `height` points tall, for a row taller than the header's.
///
/// The ribbon's groups are separated by a line that runs the whole body — the tool row and the
/// caption band under it — because a line that stops halfway reads as a stray tick rather than as a
/// boundary between two groups.
pub fn divider_of_height(ui: &mut egui::Ui, height: f32) {
    ui.add_space(STEP);
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, height), egui::Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, line(ui)));
    ui.add_space(STEP);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    /// The spread of a colour's channels: how far it is from grey.
    fn spread(color: Color32) -> i32 {
        let (r, g, b) = (i32::from(color.r()), i32::from(color.g()), i32::from(color.b()));
        r.max(g).max(b) - r.min(g).min(b)
    }

    /// Every preset and variant, with the name a failure has to print.
    fn every_palette() -> Vec<(String, Palette)> {
        let mut palettes = Vec::new();
        for preset in ThemePreset::ALL {
            palettes.push((format!("{preset:?} dark"), preset.dark()));
            palettes.push((format!("{preset:?} light"), preset.light()));
        }
        palettes
    }

    #[test]
    fn every_palette_keeps_its_text_readable() {
        for (name, palette) in every_palette() {
            let ratio = |a: Color32, b: Color32| contrast_ratio(a, b);
            for (ink, fill, least, what) in [
                (palette.text, palette.panel, 4.5, "body text on a panel"),
                (palette.text, palette.surface, 4.5, "body text on a header"),
                (palette.text, palette.control, 4.5, "body text on a control"),
                (palette.text, palette.accent_fill, 3.0, "body text on the filled accent"),
                (palette.text_dim, palette.panel, 3.0, "dim text on a panel"),
                (palette.text_dim, palette.surface, 3.0, "dim text on a header"),
                (palette.accent, palette.surface, ACCENT_CONTRAST, "the accent on a header"),
                (palette.accent, palette.panel, ACCENT_CONTRAST, "the accent on a panel"),
                (palette.danger, palette.panel, 3.0, "a destructive label"),
                (palette.warn, palette.panel, 3.0, "a warning label"),
            ] {
                let measured = ratio(ink, fill);
                assert!(measured >= least, "{name}: {what} is {measured:.2}:1, under {least}:1");
            }
            // Disabled ink is quieter than dim ink, measured against the surface both sit on.
            assert!(
                ratio(palette.text_disabled, palette.panel) < ratio(palette.text_dim, palette.panel),
                "{name}: disabled text has to read as quieter than dim text"
            );
            // A hover and a press are visible against the control they replace.
            assert_ne!(palette.control_hover, palette.control, "{name}: hovering changes nothing");
            assert!(
                relative_luminance(palette.control_active) < relative_luminance(palette.control),
                "{name}: a pressed control sinks into the panel"
            );
            assert_ne!(palette.line, palette.panel, "{name}: a hairline has to be visible on a panel");
        }
    }

    /// The guide ink a frame of `preset` in one variant draws, read through the accessor.
    ///
    /// The accessor reads the installed [`egui::Visuals`], so this is the path a bracket takes: a
    /// palette-derived ink that a fallback to [`DARK`] would quietly break in the light variant.
    fn helper_ink_of(preset: ThemePreset, dark: bool) -> Color32 {
        let ctx = egui::Context::default();
        let preference = if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light };
        install_with(&ctx, preference, preset, None);
        let mut ink = Color32::TRANSPARENT;
        let output = ctx.run_ui(Default::default(), |ui| ink = helper(ui));
        output.drop_without_applying_deltas();
        ink
    }

    /// The inks of a working copy, read through the accessors of one frame of `preset` in one
    /// variant: the shape the edit started from, the working copy, the grip ink and the casing.
    fn overlay_inks_of(preset: ThemePreset, dark: bool) -> (Color32, Color32, Color32, Color32) {
        let ctx = egui::Context::default();
        let preference = if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light };
        install_with(&ctx, preference, preset, None);
        let mut inks = (Color32::TRANSPARENT, Color32::TRANSPARENT, Color32::TRANSPARENT, Color32::TRANSPARENT);
        let output = ctx.run_ui(Default::default(), |ui| inks = (original(ui), working_copy(ui), text(ui), casing(ui)));
        output.drop_without_applying_deltas();
        inks
    }

    #[test]
    fn the_base_ink_reads_on_every_workspace_and_is_never_the_selection() {
        // X99: the ink that says "this is the frame the result is born in" has to be found on both
        // workspaces and never read as the cyan a picked shape is drawn in, as the amber a guide
        // is, or as the path ink — so the value is measured, not chosen, for every preset.
        for preset in ThemePreset::ALL {
            for dark in [true, false] {
                let name = format!("{preset:?} {}", if dark { "dark" } else { "light" });
                let palette = preset.palette(dark);
                let colors = if dark { SceneColors::DARK } else { SceneColors::LIGHT };
                let ink = base_ink_of(preset, dark);
                assert_eq!(ink, scene_ink(colors.boolean_base), "{name}: the accessor draws the frame's own ink");

                // The base ring lies on the workspace, and the tree row prints its name on a panel.
                for (fill, what, least) in [
                    (scene_ink(colors.background), "the workspace", BOOLEAN_BASE_CONTRAST),
                    (palette.panel, "a panel", 4.5),
                    (palette.surface, "the header", 4.5),
                ] {
                    let ratio = contrast_ratio(ink, fill);
                    assert!(ratio >= least, "{name}: the base ink is {ratio:.2}:1 on {what}, under {least}:1");
                }

                // One role, one ink: apart from the selection, the guide ink and the two materials
                // the selected rings are drawn over.
                for (other, what) in [
                    (selection_ink(), "the selection ink"),
                    (scene_ink(colors.helper), "the guide ink"),
                    (scene_ink(colors.line_ink), "the unselected path ink"),
                    (scene_ink([0.62, 0.42, 0.22, 1.0]), "the beech face"),
                ] {
                    let distance = delta_e(ink, other);
                    assert!(
                        distance >= ACCENT_HUE_DISTANCE,
                        "{name}: the base ink is {distance:.0} from {what}, under {ACCENT_HUE_DISTANCE}"
                    );
                }
                // It is an accent of its own rather than a neutral or a grey.
                assert!(spread(ink) >= 90, "{name}: the base ink has to read as a colour the program chose");
            }
        }
    }

    /// The base ink of one frame of `preset` in one variant, read through the accessor.
    fn base_ink_of(preset: ThemePreset, dark: bool) -> Color32 {
        let ctx = egui::Context::default();
        let preference = if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light };
        install_with(&ctx, preference, preset, None);
        let mut ink = Color32::TRANSPARENT;
        let output = ctx.run_ui(Default::default(), |ui| ink = boolean_base(ui));
        output.drop_without_applying_deltas();
        ink
    }

    #[test]
    fn a_working_copy_is_two_inks_on_every_palette() {
        // X97: the shape an edit started from and the working copy were a near-white grey and a
        // pale blue — two high values a hue apart, so the change could not be read at a glance.
        // The pair is now one rule: a quiet neutral folded into the workspace and a loud accent
        // lifted off it, with weight and dash carrying the rest.
        for preset in ThemePreset::ALL {
            for dark in [true, false] {
                let name = format!("{preset:?} {}", if dark { "dark" } else { "light" });
                let (quiet, loud, grip, casing) = overlay_inks_of(preset, dark);
                let colors = if dark { SceneColors::DARK } else { SceneColors::LIGHT };
                let board = scene_ink(colors.background);

                // The two ends of the rule: the quiet one has to read on the workspace without
                // competing with it, and the loud one keeps the accent's own floor.
                let dim = contrast_ratio(quiet, board);
                assert!(
                    dim >= ORIGINAL_CONTRAST,
                    "{name}: the shape an edit started from is {dim:.2}:1 on its workspace, under \
                     {ORIGINAL_CONTRAST}:1"
                );
                let bright = contrast_ratio(loud, board);
                assert!(
                    bright >= ACCENT_CONTRAST,
                    "{name}: the working copy is {bright:.2}:1 on its workspace, under {ACCENT_CONTRAST}:1"
                );
                assert!(bright > dim, "{name}: the working copy has to be the loud one");

                // The pair is two inks and not one, in value and in colour.
                let gap = (relative_luminance(quiet) - relative_luminance(loud)).abs();
                assert!(
                    gap >= ORIGINAL_VALUE_GAP,
                    "{name}: the pair is {gap:.2} apart in value, under {ORIGINAL_VALUE_GAP}"
                );
                let distance = delta_e(quiet, loud);
                assert!(
                    distance >= ACCENT_HUE_DISTANCE,
                    "{name}: the pair is {distance:.0} apart, under {ACCENT_HUE_DISTANCE}"
                );
                // The quiet one has no tint of its own: a quarter of the colour the loud one
                // carries is the whole of it, so the roles are not two shades of one hue.
                assert!(
                    spread(quiet) * 4 < spread(loud),
                    "{name}: the shape an edit started from has to read as a neutral, not as a tint"
                );

                // Apart from the handle the pointer takes and from the renderer's selection ink.
                for (other, what) in
                    [(grip, "the grip ink"), (scene_ink(scene::SELECTION_LINE_COLOR), "the selection ink")]
                {
                    for (ink, which) in [(quiet, "the shape an edit started from"), (loud, "the working copy")] {
                        let distance = delta_e(ink, other);
                        assert!(
                            distance >= ACCENT_HUE_DISTANCE,
                            "{name}: {which} is {distance:.0} from {what}, under {ACCENT_HUE_DISTANCE}"
                        );
                    }
                }

                // The casing is the surface behind the model, so a material that matches the ink
                // is bounded by the other half of the pair (ADR 0121, 0123).
                assert_eq!(casing, board, "{name}: the casing is the workspace's own ink");
            }
        }
    }

    #[test]
    fn a_guide_reads_on_every_preset_and_never_as_an_action() {
        for preset in ThemePreset::ALL {
            for dark in [true, false] {
                let name = format!("{preset:?} {}", if dark { "dark" } else { "light" });
                let palette = preset.palette(dark);
                let ink = palette.helper();
                let colors = if dark { SceneColors::DARK } else { SceneColors::LIGHT };
                assert_eq!(ink, helper_ink_of(preset, dark), "{name}: the accessor draws the ink the ramp derives");
                assert_eq!(ink, scene_ink(colors.helper), "{name}: the scene carries the same ink (ADR 0111)");
                // One ink that reads on the chrome and on the workspace, at the weight of a guide.
                for (fill, what) in [
                    (palette.surface, "the header"),
                    (palette.panel, "a panel"),
                    (scene_ink(colors.background), "the workspace"),
                ] {
                    let ratio = contrast_ratio(ink, fill);
                    assert!(ratio >= 3.0, "{name}: the guide ink is {ratio:.2}:1 on {what}, under 3:1");
                }
                // A guide is not an action, a refusal or a selection.
                for (other, what) in [
                    (palette.accent, "the action accent"),
                    (palette.accent_fill, "the filled accent"),
                    (palette.danger, "the danger ink"),
                    (scene_ink(scene::SELECTION_LINE_COLOR), "the selection ink"),
                ] {
                    assert_ne!(ink, other, "{name}: a guide is never {what}");
                }
                assert!(ink.r() > ink.g() && ink.g() > ink.b(), "{name}: a guide is a warm amber, not a tint");
                assert!(spread(ink) >= 90, "{name}: a guide has to read as a colour the program chose");
            }
        }
    }

    #[test]
    fn a_reference_pair_reads_on_every_surface_and_stays_quiet() {
        let (dark, light) = reference_inks();
        assert_ne!(dark, light, "the pair is two inks, not one");
        for preset in ThemePreset::ALL {
            for dark_variant in [true, false] {
                let name = format!("{preset:?} {}", if dark_variant { "dark" } else { "light" });
                let palette = preset.palette(dark_variant);
                let colors = if dark_variant { SceneColors::DARK } else { SceneColors::LIGHT };
                for (fill, what) in [
                    (palette.surface, "the header"),
                    (palette.panel, "a panel"),
                    (scene_ink(colors.background), "the workspace"),
                ] {
                    // Exactly one stroke has to read: the dark one on a light board, the light one
                    // on a dark board, and either on a midtone (ADR 0121, 0127).
                    let best = contrast_ratio(dark, fill).max(contrast_ratio(light, fill));
                    assert!(best >= 3.0, "{name}: neither reference ink reads on {what}: {best:.2}:1");
                }
            }
        }
        // The light dot sits inside the dark one and is over half of it, so the bright centre is
        // visible; the dot's diameter is under a guide stroke, so the reference is still quieter than
        // the bracket the program draws (ADR 0133).
        const { assert!(REFERENCE_DOT_LIGHT < REFERENCE_DOT) };
        const { assert!(REFERENCE_DOT * 0.5 < REFERENCE_DOT_LIGHT) };
        const { assert!(REFERENCE_DOT * 2.0 < HELPER_STROKE) };
        const { assert!(REFERENCE_SPACING > REFERENCE_DOT * 2.0) };
    }

    #[test]
    fn gizmo_inks_read_and_hover_differs_from_active_in_both_variants() {
        // U263: the free-move handles keep their semantic axis inks on both workspaces, while
        // hover (lifted rest ink) and the dragged state (the action accent) are two distinct inks.
        for preset in ThemePreset::ALL {
            for dark in [true, false] {
                let name = format!("{preset:?} {}", if dark { "dark" } else { "light" });
                let ctx = egui::Context::default();
                let preference = if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light };
                install_with(&ctx, preference, preset, None);
                let mut inks = [Color32::TRANSPARENT; 8];
                let output = ctx.run_ui(Default::default(), |ui| {
                    let rest = gizmo_rest_ink(ui);
                    inks = [
                        gizmo_x_ink(ui),
                        gizmo_y_ink(ui),
                        gizmo_z_ink(ui),
                        rest,
                        gizmo_hover_ink(ui, rest),
                        gizmo_active_ink(ui),
                        gizmo_label_ink(ui),
                        gizmo_muted_ink(rest),
                    ];
                });
                output.drop_without_applying_deltas();
                let [x, y, z, rest, hover, active, label, muted] = inks;
                assert_ne!(x, y, "{name}: X and Y axes share an ink");
                assert_ne!(y, z, "{name}: Y and Z axes share an ink");
                assert_ne!(x, z, "{name}: X and Z axes share an ink");
                assert_ne!(rest, hover, "{name}: hovering the centre changes nothing");
                assert_ne!(hover, active, "{name}: hover and drag share an ink");
                assert_ne!(rest, active, "{name}: dragging the centre changes nothing");
                assert_ne!(label, rest, "{name}: the axis label has to read as its own ink");
                assert_ne!(muted, rest, "{name}: fading another handle changes nothing");
                let colors = if dark { SceneColors::DARK } else { SceneColors::LIGHT };
                let board = scene_ink(colors.background);
                for (ink, what, least) in [
                    (x, "X axis", 3.0),
                    (y, "Y axis", 3.0),
                    (z, "Z axis", 3.0),
                    (rest, "rest handle", 3.0),
                    (hover, "hovered handle", 3.0),
                    (active, "active handle", 3.0),
                    (label, "axis label", 4.5),
                ] {
                    let ratio = contrast_ratio(ink, board);
                    assert!(ratio >= least, "{name}: {what} is {ratio:.2}:1 on the workspace, under {least}:1");
                }
            }
        }
    }

    #[test]
    fn a_guide_width_is_a_point_rule_and_not_a_world_size() {
        // ADR 0111: three weights, one rule — the crosshair, the bracket at rest and the bracket of
        // the open level — so U88 and U89 draw a guide without inventing a thickness.
        assert_eq!(HELPER_CROSSHAIR_STROKE, 1.0, "a full-viewport crosshair is one hairline");
        assert_eq!(HELPER_STROKE, 1.5, "a bracket at rest is a point and a half");
        assert_eq!(HELPER_OPEN_STROKE, 2.0, "the bracket of the open level is two points");
        const { assert!(HELPER_CROSSHAIR_STROKE < HELPER_STROKE) };
        const { assert!(HELPER_STROKE < HELPER_OPEN_STROKE) };
        for width in [HELPER_CROSSHAIR_STROKE, HELPER_STROKE, HELPER_OPEN_STROKE] {
            assert_eq!(width % 0.5, 0.0, "a guide width lands on the half-point grid: {width}");
        }
    }

    /// The caption band and its neighbours, read inside one frame of `preset` in one variant.
    ///
    /// The accessors read the installed [`egui::Visuals`], so a test that names a preset has to run
    /// a frame instead of asking the ramp: that is the same path the ribbon takes.
    fn caption_fills(preset: ThemePreset, dark: bool) -> (Color32, Color32, Color32, Color32) {
        let ctx = egui::Context::default();
        let preference = if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light };
        install_with(&ctx, preference, preset, None);
        let mut fills = (Color32::TRANSPARENT, Color32::TRANSPARENT, Color32::TRANSPARENT, Color32::TRANSPARENT);
        let output = ctx.run_ui(Default::default(), |ui| {
            fills = (control(ui), band(ui), caption_band(ui), text_dim(ui));
        });
        output.drop_without_applying_deltas();
        fills
    }

    #[test]
    fn the_caption_band_is_one_step_off_the_control_toward_the_chrome() {
        // U75: the band was the darkest chrome, which cut a hole under every ribbon group. It now
        // sits a third of the way from a control to the chrome, between the two in both variants.
        // On dark that means darker than a button and lighter than the chrome; on paper the chrome
        // is the lighter of the two, so the same mix reads the other way round — either way the band
        // is neither the button nor the hole.
        for preset in ThemePreset::ALL {
            for dark in [true, false] {
                let (control, band, caption, dim) = caption_fills(preset, dark);
                let (low, high) = if relative_luminance(control) < relative_luminance(band) {
                    (control, band)
                } else {
                    (band, control)
                };
                let measured = relative_luminance(caption);
                assert!(measured > relative_luminance(low), "{preset:?} {dark}: the band fell into the chrome");
                assert!(measured < relative_luminance(high), "{preset:?} {dark}: the band climbed onto a control");
                let ratio = contrast_ratio(dim, caption);
                assert!(ratio >= 3.0, "{preset:?} {dark}: the caption is {ratio:.2}:1 on its band, under 3:1");
            }
        }
    }

    #[test]
    fn a_menu_row_hover_stands_off_the_floating_surface_and_keeps_its_marks_readable() {
        // X179: the menu row's hover cannot be the control's hover token, because the popup sits on
        // the translucent floating surface and on paper the two are almost the same colour. The
        // token must be a visible step from the surface and still carry the text, the accent tick
        // and the switch box in both variants of every preset.
        for preset in ThemePreset::ALL {
            for dark in [true, false] {
                let ctx = egui::Context::default();
                let preference = if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light };
                install_with(&ctx, preference, preset, None);
                let mut measured = [Color32::TRANSPARENT; 4];
                ctx.run_ui(Default::default(), |ui| {
                    measured = [floating(ui), menu_hover(ui), text(ui), accent(ui)];
                })
                .drop_without_applying_deltas();
                let [floating, hover, text, accent] = measured;
                let step = (i32::from(hover.r()) - i32::from(floating.r()))
                    .abs()
                    .max((i32::from(hover.g()) - i32::from(floating.g())).abs())
                    .max((i32::from(hover.b()) - i32::from(floating.b())).abs());
                assert!(step >= 20, "{preset:?} {dark}: a menu row hover moves only {step} counts off the popup");
                let text_ratio = contrast_ratio(hover, text);
                assert!(text_ratio >= 4.5, "{preset:?} {dark}: hovered row text is {text_ratio:.2}:1");
                let accent_ratio = contrast_ratio(hover, accent);
                assert!(accent_ratio >= 3.0, "{preset:?} {dark}: hovered tick is {accent_ratio:.2}:1");
            }
        }
    }

    #[test]
    fn a_preset_tints_the_chrome_but_never_colours_it() {
        for (name, palette) in every_palette() {
            for (what, color) in [
                ("chrome", palette.chrome),
                ("surface", palette.surface),
                ("panel", palette.panel),
                ("control", palette.control),
                ("control_hover", palette.control_hover),
                ("control_active", palette.control_active),
                ("line", palette.line),
                ("text", palette.text),
            ] {
                assert!(spread(color) <= 24, "{name}: {what} {color:?} is a colour, not a tint");
            }
            // The accent is the one saturated colour of the window: it carries the action.
            assert!(spread(palette.accent) >= 90, "{name}: the accent has to read as an action, not as grey");
            assert!(
                spread(palette.accent) > 4 * spread(palette.panel),
                "{name}: the accent has to outshine the chrome"
            );
        }
    }

    #[test]
    fn the_presets_are_three_distinct_looks() {
        for (index, first) in ThemePreset::ALL.iter().enumerate() {
            for second in &ThemePreset::ALL[index + 1..] {
                assert_ne!(first.dark(), second.dark(), "{first:?} and {second:?} draw the same dark window");
                assert_ne!(first.light(), second.light(), "{first:?} and {second:?} draw the same light window");
                assert_ne!(first.dark().accent, second.dark().accent, "{first:?} and {second:?} share an accent");
            }
        }
    }

    #[test]
    fn a_stored_preset_name_round_trips_through_the_settings_file() {
        for preset in ThemePreset::ALL {
            let json = serde_json::to_string(&preset).expect("serialise");
            assert_eq!(json, format!("\"{}\"", preset.stored_name()));
            assert_eq!(ThemePreset::from_stored_name(preset.stored_name()), Some(preset));
            let restored: ThemePreset = serde_json::from_str(&json).expect("read back");
            assert_eq!(restored, preset);
        }
        assert_eq!(ThemePreset::from_stored_name("p3_graphite"), None, "P3 is not shipped");
        assert_eq!(ThemePreset::default(), ThemePreset::GraphiteCopper, "a fresh workspace opens on P1");
    }

    #[test]
    fn an_accent_override_reads_on_both_variants() {
        // A pick that is comfortable on slate is far too bright for paper; the light variant folds it.
        let bright = Color32::from_rgb(0xe0, 0xa2, 0x4a);
        for preset in ThemePreset::ALL {
            for palette in [preset.dark(), preset.light()] {
                let overridden = palette.with_accent(bright);
                assert!(
                    contrast_ratio(overridden.accent, overridden.surface) >= ACCENT_CONTRAST,
                    "{preset:?}: the override vanishes into the surface"
                );
                assert!(
                    contrast_ratio(overridden.text, overridden.accent_fill) >= 3.0,
                    "{preset:?}: text on the derived accent fill has to read"
                );
            }
            assert_eq!(preset.dark().with_accent(bright).accent, bright, "a pick that reads is kept exactly");
            assert!(
                relative_luminance(preset.light().with_accent(bright).accent) < relative_luminance(bright),
                "the light variant folds a bright accent down"
            );
        }
    }

    #[test]
    fn installing_a_preset_leaves_no_default_colour_behind() {
        let ctx = egui::Context::default();
        for preset in ThemePreset::ALL {
            install_with(&ctx, egui::ThemePreference::Dark, preset, None);
            for (theme, palette) in [(egui::Theme::Dark, preset.dark()), (egui::Theme::Light, preset.light())] {
                let style = ctx.style_of(theme);
                assert_eq!(style.visuals.panel_fill, palette.panel, "{preset:?} {theme:?} keeps the palette");
                assert_eq!(style.visuals.override_text_color, Some(palette.text), "{preset:?} {theme:?} text");
                assert_eq!(style.visuals.hyperlink_color, palette.accent, "{preset:?} {theme:?} accent");
                assert_eq!(style.spacing.item_spacing.y, STEP, "{theme:?} keeps the rhythm");
                assert_eq!(style.text_styles.get(&TextStyle::Body).map(|font| font.size), Some(12.0));
            }
        }
        // A switch repaints the installed styles; no restart and no second install step.
        install_with(&ctx, egui::ThemePreference::Dark, ThemePreset::SlateViolet, None);
        assert_eq!(ctx.style_of(egui::Theme::Dark).visuals.panel_fill, ThemePreset::SlateViolet.dark().panel);
        // The accent override reaches both variants and survives the switch between them.
        install_with(&ctx, egui::ThemePreference::System, ThemePreset::InkMagenta, Some([0x11, 0x99, 0x44]));
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let accent = ctx.style_of(theme).visuals.hyperlink_color;
            assert!(spread(accent) > 4 * spread(ThemePreset::InkMagenta.palette(theme == egui::Theme::Dark).panel));
        }
    }

    #[test]
    fn a_surface_at_an_opacity_keeps_its_colour() {
        let surface = SURFACE;
        let ninety_two = at_opacity(surface, 92);
        let [r, g, b, a] = ninety_two.to_srgba_unmultiplied();
        assert_eq!(a, 234, "92 % of an opaque fill");
        for (kept, original) in [(r, surface.r()), (g, surface.g()), (b, surface.b())] {
            assert!(
                i32::from(kept).abs_diff(i32::from(original)) <= 1,
                "the colour is kept and only the alpha moves: {kept} against {original}"
            );
        }
        assert_eq!(at_opacity(surface, 100), surface, "a full opacity is the fill itself");
        assert_eq!(at_opacity(surface, 140).a(), 255, "a value past the range clamps instead of wrapping");
        assert!(at_opacity(surface, 55).a() < ninety_two.a(), "a lower setting lets more of the scene through");
    }

    #[test]
    fn a_mix_moves_between_two_colours_and_clamps_its_weight() {
        let (black, white) = (Color32::BLACK, Color32::WHITE);
        assert_eq!(mix(black, white, 0), black);
        assert_eq!(mix(black, white, 100), white);
        assert_eq!(mix(black, white, 150), white, "a weight past 100 clamps");
        assert_eq!(mix(black, white, 50), Color32::from_rgb(128, 128, 128));
        assert!(relative_luminance(mix(black, white, 25)) < relative_luminance(mix(black, white, 75)));
        assert!((contrast_ratio(white, black) - 21.0).abs() < 0.01, "the WCAG scale runs from 1 to 21");
        assert_eq!(contrast_ratio(white, white), 1.0);
    }

    #[test]
    fn a_colour_distance_sees_the_hue_a_contrast_ratio_cannot() {
        // The scale runs from one colour to white against black, and it is symmetric.
        assert_eq!(delta_e(Color32::WHITE, Color32::WHITE), 0.0);
        assert!((delta_e(Color32::WHITE, Color32::BLACK) - 100.0).abs() < 0.5, "white against black is 100");
        assert!((delta_e(Color32::BLACK, Color32::WHITE) - delta_e(Color32::WHITE, Color32::BLACK)).abs() < 0.01);
        // Grey differs from grey in lightness only, so the two measures agree on it.
        let (dark, light, lighter) = (Color32::from_gray(0x40), Color32::from_gray(0x80), Color32::from_gray(0xC0));
        assert!(delta_e(dark, light) < delta_e(dark, lighter), "a further lightness is a further colour");
        // Two hues of nearly one brightness are one contrast ratio apart and 31 ΔE apart, which is
        // the pair of measurements U70's role table needs (ADR 0125).
        let (draw, scene) = (Color32::from_rgb(0x58, 0xC8, 0xDC), Color32::from_rgb(0x55, 0xC7, 0xA4));
        assert!(contrast_ratio(draw, scene) < 1.2, "a cyan and a green carry almost the same light");
        assert!(delta_e(draw, scene) > 20.0, "a cyan and a green are not one colour");
        assert!(delta_e(Color32::from_rgb(0xED, 0x45, 0xBA), Color32::from_rgb(0xED, 0x45, 0xBA)) < f32::EPSILON);
    }

    #[test]
    fn the_two_variants_paint_the_viewport_in_their_own_colours() {
        let dark = scene_colors(egui::Theme::Dark);
        let light = scene_colors(egui::Theme::Light);
        assert_eq!(dark, SceneColors::DARK, "the dark workspace draws the palette it always had");
        assert_eq!(light, SceneColors::LIGHT);
        assert!(dark.background[0] < light.background[0], "the light viewport clears to paper");
        assert!(light.grid.minor_color[0] < light.background[0], "the light grid is drawn in dark ink");
        assert!(dark.grid.minor_color[0] > dark.background[0], "the dark grid is drawn in light ink");
    }

    #[test]
    fn the_spacing_scale_is_one_step() {
        assert_eq!(STEP, 4.0, "the whole window is laid out on the 4-point grid");
        assert_eq!(HEADER_HEIGHT % STEP, 0.0, "the header sits on the grid");
        assert_eq!(HEADER_CONTROL_HEIGHT % STEP, 2.0, "a header control is half a step off, so it centres");
        const { assert!(HEADER_CONTROL_HEIGHT < HEADER_HEIGHT) };
        assert_eq!(STATUS_HEIGHT % STEP, 0.0, "the viewport bar sits on the grid");
        assert_eq!(RIBBON_CAPTION_HEIGHT, 16.0, "the caption band holds the capitals with air above and below");
        // The ribbon's metrics are the owner's approved ones (`plan/notes/U71.md`, revised by U75 and
        // by the v2 icon language of ADR 0124): a 28 pt tab row, a 34 pt tool row, a 16 pt caption
        // band, a 38 x 34 cell and a 26 pt glyph.
        assert_eq!(RIBBON_CELL_WIDTH % STEP, 2.0, "a cell is a step and a half wide, so the glyph breathes");
        const { assert!(RIBBON_CELL_WIDTH > crate::icons::RIBBON_ICON_POINT_SIZE) };
        const { assert!(RIBBON_CELL_WIDTH - crate::icons::RIBBON_ICON_POINT_SIZE >= 2.0 * STEP) };
        const { assert!(RIBBON_ROW_HEIGHT > crate::icons::RIBBON_ICON_POINT_SIZE) };
        const { assert!(RIBBON_ROW_HEIGHT - crate::icons::RIBBON_ICON_POINT_SIZE >= 2.0 * STEP) };
        assert_eq!(RIBBON_ROW_HEIGHT, 34.0, "the tool row holds the 26 pt glyph with a step of air either side");
        assert_eq!(crate::icons::RIBBON_ICON_POINT_SIZE, 26.0, "the v2 glyph is 26 points in the ribbon");
        assert_eq!(crate::icons::TOOL_ICON_POINT_SIZE, 22.0, "a toolbar glyph is 22 points");
        // A tool with a method list keeps the whole cell and adds its caret beside it (X36), so the
        // split control is one cell wider than a cell and the glyph keeps its six points of air.
        let split = RIBBON_CELL_WIDTH + crate::icons::RIBBON_CARET_WIDTH;
        assert_eq!(split, 62.0, "a split cell is one cell and the 24 pt caret beside it");
        const { assert!(crate::icons::RIBBON_CARET_WIDTH >= 24.0, "the caret is a target a hand can reach") };
        // The chrome rows keep one order: the header is the tallest because it carries the window
        // buttons, the tool row follows because it carries a glyph, then the tab row, the status bar
        // and the caption band.
        const { assert!(HEADER_HEIGHT > RIBBON_ROW_HEIGHT) };
        const { assert!(HEADER_HEIGHT > STATUS_HEIGHT) };
        const { assert!(RIBBON_ROW_HEIGHT > RIBBON_TAB_HEIGHT) };
        const { assert!(RIBBON_TAB_HEIGHT > RIBBON_CAPTION_HEIGHT) };
        const { assert!(RIBBON_CAPTION_HEIGHT < RIBBON_TAB_HEIGHT) };
        const { assert!(RIBBON_TAB_HEIGHT < RIBBON_ROW_HEIGHT) };
        // The two states of the approved ribbon: the tab row and its rule, plus the body when open.
        const FOLDED: f32 = RIBBON_TAB_HEIGHT + RIBBON_RULE;
        const OPEN: f32 = FOLDED + RIBBON_ROW_HEIGHT + RIBBON_CAPTION_HEIGHT + RIBBON_RULE;
        assert_eq!(FOLDED, 29.0, "the folded ribbon is its tab row and one hairline");
        assert_eq!(OPEN, 80.0, "the open ribbon is 80 points tall");
    }
    /// The chat block and input inks of one frame of `preset` in one variant, read through the
    /// accessors (U247).
    fn chat_inks_of(preset: ThemePreset, dark: bool) -> [Color32; 12] {
        let ctx = egui::Context::default();
        let preference = if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light };
        install_with(&ctx, preference, preset, None);
        let mut inks = [Color32::TRANSPARENT; 12];
        let output = ctx.run_ui(Default::default(), |ui| {
            inks = [
                chat_person_fill(ui),
                chat_person_edge(ui),
                chat_agent_fill(ui),
                chat_agent_edge(ui),
                chat_work_fill(ui),
                chat_work_edge(ui),
                chat_reasoning_fill(ui),
                chat_reasoning_edge(ui),
                chat_input_fill(ui),
                chat_input_edge(ui),
                chat_input_focus(ui),
                chat_input_placeholder(ui),
            ];
        });
        output.drop_without_applying_deltas();
        inks
    }

    #[test]
    fn chat_blocks_and_input_zone_stay_distinct_and_readable_in_both_themes() {
        // U247: Person, Agent, work/tool-note and Reasoning fills and edges differ, the input zone
        // is a clearly framed surface on the panel and its placeholder and border read in both
        // variants of every preset.
        for preset in ThemePreset::ALL {
            for dark in [true, false] {
                let name = format!("{preset:?} {}", if dark { "dark" } else { "light" });
                let palette = preset.palette(dark);
                let [
                    person,
                    person_edge,
                    agent,
                    _agent_edge,
                    work,
                    work_edge,
                    reasoning,
                    reasoning_edge,
                    input,
                    input_edge,
                    input_focus,
                    placeholder,
                ] = chat_inks_of(preset, dark);
                for (left, right, what) in [
                    (person, agent, "person and agent fills"),
                    (person, work, "person and work fills"),
                    (person, reasoning, "person and reasoning fills"),
                    (agent, work, "agent and work fills"),
                    (agent, reasoning, "agent and reasoning fills"),
                    (work, reasoning, "work and reasoning fills"),
                    (person_edge, work_edge, "person and work edges"),
                    (work_edge, reasoning_edge, "work and reasoning edges"),
                ] {
                    assert_ne!(left, right, "{name}: {what} merge");
                }
                for (fill, what) in [(person, "person"), (agent, "agent"), (work, "work"), (reasoning, "reasoning")] {
                    assert_ne!(fill, palette.panel, "{name}: the {what} block disappears into the panel");
                }
                assert!(contrast_ratio(placeholder, input) >= 4.5, "{name}: the placeholder is under 4.5:1");
                assert!(contrast_ratio(input_edge, input) >= 1.5, "{name}: the input border is not visible");
                assert_ne!(input_focus, input_edge, "{name}: focus does not change the input border");
                assert_ne!(input, palette.panel, "{name}: the input zone blends into the panel");
            }
        }
    }
}
