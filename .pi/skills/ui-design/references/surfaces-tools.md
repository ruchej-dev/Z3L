# Surfaces — gestures, viewport and assistant

Current ownership, not a proposal. Search headings and read only the matching entry.
Capability placement is owned by `crates/ui/src/inventory.rs` (ADR 0117).

## The ruler (a transient measurement)

**Owner:** `crates/ui/src/measure.rs` (`Measure`, `MeasureStage` ), `crates/ui/src/editor/measure.rs` , `app/src/measure_gizmo.rs`

**Decisions:** ADR 0118 (an atom: no command, no document field, no undo entry), 0051 (the one snap resolver), 0103 (the one probe), 0029 (view state never enters the
document)

## The niche (the empty space under the pointer)

**Owner:** `crates/ui/src/void.rs` (`Void`, `VoidRefusal` , `pointer_point` ), `crates/ui/src/editor/void.rs` (`Editor::arm_void`, `toggle_void` , `void_measure` ),
`app/src/void_gizmo.rs` (`VoidGizmo`, `point_at` ), `app/src/status_bar.rs` (`status_void_ui`), `crates/ui/src/editor/fill.rs` (its first consumer)

**Decisions:** ADR 0118 (an atom: no command, no document field, no undo entry), 0103 (the one probe), 0106/0109 (what a niche is), 0029 (view state never enters the
document); the `V` key and the `furniture.panels.void` cell toggle it, the status bar names the cell, and the fill plans its part from the same value

## Drawing draft and its preview

**Owner:** `crates/ui/src/draw.rs` , `app/src/draw_gizmo.rs` (`paint_phantom`, `phantom_rings` , `paint_cone_phantom` , `cone_phantom_segments` )

**Decisions:** ADR 0048, 0052, 0076, 0077; a sphere draft stands two great-circle meridian rings on the plane while a cone draft stands straight generator lines to an apex
at the ribbon height (ADR 0139, 0141 amended V7); the running polyline's right-click menu is a Command-in-flight context menu drawn on `menu::show` rows with ticked alternatives and *Finish* last (ADR 0415)

## Grips on a contour

**Owner:** `crates/ui/src/contour_grips.rs` , `app/src/contour_gizmo.rs`

**Decisions:** ADR 0075

## Gizmos: move, rotate, extrude arrow, vertex

**Owner:** `app/src/{translate,rotate,extrude,vertex}_gizmo.rs` , `gizmo.rs` , `gizmo_math.rs` (`MoveKind`, `Target::move_kind` , `Target::contact_move` ,
`Target::contact_rotate` ), `app/src/contact_mate.rs` (`MateCandidate`, `collect_candidates` , `select_candidate` , `cycle_candidate` , `magnetic_snap` ),
`app/src/contact_gizmo.rs` (`PlaneOverlayStyle`, `styled_plane_overlay` , `ContactGizmo::overlay_specs` )

**Decisions:** ADR 0024, 0026, 0027, 0088, 0385; the translate arrows serve both moves — the free one keeps the pointer's distance, the furniture one offers only the axes
the document allows (ADR 0147); a single contact-bound item slides in its host face plane, previews another opposing host face under the pointer and drops
there as one `node.contact.place` , while a free-move lift is refused with the `OffPlane` sentence (H5, ADR 0369); Move/Rotate's `Consider contact planes`
switch gates scored candidate pairs with 28 % hysteresis, Tab/Shift+Tab and marker cycling, depth-tested active/source/other-candidate outlines and a status
sentence naming the chosen body and plane; a free body magnetically snaps to a nearby opposing target plane within the 15° cone, highlights both planes and
names the target (U217, ADR 0385); since U263 the free move also draws a round centre handle at the pivot and
one small square between each pair of axes (`MoveHandle::{Axis,Centre,Plane}`, `move_handle_shapes`, `hit_move_handle`, `paint_move_handles` in
`app/src/gizmo_math.rs`): pressing the centre moves in the camera-facing plane through the pivot, each square moves on its two frame axes, arrows keep the
single-axis drag and the exact-distance plates, both step-snap through `on_step` and commit one `node.placement.set_many`; hover lifts the handle ink
toward `theme::text`, the active handle takes `theme::accent` and fades the others, and both themes keep distinct readable inks

## Scene icons (camera, light) and picking

**Owner:** `app/src/scene_gizmo.rs` , `mesh_pick.rs`

**Decisions:** ADR 0036 (cameras and lights are scene objects), 0018 (picking ray-casts)

## Rubber-band selection

**Owner:** `crates/scene/src/band.rs` (`NdcRect`, `BandCoverage` , `SceneFrame::band_hits` ), `crates/ui/src/editor/selection.rs` (`SelectionBand`, `BandRule` ,
`BandView` , `Editor::select_band` ), `app/src/document.rs` (`update_band`), `app/src/mesh_pick.rs` (`pick_surface`), `crates/ui/src/theme.rs`
(`selection_band`)

**Decisions:** ADR 0137 (a drag right or down encloses and draws solid, left or up touches and draws dashed; an object is taken whole; the band starts only where no shape
is, a product envelope aside), 0022 (a closed container is one object), 0123 (work-area paint under the chrome)

## Viewport display styles, shadows, edges, strengths

**Owner:** `crates/ui/src/display.rs` (`shading_*`, `display_strength` , `contact_shadows` , `floor_opacity` ), `crates/scene/src/lib.rs` (`ShadingStyle`,
`ShadingStyle::Simple`, `ContactShadows` , `Grid::ink_strength` , `SceneFrame::edge_strength` , `SceneFrame::floor_opacity` ), `crates/render/src/lib.rs` (`ViewSpec::shadows`,
`ViewSpec::flat` , `CameraUniform::flat` , `shadow_uniform` , `sanitize_opacity` ), `crates/render/src/scene.wgsl` (`flat_encode`, `board_of`, `fs_mesh_source`),
`crates/render/src/geometry.rs` (`grid_vertices`, `edge_ink` ), `crates/render/src/pipelines.rs`
(`create_line_pipeline`, `floor_depth_state` , `floor_target` ), `app/src/view_layout.rs` (`Leaf::style`, `Leaf::shadows` ), `app/src/document.rs`
(`Display`), `assets/icons/view/simple.svg`

**Decisions:** ADR 0059, 0070, 0071, 0087, 0142, 0144; the style and the shadow switch are the view's, the three display strengths (grid, outlines, shadow) and the floor's
opacity are workspace values read at draw time and edited in Settings › View under one *Reset display*, while the shadow's per-view switch is the ribbon's
cell (U63, U64, U107, U108, U109, U110, X64); the outline ink is black on both variants, and the plate is blended after the opaque bodies with no depth
write, so it tints a part under the floor and keeps its shadow; Y93 adds `ShadingStyle::Simple` as the explicit simple view mode in the
six-entry style list (cluster popover and Settings combo, `simple` icon) and resolves `ViewSpec::flat` when the style is `Simple` or the
view's shadow switch is off: the shader writes the clamped sRGB base albedo plus emission with no lighting, specular, shadow map, ground
shadow, AO or tone curve, and the AO pass is skipped for that view while a frame of only flat views rebuilds neither shadow map nor
ground mask; both switches stay per-leaf view state with no document revision or undo

## Assistant panel (`Ctrl+J`)

**Owner:** `app/src/chat.rs` (`Chat`, `ChatAction`, `status_strip`, `status_summary`, `detail_overlay`, `detail_open`, `threshold_warning`, `continue_turn`, `sessions_panel`, `session_notices`, `open_saved_session`, `restore_last`, `start_prune`, `poll_prune`, `rename_active`, `set_session_pinned`, `delete_session` ), `crates/mcp/src/chat.rs` (`Turn`, `Turn::with_limit`, `Turn::resume_at_limit`, `Cost`, `Usage::cost`, `ChatBackend` ,
`Scripted` , `Reply::saying_so_far` ), `crates/mcp/src/openai.rs` (`read_stream`), `crates/mcp/src/sessions.rs` (`SessionStore`, `SessionWriter`, `SessionMeta`, `Record`, `Event`, `Retention`, `PruneReport`, `export_jsonl`, `export_markdown`, `signals`, `auto_title`, `display_lines`, `wire_messages`), `crates/ui/src/settings.rs` (`AssistantSettings`, `limits_ui`, `sessions_ui`), `app/src/main.rs` (`serve_chat`, `assistant` , `plan_mode` ), `app/src/cli/assistant.rs` (`perform`, `store`)

**Decisions:** ADR 0186 (the panel is the shell's, the port is `mcp` 's), 0187 (one message is one undo entry, the turn runs at a frame boundary, the stop is between
calls), 0189 (the model is an OpenAI-compatible endpoint and the key is never in the settings file), 0235 (the endpoint names its own models and the Go
tier's session header stays the program's), 0190 (plan and build are the person's switch, held by the session), 0230 (an answer may arrive in pieces and the
stop is the protocol's cancel); a `Window` like Settings and Home, one mode switch beside the sentence it stands for, and J46: an always-visible compact live
status strip above the pinned field showing state (Ready / Thinking / Waiting for model / Executing / Stopped / limit / error / idle timeout), elapsed seconds,
replies, turn/session tokens, backend-reported cost, step/checklist summary and one Stop (or Continue after an enabled reply limit); the field keeps Send
disabled while busy, the old hidden session-info icon/panel is removed, a bounded 140 pt detail Area opens above the strip with full prompt/completion/total/
cached usage, cost, checklist, backend and session id, and Settings › Assistant gains the Limits and control section (`turn_reply_limit` optional, soft token/
cost warnings per turn, J45 idle timeout) with turns unlimited by default (ADR 0400); U243 Findings stays behind the header button, U246: the transcript
follows only while the person is at the bottom (scrolling up pauses follow until returning to the bottom or pressing Jump latest), and an expanded reasoning
block is bounded to 200 pt in its own non-auto-scrolling ScrollArea with its Collapse/Expand and Copy header pinned outside it; U247: the input is a framed
pinned bottom zone with a top-edge resize handle (clamped 60–320 pt, height kept as Chat view state and a floor under 12-row auto-growth), the
checklist/status/consent/attachment block scrolls in its own bounded area above it, the window narrows to 320 pt, and Person/Agent/Tool-Note/Reasoning
blocks have distinct fills/edges, role captions, compact tool/note density and a 10 pt gap; since J47 the header's `Chats (N)` button opens an inline bounded saved-chat list with search, current marker, inline rename, pin/unpin, inline delete confirmation (irreversible; disabled for the current busy chat), restored/read-only/project-mismatch/corrupt notices, and Settings › Assistant gains `Saved chats` (retention days/count/size optional, inline-confirmed `Prune now`, result sentence and resolved store path) with EN/RU strings; the sidecar is local under the OS data directory (ADR 0402) and the list/search/export form is also `z3l assistant sessions list|show|export` and the read-only MCP `assistant_sessions` tool

U249 scene check and warnings: the header carries the visible `Check scene` control (`ui.header.check_scene`, shell action `scene.check`, `Ctrl+Shift+K`), the status bar shows a compact finding/warning summary, and the Findings panel rows show object names/ids and the world location (box centre, depth, approximate suffix); Check scene runs `resolve_instances` + `inspect`, opens Findings, selects/reveals the first finding's nodes and registers `ui.findings`, `ui.findings.check` and one `ui.findings.row.<key>` target per row as view state only; no modal and no document revision (U249, ADR 0410).

U245 UI target registry (ADR 0407): `crates/ui/src/targets.rs` registers stable-id targets per frame (`Target`, `TargetKind`, `ids::*`, `begin_frame`, `register`, `register_control`, `register_field`, `snapshot`) from the header, ribbon, scene tree, inspector/render/camera sections, Materials window, Settings, Render place, assistant, home, palette, product card, confirm dialog and shell surfaces; `ui_inspect` returns a bounded/filterable page (`UiTarget`, `TargetRect`, `select_targets`, `filter`, `kind`, `include_hidden`, `cursor`, `limit` 1..200), and `ui_action` adds view-state `open_target`/`press`/`focus_target`/`type_target`/`select_target`/`reveal`/`highlight` over those ids while command-backed targets are refused with their command id in `app/src/main.rs` (`open_target`, `press_target`, `focus_target`, `type_target`, `select_target`, `reveal_target`, `highlight_target`); the separate `z3l catalogue` process is outside the editor registry. J44 completes the agent contract on the same registry: the in-panel OpenAI chat wire offers `ui_inspect` through `MessageDoor::with_window` (same bounded/filterable snapshot and `materials` state as MCP), the system prompt and tool schemas teach the agent to call it before generalized `ui_action` target actions across the editor, Materials window, Settings, Render place, camera card, assistant and dialogs, `press` also handles render/ribbon/header tabs, off-screen tree/material rows remain selectable/revealable by stable id, and a selected material highlights through its row/card/preview rect; existing actions and J43 `show_material` stay compatible.
