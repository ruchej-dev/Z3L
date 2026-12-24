# Audit the interface, before and after

Mandatory for any change a person can see or touch. Not needed when code moves behind the same
pixels. Write the answers in the task note.

## Before the first edit

1. **UI spec** from `SKILL.md` is filled in.
2. **Inventory read:** `crates/ui/src/inventory.rs` (`ROWS`, `KEYS`),
   `crates/ui/src/node_actions.rs`, the nearest sibling card. Reuse what exists.
3. **Context-menu entries**, if any, pass this table:

   | Entry | Acts on the object under the pointer? | Expected here? | Saves which trip? | Verdict |
   |---|---|---|---|---|

   Admit only if the first three have good answers. Refuse document-wide and view commands, text
   entry and batch-only actions.
4. **Options:** for a new surface, two shapes with one line of trade-off each; choose by
   `checklist.md`.
5. **Screenshot of the current state**, if the surface exists. This is your "before".

## After the last edit

### A. Diff walk
Read the diff next to the spec. Every control, label, key and menu entry is in the spec.

### B. Walk the scenario as the maker
Write the real steps and count interactions:

```text
1. click panel in the model        (1)
2. click material name             (2)
3. click "Oak" under In project    (3) -> panel changes, status says ...
4. Ctrl+Z                          -> back to White
```

Then try the awkward paths: nothing selected, several selected, Escape half-way, a long name,
a second click on the same button.

### C. Look at the pixels

You can read images. The model reading them scales every large image down to about 1300×1300
pixels in area, so small text and 1–4 px gaps blur on a full-window screenshot. Therefore:

1. Take the full window once to judge the overall layout.
2. **Crop each card, toolbar and popup** to at most 1200×1200 and read the crops one by one.
3. Upscale a small crop 2× before judging alignment.
4. Take exact distances from rectangles in a headless test, not by eye.

Find how to produce screenshots: `app/src/ui_shots.rs` (offscreen), or a live run.

```sh
grep -n "fn " app/src/ui_shots.rs
convert full.png -crop 340x720+1580+60 +repage -resize 200% card.png
```

For every crop answer in writing, naming the file:

- Is any text cut, overlapping or touching a border?
- One label column? Fields end at one line?
- Are gaps between groups larger than inside groups?
- Is there a dead empty area?
- Can the current value of each control be read?
- Is the primary action obvious within a second?

Cover: longest value, narrowest width, both themes, 100 % and 200 %, each mode, disabled and error,
before and after each switch (did anything move?).

### D. Headless test
A `RawInput`-driven `egui::Context`: rectangles, focus order, Enter/Escape, filtering, enablement,
exact context-menu set, no document revision from view-only actions, window does not grow under a
moving pointer.

### E. Checklist and record
Answer `checklist.md`. If a defect slipped past an earlier audit, add the missing check to this
skill in the same change. Update the matching entry in the surfaces reference group if a surface, gesture or key changed. An accepted
failure goes to `plan/debt.md`.

## Verdict

```text
pre-flight:  spec filled; reused <...>; menu entries admitted / refused
scenario:    <N> interactions; awkward paths <result>
pixels:      <screenshot files>; findings and fixes
tests:       <names>
checklist:   PASS / FAIL lines
not checked: <what and why>
debt:        entries or none
```
