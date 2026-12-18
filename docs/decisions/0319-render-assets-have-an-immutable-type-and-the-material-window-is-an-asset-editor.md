# 0319. Render assets have an immutable type, and the material window is an asset editor

- Status: Accepted; amends 0251, 0305, 0306 and 0317 for the render material library's shape and
  window layout
- Date: 2026-12-18

## Context

The material window grew from a flat record editor into a manager of standard, workspace, scene
and external libraries, with folders, overrides and a 3D preview (ADR 0251, 0305, 0317, 0318).
The owner's review of the UI found the layout backwards: tiles occupied the middle while the
material's settings sat in a narrow inspector. Creation mixed a material type and folder creation
in one row; clicking a folder or material could fold the tree; hints were long inline paragraphs;
standard preview controls were unclear; and a "Light" material carried a Surface/Light switch even
though an asset's type is fixed at creation.

V-Ray's Asset Editor was studied for behaviour and vocabulary only (Asset Editor, Generic and
Emissive materials, Material Layers/Attributes, light pages). Its relevant shape is: a library tree
on the left, the selected asset's own parameter set in the main area, a preview swatch beside it,
asset creation from a menu of types, and a separate library/preview workflow.

## Decision

- **The render material window is an asset editor: tree left, settings centre, preview right.**
  The tree selects libraries, folders, materials and textures; a click selects and never folds a
  node (only the disclosure chevron folds it). A selected folder shows its contents in the centre;
  a selected material shows its settings and preview. Settings are the dominant area, not a tile
  grid.
- **A render material has a fixed type chosen at creation.** `Surface` is the shaded PBR material
  (board, veneer, metal, paint, lacquer, glass, plastic, stone, wallpaper…); `Light` is the
  emission-only asset. The type is never switched in an inspector. Asset creation is one
  `Create asset` menu with `Surface` / `Light` (or `Texture` on the textures tab); folder creation
  is a separate tree action scoped to the selected node.
- **Everything shown is rendered.** A parameter appears in the editor only when the tracer or the
  preview reads it. Missing rendered Surface channels are exposed (absorption, specular, bump,
  normal map and strength, projection, coat fields, all five roughness-noise patterns); dead
  V-Ray controls (displacement, SSS, outline, material ID, multipliers, cutoffs, anisotropy,
  unrendered visibility flags, general decay) are not shown until implemented.
- **Grain orientation is one continuous angle 0..360°**, replacing the fixed 0/90/180/270
  quarter-turn buttons in the editor. The existing renderer already supports
  `DecorDirection::Angle`; the material schema must normalise the old `turns` field to it at the
  next library schema bump.
- **Light is an emission-only type with its own controls:** colour or temperature mode (one field
  at a time), intensity multiplier, emission mask texture, directionality/spread, near fade
  start/end, and two-sided emission. General inverse-square decay is not a UI choice; near fade is
  the local anti-hot-spot control. Photometric units, opacity-only/additive transparency and
  Compensate EV are added only with renderer support. A closed sphere with outward normals emits
  outwards in all directions with single-sided emission; the two-sided switch is for thin or open
  shells.
- **Textures are assets with their own tab and tree:** folder, name, preview, replace/rename, and
  reference list. A texture has no fixed role or colour space on the asset; the material slot
  decides decor sRGB vs linear normal map. Tile size/offset stay on the material.
- **Preview controls are icons and view state:** preview shape/model icon buttons (flat, cube,
  sphere, model presets handle/support/carved + user models), environment icon buttons (dark
  studio, studio room with softboxes, light studio) and a reset-camera icon. They never enter the
  document.
- **Library operations** (nested folders, rename library/folder/material, connect/disconnect
  external library, save library as) are available from the tree; the exact on-disk material
  folder layout is decided in `plan/questions.md` before implementation.
- **UI rules:** compact map slots use a thumbnail, an ellipsis picker and a trash icon; long
  explanations live in tooltips or `?` help buttons, never inline paragraphs; the UI never
  mentions V-Ray.

## Consequences

- The existing material window is replaced by the three-pane asset editor; its bounded scroll,
  minimum-size and no-self-growth fixes (X163, X164) are kept.
- The render material library schema bumps when the Surface/Light type, continuous direction,
  emboss descriptor and library layout land; old pre-1.0 files are upgraded explicitly with a
  kept backup (ADR 0096, 0306).
- The renderer must implement Light emission sampling, mask/temperature/directionality/near fade
  and preview environments before their UI controls are enabled; tasks Y18, Y19 and U198–U203
  carry the split.
- The assistant reaches the same material operations through commands/CLI and a skill (task J34),
  never by writing `library.json` directly.

## Related

- [0251](0251-a-material-is-edited-in-a-window-of-its-own.md) — the material window as chrome.
- [0305](0305-the-standard-material-library-is-embedded-and-procedural-roughness-is-noise.md) —
  embedded standard library and external folders.
- [0306](0306-a-workshop-material-library-upgrades-explicitly.md) — explicit upgrades.
- [0317](0317-a-material-saves-explicitly-and-standard-records-are-overridden.md) — explicit save,
  overrides, folders and the 3D preview.
- [0318](0318-an-upgradable-workshop-library-opens-the-materials-window-at-start.md) — bounded
  list and minimum window size.
- [0320](0320-a-procedural-emboss-derives-height-normal-and-roughness.md) — generated emboss.
- `docs/design/render-assets.md` — UI audit and parameter tables.
- `docs/design/material-manager.html` — HTML mockup (no JavaScript).
