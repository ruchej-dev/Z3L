# Render material assets: UI audit and design draft

Status: design draft, reviewed with the owner through the HTML mockup
(`docs/design/material-manager.html`, no JavaScript). Implementation is split into the U, Y and J
tasks in `plan/BACKLOG.md`.

The draft covers the render material library, not the furniture catalogue: the catalogue keeps its
own records (ADR 0217, 0255), while this library holds what the tracer shades with (ADR 0243,
0244, 0251, 0305, 0317).

## 1. Window layout

Implemented in U204/U205 at 1216 × 752 (the golden ratio, inside the 1280 × 840 default window),
minimum 1000 × 620: a 248 pt library tree, dominant centre and 320 pt right preview/inspector, with
8 pt gaps on multiples of `theme::STEP`.

- **Left**: library tree — embedded standard library, workspace library, connected external
  libraries; nested folders and materials. A click selects a node and never collapses the tree;
  the chevron alone folds it. ArrowUp/ArrowDown move the selection through the visible rows (and the
  scene tree does the same); a workspace material drags onto a workspace folder or library and
  moves through the shared `Workshop` edit with a backup. A compact action row holds New folder
  (folder-add icon), Rename (rename icon), Save library as (save-as icon) and Library actions (more
  icon popup: connect/disconnect, export/import archive) with tooltips and accessible names.
- **Middle**: the Surface form is a fixed settings column (Base, Decor, Normal map, Coat, Roughness
  variation, Emboss full width) beside a channel-preview column: every card is row-aligned with a
  live preview tile at its own height and Emboss carries its generated relief preview at the right
  of its fields. Rows have one fixed label column left-aligned and right-aligned numeric fields;
  dependent cards keep their rows disabled instead of collapsing, so columns never move. Every RGB
  row has a colour well; absorption disables with transmission; the folder is chosen from a picker
  listing workspace folders and an inline new folder, not a free-text field. Emboss shows a readable
  preset name, a four-tile Variation picker instead of a raw seed, a collapsed Generator settings
  fold for a custom row, and Save as map stores its recipe. Every visible control maps to a value
  the renderer reads; unsupported V-Ray parameters are not shown until implemented.
- **Right**: live preview — one icon toolbar row for shape/model, environment and reset, a pin in
  the heading, an exposure scrub (0.25–4.0×, default 1.35), three 512/1024/2048 px resolution
  buttons, three 4/12/32 sample buttons, full-width Live/Render once rows and a 280 × 210 stage that
  fills the 320 pt column; Pozitano is the default built-in Model with its facade turned toward the
  camera and key light, and a turn control rotates any model by a quarter. On the Textures tab the
  column is the selected texture's inspector; on the Procedural maps tab it shows the selected
  relief, its parameters, Use on material and Delete map.
- **Creation**: one asset-creation menu (Surface / Light / Texture, contextual to the tab),
  separate from folder creation. A type is chosen when the asset is created and cannot be switched
  in the inspector. A detail help button `?` opens its explanation on click as well as hover.
- **Textures tab**: the centre is a bounded thumbnail card grid with All / Base / Normal maps /
  Masks / Unused role chips; cards show the real decoded picture, name/folder, library and used-by
  count; selection opens the inspector on the right. The shell decodes one thumbnail per asset
  (`materials::Catalog::texture_picture`) and hands it to the window; the window never reads files.
- **Procedural maps tab**: left tree filters All / Built-in structures / Workspace maps; centre
  gallery lists the sixteen built-in presets and saved workspace maps with generated relief
  previews; right inspector shows the descriptor, Use on material and Delete map for a workspace
  map.
- All compact map slots use a thumbnail (or explicit placeholder icon), an ellipsis pick button, a
  trash icon and one tooltip; texture actions (rename/move, replace, duplicate, delete) are icon
  buttons with tooltips and accessible names, and delete stays disabled with its reason while the
  asset is named; no text buttons "Replace"/"Remove".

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
| Bump and normal map + strength | already rendered | separate maps, both from the same height source when generated; the normal map has its own tile width/height, offset, angle and projection (schema 11, U205) like V-Ray's per-map UVW placement |
| Emboss | already rendered | procedural relief with readable structure names, visual variations, live preview, saved workspace maps and a collapsed generator fold (U205) |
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
- The swatch keeps live/pause, render once, 512/1024/2048 px resolution buttons, 4/12/32 samples,
  exposure (0.25–4.0×), closer zoom, Pin and reset-camera as view state (ADR 0322, ADR 0333). The
  reference Model is the owner's Pozitano facade, oriented so its carved side faces camera and key
  light; a built-in or user model can be turned a quarter at a time.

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
