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

use egui::Ui;
use engine::Session;
use model::{Connection, Id, Joint};
use text::{Lang, Message};
use units::Length;

use crate::command::{dispatch, json};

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
}

/// One edit the list wants after the immutable borrow of the session ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JointAction {
    /// Turn the contact-patch measurement on or off.
    Patch { connection: Id, patch: bool },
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
    catalogue.fastener_positions(connection.fastener(), thickness, run).map(|positions| positions.len())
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
pub(crate) fn show(ui: &mut Ui, lang: Lang, rows: &[Row], actions: &mut Vec<JointAction>) {
    for row in rows {
        ui.horizontal(|ui| {
            ui.label(Message::JointWith.with(lang, [row.record.clone(), row.panels.clone()]));
            if let Some(count) = row.count {
                let counted =
                    Message::counted(count, Message::JointPieceOne, Message::JointPieceFew, Message::JointPieceMany);
                ui.label(counted.text(lang));
            } else if row.empty_patch {
                ui.label(Message::JointNoRun.text(lang));
            }
        });
        ui.horizontal(|ui| {
            let mut patch = row.patch;
            let response =
                ui.add_enabled(row.may_patch, egui::Checkbox::new(&mut patch, Message::JointPatchField.text(lang)));
            if response.changed() && patch != row.patch {
                actions.push(JointAction::Patch { connection: row.connection, patch });
            }
            if ui.button(Message::JointRemove.text(lang)).clicked() {
                actions.push(JointAction::Remove { connection: row.connection });
            }
        });
    }
}

/// Runs one edit of the list.
pub(crate) fn run(session: &mut Session, action: &JointAction) -> Result<(), String> {
    match action {
        JointAction::Patch { connection, patch } => {
            let params = engine::ConnectionPatchSet { connection: *connection, patch: *patch };
            dispatch(session, engine::CONNECTION_PATCH_SET_ID, &json(&params)?)?;
        }
        JointAction::Remove { connection } => {
            let params = engine::ConnectionRemove { connection: *connection };
            dispatch(session, engine::CONNECTION_REMOVE_ID, &json(&params)?)?;
        }
    }
    Ok(())
}

/// The stretch a run covers, as the card prints it in millimetres, for a test and for a future field.
#[allow(dead_code)]
pub(crate) fn stretch(session: &Session, connection: &Connection, host: Joint) -> Option<Length> {
    let (low, high) = session.project().connection_interval(connection, host)?;
    high.checked_sub(low)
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
