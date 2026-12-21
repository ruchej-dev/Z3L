# ADR 0300 — The picture in the render place turns the render's own camera

Status: Accepted (2026-12-15)

The render place drew one still image and took the document's camera once, on the press of Render.
The owner asked whether the scene could be turned in the render itself: choosing the angle is part of
looking at the picture, and going back to the viewport to turn the view and then opening the place
again is two doors for one act.

The picture is the handle of the render's own camera:

- a primary drag over the picture turns the scene about the camera's target, a right or Shift-drag
  pans, and the wheel zooms — the viewport's own conventions and its own sensitivities, because a
  hand that learned to turn the model there should not learn a second gesture here;
- the place keeps that camera as view state of its own, detached from the scene's on the first
  gesture. An authored camera is pinned to an explicit basis and cannot orbit, so the free copy is an
  orbit camera around the same target with the eye, projection and lens the authored camera had, and
  the first drag continues from where the authored camera stood instead of jumping;
- the rail names the camera as `Free orbit` while the place holds one and offers **Reset to scene
  camera**, which drops it and returns to the document's camera; the document is never written, and
  no revision moves;
- a settled gesture redraws the picture from the new camera when the place already holds an image or
  a run: a drag when the hand lets go, the wheel after its notches pause, so a run of notches is one
  render. A run of the old camera is cancelled and the new one starts on the frame the worker has
  answered. A place that has never rendered only moves its camera and waits for Render;
- no gesture starts while no picture is drawn: the empty place keeps the system arrow over its air
  and its words, and the picture is a navigation surface only when there is one.

Consequences: `RenderPlace` owns `free_camera` and a pending redraw; `RenderPlace::camera_for`
resolves the camera every door uses; `render_page` returns `Action::Camera(CameraMove)` and
`Action::ResetCamera` from an interact over the painted picture; the shell polls every place and
starts the due redraw at the frame boundary. The saved image is always the picture of the camera the
place shows, and Reset is the one way back to the scene's own view.
