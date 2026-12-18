# Audit the interface, before and after

This audit is mandatory, not a review ritual. It fires whenever a change adds or moves a thing a
person sees or touches: a panel, card, form, dialog, popup, ribbon cell, button, field, menu row
(especially a context-menu row), palette row, shortcut or empty-state message. A change that only
moves code behind the same pixels does not need it. The audit is written down — in the task note or
the review block — with evidence; "it looks fine" is not an answer.

The question is always the CAD engineer's: does this help me build the cabinet faster, without
guessing, without losing my place, and without a control I did not ask for?

## Before the first edit: the pre-flight audit

Write these lines into the task note before touching `crates/ui/` or the chrome:

1. **Inventory.** Read `crates/ui/src/inventory.rs` (`ROWS`, `KEYS`), the menu builder
   `crates/ui/src/node_actions.rs`, `references/surfaces.md`, and the nearest sibling card or
   panel. List the existing controls that already do the job or overlap it. Reuse one; a second way
   to do one thing is a finding, not a feature.
2. **Subject and context.** Name what the surface acts on — the selected node(s), the node under
   the pointer, the armed tool, the active view, the catalogue record — and the exact context that
   filters it (`Applies`, `ActsOn`). State what a multi-selection and an empty selection do.
3. **The engineer's path.** Before drawing anything, write how each use is reached:
   - from the object without leaving it (the primary path, counted in interactions);
   - by keyboard (shortcut, Tab order, Enter to commit, Escape to cancel);
   - by number (the shared field, unit outside, typed value = preview, range clamped with a reason;
     no slider for a dimension that must be exact);
   - by search (palette, tree filter, the list's own field);
   - out of a mistake (undo, or one confirmation only when undo cannot restore).
   Budget: the frequent action is ≤ 2 interactions from the current context, and every command
   has a keyboard or palette path. An action reachable only by search is not placed, it is hidden.
4. **Control inventory.** One line per control: `label (verb) | fact it edits | kind | enabled rule
   and reason | icon | key | place`. A control that changes nothing, repeats another row, repeats
   the section caption or is drawn empty is removed before it is built.
5. **Form logic.** Order follows the work the object is made in, grouped by intent with one caption
   per group; one label column aligned to one edge; numbers right-aligned, text left-aligned; explicit
   gaps between adjacent buttons and between label and field; one primary commit and a clear cancel;
   dependent fields disable with a reason or update together; validation shows a readable sentence,
   not a red border alone; the form fits the narrowest panel with the longest real value. Name each
   field's purpose in the control inventory: a magic number, raw code or unexplained seed is a finding
   — make it a labelled visual choice, preset, or remove it. A button that cycles hidden states is a
   finding: show the choices in one row when they fit. A toggle keeps one label column and one field
   width on both sides so a sibling column's x and width stay put; measure this before shipping.
6. **Context-menu admission.** Fill this table for every proposed entry, then delete the rest:

   | Entry | Acts on the subject under the pointer? | An engineer expects it here? | Replaces what trip? | Verdict |
   |---|---|---|---|---|

   Admit only if all are true: the subject owns it (its `ActsOn` matches), it is expected on this
   object at this moment, and removing it costs a trip to another surface. Refuse document-wide and
   view commands (they belong to the ribbon, view cluster or palette), text entry such as rename
   (a card field), batch actions (key and palette, ADR 0115) and anything that cannot run here.
   Order the survivors by workflow, one section per intent, destructive entries last, disabled with
   a reason. Empty space owns only what empty space owns. A menu that needs scrolling is a finding.
7. **Options.** Two or three shapes with their cost in code and learned conventions; choose one
   against `references/checklist.md`, not taste; record an ADR when the choice is not reversible.

## After the last edit: the post-flight audit

Run this on the diff, before the task is called done. Fix what fails; a failure accepted on purpose
is a `plan/debt.md` entry in the same change.

1. **Diff walk.** Read the diff with the pre-flight inventory beside it. Every control, row, label,
   key, icon and menu entry is in the inventory; anything added while coding gets its line now.
2. **Rubric.** Answer every line of `references/checklist.md` PASS, FAIL or n/a with evidence (file
   and symbol, a measured number, a test). One FAIL blocks unless accepted in debt.
3. **Worst case, every state.** Longest real value, narrowest panel, both themes, 100 % and 200 %
   scale, every mode, both opacity ends, disabled and error states. A state or mode switch changes
   controls in place — same rows, same order — so no edge moves when it flips. Scroll every long
   panel body to its bottom and read every row in both languages: a wrapped label shows its whole
   sentence, a row label names the maker's end or object instead of a bare storage number, and a
   record with more than one or two numbers opens the shared operation card instead of repeating
   its fields for every edge.
4. **Context menus.** Enumerate the entries for every subject kind the change touches and compare
   with the admitted set: an expected entry present, a refused or non-applicable entry absent, the
   destructive row last, each disabled row carrying its reason. Assert this in a test, not only by
   eye.
5. **Search and access.** Type the words a maker types into every new or changed search field: the
   match, the count, the empty answer and Escape. Confirm the frequent action still has its direct
   path; search is a rescue, not the only way.
6. **Visual layout pass.** For every layout change take the worst case in both themes, inspect
   native-size crops of every card, toolbar and stage, and answer in writing: one label alignment
   per card? numeric fields right-aligned? theme gap between buttons and between label/field? every
   stage fills its column with no dead gutter and no empty half-column? controls that fit one row
   sit in one row? every toggle keeps sibling rects fixed, proved by before/after pictures? every
   empty area owned by a preview or full-width card? every field explainable to a maker? Press every
   new control — help, picker, segmented button, keyboard arrow, drag payload and the thumbnail
   after a picture change — and check the visible answer, not only the returned value.
7. **Verification.** Headless where it is code — a `RawInput`-driven `egui::Context` for rectangles,
   focus, Enter/Escape, filtering, menu sets, enablement and no doc revision. Offscreen or live
   where it is the eye — contrast, translucency, drag feel, icon at its drawn size and the visual
   layout pass. Name which and which screenshot files were inspected.
8. **Record.** Verdict, failed lines, debt entries, ADR number, the skill/audit change when a
   failure escaped a previous audit, and the `references/surfaces.md` row when a surface, gesture
   or shortcut changed. A UI change is not done when it compiles; it is done when both audits are
   answered, every new control was pressed and the native-size result was looked at in both themes.

## The CAD engineer's expectations

- **Precision is the feature.** Exact numbers beat sliders, units are visible, defaults and ranges
  are measured, and a colour never carries a value's only meaning.
- **The model stays in front.** No wizard, no modal that hides the viewport; a long form folds,
  a live preview shows the result, cancel writes nothing, one undo entry restores.
- **Dense and quiet.** Compact rows, one fact per row, captions for groups, no decorative chrome.
  A control that serves none of the furniture-making steps is decoration and is removed.
- **Spatial memory.** The ribbon is stable; a mode changes controls in place; nothing reflows under
  the pointer; the same action keeps the same icon, label, key and place everywhere.
- **Findable and searchable.** Every list that can grow has a search or filter that matches the
  maker's term, reports the count, says when nothing matches and clears with Escape. The palette
  reaches every command; the ribbon still teaches the frequent ones.
- **Acts on what is seen.** The surface names its subject; a right click acts on the node under the
  pointer without silently changing the selection; a multi-selection acts once on all of it.
- **Destructive actions are last, labelled, and undo is the safety net.** Confirmation only when
  undo cannot restore; the destructive row is never the default row under the hand.

## The verdict block

```text
pre-flight: inventory read, existing controls reused, access path, menu entries admitted / culled
post-flight: checklist PASS / FAIL lines, worst-case value, menu set test, eyes check used
debt: entries filed, or none
```
