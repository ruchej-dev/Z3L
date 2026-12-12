# 0282. A display setting is one cell that names its value, and the other values are a list

- Status: Accepted; takes the room ADR 0281 borrowed from the scene's bottom edge and replaces the
  state band of U118 with one cell that opens a list
- Date: 2026-12-12
- Governs `app/src/view_cluster.rs`, `crates/ui/src/menu.rs`, `crates/ui/src/icons.rs` (`menu_cell`),
  `crates/ui/src/display.rs`, `crates/text/src/messages.rs`, `app/src/document.rs`

## Context

The owner, 2026-12-11: *the scene's shading is five touching cells in the bottom bar — Shaded, Shaded
with edges, Wireframe, Hidden edges and the rest of the set — and that band is the widest thing in a
toolbar which now has to hold the transform tools and the axis picker too.*

The five cells were the right answer to the question U118 asked: five glyphs in a run read as five
switches, so they were made one value by drawing them as one band with the style in force pressed
(ADR 0113's grammar). What the grammar cost is width: measured on 2026-12-12 at the narrowest window
the shell opens, the five cells took **150 pt** of the **485** the cluster's lower row measured, and
the cluster itself measured **499 pt** over a 640 pt window (`plan/notes/U155.md`).

A band of states has a second cost that only shows in the hand: the neighbours of the filled cell are
one cell away, so a press meant for *the value I have* lands on *the value beside it* and the view is
redrawn in another style. A state band is the right control for a gesture — a mode — where pressing
the neighbour is the whole point. It is the wrong control for a setting whose value a person reads
and rarely changes.

## Decision

**The display style is one cell.** The cell draws the style in force: its own glyph, the short word the
table already held for it (`Edges`, `Shaded`, `Wire`, `Hidden`, `Ghost`) and a caret at its right edge.
A press on the cell opens the list and changes nothing; the whole cell is one press target, and there
is no face that runs a style.

**The list is the interface's own row list, not a band in a popup.** The five styles are drawn by
`menu::show` — the module the node context menus and the fill operation's menu already use — so the
tick stands in the same column, on the same left edge, and a row is as tall as a command row. Each
row pairs the style's glyph with its full name, because the cell's face is the short word and the
glyph is how a maker learns what each style looks like. Escape closes the list, a press outside it
closes it, and a choice closes it and asks the shell for that style.

**The row list leaves `node_actions`.** `Mark`, the row, the separator and the tick column moved to
`crates/ui/src/menu.rs` so a menu of commands and a menu of one value's states are drawn by one piece
of code; `node_actions::Entry` keeps its action and hands the drawing a row.

**A press that closes the list is the list's.** The cluster reports the rectangle its open popover
drew, and the shell reads it where it already reads the node menu's: a press outside dismisses the
list and picks nothing, so clicking away from the five styles does not also select the cabinet behind
them (U92's rule, now applied to the cluster's three popovers).

**The band's own words go.** `ShadingGroup` and its sentence described a band of five cells — "the
filled cell is the one it uses" — so both leave the table with the band. The cell's hover and its
accessible name are the style's full name, which is the fact a person needs there.

## Consequences

- The lower row of the cluster loses **45 to 56 pt**: the cluster measures **442.5 pt** in English and
  **453.8 pt** in Russian at the 640 pt window, against the **499 pt** it measured before, and the room
  ADR 0281 spent on the tools' own line is partly paid back.
- One press now separates reading the setting from changing it, and no press can change the style by
  accident. The cost is one press for a person who wants another style, and a list to read for one who
  wants to know which style is in force.
- The five styles are still one value owned by the active leaf, so two views can differ (`ClusterView`
  reads the leaf's style, `ClusterAction::SetStyle` writes it) — the command, the frame data and the
  renderer are untouched.
- `menu.rs` is the interface's one row list. A surface that needs alternatives adds a caller, not a
  second drawing, and `cargo xtask ui-rules` keeps the popup's host ownership in `view_cluster.rs`.
- The layout and display-settings popovers of the same cluster inherit the press rule above: a press
  outside them no longer picks through them either.

## Related

- [0113](0113-select-is-the-state-a-window-opens-in.md) — the state band the five cells copied.
- [0281](0281-the-transform-modes-are-the-bottom-bars-and-wear-their-keys.md) — the tools' line that
  made the cluster's width a budget, and the record that named U155 as the way to buy it back.
- [0080](0080-the-floating-surface-is-chrome.md) — a surface over the scene is chrome.
- Plan: U118 (the band), U155 (this cell), U156 (the settings menu the same grammar reaches next).
