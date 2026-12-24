//! The rows a popup draws: a mark in a tick column, the glyph a value owns and the row's words.
//!
//! One grammar serves every list of alternatives in the interface: the node context menu, the fill
//! operation's menu, the axes pair and the viewport's shading list. The mark stands in a column of its
//! own on one left edge for the whole section, so a row that gains a tick never moves its own words,
//! and the whole row is the press target: a tick in the margin is a reading, never a checkbox to aim
//! at (U128, U155).
//!
//! The module draws the rows and says which one was pressed; what a press means belongs to the
//! caller, which is why the same list can be a command menu and a switch of one value.
//!
//! Changes when: a list grows a column, a row gains a kind of mark, or the popup's rhythm changes.

use egui::{Align2, Color32, CornerRadius, FontId, Rect, Role, Sense, Stroke, StrokeKind, Ui, Vec2, pos2};

use text::{Lang, Message};

use crate::icons::{self, Icon};
use crate::{language, theme};

/// The height of one row, in points: a control the pointer finds without aiming.
pub const ROW_HEIGHT: f32 = 24.0;

/// The air between the popup's edge and the first column of its rows, in points.
pub const ROW_INSET: f32 = 10.0;

/// The width of the tick column, in points.
///
/// The column is reserved on every row, marked or not, so the labels of a section share one left
/// edge whether their row carries a tick, a box or nothing (U128).
pub const TICK_COLUMN: f32 = 18.0;

/// The air between the tick column and the label, in points.
pub const LABEL_GAP: f32 = 4.0;

/// The air kept on the right of every label, in points.
pub const LABEL_GUTTER: f32 = 14.0;

/// The side of the box a switch row draws, in points.
const SWITCH_BOX: f32 = 12.0;

/// The point size of a row's label, in points.
pub const LABEL_POINT_SIZE: f32 = 13.0;

/// The point size of a row's tick, in points.
const TICK_POINT_SIZE: f32 = 14.0;

/// The space the glyph a row names itself with takes, in points.
pub const ICON_COLUMN: f32 = 16.0;

/// The point size of that glyph, in points.
const ICON_POINT_SIZE: f32 = 16.0;

/// The air between that glyph and the label, in points.
const ICON_GAP: f32 = 6.0;

/// The height of the hairline between two sections, in points.
const SEPARATOR_HEIGHT: f32 = 9.0;

/// The fill of the row under the pointer, in points of corner radius.
const HOVER_RADIUS: u8 = 3;

/// The mark a row carries in the tick column, left of its label.
///
/// A mark is what the row's state looks like, never a second control: the whole row is the press
/// target, so a tick in the margin is a reading and not a checkbox to aim at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    /// An ordinary entry: the column stays empty.
    #[default]
    None,
    /// One of a set of alternatives: a tick when this one is chosen, nothing when it is not.
    Chosen(bool),
    /// A switch: a box, ticked while it is on.
    Switch(bool),
}

impl Mark {
    /// The tick a switch carries when it is on, or the alternative that is currently chosen.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::Chosen(true) | Self::Switch(true))
    }

    /// Whether the row draws a box in its tick column: a switch does, an alternative does not.
    pub const fn is_switch(self) -> bool {
        matches!(self, Self::Switch(_))
    }
}

/// One row of a menu.
///
/// `icon` is the glyph of a row that names a value the surface also draws as a glyph — the shading
/// styles are the case — and is absent where the words carry the row on their own, which is every
/// command of the node menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// The words the row prints.
    pub label: Message,
    /// The glyph the row pairs with its words, when it names a value the interface draws.
    pub icon: Option<Icon>,
    /// Whether the row may be pressed now. A refused row stays visible and says why.
    pub enabled: bool,
    /// The hover sentence: why the row cannot run, or what it does when it can.
    pub reason: Option<Message>,
    /// Whether a separator line is drawn above the row. A leading separator is never drawn.
    pub section: bool,
    /// The mark drawn in the tick column, left of the label.
    pub mark: Mark,
}

impl Row {
    /// An ordinary row: its words, enabled, with no glyph and nothing in the tick column.
    pub const fn new(label: Message) -> Self {
        Self { label, icon: None, enabled: true, reason: None, section: false, mark: Mark::None }
    }

    /// The same row with `mark` in its tick column.
    pub const fn marked(self, mark: Mark) -> Self {
        Self { mark, ..self }
    }

    /// The same row carrying `icon` beside its words.
    pub const fn with_icon(self, icon: Icon) -> Self {
        Self { icon: Some(icon), ..self }
    }
}

/// Draws `rows` into the current `Ui` at `width` and returns the index of the row pressed this frame.
///
/// The width is the caller's because a list of commands and a list of one value's states are not the
/// same sentence: [`natural_width`] answers what a list needs, and a caller that keeps a fixed popup
/// passes its own. The drawing is shared by every caller, so two surfaces cannot drift in row height,
/// tick column or hover fill.
pub fn show(ui: &mut Ui, width: f32, rows: &[Row]) -> Option<usize> {
    let lang = language(ui.ctx());
    let mut chosen = None;
    for (index, row) in rows.iter().enumerate() {
        if row.section && index > 0 {
            separator(ui, width);
        }
        // A refused row takes no press: the pointer finds it, reads its reason and runs nothing.
        let sense = if row.enabled { Sense::click() } else { Sense::hover() };
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), sense);
        if ui.is_rect_visible(rect) {
            if row.enabled && ui.rect_contains_pointer(rect) {
                let radius = CornerRadius::same(HOVER_RADIUS);
                let painter = ui.painter();
                painter.rect_filled(rect, radius, theme::menu_hover(ui));
                painter.rect_stroke(rect, radius, Stroke::new(1.0, theme::accent(ui)), StrokeKind::Inside);
            }
            paint_row(ui, rect, row, lang);
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                Role::Button,
                row.enabled && ui.is_enabled(),
                row.mark.is_on(),
                row.label.text(lang),
            )
        });
        let response = match row.reason {
            Some(reason) => response.on_hover_text(reason.text(lang)),
            None => response,
        };
        if response.clicked() {
            chosen = Some(index);
        }
    }
    chosen
}

/// The width a list of `rows` needs: the mark, the glyph when a row carries one, the widest label and
/// the gutters on both sides.
///
/// It is measured from the labels rather than guessed, because a word in one language is not the word
/// in the other and a Russian label that outgrows its frame reads as cropped, not as long.
pub fn natural_width(ui: &Ui, rows: &[Row]) -> f32 {
    let lang = language(ui.ctx());
    let widest = rows.iter().fold(0.0_f32, |widest, row| {
        let width = ui.fonts_mut(|fonts| {
            fonts.layout_no_wrap(row.label.text(lang).to_owned(), label_font(), Color32::PLACEHOLDER).size().x
        });
        widest.max(width)
    });
    let glyph = if rows.iter().any(|row| row.icon.is_some()) { ICON_COLUMN + ICON_GAP } else { 0.0 };
    ROW_INSET + TICK_COLUMN + LABEL_GAP + glyph + widest + LABEL_GUTTER
}

/// The font a row's label is drawn and measured in, so the two cannot disagree.
fn label_font() -> FontId {
    FontId::proportional(LABEL_POINT_SIZE)
}

/// Draws the hairline that opens a section, inset from the popup's edge so it reads as a rule and not
/// as a second frame.
fn separator(ui: &mut Ui, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, SEPARATOR_HEIGHT), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let run = egui::Rangef::new(rect.left() + ROW_INSET, rect.right() - LABEL_GUTTER);
    ui.painter().hline(run, rect.center().y, Stroke::new(1.0, theme::line(ui)));
}

/// Draws one row: its mark in the tick column, its glyph and its label, left-aligned on the shared
/// edge.
fn paint_row(ui: &Ui, rect: Rect, row: &Row, lang: Lang) {
    let painter = ui.painter();
    let ink = if row.enabled { theme::text(ui) } else { theme::text_dim(ui) };
    let column = Rect::from_min_size(
        pos2(rect.left() + ROW_INSET, rect.center().y - TICK_COLUMN * 0.5),
        Vec2::new(TICK_COLUMN, TICK_COLUMN),
    );
    // A switch draws its box on every row of the set, so the column says what pressing does: one of
    // these becomes true, or this one flips. An alternative leaves the column empty until chosen.
    if row.mark.is_switch() {
        let box_rect = Rect::from_center_size(column.center(), Vec2::splat(SWITCH_BOX));
        let stroke = Stroke::new(1.2, if row.mark.is_on() { theme::accent(ui) } else { theme::line(ui) });
        painter.rect_stroke(box_rect, CornerRadius::same(2), stroke, StrokeKind::Inside);
    }
    if row.mark.is_on() {
        let tick_rect = Rect::from_center_size(column.center(), Vec2::splat(TICK_POINT_SIZE));
        icons::draw_icon(ui, icons::actions::CONFIRM, tick_rect, TICK_POINT_SIZE, theme::accent(ui));
    }
    let mut text_x = column.right() + LABEL_GAP;
    if let Some(icon) = row.icon {
        let glyph =
            Rect::from_center_size(pos2(text_x + ICON_POINT_SIZE * 0.5, rect.center().y), Vec2::splat(ICON_POINT_SIZE));
        icons::paint_icon(ui, icon, glyph, ICON_POINT_SIZE, ink);
        text_x = glyph.right() + ICON_GAP;
    }
    painter.text(pos2(text_x, rect.center().y), Align2::LEFT_CENTER, row.label.text(lang), label_font(), ink);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::Message;

    /// Collects the text of every text shape and the rectangle it was drawn in, nested ones too.
    fn drawn(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, String)> {
        use egui::epaint::Shape;
        fn walk(shape: &Shape, out: &mut Vec<(Rect, String)>) {
            match shape {
                Shape::Text(text) => {
                    out.push((Rect::from_min_size(text.pos, text.galley.size()), text.galley.text().to_owned()));
                }
                Shape::Vec(shapes) => {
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

    #[test]
    fn a_mark_never_moves_a_label_and_the_rows_answer_the_one_pressed() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        let rows = [
            Row::new(Message::ToolShelf).marked(Mark::Chosen(true)),
            Row::new(Message::ToolPost).marked(Mark::Chosen(false)),
            Row::new(Message::FillSpreadEven).marked(Mark::Switch(true)),
        ];
        let mut chosen = None;
        let output = ctx.run_ui(Default::default(), |ui| {
            chosen = show(ui, 178.0, &rows);
        });
        let texts = drawn(&output.shapes);
        output.drop_without_applying_deltas();
        assert_eq!(chosen, None, "a frame with no pointer chooses nothing");
        let at = |message: Message| {
            texts
                .iter()
                .find(|(_, text)| *text == message.text(crate::Lang::En))
                .map(|(rect, _)| rect.left())
                .expect("the row is drawn")
        };
        assert!((at(Message::ToolShelf) - at(Message::ToolPost)).abs() < 0.5, "a tick never moves a label");
        let shared = at(Message::ToolShelf).min(at(Message::FillSpreadEven));
        assert!(
            (shared - (ROW_INSET + TICK_COLUMN + LABEL_GAP)).abs() < 1.0,
            "the labels stand after the tick column: {shared}"
        );
    }

    #[test]
    fn a_glyph_stands_between_the_tick_and_the_words_and_widens_the_list() {
        // U155: the shading list names each style with the glyph the cluster's cell wears, so the
        // column stands between the mark and the words and the list asks for the room it takes.
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        let plain = [Row::new(Message::ShadingShaded)];
        let glyphed = [Row::new(Message::ShadingShaded).with_icon(icons::view::SHADED)];
        let (mut bare, mut wide) = (0.0, 0.0);
        ctx.run_ui(Default::default(), |ui| {
            bare = natural_width(ui, &plain);
            wide = natural_width(ui, &glyphed);
        })
        .drop_without_applying_deltas();
        assert!(wide > bare, "a glyph's column is part of the width the list asks for: {bare} / {wide}");
        let mut labels = Vec::new();
        let output = ctx.run_ui(Default::default(), |ui| {
            show(ui, wide, &glyphed);
        });
        for clipped in &output.shapes {
            if let egui::epaint::Shape::Text(text) = &clipped.shape {
                labels.push(Rect::from_min_size(text.pos, text.galley.size()).left());
            }
        }
        output.drop_without_applying_deltas();
        assert_eq!(labels.len(), 1, "the row prints its words once");
        assert!(
            labels[0] >= ROW_INSET + TICK_COLUMN + ICON_COLUMN,
            "the words stand after the glyph's column: {}",
            labels[0]
        );
    }

    #[test]
    fn the_width_of_a_list_is_its_widest_label_in_either_language() {
        let rows = [Row::new(Message::ShadingShaded), Row::new(Message::ShadingHiddenEdges)];
        let mut widths = Vec::new();
        for lang in crate::Lang::ALL {
            let ctx = egui::Context::default();
            crate::theme::install(&ctx);
            crate::set_language(&ctx, lang);
            ctx.run_ui(Default::default(), |ui| {
                widths.push(natural_width(ui, &rows));
            })
            .drop_without_applying_deltas();
        }
        assert!(widths.iter().all(|width| *width > 0.0), "a list is wider than its columns: {widths:?}");
        assert!(widths[0] != widths[1], "the two languages measure their own labels: {widths:?}");
    }
    /// The filled rectangles a frame painted, nested inside groups too.
    fn painted_fills(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, Color32)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(Rect, Color32)>) {
            match shape {
                egui::Shape::Rect(rect) => out.push((rect.rect, rect.fill)),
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
            if clipped.clip_rect.is_positive() {
                walk(&clipped.shape, &mut out);
            }
        }
        out
    }

    #[test]
    fn the_row_under_the_pointer_takes_the_menu_hover_in_every_theme_and_language() {
        // X179: a pointer over an enabled row paints the menu hover fill over that whole row, in
        // every preset and both variants; a refused row keeps the quiet surface and its reason.
        let mut refused = Row::new(Message::ToolPost);
        refused.enabled = false;
        refused.reason = Some(Message::ToolPost);
        let rows = [Row::new(Message::ToolShelf), refused, Row::new(Message::FillSpreadEven)];
        let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(400.0, 300.0));
        for preset in crate::theme::ThemePreset::ALL {
            for dark in [true, false] {
                for lang in crate::Lang::ALL {
                    let ctx = egui::Context::default();
                    let preference = if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light };
                    crate::theme::install_with(&ctx, preference, preset, None);
                    crate::set_language(&ctx, lang);
                    let mut expected = Color32::TRANSPARENT;
                    ctx.run_ui(Default::default(), |ui| expected = theme::menu_hover(ui))
                        .drop_without_applying_deltas();
                    let expected = expected.to_srgba_unmultiplied();
                    let no_pointer =
                        ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                            let _ = show(ui, 178.0, &rows);
                        });
                    let texts = drawn(&no_pointer.shapes);
                    no_pointer.drop_without_applying_deltas();
                    let row_of = |message: Message| {
                        texts
                            .iter()
                            .find(|(_, text)| *text == message.text(lang))
                            .map(|(rect, _)| *rect)
                            .expect("the row is drawn")
                    };
                    for message in [Message::ToolShelf, Message::ToolPost, Message::FillSpreadEven] {
                        let target = row_of(message).center();
                        let output = ctx.run_ui(
                            egui::RawInput {
                                screen_rect: Some(screen),
                                events: vec![egui::Event::PointerMoved(target)],
                                ..Default::default()
                            },
                            |ui| {
                                let _ = show(ui, 178.0, &rows);
                            },
                        );
                        let fills = painted_fills(&output.shapes);
                        output.drop_without_applying_deltas();
                        let hover = fills.iter().find(|(rect, fill)| {
                            rect.contains(target)
                                && rect.width() == 178.0
                                && rect.height() == ROW_HEIGHT
                                && fill.to_srgba_unmultiplied()[..3] == expected[..3]
                        });
                        if message == Message::ToolPost {
                            assert!(
                                hover.is_none(),
                                "{preset:?} {dark} {lang:?}: a refused row shows a press hover: {fills:?}"
                            );
                        } else {
                            assert!(
                                hover.is_some(),
                                "{preset:?} {dark} {lang:?}: the row under the pointer at {target:?} has no menu hover: {fills:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}
