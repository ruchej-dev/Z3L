# 0322. Preview models are bundled textured meshes, and the swatch keeps its render controls

- Status: Accepted; records the owner's answer of 2026-12-18 about preview models and controls
- Date: 2026-12-18

## Context

The window preview must show a flat panel, cube, sphere and a model such as a handle, support or
carving, with built-in models and models the owner prepares later. The question was how a model is
stored and what preview controls exist beyond shape/environment/Reset camera.

## Decision

- **A preview model is an ordinary textured mesh, bundled with the program.** The owner prepares
  the models later; each is a mesh with its material/texture, stored in a program resource folder
  beside the binary (not inside `library.json` or the document). The format is our scene file or a
  widely readable mesh format that carries the geometry, UVs, material and texture needed for a
  render; the shell loads it as a preview scene resource and never copies it into a material
  library.
- **The preview swatch controls are view state and are kept explicit:** shape/model selector
  (panel, cube, sphere, model), model picker (built-in presets and a user-provided model), three
  environments (dark studio, studio room, light studio), Reset camera, and the render controls
  borrowed from the asset-editor idea — live/pause preview, render once, preview resolution and pin
  the selected asset. None of these enters the document, the library or undo.
- A missing model/texture is a readable refusal in the preview, never a blank black pane; a
  built-in model missing from the resource folder is reported by path.

## Consequences

- Built-in preview models ship as normal render-ready resources; no proprietary preview assets are
  copied from another program.
- The preview code can cache the small preview scene separately from the final frame; the final
  tracer still draws the shape so the swatch and the picture agree.
- U203 implements the preview scenes/controls; U198 lays out the controls.

## Related

- [0319](0319-render-assets-have-an-immutable-type-and-the-material-window-is-an-asset-editor.md) —
  window layout and working rules.
- [0208](0208-a-renders-ranges-are-handed-in-as-bounds.md) — the trace settings the
  preview shares with the final render.
