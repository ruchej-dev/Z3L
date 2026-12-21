# Review form

Answer every line **PASS**, **FAIL** or **n/a** with one line of evidence (file and symbol, a
measured number, or the test name). A line without evidence is not answered. The form is a checklist,
not a score: one FAIL blocks the change, and a FAIL you decide to accept goes to `plan/debt.md` in
the same change.

## A. Function

1. One primary action on the surface; a second one is a menu, a palette or a separate screen.
2. The person can tell what the surface acts on: the selected node, the armed tool, the active view.
3. Every control changes something or says why it cannot (disabled with a reason, not a tooltip).
4. The action is reversible by undo, or it asks once and names what it destroys.
5. No document mutation outside a command; no revision written by a fold, a hover or a camera move.

## B. Perception

6. Feedback starts on the press frame; a rebuild over the budget announces itself first.
7. Nothing is distinguished by colour alone; selection, error and focus each have a second cue.
8. Contrast measured with `theme::contrast_ratio` meets 4.5:1 (text) / 3:1 (icons, boundaries) in
   **both** variants of every preset the change touches.
9. A floating surface stays legible over the model at `MIN_PANEL_OPACITY` and at 100 %.

## C. Motor

10. Every target is at least 24 × 24 pt, and a new target has slack around its drawn shape
    comparable to the existing gizmo hit radii.
11. Click and drag are separated by a distance threshold; a drag captures the pointer and survives
    leaving the widget.
12. Nothing is reachable only by hover, only by double-click, or only by an undocumented modifier.
13. Esc, a second click and undo restore the previous state of every armed tool and preview.

## D. Consistency

14. Colours, radii and heights come from `theme.rs`; no literal colour outside it.
15. The action already existed elsewhere: same icon, label, shortcut and place, or the old one is
    removed in this change.
16. State that is not document data lives in the session or the shell, not in `Project`.

## E. Text and language

17. Every string is a message id in `crates/text`; no literal in a widget.
18. The unit is outside the field; the term is the glossary's term; the label is the verb.
19. Both languages read correctly and neither is cut off by the layout.

## F. Scope

20. A new default, mode, gesture or second way to do one thing has the owner's approval and an ADR.
21. The change updates `references/surfaces.md` when it adds a surface, a gesture or a shortcut.

## G. Placement

22. The capability has one row in `crates/ui/src/inventory.rs` (`ROWS`): its places are true today,
    its context matches every surface that filters it, and its key and icon are bound once. No
    surface keeps its own list of ids (ADR 0117).
23. Every mechanism the change uses had an owner before it: a shared one is a declared atom in
    `ATOMS` with its id, key, cursor and cancel, not a second copy inside this tool (ADR 0118).
24. A new drawing under `assets/icons/` follows `assets/icons/STYLE_GUIDE.md`, has its row in
    `assets/README.md`, and means the action it draws; a live button without art is a finding
    (AGENTS.md §4.12).

## H. Layout in every state

25. A mode or a state switch changes controls in place: the same rows in the same order, one row
    per fact, so neither the width nor the height of the surface moves between the states.
26. No row exceeds its column, and a user string is truncated or wrapped instead of widening the
    surface. The check uses the longest real value (a material's full name), never the fixture's
    short one, and both sides of every mode.
27. A row says one fact once: it does not repeat a value another row shows, it does not repeat the
    section's caption, and it is not drawn empty.
27a. A form has one label column aligned to one edge; numeric fields right-align; adjacent buttons
    and label/field pairs show the theme gap; a control that fits one row is drawn in one row.
27b. No stage sits in a dead gutter: it fills its column; no half-column of empty space is left
    beside a card or under a preview; every empty area is owned by a preview or a spanning card.

## I. Forms and buttons

28. A form reads in the order the work is done, one label column with fields aligned, groups under
    one caption; a row does not repeat a fact or the caption.
29. One primary commit and one cancel; Enter commits the field then the form, Escape cancels without
    writing, the focus ring and Tab order follow the reading order.
30. A dependent control is disabled with a reason or updates its linked value; the range, unit and
    default are explicit and the clamped value is visible.
31. A dimension is a typed number with its unit outside; a slider is never the only way to enter an
    exact size.
32. A button's label is the verb the person says, its icon matches the action, and one surface
    carries one button per command. A button never cycles hidden states when visible choices fit;
    no field is a magic number a maker cannot explain.

## J. Access, search and context

33. The frequent action is ≤ 2 interactions from the current context and every command has a
    keyboard or palette path; search is a rescue, never the only route.
34. Every list that can grow has a search or filter: it matches what the maker types, reports the
    count, says when nothing matches, keeps the selection visible, and Escape clears it first.
35. A context menu carries only entries the subject under the pointer owns and an engineer expects
    there: no document-wide or view-only command, no text entry, no batch-only action, no filler;
    its exact set is asserted per subject kind in a test.
36. A context menu groups related entries in workflow order, puts destructive entries last, and
    every disabled entry carries the sentence that says why (ADR 0115).
37. Empty space owns only what applies to empty space; a menu that needs scrolling is a finding.
    Every `?` help button, icon button and map chip answers a click or hover once: help opens its
    explanation on click, a picture change refreshes its thumbnail, and a name shows one tooltip,
    never two. A toggle keeps sibling columns and rows in place; both states are pictured.

## K. CAD expectations

38. The surface names the subject it acts on (selection, node under the pointer, armed tool, active
    view); a multi-selection acts once and says it acts on all of them; nothing falls back silently
    to another target.
39. No wizard or modal hides the model to collect parameters; a long form folds or previews in
    place, and the ribbon does not move.
40. The pre-flight and post-flight audits in `references/audit.md` are answered in the task note
    with evidence, the visual layout pass is recorded with native-size crops in both themes, every
    new control was pressed and an escaped failure carries a skill retro line.
41. A resizable window's content never asks for available width or height as its minimum, and no
    measured column overflows its allocated width in either language: a pointer sweep frame by
    frame keeps the opened rect, and a live run confirms the window does not grow under the mouse
    (X108, X131, X164).

## Eyes only

These cannot be decided from code, a rectangle or a test. Name the check that was used:

- translucency of a floating panel over the model, at its two opacity ends;
- the light theme (a colour that passes on graphite can disappear on paper);
- 55 %, 92 % and 100 % panel opacity with both panels folded and hidden;
- 100 % and 200 % UI scale, and a long node name in a narrow panel;
- both states of a mode over the same section, with the longest real value in it (a record named
  `White melamine chipboard 18 mm`): does an edge, a row or the surface's height move when the
  state flips;
- the feel of a drag: does the object follow the pointer, does it overshoot, is the snap visible;
- the icon at the size it is drawn: is the action clear at 16 px without its label.

## How to answer a review

```text
verdict: PASS | FAIL (n items)
A1 PASS  crates/ui/src/…: the card's one primary action is Apply
C10 FAIL …: the caret face is 8 x 8 pt, under 24
C10 FAIL accepted → plan/debt.md "[ui] the caret face is 8 pt"
audit: pre-flight in plan/notes/<ID>.md; post-flight PASS / FAIL lines
menu: exact set asserted by node_actions.rs test `…`
eyes: light theme not checked — needs an offscreen render or a live run
```

Do not rewrite the code during a review unless asked; a review that edits and judges at once hides
its own mistakes. Do not invent rules: a verdict cites this form, an ADR, or a measured value.
