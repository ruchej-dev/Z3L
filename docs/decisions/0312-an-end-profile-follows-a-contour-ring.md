# 0312. An end profile follows a contour ring and its curved plan edges

- Status: Accepted; amends 0311's contour scope
- Date: 2026-12-16

## Context

N39 (ADR 0311) carried K3's full postform end-treatment record on a rectangle edge and on the whole
main contour, while `validate_profiles` still refused a contour ring and the curve of a bowed
rectangle edge. The owner's rounded worktop 689 is a contour ring of straight and curved plan
segments, and a worktop corner rounded in plan must carry the same end radius as its straight
edges. The planar decor on a side face also chose the `x` or `y` axis by the dominant normal
component, which jumped at 45° around a curved plan edge.

## Decision

- **Targets.** A profile may name any ring segment (`EdgeRef::Ring { segment }`), the whole contour
  of a rectangle or a ring, and a bowed rectangle edge; the removed rectangle-only and straight-only
  refusals are gone. A whole-contour profile still overlaps no per-edge profile, and a cutout target
  remains recorded and exported while the evaluator refuses it by name.
- **Geometry.** `param::build_profile_body` reads the aligned core contour segments when the
  resolved core has the same segment count as the nominal outline (so included banding offsets are
  respected), otherwise the nominal contour; the same stacked cross-section builder samples arcs
  and mitres straight joints around the ring. The cap triangulator keeps every boundary vertex,
  including the collinear partial-span split points, so side walls and caps stay one closed shell.
  Baking a profiled rectangle into a contour ring moves each edge profile onto the ring segment its
  edge became, like the bevels.
- **Decor.** `scene::Decor` planar projection on a side face blends the local `x` and `y` axes by
  `|normal.y|` and `|normal.x|` and keeps local `z` as the second coordinate. On a face square to
  `X` or `Y` it is the old `(y, z)` / `(x, z)` mapping; around a curved plan edge it is continuous
  and the picture runs with the edge instead of jumping at 45°.
- **Cache.** The panel cache inputs already key the profile list; a changed radius or target on a
  ring rebuilds that panel and no other.

## Consequences

- The kitchen contour worktop 689 takes one whole-contour roundover and evaluates with no missing
  panel; a rounded ring with straight and arc segments builds a closed mesh; changing the radius
  rebuilds; undo restores the square edge.
- A cutout/insert contour profile is still stored, round-trips and exports without being cut; that
  mesh operation is a separate task.

## Related

- [0311](0311-a-postform-end-treatment-carries-k3s-full-section.md) — the expanded record and its rectangle evaluator.
