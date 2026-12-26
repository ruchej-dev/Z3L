//! The viewport translate gizmo.
//!
//! Three world-axis handles are projected over the selection's manipulation pivot, the stored pivot
//! of its primary node. A drag never mutates the document: it moves a preview of every selected
//! panel, and the release dispatches one `node.placement.set_many`. Each node's world-space delta is
//! converted into its own parent frame and rounded to micrometres, so a selection whose nodes have
//! different parents still moves rigidly and the inspector agrees with the document after the drag.
//!
//! A object drag is cut by the document's own rule (`Project::move_rule`): a floor-bound product
//! keeps its height, a shell stops at another shell and a body at another body, and the moved box
//! lands on a coordinate plane, on a neighbouring face or on the 1 mm grid (ADR 0102, ADR 0103). What
//! the drag snaps to, and how near, is the workspace's `MoveSettings`, read once when the drag
//! starts (ADR 0146). The same value carries the workspace's floor, which stops a body at Z = 0
//! whatever the snapping says (X87, ADR 0177). The rule is applied to the preview, and the release
//! commits that same distance, so a drag is one undo entry and the preview is not a promise the
//! command breaks.
//!
//! The two tools are held differently (N22, N24, ADR 0147, ADR 0151). The free `Move` draws three
//! arrows, a round centre handle and a square between each pair of axes (U263): a press on a handle
//! and the release are one drag, the arrows travel along one axis, each square in its two-axis
//! plane and the centre in the camera-facing plane through the pivot, with the pointer's own
//! distance rounded only by the workspace's move step. Handles keep a constant screen length, and
//! an axis within about ten degrees of the view direction is not drawn, because its projected
//! direction is unstable and a pointer drag would move it by metres.
//!
//! Both tools stop at a neighbour, and both stop for one reason: contact is the document's rule, and
//! the write refuses what a drag would have crossed, so a piece stops at a face instead of reaching a
//! sentence (X72, ADR 0162). Both tools read `Project::move_rule`: the free move drops the snaps and
//! keeps every axis and the floor, and the object move hands over the workspace's own settings.
//!
//! The object move draws **no handle at all**: a click on a piece's body takes it, the pointer
//! carries it with no button held, and the next click puts it down. What it may travel is the
//! document's answer: a panel offers only the axis its own thickness points at, so a shelf rises and
//! falls in its thickness direction and never across its own faces, and that one axis is the one the
//! hand's travel names, latched at the first movement so the piece cannot change direction under the
//! hand. A product, a body or a group offers two or three axes: the hand meets the piece on the plane
//! its class allows — the floor for a floor-bound frame, the camera's own plane for a piece no axis
//! holds back — and the document measures the proposed world delta axis by axis, so a floor-bound
//! frame crosses the floor while it keeps its height and a hung one moves everywhere (X74, X75). A
//! contact stops only the axis it meets, so the piece slides along the face rather than stopping
//! dead. Both tools keep the exact-distance fields, which are the typed path to the same distance
//! (ADR 0103), on the axis a multi-axis carry travels furthest along.

use eframe::egui;
use egui::{Response, Ui};
use engine::NodeContactPlace;
use geom::DVec3;
use model::{Capture, ContactError, Id, MoveRule, Placement, Project};
use scene::{Camera, MAX_DISTANCE_MM};
use text::{Lang, Message};
use units::Length;

use crate::contact_gizmo::{PlaneOverlaySpec, PlaneOverlayStyle};
use crate::contact_mate::{self, MateCandidate, MateKey};

use crate::gizmo_math::{
    Axis, AxisFrame, CarryPlane, ContactPlaceCommit, HandleSpec, MoveHandle, MoveKind, MoveTarget, PlacementChange,
    PlacementCommit, Preview, PreviewKey, Target, commit_translation, dominant_axis, gizmo_pointer, hit_move_handle,
    named_axis, on_step, paint_move_handles, planar, plane_point, ray_to, screen_point, stop_text, travel_frame,
};

/// The smallest travel, in points, that names an axis.
///
/// Below it the hand has not said which way the piece goes, and a piece that picked a direction from
/// the noise of a still pointer would jump on the frame it was taken.
const NAMING_TRAVEL: f32 = 4.0;

/// How a hand holds the piece a drag moves.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    /// The free move holds one handle with the primary button: which arrow, plane square or the
    /// centre is known at the press and the release commits the delta under the pointer.
    Handle(MoveHandle),
    /// The object move holds nothing: a click took the piece, the pointer carries it, and the
    /// next click puts it down (ADR 0151).
    Following {
        /// The axis the travel named, once the pointer moved far enough for the hand to say so.
        ///
        /// It is also the axis the exact-distance fields measure when the piece may travel on more
        /// than one axis: the one the carry's own delta travels furthest along (X74).
        axis: Option<Axis>,
        /// How the hand's pointer becomes a world delta.
        follow: Follow,
        /// The bond between the pointer and the piece it carries.
        hand: Hand,
    },
}

/// How a carried piece turns the hand's pointer into a world delta.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Follow {
    /// One allowed axis: the hand's travel names it and the hand's distance along it is the move
    /// (N22, ADR 0153).
    Axis,
    /// Two or three allowed axes: the hand's screen place, moved by the offset the click gave the
    /// pivot, meets the plane the piece may move in, and the world difference from the pivot is the
    /// delta the document answers axis by axis (X74, X75).
    Plane {
        /// The plane the piece travels in — the floor, or the camera's own plane.
        plane: CarryPlane,
    },
}

/// The screen bond between the hand and the piece it carries.
///
/// The pointer *hangs* the piece from itself: the pivot keeps the offset on screen that the click
/// gave it, and every frame's distance is read at that offset — solved for along one axis, or met
/// with the carry plane when the piece may travel on more than one (X75). What the bond is
/// deliberately not:
///
/// - the projection of the pointer's ray onto the axis line, which is unstable a hundred points off
///   the line and made the piece run away from the hand (ADR 0153);
/// - anything the camera did. Moving the view must not move a piece — a panel set 200 mm from its
///   neighbour stays 200 mm away while the maker pans, orbits or zooms. So the view holds the piece
///   and the *cursor* comes back to it instead: a maker carrying a piece cannot look around without
///   letting go of the pointer, and the pointer is what returns to the piece (X67, ADR 0156).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hand {
    /// The pointer that took the piece, which the axis is named from.
    from: egui::Pos2,
    /// The pivot's offset from the hand, in points: the bond the piece hangs by.
    ///
    /// The click lands on the body, so the pivot is not under the pointer; snapping it there would
    /// jump the piece by its own half-size on the frame the axis is named. The offset is kept in
    /// points and not in millimetres, because a carry plane meets the eye at a slant: a world
    /// difference measured at the take stops matching the hand as the piece changes depth (X75).
    offset: Option<egui::Vec2>,
    /// Where the hand is on screen now.
    ///
    /// It is the pointer while the hand tracks the mouse. After a camera gesture the view moved and
    /// the piece did not, so the hand is put back on the piece instead — the pointer itself cannot
    /// be moved on a Wayland session (`set_cursor_position` is unsupported there), and the work area
    /// already draws its own square, so the hand *is* the drawn pointer (X69). It follows the mouse
    /// by the mouse's own movement after that, so dragging still carries the piece 1:1.
    at: egui::Pos2,
    /// The pointer the window last reported, so the hand moves by the mouse's movement.
    seen: egui::Pos2,
    /// Whether the hand was put back on the piece and no longer sits where the pointer is.
    displaced: bool,
}

impl Hand {
    /// The hand of a piece taken by a click at `at`.
    const fn taken(at: egui::Pos2) -> Self {
        Self { from: at, offset: None, at, seen: at, displaced: false }
    }
}

/// How a piece carried by the object move left the hand, which the shell reads for a duplicate
/// carry (X180).
///
/// A placed carry has been answered by a click or Enter; a cancelled one was dismissed with Escape,
/// a mode switch or a command under the hand, and a duplicate rolls its copy back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FollowEnd {
    /// The piece was put down by a click or Enter.
    Placed,
    /// The piece went back where it was taken.
    Cancelled,
}

impl Hold {
    /// The axis this hold moves along, while it has one.
    fn axis(self) -> Option<Axis> {
        match self {
            Self::Handle(handle) => handle.axis(),
            Self::Following { axis, .. } => axis,
        }
    }

    /// The free-move handle this hold grabbed, when it holds one.
    fn handle(self) -> Option<MoveHandle> {
        match self {
            Self::Handle(handle) => Some(handle),
            Self::Following { .. } => None,
        }
    }

    /// Whether the piece is carried without a button, which is the object move.
    fn follows(self) -> bool {
        matches!(self, Self::Following { .. })
    }
}

/// One continuous move: one handle drag, or one piece carried by the pointer.
#[derive(Debug)]
struct Drag {
    node: Id,
    hold: Hold,
    /// The frame the drag was taken in: a local frame is the anchor's rotation at the press.
    ///
    /// It is captured rather than read every frame, so pressing the axes switch under a hand that is
    /// carrying a piece cannot bend the drag it is already in (U152).
    frame: AxisFrame,
    /// The furniture rule this drag was measured against when it started, if any.
    rule: Option<MoveRule>,
    /// Whether the document's bodies measured this drag.
    ///
    /// Only the object tool asks the rule; the free move carries the piece where the pointer puts it
    /// and its write is not refused by the body rules (ADR 0180).
    measured: bool,
    /// The surface the face landed on this frame, when a snap — and not the pointer — placed it.
    capture: Option<Capture>,
    drawables: Vec<Id>,
    targets: Vec<MoveTarget>,
    start_origin: DVec3,
    /// The pointer's parameter along the latched axis the distance is measured from.
    ///
    /// It is set when the piece is taken and re-anchored whenever the view moves under the hand, so
    /// the piece keeps the distance it already has and the camera never drags it along (N25). A
    /// multi-axis carry reads the hand's bond from [`Hand::offset`] instead, on its own plane.
    start_parameter: f64,
    /// The world point where the press met the plane of a centre or plane handle (U263).
    start_hit: DVec3,
    /// The normal of the plane a centre or plane handle drags on, captured at the press (U263).
    plane_normal: DVec3,
    delta: DVec3,
    /// A jump the hand is asking for, and how long it has been asking.
    ///
    /// The rule answers the place a drag lands, so a piece carried at an obstacle crosses it in one
    /// frame as soon as a place beyond it fits (ADR 0166). That is too eager for a hand that merely
    /// brushed a face: a board brought up to a slab would flip above it. The carry therefore holds
    /// the crossing for a moment and takes it only while the hand keeps asking (X77).
    jump: Option<(DVec3, f32)>,
    /// The delta the hand itself named last frame, before the rule answered it.
    ///
    /// A jump is an answer that changes far more than the hand did; without this the carry could
    /// only compare the answer with an absolute distance, and at a zoom where a few points of
    /// pointer travel mean a hundred millimetres every ordinary frame would read as a jump (X79).
    asked: DVec3,
    /// The document the targets and the rule were read from.
    ///
    /// A command that lands under the hand makes both stale, so the hold ends rather than committing
    /// a distance measured against a scene that is no longer there (N25).
    revision: model::Revision,
    /// The host plane a carried bound item slides on, when the single target is contact-bound (H5).
    bound: Option<BoundDrag>,
    /// Whether the single carried item carries a contact plane (H3, U214).
    ///
    /// A bound item (`bound`) slides on its host face and may jump to another; an unbound item with
    /// a plane is free until the pointer rests on an opposing allowed host face, where it previews
    /// the attachment and lands through one `node.contact.place`.
    contact: bool,
    /// The other opposing host face under the pointer, when a carried contact item would land there.
    rehost: Option<Rehost>,
    /// Whether the held handle asked to lift a bound item off its host face this frame.
    lift_attempt: bool,
    /// The valid contact-plane mate pairs under the pointer this frame (U217).
    contact_candidates: Vec<MateCandidate>,
    /// The active contact pair kept across frames with hysteresis (U217).
    contact_active: Option<MateKey>,
    /// A candidate chosen with Tab or a marker click, held while the pointer stays put (U217).
    contact_cycle: Option<(egui::Pos2, MateKey)>,
    /// Whether a multi-selection with contact planes refuses contact snapping (U217).
    contact_multi: bool,
    /// Whether the multi-selection pointer is near a contact candidate this frame (U217).
    contact_multi_near: bool,
}

/// The host a carried bound item is attached to, read once when the drag starts (H5).
#[derive(Clone, Copy, Debug)]
struct BoundDrag {
    /// The current host node.
    host: Id,
    /// The host face outward normal in world space.
    face_world: DVec3,
    /// The item's world placement when the drag started.
    start_world: Placement,
    /// The bound source plane id, for skipping the current pair as a candidate (U217).
    source_plane: model::ContactPlaneId,
    /// The bound target plane id, for skipping the current pair as a candidate (U217).
    target_plane: model::ContactPlaneId,
}

/// Another opposing allowed host face under the pointer a bound item would jump to (H5).
#[derive(Clone, Debug)]
struct Rehost {
    /// The host face under the pointer.
    host: Id,
    /// The world contact point on that face.
    point: DVec3,
    /// The outward normal of that face.
    normal: DVec3,
    /// The item placement relative to its parent the attachment computes.
    placement: Placement,
    /// The same placement in world space, for the preview.
    world: Placement,
    /// The command parameters the release will dispatch.
    place: NodeContactPlace,
    /// The world translation difference from the drag's start, for carried-delta readouts.
    delta: DVec3,
}

/// Persistent state of the translate gizmo.
#[derive(Debug, Default)]
pub(crate) struct TranslateGizmo {
    drag: Option<Drag>,
    hover: Option<MoveHandle>,
    consumed_click: bool,
    /// Where a click took a piece, until the next frame builds the hold from it.
    ///
    /// The click that takes a piece is read by the shell, after this gizmo has already run for the
    /// frame: it names the pointer here and the hold starts on the next frame, from that point, so
    /// the piece is measured where the hand took it and not where the pointer has drifted to.
    request: Option<egui::Pos2>,
    /// The camera and the viewport the last frame drew through.
    ///
    /// The carry compares them frame by frame: a camera that changed under a piece means the piece
    /// stayed where it is (X67) and the pointer has to come back to it (ADR 0156).
    last_view: Option<(Camera, egui::Rect)>,
    /// Whether a camera gesture moved the view under the piece, which the carry owes the pointer a
    /// return for once the gesture ends.
    moved_by_gesture: bool,
    /// How the last carried piece left the hand, read once by the shell (X180).
    follow_end: Option<FollowEnd>,
}

impl TranslateGizmo {
    /// Whether a drag is in progress: a handle held, or a piece carried by the pointer.
    pub(crate) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Whether a piece is carried by the pointer rather than by a held handle.
    pub(crate) fn is_following(&self) -> bool {
        self.drag.as_ref().is_some_and(|drag| drag.hold.follows())
    }

    /// Whether a physical button holds the drag, which is the one state that freezes the camera.
    ///
    /// A carried piece is not held: the viewport keeps orbiting, panning and zooming under it, and
    /// the hold re-anchors to whatever the view became (N25).
    pub(crate) fn is_held(&self) -> bool {
        self.drag.as_ref().is_some_and(|drag| !drag.hold.follows())
    }

    /// Drops the hold without writing anything, so the piece goes back where it was taken.
    ///
    /// The shell calls this when a tool takes the pointer: the object move blocks nothing, and a
    /// piece in hand is not a mode the rest of the editor has to wait for (N25).
    pub(crate) fn cancel(&mut self) {
        if self.drag.as_ref().is_some_and(|drag| drag.hold.follows()) {
            self.follow_end = Some(FollowEnd::Cancelled);
        }
        self.drag = None;
        self.request = None;
    }

    /// Takes the piece under `pointer` in hand, for the object move to carry (ADR 0151).
    ///
    /// The shell calls this after the click that named the piece has selected it; the hold itself
    /// starts on the next frame, from this point. A request that no object move picks up is
    /// dropped with the mode, so a stray click never arms a piece much later.
    pub(crate) fn grab(&mut self, pointer: egui::Pos2) {
        self.request = Some(pointer);
        self.follow_end = None;
    }

    /// Whether a grab is still waiting for the frame that takes the piece.
    pub(crate) fn has_request(&self) -> bool {
        self.request.is_some()
    }

    /// Takes how the last carried piece left the hand, leaving none behind (X180).
    pub(crate) fn take_follow_end(&mut self) -> Option<FollowEnd> {
        self.follow_end.take()
    }

    /// Where the carry's own hand is on screen, when a piece is in it.
    ///
    /// The work area draws its own pointer, so this is where the square goes: the pointer while the
    /// hand tracks the mouse, and the middle of the piece after a camera gesture put it back there
    /// (X69). A session that cannot move the system pointer — Wayland — never sees the difference.
    pub(crate) fn hand(&self) -> Option<egui::Pos2> {
        match self.drag.as_ref()?.hold {
            Hold::Following { hand, .. } if hand.displaced => Some(hand.at),
            _ => None,
        }
    }

    /// Whether this frame's pointer release belongs to a gizmo drag and must not select.
    pub(crate) fn consumed_click(&self) -> bool {
        self.consumed_click
    }

    /// The drawable ids and world delta the renderer should preview, if a drag moved something.
    pub(crate) fn preview(&self) -> Option<Preview<'_>> {
        let drag = self.drag.as_ref()?;
        if let Some(rehost) = &drag.rehost
            && let Some(from) = drag.bound.map(|bound| bound.start_world).or_else(|| start_world(drag))
        {
            return Some(Preview::Rigid { drawables: &drag.drawables, from, to: rehost.world });
        }
        if drag.delta == DVec3::ZERO {
            return None;
        }
        Some(Preview::Translation { drawables: &drag.drawables, delta: drag.delta })
    }

    /// The preview identity used to avoid re-uploading an unchanged drag.
    pub(crate) fn preview_key(&self) -> Option<PreviewKey> {
        let drag = self.drag.as_ref()?;
        if let Some(rehost) = &drag.rehost {
            let translation = rehost.world.translation();
            let rotation = rehost.world.rotation();
            return Some(PreviewKey::Rigid {
                node: drag.node,
                translation: [translation.x.to_bits(), translation.y.to_bits(), translation.z.to_bits()],
                rotation: [rotation.x.to_bits(), rotation.y.to_bits(), rotation.z.to_bits(), rotation.w.to_bits()],
            });
        }
        if drag.delta == DVec3::ZERO {
            return None;
        }
        Some(PreviewKey::Translation {
            node: drag.node,
            delta: [drag.delta.x.to_bits(), drag.delta.y.to_bits(), drag.delta.z.to_bits()],
        })
    }

    /// The host face highlighted live while a contact-carrying piece is carried (U214).
    ///
    /// It is the opposing face under the pointer a drop would attach to, or the host face a bound
    /// item slides on while the pointer stays on it; `None` when no contact is under the drag.
    #[cfg(test)]
    pub(crate) fn contact_face(&self) -> Option<(Id, DVec3, DVec3)> {
        let drag = self.drag.as_ref()?;
        if let Some(rehost) = drag.rehost.as_ref() {
            return Some((rehost.host, rehost.point, rehost.normal));
        }
        let bound = drag.bound?;
        Some((bound.host, drag.start_origin, bound.face_world))
    }

    /// The candidate keys, scores and inside flags of the current contact carry, for tests (U217).
    #[cfg(test)]
    pub(crate) fn contact_keys(&self) -> Vec<(MateKey, f64, bool)> {
        self.drag
            .as_ref()
            .map(|drag| {
                drag.contact_candidates
                    .iter()
                    .map(|candidate| (candidate.key, candidate.score, candidate.inside))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The active contact candidate identity of the current carry, for tests (U217).
    #[cfg(test)]
    pub(crate) fn contact_active_key(&self) -> Option<MateKey> {
        self.drag.as_ref().and_then(|drag| drag.contact_active)
    }

    /// Whether the carry is in the multi-selection contact refusal state, for tests (U217).
    #[cfg(test)]
    pub(crate) fn contact_multi_near(&self) -> bool {
        self.drag.as_ref().is_some_and(|drag| drag.contact_multi_near)
    }

    /// The step sentence the status bar prints while a contact-carrying piece is in hand (U214).
    pub(crate) fn contact_step(&self) -> Option<Message> {
        let drag = self.drag.as_ref()?;
        if drag.hold.follows() && (drag.contact_multi || drag.contact_multi_near) {
            return Some(Message::ContactMultiRefused);
        }
        if !drag.hold.follows() || !drag.contact {
            return None;
        }
        Some(if drag.rehost.is_some() {
            Message::ContactStepDrop
        } else if drag.bound.is_some() {
            Message::ContactStepSlide
        } else {
            Message::ContactStepCarry
        })
    }

    /// The step sentence naming the chosen host body and plane while a mate candidate is active (U217).
    pub(crate) fn contact_sentence(&self, project: &Project, lang: Lang) -> Option<String> {
        let drag = self.drag.as_ref()?;
        if drag.contact_multi_near {
            return None;
        }
        let active = drag.contact_active?;
        let candidate = contact_mate::candidate_for(&drag.contact_candidates, active)?;
        let name =
            project.node(candidate.host).map_or_else(|| candidate.host.to_string(), |node| node.name().to_owned());
        let plane = Message::ContactPlaneLabel.with(lang, [&candidate.target_plane.get().to_string()]);
        Some(Message::ContactStepNamed.with(lang, [Message::ContactStepDrop.text(lang), name.as_str(), plane.as_str()]))
    }

    /// The depth-tested planes the drag highlights: the active pair and other candidates (U217).
    pub(crate) fn contact_overlays(&self) -> Vec<PlaneOverlaySpec> {
        let Some(drag) = self.drag.as_ref() else { return Vec::new() };
        if drag.contact_active.is_some() && !drag.contact_candidates.is_empty() {
            return contact_mate::candidate_planes(&drag.contact_candidates, drag.contact_active)
                .into_iter()
                .map(|(node, plane, active)| {
                    let style = if node == drag.node {
                        PlaneOverlayStyle::Source
                    } else if active {
                        PlaneOverlayStyle::Active
                    } else {
                        PlaneOverlayStyle::Candidate
                    };
                    (node, plane, style)
                })
                .collect();
        }
        let Some(bound) = drag.bound else { return Vec::new() };
        vec![
            (drag.node, bound.source_plane, PlaneOverlayStyle::Source),
            (bound.host, bound.target_plane, PlaneOverlayStyle::Active),
        ]
    }

    /// The free-move handle under the pointer this frame, for tests (U263).
    #[cfg(test)]
    pub(crate) fn hover_handle(&self) -> Option<MoveHandle> {
        self.hover
    }

    /// The free-move handle being dragged this frame, for tests (U263).
    #[cfg(test)]
    pub(crate) fn active_handle(&self) -> Option<MoveHandle> {
        self.drag.as_ref().and_then(|drag| drag.hold.handle())
    }

    /// The world axis of the drag in progress, if any.
    ///
    /// A one-axis carry has none until the hand's travel names one, which is why the exact-distance
    /// fields appear on the frame the piece starts to move and not on the frame it is taken. A
    /// multi-axis carry has none until the delta travels along an allowed axis, and then answers the
    /// one it travels furthest along, which is the gap its fields measure (X74).
    pub(crate) fn axis(&self) -> Option<Axis> {
        self.drag.as_ref().and_then(|drag| drag.hold.axis())
    }

    /// The frame the drag in progress travels in, when it has an axis at all.
    ///
    /// It is the frame the drag was taken in, which is what the exact-distance fields measure and
    /// where a captured surface's line is drawn (U152): a turned piece's gap is measured along its
    /// own face and not along the world axis of the same name.
    pub(crate) fn axis_frame(&self) -> Option<AxisFrame> {
        let drag = self.drag.as_ref()?;
        drag.hold.axis().map(|_| drag.frame)
    }

    /// The node whose pivot anchors the drag.
    pub(crate) fn anchor(&self) -> Option<Id> {
        self.drag.as_ref().map(|drag| drag.node)
    }

    /// The placement this frame's drag would write for `node`, so the inspector shows live numbers.
    ///
    /// A drag never mutates the document: the piece moves as a preview and the release dispatches
    /// one command. The placement card reads the document, so without this answer it would print
    /// the coordinates the piece was taken at while the hand carries it somewhere else. The number
    /// the card shows is exactly the one `commit_translation` would dispatch this frame (U137).
    pub(crate) fn live_placement(&self, node: Id) -> Option<Placement> {
        let drag = self.drag.as_ref()?;
        if let Some(rehost) = &drag.rehost
            && drag.node == node
        {
            return Some(rehost.placement);
        }
        if drag.delta == DVec3::ZERO {
            return None;
        }
        let commit = commit_translation(&drag.targets, drag.delta, drag.measured).ok()??;
        commit.changes.iter().find(|change| change.node == node).map(|change| change.placement)
    }

    /// The world distance the drag has travelled so far.
    pub(crate) fn drag_delta(&self) -> DVec3 {
        self.drag.as_ref().map_or(DVec3::ZERO, |drag| drag.delta)
    }

    /// The surface this frame's drag landed on, when a snap placed it (ADR 0146).
    ///
    /// The shell draws the line where that surface stands and measures the drag's fields from it,
    /// so the picture, the numbers and the release name one surface.
    pub(crate) fn capture(&self) -> Option<Capture> {
        self.drag.as_ref().and_then(|drag| drag.capture)
    }

    /// Whether the drag's axis may carry a typed distance.
    ///
    /// A floor-bound product keeps its height and a panel never leaves its own thickness axis, so an
    /// axis the tool does not offer has no free distance to state; the fields are not offered there.
    pub(crate) fn exact_axis(&self) -> bool {
        let Some(drag) = self.drag.as_ref() else { return false };
        let Some(axis) = drag.hold.axis() else { return false };
        drag.rule.as_ref().is_none_or(|rule| rule.allows(axis.move_axis()))
    }

    /// Starts, continues or finishes a drag and returns a placement to dispatch on release.
    ///
    /// `pointer_over_widget` is true when the pointer is over the orientation widget, which owns
    /// its own clicks. The caller must run this before camera orbit and discard the pointer's click
    /// when [`Self::consumed_click`] is true.
    ///
    /// `pinned` is a distance the exact-distance fields fixed in world millimetres. It replaces the
    /// pointer for the frame, so typing a number takes the mouse out of the drag without ending it,
    /// and the release still commits the pinned distance as the one undo entry (ADR 0103).
    ///
    /// `handle_length` is the screen length of one handle, in points, from the workspace settings
    /// (U86); the drawing and the hit test are handed the same value.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn update(
        &mut self,
        ui: &Ui,
        response: &Response,
        viewport: egui::Rect,
        target: Target<'_>,
        pointer_over_widget: bool,
        pinned: Option<f64>,
        handle_length: f32,
        lang: Lang,
        place_on_enter: bool,
    ) -> Result<Option<PlacementCommit>, String> {
        self.consumed_click = false;
        let outcome = if let Some(drag) = self.drag.take() {
            match drag.hold {
                Hold::Handle(handle) => self.continue_handle(ui, viewport, target, drag, handle, pinned),
                Hold::Following { .. } => {
                    self.continue_follow(ui, response, viewport, target, drag, pinned, lang, place_on_enter)
                }
            }
        } else {
            self.begin(ui, response, viewport, target, pointer_over_widget, handle_length)
        };
        // The next frame compares the camera against this one, so the view of the frame that was
        // just drawn is the one it must keep the piece in.
        self.last_view = Some((target.camera, viewport));
        outcome
    }

    /// Carries on a held handle: the pointer's distance along the axis, or its point on the plane
    /// of a centre/plane handle, cut by the rule, and the release is the commit.
    #[allow(clippy::too_many_arguments)]
    fn continue_handle(
        &mut self,
        ui: &Ui,
        viewport: egui::Rect,
        target: Target<'_>,
        mut drag: Drag,
        handle: MoveHandle,
        pinned: Option<f64>,
    ) -> Result<Option<PlacementCommit>, String> {
        let (pointer, down, escape) = ui.input(|input| {
            (input.pointer.latest_pos(), input.pointer.primary_down(), input.key_pressed(egui::Key::Escape))
        });
        // Escape belongs to the field while a number is pinned: it returns the mouse first, and the
        // next press leaves the drag.
        if escape && pinned.is_none() {
            self.consumed_click = true;
            return Ok(None);
        }
        match handle {
            MoveHandle::Axis(axis) => {
                let (distance, capture) = match pinned {
                    // A typed distance is the maker's own number, so no snap moves it.
                    Some(pinned) => (pinned.is_finite().then_some(pinned), None),
                    None => pointer
                        .and_then(|pointer| {
                            ray_to(pointer, viewport, target.camera)
                                .closest_parameter_on_line(drag.start_origin, drag.frame.axis(axis))
                        })
                        .map(|parameter| {
                            let scalar = (parameter - drag.start_parameter).clamp(-MAX_DISTANCE_MM, MAX_DISTANCE_MM);
                            constrained_distance(drag.rule.as_ref(), axis, scalar, target.step)
                        })
                        .map_or((None, None), |(distance, capture)| (Some(distance), capture)),
                };
                if let Some(distance) = distance.filter(|distance| distance.is_finite()) {
                    let raw = drag.frame.axis(axis) * distance;
                    if let Some(bound) = drag.bound {
                        let normal_part = raw.dot(bound.face_world);
                        let projected = project_onto_plane(raw, bound.face_world);
                        drag.lift_attempt =
                            projected.length() <= 1.0e-6 && normal_part.abs() > model::CONTACT_PLANE_TOLERANCE_MM;
                        drag.delta = projected;
                        drag.capture = None;
                    } else {
                        drag.delta = raw;
                        drag.capture = capture;
                        drag.lift_attempt = false;
                    }
                    // The held drag's one-axis line: the piece, the cursor, the distance the rule
                    // allowed and the surface a snap landed it on (ADR 0168).
                    log::debug!(
                        target: "z3l::move",
                        "drag node={:?} axis={:?} piece=({:.3},{:.3},{:.3}) cursor={} distance={:.3} capture={:?}",
                        drag.node,
                        axis,
                        drag.start_origin.x + drag.delta.x,
                        drag.start_origin.y + drag.delta.y,
                        drag.start_origin.z + drag.delta.z,
                        pointer.map_or_else(|| "none".to_owned(), |at| format!("({:.1},{:.1})", at.x, at.y)),
                        distance,
                        capture.map(|capture| (capture.surface, capture.at_mm)),
                    );
                }
            }
            other => {
                if let Some(pointer) = pointer
                    && let Some(hit) =
                        plane_point(pointer, viewport, target.camera, drag.start_origin, drag.plane_normal)
                {
                    let raw = bounded(hit - drag.start_hit);
                    let axes = match other {
                        MoveHandle::Plane(normal) => {
                            let (first, second) = normal.plane_pair();
                            let mut axes = [false; 3];
                            if let Some(slot) = axes.get_mut(first.index()) {
                                *slot = true;
                            }
                            if let Some(slot) = axes.get_mut(second.index()) {
                                *slot = true;
                            }
                            axes
                        }
                        _ => target.move_kind.axes(target.project, target.selection),
                    };
                    let snapped = snap_axes(drag.frame, raw, axes, target.step);
                    let proposed = if let Some(bound) = drag.bound {
                        let normal_part = snapped.dot(bound.face_world);
                        let projected = project_onto_plane(snapped, bound.face_world);
                        drag.lift_attempt =
                            projected.length() <= 1.0e-6 && normal_part.abs() > model::CONTACT_PLANE_TOLERANCE_MM;
                        projected
                    } else {
                        drag.lift_attempt = false;
                        snapped
                    };
                    let delta = match drag.rule.as_ref() {
                        Some(rule) => {
                            let limits = rule.limits_from(drag.delta, proposed);
                            DVec3::new(limits[0].distance_mm, limits[1].distance_mm, limits[2].distance_mm)
                        }
                        None => proposed,
                    };
                    drag.delta = delta;
                    drag.capture = None;
                    log::debug!(
                        target: "z3l::move",
                        "drag node={:?} handle={:?} piece=({:.3},{:.3},{:.3}) cursor=({:.1},{:.1}) delta=({:.3},{:.3},{:.3})",
                        drag.node,
                        other,
                        drag.start_origin.x + drag.delta.x,
                        drag.start_origin.y + drag.delta.y,
                        drag.start_origin.z + drag.delta.z,
                        pointer.x,
                        pointer.y,
                        drag.delta.x,
                        drag.delta.y,
                        drag.delta.z,
                    );
                }
            }
        }
        if !down {
            self.consumed_click = true;
            if drag.bound.is_some() && drag.lift_attempt {
                return Err(ContactError::OffPlane.to_string());
            }
            let commit = commit_translation(&drag.targets, drag.delta, drag.measured)?;
            return Ok(commit);
        }
        self.drag = Some(drag);
        Ok(None)
    }

    /// Carries a piece the object move took: the pointer moves it, a click puts it down and
    /// Escape puts it back (ADR 0151).
    ///
    /// No button is held here, so the hold ends on a *click* — press and release at one place — and
    /// not on a release: the press that drops the piece is the gizmo's and never the pick's, which
    /// [`Self::consumed_click`] reports to the shell.
    #[allow(clippy::too_many_arguments)]
    fn continue_follow(
        &mut self,
        ui: &Ui,
        response: &Response,
        viewport: egui::Rect,
        target: Target<'_>,
        mut drag: Drag,
        pinned: Option<f64>,
        lang: Lang,
        place_on_enter: bool,
    ) -> Result<Option<PlacementCommit>, String> {
        // The mode is the window's one value, and it is read again here: a piece in hand whose tool
        // is switched under it goes back where it was taken, because nothing said where it goes.
        if target.move_kind != MoveKind::Object {
            self.follow_end = Some(FollowEnd::Cancelled);
            return Ok(None);
        }
        let (pointer, escape, enter) = ui.input(|input| {
            (input.pointer.latest_pos(), input.key_pressed(egui::Key::Escape), input.key_pressed(egui::Key::Enter))
        });
        // A field that holds the keyboard owns Enter, not the carry: only a key that no widget took
        // places the piece (ADR 0103, ADR 0106), so a typed gap locks its face as it always did.
        // Enter places the carried copy only when the gesture owns it (X180): on an ordinary
        // carry Enter belongs to the gap field, where it locks the typed face (ADR 0103).
        let enter = enter && place_on_enter;
        // Escape belongs to the field while a number is pinned, as it does in a held drag: the first
        // press returns the pointer and the next one puts the piece back.
        if escape && pinned.is_none() {
            self.consumed_click = true;
            self.follow_end = Some(FollowEnd::Cancelled);
            return Ok(None);
        }
        // A command that landed under the hand — an undo, a delete, a rename from the tree — moved
        // the document the targets and the rule were read from, so the piece goes back instead of
        // committing a distance measured against a scene that is no longer there (N25).
        if target.project.revision() != drag.revision {
            self.follow_end = Some(FollowEnd::Cancelled);
            return Ok(None);
        }
        let clicked = response.clicked_by(egui::PointerButton::Primary);
        let placing = clicked || enter;
        if drag.contact
            && let Some(at) = pointer
            && refresh_contact_candidates(&mut drag, &target, ui.ctx(), viewport, at, clicked)
        {
            // A click on a candidate's marker cycles the pair instead of dropping the piece (U217).
            self.consumed_click = true;
            self.drag = Some(drag);
            return Ok(None);
        }
        if drag.contact_multi
            && let Some(at) = pointer
        {
            drag.contact_multi_near = drag.targets.iter().any(|item| {
                let carries = target.project.contact_planes(item.node).is_some_and(|set| !set.is_empty());
                if !carries {
                    return false;
                }
                let start = Placement::compose(item.parent, item.start_local).unwrap_or(Placement::IDENTITY);
                !contact_mate::collect_candidates(
                    target.project,
                    target.camera,
                    viewport,
                    at,
                    item.node,
                    None,
                    None,
                    start,
                )
                .is_empty()
            });
        } else {
            drag.contact_multi_near = false;
        }
        // The piece is put down by a click or Enter whether or not the hand ever named a direction:
        // a piece taken and put back without travelling is no move, and the click still ends the
        // hold.
        if placing {
            self.consumed_click = true;
            self.follow_end = Some(FollowEnd::Placed);
            if drag.contact_multi_near {
                return Err(Message::ContactMultiRefused.text(lang).to_owned());
            }
            if let Some(rehost) = drag.rehost.clone() {
                log::info!(
                    target: "z3l::move",
                    "contact node={:?} host={:?} point=({:.3},{:.3},{:.3}) normal=({:.3},{:.3},{:.3}) delta=({:.3},{:.3},{:.3})",
                    drag.node,
                    rehost.host,
                    rehost.point.x,
                    rehost.point.y,
                    rehost.point.z,
                    rehost.normal.x,
                    rehost.normal.y,
                    rehost.normal.z,
                    drag.delta.x,
                    drag.delta.y,
                    drag.delta.z
                );
                return rehost_commit(&drag, rehost);
            }
            log::info!(
                target: "z3l::move",
                "drop node={:?} delta=({:.3},{:.3},{:.3})",
                drag.node,
                drag.delta.x,
                drag.delta.y,
                drag.delta.z
            );
            let commit = commit_translation(&drag.targets, drag.delta, drag.measured)?;
            return Ok(commit);
        }
        let Hold::Following { axis: held, follow, hand } = drag.hold else {
            return Ok(None);
        };
        let axes = target.move_kind.axes(target.project, target.selection);
        // A camera gesture is the eye's: the view slides under the piece and the piece keeps its
        // place — a panel set 200 mm from its neighbour stays 200 mm away while the maker pans
        // (X67). The document does not draw the pointer for the length of the gesture.
        let navigating = ui.input(|input| {
            input.pointer.middle_down()
                || input.pointer.secondary_down()
                || input.smooth_scroll_delta != egui::Vec2::ZERO
        });
        let camera_moved = self.last_view.is_some_and(|(camera, _)| camera != target.camera);
        let Some(pointer) = pointer else {
            self.drag = Some(drag);
            return Ok(None);
        };
        // The hand is the app's own square, not the system pointer: on a Wayland session the pointer
        // cannot be moved at all, and the work area already draws its own cursor (X40, X69). While
        // the hand tracks the mouse it *is* the mouse; once a camera gesture has put it back on the
        // piece it moves by the mouse's own movement, so dragging carries the piece 1:1 either way.
        let mut hand = hand;
        let moved = pointer - hand.seen;
        hand.seen = pointer;
        if hand.displaced && viewport.contains(pointer) {
            hand.at += moved;
        } else if hand.displaced {
            // The mouse left the work area, where the system pointer takes over again: the hand goes
            // back to it and the bond is re-read, so the piece stays where it is and nothing that is
            // hit-tested at the system pointer can disagree with the square (X70).
            hand.at = pointer;
            hand.displaced = false;
            hand.offset = None;
        } else {
            hand.at = pointer;
        }
        // The piece is held — it keeps its own distance — while the eye is moving, and on the frame
        // the hand is put back on it: a frame that moves the view must never move the piece (X67).
        let rehome = !navigating && (camera_moved || self.moved_by_gesture);
        let held_now = navigating || rehome;

        // A carried contact item previews the attachment on an opposing allowed host face under
        // the pointer instead of sliding in free space; the face and ghost follow the pointer and
        // the drop commits one `node.contact.place` (H5, U214, U217). An unbound item with a plane
        // lands the same way; a bound item keeps sliding on its own face until another would take it.
        if drag.contact && !held_now {
            refresh_contact_candidates_only(&mut drag, &target, ui.ctx(), viewport, pointer);
        }
        if let Some(rehost) = drag.rehost.clone() {
            drag.delta = rehost.delta;
            drag.capture = None;
            drag.hold = Hold::Following { axis: held, follow, hand };
            self.drag = Some(drag);
            return Ok(None);
        }

        // A piece free on two or three axes is carried on the plane its class allows through its
        // pivot: the hand's screen place, moved by the offset the click gave the pivot, meets that
        // plane at one world point, and the world difference from the pivot is the delta the document
        // answers axis by axis. A contact then stops only the axis it meets, so the other axes keep
        // carrying the piece along the face (X74).
        if let Follow::Plane { plane } = follow {
            let mut delta = drag.delta;
            let mut capture = drag.capture;
            let typed = pinned.filter(|distance| distance.is_finite());
            let mut limits = None;
            let mut hand_world = None;
            let mut proposed = drag.asked;
            // The bond is the screen offset the click gave the pivot, so the piece keeps the place it
            // hangs at in *points* and not in millimetres: a plane meets the eye at a slant, and a
            // world delta that matches the pointer's travel at the take only shrinks the piece's own
            // screen travel as the piece changes depth (X75).
            // The bond between hand and pivot is read again when it is missing: a camera gesture or
            // a pointer that left the work area clears it, and a branch that only reads an offset it
            // already has would leave the piece standing still for the rest of the carry (X80).
            let offset = hand.offset.or_else(|| {
                screen_point(target.camera, viewport, drag.start_origin + drag.delta).map(|at| at - hand.at)
            });
            if let (false, Some(offset)) = (held_now, offset)
                && let Some(hit) = plane.point(hand.at + offset, viewport, target.camera, drag.start_origin)
            {
                // The hand's whole delta lands on the step axis by axis, so a carry on the plane
                // moves in whole steps both ways; a rule that captures still answers the place.
                let free = bounded(hit - drag.start_origin);
                let free = drag.bound.map_or(free, |bound| project_onto_plane(free, bound.face_world));
                let step = target.step.millimetres_f64();
                let asked = DVec3::new(on_step(free.x, step), on_step(free.y, step), on_step(free.z, step));
                let asked = drag.bound.map_or(asked, |bound| project_onto_plane(asked, bound.face_world));
                proposed = asked;
                hand_world = Some(hit);
                // The cut is measured from where the piece stands, not from the start of the drag: a
                // piece resting on the far face of a body must not be pulled back across it when the
                // hand drifts a millimetre into the body (X84, ADR 0173).
                limits = drag.rule.as_ref().map(|rule| rule.limits_from(drag.delta, asked));
                delta = limits.map_or(asked, |limits| {
                    DVec3::new(
                        limits[Axis::X.index()].distance_mm,
                        limits[Axis::Y.index()].distance_mm,
                        limits[Axis::Z.index()].distance_mm,
                    )
                });
            }
            // A typed number is the maker's own face and neither the rule nor a snap moves it
            // (ADR 0103, N26). It pins the axis the carry measured, and the other axes stay the
            // hand's, so a gap and a slide in the same gesture do not fight. The measured axis stays
            // the pinned one while the number holds, or the card would move to another gap mid-type.
            let measured = held.or_else(|| dominant_axis(delta, axes));
            if let (Some(axis), Some(typed)) = (measured, typed) {
                match axis {
                    Axis::X => delta.x = typed,
                    Axis::Y => delta.y = typed,
                    Axis::Z => delta.z = typed,
                }
            }
            let measured = if typed.is_some() { measured } else { dominant_axis(delta, axes) };
            if !held_now {
                capture = match (typed, measured, limits) {
                    (None, Some(axis), Some(limits)) => limits[axis.index()].capture,
                    _ => None,
                };
            }
            // The gesture is over and the camera moved under the piece: put the hand back on the
            // middle of the piece, which is where a maker reaches for it (X67, X69), and read the
            // bond again there so the frame that ends the gesture carries nothing.
            if rehome {
                self.moved_by_gesture = false;
                let middle = target
                    .project
                    .world_box(drag.node)
                    .map_or(drag.start_origin, |(low, high)| (low + high) * 0.5 + delta);
                if let Some(want) = screen_point(target.camera, viewport, middle).filter(|at| viewport.contains(*at)) {
                    hand.at = want;
                    hand.displaced = true;
                    hand.offset = screen_point(target.camera, viewport, drag.start_origin + delta).map(|at| at - want);
                }
            } else if navigating && camera_moved {
                self.moved_by_gesture = true;
            }
            // A typed number is the maker's own face and is never delayed; a rule's answer that
            // crosses an obstacle in one frame is held for a moment first. The step is compared with
            // the hand's own travel, never with an absolute distance: at a zoomed-out view a few
            // points of pointer travel is a hundred millimetres, and an absolute threshold would
            // freeze the piece and let it through in bursts (X79).
            let resolved = delta;
            if typed.is_some() {
                // A typed number is the maker's own face; a crossing the hand asked for before it is
                // no longer pending, or it would fire the moment the number is released (X80).
                drag.jump = None;
            }
            // A jump is taken only once the hand has left the body it is passing: a piece held at a
            // face waits while the pointer is still over that body, and goes the frame the pointer
            // comes out on the far side. The rule answers which body that is, so the log and the hold
            // ask one question (ADR 0172).
            let waiting = drag.rule.as_ref().zip(hand_world).and_then(|(rule, point)| rule.enclosing(point));
            // A place beyond a body the piece would pass through is a crossing, whatever the hand's
            // own speed: the rule answers where the piece lands, so a quick hand leaves no frame in
            // which the piece is seen at the face (ADR 0172). Only a place the rule grants whole is a
            // crossing — an answer cut at a face *is* the face, and the piece is already seen there.
            let granted = (delta - proposed).length() <= 1.0;
            let crossing = drag.rule.as_ref().filter(|_| granted).and_then(|rule| rule.crossing(drag.delta, proposed));
            if typed.is_none() {
                let dt = ui.input(|input| input.stable_dt);
                let hand_step = (proposed - drag.asked).length();
                let (settled, jump) =
                    settled_carry(drag.delta, delta, hand_step, drag.jump, dt, waiting.is_some(), crossing.is_some());
                delta = settled;
                drag.jump = jump;
                drag.asked = proposed;
            }
            log::debug!(
                target: "z3l::move",
                "carry node={:?} piece=({:.3},{:.3},{:.3}) cursor=({:.1},{:.1}) hand={} \
                 asked=({:.3},{:.3},{:.3}) resolved=({:.3},{:.3},{:.3}) delta=({:.3},{:.3},{:.3}) \
                 typed={:?} held={held_now} offset={} jump={:?} waiting={:?} crossing={:?} contact={:?} blocked={}",
                drag.node,
                drag.start_origin.x + delta.x,
                drag.start_origin.y + delta.y,
                drag.start_origin.z + delta.z,
                hand.at.x,
                hand.at.y,
                hand_world.map_or_else(
                    || "none".to_owned(),
                    |point| format!("({:.3},{:.3},{:.3})", point.x, point.y, point.z)
                ),
                proposed.x,
                proposed.y,
                proposed.z,
                resolved.x,
                resolved.y,
                resolved.z,
                delta.x,
                delta.y,
                delta.z,
                typed,
                offset.is_some(),
                drag.jump.map(|(_, age)| age),
                waiting,
                crossing,
                limits.map(|limits| [
                    (limits[0].contact, limits[0].capture),
                    (limits[1].contact, limits[1].capture),
                    (limits[2].contact, limits[2].capture),
                ]),
                drag.rule
                    .as_ref()
                    .and_then(|rule| rule.blocked_at(proposed))
                    .map_or_else(|| "none".to_owned(), stop_text),
            );
            drag.delta = delta;
            drag.capture = capture;
            drag.hold = Hold::Following { axis: measured, follow: Follow::Plane { plane }, hand };
            self.drag = Some(drag);
            return Ok(None);
        }

        let mut offset = hand.offset;
        // The axis is named once, by the first movement of the hand past a stray point, and kept: a
        // piece that re-decided every frame would flip near 45° and its distance would restart.
        let axis = match held {
            Some(axis) => Some(axis),
            None => {
                let named = hand.at - hand.from;
                (named.length() >= NAMING_TRAVEL)
                    .then(|| named_axis(target.camera, viewport, drag.start_origin, named, axes))
                    .flatten()
                    .map(|handle| handle.axis)
            }
        };
        let Some(axis) = axis else {
            // The hand has not said which way yet, so the piece stays where it was taken.
            drag.hold = Hold::Following { axis: None, follow: Follow::Axis, hand };
            self.drag = Some(drag);
            return Ok(None);
        };
        let pivot = drag.start_origin + drag.delta;
        if offset.is_none() {
            offset = screen_point(target.camera, viewport, pivot).map(|at| at - hand.at);
        }
        let carried = match offset {
            Some(offset) if pinned.is_none() && !held_now => self.hangs_from(
                viewport,
                target.camera,
                drag.start_origin,
                drag.frame,
                axis,
                hand.at + offset,
                drag.frame.component(axis, drag.delta),
            ),
            _ => None,
        };
        // A typed distance is the maker's own number, and neither the rule nor a snap moves it: it
        // is the same branch a held handle takes, so a gap types the same in both tools (ADR 0103,
        // N26). The pointer's own answer is the only one the document's rule may cut.
        let (distance, capture) = match pinned.filter(|distance| distance.is_finite()) {
            Some(typed) => (Some(typed), None),
            None => carried
                .map(|scalar| scalar.clamp(-MAX_DISTANCE_MM, MAX_DISTANCE_MM))
                .map(|scalar| constrained_distance(drag.rule.as_ref(), axis, scalar, target.step))
                .map_or((None, None), |(distance, capture)| (Some(distance), capture)),
        };
        if let Some(distance) = distance.filter(|distance| distance.is_finite()) {
            drag.delta = drag.frame.axis(axis) * distance;
            drag.capture = capture;
        }
        // The gesture is over and the camera moved under the piece: put the *hand* back on the middle
        // of the piece, which is where a maker reaches for it. The view moved and the piece did not,
        // so this is the pointer that comes back — never the piece (X67, X69).
        if rehome {
            self.moved_by_gesture = false;
            let middle = target
                .project
                .world_box(drag.node)
                .map_or(drag.start_origin, |(low, high)| (low + high) * 0.5 + drag.delta);
            if let Some(want) = screen_point(target.camera, viewport, middle).filter(|at| viewport.contains(*at)) {
                hand.at = want;
                hand.displaced = true;
                // The bond is re-read at the new place, so the frame the hand moves carries nothing.
                hand.offset = screen_point(target.camera, viewport, drag.start_origin + drag.delta).map(|at| at - want);
            }
        } else if navigating && camera_moved {
            // The frame that ends the gesture is the one that has to remember it: the camera stops
            // moving on the very frame the hand can be put back.
            self.moved_by_gesture = true;
        }
        drag.hold = Hold::Following { axis: Some(axis), follow: Follow::Axis, hand };
        self.drag = Some(drag);
        Ok(None)
    }

    /// The distance along the axis that puts the carried piece's pivot on `want`, in viewport points.
    ///
    /// The screen place is the invariant, not the millimetres: a camera gesture, a zoom or a view
    /// preset moves the projection, and the piece slides along its axis to stay where the hand holds
    /// it. The answer is solved for, because a projection is not linear in depth: each step measures
    /// the error the piece has left on screen and takes it out with the axis' own scale there. An
    /// axis that points at the camera has no screen place to keep, so the distance is left as it is.
    ///
    /// `guess` is where the piece stands, which the first step corrects: a frame that only moved the
    /// hand is a step of a few points, and a frame that moved the camera may be a step of hundreds.
    #[allow(clippy::too_many_arguments)]
    fn hangs_from(
        &self,
        viewport: egui::Rect,
        camera: Camera,
        origin: DVec3,
        frame: AxisFrame,
        axis: Axis,
        want: egui::Pos2,
        guess: f64,
    ) -> Option<f64> {
        let mut distance = guess;
        for _ in 0..8 {
            let at = screen_point(camera, viewport, origin + frame.axis(axis) * distance)?;
            let error = want - at;
            if error.length() < 0.25 {
                break;
            }
            let (direction, per_point) = travel_frame(camera, viewport, origin + frame.axis(axis) * distance, axis)?;
            let step = f64::from(error.dot(direction)) * per_point;
            if !step.is_finite() {
                return None;
            }
            distance = (distance + step).clamp(-MAX_DISTANCE_MM, MAX_DISTANCE_MM);
        }
        distance.is_finite().then_some(distance)
    }

    /// Starts a hold: a handle taken by a press, or a piece taken by a click on its body.
    ///
    /// `pointer_over_widget` is true when the pointer is over the orientation widget, which owns its
    /// own clicks.
    fn begin(
        &mut self,
        ui: &Ui,
        response: &Response,
        viewport: egui::Rect,
        target: Target<'_>,
        pointer_over_widget: bool,
        handle_length: f32,
    ) -> Result<Option<PlacementCommit>, String> {
        self.hover = None;
        // A click that took a piece is read by the shell after this gizmo has run for its frame, so
        // the hold starts here on the next one. A request the object move no longer owns is
        // dropped, so a click never arms a piece much later.
        let request = self.request.take();
        if pointer_over_widget {
            return Ok(None);
        }
        let targets = target.targets();
        let Some(anchor) = targets.last() else {
            return Ok(None);
        };
        let Some(origin_world) = target.project.pivot_world(anchor.node) else {
            return Ok(None);
        };

        if target.move_kind == MoveKind::Object {
            let Some(at) = request else {
                return Ok(None);
            };
            let moving: Vec<Id> = targets.iter().map(|target| target.node).collect();
            // A single contact-bound item slides in its host face and may jump to another opposing
            // host face under the pointer (H5); its host plane replaces the class's carry plane and
            // the body rule, so the preview stays on the face and the write guard accepts it.
            let consider_contact = target.contact_move;
            let bound = if consider_contact && targets.len() == 1 {
                bound_drag(target.project, anchor.node, &targets[0])
            } else {
                None
            };
            // A single item carrying a contact plane lands on an opposing host face under the
            // pointer when it has no host yet (U214); the toggle lets Move ignore contact planes.
            let contact = consider_contact
                && targets.len() == 1
                && target.project.contact_planes(anchor.node).is_some_and(|set| !set.is_empty());
            let contact_multi = consider_contact
                && targets.len() > 1
                && moving.iter().any(|node| target.project.contact_planes(*node).is_some_and(|set| !set.is_empty()));
            // The rule and the snap settings are read once, when the piece is taken, exactly as a
            // held drag reads them at the press: the preview and the drop then measure one document.
            let rule = if bound.is_some() {
                None
            } else {
                target.project.move_rule_with(&moving, target.moves, Some(target.contact), Some(target.shapes))
            };
            // A piece that may travel on more than one axis is carried on the plane its class
            // allows, met where the hand is and where the pivot is: the plane is read at the take and
            // every later frame holds the piece by the offset the click gave it. A one-axis piece is
            // measured along its axis instead.
            let axes = target.move_kind.axes(target.project, target.selection);
            let follow = match bound {
                Some(bound) => Follow::Plane { plane: CarryPlane::Normal(bound.face_world) },
                None if planar(axes) => Follow::Plane { plane: CarryPlane::of(axes) },
                None => Follow::Axis,
            };
            // The grab is measured against the click and not against the frame the axis is named:
            // by then the hand has already travelled far enough to name one, and an offset read
            // there would swallow that travel and leave the piece standing still (X67).
            let offset = screen_point(target.camera, viewport, origin_world).map(|pivot| pivot - at);
            let hand = Hand { offset, ..Hand::taken(at) };
            // What was taken, by name and kind: a report names a node id the reader cannot place,
            // and the piece's own box is what every later judgement is measured from (ADR 0170).
            let taken = target.project.node(anchor.node).map_or_else(
                || "none".to_owned(),
                |node| {
                    let kind = match node {
                        model::Node::Panel(_) => "panel",
                        model::Node::Object(_) => "object",
                        model::Node::Container(container) if container.is_product() => "product",
                        model::Node::Container(_) => "container",
                        model::Node::Array(_) => "array",
                        model::Node::Camera(_) => "camera",
                        model::Node::Light(_) => "light",
                        model::Node::Instance(_) => "instance",
                        model::Node::Drilling(_) => "drilling",
                    };
                    format!("kind={kind} name={:?}", node.name())
                },
            );
            log::info!(
                target: "z3l::move",
                "take node={:?} {taken} pivot=({:.3},{:.3},{:.3}) box={:?} cursor=({:.1},{:.1}) axes={:?}",
                anchor.node,
                origin_world.x,
                origin_world.y,
                origin_world.z,
                target.project.world_box(anchor.node),
                at.x,
                at.y,
                axes
            );
            self.drag = Some(Drag {
                node: anchor.node,
                hold: Hold::Following { axis: None, follow, hand },
                // The object move keeps the world's axes: its rule answers world slots (U152, ADR 0280).
                frame: AxisFrame::WORLD,
                rule,
                measured: true,
                capture: None,
                drawables: target.drawables(),
                targets: targets.to_vec(),
                start_origin: origin_world,
                start_parameter: 0.0,
                start_hit: origin_world,
                plane_normal: DVec3::ZERO,
                delta: DVec3::ZERO,
                jump: None,
                asked: DVec3::ZERO,
                revision: target.project.revision(),
                bound,
                contact,
                rehost: None,
                lift_attempt: false,
                contact_candidates: Vec::new(),
                contact_active: None,
                contact_cycle: None,
                contact_multi,
                contact_multi_near: false,
            });
            return Ok(None);
        }

        let Some(pointer) = gizmo_pointer(ui, response) else {
            return Ok(None);
        };
        let frame = target.move_frame();
        let spec =
            HandleSpec { axes: target.move_kind.axes(target.project, target.selection), length: handle_length, frame };
        let Some(handle) = hit_move_handle(target.camera, viewport, origin_world, pointer, spec) else {
            return Ok(None);
        };
        self.hover = Some(handle);
        if !ui.input(|input| input.pointer.primary_pressed()) {
            return Ok(None);
        }

        let (parameter, start_hit, plane_normal) = match handle {
            MoveHandle::Axis(axis) => {
                let Some(parameter) =
                    ray_to(pointer, viewport, target.camera).closest_parameter_on_line(origin_world, frame.axis(axis))
                else {
                    return Ok(None);
                };
                (parameter, origin_world, frame.axis(axis))
            }
            MoveHandle::Centre => {
                let normal = target.camera.forward();
                let Some(hit) = plane_point(pointer, viewport, target.camera, origin_world, normal) else {
                    return Ok(None);
                };
                (0.0, hit, normal)
            }
            MoveHandle::Plane(normal_axis) => {
                let normal = frame.axis(normal_axis);
                let Some(hit) = plane_point(pointer, viewport, target.camera, origin_world, normal) else {
                    return Ok(None);
                };
                (0.0, hit, normal)
            }
        };

        let moving: Vec<Id> = targets.iter().map(|target| target.node).collect();
        let consider_contact = target.contact_move;
        let bound = if consider_contact && targets.len() == 1 {
            bound_drag(target.project, anchor.node, &targets[0])
        } else {
            None
        };
        let contact = consider_contact
            && targets.len() == 1
            && target.project.contact_planes(anchor.node).is_some_and(|set| !set.is_empty());
        let contact_multi = consider_contact
            && targets.len() > 1
            && moving.iter().any(|node| target.project.contact_planes(*node).is_some_and(|set| !set.is_empty()));
        // The free move is the maker's own hand: it snaps to nothing, it does not stop at a
        // neighbour and it does not stop on the floor, because control belongs to the object tool and
        // not to the hand that does not ask for it (X85, ADR 0180). The rule it does get is the
        // pointer's own distance on the axes it offers. A bound item's arrow is cut to its host face
        // instead, so the handle never carries it off the plane (H5).
        let (rule, measured) = if bound.is_some() {
            (None, false)
        } else {
            match target.move_kind {
                MoveKind::Free => (
                    target.project.move_rule_with(
                        &moving,
                        target.moves.free(),
                        Some(target.contact),
                        Some(target.shapes),
                    ),
                    false,
                ),
                MoveKind::Object => (
                    target.project.move_rule_with(&moving, target.moves, Some(target.contact), Some(target.shapes)),
                    true,
                ),
            }
        };
        self.drag = Some(Drag {
            node: anchor.node,
            hold: Hold::Handle(handle),
            frame,
            rule,
            measured,
            capture: None,
            drawables: target.drawables(),
            targets: targets.to_vec(),
            start_origin: origin_world,
            start_parameter: parameter,
            start_hit,
            plane_normal,
            delta: DVec3::ZERO,
            jump: None,
            asked: DVec3::ZERO,
            revision: target.project.revision(),
            bound,
            contact,
            rehost: None,
            lift_attempt: false,
            contact_candidates: Vec::new(),
            contact_active: None,
            contact_cycle: None,
            contact_multi,
            contact_multi_near: false,
        });
        if !ui.input(|input| input.pointer.primary_down()) {
            self.drag = None;
            self.consumed_click = true;
        }
        Ok(None)
    }

    /// Draws the handles over the viewport.
    ///
    /// The object move draws none: a piece is taken by any part of its body, so an arrow over it
    /// would name a target the tool does not have (ADR 0151).
    pub(crate) fn paint(&self, ui: &Ui, viewport: egui::Rect, target: Target<'_>, handle_length: f32) {
        if target.move_kind == MoveKind::Object {
            return;
        }
        let origin_world = if let Some(drag) = &self.drag {
            drag.start_origin + drag.delta
        } else {
            let Some(origin) = target.anchor_pivot() else {
                return;
            };
            origin
        };
        // A drag keeps the frame it was taken in, so the arrow under the hand does not jump when the
        // window's switch is pressed mid-gesture.
        let frame = self.drag.as_ref().map_or_else(|| target.move_frame(), |drag| drag.frame);
        paint_move_handles(
            ui,
            viewport,
            target.camera,
            origin_world,
            self.hover,
            self.drag.as_ref().and_then(|drag| drag.hold.handle()),
            HandleSpec { axes: target.move_kind.axes(target.project, target.selection), length: handle_length, frame },
        );
    }
}

/// The host drag state of a single contact-bound target, or `None` for a free or multi-node drag.
fn bound_drag(project: &Project, node: Id, target: &MoveTarget) -> Option<BoundDrag> {
    let binding = project.contact_host(node)?;
    let _plane = project.contact_plane(node, binding.source_plane())?;
    let host_world = project.world_placement(binding.host())?;
    let face_world = (host_world.rotation() * binding.face()).try_normalize()?;
    let start_world = Placement::compose(target.parent, target.start_local).ok()?;
    Some(BoundDrag {
        host: binding.host(),
        face_world,
        start_world,
        source_plane: binding.source_plane(),
        target_plane: binding.target_plane(),
    })
}

/// The in-plane part of a world delta, removing its component along the host face normal.
fn project_onto_plane(delta: DVec3, normal: DVec3) -> DVec3 {
    delta - normal * delta.dot(normal)
}

/// The world placement of the single carried node at the drag start, when there is one.
fn start_world(drag: &Drag) -> Option<Placement> {
    let target = drag.targets.last()?;
    Placement::compose(target.parent, target.start_local).ok()
}

/// Refreshes the contact-plane candidates of a carried piece, cycles on Tab and marker click.
///
/// Returns `true` when the click belonged to a candidate marker and cycled the pair instead of
/// dropping the piece.
fn refresh_contact_candidates(
    drag: &mut Drag,
    target: &Target<'_>,
    ctx: &egui::Context,
    viewport: egui::Rect,
    pointer: egui::Pos2,
    clicked: bool,
) -> bool {
    let Some(start) = drag.bound.map(|bound| bound.start_world).or_else(|| start_world(drag)) else {
        drag.contact_candidates.clear();
        drag.contact_active = None;
        drag.rehost = None;
        return false;
    };
    let skip = drag.bound.map(|bound| MateKey {
        host: bound.host,
        source_plane: bound.source_plane,
        target_plane: bound.target_plane,
    });
    let candidates = contact_mate::collect_candidates(
        target.project,
        target.camera,
        viewport,
        pointer,
        drag.node,
        None,
        skip,
        start,
    );
    let held = match drag.contact_cycle {
        Some((at, key)) if at.distance(pointer) <= 0.25 && candidates.iter().any(|c| c.key == key) => Some(key),
        Some(_) => {
            drag.contact_cycle = None;
            None
        }
        None => None,
    };
    let (mut active, marker_cycle) = if let Some(key) = held {
        (Some(key), false)
    } else if candidates.len() > 1 {
        let forward = ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
        let backward = ctx.input_mut(|input| input.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab));
        let selected = if forward || backward {
            let cycled = contact_mate::cycle_candidate(&candidates, drag.contact_active, if backward { -1 } else { 1 });
            drag.contact_cycle = cycled.map(|key| (pointer, key));
            cycled
        } else {
            contact_mate::select_candidate(&candidates, drag.contact_active)
        };
        if clicked && contact_mate::marker_hit(&candidates, pointer) {
            let cycled = contact_mate::cycle_candidate(&candidates, selected, 1);
            drag.contact_cycle = cycled.map(|key| (pointer, key));
            (cycled, true)
        } else {
            (selected, false)
        }
    } else {
        (contact_mate::select_candidate(&candidates, drag.contact_active), false)
    };
    if !marker_cycle && clicked {
        // A click on the plane itself keeps the selected pair and lets the release commit it.
        active = contact_mate::select_candidate(&candidates, active);
    }
    drag.contact_candidates = candidates;
    drag.contact_active = active;
    drag.rehost = active.and_then(|key| {
        let candidate = contact_mate::candidate_for(&drag.contact_candidates, key)?;
        Some(Rehost {
            host: candidate.host,
            point: candidate.point,
            normal: candidate.normal,
            placement: candidate.local,
            world: candidate.world,
            place: candidate.place.clone(),
            delta: candidate.world.translation() - start.translation(),
        })
    });
    marker_cycle
}

/// Recomputes the candidates without consuming clicks or cycling, for the pointer-follow pass.
fn refresh_contact_candidates_only(
    drag: &mut Drag,
    target: &Target<'_>,
    ctx: &egui::Context,
    viewport: egui::Rect,
    pointer: egui::Pos2,
) {
    let Some(start) = drag.bound.map(|bound| bound.start_world).or_else(|| start_world(drag)) else {
        drag.contact_candidates.clear();
        drag.contact_active = None;
        drag.rehost = None;
        return;
    };
    let skip = drag.bound.map(|bound| MateKey {
        host: bound.host,
        source_plane: bound.source_plane,
        target_plane: bound.target_plane,
    });
    let candidates = contact_mate::collect_candidates(
        target.project,
        target.camera,
        viewport,
        pointer,
        drag.node,
        None,
        skip,
        start,
    );
    let held = match drag.contact_cycle {
        Some((at, key)) if at.distance(pointer) <= 0.25 && candidates.iter().any(|c| c.key == key) => Some(key),
        Some(_) => {
            drag.contact_cycle = None;
            None
        }
        None => None,
    };
    let active = if let Some(key) = held {
        Some(key)
    } else if candidates.len() > 1 {
        let forward = ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
        let backward = ctx.input_mut(|input| input.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab));
        if forward || backward {
            let cycled = contact_mate::cycle_candidate(&candidates, drag.contact_active, if backward { -1 } else { 1 });
            drag.contact_cycle = cycled.map(|key| (pointer, key));
            cycled
        } else {
            contact_mate::select_candidate(&candidates, drag.contact_active)
        }
    } else {
        contact_mate::select_candidate(&candidates, drag.contact_active)
    };
    drag.contact_candidates = candidates;
    drag.contact_active = active;
    drag.rehost = active.and_then(|key| {
        let candidate = contact_mate::candidate_for(&drag.contact_candidates, key)?;
        Some(Rehost {
            host: candidate.host,
            point: candidate.point,
            normal: candidate.normal,
            placement: candidate.local,
            world: candidate.world,
            place: candidate.place.clone(),
            delta: candidate.world.translation() - start.translation(),
        })
    });
    let _ = active;
}

/// Packs a rehost preview into the one `node.contact.place` commit the shell dispatches.
fn rehost_commit(drag: &Drag, rehost: Rehost) -> Result<Option<PlacementCommit>, String> {
    let changes = vec![PlacementChange { node: drag.node, placement: rehost.placement }];
    Ok(Some(PlacementCommit { changes, measured: true, contact: Some(ContactPlaceCommit { place: rehost.place }) }))
}

/// How much further than the hand the rule's answer may move before the carry calls it a jump, in
/// millimetres.
///
/// The hand's own travel is the measure, not an absolute step: at a zoomed-out view a few points of
/// pointer travel is a hundred millimetres, and an absolute threshold read every ordinary frame as a
/// jump, which froze the piece and let it through in bursts. An answer that moves no further than
/// the hand plus this margin is travel (X79).
const JUMP_MM: f64 = 15.0;

/// How long the hand must keep asking for a jump before the piece takes it, in seconds.
///
/// A sixth of a second is under the time it takes to read the jump, and long enough that a hand
/// passing over a face never flips the piece: the maker sees it rest on the face and only a
/// continuing pull carries it across.
const JUMP_HOLD: f32 = 0.12;

/// A carried delta after the jump hold: where the piece goes this frame, and the request it keeps.
///
/// A jump is the rule's answer changing further than the hand itself travelled, past [`JUMP_MM`]:
/// the hand moved a millimetre and the answer moved a face's thickness, which is a crossing and not
/// travel. The previous delta holds until the same request has been asked for [`JUMP_HOLD`] seconds;
/// a hand that asks for something else, or stops asking, clears the request and the piece follows it
/// at once.
fn settled_carry(
    previous: DVec3,
    asked: DVec3,
    hand_step: f64,
    pending: Option<(DVec3, f32)>,
    dt: f32,
    waiting: bool,
    crossing: bool,
) -> (DVec3, Option<(DVec3, f32)>) {
    let step = (asked - previous).length();
    let leaps = step.is_finite() && step > hand_step + JUMP_MM;
    if !crossing && !leaps {
        return (asked, None);
    }
    // The hand is still over the body the piece would cross: the piece stays on the face it reached
    // and the request keeps no age, so the wait does not turn into a head start. The cursor crossing
    // the body's thickness is the owner's own answer to when a crossing may be taken (ADR 0172).
    if waiting {
        return (previous, Some((previous, 0.0)));
    }
    // A crossing is held from the frame it is first asked for, whatever the hand does next: a quick
    // hand that jumps past a whole body in one frame still sees the piece rest on the face first.
    let (held, age) = pending.unwrap_or((previous, 0.0));
    let age = if age.is_finite() { age + dt } else { dt };
    if age >= JUMP_HOLD { (asked, None) } else { (held, Some((held, age))) }
}

/// The carried delta rounded on each allowed frame axis to the workspace's move step (U263).
fn snap_axes(frame: AxisFrame, delta: DVec3, axes: [bool; 3], step: Length) -> DVec3 {
    let step_mm = step.millimetres_f64();
    let mut out = DVec3::ZERO;
    for axis in Axis::ALL {
        if !axes.get(axis.index()).copied().unwrap_or(false) {
            continue;
        }
        let component = frame.component(axis, delta);
        out += frame.axis(axis) * on_step(component, step_mm);
    }
    out
}

/// The distance a drag may travel, and the surface it landed on: the pointer's own distance, cut by
/// the document's rule of the tool.
///
/// The rule, and the snap settings inside it, were read from the workspace and the document when the
/// drag started and the document still holds those placements, so the preview and the release read
/// the same answer. The free move's rule snaps to nothing, so its distance is the pointer's own
/// micrometre travel up to the first surface in the way.
fn constrained_distance(rule: Option<&MoveRule>, axis: Axis, distance: f64, step: Length) -> (f64, Option<Capture>) {
    // The step is taken first and the document is asked about the place it landed on, so a surface
    // that captures the drag still wins over the grid (U151, ADR 0279).
    let landed = on_step(distance, step.millimetres_f64());
    rule.map_or((landed, None), |rule| {
        let limit = rule.limit(axis.move_axis(), landed);
        (limit.distance_mm, limit.capture)
    })
}

/// A proposed world delta kept inside the distance a drag may travel along any axis.
///
/// The pointer meets a plane at one point, and a ray that grazes that plane meets it very far away:
/// a view barely above the floor would otherwise throw the piece kilometres on one frame. The bound
/// is the one the one-axis carry takes, so both tools stop at the same distance.
/// What stopped a drag, written as the log's own field: the part with its kind and world box, or the
/// workspace's floor, which has neither (X70, X87, ADR 0170, ADR 0177).
fn bounded(delta: DVec3) -> DVec3 {
    let inside = |value: f64| value.clamp(-MAX_DISTANCE_MM, MAX_DISTANCE_MM);
    DVec3::new(inside(delta.x), inside(delta.y), inside(delta.z))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::f64::consts::FRAC_PI_2;

    use egui::Pos2;
    use geom::DQuat;
    use model::{ClassCode, Envelope, MoveSettings, PanelNominalSize, Placement};
    use testkit::{millimetres, sample_project};
    use units::Length;

    use super::*;
    use crate::gizmo_math::move_targets;

    fn viewport() -> egui::Rect {
        egui::Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(800.0, 600.0))
    }

    #[test]
    fn a_jump_is_held_until_the_hand_keeps_asking_for_it() {
        // X77: the rule answers the place a drag lands, so a piece carried at a slab crosses it in
        // one frame as soon as a place beyond it fits. The carry holds that crossing for a moment,
        // so a hand that merely brushed the face does not flip the piece over it.
        let start = DVec3::ZERO;
        let past = DVec3::new(400.0, 0.0, 0.0);
        let (settled, pending) = settled_carry(start, past, 1.0, None, 0.016, false, false);
        assert_eq!(settled, start, "the first frame asks: the piece stays at the face");
        let pending = pending.expect("the request is kept");
        let (settled, pending) = settled_carry(start, past, 0.5, Some(pending), 0.05, false, false);
        assert_eq!(settled, start, "a tenth of a second is still a pause");
        let (settled, pending) = settled_carry(start, past, 0.5, pending, 0.08, false, false);
        assert_eq!(settled, past, "a sixth of a second takes the place the hand kept naming");
        assert!(pending.is_none(), "and the request is spent");

        // A hand that travelled that far itself is travel, not a jump — however far the answer is.
        let (settled, _) = settled_carry(start, past, 400.0, None, 0.016, false, false);
        assert_eq!(settled, past, "the piece follows a hand that travelled the distance");
        // An ordinary step of a few millimetres is never a jump.
        let step = DVec3::new(3.0, 0.0, 0.0);
        assert_eq!(settled_carry(start, step, 3.0, None, 0.016, false, false).0, step);
    }

    #[test]
    fn a_crossing_is_held_even_when_the_hand_is_quick() {
        // X83: the previous test's jump was recognised by comparing the answer with the hand's own
        // travel, so a hand that crossed a body's whole thickness in one frame was read as ordinary
        // travel and the piece passed the face without ever being seen on it. A crossing named by the
        // rule is held whatever the hand did, and the hand being over the body holds it further.
        let start = DVec3::ZERO;
        let past = DVec3::new(600.0, 0.0, 0.0);
        let (settled, pending) = settled_carry(start, past, 600.0, None, 0.016, false, true);
        assert_eq!(settled, start, "the piece rests on the face the path crosses");
        let pending = pending.expect("the crossing is kept");
        let (settled, _) = settled_carry(start, past, 0.2, Some(pending), 0.05, false, true);
        assert_eq!(settled, start, "a tenth of a second is still the face");

        // The hand is still over the body: the wait does not run, and keeps no head start.
        let (settled, pending) = settled_carry(start, past, 0.2, None, 0.5, true, true);
        assert_eq!(settled, start, "the hand is over the body: the piece holds the face");
        let pending = pending.expect("the request is kept");
        assert_eq!(pending.1, 0.0, "and it keeps no age");
        let (settled, pending) = settled_carry(start, past, 0.2, Some(pending), 0.5, true, true);
        assert_eq!(settled, start, "half a second over the body is still the face");
        // The cursor comes out on the far side, the hold runs, and the piece goes.
        let (settled, _) = settled_carry(start, past, 0.2, pending, JUMP_HOLD, false, true);
        assert_eq!(settled, past, "the frame the hand comes out, the crossing is taken");
        // A path that crosses nothing follows the hand at once, however far it goes.
        let (settled, _) = settled_carry(start, past, 600.0, None, 0.016, false, false);
        assert_eq!(settled, past, "no body on the road: the piece follows");
    }

    fn origin_screen(camera: Camera) -> Pos2 {
        crate::gizmo_math::screen_point(camera, viewport(), camera.target()).expect("the target is in front")
    }

    fn move_target(node: u64, parent_rotation: DQuat, start_local: Placement) -> MoveTarget {
        MoveTarget {
            node: Id::new(node).expect("id"),
            start_local,
            parent: Placement::new(DVec3::ZERO, parent_rotation).expect("placement"),
            pivot_local: DVec3::ZERO,
        }
    }

    #[test]
    fn a_world_delta_is_converted_into_a_rotated_parent_frame() {
        let target = move_target(2, DQuat::from_rotation_z(FRAC_PI_2), Placement::IDENTITY);
        let commit =
            commit_translation(&[target], DVec3::new(10.0, 0.0, 0.0), true).expect("valid placement").expect("a move");
        assert_eq!(commit.changes.len(), 1);
        let change = commit.changes[0];
        let expected = DVec3::new(0.0, -10.0, 0.0);
        assert!(
            (change.placement.translation() - expected).length() < 1.0e-9,
            "translation was {:?}",
            change.placement.translation()
        );
        assert_eq!(change.placement.rotation(), Placement::IDENTITY.rotation());
    }

    #[test]
    fn a_batch_moves_a_selection_rigidly_across_different_parents() {
        let turned = Placement::new(DVec3::new(500.0, 0.0, 0.0), DQuat::from_rotation_z(FRAC_PI_2)).expect("placement");
        let targets = [
            move_target(2, DQuat::IDENTITY, Placement::IDENTITY),
            move_target(
                3,
                turned.rotation(),
                Placement::new(DVec3::new(1.0, 2.0, 3.0), DQuat::IDENTITY).expect("placement"),
            ),
        ];
        let commit = commit_translation(&targets, DVec3::new(10.0, 4.0, 0.0), true).expect("valid").expect("a move");
        assert_eq!(commit.changes.len(), 2);
        assert_eq!(commit.changes[0].node, Id::new(2).expect("id"));
        assert_eq!(commit.changes[1].node, Id::new(3).expect("id"));

        // Every node receives the same world delta, expressed in its own parent frame.
        for (change, target) in commit.changes.iter().zip(targets) {
            let world_before = target.parent.transform_point(target.start_local.translation());
            let world_after = target.parent.transform_point(change.placement.translation());
            assert!(
                (world_after - world_before - DVec3::new(10.0, 4.0, 0.0)).length() < 1.0e-9,
                "world shift was {:?}",
                world_after - world_before
            );
        }
    }

    #[test]
    fn a_zero_delta_or_a_rounded_out_delta_dispatches_nothing() {
        let target = move_target(2, DQuat::IDENTITY, Placement::IDENTITY);
        assert_eq!(commit_translation(&[target], DVec3::ZERO, true).expect("no error"), None);
        assert_eq!(commit_translation(&[target], DVec3::new(1.0e-7, 0.0, 0.0), true).expect("no error"), None);
        assert_eq!(commit_translation(&[], DVec3::new(1.0, 0.0, 0.0), true).expect("no error"), None);
    }

    /// A `600 x 560 x 720` millimetre base cabinet at `x` millimetres, on the floor.
    fn add_cabinet(project: &mut model::Project, x: i64) -> Id {
        let root = project.root().id();
        let envelope = Envelope::new(millimetres(600), millimetres(560), millimetres(720)).expect("a valid envelope");
        let placement = Placement::IDENTITY
            .with_translation(millimetres(x), Length::ZERO, Length::ZERO)
            .expect("a floor placement");
        let class: ClassCode = "10.01.01".parse().expect("a base cabinet");
        project.add_product(root, "Cabinet", class, envelope, placement).expect("a product")
    }

    #[test]
    fn a_furniture_drag_stops_at_contact_and_the_release_lands_there() {
        let mut project = sample_project();
        let cabinet = add_cabinet(&mut project, 0);
        let neighbour = add_cabinet(&mut project, 1000);
        // The pointer pulls 1000 mm, the neighbour's wall is at 1000: the drag keeps 400.
        let rule = project.move_rule(&[cabinet], MoveSettings::default(), None).expect("an object drag");
        let (distance, capture) = constrained_distance(Some(&rule), Axis::X, 1000.0, Length::ZERO);
        assert_eq!(distance, 400.0);
        assert_eq!(capture, None, "a stop is the contact's, not a snap's");

        // The release commits exactly the previewed distance, so the preview is no lie.
        let targets = move_targets(&project, &[cabinet]);
        let commit = commit_translation(&targets, Axis::X.direction() * distance, true)
            .expect("a valid placement")
            .expect("the drag moved the cabinet");
        assert_eq!(commit.changes.len(), 1, "one drag is one placement and one undo entry");
        let moved = commit.changes[0].placement.translation();
        assert!((moved - DVec3::new(400.0, 0.0, 0.0)).length() < 1.0e-9, "was {moved:?}");
        assert!((moved.x + 600.0 - 1000.0).abs() < 1.0e-9, "the cabinet's far face touches the neighbour's");
        assert_eq!(project.origin_world(neighbour), Some(DVec3::new(1000.0, 0.0, 0.0)));
    }

    #[test]
    fn the_free_move_keeps_its_distance_and_does_not_stop_at_a_neighbour() {
        // No snapping and no grid is the free tool's, and no contact either: the bodies of the
        // document measure the object tool, not the hand that asks for nothing (ADR 0180).
        let mut project = sample_project();
        let loose = Id::new(2).expect("id");
        assert_eq!(
            constrained_distance(None, Axis::X, 97.4, Length::ZERO),
            (97.4, None),
            "no rule is the pointer's own travel"
        );
        let free =
            project.move_rule(&[loose], MoveSettings::default().free(), None).expect("a loose board is still measured");
        assert_eq!(
            constrained_distance(Some(&free), Axis::Y, 97.4, Length::ZERO),
            (97.4, None),
            "and it snaps to nothing"
        );
        // A third board beside the sample shelf is carried straight through it: nothing stands in a
        // free move's way.
        let root = project.root().id();
        let beside = project
            .add_panel(
                root,
                "Beside",
                PanelNominalSize::new(millimetres(100), millimetres(100)).expect("a small board"),
                None,
                millimetres(18),
                Placement::IDENTITY.with_translation(millimetres(900), Length::ZERO, Length::ZERO).expect("a place"),
            )
            .expect("a board beside the sample ones");
        let free =
            project.move_rule(&[beside], MoveSettings::default().free(), None).expect("the board has a contact rule");
        assert_eq!(
            constrained_distance(Some(&free), Axis::X, -500.0, Length::ZERO),
            (-500.0, None),
            "it passes the shelf instead of stopping at it"
        );
    }

    #[test]
    fn the_free_move_keeps_its_three_axes_and_no_control_at_all() {
        // The free tool draws all three arrows whatever the piece is (ADR 0151) and measures nothing:
        // it is the maker's own hand, so a body goes where the pointer puts it — below the floor and
        // through a neighbour — and only the object tool obeys the document's rules (ADR 0180).
        let project = sample_project();
        let loose = Id::new(2).expect("id");
        let free = project.move_rule(&[loose], MoveSettings::default().free(), None).expect("a loose board is carried");
        assert_eq!(free.axes(), [true, true, true], "the free move refuses no axis");
        let down = free.limit(model::MoveAxis::Z, -500.0);
        assert_eq!(down.distance_mm, -500.0, "the floor does not stop the free move");
        assert_eq!(down.contact, None, "and nothing is reported as standing in the way");
        assert_eq!(
            stop_text(model::Stop::Floor),
            "Some(Floor)",
            "the log still names the floor the object tool stops on"
        );
    }

    #[test]
    fn a_snapped_drag_reports_the_surface_the_release_lands_on() {
        // Two cabinets 400 mm apart. A 398 mm drag would leave a 2 mm gap, and the contact alone
        // would have stopped it at 400 a few frames later; the snap closes the gap under the hand
        // and says which surface it met, so the shell can draw the line and measure the field from
        // it (ADR 0146).
        let mut project = sample_project();
        let cabinet = add_cabinet(&mut project, 0);
        let neighbour = add_cabinet(&mut project, 1000);
        let rule = project.move_rule(&[cabinet], MoveSettings::default(), None).expect("an object drag");
        let (distance, capture) = constrained_distance(Some(&rule), Axis::X, 398.0, Length::ZERO);
        assert_eq!(distance, 400.0, "the drag jumps the 2 mm gap");
        let capture = capture.expect("a frame face captured it");
        assert_eq!(capture.at_mm, 1000.0);
        assert_eq!(capture.end, model::SnapEnd::High);
        assert_eq!(capture.surface, model::SnapSurface::Frame(neighbour));
    }

    #[test]
    fn a_parallel_axis_ray_has_no_start_parameter() {
        let camera = Camera::default();
        let origin = camera.target();
        let pointer = origin_screen(camera);
        let ray = ray_to(pointer, viewport(), camera);
        assert!(ray.closest_parameter_on_line(origin, ray.direction()).is_none());
    }
}
