# 0297. A material is chosen in a browser window, and one kind's records are the first list

- Status: Accepted; settles the panel card's material row, which was a combo box over one long list,
  and sets the shape the hardware and edge-banding pickers reuse
- Date: 2026-12-15

## Context

The panel card chose its material from a combo box. A workshop's directory is not one list: it
holds boards, edge bands, profile, components and fasteners, each a kind with properties, a decor
and a family, and a maker choosing by group and filter cannot do it in a combo that grows to hundreds
of rows. The owner's rule for the card is short information plus a button that opens the surface
holding the choice (ADR 0292), and the material slot is not the parameter card an operation writes:
it is a browser over the directory, and it selects a record instead of editing one.

## Decision

**The panel's material row is a button naming its current record, and the button opens one
catalogue browser over the scene.** The browser is a module of `ui` (`material_picker`), an
`Area` on `Order::Middle` over the scene, with its rectangle handed to `Chrome::covers` so a press
inside it is chrome and never a pick or a camera gesture (ADR 0080). Escape and its close button
close it without a revision moved.

- **The left column lists the catalogue's sheet-material families**, in the registry's own order and
  in the interface language; the families are the kinds whose trait says `Sheet`, so a workshop's
  own kind arrives as a family without a code change.
- **The search field and the rows are the directory's own records** (the query index answers them),
  followed by the program's plain boards, which are boards a panel can name but not records a package
  sells (O36). Nothing is invented: no row exists without a record behind it.
- **The preview on the right reads the highlighted record's facts** — name, kind, thickness, decor,
  sheet size and whether it is the program's plain board. A row is taken with one press, and choosing
  it dispatches the same `panel.material.set` the combo dispatched: one command, one undo entry.
- **The browser is an atom of its own in the inventory** (`panel.material.pick`, a `Card` place),
  because it writes no document itself; it is not the render library's `MaterialWindow`, which edits
  a record and lives outside the document.
- **Hardware and edge banding reach the same surface later**, by giving the browser another family
  filter and another command on the row; this change ships the sheet families and the panel's
  material only.

## Consequences

- The panel card keeps one row for the board and one for its thickness, and the board's row is a
  button that never widens the card: a long record name is truncated on the button.
- The picker's families, search text, highlighted row and rectangle are view state of the panel
  card; the document and the undo history hold only the board the pick wrote.
- A future hardware or edge-banding picker reuses the window's layout, focus and chrome contract
  instead of growing a second combo.
- `cargo xtask ui-rules` owns the window through one `HOST_OWNERS` row, and
  `.pi/skills/ui-design/references/surfaces.md` names the file beside the other surfaces.
