# 0392. Linked array members are geometry instances of the source

- Status: Accepted; governs `scene::Drawable.geometry_source`, `scene::GeometryInstance`, `app/src/scene_build.rs`; controller node kind amended by 0425
- Date: 2026-12-22

## Context

An array is an ordinary container whose children are the source followed by real member clones
(ADR 0381). Linked members are refreshed from the source on a source edit, but every member is still a
full node subtree: the scene walk visits it, `mesh::EvaluationCache` keys it by its own id, and every
member gets its own tessellation, `Arc<MeshData>`, edge lists and drawables. A 10×10 linked array of a
panelled frame therefore evaluates and stores a hundred copies of the same geometry, multiplying
memory and build time by the member count even though linked members only differ by a rigid placement.

The document cannot abandon real member nodes in this change: the tree, picking, diagnostics, bounds,
order export and saved scenes all read the member ids, and replacing them with a new node kind would
touch every exhaustive `Node` walk and bump the schema. The render side also needs a clear contract so
the final tracer (`Y48`) can build one soup/BVH template per source geometry rather than flattening
the same vertices for every member.

## Decision

- **The document keeps the real member nodes and schema.** An array remains the controller with its
  typed `ArrayRecord` and real children, so ids, picking, bounds, undo, bake and save/reopen stay
  compatible; linked mode still synchronises member data for queries and export. No document schema
  or framing version moves.
- **Scene-frame contract.** `scene::Drawable` gains `geometry_source: Option<Id>` with
  `with_geometry_source` / `geometry_source()`: the source drawable id whose geometry this drawable
  reuses as a structural instance. `SceneFrame::geometry_instances()` returns one
  `GeometryInstance { source, member, world_transform }` per `(member, source)` pair in frame order,
  so a renderer can group shared meshes and transforms without walking the document. Ordinary
  drawables and copies-mode members keep `geometry_source = None`.
- **Linked evaluation is a proxy.** `app/src/scene_build.rs::Evaluation::collect_linked_array`
  evaluates the source subtree once through the ordinary cache/material path, captures the
  drawables, polylines, product envelopes and nested levels it emitted, and for every other member
  maps the source subtree ids to the member's real node ids by a parallel tree walk, post-composes
  the member's rigid offset onto each world transform, and pushes cloned drawable descriptors that
  share the source mesh, edges, decor, normal, mask and emboss `Arc`s with `geometry_source` set to
  the source drawable id. No member subtree is evaluated or cached; source failures are reported once
  on the source. Picking, bounds, selection and viewport upload see ordinary drawables with the
  member's real id and transform.
- **Copies mode stays independent.** `ArrayMode::Copies` never takes the proxy path: each member is
  walked and evaluated as its own node, so edits to one member's material or geometry remain local.
  A copied member saves and renders without any shared-geometry marker.
- **Renderer consumption.** The viewport uploader already keys buffers by mesh pointer and transform,
  so shared `Arc`s need no renderer change. The final renderer's `Y48` task can group drawables by
  `Drawable::geometry_source` (and source mesh identity) into one template per source and instance it
  with each member's `world_transform`, without touching the document.

## Consequences

- A linked array evaluates each source node once, caches one source geometry, and emits member
  drawables that share the source mesh/edge/material allocations; `EvaluationCache::len()` and the
  number of unique mesh allocations scale with the source nodes, not the member count.
- Member ids remain real nodes for picking, selection, bounds, export and save round-trip; the scene
  frame gains `geometry_source` and `SceneFrame::geometry_instances()` as the single contract the
  final renderer reads.
- The document still stores real member clones for schema and consumer compatibility; a future task
  may slim those if a lightweight proxy node is introduced across every `Node` walk.
- Copies-mode arrays keep full independent content and full per-member evaluation by design.
