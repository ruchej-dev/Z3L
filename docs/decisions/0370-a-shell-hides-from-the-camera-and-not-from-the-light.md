# 0370. A shell hides from the camera and not from the light

- Status: Accepted
- Date: 2026-12-20

## Context

U175 gave a wall the saved `cutaway` flag and the frame left the whole branch out while the camera
stood on its outer side. That is right for the viewport and wrong for the final render: a room shell
whose near wall leaves the BVH also stops casting its shadow and bounces no light, so the room it
encloses is lit as an open box. The toggle was also reachable only through the API, and the room
builder's floor frame pointed its local `+Z` inward while every other shell piece points outward.

## Decision

- **Two rules, one predicate.** `Project::cutaway_omits` stays the one owner of "the camera stands
  outside this box". The evaluation has two modes: `View` omits the branch from the frame as
  before; `Render` keeps every node and marks the branch. `evaluate_render_with` builds the
  mark-mode frame from the active camera; `evaluate_with` and `evaluate_view_with` keep the
  viewport rule, so previews still follow the viewport's eye.
- **The mark rides the drawables.** In render mode a marked node's drawables — found by walking
  the drawable's ancestors — carry `Drawable::hidden_from_camera`. The frame keeps every triangle,
  light and shadow.
- **The tracer declines the face on camera rays alone.** `soup::Face` carries the flag into
  `GpuFace` as one `vec4<u32>` member (`x` the flag; the face grows from 336 to 352 bytes). The
  shader's `trace` takes a `decline` argument: the main loop's first bounce passes true, while
  shadow occlusion, guide rays, photons and later bounces pass false. A hidden face is skipped on
  the primary camera ray only and stays in the BVH for everything else.
- **A room shell is marked whole.** `scene.room.create` gives every piece — floor, ceiling, walls,
  and each opening's frame bars and glass — the saved flag; `SceneRoomCreate.cutaway` is removed
  (no migration before 1.0, ADR 0096). The floor frame turns outward (`z = -Z`, origin at the top
  of the slab) so its local `+Z` is the outer side like the walls' and ceiling's.
- **The toggle is a card row.** `node.cutaway.set` moves from `Api` to `Card`: a checkbox with the
  command's own message is drawn on the panel card above every category body and on the object
  card after its head, for a single selection. One click is one command and one undo entry.

## Consequences

- An orbit through a room hides only the surfaces between the eye and the interior in the viewport,
  from any side and from above or below, while the final render still receives the shell's shadows
  and secondary lighting.
- The render's frame is evaluated separately from the viewport's drawn frame, so starting a render
  costs one evaluation.
- The saved flag keeps its document meaning; removing it from a shell piece shows the piece in the
  viewport again and leaves the render unchanged.
