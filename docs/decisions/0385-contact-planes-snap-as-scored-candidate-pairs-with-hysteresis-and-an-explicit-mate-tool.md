# 0385. Contact planes snap as scored candidate pairs with hysteresis and an explicit mate tool

- Status: Accepted
- Date: 2026-12-21

## Context

U215 gave a body a set of contact planes and `model::mate_planes`, and U216 gave it a shared panel
and a quiet depth-tested highlight. Carrying or turning a piece near a neighbour with several planes
still left the active pair ambiguous: the old carry probed only the face directly under the pointer
and mated only the primary source plane, did not cycle competing pairs, had no gate that let a maker
ignore contact planes, and had no explicit two-plane mate tool. The owner asked for the chosen pair
to be plain before the commit, for hysteresis and candidate cycling, and for Rotate to snap a free
piece magnetically.

## Decision

- **Candidate pairs.** `app/src/contact_mate.rs` collects valid `(source, target)` pairs between the
  moving body's plane set and every other node's target planes within a 48 pt pointer catch radius.
  Each pair is validated by `Project::contact_attachment` (class rule, host tree and plane presence),
  slides to the pointer's ray intersection on the target plane, and scores as
  `screen_distance_pts + 0.25 * minimal_rotation_deg + 0.05 * minimal_translation_mm`.
- **Hysteresis and cycling.** The active pair stays active unless a rival beats it by 28 %
  (`CONTACT_HYSTERESIS = 0.28`), inside the requested 25–30 % band. A tie of equally scored pairs
  does not snap until the pointer lies inside one of them. `Tab`/`Shift+Tab` and clicking a
  candidate's marker cycle the sorted candidates, and the cycled pair is held while the pointer stays
  put. The marker sits 14 pt above-right of the target plane's projected origin so its click does not
  collide with the plane under the pointer.
- **Preview and binding.** The active pair and the source plane are depth-tested source drawables in
  the scene's plane pass (`PlaneOverlayStyle::{Source, Active, Candidate}`), with a quiet fill for
  source/active and an outline only for other candidates; no always-on-top face wash is painted. The
  status sentence names the chosen body and plane and keeps the existing step phrase. The drop
  dispatches one existing `node.contact.place` (placement and binding) in one undo entry; leaving the
  catch zone clears the preview and Escape cancels without a revision.
- **Toggles.** `GizmoSettings::contact_move` and `GizmoSettings::contact_rotate` default on and are
  view/workspace state, exposed as one `Consider contact planes` checkbox in the floating view
  cluster when a Move or Rotate tool is active and as two named rows in Settings › View. With a
  toggle off Move ignores contact planes and Rotate neither locks a bound item nor magnetically
  snaps; composition with the write guard is unchanged.
- **Explicit mate tool.** The Furniture tab's `furniture.contact` group gains *Mate by contact*
  (`contact.mate` atom in the inventory, artwork `scene/contact-mate`): a first click picks the
  moving selected body's source plane (`ContactTarget::MateSource`), a second click confirms a
  target plane on another body (`ContactTarget::MateTarget`) through the same scored candidates and
  one `node.contact.place`. It uses `model::mate_planes` with zero spin: anti-parallel normals, a
  same-direction pair flips 180° about the source plane's `u` axis, any other pair takes the shortest
  arc, and the rotation is deterministic and leaves spin free for the later bound turn. Multi-selection
  is refused with `ContactMateSingle` or `ContactMultiRefused` and writes nothing.
- **Rotate.** A bound item keeps the existing spin-about-normal lock and held/named rings. An unbound
  body with planes and the toggle on magnetically snaps while a ring turns its source normal within
  the 15° contact tilt of opposing a nearby target plane (within 260 mm and 120 mm of the plane); the
  snap corrects the ring angle to the exact anti-parallel orientation, highlights both planes
  depth-tested and names the target, and the release writes the snapped placement in one undo entry.

## Consequences

- Contact-plane snapping is one candidate model shared by Move, Rotate's magnetic snap and the
  explicit mate tool; no document fields were added beyond the existing plane set and binding.
- A user can turn contact consideration off per tool without changing a binding or a document fact;
  the explicit mate tool remains deterministic and independent of scoring ties.
- Multi-selection never snaps through contact planes: the attempt is refused with a sentence rather
  than half-binding one body. This is recorded as a deliberate limit (the alternative, binding the
  lead and moving the rest rigidly, was not taken).
- UI audit before/after, both themes and screenshot evidence live in `plan/notes/U217.md`.
