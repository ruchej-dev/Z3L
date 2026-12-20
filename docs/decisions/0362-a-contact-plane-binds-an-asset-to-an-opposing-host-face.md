# 0362. A contact plane binds an asset to an opposing host face

- Status: Accepted
- Date: 2026-12-20

## Context

T22 gave a class a `contact` set and host prefixes, but an asset had no local geometry for its
contact and a scene had no binding to the face it rests on. A pendant could name "ceiling or
underside" yet float freely in Z, a handle could name a facade face yet slide nowhere, and moving a
cabinet left its attached props behind.

## Decision

- **Record.** `ContactPlane` (`crates/model/src/contact.rs`) is a node-local record: `origin` in
  whole micrometres, a unit outward `normal`, an optional `support` outline in the local plane and an
  optional closed `cutline` contour. It is stored in the reserved `contact.plane` property as
  structured data validated on every write and load, and a part document's root may carry one so a
  catalogue asset brings its contact geometry. Commands `node.contact_plane.set` and
  `node.contact_plane.clear` author it; clearing also drops the host binding.
- **Host binding.** `ContactHost` is stored in `contact.host`: the host node id, the host-local face
  outward normal, the signed face offset from the host origin, the 2D contact coordinates `u`/`v`
  in the face basis, and the item's rotation in the host frame. `node.contact.place` computes the
  placement and binding from a world face point and face normal and writes both in one revision and
  one undo entry; `contact_place_attachment` is the read-only preview of the same computation.
  `node.contact.detach` clears the binding and keeps the placement; the placement card shows the
  host and a Detach button when bound.
- **Normal and host rules.** A host face is accepted only when its outward normal opposes the item's
  contact normal within `MAX_CONTACT_TILT_MILLIDEGREES` (15°), the item's class accepts the host
  class through the `host` prefixes, and the host is neither the item nor inside its subtree. The
  item's normal is aligned to the opposite of the host normal by the shortest turn, which keeps its
  yaw around the normal. The face basis is deterministic: the local axis least aligned with the face
  normal, then `face × e1`.
- **Motion.** `Project::set_node_placement` and `set_node_placements` validate a bound item's
  proposal: the contact point must remain on its host face plane within `CONTACT_PLANE_TOLERANCE_MM`
  (0.05 mm) and the normal must keep opposing the face; sliding along the plane and turning about the
  normal update `u`/`v` and the local rotation, while lifting (`OffPlane`) or tilting
  (`NonOpposing`) is refused and writes nothing. Moving the host re-derives every bound item's
  placement from its binding in the same revision, so the host carries its attached items with it
  and one undo restores both.
- **Insertion and free placement.** The insertion arm carries the record's class and, when its part
  document has one, its `ContactPlane`; it accepts only an opposing face and allowed host, and its
  ghost placement is derived from the plane origin and normal. `catalogue.insert` stores the plane
  and the host binding with the new instance. An asset without a plane stays freely placed.

## Consequences

- An attached prop cannot be left floating in free Z; detach first to place it freely.
- The host binding is document data, so saving and loading round-trips the contact plane, the host
  node, its face and the 2D coordinates, and host motion survives a reopen.
- The cutline contour travels with the contact plane for a later cutline-derived cutout (H4); this
  change only stores and validates it.
