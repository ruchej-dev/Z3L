//! The groove section of the panel card.
//!
//! A groove is a slot in one end of the panel — above all the 4 mm kerf a back sheet sits in. The
//! section edits the slot's own width, its depth in from the end, where it sits across the thickness
//! and how much of the edge it runs along, and reports the four numbers as one replacement, so the
//! command measures the whole slot against the panel before the document changes.

use catalog::{Catalogue, GrooveCut, ToolClass, ToolView};
use egui::{ComboBox, RichText, Ui};
use model::{
    EdgeRef, Groove, GrooveSpan, Id, MachiningAnchor, MachiningId, Panel, PanelGeometry, RectEdge, SegmentSource,
};
use text::Message;
use units::Length;

use crate::panel_card::{millimetre_field_hinted, mm_text, positive_length};
use crate::theme;

/// What the groove section wants after one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct GrooveEdit {
    /// Replacement parameters when a field committed a change.
    pub(crate) params: Option<Groove>,
}

/// What one groove body reads from the panel card: the record context and its resolved bounds.
pub(crate) struct GrooveView<'a> {
    pub(crate) panel_id: Id,
    pub(crate) machining: MachiningId,
    pub(crate) anchor: MachiningAnchor,
    pub(crate) panel: &'a Panel,
    pub(crate) thickness: Length,
    pub(crate) geometry: Option<&'a PanelGeometry>,
    pub(crate) catalogue: &'a Catalogue,
}

/// How much of the edge the slot runs along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpanMode {
    Whole,
    Part,
}

impl SpanMode {
    const ALL: [Self; 2] = [Self::Whole, Self::Part];

    const fn label(self) -> Message {
        match self {
            Self::Whole => Message::GrooveWholeEdge,
            Self::Part => Message::GroovePartEdge,
        }
    }

    const fn of(span: GrooveSpan) -> Self {
        match span {
            GrooveSpan::Through => Self::Whole,
            GrooveSpan::Bounded { .. } => Self::Part,
        }
    }
}

/// Draws what the park does with this slot: a blade's one pass, a bit's passes, or no tool at all.
///
/// The document stores no tool for a slot, so the answer is derived from the width and the park every
/// time the card is drawn — a park that gained a suitable blade changes the sentence without the
/// document changing (`docs/domain/technology.md` §4).
fn show_park(ui: &mut Ui, width: Length, catalogue: &Catalogue) {
    let lang = crate::language(ui.ctx());
    let answer = catalogue.groove_cut(width);
    ui.horizontal(|ui| {
        ui.label(Message::GrooveCutBy.text(lang));
        match answer {
            Some(GrooveCut::Saw { tool }) => park_answer(ui, 1, tool, catalogue, lang),
            Some(GrooveCut::Router { tool, passes }) => {
                park_answer(ui, usize::try_from(passes).unwrap_or(usize::MAX), tool, catalogue, lang);
            }
            None => {
                ui.colored_label(theme::warn(ui), Message::GrooveNoTool.with(lang, [width.to_string()]));
            }
        }
    });
    if answer.is_none() {
        let listed = park_tool_list(catalogue, lang);
        let guidance = if listed.is_empty() {
            Message::GrooveParkEmpty.text(lang).to_owned()
        } else {
            Message::GrooveParkTools.with(lang, [listed.as_str()])
        };
        ui.add(egui::Label::new(RichText::new(guidance).color(theme::text_dim(ui))).wrap());
    }
}

/// One answer: how many passes, the tool they are made with and the width it cuts in one pass.
fn park_answer(ui: &mut Ui, passes: usize, tool: model::ItemId, catalogue: &Catalogue, lang: crate::Lang) {
    let counted = Message::counted(passes, Message::GroovePassOne, Message::GroovePassFew, Message::GroovePassMany);
    ui.label(counted.text(lang));
    match catalogue.tool(tool) {
        Some(view) => {
            let size = tool_size(&view, lang);
            ui.label(view.name);
            if let Some(size) = size {
                ui.label(RichText::new(size).small().color(theme::text_dim(ui)));
            }
        }
        None => {
            ui.label(Message::CutterMissing.with(lang, [tool.to_string()]));
        }
    }
}

/// The width one pass of `tool` clears, worded for its class: a blade's kerf or a bit's diameter.
fn tool_size(tool: &ToolView, lang: crate::Lang) -> Option<String> {
    let width = tool.cut_width()?;
    match tool.class {
        ToolClass::Saw => Some(Message::GrooveToolKerf.with(lang, [width.to_string()])),
        ToolClass::Router => Some(Message::GrooveToolDiameter.with(lang, [width.to_string()])),
        ToolClass::Drill => None,
    }
}

/// Every blade and bit the park carries with the width it cuts, for a refusal's guidance line.
fn park_tool_list(catalogue: &Catalogue, lang: crate::Lang) -> String {
    catalogue
        .tools()
        .filter_map(|tool| {
            let size = tool_size(&tool, lang)?;
            Some(format!("{} ({size})", tool.name))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Draws the groove body and reports edited parameters.
pub(crate) fn show(ui: &mut Ui, groove: &Groove, view: GrooveView<'_>) -> GrooveEdit {
    let GrooveView { panel_id, machining, anchor, panel, thickness, geometry, catalogue } = view;
    let lang = crate::language(ui.ctx());
    let thickness_mm = thickness.millimetres_f64().max(0.1);
    let extent = edge_extent(panel, geometry, anchor.as_edge());
    let hint = extent.map(|(across, along)| {
        Message::GrooveBoundsHint
            .with(lang, [mm_text(thickness_mm), across.millimetres_text(), along.millimetres_text()])
    });
    let across_mm = extent.map_or(10_000.0, |(across, _)| across.millimetres_f64().max(0.1));
    let along_mm = extent.map_or(10_000.0, |(_, along)| along.millimetres_f64().max(0.1));
    let mut width = groove.width();
    let mut depth = groove.depth();
    let mut offset = groove.offset();
    let mut span = groove.span();
    let mut committed = false;
    let width_invalid = offset.millimetres_f64() + width.millimetres_f64() > thickness_mm + 1.0e-9;
    let offset_invalid = width_invalid;
    let depth_invalid = !depth.is_positive() || depth.millimetres_f64() >= across_mm;
    let width_limit = (thickness_mm - offset.millimetres_f64()).max(0.1);
    let offset_limit = (thickness_mm - width.millimetres_f64()).max(0.0);
    ui.horizontal(|ui| {
        ui.label(Message::FieldWidth.text(lang));
        if let Some(value) = millimetre_field_hinted(ui, width, 0.1..=width_limit, width_invalid, hint.as_deref())
            .0
            .and_then(positive_length)
        {
            width = value;
            committed = true;
        }
        ui.label(Message::FieldDepth.text(lang));
        if let Some(value) = millimetre_field_hinted(ui, depth, 0.1..=across_mm, depth_invalid, hint.as_deref())
            .0
            .and_then(positive_length)
        {
            depth = value;
            committed = true;
        }
        ui.label(Message::GrooveFromFaceB.text(lang));
        let (offset_text, _) = millimetre_field_hinted(ui, offset, 0.0..=offset_limit, offset_invalid, hint.as_deref());
        if let Some(value) = offset_text.and_then(positive_length) {
            offset = value;
            committed = true;
        }
    });
    let current = SpanMode::of(span);
    let mut mode = current;
    ui.horizontal(|ui| {
        ui.label(Message::GrooveWholeEdge.text(lang));
        ComboBox::from_id_salt(("groove_span", panel_id.get(), machining.get()))
            .selected_text(current.label().text(lang))
            .show_ui(ui, |ui| {
                for option in SpanMode::ALL {
                    if ui.selectable_label(mode == option, option.label().text(lang)).clicked() && mode != option {
                        mode = option;
                        committed = true;
                    }
                }
            });
        if mode == SpanMode::Part {
            let run = match span {
                GrooveSpan::Bounded { length } => length,
                GrooveSpan::Through => Length::from_micrometres(100_000),
            };
            let invalid = !run.is_positive() || run.millimetres_f64() > along_mm + 1.0e-9;
            if let Some(value) =
                millimetre_field_hinted(ui, run, 0.1..=along_mm, invalid, hint.as_deref()).0.and_then(positive_length)
            {
                span = GrooveSpan::Bounded { length: value };
                committed = true;
            }
        }
    });
    if let Some(hint) = &hint {
        ui.add(egui::Label::new(RichText::new(hint).color(theme::text_dim(ui))).wrap());
    }
    show_park(ui, width, catalogue);
    let next_span = match mode {
        SpanMode::Whole => GrooveSpan::Through,
        SpanMode::Part => match span {
            GrooveSpan::Bounded { length } => GrooveSpan::Bounded { length },
            GrooveSpan::Through => GrooveSpan::Bounded { length: Length::from_micrometres(100_000) },
        },
    };
    let candidate = Groove::new(width, depth, offset, next_span);
    let problem = groove_problem(anchor, &candidate, thickness, extent, lang);
    if let Some(problem) = &problem {
        ui.add(egui::Label::new(RichText::new(problem).color(theme::danger(ui))).wrap());
    }
    if !committed || problem.is_some() {
        return GrooveEdit::default();
    }
    GrooveEdit { params: (candidate != *groove).then_some(candidate) }
}

/// The readable sentence for a groove whose numbers leave the panel's geometry.
fn groove_problem(
    anchor: MachiningAnchor,
    groove: &Groove,
    thickness: Length,
    extent: Option<(Length, Length)>,
    lang: crate::Lang,
) -> Option<String> {
    let Some(edge) = anchor.as_edge() else {
        return Some(Message::GrooveEdgeUnsupported.text(lang).to_owned());
    };
    if !matches!(edge, EdgeRef::Rect { .. }) && extent.is_none() {
        return Some(Message::GrooveEdgeUnsupported.text(lang).to_owned());
    }
    let (across, along) = extent?;
    let (width, depth, offset) = (groove.width(), groove.depth(), groove.offset());
    if !width.is_positive() || !depth.is_positive() || offset.is_negative() {
        return Some(Message::GrooveTooWide.with(lang, [thickness.millimetres_text()]));
    }
    if offset.checked_add(width).is_none_or(|near| near > thickness) {
        return Some(Message::GrooveTooWide.with(lang, [thickness.millimetres_text()]));
    }
    if depth >= across {
        return Some(Message::GrooveTooDeep.with(lang, [across.millimetres_text()]));
    }
    if let GrooveSpan::Bounded { length } = groove.span()
        && (!length.is_positive() || length > along)
    {
        return Some(Message::GrooveSpanTooLong.with(lang, [along.millimetres_text()]));
    }
    None
}

/// The distance across the panel and the length along the end for a groove anchor.
fn edge_extent(panel: &Panel, geometry: Option<&PanelGeometry>, edge: Option<EdgeRef>) -> Option<(Length, Length)> {
    let edge = edge?;
    match edge {
        EdgeRef::Rect { edge } => {
            let fallback;
            let geometry = match geometry {
                Some(geometry) => geometry,
                None => {
                    fallback = panel.geometry_with_fallbacks().ok()?;
                    &fallback
                }
            };
            match RectEdge::ALL.iter().find(|candidate| candidate.id() == edge).copied()? {
                RectEdge::Bottom | RectEdge::Top => Some((geometry.core_width(), geometry.core_length())),
                RectEdge::Right | RectEdge::Left => Some((geometry.core_length(), geometry.core_width())),
            }
        }
        EdgeRef::Ring { segment: wanted } => {
            let segments = panel.nominal_segments().ok()?;
            let Some((geom::Segment::Line(line), _)) =
                segments.iter().find(|(_, source)| *source == SegmentSource::Ring(wanted))
            else {
                return None;
            };
            let start = line.start();
            let direction = line.end() - start;
            let along = direction.length();
            if !along.is_finite() || along <= 0.0 {
                return None;
            }
            let inward = line.left_normal();
            let mut across = 0.0_f64;
            for (segment, _) in &segments {
                for point in [segment.start(), segment.end()] {
                    let offset = (point - start).dot(inward);
                    if offset.is_finite() {
                        across = across.max(offset);
                    }
                }
            }
            Some((Length::from_millimetres_f64(across)?, Length::from_millimetres_f64(along)?))
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn mm(millimetres: i64) -> Length {
        Length::from_millimetres(millimetres).expect("millimetres")
    }

    #[test]
    fn a_groove_problem_names_each_geometry_bound() {
        let anchor = MachiningAnchor::edge(EdgeRef::Rect { edge: RectEdge::Bottom.id() });
        let extent = Some((mm(500), mm(700)));
        let thickness = mm(18);
        let wide = Groove::new(mm(12), mm(8), mm(10), GrooveSpan::Through);
        assert_eq!(
            groove_problem(anchor, &wide, thickness, extent, crate::Lang::En),
            Some("Width and offset must fit the 18 mm thickness.".to_owned())
        );
        let deep = Groove::new(mm(4), mm(500), mm(7), GrooveSpan::Through);
        assert_eq!(
            groove_problem(anchor, &deep, thickness, extent, crate::Lang::En),
            Some("Depth must be less than the 500 mm available across the end.".to_owned())
        );
        let long = Groove::new(mm(4), mm(8), mm(7), GrooveSpan::Bounded { length: mm(701) });
        assert_eq!(
            groove_problem(anchor, &long, thickness, extent, crate::Lang::En),
            Some("Run must not exceed the 700 mm end length.".to_owned())
        );
        let fine = Groove::new(mm(4), mm(8), mm(7), GrooveSpan::Through);
        assert_eq!(groove_problem(anchor, &fine, thickness, extent, crate::Lang::En), None);
    }
}
