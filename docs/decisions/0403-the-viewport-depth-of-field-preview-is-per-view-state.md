# 0403. The viewport depth-of-field preview is per-view state and never touches the final render

- Status: Accepted
- Date: 2026-12-23

## Context

A camera's lens is document data: aperture radius, focus distance and sensor height live on the
camera node, the card edits them as focal length, f-stop, sensor height and focus, and the final
renderer traces physical thin-lens depth of field from them (ADR 0248, 0249, 0350). While tuning
those numbers the maker needs a live viewport preview so the effect of aperture, focus and focal
length is visible before spending a render. The preview must not invent a second physics model,
must not alter the final render, must stay out of the document and file format, and its cost must be
bounded and zero when off.

## Decision

1. **Per-leaf view state.** `Leaf::dof_preview: bool` sits beside the ground-shadow and tiling-grid
   switches: default off, never saved in the document, independent per split leaf. It is exposed
   only in the viewport camera card's Lens section while the card's camera is that leaf's
   look-through authored camera (Authored or Pinned) and the projection is perspective. Free view,
   another selected camera and orthographic projection disable the row with a reason sentence; a
   pinhole lens keeps the toggle switchable with an inactive hint. The Render place's camera
   settings omit the row, because the final render already has its own physical DoF.
2. **No second lens model.** The preview reads the existing document lens through the scene camera
   (`aperture`, `focus`, projection fov). The thin-lens circle of confusion and its pixel scale
   move to `scene::camera` (`circle_of_confusion`, `confusion_scale`, `confusion_in_pixels`);
   `final::view` re-exports them and the viewport shader consumes the same scale and focus numbers,
   so preview and final cannot disagree about the formula.
3. **Optional per-view renderer pass.** `ViewSpec` carries `dof: Option<DepthOfField>`. Only for a
   requesting view the renderer lazily builds one fullscreen gather pass (16 deterministic taps,
   no temporal accumulation), reads the resolved scene colour and the existing multisampled depth
   attachment, computes the blur radius from the pixel's own linear depth and copies the view
   region back. The radius is capped at 12 logical points scaled by pixels per point and clamped to
   `DepthOfField::MAX_RADIUS_PX = 24` physical pixels. A view without a request runs the old pass
   with zero extra draws, passes or resources; once built, the DoF resources stay lazy and are
   rebuilt on resize.
4. **Overlays stay crisp.** The postprocess runs before egui overlays: the U213 dashed camera frame,
   U235/U237/U238/U242 focus and aim handles and labels, selection outlines, dimensions and all
   chrome are painted over the image and remain sharp, hit-testable and unchanged. U239 live lens
   scrubs update the blur every frame in the same edit scope and one-undo gesture.
5. **Final render untouched.** `crates/final`, the scene schema, file format, CLI/MCP, metadata and
   order export do not read the preview flag; render place cards do not show it. Tests compare the
   final camera/frame with the preview on and off.

## Consequences

- `crates/scene/src/camera.rs` owns the shared CoC math and `crates/final/src/view.rs` delegates to
  it; `crates/render/src/{dof.rs,dof.wgsl,lib.rs,pipelines.rs}` add the optional pass, scratch
  target and `ViewSpec::dof`; `crates/ui/src/camera_card.rs` adds the Lens checkbox and
  `ViewCameraState` / `CameraCardOutcome` view-state fields; `app/src/view_layout.rs` adds the leaf
  flag; `app/src/document.rs` builds `ViewSpec::dof` only for an authored perspective non-pinhole
  view and handles the request without a revision or undo entry; `app/src/render_place.rs` and
  `crates/ui/src/render_page.rs` host the card without the row; `crates/text/src/messages.rs` gains
  EN/RU labels and reasons; tests and both-theme shots cover the UI, overlays, final render and cost.
- Measured on the demonstration scene at 1280×800 (dev profile, real adapter, best of 20 completed
  frames): preview off 159 µs (6 285 inFPS), on 295 µs (3 389 inFPS), added pass 136 µs, far below
  the 1.5 ms acceptance budget; `docs/performance.md` §1.18 records the probe.
- Reversal is deleting one card row and one optional renderer path; no schema migration.
