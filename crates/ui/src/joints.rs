//! The panel card's list of the joints that name this board.
//!
//! A joint is a record of the document and not a node, so the tree cannot show it and a click cannot
//! select it. What a person sees is the board it drills: the card of a panel lists the joints that
//! name it, each with the record it is bought as, the panels it joins, the count its rule derives and
//! the contact-patch switch — K3's «Крепёж панелей» tab, which is the one place a workshop reads the
//! fasteners of a board (`docs/domain/fasteners.md` §5, K13).
//!
//! The list reads and never edits a line: a joint's run is derived from its record's rule and the
//! panel's own frame, so the card offers the record's own fields and the way out of it, and the
//! derivation stays the one writer of the holes (ADR 0150).

use catalog::RuleFamily;
use egui::{ComboBox, RichText, Ui};
use engine::Session;
use model::{Connection, Id, Joint, RuleName};
use text::{Lang, Message};
use units::Length;

use crate::command::{dispatch, json};
use crate::theme;

/// One line of the list: what the card prints for one joint, and what it can change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    /// The joint the row belongs to.
    pub(crate) connection: Id,
    /// The record it is bought as, named.
    pub(crate) record: String,
    /// The boards it joins, in the words the card prints.
    pub(crate) panels: String,
    /// How many fasteners its run places on this board, or `None` when the run is not on this board
    /// or places nothing.
    pub(crate) count: Option<usize>,
    /// Whether this board carries the run, which is the end a person edits.
    pub(crate) host: bool,
    /// Whether the run is measured over the contact patch.
    pub(crate) patch: bool,
    /// Whether the joint may measure a patch at all: it needs a second board to measure against.
    pub(crate) may_patch: bool,
    /// Whether the patch it measures meets nothing, so the run places no fastener.
    pub(crate) empty_patch: bool,
    /// The stretch of the host's end the run may use, when this board carries the run.
    pub(crate) stretch: Option<Length>,
    /// The rule the joint is laid by; `None` is the record's own.
    pub(crate) rule: Option<String>,
    /// The rules the directory can lay this record by, in name order.
    pub(crate) rules: Vec<String>,
    /// Why no fastener body is drawn for this record, when it has no model file.
    pub(crate) model_note: Option<String>,
}

/// One edit the list wants after the immutable borrow of the session ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum JointAction {
    /// Turn the contact-patch measurement on or off.
    Patch { connection: Id, patch: bool },
    /// Lay the joint by one of the directory's rules, or back by its record's own.
    Rule { connection: Id, rule: Option<String> },
    /// Remove the joint.
    Remove { connection: Id },
}

/// The joints that name `panel`, in the order the document holds them.
pub(crate) fn rows(session: &Session, panel: Id, lang: Lang) -> Vec<Row> {
    let project = session.project();
    let catalogue = session.catalogue();
    project
        .connections_of(panel)
        .map(|connection| {
            let record = catalogue.item(connection.fastener()).map_or_else(
                || Message::JointFastenerMissing.with(lang, [connection.fastener().to_string()]),
                |item| item.name().to_owned(),
            );
            let names: Vec<String> = connection
                .joints()
                .iter()
                .filter(|joint| joint.panel() != panel)
                .map(|joint| node_name(project, joint.panel()))
                .collect();
            let panels = match names.as_slice() {
                [] => Message::JointAlone.text(lang).to_owned(),
                [one] => Message::JointAcross.with(lang, [one.clone()]),
                [one, ..] => Message::JointAcross.with(lang, [one.clone()]),
            };
            let host = connection.hosts().find(|joint| joint.panel() == panel);
            let stretch = host
                .and_then(|joint| project.connection_interval(connection, joint))
                .and_then(|(low, high)| high.checked_sub(low));
            let count = host.and_then(|joint| run_count(session, connection, joint));
            let empty_patch = host.is_some() && connection.considers_patch() && count.is_none();
            Row {
                connection: connection.id(),
                record,
                panels,
                count,
                host: host.is_some(),
                patch: connection.considers_patch(),
                may_patch: connection.joints().len() > 1,
                empty_patch,
                stretch,
                rule: connection.rule().map(|rule| rule.as_str().to_owned()),
                rules: catalogue.rules_for(RuleFamily::Fastener, connection.fastener()),
                model_note: crate::machining::fasten::model_note(session, connection.fastener(), lang),
            }
        })
        .collect()
}

/// How many fasteners the joint's run places on the host panel, or `None` when it places nothing.
///
/// The count is the rule's own answer over the stretch the run covers, and the stretch is the
/// document's: the whole end, or the contact patch the joint shares with the panel it names
/// ([`model::Project::connection_interval`]). A run with no rule, no cell for the board's thickness or
/// no stretch places nothing and says so instead of printing a number nobody derived.
fn run_count(session: &Session, connection: &Connection, host: Joint) -> Option<usize> {
    let project = session.project();
    let catalogue = session.catalogue();
    let panel = project.panel(host.panel())?;
    let thickness = panel
        .material()
        .and_then(|material| catalogue.board(material))
        .map_or_else(|| panel.last_known_thickness(), |board| board.thickness);
    let (low, high) = project.connection_interval(connection, host)?;
    let available = high.checked_sub(low)?;
    let (start, finish) = connection.span().along(available)?;
    let run = finish.checked_sub(start)?;
    // The joint's own rule first, then the record's: the card prints the number the derivation places
    // (ADR 0150), so a rule a person picked is reflected in the count beside it (U159).
    catalogue
        .fastener_positions_by(connection.rule().map(RuleName::as_str), connection.fastener(), thickness, run)
        .map(|positions| positions.len())
}

/// The name the card prints for a node, with a sentence for one the document lost.
fn node_name(project: &model::Project, id: Id) -> String {
    project
        .node(id)
        .map_or_else(|| Message::JointFastenerMissing.with(Lang::En, [id.to_string()]), |node| node.name().to_owned())
}

/// Draws the list and reports what the person asked for.
///
/// An empty list draws nothing: a panel no joint names says nothing about joints, which is what keeps
/// a board with no hardware from carrying a section about it.
///
/// Each row is two lines: the joint and the count its rule derives, then the record's fields a person
/// edits here — the rule it is laid by, the contact patch and the removal. The first line is the row's
/// handle: a click names the joint, so the card shows the one a person meant rather than the panel's
/// four (U159). Returns the joint a click selected, if any.
pub(crate) fn show(
    ui: &mut Ui,
    lang: Lang,
    rows: &[Row],
    selected: Option<Id>,
    actions: &mut Vec<JointAction>,
) -> Option<Id> {
    let mut named = None;
    for row in rows {
        let mut patch = row.patch;
        // The title carries the whole record on hover and truncates inside the column; the count
        // sits under it instead of pushing the row past the narrowest inspector (U264).
        let title = Message::JointWith.with(lang, [row.record.clone(), row.panels.clone()]);
        let response = ui.add(
            egui::Button::new(RichText::new(title.clone()))
                .selected(selected == Some(row.connection))
                .truncate()
                .min_size(egui::vec2(ui.available_width().max(120.0), 24.0)),
        );
        let response = response.on_hover_text(title);
        if response.clicked() {
            named = Some(row.connection);
        }
        if let Some(count) = row.count {
            let counted =
                Message::counted(count, Message::JointPieceOne, Message::JointPieceFew, Message::JointPieceMany);
            ui.label(RichText::new(counted.text(lang)).small().color(theme::text_dim(ui)));
        } else if row.empty_patch {
            ui.label(RichText::new(Message::JointNoRun.text(lang)).small().color(theme::text_dim(ui)));
        }
        if let Some(note) = &row.model_note {
            ui.add(egui::Label::new(RichText::new(note).small().color(theme::warn(ui))).wrap());
        }
        rule_picker(ui, lang, row, actions);
        ui.horizontal_wrapped(|ui| {
            let response =
                ui.add_enabled(row.may_patch, egui::Checkbox::new(&mut patch, Message::JointPatchField.text(lang)));
            let response = if row.may_patch {
                response
            } else {
                response.on_disabled_hover_text(Message::RefusalJointPatch.text(lang))
            };
            if response.changed() && patch != row.patch {
                actions.push(JointAction::Patch { connection: row.connection, patch });
            }
            if ui.button(Message::JointRemove.text(lang)).clicked() {
                actions.push(JointAction::Remove { connection: row.connection });
            }
        });
        // The joint a person named prints the stretch its run may use: the whole end, or the contact
        // patch it shares with the board it joins — the number the derivation places along.
        if selected == Some(row.connection)
            && let Some(stretch) = row.stretch
        {
            ui.label(Message::JointStretch.with(lang, [stretch.millimetres_text()]));
        }
    }
    named
}

/// Draws the row's rule picker: the directory's fastener rules and the record's own.
///
/// The list is what the catalogue's owner chain can answer for the joint's record, so a name a person
/// picks is a rule that really lays this run; the record's own rule is the first entry and the one a
/// joint starts on (§4, ADR 0260).
fn rule_picker(ui: &mut Ui, lang: Lang, row: &Row, actions: &mut Vec<JointAction>) {
    let current = row.rule.clone().unwrap_or_else(|| Message::JointRuleRecord.text(lang).to_owned());
    crate::form::labeled(ui, Message::JointRuleField.text(lang), |ui| {
        ComboBox::from_id_salt(("joint_rule", row.connection.get()))
            .width(ui.available_width().max(80.0))
            .selected_text(current)
            .show_ui(ui, |ui| {
                if ui.selectable_label(row.rule.is_none(), Message::JointRuleRecord.text(lang)).clicked()
                    && row.rule.is_some()
                {
                    actions.push(JointAction::Rule { connection: row.connection, rule: None });
                }
                for name in &row.rules {
                    let lay = row.rule.as_deref() == Some(name.as_str());
                    if ui.selectable_label(lay, name).clicked() && !lay {
                        actions.push(JointAction::Rule { connection: row.connection, rule: Some(name.clone()) });
                    }
                }
            });
    });
}

/// Runs one edit of the list.
pub(crate) fn run(session: &mut Session, action: &JointAction) -> Result<(), String> {
    match action {
        JointAction::Patch { connection, patch } => {
            let params = engine::ConnectionPatchSet { connection: *connection, patch: *patch };
            dispatch(session, engine::CONNECTION_PATCH_SET_ID, &json(&params)?)?;
        }
        JointAction::Rule { connection, rule } => {
            let rule = match rule {
                Some(name) => Some(RuleName::new(name.as_str()).map_err(|error| error.to_string())?),
                None => None,
            };
            let params = engine::ConnectionRuleSet { connection: *connection, rule };
            dispatch(session, engine::CONNECTION_RULE_SET_ID, &json(&params)?)?;
        }
        JointAction::Remove { connection } => {
            let params = engine::ConnectionRemove { connection: *connection };
            dispatch(session, engine::CONNECTION_REMOVE_ID, &json(&params)?)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use model::{ConnectionDraft, EdgeId, EdgeRef, FaceSide, FastenSpan, ItemId, Joint, MachiningAnchor, Placement};
    use testkit::{millimetres, sample_project};

    fn edge(edge: u32) -> MachiningAnchor {
        MachiningAnchor::Edge { edge: EdgeRef::Rect { edge: EdgeId::new(edge).expect("an edge") } }
    }

    /// The fixture's shelf joined to its front, with the run on the shelf's bottom end.
    fn session() -> (Session, Id) {
        let mut project = sample_project();
        let shelf = Id::new(2).expect("the shelf");
        let front = Id::new(4).expect("the front");
        project
            .add_connection(ConnectionDraft {
                fastener: ItemId::new(1, 302).expect("the starter's dowel"),
                joints: vec![
                    Joint::new(shelf, edge(1)),
                    Joint::new(front, MachiningAnchor::Face { side: FaceSide::B }),
                ],
                span: FastenSpan::Cleared {
                    from: model::FastenEnd::Start,
                    inset: millimetres(37),
                    clearance: millimetres(32),
                },
                rule: None,
                plug: model::Plug::Auto,
                patch: false,
            })
            .expect("a joint");
        (Session::with_directory(project, catalog::default_catalogue().expect("the starter package")), shelf)
    }

    #[test]
    fn the_list_names_the_joint_the_record_and_the_count() {
        let (session, shelf) = session();
        let listed = rows(&session, shelf, Lang::En);
        assert_eq!(listed.len(), 1, "the shelf is named by one joint");
        let row = &listed[0];
        assert!(row.host, "the run is on the shelf's end");
        assert!(row.record.contains("Dowel"), "the record is named: {}", row.record);
        assert!(row.panels.contains("Front"), "the other board is named: {}", row.panels);
        assert!(row.count.is_some_and(|count| count > 0), "the rule answers a count: {:?}", row.count);
        assert!(row.may_patch && !row.patch, "two boards, and the patch is off");

        // The board the joint only crosses sees the joint and no run of its own.
        let front = rows(&session, Id::new(4).expect("the front"), Lang::En);
        assert_eq!(front.len(), 1);
        assert!(!front[0].host && front[0].count.is_none(), "a face joint carries no run");
    }

    #[test]
    fn the_patch_switch_and_the_removal_go_through_their_commands() {
        let (mut session, shelf) = session();
        let joint = rows(&session, shelf, Lang::En)[0].connection;
        run(&mut session, &JointAction::Patch { connection: joint, patch: true }).expect("the patch is on");
        assert_eq!(session.project().connection(joint).map(Connection::considers_patch), Some(true));
        run(&mut session, &JointAction::Remove { connection: joint }).expect("the joint is removed");
        assert!(session.project().connection(joint).is_none());
        assert!(rows(&session, shelf, Lang::En).is_empty(), "the list is empty again");
    }

    #[test]
    fn the_rule_picker_writes_the_field_the_count_is_derived_from() {
        // U159: a joint may be laid by a rule of its own, and the count beside the row is the one the
        // derivation places, so a person who picks another pitch sees the number change (ADR 0150).
        let (mut session, shelf) = session();
        let row = rows(&session, shelf, Lang::En).into_iter().next().expect("the row");
        assert!(row.rule.is_none(), "the joint starts on its record's rule");
        assert_eq!(row.rules, vec!["side-panel-pattern".to_owned()], "the directory's fastener rules");
        let count = row.count.expect("the record's row places fasteners");

        run(
            &mut session,
            &JointAction::Rule { connection: row.connection, rule: Some("side-panel-pattern".to_owned()) },
        )
        .expect("a joint laid by the directory's rule");
        let named = rows(&session, shelf, Lang::En).into_iter().next().expect("the row");
        assert_eq!(named.rule.as_deref(), Some("side-panel-pattern"));
        assert_eq!(named.count, Some(count), "naming the record's own rule changes no number");

        // A rule the chain does not answer places nothing, and the row says so rather than printing a
        // count from a table the person did not pick.
        run(
            &mut session,
            &JointAction::Rule { connection: row.connection, rule: Some("nobody-declares-this".to_owned()) },
        )
        .expect("the name is written");
        let unanswered = rows(&session, shelf, Lang::En).into_iter().next().expect("the row");
        assert_eq!(unanswered.count, None, "no table answers, so the row counts nothing");

        run(&mut session, &JointAction::Rule { connection: row.connection, rule: None }).expect("back to the record's");
        let back = rows(&session, shelf, Lang::En).into_iter().next().expect("the row");
        assert!(back.rule.is_none());
        assert_eq!(back.count, Some(count), "and the record's row answers again");
    }

    #[test]
    fn a_click_on_the_row_names_the_joint_it_belongs_to() {
        // A joint is not a node, so nothing can select it: the row is its handle, and a click names
        // the one a person means (U159).
        let (mut session, shelf) = session();
        let joint = rows(&session, shelf, Lang::En)[0].connection;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();

        let (named, actions, output) = frame(&ctx, &mut session, shelf, None, Vec::new());
        assert_eq!(named, None, "a frame that only draws names nothing");
        assert!(actions.is_empty());
        let title = crate::joints::rows(&session, shelf, Lang::En)[0].record.clone();
        let at = node_center(&output, &title).expect("the row publishes the record it is bought as");
        let (named, _, _) = frame(&ctx, &mut session, shelf, None, click_events(at));
        assert_eq!(named, Some(joint), "the row a person clicked is the joint the card names");
    }

    /// One frame of the list on a context a test drives itself, with that frame's events.
    fn frame(
        ctx: &egui::Context,
        session: &mut Session,
        panel: Id,
        selected: Option<Id>,
        events: Vec<egui::Event>,
    ) -> (Option<Id>, Vec<JointAction>, egui::FullOutput) {
        let listed = rows(session, panel, Lang::En);
        let mut actions = Vec::new();
        let mut named = None;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 320.0))),
                events,
                ..Default::default()
            },
            |ui| {
                named = show(ui, Lang::En, &listed, selected, &mut actions);
            },
        );
        output.textures_delta.clear();
        (named, actions, output)
    }

    /// The middle of the first accessibility node whose label carries `name`.
    fn node_center(output: &egui::FullOutput, name: &str) -> Option<egui::Pos2> {
        let update = output.platform_output.accesskit_update.as_ref()?;
        update
            .nodes
            .iter()
            .filter(|(_, node)| node.label().is_some_and(|label| label.contains(name)))
            .filter_map(|(_, node)| node.bounds())
            .map(|bounds| egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
            .next()
    }

    /// The two events one click is: the pointer goes there, then the button goes down and up.
    fn click_events(pos: egui::Pos2) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn a_board_with_no_joint_draws_no_list() {
        let project = sample_project();
        let session = Session::with_directory(project, catalog::default_catalogue().expect("the starter package"));
        assert!(rows(&session, Id::new(2).expect("the shelf"), Lang::Ru).is_empty());
    }

    #[test]
    fn a_joint_that_measures_a_patch_says_when_it_meets_nothing() {
        let (mut session, shelf) = session();
        let joint = rows(&session, shelf, Lang::En)[0].connection;
        // The front stands at the shelf's bottom end in the fixture, so the patch is measured; moving
        // it away leaves the run with nothing to measure and the row says so instead of a number.
        let front = Id::new(4).expect("the front");
        let moved = Placement::new(geom::DVec3::new(0.0, 900.0, 0.0), geom::DQuat::IDENTITY).expect("moved");
        let params = engine::NodePlacementSet { node: front, placement: moved, unmeasured: true };
        dispatch(&mut session, engine::node_cmds::NODE_PLACEMENT_SET_ID, &json(&params).expect("params"))
            .expect("a moved front");
        run(&mut session, &JointAction::Patch { connection: joint, patch: true }).expect("the patch is on");
        let row = rows(&session, shelf, Lang::En).into_iter().next().expect("the row");
        assert!(row.empty_patch, "the run places nothing and the row says so");
        assert_eq!(row.count, None);
    }
}
