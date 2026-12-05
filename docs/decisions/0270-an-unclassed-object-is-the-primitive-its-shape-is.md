# 0270. An object whose class we do not carry is imported as the primitive its shape is

- Status: Accepted; governs `crates/import/src/k3`, `object.cuboid.create`, `object.primitive.create`
  and the shell's K3 import
- Date: 2026-12-05

## Context

A K3 project states what its objects are: a furniture-type code on the units, a position code on a
board, a recipe on a prototype. K9 maps those to this registry's classes with one table, and a code
the table does not hold leaves the node **unclassified** — deliberately, because a class invented
from a size is a lie the inspector would repeat (K9, `docs/domain/k3-file.md`).

What is left is geometry. A shop's project carries plinths, rails, spacers, handles and blanks whose
class we have no row for, and the conversion writes each of them as a mesh through
`object.mesh.create`: a body of triangles. A 70 × 483 × 16 plinth then behaves like a supplier's scan
— it can be seen, cut and ordered by its box, and its sides cannot be typed, because there is nothing
but vertices to type them into.

The owner's rule, 2026-12-05: **«если у нас нет класса соответствующего классу объекта к3, то, если
его можно создать примитивом, создать примитивом»** — a thing we cannot classify is still a thing,
and when its shape is one the editor builds from numbers, it should be built from numbers.

## Decision

**The class is never guessed; the shape is the file's own, and a shape the editor can build from its
numbers is built that way.**

- **A missing class stays missing.** An object whose K3 class this registry does not carry is
  imported unclassified (`000000`), and the card says so. The primitive fallback changes how the
  geometry is stored, never what the object claims to be.
- **The fit is measured, not assumed.** A body is created as a primitive only when its own surface is
  that primitive's, compared at the document's tolerance: a box is six faces whose normals are one
  of three axis directions and whose opposite faces are parallel and equal within a micrometre; a
  sphere, a cone or a cylinder is a curved surface whose section is the circle its parameters state.
  A body that does not fit is the mesh it is, and the import counts how many were made each way.
- **The primitive is the command that already builds it.** A box goes through
  `object.cuboid.create` with its three measured sides (ADR 0138's constructive body), a sphere or a
  cone through `object.primitive.create` with the parameters its surface states (ADR 0054). The
  conversion assembles the same numbers the file's geometry has, so the object that appears is the
  one the shop drew — and its sides are editable.
- **A class we do carry keeps its own reading.** A board with a position code is a panel, a classed
  part is a classed part; the primitive rule is the answer for the objects the table cannot name, not
  a second reading of the ones it can.
- **One edit scope, one undo, one count.** The primitive is created in the same scope as the rest of
  the import, and `Plan::skipped` says how many bodies were carried as meshes because no primitive
  fits them.

## Consequences

- A plinth, a shelf blank, a spacer or a rail that is a box arrives as a box: three sides a maker can
  type, a parts row that reads an article rather than a triangle count, and an outline the card
  offers to resize.
- A supplier's hinge — open shells, fillets, a bend — stays a mesh, and the import's count says so.
  The rule buys editability where it exists and invents nothing where it does not.
- The tolerance is a number that has to be written down: a box drawn with a two-degree skew is not
  this editor's box, and arrives as the mesh it is. Telling a maker "this looked like a box, so it is
  one" is the failure mode the rule must not have.
- A future primitive (a torus, a drawer box, a standard leg) is a new command and one more arm in the
  shape test, not a new decision.

## Related

- [0264](0264-an-imported-model-is-baked-at-the-door.md) — the door an imported body comes through,
  and why a mesh is the answer when nothing else is.
- [0138](0138-a-solid-body-is-a-drawn-profile-swept-on-z.md) — the constructive body a box is.
- [0054](0054-a-primitive-keeps-the-parameters-that-built-it.md) — the parameters a primitive keeps.
