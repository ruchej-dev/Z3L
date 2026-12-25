//! The selected-panel card.
//!
//! The card renders session state and turns edits into engine commands. Its work is split into
//! categories (`PanelCategory`) switched by the inspector's vertical icon strip: the panel's own
//! size opens first, and material, shape, banding, cuts and fasteners each keep their rows on one
//! family; diagnostics appear only when the board has something to report. Text fields commit on Enter, on losing focus or through an explicit
//! button; combo boxes and checkboxes dispatch immediately.
//!
//! A parametric treatment whose numbers do not fit the card's column — a corner's radius or its two
//! chamfer lengths — is one button here and a parameter card over the scene (`operation_card`), which
//! writes its one command when it is confirmed (U146, ADR 0292). Since U261 the category strip and
//! the four record-bearing family headers carry active counts, conflict rows cross-link Shape and
//! Banding, and Dimensions and Shape open with a compact read-only summary of the panel as it is.

use egui::{Button, RichText, TextEdit, Ui};
use engine::node_cmds::{NODE_DECOR_DIRECTION_SET_ID, NODE_MATERIAL_SET_ID};
use engine::panel_cmds::{
    BEND_CLEAR_ID, BEND_SET_ID, BEVEL_CLEAR_ID, BEVEL_SET_ID, BOW_CLEAR_ID, BOW_SET_ID, CORNER_BANDING_CLEAR_ID,
    CORNER_BANDING_SET_ID, CORNER_CLEAR_ID, CORNER_SET_ID, EDGE_BANDING_CLEAR_ID, EDGE_BANDING_SET_ID,
    EDGE_PROFILE_CLEAR_ID, EDGE_PROFILE_SET_ID, MACHINING_ADD_ID, MACHINING_UPDATE_ID, MATERIAL_SET_ID,
    OUTLINE_CONTOUR_ID, RESIZE_ID, RING_BANDING_CLEAR_ID, RING_BANDING_SET_ID, THICKNESS_SET_ID, TRIM_SET_ID,
};
use engine::{
    CONNECTION_JOIN_ID, ConnectionJoin, Dimension, EditScope, NodeDecorDirectionSet, NodeMaterialSet, NodeRules,
    PanelBendClear, PanelBendSet, PanelBevelClear, PanelBevelSet, PanelBowClear, PanelBowSet, PanelCornerBandingClear,
    PanelCornerBandingSet, PanelCornerClear, PanelCornerSet, PanelDiagnostic, PanelEdgeBandingClear,
    PanelEdgeBandingSet, PanelEdgeProfileClear, PanelEdgeProfileSet, PanelMachiningAdd, PanelMachiningUpdate,
    PanelMaterialSet, PanelOutlineToContour, PanelResize, PanelRingBandingClear, PanelRingBandingSet,
    PanelThicknessSet, PanelTrimSet, Session, operation_of,
};
use model::{
    BendAxis, BendKind, BentForm, ContourSegmentId, CornerBanding, CornerFeature, CornerFeatureKind, DecorDirection,
    EdgeBanding, EdgeId, EdgeProfile, EdgeRef, Extent, FinishSection, Id, ItemId, MAX_BEVEL_ANGLE, MachiningAnchor,
    MachiningId, MachiningKind, MachiningParams, MaterialRef, Milling, Operation, Panel, PanelGeometry,
    PanelNominalSize, PanelType, ProfileTarget, RectCorner, RectEdge, RingBanding, SegmentSource, ThicknessShift,
    VertexId,
};
use serde_json::Value;
use text::Message;
use units::{Degrees, Length};

use crate::banding_picker::{BandingPicker, BandingTarget};
use crate::command::{dispatch as dispatch_command, json};
use crate::contour_edit::{ContourEntry, ContourTarget};
use crate::cutter_picker::CutterPicker;
use crate::decor_mapping::{self, DecorEdit};
use crate::fasten_picker::FastenPicker;
use crate::form::labeled;
use crate::machining::fasten::{self, FastenDraft};
use crate::machining::{Group, MachiningAction, MachiningSection, diagnostic_machining};
use crate::material_picker::MaterialPicker;
use crate::operation_card::{OperationCard, Outcome};
use crate::scrub::{self, CommitPolicy, Scrub};
use crate::section::section;
use crate::theme;

/// The largest panel size a field may name, in millimetres: the document's own ceiling.
const MAX_SIZE_MM: f64 = model::Panel::MAX_LENGTH.micrometres() as f64 / 1_000.0;

/// The largest end trim a field may name, in millimetres, either way: the model's own ceiling.
const MAX_TRIM_MM: f64 = model::MAX_TRIM.micrometres() as f64 / 1_000.0;

/// The thickness field's two ends, in millimetres: one micrometre, the document's resolution, and
/// the panel's own ceiling.
const MIN_THICKNESS_MM: f64 = 0.001;
const MAX_THICKNESS_MM: f64 = model::Panel::MAX_THICKNESS.micrometres() as f64 / 1_000.0;

/// The width of the inspector's vertical category strip, in points.
pub const CATEGORY_STRIP_WIDTH: f32 = 28.0;

/// The side of one category button, in points: the 24 pt target floor.
const CATEGORY_TAB: f32 = 24.0;

/// The glyph inside one category button, in points.
const CATEGORY_GLYPH: f32 = 16.0;

/// The point size of the small active-count badge in a category cell.
const CATEGORY_BADGE_FONT: f32 = 9.0;

/// The card's active category: one working family at a time, like the tabs of a panel editor.
///
/// The category is view state of the card, never document data. The primary family (the panel's own
/// size) opens first; the rest are one click away and keep their open-record state between visits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PanelCategory {
    #[default]
    Dimensions,
    Placement,
    Material,
    Shape,
    Banding,
    Machining,
    Fasteners,
    Properties,
    Diagnostics,
}

impl PanelCategory {
    pub const ALL: [Self; 9] = [
        Self::Dimensions,
        Self::Placement,
        Self::Material,
        Self::Shape,
        Self::Banding,
        Self::Machining,
        Self::Fasteners,
        Self::Properties,
        Self::Diagnostics,
    ];

    const fn label(self) -> Message {
        match self {
            Self::Dimensions => Message::SectionDimensions,
            Self::Placement => Message::Transform,
            Self::Material => Message::SectionMaterial,
            Self::Shape => Message::SectionShape,
            Self::Banding => Message::SectionBanding,
            Self::Machining => Message::SectionMachining,
            Self::Fasteners => Message::SectionFasteners,
            Self::Properties => Message::PropertiesTitle,
            Self::Diagnostics => Message::SectionDiagnostics,
        }
    }

    const fn icon(self) -> crate::icons::Icon {
        match self {
            Self::Dimensions => crate::icons::contour::DIMENSION_LINEAR,
            Self::Placement => crate::icons::transform::MOVE,
            Self::Material => crate::icons::actions::MATERIAL,
            Self::Shape => crate::icons::scene::PANEL_SHAPE,
            Self::Banding => crate::icons::contour::OFFSET,
            Self::Machining => crate::icons::scene::DRILL,
            Self::Fasteners => crate::icons::contour::CIRCLE_DIAMETER,
            Self::Properties => crate::icons::view::SLIDERS,
            Self::Diagnostics => crate::icons::actions::WARNING,
        }
    }
}

/// The active records a panel carries, by the family a maker reaches from the strip.
///
/// Derived from the panel every frame; the card never stores these and the document never adds a
/// field for them (U261). Shape counts the end profiles, Banding every edge/corner/ring band,
/// Machining the cut records (cutout, groove, milling) and Fasteners both the lines and the joints
/// that name the board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PanelCounts {
    profiles: usize,
    bandings: usize,
    operations: usize,
    fasteners: usize,
}

impl PanelCounts {
    fn of(session: &Session, panel_id: Id, panel: &Panel) -> Self {
        let profiles = panel.edge_profiles().len();
        let bandings = panel.edge_banding().len() + panel.corner_banding().len() + panel.ring_banding().len();
        let mut operations = 0;
        let mut fasteners = 0;
        for record in panel.machining() {
            if matches!(record.params().kind(), MachiningKind::Fasten) {
                fasteners += 1;
            } else {
                operations += 1;
            }
        }
        fasteners += session.project().connections_of(panel_id).count();
        Self { profiles, bandings, operations, fasteners }
    }

    const fn for_category(self, category: PanelCategory) -> Option<usize> {
        match category {
            PanelCategory::Shape => Some(self.profiles),
            PanelCategory::Banding => Some(self.bandings),
            PanelCategory::Machining => Some(self.operations),
            PanelCategory::Fasteners => Some(self.fasteners),
            _ => None,
        }
    }
}

/// The counted sentence a family header and strip tooltip show for `count` active records.
fn category_count_text(category: PanelCategory, count: usize, lang: crate::Lang) -> String {
    match category {
        PanelCategory::Shape => Message::counted(
            count,
            Message::PanelCountProfileOne,
            Message::PanelCountProfileFew,
            Message::PanelCountProfileMany,
        )
        .text(lang),
        PanelCategory::Banding => Message::counted(
            count,
            Message::PanelCountBandingOne,
            Message::PanelCountBandingFew,
            Message::PanelCountBandingMany,
        )
        .text(lang),
        PanelCategory::Machining => Message::counted(
            count,
            Message::PanelCountOperationOne,
            Message::PanelCountOperationFew,
            Message::PanelCountOperationMany,
        )
        .text(lang),
        PanelCategory::Fasteners => Message::counted(
            count,
            Message::PanelCountFastenerOne,
            Message::PanelCountFastenerFew,
            Message::PanelCountFastenerMany,
        )
        .text(lang),
        _ => category.label().text(lang).to_owned(),
    }
}

/// The strip tooltip of one family: its counted sentence when active, its plain word at zero.
fn category_hint(category: PanelCategory, count: usize, lang: crate::Lang) -> String {
    let label = category.label().text(lang);
    if count == 0 { label.to_owned() } else { format!("{label} · {}", category_count_text(category, count, lang)) }
}

/// The count badge a 24 pt strip cell carries at its top-right corner: a small number, never colour
/// alone, hidden by the caller at zero.
fn paint_count_badge(ui: &egui::Ui, rect: egui::Rect, count: usize) {
    let text = if count > 99 { "99+".to_owned() } else { count.to_string() };
    let font = egui::FontId::proportional(CATEGORY_BADGE_FONT);
    let galley = ui.painter().layout_no_wrap(text, font, theme::text(ui));
    let size = galley.size() + egui::vec2(4.0, 1.0);
    let badge = egui::Rect::from_min_size(rect.right_top() + egui::vec2(-size.x + 1.0, 1.0), size);
    ui.painter().rect_filled(badge, egui::CornerRadius::same(2), theme::panel(ui));
    ui.painter().galley(badge.min + egui::vec2(2.0, 0.0), galley, theme::text(ui));
}

/// A collapsible section title with its active count when it has one.
fn section_title(title: Message, count: usize, lang: crate::Lang) -> String {
    let base = title.text(lang);
    if count == 0 { base.to_owned() } else { format!("{base} · {count}") }
}

/// The family title line inside the card, with its active count when it has one.
fn category_header(ui: &mut Ui, category: PanelCategory, count: usize, lang: crate::Lang) {
    ui.horizontal(|ui| {
        let title = ui.label(RichText::new(category.label().text(lang)).strong());
        if count > 0 {
            let counted = category_count_text(category, count, lang);
            title.on_hover_text(counted.clone());
            ui.label(RichText::new(format!("· {count}")).color(theme::text_dim(ui))).on_hover_text(counted);
        }
    });
}

/// One read-only summary row: the shared label column and a truncated value with its hover.
fn summary_row(ui: &mut Ui, label: &str, value: &str) {
    labeled(ui, label, |ui| {
        let response = ui.add(egui::Label::new(RichText::new(value).color(theme::text(ui))).truncate());
        response.on_hover_text(value);
    });
}

/// The active treatments a panel carries as one compact sentence, or `None`.
fn summary_treatments(panel: &Panel, lang: crate::Lang) -> String {
    let mut parts = Vec::new();
    let profiles = panel.edge_profiles().len();
    if profiles > 0 {
        parts.push(Message::PanelSummaryProfiles.with(lang, [profiles]));
    }
    let bevels = panel.bevels().len();
    if bevels > 0 {
        parts.push(Message::PanelSummaryBevels.with(lang, [bevels]));
    }
    let bows = panel.edge_bows().len();
    if bows > 0 {
        parts.push(Message::PanelSummaryBows.with(lang, [bows]));
    }
    let corners = panel.corner_features().len();
    if corners > 0 {
        parts.push(Message::PanelSummaryCorners.with(lang, [corners]));
    }
    let trims = panel.trims().as_array().iter().filter(|trim| !trim.is_zero()).count();
    if trims > 0 {
        parts.push(Message::PanelSummaryTrims.with(lang, [trims]));
    }
    if parts.is_empty() { Message::ProfileNone.text(lang).to_owned() } else { parts.join(" · ") }
}

/// The panel's material as the summary reads it: the catalogue record's name, the board's own name
/// when authored by thickness, or the plain-board placeholder.
fn summary_material(session: &Session, panel: &Panel, thickness: Length, lang: crate::Lang) -> String {
    if let Some(id) = panel.material() {
        return session
            .catalogue()
            .board(id)
            .map(|board| board.name)
            .unwrap_or_else(|| Message::MissingMaterial.with(lang, [id]));
    }
    panel
        .material_name()
        .map(str::to_owned)
        .unwrap_or_else(|| Message::PanelBoardByThickness.with(lang, [thickness.millimetres_text()]))
}

/// The compact read-only summary of what the panel currently is, captured before any section can
/// borrow the session mutably.
struct PanelSummary {
    size: String,
    material: String,
    thickness: String,
    banding: String,
    treatments: String,
}

impl PanelSummary {
    fn of(session: &Session, panel: &Panel, thickness: Length, counts: PanelCounts, lang: crate::Lang) -> Self {
        let nominal = panel.nominal_size();
        let size = Message::PanelSummarySizeValue
            .with(lang, [nominal.length().millimetres_text(), nominal.width().millimetres_text()]);
        let material = summary_material(session, panel, thickness, lang);
        let banding = if counts.bandings == 0 {
            Message::ProfileNone.text(lang).to_owned()
        } else {
            category_count_text(PanelCategory::Banding, counts.bandings, lang)
        };
        Self { size, material, thickness: thickness.to_string(), banding, treatments: summary_treatments(panel, lang) }
    }

    fn show(&self, ui: &mut Ui, lang: crate::Lang) {
        ui.label(RichText::new(Message::PanelSummaryTitle.text(lang)).color(theme::text_dim(ui)));
        summary_row(ui, Message::PanelSummarySize.text(lang), &self.size);
        summary_row(ui, Message::SectionMaterial.text(lang), &self.material);
        summary_row(ui, Message::PropertyThickness.text(lang), &self.thickness);
        summary_row(ui, Message::SectionBanding.text(lang), &self.banding);
        summary_row(ui, Message::PanelSummaryTreatments.text(lang), &self.treatments);
    }
}

/// A compact 24 pt navigation button that opens another family of the same panel card.
fn category_link(ui: &mut Ui, label: Message, hint: Message, lang: crate::Lang) -> bool {
    ui.add(egui::Button::new(label.text(lang)).min_size(egui::vec2(0.0, 24.0))).on_hover_text(hint.text(lang)).clicked()
}

/// Persistent state of the panel card.
#[derive(Debug, Default)]
pub(crate) struct PanelCard {
    draft: Option<Draft>,
    material: Option<MaterialDraft>,
    error: Option<String>,
    machining: MachiningSection,
    /// The treatment card one corner's button opened, or `None`.
    corner_window: Option<CornerWindow>,
    /// The parameter card one end profile's row opened, or `None`.
    profile_window: Option<ProfileWindow>,
    /// The parameter card a fastener row's name button or the section's `+` opened (U147).
    fasten_window: Option<FastenWindow>,
    /// The joint a person named, so its own row answers the card.
    ///
    /// A joint is a record of the document and not a node, so the selection names it beside the node
    /// list: the editor mirrors that one answer here before every draw, and a click on a row asks the
    /// editor to make the same pick (U159).
    joint: Option<Id>,
    /// The rectangle the inspector panel covers this frame, so a card opens beside it instead of on
    /// it. `None` until `show` is handed one, which is how a test that draws one section directly
    /// falls back to the button's own edge.
    panel_rect: Option<egui::Rect>,
    /// The panel type whose product words the rows print this frame (U140): the document's kind,
    /// with the class code as the fallback. `show` sets it from the selected panel.
    kind: PanelType,
    /// The catalogue material browser this card's material button opens (U141).
    material_picker: MaterialPicker,
    /// The catalogue banding browser this card's band rows and Add banding open (U258).
    banding_picker: BandingPicker,
    /// The catalogue fastener browser the fastener card's record button opens (U259).
    fasten_picker: FastenPicker,
    /// The catalogue router-bit browser a milling body's cutter button opens (U260).
    cutter_picker: CutterPicker,
    /// The banding record chosen for Add banding on one panel, until a segment is banded (view state).
    band_add: Option<(Id, ItemId)>,
    /// The active category of the card.
    category: PanelCategory,
    /// The refusal of the bent-panel form last dispatch, with the node it belongs to.
    bent_error: Option<(Id, String)>,
}

/// The parameter card of one corner treatment.
///
/// The draft is read from the document when the card opens and written back by one command when the
/// card is confirmed; nothing here touches the panel before that, so Escape and the close cost the
/// document nothing (U146, ADR 0292).
#[derive(Debug)]
struct CornerWindow {
    /// The panel and the corner the card treats.
    panel: Id,
    corner: VertexId,
    /// The treatment the card would write, and the numbers of both treatments it keeps.
    ///
    /// Both sets of numbers are kept, so a person who tries a chamfer and returns to a radius finds
    /// the radius they had typed instead of a default.
    mode: CornerMode,
    radius: f64,
    incoming: f64,
    outgoing: f64,
    /// The sentence of the last refused confirm, shown inside the card.
    error: Option<String>,
    /// The surface itself: where it stands and what it covered last frame.
    card: OperationCard,
}

impl CornerWindow {
    /// Reads the corner's treatment into a draft and opens the card beside `anchor`.
    fn open(panel: Id, corner: VertexId, feature: Option<CornerFeature>, anchor: egui::Rect) -> Self {
        let default = default_feature_length().millimetres_f64();
        let (mode, radius, incoming, outgoing) = match feature.map(CornerFeature::feature) {
            Some(CornerFeatureKind::Radius { radius }) => {
                (CornerMode::Radius, radius.millimetres_f64(), default, default)
            }
            Some(CornerFeatureKind::Chamfer { incoming, outgoing }) => {
                (CornerMode::Chamfer, default, incoming.millimetres_f64(), outgoing.millimetres_f64())
            }
            None => (CornerMode::None, default, default, default),
        };
        let mut card = OperationCard::default();
        card.open_at(anchor);
        Self { panel, corner, mode, radius, incoming, outgoing, error: None, card }
    }

    /// Draws the card's own rows: the three treatments and the numbers the chosen one holds.
    ///
    /// Each field states the limit its corner's adjacent sides leave, and a draft over that limit
    /// shows the same sentence before Apply, so the model never has to refuse a number the card
    /// could have measured itself.
    fn fields(&mut self, ui: &mut Ui, lang: crate::Lang, limits: CornerLimits) {
        ui.horizontal(|ui| {
            for option in CornerMode::ALL {
                if ui.selectable_label(self.mode == option, option.label().text(lang)).clicked() {
                    self.mode = option;
                }
            }
        });
        ui.add_space(theme::STEP);
        let mut live_error = None;
        match self.mode {
            CornerMode::None => {
                ui.label(RichText::new(Message::CornerNoneHint.text(lang)).color(theme::text_dim(ui)));
            }
            CornerMode::Radius => {
                let invalid = self.radius > limits.radius() + 1.0e-9;
                let hint = Message::CornerRadiusLimit.with(lang, [mm_text(limits.radius())]);
                labeled(ui, Message::CornerRadius.text(lang), |ui| {
                    millimetre_draft_checked(ui, &mut self.radius, 0.1..=MAX_SIZE_MM, invalid, Some(&hint));
                });
                ui.add(egui::Label::new(RichText::new(&hint).color(theme::text_dim(ui))).wrap());
                if invalid {
                    live_error = Some(Message::CornerRadiusTooLarge.with(lang, [mm_text(limits.radius())]));
                }
            }
            CornerMode::Chamfer => {
                let incoming_invalid = self.incoming > limits.incoming + 1.0e-9;
                let outgoing_invalid = self.outgoing > limits.outgoing + 1.0e-9;
                let hint = Message::CornerChamferLimit.with(lang, [mm_text(limits.incoming), mm_text(limits.outgoing)]);
                labeled(ui, Message::Inward.text(lang), |ui| {
                    millimetre_draft_checked(ui, &mut self.incoming, 0.1..=MAX_SIZE_MM, incoming_invalid, Some(&hint));
                });
                labeled(ui, Message::Outward.text(lang), |ui| {
                    millimetre_draft_checked(ui, &mut self.outgoing, 0.1..=MAX_SIZE_MM, outgoing_invalid, Some(&hint));
                });
                ui.add(egui::Label::new(RichText::new(&hint).color(theme::text_dim(ui))).wrap());
                if incoming_invalid || outgoing_invalid {
                    live_error = Some(
                        Message::CornerChamferTooLarge.with(lang, [mm_text(limits.incoming), mm_text(limits.outgoing)]),
                    );
                }
            }
        }
        if let Some(error) = live_error.or_else(|| self.error.clone()) {
            ui.add(egui::Label::new(RichText::new(error).color(theme::danger(ui))).wrap());
        }
    }

    /// Writes the draft as one command, or answers the sentence that says why it cannot.
    ///
    /// A treatment that is already in the document writes nothing, so a confirm that changed no
    /// number leaves no undo entry either.
    fn commit(&mut self, session: &mut Session, lang: crate::Lang) -> Result<(), String> {
        let Some(panel) = session.project().panel(self.panel) else {
            return Err(Message::SelectNodeInTree.text(lang).to_owned());
        };
        let limits = corner_limits(panel, self.corner);
        let current = panel.corner_feature(self.corner).map(CornerFeature::feature);
        let feature = match self.mode {
            CornerMode::None => {
                return match current {
                    Some(_) => run_action(session, &Action::ClearCorner { panel: self.panel, corner: self.corner }),
                    None => Ok(()),
                };
            }
            CornerMode::Radius => {
                let radius =
                    positive_length(self.radius).ok_or_else(|| self.refused(lang, Message::CornerRadius.text(lang)))?;
                if self.radius > limits.radius() + 1.0e-9 {
                    return Err(Message::CornerRadiusTooLarge.with(lang, [mm_text(limits.radius())]));
                }
                CornerFeatureKind::Radius { radius }
            }
            CornerMode::Chamfer => {
                let incoming =
                    positive_length(self.incoming).ok_or_else(|| self.refused(lang, Message::Inward.text(lang)))?;
                let outgoing =
                    positive_length(self.outgoing).ok_or_else(|| self.refused(lang, Message::Outward.text(lang)))?;
                if self.incoming > limits.incoming + 1.0e-9 || self.outgoing > limits.outgoing + 1.0e-9 {
                    return Err(
                        Message::CornerChamferTooLarge.with(lang, [mm_text(limits.incoming), mm_text(limits.outgoing)])
                    );
                }
                CornerFeatureKind::Chamfer { incoming, outgoing }
            }
        };
        if current == Some(feature) {
            return Ok(());
        }
        run_action(session, &Action::SetCorner { panel: self.panel, corner: self.corner, feature })
    }

    /// The sentence a number the document cannot hold is shown as.
    fn refused(&self, lang: crate::Lang, field: &str) -> String {
        Message::FieldWithError.with(lang, [field, Message::LengthErrorOutOfRange.text(lang)])
    }
}

/// The parameter card of one end profile: its two radii and the advanced fields of the record.
///
/// The profile row in the inspector carries only the edge's name and the current summary; the
/// numbers live here, beside the panel, so four edges do not repeat ten fields in a column (ADR 0292,
/// U146). Nothing is written until *Apply*; Escape and the close leave the panel as it was.
#[derive(Debug)]
struct ProfileWindow {
    panel: Id,
    target: ProfileTarget,
    top: f64,
    bottom: f64,
    shift: f64,
    offset: f64,
    length: f64,
    finish: f64,
    /// Whether the record already exists, so the advanced fields are shown.
    advanced: bool,
    error: Option<String>,
    card: OperationCard,
}

impl ProfileWindow {
    /// Reads one profile (or a blank draft) and opens the card beside `anchor`.
    fn open(panel: Id, target: ProfileTarget, profile: Option<EdgeProfile>, anchor: egui::Rect) -> Self {
        let (top, bottom, shift, offset, length, finish) = match profile {
            Some(profile) => (
                profile.top_radius().millimetres_f64(),
                profile.bottom_radius().millimetres_f64(),
                profile.shift().fraction(),
                profile.offset().millimetres_f64(),
                profile.length().millimetres_f64(),
                f64::from(profile.finish().map_or(0, FinishSection::k3_code)),
            ),
            None => (0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
        };
        let mut card = OperationCard::default();
        card.open_at(anchor);
        Self {
            panel,
            target,
            top,
            bottom,
            shift,
            offset,
            length,
            finish,
            advanced: profile.is_some(),
            error: None,
            card,
        }
    }

    /// Draws the card's own rows: the two radii, the Shift field or its derived face, then the
    /// record's advanced fields when it exists.
    ///
    /// Both radius fields end at the panel's own thickness and a pair that sums past it shows the
    /// readable sentence before Apply; X176's derived shift keeps a single-radius record on its own
    /// face, so no incompatible Shift can be typed here.
    fn fields(&mut self, ui: &mut Ui, lang: crate::Lang, thickness: Length) {
        let limit = thickness.millimetres_f64().max(MIN_THICKNESS_MM);
        let both_over = self.top > 0.0 && self.bottom > 0.0 && self.top + self.bottom > limit + 1.0e-9;
        let hint = Message::ProfileRadiusLimit.with(lang, [thickness.millimetres_text()]);
        labeled(ui, Message::ProfileTopRadius.text(lang), |ui| {
            millimetre_draft_checked(ui, &mut self.top, 0.0..=limit, both_over, Some(&hint));
        });
        labeled(ui, Message::ProfileBottomRadius.text(lang), |ui| {
            millimetre_draft_checked(ui, &mut self.bottom, 0.0..=limit, both_over, Some(&hint));
        });
        ui.add(egui::Label::new(RichText::new(&hint).color(theme::text_dim(ui))).wrap());
        let top = self.top > 0.0;
        let bottom = self.bottom > 0.0;
        if top && bottom {
            labeled(ui, Message::ProfileShift.text(lang), |ui| {
                let _ = Scrub::new(&mut self.shift)
                    .speed(0.002)
                    .range(0.0..=1.0)
                    .decimals(3)
                    .unit("×t")
                    .policy(CommitPolicy::OnRelease)
                    .show(ui);
            });
        } else if top || bottom {
            let face = if top { Message::ProfileShiftFaceA } else { Message::ProfileShiftFaceB };
            labeled(ui, Message::ProfileShift.text(lang), |ui| {
                ui.add(egui::Label::new(RichText::new(face.text(lang)).color(theme::text_dim(ui))).wrap());
            });
        }
        if self.advanced {
            labeled(ui, Message::ProfileOffset.text(lang), |ui| {
                millimetre_draft(ui, &mut self.offset, -MAX_TRIM_MM..=MAX_TRIM_MM);
            });
            labeled(ui, Message::ProfileLength.text(lang), |ui| {
                millimetre_draft(ui, &mut self.length, -MAX_TRIM_MM..=MAX_TRIM_MM);
            });
            labeled(ui, Message::ProfileFinish.text(lang), |ui| {
                let _ = Scrub::new(&mut self.finish)
                    .speed(0.05)
                    .range(0.0..=12.0)
                    .decimals(0)
                    .policy(CommitPolicy::OnRelease)
                    .show(ui);
            });
        }
        let live_error = both_over.then(|| Message::ProfileRadiiTooLarge.with(lang, [thickness.millimetres_text()]));
        if let Some(error) = live_error.or_else(|| self.error.clone()) {
            ui.add(egui::Label::new(RichText::new(error).color(theme::danger(ui))).wrap());
        }
    }

    /// Writes the draft as one command, a clear when both radii are zero, or nothing when unchanged.
    fn commit(&self, session: &mut Session, lang: crate::Lang) -> Result<(), String> {
        let Some(panel) = session.project().panel(self.panel) else {
            return Err(Message::SelectNodeInTree.text(lang).to_owned());
        };
        let out_of_range = || Message::LengthErrorOutOfRange.text(lang).to_owned();
        let top = scrub::millimetres(self.top).filter(|length| !length.is_negative()).ok_or_else(out_of_range)?;
        let bottom = scrub::millimetres(self.bottom).filter(|length| !length.is_negative()).ok_or_else(out_of_range)?;
        let current = panel.profile_on(self.target);
        if top.is_zero() && bottom.is_zero() {
            return match current {
                Some(_) => run_action(session, &Action::ClearProfile { panel: self.panel, target: self.target }),
                None => Ok(()),
            };
        }
        if self.target.cutout().is_some() {
            return Err(Message::ProfileCutoutUnsupported.text(lang).to_owned());
        }
        let thickness = panel.last_known_thickness();
        if top.millimetres_f64() + bottom.millimetres_f64() > thickness.millimetres_f64() {
            return Err(Message::ProfileRadiiTooLarge.with(lang, [thickness.millimetres_text()]));
        }
        let shift = match (top.is_zero(), bottom.is_zero()) {
            (false, true) => ThicknessShift::ZERO,
            (true, false) => ThicknessShift::ONE,
            _ => ThicknessShift::from_parts((self.shift * f64::from(model::SHIFT_ONE)).round() as i32)
                .map_err(|_| out_of_range())?,
        };
        let offset = scrub::millimetres(self.offset).ok_or_else(out_of_range)?;
        let length = scrub::millimetres(self.length).ok_or_else(out_of_range)?;
        let finish = FinishSection::from_k3_code(self.finish.round().clamp(0.0, 12.0) as u8);
        let Some(profile) = edited_profile(current, self.target, top, bottom, shift, offset, length, finish) else {
            return Ok(());
        };
        run_action(session, &Action::SetProfile { panel: self.panel, target: self.target, profile })
    }
}

/// What the card edits, kept between frames until the user commits it.
///
/// The nominal size is in millimetres because that is what a field scrubs; the document stores a
/// [`Length`], and the card converts at the command boundary.
#[derive(Clone, Debug)]
struct Draft {
    panel: Id,
    length: f64,
    width: f64,
}

impl Draft {
    fn from_panel(panel: &Panel) -> Self {
        let nominal = panel.nominal_size();
        Self { panel: panel.id(), length: nominal.length().millimetres_f64(), width: nominal.width().millimetres_f64() }
    }
}

/// Which side of the material section a panel is on.
///
/// The document does not store a mode: a panel with a catalogue material is on [`Self::Material`] and
/// a panel with none is on [`Self::Thickness`]. The card keeps the side the person flipped to until
/// a command lands, because flipping writes nothing (D8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoardMode {
    /// The thickness is the catalogue record's.
    Material,
    /// The thickness is the number the maker typed, and the record is empty.
    Thickness,
}

/// The material section's state: the side it shows, the board's name and the thickness a field
/// edits.
///
/// The three `base` values are what the card last agreed with the document about, so an undo, a
/// command from another surface or this card's own write re-reads them, while a value the person is
/// still typing is not overwritten by a frame.
#[derive(Clone, Debug, PartialEq)]
struct MaterialDraft {
    panel: Id,
    base_material: Option<ItemId>,
    base_name: String,
    base_thickness: Length,
    mode: BoardMode,
    name: String,
    thickness: f64,
}

impl MaterialDraft {
    fn read(panel: &Panel) -> Self {
        let material = panel.material();
        Self {
            panel: panel.id(),
            base_material: material,
            base_name: panel.material_name().unwrap_or_default().to_owned(),
            base_thickness: panel.last_known_thickness(),
            mode: if material.is_some() { BoardMode::Material } else { BoardMode::Thickness },
            name: panel.material_name().unwrap_or_default().to_owned(),
            thickness: panel.last_known_thickness().millimetres_f64(),
        }
    }

    /// Re-reads what the document moved under the card.
    fn sync(&mut self, panel: &Panel) {
        if panel.material() != self.base_material {
            self.base_material = panel.material();
            self.mode = if self.base_material.is_some() { BoardMode::Material } else { BoardMode::Thickness };
        }
        let name = panel.material_name().unwrap_or_default();
        if name != self.base_name {
            self.base_name = name.to_owned();
            self.name = name.to_owned();
        }
        if panel.last_known_thickness() != self.base_thickness {
            self.base_thickness = panel.last_known_thickness();
            self.thickness = self.base_thickness.millimetres_f64();
        }
    }
}

/// The parameter card of one fastener line: its record, end, span mode and numbers.
///
/// The card is a draft like a corner's: nothing is written until *Apply*, one command (or one
/// `connection.join` after the update, in one edit scope) carries the draft, and Escape or the close
/// leaves the line as it was (U147, ADR 0292).
#[derive(Debug)]
struct FastenWindow {
    /// The panel the line belongs to.
    panel: Id,
    /// The line being edited, or `None` while the `+` card is still blank.
    machining: Option<MachiningId>,
    /// The end the line is anchored to.
    anchor: MachiningAnchor,
    /// The record and the stretch the fields edit.
    draft: FastenDraft,
    /// The shared host: title, close, confirm and Escape.
    card: OperationCard,
    /// The join-board search text in the card (view state, never in the document).
    join_query: String,
    /// A refused confirm, shown inside the card.
    error: Option<String>,
}

impl FastenWindow {
    /// Reads one line (or a blank line) into a fresh card anchored at `anchor`.
    fn open(session: &Session, panel: Id, machining: Option<MachiningId>, anchor: egui::Rect) -> Option<Self> {
        let board = session.project().panel(panel)?;
        let (anchor_edge, draft) = match machining {
            Some(id) => {
                let record = board.machining_by_id(id)?;
                (record.anchor(), FastenDraft::of(record.fastening()?))
            }
            None => (
                crate::machining::default_anchor(MachiningKind::Fasten, board)?,
                FastenDraft::blank(session.catalogue()),
            ),
        };
        let mut card = OperationCard::default();
        card.open_at(anchor);
        Some(Self { panel, machining, anchor: anchor_edge, draft, card, join_query: String::new(), error: None })
    }

    /// Draws the card's rows: the end, record, against board, span mode, inset and run or clearance.
    fn fields(
        &mut self,
        ui: &mut Ui,
        panel: &Panel,
        project: &model::Project,
        catalogue: &catalog::Catalogue,
        geometry: Option<&PanelGeometry>,
        model_note: Option<&str>,
    ) -> bool {
        if let Some(error) = &self.error {
            ui.colored_label(theme::danger(ui), error);
        }
        let salt = self.machining.map_or(self.panel.get().rotate_left(8), MachiningId::get);
        fasten::fields(
            ui,
            fasten::FastenFields {
                panel_id: self.panel,
                salt,
                anchor: &mut self.anchor,
                panel,
                geometry,
                project,
                catalogue,
                draft: &mut self.draft,
                join_query: &mut self.join_query,
                model_note,
            },
        )
    }

    /// Writes the draft as one command (or add), or nothing when it names the stored line already.
    fn commit(&self, session: &mut Session, lang: crate::Lang) -> Result<(), String> {
        let Some(board) = session.project().panel(self.panel) else {
            return Err(Message::SelectNodeInTree.text(lang).to_owned());
        };
        if let Some(edge) = self.anchor.as_edge() {
            let geometry = session.panel_geometry(self.panel).ok();
            match fasten::edge_length(board, geometry.as_ref(), self.anchor) {
                Some(available) => {
                    if self.draft.fastening().span().along(available).is_none() {
                        return Err(Message::FastenSpanTooLong.with(lang, [available.millimetres_text()]));
                    }
                }
                None if matches!(edge, EdgeRef::Ring { .. }) => {
                    return Err(Message::FastenEdgeUnsupported.text(lang).to_owned());
                }
                None => {}
            }
        }
        let params = MachiningParams::Fasten(self.draft.fastening());
        let anchor = self.anchor;
        let second = self.draft.join;
        if let Some(id) = self.machining {
            let Some(record) = session.project().panel(self.panel).and_then(|panel| panel.machining_by_id(id)) else {
                return Err(Message::FastenerLineGone.text(lang).to_owned());
            };
            let changed = record.anchor() != anchor || record.params() != &params;
            if second.is_none() && !changed {
                return Ok(());
            }
            if let Some(second) = second {
                let scope = session.edit_scope();
                let result = (|| -> Result<(), String> {
                    if changed {
                        let request = PanelMachiningUpdate { panel: self.panel, machining: id, anchor, params };
                        dispatch_in(session, scope, MACHINING_UPDATE_ID, &json(&request)?)?;
                    }
                    let join = ConnectionJoin { panel: self.panel, machining: id, second };
                    dispatch_in(session, scope, CONNECTION_JOIN_ID, &json(&join)?)?;
                    Ok(())
                })();
                if let Err(error) = result {
                    session.cancel_edit(scope);
                    return Err(error);
                }
                session.end_edit();
                return Ok(());
            }
            let request = PanelMachiningUpdate { panel: self.panel, machining: id, anchor, params };
            return dispatch_command(session, MACHINING_UPDATE_ID, &json(&request)?).map(|_| ());
        }
        let add = PanelMachiningAdd { panel: self.panel, anchor, params };
        if let Some(second) = second {
            let scope = session.edit_scope();
            let result = (|| -> Result<(), String> {
                let outcome =
                    session.dispatch_in(scope, MACHINING_ADD_ID, &json(&add)?).map_err(|error| error.to_string())?;
                let Some(created) = outcome.created_machining_id() else {
                    return Err(Message::FastenerLineGone.text(lang).to_owned());
                };
                let join = ConnectionJoin { panel: self.panel, machining: created, second };
                dispatch_in(session, scope, CONNECTION_JOIN_ID, &json(&join)?)?;
                Ok(())
            })();
            if let Err(error) = result {
                session.cancel_edit(scope);
                return Err(error);
            }
            session.end_edit();
            return Ok(());
        }
        dispatch_command(session, MACHINING_ADD_ID, &json(&add)?).map(|_| ())
    }
}

/// One command the card wants to dispatch after the immutable UI borrow ends.
#[derive(Clone, Debug)]
enum Action {
    Resize {
        panel: Id,
        nominal_size: PanelNominalSize,
        scope: EditScope,
    },
    /// Opens the catalogue browser over the scene; the row a person picks in it writes the same
    /// `panel.material.set` this card wrote from its combo before (U141).
    OpenMaterialPicker {
        panel: Id,
        material: Option<ItemId>,
    },
    /// Opens the banding picker for an existing band row or the pending Add banding (U258).
    OpenBandingPicker {
        panel: Id,
        target: BandingTarget,
        current: Option<ItemId>,
    },
    /// Writes a thickness the maker typed and clears the catalogue record (D8).
    ///
    /// The name and the number travel together: one command, one revision, one undo entry.
    SetThickness {
        panel: Id,
        thickness: Length,
        name: String,
        scope: Option<EditScope>,
    },
    SetSurface {
        panel: Id,
        material: Option<MaterialRef>,
    },
    SetDecorDirection {
        panel: Id,
        direction: Option<DecorDirection>,
    },
    /// Stores or clears the node's own picture placement (Y17).
    SetDecor {
        panel: Id,
        edit: DecorEdit,
    },
    SetBand {
        panel: Id,
        edge: EdgeId,
        material: ItemId,
        included_in_size: bool,
    },
    ClearBand {
        panel: Id,
        edge: EdgeId,
    },
    SetCornerBand {
        panel: Id,
        corner: VertexId,
        material: ItemId,
        included_in_size: bool,
    },
    ClearCornerBand {
        panel: Id,
        corner: VertexId,
    },
    SetRingBand {
        panel: Id,
        segment: ContourSegmentId,
        material: ItemId,
        included_in_size: bool,
    },
    ClearRingBand {
        panel: Id,
        segment: ContourSegmentId,
    },
    SetCorner {
        panel: Id,
        corner: VertexId,
        feature: CornerFeatureKind,
    },
    ClearCorner {
        panel: Id,
        corner: VertexId,
    },
    SetBow {
        panel: Id,
        edge: EdgeId,
        sagitta: Length,
    },
    ClearBow {
        panel: Id,
        edge: EdgeId,
    },
    SetBevel {
        panel: Id,
        source: EdgeRef,
        angle: Degrees,
    },
    /// Move one end of a rectangle panel to the number typed (U124, ADR 0240).
    SetTrim {
        panel: Id,
        edge: EdgeId,
        trim: Length,
    },
    ClearBevel {
        panel: Id,
        source: EdgeRef,
    },
    SetProfile {
        panel: Id,
        target: ProfileTarget,
        profile: EdgeProfile,
    },
    ClearProfile {
        panel: Id,
        target: ProfileTarget,
    },
    ToContour {
        panel: Id,
    },
    /// Escape during a drag: put the document back and leave no undo entry.
    CancelEdit(EditScope),
}

/// What the panel card asks the editor to do with the contour edit mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PanelAction {
    /// Nothing was pressed.
    #[default]
    None,
    /// Enter contour editing on this panel's outline.
    StartContour,
    /// Enter contour editing on one cutout ring of this panel.
    StartCutoutContour {
        /// The panel that owns the cutout.
        panel: Id,
        /// The machining record whose ring is edited.
        machining: MachiningId,
    },
    /// Name the joint a person clicked in the fastener section.
    ///
    /// A joint is not a node, so the card cannot set the selection itself: it reports the record the
    /// click named and the editor puts it where a viewport click puts one (U159).
    SelectJoint(Id),
    /// Arm the cutout-contour drawing tool for this panel (H4, ADR 0365).
    StartCutoutDrawing {
        /// The panel whose face takes the closed contour.
        panel: Id,
    },
}

/// Draws the shared *Edit contour* entry state and returns whether the button was pressed.
fn contour_entry(ui: &mut Ui, entry: ContourEntry, hover: Message) -> bool {
    let lang = crate::language(ui.ctx());
    match entry {
        ContourEntry::Editing => {
            ui.label(Message::PanelEditingInViewport.text(lang));
            false
        }
        ContourEntry::Busy => {
            ui.label(Message::PanelFinishContour.text(lang));
            false
        }
        ContourEntry::SelectSingle => {
            ui.label(Message::PanelSelectSingle.text(lang));
            false
        }
        ContourEntry::Ready => {
            ui.button(Message::PanelEditContour.text(lang)).on_hover_text(hover.text(lang)).clicked()
        }
    }
}

/// The three states of a corner in the outline editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CornerMode {
    None,
    Radius,
    Chamfer,
}

impl CornerMode {
    const ALL: [Self; 3] = [Self::None, Self::Radius, Self::Chamfer];

    const fn label(self) -> Message {
        match self {
            Self::None => Message::CornerNone,
            Self::Radius => Message::CornerRadius,
            Self::Chamfer => Message::CornerChamfer,
        }
    }
}

impl PanelCard {
    /// The family the card currently shows.
    pub(crate) const fn category(&self) -> PanelCategory {
        self.category
    }

    /// Switches the card to one family (the shell's strip writes it through its own button).
    pub(crate) fn set_category(&mut self, category: PanelCategory) {
        self.category = category;
    }

    /// Shows a sentence in the card's error line, for a row the editor draws above the families.
    ///
    /// The cutaway toggle lives there so no category tab hides it (U211), and the card owns the one
    /// error line a refused command lands in.
    pub(crate) fn set_error(&mut self, error: String) {
        self.error = Some(error);
    }

    /// Draws the vertical category strip in the inspector's left edge, the way a properties
    /// editor switches its families. One 24 pt glyph cell per category; active records carry a
    /// numeric corner badge and a counted tooltip (hidden at zero); diagnostics appear only when
    /// the board has something to report. The caller puts the card's scrolling body beside it.
    pub(crate) fn show_category_strip(&mut self, ui: &mut Ui, session: &Session, panel_id: Id) {
        let Some(panel) = session.project().panel(panel_id) else {
            return;
        };
        let counts = PanelCounts::of(session, panel_id, panel);
        let has_diagnostics = !session.panel_diagnostics(panel_id).is_empty();
        if self.category == PanelCategory::Diagnostics && !has_diagnostics {
            self.category = PanelCategory::Dimensions;
        }
        let lang = crate::language(ui.ctx());
        let height = ui.available_height().max(CATEGORY_TAB);
        ui.allocate_ui_with_layout(
            egui::vec2(CATEGORY_STRIP_WIDTH, height),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for option in PanelCategory::ALL {
                    if option == PanelCategory::Diagnostics && !has_diagnostics {
                        continue;
                    }
                    let selected = self.category == option;
                    let label = option.label().text(lang);
                    let count = counts.for_category(option).unwrap_or(0);
                    let hint = category_hint(option, count, lang);
                    let response = crate::icons::icon_button_sized_named(
                        ui,
                        option.icon(),
                        CATEGORY_TAB,
                        CATEGORY_GLYPH,
                        crate::icons::IconLabels { name: label, hint: &hint },
                        true,
                        selected,
                    );
                    if count > 0 {
                        paint_count_badge(ui, response.rect, count);
                    }
                    if option == PanelCategory::Diagnostics && has_diagnostics {
                        let dot = egui::Rect::from_center_size(
                            response.rect.right_top() + egui::vec2(-4.0, 4.0),
                            egui::Vec2::splat(5.0),
                        );
                        ui.painter().circle_filled(dot.center(), 2.5, theme::danger(ui));
                    }
                    if response.clicked() {
                        self.category = option;
                    }
                }
            },
        );
    }

    /// Draws the card for the current panel and dispatches any accepted edits.
    ///
    /// Returns what the user asked to do with contour editing; the editor owns the mode and the
    /// working copy. `contour_target` names the live edit, so the section it belongs to shows the
    /// state instead of the entry button and the outline does not claim a cutout edit.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        session: &mut Session,
        selected: Option<Id>,
        contour_target: Option<ContourTarget>,
        single_selection: bool,
        panel: egui::Rect,
    ) -> PanelAction {
        self.panel_rect = Some(panel);
        let lang = crate::language(ui.ctx());
        // One token per frame for the numeric fields: a field that begins an edit takes it, and the
        // whole drag or typing run lands in one undo entry (ADR 0092).
        let fresh = session.edit_scope();
        let Some(panel_id) = selected else {
            self.draft = None;
            self.error = None;
            self.material_picker.close();
            self.banding_picker.close();
            self.fasten_picker.close();
            self.cutter_picker.close();
            self.band_add = None;
            ui.label(Message::SelectNodeInTree.text(lang));
            return PanelAction::None;
        };
        // A picker belongs to the panel that opened it: another selection closes it unwritten.
        if self.material_picker.panel().is_some_and(|picker_panel| picker_panel != panel_id) {
            self.material_picker.close();
        }
        if self.banding_picker.panel().is_some_and(|picker_panel| picker_panel != panel_id) {
            self.banding_picker.close();
        }
        if self.fasten_picker.panel().is_some_and(|picker_panel| picker_panel != panel_id) {
            self.fasten_picker.close();
        }
        if self.cutter_picker.panel().is_some_and(|picker_panel| picker_panel != panel_id) {
            self.cutter_picker.close();
        }
        if self.band_add.is_some_and(|(picker_panel, _)| picker_panel != panel_id) {
            self.band_add = None;
        }

        if self.draft.as_ref().is_none_or(|draft| draft.panel != panel_id) {
            self.error = None;
            // A card belongs to the corner it was opened from: another node closes it unwritten.
            self.corner_window = None;
            // A joint belongs to the boards it names: another node keeps the one it picked only while
            // that joint names the new board too, so the card never highlights a joint it does not draw.
            self.joint = self.joint.filter(|joint| {
                session.project().connection(*joint).is_some_and(|connection| connection.joins(panel_id))
            });
            self.draft = session.project().panel(panel_id).map(Draft::from_panel);
        }
        if self.material.as_ref().is_none_or(|state| state.panel != panel_id) {
            self.material = session.project().panel(panel_id).map(MaterialDraft::read);
        }
        let Some(panel) = session.project().panel(panel_id) else {
            self.draft = None;
            self.material = None;
            self.error = None;
            ui.label(Message::SelectNodeInTree.text(lang));
            return PanelAction::None;
        };
        if let Some(state) = self.material.as_mut() {
            state.sync(panel);
        }
        if self.draft.is_none() {
            ui.label(Message::SelectNodeInTree.text(lang));
            return PanelAction::None;
        }
        if !single_selection {
            ui.label(RichText::new(Message::PanelMultiSelect.text(lang)).color(theme::text_dim(ui)));
            return PanelAction::None;
        }
        // Every section reads the class through this one value, so the size fields, the shape, the
        // banding and the machining menu cannot disagree about what the same row allows.
        let rules = NodeRules::of(session.project(), panel_id);
        // The panel's own type names its ends; the class code is the fallback for a raw-created or
        // imported board that still carries the default shelf kind (U140).
        self.kind = PanelType::of_panel(panel, session.project().class(panel_id));

        let mut actions = Vec::new();
        let mut machining_actions: Vec<MachiningAction> = Vec::new();
        let mut joint_actions: Vec<crate::joints::JointAction> = Vec::new();
        let mut named_joint: Option<Id> = None;
        let mut errors = Vec::new();
        let mut contour_request = PanelAction::None;
        let panel_entry = ContourEntry::of(contour_target, ContourTarget::Panel(panel_id), single_selection);
        let diagnostics = session.panel_diagnostics(panel_id);
        let geometry = session.panel_geometry(panel_id).ok();
        let thickness = geometry.as_ref().map_or_else(|| panel.last_known_thickness(), PanelGeometry::thickness);
        // One context for the two lists of records a panel carries: what is cut out of the board and
        // what is screwed into it (O14). They are drawn in two places by the card's reading order
        // (U150), so the context is built once before either of them.
        let context = crate::machining::CardContext {
            panel_id,
            panel,
            thickness,
            geometry: geometry.as_ref(),
            diagnostics: &diagnostics,
            catalogue: session.catalogue(),
            project: session.project(),
            contour_target,
            single_selection,
            rules,
        };
        let counts = PanelCounts::of(session, panel_id, panel);
        let summary = PanelSummary::of(session, panel, thickness, counts, lang);
        let has_diagnostics = !diagnostics.is_empty();
        if self.category == PanelCategory::Diagnostics && !has_diagnostics {
            self.category = PanelCategory::Dimensions;
        }
        let category = self.category;

        match category {
            PanelCategory::Dimensions => {
                let Some(draft) = self.draft.as_mut() else {
                    ui.label(Message::SelectNodeInTree.text(lang));
                    return PanelAction::None;
                };
                let live_size = panel.nominal_size();
                let live_bend = panel.bend();
                let is_contour = panel.is_contour();
                if is_contour {
                    ui.label(Message::PanelContourSetsSize.text(lang));
                } else if live_bend.is_some() {
                    // The developed size follows the bend form; the numbers stay visible and the
                    // bend section below edits the form that derives them.
                    let size = live_size;
                    labeled(ui, Message::Length.text(lang), |ui| {
                        ui.label(size.length().to_string());
                    });
                    labeled(ui, Message::Width.text(lang), |ui| {
                        ui.label(size.width().to_string());
                    });
                    ui.label(RichText::new(Message::BentSizeHint.text(lang)).color(theme::text_dim(ui)));
                } else {
                    // The class says which sides of the size a person may change; a field the class
                    // fixes stays visible as the current value and says why it cannot move.
                    let editable = [rules.may_resize(Dimension::Length), rules.may_resize(Dimension::Width)];
                    let mut commit = None;
                    for (index, (label, value)) in
                        [(Message::Length.text(lang), &mut draft.length), (Message::Width.text(lang), &mut draft.width)]
                            .into_iter()
                            .enumerate()
                    {
                        let allowed = editable.get(index).copied().unwrap_or(false);
                        labeled(ui, label, |ui| {
                            ui.add_enabled_ui(allowed, |ui| {
                                let outcome = Scrub::new(value)
                                    .speed(0.5)
                                    .range(1.0..=MAX_SIZE_MM)
                                    .decimals(3)
                                    .unit("mm")
                                    .parse(scrub::parse_millimetres)
                                    .policy(CommitPolicy::OnRelease)
                                    .edit(fresh)
                                    .show(ui);
                                if let Some(message) = outcome.error {
                                    errors.push(message.text(lang).to_owned());
                                }
                                if let Some(scope) = outcome.cancelled {
                                    actions.push(Action::CancelEdit(scope));
                                }
                                if outcome.commit {
                                    commit = outcome.scope;
                                }
                            });
                        });
                    }
                    if editable.iter().any(|allowed| !allowed) {
                        let message = if rules.extent() == Extent::None {
                            Message::PanelClassSizeFixed
                        } else {
                            Message::PanelClassLengthOnly
                        };
                        ui.label(message.text(lang));
                    }
                    if let Some(scope) = commit {
                        match (scrub::millimetres(draft.length), scrub::millimetres(draft.width)) {
                            (Some(length), Some(width)) => match PanelNominalSize::new(length, width) {
                                Ok(nominal_size) if nominal_size != live_size => {
                                    actions.push(Action::Resize { panel: panel_id, nominal_size, scope });
                                }
                                Ok(_) => {}
                                Err(error) => errors.push(error.to_string()),
                            },
                            _ => errors.push(Message::LengthErrorOutOfRange.text(lang).to_owned()),
                        }
                    }
                }
                // A plinth shows its kind next to its nominal size: K3's three panel heights or the
                // furniture profile, and picking one swaps the entity in place (N43, ADR 0355).
                let mut plinth_errors = Vec::new();
                crate::plinth_row::kind_row(ui, session, panel_id, &mut plinth_errors);
                errors.extend(plinth_errors);
                // A flat board carries no make-bent control: bending is the standalone bent-panel
                // tool's job. Only a panel whose bend already exists shows its form and removal.
                if live_bend.is_some() {
                    show_bend(ui, session, panel_id, live_size, live_bend, fresh, &mut self.bent_error);
                }
                ui.add_space(theme::STEP * 2.0);
                ui.separator();
                summary.show(ui, lang);
            }
            PanelCategory::Material => {
                if let Some(state) = self.material.as_mut() {
                    let board = MaterialView { session, panel, effective: thickness };
                    show_material(ui, board, state, fresh, &mut errors, &mut actions);
                }
                ui.add_space(theme::STEP * 2.0);
                ui.label(RichText::new(Message::SectionSurface.text(lang)).color(theme::text_dim(ui)));
                if let Some(material) = crate::material_slot::field(ui, session, panel_id, panel.render_material()) {
                    actions.push(Action::SetSurface { panel: panel_id, material });
                }
                direction_field(ui, lang, panel_id, panel.decor_direction(), &mut actions);
                let placed = decor_mapping::section(ui, session, panel_id, panel.decor(), fresh);
                if let Some(scope) = placed.cancelled {
                    actions.push(Action::CancelEdit(scope));
                }
                if let Some(error) = placed.error {
                    errors.push(error);
                }
                if let Some(edit) = placed.edit {
                    actions.push(Action::SetDecor { panel: panel_id, edit });
                }
            }
            PanelCategory::Shape => {
                category_header(ui, PanelCategory::Shape, counts.profiles, lang);
                ui.add_space(theme::STEP);
                summary.show(ui, lang);
                ui.separator();
                contour_request = self.show_shape(ui, panel_id, panel, panel_entry, rules, fresh, &mut actions);
            }
            PanelCategory::Banding => {
                category_header(ui, PanelCategory::Banding, counts.bandings, lang);
                ui.add_space(theme::STEP);
                self.show_bands(ui, session, panel_id, panel, rules, &mut actions);
            }
            PanelCategory::Machining => {
                category_header(ui, PanelCategory::Machining, counts.operations, lang);
                ui.add_space(theme::STEP);
                if let Some(machining) = self.machining.show(ui, &context, &mut machining_actions, Group::Cuts) {
                    contour_request = PanelAction::StartCutoutContour { panel: panel_id, machining };
                }
                if let Some(open) = self.machining.take_cutter_open() {
                    self.cutter_picker.open(open.panel, open.machining, open.current);
                }
                // Cutting by a drawn contour is a rare, separate drawing tool: it stays at the bottom
                // of the family in a folded row instead of standing above the panel's own cuts.
                let cutout_admitted =
                    operation_of(MachiningKind::Cutout).is_none_or(|operation| rules.admits(operation));
                section(ui, "panel.machining.cutout_tool", Message::CutoutByContour.text(lang), false, |ui| {
                    let button =
                        ui.add_enabled(cutout_admitted, egui::Button::new(Message::CutoutByContour.text(lang)));
                    let button = if cutout_admitted {
                        button.on_hover_text(Message::CutoutByContourHint.text(lang))
                    } else {
                        button.on_disabled_hover_text(Message::CutoutNeedsOperation.text(lang))
                    };
                    if button.clicked() {
                        contour_request = PanelAction::StartCutoutDrawing { panel: panel_id };
                    }
                });
            }
            PanelCategory::Fasteners => {
                category_header(ui, PanelCategory::Fasteners, counts.fasteners, lang);
                ui.add_space(theme::STEP);
                let mut add_fastener = None;
                let response = ui.button(Message::AddFastenerLine.text(lang));
                if response.clicked() {
                    add_fastener = Some(response.rect);
                }
                ui.add_space(theme::STEP);
                // The joints that name this board come first: a joint is the record behind a run, and
                // a row of fasteners a person authored sits under it (K13, `docs/domain/fasteners.md` §5).
                let joints = crate::joints::rows(session, panel_id, lang);
                if !joints.is_empty() {
                    if let Some(named) = crate::joints::show(ui, lang, &joints, self.joint, &mut joint_actions) {
                        self.joint = Some(named);
                        named_joint = Some(named);
                    }
                    ui.add_space(4.0);
                }
                self.machining.show(ui, &context, &mut machining_actions, Group::Fasteners);
                let fastener_request = self.machining.take_fastener_open().or_else(|| {
                    add_fastener.map(|anchor| crate::machining::FastenerOpen {
                        panel: panel_id,
                        machining: None,
                        anchor,
                    })
                });
                if let Some(request) = fastener_request
                    && let Some(window) = FastenWindow::open(session, request.panel, request.machining, request.anchor)
                {
                    self.corner_window = None;
                    self.fasten_window = Some(window);
                }
            }
            PanelCategory::Placement | PanelCategory::Properties => {
                // The editor draws the placement and properties families itself, outside PanelCard.
            }
            PanelCategory::Diagnostics => self.show_diagnostics(ui, &diagnostics),
        }

        if let Some(error) = &self.error {
            ui.separator();
            ui.colored_label(theme::danger(ui), error);
        }
        if !errors.is_empty() {
            self.error = Some(errors.join("\n"));
            ui.ctx().request_repaint();
            return contour_request;
        }
        if !actions.is_empty() {
            self.error = None;
            for action in actions {
                if let Action::OpenMaterialPicker { panel, material } = action {
                    self.material_picker.open(panel, material);
                    continue;
                }
                if let Action::OpenBandingPicker { panel, target, current } = action {
                    self.banding_picker.open(panel, target, current);
                    continue;
                }
                if let Err(error) = run_action(session, &action) {
                    self.error = Some(error);
                    break;
                }
                if matches!(action, Action::ToContour { .. }) {
                    contour_request = PanelAction::StartContour;
                }
                if matches!(action, Action::Resize { .. }) {
                    self.draft = None;
                }
            }
            ui.ctx().request_repaint();
        }
        if !joint_actions.is_empty() {
            if self.error.is_none() {
                for action in &joint_actions {
                    if let Err(error) = crate::joints::run(session, action) {
                        self.error = Some(error);
                        break;
                    }
                }
            }
            ui.ctx().request_repaint();
        }
        if !machining_actions.is_empty() {
            if self.error.is_none() {
                for action in &machining_actions {
                    if let Err(error) = self.machining.run_action(session, action) {
                        self.error = Some(error);
                        break;
                    }
                }
            }
            ui.ctx().request_repaint();
        }
        // The row a person clicked is a pick, not an edit: it goes back to the editor, which keeps the
        // one selection the viewport and the card share (U159).
        if let Some(joint) = named_joint {
            return PanelAction::SelectJoint(joint);
        }
        contour_request
    }

    /// Opens the material picker for `panel`, on its current material (used by a shot that opens the
    /// browser without a pointer).
    pub(crate) fn open_material_picker(&mut self, panel: Id, material: Option<ItemId>) {
        self.material_picker.open(panel, material);
    }

    /// Draws the open material picker over the scene and writes the one command its choice asks for.
    ///
    /// The picker is chrome drawn after the workspace, like the parameter card (ADR 0292): its
    /// rectangle reaches `Chrome::covers` through the shell, and a selected row dispatches the same
    /// `panel.material.set` the card has always dispatched (U141).
    pub(crate) fn show_material_picker(&mut self, ctx: &egui::Context, session: &mut Session, scene: egui::Rect) {
        if let Some(panel) = self.material_picker.panel()
            && session.project().panel(panel).is_none()
        {
            self.material_picker.close();
            return;
        }
        if let Some(panel) = self.material_picker.panel() {
            let target = session.project().node(panel).map(|node| node.name().to_owned());
            self.material_picker.set_target(target);
        }
        if let Some((panel, material)) = self.material_picker.show(ctx, session.catalogue(), scene) {
            let result = json(&PanelMaterialSet { panel, material }).and_then(|params| {
                dispatch_command(session, MATERIAL_SET_ID, &params).map_err(|error| error.to_string())
            });
            self.error = result.err();
        }
    }

    /// The rectangle the material picker covered last frame, for `Chrome::covers`.
    pub(crate) fn material_picker_rect(&self) -> Option<egui::Rect> {
        self.material_picker.rect()
    }

    /// Whether the material picker is up, so the window keeps the keys for it.
    pub(crate) fn material_picker_is_open(&self) -> bool {
        self.material_picker.is_open()
    }

    /// Draws the banding picker over the scene and writes the one command its choice asks for.
    ///
    /// A band row's choice dispatches that row's existing set command with its `included_in_size`;
    /// the Add target only remembers the chosen material so the card can show the record and add a
    /// segment with it (U258).
    pub(crate) fn show_banding_picker(&mut self, ctx: &egui::Context, session: &mut Session, scene: egui::Rect) {
        if let Some(panel) = self.banding_picker.panel()
            && session.project().panel(panel).is_none()
        {
            self.banding_picker.close();
            return;
        }
        if let Some(panel) = self.banding_picker.panel() {
            let target = session.project().node(panel).map(|node| node.name().to_owned());
            self.banding_picker.set_target(target);
        }
        if let Some((panel, target, material)) = self.banding_picker.show(ctx, session.catalogue(), scene) {
            let result = match target {
                BandingTarget::Add => {
                    self.band_add = Some((panel, material));
                    Ok(())
                }
                BandingTarget::Edge(edge) => {
                    let included_in_size = session
                        .project()
                        .panel(panel)
                        .and_then(|panel| {
                            panel
                                .edge_banding()
                                .iter()
                                .find(|band| band.edge() == edge)
                                .map(EdgeBanding::included_in_size)
                        })
                        .unwrap_or(false);
                    json(&PanelEdgeBandingSet { panel, edge, material, included_in_size }).and_then(|params| {
                        dispatch_command(session, EDGE_BANDING_SET_ID, &params)
                            .map(|_| ())
                            .map_err(|error| error.to_string())
                    })
                }
                BandingTarget::Corner(corner) => {
                    let included_in_size = session
                        .project()
                        .panel(panel)
                        .and_then(|panel| panel.corner_banding_at(corner))
                        .map(|band| band.included_in_size())
                        .unwrap_or(false);
                    json(&PanelCornerBandingSet { panel, corner, material, included_in_size }).and_then(|params| {
                        dispatch_command(session, CORNER_BANDING_SET_ID, &params)
                            .map(|_| ())
                            .map_err(|error| error.to_string())
                    })
                }
                BandingTarget::Ring(segment) => {
                    let included_in_size = session
                        .project()
                        .panel(panel)
                        .and_then(|panel| panel.ring_banding_at(segment))
                        .map(|band| band.included_in_size())
                        .unwrap_or(false);
                    json(&PanelRingBandingSet { panel, segment, material, included_in_size }).and_then(|params| {
                        dispatch_command(session, RING_BANDING_SET_ID, &params)
                            .map(|_| ())
                            .map_err(|error| error.to_string())
                    })
                }
            };
            self.error = result.err();
        }
    }

    /// The rectangle the banding picker covered last frame, for `Chrome::covers`.
    pub(crate) fn banding_picker_rect(&self) -> Option<egui::Rect> {
        self.banding_picker.rect()
    }

    /// Whether the banding picker is up, so the window keeps the keys for it.
    pub(crate) fn banding_picker_is_open(&self) -> bool {
        self.banding_picker.is_open()
    }

    /// Draws the fastener picker over the scene and puts a picked record into the open card's draft.
    ///
    /// The pick writes nothing: the card's Apply still writes the one command, so Escape closes the
    /// browser and leaves the draft as it was (U259).
    pub(crate) fn show_fasten_picker(&mut self, ctx: &egui::Context, session: &mut Session, scene: egui::Rect) {
        if self.fasten_window.is_none() {
            self.fasten_picker.close();
            return;
        }
        if let Some(panel) = self.fasten_picker.panel()
            && session.project().panel(panel).is_none()
        {
            self.fasten_picker.close();
            return;
        }
        if let Some(panel) = self.fasten_picker.panel() {
            let target = session.project().node(panel).map(|node| node.name().to_owned());
            self.fasten_picker.set_target(target);
        }
        if let Some((panel, fastener)) = self.fasten_picker.show(ctx, session.catalogue(), scene)
            && let Some(window) = self.fasten_window.as_mut().filter(|window| window.panel == panel)
        {
            window.draft.fastener = fastener;
        }
    }

    /// The rectangle the fastener picker covered last frame, for `Chrome::covers`.
    pub(crate) fn fasten_picker_rect(&self) -> Option<egui::Rect> {
        self.fasten_picker.rect()
    }

    /// Whether the fastener picker is up, so the window keeps the keys for it.
    pub(crate) fn fasten_picker_is_open(&self) -> bool {
        self.fasten_picker.is_open()
    }

    /// Draws the cutter browser over the scene and writes the picked router into the milling
    /// record through `panel.machining.update`, keeping its depth and offset (U260).
    pub(crate) fn show_cutter_picker(&mut self, ctx: &egui::Context, session: &mut Session, scene: egui::Rect) {
        if let Some(panel) = self.cutter_picker.panel()
            && let Some(machining) = self.cutter_picker.machining()
            && session
                .project()
                .panel(panel)
                .and_then(|panel| panel.machining_by_id(machining))
                .is_none_or(|record| !matches!(record.params(), MachiningParams::Milling(_)))
        {
            self.cutter_picker.close();
            return;
        }
        if let Some(panel) = self.cutter_picker.panel() {
            let target = session.project().node(panel).map(|node| node.name().to_owned());
            self.cutter_picker.set_target(target);
        }
        if let Some((panel, machining, cutter)) = self.cutter_picker.show(ctx, session.catalogue(), scene) {
            let result = (|| -> Result<(), String> {
                let panel_ref = session
                    .project()
                    .panel(panel)
                    .ok_or_else(|| Message::SelectNodeInTree.text(crate::language(ctx)).to_owned())?;
                let record = panel_ref
                    .machining_by_id(machining)
                    .ok_or_else(|| Message::MachiningRecordGone.text(crate::language(ctx)).to_owned())?;
                let MachiningParams::Milling(milling) = record.params() else {
                    return Err(Message::MachiningRecordGone.text(crate::language(ctx)).to_owned());
                };
                let request = PanelMachiningUpdate {
                    panel,
                    machining,
                    anchor: record.anchor(),
                    params: MachiningParams::Milling(Milling::new(cutter, milling.offset())),
                };
                let params = json(&request)?;
                dispatch_command(session, MACHINING_UPDATE_ID, &params).map(|_| ()).map_err(|error| error.to_string())
            })();
            self.error = result.err();
        }
    }

    /// The rectangle the cutter browser covered last frame, for `Chrome::covers`.
    pub(crate) fn cutter_picker_rect(&self) -> Option<egui::Rect> {
        self.cutter_picker.rect()
    }

    /// Whether the cutter browser is up, so the window keeps the keys for it.
    pub(crate) fn cutter_picker_is_open(&self) -> bool {
        self.cutter_picker.is_open()
    }

    /// Mirrors the joint the selection names, so the row it belongs to answers the card.
    ///
    /// The editor hands the selection's answer here before every draw: one place decides which joint
    /// is named — a click in the viewport, a click on a row or the undo that took the joint away — and
    /// the card only reads it (U159).
    pub(crate) fn named(&mut self, joint: Option<Id>) {
        self.joint = joint;
    }

    /// Draws the outline section and reports a contour-edit request.
    ///
    /// A contour panel has no rectangle corners or bows: its ring is the outline, so the card shows
    /// the ring summary and the entry point into the viewport edit mode instead.
    #[allow(clippy::too_many_arguments)]
    fn show_shape(
        &mut self,
        ui: &mut Ui,
        panel_id: Id,
        panel: &Panel,
        entry: ContourEntry,
        rules: NodeRules,
        _fresh: EditScope,
        actions: &mut Vec<Action>,
    ) -> PanelAction {
        let lang = crate::language(ui.ctx());
        if !rules.admits(Operation::Contour) {
            ui.label(Message::PanelClassNoContour.text(lang));
            return PanelAction::None;
        }
        let mut request = PanelAction::None;
        ui.label(RichText::new(Message::SectionOutline.text(lang)).color(theme::text_dim(ui)));
        {
            if panel.is_contour() {
                if let Some(contour) = panel.outline_contour() {
                    let segments = contour.segments().len();
                    let arcs = contour.segments().filter(|segment| segment.is_arc()).count();
                    let counted = Message::counted(
                        segments,
                        Message::PanelContourRingOne,
                        Message::PanelContourRingFew,
                        Message::PanelContourRingMany,
                    );
                    ui.label(counted.text(lang));
                    if arcs > 0 {
                        ui.label(Message::ArcsCount.with(lang, [arcs]));
                    }
                }
                if contour_entry(ui, entry, Message::ContourReshapeHint) {
                    request = PanelAction::StartContour;
                }
            } else {
                self.show_outline(ui, panel_id, panel);
                ui.add_space(4.0);
                if contour_entry(ui, entry, Message::BakeOutlineHint) {
                    actions.push(Action::ToContour { panel: panel_id });
                }
            }
        }
        // The outline is the primary family. The end treatments and profiles sit under it in the
        // order a board is finished: saw trims, edge profiles, bevels, then the rare bowed ends; each
        // is folded closed so the shape family opens as the outline alone. A ring has no nominal ends,
        // so trims and bows are not offered on a contour panel.
        let trims = panel.trims().as_array().iter().filter(|trim| !trim.is_zero()).count();
        if !panel.is_contour() {
            ui.add_space(theme::STEP * 2.0);
            section(ui, "panel.shape.trims", section_title(Message::SectionEndTrims, trims, lang), false, |ui| {
                self.show_end_trims(ui, panel_id, panel, actions);
            });
        }
        ui.add_space(theme::STEP * 2.0);
        let profiles = panel.edge_profiles().len();
        let mut open_banding = false;
        section(ui, "panel.shape.profiles", section_title(Message::SectionProfiles, profiles, lang), false, |ui| {
            open_banding = self.show_profiles(ui, panel_id, panel, actions);
        });
        if open_banding {
            self.category = PanelCategory::Banding;
        }
        ui.add_space(theme::STEP * 2.0);
        let bevels = panel.bevels().len();
        section(ui, "panel.shape.bevels", section_title(Message::SectionBevels, bevels, lang), false, |ui| {
            self.show_bevels(ui, panel_id, panel, actions);
        });
        if !panel.is_contour() {
            ui.add_space(theme::STEP * 2.0);
            let bows = panel.edge_bows().len();
            section(ui, "panel.shape.bows", section_title(Message::SectionBowedEdges, bows, lang), false, |ui| {
                self.show_bowed_edges(ui, panel_id, panel, actions);
            });
        }
        request
    }

    /// Draws one signed number per nominal end: the saw's cut made after a board is sized (ADR 0240).
    ///
    /// A contour panel has no rectangle ends, so its card says where the numbers live instead.
    fn show_end_trims(&self, ui: &mut Ui, panel_id: Id, panel: &Panel, actions: &mut Vec<Action>) {
        let lang = crate::language(ui.ctx());
        let kind = self.kind;
        for edge in RectEdge::ALL {
            let edge_id = edge.id();
            let current = panel.trims().get(edge_id);
            let mut trim = None;
            labeled(ui, edge_row_label(kind, edge, lang), |ui| {
                let (committed, _) = millimetre_field(ui, current, -MAX_TRIM_MM..=MAX_TRIM_MM);
                trim = committed.and_then(signed_length);
            });
            if let Some(trim) = trim
                && trim != current
            {
                actions.push(Action::SetTrim { panel: panel_id, edge: edge_id, trim });
            }
        }
    }

    /// Draws one row per straight outline edge that can take an end bevel.
    ///
    /// A bowed edge and an arc segment are left out: their end face is curved, and the command
    /// would refuse them. A field at zero clears the bevel, which is the same gesture as the
    /// *Clear* button, so an unset edge needs no second control.
    fn show_bevels(&self, ui: &mut Ui, panel_id: Id, panel: &Panel, actions: &mut Vec<Action>) {
        let lang = crate::language(ui.ctx());
        let kind = self.kind;
        for (source, _) in bevel_sources(panel, kind, lang) {
            let current = panel.bevel_at(source);
            labeled(ui, edge_ref_label(kind, source, lang), |ui| {
                let (committed, _) = degrees_field(
                    ui,
                    current.map_or(Degrees::ZERO, |bevel| bevel.angle()),
                    0.0..=MAX_BEVEL_ANGLE.degrees_f64() - 0.1,
                );
                if let Some(degrees) = committed.and_then(angle_in_band) {
                    if degrees == Degrees::ZERO {
                        if current.is_some() {
                            actions.push(Action::ClearBevel { panel: panel_id, source });
                        }
                    } else if current.is_none_or(|bevel| bevel.angle() != degrees) {
                        actions.push(Action::SetBevel { panel: panel_id, source, angle: degrees });
                    }
                }
                if current.is_some() && ui.button(Message::Clear.text(lang)).clicked() {
                    actions.push(Action::ClearBevel { panel: panel_id, source });
                }
            });
        }
    }

    /// Draws one group per profile target: the whole contour and each outline edge or ring segment.
    ///
    /// The radius fields edit K3's rT (face A) and rB (face F); a pair of zeros clears the profile,
    /// the same gesture as the *Clear* button. An existing profile also shows its shift coefficient,
    /// partial span and finish section. Every field uses the shared inspector column, and the small
    /// bar beside the target's name is the section across the end.
    fn show_profiles(&mut self, ui: &mut Ui, panel_id: Id, panel: &Panel, actions: &mut Vec<Action>) -> bool {
        let lang = crate::language(ui.ctx());
        let kind = self.kind;
        let mut open_banding = false;
        for (target, label) in profile_targets(panel, lang, kind) {
            let current = panel.profile_on(target);
            if let Some(block) = profile_block(panel, target) {
                ui.label(RichText::new(&label));
                ui.add(
                    egui::Label::new(RichText::new(profile_block_reason(block).text(lang)).color(theme::warn(ui)))
                        .wrap(),
                );
                match block {
                    ProfileBlock::Bevel(source) | ProfileBlock::WholeContourBevel(source) => {
                        if ui.button(Message::ProfileClearBevel.text(lang)).clicked() {
                            actions.push(Action::ClearBevel { panel: panel_id, source });
                        }
                    }
                    ProfileBlock::WholeContourOverlap(other) => {
                        if ui.button(Message::Clear.text(lang)).clicked() {
                            actions.push(Action::ClearProfile { panel: panel_id, target: other });
                        }
                    }
                    ProfileBlock::EdgeUnderWholeContour => {
                        if ui.button(Message::Clear.text(lang)).clicked() {
                            actions.push(Action::ClearProfile { panel: panel_id, target: ProfileTarget::WholeContour });
                        }
                    }
                    ProfileBlock::CutoutUnsupported => {
                        if ui.button(Message::Clear.text(lang)).clicked() {
                            actions.push(Action::ClearProfile { panel: panel_id, target });
                        }
                    }
                    ProfileBlock::Limit => {}
                }
                ui.add_space(theme::STEP * 2.0);
                continue;
            }
            let mut opened = false;
            let mut cleared = false;
            let row_rect = ui
                .horizontal(|ui| {
                    ui.label(RichText::new(&label));
                    let clear_width = if current.is_some() { 24.0 + ui.spacing().item_spacing.x } else { 0.0 };
                    let width = (ui.available_width() - clear_width).max(80.0);
                    let summary = current.map_or_else(
                        || Message::ProfileNone.text(lang).to_owned(),
                        |profile| profile_summary(profile, lang),
                    );
                    let button = ui
                        .add(
                            egui::Button::new(RichText::new(summary.clone()))
                                .truncate()
                                .min_size(egui::vec2(width, 24.0)),
                        )
                        .on_hover_text(summary);
                    let named = Message::ProfileWith.with(lang, [label.as_str()]);
                    button.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, ui.is_enabled(), named.clone())
                    });
                    if button.clicked() {
                        opened = true;
                    }
                    if current.is_some() {
                        let clear =
                            crate::icons::icon_button(ui, crate::icons::actions::REMOVE, Message::Clear.text(lang));
                        if clear.clicked() {
                            cleared = true;
                        }
                    }
                })
                .response
                .rect;
            if cleared {
                actions.push(Action::ClearProfile { panel: panel_id, target });
            }
            if opened {
                let edge = self.panel_rect.map_or(row_rect.left(), |panel| panel.left());
                let anchor =
                    egui::Rect::from_min_max(egui::pos2(edge, row_rect.top()), egui::pos2(edge, row_rect.bottom()));
                self.corner_window = None;
                self.fasten_window = None;
                self.profile_window = Some(ProfileWindow::open(panel_id, target, current, anchor));
            }
            let banded_clear = match target {
                ProfileTarget::Edge { source } if panel.has_band_on(source) => Some(source),
                _ => None,
            };
            if let Some(source) = banded_clear {
                ui.add(
                    egui::Label::new(RichText::new(Message::ProfileBandTrimmed.text(lang)).color(theme::text_dim(ui)))
                        .wrap(),
                );
                ui.horizontal(|ui| {
                    if ui.button(Message::ProfileClearBand.text(lang)).clicked() {
                        match source {
                            EdgeRef::Rect { edge } => actions.push(Action::ClearBand { panel: panel_id, edge }),
                            EdgeRef::Ring { segment } => {
                                actions.push(Action::ClearRingBand { panel: panel_id, segment });
                            }
                        }
                    }
                    if category_link(ui, Message::OpenBanding, Message::OpenBandingHint, lang) {
                        open_banding = true;
                    }
                });
            } else if target == ProfileTarget::WholeContour && panel.has_banding() {
                ui.add(
                    egui::Label::new(
                        RichText::new(Message::ProfileWholeContourBandTrimmed.text(lang)).color(theme::text_dim(ui)),
                    )
                    .wrap(),
                );
                if category_link(ui, Message::OpenBanding, Message::OpenBandingHint, lang) {
                    open_banding = true;
                }
            }
            ui.add_space(theme::STEP * 2.0);
        }
        open_banding
    }

    /// Draws one row per corner: the corner's name and a button carrying its treatment.
    ///
    /// The numbers of a treatment live in the parameter card the button opens (U146, ADR 0292): the
    /// card's column holds a name and one button, and a treatment that grows a third parameter grows
    /// inside the card instead of widening the inspector.
    fn show_outline(&mut self, ui: &mut Ui, panel_id: Id, panel: &Panel) {
        let lang = crate::language(ui.ctx());
        for corner in RectCorner::ALL {
            let corner_id = corner.id();
            let current = panel.corner_feature(corner_id);
            let mode = current.map_or(CornerMode::None, |feature| match feature.feature() {
                CornerFeatureKind::Radius { .. } => CornerMode::Radius,
                CornerFeatureKind::Chamfer { .. } => CornerMode::Chamfer,
            });
            ui.horizontal(|ui| {
                ui.label(Message::CornerWith.with(lang, [corner.label()]));
                let response = ui.button(mode.label().text(lang));
                // The row's label names the numbers the treatment holds, so a maker reads them
                // without opening the card; a corner with no treatment holds none.
                let response = match corner_hover(current, lang) {
                    Some(hint) => response.on_hover_text(hint),
                    None => response,
                };
                // The accessible name carries the corner, so a screen reader — and a test aiming a
                // press — hears which of the four buttons this one is, not four times "None".
                let named = corner_segment_label(panel, corner_id, lang);
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::accesskit::Role::Button, ui.is_enabled(), named.clone())
                });
                if response.clicked() {
                    // The card stands beside the inspector, not on it: its right edge is the
                    // panel's left edge, so it floats over the scene whatever the layer order does.
                    let edge = self.panel_rect.map_or(response.rect.left(), |panel| panel.left());
                    let anchor = egui::Rect::from_min_max(
                        egui::pos2(edge, response.rect.top()),
                        egui::pos2(edge, response.rect.bottom()),
                    );
                    self.fasten_window = None;
                    self.profile_window = None;
                    self.corner_window = Some(CornerWindow::open(panel_id, corner_id, current, anchor));
                }
            });
        }
    }

    /// The rectangle the open operation card covered last frame, for `Chrome::covers`.
    pub(crate) fn operation_rect(&self) -> Option<egui::Rect> {
        self.corner_window
            .as_ref()
            .and_then(|window| window.card.rect())
            .or_else(|| self.profile_window.as_ref().and_then(|window| window.card.rect()))
            .or_else(|| (!self.fasten_picker_is_open()).then(|| self.fasten_window.as_ref()?.card.rect()).flatten())
    }

    /// Whether an operation card is up, so the window keeps the keys for it.
    pub(crate) fn operation_is_open(&self) -> bool {
        self.corner_window.as_ref().is_some_and(|window| window.card.is_open())
            || self.profile_window.as_ref().is_some_and(|window| window.card.is_open())
            || self.fasten_window.as_ref().is_some_and(|window| window.card.is_open())
    }

    /// Draws the open corner parameter card and dispatches the one command its confirm asks for.
    ///
    /// The shell draws this every frame after the inspector, so the card outlives a fold of the
    /// panel it was opened from and `Chrome::covers` can name the rectangle it took (ADR 0080). The
    /// card is never drawn from inside the panel's scroller: it floats over the scene.
    pub(crate) fn show_corner_card(&mut self, ctx: &egui::Context, session: &mut Session, viewport: egui::Rect) {
        if let Some(mut window) = self.corner_window.take() {
            // A panel that is no longer in the document closes its card: there is nothing left to treat.
            if let Some(panel) = session.project().panel(window.panel) {
                let limits = corner_limits(panel, window.corner);
                let lang = crate::language(ctx);
                let title = Message::CornerWith.with(lang, [corner_name(window.corner, lang).as_str()]);
                let mut card = std::mem::take(&mut window.card);
                let outcome = card.show(ctx, viewport, title, |ui| window.fields(ui, lang, limits));
                window.card = card;
                let keep = match outcome {
                    Outcome::Confirmed => match window.commit(session, lang) {
                        Ok(()) => false,
                        Err(sentence) => {
                            window.error = Some(sentence);
                            true
                        }
                    },
                    Outcome::Cancelled => false,
                    Outcome::None => true,
                };
                if keep {
                    self.corner_window = Some(window);
                }
            }
        }
        self.show_profile_card(ctx, session, viewport);
        self.show_fasten_card(ctx, session, viewport);
    }

    /// Draws the open end-profile card and writes its one command on confirm.
    fn show_profile_card(&mut self, ctx: &egui::Context, session: &mut Session, viewport: egui::Rect) {
        let Some(mut window) = self.profile_window.take() else { return };
        let Some(panel) = session.project().panel(window.panel) else { return };
        let kind = PanelType::of_panel(panel, session.project().class(window.panel));
        let thickness = panel.last_known_thickness();
        let lang = crate::language(ctx);
        let label = profile_target_label(kind, window.target, lang);
        let title = Message::ProfileWith.with(lang, [label.as_str()]);
        let mut card = std::mem::take(&mut window.card);
        let outcome = card.show(ctx, viewport, title, |ui| window.fields(ui, lang, thickness));
        window.card = card;
        let keep = match outcome {
            Outcome::Confirmed => match window.commit(session, lang) {
                Ok(()) => false,
                Err(sentence) => {
                    window.error = Some(sentence);
                    true
                }
            },
            Outcome::Cancelled => false,
            Outcome::None => true,
        };
        if keep {
            self.profile_window = Some(window);
        }
    }

    /// Draws the open fastener parameter card and writes its one command on confirm (U147).
    fn show_fasten_card(&mut self, ctx: &egui::Context, session: &mut Session, viewport: egui::Rect) {
        let Some(mut window) = self.fasten_window.take() else {
            self.fasten_picker.close();
            return;
        };
        let exists = session
            .project()
            .panel(window.panel)
            .is_some_and(|panel| window.machining.is_none_or(|id| panel.machining_by_id(id).is_some()));
        if !exists {
            self.fasten_picker.close();
            return;
        }
        // While the browser is up it owns Escape and Enter; the card underneath keeps its draft
        // and reappears when the browser closes.
        if self.fasten_picker.is_open() {
            self.fasten_window = Some(window);
            return;
        }
        let lang = crate::language(ctx);
        let title = Message::MachiningFasten.text(lang).to_owned();
        let mut card = std::mem::take(&mut window.card);
        let geometry = session.panel_geometry(window.panel).ok();
        let model_note = fasten::model_note(session, window.draft.fastener, lang);
        let mut open_picker = false;
        let outcome = match session.project().panel(window.panel) {
            Some(panel) => {
                let project = session.project();
                let catalogue = session.catalogue();
                card.show(ctx, viewport, title, |ui| {
                    open_picker =
                        window.fields(ui, panel, project, catalogue, geometry.as_ref(), model_note.as_deref());
                })
            }
            None => Outcome::Cancelled,
        };
        window.card = card;
        if open_picker {
            self.fasten_picker.open(window.panel, Some(window.draft.fastener));
            self.fasten_window = Some(window);
            return;
        }
        let keep = match outcome {
            Outcome::Confirmed => match window.commit(session, lang) {
                Ok(()) => false,
                Err(sentence) => {
                    window.error = Some(sentence);
                    true
                }
            },
            Outcome::Cancelled => false,
            Outcome::None => true,
        };
        if keep {
            self.fasten_window = Some(window);
        } else {
            self.fasten_picker.close();
        }
    }

    fn show_bowed_edges(&self, ui: &mut Ui, panel_id: Id, panel: &Panel, actions: &mut Vec<Action>) {
        let lang = crate::language(ui.ctx());
        let kind = self.kind;
        for edge in RectEdge::ALL {
            let edge_id = edge.id();
            let current = panel.edge_bow(edge_id);
            labeled(ui, edge_row_label(kind, edge, lang), |ui| {
                let current_sagitta = current.map_or(Length::ZERO, |bow| bow.sagitta());
                let (committed, _) = millimetre_field(ui, current_sagitta, -1_000.0..=1_000.0);
                if let Some(sagitta) = committed.and_then(signed_length) {
                    if sagitta.is_zero() {
                        if current.is_some() {
                            actions.push(Action::ClearBow { panel: panel_id, edge: edge_id });
                        }
                    } else if current.is_none_or(|bow| bow.sagitta() != sagitta) {
                        actions.push(Action::SetBow { panel: panel_id, edge: edge_id, sagitta });
                    }
                }
                if current.is_some() && ui.button(Message::Clear.text(lang)).clicked() {
                    actions.push(Action::ClearBow { panel: panel_id, edge: edge_id });
                }
            });
        }
    }

    fn show_bands(
        &mut self,
        ui: &mut Ui,
        session: &Session,
        panel_id: Id,
        panel: &Panel,
        rules: NodeRules,
        actions: &mut Vec<Action>,
    ) {
        let lang = crate::language(ui.ctx());
        let kind = self.kind;
        let mut open_shape = false;
        let listed = listed_band_sources(panel);
        for source in &listed {
            match *source {
                SegmentSource::Edge(edge) => {
                    if let Some(band) = panel.edge_banding().iter().find(|band| band.edge() == edge) {
                        open_shape |= show_edge_band_row(ui, session, panel, kind, edge, band, actions);
                    }
                }
                SegmentSource::Corner(corner) => {
                    if let Some(band) = panel.corner_banding_at(corner) {
                        open_shape |= show_corner_band_row(ui, session, panel, panel_id, corner, &band, actions);
                    }
                }
                SegmentSource::Ring(segment) => {
                    if let Some(band) = panel.ring_banding_at(segment) {
                        open_shape |= show_ring_band_row(ui, session, panel, panel_id, segment, &band, actions);
                    }
                }
            }
        }

        if !rules.admits(Operation::EdgeBand) {
            ui.add_space(4.0);
            ui.label(Message::PanelClassNoBanding.text(lang));
            if open_shape {
                self.category = PanelCategory::Shape;
            }
            return;
        }

        ui.add_space(4.0);
        let available = available_band_segments(panel);
        if available.is_empty() {
            if open_shape {
                self.category = PanelCategory::Shape;
            }
            return;
        }
        if session.catalogue().bandings().next().is_none() {
            ui.label(Message::AddEdgeMaterial.text(lang));
            if open_shape {
                self.category = PanelCategory::Shape;
            }
            return;
        }
        ui.label(Message::AddBanding.text(lang));
        let chosen = self
            .band_add
            .filter(|(picker_panel, _)| *picker_panel == panel_id)
            .map(|(_, material)| material)
            .filter(|material| session.catalogue().banding(*material).is_some());
        let material_label = match chosen {
            Some(material) => material_name(session, material, lang),
            None => Message::BandingPickerChoose.text(lang).to_owned(),
        };
        let response = ui.add(
            Button::new(RichText::new(material_label))
                .truncate()
                .min_size(egui::vec2(ui.available_width().max(120.0), crate::scrub::FIELD_HEIGHT)),
        );
        if response.on_hover_text(Message::BandingPickerTitle.text(lang)).clicked() {
            actions.push(Action::OpenBandingPicker { panel: panel_id, target: BandingTarget::Add, current: chosen });
        }
        if let Some(material) = chosen {
            if let Some(band) = session.catalogue().banding(material) {
                let size = Message::BandingPickerSize
                    .with(lang, [band.thickness.millimetres_text(), band.width.millimetres_text()]);
                let facts = match band.color.as_deref() {
                    Some(colour) => format!("{size} · {colour}"),
                    None => size,
                };
                ui.label(RichText::new(facts).small().color(theme::text_dim(ui)));
            }
            ui.horizontal_wrapped(|ui| {
                for source in &available {
                    if let Some(conflict) = band_conflict(panel, *source) {
                        ui.label(RichText::new(segment_label(kind, panel, *source, lang)).color(theme::text_dim(ui)));
                        ui.label(RichText::new(band_conflict_message(conflict).text(lang)).color(theme::warn(ui)));
                        if category_link(ui, Message::OpenShape, Message::OpenShapeHint, lang) {
                            open_shape = true;
                        }
                        continue;
                    }
                    let response = ui.button(segment_label(kind, panel, *source, lang));
                    let response = match source {
                        SegmentSource::Edge(edge) => match rect_edge_of(*edge) {
                            Some(edge) => response.on_hover_text(kind.rect_edge_name(edge).text(lang)),
                            None => response,
                        },
                        _ => response,
                    };
                    if response.clicked() {
                        match source {
                            SegmentSource::Edge(edge) => actions.push(Action::SetBand {
                                panel: panel_id,
                                edge: *edge,
                                material,
                                included_in_size: false,
                            }),
                            SegmentSource::Corner(corner) => actions.push(Action::SetCornerBand {
                                panel: panel_id,
                                corner: *corner,
                                material,
                                included_in_size: false,
                            }),
                            SegmentSource::Ring(segment) => actions.push(Action::SetRingBand {
                                panel: panel_id,
                                segment: *segment,
                                material,
                                included_in_size: false,
                            }),
                        }
                    }
                }
            });
        } else {
            ui.label(RichText::new(Message::BandingPickerNeedsMaterial.text(lang)).color(theme::text_dim(ui)));
        }
        if open_shape {
            self.category = PanelCategory::Shape;
        }
    }

    fn show_diagnostics(&self, ui: &mut Ui, diagnostics: &[PanelDiagnostic]) {
        let lang = crate::language(ui.ctx());
        let mut listed = 0;
        for diagnostic in diagnostics {
            if diagnostic_machining(diagnostic).is_some() {
                continue;
            }
            ui.colored_label(theme::danger(ui), diagnostic_message(diagnostic, self.kind, lang));
            listed += 1;
        }
        let bound = diagnostics.len().saturating_sub(listed);
        if bound > 0 {
            let counted = Message::counted(
                bound,
                Message::MachiningIssueOne,
                Message::MachiningIssueFew,
                Message::MachiningIssueMany,
            );
            ui.label(counted.text(lang));
        }
        if listed == 0 && bound == 0 {
            ui.label(Message::NoIssues.text(lang));
        }
    }
}

/// The board the material section draws this frame.
///
/// The record and the effective thickness are resolved once by the card, so the section reads one
/// answer instead of re-deriving them per row.
struct MaterialView<'a> {
    session: &'a Session,
    panel: &'a Panel,
    effective: Length,
}

/// Draws the material section: the side the panel is on, the board's name or record, and the
/// thickness.
///
/// The two positions are the two ways a board's third side is authored, and the document is the
/// truth: a panel with a record opens on «Материал», a board written by thickness opens on
/// «Толщина». Both sides draw one row per fact — the board it is, then how thick — so flipping the
/// switch moves neither an edge nor a row (D8, X153). Flipping writes nothing: the first committed
/// thickness clears the record in the same command, and picking a record on the other side sets it
/// again (D8).
fn show_material(
    ui: &mut Ui,
    board: MaterialView<'_>,
    state: &mut MaterialDraft,
    fresh: EditScope,
    errors: &mut Vec<String>,
    actions: &mut Vec<Action>,
) {
    let MaterialView { session, panel, effective } = board;
    let lang = crate::language(ui.ctx());
    let material = panel.material();
    let record = material.and_then(|id| session.catalogue().board(id));
    let record_name = record.as_ref().map(|board| board.name.clone());
    if let Some(material) = material
        && record.is_none()
    {
        ui.colored_label(theme::danger(ui), Message::PanelMaterialMissingCatalogue.with(lang, [material]));
    }

    let before = state.mode;
    ui.horizontal(|ui| {
        ui.selectable_value(&mut state.mode, BoardMode::Material, Message::SectionMaterial.text(lang));
        ui.selectable_value(&mut state.mode, BoardMode::Thickness, Message::PropertyThickness.text(lang));
    });
    // A panel that still names a record starts the field on the record's own thickness, so the number
    // a person sees when they flip the switch is the board in front of them.
    if before == BoardMode::Material && state.mode == BoardMode::Thickness {
        state.thickness = effective.millimetres_f64();
    }

    // The board's own row: the record picker here on «Материал», the name field below on «Толщина».
    // The switch above already names the side, so the row carries no label and one control fills the
    // column on both sides, one row for one fact (U148).
    if state.mode == BoardMode::Material {
        let selected_text = match material {
            Some(id) => record_name.clone().unwrap_or_else(|| Message::MissingMaterial.with(lang, [id])),
            None => Message::NoMaterial.text(lang).to_owned(),
        };
        // The row is a button naming the current record, and the catalogue browser opens from it
        // (U141): a record named as long as a workshop stocks one neither widens the card nor wraps
        // onto a second line.
        let response = ui.add(
            Button::new(RichText::new(selected_text))
                .truncate()
                .min_size(egui::vec2(ui.available_width(), crate::scrub::FIELD_HEIGHT)),
        );
        if response.on_hover_text(Message::MaterialPickerTitle.text(lang)).clicked() {
            actions.push(Action::OpenMaterialPicker { panel: panel.id(), material });
        }
    }

    // The record's name is the picker's own text, so the Material side draws no second copy of it:
    // the other side's row is the board a person is naming, and only a board written by thickness
    // carries one (D8). Its placeholder names the board an empty name builds — the same message the
    // order package prints — so a maker who types nothing still gets a board that reads as one
    // (U148).
    if state.mode == BoardMode::Thickness {
        let board = scrub::millimetres(state.thickness).unwrap_or(effective);
        let response = ui.add(
            TextEdit::singleline(&mut state.name)
                .hint_text(Message::PanelBoardByThickness.with(lang, [board.millimetres_text()]))
                .desired_width(ui.available_width()),
        );
        // The field commits when it is left, the way a text property does: one write, one undo
        // entry, and no revision for every keystroke.
        if response.lost_focus() && state.name != state.base_name {
            match scrub::millimetres(state.thickness) {
                Some(thickness) => actions.push(Action::SetThickness {
                    panel: panel.id(),
                    thickness,
                    name: state.name.trim().to_owned(),
                    scope: None,
                }),
                None => errors.push(Message::LengthErrorOutOfRange.text(lang).to_owned()),
            }
        }
    }

    labeled(ui, Message::PropertyThickness.text(lang), |ui| {
        if state.mode != BoardMode::Thickness {
            ui.label(effective.to_string());
            return;
        }
        let outcome = Scrub::new(&mut state.thickness)
            .speed(0.5)
            .range(MIN_THICKNESS_MM..=MAX_THICKNESS_MM)
            .decimals(3)
            .unit("mm")
            .parse(scrub::parse_millimetres)
            .policy(CommitPolicy::OnRelease)
            .edit(fresh)
            .show(ui);
        if let Some(message) = outcome.error {
            errors.push(message.text(lang).to_owned());
        }
        if let Some(scope) = outcome.cancelled {
            actions.push(Action::CancelEdit(scope));
        }
        if outcome.commit
            && let Some(thickness) = scrub::millimetres(state.thickness)
            && thickness != panel.last_known_thickness()
        {
            actions.push(Action::SetThickness {
                panel: panel.id(),
                thickness,
                name: state.name.trim().to_owned(),
                scope: outcome.scope,
            });
        }
    });
    if state.mode == BoardMode::Thickness {
        ui.add(
            egui::Label::new(
                RichText::new(Message::PanelThicknessClearsMaterial.text(lang)).small().color(theme::text_dim(ui)),
            )
            .wrap(),
        );
    }
}

/// One numeric bent-panel field: a live scrub over the value, so the slab rebuilds as the number
/// moves inside one undo scope.
fn bent_length_field(
    ui: &mut Ui,
    lang: text::Lang,
    label: Message,
    value_mm: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    fresh: EditScope,
) -> (bool, Option<EditScope>, Option<EditScope>) {
    let mut commit = false;
    let mut scope = None;
    let mut cancelled = None;
    labeled(ui, label.text(lang), |ui| {
        let outcome = Scrub::new(value_mm)
            .speed(0.5)
            .range(range)
            .decimals(3)
            .unit("mm")
            .parse(scrub::parse_millimetres)
            .policy(CommitPolicy::Live)
            .edit(fresh)
            .show(ui);
        if let Some(ended) = outcome.cancelled {
            cancelled = Some(ended);
        }
        if outcome.commit {
            commit = true;
            scope = outcome.scope;
        }
    });
    (commit, scope, cancelled)
}

/// One degree field of a bent wall, live like the lengths.
fn bent_degrees_field(
    ui: &mut Ui,
    lang: text::Lang,
    label: Message,
    value_deg: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    fresh: EditScope,
) -> (bool, Option<EditScope>, Option<EditScope>) {
    let mut commit = false;
    let mut scope = None;
    let mut cancelled = None;
    labeled(ui, label.text(lang), |ui| {
        let outcome = Scrub::new(value_deg)
            .speed(0.2)
            .range(range)
            .decimals(2)
            .unit("°")
            .parse(scrub::parse_degrees)
            .policy(CommitPolicy::Live)
            .edit(fresh)
            .show(ui);
        if let Some(ended) = outcome.cancelled {
            cancelled = Some(ended);
        }
        if outcome.commit {
            commit = true;
            scope = outcome.scope;
        }
    });
    (commit, scope, cancelled)
}

/// Sends `panel.bend.set` for one panel, reporting the command's refusal sentence.
fn set_bend(session: &mut Session, panel_id: Id, form: BentForm, scope: Option<EditScope>) -> Result<(), String> {
    let params = json(&PanelBendSet { panel: panel_id, form })?;
    match scope {
        Some(scope) => dispatch_in(session, scope, BEND_SET_ID, &params).map(|_| ()),
        None => dispatch(session, BEND_SET_ID, &params).map(|_| ()),
    }
}

/// Sends `panel.bend.clear` for one panel, reporting the command's refusal sentence.
fn clear_bend(session: &mut Session, panel_id: Id) -> Result<(), String> {
    let params = json(&PanelBendClear { panel: panel_id })?;
    dispatch(session, BEND_CLEAR_ID, &params).map(|_| ())
}

/// Draws the bend section: the flat/wall/arc choice and the chosen form's fields.
///
/// Only a bent panel draws this section: a flat board has no make-bent conversion here, because
/// bending a board is the standalone `furniture.panels.bent` tool's job (U223). A bent panel's
/// fields edit the operation in place, one command per edit in the shared edit scope, and Flat
/// removes the operation leaving the developed straight board with its bent class cleared.
fn show_bend(
    ui: &mut Ui,
    session: &mut Session,
    panel_id: Id,
    nominal_size: PanelNominalSize,
    current: Option<BentForm>,
    fresh: EditScope,
    error: &mut Option<(Id, String)>,
) {
    let lang = crate::language(ui.ctx());
    if error.as_ref().is_some_and(|(id, _)| *id != panel_id) {
        *error = None;
    }
    ui.add_space(theme::STEP * 2.0);
    ui.label(RichText::new(Message::SectionBend.text(lang)).color(theme::text_dim(ui)));
    if let Some((_, message)) = error.as_ref() {
        ui.colored_label(theme::danger(ui), message);
    }
    let chosen = match current {
        None => 0_u8,
        Some(BentForm::Wall { .. }) => 1,
        Some(BentForm::Arc { .. }) => 2,
    };
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        for (index, label) in [(0_u8, Message::BendFlat), (1, Message::BendWall), (2, Message::BendArc)] {
            if ui.selectable_label(chosen == index, label.text(lang)).clicked() {
                clicked = Some(index);
            }
        }
    });
    if let Some(index) = clicked {
        let result = match index {
            0 => {
                if current.is_some() {
                    clear_bend(session, panel_id)
                } else {
                    Ok(())
                }
            }
            _ => {
                let wanted = if index == 1 { BendKind::Wall } else { BendKind::Arc };
                let current_kind = current.map(|form| match form {
                    BentForm::Wall { .. } => BendKind::Wall,
                    BentForm::Arc { .. } => BendKind::Arc,
                });
                if current_kind == Some(wanted) {
                    Ok(())
                } else {
                    let axis = current.map_or(BendAxis::Y, BentForm::axis);
                    let concave = current.is_some_and(BentForm::concave);
                    match BentForm::fitted(wanted, nominal_size, axis, concave) {
                        Ok(form) => set_bend(session, panel_id, form, None),
                        Err(refusal) => Err(refusal.to_string()),
                    }
                }
            }
        };
        if let Err(message) = result {
            *error = Some((panel_id, message));
        } else {
            *error = None;
        }
        return;
    }
    let Some(form) = current else {
        ui.label(RichText::new(Message::BendFlatHint.text(lang)).color(theme::text_dim(ui)));
        return;
    };
    let mut changed: Option<(BentForm, Option<EditScope>)> = None;
    let cancelled;
    match form {
        BentForm::Wall { leg_a, leg_b, angle, radius, width, symmetric, axis, concave } => {
            let mut leg_a_mm = leg_a.millimetres_f64();
            let mut leg_b_mm = leg_b.millimetres_f64();
            let mut angle_deg = angle.degrees_f64();
            let mut radius_mm = radius.millimetres_f64();
            let mut width_mm = width.millimetres_f64();
            let (a_commit, a_scope, a_cancel) =
                bent_length_field(ui, lang, Message::BentLegA, &mut leg_a_mm, 0.001..=MAX_SIZE_MM, fresh);
            let (b_commit, b_scope, b_cancel) =
                bent_length_field(ui, lang, Message::BentLegB, &mut leg_b_mm, 0.001..=MAX_SIZE_MM, fresh);
            let (ang_commit, ang_scope, ang_cancel) =
                bent_degrees_field(ui, lang, Message::BendAngle, &mut angle_deg, 0.001..=359.999, fresh);
            let (r_commit, r_scope, r_cancel) =
                bent_length_field(ui, lang, Message::BendRadius, &mut radius_mm, 0.001..=MAX_SIZE_MM, fresh);
            let (w_commit, w_scope, w_cancel) =
                bent_length_field(ui, lang, Message::BentWidth, &mut width_mm, 0.001..=MAX_SIZE_MM, fresh);
            cancelled = a_cancel.or(b_cancel).or(ang_cancel).or(r_cancel).or(w_cancel);
            let mut next_symmetric = symmetric;
            let mut next_concave = concave;
            let _ = ui.checkbox(&mut next_symmetric, Message::BentSymmetric.text(lang));
            let _ = ui.checkbox(&mut next_concave, Message::BentConcave.text(lang));
            let next_axis = axis_choice(ui, lang, axis).unwrap_or(axis);
            if let (Some(l1), Some(l2), Some(deg), Some(r), Some(w)) = (
                scrub::millimetres(leg_a_mm),
                scrub::millimetres(leg_b_mm),
                scrub::degrees(angle_deg),
                scrub::millimetres(radius_mm),
                scrub::millimetres(width_mm),
            ) {
                let next = BentForm::Wall {
                    leg_a: l1,
                    leg_b: l2,
                    angle: deg,
                    radius: r,
                    width: w,
                    symmetric: next_symmetric,
                    axis: next_axis,
                    concave: next_concave,
                };
                if next != form {
                    let scope = if a_commit || b_commit || ang_commit || r_commit || w_commit {
                        a_scope.or(b_scope).or(ang_scope).or(r_scope).or(w_scope)
                    } else {
                        None
                    };
                    changed = Some((next, scope));
                }
            }
        }
        BentForm::Arc { chord, sagitta, width, shift, axis, concave } => {
            let mut chord_mm = chord.millimetres_f64();
            let mut sagitta_mm = sagitta.millimetres_f64();
            let mut width_mm = width.millimetres_f64();
            let mut shift_mm = shift.millimetres_f64();
            let (c_commit, c_scope, c_cancel) =
                bent_length_field(ui, lang, Message::BentChord, &mut chord_mm, 0.001..=MAX_SIZE_MM, fresh);
            let (s_commit, s_scope, s_cancel) =
                bent_length_field(ui, lang, Message::BendSagitta, &mut sagitta_mm, 0.001..=MAX_SIZE_MM, fresh);
            let (w_commit, w_scope, w_cancel) =
                bent_length_field(ui, lang, Message::BentWidth, &mut width_mm, 0.001..=MAX_SIZE_MM, fresh);
            let (t_commit, t_scope, t_cancel) =
                bent_length_field(ui, lang, Message::BentShift, &mut shift_mm, -MAX_SIZE_MM..=MAX_SIZE_MM, fresh);
            cancelled = c_cancel.or(s_cancel).or(w_cancel).or(t_cancel);
            let mut next_concave = concave;
            let _ = ui.checkbox(&mut next_concave, Message::BentConcave.text(lang));
            let next_axis = axis_choice(ui, lang, axis).unwrap_or(axis);
            if let (Some(c), Some(h), Some(w), Some(t)) = (
                scrub::millimetres(chord_mm),
                scrub::millimetres(sagitta_mm),
                scrub::millimetres(width_mm),
                scrub::millimetres(shift_mm),
            ) {
                let next =
                    BentForm::Arc { chord: c, sagitta: h, width: w, shift: t, axis: next_axis, concave: next_concave };
                if next != form {
                    let scope = if c_commit || s_commit || w_commit || t_commit {
                        c_scope.or(s_scope).or(w_scope).or(t_scope)
                    } else {
                        None
                    };
                    changed = Some((next, scope));
                }
            }
        }
    }
    if let Some((next, scope)) = changed
        && next != form
    {
        if let Err(message) = set_bend(session, panel_id, next, scope) {
            *error = Some((panel_id, message));
        } else {
            *error = None;
        }
    } else if let Some(scope) = cancelled {
        session.cancel_edit(scope);
    }
}

/// Draws the two-state bend-axis choice and returns the new axis when it moved.
fn axis_choice(ui: &mut Ui, lang: text::Lang, current: BendAxis) -> Option<BendAxis> {
    let mut chosen = current;
    labeled(ui, Message::BentAxis.text(lang), |ui| {
        ui.selectable_value(&mut chosen, BendAxis::X, Message::BentAxisX.text(lang));
        ui.selectable_value(&mut chosen, BendAxis::Y, Message::BentAxisY.text(lang));
    });
    (chosen != current).then_some(chosen)
}

fn run_action(session: &mut Session, action: &Action) -> Result<(), String> {
    match action {
        Action::Resize { panel, nominal_size, scope } => {
            let params = json(&PanelResize { panel: *panel, nominal_size: *nominal_size })?;
            dispatch_in(session, *scope, RESIZE_ID, &params)
        }
        Action::OpenMaterialPicker { .. } => Ok(()),
        Action::OpenBandingPicker { .. } => Ok(()),
        Action::SetThickness { panel, thickness, name, scope } => {
            let params = json(&PanelThicknessSet { panel: *panel, thickness: *thickness, name: name.clone() })?;
            match scope {
                Some(scope) => dispatch_in(session, *scope, THICKNESS_SET_ID, &params),
                None => dispatch(session, THICKNESS_SET_ID, &params).map(|_| ()),
            }
        }
        Action::SetSurface { panel, material } => {
            let finish = material.and(session.project().panel(*panel).and_then(|panel| panel.render_finish()));
            let params = json(&NodeMaterialSet { node: *panel, material: *material, finish })?;
            dispatch(session, NODE_MATERIAL_SET_ID, &params)
        }
        Action::SetDecorDirection { panel, direction } => {
            let params = json(&NodeDecorDirectionSet { node: *panel, direction: *direction })?;
            dispatch(session, NODE_DECOR_DIRECTION_SET_ID, &params)
        }
        Action::SetDecor { panel, edit } => decor_mapping::run(session, *panel, *edit),
        Action::SetBand { panel, edge, material, included_in_size } => {
            let params = json(&PanelEdgeBandingSet {
                panel: *panel,
                edge: *edge,
                material: *material,
                included_in_size: *included_in_size,
            })?;
            dispatch(session, EDGE_BANDING_SET_ID, &params)
        }
        Action::ClearBand { panel, edge } => {
            let params = json(&PanelEdgeBandingClear { panel: *panel, edge: *edge })?;
            dispatch(session, EDGE_BANDING_CLEAR_ID, &params)
        }
        Action::SetCornerBand { panel, corner, material, included_in_size } => {
            let params = json(&PanelCornerBandingSet {
                panel: *panel,
                corner: *corner,
                material: *material,
                included_in_size: *included_in_size,
            })?;
            dispatch(session, CORNER_BANDING_SET_ID, &params)
        }
        Action::ClearCornerBand { panel, corner } => {
            let params = json(&PanelCornerBandingClear { panel: *panel, corner: *corner })?;
            dispatch(session, CORNER_BANDING_CLEAR_ID, &params)
        }
        Action::SetRingBand { panel, segment, material, included_in_size } => {
            let params = json(&PanelRingBandingSet {
                panel: *panel,
                segment: *segment,
                material: *material,
                included_in_size: *included_in_size,
            })?;
            dispatch(session, RING_BANDING_SET_ID, &params)
        }
        Action::ClearRingBand { panel, segment } => {
            let params = json(&PanelRingBandingClear { panel: *panel, segment: *segment })?;
            dispatch(session, RING_BANDING_CLEAR_ID, &params)
        }
        Action::SetCorner { panel, corner, feature } => {
            let params = json(&PanelCornerSet { panel: *panel, corner: *corner, feature: *feature })?;
            dispatch(session, CORNER_SET_ID, &params)
        }
        Action::ClearCorner { panel, corner } => {
            let params = json(&PanelCornerClear { panel: *panel, corner: *corner })?;
            dispatch(session, CORNER_CLEAR_ID, &params)
        }
        Action::SetBow { panel, edge, sagitta } => {
            let params = json(&PanelBowSet { panel: *panel, edge: *edge, sagitta: *sagitta })?;
            dispatch(session, BOW_SET_ID, &params)
        }
        Action::ClearBow { panel, edge } => {
            let params = json(&PanelBowClear { panel: *panel, edge: *edge })?;
            dispatch(session, BOW_CLEAR_ID, &params)
        }
        Action::SetBevel { panel, source, angle } => {
            let params = json(&PanelBevelSet { panel: *panel, source: *source, angle: *angle })?;
            dispatch(session, BEVEL_SET_ID, &params)
        }
        Action::ClearBevel { panel, source } => {
            let params = json(&PanelBevelClear { panel: *panel, source: *source })?;
            dispatch(session, BEVEL_CLEAR_ID, &params)
        }
        Action::SetProfile { panel, target, profile } => {
            let params = json(&PanelEdgeProfileSet {
                panel: *panel,
                target: *target,
                profile: profile.kind(),
                shift: profile.shift(),
                offset: profile.offset(),
                length: profile.length(),
                finish: profile.finish(),
            })?;
            dispatch(session, EDGE_PROFILE_SET_ID, &params)
        }
        Action::ClearProfile { panel, target } => {
            let params = json(&PanelEdgeProfileClear { panel: *panel, target: *target })?;
            dispatch(session, EDGE_PROFILE_CLEAR_ID, &params)
        }
        Action::SetTrim { panel, edge, trim } => {
            let params = json(&PanelTrimSet { panel: *panel, edge: *edge, trim: *trim })?;
            dispatch(session, TRIM_SET_ID, &params)
        }
        Action::ToContour { panel } => {
            let params = json(&PanelOutlineToContour { panel: *panel })?;
            dispatch(session, OUTLINE_CONTOUR_ID, &params)
        }
        Action::CancelEdit(scope) => {
            session.cancel_edit(*scope);
            Ok(())
        }
    }
}

fn dispatch(session: &mut Session, id: &str, params: &Value) -> Result<(), String> {
    dispatch_command(session, id, params).map(|_| ())
}

/// Dispatches one step of an edit, so a field that commits every frame of a drag stays one undo
/// entry.
fn dispatch_in(session: &mut Session, scope: EditScope, id: &str, params: &Value) -> Result<(), String> {
    session.dispatch_in(scope, id, params).map(|_| ()).map_err(|error| error.to_string())
}

/// A rectangle end as the card names it: the maker's word for the panel type.
///
/// U264: every control and sentence names a rectangle end by the same human word; the stable edge
/// id stays a document fact and is printed only for a contour segment, where there is no other name.
fn edge_row_label(kind: PanelType, edge: RectEdge, lang: crate::Lang) -> String {
    kind.rect_edge_name(edge).text(lang).to_owned()
}

/// One outline edge or ring segment as a visible row label.
fn edge_ref_label(kind: PanelType, source: EdgeRef, lang: crate::Lang) -> String {
    match source {
        EdgeRef::Rect { edge } => rect_edge_of(edge).map_or_else(
            || format!("{} ({})", Message::EdgeGeneric.text(lang), edge.get()),
            |edge| edge_row_label(kind, edge, lang),
        ),
        EdgeRef::Ring { segment } => Message::SegmentWith.with(lang, [segment.get().to_string().as_str()]),
    }
}

/// One profile target as the inspector row and the card title name it.
fn profile_target_label(kind: PanelType, target: ProfileTarget, lang: crate::Lang) -> String {
    match target {
        ProfileTarget::WholeContour => Message::ProfileWholeContour.text(lang).to_owned(),
        ProfileTarget::Edge { source } => edge_ref_label(kind, source, lang),
        ProfileTarget::Cutout { machining } => {
            Message::ProfileCutout.with(lang, [machining.get().to_string().as_str()])
        }
    }
}

/// The one-line summary a profile row shows on its button.
fn profile_summary(profile: EdgeProfile, lang: crate::Lang) -> String {
    let top = profile.top_radius().millimetres_text();
    let bottom = profile.bottom_radius().millimetres_text();
    Message::ProfileRadiiSummary.with(lang, [top.as_str(), bottom.as_str()])
}

/// The rectangle edge one stable id names, when the outline has the four rectangle edges.
/// Why a profile target cannot be edited on the card right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProfileBlock {
    /// The edge carries a bevel, which excludes a profile on the same edge.
    Bevel(EdgeRef),
    /// A whole-contour profile conflicts with a bevel anywhere on the panel.
    WholeContourBevel(EdgeRef),
    /// A whole-contour profile overlaps the named edge profile.
    WholeContourOverlap(ProfileTarget),
    /// An edge profile is already covered by the whole-contour profile.
    EdgeUnderWholeContour,
    /// A cutout contour profile is recorded but not built yet.
    CutoutUnsupported,
    /// The panel already carries the most profiles its cap allows.
    Limit,
}

/// The sentence a blocked target prints before any number is typed.
fn profile_block_reason(block: ProfileBlock) -> Message {
    match block {
        ProfileBlock::Bevel(_) => Message::ProfileConflictBevel,
        ProfileBlock::WholeContourBevel(_) => Message::ProfileConflictWholeContourBevel,
        ProfileBlock::WholeContourOverlap(_) => Message::ProfileConflictWholeContourOverlap,
        ProfileBlock::EdgeUnderWholeContour => Message::ProfileConflictEdgeUnderWholeContour,
        ProfileBlock::CutoutUnsupported => Message::ProfileCutoutUnsupported,
        ProfileBlock::Limit => Message::ProfileLimitReached,
    }
}

/// The conflict that blocks editing `target`, read from the panel's own records so the card
/// explains a refusal before a number is typed.
fn profile_block(panel: &Panel, target: ProfileTarget) -> Option<ProfileBlock> {
    if target.cutout().is_some() {
        return Some(ProfileBlock::CutoutUnsupported);
    }
    if target == ProfileTarget::WholeContour {
        if let Some(bevel) = panel.bevels().first() {
            return Some(ProfileBlock::WholeContourBevel(bevel.source()));
        }
        if let Some(other) = panel
            .edge_profiles()
            .iter()
            .map(|profile| profile.target())
            .find(|other| *other != ProfileTarget::WholeContour)
        {
            return Some(ProfileBlock::WholeContourOverlap(other));
        }
    } else if let ProfileTarget::Edge { source } = target {
        if panel.bevel_at(source).is_some() {
            return Some(ProfileBlock::Bevel(source));
        }
        if panel.profile_on(ProfileTarget::WholeContour).is_some() && panel.profile_on(target).is_none() {
            return Some(ProfileBlock::EdgeUnderWholeContour);
        }
    }
    if panel.profile_on(target).is_none() && panel.edge_profiles().len() >= model::MAX_PANEL_PROFILES {
        return Some(ProfileBlock::Limit);
    }
    None
}

/// A tiny cross-section of the panel thickness with its face-A and face-B roundovers.
///
/// The bar is the board across its thickness; the top radius rounds its top-right corner and the
/// bottom radius its bottom-right corner in proportion to the thickness.
/// The profile targets the card offers: the whole contour on a ring, or each outline edge; a ring
/// segment with an existing profile keeps its row so it can be edited.
fn profile_targets(panel: &Panel, lang: crate::Lang, kind: PanelType) -> Vec<(ProfileTarget, String)> {
    let mut targets: Vec<(ProfileTarget, String)> = if let Some(contour) = panel.outline_contour() {
        let mut targets = vec![(ProfileTarget::WholeContour, Message::ProfileWholeContour.text(lang).to_owned())];
        for entry in contour.entries() {
            let target = ProfileTarget::Edge { source: EdgeRef::Ring { segment: entry.id() } };
            if panel.profile_on(target).is_some() {
                let label = Message::SegmentWith.with(lang, [entry.id().get().to_string().as_str()]);
                targets.push((target, label));
            }
        }
        targets
    } else {
        let mut targets: Vec<(ProfileTarget, String)> = RectEdge::ALL
            .iter()
            .map(|edge| {
                (ProfileTarget::Edge { source: EdgeRef::Rect { edge: edge.id() } }, edge_row_label(kind, *edge, lang))
            })
            .collect();
        if panel.profile_on(ProfileTarget::WholeContour).is_some() {
            targets.push((ProfileTarget::WholeContour, Message::ProfileWholeContour.text(lang).to_owned()));
        }
        targets
    };
    // A scene saved before X177 may still carry a cutout profile: keep its row so the card names
    // why it is not built and offers Clear (the command clears it without re-saving the profile).
    for machining in panel.machining() {
        if machining.cutout().is_none() {
            continue;
        }
        let target = ProfileTarget::Cutout { machining: machining.id() };
        if panel.profile_on(target).is_some() {
            let label = Message::ProfileCutout.with(lang, [machining.id().get().to_string().as_str()]);
            targets.push((target, label));
        }
    }
    targets
}

/// Builds the profile record from one edited field while keeping the record's other fields.
#[allow(clippy::too_many_arguments)]
fn edited_profile(
    current: Option<EdgeProfile>,
    target: ProfileTarget,
    top: Length,
    bottom: Length,
    shift: ThicknessShift,
    offset: Length,
    length: Length,
    finish: Option<FinishSection>,
) -> Option<EdgeProfile> {
    if top.is_zero() && bottom.is_zero() {
        return None;
    }
    let profile = EdgeProfile::postform(target, top, bottom, shift).ok()?;
    let mut profile = profile.with_span(offset, length).ok()?;
    if let Some(finish) = finish {
        profile = profile.with_finish(finish);
    }
    if current.is_some_and(|existing| existing == profile) {
        return None;
    }
    Some(profile)
}

fn rect_edge_of(edge: EdgeId) -> Option<RectEdge> {
    RectEdge::ALL.iter().copied().find(|candidate| candidate.id() == edge)
}

/// The sentence the corner row's hover shows: the numbers the treatment holds, if it holds any.
///
/// A corner with no treatment has nothing to list, so it has no hover; the button's own word says
/// what it is.
fn corner_hover(feature: Option<CornerFeature>, lang: crate::Lang) -> Option<String> {
    let feature = feature?;
    Some(match feature.feature() {
        CornerFeatureKind::Radius { radius } => Message::CornerHoverRadius.with(lang, [radius]),
        CornerFeatureKind::Chamfer { incoming, outgoing } => {
            Message::CornerHoverChamfer.with(lang, [incoming, outgoing])
        }
    })
}

/// The corner's number as a person reads it in the row, the card's title and the accessible name.
fn corner_name(corner: VertexId, _lang: crate::Lang) -> String {
    RectCorner::ALL
        .iter()
        .find(|candidate| candidate.id() == corner)
        .map_or_else(|| corner.get().to_string(), |candidate| candidate.label().to_owned())
}

/// A millimetre number of an operation's draft, drawn by the shared field with the unit outside.
///
/// The draft is view state until the card is confirmed, so the field commits into the draft and not
/// into the document: the number the person types is the number the card's one command writes.
fn millimetre_draft(ui: &mut Ui, value: &mut f64, range: std::ops::RangeInclusive<f64>) {
    let _ = millimetre_draft_checked(ui, value, range, false, None);
}

/// Draws a draft field with the card's live-invalid border and an optional limit hint.
fn millimetre_draft_checked(
    ui: &mut Ui,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    invalid: bool,
    hint: Option<&str>,
) -> egui::Response {
    let outcome = Scrub::new(value)
        .speed(0.5)
        .range(range)
        .decimals(3)
        .unit("mm")
        .parse(scrub::parse_millimetres)
        .policy(CommitPolicy::Live)
        .invalid(invalid)
        .show(ui);
    match hint {
        Some(hint) => outcome.response.on_hover_text(hint),
        None => outcome.response,
    }
}

/// A millimetre number as the card's limit sentences print it.
pub(crate) fn mm_text(millimetres: f64) -> String {
    scrub::millimetres(millimetres).map_or_else(|| format!("{millimetres:.3}"), |length| length.millimetres_text())
}

/// How much of its two adjacent edges a corner treatment may consume.
///
/// The available length follows the generated rectangle: each end trim shortens its side, and the
/// neighbouring corner's setback on the shared edge is already spent. The radius is one setback on
/// both sides, so its ceiling is the smaller of the two.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CornerLimits {
    incoming: f64,
    outgoing: f64,
}

impl CornerLimits {
    fn radius(self) -> f64 {
        self.incoming.min(self.outgoing)
    }
}

/// Measures the adjacent sides of `corner` on `panel` in millimetres.
fn corner_limits(panel: &Panel, corner: VertexId) -> CornerLimits {
    let Some(rect_corner) = RectCorner::ALL.iter().find(|candidate| candidate.id() == corner).copied() else {
        return CornerLimits { incoming: 0.0, outgoing: 0.0 };
    };
    let size = panel.nominal_size();
    let trims = panel.trims();
    let clear_length = size.length().millimetres_f64()
        - trims.get(RectEdge::Right.id()).millimetres_f64()
        - trims.get(RectEdge::Left.id()).millimetres_f64();
    let clear_width = size.width().millimetres_f64()
        - trims.get(RectEdge::Top.id()).millimetres_f64()
        - trims.get(RectEdge::Bottom.id()).millimetres_f64();
    let edge_length = |edge: RectEdge| match edge {
        RectEdge::Bottom | RectEdge::Top => clear_length,
        RectEdge::Right | RectEdge::Left => clear_width,
    };
    let (incoming_edge, outgoing_edge) = match rect_corner {
        RectCorner::BottomLeft => (RectEdge::Left, RectEdge::Bottom),
        RectCorner::BottomRight => (RectEdge::Bottom, RectEdge::Right),
        RectCorner::TopRight => (RectEdge::Right, RectEdge::Top),
        RectCorner::TopLeft => (RectEdge::Top, RectEdge::Left),
    };
    let incoming_spent = panel
        .corner_feature(incoming_edge.start().id())
        .filter(|feature| feature.corner() != corner)
        .map_or(0.0, |feature| outgoing_setback(feature.feature()));
    let outgoing_spent = panel
        .corner_feature(outgoing_edge.end().id())
        .filter(|feature| feature.corner() != corner)
        .map_or(0.0, |feature| incoming_setback(feature.feature()));
    CornerLimits {
        incoming: (edge_length(incoming_edge) - incoming_spent).max(0.0),
        outgoing: (edge_length(outgoing_edge) - outgoing_spent).max(0.0),
    }
}

fn incoming_setback(feature: CornerFeatureKind) -> f64 {
    match feature {
        CornerFeatureKind::Radius { radius } => radius.millimetres_f64(),
        CornerFeatureKind::Chamfer { incoming, .. } => incoming.millimetres_f64(),
    }
}

fn outgoing_setback(feature: CornerFeatureKind) -> f64 {
    match feature {
        CornerFeatureKind::Radius { radius } => radius.millimetres_f64(),
        CornerFeatureKind::Chamfer { outgoing, .. } => outgoing.millimetres_f64(),
    }
}

fn default_feature_length() -> Length {
    Length::from_micrometres(10_000)
}

/// A millimetre value that lives in the document.
///
/// The field shows the number alone and keeps the text the user types until the edit ends: Enter,
/// losing focus or the end of a drag. The value is read back from the document every frame, so a
/// cutout or a chamfer does not rebuild while the user is still typing; a drag shows its running
/// number and hands it over once, at the release.
pub(crate) fn millimetre_field(
    ui: &mut Ui,
    value: Length,
    range: std::ops::RangeInclusive<f64>,
) -> (Option<f64>, egui::Response) {
    millimetre_field_hinted(ui, value, range, false, None)
}

/// The shared document field with a caller's live-invalid border and an optional limit hint.
pub(crate) fn millimetre_field_hinted(
    ui: &mut Ui,
    value: Length,
    range: std::ops::RangeInclusive<f64>,
    invalid: bool,
    hint: Option<&str>,
) -> (Option<f64>, egui::Response) {
    let mut millimetres = value.millimetres_f64();
    let outcome = Scrub::new(&mut millimetres)
        .speed(0.5)
        .range(range)
        .decimals(3)
        .unit("mm")
        .parse(scrub::parse_millimetres)
        .policy(CommitPolicy::OnRelease)
        .invalid(invalid)
        .show(ui);
    let response = match hint {
        Some(hint) => outcome.response.on_hover_text(hint),
        None => outcome.response,
    };
    (outcome.commit.then_some(millimetres), response)
}

pub(crate) fn positive_length(millimetres: f64) -> Option<Length> {
    let value = scrub::millimetres(millimetres)?;
    value.is_positive().then_some(value)
}

pub(crate) fn signed_length(millimetres: f64) -> Option<Length> {
    scrub::millimetres(millimetres)
}

/// The panel's texture direction row, drawn under the render material slot where the material is
/// chosen (U183): default, along the length, along the width, or an angle from the length with a
/// number field when the angle is the choice.
fn direction_field(
    ui: &mut Ui,
    lang: text::Lang,
    panel: Id,
    current: Option<DecorDirection>,
    actions: &mut Vec<Action>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(Message::PanelTextureDirection.text(lang));
        if ui.selectable_label(current.is_none(), Message::PanelDirectionDefault.text(lang)).clicked() {
            actions.push(Action::SetDecorDirection { panel, direction: None });
        }
        if ui
            .selectable_label(
                matches!(current, Some(DecorDirection::AlongLength)),
                Message::PanelDirectionAlongLength.text(lang),
            )
            .clicked()
        {
            actions.push(Action::SetDecorDirection { panel, direction: Some(DecorDirection::AlongLength) });
        }
        if ui
            .selectable_label(
                matches!(current, Some(DecorDirection::AlongWidth)),
                Message::PanelDirectionAlongWidth.text(lang),
            )
            .clicked()
        {
            actions.push(Action::SetDecorDirection { panel, direction: Some(DecorDirection::AlongWidth) });
        }
        let angled = ui
            .selectable_label(
                matches!(current, Some(DecorDirection::Angle(_))),
                Message::PanelDirectionAngle.text(lang),
            )
            .on_hover_text(Message::PanelDirectionAngleHint.text(lang));
        if angled.clicked() {
            let degrees = match current {
                Some(DecorDirection::Angle(degrees)) => degrees,
                _ => Degrees::from_millidegrees(45_000),
            };
            if let Ok(direction) = DecorDirection::angle(degrees) {
                actions.push(Action::SetDecorDirection { panel, direction: Some(direction) });
            }
        }
        if let Some(DecorDirection::Angle(degrees)) = current {
            let (committed, _) = degrees_field(ui, degrees, 0.0..=359.99);
            if let Some(edited) = committed.and_then(angle_in_band)
                && DecorDirection::angle(edited).is_ok()
                && edited != degrees
            {
                actions.push(Action::SetDecorDirection { panel, direction: DecorDirection::angle(edited).ok() });
            }
        }
    });
}

/// A degree value that lives in the document, read from a field whose unit is the degree.
pub(crate) fn angle_in_band(degrees: f64) -> Option<Degrees> {
    if !degrees.is_finite() {
        return None;
    }
    let millidegrees = (degrees * 1_000.0).round();
    if !(0.0..=f64::from(i32::MAX)).contains(&millidegrees) {
        return None;
    }
    Some(Degrees::from_millidegrees(millidegrees as i64))
}

/// A degree angle edited by the shared field, with the unit outside the box.
pub(crate) fn degrees_field(
    ui: &mut Ui,
    value: Degrees,
    range: std::ops::RangeInclusive<f64>,
) -> (Option<f64>, egui::Response) {
    let mut degrees = value.degrees_f64();
    let outcome = Scrub::new(&mut degrees)
        .speed(0.2)
        .range(range)
        .decimals(2)
        .unit("°")
        .parse(scrub::parse_degrees)
        .policy(CommitPolicy::OnRelease)
        .show(ui);
    (outcome.commit.then_some(degrees), outcome.response)
}

/// The outline edges that can take an end bevel, with the label the card shows for each.
///
/// A rectangle names its four edges, except one that carries a bow: a bowed edge is drawn as an arc,
/// and an arc has no plane end face. A contour ring names its straight segments for the same reason.
fn bevel_sources(panel: &Panel, kind: PanelType, lang: crate::Lang) -> Vec<(EdgeRef, String)> {
    if let Some(contour) = panel.outline_contour() {
        return contour
            .entries()
            .iter()
            .filter(|entry| !entry.segment().is_arc())
            .map(|entry| {
                (
                    EdgeRef::Ring { segment: entry.id() },
                    Message::SegmentWith.with(lang, [entry.id().get().to_string().as_str()]),
                )
            })
            .collect();
    }
    RectEdge::ALL
        .iter()
        .filter(|edge| panel.edge_bow(edge.id()).is_none())
        .map(|edge| (EdgeRef::Rect { edge: edge.id() }, edge_row_label(kind, *edge, lang)))
        .collect()
}

/// Formats one derived panel issue for the card.
pub(crate) fn diagnostic_message(
    diagnostic: &PanelDiagnostic,
    kind: PanelType,
    lang: crate::Lang,
) -> std::borrow::Cow<'static, str> {
    use std::borrow::Cow;
    match diagnostic {
        PanelDiagnostic::MissingMaterial { material } => {
            Cow::Owned(Message::DiagPanelMaterialMissing.with(lang, [material]))
        }
        PanelDiagnostic::ProfileNotBuildable { .. } => Cow::Borrowed(Message::DiagProfileNotBuildable.text(lang)),
        PanelDiagnostic::MissingBandingMaterial { edge, material } => {
            let label = rect_edge_of(*edge).map_or_else(
                || Message::EdgeWith.with(lang, [edge.to_string()]),
                |edge| edge_row_label(kind, edge, lang),
            );
            Cow::Owned(Message::DiagEdgeMaterialMissing.with(lang, [label, material.to_string()]))
        }
        PanelDiagnostic::MissingCornerBandingMaterial { corner, material } => {
            Cow::Owned(Message::DiagCornerMaterialMissing.with(lang, [corner.to_string(), material.to_string()]))
        }
        PanelDiagnostic::MissingRingBandingMaterial { segment, material } => {
            Cow::Owned(Message::DiagSegmentMaterialMissing.with(lang, [segment.to_string(), material.to_string()]))
        }
        PanelDiagnostic::NonPositiveCore => Cow::Borrowed(Message::DiagNonPositiveCore.text(lang)),
        PanelDiagnostic::InvalidOutline => Cow::Borrowed(Message::DiagInvalidOutline.text(lang)),
        PanelDiagnostic::MachiningOutsideCore { machining } => {
            Cow::Owned(Message::DiagMachiningOutsideCore.with(lang, [machining]))
        }
        PanelDiagnostic::CoreRemoved => Cow::Borrowed(Message::DiagCoreRemoved.text(lang)),
        PanelDiagnostic::CoreDisconnected => Cow::Borrowed(Message::DiagCoreDisconnected.text(lang)),
        PanelDiagnostic::BlindDepthNotLessThanThickness { machining, depth, thickness } => Cow::Owned(
            Message::DiagBlindDepth.with(lang, [machining.to_string(), depth.to_string(), thickness.to_string()]),
        ),
        PanelDiagnostic::MissingCutter { machining, cutter, offset } => Cow::Owned(
            Message::DiagCutterMissing.with(lang, [machining.to_string(), cutter.to_string(), offset.to_string()]),
        ),
        PanelDiagnostic::MillingMissesOutline { machining, offset, radius } => Cow::Owned(
            Message::DiagMillingMissesOutline
                .with(lang, [machining.to_string(), offset.to_string(), radius.to_string()]),
        ),
    }
}

/// Which stored Shape treatment blocks or trims a band on one segment (U261).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BandConflict {
    /// The edge carries an end bevel.
    Bevel,
    /// The edge carries its own end profile.
    Profile,
    /// A whole-contour profile trims every band on the panel.
    WholeContourProfile,
}

const fn band_conflict_message(conflict: BandConflict) -> Message {
    match conflict {
        BandConflict::Bevel => Message::BandingBlockedByBevel,
        BandConflict::Profile => Message::BandingBlockedByProfile,
        BandConflict::WholeContourProfile => Message::BandingTrimmedByProfile,
    }
}

/// The treatment that conflicts with a band on `source`, read from the panel's own records.
fn band_conflict(panel: &Panel, source: SegmentSource) -> Option<BandConflict> {
    let on = match source {
        SegmentSource::Edge(edge) => Some(EdgeRef::Rect { edge }),
        SegmentSource::Ring(segment) => Some(EdgeRef::Ring { segment }),
        SegmentSource::Corner(_) => None,
    };
    if let Some(on) = on {
        if panel.bevel_at(on).is_some() {
            return Some(BandConflict::Bevel);
        }
        if panel.profile_on(ProfileTarget::Edge { source: on }).is_some() {
            return Some(BandConflict::Profile);
        }
    }
    panel.profile_on(ProfileTarget::WholeContour).is_some().then_some(BandConflict::WholeContourProfile)
}

fn listed_band_sources(panel: &Panel) -> Vec<SegmentSource> {
    let mut sources: Vec<SegmentSource> =
        panel.band_order().iter().copied().filter(|source| segment_exists(panel, *source)).collect();
    for band in panel.edge_banding() {
        let source = SegmentSource::Edge(band.edge());
        if !sources.contains(&source) {
            sources.push(source);
        }
    }
    for band in panel.corner_banding() {
        let source = SegmentSource::Corner(band.corner());
        if segment_exists(panel, source) && !sources.contains(&source) {
            sources.push(source);
        }
    }
    for band in panel.ring_banding() {
        let source = SegmentSource::Ring(band.segment());
        if segment_exists(panel, source) && !sources.contains(&source) {
            sources.push(source);
        }
    }
    sources
}

fn segment_exists(panel: &Panel, source: SegmentSource) -> bool {
    match source {
        SegmentSource::Edge(edge) => matches!(edge.get(), 1..=4),
        SegmentSource::Corner(corner) => panel.corner_feature(corner).is_some(),
        SegmentSource::Ring(segment) => {
            panel.outline_contour().is_some_and(|contour| contour.index_of(segment).is_some())
        }
    }
}

fn available_band_segments(panel: &Panel) -> Vec<SegmentSource> {
    if panel.is_contour() {
        let Some(contour) = panel.outline_contour() else {
            return Vec::new();
        };
        return contour
            .entries()
            .iter()
            .filter(|entry| panel.ring_banding_at(entry.id()).is_none())
            .map(|entry| SegmentSource::Ring(entry.id()))
            .collect();
    }
    let mut available = Vec::new();
    for edge in RectEdge::ALL {
        let edge = edge.id();
        if !panel.edge_banding().iter().any(|band| band.edge() == edge) {
            available.push(SegmentSource::Edge(edge));
        }
    }
    for corner in RectCorner::ALL {
        let corner = corner.id();
        if panel.corner_feature(corner).is_some() && panel.corner_banding_at(corner).is_none() {
            available.push(SegmentSource::Corner(corner));
        }
    }
    available
}

fn segment_label(kind: PanelType, panel: &Panel, source: SegmentSource, lang: crate::Lang) -> String {
    match source {
        SegmentSource::Edge(edge) => rect_edge_of(edge).map_or_else(
            || Message::EdgeWith.with(lang, [edge.get().to_string().as_str()]),
            |rect| edge_row_label(kind, rect, lang),
        ),
        SegmentSource::Corner(corner) => corner_segment_label(panel, corner, lang),
        SegmentSource::Ring(segment) => Message::SegmentWith.with(lang, [segment.get().to_string().as_str()]),
    }
}

fn corner_segment_label(panel: &Panel, corner: VertexId, lang: crate::Lang) -> String {
    let number = corner_name(corner, lang);
    let name = Message::CornerWith.with(lang, [number.as_str()]);
    let shape = panel.corner_feature(corner).map_or("", |feature| match feature.feature() {
        CornerFeatureKind::Radius { .. } => Message::CornerRadiusSuffix.text(lang),
        CornerFeatureKind::Chamfer { .. } => Message::CornerChamferSuffix.text(lang),
    });
    Message::CornerWithShape.with(lang, [name.as_str(), shape])
}

fn material_name(session: &Session, material: ItemId, lang: crate::Lang) -> String {
    match session.catalogue().banding(material) {
        Some(band) if band.temporary => {
            Message::TemporaryBanding.with(lang, [band.thickness.millimetres_text(), band.width.millimetres_text()])
        }
        Some(band) => band.name,
        None => Message::MissingMaterial.with(lang, [material]),
    }
}

fn show_edge_band_row(
    ui: &mut Ui,
    session: &Session,
    panel: &Panel,
    kind: PanelType,
    edge: EdgeId,
    band: &EdgeBanding,
    actions: &mut Vec<Action>,
) -> bool {
    let lang = crate::language(ui.ctx());
    let panel_id = panel.id();
    let material_known = session.catalogue().banding(band.material()).is_some();
    let mut included = band.included_in_size();
    let mut changed_included = None;
    let mut removed = false;
    ui.horizontal(|ui| {
        let text = rect_edge_of(edge).map_or_else(
            || Message::EdgeWith.with(lang, [edge.get().to_string().as_str()]),
            |rect| edge_row_label(kind, rect, lang),
        );
        ui.label(text);
        let included_box =
            ui.add_enabled(material_known, egui::Checkbox::new(&mut included, Message::Included.text(lang)));
        let included_box =
            crate::icons::hinted(included_box, Message::RefusalBandingMissing.text(lang), material_known);
        if included_box.changed() {
            changed_included = Some(included);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(egui::Button::new("−").min_size(egui::vec2(24.0, 24.0)))
                .on_hover_text(Message::RemoveBanding.text(lang))
                .clicked()
            {
                removed = true;
            }
        });
    });
    if let Some(included_in_size) = changed_included {
        actions.push(Action::SetBand { panel: panel_id, edge, material: band.material(), included_in_size });
    }
    if removed {
        actions.push(Action::ClearBand { panel: panel_id, edge });
    }
    let response = ui.add(
        Button::new(RichText::new(material_name(session, band.material(), lang)))
            .truncate()
            .min_size(egui::vec2(ui.available_width().max(120.0), crate::scrub::FIELD_HEIGHT)),
    );
    if response.on_hover_text(Message::BandingPickerTitle.text(lang)).clicked() {
        actions.push(Action::OpenBandingPicker {
            panel: panel_id,
            target: BandingTarget::Edge(edge),
            current: Some(band.material()),
        });
    }
    let mut open_shape = false;
    if let Some(conflict) = band_conflict(panel, SegmentSource::Edge(edge)) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(band_conflict_message(conflict).text(lang)).color(theme::warn(ui)));
            if category_link(ui, Message::OpenShape, Message::OpenShapeHint, lang) {
                open_shape = true;
            }
        });
    }
    ui.add_space(theme::STEP * 2.0);
    open_shape
}

fn show_corner_band_row(
    ui: &mut Ui,
    session: &Session,
    panel: &Panel,
    panel_id: Id,
    corner: VertexId,
    band: &CornerBanding,
    actions: &mut Vec<Action>,
) -> bool {
    let lang = crate::language(ui.ctx());
    let material_known = session.catalogue().banding(band.material()).is_some();
    let mut included = band.included_in_size();
    let mut changed_included = None;
    let mut removed = false;
    ui.horizontal(|ui| {
        ui.label(corner_segment_label(panel, corner, lang));
        let included_box =
            ui.add_enabled(material_known, egui::Checkbox::new(&mut included, Message::Included.text(lang)));
        let included_box =
            crate::icons::hinted(included_box, Message::RefusalBandingMissing.text(lang), material_known);
        if included_box.changed() {
            changed_included = Some(included);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(egui::Button::new("−").min_size(egui::vec2(24.0, 24.0)))
                .on_hover_text(Message::RemoveBanding.text(lang))
                .clicked()
            {
                removed = true;
            }
        });
    });
    if let Some(included_in_size) = changed_included {
        actions.push(Action::SetCornerBand { panel: panel_id, corner, material: band.material(), included_in_size });
    }
    if removed {
        actions.push(Action::ClearCornerBand { panel: panel_id, corner });
    }
    let response = ui.add(
        Button::new(RichText::new(material_name(session, band.material(), lang)))
            .truncate()
            .min_size(egui::vec2(ui.available_width().max(120.0), crate::scrub::FIELD_HEIGHT)),
    );
    if response.on_hover_text(Message::BandingPickerTitle.text(lang)).clicked() {
        actions.push(Action::OpenBandingPicker {
            panel: panel_id,
            target: BandingTarget::Corner(corner),
            current: Some(band.material()),
        });
    }
    let mut open_shape = false;
    if let Some(conflict) = band_conflict(panel, SegmentSource::Corner(corner)) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(band_conflict_message(conflict).text(lang)).color(theme::warn(ui)));
            if category_link(ui, Message::OpenShape, Message::OpenShapeHint, lang) {
                open_shape = true;
            }
        });
    }
    ui.add_space(theme::STEP * 2.0);
    open_shape
}

fn show_ring_band_row(
    ui: &mut Ui,
    session: &Session,
    panel: &Panel,
    panel_id: Id,
    segment: ContourSegmentId,
    band: &RingBanding,
    actions: &mut Vec<Action>,
) -> bool {
    let lang = crate::language(ui.ctx());
    let material_known = session.catalogue().banding(band.material()).is_some();
    let mut included = band.included_in_size();
    let mut changed_included = None;
    let mut removed = false;
    ui.horizontal(|ui| {
        ui.label(Message::SegmentWith.with(lang, [segment.get().to_string().as_str()]));
        let included_box =
            ui.add_enabled(material_known, egui::Checkbox::new(&mut included, Message::Included.text(lang)));
        let included_box =
            crate::icons::hinted(included_box, Message::RefusalBandingMissing.text(lang), material_known);
        if included_box.changed() {
            changed_included = Some(included);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(egui::Button::new("−").min_size(egui::vec2(24.0, 24.0)))
                .on_hover_text(Message::RemoveBanding.text(lang))
                .clicked()
            {
                removed = true;
            }
        });
    });
    if let Some(included_in_size) = changed_included {
        actions.push(Action::SetRingBand { panel: panel_id, segment, material: band.material(), included_in_size });
    }
    if removed {
        actions.push(Action::ClearRingBand { panel: panel_id, segment });
    }
    let response = ui.add(
        Button::new(RichText::new(material_name(session, band.material(), lang)))
            .truncate()
            .min_size(egui::vec2(ui.available_width().max(120.0), crate::scrub::FIELD_HEIGHT)),
    );
    if response.on_hover_text(Message::BandingPickerTitle.text(lang)).clicked() {
        actions.push(Action::OpenBandingPicker {
            panel: panel_id,
            target: BandingTarget::Ring(segment),
            current: Some(band.material()),
        });
    }
    let mut open_shape = false;
    if let Some(conflict) = band_conflict(panel, SegmentSource::Ring(segment)) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(band_conflict_message(conflict).text(lang)).color(theme::warn(ui)));
            if category_link(ui, Message::OpenShape, Message::OpenShapeHint, lang) {
                open_shape = true;
            }
        });
    }
    ui.add_space(theme::STEP * 2.0);
    open_shape
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use model::{Contour, MachiningId, Placement};

    fn material(value: u32) -> ItemId {
        ItemId::new(1, value).expect("material id")
    }

    /// A session whose root holds a 700 x 500 contour panel.
    fn contour_session() -> (Session, Id) {
        let mut project = testkit::sample_project();
        let ring = Contour::from_polygon(vec![
            [Length::ZERO, Length::ZERO],
            [mm(700), Length::ZERO],
            [mm(700), mm(500)],
            [Length::ZERO, mm(500)],
        ])
        .expect("ring");
        let panel = project
            .add_panel_contour(project.root().id(), "Contour", &ring, None, mm(18), Placement::IDENTITY)
            .expect("contour panel");
        (Session::with_directory(project, testkit::sample_catalog()), panel)
    }

    fn ring_segments(panel: &Panel) -> Vec<SegmentSource> {
        panel.outline_contour().expect("ring").entries().iter().map(|entry| SegmentSource::Ring(entry.id())).collect()
    }

    fn diagnostic_message_en(diagnostic: &PanelDiagnostic) -> String {
        diagnostic_message(diagnostic, PanelType::Shelf, crate::Lang::En).into_owned()
    }

    #[test]
    fn diagnostics_have_readable_messages() {
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::MissingMaterial { material: material(7) }),
            "Panel material 1-7 is missing from the catalogue."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::MissingBandingMaterial {
                edge: EdgeId::new(2).expect("edge"),
                material: material(101),
            }),
            "The Left end uses missing edge material 1-101."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::MissingCornerBandingMaterial {
                corner: RectCorner::BottomRight.id(),
                material: material(101),
            }),
            "Corner 2 uses missing edge material 1-101."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::MissingRingBandingMaterial {
                segment: ContourSegmentId::new(3).expect("segment"),
                material: material(101),
            }),
            "Segment 3 uses missing edge material 1-101."
        );
        assert_eq!(diagnostic_message_en(&PanelDiagnostic::NonPositiveCore), "The panel core is not positive.");
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::InvalidOutline),
            "The panel outline or its edge banding does not form a valid contour."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::MachiningOutsideCore {
                machining: MachiningId::new(9).expect("id")
            }),
            "Machining 9 lies outside the core."
        );
        assert_eq!(diagnostic_message_en(&PanelDiagnostic::CoreRemoved), "The cutouts remove the whole panel core.");
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::CoreDisconnected),
            "The cutouts split the panel core into disconnected pieces."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::BlindDepthNotLessThanThickness {
                machining: MachiningId::new(9).expect("id"),
                depth: Length::from_millimetres(20).expect("depth"),
                thickness: Length::from_millimetres(18).expect("thickness"),
            }),
            "Machining 9 blind depth 20 mm is not less than thickness 18 mm."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::MissingCutter {
                machining: MachiningId::new(9).expect("id"),
                cutter: ItemId::new(1, 202).expect("cutter"),
                offset: Length::from_millimetres(6).expect("offset"),
            }),
            "Machining 9 names cutter 1-202, which the catalogue no longer carries; \
             the 6 mm offset it was to run at is not cut."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::MillingMissesOutline {
                machining: MachiningId::new(9).expect("id"),
                offset: Length::from_millimetres(6).expect("offset"),
                radius: Length::from_millimetres(3).expect("radius"),
            }),
            "Machining 9 runs 6 mm inside the outline, further than the cutter reaches (3 mm), \
             so the band outside it would come free."
        );
        assert_eq!(
            diagnostic_message_en(&PanelDiagnostic::ProfileNotBuildable { target: ProfileTarget::WholeContour }),
            "The panel's end profile cannot be built; check its radii, shift and target."
        );
    }

    #[test]
    fn a_band_row_opens_the_banding_picker_and_chooses_a_record_in_one_undo() {
        // U258: the row's material is a button naming the band, the banding picker searches and
        // filters the catalogue's records, and a pick dispatches the row's existing set command
        // keeping its included flag.
        let (mut session, oak, white) = banding_session();
        let panel_id = Id::new(2).expect("panel id");
        run_action(
            &mut session,
            &Action::SetBand { panel: panel_id, edge: RectEdge::Bottom.id(), material: oak, included_in_size: true },
        )
        .expect("band the bottom edge");
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut card = PanelCard { category: PanelCategory::Banding, ..Default::default() };

        let shown = banding_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        assert!(!card.banding_picker_is_open(), "the row draws a button, not a permanent combo");
        assert!(
            role_center(&shown, egui::accesskit::Role::Button, "Oak ABS edge").is_some(),
            "the row button names its current band record"
        );
        banding_click(&context, &mut card, &mut session, panel_id, egui::accesskit::Role::Button, "Oak ABS edge");
        assert!(card.banding_picker_is_open(), "the row material button opens the banding browser");
        let opened = banding_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        let panel_name = session.project().node(panel_id).map(|node| node.name().to_owned()).expect("panel node");
        let title = Message::BandingPickerFor.with(crate::Lang::En, [panel_name.as_str()]);
        let texts = painted(&opened);
        assert!(texts.contains(&title), "the browser names the panel: {texts:?}");
        assert!(texts.iter().any(|text| text == "White ABS edge"), "both bands are offered: {texts:?}");

        // Typing in the focused search field narrows the rows the picker holds.
        banding_frame(&context, &mut card, &mut session, panel_id, vec![egui::Event::Text("white".to_owned())]);
        let rows: Vec<String> = card.banding_picker.rows().iter().map(|row| row.name.clone()).collect();
        assert_eq!(rows, vec!["White ABS edge".to_owned()], "search narrows the banding rows");

        let before = session.project().revision();
        banding_click(&context, &mut card, &mut session, panel_id, egui::accesskit::Role::Button, "White ABS edge");
        assert!(card.banding_picker_is_open(), "a single click only previews the banding row");
        assert_eq!(session.project().revision(), before, "previewing a banding row writes nothing");
        banding_click(
            &context,
            &mut card,
            &mut session,
            panel_id,
            egui::accesskit::Role::Button,
            Message::PickerChoose.text(crate::Lang::En),
        );
        assert!(!card.banding_picker_is_open(), "Choose closes the browser");
        let panel = session.project().panel(panel_id).expect("panel");
        let band = panel
            .edge_banding()
            .iter()
            .find(|band| band.edge() == RectEdge::Bottom.id())
            .expect("the bottom edge keeps its band");
        assert_eq!(band.material(), white, "the pick dispatched panel.edge_banding.set with the chosen record");
        assert!(band.included_in_size(), "the row's included flag survived the material change");
        assert_ne!(session.project().revision(), before, "the pick moved the document revision");
        session.undo().expect("one undo entry");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(
            panel.edge_banding().iter().find(|band| band.edge() == RectEdge::Bottom.id()).map(EdgeBanding::material),
            Some(oak),
            "one undo restores the previous band record"
        );
    }

    #[test]
    fn add_banding_requires_and_shows_a_chosen_material_before_banding_a_segment() {
        // U258: Add banding never takes the first catalogue band silently. The material is chosen
        // in the banding picker, the chosen record is shown, and only then is a segment offered.
        let (mut session, oak, _white) = banding_session();
        let panel_id = Id::new(2).expect("panel id");
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut card = PanelCard { category: PanelCategory::Banding, ..Default::default() };

        let first = banding_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        let texts = painted(&first);
        assert!(texts.iter().any(|text| text == Message::AddBanding.text(crate::Lang::En)), "{texts:?}");
        assert!(
            texts.iter().any(|text| text == Message::BandingPickerChoose.text(crate::Lang::En)),
            "the add block offers the picker instead of a silent first band: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text == Message::BandingPickerNeedsMaterial.text(crate::Lang::En)),
            "it says a material must be chosen first: {texts:?}"
        );
        assert!(
            session.project().panel(panel_id).expect("panel").edge_banding().is_empty(),
            "Add banding writes no band before a material and segment are chosen"
        );
        assert!(
            role_center(&first, egui::accesskit::Role::Button, "Rear").is_none(),
            "no segment can be pressed before a material is chosen"
        );

        banding_click(
            &context,
            &mut card,
            &mut session,
            panel_id,
            egui::accesskit::Role::Button,
            Message::BandingPickerChoose.text(crate::Lang::En),
        );
        assert!(card.banding_picker_is_open(), "the add material button opens the banding picker");
        banding_click(&context, &mut card, &mut session, panel_id, egui::accesskit::Role::Button, "Oak ABS edge");
        assert!(card.banding_picker_is_open(), "a single click only previews the banding row");
        banding_click(
            &context,
            &mut card,
            &mut session,
            panel_id,
            egui::accesskit::Role::Button,
            Message::PickerChoose.text(crate::Lang::En),
        );
        assert!(!card.banding_picker_is_open(), "Choose closes the picker");
        assert!(
            session.project().panel(panel_id).expect("panel").edge_banding().is_empty(),
            "choosing the material alone writes no band"
        );

        let chosen = banding_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        let texts = painted(&chosen);
        assert!(texts.iter().any(|text| text == "Oak ABS edge"), "the chosen record is shown: {texts:?}");
        assert!(
            role_center(&chosen, egui::accesskit::Role::Button, "Rear").is_some(),
            "after a material is chosen the free segments are offered"
        );
        banding_click(&context, &mut card, &mut session, panel_id, egui::accesskit::Role::Button, "Rear");
        let panel = session.project().panel(panel_id).expect("panel");
        let band = panel
            .edge_banding()
            .iter()
            .find(|band| band.edge() == RectEdge::Bottom.id())
            .expect("pressing the segment wrote the band");
        assert_eq!(band.material(), oak, "the new band uses the explicitly chosen record");
        assert!(!band.included_in_size(), "an added band is outside the nominal size by default");
        session.undo().expect("one undo entry");
        assert!(session.project().panel(panel_id).expect("panel").edge_banding().is_empty(), "one undo removes it");
    }

    #[test]
    fn band_picker_lists_existing_unbanded_segments() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(
            available_band_segments(panel),
            vec![
                SegmentSource::Edge(RectEdge::Bottom.id()),
                SegmentSource::Edge(RectEdge::Right.id()),
                SegmentSource::Edge(RectEdge::Top.id()),
                SegmentSource::Edge(RectEdge::Left.id()),
            ]
        );
        assert!(listed_band_sources(panel).is_empty());

        run_action(
            &mut session,
            &Action::SetBand {
                panel: panel_id,
                edge: RectEdge::Bottom.id(),
                material: testkit::sample_edge_material_id(),
                included_in_size: false,
            },
        )
        .expect("band bottom");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(listed_band_sources(panel), vec![SegmentSource::Edge(RectEdge::Bottom.id())]);
        assert_eq!(available_band_segments(panel).len(), 3);

        let corner = RectCorner::BottomRight.id();
        run_action(
            &mut session,
            &Action::SetCorner {
                panel: panel_id,
                corner,
                feature: CornerFeatureKind::Radius { radius: Length::from_millimetres(20).expect("radius") },
            },
        )
        .expect("shape corner");
        let panel = session.project().panel(panel_id).expect("panel");
        assert!(available_band_segments(panel).contains(&SegmentSource::Corner(corner)));
        assert!(!available_band_segments(panel).contains(&SegmentSource::Corner(RectCorner::BottomLeft.id())));

        run_action(
            &mut session,
            &Action::SetCornerBand {
                panel: panel_id,
                corner,
                material: testkit::sample_edge_material_id(),
                included_in_size: false,
            },
        )
        .expect("band corner");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(listed_band_sources(panel).len(), 2);
        assert!(!available_band_segments(panel).contains(&SegmentSource::Corner(corner)));

        run_action(&mut session, &Action::ClearCornerBand { panel: panel_id, corner }).expect("clear corner band");
        let panel = session.project().panel(panel_id).expect("panel");
        assert!(available_band_segments(panel).contains(&SegmentSource::Corner(corner)));
    }

    #[test]
    fn to_contour_action_bakes_a_rectangle_and_refuses_a_ring() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");

        run_action(&mut session, &Action::ToContour { panel: panel_id }).expect("bake the outline");
        assert!(session.project().panel(panel_id).expect("panel").is_contour());

        let stored = session.project().revision();
        let error = run_action(&mut session, &Action::ToContour { panel: panel_id }).expect_err("already a ring");
        assert!(error.contains("already a contour"), "error was {error}");
        assert_eq!(session.project().revision(), stored);

        session.undo().expect("undo");
        assert!(!session.project().panel(panel_id).expect("panel").is_contour());
    }

    /// Draws only the trim rows of one panel type and hands back the texts and rectangles drawn.
    fn trim_rows(
        context: &egui::Context,
        panel_id: Id,
        panel: &Panel,
        kind: PanelType,
        events: Vec<egui::Event>,
        time: f64,
    ) -> Vec<(String, egui::Rect)> {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 400.0))),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                ui.set_max_width(300.0);
                let mut actions = Vec::new();
                let card = PanelCard { kind, ..Default::default() };
                card.show_end_trims(ui, panel_id, panel, &mut actions);
            },
        );
        output.textures_delta.clear();
        use egui::epaint::Shape;
        fn walk(shape: &Shape, rows: &mut Vec<(String, egui::Rect)>) {
            match shape {
                Shape::Text(text) => {
                    rows.push((text.galley.text().to_owned(), egui::Rect::from_min_size(text.pos, text.galley.size())));
                }
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, rows);
                    }
                }
                _ => {}
            }
        }
        let mut rows = Vec::new();
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut rows);
        }
        rows
    }

    #[test]
    fn the_trim_rows_name_each_end_with_the_products_word() {
        // U140/U264: a post's edge 1 is the rear and edge 2 the top; every edge row names the end
        // by the maker's word for the panel type, with no stable number mixed into the label.
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let cases = [
            (PanelType::Shelf, ["Rear", "Left", "Front", "Right"]),
            (PanelType::Post, ["Rear", "Top", "Front", "Bottom"]),
            (PanelType::Wall, ["Right", "Top", "Left", "Bottom"]),
        ];
        for (kind, words) in cases {
            let mut project = testkit::sample_project();
            let panel_id = Id::new(2).expect("panel id");
            project.set_panel_kind(panel_id, kind).expect("set the type");
            let panel = project.panel(panel_id).expect("panel").clone();
            let rows = trim_rows(&context, panel_id, &panel, kind, Vec::new(), 0.0);
            for word in words {
                assert!(
                    rows.iter().any(|(text, _)| text == word),
                    "{}: the trim row reads `{word}`: {rows:?}",
                    kind.word()
                );
            }
        }
    }

    #[test]
    fn a_contour_panels_segment_rows_print_ids_and_no_name_and_the_picker_prints_the_numbers() {
        // U140: contour segments print their own ids and invent no word; the band picker and the
        // corner rows print the same numeric labels as the trim rows.
        let (session, panel_id) = contour_session();
        let panel = session.project().panel(panel_id).expect("panel");
        let segment = panel
            .outline_contour()
            .and_then(|contour| contour.entries().first().map(|entry| entry.id()))
            .expect("a ring segment");
        assert_eq!(
            segment_label(PanelType::Shelf, panel, SegmentSource::Ring(segment), crate::Lang::En),
            Message::SegmentWith.with(crate::Lang::En, [segment.get().to_string().as_str()])
        );
        for (_, label) in bevel_sources(panel, PanelType::Shelf, crate::Lang::En) {
            assert!(label.starts_with("Segment "), "a ring row names its segment: {label:?}");
        }
        let mut project = testkit::sample_project();
        let panel_id = Id::new(2).expect("panel id");
        project.set_panel_kind(panel_id, PanelType::Post).expect("set the type");
        let panel = project.panel(panel_id).expect("panel").clone();
        for edge in RectEdge::ALL {
            let drawn = panel.kind().rect_edge_name(edge).text(crate::Lang::En);
            assert_eq!(segment_label(panel.kind(), &panel, SegmentSource::Edge(edge.id()), crate::Lang::En), drawn);
            assert!(!drawn.is_empty(), "every edge has a maker's word");
        }
        for corner in RectCorner::ALL {
            assert_eq!(corner_name(corner.id(), crate::Lang::En), corner.label());
            let label = Message::CornerWith.with(crate::Lang::En, [corner.label()]);
            assert!(
                segment_label(panel.kind(), &panel, SegmentSource::Corner(corner.id()), crate::Lang::En)
                    .starts_with(&label),
                "a corner row names the corner: {label:?}"
            );
        }
    }

    #[test]
    fn edge_labels_use_the_panel_types_words_with_no_numbers() {
        assert_eq!(edge_row_label(PanelType::Shelf, RectEdge::Bottom, crate::Lang::En), "Rear");
        assert_eq!(edge_row_label(PanelType::Shelf, RectEdge::Right, crate::Lang::En), "Left");
        assert_eq!(edge_row_label(PanelType::Shelf, RectEdge::Top, crate::Lang::En), "Front");
        assert_eq!(edge_row_label(PanelType::Shelf, RectEdge::Left, crate::Lang::En), "Right");
        assert_eq!(edge_row_label(PanelType::Post, RectEdge::Right, crate::Lang::En), "Top");
        assert_eq!(edge_row_label(PanelType::Wall, RectEdge::Bottom, crate::Lang::Ru), "Правый");
    }

    #[test]
    fn card_actions_dispatch_through_the_engine() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");

        let material = testkit::sample_material_id();
        let request = PanelMaterialSet { panel: panel_id, material };
        crate::command::dispatch(
            &mut session,
            MATERIAL_SET_ID,
            &crate::command::json(&request).expect("material parameters"),
        )
        .expect("set material");
        assert_eq!(session.project().panel(panel_id).expect("panel").material(), Some(material));

        let edge = EdgeId::new(1).expect("edge");
        run_action(
            &mut session,
            &Action::SetBand {
                panel: panel_id,
                edge,
                material: testkit::sample_edge_material_id(),
                included_in_size: true,
            },
        )
        .expect("set band");
        assert!(
            session.project().panel(panel_id).expect("panel").edge_banding().iter().any(|band| band.edge() == edge)
        );

        session.undo().expect("undo");
        assert!(session.project().panel(panel_id).expect("panel").edge_banding().is_empty());
    }

    #[test]
    fn contour_card_offers_banding_per_ring_segment() {
        let (mut session, panel_id) = contour_session();
        let panel = session.project().panel(panel_id).expect("panel");
        let segments = ring_segments(panel);
        assert_eq!(segments.len(), 4);
        assert_eq!(available_band_segments(panel), segments);
        assert!(listed_band_sources(panel).is_empty());

        let segment = panel.outline_contour().expect("ring").entries().first().expect("segment").id();
        run_action(
            &mut session,
            &Action::SetRingBand {
                panel: panel_id,
                segment,
                material: testkit::sample_edge_material_id(),
                included_in_size: true,
            },
        )
        .expect("band the ring segment");

        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(listed_band_sources(panel), vec![SegmentSource::Ring(segment)]);
        assert_eq!(available_band_segments(panel).len(), 3);
        assert!(!available_band_segments(panel).contains(&SegmentSource::Ring(segment)));
        assert_eq!(panel.ring_banding_at(segment).map(|band| band.included_in_size()), Some(true));

        session.undo().expect("undo");
        assert!(session.project().panel(panel_id).expect("panel").ring_banding_at(segment).is_none());
    }

    #[test]
    fn ring_band_clear_dispatches_through_the_engine() {
        let (mut session, panel_id) = contour_session();
        let segment = session
            .project()
            .panel(panel_id)
            .expect("panel")
            .outline_contour()
            .expect("ring")
            .entries()
            .first()
            .expect("segment")
            .id();
        run_action(
            &mut session,
            &Action::SetRingBand {
                panel: panel_id,
                segment,
                material: testkit::sample_edge_material_id(),
                included_in_size: false,
            },
        )
        .expect("band the ring segment");
        run_action(&mut session, &Action::ClearRingBand { panel: panel_id, segment }).expect("clear the ring band");
        assert!(session.project().panel(panel_id).expect("panel").ring_banding_at(segment).is_none());
        assert!(
            available_band_segments(session.project().panel(panel_id).expect("panel"))
                .contains(&SegmentSource::Ring(segment))
        );
    }

    #[test]
    fn contour_shape_section_offers_no_corners_or_bows() {
        let (mut session, panel_id) = contour_session();
        let fresh = session.edit_scope();
        let mut actions = Vec::new();
        let context = egui::Context::default();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))),
                ..Default::default()
            },
            |ui| {
                let panel = session.project().panel(panel_id).expect("panel");
                let rules = NodeRules::of(session.project(), panel_id);
                let mut card = PanelCard {
                    kind: PanelType::of_panel(panel, session.project().class(panel_id)),
                    ..Default::default()
                };
                let _ = card.show_shape(ui, panel_id, panel, ContourEntry::Ready, rules, fresh, &mut actions);
            },
        );
        output.textures_delta.clear();
        assert!(actions.is_empty(), "a contour panel must not offer corner or bow edits: {actions:?}");
    }

    #[test]
    fn corner_and_bow_actions_dispatch_through_the_engine() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let corner = RectCorner::TopRight.id();
        let edge = RectEdge::Top.id();

        run_action(
            &mut session,
            &Action::SetCorner {
                panel: panel_id,
                corner,
                feature: CornerFeatureKind::Radius { radius: Length::from_millimetres(25).expect("radius") },
            },
        )
        .expect("set corner");
        assert!(session.project().panel(panel_id).expect("panel").corner_feature(corner).is_some());

        run_action(
            &mut session,
            &Action::SetBow { panel: panel_id, edge, sagitta: Length::from_millimetres(12).expect("sagitta") },
        )
        .expect("set bow");
        assert!(session.project().panel(panel_id).expect("panel").edge_bow(edge).is_some());

        run_action(&mut session, &Action::ClearBow { panel: panel_id, edge }).expect("clear bow");
        assert!(session.project().panel(panel_id).expect("panel").edge_bow(edge).is_none());

        run_action(&mut session, &Action::ClearCorner { panel: panel_id, corner }).expect("clear corner");
        assert!(session.project().panel(panel_id).expect("panel").corner_feature(corner).is_none());
    }

    #[test]
    fn corner_band_actions_dispatch_through_the_engine() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let corner = RectCorner::BottomRight.id();

        run_action(
            &mut session,
            &Action::SetCorner {
                panel: panel_id,
                corner,
                feature: CornerFeatureKind::Chamfer {
                    incoming: Length::from_millimetres(12).expect("incoming"),
                    outgoing: Length::from_millimetres(8).expect("outgoing"),
                },
            },
        )
        .expect("set chamfer");
        run_action(
            &mut session,
            &Action::SetCornerBand {
                panel: panel_id,
                corner,
                material: testkit::sample_edge_material_id(),
                included_in_size: true,
            },
        )
        .expect("set corner band");
        assert!(session.project().panel(panel_id).expect("panel").corner_banding_at(corner).is_some());

        run_action(&mut session, &Action::ClearCornerBand { panel: panel_id, corner }).expect("clear corner band");
        assert!(session.project().panel(panel_id).expect("panel").corner_banding_at(corner).is_none());
    }

    #[test]
    fn band_actions_accept_a_shaped_panel() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let corner = RectCorner::BottomLeft.id();
        run_action(
            &mut session,
            &Action::SetCorner {
                panel: panel_id,
                corner,
                feature: CornerFeatureKind::Chamfer {
                    incoming: Length::from_millimetres(10).expect("incoming"),
                    outgoing: Length::from_millimetres(15).expect("outgoing"),
                },
            },
        )
        .expect("set chamfer");
        run_action(
            &mut session,
            &Action::SetBand {
                panel: panel_id,
                edge: RectEdge::Bottom.id(),
                material: testkit::sample_edge_material_id(),
                included_in_size: true,
            },
        )
        .expect("band shaped panel");
        assert!(
            session
                .project()
                .panel(panel_id)
                .expect("panel")
                .edge_banding()
                .iter()
                .any(|band| band.edge() == RectEdge::Bottom.id())
        );
    }

    #[test]
    fn an_end_trim_action_moves_its_side_through_the_engine() {
        // U124, ADR 0240: the card writes the end's own number, and the panel's size follows it.
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let before = session.project().panel(panel_id).expect("panel").nominal_size();
        let lap = Length::from_millimetres(-14).expect("a lap");
        run_action(&mut session, &Action::SetTrim { panel: panel_id, edge: RectEdge::Bottom.id(), trim: lap })
            .expect("the end is let out");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(panel.trims().get(RectEdge::Bottom.id()), lap, "the number is stored on the end");
        assert_eq!(panel.nominal_size(), before, "the frame — and so the origin — did not move");
        let geometry = panel.geometry_with_fallbacks().expect("the board resolves");
        assert_eq!(
            geometry.core_width(),
            before.width().checked_add(Length::from_millimetres(14).expect("a lap")).expect("a width"),
            "the material the number names grew by it"
        );
        assert_eq!(geometry.core_length(), before.length(), "the other pair is untouched");
    }

    #[test]
    fn the_card_draws_one_trim_field_per_end_and_refuses_a_ring() {
        // Four fields, one per nominal end, with the card's own edge words (ADR 0240).
        let context = egui::Context::default();
        crate::set_language(&context, crate::Lang::En);
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let texts = drawn_texts(&context, &mut session, panel_id);
        assert!(texts.iter().any(|text| text == Message::SectionEndTrims.text(crate::Lang::En)), "{texts:?}");
        for label in ["Rear", "Left", "Front", "Right"] {
            assert!(texts.iter().any(|text| text == label), "`{label}` is on the card");
        }

        // The card states what the numbers make of the board, beside the fields that make it (N31):
        // a 2 mm cut at one end and a 14 mm lap at the other leave a row that names the board's own
        // size, so the person reads one number instead of adding two up.
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let cut = Action::SetTrim { panel: panel_id, edge: RectEdge::Bottom.id(), trim: mm(2) };
        run_action(&mut session, &cut).expect("a cut end");
        let lap = Length::from_millimetres(-14).expect("a lap");
        let lapped = Action::SetTrim { panel: panel_id, edge: RectEdge::Top.id(), trim: lap };
        run_action(&mut session, &lapped).expect("a lap at the other end");
        let made = session.project().panel(panel_id).expect("panel").manufactured_size().expect("the board");
        assert_eq!(made.length(), Length::from_millimetres(700).expect("a length"), "the X pair is untouched");
        assert_eq!(made.width(), Length::from_millimetres(512).expect("a width"), "a cut and a lap make the board");
        let texts = drawn_texts(&context, &mut session, panel_id);
        assert!(!texts.iter().any(|text| text.contains("Made")), "the made row is gone: {texts:?}");

        // A ring stores a curve, not four nominal ends: the contour card omits the trims and bows
        // sections entirely (U223).
        let (mut session, ringed) = contour_session();
        let texts = drawn_texts(&context, &mut session, ringed);
        assert!(
            !texts.iter().any(|text| text == Message::SectionEndTrims.text(crate::Lang::En)),
            "a ring has no end-trims section: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text == Message::PanelTrimNotARectangle.text(crate::Lang::En)),
            "and no refusal sentence for a field it does not draw: {texts:?}"
        );
    }

    #[test]
    fn bevel_actions_dispatch_through_the_engine() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let source = EdgeRef::Rect { edge: RectEdge::Bottom.id() };

        run_action(
            &mut session,
            &Action::SetBevel { panel: panel_id, source, angle: Degrees::from_millidegrees(30_000) },
        )
        .expect("set the bevel");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(panel.bevel_at(source).map(|bevel| bevel.angle()), Some(Degrees::from_millidegrees(30_000)));

        run_action(&mut session, &Action::ClearBevel { panel: panel_id, source }).expect("clear the bevel");
        assert!(session.project().panel(panel_id).expect("panel").bevels().is_empty());

        // A banded edge has no square face left, and the card shows the engine's sentence.
        run_action(
            &mut session,
            &Action::SetBand {
                panel: panel_id,
                edge: RectEdge::Bottom.id(),
                material: testkit::sample_edge_material_id(),
                included_in_size: false,
            },
        )
        .expect("band the bottom edge");
        let error = run_action(
            &mut session,
            &Action::SetBevel { panel: panel_id, source, angle: Degrees::from_millidegrees(30_000) },
        )
        .expect_err("a banded edge cannot be beveled");
        assert!(error.contains("banded"), "error was {error}");
    }

    #[test]
    fn a_flat_panel_card_offers_no_bent_conversion_control() {
        // U223: bending a flat board is the standalone by-ends tool's job; the flat card has no
        // Bend section, no Flat / Bent wall / Wall arc choice and no form fields.
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let context = egui::Context::default();
        crate::set_language(&context, crate::Lang::En);
        let texts = drawn_texts(&context, &mut session, panel_id);
        for message in [
            Message::SectionBend,
            Message::BendFlat,
            Message::BendWall,
            Message::BendArc,
            Message::BendFlatHint,
            Message::BentLegA,
            Message::BendAngle,
            Message::BendRadius,
            Message::BentChord,
            Message::BendSagitta,
        ] {
            assert!(
                !texts.iter().any(|text| text == message.text(crate::Lang::En)),
                "a flat board has no bent-conversion {message:?}: {texts:?}"
            );
        }
    }

    /// A session with a bent wall panel in the open product, and its id.
    fn bent_wall_session() -> (Session, Id) {
        let (mut project, product) = testkit::sample_product_project();
        let form = BentForm::Wall {
            leg_a: mm(300),
            leg_b: mm(300),
            angle: Degrees::from_millidegrees(90_000),
            radius: mm(100),
            width: mm(500),
            symmetric: true,
            axis: BendAxis::Y,
            concave: false,
        };
        let id = project
            .add_panel_with_bend(
                product,
                "Bent side",
                form,
                Some(testkit::sample_material_id()),
                mm(18),
                Placement::IDENTITY,
            )
            .expect("bent panel");
        let mut session = Session::with_directory(project, testkit::sample_catalog());
        assert!(session.open_product(product), "the fixture product opens");
        (session, id)
    }

    #[test]
    fn the_bent_panel_card_keeps_every_panel_family_and_switches_its_form_in_one_undo() {
        let (mut session, id) = bent_wall_session();
        assert_eq!(
            session.project().class(id).and_then(|class| class.slug()),
            Some("bent-panel"),
            "a bent panel carries the bent furnType 10.16"
        );
        let context = egui::Context::default();
        crate::set_language(&context, crate::Lang::En);
        let texts = drawn_texts(&context, &mut session, id);
        // The full panel card is present beside the bend form fields.
        for message in [
            Message::Length,
            Message::Width,
            Message::SectionMaterial,
            Message::SectionOutline,
            Message::AddBanding,
            Message::CutoutByContour,
            Message::AddFastenerLine,
            Message::SectionBend,
            Message::BentSizeHint,
            Message::BentLegA,
            Message::BentLegB,
            Message::BendAngle,
            Message::BendRadius,
            Message::BentWidth,
            Message::BentSymmetric,
            Message::BentConcave,
            Message::BentAxis,
            Message::BendWall,
            Message::BendArc,
        ] {
            assert!(
                texts.iter().any(|text| text == message.text(crate::Lang::En)),
                "the bent panel card misses {message:?}: {texts:?}"
            );
        }
        assert!(!texts.iter().any(|text| text == Message::BentChord.text(crate::Lang::En)));

        // Banding on a bent panel is the panel's own banding record.
        run_action(
            &mut session,
            &Action::SetBand {
                panel: id,
                edge: RectEdge::Bottom.id(),
                material: testkit::sample_edge_material_id(),
                included_in_size: false,
            },
        )
        .expect("band the bent panel's edge");
        assert_eq!(
            session.project().panel(id).expect("panel").edge_banding().len(),
            1,
            "the banding record belongs to the bent panel itself"
        );

        // Click "Wall arc": the card dispatches `panel.bend.set` and the form changes in one undo.
        let size_before = session.project().panel(id).expect("panel").nominal_size();
        let before = session.project().revision();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 900.0));
        let render = |session: &mut Session, events: Vec<egui::Event>| {
            let output =
                context.run_ui(egui::RawInput { screen_rect: Some(rect), events, ..Default::default() }, |ui| {
                    let mut card = PanelCard { category: PanelCategory::Dimensions, ..Default::default() };
                    let _ = card.show(ui, session, Some(id), None, true, rect);
                });
            let at = output.platform_output.accesskit_update.as_ref().and_then(|update| {
                update.nodes.iter().find_map(|(_, node)| {
                    if node.label() == Some(Message::BendArc.text(crate::Lang::En)) {
                        let bounds = node.bounds()?;
                        Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
                    } else {
                        None
                    }
                })
            });
            output.drop_without_applying_deltas();
            at
        };
        let at = render(&mut session, Vec::new());
        if let Some(at) = at {
            render(
                &mut session,
                vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            assert_eq!(session.project().revision(), before.checked_next().expect("one revision"), "one undo entry");
            let panel = session.project().panel(id).expect("panel");
            assert!(matches!(panel.bend(), Some(BentForm::Arc { .. })), "the arc form is stored: {:?}", panel.bend());
            assert_eq!(panel.nominal_size(), size_before, "switching the form keeps the developed size");
            session.undo().expect("one undo restores the wall");
            assert!(matches!(session.project().panel(id).expect("panel").bend(), Some(BentForm::Wall { .. })));
        }
    }

    #[test]
    fn the_bent_panel_checkboxes_and_axis_write_the_form_in_one_undo() {
        let (mut session, id) = bent_wall_session();
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 900.0));
        let render = |session: &mut Session, events: Vec<egui::Event>, label: &str| -> Option<egui::Pos2> {
            let output =
                context.run_ui(egui::RawInput { screen_rect: Some(rect), events, ..Default::default() }, |ui| {
                    let mut card = PanelCard { category: PanelCategory::Dimensions, ..Default::default() };
                    let _ = card.show(ui, session, Some(id), None, true, rect);
                });
            let at = output.platform_output.accesskit_update.as_ref().and_then(|update| {
                update.nodes.iter().find_map(|(_, node)| {
                    if node.label() == Some(label) {
                        let bounds = node.bounds()?;
                        Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
                    } else {
                        None
                    }
                })
            });
            output.drop_without_applying_deltas();
            at
        };
        let press = |session: &mut Session, label: &str| {
            let at =
                render(session, Vec::new(), label).unwrap_or_else(|| panic!("the bent panel card draws `{label}`"));
            let _ = render(
                session,
                vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                label,
            );
        };

        let before = session.project().revision();
        press(&mut session, Message::BentSymmetric.text(crate::Lang::En));
        let after = session.project().revision();
        assert_eq!(after, before.checked_next().expect("one revision"), "Symmetric writes one edit");
        let Some(BentForm::Wall { symmetric, .. }) = session.project().panel(id).expect("panel").bend() else {
            panic!("the panel stays a bent wall");
        };
        assert!(!symmetric, "the checkbox stores the new value");
        session.undo().expect("undo the press");
        let Some(BentForm::Wall { symmetric, .. }) = session.project().panel(id).expect("panel").bend() else {
            panic!("the panel stays a bent wall");
        };
        assert!(symmetric, "one undo restores Symmetric");

        let before_axis = session.project().revision();
        press(&mut session, Message::BentAxisX.text(crate::Lang::En));
        let Some(BentForm::Wall { axis, .. }) = session.project().panel(id).expect("panel").bend() else {
            panic!("the panel stays a bent wall");
        };
        assert_eq!(axis, BendAxis::X, "the axis choice stores the new axis");
        assert_eq!(
            session.project().revision(),
            before_axis.checked_next().expect("one revision"),
            "the axis choice writes one edit"
        );
        session.undo().expect("undo the axis choice");
        let Some(BentForm::Wall { axis, .. }) = session.project().panel(id).expect("panel").bend() else {
            panic!("the panel stays a bent wall");
        };
        assert_eq!(axis, BendAxis::Y, "one undo restores the axis");

        press(&mut session, Message::BentConcave.text(crate::Lang::En));
        let Some(BentForm::Wall { concave, .. }) = session.project().panel(id).expect("panel").bend() else {
            panic!("the panel stays a bent wall");
        };
        assert!(concave, "the Concave checkbox stores the new value");
    }

    #[test]
    fn profile_actions_dispatch_and_the_card_lists_the_profile_section() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let source = EdgeRef::Rect { edge: RectEdge::Bottom.id() };
        let target = ProfileTarget::Edge { source };
        let radius = Length::from_millimetres(3).expect("3 mm");
        let profile = EdgeProfile::roundover(source, radius).expect("a profile");
        run_action(&mut session, &Action::SetProfile { panel: panel_id, target, profile }).expect("set profile");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(panel.profile_at(source).map(EdgeProfile::top_radius), Some(radius));

        run_action(&mut session, &Action::ClearProfile { panel: panel_id, target }).expect("clear profile");
        assert!(session.project().panel(panel_id).expect("panel").edge_profiles().is_empty());

        let context = egui::Context::default();
        crate::set_language(&context, crate::Lang::En);
        let texts = drawn_texts(&context, &mut session, panel_id);
        assert!(texts.iter().any(|text| text == Message::SectionProfiles.text(crate::Lang::En)), "{texts:?}");
    }

    /// One frame of the card's end-profile rows, returning the actions it asked for and the frame.
    fn profile_frame(
        context: &egui::Context,
        session: &Session,
        panel_id: Id,
        events: Vec<egui::Event>,
    ) -> (Vec<Action>, egui::FullOutput) {
        let mut actions = Vec::new();
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 800.0))),
                events,
                ..Default::default()
            },
            |ui| {
                if let Some(panel) = session.project().panel(panel_id) {
                    let mut card = PanelCard {
                        kind: PanelType::of_panel(panel, session.project().class(panel_id)),
                        ..Default::default()
                    };
                    card.show_profiles(ui, panel_id, panel, &mut actions);
                }
            },
        );
        (actions, output)
    }

    #[test]
    fn banded_and_beveled_profile_rows_explain_their_state_and_clear_the_conflict() {
        // U189: the card says why a row cannot take a profile before a number is typed, and a
        // banded edge says the profile will trim its band with a one-click clear beside it. The
        // rows stay compact: the numbers live in the profile card, not in ten inline fields.
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        run_action(
            &mut session,
            &Action::SetBand {
                panel: panel_id,
                edge: RectEdge::Bottom.id(),
                material: testkit::sample_edge_material_id(),
                included_in_size: false,
            },
        )
        .expect("band the bottom edge");
        let top = EdgeRef::Rect { edge: RectEdge::Top.id() };
        run_action(
            &mut session,
            &Action::SetBevel { panel: panel_id, source: top, angle: Degrees::from_millidegrees(45_000) },
        )
        .expect("bevel the top edge");

        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let (_, output) = profile_frame(&context, &session, panel_id, Vec::new());
        let texts = painted(&output);
        assert!(texts.iter().any(|text| text.contains("The profile trims the edge band on this edge.")), "{texts:?}");
        assert!(texts.iter().any(|text| text == Message::ProfileClearBand.text(crate::Lang::En)), "{texts:?}");
        assert!(texts.iter().any(|text| text == Message::ProfileConflictBevel.text(crate::Lang::En)), "{texts:?}");
        assert!(texts.iter().any(|text| text == Message::ProfileClearBevel.text(crate::Lang::En)), "{texts:?}");
        // The rows are one line of summary each; no radius fields are dumped into the inspector.
        let tops = texts.iter().filter(|text| *text == Message::ProfileTopRadius.text(crate::Lang::En)).count();
        assert_eq!(tops, 0, "the radius fields live in the profile card: {texts:?}");
        for label in ["Rear", "Left", "Front", "Right"] {
            assert!(texts.iter().any(|text| text == label), "`{label}` is a profile row: {texts:?}");
        }
        for message in [
            Message::ProfileBandTrimmed,
            Message::ProfileWholeContourBandTrimmed,
            Message::ProfileClearBand,
            Message::ProfileConflictBevel,
            Message::ProfileConflictWholeContourBevel,
            Message::ProfileConflictWholeContourOverlap,
            Message::ProfileConflictEdgeUnderWholeContour,
            Message::ProfileLimitReached,
            Message::ProfileClearBevel,
            Message::ProfileRadiiTooLarge,
            Message::ProfileCutoutUnsupported,
            Message::ProfileShiftFaceA,
            Message::ProfileShiftFaceB,
            Message::DiagProfileNotBuildable,
        ] {
            assert!(!message.text(crate::Lang::Ru).trim().is_empty(), "{message:?} has Russian words");
        }

        // Clear band dispatches the edge's band clear.
        let at = role_center(&output, egui::accesskit::Role::Button, Message::ProfileClearBand.text(crate::Lang::En))
            .expect("the banded row draws its clear button");
        output.drop_without_applying_deltas();
        let mut actions = Vec::new();
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            let (asked, frame) = profile_frame(&context, &session, panel_id, events);
            actions.extend(asked);
            frame.drop_without_applying_deltas();
        }
        assert!(
            actions.iter().any(|action| matches!(
                action,
                Action::ClearBand { panel, edge } if *panel == panel_id && *edge == RectEdge::Bottom.id()
            )),
            "Clear band asks for the band's removal: {actions:?}"
        );

        // Clear bevel dispatches the conflicting bevel's removal.
        let (_, output) = profile_frame(&context, &session, panel_id, Vec::new());
        let at = role_center(&output, egui::accesskit::Role::Button, Message::ProfileClearBevel.text(crate::Lang::En))
            .expect("the beveled row draws its clear button");
        output.drop_without_applying_deltas();
        let mut actions = Vec::new();
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            let (asked, frame) = profile_frame(&context, &session, panel_id, events);
            actions.extend(asked);
            frame.drop_without_applying_deltas();
        }
        assert!(
            actions.iter().any(|action| matches!(
                action,
                Action::ClearBevel { panel, source } if *panel == panel_id && *source == top
            )),
            "Clear bevel asks for the bevel's removal: {actions:?}"
        );
    }

    #[test]
    fn a_free_profile_row_opens_the_card_and_its_radius_writes_the_profile() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let target = ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Bottom.id() } };
        let mut window = ProfileWindow::open(panel_id, target, None, egui::Rect::NOTHING);
        window.top = 3.0;
        window.commit(&mut session, crate::Lang::En).expect("the profile is written");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(
            panel.profile_on(target).map(EdgeProfile::top_radius),
            Some(mm(3)),
            "the card's radius becomes the panel's profile"
        );
    }

    #[test]
    fn a_new_bottom_only_profile_derives_face_b_and_does_not_send_a_hidden_shift() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let target = ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Bottom.id() } };
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let texts = |context: &egui::Context, window: &mut ProfileWindow| {
            let output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360.0, 420.0))),
                    ..Default::default()
                },
                |ui| window.fields(ui, crate::Lang::En, Length::from_millimetres(18).expect("thickness")),
            );
            let texts = painted(&output);
            output.drop_without_applying_deltas();
            texts
        };

        let mut bottom_only = ProfileWindow::open(panel_id, target, None, egui::Rect::NOTHING);
        bottom_only.bottom = 3.0;
        let labels = texts(&context, &mut bottom_only);
        assert!(
            labels.iter().any(|text| text == Message::ProfileShiftFaceB.text(crate::Lang::En)),
            "a bottom-only draft names the face it sits on: {labels:?}"
        );
        bottom_only.commit(&mut session, crate::Lang::En).expect("the bottom-only profile writes");
        let stored = session.project().panel(panel_id).expect("panel").profile_on(target).expect("profile");
        assert_eq!(stored.shift(), ThicknessShift::ONE, "the commit derives face B, not the hidden default zero");

        let mut top_only = ProfileWindow::open(panel_id, target, None, egui::Rect::NOTHING);
        top_only.top = 3.0;
        let labels = texts(&context, &mut top_only);
        assert!(
            labels.iter().any(|text| text == Message::ProfileShiftFaceA.text(crate::Lang::En)),
            "a top-only draft names face A: {labels:?}"
        );
        top_only.commit(&mut session, crate::Lang::En).expect("the top-only profile writes");
        let stored = session.project().panel(panel_id).expect("panel").profile_on(target).expect("profile");
        assert_eq!(stored.shift(), ThicknessShift::ZERO);

        let mut both = ProfileWindow::open(panel_id, target, None, egui::Rect::NOTHING);
        both.top = 3.0;
        both.bottom = 2.0;
        both.shift = 0.25;
        let labels = texts(&context, &mut both);
        assert!(
            !labels.iter().any(|text| {
                *text == Message::ProfileShiftFaceA.text(crate::Lang::En)
                    || *text == Message::ProfileShiftFaceB.text(crate::Lang::En)
            }),
            "both radii expose the editable Shift instead of a derived face: {labels:?}"
        );
        both.commit(&mut session, crate::Lang::En).expect("the two-radius profile writes");
        let stored = session.project().panel(panel_id).expect("panel").profile_on(target).expect("profile");
        assert_eq!(stored.shift(), ThicknessShift::from_parts(2_500).expect("quarter shift"));
    }

    #[test]
    fn an_oversized_corner_treatment_shows_its_limit_before_apply_and_dispatches_nothing() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let corner = first_corner();
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut card = PanelCard::default();
        let anchor = egui::Rect::from_min_size(egui::pos2(360.0, 40.0), egui::vec2(100.0, 24.0));

        card.corner_window = Some(CornerWindow::open(panel_id, corner, None, anchor));
        if let Some(window) = card.corner_window.as_mut() {
            window.mode = CornerMode::Radius;
            window.radius = 501.0;
        }
        corner_frame(&context, &mut card, &mut session, panel_id, Vec::new()).drop_without_applying_deltas();
        let shown = corner_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        let texts = painted(&shown);
        assert!(
            texts.iter().any(|text| text == "Maximum radius 500 mm on the adjacent sides."),
            "the radius field states the adjacent-side limit: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text.contains("The radius exceeds the 500 mm available")),
            "an oversized radius is named before Apply: {texts:?}"
        );
        let revision = session.project().revision();
        let apply = role_center(&shown, egui::accesskit::Role::Button, Message::Apply.text(crate::Lang::En))
            .unwrap_or_else(|| panic!("the corner card draws Apply: {texts:?}"));
        press_at(&context, &mut card, &mut session, panel_id, apply);
        assert_eq!(session.project().revision(), revision, "Apply dispatches no command for an oversized radius");
        assert!(card.corner_window.is_some(), "the card stays open with its mistake");
        assert!(
            session.project().panel(panel_id).and_then(|panel| panel.corner_feature(corner)).is_none(),
            "nothing reached the document"
        );

        card.corner_window = Some(CornerWindow::open(panel_id, corner, None, anchor));
        if let Some(window) = card.corner_window.as_mut() {
            window.mode = CornerMode::Chamfer;
            window.incoming = 501.0;
            window.outgoing = 10.0;
        }
        corner_frame(&context, &mut card, &mut session, panel_id, Vec::new()).drop_without_applying_deltas();
        let shown = corner_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        let texts = painted(&shown);
        assert!(
            texts.iter().any(|text| text == "Maximum in 500 mm, out 700 mm on the adjacent sides."),
            "the chamfer fields state each adjacent-side limit: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text.contains("The setbacks exceed the sides available")),
            "an oversized chamfer is named before Apply: {texts:?}"
        );
        let apply = role_center(&shown, egui::accesskit::Role::Button, Message::Apply.text(crate::Lang::En))
            .unwrap_or_else(|| panic!("the chamfer card draws Apply: {texts:?}"));
        press_at(&context, &mut card, &mut session, panel_id, apply);
        assert_eq!(session.project().revision(), revision, "Apply dispatches no command for an oversized chamfer");
        assert!(card.corner_window.is_some(), "and the chamfer card stays open");
    }

    #[test]
    fn a_profile_radius_sum_over_thickness_shows_the_limit_before_apply_and_dispatches_nothing() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let target = ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Bottom.id() } };
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut card = PanelCard::default();
        let anchor = egui::Rect::from_min_size(egui::pos2(360.0, 40.0), egui::vec2(100.0, 24.0));
        card.profile_window = Some(ProfileWindow::open(panel_id, target, None, anchor));
        if let Some(window) = card.profile_window.as_mut() {
            window.top = 12.0;
            window.bottom = 12.0;
        }
        corner_frame(&context, &mut card, &mut session, panel_id, Vec::new()).drop_without_applying_deltas();
        let shown = corner_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        let texts = painted(&shown);
        assert!(
            texts.iter().any(|text| text == "Each radius up to 18 mm (panel thickness)."),
            "the profile fields state the thickness limit: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text == "The radii together exceed the 18 mm thickness."),
            "the sum over thickness is named before Apply: {texts:?}"
        );
        let revision = session.project().revision();
        let apply = role_center(&shown, egui::accesskit::Role::Button, Message::Apply.text(crate::Lang::En))
            .unwrap_or_else(|| panic!("the profile card draws Apply: {texts:?}"));
        press_at(&context, &mut card, &mut session, panel_id, apply);
        assert_eq!(session.project().revision(), revision, "Apply dispatches no command for the oversized pair");
        assert!(card.profile_window.is_some(), "the profile card stays open with its mistake");
        assert!(
            session.project().panel(panel_id).and_then(|panel| panel.profile_on(target)).is_none(),
            "no profile reached the document"
        );
    }

    #[test]
    fn a_cutout_profile_is_refused_with_a_readable_message_and_the_card_offers_clear() {
        let (project, panel_id) = testkit::sample_project_with_cutout_profile();
        let mut session = Session::with_directory(project, testkit::sample_catalog());
        let machining = session.project().panel(panel_id).expect("panel").machining().first().expect("cutout").id();
        let target = ProfileTarget::Cutout { machining };
        let label = Message::ProfileCutout.with(crate::Lang::En, [machining.get().to_string().as_str()]);
        assert!(label.starts_with("Cutout "), "the card names the cutout: {label}");

        let mut window = ProfileWindow::open(panel_id, target, None, egui::Rect::NOTHING);
        window.top = 3.0;
        let revision = session.project().revision();
        for lang in [crate::Lang::En, crate::Lang::Ru] {
            let error = window.commit(&mut session, lang).expect_err("a cutout profile is refused");
            assert_eq!(error, Message::ProfileCutoutUnsupported.text(lang));
            assert!(error.contains("cutout") || error.contains("вырез"), "readable sentence: {error}");
        }
        assert_eq!(session.project().revision(), revision, "the refusal dispatches nothing");

        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let (_, output) = profile_frame(&context, &session, panel_id, Vec::new());
        let texts = painted(&output);
        output.drop_without_applying_deltas();
        assert!(texts.iter().any(|text| text == &label), "the legacy cutout row is shown: {texts:?}");
        assert!(
            texts.iter().any(|text| text == Message::ProfileCutoutUnsupported.text(crate::Lang::En)),
            "the row explains why it is blocked: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text == Message::Clear.text(crate::Lang::En)),
            "the row offers Clear: {texts:?}"
        );
    }

    #[test]
    fn a_contour_edge_profile_explains_its_overlap_with_the_whole_contour() {
        let (mut session, panel_id) = contour_session();
        let panel = session.project().panel(panel_id).expect("panel").clone();
        let segment = panel
            .outline_contour()
            .and_then(|contour| contour.entries().first().map(|entry| entry.id()))
            .expect("a ring segment");
        let source = EdgeRef::Ring { segment };
        let target = ProfileTarget::Edge { source };
        let profile = EdgeProfile::roundover(source, mm(3)).expect("a profile");
        run_action(&mut session, &Action::SetProfile { panel: panel_id, target, profile })
            .expect("profile a ring edge");

        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let (_, output) = profile_frame(&context, &session, panel_id, Vec::new());
        let texts = painted(&output);
        output.drop_without_applying_deltas();
        assert!(
            texts.iter().any(|text| text == Message::ProfileConflictWholeContourOverlap.text(crate::Lang::En)),
            "the whole-contour row names its conflicting edge profile: {texts:?}"
        );
        let tops = texts.iter().filter(|text| *text == Message::ProfileTopRadius.text(crate::Lang::En)).count();
        assert_eq!(tops, 0, "the radius rows live in the profile card: {texts:?}");
        assert!(texts.iter().any(|text| text == "Segment 1"), "the profiled ring edge keeps its row: {texts:?}");
    }

    #[test]
    fn the_bevel_rows_cover_straight_edges_only() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let panel = session.project().panel(panel_id).expect("panel");
        assert_eq!(
            bevel_sources(panel, PanelType::Shelf, crate::Lang::En)
                .iter()
                .map(|(source, _)| *source)
                .collect::<Vec<_>>(),
            vec![
                EdgeRef::Rect { edge: RectEdge::Bottom.id() },
                EdgeRef::Rect { edge: RectEdge::Right.id() },
                EdgeRef::Rect { edge: RectEdge::Top.id() },
                EdgeRef::Rect { edge: RectEdge::Left.id() },
            ]
        );

        // A bow draws its edge as an arc, so that edge is not offered.
        run_action(
            &mut session,
            &Action::SetBow {
                panel: panel_id,
                edge: RectEdge::Right.id(),
                sagitta: Length::from_millimetres(6).expect("bow"),
            },
        )
        .expect("bow the right edge");
        let panel = session.project().panel(panel_id).expect("panel");
        assert!(
            !bevel_sources(panel, PanelType::Shelf, crate::Lang::En)
                .iter()
                .any(|(source, _)| *source == EdgeRef::Rect { edge: RectEdge::Right.id() })
        );
    }

    /// One frame of the card's bevel rows.
    fn bevel_frame(
        context: &mut egui::Context,
        session: &Session,
        panel_id: Id,
        events: Vec<egui::Event>,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))),
                events,
                ..Default::default()
            },
            |ui| {
                if let Some(panel) = session.project().panel(panel_id) {
                    let card = PanelCard {
                        kind: PanelType::of_panel(panel, session.project().class(panel_id)),
                        ..Default::default()
                    };
                    card.show_bevels(ui, panel_id, panel, &mut actions);
                }
            },
        );
        output.textures_delta.clear();
        actions
    }

    #[test]
    fn typing_an_angle_writes_the_bevel_and_zero_clears_it() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let source = EdgeRef::Rect { edge: RectEdge::Bottom.id() };
        let mut context = egui::Context::default();

        bevel_frame(&mut context, &session, panel_id, Vec::new());
        bevel_frame(&mut context, &session, panel_id, vec![key_event(egui::Key::Tab)]);
        bevel_frame(&mut context, &session, panel_id, Vec::new());
        let typed = bevel_frame(&mut context, &session, panel_id, vec![egui::Event::Text("30".to_owned())]);
        assert!(typed.is_empty(), "typing must not dispatch before the edit ends");
        let mut actions = bevel_frame(&mut context, &session, panel_id, vec![key_event(egui::Key::Enter)]);
        actions.extend(bevel_frame(&mut context, &session, panel_id, Vec::new()));

        assert!(
            actions.iter().any(|action| matches!(
                action,
                Action::SetBevel { source: edited, angle, .. }
                    if *edited == source && *angle == Degrees::from_millidegrees(30_000)
            )),
            "typing 30 must write a 30 degree bevel on the bottom edge, got {actions:?}"
        );

        // The document now holds the bevel, so the card offers the value the document has.
        for action in &actions {
            run_action(&mut session, action).expect("apply the typed bevel");
        }
        assert!(session.project().panel(panel_id).expect("panel").bevel_at(source).is_some());

        // Typing zero on a set edge clears it, the same as the button does.
        bevel_frame(&mut context, &session, panel_id, Vec::new());
        bevel_frame(&mut context, &session, panel_id, vec![key_event(egui::Key::Tab)]);
        bevel_frame(&mut context, &session, panel_id, Vec::new());
        bevel_frame(&mut context, &session, panel_id, vec![egui::Event::Text("0".to_owned())]);
        let mut clearing = bevel_frame(&mut context, &session, panel_id, vec![key_event(egui::Key::Enter)]);
        clearing.extend(bevel_frame(&mut context, &session, panel_id, Vec::new()));
        assert!(
            clearing
                .iter()
                .any(|action| matches!(action, Action::ClearBevel { source: edited, .. } if *edited == source)),
            "typing 0 must clear the bevel, got {clearing:?}"
        );
    }

    #[test]
    fn the_corner_row_lists_the_numbers_its_treatment_holds() {
        // U146: the row is one button, so the hover is where a maker reads what the treatment holds
        // without opening the card. A square corner holds nothing and says nothing.
        let corner = first_corner();
        let radius = CornerFeature::new(corner, CornerFeatureKind::Radius { radius: mm(20) }).expect("a radius");
        assert_eq!(corner_hover(Some(radius), crate::Lang::En).as_deref(), Some("Radius 20 mm"));
        let chamfer = CornerFeature::new(corner, CornerFeatureKind::Chamfer { incoming: mm(10), outgoing: mm(12) })
            .expect("a chamfer");
        assert_eq!(corner_hover(Some(chamfer), crate::Lang::En).as_deref(), Some("in 10 mm, out 12 mm"));
        assert_eq!(corner_hover(None, crate::Lang::En), None);
        assert_eq!(corner_hover(Some(radius), crate::Lang::Ru).as_deref(), Some("Радиус 20 mm"));
    }

    #[test]
    fn the_corner_card_reads_the_treatment_and_keeps_a_default_for_each() {
        let corner = first_corner();
        let anchor = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(40.0, 20.0));
        let default = default_feature_length().millimetres_f64();

        let empty = CornerWindow::open(Id::new(2).expect("id"), corner, None, anchor);
        assert_eq!(empty.mode, CornerMode::None);
        assert_eq!((empty.radius, empty.incoming, empty.outgoing), (default, default, default));

        let radius = CornerFeature::new(corner, CornerFeatureKind::Radius { radius: mm(20) }).expect("radius");
        let read = CornerWindow::open(Id::new(2).expect("id"), corner, Some(radius), anchor);
        assert_eq!(read.mode, CornerMode::Radius);
        assert_eq!(read.radius, 20.0, "the card opens on the number the panel holds");
        assert_eq!((read.incoming, read.outgoing), (default, default), "and defaults beside it");

        let chamfer = CornerFeature::new(corner, CornerFeatureKind::Chamfer { incoming: mm(8), outgoing: mm(14) })
            .expect("chamfer");
        let read = CornerWindow::open(Id::new(2).expect("id"), corner, Some(chamfer), anchor);
        assert_eq!(read.mode, CornerMode::Chamfer);
        assert_eq!((read.incoming, read.outgoing), (8.0, 14.0));
        assert_eq!(read.radius, default);

        assert_eq!(positive_length(0.0), None);
        assert_eq!(positive_length(-5.0), None);
        assert!(signed_length(-5.0).is_some());
    }

    /// The middle of the accessibility node with `role` and label `label`.
    fn role_center(output: &egui::FullOutput, role: egui::accesskit::Role, label: &str) -> Option<egui::Pos2> {
        let update = output.platform_output.accesskit_update.as_ref()?;
        update.nodes.iter().find_map(|(_, node)| {
            if node.role() != role || node.label() != Some(label) {
                return None;
            }
            let bounds = node.bounds()?;
            Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
        })
    }

    /// The middle of the painted text whose galley is exactly `text`.
    fn text_center(output: &egui::FullOutput, text: &str) -> Option<egui::Pos2> {
        fn walk(shape: &egui::Shape, text: &str, found: &mut Option<egui::Pos2>) {
            match shape {
                egui::Shape::Text(galley) if galley.galley.text() == text => {
                    *found = Some(galley.visual_bounding_rect().center());
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, text, found);
                    }
                }
                _ => {}
            }
        }
        let mut found = None;
        for clipped in &output.shapes {
            walk(&clipped.shape, text, &mut found);
        }
        found
    }

    /// The middle of the number field showing `value`, which publishes the number and no label.
    fn spin_center(output: &egui::FullOutput, value: f64) -> Option<egui::Pos2> {
        let update = output.platform_output.accesskit_update.as_ref()?;
        update.nodes.iter().find_map(|(_, node)| {
            if node.role() != egui::accesskit::Role::SpinButton {
                return None;
            }
            if (node.numeric_value()? - value).abs() > 1.0e-6 {
                return None;
            }
            let bounds = node.bounds()?;
            Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
        })
    }

    /// Every text one frame painted.
    fn painted(output: &egui::FullOutput) -> Vec<String> {
        let mut texts = Vec::new();
        fn walk(shape: &egui::Shape, texts: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => texts.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, texts);
                    }
                }
                _ => {}
            }
        }
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut texts);
        }
        texts
    }

    /// One frame of the outline rows and then the corner card, in the order the shell draws them.
    fn corner_frame(
        context: &egui::Context,
        card: &mut PanelCard,
        session: &mut Session,
        panel_id: Id,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 800.0))),
                events,
                ..Default::default()
            },
            |ui| {
                if let Some(panel) = session.project().panel(panel_id) {
                    card.show_outline(ui, panel_id, panel);
                }
                card.show_corner_card(
                    context,
                    session,
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 800.0)),
                );
            },
        );
        output.textures_delta.clear();
        output
    }

    /// Presses the pointer at `at` over three frames of `corner_frame`.
    fn press_at(context: &egui::Context, card: &mut PanelCard, session: &mut Session, panel_id: Id, at: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        corner_frame(context, card, session, panel_id, vec![egui::Event::PointerMoved(at)]);
        corner_frame(context, card, session, panel_id, vec![button(true)]);
        corner_frame(context, card, session, panel_id, vec![button(false)]);
    }

    #[test]
    fn the_corner_button_opens_the_card_and_the_confirm_writes_one_undo_entry() {
        // U146, the owner's report: a corner was a combo that grew a radius or two chamfer fields to
        // its right, which did not fit the card. The row is one button now; the treatment list and
        // its numbers live in a parameter card over the scene, and its confirm is one command.
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let corner = first_corner();
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut card = PanelCard::default();

        // The row draws one button, named with its corner so four corners are four controls.
        let first = corner_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        let named =
            corner_segment_label(session.project().panel(panel_id).expect("the sample panel"), corner, crate::Lang::En);
        let at = role_center(&first, egui::accesskit::Role::Button, &named)
            .unwrap_or_else(|| panic!("the corner row draws a button named {named:?}"));
        press_at(&context, &mut card, &mut session, panel_id, at);
        assert!(card.corner_window.is_some(), "the press opens the card");

        // The card paints on the next frame: the title, the three treatments and the two buttons.
        let opened = corner_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        let texts = painted(&opened);
        for word in ["Corner 1", "None", "Radius", "Chamfer", "Apply", "Cancel"] {
            assert!(texts.iter().any(|text| text == word), "the card draws {word:?}: {texts:?}");
        }
        let rect = card.corner_window.as_ref().and_then(|window| window.card.rect()).expect("the card's rectangle");
        assert!(rect.width() <= 300.5, "the card is not wider than the inspector's column: {rect:?}");

        // Pick the radius, type 12 mm into its one field and confirm.
        let chip = role_center(&opened, egui::accesskit::Role::Button, Message::CornerRadius.text(crate::Lang::En))
            .expect("the card offers the radius");
        press_at(&context, &mut card, &mut session, panel_id, chip);
        let picked = corner_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        let field = spin_center(&picked, 10.0)
            .unwrap_or_else(|| panic!("the radius field holds the default: {:?}", painted(&picked)));
        press_at(&context, &mut card, &mut session, panel_id, field);
        corner_frame(&context, &mut card, &mut session, panel_id, vec![egui::Event::Text("12".to_owned())]);
        let typed = corner_frame(&context, &mut card, &mut session, panel_id, vec![key_event(egui::Key::Enter)]);
        assert!(
            session.project().panel(panel_id).and_then(|panel| panel.corner_feature(corner)).is_none(),
            "typing in the card writes nothing: {:?}",
            painted(&typed)
        );

        let before = session.project().revision();
        let apply = role_center(&typed, egui::accesskit::Role::Button, Message::Apply.text(crate::Lang::En))
            .unwrap_or_else(|| panic!("the card draws its confirm: {:?}", painted(&typed)));
        press_at(&context, &mut card, &mut session, panel_id, apply);
        assert_eq!(
            session
                .project()
                .panel(panel_id)
                .and_then(|panel| panel.corner_feature(corner))
                .map(CornerFeature::feature),
            Some(CornerFeatureKind::Radius { radius: mm(12) }),
            "the confirm writes the number the card holds"
        );
        assert_eq!(session.project().revision(), before.checked_next().expect("one revision"), "as one undo entry");
        assert!(card.corner_window.is_none(), "and the card closes");
        session.undo().expect("one undo");
        assert!(
            session.project().panel(panel_id).and_then(|panel| panel.corner_feature(corner)).is_none(),
            "the treatment came back in one step"
        );
        assert!(!session.can_undo());
    }

    #[test]
    fn escape_closes_the_corner_card_without_a_write() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut card = PanelCard::default();
        let corner = first_corner();
        let radius = CornerFeature::new(corner, CornerFeatureKind::Radius { radius: mm(20) }).expect("radius");
        run_action(&mut session, &Action::SetCorner { panel: panel_id, corner, feature: radius.feature() })
            .expect("the corner starts treated");
        card.corner_window = Some(CornerWindow::open(
            panel_id,
            corner,
            Some(radius),
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(40.0, 20.0)),
        ));
        corner_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        let before = session.project().revision();
        corner_frame(&context, &mut card, &mut session, panel_id, vec![key_event(egui::Key::Escape)]);
        assert!(card.corner_window.is_none(), "Escape takes the card down");
        assert_eq!(session.project().revision(), before, "and writes nothing");
        assert_eq!(
            session
                .project()
                .panel(panel_id)
                .and_then(|panel| panel.corner_feature(corner))
                .map(CornerFeature::feature),
            Some(CornerFeatureKind::Radius { radius: mm(20) }),
            "the document keeps the treatment it had"
        );
    }

    /// One frame of the bowed-edge rows only, so its fields are the first focus stops of the frame.
    fn bow_frame(
        context: &mut egui::Context,
        session: &Session,
        panel_id: Id,
        events: Vec<egui::Event>,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))),
                events,
                ..Default::default()
            },
            |ui| {
                if let Some(panel) = session.project().panel(panel_id) {
                    let card = PanelCard {
                        kind: PanelType::of_panel(panel, session.project().class(panel_id)),
                        ..Default::default()
                    };
                    card.show_bowed_edges(ui, panel_id, panel, &mut actions);
                }
            },
        );
        output.textures_delta.clear();
        actions
    }

    #[test]
    fn a_typed_bowed_edge_commits_on_enter() {
        let session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let mut context = egui::Context::default();
        bow_frame(&mut context, &session, panel_id, Vec::new());
        // The rows draw the four ends in order, so one Tab takes the first field.
        bow_frame(&mut context, &session, panel_id, vec![key_event(egui::Key::Tab)]);
        bow_frame(&mut context, &session, panel_id, Vec::new());
        let typed = bow_frame(&mut context, &session, panel_id, vec![egui::Event::Text("7".to_owned())]);
        assert!(typed.is_empty(), "typing must not dispatch before the edit ends");
        let mut actions = bow_frame(&mut context, &session, panel_id, vec![key_event(egui::Key::Enter)]);
        actions.extend(bow_frame(&mut context, &session, panel_id, Vec::new()));

        let edge = RectEdge::Bottom.id();
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, Action::SetBow { edge: edited, sagitta, .. } if *edited == edge && *sagitta == mm(7))),
            "typing 7 must commit a 7 mm bow on the bottom edge, got {actions:?}"
        );
    }

    #[test]
    fn a_typed_end_trim_commits_on_enter_and_the_rows_name_the_ends_by_word() {
        let session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel_id = Id::new(2).expect("panel id");
        let frame = |context: &mut egui::Context, events: Vec<egui::Event>| {
            let mut actions = Vec::new();
            let output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 400.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.set_max_width(300.0);
                    if let Some(panel) = session.project().panel(panel_id) {
                        let card = PanelCard::default();
                        card.show_end_trims(ui, panel_id, panel, &mut actions);
                    }
                },
            );
            let texts = painted(&output);
            output.drop_without_applying_deltas();
            (actions, texts)
        };
        let mut context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let (_, texts) = frame(&mut context, Vec::new());
        for label in ["Rear", "Left", "Front", "Right"] {
            assert!(texts.iter().any(|text| text == label), "the trim row reads `{label}`: {texts:?}");
        }
        // The rows draw the four ends in order, so one Tab takes the first field (the rear end).
        frame(&mut context, vec![key_event(egui::Key::Tab)]);
        frame(&mut context, Vec::new());
        let (actions, _) = frame(&mut context, vec![egui::Event::Text("5".to_owned())]);
        assert!(actions.is_empty(), "typing must not dispatch before the edit ends");
        let (mut actions, _) = frame(&mut context, vec![key_event(egui::Key::Enter)]);
        let (more, _) = frame(&mut context, Vec::new());
        actions.extend(more);
        assert!(
            actions.iter().any(|action| matches!(
                action,
                Action::SetTrim { edge, trim, .. } if *edge == RectEdge::Bottom.id() && *trim == mm(5)
            )),
            "typing 5 must commit a 5 mm trim on the rear end, got {actions:?}"
        );
    }

    fn key_event(key: egui::Key) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    fn mm(millimetres: i64) -> Length {
        Length::from_millimetres(millimetres).expect("millimetres")
    }

    fn first_corner() -> VertexId {
        RectCorner::ALL.first().copied().expect("first corner").id()
    }

    /// Every text the card drew in any category, in draw order.
    fn drawn_texts(context: &egui::Context, session: &mut Session, panel: Id) -> Vec<String> {
        let mut texts = Vec::new();
        let output = crate::section::opening::card(
            context,
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 2600.0)),
            |ui| {
                for category in PanelCategory::ALL {
                    let mut card = PanelCard { category, ..Default::default() };
                    let _ = card.show(ui, session, Some(panel), None, true, egui::Rect::NOTHING);
                }
            },
        );
        use egui::epaint::Shape;
        fn walk(shape: &Shape, texts: &mut Vec<String>) {
            match shape {
                Shape::Text(text) => texts.push(text.galley.text().to_owned()),
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, texts);
                    }
                }
                _ => {}
            }
        }
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut texts);
        }
        texts
    }

    /// One frame of the panel card in the Banding category, then the banding picker over it.
    fn banding_frame(
        context: &egui::Context,
        card: &mut PanelCard,
        session: &mut Session,
        panel_id: Id,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1200.0));
        let mut output =
            context.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let ctx = ui.ctx().clone();
                let _ = card.show(ui, session, Some(panel_id), None, true, screen);
                card.show_banding_picker(&ctx, session, screen);
            });
        output.textures_delta.clear();
        output
    }

    /// Clicks one named control of the banding card by its accesskit role and label.
    fn banding_click(
        context: &egui::Context,
        card: &mut PanelCard,
        session: &mut Session,
        panel_id: Id,
        role: egui::accesskit::Role,
        label: &str,
    ) -> egui::FullOutput {
        let probe = banding_frame(context, card, session, panel_id, Vec::new());
        let at = role_center(&probe, role, label)
            .unwrap_or_else(|| panic!("the banding card draws no {role:?} named {label:?}"));
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        banding_frame(context, card, session, panel_id, vec![egui::Event::PointerMoved(at)]);
        banding_frame(context, card, session, panel_id, vec![button(true)]);
        banding_frame(context, card, session, panel_id, vec![button(false)]);
        banding_frame(context, card, session, panel_id, Vec::new())
    }

    /// One frame of the panel card in the Machining category, then the cutter browser over it.
    fn milling_frame(
        context: &egui::Context,
        card: &mut PanelCard,
        session: &mut Session,
        panel_id: Id,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1200.0));
        let mut output =
            context.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let ctx = ui.ctx().clone();
                let _ = card.show(ui, session, Some(panel_id), None, true, screen);
                card.show_cutter_picker(&ctx, session, screen);
            });
        output.textures_delta.clear();
        output
    }

    /// Clicks one named button of the milling card or its cutter browser by accesskit label.
    fn milling_click(
        context: &egui::Context,
        card: &mut PanelCard,
        session: &mut Session,
        panel_id: Id,
        label: &str,
    ) -> egui::FullOutput {
        let _ = milling_frame(context, card, session, panel_id, Vec::new());
        let probe = milling_frame(context, card, session, panel_id, Vec::new());
        let at = role_center(&probe, egui::accesskit::Role::Button, label)
            .unwrap_or_else(|| panic!("the milling card draws no button named {label:?}: {:?}", painted(&probe)));
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        milling_frame(context, card, session, panel_id, vec![egui::Event::PointerMoved(at)]);
        milling_frame(context, card, session, panel_id, vec![button(true)]);
        milling_frame(context, card, session, panel_id, vec![button(false)]);
        milling_frame(context, card, session, panel_id, Vec::new())
    }

    #[test]
    fn a_milling_cutter_button_opens_the_picker_searches_and_writes_the_cutter_in_one_undo() {
        // U260: the milling cutter is a button naming its record that opens the shared ItemPicker
        // router configuration; search narrows the park's bits, the preview shows their diameter and
        // cutting length, and a pick dispatches panel.machining.update keeping the offset in one undo.
        let catalogue = catalog::default_catalogue().expect("the starter park");
        let mut session = Session::with_directory(testkit::sample_project(), catalogue);
        let panel_id = Id::new(2).expect("panel id");
        let six = ItemId::new(1, 202).expect("the 6 mm bit");
        let three = ItemId::new(1, 203).expect("the 3 mm bit");
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut card = PanelCard { category: PanelCategory::Machining, ..Default::default() };
        let line = card
            .machining
            .run_action(
                &mut session,
                &MachiningAction::Add {
                    panel: panel_id,
                    anchor: MachiningAnchor::face(model::FaceSide::A),
                    params: MachiningParams::Milling(model::Milling::new(six, mm(3))),
                },
            )
            .expect("seed a milling")
            .expect("a record id");

        let shown = milling_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        assert!(!card.cutter_picker_is_open(), "the cutter is a button, not a permanent combo");
        assert!(
            role_center(&shown, egui::accesskit::Role::Button, "6 mm straight bit · ⌀6 mm").is_some(),
            "the cutter button names the current bit and its diameter"
        );
        let _ = milling_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        milling_click(&context, &mut card, &mut session, panel_id, "6 mm straight bit · ⌀6 mm");
        assert!(card.cutter_picker_is_open(), "the cutter button opens the park browser");
        let _ = milling_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        let opened = milling_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        let texts = painted(&opened);
        let panel_name = session.project().node(panel_id).map(|node| node.name().to_owned()).expect("panel node");
        let title = Message::ToolPickerFor.with(crate::Lang::En, [panel_name.as_str()]);
        assert!(texts.contains(&title), "the browser names the panel: {texts:?}");
        let rows: Vec<String> = card.cutter_picker.rows().iter().map(|row| row.name.clone()).collect();
        assert_eq!(
            rows,
            vec!["6 mm straight bit".to_owned(), "3 mm straight bit".to_owned()],
            "only the park's router bits are offered"
        );
        assert!(texts.iter().any(|text| text == "Kind"), "the preview labels the class: {texts:?}");
        assert!(texts.iter().any(|text| text == "Router bit"), "the preview names the router class: {texts:?}");
        assert!(texts.iter().any(|text| text == "Diameter"), "the preview labels the diameter: {texts:?}");
        assert!(texts.iter().any(|text| text == "Cutting length"), "the preview labels the cutting length: {texts:?}");
        assert!(texts.iter().any(|text| text == "18 mm"), "the preview shows the 6 mm bit's 18 mm reach: {texts:?}");

        // The diameter filter narrows the router rows to the bits it admits and shows Clear.
        card.cutter_picker.set_filters(|filters| filters.diameter_min = "4".to_owned());
        let filtered = milling_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        let rows: Vec<String> = card.cutter_picker.rows().iter().map(|row| row.name.clone()).collect();
        assert_eq!(rows, vec!["6 mm straight bit".to_owned()], "the diameter filter keeps the 6 mm bit only");
        let texts = painted(&filtered);
        assert!(
            texts.iter().any(|text| text == Message::MaterialFilterClear.text(crate::Lang::En)),
            "Clear is shown while the tool filter is set: {texts:?}"
        );
        card.cutter_picker.set_filters(|filters| filters.diameter_min.clear());
        let _ = milling_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        assert_eq!(card.cutter_picker.rows().len(), 2, "clearing the bound restores both router bits");

        // Typing in the focused search field narrows the router rows and updates the preview.
        let _ = milling_frame(&context, &mut card, &mut session, panel_id, vec![egui::Event::Text("3 mm".to_owned())]);
        let rows: Vec<String> = card.cutter_picker.rows().iter().map(|row| row.name.clone()).collect();
        assert_eq!(rows, vec!["3 mm straight bit".to_owned()], "search narrows the router rows");
        let preview = milling_frame(&context, &mut card, &mut session, panel_id, Vec::new());
        let texts = painted(&preview);
        assert!(texts.iter().any(|text| text == "12 mm"), "the preview follows the 3 mm bit's reach: {texts:?}");

        let before = session.project().revision();
        milling_click(&context, &mut card, &mut session, panel_id, "3 mm straight bit");
        assert!(card.cutter_picker_is_open(), "a single click only previews the cutter row");
        assert_eq!(session.project().revision(), before, "previewing a cutter row writes nothing");
        milling_click(&context, &mut card, &mut session, panel_id, Message::PickerChoose.text(crate::Lang::En));
        assert!(!card.cutter_picker_is_open(), "Choose closes the browser");
        let record = session.project().panel(panel_id).expect("panel").machining_by_id(line).expect("record").clone();
        let MachiningParams::Milling(milling) = record.params() else { panic!("the record is a milling") };
        assert_eq!(milling.cutter(), three, "the pick dispatched panel.machining.update with the chosen bit");
        assert_eq!(milling.offset(), mm(3), "the pass offset survived the cutter change");
        assert_eq!(session.project().revision().get(), before.get() + 1, "one revision");
        session.undo().expect("one undo entry");
        let record = session.project().panel(panel_id).expect("panel").machining_by_id(line).expect("record").clone();
        let MachiningParams::Milling(milling) = record.params() else { panic!("the record is a milling") };
        assert_eq!(milling.cutter(), six, "one undo restores the previous cutter");
    }

    /// A session with the starter catalogue's two named edge bands, and their ids.
    fn banding_session() -> (Session, ItemId, ItemId) {
        let catalogue = catalog::default_catalogue().expect("the starter package");
        let oak =
            catalogue.bandings().find(|band| band.name == "Oak ABS edge").map(|band| band.id).expect("the oak band");
        let white = catalogue
            .bandings()
            .find(|band| band.name == "White ABS edge")
            .map(|band| band.id)
            .expect("the white band");
        (Session::with_directory(testkit::sample_project(), catalogue), oak, white)
    }

    /// The sample shelf classed as `code`, with a session the card can draw.
    fn classed_panel_session(code: Option<&str>) -> (Session, Id) {
        use engine::{NodePropertySet, node_cmds::NODE_PROPERTY_SET_ID};
        use model::{PropertyValue, SYSTEM_CLASS};

        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel = Id::new(2).expect("panel id");
        if let Some(code) = code {
            let params = crate::command::json(&NodePropertySet {
                node: panel,
                key: SYSTEM_CLASS.to_owned(),
                value: PropertyValue::class(code.parse().expect("a class code")),
            })
            .expect("class parameters");
            session.dispatch(NODE_PROPERTY_SET_ID, &params).expect("assign the class");
        }
        (session, panel)
    }

    #[test]
    fn the_size_fields_follow_the_class_and_say_why_one_is_fixed() {
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);

        let (mut session, panel) = classed_panel_session(None);
        let free = drawn_texts(&context, &mut session, panel);
        assert!(!free.iter().any(|text| text.contains("fixes the width")), "a free class says nothing: {free:?}");
        assert!(!free.iter().any(|text| text.contains("fixes the size")), "a free class says nothing: {free:?}");
        assert!(
            !free.iter().any(|text| text.contains("does not allow edge banding")),
            "an unclassified panel still offers banding: {free:?}"
        );

        let (mut session, panel) = classed_panel_session(Some("20.01"));
        let worktop = drawn_texts(&context, &mut session, panel);
        assert!(
            worktop.iter().any(|text| text.contains("resizes by length only")),
            "a worktop's fixed width is named: {worktop:?}"
        );
        assert!(worktop.iter().any(|text| text == "Length") && worktop.iter().any(|text| text == "Width"));
        assert!(
            worktop.iter().any(|text| text.contains("does not allow edge banding")),
            "a worktop is linear stock and not banded: {worktop:?}"
        );

        let (mut session, panel) = classed_panel_session(Some("50.02.01"));
        let hinge = drawn_texts(&context, &mut session, panel);
        assert!(hinge.iter().any(|text| text.contains("fixes the size")), "a hinge's fixed size is named: {hinge:?}");
    }

    /// The record name the owner's report measured, and the longest a card must survive (X153).
    const LONG_MATERIAL_NAME: &str = "White melamine chipboard 18 mm";

    /// Every text `run` draws, with the rect it occupies, and the rect the draw used.
    ///
    /// A section's rows are told apart by where they stand, so a test that asks whether one moved
    /// needs the rects and not only the words.
    fn drawn_rows(
        context: &egui::Context,
        mut run: impl FnMut(&mut egui::Ui),
    ) -> (Vec<(String, egui::Rect)>, egui::Rect) {
        let mut used = egui::Rect::NOTHING;
        // Tall enough for the whole panel card with every section open, so a section at the bottom
        // of the card is measured rather than clipped away; the headers are pressed first (U143).
        let output = crate::section::opening::card(
            context,
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(340.0, 2600.0)),
            |ui| {
                ui.set_max_width(300.0);
                run(ui);
                used = ui.min_rect();
            },
        );
        use egui::epaint::Shape;
        fn walk(shape: &Shape, rows: &mut Vec<(String, egui::Rect)>) {
            match shape {
                Shape::Text(text) => {
                    rows.push((text.galley.text().to_owned(), egui::Rect::from_min_size(text.pos, text.galley.size())));
                }
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, rows);
                    }
                }
                _ => {}
            }
        }
        let mut rows = Vec::new();
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut rows);
        }
        (rows, used)
    }

    #[test]
    fn the_card_lists_the_joint_that_names_the_board_and_names_the_one_a_click_picked() {
        // U159: a joint is the record behind a run, and a person reads it on the board's card — the
        // record it is bought as, the board it joins, the count, the rule and the patch — while the
        // joint a person picked prints the stretch its run may use.
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut session = Session::with_directory(
            testkit::sample_project(),
            catalog::default_catalogue().expect("the starter package"),
        );
        let panel = Id::new(2).expect("panel id");
        let front = Id::new(4).expect("the fixture's front");
        let edge = model::MachiningAnchor::Edge {
            edge: model::EdgeRef::Rect { edge: model::EdgeId::new(1).expect("an edge") },
        };
        let params = engine::ConnectionCreate {
            fastener: model::ItemId::new(1, 302).expect("the starter's dowel"),
            joints: vec![
                model::Joint::new(panel, edge),
                model::Joint::new(front, model::MachiningAnchor::face(model::FaceSide::B)),
            ],
            span: model::FastenSpan::Whole,
            rule: None,
            plug: model::Plug::Auto,
            patch: false,
        };
        let created = session
            .dispatch(engine::CONNECTION_CREATE_ID, &serde_json::to_value(params).expect("the parameters"))
            .expect("a joint on the shelf")
            .created_id()
            .expect("the joint's id");

        let (rows, _) = drawn_rows(&context, |ui| {
            let mut card = PanelCard { category: PanelCategory::Fasteners, ..PanelCard::default() };
            let _ = card.show(ui, &mut session, Some(panel), None, true, egui::Rect::NOTHING);
        });
        let words: Vec<&str> = rows.iter().map(|(text, _)| text.as_str()).collect();
        assert!(words.iter().any(|text| text.contains("Dowel")), "the record it is bought as: {words:?}");
        assert!(words.iter().any(|text| text.contains("Front")), "the board it joins: {words:?}");
        assert!(words.contains(&"Rule"), "the rule it is laid by: {words:?}");
        assert!(words.contains(&"Contact patch"), "the patch switch: {words:?}");
        assert!(words.contains(&"Remove the joint"), "and the way out: {words:?}");
        assert!(
            !words.iter().any(|text| text.starts_with("run ")),
            "a joint the person has not picked prints no stretch: {words:?}"
        );

        let (rows, _) = drawn_rows(&context, |ui| {
            let mut card =
                PanelCard { joint: Some(created), category: PanelCategory::Fasteners, ..PanelCard::default() };
            let _ = card.show(ui, &mut session, Some(panel), None, true, egui::Rect::NOTHING);
        });
        let words: Vec<&str> = rows.iter().map(|(text, _)| text.as_str()).collect();
        assert!(
            words.iter().any(|text| text.starts_with("run ")),
            "the joint a person named prints the stretch its run may use: {words:?}"
        );
    }

    #[test]
    fn the_card_strip_switches_its_families_and_the_shape_keeps_its_rows() {
        // The strip is the vertical icon column of the inspector: every category is one 24 pt
        // button, diagnostics appear only when the board has something to report, and selecting a
        // family draws that family's rows alone.
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let mut card = PanelCard::default();
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 600.0))),
                ..Default::default()
            },
            |ui| card.show_category_strip(ui, &session, panel),
        );
        for label in ["Dimensions", "Transform", "Material", "Shape", "Banding", "Machining", "Fasteners", "Properties"]
        {
            assert!(
                role_center(&output, egui::accesskit::Role::Button, label).is_some(),
                "the strip publishes `{label}`"
            );
        }
        assert!(
            role_center(&output, egui::accesskit::Role::Button, "Diagnostics").is_none(),
            "an issue-free board draws no diagnostics tab"
        );
        output.drop_without_applying_deltas();

        let mut session = session;
        let (rows, _) = drawn_rows(&context, |ui| {
            let mut card = PanelCard::default();
            let _ = card.show(ui, &mut session, Some(panel), None, true, egui::Rect::NOTHING);
        });
        assert!(rows.iter().any(|(text, _)| text == "Length"), "dimensions open first: {rows:?}");
        assert!(!rows.iter().any(|(text, _)| text == "Outline"), "the shape body waits on its tab: {rows:?}");

        let (rows, _) = drawn_rows(&context, |ui| {
            let mut card = PanelCard { category: PanelCategory::Shape, ..PanelCard::default() };
            let _ = card.show(ui, &mut session, Some(panel), None, true, egui::Rect::NOTHING);
        });
        let top = |text: &str| rows.iter().find(|(drawn, _)| drawn == text).map(|(_, rect)| rect.top());
        let outline = top("Outline").expect("the outline caption");
        let trims = top("End trims").expect("the trims caption");
        let profiles = top("End profiles").expect("the profiles caption");
        let bevels = top("End bevels").expect("the bevels caption");
        let bows = top("End bows").expect("the bows caption");
        assert!(outline < trims, "the trims follow the outline: {outline} {trims}");
        assert!(trims < profiles, "then the profiles: {trims} {profiles}");
        assert!(profiles < bevels, "then the bevels: {profiles} {bevels}");
        assert!(bevels < bows, "and the rare bows last: {bevels} {bows}");
        let ends = ["Rear", "Left", "Front", "Right"];
        let drawn_trims = rows
            .iter()
            .filter(|(text, rect)| ends.contains(&text.as_str()) && rect.top() > trims && rect.top() < profiles)
            .count();
        assert_eq!(drawn_trims, 4, "one signed number per end, inside the shape: {rows:?}");

        // The fasteners family adds from one named button; it has no one-item menu in the body.
        let (rows, _) = drawn_rows(&context, |ui| {
            let mut card = PanelCard { category: PanelCategory::Fasteners, ..PanelCard::default() };
            let _ = card.show(ui, &mut session, Some(panel), None, true, egui::Rect::NOTHING);
        });
        assert!(
            rows.iter().any(|(text, _)| text == "Add a fastener line"),
            "the fasteners body names its add button: {rows:?}"
        );
    }

    #[test]
    fn the_material_section_does_not_widen_the_card_on_either_side() {
        // D8, the owner's reports (X153, U148): switching «Материал» for «Толщина» must move neither
        // an edge nor a row, and a record's own name must not widen the card. Both are measured with
        // the long record name the fixture's «Chipboard» hid, at the inspector's 300 pt column.
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut session =
            Session::with_directory(testkit::sample_project(), testkit::sample_catalog_named(LONG_MATERIAL_NAME));
        let panel = Id::new(2).expect("panel id");
        let mut card_widths = Vec::new();
        let mut section_widths = Vec::new();
        let mut tops = Vec::new();
        for with_material in [false, true] {
            if with_material {
                let request = PanelMaterialSet { panel, material: testkit::sample_material_id() };
                session
                    .dispatch(MATERIAL_SET_ID, &crate::command::json(&request).expect("parameters"))
                    .expect("the record lands");
            }
            let mut width = 0.0;
            let output = crate::section::opening::card(
                &context,
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(340.0, 2600.0)),
                |ui| {
                    ui.set_max_width(300.0);
                    let mut card = PanelCard { category: PanelCategory::Material, ..PanelCard::default() };
                    let _ = card.show(ui, &mut session, Some(panel), None, true, egui::Rect::NOTHING);
                    width = ui.min_rect().width();
                },
            );
            output.drop_without_applying_deltas();
            card_widths.push(width);

            // The section's own body at the same column: its rows, the rect they use, and where each
            // row stands are what a flip of the switch must leave where they were.
            let fresh = session.edit_scope();
            let current = session.project().panel(panel).expect("the panel is in the document");
            let effective = session
                .panel_geometry(panel)
                .map_or_else(|_| current.last_known_thickness(), |geometry| geometry.thickness());
            let mut state = MaterialDraft::read(current);
            let mut errors = Vec::new();
            let mut actions = Vec::new();
            let (rows, used) = drawn_rows(&context, |ui| {
                let board = MaterialView { session: &session, panel: current, effective };
                show_material(ui, board, &mut state, fresh, &mut errors, &mut actions);
            });
            assert!(actions.is_empty(), "drawing the section dispatches nothing: {actions:?}");
            let row = |text: &str| rows.iter().find(|(drawn, _)| drawn == text).map(|(_, rect)| *rect);
            // The switch names the side, so each side's own row carries no label: the record's name,
            // or the placeholder of the board an empty name builds, starts at the column's edge.
            let board_row = if with_material { row(LONG_MATERIAL_NAME) } else { row("Plain 18 mm board") };
            let board_row = board_row.unwrap_or_else(|| panic!("the board row is drawn: {rows:?}"));
            assert!(
                board_row.left() - used.left() < 20.0,
                "the board row fills the column instead of starting after a label: {board_row:?} {rows:?}"
            );
            assert!(!rows.iter().any(|(drawn, _)| drawn == "Name"), "the name row has no label: {rows:?}");
            if with_material {
                let labels = rows.iter().filter(|(drawn, _)| drawn == "Material").count();
                assert_eq!(labels, 1, "the material side names itself only in the switch: {rows:?}");
            }
            // The thickness row is the lowest row both sides name: the switch above it says the same
            // word, so the row is the last one drawn with it, and it stands at one y on both sides.
            let thickness = rows
                .iter()
                .rev()
                .find(|(drawn, _)| drawn == "Thickness")
                .map(|(_, rect)| *rect)
                .unwrap_or_else(|| panic!("the thickness row is drawn: {rows:?}"));
            assert!(thickness.top() > board_row.top(), "the thickness row follows the board row: {rows:?}");
            tops.push(thickness.top());
            section_widths.push(used.width());
        }
        assert!(
            card_widths.iter().all(|width| *width <= 300.5),
            "no row grows the card past the column: {card_widths:?}"
        );
        assert_eq!(card_widths[0], card_widths[1], "the two sides draw the same width: {card_widths:?}");
        assert!(
            section_widths.iter().all(|width| *width <= 300.5),
            "the section stays inside the column on both sides: {section_widths:?}"
        );
        assert_eq!(section_widths[0], section_widths[1], "the two sides draw the same width: {section_widths:?}");
        // The picker's button is 0.4 pt taller than a text field at this style, so the two sides land
        // inside a point of each other; a row lost or gained costs 22.
        assert!((tops[0] - tops[1]).abs() < 1.0, "the thickness row stands at one y: {tops:?}");
    }

    #[test]
    fn the_material_section_draws_the_record_name_once() {
        // The picker already shows the record, so the section no longer prints its name a second time
        // under it: one fact, one row (X153, the owner's report).
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut session =
            Session::with_directory(testkit::sample_project(), testkit::sample_catalog_named(LONG_MATERIAL_NAME));
        let panel = Id::new(2).expect("panel id");
        let request = PanelMaterialSet { panel, material: testkit::sample_material_id() };
        session
            .dispatch(MATERIAL_SET_ID, &crate::command::json(&request).expect("parameters"))
            .expect("the record lands");
        let (rows, _) = drawn_rows(&context, |ui| {
            let mut card = PanelCard { category: PanelCategory::Material, ..PanelCard::default() };
            let _ = card.show(ui, &mut session, Some(panel), None, true, egui::Rect::NOTHING);
        });
        let drawn = rows.iter().filter(|(text, _)| text == LONG_MATERIAL_NAME).count();
        assert_eq!(drawn, 1, "the record's name is drawn once in Material: {rows:?}");
    }

    #[test]
    fn the_thickness_side_says_that_writing_it_clears_the_catalogue_material_link() {
        // U252: the D8 switch writes nothing until a field commits, so the Thickness side names the
        // consequence of that write in both languages before it happens.
        for lang in [crate::Lang::En, crate::Lang::Ru] {
            let context = egui::Context::default();
            crate::theme::install(&context);
            crate::set_language(&context, lang);
            let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
            let panel = Id::new(2).expect("panel id");
            let hint = Message::PanelThicknessClearsMaterial.text(lang);
            let texts = drawn_texts(&context, &mut session, panel);
            assert!(texts.iter().any(|text| text == hint), "{lang:?} thickness side names the link loss: {texts:?}");

            let request = PanelMaterialSet { panel, material: testkit::sample_material_id() };
            session
                .dispatch(MATERIAL_SET_ID, &crate::command::json(&request).expect("parameters"))
                .expect("the record lands");
            let texts = drawn_texts(&context, &mut session, panel);
            assert!(
                !texts.iter().any(|text| text == hint),
                "the Material side keeps the record and draws no clearing sentence: {texts:?}"
            );
        }
    }

    #[test]
    fn the_material_section_opens_on_the_side_the_document_states() {
        // D8, U148: the switch is not a stored mode — a panel with no record opens on «Толщина» with
        // the board's sentence as its placeholder, a panel cut from a record opens on «Материал» with
        // that record's name and thickness, and the two sides draw different rows.
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel = Id::new(2).expect("panel id");

        let typed = drawn_texts(&context, &mut session, panel);
        assert!(typed.iter().any(|text| text == "Material"), "the side that names a record is there");
        assert!(typed.iter().any(|text| text == "Thickness"), "and the side that types one");
        assert!(
            typed.iter().any(|text| text == "Plain 18 mm board"),
            "the name field offers the board an empty name builds: {typed:?}"
        );
        assert!(
            !typed.iter().any(|text| text == "Chipboard"),
            "a board by thickness draws no record row at all: {typed:?}"
        );
        // An unnamed board stays unnamed: the sentence is a placeholder, not the property.
        let name = session.project().panel(panel).and_then(|panel| panel.material_name()).unwrap_or_default();
        assert!(name.is_empty(), "the placeholder writes nothing: {name:?}");

        let request = PanelMaterialSet { panel, material: testkit::sample_material_id() };
        session
            .dispatch(MATERIAL_SET_ID, &crate::command::json(&request).expect("parameters"))
            .expect("the record lands");
        let recorded = drawn_texts(&context, &mut session, panel);
        assert!(recorded.iter().any(|text| text == "Chipboard"), "the record's name is the row: {recorded:?}");
        assert!(recorded.iter().any(|text| text == "18 mm"), "and its thickness is read out: {recorded:?}");
        assert!(
            !recorded.iter().any(|text| text == "Plain 18 mm board"),
            "the name is the record's, not a field: {recorded:?}"
        );
    }

    #[test]
    fn a_typed_name_and_number_come_back_in_one_undo() {
        // U148: the name row writes the board's name and number in one command, so one undo puts the
        // board the card showed before it back.
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let before = session
            .project()
            .panel(panel)
            .map(|panel| (panel.material_name().map(str::to_owned), panel.last_known_thickness()))
            .expect("the panel is in the document");
        run_action(
            &mut session,
            &Action::SetThickness {
                panel,
                thickness: Length::from_micrometres(15_800),
                name: "Birch".to_owned(),
                scope: None,
            },
        )
        .expect("the thickness and the name land as one write");
        session.undo().expect("one undo takes the whole write back");
        let after = session
            .project()
            .panel(panel)
            .map(|panel| (panel.material_name().map(str::to_owned), panel.last_known_thickness()))
            .expect("the panel is in the document");
        assert_eq!(after, before, "the name and the number come back together");
    }

    #[test]
    fn a_typed_name_and_thickness_are_the_board_the_card_shows() {
        // The command is the card's only write: it displaces the record, stores the name and the
        // number together, and the card reads the side from the document again.
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel = Id::new(2).expect("panel id");
        run_action(
            &mut session,
            &Action::SetThickness {
                panel,
                thickness: Length::from_micrometres(15_800),
                name: "Birch".to_owned(),
                scope: None,
            },
        )
        .expect("the thickness and the name land as one write");
        let texts = drawn_texts(&context, &mut session, panel);
        assert!(texts.iter().any(|text| text == "Birch"), "the board's own name is the row: {texts:?}");
        assert!(texts.iter().any(|text| text == "15.8"), "and its number is the field: {texts:?}");
        assert!(texts.iter().any(|text| text == "Material") && texts.iter().any(|text| text == "Thickness"));
    }
    /// A panel with one bounded fastener line on its first end, in a directory with fasteners.
    fn fastener_session() -> (Session, Id, MachiningId) {
        let catalogue = catalog::default_catalogue().expect("the starter catalogue");
        let mut session = Session::with_directory(testkit::sample_project(), catalogue);
        let panel = Id::new(2).expect("panel id");
        let fastener = model::ItemId::new(1, 302).expect("the dowel");
        let anchor = MachiningAnchor::edge(model::EdgeRef::Rect { edge: EdgeId::new(1).expect("edge") });
        let span = model::FastenSpan::Bounded { from: model::FastenEnd::Start, inset: mm(37), length: mm(200) };
        let params = MachiningParams::Fasten(model::Fastening::new(fastener, span));
        let request = PanelMachiningAdd { panel, anchor, params };
        let id = session
            .dispatch(MACHINING_ADD_ID, &json(&request).expect("params"))
            .expect("seed the line")
            .created_machining_id()
            .expect("a record id");
        (session, panel, id)
    }

    #[test]
    fn a_fasten_card_states_the_end_length_and_refuses_a_span_past_it_before_apply() {
        let (mut session, panel, line) = fastener_session();
        let geometry = session.panel_geometry(panel).ok();
        let anchor = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(60.0, 20.0));
        let mut window = FastenWindow::open(&session, panel, Some(line), anchor).expect("the card opens");
        window.draft.inset = mm(37);
        window.draft.run = mm(700);
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut texts = Vec::new();
        {
            let board = session.project().panel(panel).expect("panel");
            let project = session.project();
            let catalogue = session.catalogue();
            let output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 800.0))),
                    ..Default::default()
                },
                |ui| {
                    let _ = window.fields(ui, board, project, catalogue, geometry.as_ref(), None);
                },
            );
            use egui::epaint::Shape;
            fn walk(shape: &Shape, out: &mut Vec<String>) {
                match shape {
                    Shape::Text(text) => out.push(text.galley.text().to_owned()),
                    Shape::Vec(shapes) => {
                        for shape in shapes {
                            walk(shape, out);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &output.shapes {
                walk(&clipped.shape, &mut texts);
            }
            output.drop_without_applying_deltas();
        }
        assert!(
            texts.iter().any(|text| text == "End length 700 mm; inset + run ≤ 700 mm."),
            "the card states the end length and fit rule: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text == "The row must end inside the 700 mm edge."),
            "the oversized span is named before Apply: {texts:?}"
        );
        let revision = session.project().revision();
        let error = window.commit(&mut session, crate::Lang::En).expect_err("the span does not fit");
        assert!(error.contains("700 mm edge"), "error was {error}");
        assert_eq!(session.project().revision(), revision, "the pre-check dispatches no command");
    }

    #[test]
    fn a_fastener_card_confirm_writes_one_update_and_one_undo() {
        let (mut session, panel, line) = fastener_session();
        let anchor = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(60.0, 20.0));
        let mut window = FastenWindow::open(&session, panel, Some(line), anchor).expect("the card opens");
        assert_eq!(window.draft.inset, mm(37), "the card reads the line's inset");
        assert_eq!(window.draft.run, mm(200), "and its run");
        window.draft.inset = mm(50);
        let before = session.project().revision();
        window.commit(&mut session, crate::Lang::En).expect("the confirm writes");
        let record = session.project().panel(panel).expect("panel").machining_by_id(line).expect("record").clone();
        assert_eq!(
            record.fastening().map(|fastening| fastening.span()),
            Some(model::FastenSpan::Bounded { from: model::FastenEnd::Start, inset: mm(50), length: mm(200) }),
            "the confirm writes the draft's number"
        );
        assert_eq!(session.project().revision().get(), before.get() + 1, "one revision");
        session.undo().expect("one undo");
        let restored = session.project().panel(panel).expect("panel").machining_by_id(line).expect("record").clone();
        assert_eq!(
            restored.fastening().map(|fastening| fastening.span()),
            Some(model::FastenSpan::Bounded { from: model::FastenEnd::Start, inset: mm(37), length: mm(200) }),
            "and one undo puts the line back"
        );
        session.undo().expect("the seed is the only older entry");
        assert!(!session.can_undo(), "the confirm was exactly one undo entry");
    }

    #[test]
    fn a_fastener_card_confirm_on_a_second_board_authors_the_joint_in_one_undo() {
        let catalogue = catalog::default_catalogue().expect("the starter catalogue");
        let mut session = Session::with_directory(testkit::sample_project(), catalogue);
        let panel = Id::new(2).expect("panel id");
        let front = Id::new(4).expect("the fixture's front");
        let anchor = MachiningAnchor::edge(model::EdgeRef::Rect { edge: EdgeId::new(2).expect("edge") });
        let params = MachiningParams::Fasten(model::Fastening::new(
            model::ItemId::new(1, 302).expect("the dowel"),
            model::FastenSpan::Whole,
        ));
        let request = PanelMachiningAdd { panel, anchor, params };
        let line = session
            .dispatch(MACHINING_ADD_ID, &json(&request).expect("params"))
            .expect("seed the line")
            .created_machining_id()
            .expect("a record id");
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(60.0, 20.0));
        let mut window = FastenWindow::open(&session, panel, Some(line), rect).expect("the card opens");
        window.draft.join = Some(front);
        window.commit(&mut session, crate::Lang::En).expect("the confirm joins the line");
        assert_eq!(session.project().connections().len(), 1, "the joint arrives");
        assert!(
            session.project().panel(panel).is_some_and(|panel| panel.machining_by_id(line).is_none()),
            "the line becomes the joint"
        );
        session.undo().expect("one undo");
        assert!(session.project().connections().is_empty(), "the joint goes back");
        assert!(
            session.project().panel(panel).is_some_and(|panel| panel.machining_by_id(line).is_some()),
            "and the line returns"
        );
        session.undo().expect("the seed is the only older entry");
        assert!(!session.can_undo(), "the join was one undo entry");
    }

    #[test]
    fn a_blank_fastener_card_appends_one_line_in_one_undo() {
        let (mut session, panel, _line) = fastener_session();
        let before = session.project().panel(panel).expect("panel").machining().len();
        let revision = session.project().revision();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(60.0, 20.0));
        let window = FastenWindow::open(&session, panel, None, rect).expect("a blank card opens");
        window.commit(&mut session, crate::Lang::En).expect("the blank card appends a line");
        assert_eq!(session.project().panel(panel).expect("panel").machining().len(), before + 1, "one line added");
        assert_eq!(session.project().revision().get(), revision.get() + 1, "one revision");
        session.undo().expect("one undo");
        assert_eq!(session.project().panel(panel).expect("panel").machining().len(), before, "and one line removed");
        session.undo().expect("the seed is the only older entry");
        assert!(!session.can_undo(), "the append was one undo entry");
    }

    /// One frame of the open fastener parameter card and its picker over the scene.
    fn fasten_frame(
        context: &egui::Context,
        card: &mut PanelCard,
        session: &mut Session,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1200.0));
        let mut output =
            context.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let ctx = ui.ctx().clone();
                card.show_corner_card(&ctx, session, screen);
                card.show_fasten_picker(&ctx, session, screen);
            });
        output.textures_delta.clear();
        output
    }

    /// Clicks one named control of the fastener card or its picker by accesskit role and label.
    fn fasten_click(
        context: &egui::Context,
        card: &mut PanelCard,
        session: &mut Session,
        role: egui::accesskit::Role,
        label: &str,
    ) -> egui::FullOutput {
        let _ = fasten_frame(context, card, session, Vec::new());
        let probe = fasten_frame(context, card, session, Vec::new());
        let at = role_center(&probe, role, label)
            .unwrap_or_else(|| panic!("the fastener card draws no {role:?} named {label:?}: {:?}", painted(&probe)));
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        fasten_frame(context, card, session, vec![egui::Event::PointerMoved(at)]);
        fasten_frame(context, card, session, vec![button(true)]);
        fasten_frame(context, card, session, vec![button(false)]);
        fasten_frame(context, card, session, Vec::new())
    }

    #[test]
    fn a_fastener_card_opens_the_picker_searches_and_confirm_writes_one_command() {
        // U259: the record row opens the shared ItemPicker fastener configuration, search narrows
        // the fasteners, a row choice updates the draft without writing, and Apply writes the one
        // update command in one undo entry.
        let catalogue = catalog::Starter::new()
            .fastener(302, "Dowel 8 x 30", mm(30), mm(8), "side-panel-pattern")
            .fastener(303, "Confirmat 7 x 50", mm(50), mm(7), "side-panel-pattern")
            .catalogue()
            .expect("a catalogue with two fasteners");
        let mut session = Session::with_directory(testkit::sample_project(), catalogue);
        let panel = Id::new(2).expect("panel id");
        let dowel = ItemId::new(1, 302).expect("the dowel");
        let confirmat = ItemId::new(1, 303).expect("the confirmat");
        let anchor = MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(1).expect("edge") });
        let request = PanelMachiningAdd {
            panel,
            anchor,
            params: MachiningParams::Fasten(model::Fastening::new(dowel, model::FastenSpan::Whole)),
        };
        let line = session
            .dispatch(MACHINING_ADD_ID, &json(&request).expect("params"))
            .expect("seed the line")
            .created_machining_id()
            .expect("a record id");
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(60.0, 20.0));
        let window = FastenWindow::open(&session, panel, Some(line), rect).expect("the card opens");
        let mut card = PanelCard { fasten_window: Some(window), ..Default::default() };
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);

        let _ = fasten_frame(&context, &mut card, &mut session, Vec::new());
        let shown = fasten_frame(&context, &mut card, &mut session, Vec::new());
        let texts = painted(&shown);
        assert!(texts.iter().any(|text| text == "Dowel 8 x 30"), "the card names its record: {texts:?}");
        assert!(!card.fasten_picker_is_open(), "the record is a button, not an open browser");

        fasten_click(&context, &mut card, &mut session, egui::accesskit::Role::Button, "Dowel 8 x 30");
        assert!(card.fasten_picker_is_open(), "the record button opens the fastener browser");
        let _ = fasten_frame(&context, &mut card, &mut session, Vec::new());
        let opened = fasten_frame(&context, &mut card, &mut session, Vec::new());
        let title = Message::FastenerPickerFor.with(crate::Lang::En, ["Shelf"]);
        let texts = painted(&opened);
        assert!(texts.contains(&title), "the browser names the panel: {texts:?}");
        assert_eq!(card.fasten_picker.rows().len(), 2, "both fasteners are offered");

        fasten_frame(&context, &mut card, &mut session, vec![egui::Event::Text("confirmat".to_owned())]);
        let rows: Vec<String> = card.fasten_picker.rows().iter().map(|row| row.name.clone()).collect();
        assert_eq!(rows, vec!["Confirmat 7 x 50".to_owned()], "search narrows the fastener rows");
        let preview = fasten_frame(&context, &mut card, &mut session, Vec::new());
        let texts = painted(&preview);
        assert!(texts.iter().any(|text| text == "1-303"), "the preview prints the record id: {texts:?}");

        let before = session.project().revision();
        fasten_click(&context, &mut card, &mut session, egui::accesskit::Role::Button, "Confirmat 7 x 50");
        assert!(card.fasten_picker_is_open(), "a single click only previews the fastener row");
        assert_eq!(
            card.fasten_window.as_ref().map(|window| window.draft.fastener),
            Some(dowel),
            "previewing a fastener row leaves the draft unchanged"
        );
        fasten_click(
            &context,
            &mut card,
            &mut session,
            egui::accesskit::Role::Button,
            Message::PickerChoose.text(crate::Lang::En),
        );
        assert!(!card.fasten_picker_is_open(), "Choose closes the browser");
        assert_eq!(
            card.fasten_window.as_ref().map(|window| window.draft.fastener),
            Some(confirmat),
            "the pick updates the card's draft"
        );
        assert_eq!(session.project().revision(), before, "picking alone writes nothing");

        fasten_click(
            &context,
            &mut card,
            &mut session,
            egui::accesskit::Role::Button,
            Message::Apply.text(crate::Lang::En),
        );
        assert!(card.fasten_window.is_none(), "Apply closes the card");
        let record = session.project().panel(panel).expect("panel").machining_by_id(line).expect("record").clone();
        assert_eq!(
            record.fastening().map(|fastening| fastening.fastener()),
            Some(confirmat),
            "Apply writes the draft's record"
        );
        assert_eq!(session.project().revision().get(), before.get() + 1, "one revision");
        session.undo().expect("one undo");
        let restored = session.project().panel(panel).expect("panel").machining_by_id(line).expect("record").clone();
        assert_eq!(
            restored.fastening().map(|fastening| fastening.fastener()),
            Some(dowel),
            "one undo restores the previous record"
        );
        session.undo().expect("the seed is the only older entry");
        assert!(!session.can_undo(), "the confirm was exactly one undo entry");
    }

    #[test]
    fn a_missing_fastener_kind_shows_the_fastener_none_sentence() {
        // U259: a directory that declares no fastener kind offers nothing and says so.
        let catalogue = catalog::Catalogue::new([], catalog::Registries::default()).expect("an empty directory");
        let mut session = Session::with_directory(testkit::sample_project(), catalogue);
        let panel = Id::new(2).expect("panel id");
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(60.0, 20.0));
        let window = FastenWindow::open(&session, panel, None, rect).expect("a blank card opens");
        let mut card = PanelCard { fasten_window: Some(window), ..Default::default() };
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let _ = fasten_frame(&context, &mut card, &mut session, Vec::new());
        let output = fasten_frame(&context, &mut card, &mut session, Vec::new());
        let texts = painted(&output);
        assert!(
            texts.iter().any(|text| text == Message::FastenerNone.text(crate::Lang::En)),
            "a directory with no fastener kind says so: {texts:?}"
        );
    }

    #[test]
    fn a_fastener_card_searches_the_boards_standing_against_the_end() {
        // U259: join candidates are the panels Project::standing_against answers, search narrows
        // them, and a pick only updates the draft.
        let size = PanelNominalSize::new(mm(700), mm(500)).expect("a size");
        let shelf =
            Panel::new(Id::new(2).expect("id"), "Shelf", size, None, mm(18), Placement::IDENTITY).expect("shelf");
        let front =
            Panel::new(Id::new(4).expect("id"), "Front", size, None, mm(18), Placement::IDENTITY).expect("front");
        let side = Panel::new(Id::new(5).expect("id"), "Side", size, None, mm(18), Placement::IDENTITY).expect("side");
        let away =
            Placement::new(geom::DVec3::new(0.0, 5_000.0, 0.0), geom::DQuat::IDENTITY).expect("a placement far away");
        let far = Panel::new(Id::new(6).expect("id"), "Far", size, None, mm(18), away).expect("far");
        let root = model::Container::new(
            Id::new(1).expect("id"),
            "Root",
            Placement::IDENTITY,
            vec![shelf.into(), front.into(), side.into(), far.into()],
        );
        let project = model::Project::new(root).expect("a project");
        let catalogue = catalog::default_catalogue().expect("the starter catalogue");
        let mut session = Session::with_directory(project, catalogue);
        let panel = Id::new(2).expect("panel id");
        let anchor = MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(2).expect("edge") });
        let request = PanelMachiningAdd {
            panel,
            anchor,
            params: MachiningParams::Fasten(model::Fastening::new(
                ItemId::new(1, 302).expect("the dowel"),
                model::FastenSpan::Whole,
            )),
        };
        let line = session
            .dispatch(MACHINING_ADD_ID, &json(&request).expect("params"))
            .expect("seed the line")
            .created_machining_id()
            .expect("a record id");
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(60.0, 20.0));
        let window = FastenWindow::open(&session, panel, Some(line), rect).expect("the card opens");
        let mut card = PanelCard { fasten_window: Some(window), ..Default::default() };
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);

        let _ = fasten_frame(&context, &mut card, &mut session, Vec::new());
        let shown = fasten_frame(&context, &mut card, &mut session, Vec::new());
        let texts = painted(&shown);
        assert!(texts.iter().any(|text| text == Message::JointSecondSearch.text(crate::Lang::En)), "{texts:?}");
        assert!(texts.iter().any(|text| text == "Front"), "a standing board is offered: {texts:?}");
        assert!(texts.iter().any(|text| text == "Side"), "every standing board is offered: {texts:?}");
        assert!(!texts.iter().any(|text| text == "Far"), "a board away from the end is not: {texts:?}");

        card.fasten_window.as_mut().expect("window").join_query = "side".to_owned();
        let filtered = fasten_frame(&context, &mut card, &mut session, Vec::new());
        let texts = painted(&filtered);
        assert!(texts.iter().any(|text| text == "Side"), "the search keeps the matching board: {texts:?}");
        assert!(!texts.iter().any(|text| text == "Front"), "and hides the other: {texts:?}");

        let revision = session.project().revision();
        fasten_click(&context, &mut card, &mut session, egui::accesskit::Role::Button, "Side");
        assert_eq!(
            card.fasten_window.as_ref().and_then(|window| window.draft.join),
            Some(Id::new(5).expect("side")),
            "the clicked standing board is the draft's join"
        );
        assert_eq!(session.project().revision(), revision, "choosing the join writes nothing");
    }

    #[test]
    fn a_temporary_band_is_named_as_temporary_in_both_languages() {
        // K21: a band record the import made from a file's numbers is named as temporary on the card.
        let session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let id = catalog::temporary_banding_id(Length::from_micrometres(500), mm(16)).expect("a temporary band");
        assert_eq!(material_name(&session, id, crate::Lang::En), "Temporary 0.5 × 16 mm edge band");
        assert_eq!(material_name(&session, id, crate::Lang::Ru), "Временная кромка 0.5 × 16 мм");
    }
    #[test]
    fn the_panel_card_offers_the_three_texture_directions_and_writes_one_undo_entry() {
        // U183: the choices sit beside the render material slot where the material is chosen, and
        // the card's action writes the panel's direction through the command in one undo entry.
        let (mut session, panel) = classed_panel_session(None);
        let context = egui::Context::default();
        crate::theme::install(&context);
        let texts = drawn_texts(&context, &mut session, panel);
        for label in [
            Message::PanelTextureDirection,
            Message::PanelDirectionDefault,
            Message::PanelDirectionAlongLength,
            Message::PanelDirectionAlongWidth,
            Message::PanelDirectionAngle,
        ] {
            assert!(
                texts.iter().any(|text| text.contains(label.text(crate::Lang::En))),
                "`{}` is drawn: {texts:?}",
                label.text(crate::Lang::En)
            );
        }
        let revision = session.project().revision();
        run_action(
            &mut session,
            &Action::SetDecorDirection { panel, direction: Some(model::DecorDirection::AlongWidth) },
        )
        .expect("the card's action writes the direction");
        assert_eq!(
            session.project().panel(panel).and_then(model::Panel::decor_direction),
            Some(model::DecorDirection::AlongWidth)
        );
        assert_eq!(session.project().revision().get(), revision.get() + 1, "one revision");
        session.undo().expect("one undo");
        assert_eq!(session.project().panel(panel).and_then(model::Panel::decor_direction), None);
    }

    /// A sample session whose render-material library holds one decorated board, worn by panel 2.
    fn board_session() -> (Session, Id) {
        use engine::NodeMaterialSet;
        use materials::{Base, Catalog, Decor, DecorProjection, Library, Material, MaterialId};

        let mm = |value: i64| Length::from_millimetres(value).expect("whole millimetres");
        let decor = Decor::mapped(
            "textures/oak.png",
            mm(600),
            mm(600),
            [mm(-40), mm(15)],
            materials::Turns::ALONG,
            DecorProjection::Planar,
        )
        .expect("a decor");
        let base = Base::new([0.6, 0.45, 0.25], Some(decor), 0.7, 0.0, 1.5, 0.0, [0.0; 3]).expect("a base");
        let board = Material::of_base(MaterialId::new(1).expect("id"), "Oak", base).expect("a record");
        let mut session = Session::new(testkit::sample_project())
            .with_materials(Catalog::from(Library::new([board]).expect("a library")));
        let panel = Id::new(2).expect("panel id");
        let params =
            json(&NodeMaterialSet { node: panel, material: MaterialRef::new(1), finish: None }).expect("parameters");
        session.dispatch(NODE_MATERIAL_SET_ID, &params).expect("assign the board");
        session.mark_saved();
        (session, panel)
    }

    #[test]
    fn the_material_category_draws_the_picture_placement_and_dispatches_node_decor_set() {
        let (mut session, panel) = board_session();
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let texts = drawn_texts(&context, &mut session, panel);
        assert!(texts.iter().any(|text| text == "Picture placement"), "{texts:?}");
        assert!(texts.iter().any(|text| text == "The material record's numbers"), "{texts:?}");
        assert!(texts.iter().any(|text| text.contains("600")), "the record's tile width: {texts:?}");
        assert!(texts.iter().any(|text| text.contains("-40")), "the record's X offset: {texts:?}");

        let mm = |value: i64| Length::from_millimetres(value).expect("whole millimetres");
        let mapping = model::DecorMapping::new(mm(280), [mm(-12), mm(4)], model::Turns::ACROSS).expect("a mapping");
        let before = session.project().revision();
        run_action(&mut session, &Action::SetDecor { panel, edit: DecorEdit::Set { mapping, scope: None } })
            .expect("the card dispatches node.decor.set");
        assert_eq!(session.project().panel(panel).and_then(Panel::decor), Some(mapping));
        assert_eq!(session.project().revision().get(), before.get() + 1, "one revision");
        session.undo().expect("one undo");
        assert_eq!(session.project().panel(panel).and_then(Panel::decor), None);

        run_action(&mut session, &Action::SetDecor { panel, edit: DecorEdit::Set { mapping, scope: None } })
            .expect("store the mapping again");
        run_action(&mut session, &Action::SetDecor { panel, edit: DecorEdit::Clear }).expect("the clear row clears it");
        assert_eq!(session.project().panel(panel).and_then(Panel::decor), None);
        let texts = drawn_texts(&context, &mut session, panel);
        assert!(texts.iter().any(|text| text == "The material record's numbers"), "{texts:?}");
    }

    #[test]
    fn a_panel_whose_record_names_no_picture_draws_no_picture_placement() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let texts = drawn_texts(&context, &mut session, panel);
        assert!(!texts.iter().any(|text| text == "Picture placement"), "{texts:?}");
        assert!(!texts.iter().any(|text| text == "Tile width"), "{texts:?}");
    }

    #[test]
    fn the_machining_category_offers_cut_by_contour_and_asks_the_editor_to_arm_it() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        // The cutting tool sits in a folded row at the bottom of the family; open it first.
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360.0, 520.0));
        let _ = crate::section::opening::card(&context, screen, |ui| {
            let mut card = PanelCard { category: PanelCategory::Machining, ..Default::default() };
            let _ = card.show(ui, &mut session, Some(panel), None, true, egui::Rect::NOTHING);
        });
        let mut frame = |events: Vec<egui::Event>| {
            let mut action = PanelAction::None;
            let output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360.0, 520.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let mut card = PanelCard { category: PanelCategory::Machining, ..Default::default() };
                    action = card.show(ui, &mut session, Some(panel), None, true, egui::Rect::NOTHING);
                },
            );
            (action, output)
        };
        let (_, output) = frame(Vec::new());
        let texts = painted(&output);
        let at = role_center(&output, egui::accesskit::Role::Button, Message::CutoutByContour.text(crate::Lang::En));
        output.drop_without_applying_deltas();
        let at = at.unwrap_or_else(|| panic!("the Cut by contour button is drawn: {texts:?}"));
        let mut asked = PanelAction::None;
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            let (action, output) = frame(events);
            output.drop_without_applying_deltas();
            if action != PanelAction::None {
                asked = action;
            }
        }
        assert_eq!(asked, PanelAction::StartCutoutDrawing { panel });
        assert_eq!(session.project().revision(), testkit::sample_project().revision(), "arming writes nothing");
    }
    /// One frame of the vertical category strip for `panel`.
    fn strip_frame(context: &egui::Context, session: &Session, panel: Id) -> Vec<String> {
        let mut card = PanelCard::default();
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(120.0, 600.0))),
                ..Default::default()
            },
            |ui| card.show_category_strip(ui, session, panel),
        );
        let texts = painted(&output);
        output.drop_without_applying_deltas();
        texts
    }

    /// One frame of the whole panel card with `events`, using the caller's card and context.
    fn panel_card_frame(
        context: &egui::Context,
        card: &mut PanelCard,
        session: &mut Session,
        panel: Id,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360.0, 1400.0));
        let mut output =
            context.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let _ = card.show(ui, session, Some(panel), None, true, screen);
            });
        output.textures_delta.clear();
        output
    }

    /// Presses the pointer at `at` over a few frames so egui registers one click.
    fn click_panel_card(
        context: &egui::Context,
        card: &mut PanelCard,
        session: &mut Session,
        panel: Id,
        at: egui::Pos2,
    ) {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![egui::Event::PointerMoved(at), button(true)],
            vec![button(false)],
            Vec::new(),
        ] {
            let output = panel_card_frame(context, card, session, panel, events);
            output.drop_without_applying_deltas();
        }
    }

    #[test]
    fn category_badges_match_the_panel_records_and_hide_at_zero() {
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let (mut session, oak, _white) = banding_session();
        let panel = Id::new(2).expect("panel id");

        // A fresh panel carries nothing: no badge text is painted and the tooltip is the plain word.
        let empty = strip_frame(&context, &session, panel);
        assert!(empty.is_empty(), "no category badge at zero: {empty:?}");
        assert_eq!(category_hint(PanelCategory::Shape, 0, crate::Lang::En), "Shape");
        assert_eq!(category_count_text(PanelCategory::Shape, 2, crate::Lang::En), "2 profiles");
        assert_eq!(category_count_text(PanelCategory::Shape, 2, crate::Lang::Ru), "2 профиля");
        assert_eq!(category_count_text(PanelCategory::Banding, 1, crate::Lang::Ru), "1 кромка");

        // Two bands, one profile, one cut and three fastener lines: the counts follow the records.
        for edge in [RectEdge::Bottom, RectEdge::Top] {
            run_action(
                &mut session,
                &Action::SetBand { panel, edge: edge.id(), material: oak, included_in_size: false },
            )
            .expect("band an edge");
        }
        let source = EdgeRef::Rect { edge: RectEdge::Left.id() };
        let target = ProfileTarget::Edge { source };
        let profile = EdgeProfile::roundover(source, mm(3)).expect("a roundover");
        run_action(&mut session, &Action::SetProfile { panel, target, profile }).expect("set a profile");
        let rect = model::PanelRect::new(mm(100), mm(100), mm(100), mm(50)).expect("a cutout rect");
        let cut = PanelMachiningAdd {
            panel,
            anchor: MachiningAnchor::face(model::FaceSide::A),
            params: MachiningParams::Cutout(model::Cutout::new(
                model::CutoutShape::Rectangle(rect),
                model::CutoutDepth::Through,
            )),
        };
        session.dispatch(MACHINING_ADD_ID, &json(&cut).expect("params")).expect("one cut");
        for edge in [1, 2, 3] {
            let line = PanelMachiningAdd {
                panel,
                anchor: MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(edge).expect("edge") }),
                params: MachiningParams::Fasten(model::Fastening::new(
                    ItemId::new(1, 302).expect("the starter's dowel"),
                    model::FastenSpan::Whole,
                )),
            };
            session.dispatch(MACHINING_ADD_ID, &json(&line).expect("params")).expect("one fastener line");
        }
        let board = session.project().panel(panel).expect("panel");
        let counts = PanelCounts::of(&session, panel, board);
        assert_eq!(counts, PanelCounts { profiles: 1, bandings: 2, operations: 1, fasteners: 3 });
        assert_eq!(board.edge_profiles().len(), counts.profiles);
        assert_eq!(board.edge_banding().len(), counts.bandings);
        assert_eq!(board.machining().len(), counts.operations + counts.fasteners);

        let shown = strip_frame(&context, &session, panel);
        let mut sorted = shown.clone();
        sorted.sort();
        assert_eq!(sorted, vec!["1", "1", "2", "3"], "the badges name each active count: {shown:?}");
        assert_eq!(category_hint(PanelCategory::Fasteners, 3, crate::Lang::En), "Fasteners · 3 fasteners");
    }

    #[test]
    fn shape_and_banding_rows_cross_link_to_the_conflicting_family() {
        let (mut session, oak, _white) = banding_session();
        let panel = Id::new(2).expect("panel id");
        run_action(
            &mut session,
            &Action::SetBand { panel, edge: RectEdge::Bottom.id(), material: oak, included_in_size: false },
        )
        .expect("band the bottom");
        let before = session.project().revision();
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360.0, 1600.0));

        // Shape: the banded profile row offers the way to Banding, and the link only changes the tab.
        let mut card = PanelCard { category: PanelCategory::Shape, ..Default::default() };
        let _ = crate::section::opening::card(&context, screen, |ui| {
            let _ = card.show(ui, &mut session, Some(panel), None, true, screen);
        });
        let probe = panel_card_frame(&context, &mut card, &mut session, panel, Vec::new());
        let texts = painted(&probe);
        assert!(texts.iter().any(|text| text == Message::ProfileBandTrimmed.text(crate::Lang::En)), "{texts:?}");
        let at = role_center(&probe, egui::accesskit::Role::Button, Message::OpenBanding.text(crate::Lang::En))
            .unwrap_or_else(|| panic!("the banded profile row offers Open Banding: {texts:?}"));
        probe.drop_without_applying_deltas();
        click_panel_card(&context, &mut card, &mut session, panel, at);
        assert_eq!(card.category(), PanelCategory::Banding, "Open Banding opens the Banding family");
        assert_eq!(session.project().revision(), before, "a cross-link writes nothing");

        // Banding: a beveled and a profiled edge are named as conflicts with a link to Shape.
        let top = EdgeRef::Rect { edge: RectEdge::Top.id() };
        run_action(&mut session, &Action::SetBevel { panel, source: top, angle: Degrees::from_millidegrees(45_000) })
            .expect("bevel the top");
        let left = EdgeRef::Rect { edge: RectEdge::Left.id() };
        let profile = EdgeProfile::roundover(left, mm(3)).expect("a roundover");
        run_action(&mut session, &Action::SetProfile { panel, target: ProfileTarget::Edge { source: left }, profile })
            .expect("profile the left");
        card.set_category(PanelCategory::Banding);
        card.band_add = Some((panel, oak));
        let probe = panel_card_frame(&context, &mut card, &mut session, panel, Vec::new());
        let texts = painted(&probe);
        assert!(texts.iter().any(|text| text == Message::BandingBlockedByBevel.text(crate::Lang::En)), "{texts:?}");
        assert!(texts.iter().any(|text| text == Message::BandingBlockedByProfile.text(crate::Lang::En)), "{texts:?}");
        let at = role_center(&probe, egui::accesskit::Role::Button, Message::OpenShape.text(crate::Lang::En))
            .unwrap_or_else(|| panic!("a blocked segment row offers Open Shape: {texts:?}"));
        probe.drop_without_applying_deltas();
        click_panel_card(&context, &mut card, &mut session, panel, at);
        assert_eq!(card.category(), PanelCategory::Shape, "Open Shape opens the Shape family");
    }

    #[test]
    fn the_panel_summary_reads_current_values_in_dimensions_and_shape_without_editing() {
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let request = PanelMaterialSet { panel, material: testkit::sample_material_id() };
        session.dispatch(MATERIAL_SET_ID, &json(&request).expect("params")).expect("material lands");
        run_action(
            &mut session,
            &Action::SetBand {
                panel,
                edge: RectEdge::Bottom.id(),
                material: testkit::sample_edge_material_id(),
                included_in_size: false,
            },
        )
        .expect("band the bottom");
        let left = EdgeRef::Rect { edge: RectEdge::Left.id() };
        let profile = EdgeProfile::roundover(left, mm(3)).expect("roundover");
        run_action(&mut session, &Action::SetProfile { panel, target: ProfileTarget::Edge { source: left }, profile })
            .expect("profile the left");
        run_action(
            &mut session,
            &Action::SetBevel {
                panel,
                source: EdgeRef::Rect { edge: RectEdge::Top.id() },
                angle: Degrees::from_millidegrees(45_000),
            },
        )
        .expect("bevel the top");
        run_action(&mut session, &Action::SetTrim { panel, edge: RectEdge::Bottom.id(), trim: mm(10) })
            .expect("trim the bottom");

        fn draw_category(
            context: &egui::Context,
            session: &mut Session,
            panel: Id,
            category: PanelCategory,
        ) -> Vec<String> {
            let (rows, width) = drawn_rows(context, |ui| {
                let mut card = PanelCard { category, ..PanelCard::default() };
                let _ = card.show(ui, session, Some(panel), None, true, egui::Rect::NOTHING);
            });
            assert!(width.width() <= 300.5, "the summary stays inside the column: {width:?}");
            rows.into_iter().map(|(text, _)| text).collect()
        }
        let revision = session.project().revision();
        for category in [PanelCategory::Dimensions, PanelCategory::Shape] {
            let words = draw_category(&context, &mut session, panel, category);
            for expected in [
                "Summary",
                "Size",
                "700 × 500 mm",
                "Chipboard",
                "18 mm",
                "1 banding",
                "Profiles: 1 · Bevels: 1 · End trims: 1",
            ] {
                assert!(
                    words.iter().any(|text| text == expected),
                    "{category:?} summary reads `{expected}`: {words:?}"
                );
            }
        }
        assert_eq!(session.project().revision(), revision, "drawing the summary writes nothing");

        let scope = session.edit_scope();
        let size = PanelNominalSize::new(mm(600), mm(400)).expect("size");
        run_action(&mut session, &Action::Resize { panel, nominal_size: size, scope }).expect("resize");
        let words = draw_category(&context, &mut session, panel, PanelCategory::Dimensions);
        assert!(words.iter().any(|text| text == "600 × 400 mm"), "the summary follows the new size: {words:?}");
        assert!(!words.iter().any(|text| text == "700 × 500 mm"), "the old size is gone: {words:?}");
    }

    #[test]
    fn panel_navigation_draws_in_both_themes_with_diagnostics_hidden_when_empty() {
        for preference in [egui::ThemePreference::Dark, egui::ThemePreference::Light] {
            let context = egui::Context::default();
            context.enable_accesskit();
            crate::theme::install_with(&context, preference, crate::theme::ThemePreset::GraphiteCopper, None);
            crate::set_language(&context, crate::Lang::En);
            let (mut session, oak, _white) = banding_session();
            let panel = Id::new(2).expect("panel id");
            run_action(
                &mut session,
                &Action::SetBand { panel, edge: RectEdge::Bottom.id(), material: oak, included_in_size: false },
            )
            .expect("band the bottom");

            let output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(120.0, 600.0))),
                    ..Default::default()
                },
                |ui| {
                    let mut card = PanelCard::default();
                    card.show_category_strip(ui, &session, panel);
                },
            );
            assert!(painted(&output).iter().any(|text| text == "1"), "a theme paints the banding badge");
            assert!(
                role_center(&output, egui::accesskit::Role::Button, "Diagnostics").is_none(),
                "an issue-free board hides Diagnostics in {preference:?}"
            );
            output.drop_without_applying_deltas();

            for category in [PanelCategory::Dimensions, PanelCategory::Shape, PanelCategory::Banding] {
                let (words, width) = drawn_rows(&context, |ui| {
                    let mut card = PanelCard { category, ..PanelCard::default() };
                    let _ = card.show(ui, &mut session, Some(panel), None, true, egui::Rect::NOTHING);
                });
                assert!(width.width() <= 300.5, "{category:?} stays inside the column in {preference:?}: {width:?}");
                let summary = matches!(category, PanelCategory::Dimensions | PanelCategory::Shape);
                assert_eq!(
                    words.iter().any(|(text, _)| text == "Summary"),
                    summary,
                    "{category:?} paints its summary in {preference:?}"
                );
                if matches!(
                    category,
                    PanelCategory::Shape | PanelCategory::Banding | PanelCategory::Machining | PanelCategory::Fasteners
                ) {
                    assert!(
                        words.iter().any(|(text, _)| text == category.label().text(crate::Lang::En)),
                        "{category:?} names its family in {preference:?}"
                    );
                }
            }
        }
    }

    /// A panel carrying one record of every family the card draws, for the layout matrix.
    fn rich_panel_session() -> (Session, Id) {
        use engine::{ConnectionCreate, panel_cmds::PanelMachiningAdd};
        let (mut session, oak, _white) = banding_session();
        let panel = Id::new(2).expect("panel id");
        let front = Id::new(4).expect("the fixture's front");
        run_action(
            &mut session,
            &Action::SetBand { panel, edge: RectEdge::Bottom.id(), material: oak, included_in_size: true },
        )
        .expect("band");
        run_action(
            &mut session,
            &Action::SetCorner {
                panel,
                corner: RectCorner::BottomRight.id(),
                feature: CornerFeatureKind::Radius { radius: mm(12) },
            },
        )
        .expect("corner");
        run_action(
            &mut session,
            &Action::SetBevel {
                panel,
                source: EdgeRef::Rect { edge: RectEdge::Top.id() },
                angle: Degrees::from_millidegrees(45_000),
            },
        )
        .expect("bevel");
        run_action(&mut session, &Action::SetBow { panel, edge: RectEdge::Left.id(), sagitta: mm(5) }).expect("bow");
        run_action(&mut session, &Action::SetTrim { panel, edge: RectEdge::Bottom.id(), trim: mm(10) }).expect("trim");
        let source = EdgeRef::Rect { edge: RectEdge::Right.id() };
        let profile = EdgeProfile::roundover(source, mm(3)).expect("roundover");
        run_action(&mut session, &Action::SetProfile { panel, target: ProfileTarget::Edge { source }, profile })
            .expect("profile");
        let rect = model::PanelRect::new(mm(100), mm(100), mm(100), mm(50)).expect("cutout rect");
        let cut = PanelMachiningAdd {
            panel,
            anchor: MachiningAnchor::face(model::FaceSide::A),
            params: MachiningParams::Cutout(model::Cutout::new(
                model::CutoutShape::Rectangle(rect),
                model::CutoutDepth::Through,
            )),
        };
        session.dispatch(MACHINING_ADD_ID, &json(&cut).expect("cutout params")).expect("cutout");
        let groove = PanelMachiningAdd {
            panel,
            anchor: MachiningAnchor::edge(EdgeRef::Rect { edge: RectEdge::Top.id() }),
            params: MachiningParams::Groove(model::Groove::new(mm(4), mm(8), mm(7), model::GrooveSpan::Through)),
        };
        session.dispatch(engine::panel_cmds::MACHINING_ADD_ID, &json(&groove).expect("groove params")).expect("groove");
        let line = PanelMachiningAdd {
            panel,
            anchor: MachiningAnchor::edge(EdgeRef::Rect { edge: RectEdge::Bottom.id() }),
            params: MachiningParams::Fasten(model::Fastening::new(
                ItemId::new(1, 302).expect("dowel"),
                model::FastenSpan::Whole,
            )),
        };
        session.dispatch(MACHINING_ADD_ID, &json(&line).expect("fasten params")).expect("fastener line");
        let connection = ConnectionCreate {
            fastener: ItemId::new(1, 302).expect("dowel"),
            joints: vec![
                model::Joint::new(panel, MachiningAnchor::edge(EdgeRef::Rect { edge: RectEdge::Bottom.id() })),
                model::Joint::new(front, MachiningAnchor::face(model::FaceSide::B)),
            ],
            span: model::FastenSpan::Whole,
            rule: None,
            plug: model::Plug::Auto,
            patch: false,
        };
        session
            .dispatch(engine::CONNECTION_CREATE_ID, &serde_json::to_value(connection).expect("connection params"))
            .expect("joint");
        (session, panel)
    }

    #[test]
    fn every_panel_family_fits_the_narrowest_column_in_both_languages_and_themes() {
        let (mut session, panel) = rich_panel_session();
        let (mut contour, contour_panel) = contour_session();
        let ring = contour_panel;
        let segment = contour
            .project()
            .panel(ring)
            .and_then(|panel| panel.outline_contour().and_then(|contour| contour.entries().first().map(|e| e.id())))
            .expect("ring segment");
        contour
            .dispatch(
                RING_BANDING_SET_ID,
                &json(&PanelRingBandingSet {
                    panel: ring,
                    segment,
                    material: testkit::sample_edge_material_id(),
                    included_in_size: false,
                })
                .expect("ring band params"),
            )
            .expect("ring band");
        let mut missing_project = testkit::sample_project();
        missing_project
            .set_panel_material(panel, testkit::sample_material_id(), mm(18))
            .expect("the panel names a board");
        let mut missing = Session::with_directory(missing_project, testkit::sample_catalog_with_band(mm(2), mm(22)));
        for preference in [egui::ThemePreference::Dark, egui::ThemePreference::Light] {
            for lang in [crate::Lang::En, crate::Lang::Ru] {
                for (session, panel_id) in [(&mut session, panel), (&mut contour, ring), (&mut missing, panel)] {
                    for category in PanelCategory::ALL {
                        if category == PanelCategory::Diagnostics && session.panel_diagnostics(panel_id).is_empty() {
                            continue;
                        }
                        let context = egui::Context::default();
                        context.enable_accesskit();
                        crate::theme::install_with(
                            &context,
                            preference,
                            crate::theme::ThemePreset::GraphiteCopper,
                            None,
                        );
                        crate::set_language(&context, lang);
                        let (rows, used) = drawn_rows(&context, |ui| {
                            let mut card = PanelCard { category, ..PanelCard::default() };
                            let _ = card.show(ui, session, Some(panel_id), None, true, egui::Rect::NOTHING);
                        });
                        if used.width() > 300.5 {
                            let mut wide: Vec<_> =
                                rows.iter().filter(|(_, r)| r.right() > used.left() + 300.5).collect();
                            wide.sort_by(|a, b| b.1.right().partial_cmp(&a.1.right()).unwrap());
                            wide.truncate(8);
                            panic!(
                                "{category:?} on panel {panel_id:?} grows past 300 pt in {lang:?}/{preference:?}: {used:?}; wide rows: {wide:?}"
                            );
                        }
                        for (text, rect) in &rows {
                            assert!(
                                rect.left() >= used.left() - 0.5 && rect.right() <= used.right() + 0.5,
                                "{category:?} {lang:?}/{preference:?} paints `{text}` outside the column: {rect:?} vs {used:?}"
                            );
                        }
                        for (index, (a, ra)) in rows.iter().enumerate() {
                            for (b, rb) in rows.iter().skip(index + 1) {
                                let overlap = ra.intersect(*rb);
                                assert!(
                                    !(overlap.width() > 0.5 && overlap.height() > 0.5),
                                    "{category:?} {lang:?}/{preference:?} overlaps `{a}` {ra:?} and `{b}` {rb:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn a_panel_cutout_can_be_converted_to_blind_with_a_chosen_depth_in_one_update() {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut card = PanelCard { category: PanelCategory::Machining, ..Default::default() };
        let rect = model::PanelRect::new(mm(100), mm(100), mm(100), mm(50)).expect("cutout rect");
        let created = card
            .machining
            .run_action(
                &mut session,
                &MachiningAction::Add {
                    panel,
                    anchor: MachiningAnchor::face(model::FaceSide::A),
                    params: MachiningParams::Cutout(model::Cutout::new(
                        model::CutoutShape::Rectangle(rect),
                        model::CutoutDepth::Through,
                    )),
                },
            )
            .expect("seed a through cutout")
            .expect("a record id");
        let before = session.project().revision();

        // Open the depth combo and choose Blind: the record becomes a blind cutout in one update.
        let probe = panel_card_frame(&context, &mut card, &mut session, panel, Vec::new());
        let combo = text_center(&probe, Message::Through.text(crate::Lang::En))
            .unwrap_or_else(|| panic!("the depth combo shows Through: {:?}", painted(&probe)));
        probe.drop_without_applying_deltas();
        click_panel_card(&context, &mut card, &mut session, panel, combo);
        let opened = panel_card_frame(&context, &mut card, &mut session, panel, Vec::new());
        let blind = text_center(&opened, Message::Blind.text(crate::Lang::En))
            .unwrap_or_else(|| panic!("the depth combo offers Blind: {:?}", painted(&opened)));
        opened.drop_without_applying_deltas();
        click_panel_card(&context, &mut card, &mut session, panel, blind);
        let panel_after = session.project().panel(panel).expect("panel");
        let record = panel_after.machining_by_id(created).expect("record");
        assert_eq!(
            record.cutout().map(model::Cutout::depth),
            Some(model::CutoutDepth::Blind { depth: mm(9) }),
            "the record stores the default half-thickness blind depth"
        );
        assert_eq!(session.project().revision().get(), before.get() + 1, "one machining update");
        session.undo().expect("one undo restores through");
        assert_eq!(
            session
                .project()
                .panel(panel)
                .expect("panel")
                .machining_by_id(created)
                .and_then(model::Machining::cutout)
                .map(model::Cutout::depth),
            Some(model::CutoutDepth::Through)
        );
        session.redo().expect("redo blind");
        let baseline = session.project().revision().get();
        let shown = panel_card_frame(&context, &mut card, &mut session, panel, Vec::new());
        let texts = painted(&shown);
        assert!(texts.iter().any(|text| text == "9"), "the chosen blind depth is shown: {texts:?}");
        assert!(
            texts.iter().any(|text| text.contains("blind depth under 18")),
            "the card states the blind depth limit: {texts:?}"
        );

        // Edit the blind depth in the same card: typing 6 mm commits one update and stores 6 mm.
        let field = spin_center(&shown, 9.0).unwrap_or_else(|| panic!("the blind depth field shows 9 mm: {texts:?}"));
        shown.drop_without_applying_deltas();
        click_panel_card(&context, &mut card, &mut session, panel, field);
        panel_card_frame(&context, &mut card, &mut session, panel, vec![egui::Event::Text("6".to_owned())]);
        let after_depth = panel_card_frame(&context, &mut card, &mut session, panel, vec![key_event(egui::Key::Enter)]);
        let record = session.project().panel(panel).expect("panel").machining_by_id(created).expect("record");
        assert_eq!(
            record.cutout().map(model::Cutout::depth),
            Some(model::CutoutDepth::Blind { depth: mm(6) }),
            "the typed blind depth is stored"
        );
        assert_eq!(session.project().revision().get(), baseline + 1, "one update for the depth");
        let after_texts = painted(&after_depth);
        assert!(after_texts.iter().any(|text| text == "6"), "the record shows the typed depth: {after_texts:?}");

        // A depth at the panel thickness is refused inline with the readable sentence and no update.
        let field = spin_center(&after_depth, 6.0)
            .unwrap_or_else(|| panic!("the blind depth field shows 6 mm: {after_texts:?}"));
        after_depth.drop_without_applying_deltas();
        click_panel_card(&context, &mut card, &mut session, panel, field);
        panel_card_frame(&context, &mut card, &mut session, panel, vec![egui::Event::Text("18".to_owned())]);
        let invalid = panel_card_frame(&context, &mut card, &mut session, panel, vec![key_event(egui::Key::Enter)]);
        let invalid_texts = painted(&invalid);
        assert!(
            invalid_texts.iter().any(|text| text.as_str() == Message::CutoutDepthTooDeep.with(crate::Lang::En, ["18"])),
            "the card states the thickness limit: {invalid_texts:?}"
        );
        assert_eq!(session.project().revision().get(), baseline + 1, "an invalid depth dispatches nothing");
        assert_eq!(
            session
                .project()
                .panel(panel)
                .expect("panel")
                .machining_by_id(created)
                .and_then(model::Machining::cutout)
                .map(model::Cutout::depth),
            Some(model::CutoutDepth::Blind { depth: mm(6) }),
            "the record keeps its valid depth"
        );
    }
}
