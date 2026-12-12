# A parametric treatment opens a parameter card

## Situation

The panel card is one column of numbers inside a 300 pt inspector. A corner treatment was a combo
box that grew a radius field, or two chamfer fields, to its right; the row no longer fitted, and the
card scrolled sideways. Every parametric treatment that follows carries several numbers, so growing
the row again is not a layout to repair but a pattern to stop.

The fastener line (U147) is the second consumer: its record, end, span mode, inset and clearance do
not fit a row either.

## Decision

The inspector's main card carries short information and **a button that names what is set**. The
button opens one **parameter card** over the scene, drawn by one host in `crates/ui`
(`crates/ui/src/operation_card.rs`). The host owns the surface: the title, the close, the confirm
and Escape. The operation's own module draws the rows inside it.

- The card is an `egui::Area` on `Order::Middle`, anchored beside the inspector and kept inside the
  scene rectangle, so the model stays visible behind it.
- It is **chrome**: its rectangle reaches `Chrome::covers` through the tab's own last-frame record
  (the same rule the tool card follows, ADR 0080), and `xtask/src/ui_rules.rs` names the module in
  `HOST_OWNERS`.
- The card holds a **draft**. Nothing reaches the document while it is open: *Apply* writes exactly
  one command and one undo entry, and Escape, the close and *Cancel* write nothing.
- A treatment the document already holds, confirmed unchanged, writes no command and leaves no undo
  entry.
- The card is opaque (`theme::surface`), because a number read through the scene is a number
  misread; the tool card keeps the translucent chrome fill because it carries no field.

## Consequences

- A treatment's numbers have one home: the row names the treatment and lists its numbers on hover,
  and a parameter that grows a third field grows inside the card.
- There is no live preview: a corner cut appears when the card is confirmed. The rebuild is cheap,
  and the owner asked for one command at the confirm (U146, U147) — a preview is a separate decision
  that would put a panel's outline into `Session::preview`.
- The card is one frame behind the layout for chrome, exactly as the tool card is: `crates/ui` draws
  the card after the workspace, and the next frame's `Chrome` covers the rectangle it took.
- A window with fields owns Escape and Enter for the frame it is up, so the scene's key reader must
  not act on them (`app/src/document.rs`), like every other floating editor.
