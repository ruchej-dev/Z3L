# 0287. The scene tree reads by meaning, not by container

- Status: Accepted; removes the document root's row from the tree, which is presentation only
- Date: 2026-12-12
- Governs `crates/ui/src/scene_tree.rs`, `crates/text/src/messages.rs`, `app/src/frame_tests.rs`

## Context

The owner, 2026-12-11: *the tree's top row says «Scene» and holds everything, which tells a maker
nothing while there is only one root; what a maker looks for is the meaning of an object — standing
on the floor, hung on a wall, cut from linear stock, the rest — so the tree should read by role and
not by container.*

Measured before the first edit:

1. **Every role is already in the document.** A product's class carries its `Mount` (`Floor` or
   `Wall`, ADR 0097) and a length of stock carries `Supply::MadeFromLinear`, with `Measure::Length`
   derived from it (ADR 0217). Nothing has to be added to a node to group it.
2. **The wall panel was the one row that disagreed.** K3-Mebel's classifier gives lengths of stock
   their own base — `03`, «Длинномер кухонный» — and names the wall panel a type of it; our `20.04`
   said sheet, which ADR 0286 corrects. With that row fixed, the family `20` is one supply throughout
   and the server's question has one answer.
3. **The root row carried no capability of its own.** Its context menu offers *Show all* and nothing
   else — the eye, the padlock, the transform modes, the capability rows and *Add child* all need a
   node, and the root is a frame (`Subject::Root` has no id). Empty space in the viewport offers
   *Show all* too, so removing the row takes nothing away.
4. **The room has no family yet.** The owner puts walls, windows, doors and skirting in a room group,
   and the registry starts at furniture; a group with no trait to read would be a guess
   (`plan/questions.md`).

## Decision

**The document's root draws no row, and its children are gathered under four meaning groups.**

- The groups are **elements of the top** (a class whose `mount` is `Wall`), **elements of the
  bottom** (`Floor`), **long parts** (`supply` is `MadeFromLinear`) and **other** (objects, groups,
  cameras, lights and every class this build does not answer). The order is the order they are drawn.
- **A role is read from the class traits and never from a name, a slug or a code literal**, so a
  title a maker types cannot move a part between groups (ADR 0094's rule, applied to the tree).
- **A group is presentation only.** It has no document id, no command and no undo entry; opening or
  closing it moves no revision. Its open state is egui memory keyed by the group's slot, not by a
  node, and it opens by default.
- **A group is a row like the others**: a name, a count of the nodes it lists, its own arrow, and a
  click anywhere on it opens and closes it. It carries no eye, no padlock, no context menu and no
  selection: there is nothing in the document behind it to act on.
- **A group with nothing in it draws no row**, so the room's group appears the day the registry gains
  a family for a room's objects, and no empty heading ever says "0".
- **A product's own parts stay inside the product.** Only the root's direct children are read; the
  nesting under a product is the piece's own, and its card and frame already say what it is.

## Consequences

- A maker finds a wall cabinet, a floor cabinet and a worktop by what they are, and the tree's first
  level no longer repeats the document's single root.
- The root is no longer selectable from the tree. Nothing is lost: *Show all* is the only entry its
  menu had, and the viewport's empty space offers it; every other action names a node.
- The count is the number of nodes the group lists directly — what a closed group hides — not the
  size of the subtrees under them, so a group's number matches the rows one click below it.
- The long parts hold a wall panel (ADR 0286); a hanging rail and an edge profile are lengths of
  stock in our registry but are not K3's `03` types, and they stay in this group because the trait,
  not the classifier's digits, is what the program reads.
- `plan/questions.md` keeps the room's question open: a room object has no family, so no group is
  drawn for it yet.

## Related

- [0097](0097-a-product-is-a-container-with-an-authored-envelope.md) — a product's `mount`.
- [0217](0217-supply-names-four-sources.md) — `MadeFromLinear` and the measure it derives.
- [0286](0286-a-wall-panel-is-a-length-of-stock.md) — the row that made the long parts agree with
  the shop.
- [0115](0115-a-right-click-opens-the-nodes-actions.md) — the one list of node actions the
  tree and the viewport share; a group row draws none.
