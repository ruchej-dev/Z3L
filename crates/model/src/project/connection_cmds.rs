//! Commands and lookups over the document's fastener joints.
//!
//! A connection is authored once and then edited field by field: the record it is bought as, the rule
//! it is laid by, the plug that covers it, and — when a third board joins the crossing — the panels
//! it names. Every one of them is one command with one revision, and removing a joint is a command of
//! its own, because a person can delete the record without touching the panels
//! (`docs/domain/fasteners.md` §5).
//!
//! Nothing here derives a line or a bore. The positions come from the rule the joint names and the
//! bores from the record's own model, which need the catalogue and the panels' world frames; the
//! document only answers *what the joint is*, and the engine answers *what it drills* (ADR 0150).

use std::collections::BTreeMap;

use geom::DVec3;

use crate::project::surface::CONTACT_MM;
use crate::*;

impl Project {
    /// Every joint the document records, in the order it was authored.
    pub fn connections(&self) -> &[Connection] {
        &self.connections
    }

    /// One joint by its stable id.
    pub fn connection(&self, id: Id) -> Option<&Connection> {
        self.connections.iter().find(|connection| connection.id() == id)
    }

    /// The joints a panel takes part in, in the order they were authored.
    ///
    /// A panel's card reads this instead of a stored line: the panel is drilled by joints that name
    /// it, and a joint whose other panel was deleted still names it (§5, §4.5).
    pub fn connections_of(&self, panel: Id) -> impl Iterator<Item = &Connection> + '_ {
        self.connections.iter().filter(move |connection| connection.joins(panel))
    }

    /// Authors a joint and bumps the revision once.
    ///
    /// The panels are not required to be panels when the joint is made: a record is authored from the
    /// surfaces a person picked, and a board that was deleted afterwards keeps the joint and reports
    /// it (`docs/domain/fasteners.md` §5). A joint that names fewer than two surfaces or none of them
    /// an end is refused before anything changes.
    pub fn add_connection(&mut self, draft: ConnectionDraft) -> Result<Id, ProjectError> {
        let next_revision = self.next_revision()?;
        // The joint is checked against the id the allocator is about to hand out, before the counter
        // moves: a refused joint writes neither the record nor the next id (§4.5).
        let connection = Connection::new(self.next_id, draft)?;
        let id = self.allocate_id()?;
        self.connections.push(connection);
        self.revision = next_revision;
        Ok(id)
    }

    /// Turns an authored fastener line into a joint that names the board it stands against.
    ///
    /// A workshop authors hardware on the end it is drilled into — K3's «Крепёж панелей» lists one
    /// line per end and never asks for the board behind it — so naming that board is what turns the
    /// line into the joint the document records. The line's own record, stretch and end travel into
    /// the joint unchanged, the run is measured over the contact patch, and the line is removed in
    /// the same act: one gesture, one revision, one undo entry (`docs/domain/fasteners.md` §5, U159).
    ///
    /// The second board's surface is derived and not asked for: a person picks a board, and the face
    /// its end stands against is the face whose plane the end lies in.
    pub fn join_fastening(&mut self, panel: Id, machining: MachiningId, second: Id) -> Result<Id, ProjectError> {
        let not_a_line = || ProjectError::NotAFastenerLine { panel, machining };
        let host = self.panel(panel).ok_or(ProjectError::PanelNotFound { id: panel })?;
        let record = host.machining_by_id(machining).ok_or(ProjectError::MachiningNotFound { panel, machining })?;
        let fastening = record.fastening().ok_or_else(not_a_line)?;
        let edge = record.anchor().as_edge().ok_or_else(not_a_line)?;
        let side = self.facing_face(panel, edge, second).ok_or(ProjectError::JointFaceNotFound { panel, second })?;
        let draft = ConnectionDraft {
            fastener: fastening.fastener(),
            joints: vec![
                Joint::new(panel, MachiningAnchor::Edge { edge }),
                Joint::new(second, MachiningAnchor::Face { side }),
            ],
            span: fastening.span(),
            rule: None,
            plug: Plug::Auto,
            patch: true,
        };
        // The joint is checked before the line goes: a refused joint leaves the row a person authored
        // exactly where it was.
        draft.check()?;
        let joint = self.add_connection(draft)?;
        self.remove_machining(panel, machining)?;
        Ok(joint)
    }

    /// The face of `second` that turns toward the end of `panel`'s `edge`.
    ///
    /// Face `A` is the plane at `z = thickness` and `B` the plane at `z = 0` in the board's own frame
    /// (ADR 0083), so the face the host's end lies in is the one whose plane is nearer the middle of
    /// that end. `None` when the boards do not meet — a board the end does not touch is not what the
    /// line stands against, and the patch the joint measures would place nothing — and `None` for an
    /// end that is a segment of a contour: the caller refuses rather than naming a surface the
    /// assembly does not have.
    fn facing_face(&self, panel: Id, edge: EdgeRef, second: Id) -> Option<FaceSide> {
        let EdgeRef::Rect { edge } = edge else {
            return None;
        };
        let size = self.panel(panel)?.nominal_size();
        let length = size.length().millimetres_f64();
        let width = size.width().millimetres_f64();
        // The middle of the end in the host's own frame, carried into the world: the odd edges run
        // along X and the even ones along Y, counter-clockwise from the zero corner.
        let middle = match edge.get() {
            1 => DVec3::new(length / 2.0, 0.0, 0.0),
            2 => DVec3::new(length, width / 2.0, 0.0),
            3 => DVec3::new(length / 2.0, width, 0.0),
            4 => DVec3::new(0.0, width / 2.0, 0.0),
            _ => return None,
        };
        let end = self.world_placement(panel)?.transform_point(middle);
        // The end's middle in the other board's own frame: a face holds the end when it is on the
        // board's plane and inside the board's outline, within the document's contact tolerance.
        let inverse = self.world_placement(second)?.inverse().ok()?;
        let local = inverse.transform_point(end);
        let size = self.panel(second)?.nominal_size();
        let inside = local.x >= -CONTACT_MM
            && local.y >= -CONTACT_MM
            && local.x <= size.length().millimetres_f64() + CONTACT_MM
            && local.y <= size.width().millimetres_f64() + CONTACT_MM;
        if !inside {
            return None;
        }
        let thickness = self.panel(second)?.last_known_thickness().millimetres_f64();
        let at_zero = local.z.abs();
        let at_thickness = (local.z - thickness).abs();
        let (side, gap) = if at_thickness < at_zero { (FaceSide::A, at_thickness) } else { (FaceSide::B, at_zero) };
        (gap <= CONTACT_MM).then_some(side)
    }

    /// The boards whose face one end of `panel` stands against, in tree order.
    ///
    /// This is the list the card's picker offers, measured by the same rule the joint is refused by:
    /// a board the end does not touch presents no face, so offering it would be offering a refusal.
    /// The whole document is walked because a joint may name a board outside the host's product; the
    /// stretch the two really share is measured later, by [`Project::connection_interval`].
    pub fn standing_against(&self, panel: Id, edge: EdgeRef) -> Vec<Id> {
        self.query(&NodeQuery::any().with_kind(StructuralKind::Panel))
            .into_iter()
            .filter(|other| *other != panel && self.facing_face(panel, edge, *other).is_some())
            .collect()
    }

    /// Replaces the record a joint is bought as and bumps the revision once.
    pub fn set_connection_fastener(&mut self, id: Id, fastener: ItemId) -> Result<Revision, ProjectError> {
        let next_revision = self.next_revision()?;
        let Some(connection) = self.connection_mut(id) else {
            return Err(ProjectError::ConnectionNotFound { id });
        };
        connection.set_fastener(fastener);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Replaces the panels a joint joins and bumps the revision once.
    pub fn set_connection_joints(&mut self, id: Id, joints: Vec<Joint>) -> Result<Revision, ProjectError> {
        let next_revision = self.next_revision()?;
        let Some(connection) = self.connection_mut(id) else {
            return Err(ProjectError::ConnectionNotFound { id });
        };
        connection.set_joints(joints)?;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Replaces the stretch of a joint's ends the run crosses and bumps the revision once.
    pub fn set_connection_span(&mut self, id: Id, span: FastenSpan) -> Result<Revision, ProjectError> {
        let next_revision = self.next_revision()?;
        let Some(connection) = self.connection_mut(id) else {
            return Err(ProjectError::ConnectionNotFound { id });
        };
        connection.set_span(span);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Replaces the rule a joint is laid by and bumps the revision once.
    ///
    /// `None` puts the joint back on the record's own rule, which is what a one-off edit undoes.
    pub fn set_connection_rule(&mut self, id: Id, rule: Option<RuleName>) -> Result<Revision, ProjectError> {
        let next_revision = self.next_revision()?;
        let Some(connection) = self.connection_mut(id) else {
            return Err(ProjectError::ConnectionNotFound { id });
        };
        connection.set_rule(rule);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Replaces whether a joint's run measures the contact patch and bumps the revision once.
    ///
    /// Asking for the patch needs a second panel to measure it against, so a one-panel joint refuses
    /// the switch rather than deriving nothing for ever (K13, `docs/domain/fasteners.md` §1).
    pub fn set_connection_patch(&mut self, id: Id, patch: bool) -> Result<Revision, ProjectError> {
        let next_revision = self.next_revision()?;
        let Some(connection) = self.connection_mut(id) else {
            return Err(ProjectError::ConnectionNotFound { id });
        };
        connection.set_patch(patch)?;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Replaces what covers a joint's fasteners and bumps the revision once.
    pub fn set_connection_plug(&mut self, id: Id, plug: Plug) -> Result<Revision, ProjectError> {
        let next_revision = self.next_revision()?;
        let Some(connection) = self.connection_mut(id) else {
            return Err(ProjectError::ConnectionNotFound { id });
        };
        connection.set_plug(plug);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Removes a joint and bumps the revision once.
    ///
    /// The panels keep every line they were drilled with: a joint's run is derived, so deleting the
    /// record is how a person takes the fasteners out of a cabinet.
    pub fn remove_connection(&mut self, id: Id) -> Result<Revision, ProjectError> {
        let next_revision = self.next_revision()?;
        let Some(index) = self.connections.iter().position(|connection| connection.id() == id) else {
            return Err(ProjectError::ConnectionNotFound { id });
        };
        self.connections.remove(index);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// The joints of a copied pair, given the map a node copy made.
    ///
    /// A copy of a pair carries its joint and a copy of one panel does not
    /// (`docs/domain/fasteners.md` §5): a joint joins the copy only when **every** panel it names is
    /// inside the copied subtree, because a copy that kept half a joint would share the other
    /// panel's iron.
    pub(crate) fn copy_connections(&self, map: &BTreeMap<Id, Id>) -> Vec<ConnectionDraft> {
        self.connections
            .iter()
            .filter(|connection| connection.joints().iter().all(|joint| map.contains_key(&joint.panel())))
            .map(|connection| ConnectionDraft {
                patch: connection.considers_patch(),
                fastener: connection.fastener(),
                joints: connection
                    .joints()
                    .iter()
                    .map(|joint| Joint::new(map.get(&joint.panel()).copied().unwrap_or(joint.panel()), joint.surface()))
                    .collect(),
                span: connection.span(),
                rule: connection.rule().cloned(),
                plug: connection.plug(),
            })
            .collect()
    }

    /// The stretch of a host's end a joint's run may use, as distances from the edge's own start.
    ///
    /// A joint that does not measure the contact patch answers the whole end, which is what a run on a
    /// removable shelf is. A joint that does measure it answers the stretch where the second panel's
    /// body really meets the end — K3's «пятно контакта» — and `None` when nothing is there to
    /// measure, so the run places nothing instead of guessing a length (`docs/domain/fasteners.md` §1,
    /// §3 S3). One function answers the derivation, the card and the order package, so the three
    /// cannot disagree about how long a run is.
    pub fn connection_interval(&self, connection: &Connection, host: Joint) -> Option<(Length, Length)> {
        let EdgeRef::Rect { edge } = host.surface().as_edge()? else {
            return None;
        };
        let panel = self.panel(host.panel())?;
        let size = panel.nominal_size();
        // Edge `i` joins vertex `i` to `i + 1` counter-clockwise from the zero corner: the odd edges
        // run along the panel's X at the near and far Y, the even ones along Y at the far and near X.
        let (along, plane, length) = match edge.get() {
            1 => (0, 0.0, size.length()),
            2 => (1, size.length().millimetres_f64(), size.width()),
            3 => (0, size.width().millimetres_f64(), size.length()),
            4 => (1, 0.0, size.width()),
            _ => return None,
        };
        if !connection.considers_patch() {
            return Some((Length::ZERO, length));
        }
        let other = connection
            .joints()
            .iter()
            .find(|joint| joint.panel() != host.panel() && self.panel(joint.panel()).is_some())?;
        let inverse = self.world_placement(host.panel())?.inverse().ok()?;
        let (min, max) = self.world_box(other.panel())?;
        let thickness = panel.last_known_thickness().millimetres_f64();
        let normal = 1 - along;
        let (mut near, mut far) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut shallow, mut deep) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut touch_min, mut touch_max) = (f64::INFINITY, f64::NEG_INFINITY);
        for corner in 0..8 {
            let point = DVec3::new(
                if corner & 1 == 0 { min.x } else { max.x },
                if corner & 2 == 0 { min.y } else { max.y },
                if corner & 4 == 0 { min.z } else { max.z },
            );
            let local = inverse.transform_point(point);
            let run = local[along];
            let band = local[2];
            let across = local[normal];
            near = near.min(run);
            far = far.max(run);
            shallow = shallow.min(band);
            deep = deep.max(band);
            touch_min = touch_min.min(across);
            touch_max = touch_max.max(across);
        }
        // The panel behind must reach the end's plane and stand inside the board's thickness: a board
        // beside the shelf shares the plane but is not what the shelf is screwed to.
        let reaches = touch_min - CONTACT_MM <= plane && touch_max + CONTACT_MM >= plane;
        let overlaps = deep > 0.0 && shallow < thickness;
        if !reaches || !overlaps {
            return None;
        }
        let low = near.max(0.0);
        let high = far.min(length.millimetres_f64());
        if high - low <= CONTACT_MM {
            return None;
        }
        Some((Length::from_millimetres_f64(low)?, Length::from_millimetres_f64(high)?))
    }

    /// One joint for mutation.
    fn connection_mut(&mut self, id: Id) -> Option<&mut Connection> {
        self.connections.iter_mut().find(|connection| connection.id() == id)
    }
}

#[cfg(test)]
mod tests {
    use crate::fixtures::*;
    use crate::*;

    fn edge(edge: u32) -> MachiningAnchor {
        MachiningAnchor::Edge { edge: EdgeRef::Rect { edge: EdgeId::new(edge).expect("a test edge is non-zero") } }
    }

    fn sample(fastener: ItemId) -> ConnectionDraft {
        ConnectionDraft {
            fastener,
            joints: vec![
                Joint::new(Id::new(1).expect("an id"), edge(2)),
                Joint::new(Id::new(2).expect("an id"), MachiningAnchor::Face { side: FaceSide::B }),
            ],
            span: FastenSpan::Whole,
            rule: None,
            plug: Plug::Auto,
            patch: false,
        }
    }

    #[test]
    fn a_joint_is_authored_edited_and_removed_with_one_revision_each() {
        let mut project = sample_project();
        let start = project.revision();
        let id = project.add_connection(sample(ItemId::FIRST)).expect("a joint");
        assert_eq!(project.revision(), start.checked_next().expect("a revision"));
        assert_eq!(project.connection(id).map(Connection::fastener), Some(ItemId::FIRST));

        let rule = RuleName::new("wide-pitch").expect("a rule name");
        project.set_connection_rule(id, Some(rule.clone())).expect("a rule on a joint");
        assert_eq!(project.connection(id).and_then(Connection::rule), Some(&rule));
        project.set_connection_rule(id, None).expect("back to the record's rule");
        assert!(project.connection(id).and_then(Connection::rule).is_none());

        project.set_connection_plug(id, Plug::Never).expect("no plug");
        assert_eq!(project.connection(id).map(Connection::plug), Some(Plug::Never));
        project
            .set_connection_span(
                id,
                FastenSpan::Cleared {
                    from: FastenEnd::Start,
                    inset: Length::from_micrometres(40_000),
                    clearance: Length::from_micrometres(40_000),
                },
            )
            .expect("a shorter run");
        assert!(matches!(project.connection(id).map(Connection::span), Some(FastenSpan::Cleared { .. })));

        project.remove_connection(id).expect("a removed joint");
        assert!(project.connection(id).is_none());
        assert!(project.remove_connection(id).is_err(), "a joint that is gone cannot be removed twice");
    }

    #[test]
    fn a_joint_that_names_no_end_is_refused_and_the_document_keeps_its_revision() {
        let mut project = sample_project();
        let before = project.clone();
        let mut draft = sample(ItemId::FIRST);
        draft.joints = vec![
            Joint::new(Id::new(1).expect("an id"), MachiningAnchor::Face { side: FaceSide::A }),
            Joint::new(Id::new(2).expect("an id"), MachiningAnchor::Face { side: FaceSide::B }),
        ];
        let error = project.add_connection(draft).expect_err("faces alone carry no run");
        assert!(error.to_string().contains("panel end"), "error was {error}");
        assert_eq!(project, before, "a refused joint writes nothing");
    }

    #[test]
    fn a_panels_joints_are_the_ones_that_name_it() {
        let mut project = sample_project();
        let first = project.add_connection(sample(ItemId::FIRST)).expect("a joint");
        let mut other = sample(ItemId::FIRST);
        other.joints = vec![
            Joint::new(Id::new(2).expect("an id"), edge(1)),
            Joint::new(Id::new(3).expect("an id"), MachiningAnchor::Face { side: FaceSide::A }),
        ];
        let second = project.add_connection(other).expect("a second joint");
        let named: Vec<_> = project.connections_of(Id::new(2).expect("an id")).map(Connection::id).collect();
        assert_eq!(named, vec![first, second], "a panel takes part in both joints");

        let only_first = project.connections_of(Id::new(1).expect("an id")).count();
        assert_eq!(only_first, 1);
        let none = project.connections_of(Id::new(9).expect("an id")).count();
        assert_eq!(none, 0);
    }

    /// A shelf standing on its end and a side board it is screwed to, in the fixture's root.
    ///
    /// The side stands on its own face beyond the shelf's bottom end, so the two touch along a stretch
    /// of that end — the contact patch a joint may measure (K3's «пятно контакта»).
    fn shelf_and_side(project: &mut Project) -> (Id, Id) {
        use geom::{DQuat, DVec3};
        let root = project.root().id();
        let size = PanelNominalSize::new(Length::from_micrometres(700_000), Length::from_micrometres(500_000))
            .expect("a size");
        let shelf = project
            .add_panel(root, "Shelf", size, None, Length::from_micrometres(18_000), Placement::IDENTITY)
            .expect("a shelf");
        let standing = Placement::new(DVec3::new(100.0, 0.0, 0.0), DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2))
            .expect("a standing board");
        let side =
            project.add_panel(root, "Side", size, None, Length::from_micrometres(18_000), standing).expect("a side");
        (shelf, side)
    }

    fn joint_draft(shelf: Id, side: Id, patch: bool) -> ConnectionDraft {
        ConnectionDraft {
            joints: vec![Joint::new(shelf, edge(1)), Joint::new(side, MachiningAnchor::Face { side: FaceSide::B })],
            patch,
            ..sample(ItemId::FIRST)
        }
    }

    #[test]
    fn a_joint_that_measures_the_patch_runs_only_where_the_panels_touch() {
        let mut project = sample_project();
        let (shelf, side) = shelf_and_side(&mut project);
        let whole = project.add_connection(joint_draft(shelf, side, false)).expect("a run on the whole end");
        let host = project.connection(whole).expect("the joint").hosts().next().expect("an end");
        let interval = project.connection_interval(project.connection(whole).expect("the joint"), host);
        assert_eq!(interval.map(|(low, high)| (low.micrometres(), high.micrometres())), Some((0, 700_000)));

        let patch = project.add_connection(joint_draft(shelf, side, true)).expect("a run on the patch");
        let joint = project.connection(patch).expect("the joint");
        let host = joint.hosts().next().expect("an end");
        let interval = project.connection_interval(joint, host).expect("the patch the two boards share");
        assert_eq!(
            (interval.0.micrometres(), interval.1.micrometres()),
            (100_000, 700_000),
            "the side reaches from 100 mm to the end of the shelf"
        );
    }

    #[test]
    fn a_patch_that_meets_nothing_answers_no_stretch_and_the_run_places_nothing() {
        let mut project = sample_project();
        let (shelf, side) = shelf_and_side(&mut project);
        let patch = project.add_connection(joint_draft(shelf, side, true)).expect("a patch run");
        // The side steps away from the shelf's end: no contact, so no stretch and no fastener.
        project
            .set_node_placement(
                side,
                Placement::new(geom::DVec3::new(100.0, 50.0, 0.0), geom::DQuat::IDENTITY).expect("a moved board"),
            )
            .expect("a moved side");
        let joint = project.connection(patch).expect("the joint");
        let host = joint.hosts().next().expect("an end");
        assert_eq!(project.connection_interval(joint, host), None, "nothing touches, nothing is measured");

        // A joint that names no second panel cannot ask for the patch at all.
        assert!(project.set_connection_patch(patch, false).is_ok());
        let one = project
            .add_connection(ConnectionDraft { joints: vec![Joint::new(shelf, edge(1))], ..sample(ItemId::FIRST) })
            .expect("a run on one board");
        let error = project.set_connection_patch(one, true).expect_err("no panel, no patch");
        assert!(error.to_string().contains("second panel"), "error was {error}");
    }

    #[test]
    fn the_boards_that_stand_against_an_end_are_the_ones_the_picker_offers() {
        // U159: the card offers the boards the end really meets, measured by the same rule the
        // joint is refused by — a board that touches nothing presents no face, so it is not offered.
        use geom::{DQuat, DVec3};
        let size = PanelNominalSize::new(Length::from_micrometres(700_000), Length::from_micrometres(500_000))
            .expect("a size");
        let shelf = Panel::new(
            Id::new(2).expect("id"),
            "Shelf",
            size,
            None,
            Length::from_micrometres(18_000),
            Placement::IDENTITY,
        )
        .expect("a shelf");
        let standing = Placement::new(DVec3::new(100.0, 0.0, 0.0), DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2))
            .expect("a standing board");
        let side = Panel::new(Id::new(5).expect("id"), "Side", size, None, Length::from_micrometres(18_000), standing)
            .expect("a side");
        let root =
            Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![shelf.into(), side.into()]);
        let mut project = Project::new(root).expect("a project");
        let end = EdgeRef::Rect { edge: EdgeId::new(1).expect("an edge") };
        assert_eq!(
            project.standing_against(Id::new(2).expect("id"), end),
            vec![Id::new(5).expect("id")],
            "the board the end stands against"
        );
        assert_eq!(
            project.standing_against(Id::new(5).expect("id"), end),
            vec![Id::new(2).expect("id")],
            "and the standing board's own end meets the shelf's face"
        );

        // The same board moved away is no longer offered.
        project
            .set_node_placement(
                Id::new(5).expect("id"),
                Placement::new(DVec3::new(100.0, 50.0, 200.0), DQuat::IDENTITY).expect("a moved board"),
            )
            .expect("a moved side");
        assert!(project.standing_against(Id::new(2).expect("id"), end).is_empty(), "a board the end no longer meets");
        assert!(
            project.standing_against(Id::new(5).expect("id"), end).is_empty(),
            "and the moved board meets nothing either"
        );
    }

    #[test]
    fn a_fastener_line_becomes_a_joint_that_names_the_board_it_stands_against() {
        let mut project = sample_project();
        let (shelf, side) = shelf_and_side(&mut project);
        // The line a person authors today: the shelf's near end, the whole of it, bought as one record.
        let row = project
            .add_machining(shelf, edge(1), MachiningParams::Fasten(Fastening::new(ItemId::FIRST, FastenSpan::Whole)))
            .expect("a fastener line");
        let joint = project.join_fastening(shelf, row, side).expect("the line becomes a joint");

        let connection = project.connection(joint).expect("the joint");
        assert_eq!(connection.fastener(), ItemId::FIRST, "the line's own record travels into the joint");
        let host = connection.hosts().next().expect("the shelf carries the run");
        assert_eq!(host.panel(), shelf);
        assert_eq!(host.surface(), edge(1), "the end the line was authored on is the host's surface");
        let other = connection.joints().iter().find(|joint| joint.panel() == side).copied().expect("the side");
        assert_eq!(
            other.surface(),
            MachiningAnchor::Face { side: FaceSide::B },
            "the standing board presents the face its end lies in"
        );
        assert!(connection.considers_patch(), "naming the board is what measures the patch");
        assert!(
            project.panel(shelf).is_none_or(|panel| panel.machining_by_id(row).is_none()),
            "the line went with the joint it became"
        );
    }

    #[test]
    fn a_line_that_cannot_become_a_joint_leaves_the_document_as_it_was() {
        let mut project = sample_project();
        let (shelf, side) = shelf_and_side(&mut project);
        let cut = project
            .add_machining(
                shelf,
                edge(1),
                MachiningParams::Groove(Groove::new(
                    Length::from_micrometres(5_000),
                    Length::from_micrometres(10_000),
                    Length::ZERO,
                    GrooveSpan::Through,
                )),
            )
            .expect("a groove");
        let before = project.clone();
        let error = project.join_fastening(shelf, cut, side).expect_err("a groove is no fastener line");
        assert!(error.to_string().contains("not a fastener line"), "error was {error}");
        assert_eq!(project, before, "a refused conversion writes nothing");

        // A board the end does not meet presents no face, so the line stays a line.
        let row = project
            .add_machining(shelf, edge(1), MachiningParams::Fasten(Fastening::new(ItemId::FIRST, FastenSpan::Whole)))
            .expect("a fastener line");
        project
            .set_node_placement(
                side,
                Placement::new(geom::DVec3::new(0.0, 400.0, 0.0), geom::DQuat::IDENTITY).expect("a moved side"),
            )
            .expect("a moved side");
        let error = project.join_fastening(shelf, row, side).expect_err("the boards no longer meet");
        assert!(error.to_string().contains("meets no face"), "error was {error}");
        assert!(project.panel(shelf).is_some_and(|panel| panel.machining_by_id(row).is_some()), "the row stays");
    }

    #[test]
    fn copying_a_pair_carries_its_joint_and_copying_one_panel_does_not() {
        let mut project = sample_project();
        let shelf = Id::new(2).expect("an id");
        let drawer = Id::new(3).expect("an id");
        let front = Id::new(4).expect("an id");
        // One joint inside the drawer, one across the drawer and the shelf that stands beside it.
        let inner = project
            .add_connection(ConnectionDraft {
                joints: vec![
                    Joint::new(front, edge(2)),
                    Joint::new(drawer, MachiningAnchor::Face { side: FaceSide::A }),
                ],
                ..sample(ItemId::FIRST)
            })
            .expect("a joint inside the drawer");
        let across = project
            .add_connection(ConnectionDraft {
                joints: vec![
                    Joint::new(shelf, edge(1)),
                    Joint::new(front, MachiningAnchor::Face { side: FaceSide::B }),
                ],
                ..sample(ItemId::FIRST)
            })
            .expect("a joint across the drawer and the shelf");

        let copy = project.duplicate_node(drawer).expect("a copied drawer");
        let joints = project.connections();
        assert_eq!(joints.len(), 3, "the copy carries the joint that lives inside it: {joints:?}");
        let carried = joints.iter().find(|connection| connection.joins(copy)).expect("the copy's joint");
        assert_ne!(carried.id(), inner, "a copied joint takes a fresh id");
        assert!(!carried.joins(front), "the copy's joint names the copied front, not the original");
        let copied_front = project
            .container(copy)
            .and_then(|container| container.children().first())
            .map(Node::id)
            .expect("the copied front");
        assert!(carried.joins(copied_front), "the copied joint names the copied panel");
        assert!(project.connection(across).is_some(), "a joint that leaves the copy stays where it is");
        assert!(project.connection(inner).is_some(), "the original joint is untouched");
    }

    #[test]
    fn a_removed_panel_keeps_the_joint() {
        // §5: a dangling joint a person can read is cheaper than a line that vanished with a board.
        let mut project = sample_project();
        let panel = Id::new(2).expect("an id");
        assert!(project.panel(panel).is_some(), "the fixture carries the shelf");
        project.remove_nodes(&[panel]).expect("a deleted board");
        let id = project.add_connection(sample(ItemId::FIRST)).expect("a joint");
        assert!(project.connection(id).is_some_and(|connection| connection.joins(panel)));
    }
}
