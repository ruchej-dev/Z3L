# 0427. Drafting dimensions and annotations are document data

- Status: Accepted
- Date: 2026-12-26

## Context
Drawings need dimension and text records before tools can place them (Z1). A dimension names the
geometry it measures and must follow a moved or edited part without changing that part; a note is
authored data too. The document already keeps project-level records beside the node tree (fastener
joints), and the renderer boundary already carries plain scene marks.

## Decision
- **Dimensions and annotations are project-level records** in `crates/model/src/drafting.rs`, sharing
  the document id space with nodes, joints and machining. A `Dimension` carries a kind (linear
  horizontal/vertical/aligned in single, baseline or chain arrangement; angular; radius; diameter;
  arc length; ordinate), an ordered list of geometry `Anchor`s (free point, node point, node vertex,
  panel edge, node curve), a `DimensionStyle`, a `DimensionPlacement` and an optional typed
  `DimensionMeasurement` override. An `Annotation` carries text or a leader note with an anchor,
  style and document position.
- **Anchors resolve on read through current node placements.** Measuring or presenting a dimension
  never mutates the measured geometry; when a node, vertex, edge or curve disappears the anchor reports
  a readable stale reason in the `dimensions`/`annotations` queries.
- **One command per act:** `dimension.create/set/remove/convert` and
  `annotation.create/set/remove/convert`, each validated and written in one revision and one undo
  entry. Anchors of a newly created or edited record are resolved before the write lands.
- **Presentation is derived, not stored.** `Project::dimension_presentation` and
  `annotation_presentation` turn a record into world-millimetre thin lines and text labels with the
  drafting grammar (extension gap and overshoot, arrow or tick terminators, value above the line,
  radius leader angled with a centre cross, diameter through the centre, angular arc in degrees).
  `app/src/drafting_scene.rs` copies those marks into `SceneFrame` line chains and `DraftingLabel`s;
  the document stores no drawing geometry.
- **Schema 66** adds the two additive record lists to the scene file (ADR 0096: no old loader, the
  golden carries them).

## Consequences
The record model is the single source of truth for values, anchors and style; a later dimension tool
or drawing sheet places and edits these records through commands instead of inventing a second data
path. Presentation stays a pure derivation that future viewport and drawing surfaces share. The
render page does not rasterise text yet: labels are placement groundwork for the viewport and drawing
surface.
