# 0357. The Render place exposes a crop rectangle and a framed region on one shared window plan

- Status: Accepted; extends [0250](0250-the-render-place-is-a-picture-with-a-rail.md) and follows [0356](0356-a-light-mix-keeps-one-channel-per-scene-light.md)
- Date: 2026-12-19

## Context

The command line already renders `--crop x,y,w,h` and `--region <node>` (U192): the camera frame
stays the chosen size, the output image is the rectangle, and with the filter on the tracer
receives a padded window so the filter sees full-frame neighbours before the finished picture is
cut back. The Render place had no such controls, so a maker testing a detail or a single group had
to leave the window for the CLI. Two copies of the geometry (padding, validation, region
projection) would drift, and a light-mix recombination would lose the crop rectangle unless the
kept pictures remembered it.

## Decision

- **One plan builder, two callers.** `app/src/render_plan.rs` owns `CropRect`, `WindowPlan`,
  `region_rect`, the padded request and `from_settings`; the CLI `plan_request` and the Render
  place's `plan` both call it. The full frame is held to the tracer's bounds, the rectangle must
  lie inside the frame (a sentence names both rectangles), the requested rectangle is checked as a
  request of its own (so a side below the floor or past the cap is the tracer's own refusal), and
  the region is the axis-aligned pixel rectangle of a node's projected world box with a sentence
  for a node with no box, a corner behind the camera or a box outside the frame.
- **The Render place's Frame card reads the area as settings.** `Settings` gains
  `RenderArea { Full, Crop, Region }`, the four integer crop fields and an optional region node;
  the shell builds the plan with the active camera and the project before the run. The area row
  and every field stay in place in all three modes (same rows, same order, same label column);
  the fields of an inactive mode are disabled with their reason in a hover and in dim ink, the
  mode row is a selector (`Whole frame`, `Crop rectangle`, `Around node`), and a bad rectangle or
  missing region node is a sentence in the Frame card that also disables Render. The region node
  is chosen by a picker over the scene's named panels, objects, containers and instances that
  occupy a world box and are not the root.
- **Output is the rectangle, and crops survive a light mix.** `final::Pictures::cropped` cuts the
  raw and filtered pictures to the requested rectangle and remembers the crop; `Pictures::with_mix`
  crops every recombined/re-filtered pair to the same rectangle, and the identity mix returns the
  cropped all-on pair byte for byte. `RenderPlace::start` uses the plan's window as the tracer
  request, stores the inner offset in the job, and crops the finished `Pictures`; the job reports
  the output rectangle's size in the status row, and no padded raw checkpoint is shown while a
  cropped run is in flight. A new plain run clears the mix as before; moving a light or camera
  still re-renders the plan.
- **No document edit and no new command.** The area is a render setting like the size and
  exposure: it lives in `RenderPlace`/`Settings`, never in the document, and saving the scene
  writes nothing of it. The CLI keeps its flags and error surface through the shared plan.

## Consequences

- A headless test (`a_crop_render_outputs_the_rectangle_and_matches_the_full_render_pixels`)
  renders a 64 × 48 frame with default Denoise, then a 24 × 16 crop at 16,16 through the Render
  place: the output is 24 × 16 and every raw and filtered pixel equals the full render's pixel at
  that offset, because the padded window traces the same samples and the filter sees the same
  neighbours. A plan test covers the padding formula, a crop outside the frame's sentence and a
  region node's projected rectangle.
- The type-in UI test covers the selector, typing a rectangle through the shared `Scrub`, the
  outside-frame sentence with Render disabled, and picking a region node; a second test keeps
  the Frame card inside the narrowest rail in En and Ru.
- The crop fields add four rows and a node row to the Frame card in every mode; the rail scrolls
  and the mode row keeps every row in place rather than hiding controls.
- A region node that is deleted or moved off-camera is refused when Render is pressed (the plan
  runs against the scene at that moment), with the sentence in the status row.
