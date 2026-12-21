# 0379. A render area is dragged over the picture with a frame, and the fields follow

- Status: Accepted; extends [0357](0357-the-render-place-exposes-a-crop-rectangle-and-a-framed-region-on-one-shared-window-plan.md)
- Date: 2026-12-21

## Context

[0357](0357-the-render-place-exposes-a-crop-rectangle-and-a-framed-region-on-one-shared-window-plan.md)
gave the Render place an Area selector and four typed crop fields, so a maker who wants a detail
had to type pixel numbers with no view of where the rectangle lands. In the picture itself the
chosen area was invisible: the four numbers and the area selector were the only sign of the crop,
and an around-node region drew nothing either. The picture may itself be a crop from the last run,
so a screen rectangle cannot simply be treated as the whole frame.

## Decision

- **The Render place gets a `Region` tool in the picture toolbar, beside `View` and `Camera`.**
  The tool is enabled only when a picture exists, because there is nothing to drag over before the
  first run; its absence is explained with the same `RefusalRenderNoPicture` reason Fit uses.
  In Region mode a primary drag over the picture selects a rectangle; right/middle drag still
  pans the picture and the wheel still zooms, as in View mode. The tool leaves through its toolbar
  neighbours or Escape.
- **A drag writes the same settings the Frame card edits, live.** `Settings::set_crop_rect`
  selects `RenderArea::Crop` and writes `crop_x/y/width/height` on every drag frame, so the frame,
  the Area selector and the four pixel fields are one value in both directions. The drag is
  clamped to the picture and the frame and keeps the tracer's minimum side from `Bounds`; a typed
  crop outside the frame still prints its own sentence and disables Render.
- **The frame is painted over the picture.** The chosen area (the typed crop, the dragged
  rectangle, or the projected box of the chosen region node) is mapped into the picture's points;
  the four sides outside it are dimmed with the scrim, and the edge is drawn in the guide ink over
  a dark casing so it reads over a bright or a dark plate. `Picture` carries `PictureFrame`, the
  rectangle of the full render frame its pixels cover; an existing crop run's picture covers that
  crop, so a second drag maps into the region that picture shows. A picture of an older frame size
  is treated as the whole current frame.
- **Escape cancels a drag before it leaves the tool.** The area settings from before the drag are
  captured in `PictureView`; Escape restores them and suppresses the drag until the pointer is
  released (egui aborts its own drag on Escape while the button is still down), and the next
  Escape leaves Region mode for View. Leaving Region by any other mode clears a live drag the same
  way.
- **The shell computes the around-node frame, the page only maps it.** `RenderPlace::region_frame`
  calls the existing shared `region_rect` with the render camera and project, so the frame follows
  the node and the camera live; it draws nothing for a missing or out-of-frame node. No document
  command, revision or undo entry is added: the render area remains place view state (ADR 0357).

## Consequences

- `crates/ui/src/render_page.rs` carries `PictureFrame`, `FrameRect`, the `PictureMode::Region`
  drag state, `frame_to_screen`, `drag_frame_rect` and `paint_render_area`; `app/src/render_place.rs`
  records each run's `PictureFrame` on its `Job`, `Shown` and `Kept`, and `app/src/main.rs` hands
  the page the around-node `FrameRect`.
- Headless tests cover the frame geometry (full and cropped picture covers, clipping, minimum
  side, edge clamping), the drag's live field synchronization, Escape restoring the previous crop
  and then leaving the mode, the disabled tool with no picture, the four dim fills and two strokes
  of the overlay, and the shell's region frame; the offscreen shot
  `render-region-frame.png` shows the dragged frame in the Render place.
- The picture keeps its `PictureFrame` across exposure/denoise re-tones and light-mix
  recombination; a camera draft reports the full frame, so the overlay stays aligned while the
  camera moves.
