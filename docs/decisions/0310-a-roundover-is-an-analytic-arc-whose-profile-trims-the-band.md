# 0310. A roundover is an analytic arc, and its profile trims the band on its edge

- Status: Accepted; amends 0308
- Date: 2026-12-16

## Context

N38 (ADR 0308) shipped a face-A roundover as two convex tangent cutters on at most two non-adjacent
unbanded rectangle edges. On the owner's 38 mm kitchen worktops that read as two straight broken
lines, not a radius; the banded front edge refused with `ProfileOnBandedEdge`, and a second adjacent
edge refused with `ProfilesTouch`. The kernel's boolean solver also failed on overlapping corner
cutters: a non-convex arc cutter and a fan of convex wedges both produced "the wire is not simple",
and three or four tangent prisms on adjacent edges produced "the shell is not oriented and closed".

The K3-Mebel pages «Торцевые обработки», «Установить торцевую обработку» and «Прочитать торцевую
обработку» were read in the audit (`plan/notes/X159.md`): a postform end treatment is a roundover
with top radius rT (face A) and bottom radius rB (face F), thickness shift coefficient, optional
offset/length and finish inclusion, applied to a whole panel end or a contour/insert/outgrowth end.
The full K3 treatment record stays N39; this record settles the shipped N38 defect.

## Decision

- **The body of a plain rectangular panel with roundover profiles is an analytic mesh** built by
  `param::build_profile_body`: a vertical core with a sampled quarter-circle (sixteen chords) on
  each profiled edge, connected by rings from bottom to top. The arc is in the mesh and the
  render; the section is not two tangent chords. A profile on an edge removes only the corner of
  face A across the thickness (face B stays square), radius at most half the thickness.
- **Every straight rectangle edge can carry a profile, adjacent edges included**, up to four
  (`MAX_PANEL_PROFILES = 4`). The analytic body makes adjacent arcs meet cleanly at the corner.
  A contour ring, a bowed edge and a beveled edge on the same source keep their refusals; a shaped
  rectangle with corner features/bows still uses the kernel tangent fallback, so its limit is
  named rather than hidden. A contour ring's refusal is measured by the audit's kernel failure
  and remains N40.
- **A profile trims the band on its edge.** `panel.edge_profile.set` drops the edge-banding record
  on that source in the same revision, and `PanelParts` also skips a band whose edge carries a
  profile (so a hand-edited file with both never draws a sticking-out strip). The other bands keep
  their records. Adding a band back to a profiled edge remains `BandOnProfiledEdge`.
- **One command, one revision, one undo entry.** Undo of the profile set restores both the profile
  removal and the band record; the evaluation cache keys the profile list (and radius) as before,
  so an unchanged profile reuses its mesh and a changed radius rebuilds it.
- Side-face planar decor mapping (ADR 0308) stays: a face normal to X maps `(y, z)`, to Y maps
  `(x, z)`, broad Z faces keep `(x, y)`.

## Consequences

- The owner's 687 worktop takes a 6 mm roundover on its adjacent banded front and end edges; both
  bands are trimmed and the shaded section is a sampled arc. The 689 contour worktop still refuses a
  profile by name (`ProfileNeedsRectangle`).
- The full K3 postform section (rT and rB, shift, offset/length, contour/insert targets and finish
  inclusion) is still N39; contour-ring evaluation is N40; the card's explanation of refused edges
  and one-click band clear is U189.
- A shaped rectangle (corner radius/chamfer or bow) with a profile keeps the kernel tangent
  fallback; its arc is coarser than the analytic mesh and its adjacent edge limit remains. A
  profile on a hand-edited file that still carries a band draws no band strip; the command itself
  removes the record.

## Related

- [0308](0308-an-end-profile-is-a-face-a-roundover-on-a-rectangular-panel.md) — the original N38
  record amended here.
- [0240](0240-a-panel-end-trim-is-a-signed-length-on-each-end.md) — end trims on the same frame.
- [0307](0307-a-panels-texture-direction-is-document-data.md) — decor direction and side mapping.
