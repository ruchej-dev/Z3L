# 0407. The UI target registry is a bounded per-frame view-state snapshot

- Status: Accepted
- Date: 2026-12-23

## Context

`ui_inspect` reported only a partial hand-built window state and `ui_action` reached a fixed,
ad-hoc set of surfaces, panels, fields and controls (`UiRequest`, `UiField`, `UiControl`). A new
surface was invisible to an agent until someone added a variant and shell arm, and there was no
single place that said what was on screen, whether it was enabled, where it drew, or whether a
control was view state or a document command.

## Decision

- **One runtime registry per frame.** `crates/ui/src/targets.rs` owns `Target` (`id`, `label`,
  `kind`, `value`, `enabled`, `visible`, `tooltip`, `rect`, optional `command`) and a bounded
  `BTreeMap` (at most `MAX_TARGETS = 512`) kept in egui temp data. The shell clears it at the start
  of each frame, surfaces register while they draw, and the shell snapshots it at the end into
  `App::ui_targets` for the next frame's `ui_inspect` and `ui_action` calls.
- **Stable ids, never reused.** Existing highlight keys (`ui.header`, `ui.panel.scene`,
  `ui.assistant.field`, `ui.surface.materials`, …) stay the ids where they already existed; new
  ids follow `ui.<area>.<name>` and `ui.tree.node.<id>`, `ui.materials.row.<id>`,
  `ui.header.tab.<id>`. A new meaning gets a new id.
- **Bounded, filterable inspect.** `ui_inspect` keeps the existing window report and adds
  `targets` plus `target_total`, `target_offset` and `target_truncated`. `InspectRequest` adds
  optional `filter` (at most 128 characters), `kind` (one of ten kinds), `include_hidden`,
  `cursor` and `limit` (1 to 200, default 100). Bad kinds, limits, cursors and over-long filters
  are readable refusals, never silent clamping. Hidden targets are omitted by default.
- **Generalized view-state actions.** `UiRequest` gains `open_target`, `press`, `focus_target`,
  `type_target`, `select_target`, `reveal` and `highlight`, all acting on a target id in the
  snapshot. Every one is view state: no document revision, no undo entry, allowed in plan mode.
  Existing `open`, `close`, `switch_tab`, `panel`, `select`, `find_in_tree`, `focus`, `type`,
  `click` and `show_material` keep their wire shape and behaviour and now resolve their highlight
  targets through the same ids.
- **Command-backed controls are refused.** A target that dispatches a document command carries
  its `command` id; `press` refuses it and names the id, so document changes continue through the
  explicit `command_run` / `command_batch` contract and the person's confirmation/mode gate.
  Text is bounded (4096 characters) and every refusal is an EN/RU `Message`.
- **Nomenclature-window limit.** The catalogue window (`z3l catalogue`) is a separate process
  with no editor channel; its controls are not in the editor process's registry and
  `ui_inspect`/`ui_action` cannot reach them. A future task can either host it in-process or give
  that process its own channel; until then its controls are documented as outside this registry.
- **Surfaces started.** The registry is fed by the editor shell (header, ribbon, scene tree,
  panel surfaces, viewport, status/operation/material/product/palette/home/dialog hosts), the
  Materials window, Settings, the Render place, the camera card, the assistant panel and the
  confirm dialog; further card and popover rows register in later tasks without changing the
  wire contract.

## Consequences

- An agent can discover all visible controls, fields, rows and surfaces with their state and
  rectangle, then act by stable id without guessing a per-surface enum.
- The snapshot is one frame behind by design: a call is answered between frames, and the next
  frame shows its result.
- Registering is cheap and local to the drawing code; no surface keeps a second list of ids for
  the wire.
- A command-backed control can be inspected and highlighted but is never pressed through
  `ui_action`.
