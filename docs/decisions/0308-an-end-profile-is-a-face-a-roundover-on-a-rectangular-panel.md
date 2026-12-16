# 0308. An end profile is a face-A roundover on a rectangular panel

- Status: Accepted; panel wire gains an optional `edge_profiles` list
- Date: 2026-12-16

## Context

K3-Mebel's postformed worktops have a radiused top edge and a workshop names the end's profile
along an outline edge. Z3L could tilt an end with a planar bevel (`EdgeBevel`, ADR 0107) but had no
radius, and its planar decor projected every face as `(x, y)`, so a worktop's end sampled one smeared
line of the top picture across the thickness. The geometry kernel only resolved a limited set of
profile cuts on one panel: one tangent prism at a time on a rectangular slab worked, while overlapping
corner cutters, more than two profiled edges, and cuts against a contour ring failed in the kernel's
boolean operations.

## Decision

- **The record.** `model::EdgeProfile` names a rectangle outline edge (`EdgeRef::Rect`) and a
  profile kind; the first kind is `Roundover { radius }`. The roundover cuts only the corner of
  face `A` (`z = thickness`) into the end over the panel thickness; face `B` and its underside corner
  stay square, which is the postformed top edge and what distinguishes a roundover from a future
  bullnose. The radius is a positive `Length` at most half the resolved panel thickness.
- **Limits before geometry.** A panel holds at most two profiles (`MAX_PANEL_PROFILES`), no two on
  edges that share a corner, and none on an edge carrying a band or a bevel. A bevel and a band
  refuse the same edge in turn, and baking a profiled rectangle into a contour ring is refused. A
  contour panel refuses a profile by name (`ProfileNeedsRectangle`); the kernel did not resolve the
  tangent cutters against a ring, so the refusal is honest rather than a panel that later disappears.
- **Geometry.** `param::build_profile_tools` makes two convex triangular prisms tangent to the
  quarter-circle at the corner, extruded along the edge with the tool overshoot; the panel plan
  subtracts each as a `BooleanOp::Difference` step after the core extrusion. Two tangents circumscribe
  the arc closely enough at worktop radii and keep each cutter convex. The nominal outline, size and
  thickness never change.
- **Decor on side faces.** `scene::Decor::uv3_with` planar projection now chooses the local plane
  from the face normal: the broad `Z` faces keep `(x, y)`, a face normal to `Y` reads `(x, z)` and a
  face normal to `X` reads `(y, z)`. A worktop's end and rounded edge therefore run the picture along
  the edge's length and across its thickness instead of smearing a single line; box projection is
  unchanged.
- **Commands and card.** `panel.edge_profile.set` takes `{ panel, source, profile }` and
  `panel.edge_profile.clear` takes `{ panel, source }`, each one revision and one undo entry, gated
  by the class's contour trait. The panel card's Shape section carries an *End profiles* section
  with one row per straight rectangle edge, a millimetre radius field (zero clears) and a small
  cross-section preview of the face-A corner; the inventory rows are `Card` and the labels live in
  `crates/text`.
- **Why these limits are not a bug.** The kernel's boolean solver is the limit; a future profile
  path can build a rounded body as a mesh or extend the kernel. Until then the model refuses what
  the build cannot evaluate cleanly, and the note records the measurements.

## Consequences

- A worktop's front edge can carry a real radius with the same material and thickness; a designer
  gets a 3–6 mm top roundover through the card or a recipe without changing the stock size.
- Contour worktops, curved plan edges, adjacent profiled corners and bullnose/postform sections are
  still future work; the profile vocabulary is an enum so a second section grows without a schema
  break, and ADR 0096 still applies before `1.0` because the field is optional on old panels.
- Side-face decor projection changes for every planar material on a non-`Z` face (worktop ends,
  panel side edges, mesh sides); the broad faces are byte-for-byte unchanged.

## Related

- [0107](0107-an-end-bevel-is-an-angle-about-its-edge.md) — the planar bevel and its edge rules.
- [0216](0216-a-decor-is-the-boards-picture-its-size-and-its-grain.md) — decor tiles and grain.
- [0307](0307-a-panels-texture-direction-is-document-data.md) — a panel's texture direction.
