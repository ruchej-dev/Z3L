# 0383. Contact planes are a per-body frame set and a pair mate

- Status: Accepted
- Date: 2026-12-21

## Context

H3 stored one `contact.plane` per node and `contact.host` named only a host node and face. A cube
needs a top, a bottom and a side plane at once, a host with several planes cannot be named
unambiguously by a face alone, and mating two planes needs one deterministic rule shared by the
attachment, the preview and the later mate tool (U215).

## Decision

- **Plane set.** A node or part root carries `ContactPlane` records in the `contact.planes`
  structured property as a validated `ContactPlanes` set. Each plane has a stable `ContactPlaneId`,
  local `origin` in micrometres, unit outward `normal`, a right-handed tangent frame `(u, v)` with
  `v = normal × u`, optional support outline, optional closed cutline and an optional `primary` flag.
  The set admits at most 32 unique ids and at most one primary; a body with no flagged plane still
  answers its first plane as the primary choice for insertion.
- **Commands.** `node.contact_plane.add`, `.set`, `.remove` and `.primary` each validate their record
  and spend one revision and one undo entry; `.clear` removes the whole set. Removing a plane
  detaches every binding that named it as source or target, keeping the item's placement, and
  removes its derived cutout in the same revision. A part document root carries the set, and
  extracting a selection lifts every selected plane onto the part root in its frame.
- **Pair mate.** `model::mate_planes` turns the source normal anti-parallel to the target normal
  (`n_source -> -n_target`): a same-direction pair flips half a turn about the source plane's `u`
  axis, any other pair takes the shortest arc. The source origin coincides the target origin plus an
  in-plane slide along the target `u`/`v` axes, and an explicit spin turns the body about its mated
  normal. The attachment, the gizmo preview and the mate tool all call this one function.
- **Binding.** `ContactHost` in `contact.host` records host node, source plane id, target plane id,
  host-local face normal, face offset, 2D contact coordinates and item rotation in the host frame.
  Moving the host re-derives bound items in the same revision. Removing the host or the named target
  plane detaches surviving bound items and keeps their placement; two target planes on one host stay
  distinct through removal, cutout and undo. A cutline derives its host panel cutout against the
  named target plane using the source plane's stored tangent frame.
- **Schema.** Scene schema moves to 60 and the interior asset library schema to 2. The singular
  `contact.plane` property and any old loader are deleted (ADR 0096); a `contact.plane` property is a
  named property refusal in a current file and an older schema number is a readable version error.
  `SYSTEM_CONTACT_PLANE` becomes `SYSTEM_CONTACT_PLANES`; assets, instances, catalogue insertion,
  the headless command schema and the domain docs read the set.

## Consequences

- One body can offer several contact frames and one host can expose several target planes; a
  binding always names the exact pair it uses, so removal and cutout stay unambiguous.
- Old scene files at schema 59 with `contact.plane` and old interior libraries at version 1 do not
  load; this is the intended pre-1.0 break.
- Sliding and tilting a bound item keeps the existing tolerance rules, while explicit mating always
  derives a deterministic frame and can flip a same-direction pair.
