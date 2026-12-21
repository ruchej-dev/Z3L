# 0333. The material window's form, preview and procedural gallery

- Status: Accepted; implements the owner's second material-window audit for U205
- Date: 2026-12-18

## Context

U204 widened the material window but its second audit found the result still unprofessional: a
gutters-wide stage in a 320 pt pane, preview controls split across rows and a cycling resolution
button, fixed 12-sample traces, a printable folder-name error trap, no colour pickers, a Decor
toggle that redrew its column width, labels that jumped between rows and centred numbers, two
tooltips on one map chip, a thumbnail that did not follow the draft, dead click targets on `?`,
a raw seed number in the Emboss card with no preview or saved preset, unfiltered texture roles and
a normal map that could only be sampled at a decor coordinate. The owner's Pozitano STL previewed
from its shadow side, and the UI skill had no visual-layout pass that would have caught any of it.

## Decision

- **Pozitano is the reference preview model.** The owner's `pozitano.stl` is shipped under
  `assets/preview/` as the first built-in Model and the default `PreviewModel`; its carved +Y
  facade is turned 180° around Z so it faces the preview camera and key light on −Y. A Model turn
  control adds quarter turns to any built-in or user mesh. The preview carries an exposure
  multiplier (default 1.35, 0.25..=4.0), samples chosen from 4/12/32, three visible resolution
  buttons (512/1024/2048 px), a closer zoom limit (0.12 of the base distance), one icon toolbar
  row, and a stage that fills the 320 pt column. All of these are view state, never document data.
- **The centre is a fixed settings column with a preview column.** Surface cards are row-aligned:
  Base, Decor, Normal map, Coat and Roughness variation on the left, each with a live preview tile
  on the right at the card's own height, and Emboss full width with its generated relief preview at
  the right of its fields. Decor and Normal map moved left; toggling a card off keeps its rows in
  place and disabled instead of collapsing a column, so the sibling rects never move.
- **The form has one grammar.** One fixed label column left-aligns every label, numeric fields
  right-align, adjacent buttons and label/field rows have an explicit 8 pt gap, and the free-text
  Folder field is gone: a folder picker lists the workspace folders, offers Root, and creates a new
  folder inline. Every RGB row has an `egui` colour well beside its three channels. `?` opens the
  explanatory sentence on click while keeping the hover. A map slot shows its thumbnail or an
  explicit placeholder icon and exactly one tooltip. The redundant Surface/id/library line above
  the cards is gone.
- **Textures are filtered by role.** The Textures gallery carries All / Base / Normal maps /
  Masks / Unused chips; the card count follows the filter. The third tab is a Procedural maps
  manager: its left tree filters All / Built-in structures / Workspace maps, the centre is a card
  gallery of the sixteen built-in presets and saved workspace maps with generated relief previews,
  and the right inspector shows the selected relief's parameters, `Use on material` (loads it into
  the draft's Emboss descriptor) and `Delete map` for a workspace map.
- **Emboss hides magic numbers and gains a saved recipe.** The seed field becomes a visual
  Variation picker showing four generated relief tiles; a built-in preset shows its readable name
  beside its code; the raw generator settings stay behind a collapsed `Generator settings` fold
  for a custom row. `Save as map…` names the current descriptor and writes it into the workspace
  library through `Workshop::save_procedural_map` with the usual validated backup; `Save map`
  emits it, and the procedural tab's Delete goes through `Workshop::delete_procedural_map`.
- **Normal maps have their own placement.** A Normal map record carries its own tile width and
  height, offset X/Y, grain angle and projection, the same way a decor does and like V-Ray's
  per-map UVW transform. The scene/tracer builds a separate normal-map coordinate per face and
  derives its tangent frame from it, with no decor required. Library schema 11 writes the mapping
  and named workspace procedural maps; an explicit upgrade from schema 10 copies the decor's
  mapping to a record's normal map when one exists, else 600 mm planar.
- **Trees share keyboard navigation and materials drag.** ArrowUp/ArrowDown move the selection
  through the visible rows of the material tree and the scene tree (view state; text fields and
  popups keep the arrows; the selected row scrolls into view). A workspace material row drags onto
  a workspace folder or library and moves immediately through the shared `Workshop` edit with a
  backup; a standard/external record is not a drag source and a dirty draft is refused with a
  sentence. Scene-tree reorder stays out of scope.
- **The UI skill gains a visual-layout pass.** `ui-design` now requires a native-size crop of every
  changed card/toolbar in both themes, measured gaps and alignments, right-aligned numbers,
  filled stages with no dead gutters, one-row controls, before/after toggle pictures, pressed
  controls, a purpose check for every field, and a retro line whenever a previous audit missed a
  failure.

## Consequences

- Library schema moves to 11; a schema-10 workshop library is upgraded explicitly with its old
  bytes kept as `library.json.v10.bak` — the schema-10 normal map inherits its decor's placement.
  A new or upgraded library carries optional named procedural maps. Existing schema 10 files do
  not load directly (ADR 0096).
- `GpuFace` stays 320 bytes: the normal map's six corner UV floats ride in spare channels of the
  normals, emitter and emboss coordinate slots, so the shader's tangent frame reads its own UVs.
- The Procedural tab's Save/Delete are material-library acts through the shared workshop layer;
  their UI acts (`Act::SaveProceduralMap`, `Act::DeleteProceduralMap`) and the drag move
  (`Act::MoveMaterial`) leave the document and its undo history untouched.
- The Normal-map card always draws its placement rows even before a picture is picked; the
  `Everything is rendered` rule is preserved because every field reaches the tracer.
