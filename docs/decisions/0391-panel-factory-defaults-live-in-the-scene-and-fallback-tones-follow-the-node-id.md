# 0391. Panel factory defaults live in the scene, and fallback tones follow the node id

- Status: Accepted; the fallback-tone clause superseded by [0416](0416-an-unassigned-panel-draws-one-neutral-placeholder.md); governs `model::PanelMaterialDefaults`, `project::SceneSettings.panel`, `panel.create` and `app/src/scene_build.rs`
- Date: 2026-12-21

## Context

Panel creation asked the catalogue for its first board (`boards().next()` / `collect().first()`), so
every new panel took whichever record happened to sort first and a workshop could not choose the
board, edge band or render finish its new panels should start with. The panel card could change a
created panel afterwards, but there was no factory default, and no way to keep one with the scene.

The owner also reported that arraying a panel appeared to change the material of a panel in another
frame. The stored materials were untouched: `app/src/scene_build.rs` painted a panel with no render
material from `PANEL_COLORS[palette_index % 3]`, where `palette_index` counted panels in tree order.
An array inserts its copied members before later frames in the tree, so every later panel stepped to
another fallback tone. The fallback was order-dependent even though `docs/domain/panels.md` already
described it as derived from `panel.id()`.

## Decision

**The fallback tone is a function of the panel id.** A panel with no render material still draws one
of the three neutral `PANEL_COLORS`, chosen by `panel.id()` rather than by its place in the tree.
Adding or removing a node, arraying a panel or reloading the same document therefore never repaints
an unrelated panel.

**The factory defaults are the scene's numbers.** `model::PanelMaterialDefaults` is one plain value
with three optional record ids: `board` (`ItemId` of a catalogue board), `edge` (`ItemId` of a
catalogue edge band) and `finish` (`MaterialRef` of a render material). `project::SceneSettings`
gains `panel: PanelMaterialDefaults` beside `overlay_lap` in the additive `settings` section of the
scene envelope. An empty set serializes as nothing, so the golden scene and every scene written
before this decision keep their bytes; a scene carrying defaults saves and reopens them with the
panels they built. The framing version and document schema do not move (ADR 0240, ADR 0096).

**Creation resolves the defaults once, with readable fallbacks.** The session is seeded from the
scene settings and answers `default_panel_board`, `default_panel_edge` and `default_panel_finish`:
the configured record when the catalogue/library still holds it; otherwise the first board in
catalogue id order, no edge band and no render appearance. The fallback is deterministic and never
another arbitrary record. `panel.create` gains optional `edge_band: Option<ItemId>` and
`finish: Option<MaterialRef>`: a rectangle panel with a default edge takes it on all four ends, a
contour panel keeps its ring ends bare because ring banding belongs to individual segments, and a
default finish assigns one base-only `Appearance` to the panel. Board, class, bend, trims, edge and
finish are written in one revision and one undo entry. The UI creation path, the palette, the plinth
and `panel.fill` all read the same session defaults.

**The Settings window edits the active scene.** A new *Scene* page (`SettingsSection::Scene`) lists
the board, edge and finish rows with readable record names, *No default* for unset, and a warning
naming a stale id and the fallback creation will use. *Reset defaults* clears all three. The page
writes the active document's `SceneSettings` through the shell, marks the tab dirty without moving a
document revision or an undo entry, and saves with the scene; it is never stored in `settings.json`
(ADR 0068). The seeded list of defaults is one set for all standard panel types for now, because the
domain has no per-type board selection yet; a per-type override can be added additively later.

## Consequences

- New panels take the configured board, edge band and render finish deterministically, and a
  workshop can choose them from Settings without editing a file.
- A scene opened beside a smaller catalogue or library still creates panels: stale ids fall back
  readably and the Settings page names them in warning ink.
- Arraying or deleting a panel no longer changes any unrelated panel's displayed tone.
- Existing scenes gain no new bytes until a default is selected; once selected, the defaults travel
  with the scene and are released with it.
- A default edge bands all four ends of a rectangle panel, which suits a shop that buys pre-banded
  stock; a shop with bare backs leaves the edge default unset or trims individual ends afterwards.
