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

use crate::*;

/// What a person asks for when they author a joint.
///
/// The id is the document's to allocate, so the draft carries everything else and nothing the record
/// owns: the panels, the stretch of the end, the rule and the plug.
#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionDraft {
    /// The catalogue record the joint is bought as.
    pub fastener: ItemId,
    /// The panels it joins and the surface each contributes.
    pub joints: Vec<Joint>,
    /// The stretch of each host's end the run crosses.
    pub span: FastenSpan,
    /// The rule this joint is laid by, or `None` for the record's own.
    pub rule: Option<RuleName>,
    /// What covers the fasteners on an exposed face.
    pub plug: Plug,
}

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
        let connection =
            Connection::new(self.next_id, draft.fastener, draft.joints, draft.span, draft.rule, draft.plug)?;
        let id = self.allocate_id()?;
        self.connections.push(connection);
        self.revision = next_revision;
        Ok(id)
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
