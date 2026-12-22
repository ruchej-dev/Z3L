# Ready shapes and worked examples

Copy the shape, then adapt. Find the project's existing widget for it before writing one.
The examples show **how to reason**. Do not copy their conclusions: your task differs, and the code
may have changed. Check every file they name.

## Property card

```text
Panel "Left side"                        <- identity
720 x 560 x 18 mm                        <- summary

Size
  Length        [     720 ] mm
  Width         [     560 ] mm
  Thickness     [      18 ] mm
Material
  Board         [■] White chipboard…  [v][...]
  Grain         [ Along | Across ]
Edges
  (small panel drawing, 4 clickable sides)
  Banding       [■] ABS 2 mm white    [v][...]
> Holes (4)
> Fasteners (2)
> Advanced
```

## Window with a long job

```text
[ result area: the biggest part ]        [ settings, scrolls ]
[ status: state · progress · time ]      [ primary button, fixed ]
```

States: empty, preview, running (progress + Cancel), done, out of date, failed (reason + retry).

## Preview then apply

1. Change -> preview in the model, document untouched.
2. Apply or Enter -> one command, one undo entry.
3. Cancel or Escape -> exactly as before.

## Example 1: "the material dropdown is inconvenient"

Weak answer: make the dropdown taller and add pictures.

Good reasoning:

- TASK: give this panel the right board. Mostly the same one as other panels.
- The catalogue is long and grows; the maker recognises decor by picture -> picker field.
- EXISTS: search `material_picker.rs`, `material_slot.rs`, `panel_card.rs`. The board and the
  render look are two different rows with two different sources; find out which one is meant.
- If a picker window already exists, reuse it for the other row. Do not write a second window.
- Add: "In this project" and "Recent" (up to 5) in the field popup; "Mixed" for multi-selection.
- UNDO: one change for all selected panels.

## Example 2: "add a button to set equal shelf spacing"

Weak answer: add the button to the shelf's card.

Good reasoning:

- The action is about **several** shelves in one niche, not one shelf.
- A card of one shelf is the wrong place. Candidates: the fill/shelf tool (at creation), and the
  selection actions when 2+ shelves are selected.
- Disabled with "Select two or more shelves in one niche".
- The owner asked for the card: say why one shelf's card is wrong, propose the selection action,
  wait. If the owner still wants the card, show the button only in the several-shelves state.
- Show the resulting distances in the model before applying.

## Example 3: "add an export button to the panel card"

Weak answer: add it.

Good reasoning: export concerns the whole project, not this panel. It belongs to the File menu and
command palette. Tell the owner and propose this. Do not add it to the card without agreement.

## Example 4: a settings dump

Weak: 30 rows of numbers in the order of the struct fields.

Good: order by the maker's task; presets for the usual cases; the 5 values changed often stay
visible; the rest under "Advanced"; every name is a word a carpenter or photographer knows;
dependent rows are disabled with a reason.
