# 0369. A contact plane and its host are picked from the placement card

- Status: Accepted
- Date: 2026-12-20

## Context

H3 gave a node a `ContactPlane` record and a host binding, and H4 derived a cutout from its cutline,
but `node.contact_plane.set`, `node.contact_plane.clear` and `node.contact.place` were reachable
only through the API. The placement card showed a host only once one already existed, the translate
tool let a bound item preview a lift it refused only at the release, and deleting a host left its
bound items with a dangling binding that made their next move fail with a non-finite host error.

## Decision

- **Contact section.** The placement card always shows its Contact plane section for a placed node:
  the plane's origin and normal summary, *Set contact plane*, *Flip normal*, *Place on contact*,
  *Clear contact plane* and — when bound — the host name and *Detach from host*. The buttons
  dispatch `node.contact_plane.set`, `node.contact_plane.clear`, `node.contact.place` and
  `node.contact.detach` as before; one action is one revision and one undo entry.
- **Plane pick.** *Set contact plane* arms a one-shot gesture (`Editor::arm_contact_plane`). A hover
  over the selected object's surface previews the plane, and a click stores the picked point and
  outward face normal converted into the node's local frame, or the negated normal when *Flip
  normal* is ticked. A click elsewhere refuses with a sentence and keeps the arm; Escape drops it
  with no write. The preview is shell paint, not the session overlay, because the plane is not a
  node id.
- **Host pick.** *Place on contact* arms the host-face gesture only when a plane exists. The hover
  probes a face whose outward normal opposes the plane within tolerance and whose host class the
  item may use; a valid face previews the face and the item's ghost, and the click writes
  `node.contact.place` in one revision. A non-opposing face, a forbidden host or a missing plane is a
  readable refusal and writes nothing.
- **Bound drag.** A single contact-bound item carried by the translate tool slides in its host face
  plane: the camera plane is replaced by the host face plane, so the preview stays on the face and
  the release accepts it. When the pointer probes another opposing allowed host face, the item
  previews that attachment as a rigid placement (face highlight plus ghost) and the release writes
  one `node.contact.place`, so the new placement and binding are one undo entry. A free-move handle
  whose direction would only lift the item off its host face is refused with the `OffPlane` sentence
  and writes nothing. A multi-selection keeps the write guard; blending two host planes in one drag
  is not offered.
- **Host removal.** `remove_node`/`remove_nodes` call `Project::detach_hosts_leaving` before
  detaching the targets: every surviving item bound to a removed host (or a node in its removed
  subtree) loses `contact.host` and a stale `contact.cutout` link in the same revision, and keeps
  its placement. One undo restores both the host and its bindings.
- **Inventory and surfaces.** `node.contact_plane.set`, `node.contact_plane.clear` and
  `node.contact.place` move from `Api` to `Card`; no new icon, key, ribbon cell or context-menu row
  is added. No schema bump: the records and commands are the ones H3/H4 introduced.

## Consequences

- A maker can author a contact plane on an object, flip its normal, attach it to a host face, slide
  it on that face, jump it to another opposing host face, detach it and clear the plane without the
  API or command line.
- Deleting a host no longer leaves a dangling binding; surviving items stand where they were and are
  free again.
- A bound item in a multi-selection still relies on the placement write guard for its host rule, and
  the exact-distance fields are not meaningful for a rehost preview; both are recorded as accepted
  limits rather than hidden behaviour.
