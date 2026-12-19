# 0353. A sweep carries a section along a 3D guide with a rotation-minimising frame

- Status: Accepted
- Date: 2026-12-19

## Context

The constructive body only extrudes a flat contour along local `+Z` (ADR 0138), and N42 built a
profile member with its own quarter-arc sweep, trims and cut planes in `param` (ADR 0349). A
realistic flame tongue is one closed section (a teardrop) swept along an S-shaped spine with a
taper and a twist, and curved trim, pipe runs and drawn profiles need the same operation; a loft is
a different feature (F2). N44 turns the furniture profile into a user of this shared sweep, and N43
builds plinths on the profile, so the sweep is the geometry both stand on (owner decision,
2026-12-19, F1).

## Decision

- **Record.** `Feature::Sweep(Sweep)` is a base feature of a constructive body
  (`crates/model/src/sweep.rs`, `crates/model/src/object.rs`): the constructive body's own closed
  `Path` (with its stable segment ids) is the section contour in the local `XY` plane, and the
  `Sweep` stores the ordered guide stations, one fixed tangent angle and the treatment of the two
  ends. A sweep body carries no outline holes; a sweep followed by boolean steps is one history as
  an extrusion is. Validation refuses a missing or empty section, an open section, an outline hole,
  a section that samples too finely for the guide, and a section whose ring crosses itself.
- **Guide.** The guide is an ordered, open list of 2 to [`MAX_SWEEP_STATIONS`] stations in the
  object's local frame, in micrometres (`[Length; 3]`), the first at the body's start. Each later
  station carries an optional `via` point: absent, the guide runs straight from the previous
  station; present, the guide is the circular arc from the previous station through `via` to the
  station. A zero-length leg, a `via` on the first station, a collinear or coincident `via`, a leg
  that doubles back on itself (`tangent` sum zero), a guide that crosses itself (a sampled segment
  pair closer than one micrometre), a total length past the document's coordinate ceiling and a
  sampled station budget are named refusals.
- **Stations, scale and twist.** Each station carries `scale` in permille of the section as drawn
  (`1000` is 1:1, `1..=10_000`) and `twist` in degrees about the guide tangent (`-360..=360`). Scale
  and twist are interpolated linearly along the developed length between two stations, so a taper
  or a turn runs along the arc between two stations too. A twist is a right-handed turn about the
  outward tangent: it turns the section's `+X` toward its `+Y`.
- **Frame rule.** The section is carried along the guide by a rotation-minimising frame: the first
  station's `x` is world `+X` made perpendicular to the first tangent (world `+Y` when the tangent
  is along `±X`), `y = tangent × x`, and every later station's `x` is the previous `x` made
  perpendicular to the new tangent with no added turn (`x_i = normalize(x_{i-1} − (x_{i-1}·t_i)t_i)`).
  The frame therefore never flips as the guide bends: a straight guide along `+Z` reproduces the
  local `XY` frame exactly, and a planar arc turns the frame with its tangent and keeps its plane
  normal constant. A circular arc is sampled at no more than 5° of turn per step.
- **Tangent orientation.** `orientation` is one fixed angle from the perpendicular section plane
  to the guide tangent, `0°` by default. After the twist, the frame is tilted about its own `x`
  axis by that angle: `y' = y cos a + z sin a`, `z' = z cos a − y sin a`, so the whole curve keeps
  the same obliqueness and `z'` still points forward along the tangent. An angle at or past ±90°
  is refused, because there the section plane contains the tangent and the body has no thickness.
- **Ends.** Each end is `Cap` (the section is closed with its own face, the default) or `Collapse`
  (the section shrinks to the station's point: the end station's scale is taken as zero and the
  last ring closes to an apex with triangles, with no cap face). A collapse end is a flame tip or
  a spike; a cap is a closed body.
- **Geometry.** `geom::sweep::sweep_frames` is the one definition of the sampled frames (origin,
  `x`, `y`, `z`, scale and developed station) used by the model's measured box, the mesh builder
  and the kernel port alike. `kernel::sweep_mesh` turns a `Profile` and those frames into the
  closed, oriented triangle shell of the sweep — the one definition the viewport mesh and the solid
  share. The kernel port gains `SolidKernel::sweep(&self, &Profile, &Sweep)`, which the `truck`
  adapter answers by building its solid from that same `MeshBody` (the straight case is the same
  operation with two stations), and `param` builds the document `Mesh` from the same shell.
- **Commands.** `object.sweep.create` creates a sweep body from a closed section contour, its guide
  stations, the tangent orientation and the ends; `object.sweep.section.set`,
  `object.sweep.guide.set`, `object.sweep.scale.set`, `object.sweep.twist.set` and
  `object.sweep.orientation.set` each replace one part of the feature, and `object.sweep.ends.set`
  the two ends. Each is one revision and one undo entry and validates before the document changes.
- **Card and tool.** The `model.create.sweep` cell arms a sweep tool: a default flame-like teardrop
  preview follows the pointer on the work plane, Enter commits it as one undo entry and Escape
  drops it without writing. The object card shows a Sweep section with the orientation, the ends
  and one row per station (position, arc `via`, scale and twist).
- **Schema.** A constructive body can now carry a sweep base, so the scene schema moves to 57
  and the older loader and golden file are gone (ADR 0096).

## Consequences

- N44 compiles a furniture profile onto the same sweep (a straight or bent guide is two or three
  stations, the section placement is the section contour, the end cuts are the end planes), so the
  profile and the sweep never disagree about a body.
- N43 builds a plinth as a panel or a profile member (furniture profile) along contact lines.
- The `truck` solid of a sweep is built from our own closed shell, not from a native sweep surface,
  so a sweep with per-station taper and twist participates in booleans as reliably as a mesh body
  does, and its volume is the mesh's.
