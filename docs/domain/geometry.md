# Geometry objects

Status: design specification. This document defines the generic geometry object: its two payloads, how
a mesh is evaluated, how the user moves between the payloads and which references survive an edit.
Panels are a separate, manufacturing-specific node kind and are described in
[Panels and edge banding](panels.md).

Related documents:

- [Scene file](scene-file.md) — how the object is saved.
- [Scene document](document.md) — the node tree the object lives in.

Related decisions: [0026](../decisions/0026-the-manipulation-pivot-is-stored-node-data.md),
[0088](../decisions/0088-origin-and-pivot-are-different-points.md),
[0029](../decisions/0029-view-state-belongs-to-the-session.md),
[0034](../decisions/0034-nodes-carry-typed-properties.md),
[0037](../decisions/0037-a-geometry-object-is-a-mesh-or-a-feature-history.md),
[0040](../decisions/0040-a-constructive-contour-is-a-ring-of-segments.md),
[0041](../decisions/0041-every-solid-compiles-to-one-solid-plan.md),
[0042](../decisions/0042-a-contour-panel-keeps-its-ring-and-edits-a-working-copy.md),
[0048](../decisions/0048-a-flat-drawing-is-a-path-of-segments.md) and
[0054](../decisions/0054-a-primitive-keeps-the-parameters-that-built-it.md).

## 1. Two authoring paths

| | Mesh object | Constructive object |
|---|---|---|
| Created from | a primitive, or a collapsed payload | a closed path plus features |
| Source of truth | the mesh itself | the path and the feature parameters |
| Edited by | moving vertices and faces | editing the path or a feature |
| Mesh editing | yes | no, until `object.collapse` |
| History | undo only | the feature list, saved in the file |
| Mesh in the file | yes | no, it is derived |

The two paths are deliberately separate ([0037](../decisions/0037-a-geometry-object-is-a-mesh-or-a-feature-history.md)).
A mesh has no shape history; a primitive keeps its parameters and a constructive object keeps its
path, so both have a source of truth that survives an edit. A constructive object has no direct
mesh editing, so its path stays the only way to change it, and extruding a drawing makes that
drawing the body rather than copying it ([0074](../decisions/0074-an-extrusion-owns-the-path-it-grew-from.md)).
A path object is a further payload: a drawing rather than a solid, described in section 6; a
primitive is described in section 5.

## 2. The object node

- A geometry object is a node with a name, a parent, a placement, a stored `pivot_local` and typed
  properties, exactly like a container.
- It is a **leaf** in v1: it has no children. Several parts are grouped by wrapping them in a
  container, which already exists.
- The node carries one **geometry payload**: `Mesh`, `Constructive`, `Primitive` or `Path`. There is
  no separate node kind per payload and no separate "solid" node.
- A **panel is not an object**. A panel — straight, or bent by the optional validated `BentForm`
  operation on the same `Panel` node (class `10.16` while bent, ADR 0388) — stores nominal/developed
  size, material, banding and machining and obeys the panel rules; a geometry object is free-form. A
  board drawn as an object does not become a cutting-list part. The duplication is accepted because
  furniture rules are not generic mesh rules. A bend derives its curved slab from the flat
  developed panel body through the param/mesh deform stage rather than through a geometry-object
  payload.
- Camera and light nodes are their own kinds ([0036](../decisions/0036-cameras-and-lights-are-scene-objects.md)).

## 3. Mesh payload

- `positions`: local coordinates as `Length` triples, in the object's own frame.
- `faces`: polygons, each a list of at least three vertex indices, counter-clockwise when seen from
  outside the solid.
- The mesh is triangulated only for rendering; the document keeps polygons so editing a box does not
  turn it into triangles.
- Validation:
  - every index is inside the position array;
  - a face has at least three distinct indices and no repeated index;
  - coordinates are finite and inside the document's size limit;
  - vertex and face counts are capped, and a file above the cap is a readable error, not an
    allocation.
- Unused vertices are allowed: deleting a face leaves its points behind until they are removed, and
  they render nothing.
- v1 has no smoothing groups, no UVs and no per-object material: an object is shaded with the default
  surface colour and the selection tint.
- A baked mesh is a **body**: a closed triangle surface, an imported hinge among them, and it takes a
  body boolean in both directions like a drawn body and a primitive
  ([0266](../decisions/0266-a-baked-body-takes-a-boolean-once.md)). It has no feature list to append
  a step to, so an operation against it is evaluated once and the result replaces the payload — the
  document keeps the cut mesh and no history, and undo is the only way back. A mesh that is still an
  open surface after the import weld is a refusal naming the count of open edges, never a body the
  frame draws as nothing.

## 4. Constructive payload

- `path`: the closed drawing the body grew from, with its segment ids and its optional shape tag.
- `holes`: the closed rings the body's material leaves open, in the order they were stored. A body
  without a hole writes no key at all, so every body drawn before this field existed is written and
  read exactly as it was; a hole is a ring the document accepts, judged by the same rules as the
  outer one, and one outline carries at most `MAX_PROFILE_HOLES` of them.
- `features`: an ordered list. The first feature is `Extrude`.
- `Extrude { height }` extrudes the body's own outline in its local XY plane along `+Z` from `z = 0`
  by `height`. The path is stored once, at the body; the ring the extrusion sweeps is derived on read
  (`Constructive::contour`), and the outline as a whole — the outer ring with its holes, in
  millimetres — is `Constructive::profile_region`. A body that has a second extrusion feature
  repeats the same outline with its own height.
- An outline with a hole is **one body**, never the frame plus a subtraction step and never two
  bodies: a step's tool is frozen at the height it was applied, so the hole would stop matching the
  outline the moment the body was pulled taller (G5, [0206](../decisions/0206-a-hole-stays-inside-one-body.md)).
  `object.area.extrude` hands the area under the pointer over as it stands there, holes included.
- The analytic mesh backend answers exactly one extrusion **without holes**: two caps and one quad
  per edge cannot bound a face with a hole, so a body whose outline carries one is evaluated by the
  geometry kernel, exactly as a body with a boolean step is, and `object.collapse` refuses it with a
  sentence rather than baking the block its outer ring encloses (the `[object]` debt entry).
- The constructor requires a closed path that passes `Path::to_contour`; an open chain is refused
  before the document changes. Extruding a path object converts that node into the body in place and
  keeps its id, name, placement, pivot_local and properties, so the drawing is not left behind as a
  separate object ([0074](../decisions/0074-an-extrusion-owns-the-path-it-grew-from.md)).
- A box or cylinder made without a pointer is the same payload: `object.cuboid.create` builds the
  base rectangle from three sides and sweeps it, and `object.cylinder.create` builds a tagged
  regular-polygon base from a radius and segment count (3..=128) and sweeps it, so both nodes are
  constructive bodies and not parameter sets — the ribbon cells that draw a box or cylinder are the
  rectangle and circle gestures, and their words are the labels these commands carry, so
  `command_list` names the shapes the buttons print (X105). A plain one-extrusion rectangle is
  presented on the object card as a **Box** primitive alias, and a plain one-extrusion circle or
  regular polygon as a **Cylinder** alias; the payload and its edit commands stay constructive, and
  any hole, second feature or boolean step drops the alias.
- A contour is a ring of directed **segments**, at least one: a full circle is one arc and a half
  circle with its diameter is two ([0221](../decisions/0221-a-ring-is-one-closed-chain-not-three-segments.md)).
  A segment is a straight line between two points or a circular arc with a centre, a positive
  radius, a start angle and a non-zero sweep of at most one turn. Every value is stored in document
  units: micrometres and millidegrees.
- Every segment carries a stable id, unique inside its ring and never reused. An edit keeps the id of
  every segment it does not touch, so a command names a segment instead of an index; a fresh ring
  numbers its segments from one and keeps a counter for the next id.
- The ring must be closed — each segment's end meets the next segment's start within the joint
  tolerance: one micrometre plus `radius × 8.73e-6` of rounding slack for every arc at the joint, so
  a derived arc endpoint inside the document's precision still closes — and must enclose a non-zero
  area. The constructor stores it counter-clockwise, so the face winding does not depend on how the
  user drew it ([0072](../decisions/0072-a-contour-joint-is-judged-with-the-drawing-tolerance.md)).
- A contour that touches or crosses itself is rejected; the test runs on a chord polyline sampled
  from the curve, so an arc that crosses a line or another arc is caught as well. Arcs and lines may
  meet at any angle; a tangent-continuous joint is not required.
- A shaped ring has no holes yet and its arcs are sampled into the kernel profile within a chord
  tolerance. A version 10 file stored a plain point list; it loads as a ring of lines.
- The same ring may be the stored outline of a contour panel: the panel copies it, anchors its
  minimum corner at the panel zero and derives its nominal size from the bounds (see
  [Panels and edge banding](panels.md)).
- A **boolean step** combines the body built so far with the shape a cutter had when the step was
  applied ([0197](../decisions/0197-a-body-boolean-is-a-step-that-names-its-tool.md)). The step
  stores the operation and a `BooleanTool` — the cutter's name, its own feature history and its
  placement in the target's frame — so it is self-contained: a later edit to the source changes
  nothing, no file can name a deleted node, and nesting is bounded by `MAX_BOOLEAN_DEPTH`.
- The command spends the cutter's node in the same revision and undo entry, so the result is one
  body; a cutter **marked as a tool** survives and may be applied again. The mark also lets a tool
  pass through parts, which is how it reaches the body it cuts: the placement guard and both drags
  read it and leave a marked body to interpenetrate whatever it stands in.
- Later features — a chamfer, a fillet — are added to the same list. None of them may reference a
  face or an edge of the evaluated result
  ([0037](../decisions/0037-a-geometry-object-is-a-mesh-or-a-feature-history.md)).
- The height is positive and capped by the document's size limit. An empty or negative feature list
  is invalid, and a body that stores no path, or names its path twice, is a readable load error.
- A version 18 file stored the contour inside its extrusion feature; it loads into the body's path,
  and every later save writes the path once (schema 19).
- A fresh extrusion opens a **pull arrow** at the contour's bounds centre, on the top face at the
  current height and pointing along the body's local `+Z`. Dragging it or typing a height writes
  `object.extrude.height.set`; a released drag commits one command and leaves the pull open, while
  Enter or a bare click finishes it. The last committed height stays in session view state, so the
  next extrusion starts there (100 mm at first); Escape drops the pull without touching the
  document, leaving the height the last command gave the body.

## 5. Primitive payload

- `Primitive` is a **body**: a `PrimitiveShape` and the boolean steps cut from it, stored as
  `Geometry::Primitive(Primitive)` (schema 32). It is never a mesh: the mesh is derived on read
  ([0054](../decisions/0054-a-primitive-keeps-the-parameters-that-built-it.md)). A plain sphere or
  cone has no step and is drawn from its parameters; a body with a step has no analytic mesh and is
  built by the geometry kernel, exactly as a drawn body with a step is
  ([0208](../decisions/0208-a-primitive-is-a-body-a-boolean-cuts.md)).
- The parameters are tagged `shape`, because the outer payload already carries `kind`. The variants
  are `sphere { radius, segments, bands }` and `cone { base_radius, top_radius, height, segments }`. A
  box and a cylinder are **not** primitives: they are drawn profiles swept on `Z` and stored as a
  constructive body
  ([0138](../decisions/0138-a-solid-body-is-a-drawn-profile-swept-on-z.md)).
- A primitive is an operand of a body boolean in both directions: a block subtracted from a ball
  leaves a rectangular notch in it, and a ball subtracted from a board leaves a round hole. The step
  freezes the other body's shape, never a node, and a primitive's own step list is bounded by
  `MAX_BOOLEAN_DEPTH` and `MAX_OBJECT_FEATURES`.
- The parameter set is the shape's own: a sphere has a radius, a side count and its latitude bands.
  There is no generic tessellation field shared by shapes that do not need it.
- The sphere is centred on its own zero, and its balance is analytic: `vertex_count`, `face_count`
  and `bounds_micrometres` are derived from the parameters, so the scene tree, the `pivot_local`
  offset and the camera frame never evaluate a mesh. The bound of a sphere is the sphere, not its
  tessellated polygon.
- Every dimension is validated on construction and on load: at least 2 µm and at most 1000 m. A
  sphere takes 3 to 256 sides and 2 to 128 latitude bands; a cone takes 3 to 256 sides and a top
  radius of zero (the sharp apex) or at least the smallest positive dimension. A rejected parameter
  set is a readable error, never an empty shape.
- The cone cell draws its base circle with the sketch's circle grammar; while drawing, the phantom is
  a cone wireframe of generators from the rim to an apex at the ribbon height, never a sphere. The
  commit stores the cone sharp at the ribbon height inside an edit scope, then the pull walks two
  ordered steps: height `H` (Enter, ✓ or a click advances), then top radius `R` (Enter, ✓ or a click
  commits one `object.primitive.replace` in the same scope); Escape or ✕ cancels either step and
  rolls the scope back, leaving no node or undo entry (ADR 0141, amended by V7).
- `object.primitive.create` takes the validated parameter set and is armed by one work-plane click;
  the sphere is built from its full extent — the diameter — with the default tessellation of 32 sides
  and 16 bands.
- `object.primitive.replace` stores a new validated parameter set in one revision and one undo entry,
  keeping the id, name, placement, pivot_local and properties. The card shows the fields the shape has,
  in millimetres and whole numbers.
- Collapsing a primitive bakes the derived mesh and drops the parameters, exactly as a constructive
  object drops its feature list. A primitive that carries a step has no analytic mesh, so its
  collapse is refused with a sentence until the command path can reach the geometry kernel. A baked
  mesh and a path cannot be collapsed.

## 6. Path payload

- A path is an open or closed chain of directed **segments** in the object's local XY plane at
  `z = 0`. It uses the same segment value and the same stable ids as a ring, so a line or an arc
  drawn once keeps its shape and its identity when it becomes a contour
  ([0048](../decisions/0048-a-flat-drawing-is-a-path-of-segments.md)).
- The drawing tools build a path from shapes: a line from two points, a polyline from its clicks, an
  arc through three points or from a centre with a start and an end, a rectangle from two opposite
  corners, from its centre, or from a centre plus a side direction, a circle from its centre and a
  rim point or through three points, and a regular polygon from a centre, a rim point and `3..=128`
  sides. A rectangle, a circle and a polygon are closed; a line and an arc stay open. Degenerate
  input — a rectangle with no width or height, a non-positive radius, or three coincident, collinear
  or otherwise impossible points — is an error, not a flat shape.
- In a polyline Tab chooses whether the next segment is a straight line or an arc; the closing click
  uses the same kind and always starts at the stored end of the previous segment. Alt suppresses the
  draft-end and grid snaps for one click and never changes the gesture, while Shift still locks the
  point to an axis ([0076](../decisions/0076-a-drawing-tool-separates-the-segment-kind-from-the-snaps.md)).
  Enter or the right button commits the figure, Escape or the ribbon's Cancel discards it, and
  choosing another drawing tool replaces the running draft.
- A committed figure lands as one `object.path.create` and immediately enters its own contour edit
  mode, so the grips are on screen without a second selection.
- Chain rules only: at least one segment, the segment and coordinate caps, unique ids, each joint
  meeting within the joint tolerance (one micrometre plus the arc rounding slack), and a closed
  chain closing its last joint. Self-intersection and enclosed area are ring rules, so they run when
  the path becomes a ring, not while it is drawn.
- `Path::to_contour` is the only transition. It refuses an open chain, applies the ring rules and
  keeps every id, so the ring is cut from exactly what the user drew.
- A path is a drawing, not a solid: it has no mesh, no feature list and no evaluation. The viewport
  draws it as an unlit line chain and picks it within a few screen points
  ([0018](../decisions/0018-picking-ray-casts-the-scene.md)); a click on a visible solid surface wins over
  a drilling line hidden inside or behind it, and a light's source pane is never a pick target
  ([0309](../decisions/0309-a-click-picks-the-visible-solid-surface.md)).
- Extruding a closed path turns that node into a constructive body that stores this same path, so the
  drawing is not copied and the body can be reshaped through the contour editor.
- The document stores the drawing as drawn: direction and orientation are kept, and a clockwise
  closed path becomes a counter-clockwise ring only in `to_contour`.
- An object payload is `Geometry::Path(Path)` (schema 17). It cannot be collapsed: there is no solid
  to bake.

## 7. Contour editing

A constructive contour, a contour panel outline, a path chain and a contour cutout ring are reshaped
in one viewport mode. Its state is view state, not document data
([0029](../decisions/0029-view-state-belongs-to-the-session.md)).

- The mode is entered with exactly one selected node that stores a ring or a chain: a contour panel
  outline, a constructive object, a path object or a contour cutout on the selected panel. A
  rectangle panel, a rectangle cutout, a mesh object and a multi-selection have nothing to edit.
  Mesh editing and contour editing are mutually exclusive.
- A path is a chain rather than a ring: its free start and end are handles of their own, closing adds
  the bridge segment, and a corner after an arc is the stored arc end. A cutout ring is nominal
  panel-local and the panel node frames it; applying it replaces the record's shape alone.
- The editor keeps the stored ring as a **base** and a **draft** working copy. Every gesture rewrites
  only the draft, so the document, its revision and the undo history are untouched until the user
  applies. Leaving the mode without applying drops the draft.
- A corner handle sits at the start of every segment. Dragging it moves that corner in the node's
  local XY plane through its world placement; the two adjoining segments follow, and the rest of the
  ring is unchanged. The list of handles follows the figure the path was drawn as
  ([0075](../decisions/0075-a-grip-names-what-its-number-means.md)): a tagged circle adds its centre
  and four quadrants, a rectangle its side midpoints and centre, a polygon its radius point and
  centre, and a chain adds the centre and point-on-curve of each arc.
- A corner drag is **free** by default; the status bar switches it to **along the contour**. Then the
  segment nearest the pointer at the drag start becomes the support and the edit projects onto its
  line or circle for the whole drag. The target is resolved once, so crossing the junction does not
  switch segments half way.
- A tag constrains a free drag: a rectangle corner pins the opposite corner and keeps the right
  angles, a rectangle midpoint moves one side and leaves the opposite one, a circle quadrant scales
  the circle, and a polygon vertex keeps every side equal. A centre handle translates the figure
  without turning it or changing its size.
- A small numeric field follows the pointer while a grip is dragged. It is prefilled with the grip's
  current value and labelled with its dimension: a radius for a circle quadrant, an arc point or a
  hovered arc curve, an angle for an arc end, `W` or `H` for a rectangle side, the circumradius for a
  polygon radius point. Enter applies the same model setter the drag uses and keeps the edit mode;
  Escape restores the value the drag started from. A refused number leaves the field open and the
  draft untouched.
- Double-clicking a side splits it at the projected point. A split near a corner is refused so it
  cannot mint a segment a few micrometres long.
- A corner next to an arc is projected onto that arc's circle, so a drag trims or extends the sweep
  instead of redefining the curve. A free corner of a tagged figure takes the shape constraint
  instead. A point that misses the circle by more than a micrometre is rejected by the edit math.
- The model edit API is `move_corner`, `trim_segment` and `split_segment`. The viewport uses the first
  and the third; trimming along a supporting line or circle is available to a command but is not a
  gesture yet.
- Every edit keeps the id of each segment it does not touch. `move_corner` and `trim_segment` keep the
  edited segment's id; `split_segment` keeps the first part's id and mints the second part from the
  ring counter. A ring rebuilt this way never reuses an id, so a band or a selection keyed by a
  segment id survives the edit.
- Each intermediate draft must be a valid ring: closed, non-empty, with a non-zero area, inside the
  coordinate limit and not self-intersecting. A gesture that would break the ring is rejected and
  leaves the last valid draft in place, so a corner simply stops at the boundary.
- **Apply** dispatches exactly one command — `panel.outline.set` for a panel outline,
  `object.contour.replace` for the path inside a constructive body, `object.path.replace` for a path
  and `panel.machining.update` for a cutout ring — and one undo entry is the whole edit. A cutout
  update keeps the record's anchor and its `CutoutDepth`. Enter applies and Escape cancels. A rejected apply
  keeps the draft so the user can fix it or cancel; a successful apply leaves the mode. An untouched
  draft dispatches no command and creates no empty undo entry.
- A selection change, a deleted target or a target that no longer stores a ring or a chain ends the
  mode.
- The whole mode is a client of the commands: the draft never reaches the document by another path.

## 8. Evaluation

- `param` compiles a constructive object into a domain-free `SolidPlan`: a base
  extrusion followed by boolean steps. The plan is derived, never written to the file, and rebuilt
  when a feature changes ([0041](../decisions/0041-every-solid-compiles-to-one-solid-plan.md)).
- A plan with one extrusion is evaluated analytically, because a linear extrusion is exact as
  polygons; that mesh is also what `object.collapse` bakes. A plan with a boolean goes through the
  geometry kernel port. Both paths share one evaluator, so collapse cannot drift from the viewport.
- `mesh` owns the evaluation cache: one entry per node, keyed by the node id and the
  inputs the mesh was derived from, tagged with the revision that built it. A rebuild walks the tree
  once and reuses every node whose inputs are unchanged, so a move, a rename or an edit elsewhere
  reuses the mesh and only changes the world transform. The derived mesh is never written to the file.
- A derivation input is anything the geometry depends on: a panel's outline, nominal size, machining,
  banding and band order, its resolved thickness and the catalogue-resolved band profiles; an
  object's whole geometry payload, which for a primitive is its shape and parameter set, and for a
  constructive body the whole closure of tool bodies its boolean steps name, each with its placement
  in the body's own frame. A catalogue
  material change reaches the cache through the resolved thickness and profile, so a material swap
  rebuilds the panels that use it.
- A primitive is evaluated analytically in `param` (`build_primitive_mesh`, called through
  `mesh::evaluate_primitive`): the parameters are document data, the ring trigonometry runs at the
  geometry boundary and the result is rounded back to lengths. The viewport and `object.collapse`
  call that one function. A primitive that carries a step is built by the kernel from a closed
  triangle surface instead (`mesh::primitive_mesh_with`), and the body the kernel divides stands its
  sphere rings half a step off the equator, so no ring of vertices lies in the plane a ball is drawn
  on.
- Editing the contour, a feature parameter or a primitive parameter bumps the revision once; the next
  frame re-evaluates only the nodes it touched. A pass that visits fewer nodes drops the entries of
  nodes that no longer exist.
- An evaluation failure — no kernel, a contour the kernel rejects, a boolean that yields no solid —
  keeps the object and its data and reports a diagnostic on the node. It is not a load error and it
  does not delete anything, and it never freezes the frame: the node draws nothing, the rest of the
  scene still draws and still follows the pointer, and the status bar names the node.
- `object.collapse` refuses to run while the current evaluation fails.

## 9. Collapse

- `object.collapse` replaces a derived payload — `Constructive` or `Primitive` — with the evaluated
  `Mesh` in one command and one undo entry.
- The id, name, placement, pivot_local and properties are unchanged; the feature list or the parameters
  are deleted.
- Afterwards the object is a mesh object: mesh commands apply, and the contour is gone. Undo is the
  only way back, which is why the UI asks for confirmation.
- Collapse is never automatic: a rebuild happens on every edit, and a failing evaluation is a
  diagnostic to fix, not a reason to bake.

## 10. References and topology

- The document stores the mesh; the session stores the selection.
- Vertex editing is editor view state: it names the object and the selected vertex indices, so
  entering or leaving the mode needs no undo entry. Vertices are picked in screen space with a fixed
  point radius and painted as markers over the viewport; a click outside every vertex clears the
  vertex selection, Shift or Ctrl adds or removes one.
- A selected vertex set is dragged with the same three world-axis handles as the object gizmo, at the
  median of its vertices. The drag shows a moved copy of the mesh and a moved set of markers; the
  release dispatches one `mesh.vertices.move` with absolute local positions, and Escape cancels the
  drag by restoring the document. The world shift is rotated by the inverse of the object's placement
  and rounded to micrometres, so the preview and the committed positions agree.
- A mesh element is referenced by its index, valid only for the revision it was read in. A command
  that changes topology invalidates the selection, and the session clears it.
- There are no stable names for vertices, edges or faces beyond a revision, and no persistent naming
  for derived geometry. A feature refers to its inputs only.
- `mesh.vertices.move` validates every index and rejects the whole command if one is out of bounds; it
  never skips a bad entry silently.

## 11. Commands

| Command | Parameters | Effect |
|---|---|---|
| `object.primitive.create` | parent, name, primitive kind, size, placement | creates a parametric primitive with the default tessellation, returns its id |
| `object.primitive.replace` | object, primitive | replaces the parameters in one revision and keeps the node |
| `object.extrude.create` | parent, name, contour, height, placement | creates a constructive object with one `Extrude`; the contour becomes the body's path |
| `object.cuboid.create` | parent, name, width, depth, height, placement | creates the same constructive object from a base rectangle it builds itself; the local zero is the centre of the base face, and the word is the ribbon box cell's (`Box`) |
| `object.cylinder.create` | parent, name, radius, height, segments, placement | creates a constructive object from a tagged regular-polygon base ring (3..=128 sides) and one extrusion; the local zero is the base ring's bounds centre, and the word is the ribbon cylinder cell's (`Cylinder`) |
| `object.path.extrude` | object, height | turns a path node into the body that owns it, in place |
| `object.extrude.height.set` | object, height | replaces the first extrusion's height and keeps the path |
| `object.contour.replace` | object, path | replaces the body's path and rebuilds |
| `object.path.create` | parent, name, path, placement | creates a path object, returns its id |
| `object.path.replace` | object, path | replaces the drawing and keeps the node |
| `object.boolean.set` | object, operation, tool | appends a boolean step that freezes the tool's shape — or, on a baked mesh, replaces the body with the evaluated result — then spends the tool's node unless it is marked a tool |
| `object.tool.set` | object, tool | marks or unmarks a body as a tool: it survives a boolean and may pass through parts |
| `object.boolean.remove` | object, index | removes one step from the history and keeps the extrusion |
| `object.collapse` | object | replaces the payload with the evaluated mesh (an analytic extrusion only) |
| `mesh.vertices.move` | object, list of (index, local position) | moves vertices as one change |

A face move is a `mesh.vertices.move` over the face's vertices; it does not need its own command.
Every command bumps the revision once and becomes one undo entry.

The Model tab's three boolean cells are one mode, not three buttons: the target is the body
selected when the cell is pressed, the next picked body is the tool, and the body's own geometry
fills the session overlay while the person decides (ADR 0093). Enter dispatches
`object.boolean.set` once and Escape writes nothing, so one cut — the step and the spent cutter
together — is one undo entry however long it was looked at. The object card lists each step with its
operation and the cutter's name, its − dispatches `object.boolean.remove`, and the tool mark has its
box there. A baked mesh keeps no step, so its card lists none and the cut is taken back by undo
alone ([0266](../decisions/0266-a-baked-body-takes-a-boolean-once.md)).

## 12. Tests

At minimum:

- a box primitive has eight vertices and six faces, and its triangulation has twelve triangles;
- a primitive stores its parameters and no mesh, round-trips through the file, and its counts and
  bounds follow the parameters; a rejected dimension or tessellation is a readable error;
- replacing the parameters is one revision and one undo entry and keeps the id, name and placement;
- a collapsed primitive bakes exactly the mesh the evaluator produces and drops the parameters;
- a primitive is reused by the cache until its parameters change;
- validation rejects an out-of-bounds face index, a degenerate face, a non-finite coordinate and a
  file above the vertex cap;
- an extruded contour has the volume of its area times its height;
- a contour with an arc loads, round-trips, and extrudes to the volume of its analytic area;
- an open ring, a ring that does not meet its neighbour and a ring that crosses itself are rejected
  on construction and on load;
- replacing the contour changes the mesh and keeps the id, name and placement;
- extruding a path replaces the node in place, leaves no sibling, is one undo entry and is refused on
  an open chain or a second time;
- replacing the body's path keeps its height, and setting the height keeps its path;
- a pull drag writes one height command, raises the body along its own axis, and the next extrusion
  starts at that height;
- every drawing tool builds its figure from its own clicks, and a committed figure opens its edit
  mode;
- Tab makes a polyline's next segment straight or an arc, and an arc that returns to the stored start
  closes the chain;
- a rejected intermediate preview keeps the last valid one and reports why, and the stored chain
  stays drawn;
- a version 18 extrusion contour loads as the body's path and a save writes no contour copy;
- a path is created open or closed and keeps its segments and ids, and replacing it changes only the
  drawing in one revision;
- a blank name, an unknown parent or a replace on an object that stores no path is refused without
  mutating the document;
- collapse produces the same mesh as the evaluation, clears the features or the parameters and is one
  undo entry;
- `mesh.vertices.move` on a constructive or primitive object is refused;
- one out-of-bounds vertex index rejects the whole move;
- a failing evaluation keeps the object, its data and its placement and reports a diagnostic;
- a constructive object's mesh never appears in a saved file, and neither does a primitive's;
- contour editing starts only on a single node that stores a ring or a chain, or on a contour cutout
  of the selected panel, and mesh editing and contour editing exclude each other;
- moving a corner and splitting a side change only the draft, and applying is one command and one
  undo entry;
- a cutout ring edit keeps its anchor and depth, and a ring outside the core is refused before the
  record changes;
- a split keeps the first part's id and the new part takes the next id; untouched segments keep
  theirs;
- an arc corner slides on its circle, and a corner off the circle is rejected;
- a circle, a rectangle, a polygon and an arc expose the grips their shape needs, and dragging one
  keeps the figure (a circle stays round, a rectangle keeps right angles, a polygon keeps its sides);
- a numeric field parses the grip's dimension and applies it, an angle for an arc end and a length
  for a radius or a side; Escape restores the drag-start value and a refused number changes nothing;
- free movement is the default, and an along-contour drag keeps the segment resolved at its start;
- a draft that would open or cross the ring leaves the last valid shape in place, and cancelling the
  mode changes nothing.

## 13. Open questions

- Arcs in a profile: the kernel profile is a polyline, so an arc is sampled; the document keeps the arc.
- Holes in a profile.
- Whether a cut mesh should show what cut it: the operation is stored as the body and the history is
  the undo log, so a readout would need a session-side step list
  ([0266](../decisions/0266-a-baked-body-takes-a-boolean-once.md)).
- Fillet and chamfer: they need a face or an edge of the result, so they wait for a naming design.
- Multi-body objects versus one object per solid.
- Normals and shading: flat now; smooth shading and hard edges are undecided.
- Whether an object gets its own material and texture, or inherits from its container.
- Snapping to mesh vertices and edges while modelling.
