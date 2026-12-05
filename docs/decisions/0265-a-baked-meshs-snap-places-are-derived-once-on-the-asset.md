# 0265. A baked mesh's snap places are derived once, on the asset

- Status: Accepted; governs `model::MeshPlaces`, `model::MeshAsset::places` and the mesh arm of
  `Project::snap_marks`
- Date: 2026-11-28

## Context

A snap candidate has been a parameter ever since U120: a swept circle answers its two rims and its
axis ends, a ball its middle and six extremes, a cone its rims and its apex. A baked mesh was the one
payload left out, because U120's rule was that a mesh keeps no parameters — so its box was the answer,
and the box around a supplier's hinge puts eight corners in the air and offers neither a corner of
the part nor an edge to line a board up with. The owner reported exactly that, and an imported body
became a first-class body (W2), so the one answer a maker wants was missing where the maker looks.

The places cannot be read from parameters, because there are none: they are a function of the
triangles. That function is not free — a body of a hundred thousand vertices has a million of them —
and it is the same for every node that carries the mesh, because an asset is content-addressed and
copy on write (ADR 0263): two doors that place one hinge hold one payload and two names for it. A
pointer asks on every frame, so the derivation has to happen once and every frame after it has to be
a walk of what was derived.

`model` is data and holds no session: a cache keyed by "this session" has no place to live below
`engine`, and `crates/mesh`'s `EvaluationCache` is three layers above `Project` — a cache there would
have travelled as a new parameter through every gizmo, every drawing tool and the object move.

## Decision

**The places a baked mesh offers a snap are derived from its own triangles, once per asset, and kept
on the asset.**

- `model::MeshPlaces` is the derived set: the mesh's vertex positions in millimetres, in the mesh's
  own order, its own fan triangulation as three vertex indices per triangle, and each triangle's
  radius from its middle. A corner is named by its vertex index and a place on a face or an edge by
  its triangle's index, so an answer names a place of the document and never an index into a list a
  resolver rebuilt (`SnapAnswer::place`, `model::MeshPlace`).
- The shapes are the mesh's: every vertex is a `Vertex`, every triangle edge files its `Midpoint` and
  an `Edge` candidate, and every triangle files its centroid as a `Centre` — the place that replaces
  the six face centres a box would offer.
- `MeshAsset` holds the set behind an `Arc<PlacesMemo>` — a `OnceLock<Arc<MeshPlaces>>` and a
  derivation counter. Cloning an asset shares the memo, so a copied node and an undo snapshot ask the
  same one, and the set is derived once per session however many nodes carry the mesh. The memo is
  never serialized: a file carries the payload, and reopening it derives the set again.
- The key is the asset itself. A memo keyed by `(hash, revision, session)` collapses to the hash,
  because the hash *is* the payload, the payload never changes under a name (an edit builds a new
  asset), and the document is the session. A moved node re-frames the same set and reads no vertex.
- A body that offers more places than `MAX_SNAP_PLACES` is *coarse*: it answers only the triangles
  whose own winding faces the eye, filtered in the body's own frame, and keeps the box it was baked
  with beside them, so its extremes stay nameable. `SnapAnswer::coarse` tells the shell, and the
  status bar's snap readout says the capture came from the places the eye sees.

## Consequences

- A baked body answers its own corners, edge middles and face middles, and a body inside the budget
  answers no corner of its box at all — the corner of the box around a triangular part captures
  nothing, exactly as the corner of the square around a cylinder already did not.
- An imported hinge in twenty doors costs one derivation and twenty re-framings, and an undo entry
  costs an `Arc` clone.
- The set is 24 bytes per vertex and 16 per triangle plus the radii, held beside a payload that is
  already in memory; a save writes none of it.
- `Project::snap_marks` — the object move and a vertex drag, not the pointer — expands a body inside
  the budget into one `SceneMark` per place, so that cost follows the body's size; the pointer path
  does not expand and ranks the triangles instead.
- `model` now holds one memo of a derived value, against the rule that a derived value is cached
  outside the document. The exception is bounded: the memo is a pure function of an immutable,
  content-addressed payload, carries nothing a file can see, and cannot go stale under a node that
  still names it.
