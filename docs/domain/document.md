# Scene document

Status: domain specification. This document describes the scene file: what it stores, what it does not store, how a scene is loaded, how it behaves when a material or an instance is missing and which diagnostics it shows. Panel geometry and catalogue structure are not duplicated here.

Related documents:

- [Scene file](scene-file.md) — the envelope that holds the document on disk.
- [Geometry objects](geometry.md) — objects with a baked mesh, a parametric primitive or a feature history.
- [Panels and edge banding](panels.md) — panel, its dimensions, banding and commands.
- [Nomenclature catalogue](nomenclature.md) — items, kinds, properties, families, packages and part documents.
- [Processing and rules](technology.md) — machining, tools, placement rules and derived holes.

Related decisions: [0005](../decisions/0005-material-catalogue.md),
[0006](../decisions/0006-panel-nominal-and-resolved-geometry.md),
[0007](../decisions/0007-edge-banding-v1.md),
[0008](../decisions/0008-panel-diagnostics.md),
[0022](../decisions/0022-closed-containers-pick-as-one-object.md),
[0034](../decisions/0034-nodes-carry-typed-properties.md),
[0035](../decisions/0035-furniture-types-form-a-numbered-tree.md),
[0036](../decisions/0036-cameras-and-lights-are-scene-objects.md) and
[0037](../decisions/0037-a-geometry-object-is-a-mesh-or-a-feature-history.md),
[0148](../decisions/0148-a-nomenclature-directory-is-a-set-of-packages.md),
[0149](../decisions/0149-a-catalogue-part-is-a-document-instantiated-in-the-scene.md) and
[0150](../decisions/0150-machining-is-derived-and-rules-are-tables.md).

## 1. Terms

- **Document** (scene) — a saved Z3L project: node tree, panels, their placements, properties, machining and material references.
- **Catalogue** — the workshop's external catalogue of nomenclature; it is not part of the scene file.
- **Instance** — a node that stands for a catalogue item; its placement is document data, its contents
  are derived from the item's part document.
- **Fallback** — the last known value stored in the scene in case a material or an item disappears from
  the catalogue.
- **Diagnostic** — a computed panel or scene state that is not stored as data.
- **Revision** — a monotonic document change counter.
- **Schema version** — the version of the scene file format.

## 2. What the scene file stores

- schema version;
- revision;
- id allocator;
- node tree (containers, panels, geometry objects, camera and light objects);
- each node's typed properties, including a furniture type;
- each node's pivot as an exact local offset from its origin; the origin itself is implicit in the placement;
- the active camera, and camera and light parameters;
- geometry payloads: a baked mesh, the parameters of a primitive, or the features of a constructive object;
- panels:
  - id;
  - name;
  - nominal length and width;
  - four end trims, one signed length per nominal end;
  - `material_id`;
  - `last_known_thickness`;
  - placement;
  - machining;
  - `decor` (the per-node picture placement: scale, offset, quarter turns) and `decor_direction`
    (along the length, along the width, or an angle in `0°..360°`, absent for the record default);
- panel edge banding:
  - `edge_id`;
  - `material_id`;
  - `included_in_size`;
  - application order;
  - `last_known_thickness`;
  - `last_known_width`.

`material_id` is optional: `None` means no material was assigned, while `Some(id)` that the catalogue cannot resolve is a missing material. `last_known_*` values are always stored as a cache for resilience when the catalogue is missing, not user-editable parameters. When the material is found, the catalogue is the source of truth and the fallback is refreshed on load.

### 2.1. Nodes, panels and containers

The node tree stores two kinds of node. A **panel** is an atomic leaf: it owns its machining, banding
and material references, is never shown with children, and cannot be ungrouped. A **container** is a
named, placed node with children and typed properties: a cabinet, a hinge of three parts, a facade
holding a panel and its hardware, or an ordinary temporary group. The project root is a container.
A node id is unique across both kinds and is never reused after a delete or an undo.

A container is a **component** when it carries a non-zero `class`, a `prototype.id` or an explicit
`component = true`; otherwise it is an ordinary group. `node.ungroup` flattens an ordinary container
into its parent and refuses a component. `node.reparent` moves nodes into another container without
moving their world transforms, keeping the listed order and checking the host class and product
nesting rules. `node.component.convert_to_group` clears the component marker and the prototype keys
and then flattens the container into its parent. A **class** is a
six-digit `GG.TT.VV` code stored in `class`; `000000` means unclassified and is the default. The
registry, the traits and the query rules live in [Semantic classes](classes.md).

A node that an import leaves unnamed takes a readable name from what its geometry is:
`Panel 600 × 400 × 18 mm`, `Board …`, `Profile …`, `Frame …`, `Cylinder …`, `Sphere …`, `Cone …` or
`Mesh …` with its size. A name the source states is kept, and the pass never invents a brand or an
appliance. `node.name.auto` applies the same naming to existing nodes by an explicit list, a name
pattern (a substring, or a glob where `*` stands for any run) or the import's placeholders (`Part N`,
`Group N`, `Imported model`), in one revision and one undo entry; a criterion that matches nothing
is refused (U182). A K3 stored name that is empty, machine-like or contradicted by the geometry is
replaced by the geometry's name and the source string is recorded beside it in `source.name`; an
unnamed first-level group summarizes what geometry it holds, and the import report counts the
corrections (I8, `docs/domain/k3-file.md`).

Every node carries a property bag: an ordered map from a dotted key to a typed value (`Bool`,
`Integer`, `Length`, `Angle`, `Text`, `Choice`, `Reference`, `Class` or `Structured` JSON). Name,
placement, pivot_local, panel size and material stay typed fields and are not duplicated in the bag.
`component`, `class`, `prototype.id`, `prototype.version`, `prototype.parameters`, `cutaway`,
`compartment`, `prototype.kind`, `manual`, `k3.elements` and `source.name` are reserved system keys;
user properties live in their own namespaces. An array is a first-class `Node::Array(ArrayNode)`
carrying the inner `Container` (identity, placement, pivot, properties and the real source and
repeated-member children) and one validated `ArrayRecord` (source id, counts on x/y/z, spacing,
copies or linked mode and the source snapshot): linked members are evaluated in the scene as
shared-geometry instances of the source (`Drawable::geometry_source`, `SceneFrame::geometry_instances`,
ADR 0392) while their real node ids stay in the tree, `node.array.set` edits the grid in one revision
from the always-editable array card, linked members follow a source edit while copies do not, and
`node.array.convert_to_objects` dissolves the array into ordinary nodes without moving them (N48, N49,
ADR 0425). `source.name` is the text a K3 import records when the
file's own name contradicted the geometry and the node took a geometry-derived name instead (I8). `cutaway` is a saved boolean flag on a
wall panel, object or room group (U175): when true the frame leaves the node and its subtree out
while the document's active authored camera stands on its outer side — the node's local `+Z`,
beyond its own box — so a reopened scene keeps its cutaway while the session's hidden flag stays
view state and is never written. `compartment` is a boolean flag marking a container as a section
of a case, `prototype.kind` is the one word `case`, `fitout` or `assembly` naming the prototype
kind that built the node (Q1), and `manual` is a boolean flag freezing the node so the parent's
rebuild skips it; all three live on the node, so a scene reads them while the prototype library
is missing. An unknown user property survives a load
unchanged. Arrays and nested attributes that belong to a prototype are stored as one `Structured`
JSON property and rendered in the UI as fields driven by the prototype schema.

A placement is always relative to the parent container. Grouping sibling nodes wraps them in a new
container anchored at the centre of their union bounds: the container's translation is that centre,
every child placement moves by `-centre` and the pivot stays at its local zero, so their world
transforms stay the same; ungrouping an ordinary container composes each child with the removed
container's placement for the same reason.
The inspector edits the origin's translation in millimetres in the parent frame and the rotation as
intrinsic XYZ Euler angles in degrees; the document stores the unit quaternion, so editing one half
never resets the other. The translation *is* the origin: it is not a second stored field. The
viewport translate gizmo moves that translation directly and the rotate gizmo turns the node about
world X, Y and Z axes; both use one stored `pivot_local`, an exact offset from the origin. A panel
starts with a zero offset, so it turns about its base corner; any container is born at its own
origin; a group puts the centre of its children's union into the translation while its pivot offset
stays zero. The root always has a zero pivot offset and cannot be edited. `node.pivot.set` and
`node.pivot.center` are the only ways to author the offset, and the inspector exposes X/Y/Z and
Center. The interface calls this point the **turning point** («Точка вращения») rather than the
internal word pivot (U142): it is the point a container, object, camera or light turns and moves
about, separate from its origin, and a panel has none of its own. `node.origin.rebase` re-anchors a node with an authored pivot and keeps both the world
vertices and `pivot_world`; `node.placement.world_zero` clears only the translation. Each drag
previews the frame and one `node.placement.set` is dispatched on release, so the drag is one undo
entry. Move and Rotate are one active gizmo at a time. The root container defines the world frame and
cannot be deleted, moved, grouped or ungrouped. See
[ADR 0020](../decisions/0020-the-translate-gizmo-previews-and-commits-one-placement.md),
[ADR 0022](../decisions/0022-closed-containers-pick-as-one-object.md),
[ADR 0024](../decisions/0024-rotation-is-a-quaternion-shown-as-xyz-euler-angles.md),
[ADR 0026](../decisions/0026-the-manipulation-pivot-is-stored-node-data.md),
[ADR 0027](../decisions/0027-the-rotate-gizmo-uses-world-aligned-rings.md),
[ADR 0034](../decisions/0034-nodes-carry-typed-properties.md) and
[ADR 0088](../decisions/0088-origin-and-pivot-are-different-points.md).

### 2.2. Geometry, camera and light nodes

Beside containers and panels the tree holds **geometry objects** and **camera** and **light**
objects. A geometry object carries one payload — a baked mesh, a parametric primitive, a flat path or
an ordered feature history; they are never mixed, and only a mesh object accepts mesh editing
([Geometry objects](geometry.md),
[ADR 0037](../decisions/0037-a-geometry-object-is-a-mesh-or-a-feature-history.md)). A room shell
(`scene.room.create`) is built from these bodies and not from furniture panels: the floor, ceiling
and four walls are constructive rectangular extrusions, each wall opening is a boolean difference
step against an opening box, the window frame bars are bodies and the glass is a thin body; every
piece carries a standard room render material and the cutaway flag on its chosen side, and none
carries a panel kind, catalogue board or banding (N46).

A camera or a light is an ordinary node with a name, a placement, properties, selection and undo; the
document also stores which camera is active. The built-in camera and the built-in key light are
defaults, not nodes: they cannot be selected or deleted and are used when the scene has none
([ADR 0036](../decisions/0036-cameras-and-lights-are-scene-objects.md)). A scene with no camera and
no light is valid. An aim (`look_at` on `camera.create` or `light.create`, or `camera.aim.set` and
`light.aim.set`) names a world target point in micrometres, turns the node's local `-Z` at it from
the eye the placement puts it at and keeps local `+Y` as close to world `+Z` as the direction
allows; a target at the eye is refused (U177). `light.rig.create` with preset `room` stages five
named lights — Key sun, Window, Fill, Ceiling and Pendant — around a world centre in one undo
entry.

A camera looks down its local `-Z` with `+Y` up, and its projection is either a perspective vertical
field of view or an orthographic visible height. The viewport draws an authored camera as a
depth-tested wireframe object of fixed world size (`ViewportSettings::camera_size_mm`): a pyramid
from its origin to a rectangular lens base with the camera's aspect, plus a flat up triangle above
the lens; the final render omits it and a view looking through that camera omits its own figure
([ADR 0374](../decisions/0374-camera-is-a-depth-tested-wireframe-object-with-a-level-default-aim.md)).
A camera created without `look_at` takes a level photographic default aim — looking along `+Y`
20° down with `+X` horizontal — instead of the identity rotation at the floor. A sun light emits
along its local `-Z`; a point
light radiates from its origin. The frame is lit by the first sun light in tree order, whose world
rotation gives the direction and whose colour is scaled by its intensity; the intensity is a
multiplier with no distance falloff, because a sun is directional. Every point light adds its world
position, colour and power, at most eight in tree order; its intensity is radiant power in watts and
the renderer applies inverse-square falloff with no hard range cutoff
([ADR 0039](../decisions/0039-point-lights-use-watts-and-inverse-square-falloff.md)). A scene
without a sun keeps the built-in key light, and point lights add to that key. A third kind,
`Area`, is a rectangle: a face of a size in millimetres centred on the node's origin in its local
`XY`, emitting from one side along its local `-Z` with its intensity read as watts over that face.
Four of them reach one frame, and the final render samples each by solid angle
([ADR 0247](../decisions/0247-a-rectangular-light-is-a-face-at-watts.md)); the viewport shades the
room from the middle of the face, at the same power. A fourth kind, `Spot`, radiates from a point
inside a cone. Every light also stores the
Blender-like settings the final render reads through the dynamic light tables (Y99): `temperature`/`use_temperature`,
`exposure` in stops, `cast_shadow`, `diffuse_factor`, `specular_factor`, `volume_factor`, `volume_scatter` (default true, the per-light dust gate), a sun's
`angle` and W/m² `intensity` (one old multiplier equals one W/m²), a point or spot `radius`, a
spot's `spot_size` and `spot_blend`, and an area light's `area_shape` (Square, Rectangle, Disk,
Ellipse), `spread`, `normalize` and `portal`. Absent fields load with neutral model defaults (zero
sun angle and lamp radius, Rectangle, 180° spread, 6500 K unused, exposure 0, shadows on, factors 1,
45° spot cone and 0.15 blend) so legacy scenes keep their look; `light.create` fills a new sun's
angle with 0.526° and a new lamp's radius with 250 mm, and `light.params.set` replaces the whole
spec in one undo entry (ADR 0424). The final tracer applies temperature as a linear blackbody
colour, exposure as 2^stops, cast-shadows, diffuse/specular/volume factors, area shapes and spread,
normalize and every authored sun, point and rectangle through dynamic light tables, while the
viewport keeps its one-sun/eight-point/four-area caps (ADR 0428, Y99). The document's active camera is the scene's **render** camera: the final render, the headless
commands and the Render place's default read it. Each viewport leaf keeps its own camera mode — Free
(its navigable camera), Authored (a temporary look through an authored scene camera) or Pinned
(locked to that camera) — and the document active camera never replaces it. The camera card's *Look
from this camera* / *Free view* and *Pin view* choose the active leaf's mode, and the viewport corner's
camera picker lists those choices beside the standard orthographic views; navigating an unpinned
authored view returns to Free, while a pinned view ignores navigation and the projection toggle.
Choosing or leaving a view camera writes no field and moves no revision; the scene file stores only
`active_camera`, never a per-view camera ([ADR 0313](../decisions/0313-every-view-keeps-its-own-camera.md)).
The viewport's cutaway rule reads the active leaf's effective eye, while the final render and
headless renders cut from the document active camera ([ADR 0049](../decisions/0049-the-viewport-toggles-its-own-projection.md)).
While a view looks through an authored camera, the viewport draws its aim target on its aim axis —
the reticle and the cube — with the readable distance and no guide above it, regardless of which
node is selected (X173). A free/ordinary view draws the same aim-target cube, a visible eye ray and
live focus label only for a selected visible camera; the look-through view keeps its single overlay.
Without a selected camera in a free view, with another node selected there, with a hidden camera or
with only the document active camera, the free view paints no marker and takes no click or drag on
it; the U213 dashed render frame stays on the look-through view (U242, X173). Dragging the
cube keeps its target under the cursor 1:1 in the free view; in the look-through view the pointer
travel is damped so a close surface turns gently. The view cursor ray meets the solid under the
pointer, else the screen-parallel plane through the current target, and turns the camera about its
eye through `camera.aim.set`, while the focus distance follows the target along the new aim ray
through `camera.lens.set`, one edit scope and one undo entry per drag; an extreme or behind-view
target is ignored, Escape rolls the drag back, and the view and selection stay. In the look-through
view a separate aim-target ring appears around the centre and focuses on the solid under the pointer
without rotating the camera; after release the ring stays at the chosen screen point as view state
until the camera or view changes or a reset runs. *Auto-focus* writes the nearest solid
hit along the aim ray, *Pick focus* writes the depth of the solid under the next viewport click, and
*Focus under cursor* (also the `F` key in the camera view, which keeps Frame all elsewhere) writes
the depth of the solid under the pointer already over the view. All write the same stored
`CameraLens::focus` through `camera.lens.set` in one edit scope, so no focus target is stored
(U227, U232, U235, U236, U237, U238, U242, X173). Dragging the card's Focal length, F-stop, Sensor height or
Focus field commits live through `camera.projection.set` or `camera.lens.set` inside one edit scope
per gesture, so the viewport follows the drag (Escape restores the pre-gesture value with no undo
entry; release leaves one undo entry), while the orthographic height, pixel frame and aim stay
on-release (U239). The viewport camera card's Lens section carries a per-leaf `Depth-of-field preview`
view switch (U240): off by default, active only while that leaf looks through an authored perspective
camera with a non-pinhole lens, blurring the viewport image on the renderer's optional depth-of-field
pass from the same document lens numbers while the U213 frame and the focus overlays stay sharp; the
final render, the scene file and a split neighbour are untouched. The card explains the lens in place
(U250): a pinhole (f-stop 0) says it blurs nothing whether the preview is off or on, an open aperture
with the preview off says the final render uses the lens now while the viewport previews the blur only
with Depth-of-field preview and offers a one-click `Turn on preview` button that sets the same
per-leaf view state with no revision or undo, and an open aperture with the preview on shows no hint. The viewport omits an authored camera's own figure
only when that view actually looks through it, by id, never by a coincident eye; changing the
look-through camera rebuilds the frame so the figure appears or hides at once, a selected camera
joins the same selection halo as other selected objects, and a free render orbit follows the
document camera's projection and lens so a focus edit reaches the next render (U232, U235).

The camera card's *Camera presets* row is an ordinary dropdown list of a built-in table of camera
and phone lenses (`model::CAMERA_PRESETS`), with an optional search field inside the popup; each row
carries its sensor height, focal length, f-stop, default focus and frame size as rounded public
photographic facts. Applying one dispatches projection, lens and frame in one edit scope and one undo
entry, while the maker's own values stay editable and any mix that matches no row reads as *Custom*
— no preset id is stored in the document (U228, U232).

Beside the optical fields a camera carries an optional physical look profile (`model::CameraLook`,
schema 63). It is stored inline on the `CameraNode` and separated from projection, lens and frame:
a linear 3×3 colour matrix (CFA/body bias), a five-point monotone tone curve, a radial vignette
`{strength, radius, falloff}`, a lens transmission ratio `tau` in `(0, 1]` (T-stop is derived as
`f / sqrt(tau)` and never changes depth of field), deterministic grain `{luminance, chroma, size}`
and an optional provenance label. Absent or identity is the neutral picture, byte-for-byte the
render before looks existed. `camera.look.set` and `camera.look.clear` each write one revision and
one undo entry; hostile channels or a non-monotone curve are refused. The built-in profiles in
`model::LOOK_PRESETS` are generic clean-room looks (natural, warm print, cool clear, high contrast,
muted matte, monochrome), not manufacturer tables; applying one writes the values inline, so a
saved scene renders the same picture everywhere and no profile id is a lookup key. The camera
card draws one folded *Look* section with an off/generic combo, a `Current:` readout, a T-stop note
when transmission is below one and a final-render-only hint; the Render place Adjust tab shows the
active look read-only and Reset adjustments never clears it. The final render applies the look as
a camera-owned base layer before the user's Adjust trims (matrix and transmission in linear light,
tone curve after the filmic curve, vignette, then deterministic display-referred grain after
denoise); the realtime viewport stays linear and untouched (`ADR 0406`). The Render metadata
(version 3) records the effective look channels.

A viewport leaf also chooses what it shows: the editable scene, or a live render pane. The pane is
view state of the tab, keyed with its layout and leaf, keeps its own render place (camera, size,
samples, run, picture and save format) independent of the full Render place, starts with a camera
draft and settles after the drag, and shows the region frame and progress while the other leaves
keep editing the scene. The leaf content survives layout switches and switching back restores the
scene camera and controls untouched; rendering a pane moves no revision and writes no undo entry
(U219, ADR 0387).

A viewport leaf also chooses what it shows: the editable scene, or a live render pane. The pane is
view state of the tab, keyed with its layout and leaf, keeps its own render place (camera, size,
samples, run, picture and save format) independent of the full Render place, starts with a camera
draft and settles after the drag, and shows the region frame and progress while the other leaves
keep editing the scene. The leaf content survives layout switches and switching back restores the
scene camera and controls untouched; rendering a pane moves no revision and writes no undo entry
(U219, ADR 0387).

The viewport picture — what the viewport draws — is saved as one PNG from the File menu's *Save
viewport picture…* row and from `z3l viewport <scene> --out <path> [--size <w>x<h>]`: it is drawn
from the active authored camera when the document has one and fitted to the scene otherwise, at that
camera's frame size or 1920×1080 when the line names no size, and reading the scene for the picture
moves no revision, selection, history or dirty flag (U180).

### 2.3. Catalogue instances

A node may be an **instance** of a catalogue item: a hinge, a runner, a handle, a fastener, a facade
([Nomenclature catalogue](nomenclature.md) §9). The node stores the item's `ItemId`, its own
placement and pivot, its own properties and any machining a person added to it. The item's contents —
geometry, anchors, drilling objects and the fasteners nested inside them — are derived from the item's
part document and are not stored. An instance is one object for picking, for the selection and for the
gizmos; its internals cannot be renamed or deleted one by one.

`catalogue.insert` places one instance of a record in one undo entry: the node names the item, takes
the item's name and keeps the box the record was measured at as its placeholder, and nothing the item
owns is copied. `catalogue.detach` replaces the link with ordinary nodes in one undo entry: the
detached subtree keeps the geometry it had and stops following the item. An instance whose item or
part document is absent stays in the document, draws a placeholder of the item's recorded bounds and
reports a diagnostic (§5.4). The dependency graph a part document may form is acyclic; the rule and
its guards are in [Nomenclature catalogue](nomenclature.md) §9.2.

## 3. What the scene file does not store

- the catalogue of nomenclature and the part documents it carries: a node stores the item id, never the
  item's contents;
- meshes and other derived geometry; a constructive object stores its features, and the evaluated
  mesh is rebuilt on load;
- holes a hardware item causes: they are derived from drilling objects crossing the panel
  (see [Processing and rules](technology.md));
- colours, brushes and textures;
- diagnostics and "problem panel" states;
- viewport navigation, selection, hover, open containers, grid, shading, projection and the work
  plane — they belong to the session, not to the document
  ([ADR 0029](../decisions/0029-view-state-belongs-to-the-session.md));
- the undo and redo history;
- anything about an order: number, customer, version or status; the order program owns them
  ([Scene file](scene-file.md) §4);
- panel thickness as a derived value while the panel names a material: where it names none, its own number is
the board (D8), and the file stores that number either way.

## 4. Scene loading

1. Read the scene file.
2. Read the catalogue snapshot (see [Nomenclature catalogue](nomenclature.md) §13).
3. For each panel, read `material_id`. If it is `None`, the stored thickness is the board — the panel
   was authored by thickness and is not a problem; otherwise look the id up in the catalogue.
4. If the material is found: panel thickness = the material's nominal thickness; refresh `last_known_thickness`.
5. If a present id is not found: thickness = `last_known_thickness`; mark `MissingMaterial` and the panel as a problem panel.
6. For each banding, look up its edge-banding material.
7. If found: profile thickness and width = catalogue values; refresh the fallback.
8. If not found: use the last known profile; mark the panel as a problem panel.
9. Recompute the core and overall size using the formulas in [Panels and edge banding](panels.md).
10. Compute machining diagnostics against the new core; do not reject the file for a fit problem.
11. Rebuild the panel geometry and group.
12. Build the scene and UI diagnostics.
13. Resolve every instance through the catalogue: contents, anchors, drilling objects and the items
    nested in them. A cycle, the depth limit or the part budget is a diagnostic, not a load error.
14. Derive the holes of each panel from the resolved drilling objects and cache the result by
    `(panel revision, instance placements, catalogue revision)`.

Loading must not fail because a material is missing. A whole-file load error is acceptable only when the scene cannot be read or recovered.

## 5. Missing material

### 5.1. Panel material

A panel with no material id is **not** missing anything: it is a board the maker authored by its
thickness, and its card opens on the «Толщина» side where its name and number are edited (D8).

If a panel names a material id the catalogue does not hold:

- the panel is not deleted or reset;
- `last_known_thickness` is used;
- the panel is drawn in a neutral colour;
- `MissingMaterial(id)` is reported;
- the card shows `<no material id %d>` or a similar marker instead of the material;
- the panel status shows a warning;
- on the next load, if the material is present again, the panel recovers and the warning disappears.

### 5.2. Edge-banding material

If an edge-banding material is missing:

- the last known banding profile is used;
- the panel is marked as a problem panel;
- if there is no fallback profile (for example, legacy data), the banding is not drawn and the panel remains a problem panel.

### 5.3. What not to do

- Do not replace a missing material with a similar one.
- Do not search for a replacement by name.
- Do not delete the panel or the banding.
- Do not crash and do not lose user data.

### 5.4. An instance whose item or part document is absent

If an instance's item is absent from the catalogue, its part document is missing, or the file's hash
no longer matches the recorded one:

- the node stays in the document with its placement, pivot and properties;
- the last resolved bounds are drawn as a placeholder, so the object is visible in the right place;
- `MissingItem(item)`, `MissingPart { item, path }` or `PartChanged { item }` is reported;
- a changed hash is a notice for a person to re-link the item, never an automatic acceptance of the
  new version, because a moved cup bore changes the holes the shop drills;
- nothing is written back: the placeholder is derived, and the document keeps the id.

## 6. Material changes

- Changing a panel material through a command changes `material_id`; thickness, geometry and banding are recomputed.
- `panel.material.set` rejects an unknown material id or a non-positive resulting core. If the new thickness makes machining invalid, the command is accepted, data is not deleted, and the panel becomes a problem panel with a warning.
- Changing an edge-banding material changes the profile and may change the core/overall size when the banding is included in the size. The nominal panel length and width are preserved. `panel.edge_banding.set` follows the same rule as a material change: unknown ids and a non-positive core are errors; machining that no longer fits is a diagnostic.
- `panel.resize` is stricter: it rejects a change that would leave existing machining outside the new core.
- Changing properties in the catalogue under the same id is applied on the next scene load or when a
  new catalogue revision arrives.
- A new catalogue revision is applied to a loaded scene without a restart: the snapshot is swapped at
  a frame boundary, derived data — thickness, the render material it names, resolved instances, holes,
  diagnostics — is recomputed and the undo history is untouched
  ([Nomenclature catalogue](nomenclature.md) §13).

## 7. Diagnostics

Diagnostics are computed during loading/rebuild and are not stored as data:

- `MissingMaterial(id)`: the assigned id is absent from the catalogue;
- `MissingBandingMaterial { edge, material }`;
- `MissingBandingProfile { edge }`: legacy data has no usable fallback;
- `NonPositiveCore`;
- `InvalidOutline`: the outline or its edge banding does not form a valid contour ring;
- `MachiningOutsideCore`;
- `BlindDepthNotLessThanThickness`;
- `MissingItem(item)`, `MissingPart { item, path }`, `PartChanged { item }` — an instance that cannot
  be resolved (§5.4);
- `CyclicPartReference(chain)`, `PartDepthExceeded(item)`, `PartBudgetExceeded(item)` — a part document
  graph the resolve path refuses ([Nomenclature catalogue](nomenclature.md) §9.2);
- a hole that cannot be derived — a drilling object tangent to a face, grazing it, or larger than the
  panel ([Processing and rules](technology.md) §3).

A panel with an issue stays in the document, is drawn where possible and shows a warning in the card. A diagnostic does not change the document and does not enter the file.

The document itself validates identity, nominal dimensions, finite values, unique banding edges and fallback dimensions. Core positivity and machining fit are diagnostics, not load errors: a catalogue change must not make a saved scene unreadable.

## 8. Schema and migrations

**Before `1.0` the document has no past**
([0096](../decisions/0096-before-the-first-release-the-format-has-no-past.md)). The current layout is
the only one this build reads: any other `schema` number is one readable error naming both numbers.
A schema change bumps the number and deletes the old loader in the same commit — no migration pass,
no alias for a previous field name, no older golden file. The first release flips the rule; a
recorded decision restores compatibility for released users only.

- A field that is optional in the *current* layout uses `#[serde(default)]`. A default that exists
  only so a previous layout can load is a defect; the tree has none left.
- The loader converts nothing. A field an earlier layout stored — the panel `size`, a container
  `assembly` or `group` tag, a `pivot` named `pivot_local`, a tagged `cutout` record, a contour
  `points` list — is an unknown field and a readable error.
- Unknown required fields or unknown enum variants are a readable error, never a silent
  interpretation.
- The version-by-version history of pre-release schemas is not kept in this document; `git log` and
  the decisions hold it.
- On save, fallback values are refreshed from the catalogue when the material is found.

## 9. Commands and undo

- Every document change goes through an `engine` command.
- A successful command is one undo entry; a failed command leaves the document unchanged.
- The undo snapshot is the document without catalogue, meshes, colours or diagnostics.
- The catalogue is immutable for the duration of a session. v1 has no hot reload: re-reading it builds a new session and clears the old undo history.

## 10. Tests

At minimum:

- the catalogue never appears in a serialised scene;
- a legacy file without a material loads as a board authored by its thickness, without a warning;
- missing panel material: old thickness, neutral colour, `<no material id %d>`, panel not lost;
- `MissingMaterial(id)` is reported and a panel with no id is not;
- restoring the material clears the problem;
- missing edge-banding material: fallback profile or no banding, panel remains a problem panel;
- changing material thickness on load changes panel thickness;
- changing panel or banding material rebuilds geometry;
- a material change that invalidates machining keeps the data and reports a diagnostic;
- a resize that invalidates machining is rejected without changing the document;
- undo/redo does not depend on the catalogue;
- loading the scene twice produces the same dimensions and diagnostics.

## 11. Open questions

1. Whether the scene file ever needs a compressed form; the container and its JSON envelope are
   described in [Scene file](scene-file.md), and meshes already travel as assets beside the
   document.
2. How to synchronise the scene with a real database when the mock file is replaced by one.
3. Whether the scene should store a snapshot of the material name for the card when the catalogue is unavailable.

### 7.1. Interference findings and non-blocking command warnings

The geometric interference pass measures the scene's panels, geometry bodies, resolved hardware
instances and fastener model copies through the existing contact/shape port (no second collision
engine, ADR 0410). A touch at or below the document's micrometre is contact and silent; a tool-marked
body passes through; a hardware body inside a panel is permitted only where a declared cutout, groove,
milling, derived bore or contact-cutline cutout removes that volume. A pair's finding carries the
document ids, object descriptors (`id`, `name`, `class`, `kind`) and a world location (`min_mm`,
`max_mm`, `center_mm`, `depth_mm`, `normal`, capped `points_mm` and `approximate` when a coarse box
fallback answered). `hardware_inside_panel` and `hardware_overlap` join `body_overlap`.

Manual edits (`node.placement.set`/`set_many`, `panel.resize`, `panel.create`, `catalogue.insert` and
instance moves) do not refuse an overlap: they land once and report the overlap as a non-blocking
Warning in the command outcome, batch report and MCP answer, with `effect: landed`, `failed: false`
and one undo entry. Structural validation, class gates and impossible geometry still refuse. The
visible **Check scene** action runs the same scene-wide pass, opens the Findings list and highlights
the first finding's nodes; it writes nothing. `inspect` returns one `findings` list ordered by
severity and code, warnings included once and never mirrored in a second array (X174). Adjacent
coplanar horizontal parts at one height and one opening form one shelf run, and drawer fronts are
measured by their own bay rather than the whole product opening. Exact shared volume, installation
kinematics and assembly-sequence checks are out of scope.
