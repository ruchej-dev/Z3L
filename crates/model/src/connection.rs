//! The document's own record of a fastener joint.
//!
//! A workshop does not buy holes, it buys a joint: a shelf's end is drilled for a connector, the
//! upright behind it takes the barrel, and the two boards stay together because of parts the shop
//! screws in. K3 stores the run on the board and leaves the board behind it to be guessed from the
//! geometry; our document records the joint itself — the panels it joins, the surface each one
//! contributes, the stretch of the host's end the run crosses, the rule it is laid by and the plug
//! that covers it (`docs/domain/fasteners.md` §1, §5).
//!
//! The record is **not a node**. It carries a stable [`Id`] and no [`Placement`](crate::Placement):
//! its frame is the surface it is anchored to, so moving a panel moves the joint without a second
//! set of coordinates that could disagree (§5, ADR 0150). The lines and the bores are derived from
//! the record and the panels' own frames, never stored — the panel's card reads them and offers the
//! way to the record instead of editing a line.
//!
//! A connection outlives the panels it names: deleting a panel keeps the record and reports it as a
//! diagnostic, because a dangling reference a person can read is cheaper than a joint that silently
//! disappeared with the board it was drilled into (§4.5).

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{FastenSpan, Id, ItemId, MachiningAnchor};

/// The fewest panels a joint joins: one.
///
/// A run on a single panel is normal — a removable shelf touches no upright, and a workshop screws a
/// fastener into its end all the same (`docs/domain/fasteners.md` §1, K3's «Крепёж панелей»). What a
/// joint cannot do without is the end its run is drilled into; a second panel is what a run that
/// measures the contact patch needs (`Connection::considers_patch`).
pub const MIN_JOINTS: usize = 1;

/// The most panels one connection may join.
///
/// A connector crossing three boards is the widest joint a workshop makes; the cap keeps a hostile
/// file from asking a derivation to walk a list nobody authored.
pub const MAX_JOINTS: usize = 8;

/// The longest name a connection may give the rule it is laid by: 64 characters.
///
/// The rule is named the way the catalogue names a table — a slug of ASCII letters, digits, `-` and
/// `_` — so the cap is the catalogue's own and the model repeats the grammar rather than depending
/// on a crate that sits above it.
pub const MAX_RULE_CHARS: usize = 64;

/// What covers a fastener on an exposed face.
///
/// The presence of a plug is a fact about the assembly and not about the type: a shelf end no board
/// covers is plugged, and the same end against an upright is not (`docs/domain/fasteners.md` §3, S3).
/// The record therefore says how to decide, and a person may override one joint by naming an article.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Plug {
    /// A plug wherever the face is exposed, and none where a board covers it.
    Auto,
    /// No plug on this joint, whatever the assembly says.
    Never,
    /// One record's plug on this joint, whatever the assembly says.
    Article {
        /// The record the joint is plugged with.
        item: ItemId,
    },
}

impl Plug {
    /// The article the record names, when it names one.
    pub const fn article(self) -> Option<ItemId> {
        match self {
            Self::Auto | Self::Never => None,
            Self::Article { item } => Some(item),
        }
    }

    /// Whether the plug is derived from the face's exposure.
    pub const fn is_auto(self) -> bool {
        matches!(self, Self::Auto)
    }
}

/// One panel a connection joins, and the surface it contributes.
///
/// A joint whose surface is an **edge** is a host: the run is laid along that end and its bores are
/// drilled into that board. A joint whose surface is a **face** is a panel the fastener crosses or
/// bites into, named rather than guessed from the geometry behind the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Joint {
    panel: Id,
    surface: MachiningAnchor,
}

impl Joint {
    /// Joins one panel through one of its surfaces.
    pub const fn new(panel: Id, surface: MachiningAnchor) -> Self {
        Self { panel, surface }
    }

    /// The panel this joint names.
    pub const fn panel(self) -> Id {
        self.panel
    }

    /// The surface the panel contributes.
    pub const fn surface(self) -> MachiningAnchor {
        self.surface
    }

    /// Whether this joint carries a run of fasteners, which an edge surface does and a face does not.
    pub const fn is_host(self) -> bool {
        matches!(self.surface, MachiningAnchor::Edge { .. })
    }
}

/// The name of the layout rule a joint is laid by, in the catalogue's grammar.
///
/// `None` on a [`Connection`] means *as the record's own rule*; `Some` is the one-off S4 of
/// `docs/domain/fasteners.md` — a person changing the pitch of one joint without touching the
/// catalogue. The grammar is the catalogue slug's: 1 to [`MAX_RULE_CHARS`] characters of ASCII
/// letters, digits, `-` and `_`, case kept as written.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(transparent)]
pub struct RuleName(String);

impl RuleName {
    /// Validates `text` as a rule name.
    pub fn new(text: impl Into<String>) -> Result<Self, ConnectionError> {
        let text = text.into();
        if text.is_empty() {
            return Err(ConnectionError::RuleNameEmpty);
        }
        let length = text.chars().count();
        if length > MAX_RULE_CHARS {
            return Err(ConnectionError::RuleNameTooLong { length, limit: MAX_RULE_CHARS });
        }
        if !text.chars().all(|character| character.is_ascii_alphanumeric() || character == '-' || character == '_') {
            return Err(ConnectionError::RuleNameCharacters { name: text });
        }
        Ok(Self(text))
    }

    /// The name as written.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What a person asks for when they author a joint.
///
/// The id is the document's to allocate, so the draft carries everything else and nothing the record
/// owns: the panels, the stretch of the end, the rule, the plug and whether the run measures the
/// contact patch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectionDraft {
    /// The catalogue record the joint is bought as.
    pub fastener: ItemId,
    /// The panels it joins and the surface each contributes.
    pub joints: Vec<Joint>,
    /// The stretch of each host's end the run crosses.
    pub span: FastenSpan,
    /// The rule this joint is laid by; `None` is the record's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<RuleName>,
    /// What covers the fasteners on an exposed face.
    pub plug: Plug,
    /// Whether the run is measured over the stretch where the panels touch.
    ///
    /// K3's «Учитывать пятно контакта»: on, the line runs the contact patch and a joint that names no
    /// second panel places nothing; off, it runs the whole end (`docs/domain/fasteners.md` §1).
    #[serde(default)]
    pub patch: bool,
}

impl ConnectionDraft {
    /// The invariants a draft must hold before a record is built around it.
    pub fn check(&self) -> Result<(), ConnectionError> {
        check_joints(&self.joints)?;
        if self.patch && self.joints.len() < 2 {
            return Err(ConnectionError::PatchWithoutPanel);
        }
        Ok(())
    }
}

/// Serialized form of [`Connection`]; validation happens in its `TryFrom` implementation.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionWire {
    id: Id,
    fastener: ItemId,
    joints: Vec<Joint>,
    span: FastenSpan,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rule: Option<RuleName>,
    plug: Plug,
    #[serde(default)]
    patch: bool,
}

impl From<&Connection> for ConnectionWire {
    fn from(connection: &Connection) -> Self {
        Self {
            id: connection.id,
            fastener: connection.fastener,
            joints: connection.joints.clone(),
            span: connection.span,
            rule: connection.rule.clone(),
            plug: connection.plug,
            patch: connection.patch,
        }
    }
}

/// One joint of the document: the panels it joins and the parts it is made of.
///
/// The record owns nothing else. The positions along the host's end come from the rule the joint is
/// laid by, the bores from the fastener's own model, and the count from the rule's pattern, so a
/// different pitch or a longer shelf changes the derivation and never the document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ConnectionWire")]
pub struct Connection {
    id: Id,
    fastener: ItemId,
    joints: Vec<Joint>,
    span: FastenSpan,
    rule: Option<RuleName>,
    plug: Plug,
    patch: bool,
}

impl Connection {
    /// Builds a joint, refusing the joint counts and surfaces no document may hold.
    ///
    /// The caller allocates the id from the document's own counter, exactly as a node's or a
    /// machining record's.
    pub fn new(id: Id, draft: ConnectionDraft) -> Result<Self, ConnectionError> {
        draft.check()?;
        let ConnectionDraft { fastener, joints, span, rule, plug, patch } = draft;
        Ok(Self { id, fastener, joints, span, rule, plug, patch })
    }

    /// The stable id of the joint.
    pub const fn id(&self) -> Id {
        self.id
    }

    /// The catalogue record the joint is bought as.
    pub const fn fastener(&self) -> ItemId {
        self.fastener
    }

    /// The panels the joint joins, in the order it was authored.
    pub fn joints(&self) -> &[Joint] {
        &self.joints
    }

    /// The panels whose ends carry a run of fasteners.
    pub fn hosts(&self) -> impl Iterator<Item = Joint> + '_ {
        self.joints.iter().copied().filter(|joint| joint.is_host())
    }

    /// The surface the joint contributes, by panel.
    pub fn surface_of(&self, panel: Id) -> Option<MachiningAnchor> {
        self.joints.iter().find(|joint| joint.panel == panel).map(|joint| joint.surface)
    }

    /// Whether the joint names this panel at all.
    pub fn joins(&self, panel: Id) -> bool {
        self.joints.iter().any(|joint| joint.panel == panel)
    }

    /// The stretch of each host's end the run crosses.
    pub const fn span(&self) -> FastenSpan {
        self.span
    }

    /// The rule this joint is laid by, or `None` for the record's own.
    pub fn rule(&self) -> Option<&RuleName> {
        self.rule.as_ref()
    }

    /// What covers the fasteners on an exposed face.
    pub const fn plug(&self) -> Plug {
        self.plug
    }

    /// Whether the run is measured over the stretch where the panels touch.
    pub const fn considers_patch(&self) -> bool {
        self.patch
    }

    /// Replaces the record the joint is bought as.
    pub(crate) fn set_fastener(&mut self, fastener: ItemId) {
        self.fastener = fastener;
    }

    /// Replaces the panels the joint joins.
    pub(crate) fn set_joints(&mut self, joints: Vec<Joint>) -> Result<(), ConnectionError> {
        self.joints = joints;
        self.check()
    }

    /// Replaces the stretch of the hosts' ends the run crosses.
    pub(crate) fn set_span(&mut self, span: FastenSpan) {
        self.span = span;
    }

    /// Replaces the rule this joint is laid by.
    pub(crate) fn set_rule(&mut self, rule: Option<RuleName>) {
        self.rule = rule;
    }

    /// Replaces what covers the fasteners.
    pub(crate) fn set_plug(&mut self, plug: Plug) {
        self.plug = plug;
    }

    /// Replaces whether the run measures the contact patch.
    pub(crate) fn set_patch(&mut self, patch: bool) -> Result<(), ConnectionError> {
        if patch && self.joints.len() < 2 {
            return Err(ConnectionError::PatchWithoutPanel);
        }
        self.patch = patch;
        Ok(())
    }

    /// The invariants every stored joint holds.
    fn check(&self) -> Result<(), ConnectionError> {
        ConnectionDraft {
            fastener: self.fastener,
            joints: self.joints.clone(),
            span: self.span,
            rule: self.rule.clone(),
            plug: self.plug,
            patch: self.patch,
        }
        .check()
    }
}

/// Checks the surfaces a joint names, before a record is built around them.
///
/// A caller that draws a button before it runs the command asks this instead of building a record it
/// would throw away.
pub fn check_joints(joints: &[Joint]) -> Result<(), ConnectionError> {
    if joints.len() < MIN_JOINTS {
        return Err(ConnectionError::TooFewJoints { count: joints.len(), min: MIN_JOINTS });
    }
    if joints.len() > MAX_JOINTS {
        return Err(ConnectionError::TooManyJoints { count: joints.len(), max: MAX_JOINTS });
    }
    let mut seen = Vec::with_capacity(joints.len());
    for joint in joints {
        if seen.contains(&(joint.panel, joint.surface)) {
            return Err(ConnectionError::RepeatedJoint { panel: joint.panel, surface: joint.surface });
        }
        seen.push((joint.panel, joint.surface));
    }
    // A joint with no end behind it has no line to lay: the run is what a workshop drills, and every
    // crossing of a fastener is drilled from one board's end (S1, §1 *Line*).
    if !joints.iter().any(|joint| joint.is_host()) {
        return Err(ConnectionError::NoHost);
    }
    Ok(())
}

impl TryFrom<ConnectionWire> for Connection {
    type Error = ConnectionError;

    fn try_from(wire: ConnectionWire) -> Result<Self, Self::Error> {
        Self::new(
            wire.id,
            ConnectionDraft {
                fastener: wire.fastener,
                joints: wire.joints,
                span: wire.span,
                rule: wire.rule,
                plug: wire.plug,
                patch: wire.patch,
            },
        )
    }
}

/// Why a joint cannot be built or loaded.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ConnectionError {
    /// Fewer panels than a joint joins.
    #[error("a joint joins at least {min} panels, got {count}")]
    TooFewJoints {
        /// The number of joints the record states.
        count: usize,
        /// The fewest a joint may have.
        min: usize,
    },
    /// More panels than one connection may join.
    #[error("a joint joins at most {max} panels, got {count}")]
    TooManyJoints {
        /// The number of joints the record states.
        count: usize,
        /// The most one connection may join.
        max: usize,
    },
    /// One panel contributes the same surface twice.
    #[error("panel {panel} is joined through {surface:?} twice")]
    RepeatedJoint {
        /// The panel named twice.
        panel: Id,
        /// The surface it contributes twice.
        surface: MachiningAnchor,
    },
    /// No panel contributes an end, so the joint has no run to lay.
    #[error("a joint needs a panel end to carry its run: every joint joins faces only")]
    NoHost,
    /// The joint measures the contact patch and names no panel to measure it against.
    #[error(
        "a joint that measures the contact patch needs the second panel: name the board this end \
         stands against, or let the run take the whole end"
    )]
    PatchWithoutPanel,
    /// The rule name is empty.
    #[error("a layout rule must have a name, or the joint uses the record's own")]
    RuleNameEmpty,
    /// The rule name is longer than [`MAX_RULE_CHARS`].
    #[error("a layout rule's name must be at most {limit} characters, got {length}")]
    RuleNameTooLong {
        /// The name's length in characters.
        length: usize,
        /// The longest accepted name.
        limit: usize,
    },
    /// The rule name carries a character a rule name may not hold.
    #[error("a layout rule's name may hold ASCII letters, digits, `-` and `_`, got `{name}`")]
    RuleNameCharacters {
        /// The rejected name.
        name: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EdgeId, FaceSide};

    fn id(value: u64) -> Id {
        Id::new(value).expect("a test id is non-zero")
    }

    fn item(serial: u32) -> ItemId {
        ItemId::new(1, serial).expect("a test record is non-zero")
    }

    fn edge(edge: u32) -> MachiningAnchor {
        MachiningAnchor::Edge {
            edge: crate::EdgeRef::Rect { edge: EdgeId::new(edge).expect("a test edge is non-zero") },
        }
    }

    fn joint(panel: u64, surface: MachiningAnchor) -> Joint {
        Joint::new(id(panel), surface)
    }

    fn draft(joints: Vec<Joint>) -> ConnectionDraft {
        ConnectionDraft {
            fastener: item(7),
            joints,
            span: FastenSpan::Whole,
            rule: None,
            plug: Plug::Auto,
            patch: false,
        }
    }

    fn shelf_and_side() -> Connection {
        Connection::new(id(10), draft(vec![joint(1, edge(2)), joint(2, MachiningAnchor::Face { side: FaceSide::B })]))
            .expect("a shelf end joined to a side panel")
    }

    #[test]
    fn a_joint_names_its_panels_and_the_one_that_carries_the_run() {
        let connection = shelf_and_side();
        assert_eq!(connection.id(), id(10));
        assert_eq!(connection.fastener(), item(7));
        assert_eq!(connection.joints().len(), 2);
        assert!(connection.joins(id(1)) && connection.joins(id(2)));
        assert_eq!(connection.surface_of(id(2)), Some(MachiningAnchor::Face { side: FaceSide::B }));
        let hosts: Vec<_> = connection.hosts().collect();
        assert_eq!(hosts.len(), 1, "an edge carries the run and a face does not");
        assert_eq!(hosts[0].panel(), id(1));
        assert!(!connection.hosts().any(|joint| joint.panel() == id(2)));
    }

    #[test]
    fn a_joint_carries_a_run_on_an_end_and_needs_one_to_carry_it() {
        // One panel is a run on a removable shelf: legal, and the whole end is its stretch (K3's
        // «Крепёж панелей», `docs/domain/fasteners.md` §1).
        let alone = Connection::new(id(1), draft(vec![joint(1, edge(2))])).expect("a run on one board");
        assert_eq!(alone.joints().len(), 1);
        assert!(!alone.considers_patch(), "a one-panel joint cannot measure a patch");

        let faces = Connection::new(
            id(1),
            draft(vec![
                joint(1, MachiningAnchor::Face { side: FaceSide::A }),
                joint(2, MachiningAnchor::Face { side: FaceSide::B }),
            ]),
        )
        .expect_err("faces alone carry no run");
        assert!(faces.to_string().contains("panel end"), "error was {faces}");

        let many: Vec<_> = (1..=9).map(|panel| joint(panel, edge(1))).collect();
        let too_many = Connection::new(id(1), draft(many)).expect_err("nine is too many");
        assert!(too_many.to_string().contains("at most 8"), "error was {too_many}");

        // A joint that measures the contact patch needs a panel to measure it against: K3's line
        // simply does not appear without one, and a record that can never place anything is refused.
        let patch = ConnectionDraft { patch: true, ..draft(vec![joint(1, edge(2))]) };
        let without = Connection::new(id(1), patch).expect_err("no panel, no patch");
        assert!(without.to_string().contains("second panel"), "error was {without}");
    }

    #[test]
    fn one_panel_may_not_contribute_the_same_surface_twice() {
        let twice = Connection::new(id(1), draft(vec![joint(1, edge(2)), joint(1, edge(2))]))
            .expect_err("the same surface twice is one joint");
        assert!(twice.to_string().contains("twice"), "error was {twice}");

        // The same board twice through two different surfaces is a rod crossing it at two places.
        Connection::new(id(1), draft(vec![joint(1, edge(2)), joint(1, MachiningAnchor::Face { side: FaceSide::A })]))
            .expect("two surfaces of one panel are two joints");
    }

    #[test]
    fn a_rule_name_is_the_catalogues_grammar() {
        assert_eq!(RuleName::new("wide-pitch").expect("a rule name").as_str(), "wide-pitch");
        assert_eq!(RuleName::new("wide_pitch").expect("a rule name").as_str(), "wide_pitch");
        assert!(RuleName::new("").is_err(), "a rule with no name is the record's own rule");
        assert!(RuleName::new("a b").is_err(), "a space is not a slug character");
        let long = "x".repeat(MAX_RULE_CHARS + 1);
        assert!(RuleName::new(long).is_err(), "a rule name is capped");
    }

    #[test]
    fn a_recorded_joint_reads_back_unchanged_and_refuses_a_broken_one() {
        let connection = Connection::new(
            id(4),
            ConnectionDraft {
                fastener: item(2),
                joints: vec![joint(1, edge(3)), joint(2, MachiningAnchor::Face { side: FaceSide::A })],
                span: FastenSpan::Cleared {
                    from: crate::FastenEnd::Start,
                    inset: crate::Length::from_micrometres(50_000),
                    clearance: crate::Length::from_micrometres(50_000),
                },
                rule: Some(RuleName::new("wide-pitch").expect("a rule name")),
                plug: Plug::Article { item: item(9) },
                patch: true,
            },
        )
        .expect("a joint");
        let text = serde_json::to_string(&connection).expect("serialize a joint");
        let back: Connection = serde_json::from_str(&text).expect("read a joint");
        assert_eq!(back, connection);

        // A wire a hostile file could carry: an unknown field, and a joint list nothing may have.
        let unknown = text.replacen('{', "{\"extra\":1,", 1);
        assert!(serde_json::from_str::<Connection>(&unknown).is_err(), "an unknown field is refused");
        let empty = ConnectionWire {
            id: id(4),
            fastener: item(2),
            joints: Vec::new(),
            span: FastenSpan::Whole,
            rule: None,
            plug: Plug::Auto,
            patch: false,
        };
        assert!(Connection::try_from(empty).is_err(), "an empty joint list is refused");
        let twice = ConnectionWire {
            id: id(4),
            fastener: item(2),
            joints: vec![joint(1, edge(3)), joint(1, edge(3))],
            span: FastenSpan::Whole,
            rule: None,
            plug: Plug::Auto,
            patch: false,
        };
        assert!(Connection::try_from(twice).is_err(), "one surface twice is refused on load");
    }
}
