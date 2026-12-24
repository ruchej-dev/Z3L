# 0404. A fast render overlays the authored camera view without leaving it

- Status: Accepted
- Date: 2026-12-23

## Context

Checking a lighting or framing idea over an authored camera meant leaving the camera view for the
Render place or a live render pane. Y69 was filed spec-first from the owner's request: a fast
preview drawn inside the camera view's U213 dashed frame, hideable and clearable, without touching
the scene or the document and while preserving the camera aim/focus handles. The owner approved the
UI specification and its eight questions before code.

## Decision

1. **One overlay per tab, inside the authored camera view.** The overlay belongs to the active
   scene leaf only while it looks through an authored camera (`CameraMode::Authored` or `Pinned`),
   though the camera node need not be selected (U242's marker rule stays). A compact strip is drawn
   centred at the frame's top (below the camera chip when the frame starts at the view top, clear of
   the floating side panels) and is present while idle too, so `Fast render` is one click away
   inside the frame. It is view chrome, not a command, ribbon cell, icon or context-menu row.
2. **The plate is the camera frame.** The render always uses the looked-through authored camera and
   its film size, area = Whole frame (ignoring the Render place's crop/region), and the current
   Render place's look, exposure, environment, lights, materials, bounces and exposure read-only.
   The worker request preserves the camera film aspect through `camera_render_frame`/`camera.size`,
   and the plate is painted fitted inside that U213 rectangle, clipped to it, under the dashed
   frame, gizmos, aim/focus handles and selection overlays. The Render place's kept picture, save
   state and light mix are never touched.
3. **The preview pipeline is the fast path.** The overlay has its own preview place and persistent
   worker (latest-wins queue, cancel at batch boundaries, adaptive Y68/Y70 sides and batch
   targets), starting with a one-sample interactive draft and promoting while still to progressive
   accumulation toward the chosen quality sample count and time budget (the existing 2 s preview
   budget when the chosen budget is zero), without the learned pass or a full final grid. Its
   adaptive long side is capped to the physical long side of the on-screen frame. A finished
   result is `Draft preview` below the chosen samples and `Ready` when the chosen count is reached.
4. **Clear on the next action; Out of date on another surface's edit.** Any view, camera, navigation,
   aim/focus/lens/size, tool, leaf, layout, tab or viewport pointer/click/wheel action clears the
   overlay and cancels its run (Hide/Show/Clear/Render again are exempt). A scene, visibility,
   material, environment or render-setting change arriving while the plate is kept marks it
   `Out of date` with `Render again`/`Clear render`; no stale plate is painted as current. A scene
   click performs its normal pick/tool action and then clears the overlay. Escape cancels/clears
   only when no tool, popup, card or field owns it.
5. **Hide/Show keeps work; Clear and Cancel drop it.** Hide removes the plate and badge but keeps
   the result and an in-flight run, with progress and `Show` left in the strip; Show returns it
   immediately without tracing. Clear (or Cancel while running) cancels and drops the run and its
   textures, returning to the plain camera view and dashed frame. Neither writes a document
   revision, undo entry, workspace setting or Render place state.
6. **Words and scope.** New messages are EN/RU `Message` rows (Fast render, Render again, Hide, Show,
   Clear render, overlay progress/ready/out-of-date/failure). No default shortcut or inventory row
   is added in this first cut; per-leaf overlays are deferred.

## Consequences

- `app/src/render_overlay.rs`: `RenderOverlay`, `OverlayTarget`, `OverlaySnapshot`,
  `OverlayAction`, `PlateBadge`, `paint_plate`, `show_strip`; `xtask/src/ui_rules.rs` owns its
  strip host.
- `app/src/render_place.rs`: `OverlayLimits`, `RenderPlace::overlay`, `prepare_overlay`,
  `start_overlay_draft`, `start_overlay_progressive`, `overlay_run`, `take_due_overlay_progressive`,
  `clear_overlay` and the preview-side/sample/budget choices.
- `app/src/document.rs`: overlay fields and lifecycle (`start_render_overlay`, `poll_render_overlay`,
  `sync_render_overlay`, `clear_render_overlay`, `render_overlay_rect`, auto-clear and out-of-date
  rules, painting under U213/handles); `app/src/main.rs`: action handling, frame polling/progressive,
  tab-switch and Render-place clearing, `Chrome` ownership; `app/src/side_panels.rs`: `Chrome.overlay`.
- `crates/text/src/messages.rs`, `docs/performance.md` §1.18, `.pi/skills/ui-design/references/
  surfaces-render.md` and `surfaces.md`, `plan/map.md`, raw frame tests, `render_place` CPU/GPU
  tests and ignored both-theme EN/RU `ui_shots` (`camera-fast-render-*`).


## Y73 addendum (2026-12-23)

The owner refined the interface after Y69 without changing the overlay's contract:

1. **The top-centre badge is the idle control.** The passive U184 camera chip becomes a 28 pt
   clickable camera button (`actions/quick-render.svg`: body, lens and shutter/flash; compact
   `actions/lock.svg` beside it when pinned) with EN `Quick render` / RU `Быстрый рендер`, the
   Y69 hint and an accessible button name; while a matching overlay target exists it is disabled
   with the busy reason so it never duplicates Cancel/Render again/Clear. Idle draws no strip and
   no duplicate `Fast render` text; a refusal shows a text-only failure status strip and the
   badge stays available for retry. The badge and strip rectangles join `Chrome`, so a press on
   either never picks or clears the scene through it.
2. **The active strip is icon-only.** Running/kept/out-of-date states use 28 pt cells: Cancel
   (`actions/cancel-render.svg`, danger X), Hide/Show (`actions/hidden.svg` / `actions/visible.svg`),
   Render again (`actions/render-again.svg`) and Clear render (`actions/delete.svg`), each with a
   tooltip, accessible name, Tab order and Enter/Space activation; Escape keeps Y69's precedence.
   Only progress, Draft preview/Ready/Out of date and the failure sentence remain text.
3. **Everything else stays Y69.** Plate alignment to the U213 frame, camera film aspect, whole-frame
   area, read-only Render place settings, adaptive preview pipeline/caps/cancel budget, Hide/Show
   keeping result/run, Clear/Cancel dropping, Out of date on document/render-setting edits,
   auto-clear on view/camera/tool/leaf/pointer actions, one overlay per tab, and no document,
   undo, workspace or Render place write. New icons follow `assets/icons/STYLE_GUIDE.md` §19 and
   `assets/README.md` (theme table row, role inks, 24 grid, fallback tests).
