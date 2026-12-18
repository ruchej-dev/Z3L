# Render material assets: UI audit and design draft

Status: design draft, reviewed with the owner through the HTML mockup
(`docs/design/material-manager.html`, no JavaScript). Implementation is split into the U, Y and J
tasks in `plan/BACKLOG.md`.

The draft covers the render material library, not the furniture catalogue: the catalogue keeps its
own records (ADR 0217, 0255), while this library holds what the tracer shades with (ADR 0243,
0244, 0251, 0305, 0317).

## 1. Window layout

- **Left**: library tree — embedded standard library, workspace library, connected external
  libraries; nested folders and materials. A click selects a node and never collapses the tree;
  the chevron alone folds it. A selected folder shows its contents in the middle; a material
  shows its settings and preview. Library actions: connect/disconnect, save library as, rename,
  and a separate folder action scoped to the selected node.
- **Middle**: settings of the selected asset, dominant width. Surface and Light assets have
  different cards. Every visible control maps to a value the renderer reads; unsupported V-Ray
  parameters are not shown until implemented.
- **Right**: live preview — shape/model selector, environment selector, reset camera, and a
  compact usage/status panel.
- **Creation**: one asset-creation menu (Surface / Light / Texture, contextual to the tab),
  separate from folder creation. A type is chosen when the asset is created and cannot be switched
  in the inspector. A detail help button `?` carries explanations that would otherwise be inline
  prose.
- All compact map slots use a small thumbnail, an ellipsis pick button and a trash icon for
  removal; no text buttons "Replace"/"Remove".

## 2. Parameters audited against V-Ray documentation

Sources studied for behaviour and vocabulary only (clean room, AGENTS §4.6): V-Ray Asset Editor
(Chaos docs 109777030), Materials (109779765), Material Types (109790535), Generic / Diffuse /
Reflection / Refraction / Coat / Sheen / Self-Illumination / Opacity / Bump / Multipliers
(109778318 and children), Emissive (109779010), Light Material, and the light pages (Rectangle,
Sphere, Omni, Spot, IES).

### Surface material (kept/added in the draft)

| Control | Renderer status | Reason |
|---|---|---|
| Colour, metallic, IOR, roughness, transmission, specular, absorption | already rendered | PBR base; absorption only active when transmission > 0 |
| Decor: tile width/height, offset, projection, fibre axis, continuous angle 0..360° | already rendered (`DecorDirection::Angle`) | Done (U200, schema 8): one numeric grain angle field; `turns` is converted only when an older file upgrades and is no longer written |
| Roughness noise: pattern (5), strength, scale | already rendered | procedural variation already in the tracer |
| Bump and normal map + strength | already rendered | separate maps, both from the same height source when generated |
| Coat: weight, gloss %, IOR, tint | already rendered | one layer over the base |
| Emission on Surface | removed from Surface (U200) | emission belongs to the separate Light asset type; existing stored values survive edits of other fields |

Deliberately omitted until the renderer supports them: displacement, SSS, thin-walled, opacity
cutout, outline, material ID, multipliers, anisotropy/BRDF switch, V-Ray Bump/Normal/Local modes.

### Light material

- Light is a separate asset type, created as Light and never switched from Surface.
- Kept controls: colour or temperature mode (only one field visible at a time), intensity
  multiplier, emission mask texture, directionality/spread, near fade (start/end), emit on both
  sides.
- Removed from the draft: the Surface/Light switch, duplicate temperature switch + field,
  unrendered camera/reflection visibility flags, photometric lumen/Watt units (until a photometric
  model exists), and the general Decay mode (inverse-square stays fixed; only near fade and
  directionality tame hot spots close to a surface).
- V-Ray reference for masks: Light Material/Emissive use **Opacity/Transparency** colour/texture;
  `Multiply by Opacity` decides whether emission follows opacity or opacity is independent
  (additive transparency); `Color * Opacity`/Multipliers exist; light objects use a texture's
  alpha as opacity map, with map enable and texel resolution for importance sampling. V-Ray VFB
  "Masks" are post-processing masks and are unrelated to the material mask.

### Textures tab

- Textures are assets with preview, folder, search, replace and rename; the role is not stored on
  the texture (decor sRGB vs normal linear belongs to the material slot).
- Material tile size/offset stay on the material: one texture can tile differently per board.
- Whether texture identity becomes an id asset or stays a relative path is an open question.

## 3. Preview

- Shape/model selector uses icon buttons: flat panel, cube, sphere, model. Model presets: handle,
  support, carved overlay; user models can be added.
- Environment uses icon buttons: dark studio, studio room (softboxes, wall, floor), light studio;
  plus a reset-camera icon.
- Preview controls are view state only and are traced by the same renderer as the final picture.
- Preview models are ordinary textured meshes bundled in a program resource folder beside the
  binary (our scene format or a render-ready mesh format); the owner will provide the models later.
- The swatch keeps live/pause, render once, preview resolution and pin-selected-asset controls as
  view state (ADR 0322).

## 4. Library storage (decided, ADR 0321)

- A library is one folder with `library.json` and a shared `textures/` folder; records name
  pictures by relative path (e.g. `textures/oak.png`). Textures are indexed as assets by path and
  rename/move rewrites records atomically; a separate numeric texture-id registry is not
  introduced now, because one folder package is readable and portable as a unit.
- Save library as copies/writes a self-contained folder package with the same layout; external
  libraries are connected folders with that layout and stay read-only; an archive is an optional
  packaged form of the same manifest + textures layout, imported by the same reader. No second
  hidden format.
- Standard records stay embedded; an edit is a workspace override under the standard id, and
  Reset removes it. The old file is kept byte-for-byte as a backup on every Save/upgrade.

## 5. Renderer prerequisites

The UI must not expose dead controls. Before the corresponding cards land, the renderer needs:
Light emission-only sampling, temperature-to-RGB conversion, mask sampling and opacity modes,
directionality, near fade, two-sided emission; preview scene shapes/environments/models; and a
procedural emboss generator (see `docs/design/emboss.md`). Lamps are separate scene light objects,
never a material kind (ADR 0036; confirmed 2026-12-18); the Light material is only for emitting
surfaces.

## Related

- ADR 0319 — render assets are typed and the material window is an asset editor.
- ADR 0320 — procedural emboss derives height, normal and roughness from one field.
- ADR 0243, 0244, 0251, 0305, 0306, 0317, 0318 — existing material model and window decisions.
