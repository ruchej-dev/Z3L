# ADR 0301 — A draft matches the window, and a picture is never stretched past its pixels

Status: Accepted (2026-12-15)

The owner reported the render place's picture as awful, like a small resolution stretched over a big
size. Two things caused that impression: the draft asked for a fixed 1920 × 1080 while the place's
room can be larger on a big or high-density display, and the page fitted the picture to the whole room
whatever the picture's own pixels were, so egui enlarged the texture with a linear sampler and no
mipmaps. A draft of a few seconds also redrew its raw checkpoints over a finished picture while a
turned camera re-rendered.

Three rules settle it:

- **A draft follows the room.** While the draft is the auto size (the default, and what pressing Draft
  sets), the page writes the picture room's own physical size into Width and Height — `room_points ×
  pixels_per_point`, the long side capped at 2560 and every bound applied. The fields say the size the
  run will use, and the picture can be shown one pixel per pixel. Typing Width or Height, or choosing
  Print A4, turns the following off; pressing Draft turns it back on.
- **A picture is never enlarged past its pixels.** `native_window` fits the picture into the room by
  its aspect, then shrinks it further if that rectangle would be larger than one point per picture
  pixel at the display's scale. A small render sits sharp in air; it never smears across the place. A
  picture larger than the room still shrinks to fit.
- **A finished picture is not replaced by raw checkpoints.** While a redraw is in flight and the place
  already holds a finished image, the checkpoints (raw accumulators, noisy until the filter runs at the
  end) are dropped; the finished picture stays until the new denoised one arrives. The first run has
  nothing to keep and still shows its checkpoints as it goes.

Consequences: `Settings` carries `auto_size`, `fit_draft_to_room` runs in the page before the numbers
are drawn and `native_window` replaces the bare `fitted` in `paint_picture`; the Draft button reads
"Draft — window" while Print keeps its A4 size. The page never asks for a size outside the tracer's
bounds, and a display resize before a run is reflected in the fields and the picture.
