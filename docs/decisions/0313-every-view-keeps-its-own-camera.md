# 0313. Every view keeps its own camera, and the active camera is only the render camera

- Status: Accepted; amends 0036 and 0049 for the viewport camera, and leaves the Render place's own
  camera choice (0304) unchanged
- Date: 2026-12-16

## Context

ADR 0036 made the document's active camera the camera the viewport draws through, and
`scene_build::scene_camera` therefore returned it for every tab and every split leaf whenever
`project.active_camera()` was set. Ticking the camera card's render toggle replaced the camera of
every view in the window, navigation and the projection toggle were disabled, and a person who
wanted a different angle in one leaf had to clear the render camera. The cutaway rule (U175) also
read only the document camera, so no view could look at a cutaway wall from its own eye.

The Render place already chooses its own camera without writing the document (ADR 0304), and the
document file stores only `active_camera` because a saved scene has no window state (ADR 0029,
0036). The viewport is a view and should behave like one: its camera belongs to the leaf, and the
document's active camera is the camera the scene renders from.

## Decision

- **One camera mode per leaf.** `view_layout::CameraMode` is `Free` (the leaf's own navigable
  camera), `Authored(Id)` (a temporary look through a scene camera), or `Pinned(Id)` (locked to that
  camera). The leaf keeps its free camera while in an authored mode, so leaving returns to it.
  Choosing or leaving a view camera changes no document revision and leaves no undo entry.
- **Navigation.** Orbit, pan, zoom, frame, home, a standard preset, a look or a roll on an
  `Authored` leaf releases it to `Free` before the gesture; a `Pinned` leaf ignores navigation and
  the projection toggle. A missing authored camera falls back to the leaf's free camera.
- **The card asks, the shell applies.** The camera card keeps its *Render the scene from this
  camera* toggle (`scene.active_camera.set`) and adds *Look from this camera* / *Free view* and
  *Pin view*, returned as a `ViewCameraRequest` the tab applies to the active leaf. The card is the
  one place that chooses a view camera; U188 adds the corner picker that lists the same choices.
- **Badge and cutaway.** A view looking through an authored camera draws a small camera chip, with a
  lock when pinned. The viewport evaluation cuts a saved cutaway wall from the active leaf's
  effective eye; the final render, headless renders, the CLI and the Render place keep the
  document's active camera through `evaluate_with`.
- **The file is unchanged.** The scene still stores only `active_camera`; per-leaf cameras and modes
  are session view state.

## Consequences

- Activating a scene camera (the render toggle) changes the render camera and no view's framing.
- Two split leaves can look through different cameras, or one free and one authored; orbiting one
  leaves its neighbour alone. Switching the active leaf re-evaluates the frame when its eye changes
  which cutaway walls are omitted.
- A view pinned to a deleted camera falls back to its free camera and is cleared on the next
  rebuild.
- The Render place still has its own camera selector; a view looking through a camera is not the
  render camera unless the scene says so.

## Related

- [0036](0036-cameras-and-lights-are-scene-objects.md) — cameras are scene objects and the file
  stores the active one.
- [0049](0049-the-viewport-toggles-its-own-projection.md) — the viewport's projection toggle; the
  toggle now follows the leaf's mode instead of the document camera.
- [0304](0304-the-render-place-is-a-picture-viewer-with-a-camera-mode-and-ready-sizes.md) — the
  Render place's independent camera choice.
