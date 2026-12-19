# 0350. The renderer core and materials stay independent of the application

- Status: Accepted
- Date: 2026-12-19

## Context

The owner's original architecture goal was a clean boundary: the final render, the viewport renderer
and the material library should be reusable in another application, and a standalone renderer
application should be possible without the editor. The owner restated the rule on 2026-12-19 while
Y32 added studio lighting to the renderer core.

What the tree measures today:

- `crates/final` depends only on `geom`, `scene`, `units`, `wgpu`, `png`, `bytemuck`, `pollster`,
  `thiserror`; it reads a `scene::SceneFrame` and a `Request`/`Settings` and returns an image. It
  imports no `model`, `project`, `engine`, `ui` or `app`.
- `crates/materials` depends only on `units`, `serde`, `schemars`, `serde_json`, `png`, `log`,
  `thiserror`; its own documentation says it can be lifted into another project.
- `crates/render` depends only on `geom`, `scene`, `units`, `wgpu`, `bytemuck`, `thiserror`.
- The leaks are narrower: `crates/scene` imports `model::Id` (`src/lib.rs:35`, `src/band.rs:92`)
  and carries it on `Drawable`/band hits, so the frame description names document ids; and the one
  conversion from a material record to a `scene` surface lives in the composition root,
  `app/src/scene_build.rs`, together with the document-to-frame light and decor mapping. `scene`
  also declares a `mesh` dependency it no longer uses in source. `final` tests build frames with a
  document id from `model`.

The layer gate permits a higher layer to depend on a lower one, so `scene` (L4) depending on `model`
(L1) was never a violation; it is a design leak that grew from the practical requirement that
picking and band selection return document ids (§4.10) and from the shell being the only place that
knows both the document and the frame.

## Decision

- **Renderer and material work stays pull-out-able.** `final`, `render`, `scene` and `materials` are
  the renderer core and the material library. No new dependency from any of them on `model`,
  `project`, `catalog`, `engine`, `ui`, `mcp` or `app` is added; renderer-facing types (camera,
  lights, environment, sky, IES profiles, textures, surfaces, geometry) live in `scene` or
  `materials`, and the conversion from document data lives in the composition root or a dedicated
  bridge crate.
- **A feature in the final render is designed for a standalone renderer.** It takes `scene` frame
  data plus a render request and returns an image; it reads no document, knows no editor state, and
  when it needs a file (a saved picture, a later EXR) the shell hands it the bytes or the path at
  that boundary.
- **Materials stay data and procedures, not renderer internals.** The material library owns records,
  textures and procedural generators; the material-to-surface compilation is one library-level
  bridge, not editor code, and the renderer reads the surface the bridge produces.
- **The remaining leaks are debt to remove, not a licence to add more.** Removing `model::Id` from
  `scene` (an opaque `NodeId` and moving picking/band mapping into the editor adapter), moving the
  material-to-surface bridge out of `app`, and splitting LDR/HDR textures are scheduled work on the
  renderer path.
- **A standalone renderer is a target, not an accident.** The same crates must be able to host a
  headless render CLI or a separate renderer application: no editor crate in their dependency
  graph, no `egui`, no document, no catalogue required to draw a frame.

## Consequences

- New lighting features (Y32 environment, sky, IES) add their renderer-facing records to `scene`
  and their document records to `model`; the mapping remains in the shell, so lifting the renderer
  out needs no rewrite of the feature.
- `cargo xtask layers` keeps the broad vertical rule; after the existing leaks are removed the
  table can forbid `scene -> model` mechanically, so the rule stops being a convention.
- A second renderer or a standalone application can consume `scene` + `final` + `materials` without
  the editor; the editor becomes one client of the same core.
