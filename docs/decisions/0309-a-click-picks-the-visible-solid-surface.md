# 0309. A click picks the visible solid surface, never a light pane or a hidden line

- Status: Accepted; amends 0247 and 0290
- Date: 2026-12-16

## Context

In the owner's kitchen a click on the visible worktop selected a hole, a fastener or another hidden
detail before the worktop came up. A headless probe reproduced it in two places:

- the scene has five rectangular lights, and their emitting panes are `FaceShading::Source`
  drawables that span the whole room (`1.4 × 1.2 m`, and a `10 × 10 m` sun-sized pane in one case);
  `SceneFrame::pick_surface` cast every drawable alike, so the pane answered the click with the
  light's id in front of the countertop beneath it. ADR 0247 had said a click on a pane picks the
  light; in a room that made a huge invisible-to-the-eye surface take every click in the room;
- `drilling_paint::pick` measured the hand against every drilling line's projection regardless of
  occlusion (`U131`, `ADR 0274`/`0290`), so a bore inside or behind a board won the click over the
  board's visible face. In the kitchen 631 lines make a dense web of targets under the worktops.

The geometry already drew cutouts and hidden nodes correctly: the panel mesh has the through cutout
and the scene build omits hidden nodes and cutaway walls, so the ray through a real hole reaches the
board behind it. The defect was two surfaces that the renderer treats as overlays or hidden detail
and the picker treated as solids.

## Decision

**Picking answers the nearest visible solid surface, and overlays lose to what hides them.**

- `SceneFrame::pick_surface` skips `FaceShading::Source` drawables, and `SceneFrame::band_hits`
  skips them too: a light's pane is a source drawn over the scene, not a body to pick or take in a
  rubber band. A light remains selectable through its camera/light glyph and its outline chain.
- `SceneFrame::solid_hit_distance` answers the nearest non-source triangle distance along a ray,
  used by the drilling overlay. A drilling line is an overlay target only while its closest point is
  not deeper than the nearest solid surface plus a micrometre of slack; a line inside material or
  behind a board yields to the board the frame draws there, while a line in empty air or on the
  visible surface still selects the line.
- Cutouts, hidden nodes and cutaway walls need no second rule: the frame already omits hidden and
  cut-away geometry, and its triangles follow the cut panel body, so a ray through a hole reaches the
  panel behind and a click on a solid board over a bore or a hidden part returns the board.

## Consequences

- A click on the worktop in the kitchen selects the worktop on the first click; a click through a
  real cutout reaches the exposed panel behind it or nothing.
- A window light is no longer selected by clicking its middle pane; it is selected by its glyph or
  outline (or the tree). This supersedes ADR 0247's "a click on it picks the light" sentence and
  refines the unqualified line-picking clause of ADR 0274 and 0290.
- Rubber-band selection no longer includes enormous light panes.
- Drilling lines inside a closed board are selected from the tree or by hiding the board, not by
  clicking through its face.

## Related

- [0018](0018-picking-ray-casts-the-scene.md) — picking ray-casts the scene description.
- [0247](0247-a-rectangular-light-is-a-face-at-watts.md), [0274](0274-a-drillings-bores-are-named-by-role.md),
  [0290](0290-a-drillings-picture-is-frame-ink.md) — the clauses this amends.
- [0308](0308-an-end-profile-is-a-face-a-roundover-on-a-rectangular-panel.md) — the N38 work above.
