# 0360. A loft connects ordered closed sections with a common ring

- Status: Accepted
- Date: 2026-12-20

## Context

The constructive body has two base features: an extrusion of its own closed `Path` along `+Z`
(ADR 0138) and a sweep of that path along a 3D guide (ADR 0353, ADR 0358). Neither expresses a
solid through two or more separate sections — a flame tongue built from teardrop sections on a curved
spine, a tapered leg, a handle, a bottle or a transition piece between two profiles. The
`model.create.loft` cell is a planned cell in the Model tab's Create group. F2 adds the loft.

A loft has one question a sweep does not: the sections may have different vertex counts and different
start corners, so the correspondence between consecutive rings must be one rule and the awkward cases
must be named refusals.

## Decision

- **Record.** `Feature::Loft(Loft)` is a base feature of a constructive body
  (`crates/model/src/loft.rs`, `crates/model/src/object.rs`). A `Loft` stores an ordered list of 2 to
  [`MAX_LOFT_SECTIONS`] sections and the end treatment of the first and last section. A
  `LoftSection` is a closed `Path` in its own local `XY` plane and a rigid `Placement` of that plane
  in the body's local frame; the path carries the stable segment ids a contour has, and the travel
  order of its ring is its winding. The sections are frozen copies, not live references, like a
  boolean step's tool (ADR 0197): the sources a loft was captured from change nothing afterwards.
  The constructive body's own `path` mirrors the first section's contour (so the generic outline
  query stays total and the serializer carries one scene schema), and every loft edit keeps the mirror
  in step; a loft body carries no outline holes.
- **Frame and spine.** Each section's `Placement` is its frame in the body's local `XY`, so a curved
  spine is the ordered list of section origins and orientations themselves; no separate guide record
  is stored. The side surface between consecutive sections is the straight ruling between their
  aligned rings.
- **Common ring.** `geom::loft` is the one definition of the correspondence: each closed section
  contour is sampled at the sweep's chord tolerance, refused when it encloses no area, crosses itself
  or winds opposite to the first section, normalized to the same winding, resampled by uniform arc
  length to [`geom::loft::RING_VERTICES`] points and placed in the body's frame. Each section after
  the first rotates its start vertex to the cyclic shift that minimizes the squared distance to the
  previous ring, so a section drawn from another corner does not twist the body. A zero-volume
  result (for example two coincident sections) is a named refusal.
- **Ends.** Each end is the sweep's `Cap` (the section's own face, the default) or `Collapse` (the
  ring closes to its centroid, like a flame tip). Reusing `SweepEnds` keeps one closure vocabulary
  for both base features. A triangle count past the swept mesh body budget is refused by name.
- **Geometry.** `geom::loft::loft_rings` and `geom::loft::loft_shell` build the closed, outward-wound
  shell once; `kernel::loft_mesh` turns it into the kernel `MeshBody`, the kernel port gains
  `SolidKernel::loft(&self, &kernel::Loft)`, and the `truck` adapter builds the solid from the same
  shell. `param` builds the document mesh from it, the analytic backend evaluates a single loft
  without the kernel, and the measured bounds are the shell's box.
- **Commands.** `object.loft.create` builds a body from explicit section data, and
  `object.loft.from_paths` captures the selected closed path drawings in the session selection order
  and consumes them in one undo entry. `object.loft.section.add`, `.section.remove`,
  `.section.reorder`, `.section.set` and `.object.loft.ends.set` each replace one part of the
  feature, validate the result before the document changes and spend one undo entry; the same edit
  rebuilds only that object's mesh cache entry.
- **Card and tool.** The `model.create.loft` cell arms a mode that collects closed path drawings in
  click order, previews the solid through the session overlay in place of the first section, and
  shows the ordered section names and the two end closures on the tool card with Enter/✓ committing
  `object.loft.from_paths` and Escape/✕ dropping the arm without writing. The object card gains a
  Loft section listing the sections with earlier/later/remove rows and both end closures, each
  dispatching one command.
- **Schema.** A constructive body can now carry a loft base, so the scene schema moves to 59 and the
  older loader and golden file are gone (ADR 0096).

## Consequences

- A single-section loft is refused by name; the minimum is two ordered sections.
- The mesh of a loft is the same closed shell in the viewport, the final tracer and the kernel solid,
  so a loft participates in booleans as reliably as a sweep.
- The planned `model.create.loft` cell becomes a live ribbon cell with its own icon, inventory rows
  and palette command.
