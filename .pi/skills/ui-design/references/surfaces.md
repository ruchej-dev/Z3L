# Surfaces — shell and view controls

This is the current ownership map, not the capability register. For action placement read
`crates/ui/src/inventory.rs` (ADR 0117); the surface filters it. Update only the entry that changed.

## Find the area first

- Shell, view switcher, settings, menus, theme, keymap — below.
- Tree, inspector, cards, catalogue — [surfaces-cards.md](surfaces-cards.md).
- Render place and live pane — [surfaces-render.md](surfaces-render.md).
- Material window — [surfaces-materials.md](surfaces-materials.md).
- Gestures, viewport and assistant — [surfaces-tools.md](surfaces-tools.md).

## Window, title, tabs, header

**Owner:** `app/src/main.rs` (`native_options`, `HeaderState` ), `app/src/header.rs` , `app/src/tabs.rs`

**Decisions:** ADR 0081 (one document per tab), 0064 (the header returns one action); U249 adds the visible `Check scene` button beside the File/Render menus opening Findings; U234 shows the short running build marker beside the wordmark with the full
`build_info::line()` on hover, and the window title carries product and short build

## Ribbon band and its tools

**Owner:** `crates/ui/src/toolbars.rs` (`show`, `show_group` , `show_value` ), `toolbars/{spec,list,state,ready}.rs` , `theme.rs` (`RIBBON_*`, `ribbon` ), `icons.rs`
(`ribbon_cell`, `ribbon_split_cell` )

**Decisions:** ADR 0066 (tabs and labelled tools), 0067 (one measured cell), 0091 (one const map, amended: a split cell is a full cell plus its caret), X36; U74 — a tool
with variants is a split cell: the main face runs the pinned method, the caret face beside it opens the list, and the pin is drawn only on the hot row; the
open list (`list::Shown::rect`) is chrome the shell reports through `Chrome::covers` , so it owns the pointer across its whole rectangle and one cursor
(X37); the row holds cells only (U76): a display amount is a workspace setting with its own page, which is where the ground shadow's intensity lives — the
ribbon draws its switch alone (U110); the Model tab's Create group carries the Profile cell (`bodies/profile`, `model` ink) that creates a default profile
member through `object.profile.create` in one undo entry (N42, X169); the Furniture tab's `furniture.contact` group draws the five contact-surface cells
(Set contact plane, Move to…, Mate by contact, Detach, Clear contact plane) with scene-family artwork and plain status-bar step sentences (Click to mate,
Tab changes plane, Esc cancels) driving the same selected-plane state as the shared Contact planes card; Mate by contact is the two-plane explicit mate atom
(`contact.mate`, U217, ADR 0385)

## Floating side panels (scene tree, inspector)

**Owner:** `app/src/side_panels.rs` (`Panels`, `PanelRects` , `Chrome` ), `crates/ui/src/settings.rs` (`PanelsSettings`)

**Decisions:** ADR 0080 (the strips float over the design space), U66/U72

## Context menus (node, selection, empty space, command in flight)

**Owner:** `crates/ui/src/node_actions.rs` (`entries`, `show` , `ContextMenu` , `MenuRequest` ), `crates/ui/src/menu.rs` (`Row`, `show`, `natural_width`), `crates/ui/src/inventory.rs` (`Place::ContextMenu`, `Place::Header`, `Applies`, `ActsOn` , `NodeKind` ), `crates/ui/src/draw_menu.rs` (polyline command menu), `crates/ui/src/scene_tree.rs` (`record_row_menu` , `MenuRequest` ), `app/src/document.rs` (`show_context_menu`, `context_menu` , `open_group_under_pointer` ), `app/src/main.rs` (`design_area` draws the one host), `app/src/side_panels.rs` (`Chrome::menu`)

**Decisions:** ADR 0415 (four kinds only — Node, Selection, Empty-space, Command-in-flight — with one fixed skeleton, one owner list, one lock guard and one popup host), 0117 (the inventory every surface filters; `Place::Header` for the tree's Find button), 0115 (click vs drag, empty space owns *Show all*), 0080 (the popup is chrome). Node skeleton: Parameters, Rename | Hide/Show, Lock/Unlock, Isolate | level exits (Close group, Open/Close frame) | creation rows on an open frame/group itself (Add panel, Add accessory; target the open frame/group at the menu point, both refused with `MenuLocked` on a locked target, Add panel disabled with the open-frame reason when no product is open) | kind edits ending Duplicate | Delete last. Selection skeleton: level exits | Group | Delete selection (`node.delete.many`, same Confirm as Delete key) last; no single-node rows. Empty-space: level exits | creation rows (Add panel, Add accessory) targeting the innermost open group under the pointer else the open frame, when an open frame/group is present | Show all disabled with a reason when nothing is hidden. Add panel arms the existing Panel fill (class/build on its card; the next click is one `panel.create` in the target) and Add accessory opens the generic insertion card (catalogue records plus interior assets) with the target as creation parent, so the next click is one `catalogue.insert`; neither row writes the document or adds a schema field, and Create fitting is not in any context menu (fittings keep their card/palette/insertion path, U262). Close group names the innermost open group whose bracketed world box the pointer ray crosses in empty viewport space, or that is/contains the pointed node or tree row (the tree background never names one); Close frame names the active frame; both stay enabled on locked nodes and write only view state, with no revision or undo entry. Command-in-flight (fill operation, polyline draft): alternatives with a tick | switches | Finish last. Rows are 24 pt, width `max(178, natural_width)` per active language, no scrolling, bounded and fitting 640x480; the enabled row under the pointer takes the popup hover fill (`theme::menu_hover`) inside an accent hairline in both themes, while a refused row keeps the quiet surface and its reason. Removed from menus: transform modes/axes, Add child, Insert from the catalogue, Create fitting, Name by geometry, Convert to group, Niche, Find in tree. A right click does not select; Escape or an outside press closes without picking; right drag pans; the tree and viewport open the same `ContextMenu` Area over the scene (`Chrome::covers`). Keyboard row navigation in an open menu is deferred to `plan/debt.md`. X180: a node menu's Duplicate row hands its new copy to the object move at the source point, the pointer carries it without changing the camera, click or Enter places copy and move in one undo entry, and Escape rolls the copy and its open edit scope back with no stray node (the palette's Duplicate entry runs the same path).

## View cluster (bottom centre)

**Owner:** `app/src/view_cluster.rs` (`show`, `mode_band` , `orientation_picker` , `navigation_buttons` , `style_buttons` , `layout_popover` , `settings_popover` ),
`crates/ui/src/display.rs` , `crates/ui/src/transform.rs` (`TransformMode::cell`)

**Decisions:** ADR 0093, 0079 (each layout remembers its views); the cluster keeps the bottom centre because the tool card follows the pointer (ADR 0119); it is two lines
— the transform tools above (the five mode cells, each wearing its key, the axes picker of ADR 0280 drawn only for the two free gestures, and the
`Consider contact planes` checkbox on a move or rotate tool) and the view's own controls below — because one row measured 860 pt of the 616 the narrowest
window allows and a wrapped row cannot fold a band (U153, ADR 0281); its display popover keeps the on-screen-display, the orientation widget, the projection
and a link to Settings › View — the ground shadow's switch and intensity live in the View tab (U64, U107); the contact switch is workspace view state
(`GizmoSettings::contact_move`/`contact_rotate`, U217, ADR 0385)

## Split views, dividers, orientation widget

**Owner:** `app/src/view_layout.rs` , `strip.rs` , `app/src/gizmo.rs` , `app/src/view_cluster.rs` (`camera_picker`)

**Decisions:** ADR 0079, 0080, 0313; each leaf carries a `CameraMode` (Free, Authored or Pinned), and a view looking through an authored camera draws a small camera chip
with a lock when pinned (U184) and the focus target overlay for that camera regardless of selection (X173; U227, U232, U235, U238, U242, `app/src/focus_gizmo.rs` : aim-target cube and
pointer focus ring, no vertical guide in the look-through view; the ring stays at the picked screen point until the camera/view changes; the look-through cube drag is damped while the free view keeps 1:1); a free/ordinary view draws the aim-target cube, eye ray and focus label only for a selected camera (U236, U242), never for the active camera alone; without selection or with another node selected the free view paints and hits no marker while the look-through view keeps its marker; the compact camera
picker beside the orientation widget lists *Free view*, authored scene cameras and the five standard orthographic views, marks the active leaf's current
choice, fits inside the corner at 640 pt and opens from the keyboard, switching only the active leaf as view state (U188); U240 adds a per-leaf `dof_preview` view switch exposed only in the viewport camera card's Lens section for an authored perspective non-pinhole camera view, blurring the rendered image under the overlays while the U213 dashed frame and the U235/U237/U238 focus handles stay sharp and the Render place/final render ignore it; Y69/Y73 add the fast render overlay inside an authored camera frame (ADR 0404): the top-centre 28 pt camera badge (`actions/quick-render`, compact `actions/lock` when pinned; accessible `Quick render`/`Быстрый рендер`, disabled with a reason while the preview is open) starts the preview in one click, idle draws no text strip, running/kept states show an icon-only 28 pt strip (Cancel danger X, Hide/Show eye-slash/eye, Render again, Clear bin) with tooltips/accessible names/Tab-Enter-Space and only progress/Draft preview/Ready/Out of date/error text, over a plate aligned to the U213 `camera_render_frame` and painted under the dashed frame, gizmos and aim/focus handles, cleared by view/camera/tool/leaf/pointer actions and marked Out of date by document/render-setting edits, with no document/undo/workspace write (`app/src/render_overlay.rs`, `app/src/render_place.rs`, `app/src/document.rs`)

## Status bar (three zones)

**Owner:** `app/src/status_bar.rs` (`status_command_ui`, `status_center_zone_ui` , `status_right_ui` , `status_measure_ui` , `status_void_ui` ), `document.rs`
(`status_info`, `begin_action` , `apply_status` ), `crates/ui/src/panel_points.rs` (`PointsDraft::step_hint`), `crates/ui/src/draw.rs`
(`DrawDraft::step_hint`)

**Decisions:** U249 adds a compact findings/warning chip from the chat's revision-cached inspect (no control in the bar); U64, `Document::busy` , `SLOW_REBUILD` ; it reports and draws no mode control — the transform band left it for the header (U115) and then for the bottom bar
(U153, ADR 0281); every active draw/point tool prints the next click, points left and Esc cancel, and a new pointer/key action clears the stale
error/notices before its own result lands (U224)

## Command palette (`Ctrl+K`)

**Owner:** `crates/ui/src/palette.rs` , `app/src/shortcuts.rs`

**Decisions:** one search field over `CommandRegistry::specs()` ; history is shell state

## Settings window and the workspace file

**Owner:** `crates/ui/src/settings.rs` (`SettingsSection`, `SettingsOutcome::rect` , `SETTINGS_WIDTH` , `SETTINGS_HEIGHT` , `show` , `appearance_ui` , `viewport_ui` ,
`scene_ui` , `workshop_ui` , `assistant_ui` , `icon_action` , `SceneMaterialDefaults` , `WorkshopView` ), `app/src/settings_store.rs` , `app/src/model_list.rs` (the *Assistant* page's model
listing, asked off the frame), `app/src/document.rs` (`scene_settings`, `set_scene_settings` , `settings_saved` )

**Decisions:** ADR 0068 (workspace lives outside the document), 0089 (palettes are data), 0235 (a provider preset is one address written into a field the person still
owns, and the endpoint's model list is view state of the page), 0391 (the *Scene* page edits the active scene's board/edge/finish factory defaults, marks
the tab dirty and saves with the scene, never in `settings.json` ); U231 fixes the modal to one 860 x 620 rectangle clamped to the screen with a 170 pt nav,
reserved scrollbar gutter and one bounded page scroll so no section, language or scrollbar moves it, groups the nav pages (Appearance, Viewport, Scene,
Shortcuts, Assistant) into collapsible frequent-open and rare-collapsed groups (Panels merged into Appearance, Files into Scene, Gizmo/Work
cursor/Display/Selection/Additional folded in Viewport, consent list folded in Assistant; J47 adds the Saved chats section with retention controls, inline-confirmed prune, result sentence and store path; J60 adds the Workshop page (`workshop_ui`, `WorkshopView`) editing `model::WorkshopProfile` millimetre fields with model ranges, read/write errors and read-only drilling presets), and uses existing `CONFIRM` /`RESTORE`/`REMOVE` icon buttons with
accessible labels for Done, resets and consent actions; U234 adds the About page (`about_ui`), showing the full `build_info::line()` passed in by the shell

## Prototype window

**Owner:** `crates/ui/src/prototype_window.rs` (`PrototypeWindow`, `Act`, `Draft`, `mechanism_candidates`), `app/src/main.rs` (`prototype_window_frame`, `apply_prototype_act`, prototype target handlers), `crates/engine/src/prototype_cmds.rs` (`prototype.instantiate`); **Decisions:** ADR 0315, Q3/Q4 (`plan/notes/Q3.md`, `Q4.md`): header *Prototypes* opens the library list, parameter card with catalogue board/mechanism pickers + Create in scene (one undo), a top refusal banner mirrored to the status bar, UI targets `ui.surface.prototypes`/`ui.prototypes.*`, and record form saved to `prototypes/<id>.json`; built-ins read-only, unclassed mechanism records accepted with width/extension/card fallback.
## Home surface

**Owner:** `crates/ui/src/home.rs`

**Decisions:** ADR 0068

## Theme, palettes, metrics, type scale

**Owner:** `crates/ui/src/theme.rs`

**Decisions:** ADR 0063, 0069, 0087 (viewport colours follow the theme), 0089

## Icons

**Owner:** `crates/ui/src/icons.rs` , `assets/README.md` , `assets/icons/STYLE_GUIDE.md` , `assets/icons/<theme>/`

**Decisions:** ADR 0055 (the UI rasterises icons), 0090 (families carry the colour)

## Text and language

**Owner:** `crates/text/src/messages.rs` , `crates/ui/src/settings.rs`

**Decisions:** ADR 0086 (one typed message per string)

## Keymap

**Owner:** `app/src/shortcuts.rs` , `crates/ui/src/editor/ribbon.rs` , `crates/ui/src/settings.rs` (`shortcut_table`)

**Decisions:** keys are shell state; no shortcut may shadow a text field; `Delete` removes one selected node at once and a multi-selection behind one question (ADR 0112)

## File menu, the system file picker, destructive question

**Owner:** `app/src/file_menu.rs` (`FileMenu`, `Confirm` , `Answer` , `MeshExportDialog`, `MeshScope`, `MeshExportChoice`), `app/src/file_picker.rs` (`Picker`, `Order` , `PickMode`, `mesh_file`)

**Decisions:** U45 (a close asks about unsaved changes), ADR 0112 (one host for the three destructive questions, Escape cancels, a question owns the keys), ADR 0182 (a
path is chosen in the operating system's own file manager, never typed: the pick runs on a worker thread and its answer lands at the frame boundary, in the
tab that asked — ADR 0081); K33 adds File > Export > Mesh…, one modal with an explicit Scene/Selection scope (default Selection when there is a selection, else Scene; disabled with a hint when nothing is selected) and GLB/STL format choice, then the format-filtered save picker and a readable overwrite question; the export changes no document revision or undo entry and CLI `z3l export-mesh` writes the same scene or named `--selection` subtree with `--force` required to replace a file (owner answer in `plan/notes/K32.md`)

## What the person is doing

Measuring a cabinet, choosing thickness, materials and grain, banding an edge, drilling a hole,
checking a shelf fits, moving a door on its pivot. Every screen serves one of those tasks.

## Vocabulary the UI uses

Node kinds: container, component, group, panel, path, body, primitive, camera, light. Panel faces
`A`/`B`; vertices and edges have stable ids; a pivot is not an origin. A sheet is stock; a part is
a panel/body; a band is edge banding. Use the canonical definitions in `PROJECT.md` and `docs/domain/`.
