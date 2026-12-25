# Panels and edge banding

Status: domain specification. This document describes the domain model, not a particular screen. It fixes the terms, invariants, size rules, edge-banding behaviour and panel commands. Items marked "later" are outside the current scope.

Related documents:

- [Nomenclature catalogue](nomenclature.md) — material records and the catalogue of nomenclature.
- [Scene document](document.md) — scene file, loading, storage and diagnostics.

Related decisions: [0006](../decisions/0006-panel-nominal-and-resolved-geometry.md),
[0007](../decisions/0007-edge-banding-v1.md),
[0008](../decisions/0008-panel-diagnostics.md),
[0009](../decisions/0009-contour-first-panel-model.md),
[0040](../decisions/0040-a-constructive-contour-is-a-ring-of-segments.md),
[0042](../decisions/0042-a-contour-panel-keeps-its-ring-and-edits-a-working-copy.md),
[0045](../decisions/0045-machining-is-an-ordered-list-of-anchored-operations.md) and
[0105](../decisions/0105-a-panel-stance-is-the-flat-frame-turned.md) and
[0107](../decisions/0107-an-end-bevel-is-an-angle-about-its-edge.md).

## 1. Terms

- **Panel** — an atomic document object. It is always a group: the panel body plus edge banding. The group exists even when no banding is applied.
- **Panel body** (core, board) — the board after trimming the edges where banding is included in the size.
- **Edge banding** — a material profile applied to one edge of a panel. It is not a separate object in the document tree.
- **Edge** — a side face of a panel. A rectangular panel has four edges with stable `EdgeId` values 1–4.
- **Contour feature** — a corner radius or chamfer stored against a stable `VertexId`, or a signed bow stored against a stable `EdgeId`.
- **Bow** — a circular arc replacing a straight edge. A positive sagitta bows outward from the nominal rectangle; a negative sagitta bows inward.
- **Shaped panel** — a panel with at least one contour feature. Its nominal outline is the rectangle with those features applied.
- **Contour panel** — a panel whose outline is a stored contour ring instead of the rectangle. Its ring is the finished outline; it has no corner features and no bows, and it is never resized to a rectangle.
- **Ring segment** — one directed line or arc of a contour panel's ring, named by its stable `ContourSegmentId`. It is the banding unit of a contour panel, where an edge or a corner segment is the unit on a rectangle.
- **Machining record** — one ordered operation on a panel, with a stable `MachiningId`, an anchor (a face or an edge) and tagged parameters. A cutout is the only operation implemented today.
- **Banding path** — a maximal tangent-continuous chain of nominal contour segments between sharp joints. One path is one banding unit.
- **Nominal size** — the length and width entered in the panel card. It is not always the finished overall size.
- **Core** — the actual length and width of the board after trimming for included edge banding.
- **Overall size** — the finished outer length and width including all edge banding.
- **Problem panel** — a diagnostic state, not document data. It appears, for example, when a catalogue material is missing; see [Scene document](document.md).

Panel material and edge-banding material are described in [Nomenclature catalogue](nomenclature.md).

## 2. Panel as a group

1. In the document, `Panel` is a single entity. There are no separate "panel body" and "edge banding" entities; banding belongs to the panel and is addressed by `(panel_id, edge_id)`.
2. In the scene, a panel is a group of drawables: the body and the bandings. Every part of the group has the same `panel.id()`.
3. The group cannot be broken into body and banding. No command deletes, hides or transforms only the body or only a banding.
4. Selection, highlighting, deletion, hiding and movement apply to the whole panel. Picking returns `panel.id()`, never a mesh index or an individual banding.
5. The scene tree may later show child rows "body" and "banding 1…4", but they are not separate editable objects.
6. Bandings are stored in application order. The order belongs to the panel.

## 3. Local coordinate system

- The world is Z-up. A panel has a local frame rigidly attached to its nominal outline.
- The origin is the minimum corner of the **nominal** outline. For a rectangle panel that is the
  nominal rectangle; for a contour panel it is the minimum corner of the stored ring, and the ring's
  bounds are the nominal size.
- An outline edit may move a contour ring's minimum corner. The command then re-anchors the ring at
  the panel zero and moves the placement (the origin) and machining by the inverse offset, so the
  world-space shape and every feature stay where the user drew them; the pivot is derived and stays
  zero ([0088](../decisions/0088-origin-and-pivot-are-different-points.md)).
- `Placement` anchors this nominal zero. Included bottom and left banding move the core inward, not
  the whole panel outward; non-included banding may extend outside the nominal rectangle, and bounds
  are computed from every part of the group.
- `+X` is length, `+Y` is width and `+Z` is thickness.
- The core occupies `x` from `core_x` to `core_x + core_length`, `y` from `core_y` to
  `core_y + core_width`, and `z` from `0` to the panel thickness. `core_x` and `core_y` are the
  included left and bottom banding thicknesses; they are zero when those edges are unbanded or not
  included.
- The large faces are `A` at `z = thickness` and `B` at `z = 0`; `+Z` points from `B` to `A`.
- Rectangle vertices are numbered 1–4 counter-clockwise when viewed from face `A`, starting at the
  nominal zero: 1 is `(0, 0)`, 2 is `(nominal_length, 0)`, 3 is `(nominal_length, nominal_width)`,
  4 is `(0, nominal_width)`. The core is inset from these edges when banding is included.
- Edge `i` runs from vertex `i` to vertex `i + 1`, wrapping at 4. For a rectangle: 1 is the bottom (`-Y`), 2 the right (`+X`), 3 the top (`+Y`), 4 the left (`-X`).
- A shaped panel keeps the same vertex and edge ids: a radius or chamfer belongs to its nominal corner vertex, a bow belongs to its nominal edge. The contour is counter-clockwise from face `A` and starts on edge 1 after vertex 1.
- The nominal outline stays anchored at the nominal zero corner. An outward bow may extend outside that rectangle; the panel bounds are the bounds of the finished contour, not always `0..nominal`.
- In core-local coordinates, banding on the bottom and left sides has negative coordinates. In the
  nominal frame an included band lies inside the nominal edge, for example `y` from `0` to `t` on the
  bottom; a non-included band lies outside it, for example `y` from `-t` to `0`.
- Machining is stored in nominal panel-local coordinates: the panel's first corner is the zero, and
  an included band or a trimmed end changes the core without moving the local frame. The machine
  works on the board, but its coordinates are derived from this fixed frame at the CAM boundary.
- Nominal size and overall size are derived values for the card, reports and UI. They do not have to coincide with `0..core`.

### 3.1. The three stances

A panel is a rectangle in its own frame, and the frame says nothing about where the rectangle is
when it stands up. Three positions cover a fasad cabinet — the back wall, the post and the shelf —
and all three are the **same frame turned**, never mirrored (ADR
[0105](../decisions/0105-a-panel-stance-is-the-flat-frame-turned.md)). One convention therefore
fixes the corner order in every position instead of leaving it to each tool:

- vertex 1 is the panel's zero and its origin, and it is a corner of the bottom face, so a placement
  translation is the base corner of the board and never its ceiling;
- the vertices still run counter-clockwise seen from face `A`, because the numbering belongs to the
  frame rather than to the view;
- the turns are right-hand rotations about the positive world axes, that is counter-clockwise seen
  from the axis' own `+` side.

| Stance | Local `+X` (length) | Local `+Y` (width) | Local `+Z` (thickness) | Face `A` points | Vertex 1 | Reached from the shelf by |
|---|---|---|---|---|---|---|
| shelf (полка) | world `+X` | world `+Y` | world `+Z`, up | up | the minimum `x` and `y`, on the bottom face | no turn: the flat frame |
| post (стойка) | world `+Z`, up | world `+Y` | world `−X` | `−X` | the bottom-rear corner | `−90°` about `+Y` |
| wall (стенка) | world `+Z`, up | world `+X` | world `+Y` | front, `+Y` | the corner at minimum `x` and `z` | `−90°` about `+Y`, then `−90°` about `+Z` |

Read the other way, which is how the positions chain in speech: the **wall turned counter-clockwise
about `+Z` is the post**, and the **post turned counter-clockwise about `+Y` is the shelf**. A left
and a right side panel are one stance at two placements, not two stances, and nothing is turned to
make the second hand: the first corner is the node's zero in both. The post on the maker's right —
the smaller `x` in the product's own frame, because the front view's screen-right is world `−X` —
shows face `A` outward, and its left-hand twin shows `B`, because `A` always points towards `−X`. An
edge or a face still means the same thing by id on either hand; a sentence about the *finished* face
names the hand as well, and the hand is read from where the board stands in its product, never stored
(ADR [0105](../decisions/0105-a-panel-stance-is-the-flat-frame-turned.md)).

**The base position is the shelf.** A panel is a flat contour in its own `XY` plane with face `B` at
`z = 0`, and its thickness is the material extruded along `+Z`; the shelf is exactly that, unturned.
Every other stance is the same contour and the same extrusion turned: the post is the shelf turned a
quarter-turn to the right about `+Y` — its contour lies in the plane `YZ` and the material is
extruded towards `−X` — and the wall is the post turned a quarter-turn to the right about `+Z` — its
contour lies in `XZ` and the material is extruded towards `+Y`. The three words name a position,
and the panel stores which of them it is born as (`PanelType`: shelf, post or wall); the stance
turns the panel-local frame into the product frame (ADR [0296](../decisions/0296-a-panel-stores-its-type-and-the-stance-is-composed.md)).

**The node sits on the base face, so a standing board is offset by its thickness.** The contour's zero
corner is the node's origin and the material grows along the panel's own `+Z` from it. A shelf grows
upward and a wall forward, so neither needs an offset; a post grows towards `−X`, so a post that must
keep its board on the positive side of the plane `x = 0` has its node at `x = thickness` — 18 mm for
an 18 mm board. The node's placement is relative to the product frame, and the panel type's stance
turns the panel-local frame into it (ADR [0296](../decisions/0296-a-panel-stores-its-type-and-the-stance-is-composed.md));
the board's own extent is what keeps it inside the void.

**What the maker sees.** The front view looks along `−Y`, so the screen's right is world `−X` and its
up is `+Z` ([0023](../decisions/0023-fasad-furniture-and-standard-views.md)). A panel end is named
by its stable number, and the hover carries the product word of its type:

| Type | Edge 1 | Edge 2 | Edge 3 | Edge 4 |
|---|---|---|---|---|
| shelf (read from above, counter-clockwise from the rear) | rear | left | front | right |
| post (read from the left, clockwise) | rear | top | front | bottom |
| wall (read frontally, counter-clockwise) | right | top | left | bottom |

A contour panel has as many ends as its ring has segments, so its rows print the segment ids and no
invented word.

**A panel stores its type, and the stance is composed into its frame.** The document stores
`PanelType` on the panel and the node placement is the part's own position and turn: a fresh shelf,
post or wall has an identity rotation and reads 0/0/0. The panel-local frame becomes the product
frame by composing the type's stance after the stored placement, and the creation paths store the
placement without the stance (ADR [0296](../decisions/0296-a-panel-stores-its-type-and-the-stance-is-composed.md)).

## 4. Panel dimensions

### 4.1. Panel card

When creating or editing a panel, the user sets:

- length (nominal);
- width (nominal);
- four end trims, one per nominal end, a signed length each (section 4.7);
- panel material.

A contour panel is the exception: its nominal size comes from the ring, so creation chooses the
source ring and the material, and the card shows no length or width fields.

The third side is authored in one of two ways (D8, [ADR 0277](../decisions/0277-a-panels-thickness-is-authored-and-a-material-is-one-way.md)): through a catalogue material record, whose thickness the panel then takes, or directly by `panel.thickness.set`, which clears the catalogue material link in the same write. The card's Material/Thickness switch reads its side from the document, and the Thickness side states that writing a thickness or name there clears the material link. A 3 mm HDF back is created linked to its material by naming the starter catalogue's 3 mm HDF record (`HDF back sheet 3 mm`); a number that differs from every record is a board authored by its own thickness and names no material. If the material is not found, the card shows `<no material id %d>` (or a similar marker) and the last known thickness with a warning; the loading behaviour is described in [Scene document](document.md).

The document stores nominal length and width only; core and overall are derived. A panel may have no material (`None`); that is different from a material id that is absent from the catalogue.

### 4.2. Formulas

Each axis is handled separately. Let `t(e)` be the thickness of the banding on edge `e`, if present; otherwise 0. A banding has an `included_in_size` flag.

- `core_length = nominal_length - included(left) - included(right)`
- `core_width = nominal_width - included(bottom) - included(top)`
- `overall_length = core_length + t(left) + t(right)`
- `overall_width = core_width + t(bottom) + t(top)`

Equivalently:

- `overall_length = nominal_length + non_included(left) + non_included(right)`
- `overall_width = nominal_width + non_included(bottom) + non_included(top)`

Meaning:

- banding **included** in the size takes its thickness from the core; the overall size stays within the nominal size;
- banding **not included** in the size is added outside; the overall size becomes larger than the nominal size;
- panel thickness does not change: the banding is trimmed to the board thickness.

Constraints:

- `core_length > 0`, `core_width > 0`;
- banding thickness and width are positive;
- panel and banding dimensions do not exceed the supported `Length` limits.

### 4.3. Examples

Panel 720 × 500, banding 2 mm:

| Banding | Core | Overall |
|---|---|---|
| all four included in size | 716 × 496 | 720 × 500 |
| all four not included | 720 × 500 | 724 × 504 |
| left included, right not included (banding on X only) | 718 × 500 | 722 × 500 |
| left and right not included (banding on X only) | 720 × 500 | 724 × 500 |

If banding is present on only one side, the formulas still work: the other side contributes zero.

### 4.4. Banding position relative to the core and the nominal frame

Banding is always outside the core. In core-local coordinates:

- on the bottom or left side, in negative coordinates, for example `y` from `-t` to `0`;
- on the top or right side, beyond the core, for example `y` from `core_width` to `core_width + t`.

The `included_in_size` flag does not change the position of the banding relative to the core. It only changes the core origin and size:

- included left banding: `core_x = t`, so the core starts `t` to the right of the nominal left boundary and the band occupies `x` from `0` to `t` in the nominal frame;
- non-included left banding: `core_x = 0`, so the core starts at the nominal left boundary and the band occupies `x` from `-t` to `0`;
- in both cases the physical banding lies to the left of the core.

The same rule applies on the bottom: included gives `core_y = t` and the band occupies `y` from `0` to `t`; non-included gives `core_y = 0` and the band occupies `y` from `-t` to `0`. Top and right banding do not move the core origin; included banding occupies the last `t` of the nominal side, non-included banding extends beyond it.

### 4.5. Shaped panels (stage 2b)

A shaped panel resolves its nominal contour `N` from straight edges, bows, corner radii and chamfers.
The core `C` is built from `N` by offsetting each banding path inward when its band is included and
joining consecutive paths at sharp joints with straight butt connectors. The outer envelope `O` is
`N` on included paths and the outward offset on non-included paths. The card reports core and overall
sizes from the bounds of `C` and `O`; a trim localized at one corner may therefore not change the
reported size, because the card shows the envelope rather than a per-edge minimum. The body is the
exact core region `C` extruded, so a rectangle, a shaped outline and a stored ring reach the body the
same way and no stored core origin is needed for a shaped panel.

Edge banding is supported on shaped panels. Machining is subtracted from the shaped body exactly like
a rectangle: a through cutout may open a notch at the core boundary, and the core trace decides
whether the remaining material is still one component. Outline controls are never locked by banding or
machining: a shape change keeps every edge banding record, and a corner banding belongs to its corner
segment, so changing a chamfer to a radius keeps it while removing the treatment deletes it.

### 4.6. Contour panels

A contour panel is the second outline source. `panel.contour.create` copies the ring of a
constructive object into a new panel:

- the ring is translated so its minimum corner is the panel-local zero, and its bounds become the
  nominal size; segment ids travel with their curves;
- the outline variant is fixed at creation. A rectangle panel never converts, and a contour panel is
  not reshaped by corner features or bows; the file reader rejects both on a ring;
- `panel.resize` is refused, because the ring is the size. A different size is another outline edit
  or another panel;
- the body is the ring extruded from `z = 0` to the material thickness, and a band strip follows each
  banded ring segment;
- thickness and the missing-material rules are the same as for a rectangle panel. A contour panel
  takes its thickness from its material record, or its own number when authored by thickness (D8).

The card shows the ring summary — the number of segments and, when there are any, the number of arcs
— instead of length and width fields, and offers one `Edit contour` entry. It shows no corner, bow or
cutout controls, because those describe a rectangle or wait for their own section. The viewport edit
mode is described in [Geometry objects](geometry.md).

Machining is still stored in nominal panel-local coordinates, and a cutout tool is subtracted from
the contour body in 3D. The core trace and the cutout fit read the exact ring region, not its bounds
rectangle, so a ring with a notch or a hole is handled like a rectangle.

### 4.7. End trims

A workshop cuts an end of a board short, or lets it run past its size — «подрезка торца». The panel
stores four signed `Length`s, one per nominal end in the edge order of section 3: edge 1 the bottom,
2 the right, 3 the top, 4 the left. A **positive** trim cuts that end in and a **negative** one lets
the board out; zero, the value every board is born with, is the nominal rectangle to the micrometre
(ADR 0240).

- **The frame never moves.** The nominal length and width, the origin and the placement stay exactly
  where the command that set them put them: a number that changes the board through its parameters
  never moves the handle the person controls the part with. The material sits inside the frame at a
  cut end and outside it at a let-out end, so a low trim is not an offset of the local zero.
- **One size, derived.** `board_length = nominal_length - trim(left) - trim(right)` and
  `board_width = nominal_width - trim(bottom) - trim(top)`. Core, overall, the mesh, the bounds, the
  exported sizes and the contour table the order package hands over are all measured from that board;
  the card prints it beside the four fields.
- **The number belongs to the end.** A command stores the number it is given and moves the end by the
  difference from the stored one, so typing a number twice moves nothing and zero puts the end back.
  A trim that would leave no board is refused, as is any trim on an end that cuts more than the board
  has: the file's reader refuses a board whose trims consume it.
- **A ring has no ends.** A contour panel is sized by its ring and refuses trims by name; baking a
  rectangle into a ring clears the numbers the ring already drew.
- **One command.** `panel.trim.set` (panel, edge, trim) writes one revision and one undo entry. A
  resize keeps the trims: the size and the trims are two parameters, and a resize writes only the
  size.

## 5. Edge banding

### 5.1. Profile

Edge banding is a profile extruded along the edge path. The simplest profile is a rectangle:

- `thickness` — banding thickness in the panel plane, outward from the edge. It is the amount by which the core is trimmed when the banding is included in the size;
- `width` — banding width across the panel thickness;
- profile length — the edge length (later, the path length including radii).

### 5.2. Width and panel thickness

- If `width >= panel_thickness`, the banding is trimmed flush with the panel thickness. The full thickness is visible in 3D.
- If `width < panel_thickness`, the banding does not cover the whole edge. By default it is centred across the thickness; the visible coverage is shown in 3D.
- Banding width does not change panel thickness and does not extend beyond faces `A`/`B` after trimming.

### 5.3. Segments and application order

- A banding belongs to one contour segment: an edge (ids 1..4), a corner segment created by a
  chamfer or a radius, or a ring segment of a contour panel. A segment carries at most one banding.
- On a contour panel the segment is the `ContourSegmentId` itself. A ring segment is its own banding
  unit: it is not grouped into a tangent path and no band is copied to a neighbour. One record belongs
  to one segment, travels with its id and disappears with the segment. An outline edit that would drop
  a segment carrying banding is refused instead of dropping the record silently.
- Corner segments exist only while the corner has a treatment. Removing the treatment deletes the
  banding with the segment.
- Edge, corner and ring bandings share one ordered list of segment sources (`band_order`). Adding a
  banding appends its segment; editing the material, width or inclusion keeps its position; removing
  it preserves the order of the others.
- The card lists the banded segments and offers only existing unbanded segments in the add control.
  The order will later be reorderable; the last banding is drawn on top. On a contour panel the add
  control offers the ring segments that carry no banding yet, and a label marks an arc segment.
- A tangent path is contour grouping only. It no longer copies a banding to adjacent edges and a
  partially banded path is not an invalid state.
- Order matters at joints: the later band covers the earlier one and is cut at its outer face.

### 5.4. Corners

- **Right angle, 90°.** Rectangular bands keep the v1 rectangle order. On a shaped panel the later band is extended over the earlier one to its outer face and cut there; the overlap is removed from the earlier band by a 3D subtraction.
- **Chamfer.** The chamfer is its own segment with its own record. The adjacent edges keep their bandings. A later chamfer band whose outer face sits closer to the panel than an earlier band's is extended to that band's outer face and cut; when the chamfer is earlier, the later band is cut over it.
- **Radius.** The radius is its own segment with its own record. Adjacent segments are not forced to share one record. At a sharp joint with a radius the same order rule applies: the boundaries are intersected with the neighbouring face analytically (line-arc or arc-arc), and a point is accepted only if it lies on that face's own sweep. An arc may be extended by at most a quarter turn. An included band without an earlier face still meets its neighbour radially at the nominal endpoint.
- **Stage 2b.** One strip is built per banded segment. An included segment offsets the core and a
  non-included segment extends the outer envelope. Machining on a shaped panel is subtracted from the
  shaped body in 3D; adding new machining still waits for the contour-aware cutout union.
- **Single banded edge at a corner.** With no earlier adjacent band the strip ends flush with the core side face. With an earlier adjacent band it is extended to that band's outer face along its own supporting curve — line or arc — and trimmed there.
- **Contour panel joints.** Two ring segments meet at a sharp or a smooth joint like any other
  segments, and each carries its own record. The later band still reaches an earlier neighbour's
  outer face when that face is further out and is cut there; an included band keeps its radial butt
  joint.
- **Edge banding milling.** Rounding the banding faces and corner is a later operation and is outside the current scope.

### 5.5. Inclusion in size

- `included_in_size = true`: the core is reduced by `thickness` on that segment; a bottom or left straight band on a rectangular panel also moves the core origin inward; the banding fills the freed space; the overall size does not grow.
- `included_in_size = false`: the core is unchanged on that segment; the banding is added outside; the overall size grows by `thickness`.
- On a shaped panel the rule applies to the segment itself: an included segment is offset inward and its tangent neighbours are not moved. A straight connector joins the step in the core outline.
- On a contour panel the flag belongs to the ring segment's record and offsets that segment alone:
  an included segment trims the core inward, a non-included one extends the outer envelope, and a
  straight connector joins the step to its neighbours.
- The flag belongs to the segment's banding record, not to the banding material.
- Machining coordinates do not change when the flag changes: the machine works on the core, and the parametric layer applies the core origin when building the body and tools.

## 6. End bevels

A board that butts a wall turned in two planes cannot meet it with a square end: the end face has to
lie in the wall's plane. The panel is one region extruded along its thickness, so every end face is
perpendicular to the two large faces, and its outline cannot express the skew. The end bevel is the
parameter that does (ADR 0107).

- **Record.** `Panel` stores at most one `EdgeBevel` per outline edge. The source is a topology
  reference — a rectangle `EdgeId` or a ring `ContourSegmentId` — plus a signed angle in
  millidegrees. One angle about the edge's line determines the plane exactly; the edge line supplies
  the rest, so no plane normal or offset is stored.
- **Which face is the outline.** The outline is the edge on face `B` (`z = 0`). The end face tilts
  across the thickness, so face `A`'s edge is set back by `thickness * tan(angle)` towards the middle
  of the panel. A positive angle removes material; the body never grows past its outline, so the
  nominal size stays the stock size. A negative angle is refused rather than unioned on: which face
  is the reference is the shaped fill's choice, not an accident of the sign (N12).
- **Accepted edges.** A straight segment only. A bowed edge and an arc are drawn as arcs, and an
  arc's end face is a ruled surface, not a plane. The angle must be positive and below 89°, where the
  setback would run away. The record also has to leave a far face: the core eroded by every bevel's
  full setback must stay one positive piece.
- **Banding.** A beveled edge cannot carry a band and a banded edge cannot be beveled. The band
  follows the nominal edge and would hang in the air beside the tilted face, so the two records
  exclude each other on the same source and each command says so.
- **Geometry.** `param` folds one `PlanStep::Difference` per bevel after the core extrusion: a wedge
  between the outline edge and the far edge, closed outside the panel on its other sides, extruded
  along the segment with the tool overshoot. The core region, the analytic rectangle path, the
  cutouts and the other edges' attachments are untouched. The cutter's plane sits one micrometre
  outside the material, because a plane exactly through the panel's own edge is tangent to that edge
  and the kernel answers such a cut with nothing; the difference is below the document's own
  resolution.
- **Lifetime.** The record travels with its topology source: `panel.outline.to_contour` moves a
  rectangle edge's bevel onto the ring segment the edge became, and a ring edit that drops a beveled
  segment is refused, exactly as it is for a banded one.
- **Commands.** `panel.bevel.set` (panel, source, angle) and `panel.bevel.clear` (panel, source). The
  card draws one row per straight edge with a degree field and a clear action; a field at zero clears.

## 6.1 End profiles

A postformed worktop rounds the top and bottom corners of an end into the board. `EdgeProfile`
stores that section beside the bevels; it is a shape record, not a machining step, and never changes
the nominal rectangle, outline or thickness.

- **Record.** `EdgeProfile` carries a `ProfileTarget` (one outline `EdgeRef`, the `WholeContour`, or
  a `Cutout { machining }`), `EdgeProfileKind::Roundover { top_radius, bottom_radius }`, a
  `ThicknessShift` coefficient in ten-thousandths (`0..=10 000`, 0 at face `A` and 1 at face `B`), a
  signed `offset` and `length` along the edge, and an optional `FinishSection` (K3 sections 1..=12).
  Both radii may be zero only together; their sum must fit the resolved thickness. A single-radius
  record always sits on its own face: a bottom-only radius is normalized to face `B`
  (`shift = 1`) and a top-only radius to face `A` (`shift = 0`), so an older or hand-built
  inconsistent record heals at the record boundary; both radii keep the requested shift. A zero
  length reaches the edge's end, a negative offset or length measures from the end; a span outside
  the edge is refused by name. A whole-contour profile cannot be partial. A cutout target must name
  a cutout machining record of the panel.
- **Targets and bands.** On a rectangle the four ends (including a bowed, curved edge) are
  available; a contour ring's segments and the whole contour are available and evaluate through the
  same mesh path; a whole-contour profile overlaps no per-edge profile. Setting a
  profile trims the band on its edge in the same revision (every band for a whole-contour profile);
  evaluation also skips a band on a profiled edge, so a hand-edited file never draws a strip past the
  profile. Adding a band back remains `BandOnProfiledEdge`, and a bevel and a profile still exclude
  each other on one edge.
- **Geometry.** `param::build_profile_body` builds a stacked cross-section mesh: the band of height
  `top_radius + bottom_radius` is slid along thickness by the shift coefficient, each boundary piece
  is inset by the profile's depth at each sampled height, top and bottom arcs are sampled with
  sixteen chords per quarter turn, adjacent line pieces mitre at their corners, and a partial span
  splits an edge into unprofiled/profiled/unprofiled pieces with connector walls. A band detached
  from both faces gets horizontal shelves at its ends. The caps are triangulated keeping every
  boundary vertex. The nominal outline, size and thickness never move; through/blind cutouts and
  other post steps still cut the mesh body through the kernel. A cutout target is recorded and
  exported but the evaluator refuses it by name (`ProfileTargetUnsupported`) until cutting an insert
  contour is designed.
- **Decor.** A planar decor on a side face blends the local `x` and `y` axes by the normal's
  components and reads the panel thickness across it; on a face square to `X` or `Y` that is the
  old `(y, z)` / `(x, z)` mapping, and around a curved plan edge the coordinate stays continuous.
  The broad `Z` faces keep `(x, y)`. End faces and rounded arcs therefore run the picture along the
  edge instead of one smeared line.
- **Commands.** `panel.edge_profile.set` (panel, target, profile kind, shift, offset, length,
  finish) and `panel.edge_profile.clear` (panel, target), one revision and one undo entry; the card
  lists the whole contour and each edge or ring segment with both radius fields. A single-radius
  draft names its derived face (`A` for top only, `B` for bottom only); both radii expose the shift
  field, and an existing profile also expands the span and finish fields beside a two-corner section
  preview. A profile body that still refuses to build is reported in the card's Diagnostics family
  instead of silently dropping the panel. ADR 0311 carries the expanded record and schema 52.

## 6.2 Bent panels

A bent panel is a straight panel with a bend operation applied to its finished flat body: the
`Panel` node carries an optional `bend: Option<BentForm>` (ADR 0390, schema 62). There is no
separate bent-panel node kind. Outline, material, thickness, faces/edges, banding, cutouts,
bevels, profiles, machining, properties and order rows stay the panel's own data, authored in the
developed flat frame; the mesh stage deforms the finished body and every band along the bend form.

K3-Mebel's two bent forms live in one validated `BentForm` record:

- **Bent wall** (`kind: "wall"`) — two straight legs joined by an arc: leg lengths `leg_a` (L1)
  and `leg_b` (L2), `angle` (A, 0 < A < 360°), bend `radius` (R), `width` (W, the straight
  dimension along the bend axis), `symmetric` (axial symmetry, requiring equal legs), `axis`
  (`y` by default, `x` for K3's OX) and `concave`. The developed length is L1 + R·A + L2.
- **Chord arc** (`kind: "arc"`) — one circular arc over the chord: `chord` (C), `sagitta` (H),
  `width` (W), `shift` (T along the thickness), `axis` and `concave`. The radius, half-angle and
  developed arc length are derived from C and H.

The panel-local frame follows the form: with the bend axis along `Y` the developed length runs
along `X` and W along `Y`; with the axis along `X` the developed length runs along `Y` and W along
`X`; thickness always runs along `Z`. A convex bulge turns toward local `+Z` (face `A`), a concave
one toward `-Z`, and `shift` moves the slab along its thickness axis.

The panel's nominal size is the developed size its form derives. Applying a form to a built panel
uses `BentForm::fitted` to obtain a form that develops to the panel's current size exactly (so a
contour panel, whose ring fixes its bounds, stays valid); editing a field on a rectangle panel
updates the developed size to the edited form, as K3's panel type does. A contour panel refuses a
form whose developed size differs from its ring bounds (`PanelError::BendResizesContour`).

- **Validation.** A wall refuses a non-positive leg, radius or width, an angle outside
  `0 < A < 360°`, unequal legs when `symmetric` is set, and a developed length past the panel
  ceiling. An arc refuses a non-positive chord, sagitta or width, a sagitta that is at least half
  the chord (deeper than a semicircle), an out-of-range shift and an overlong developed length.
  All are typed `BendError`s naming the number and the limit. Loading a panel whose stored bend
  size disagrees with its nominal size is refused by name, and a bend edit validates the new
  developed geometry against stored banding and machining before writing.
- **Post-deform stage.** The flat body — core, machining, bevels, profiles and banding — is built
  and tessellated as before, then mapped along the developed direction: a flat point `(u, v, z)`
  becomes `c(u) + n(u) · (z − t/2) + v · V̂` in the `(u, z)` plane, where `c(u)` is the
  mid-surface path of the form and `n(u)` its normal. Triangles crossing the curved region are
  clipped at stations (about 5° apart, capped) before the map. The body and every band mesh get
  the same deformation and the mesh cache keys the form, so a changed radius, angle, chord,
  sagitta, axis, concavity or shift rebuilds only that panel. Contact shapes (`mesh::panel_shape`)
  deform the same way.
- **Construction by ends.** The Furniture Panels `furniture.panels.bent` cell arms the by-points
  *By ends* method: four snapped points — start corner, height point at that end, opposite end on
  the chord, and bulge point — fix the width, chord, sagitta and bulge side through
  `bent_board_from_ends`, and one `panel.create` with `bend` creates the panel and applies the
  chord-arc operation in one revision and one undo entry, class `10.16` guaranteed by the command
  (U223). While the tool is armed the status bar names each click (start corner, height point,
  opposite chord end, bulge point), the points left and Esc to cancel; choosing any fresh-scene
  drawing/point tool clears the previous selection so an old post is never edited by the next click,
  and the point tool owns the pointer over frame resize grips so a corner snap never resizes a frame
  (U224).
- **Commands and card.** `panel.bend.set` (panel, form) applies or replaces the bend operation and
  `panel.bend.clear` (panel) removes it, each one revision and one undo entry; applying sets the
  panel's class to `10.16` bent-panel and clearing removes that class with the bend. The ordinary
  panel card keeps every family for a bent panel (Dimensions, Placement, Material, Shape, Banding,
  Machining, Fasteners, Properties, Diagnostics) and draws the Bend section in Dimensions only for
  a panel that already carries a bend — a flat panel card has no make-bent conversion (U223), the
  standalone `furniture.panels.bent` tool creates bent panels. The bent Bend section offers Flat /
  Bent wall / Wall arc and the form's live fields (L1, L2, A, R, W, Symmetry, Concave, axis; or C,
  H, W, shift, Concave, axis); the Dimensions size reads as derived with a hint and the fields edit
  the form. Secondary Shape sections (end trims, profiles, bevels, bows), Picture placement in
  Material and the Cut-by-contour entry in Machining are folded closed at the bottom of their
  families; a contour panel omits end trims and bows because a ring has no nominal ends. A bent
  panel-type plinth is a `Panel` with a Wall bend and decodes back to its run through the same form.

## 7. Machining and cutouts

Machining is an ordered list of records, not a set of cutouts. Every record has a stable
`MachiningId` drawn from the document id space, an anchor and tagged parameters:

- `MachiningAnchor::Face { side }` names the large face the operation enters from: `B` at `z = 0`,
  `A` at `z = thickness`.
- `MachiningAnchor::Edge { edge }` names one edge of the outline: `EdgeRef::Rect` for a rectangle
  panel and `EdgeRef::Ring` for a contour segment. Edge anchors are reserved for edge operations
  such as grooves and drilling; a cutout stored with an edge anchor is a readable load error.
- `MachiningParams::Cutout(Cutout)` is the only operation implemented today. The list order is the
  order the user created the operations in, and `panel.machining.move` changes it.

Every kind also has one static descriptor: `MACHINING_DESCRIPTORS` names its kind, add-menu category,
pipeline stage, capabilities (face or edge anchor, through or blind depth) and default parameters. The
load path and the add command read the capabilities instead of matching on a kind, so an operation
stored on an anchor it does not declare is refused with `MachiningAnchorUnsupported`.

The parametric layer compiles a record to effects, not to one hard-coded boolean: `CompileMachining`
reads the descriptor and emits `OpEffect`, which is a region cut, a subtracted tool body, an added
tool body or an edge attachment. `PanelPlan` folds the effects in list order: a cut region changes
the core before it is extruded, a subtract or add appends a boolean step, an attachment is kept for
the banding path. The stages are `Shape` (the core region), `Post` (a boolean on the extruded body)
and `Deform` (reserved for the deferred bend); a cutout is `Post`. The panel builder has no kind
match: a new operation adds a parameters variant, a descriptor row and one compiler arm (ADR 0046).

A cutout stores only its shape and depth; the entry face is the record's anchor. Machining is stored
in nominal panel-local coordinates; the document stores the feature, never the removed solid. A
cutout removes a volume from the panel body:

- `CutoutShape::Rectangle` is a rectangle in the panel plane.
- `CutoutShape::Contour` is a closed ring of directed lines and arcs, with the same ring rules as any
  contour: non-empty, closed, non-zero area and not self-intersecting. The contour
  variant moved the schema to 14, and anchored machining records moved it to 16; an older file with
  the legacy `{"cutout": {…}}` entries loads unchanged and is rewritten in the record form.
- The ring becomes a solid by sampling it into the kernel profile at the shared contour tolerance; the
  document keeps the arcs. A through cutout removes the full thickness, a blind one removes material
  from its entry face by its depth.
- A **through** contour cutout may touch or cross the core boundary and open a notch; the core trace
  decides whether the remaining material is still one positive component. A **blind** contour cutout
  may touch the core edge but not cross it, because it removes no through material.
- Whether two cutouts overlap is decided on the shape itself: a rectangle uses the exact rectangle
  test, a ring takes part as its sampled chord polygon. Bounds alone are not enough. Two through
  cutouts may overlap and merge; any other pair may not share area.
- A **cut by contour** command (`panel.cutout.cut`) takes a closed `Path` in nominal panel-local
  coordinates and one `CutoutDepth` and writes one ordinary cutout through the same validation; the
  panel card's *Cut by contour* button draws that closed ring on the panel face (H4, ADR 0365). While
  the cutout tool is armed its card and inspector offer the Through/Blind choice and, for Blind, a
  depth below the panel thickness; the panel card's cutout record edits the same mode and depth, and
  an out-of-range depth is refused with a readable sentence rather than written (X185). A mounted
  contact plane's cutline derives the same kind of cutout on its host panel and keeps a
  `contact.cutout` link on the item, so the body, the card and the order package read one record.
- The core is traced exactly: the union of every through cutout, rectangle or ring, is subtracted from
  the core region and the remaining material must have positive area and one connected component. A
  ring stays a ring in that trace, so a hole, a notch and a cut corner are read without sampling.
- Every outline kind takes machining through the same commands and the same validation. The fit and
  the core trace read the exact core region of a rectangle, a shaped panel or a contour ring; no rule
  branches on which outline the panel was created with.
- Machining coordinates never change when an included band moves the core origin; the body is built
  in the nominal frame and the tool is placed there too.

### 7.1. Derived holes

A drilled hole is not a machining record: it belongs to the object that drills it and is derived on
demand (ADR 0150). `model::derive_holes` takes one panel, its world placement and the resolved
drilling objects that reach it and answers the holes the panel receives, in the panel's own frame:

- the drilling object is brought into the panel's frame once, by the inverse of the panel's world
  placement; its axis is clipped against the material — the core minus the through cutouts — and
  across the thickness, so a bore near a rounded corner or beside a notch follows the body and not
  the nominal rectangle;
- the hole is the entry point in panel-local micrometres, the bore's direction, its diameter, its
  depth and whether it crosses the whole material; the entry is where the material begins, so a
  drill that starts outside the panel gives the depth it actually cuts;
- the list is ordered by the entry point, then by diameter and source, so two builds agree;
- a drilling object that misses the panel yields nothing (a hinge's screws reach the carcass), one
  that touches it and removes nothing is `Grazing`, and a bore wider than the material it enters is
  `TooWide` — a diagnostic and still a hole, never a silently skipped one (`HoleDiagnostic`);
- the material is the core across the full thickness: a blind cutout and an end bevel do not shorten
  a hole beside them yet (debt, `plan/debt.md`).

The derived list is cached by the panel's features, its placement and the drilling objects
(`EvaluationCache::holes`), so the panel card, a report, a drawing and a CNC program read one value
and a frame derives nothing. The panel itself stores no hole.

## 8. Display and diagnostics

### 8.1. Colours

- Colours are not stored in the scene document.
- The base colour of a panel comes from its render appearance when one is assigned; a panel with no render material (or a missing one) uses one neutral placeholder grey shared with unresolved instances, so freshly built panels with the same configuration draw the same colour and the tone never moves when the scene is rebuilt, a panel is deleted or an array is created (U225, X182, ADR 0416).
- All bandings on one panel get one common colour, different from the body colour. For now this is a debug colour, not the colour of a specific banding material.
- If the panel material is missing, the panel is drawn in a neutral colour.
- Later, colour and texture will come from the material; textures are a separate rendering task.

### 8.2. Panel diagnostics

Panel issues are computed during loading/rebuild and are not stored as data:

- no material is assigned to the panel (`None`);
- a material id is absent from the catalogue;
- an edge-banding material is missing;
- a corner-banding material is missing;
- a ring-banding material is missing;
- the core is not positive;
- the outline or its edge banding does not form a valid contour ring;
- machining no longer fits the new core;
- the banding profile is unavailable and there is no fallback.

A panel with an issue stays in the document, is drawn where possible and shows a warning in the card. A whole-file load error is reserved for scenes that cannot be read or recovered; see [Scene document](document.md).

## 9. Panel commands

All changes are `engine` commands with stable ids and typed parameters. The UI never writes to the document directly.

- `panel.create` — parent, name, nominal length, nominal width, material, placement, optional kind/class/outline/bevels/trims/bend, and optional `edge_band` and `finish` factory defaults. Thickness is not passed: the named record's thickness is taken and the material link is kept, so the starter catalogue's 3 mm HDF back sheet creates a linked 3 mm back in one command (O52, U252). The edge band covers all four ends of a rectangle panel (contour ring ends stay bare) and finish assigns a base-only render appearance, all in the same revision and undo entry (U225, ADR 0391).
- `panel.fill` — parent, a point in world millimetres, a class and a fill mode, with an optional place
  on the free axis and an optional name. It measures the niche at the point, plans the part exactly
  as the empty-space tool does, and writes it through `panel.create`'s own path: one revision and one
  undo entry. The class's `fill` trait chooses the axis pair, so a post, a shelf and a back wall are
  one command with three classes
  ([0226](../decisions/0226-a-command-names-the-piece-and-the-interface-keeps-it-open.md)).
- `panel.contour.create` — parent, name, a constructive object as the source ring, material,
  placement. The ring is copied, anchored at the panel zero and becomes the outline; the panel is a
  contour panel from then on.
- `panel.rename` — panel, a non-blank name.
- `panel.resize` — panel, nominal length, nominal width. A contour panel is refused: its ring sets the
  size.
- `panel.outline.set` — a contour panel and a new ring. The ring is anchored at the panel zero and its
  bounds become the nominal size; the placement (the origin) and machining move with the frame so the
  world shape stays fixed, the derived pivot stays zero, and an edit that drops a banded segment is
  refused.
- `panel.material.set` — panel, material; takes the record's thickness and clears any board name.
- `panel.thickness.set` — panel, thickness, name; writes the board's own number and name and clears the catalogue material link in one revision (D8, ADR 0277).
- `panel.machining.add` — panel, anchor and tagged parameters. Allocates a `MachiningId` and appends
  the record. A cutout must use a face anchor.
- `panel.machining.update` — panel, machining id, anchor and parameters. Replaces the anchor and
  parameters as one validated unit; the id and list position stay.
- `panel.machining.remove` — panel and machining id. Removes the record.
- `panel.machining.move` — panel, machining id and the final zero-based index in `0..len`. Reorders
  the list without changing the id.
- `panel.edge_banding.set` — panel, edge, material, included_in_size. The command applies to that edge segment only. A new banding is appended to the order; editing an existing one keeps its position.
- `panel.edge_banding.clear` — panel, edge. Removes that edge's banding.
- `panel.edge_banding.set_many` — a shared `NodeSelector`, edge-banding material, `included_in_size`
  and an `edges` rule (`all`, `edge { edge }` or `existing`). Replaces the banding of every matched
  panel in one revision and one undo entry: `all` bands every rectangle edge and every corner that
  has a corner feature, or every ring segment of a contour panel; `edge` bands one named rectangle
  edge (`1..=4`); `existing` replaces only the segments that already carry a record. The catalogue
  record supplies each band's thickness and width. Every matched panel is validated with all its
  records applied before anything is written, so a band on a beveled or profiled segment or one that
  would leave a panel's core non-positive refuses the whole command naming the panel and the
  segment; a selector matching no node, no panel or no segment is refused, and a non-panel the
  selector also matched is left alone.
- `panel.corner_banding.set` — panel, corner `VertexId`, material, included_in_size. The corner must currently have a chamfer or radius segment. A new banding is appended; editing keeps its position.
- `panel.corner_banding.clear` — panel, corner `VertexId`. Removes the corner segment's banding.
- `panel.ring_banding.set` — contour panel, ring segment `ContourSegmentId`, material and
  included_in_size. The segment must belong to the stored ring. A new banding is appended; editing
  keeps its position.
- `panel.ring_banding.clear` — contour panel, ring segment. Removes that segment's banding.
- `panel.corner.set` — panel, corner `VertexId`, and a feature: `Radius { radius }` or `Chamfer { incoming, outgoing }`. The two chamfer setbacks are measured along the incoming and outgoing edges and may differ.
- `panel.corner.clear` — panel, corner `VertexId`. The corner becomes a point; its corner banding is removed with the segment.
- `panel.bow.set` — panel, edge `EdgeId`, signed sagitta. Positive bows outward; negative inward. Zero is rejected; use `panel.bow.clear`.
- `panel.bow.clear` — panel, edge `EdgeId`.
- `panel.bevel.set` — panel, source (a rectangle edge or a ring segment), and a positive angle below
  89°. Refused on a curved segment, on a banded edge, and when the far face would vanish.
- `panel.bevel.clear` — panel and source. Refused when that edge has no bevel.
- `panel.edge_profile.set` — panel, rectangle edge source, and `profile` (`Roundover { radius }`).
  The radius is positive and at most half the thickness; contour panels, bands, bevels, adjacent
  profiled edges and a third profile are refused.
- `panel.edge_profile.clear` — panel and source. Refused when that edge has no profile.
- `panel.bend.set` — panel and a `BentForm`. Validates the form and the resulting developed
  geometry against the stored banding and machining, writes it, and marks the panel class `10.16`
  bent-panel in one revision and one undo entry. Refuses hostile legs, width, radius, angle, chord,
  sagitta or shift by name, and refuses a contour panel whose bounds the form would change.
- `panel.bend.clear` — panel with a bend. Removes the operation, leaving the developed straight
  board of the same size, and clears class `10.16` when the panel carried it; one revision and one
  undo entry. Refuses a panel with no bend.
- `panel.create` accepts an optional `bend` form: the form and nominal size must agree and the
  creation applies the bend in the same revision and undo entry (used by the *By ends* gesture).
- Construction by ends lives in `model::bent_board_from_ends` and `ui::PanelPoints::Bent`.
- `assembly.create` — parent container, non-blank name, placement. Creates an empty assembly component.
- `node.rename` — panel, group or assembly, and a non-blank name; the root group is included.
- `node.delete` — panel, group or nested assembly. A container is removed with all of its children; the root is rejected.
- `node.duplicate` — panel, group or nested assembly. The whole subtree receives fresh ids, keeps its placements and is inserted after the original.
- `node.group` — two or more sibling nodes and a non-blank name. Wraps them in a new group with an identity placement; order and world transforms are preserved.
- `node.ungroup` — a group. Replaces it with its children, composing each child placement with the removed group so nothing moves. Panels are atomic leaves and assemblies are components; both are rejected.
- `node.reparent` — one or more nodes, a target container and an optional order index. Converts each node's placement into the target container's frame so no world transform moves, keeps the listed order, refuses the root, a container moved into itself or its descendant, a depth overflow, a product inside a product, and a class that may not sit in the target container's class. One undo entry for the whole batch.
- `node.placement.set` — panel, group or nested assembly, and a rigid placement relative to the parent. The root is rejected.

A panel owns its cutouts, banding and machining; the scene tree never splits it into child nodes. Panels and assemblies can be grouped, but only groups can be ungrouped: an assembly is a furniture component with its own identity, and dismantling it is a separate operation. Grouping is sibling-only; moving nodes between containers is `node.reparent`, which preserves every world transform and the target's order.

An outline command is closed over its variant. A contour panel rejects `panel.resize`, `panel.corner.*`,
`panel.bow.*`, `panel.edge_banding.set`, `panel.edge_banding.clear` and `panel.corner_banding.*`;
`panel.edge_banding.set_many` instead bands a contour panel's ring segments. A rectangle panel rejects
`panel.outline.set` and `panel.ring_banding.*`. `panel.contour.create` validates the source object and
the ring before it allocates an id. `panel.outline.set` runs the full ring validation — closed,
non-empty, non-zero area, no self-intersection, a usable panel size — and refuses an edit
that would drop a ring segment carrying banding, so no band is lost silently. A failed outline command
leaves the document, its revision and the id counter unchanged.

Commands reject unknown ids, unknown catalogue materials, a non-positive resulting core, a resize that would leave a through cutout entirely outside the core or split the remaining core, a bend whose arc does not fit the developed length, and a corner feature that no longer fits. A bulk banding write (`panel.edge_banding.set_many`) checks every matched panel with all of its records applied before writing any, so one panel that would lose its core refuses the whole command with the panel and the edge, corner or ring segment named. Machining commands reject an unknown machining id, an anchor the operation does not accept, and a move index outside `0..len`; a failed command consumes no id and bumps no revision. A shape command is never rejected by banding or machining: edge records stay on their edges, while a corner banding belongs to its corner segment and is deleted when the corner becomes a point. A valid `panel.material.set` or `panel.edge_banding.set` that only makes machining invalid is accepted: the data stays and the panel becomes a problem panel. Loading a scene with a non-positive core, a cutout outside the core, or a core split by cutouts preserves the panel as a problem panel; those conditions are diagnostics, not load errors. A cutout is accepted on every outline kind and subtracted from the resolved core body; shaping a panel that already has machining keeps the cutout tools and re-traces them against the new core. A successful command is one undo entry; a failed command leaves the document unchanged. Tree
commands keep the root immutable and preserve world transforms when a group is created or flattened.

## 10. Panel tests

At minimum:

- the 720 × 500 size table for every inclusion combination;
- an included bottom or left band moves the core inward and leaves the nominal envelope unchanged;
- a panel cannot be ungrouped, while an assembly can; grouping two siblings preserves their order and world placements, and ungrouping restores the original world transforms;
- deleting a nested assembly removes its descendants, and duplicating a subtree remaps every id;
- banding order and corner coverage by the later band at a right angle;
- a later band at a straight joint is extended to an earlier band's outer face and cut there;
- a band on a bowed edge is mitred against its straight neighbours, and a later band reaches an earlier band's face across an arc-to-arc joint;
- overlapping bands are trimmed so the later band stays visible;
- banding wider than the panel thickness is trimmed; banding narrower than the thickness is drawn partially;
- the panel group returns `panel.id()` for the body and every banding;
- panel commands and undo/redo;
- machining records keep their ids through add, update, move and remove, and one command is one undo entry;
- an older cutout file loads as a face-anchored record and is written back in the record form;
- a cutout with an edge anchor, a duplicate machining id or a bad move index is a readable error without side effects;
- banding one edge leaves the neighbouring segments of its tangent path unbanded;
- a new banding is appended, a parameter edit keeps its position, and clearing it returns the segment to the add picker;
- corner banding survives a chamfer-to-radius change and is removed when the corner becomes a point;
- a shaped panel with an included band trims the core and a non-included band extends the outer envelope;
- a shape change keeps every edge banding record and every machining feature;
- a shaped panel with machining builds and subtracts the cutout volume;
- machining that no longer fits the core marks the panel as a problem panel without losing data;
- overlapping through cutouts merge and a cutout crossing the boundary opens a notch;
- a through ring is subtracted from the core exactly, so a curved cutout is a hole in the traced material;
- a cutout that would split the core into disconnected pieces or remove it is rejected, and a loaded file with such a core is diagnosed;
- machining keeps its core-local position when an included band moves the core origin;
- a contour panel keeps the source ring, anchors its minimum corner at the panel zero, derives the
  nominal size from the bounds and keeps every segment id;
- a ring that does not start at zero is refused as a panel outline;
- a rectangle panel never takes a contour outline, and a contour panel refuses a resize, a corner
  feature, a bow and edge or corner banding;
- a contour panel file that stores corner features, bows or rectangle banding is a readable error;
- ring banding has one record per segment, editing it keeps its place, and clearing it returns the
  segment to the add picker;
- an outline edit that drops a banded or beveled segment is refused and leaves the panel unchanged;
- a 45° bevel on a 100 x 50 x 18 panel removes the half-thickness wedge and keeps the nominal size,
  and a second bevel on another edge accumulates;
- an arc segment, a duplicate source, a banded edge and an angle at or past the cap are refused with
  typed errors, and banding a beveled edge is refused;
- baking a rectangle into a ring moves its bevels onto the ring segments they became;
- an outline edit that moves the minimum corner keeps the world shape and the machining in place and
  leaves the derived pivot at zero;
- a ring-banding material missing from the catalogue is a diagnostic, not a load error;
- a rectangle, a shaped panel and a contour ring take the same cutout validation and core trace;
- a through contour cutout may touch or cross the core edge and open a notch, while a blind contour
  cutout may touch but not cross it; overlap is decided on the sampled ring.

Catalogue and scene-loading tests live in [Nomenclature catalogue](nomenclature.md) and [Scene document](document.md).

## 11. Open questions

1. At a sharp joint between two included paths with different thicknesses, the core and each band use butt connectors; the current model leaves the resulting step as-is. Confirm whether a later-band cover rule should replace it.
2. Stage 3: the core outline at a line-arc or arc-arc joint still joins per-segment offsets with a straight connector; only the band strips are intersected analytically. Confirm the step is acceptable or extend the analytic joint to the core.
3. Stage 4: banding on cutout edges uses the same tangent-path and inclusion rules, but the path representation for inner loops is not designed yet.
4. Edge banding milling: rounding the faces and corner.
5. Whether the card should show core and overall size separately from the nominal size.

The target contour rules — tangent-continuous paths, signed bow, union of through cutouts and the
no-division invariant — are recorded in ADR 0009; segment banding in ADR 0014, band joints on straight
and arc segments in ADRs 0015 and 0016, and contour panels with their edit mode in ADR 0042. Corner
features, bows, tangent paths, chamfer corner banding, shaped-panel band strips and analytic arc band
joints are implemented; the exact cutout union and its `Region` ring tracing are implemented, and
contour panels, ring banding and the viewport edit mode are implemented on top of the ring from
ADR 0040. One outline source now resolves the core region for every panel (ADR 0044), so machining is
one region-based rule set; cutout banding is staged next.

### 7.2. Panel shape for interference

For the interference pass a panel's own body is built from its outline and machining through the
shape provider: cutouts, grooves, a milling with the catalogue's cutter radius and contact-cutline
cutouts are subtracted from the body, while a plain rectangular panel stays its exact box without a
kernel call. Derived drilling holes and declared grooves/millings also permit a hardware body inside
that declared volume; a hardware body crossing solid material outside them is a
`hardware_inside_panel` finding. A shape the provider cannot build falls back to the panel's box and
is marked `approximate` (ADR 0410).
