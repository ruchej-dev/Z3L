# 0415. Context menus are four kinds with one skeleton and one host

- Status: Accepted. Amends ADR 0117's place list with `Place::Header` for a header control that
  echoes a key (the tree's Find button).
- Date: 2026-12-24

## Context

The node context menu grew by accreting whatever a surface needed: five transform modes, *Add child*,
*Insert from the catalogue*, *Name by geometry*, *Convert to group*, *Niche*, *Find in tree*, a
panel's build and the structural edits, all in one list. A panel offered twelve rows, most of them
window or creation commands that were already a press away on the ribbon, the band or the card. The
tree used `egui`'s own `Response::context_menu` host while the viewport used a separate `Area`, so
only one of them was reported to `Chrome::covers` and a press on a tree popup could reach the scene
underneath. The polyline's command menu drew raw `egui::Button` rows instead of the shared 24 pt row
grammar, and the node menu used a fixed width that could crop a long Russian or English label. The
owner's clean-room study of K3-Mebel's context menus asked for four small per-kind per-state menus
with a fixed skeleton and a single source of truth.

## Decision

- **R1 — four kinds only.** Every context menu is exactly one of: *Node* (a node's own actions),
  *Selection* (a multi-selection with the pointer on one of its members), *Empty-space* (the
  viewport background or the tree background) or *Command-in-flight* (a running operation's own
  menu: the fill operation and the polyline draft). No fifth kind and no mixed menu.
- **R2 — admission test.** A row is admitted only when it (1) acts on the object or selection under
  the pointer, (2) is expected on this node kind, and (3) saves at least two interactions compared
  with another surface. A document-wide or view command, text entry and a batch-only action do not
  qualify. A row that cannot run is absent, or visible-disabled with an EN/RU sentence; a row whose
  subject is a kind is declared through `Applies::Context(ActsOn)`.
- **R3 — fixed skeleton.**
  - Node: *Parameters*, *Rename* | state (*Hide/Show*, *Lock/Unlock*, *Isolate*) | level exits |
    kind edits in frequency order ending *Duplicate* | *Delete* last.
  - Empty-space: level exits | view rows (*Show all* disabled with a reason when nothing is hidden).
  - Selection: level exits | batch edits | *Delete selection* last; no single-node row.
  - Command-in-flight: alternatives with a tick | switches | *Finish* last.
- **R4 — one source of truth.** Capability rows live in `crates/ui/src/inventory.rs` with
  `Place::ContextMenu` and `Applies::Context(ActsOn)`. Session-only rows that dispatch no command
  (*Parameters*, *Rename*, the eye, the padlock, *Isolate*, level exits, *Show all*) are declared in
  `node_actions.rs` as view state. `view.tree.find` stays Ctrl+F and the tree header button and is
  declared `Place::Header`; `node.component.convert_to_group` and `probe.void` leave the context
  menu for their other places; `node.delete.many` gains `Place::ContextMenu`.
- **R5 — applicability and locking.** A refused row stays visible with an EN/RU reason; a locked node
  keeps view rows live and refuses every edit row with `MenuLocked`. One `NodeAction::edit_targets`
  list feeds both the menu's disabled state and `apply_node_action`'s pre-dispatch guard, so no edit
  row can bypass the lock sentence. View rows move no document revision and leave no undo entry;
  every edit row is one undo entry. One action prints the same word on every surface.
- **R6 — geometry.** Rows are 24 pt; the popup width is `max(178 pt, menu::natural_width)` measured
  from the active language's labels on every frame; there is no scrolling; ordinary node, selection
  and empty-space menus stay within eight rows and the richest menu fits a 640 x 480 window. The
  popup is pointer-anchored, reported to `Chrome::covers`, closed by Escape or an outside press
  without picking, a right click never selects, and a right drag pans.
- **R7 — tests are the gate.** Exact menu-set tests cover every node kind and state (panel, panel
  with class, group, component, product open/closed, object, camera, light, instance, drilling,
  inside an open frame/group, locked, multi-selection, empty with/without frame/group/hidden); the
  lock bypass regression fails before the guard; label fit is measured in both languages; the
  largest menu fits 640 x 480; the tree and viewport share one host; selection delete runs through
  the shell's one confirm and one undo.
- **R8 — the kind sentence.** A place is never added to a context menu without a sentence in the
  inventory row or the session row naming the kind it belongs to and the trip it saves.

## Implementation

- `node_actions::ContextMenu` is the one host: the tree records a right click in `TreeOutcome`
  (`MenuRequest`), `Document::show_scene_tree` opens the same host the viewport opens, and
  `design_area` draws it once over the scene after both panels. The tree no longer calls
  `Response::context_menu`.
- `node_actions::entries` classifies the subject into Node, Selection or Empty-space and builds the
  fixed skeleton; kind edits come from `inventory::in_place(Place::ContextMenu)` filtered by
  `Row::offers`; *Duplicate* selects the copy and asks the shell for Move mode.
- `menu::show` is the one row grammar for node, selection, empty-space, fill and polyline menus;
  `draw_menu` was rewritten onto it.
- Removed from context menus: transform modes and axes, *Add child*, *Insert from the catalogue*,
  *Name by geometry*, *Convert to group*, *Niche* and *Find in tree*. Their commands stay on the
  ribbon, palette, card or key.
- Keyboard row navigation inside an open menu is deferred to `plan/debt.md`; the rows stay
  reachable by pointer and through the accessibility tree.

## Consequences

- A right click is predictable: a node's menu is its own parameters, state, exits, kind edits and
  delete; a selection's menu is batch-only; empty space offers exits and *Show all*.
- The tree and viewport share one popup, one dismissal and one `Chrome::covers` rectangle; a menu
  opened on the tree no longer lets a press through to the scene.
- Adding a contextual command means adding an inventory row with its place, context and kind
  sentence, not editing a menu list.
- The longest active-language label widens the popup instead of being cropped; the popup never
  scrolls.
