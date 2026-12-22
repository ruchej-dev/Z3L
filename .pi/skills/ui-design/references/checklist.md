# Review form

Answer each line **PASS**, **FAIL** or **n/a** with evidence (file and symbol, number, test or
screenshot name). One FAIL blocks the change unless accepted in `plan/debt.md`.

## A. Function
1. One primary action on the surface.
2. It is clear what the surface acts on.
3. Every control does something or says why it cannot.
4. Undo reverses the action, or it asks once and names what is destroyed.
5. Document changes only through commands; folding, hover and camera write nothing.

## B. Perception
6. Feedback starts on the press; slow work announces itself.
7. Nothing is shown by colour alone.
8. Contrast 4.5:1 text, 3:1 icons and borders, both themes.
9. A floating surface is readable over the model at minimum and full opacity.

## C. Motor
10. Targets at least 24×24 pt, with slack around small shapes.
11. Drag has a distance threshold and keeps the pointer outside the widget.
12. Nothing only by hover, double-click or a hidden modifier.
13. Escape restores the state before every tool and preview.

## D. Consistency
14. Colours and metrics from `theme.rs`.
15. Same action: same icon, word, key and place; no second copy.
16. View state is not stored in the document.

## E. Words
17. Every string is a message id in `crates/text`.
18. Unit outside the field; glossary term; verb on buttons.
19. Both languages fit.

## F. Scope
20. New default, mode, gesture or duplicate path is approved and recorded (ADR).
21. Matching entry in the surfaces reference group updated.

## G. Placement
22. One row in `inventory.rs`; places are true; context, key and icon bound once.
23. Shared mechanisms are reused, or declared as atoms in `ATOMS`.
24. New icon follows `assets/icons/STYLE_GUIDE.md` and has its row in `assets/README.md`.

## H. Layout
25. A mode switch keeps rows, order and size.
26. No row exceeds its column with the longest real value.
27. A row says one fact once; no empty rows.
27a. One label column; numbers right-aligned; theme gaps.
27b. No dead gutter or empty half-column.

## I. Forms
28. Order follows the work; one caption per group.
29. One commit, one cancel; Enter and Escape work; Tab follows reading order.
30. Dependent controls disable with a reason; range and default are clear.
31. Exact sizes can always be typed.
32. Verb labels; no button that cycles hidden states; no unexplained number.

## J. Access and search
33. Frequent action in 2 interactions or fewer; every command has a key or palette row.
34. A list that can pass 10 rows has search with count, empty message and Escape.
35. Context menu: only the object's own expected actions; exact set tested.
36. Menu grouped, destructive last, disabled with a reason.
37. Empty space offers only its own actions; no scrolling menu. Every `?` and icon button answers
    a click; a name shows one tooltip.

## K. CAD expectations
38. Multi-selection acts once on all and says so; no silent fallback target.
39. No wizard or modal hides the model to collect sizes.
40. Spec, scenario walk and pixel check are written in the task note.
41. A resizable window does not grow by itself (pointer sweep, both languages).

## L. Judgement
42. A carpenter would understand each label and know what to do next.
43. Every control survived "which task fails without it?".
44. A list recognised by picture, or longer than 30, uses a picker, not a dropdown.

## Needs eyes (name how you checked)
Translucency; light theme; 200 % scale; both sides of each mode; drag feel and snaps; icons at
16 px.

## Answer format
```text
verdict: PASS | FAIL (n)
A1 PASS  crates/ui/src/…: one primary action "Apply"
C10 FAIL caret face 8×8 pt → plan/debt.md
not checked: light theme
```
A review does not rewrite code unless asked. Do not invent rules.
