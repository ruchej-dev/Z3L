# 0374. A camera is a depth-tested wireframe object, and a fresh camera has a level aim

- Status: Accepted
- Date: 2026-12-21

## Context

An authored camera was drawn as a fixed-size screen-space gizmo above the viewport, so it never
scaled with zoom, ignored depth and had no place in the rendered frame of the scene. A fresh
`camera.create` without `look_at` stored the caller's identity rotation, which in a Z-up world
points the lens straight down; the first photographic default tried for U212 composed a roll about
the lens axis and a steep pitch, so the horizon was banked and the view looked down. The camera
convention itself is fixed by ADR 0036 and `docs/domain/document.md`: local `-Z` looks, local `+Y`
is up, exactly as a light emits along `-Z`.

## Decision

- **The viewport draws the camera as a depth-tested wireframe figure in the scene frame.** It is a
  pyramid whose apex is the node origin and whose rectangular lens base lies at local `-Z`; the base
  keeps the camera resolution aspect with its longer side equal to the figure size, and the figure
  length is 1.2 times that side. A separate flat isosceles triangle sits above the top edge of the
  lens rectangle in the lens plane, pointing along local `+Y` for the camera up direction. The figure
  is one group of frame polylines carrying the camera id, so ordinary depth testing, picking and
  drag previews apply; the final render omits it, and a view looking through that camera omits its
  own figure.
- **The figure has a fixed world size from the workspace.** `ViewportSettings::camera_size_mm`
  (40..=1600 mm, default 200) is drawn through the evaluation and triggers a rebuild like any other
  display input; it is workspace state and never a document revision.
- **A fresh camera takes a level photographic aim.** `camera.create` without `look_at` keeps the
  placement translation and applies the default aim: local `-Z` looks along world `+Y` pitched 20°
  down, local `+X` stays world `+X` and local `+Y` stays near world `+Z`, so the horizon is level
  and there is no roll about the lens axis. An explicit `look_at` still uses `Placement::looking_at`
  for both cameras and lights.
- **One axis convention stays.** Camera aiming, the card's aim point, `camera_by_id` and the guide
  keep local `-Z` as the view direction and local `+Y` as up; no document axis or file schema
  changes.

## Consequences

- The camera is occluded by furniture and grows or shrinks when the viewport zooms, and its wireframe
  is pickable and moves under a drag through the ordinary frame line chains.
- A scene with an active authored camera draws the other cameras in a free view and hides the one the
  view looks through; the final render never contains a camera figure.
- The workspace gains a camera-figure size setting, and a camera created from the UI or the command
  without a target no longer points at the floor or carries a banked horizon.
