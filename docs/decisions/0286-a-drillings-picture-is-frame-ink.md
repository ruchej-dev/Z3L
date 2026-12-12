# 0286. A drilling's picture is frame ink, not screen-space paint

- Status: Accepted
- Date: 2026-12-12

## Context

ADR 0272 made a drilling a placed segment whose bores are derived, so nothing in the scene is drawn
for it: the viewport had to say where a line is. U131 said it with `egui` paint — an axis line and,
per bore, a cylinder of two 32-point rings, a translucent body and four walls — built on every scene
rebuild and painted over the model on every frame. That was right for the handful of lines a maker
drills by hand: one line is about forty `egui` shapes and a picture that ignores depth, which is what
a bore inside material needs to be seen at all.

I4 then imported the owner's own kitchen: 788 lines. The picture became 31 444 `egui` shapes a frame,
its build cost 4.4 s per rebuild (the derivation was per line and the derivation itself walks every
line per panel), and the picture read as a scribble of half-transparent hoops over the boards and as
long strokes across the room. Measured headless through an offscreen frame: 43.9 ms a frame with the
picture against 1.4 ms without it, and 8.9 ms of GPU for a whole scene of 1 251 objects. The scene
held; the picture did not.

The prior art the owner compared against is a browser viewer of the same kitchen, which draws each
line's picture as *geometry* — a cylinder mesh per hole, built once with the model — and whose frame
therefore costs nothing per line.

## Decision

**The frame draws a drilling, and the shell only picks it and ghosts the tool.**

- `app/src/scene_build.rs` turns each drilling node into chains of the frame's own line pass: the
  segment's axis and, per applied bore, a wire cylinder of two 12-point rings and four walls. They are
  `Polyline`s of the batched `LineList` pass — one draw call for the whole scene, depth-tested, tinted
  by the theme ink and by the selection highlight like every other chain.
- The axis is the segment the document stores. It is never stretched to the board a bore reaches: a
  drawer kit's hole lands 510 mm away on a cabinet side, and a line drawn that far reads as a stroke
  across the room.
- The depth test is the point: a bore lies inside the material, so the board hides it, and only the
  ring at a mouth that lies on a visible face is drawn. A picture that ignores depth is what striped.
- A drag preview moves the chains with the drawables: `Project::drilling_ids_under` puts a line's id
  in `gizmo_math::Target::drawables`, and `SceneFrame::with_world_translation` moves a chain whose id
  is in that list, exactly as it moves a solid.
- The shell keeps two jobs. `drilling_paint::pick` measures the hand against the line's projected
  segment, because a ray answers the board the line lies in. `drilling_paint::ring`/`outline` draw the
  ghost of the armed drill — a handful of strokes, not a scene of them.
- `drilling_paint::shapes_of` keeps one line per drilling for picking and no derivation: the
  per-bore `engine::drilled_holes` call that made it quadratic is gone from the frame path.

## Consequences

A kitchen of 788 lines builds its picture once per rebuild — 5 516 chains and 26 792 points, one draw
call — and costs no frame. The headless frame went from 43.9 ms to 3.3 ms and the rebuild from 4.4 s
to the import's own 0.37 s.

An imported bore is **not** a hole cut into the panel's mesh: the mesh path reports a panel's derived
holes (`PanelEval::drillings`) and does not cut them, so a bore still reads as a line picture and not
as missing material. That is unchanged by this record and is a separate decision: cutting a hole costs
a kernel boolean per hole, and 788 of them per rebuild is not affordable without measuring it first.

A maker who wants to see the machining inside a board asks for an x-ray display style; it belongs to
the same batched pass — a second line pipeline that ignores depth — and not to a per-frame painter.

The picture takes the frame's inks, so the `document` module's own drilling ink is gone; that module
still owes the inks of its other overlays and stays in `SHELL_INK_DEBT` in `xtask/src/ui_rules.rs`.
