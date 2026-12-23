# Surfaces — material window

Current ownership, not a proposal. Search headings and read only the matching entry.
Capability placement is owned by `crates/ui/src/inventory.rs` (ADR 0117).

## Material window (opened from the render place or the Render menu only)

**Owner:** `crates/ui/src/material_window.rs` (`MaterialWindow`, `Tab` , `Node` , `PreviewShape` , `PreviewEnvironment` , `UpgradeOffer` , `Act` , `Use` , `Preview` ,
`PreviewView` , `TexturePreview` , `TextureAsset` , `PreviewModel` , `PreviewModel::BUILTINS` , `PreviewModel::builtin_label` , `PreviewModel::user_path` ,
`preview_model` , `preview_model_picked` , `preview_resolution` , `preview_live` , `preview_pinned` , `emboss_card` , `emboss_row` , `count_row` ,
`emboss_preset_name` , `mask_picture` , `show` , `upgrade_banner` , `tree_pane` , `creation_controls` , `library_node` , `folder_node` , `texture_tree` ,
`texture_folder_node` , `centre_pane` , `folder_view` , `textures_centre` , `texture_details` , `texture_preview` , `texture_generator_form` ,
`texture_family_label` , `TextureGeneratorDraft` , `texture_display` , `texture_paint_slot` , `record_settings` , `map_slot` , `preview_pane` , `Editing` ,
`swatch` , `ink` , `thumbnail` , `WIDTH` , `HEIGHT` , `MIN_WIDTH` , `MIN_HEIGHT` , `TREE_WIDTH` , `PREVIEW_WIDTH` , `CENTRE_MIN` , `SWATCH` ),
`crates/ui/src/render_page.rs` (`materials_row`, `Action::Materials` ), `app/src/main.rs` (`material_window_frame`, `ask_for_preview_model` ,
`apply_library_refusal` , `show_library_refusal` , `refresh_material_use` , `refresh_material_thumbnails` , `refresh_material_preview` , `file_material` ,
`remove_material` , `reset_standard_material` , `write_materials` , `write_library` , `create_material_folder` , `ask_for_picture` , `ask_for_texture` ,
`take_material_picture` , `generate_material_texture` , `upgrade_library` ), `app/src/material_preview.rs` (`Preview`, `PreviewSpec` , `render_with_view` ,
`render_with_spec` , `scene_of` , `studio` , `preview_model` , `preview_camera` , `thumbnail` , `assets/preview/` ), `app/src/materials_watch.rs`
(`Refusal`, `Upgrade` ), `crates/materials/src/{material.rs,library.rs,wire.rs,store.rs,catalog.rs}` (`MaterialKind`, `Library::folders` ,
`Library::with_folder` , `Catalog::folders_of` , `Store::write_keeping_backup` , `Store::import_picture` , `Store::upgrade` ), `app/src/file_picker.rs`
(`PickMode::Picture`)

**Decisions:** ADR 0319 (three panes: library tree left, settings/folder contents centre, preview right with shape/environment/reset-camera icons and the live,
render-once, resolution and pin view-state toolbar; a click selects a node and never folds it, only the chevron folds; one typed Create asset menu
Surface/Light or Texture on the Textures tab, separate from the New folder action naming its target node; compact map slots with ellipsis picker and trash
icon; `?` help buttons and tooltips instead of inline prose; Surface and Light are immutable asset kinds stored in the record), ADR 0325 (the window opens
only from the Render place or the Render menu; an older workshop library is named in a short status-bar sentence and keeps its Upgrade library / Keep the
standard set banner on the window, and declining clears the sentence without writing), ADR 0317/0306/0251/0244/0243/0092; the tree is one bounded scroll
under search, count and creation controls and keeps its offset; the centre has an independent bounded field scroll; the window's 720 × 640 minimum fits both
languages, long labels truncate with tooltips, and no measured column may overflow its width or the window grows under the pointer (X108, X131, X164);
preview orbit/pan/zoom/reset are view state only, the pan by a right or middle drag, the flat sample board is 520 × 390 mm framed closer under a raking
dark-studio key, and the channel picture tiles use a 512 px preview beside the 24 px list chip (U207); U208 makes the existing fibre_stretch setting the
Grain stretch of the wood figure (warp, breaks and cathedral bends elongate along the board) and exposes it as a card row that converts a preset draft to a
custom row, with wood presets retuned to long flat-sawn oak figure; U209 gives Emboss the board Length and Width (schema 12, default 2800 × 1200 mm) in
place of one square tile, generates one non-periodic board map at ~1 texel/mm capped at 2048 on the long side, and maps it once across the surface; U210
keeps every pattern cell at the 240 mm reference tile's physical scale (wood bands/fine lines/warp, knot radius, fibre fibres and micro grain), retunes the
wood presets and depths to the EGGER 1300 × 2800 mm scans, and gives the six EGGER workshop records their matching board-sized emboss; a deleted record
leaves a danger-ink row with its id and the object draws the default material; U200 turns the Decor card's quarter-turn radios into one numeric
`Grain angle` field (shared `Scrub` , 0..359.9°, ° outside) and removes the Surface inspector's emission controls (Light owns emission; stored values
survive other edits), with the flat swatch rotating by the same direction/fibre formula the frame reads; U199 adds the tree action block's `Rename…` inline
row (folder path or external library name or workspace record; a material draft must be saved/reset first), `Save library as…` , and the `Library actions ▾`
popup (Export archive…, Import archive…, Connect library…), plus the Textures tab's `Rename texture…` inline row; every refusal is a wrapped sentence in the
tree action block and every success is neutral target feedback naming the node (ADR 0321, ADR 0326); U202 makes the Textures tab its own asset view over
`textures/` : the left tree lists every library's texture folders and the centre a bounded scroll of its textures under the search field, a selected texture
shows its path, library, a `Used by N materials` list naming each material and its slot (decor / normal map / emission mask) and the actions
`Rename or move…` (inline row taking a bare name or `folder/name.png` under `textures/` ), `Replace file…` , `Duplicate` and `Delete texture` (last,
disabled while a material names it with the reason), a standard or external library's texture is read-only with no actions, and the right pane paints the
selected picture under the same shape/environment/reset camera icon rows (a decor or mask slot sRGB colour, a normal-map slot linear data encoded to sRGB
for display) — no role is stored on the asset (ADR 0330); U203 makes the preview pane's controls behave: the picture traces one selected shape at a time
(the flat board, cube, sphere, or the Model shape's built-in handle/bracket/carving or a user model file read with the import reader), in the selected
studio (dark, studio room with a wall and softboxes, light), at the selected resolution (512/1024/2048 px, 12 samples), Live/Paused and Render once decide
when a trace is asked for, Pin keeps the shown material while another is selected, Reset camera returns the orbit and zoom to its start, and a missing model
is a refusal sentence in the window's notice — all view state, never a document edit (ADR 0322, ADR 0331); U205 (ADR 0333) makes the Surface centre a fixed
settings column (Base, Decor, Normal map, Coat, Roughness variation) beside live channel preview tiles, with Emboss full width and its generated relief
preview on the right; a folder picker replaces the free-text Folder field; every RGB row has a colour well; one left-aligned label column and right-aligned
numbers; gap-separated buttons; clickable `?` popups; a draft-following map thumbnail with one tooltip; a Procedural maps tab (All / Built-in structures /
Workspace maps, preview gallery, Use on material, Delete map), a visual four-tile Variation picker and Save as map on the Emboss card, texture role chips
All / Base / Normal maps / Masks / Unused, arrow-key selection in both trees and drag-and-drop material moves into workspace folders; the preview uses a
full-width stage, one icon row, exposure, 4/12/32 sample and three resolution buttons, a closer zoom and the owner's Pozitano facade as the default
reference model turned to the camera and key light with a quarter-turn model control; the normal map carries its own tile/offset/angle/projection mapping in
library schema 11 and a per-face coordinate in `Face::normal_uv` ; U201 draws the inspector from the asset type: a Light shows its Emission card only
(Temperature mode switch replacing the colour row with kelvin 1700–25000 K, intensity 0–1000, directionality 0–1, near fade start/end mm 0–10 m, Two-sided
switch and the mask map slot with ellipsis picker/trash icon and `Act::PickMask` ), never a Surface card or a type switch; a Surface shows Base, Decor,
Normal map, Coat and the Emboss card (checkbox, pattern picker with Custom first then the sixteen preset codes, Depth 0–2 mm, Board length and Board width
10–6000 mm, Grain angle 0–359.9°, Grain stretch 1–64, Ridge roughness, Valley contrast, and for a custom row the raw generator settings: fine grain, film,
pebble, bands, fine lines, warp, band/fine depth, breaks, band shape, valleys, fibre weight/stretch/warp/shape, pores
count/length/width/depth/scatter/shape, cracks count/length/width/depth and roughness noise), every control round-tripping to a validated record field, a
refusal a sentence in the card, Save/Reset unchanged (ADR 0332); Y30 (ADR 0364) adds the Textures tab's `Generate texture…` item and the
`texture_generator_form` right-pane form (family, name, size px, sheet mm, repeat, seed, two colour wells, family-dependent knot/plank/grout rows disabled
in place with their reason, Attach as decor and grain direction, Generate/Cancel) emitting `Act::GenerateTexture` through `MaterialRequest::TextureGenerate`
, with `generate_material_texture` in the shell; Y34 adds the Surface finish rows Subsurface, Subsurface radius (mm), Anisotropy and Dispersion (disabled
with a hint until transmission is above zero) and the Coat anisotropy row, each validated by the materials crate's own fields; U229 adds *Assign to object*
to the record action row (disabled with `MaterialUnsaved` while the draft is dirty or a fresh unsaved record), which hides the window behind a compact top
pick hint strip (`MaterialAssignArmed`, Cancel button) so the next primary viewport click assigns the record through `node.material.set` , selects the node,
returns the window with a status sentence, refuses a catalogue instance or non-surface node with its sentence, and cancels on Escape or the button without a
write

U244 adds the agent view-state API on top of the same window and no new visible control: `MaterialWindow::show_tab` opens on Materials, Textures or Procedural; `reveal_material` resolves a `MaterialId` or exact name (standard, workspace and read-only records), unfolds the library and ancestor folders, clears the search and Scene materials filter that would hide the row, selects the record with `Editing::of(record, library.is_editable(id))`, queues its tree row to scroll into view (`tree_scroll_to`), and returns a readable EN/RU refusal when the material is missing, ambiguous or the draft is dirty; `selected_material`, `visible_rows` and `material_rect` feed `ui_inspect` state `materials` (`open`, `tab`, `selected`, `visible_rows`) and the selected row/card/preview numeric target key `ui.materials.material` that the shell registers with `AssistantUi::remember_rect` and records through `ui_action show_material`; the action changes no document data and never writes the material library.
J43 extends the agent contract around the same view state: the system prompt and tool descriptions teach the agent to call `ui_action show_material` with optional `id`/`name`/`materials_tab` after `materials` create/edit, confirm through `ui_inspect` (`open`/`tab`/`selected`/`visible_rows`), and never ask the person to open the window, switch tabs or click the row manually.
