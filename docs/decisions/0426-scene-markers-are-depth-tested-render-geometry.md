# 0426. Scene markers are depth-tested render geometry

- Status: Accepted
- Date: 2026-12-26

## Context
Light glyphs and other scene markers were painted with `egui` over the viewport image with no
depth test. A light bulb stayed visible through walls and furniture, and selection outlines, focus
rings, brackets, dimension leader runs, mesh markers and contact previews all simplified drawing by
sitting on top of everything. Only 2D interaction feedback — the camera passepartout and render
frame, transform gizmo handles and box grips, active tool previews and ghosts, the rubber band,
dimension and measurement labels and OSD text — is genuinely screen-space chrome.

## Decision
- **Light glyphs are frame polylines.** `scene_build::light_wire` builds a three-plane star and,
  for sun/area/spot, a dashed local `-Z` arrow at a fixed world size; the viewport frame carries
  them as depth-tested `Polyline`s in the source pass, hidden with the light, omitted from the final
  render and moved by drag previews. Picking stays the projected glyph hit-test in
  `scene_gizmo::pick`.
- **Dynamic scene markers go through one depth-tested marker pass.** `render::Marker` describes a
  world-space segment or point with a physical-pixel width and an optional view index; the renderer
  projects and widens it per view on the CPU into clip-space triangles drawn with `LessEqual` depth
  and no depth write after the solid passes. Brackets, selected chains/silhouettes/envelopes, focus
  cube/reticle/ring/ray, dimension runs/arrows/ticks, capture lines and mesh sub-object markers use
  it; mesh face fills and contact/plane preview fills use the existing depth-tested source drawable
  pass.
- **Kept 2D layers stay `egui`:** passing through the camera frame/passepartout and render-region
  frame, transform gizmo handles and box grips, active tool previews/ghosts/rubber band, readable
  dimension/measurement labels and OSD text.

## Consequences
A marker behind an opaque body is hidden by the depth buffer instead of painting through it, and the
old always-on-top paint paths are removed. Markers still scale their stroke in physical pixels, so
selection and focus feedback keeps its readable width at any zoom. ADR 0059's screen-space selected
chain overlay is superseded by this pass.
