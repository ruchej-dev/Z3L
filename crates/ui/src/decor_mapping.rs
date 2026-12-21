//! The picture placement section of a panel and an object card (Y17).
//!
//! A panel or an object places its material's picture with one [`DecorMapping`]: a tile width of
//! board per picture width, an offset on the node's own axes and a quarter turn added to the
//! record's own (ADR 0252, Y15). Both cards draw this one section beside the render material slot,
//! so the two cannot offer different numbers or dispatch different commands, and neither draws a
//! row when the node's material record names no picture.
//!
//! The record's numbers stand in the fields while the node carries no mapping, marked by one quiet
//! sentence; the clear row returns to them in one command. Every field is the shared scrub field
//! and every settled change is `node.decor.set` through the field's own edit scope, so one drag is
//! one undo entry.

use core::ops::RangeInclusive;

use egui::{Button, RichText, Ui};
use engine::node_cmds::NODE_DECOR_SET_ID;
use engine::{EditScope, NodeDecorSet, Session};
use materials::Decor;
use model::{DecorMapping, Id, MAX_DECOR_EXTENT, Turns};
use text::Message;

use crate::command::json;
use crate::form::labeled;
use crate::material_slot;
use crate::scrub::{self, Scrub};
use crate::theme;

/// Largest scale or offset a field may name, in millimetres: the document's own decor ceiling.
const MAX_EXTENT_MM: f64 = MAX_DECOR_EXTENT.micrometres() as f64 / 1_000.0;

/// Smallest scale a field may set, in millimetres: a picture narrower than a tenth of a millimetre
/// of board has no readable grain and would divide the coordinate by almost nothing.
const MIN_SCALE_MM: f64 = 0.1;

/// One settled change the section asks its card to dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DecorEdit {
    /// Store the node's placement; the scope makes a drag one undo entry.
    Set {
        /// The mapping the fields built.
        mapping: DecorMapping,
        /// The field's edit scope, while a drag or a typing run is in flight.
        scope: Option<EditScope>,
    },
    /// Clear the node's mapping so the record's numbers apply again.
    Clear,
}

/// What one frame of the section produced: an edit to dispatch, an abandoned edit, or a refusal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DecorOutcome {
    /// The change a card dispatches through [`run`]; `None` when nothing was edited.
    pub edit: Option<DecorEdit>,
    /// An edit Escape abandoned: the card cancels this scope's preview.
    pub cancelled: Option<EditScope>,
    /// Why a field or the mapping build refused the numbers, for the card's error line.
    pub error: Option<String>,
}

/// Draws the node's picture placement section when its material record names a picture.
///
/// `mapping` is the node's own value and `fresh` is the frame's edit token. Nothing is drawn and no
/// edit is returned when the node names no render material, the library lost that record, or the
/// record's base carries no decor picture.
pub(crate) fn section(
    ui: &mut Ui,
    session: &Session,
    node: Id,
    mapping: Option<DecorMapping>,
    fresh: EditScope,
) -> DecorOutcome {
    let lang = crate::language(ui.ctx());
    let Some(reference) = session.project().node_render_material(node) else {
        return DecorOutcome::default();
    };
    let Some(decor) = material_slot::record_of(session.materials(), reference)
        .and_then(|record| record.base())
        .and_then(materials::Base::decor)
    else {
        return DecorOutcome::default();
    };
    // Picture placement is a secondary mapping under the material and surface rows: it opens only
    // when the maker presses its header, so the material family stays quiet (U223).
    crate::section::section(ui, "decor.mapping", Message::SectionDecorMapping.text(lang), false, |ui| {
        body(ui, mapping, fresh, decor, lang)
    })
    .unwrap_or_default()
}

fn body(
    ui: &mut Ui,
    mapping: Option<DecorMapping>,
    fresh: EditScope,
    decor: &materials::Decor,
    lang: crate::Lang,
) -> DecorOutcome {
    let mut outcome = DecorOutcome::default();
    if mapping.is_none() {
        ui.label(RichText::new(Message::DecorFromRecord.text(lang)).small().color(theme::text_dim(ui)));
    }
    let (mut scale, offset, mut turns) = values(mapping, decor);
    let mut offset_x = offset[0];
    let mut offset_y = offset[1];
    let mut quarter = turns != Turns::ALONG;
    let mut commit = false;
    let mut scope = None;
    for row in [
        length_row(ui, Message::MaterialCovers, &mut scale, MIN_SCALE_MM..=MAX_EXTENT_MM, fresh),
        length_row(ui, Message::MaterialOffsetX, &mut offset_x, -MAX_EXTENT_MM..=MAX_EXTENT_MM, fresh),
        length_row(ui, Message::MaterialOffsetY, &mut offset_y, -MAX_EXTENT_MM..=MAX_EXTENT_MM, fresh),
    ] {
        if let Some(cancelled) = row.cancelled {
            outcome.cancelled = Some(cancelled);
        }
        if let Some(message) = row.error {
            outcome.error = Some(message.text(lang).to_owned());
        }
        if row.commit {
            commit = true;
            scope = scope.or(row.scope);
        }
    }
    ui.horizontal(|ui| {
        let response = ui
            .checkbox(&mut quarter, Message::DecorQuarterTurn.text(lang))
            .on_hover_text(Message::DecorQuarterTurnHint.text(lang));
        if response.changed() {
            turns = if quarter { Turns::ACROSS } else { Turns::ALONG };
            commit = true;
        }
    });
    ui.horizontal(|ui| {
        let button = ui.add_enabled(mapping.is_some(), Button::new(Message::Clear.text(lang)));
        let response = if mapping.is_some() {
            button.on_hover_text(Message::DecorClearHint.text(lang))
        } else {
            button.on_disabled_hover_text(Message::DecorFromRecord.text(lang))
        };
        if response.clicked() {
            outcome.edit = Some(DecorEdit::Clear);
        }
    });
    if commit && outcome.edit.is_none() {
        match (scrub::millimetres(scale), scrub::millimetres(offset_x), scrub::millimetres(offset_y)) {
            (Some(scale), Some(x), Some(y)) => match DecorMapping::new(scale, [x, y], turns) {
                Ok(built) if Some(built) != mapping => {
                    outcome.edit = Some(DecorEdit::Set { mapping: built, scope });
                }
                Ok(_) => {}
                Err(error) => outcome.error = Some(error.to_string()),
            },
            _ => outcome.error = Some(Message::LengthErrorOutOfRange.text(lang).to_owned()),
        }
    }
    outcome
}

/// The numbers the fields start from, in millimetres: the node's mapping, else the record's own.
fn values(mapping: Option<DecorMapping>, decor: &Decor) -> (f64, [f64; 2], Turns) {
    let scale = mapping.map_or_else(|| decor.width(), DecorMapping::scale).millimetres_f64();
    let offset = mapping.map_or_else(|| decor.offset(), DecorMapping::offset);
    let turns = mapping.map_or(Turns::ALONG, DecorMapping::turns);
    (scale, [offset[0].millimetres_f64(), offset[1].millimetres_f64()], turns)
}

/// One field's report for the frame.
#[derive(Default)]
struct RowOutcome {
    commit: bool,
    scope: Option<EditScope>,
    cancelled: Option<EditScope>,
    error: Option<Message>,
}

/// One labeled millimetre field of the section, in the shared inspector column.
fn length_row(
    ui: &mut Ui,
    label: Message,
    value: &mut f64,
    range: RangeInclusive<f64>,
    fresh: EditScope,
) -> RowOutcome {
    let lang = crate::language(ui.ctx());
    let mut row = RowOutcome::default();
    labeled(ui, label.text(lang), |ui| {
        let outcome = Scrub::new(value)
            .speed(1.0)
            .range(range)
            .decimals(3)
            .unit("mm")
            .parse(scrub::parse_millimetres)
            .edit(fresh)
            .show(ui);
        row.commit = outcome.commit;
        row.scope = outcome.scope;
        row.cancelled = outcome.cancelled;
        row.error = outcome.error;
    });
    row
}

/// Dispatches one edit of the section as `node.decor.set`, in the field's scope when one is open.
pub(crate) fn run(session: &mut Session, node: Id, edit: DecorEdit) -> Result<(), String> {
    let (mapping, scope) = match edit {
        DecorEdit::Set { mapping, scope } => (Some(mapping), scope),
        DecorEdit::Clear => (None, None),
    };
    let params = json(&NodeDecorSet { node, mapping }).map_err(|error| error.to_string())?;
    match scope {
        Some(scope) => {
            session.dispatch_in(scope, NODE_DECOR_SET_ID, &params).map(|_| ()).map_err(|error| error.to_string())
        }
        None => session.dispatch(NODE_DECOR_SET_ID, &params).map(|_| ()).map_err(|error| error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    use engine::NodeMaterialSet;
    use engine::node_cmds::NODE_MATERIAL_SET_ID;
    use materials::{Base, Catalog, DecorProjection, Library, Material, MaterialId};
    use model::MaterialRef;

    use crate::command::json;

    const PICTURE_MM: i64 = 600;

    fn mm(value: i64) -> units::Length {
        units::Length::from_millimetres(value).expect("whole millimetres")
    }

    fn record_with_picture() -> Material {
        let decor = Decor::mapped(
            "textures/oak.png",
            mm(PICTURE_MM),
            mm(PICTURE_MM),
            [mm(-40), mm(15)],
            materials::Turns::ALONG,
            DecorProjection::Planar,
        )
        .expect("a decor");
        let base = Base::new([0.6, 0.45, 0.25], Some(decor), 0.7, 0.0, 1.5, 0.0, [0.0; 3]).expect("a base");
        Material::of_base(MaterialId::new(1).expect("id"), "Oak", base).expect("a record")
    }

    fn record_without_picture() -> Material {
        let base = Base::matte([0.5, 0.5, 0.5]).expect("a flat base");
        Material::of_base(MaterialId::new(2).expect("id"), "Lacquer", base).expect("a record")
    }

    /// The sample project with the decorated board worn by the sample panel (id 2).
    fn session_with_board() -> Session {
        let library = Library::new([record_with_picture(), record_without_picture()]).expect("a library");
        let mut session = Session::new(testkit::sample_project()).with_materials(Catalog::from(library));
        set_material(&mut session, Id::new(2).expect("panel id"), 1);
        session.mark_saved();
        session
    }

    fn set_material(session: &mut Session, node: Id, id: u32) {
        let params = json(&NodeMaterialSet { node, material: MaterialRef::new(id), finish: None }).expect("parameters");
        session.dispatch(NODE_MATERIAL_SET_ID, &params).expect("assign the material");
    }

    /// The section's node mapping for the test node (the sample panel).
    fn mapping_of(session: &Session, node: Id) -> Option<DecorMapping> {
        session.project().panel(node).and_then(|panel| panel.decor())
    }

    /// Opens the folded `Picture placement` section once in `context`, so the test reads its body.
    fn open_section(context: &egui::Context, session: &mut Session, node: Id) {
        let fresh = session.edit_scope();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 400.0));
        let _ = crate::section::opening::card(context, screen, |ui| {
            ui.set_max_width(300.0);
            let _ = section(ui, session, node, None, fresh);
        });
    }

    struct Drawn {
        outcome: DecorOutcome,
        output: egui::FullOutput,
        texts: Vec<String>,
    }

    /// One frame of the section for `node` in a fixed 320 × 400 column; `fresh` is minted by the
    /// caller so a drag or typing run can share one scope.
    fn frame(
        context: &egui::Context,
        session: &Session,
        node: Id,
        mapping: Option<DecorMapping>,
        fresh: EditScope,
        events: Vec<egui::Event>,
    ) -> Drawn {
        let mut outcome = DecorOutcome::default();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 400.0))),
                events,
                ..Default::default()
            },
            |ui| {
                ui.set_max_width(300.0);
                outcome = section(ui, session, node, mapping, fresh);
            },
        );
        output.textures_delta.clear();
        let mut texts = Vec::new();
        fn walk(shape: &egui::epaint::Shape, texts: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Text(text) => texts.push(text.galley.text().to_owned()),
                egui::epaint::Shape::Vec(shapes) => {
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
        Drawn { outcome, output, texts }
    }

    fn context() -> egui::Context {
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        context
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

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

    #[test]
    fn a_node_with_no_mapping_shows_the_records_numbers_and_clear_returns_to_them() {
        let mut session = session_with_board();
        let panel = Id::new(2).expect("panel id");
        let context = context();
        open_section(&context, &mut session, panel);
        let fresh = session.edit_scope();
        let drawn = frame(&context, &session, panel, None, fresh, Vec::new());
        assert!(drawn.outcome.edit.is_none(), "drawing writes nothing");
        for word in ["Picture placement", "The material record's numbers", "Clear"] {
            assert!(drawn.texts.iter().any(|text| text == word), "`{word}` is drawn: {:?}", drawn.texts);
        }
        assert!(drawn.texts.iter().any(|text| text.contains("600")), "the record's tile width: {:?}", drawn.texts);
        assert!(drawn.texts.iter().any(|text| text.contains("-40")), "the record's X offset: {:?}", drawn.texts);
        assert!(drawn.texts.iter().any(|text| text.contains("15")), "the record's Y offset: {:?}", drawn.texts);

        let mapping = DecorMapping::new(mm(300), [mm(-10), mm(5)], Turns::ACROSS).expect("a mapping");
        let drawn = frame(&context, &session, panel, Some(mapping), fresh, Vec::new());
        assert!(
            !drawn.texts.iter().any(|text| text == "The material record's numbers"),
            "a stored mapping is not the record's: {:?}",
            drawn.texts
        );
        assert_eq!(drawn.outcome.edit, None);
        let clear =
            role_center(&drawn.output, egui::accesskit::Role::Button, "Clear").expect("the clear row draws a button");
        let clicked = frame(
            &context,
            &session,
            panel,
            Some(mapping),
            fresh,
            vec![
                egui::Event::PointerMoved(clear),
                egui::Event::PointerButton {
                    pos: clear,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: clear,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(clicked.outcome.edit, Some(DecorEdit::Clear), "the clear row asks to clear the mapping");
    }

    #[test]
    fn a_record_that_names_no_picture_draws_no_section() {
        let library = Library::new([record_without_picture()]).expect("a library");
        let mut session = Session::new(testkit::sample_project()).with_materials(Catalog::from(library));
        let panel = Id::new(2).expect("panel id");
        set_material(&mut session, panel, 2);
        let context = context();
        let fresh = session.edit_scope();
        let drawn = frame(&context, &session, panel, None, fresh, Vec::new());
        assert!(drawn.outcome.edit.is_none(), "no section, no edit");
        for word in ["Picture placement", "Tile width", "Offset X", "Offset Y", "Quarter turn", "Clear"] {
            assert!(!drawn.texts.iter().any(|text| text == word), "`{word}` is not drawn: {:?}", drawn.texts);
        }
    }

    #[test]
    fn the_quarter_turn_switch_dispatches_a_mapping_in_one_undo_entry() {
        let mut session = session_with_board();
        let panel = Id::new(2).expect("panel id");
        let context = context();
        open_section(&context, &mut session, panel);
        let fresh = session.edit_scope();
        let drawn = frame(&context, &session, panel, None, fresh, Vec::new());
        let at = role_center(&drawn.output, egui::accesskit::Role::CheckBox, "Quarter turn")
            .expect("the quarter-turn switch draws");
        let clicked = frame(
            &context,
            &session,
            panel,
            None,
            fresh,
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
        let edit = clicked.outcome.edit.expect("the switch asks for the mapping");
        let before = session.project().revision();
        run(&mut session, panel, edit).expect("dispatch the quarter turn");
        let stored = mapping_of(&session, panel).expect("a mapping");
        assert_eq!(stored.scale(), mm(PICTURE_MM), "the record's tile width stands");
        assert_eq!(stored.offset(), [mm(-40), mm(15)], "the record's offset stands");
        assert_eq!(stored.turns(), Turns::ACROSS, "the switch adds one quarter turn");
        assert_eq!(session.project().revision().get(), before.get() + 1, "one revision");
        session.undo().expect("one undo");
        assert_eq!(mapping_of(&session, panel), None, "the mapping goes back");
    }

    #[test]
    fn a_typed_number_commits_as_one_settled_edit_and_one_undo_entry() {
        let mut session = session_with_board();
        let panel = Id::new(2).expect("panel id");
        let context = context();
        open_section(&context, &mut session, panel);
        let fresh = session.edit_scope();
        // Click the tile-width field (the record's 600 mm number) and type 250; the text waits for
        // Enter.
        let drawn = frame(&context, &session, panel, None, fresh, Vec::new());
        let at = drawn
            .output
            .platform_output
            .accesskit_update
            .as_ref()
            .and_then(|update| {
                update.nodes.iter().find_map(|(_, node)| {
                    if node.role() != egui::accesskit::Role::SpinButton {
                        return None;
                    }
                    if (node.numeric_value()? - 600.0).abs() > 1.0e-6 {
                        return None;
                    }
                    let bounds = node.bounds()?;
                    Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
                })
            })
            .expect("the tile-width field shows the record's 600 mm");
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = frame(&context, &session, panel, None, fresh, vec![egui::Event::PointerMoved(at)]);
        let _ = frame(&context, &session, panel, None, fresh, vec![button(true)]);
        let _ = frame(&context, &session, panel, None, fresh, vec![button(false)]);
        let typed = frame(&context, &session, panel, None, fresh, vec![egui::Event::Text("250".to_owned())]);
        assert!(typed.outcome.edit.is_none(), "typing must not dispatch before the edit ends");
        let entered = frame(&context, &session, panel, None, fresh, vec![key(egui::Key::Enter)]);
        let edit = entered.outcome.edit.expect("Enter commits the typed tile width");
        let DecorEdit::Set { mapping, .. } = edit else { panic!("expected a mapping, got {edit:?}") };
        assert_eq!(mapping.scale(), mm(250), "the typed number is the scale");
        assert_eq!(mapping.offset(), [mm(-40), mm(15)], "the record's offsets stand");
        let before = session.project().revision();
        run(&mut session, panel, edit).expect("dispatch the typed mapping");
        assert_eq!(mapping_of(&session, panel), Some(mapping));
        assert_eq!(session.project().revision().get(), before.get() + 1, "one revision");
        session.undo().expect("one undo");
        assert_eq!(mapping_of(&session, panel), None);
    }

    #[test]
    fn two_commits_of_one_drag_share_one_undo_entry() {
        let mut session = session_with_board();
        let panel = Id::new(2).expect("panel id");
        let scope = session.edit_scope();
        let first = DecorMapping::new(mm(250), [mm(-40), mm(15)], Turns::ALONG).expect("a mapping");
        let second = DecorMapping::new(mm(240), [mm(-40), mm(15)], Turns::ALONG).expect("a mapping");
        run(&mut session, panel, DecorEdit::Set { mapping: first, scope: Some(scope) }).expect("first frame");
        run(&mut session, panel, DecorEdit::Set { mapping: second, scope: Some(scope) }).expect("second frame");
        assert_eq!(mapping_of(&session, panel), Some(second), "the document follows the drag");
        session.undo().expect("one undo takes the drag back");
        assert_eq!(mapping_of(&session, panel), None, "the mapping is gone in one step");
        assert!(session.project().panel(panel).is_some(), "and the board stays");
    }

    #[test]
    fn the_section_reads_in_both_languages_without_cutting_its_labels() {
        let mut session = session_with_board();
        let panel = Id::new(2).expect("panel id");
        let fresh = session.edit_scope();
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::Ru);
        open_section(&context, &mut session, panel);
        let drawn = frame(&context, &session, panel, None, fresh, Vec::new());
        for word in [
            "Раскладка рисунка",
            "Числа из записи материала",
            "Ширина плитки",
            "Смещение X",
            "Смещение Y",
            "Поворот на 90°",
            "Очистить",
        ] {
            assert!(drawn.texts.iter().any(|text| text == word), "`{word}` is drawn whole: {:?}", drawn.texts);
        }
    }
}
