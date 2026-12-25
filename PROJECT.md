# PROJECT.md — Z3L

## Vision

Z3L is a native, free, source-available 3D editor for parametric cabinet furniture. The user describes a product the way a furniture maker thinks about it — overall dimensions, panels, materials, edge banding and hardware — and the program builds an accurate 3D model that later becomes drawings, cutting lists and CNC programs. It is built for the craft, not for the cloud: a fast Rust binary with `wgpu` graphics and `egui` UI, with interaction quality close to Blender, and no web technologies anywhere in the product.

## Philosophy

The program believes one thing about furniture — that it is a countable product and not a picture —
and follows three laws: `Local` (every part is measured from its own zero, exactly), `Literal` (the
document is the only truth, and it is plain data) and `Lasting` (nothing is lost, and the tool outlives
the program). The product is named **Z3L**: a zero and three laws. The full statement, the laws'
evidence in the code and the readings of the name are in [`docs/philosophy.md`](docs/philosophy.md).

## Scope

**In scope, in order of arrival:**

1. A document model for cabinet furniture: model space and placements, containers and components, panels, machined features, edge banding, materials, hardware, typed properties and the semantic class of every object.
2. Geometry objects beside the furniture parts: a mesh edited directly, a parametric primitive edited by its parameters, or a solid grown from a flat contour through a saved feature history and collapsed to a mesh when the user is done with it.
3. Classification and queries: every object carries a semantic class and typed properties, so parts lists, reports and CNC rules are derived by query. Parametric construction arrives later as user scripts, not built-in product builders.
4. 3D viewport: camera views, orbit/pan/zoom, shading, selection and picking, a floor grid, dimensions.
5. Camera and light objects, and a versioned scene file that saves the whole scene. Orders and their versions stay with the order program, never in the file.
6. Editing: create and edit panels, assemblies, materials and hardware through commands, with undo/redo.
7. Output: cutting lists per material and sheet, panel drawings, and eventually CNC programs.
8. Assistance: an optional built-in assistant, Faber, that reads the project, dispatches the same
   commands a person uses, and can run headless jobs over existing orders.

**Not in scope:** web or browser builds, cloud storage, collaboration, real-time rendering for presentation, free-form organic modelling, and import of third-party CAD formats at this stage.

## Key data model

The model is intentionally described at the level of vocabulary and responsibilities. Exact fields, coordinate conventions and invariants are designed in M1 — see "Open model questions" below. Do not infer a schema from these descriptions.

### Document (`Project`)

The root of a saved scene: the node tree, material references and their fallbacks, the property and furniture-type data, the camera and light objects, document-level settings (default units, grain conventions) and a schema version. Serialized with `serde`; must keep older files loading. The first M1 skeleton stores the schema version, revision, next id and root container; catalogues and settings follow. The document is one section of the scene file; the envelope around it is described under "Scene file" below.

### `Id` and `Revision`

Stable identifiers (`Id`) let hardware, commands and the undo stack refer to a panel or a container without holding a pointer. A monotonically increasing `Revision` marks every document change; caches (meshes, picking structures, derived parts) are keyed by it. Both are technical plumbing, not user-visible entities. In v1 an `Id` is a non-zero `u64` serialized as a number, and a `Revision` is a `u64` starting at zero. Panel vertices and edges use stable ids of the same kind; their visible numbers are labels, not keys.

### `Container`, `Properties` and the class

The tree has one container kind beside the panel. A **container** is a named, placed node with
children and typed properties: a cabinet, a hinge of three parts, a facade holding a panel and its
hardware, an ordinary temporary group. The project root is a container and defines the world frame.
In v1 every tree node is unique and owns its children; shared definitions and instances are
deferred.

A container is a **component** (the older word, "assembly") when it carries a non-zero `class`, a
`prototype.id`, or an explicit `component = true`. `node.ungroup` refuses a component;
`node.component.convert_to_group` clears the marker so the container can be flattened like any other
group. Component identity is a property, not a node kind ([ADR 0034](docs/decisions/0034-nodes-carry-typed-properties.md)).

Every node — panel or container — carries a **property bag**: an ordered map from a dotted key to a
typed value (`Bool`, `Integer`, `Length`, `Angle`, `Text`, `Choice`, `Reference`, `Class`,
`Structured` JSON). Reset fields such as name, placement, pivot, panel size and material stay typed
fields and are not duplicated there. System keys (`component`, `class`, `prototype.id`,
`prototype.version`, `prototype.parameters`) are written only through validated commands; user keys
live in their own namespaces. Unknown user properties survive a load.

A **class** is the semantic identity of an object: a six-digit code `GG.TT.VV` stored in the reserved
property key `class` (ADR 0094 renamed it from `furntype`), with `000000` meaning unclassified. `GG`
is the function family, `TT` the thing inside it and `VV` a variant, **only when a rule differs**.
The code identifies and the **traits** decide: supply, measure, nesting, extent,
operations, host, level, opening, mount and fill are what a command, a report and a CNC rule read,
never a number. The registry's rows live in [`docs/domain/classes.md`](docs/domain/classes.md), with
the trait semantics and the rules that keep the table alive; the previous registry in
[`furntypes.md`](docs/domain/furntypes.md) is kept only as history. See
[ADR 0094](docs/decisions/0094-a-class-registry-gives-the-machine-its-semantics.md) and
[0217](docs/decisions/0217-supply-names-four-sources.md). Material, finish, dimensions and price are
separate properties, never encoded in the code.

### `Geometry` object

A named, placed node with free-form geometry, beside the panels and containers. It holds exactly one
payload: a **baked mesh** (positions and polygon faces, edited directly, undo is its only history) or a
**feature history** (an ordered list beginning with an extrusion of the body's own closed path; the
mesh is derived and never saved). A constructive object rebuilds from its path and is not editable as
a mesh until `object.collapse` bakes it, which is one undoable command and cannot be reversed after
undo expires. Extruding a drawing turns that node into the body in place instead of copying it.
Features reference their inputs, never a derived face: fillet and chamfer on a generated face wait for
a persistent-naming design. A panel is not a geometry object; panel rules are manufacturing rules.
See [`docs/domain/geometry.md`](docs/domain/geometry.md),
[ADR 0037](docs/decisions/0037-a-geometry-object-is-a-mesh-or-a-feature-history.md) and
[ADR 0040](docs/decisions/0040-a-constructive-contour-is-a-ring-of-segments.md).

### `Placement`

A rigid transform relative to the parent frame: translation and rotation. Scale and shear are not part of a placement. Placements compose down the node tree to produce world transforms. The document stores placements and the camera and light objects; it never stores a viewport or its navigation. In v1 the rotation is a unit quaternion; non-finite or non-unit values are rejected on load instead of being normalised silently. The inspector presents that quaternion as intrinsic XYZ Euler angles in degrees, while the rotate gizmo writes the quaternion directly. See [ADR 0024](docs/decisions/0024-rotation-is-a-quaternion-shown-as-xyz-euler-angles.md).

### Commands

Every document change is a command in `engine` with a stable id and typed parameters. `panel.create` takes the parent container id, a name, a `PanelNominalSize`, a `MaterialId` from the session catalogue and a `Placement`; it resolves the material thickness, allocates the panel id, bumps the revision once and returns the created id. `panel.rename` takes a panel id and a non-blank name and bumps the revision once. `panel.resize` takes a panel id and a new `PanelNominalSize` and bumps the revision once. `panel.material.set` takes a panel and a catalogue material and updates the material with its nominal thickness as the fallback. `panel.edge_banding.set` takes a panel, an edge, a catalogue banding material and the included-in-size flag; replacing an edge moves it to the end of the application order. `panel.edge_banding.clear` removes the banding on an edge. `cutout.create` takes a panel id, a rectangular `CutoutShape`, a `CutoutDepth` and an entry face, allocates the cutout id and bumps the revision once. The scene-tree commands operate on panels and containers: `assembly.create` adds an empty container marked as a component under a parent, `product.create` adds a product — an ordinary container whose class has `level = Product` and which stores an authored `Envelope` of three sides, assigned the general-product placeholder when the caller names no class — and `product.envelope.set` edits that box, never a child size ([ADR 0097](docs/decisions/0097-a-product-is-a-container-with-an-authored-envelope.md)), `node.rename` renames any node including the root, `node.delete` removes a subtree, `node.duplicate` deep-copies one with fresh ids, `node.group` wraps two or more sibling nodes in a new group container, `node.ungroup` flattens a non-component container back into its parent, `node.component.convert_to_group` clears the component marker, the prototype keys and a product's class and envelope and then flattens the container, and `node.placement.set` moves a node relative to its parent. `node.property.set`, `node.property.clear` and their batch form edit typed properties as one revision each; setting `class` or `prototype.id` marks a container as a component. `node.placement.set_many` places a batch of nodes as one change: the selection's top-most nodes each get a placement, the revision bumps once and the whole drag is one undo entry ([ADR 0033](docs/decisions/0033-a-multi-selection-is-placed-by-one-command.md)). Geometry objects have their own commands: `object.primitive.create` takes a parent, a name, a validated primitive and a placement and returns the created id, `object.primitive.replace` takes an object and a validated primitive and stores the new parameters in one revision ([ADR 0054](docs/decisions/0054-a-primitive-keeps-the-parameters-that-built-it.md)), and `mesh.vertices.move` takes an object and a batch of (vertex index, local position) pairs, validates every index before changing anything and moves the batch as one revision; a face move is the same command over the face's vertices. A panel is an atomic leaf: it is never split by grouping and never ungrouped. A component is not flattened by `node.ungroup`; `node.component.convert_to_group` clears the marker and prototype keys and flattens it, so the two operations stay explicit. Grouping keeps order and world transforms; the root container is immutable for delete, placement, grouping and ungrouping. The UI dispatches commands by id; `Session` snapshots the document before a command and keeps one undo entry per successful change. Undo and redo restore content but advance the revision and keep the id allocator, so caches stay keyed to a monotonic counter and ids are never reused.

### `Panel`

One flat part: nominal length and width, the material it is cut from, its grain direction, four signed end trims — «подрезка торца», positive cutting an end in and negative letting the board out past its size — the placement that puts it in its parent container, edge banding on each of its edges, and the list of machined features on it. Panels are the atoms of cutting lists, drawings and CNC output, so they carry their own manufacturing data. The document stores the nominal size, the material id with a fallback thickness, the trims, the banding with fallback profiles and the placement; the board the shop cuts is the nominal size with the trims applied, and core, overall size and effective thickness are resolved from that board, the material and the banding ([ADR 0240](docs/decisions/0240-a-lap-is-the-boards-own-number.md)). Grain and hardware-generated holes follow.

The panel's local frame has its origin at the **minimum corner of the nominal rectangle** (`z = 0`), `+X` along the **length**, `+Y` along the **width**, and `+Z` along the **thickness**; the panel occupies `z` from `0` to its thickness. Included bottom and left banding move the core inward, while the nominal corner stays the placement anchor. This convention is fixed for the geometry kernel and the panel features.

Panel dimensions are positive. The v1 validator accepts a length and width up to 10,000 mm and a thickness up to 1,000 mm; zero, negative and larger values are errors, not warnings.

The two large faces are **A** (at `z = thickness`) and **B** (at `z = 0`); `+Z` points from B to A. Viewed from A, outline vertices are numbered **1..n counter-clockwise**, starting at the nominal zero: for a rectangle, corner 1 is `(0, 0)`, 2 is `(nominal length, 0)`, 3 is `(nominal length, nominal width)`, 4 is `(0, nominal width)`. Edge `i` runs from corner `i` to corner `i+1`, wrapping at `n`; for a rectangle, edge 1 is the bottom, 2 the right, 3 the top, 4 the left. Edge and vertex ids are stable and never reused; their numbers are human labels. The labels are local to the panel and do not depend on world orientation or on how the panel is used.

### `Machining` (inside `Panel`)

A manufacturing feature on a panel: a drilled hole (diameter, depth, entry face), a groove/dado, a cutout, a rebate or an angled end cut. Features are owned by the panel they belong to and addressed from outside as `(panel_id, machining_id)`. All machining is stored in **core-local coordinates relative to the core zero**, whether it belongs to the panel or is generated by hardware. The core origin is derived from included banding, so machining does not move when an included band changes. A panel can own cutouts directly, including blind cutouts that name their entry face A or B; holes required by hardware are generated by that hardware and are a separate source, not authored as panel-owned cutouts. The first cutout is a rectangle in core-local XY with a through or blind depth; cutouts must stay inside the core outline and must not overlap. Resizing a panel changes its dimensions but does not move or scale existing machining; a feature outside the new outline or a blind cutout deeper than the new thickness is a validation error. Hardware that needs an edge-relative position recomputes its holes in core-local coordinates.

### `EdgeBanding` (inside `Panel`)

The banding applied to one segment of the panel contour: material, thickness, inclusion in size, and width. The segment is referenced by its stable id: one of the four nominal edges or a chamfer/radius corner segment. Segments are banded in an application order, and a later band is cut against the earlier one's outer face on straight and arc joints (`docs/decisions/0014-banding-belongs-to-segments.md`, 0015, 0016); edge-banding milling remains later work.

### `Hardware`

A physical fitting: hinge, drawer runner, connector, shelf pin, handle, and so on. It has a type, a placement tied to one or more panels (a face and a position, or a reference to a machined feature such as a hole), and a quantity/orientation. Hardware must be able to generate the machining it requires, without duplicating hole definitions by hand.

### Queries and reports

Every object can be selected by structural kind, a class subtree and property predicates. The same query layer feeds the scene-tree filter, selection, reports and, later, CNC rules; a report is a saved query plus a column set and grouping, so a report and a machining program cannot disagree about which panels are shelves. Product dimensions (overall width, shelf pitch, door gap) are typed properties, not a separate dimension object: a prototype script reads them, and the panel sizes it derives stay materialized geometry in the document.

### `Material`

A record of the workshop's directory: kind (chipboard, MDF, solid wood, plywood, HPL), nominal
thickness, sheet size, decor/colour and grain availability. Panels reference it by a stable id;
changing a record's thickness must not rewrite the panel's nominal size. The record is one item of the
[nomenclature directory](docs/domain/nomenclature.md) — a package of items, kinds, properties,
families and part documents, edited in its own application and read by the editor as an immutable
snapshot ([ADR 0148](docs/decisions/0148-a-nomenclature-directory-is-a-set-of-packages.md)). The
`MaterialId` type and the two typed tables are the temporary shape that change deletes.

### Nomenclature, parts and instances

A workshop works from a directory of nomenclature: piece materials, assemblies, hardware, tools,
finishes, suppliers' tables and its own standards. It arrives in packages that are connected,
disconnected, exported and imported as units, and the editor picks up a new revision without a restart.
An item may carry a **part document** — a scene file under a narrow contract that holds its geometry,
anchors, drilling objects and nested fasteners — and the scene holds an **instance** of the item, not a
copy: the placement is document data, the contents are derived ([ADR 0149](docs/decisions/0149-a-catalogue-part-is-a-document-instantiated-in-the-scene.md)).
Holes are derived from the objects that cause them and are never a panel parameter
([ADR 0150](docs/decisions/0150-machining-is-derived-and-rules-are-tables.md)).

### Scene file

A saved scene is one container file with the extension `.z3l`: a header and an entry table in front
of a JSON envelope and the baked meshes the document owns. The envelope holds `format`
(`furniture.scene`), `format_version` for the framing and one `document` payload that carries its own
`schema`; a mesh is an asset named by the digest of its own bytes, so a scene keeps its bodies when it
is copied and two nodes that share a mesh store it once. The envelope owns the versions, protects
unknown top-level sections and lets the document layout change without touching the framing. The file
holds the scene — objects, camera and light objects, the active camera, settings — and never the
directory of nomenclature or the part documents it carries, derived meshes and holes, diagnostics,
undo history, selection, viewport state or any order data. Saving is atomic: a temporary file replaces
the target only after it is complete. See
[`docs/domain/scene-file.md`](docs/domain/scene-file.md).

## Domain specifications

Detailed, normative descriptions live in `docs/domain/`:

- [`panels.md`](docs/domain/panels.md) — the panel as an atomic group, local frame, nominal/core/overall sizes, edge banding, order and corners.
- [`nomenclature.md`](docs/domain/nomenclature.md) — the workshop's directory: items, kinds, properties, families, packages, part documents, prices, revision.
- [`technology.md`](docs/domain/technology.md) — machining, tools, placement rules and the holes hardware derives.
- [`materials.md`](docs/domain/materials.md) — pointer; the catalogue specification moved to `nomenclature.md`.
- [`document.md`](docs/domain/document.md) — the document, its nodes, loading, fallbacks, diagnostics, schema and migrations.
- [`geometry.md`](docs/domain/geometry.md) — objects with a baked mesh, parametric primitive or a feature history, evaluation and collapse.
- [`scene-file.md`](docs/domain/scene-file.md) — the envelope, its versions, what it stores and how it is written.
- [`furntypes.md`](docs/domain/furntypes.md) — the previous numeric furniture-type registry; superseded by `classes.md` (ADR 0094).
- [`classes.md`](docs/domain/classes.md) — the semantic class registry: six-digit identity, the trait set that carries behaviour, the approved rows of the registry and the rules that keep it alive.
- [`order-export.md`](docs/domain/order-export.md) — the order package: the published, one-way snapshot other programs read for reports, drawings, cutting lists and CNC.
- [`products.md`](docs/domain/products.md) — the product as the unit of work: the authored envelope, open and closed, the workspace rules and the match to a void.

The shop's own numbers — board thickness, plinth height, gaps, back sheet, rail height — are settings,
not document data: the build's defaults come from the workshop standards the build reads, and a
workshop's own values are the person's, kept in the application settings. They never enter a scene
file, a package or a project.

## Architectural principles

- **Data is separate from rendering.** `model` is serializable data; meshes and scene descriptions are derived in `mesh` and `scene`; only `render` touches `wgpu`. No GPU type ever appears in the document.
- **Space is data; views are state.** The document stores placements, the node tree, and the camera and light objects the user adds. Viewport navigation, grids, shading, selection and per-node open state are session or UI state.
- **The kernel is behind a port.** `model` and `param` use `kernel` types and traits; only `kernel-truck` knows the third-party B-rep engine.
- **Pure Rust dependencies.** No dependency may compile or vendor C/C++/Objective-C sources. Platform bindings that load an OS-provided library through Rust FFI are allowed; they must not add native build steps. `cargo xtask layers` checks the dependency graph for known C-vendoring crates.
- **Commands change data.** Every document mutation is a command in `engine` with a stable id and a `Result`; the UI dispatches commands and never writes to the model directly. This is what makes undo/redo, tests and future automation possible.
- **Derive, don't store.** Meshes, parts lists, bounds and caches are computed from the document and invalidated by `Revision`.
- **Units are explicit.** All physical sizes are `Length` in integer micrometres (`units`). Floating-point millimetres exist only at the geometry/rendering boundary (`geom`, `kernel`, `render`).
- **Stable ids, no pointers.** Cross-references use `Id`, so serialization, undo and clipboard operations stay sound.
- **Errors, not panics.** Every public operation returns a typed error; malformed input is reported to the user, never fatal.
- **Layers are enforced.** A crate may depend only on lower layers; `cargo xtask layers` checks the map below.

## Model space, placements and views

Z3L separates the model from the way it is viewed.

### Model space

- Right-handed, Z-up, millimetres for display; persisted lengths are `Length`.
- World origin at the floor (`z = 0`).
- Every container and part has a local frame. A `Placement` is a rigid transform (translation and rotation; no scale or shear) relative to the parent frame.
- A node's world transform is the composition of placements from the root.
- Imported assets are normalised on import: Z-up, scale baked, origin at the mounting point. Placements stay rigid.
- A node's **origin** is the start of its local frame and is implicit in `Placement::translation`; the content's anchor becomes that origin once, at creation, and the rotation is kept ([ADR 0082](docs/decisions/0082-the-local-zero-is-the-creation-anchor.md), [ADR 0088](docs/decisions/0088-origin-and-pivot-are-different-points.md)). An open chain anchors at its first point, a closed ring at its bounds centre, a panel at its base corner ([ADR 0083](docs/decisions/0083-a-panel-is-anchored-at-its-base-corner.md)), a primitive at its own origin and a group at the centre of its children's union. The separate **pivot** is `pivot_local`, an exact offset from the origin; it starts at zero and only `node.pivot.set`/`node.pivot.center` author it. `node.origin.rebase` re-anchors an origin while keeping the world vertices and `pivot_world`; a panel's pivot is derived and always zero.
- A panel's local frame is fixed: origin at the base corner of its outline (`z = 0`), the minimum corner of the nominal rectangle for a rectangle panel, `+X` length, `+Y` width, `+Z` thickness; the panel occupies `z` from `0` to its thickness. Faces are A (`z = thickness`) and B (`z = 0`); vertices run 1..n counter-clockwise from the nominal zero and edge `i` joins vertex `i` to `i+1`. Included bottom and left banding move the core inward; machining is stored in panel-local coordinates.
- A panel stands in one of three stances, each the flat frame **turned**, never mirrored: the shelf (the flat frame), the post (the shelf turned `−90°` about `+Y`) and the wall (the post turned `−90°` about `+Z`). Vertex 1 stays the origin and a corner of the bottom face in every stance, so a placement's translation is the base corner of the board; the numbering still runs counter-clockwise seen from face A ([ADR 0105](docs/decisions/0105-a-panel-stance-is-the-flat-frame-turned.md), [Panels](docs/domain/panels.md)).

### Views

- The document stores placements (each node's origin), each node's `pivot_local` offset, camera and light objects, and the active camera. A scene may have none of the latter.
- Viewport navigation, projection, grid, shading, selection, hover and open containers are session state; they are never document data. The built-in camera and key light are defaults, not objects. See [ADR 0029](docs/decisions/0029-view-state-belongs-to-the-session.md) and [ADR 0036](docs/decisions/0036-cameras-and-lights-are-scene-objects.md).
- A viewport is a UI adapter: it turns input into camera moves or commands and draws a scene; its camera is session view state. Several viewports may show the same document.
- Picking ray-casts the scene's world-space triangles and maps a screen position to a document `Id` (object, face, later edge); the session stores the resulting selection. See [ADR 0018](docs/decisions/0018-picking-ray-casts-the-scene.md) and [ADR 0029](docs/decisions/0029-view-state-belongs-to-the-session.md).
- The floor grid has X, Y and a short Z axis at the origin, and a corner orientation widget shows the six world directions. Clicking one snaps the camera to look from that side; clicking the current side flips to the opposite. Both are view state. See [ADR 0019](docs/decisions/0019-standard-views-from-a-corner-widget.md).
- Manipulation (move/rotate, gizmos, snapping) is a command; the UI never writes a placement directly. The viewport gizmos preview a moved frame during a drag and dispatch one `node.placement.set_many` on release, so a drag of the whole selection is one undo entry. Only the top-most selected nodes move, and a shared turn uses the primary node's stored pivot ([ADR 0033](docs/decisions/0033-a-multi-selection-is-placed-by-one-command.md)). The translate gizmo moves along a world axis; the rotate gizmo uses world-aligned X/Y/Z rings and turns the selection about one of those world axes. Both gizmos use one stored `pivot_local` offset from the node's origin: a panel keeps it at zero (its base corner is the origin), a container starts at zero, a group puts the centre of its children's union into the translation, and the root is always zero. `node.pivot.set` and `node.pivot.center` move it explicitly; geometry edits do not, and `node.origin.rebase` carries it so `pivot_world` stays fixed. Only pure view state selects the active mode. See [ADR 0020](docs/decisions/0020-the-translate-gizmo-previews-and-commits-one-placement.md), [ADR 0024](docs/decisions/0024-rotation-is-a-quaternion-shown-as-xyz-euler-angles.md), [ADR 0026](docs/decisions/0026-the-manipulation-pivot-is-stored-node-data.md) and [ADR 0027](docs/decisions/0027-the-rotate-gizmo-uses-world-aligned-rings.md).
- Drawing views (projections, sections, details) are output, not interactive viewports, and arrive with the output milestone.

## Assistant (Faber)

Z3L ships an assistant named **Faber** that follows the project in real time. It is disabled by
default because it needs a language-model connection; without one the editor behaves exactly as
before. A person talks to it in a chat panel of the window, and a client outside the window — a
desktop assistant, a script, an agent process — reaches the same tools over MCP (ADR 0185).

- Faber acts as a person does: every action is a command, a query or a session view operation,
  dispatched by the same ids the UI uses. It has no private mutation path (ADR 0028). The tool list is
  a projection of `CommandRegistry::specs()`, never a second registry, and a tool that is unavailable
  says why (ADR 0185). A call that builds a part names the product it works in — `product` on the run
  and on the batch — and naming it opens the product without an undo entry, because a part is born
  only inside the open product (ADR 0098, ADR 0212).
- It runs with a window, where the user watches it work, and headless, where it processes jobs
  without a viewport. The core is deterministic and model-agnostic; the language model is an injected
  adapter that may be local or remote, reached through one OpenAI-compatible client whose endpoint and
  model are settings, never types (ADR 0189). There is no network service: `z3l mcp serve` speaks over
  stdio and binds nothing, and a local control channel — loopback, a token minted per run, a switch in
  the settings — is how an agent attaches to a running window (ADR 0188). The channel publishes its
  port and token in the settings folder, a connection presents the token first, and `ui_inspect`
  reports the window it attached to; `z3l mcp serve --attach` serves the same channel from a process
  with no window (ADR 0207).
- A chat turn is one undo entry named after the message, the first enable is read-only, and a plan is
  the `dry_run` result shown as a checklist — so what a person approves is what ran (ADR 0187). The
  agent works in `plan` or `build`, and only a person switches between them (ADR 0190).
- The code finds a workshop's mistakes and the model explains them: an envelope breach, two bodies
  through each other, a shelf that does not fit its opening, a rail in the wrong place, an unbanded
  visible edge, a front with the wrong gap and a part longer than the sheet, each read from the
  profile's own numbers (ADR 0191).
- The core does not receive pixels. It reads the scene as data: the node tree, panels, materials,
  placements, machining, diagnostics and derived measures. A vision channel is a separate, optional
  decision.
- Conversations, keys and the audit trail are not document data. Keys live in the OS keyring or a
  restricted configuration file; the audit trail is a sidecar.
- "Build a hinged wardrobe 600 × 2200 × 500" is one user prototype script with named parameters,
  not a prompt. The script builds panels and placements through commands, and the document keeps the
  materialized geometry, the furniture type, the prototype reference and its parameter record; the
  model only chooses the prototype and fills the parameters, and never does the arithmetic (ADR 0192).
  The catalogue available to the model is generated from the prototype registry (ADR 0034).
- The nomenclature directory and the order registry are separate programs with their own storage and
  APIs (ADR 0148). Faber uses the same API as their interfaces, never the database. An order is the project
  file, its records and the files produced for it; every version is a numbered folder holding the
  complete file set, and only one is sent to production (ADR 0032). External side effects such as
  ordering materials require a person's confirmation (ADR 0031).
- View state — selection, open containers and viewport navigation — belongs to the session, so every
  client shares the user's context (ADR 0029). Cameras and lights the user adds are scene objects
  (ADR 0036).

Open questions: what API the material and order programs expose locally and whether they ship with
Z3L; whether reference retrieval (catalogues, norms, past
jobs) is needed and in what form; voice input and output.

The assistant adds `mcp` at layer 7, beside `ui`: the projection of the command registry into tools,
the MCP server and client, the `ChatBackend` port and the model transport, as the only crate allowed
to depend on `rmcp`, `tokio` and `cap-std` (ADR 0186). The chat panel is a shell surface in `app`. No
layer is renumbered. The crate, its row in the crate map, the layer table in `xtask` and `AGENTS.md`
§3 change in the one commit that creates it.

## Crate map

| Layer | Crate | Responsibility | Depends on |
|---|---|---|---|
| L0 | `text` | The interface's words: `Lang::{En, Ru}`, one `Message` per user-facing string, its `[&str; Lang::COUNT]` table, and counted messages that pick the Russian one/few/many form | — |
| L0 | `units` | `Length` in micrometres and `Degrees` in millidegrees, thickness helpers, parsing and formatting in mm and degrees | serde |
| L0 | `geom` | `glam` re-exports, `Frame`, indexed `MeshData`; bounds, planes and the **contact port** (`Shape`, `Pose`, `Penetration`, `Contact`) a body is measured through | glam, serde, thiserror |
| L1 | `kernel` | Geometry kernel **port**: `Profile`, opaque `BodyId`, extrusion (linear sweep), booleans, tessellation, measures. No third-party kernel types | geom, thiserror |
| L1 | `model` | Document data: `Project`, `Container`, `Object`, `Geometry`, `Properties`, `ClassCode` and its registry, `Placement`, `Panel`, `Material`, `Hardware`, `Id`, `Revision`; invariants and typed errors | units, geom, text, serde |
| L2 | `catalog` | The nomenclature directory: the item envelope `NomenclatureItem`, the `Kind`/`Trait`/`Property`/`Family` registries a package carries, and the validated `Directory` snapshot its consumers query. No file I/O, no scene, no renderer | model, units, text, serde, thiserror |
| L2 | `materials` | The render's own material base, beside the catalogue: one record per surface — a base (colour, decor, roughness, metallic, ior, transmission, absorption) and at most one coat — the validated `Library` a frame is built from, the portable file it lives in and the folder of pictures beside it. A catalogue record names a material here by id; the crate knows no document, no scene and no renderer | units, serde, serde_json, thiserror, png |
| L2 | `kernel-truck` | Geometry kernel **adapter** implemented with `truck` (Apache-2.0). The only crate allowed to depend on `truck` | kernel, geom, truck-modeling, truck-shapeops, truck-meshalgo |
| L2 | `contact-parry` | Contact **adapter** implemented with `parry3d-f64` (Apache-2.0, pure Rust, double precision). The only crate allowed to depend on `parry`; it answers `geom`'s contact port with a body's own surface, in millimetres | geom, parry3d-f64 |
| L2 | `param` | Compiles document features into kernel operations: panel features, placements, panel machining | model, kernel, geom, units |
| L2 | `project` | Scene file envelope: format identity and version, read, atomic write, preserved unknown sections | model, serde, serde_json, thiserror |
| L3 | `export` | Order package writer: one manifest and twelve flat JSON Lines tables, with CSV copies and a single-file form, for programs we do not control | model, text, units, geom, serde, serde_json, thiserror |
| L3 | `import` | Model reader: an ASCII or binary STL and a binary glTF (`.glb`) baked into `model::Mesh`, with the file's units and up axis (millimetres for an STL, metres and Y-up for a glTF) normalised once, so an imported hinge is a mesh the document owns. No file I/O, no window, no kernel | model, units, geom, serde, serde_json, thiserror |
| L3 | `mesh` | Evaluation cache: `(Revision, PartId)` to solid and triangle mesh, and a panel to the holes its drilling objects cause; tessellation policy | model, param, kernel, geom, units, rayon, serde, serde_json |
| L4 | `scene` | Renderer-agnostic frame description: drawables, world transforms, materials, selection highlight, camera, lights, grid | model, mesh, geom |
| L5 | `render` | `wgpu` renderer: pipelines, buffers, depth, camera. No `egui`, no window creation | scene, geom, wgpu, bytemuck |
| L5 | `final` | The final render: one still image at print resolution from the camera the viewport shows — the BVH, the sampler, the tracer and the PNG. Borrows the shell's device, reads a frame and never the document | scene, geom, wgpu |
| L6 | `engine` | `Session`: document, catalogue, the render's material library, derived panel diagnostics, selection, view state (viewports/cameras), undo/redo, dirty state; command registry | model, param, mesh, units, catalog, materials, rayon |
| L7 | `ui` | `egui` panels and viewport widgets: scene tree, inspector, input, gizmos; dispatches commands | engine, model, scene, egui, egui_extras |
| L7 | `mcp` | The editor as a tool server: the projection of the command registry into a few coarse MCP tools, the scene as one picture, and the protocol over stdio. No brain, no file I/O, no `egui`, no device; the only crate allowed to depend on `rmcp` and `tokio` (ADR 0185, ADR 0186, ADR 0228) | engine, model, text, rmcp, tokio, schemars, serde, serde_json, thiserror |
| L8 | `app` | Composition root: `eframe` window, input, `egui` ↔ `wgpu` paint callback, constructs `TruckKernel`, reads the workshop's material library and evaluates the sample document | ui, engine, render, scene, model, param, mesh, materials, kernel, kernel-truck, geom, units, eframe |
| dev | `testkit` | Fixtures and helpers for tests; re-exports `millimetres`, `open_path` and `sample_project` from `model`'s `testing` feature, where they are defined once (ADR 0084) | model, units |
| tool | `xtask` | The host's rules only: layering, the C-vendoring check and the `ci` step list, registered into the plan tool's command table (`cargo xtask help`) | serde_json, state-contract |
| tool | `state-contract` | The plan tool: gate, status, report, writer, dashboard, ADR index and the command table a host imports; reusable, zero dependencies | — |

```text
app        composition root (window, input, egui <-> wgpu, TruckKernel)
└── ui                 egui panels, viewport, commands by id
    └── engine         session: selection, view state, undo/redo
        ├── mesh       evaluation cache: revision -> mesh
        ├── param      document features -> kernel calls
        ├── model      document data
        └── kernel     geometry port (no third-party types)
            └── geom   math primitives

kernel-truck (adapter) ── kernel + truck   (only place truck is allowed)
render (wgpu) ────────── scene (what to draw) ── mesh, geom, model
```

A crate may depend only on crates in lower layers. `kernel-truck` is the only crate that may depend on `truck` and `contact-parry` the only one that may depend on `parry3d-f64`; `model`, `param`, `engine` and `ui` see only the `kernel` and contact ports. `engine` never sees `wgpu` or `egui`; `ui` never writes to the document.

`truck-shapeops` is vendored in `vendor/truck-shapeops` with one Cargo.toml change: its `truck-meshalgo` dependency is narrowed to `analyzers` and `tessellation`, so the VTK I/O stack and its C compression backend are not part of Z3L. The Rust source has only a lint allowance; see `vendor/truck-shapeops/PATCH.md` and `ATTRIBUTION.md`.

## Milestones

| Milestone | Goal | Done when |
|---|---|---|
| M0 | Foundation | Workspace builds, documents exist, `cargo xtask layers` passes, no application logic |
| M1 | Model space and document skeleton | Z-up and floor origin, `Placement`, panel local frame (corner; X length, Y width, Z thickness), A/B faces and stable counter-clockwise corner/edge ids, node tree, `Id`, `Project`, serde round-trip, transform composition tests |
| M2 | Geometry kernel boundary | `kernel` port and `kernel-truck` adapter; extrusion (linear sweep), boolean, tessellation, measure, panic guard; spike "panel + groove + chamfer" with analytic volumes; curved sweeps arrive with panel machining |
| M3 | Viewport | `wgpu` window via the app shell: shaded primitives, orbit/pan/zoom, floor grid, resize handling; visual check |
| M4 | Panel geometry | Panel outline, thickness, rectangular through and blind cutouts with an entry face, holes generated by hardware, chamfers/roundovers, shaped-cutter sweeps and edge banding, with volume and tessellation tests |
| M5 | Editing | `egui` shell, command registry, undo/redo, scene tree with atomic panels, components and groups, create/place/select, closed-container viewport picking with an open mode, Blender-like axes and orientation widget, move/rotate, multi-node placement as one undo entry |
| M6 | Properties and classification | Every node carries typed properties; `Assembly`/`Group` become one container with a component marker; a numeric `FurnType` registry and prefix queries select objects by type; reports derive from queries |
| M7 | Objects and the scene file | Geometry objects with a baked mesh and with a feature history, mesh editing gated to the mesh payload, `object.collapse`, camera and light objects, and a versioned `.z3l` scene file with a migration and a golden file per schema |
| M8 | Hardware and joinery | Hardware catalogue, anchor points, generated holes, collision warnings |
| M9 | Output | Cutting lists per material and sheet, panel drawings, CNC export |
| M10 | Assistant | The chat panel holds a conversation in the window and a client outside it calls the same tools over MCP; Faber runs as a client of the command registry: disabled by default, read-only first, one undo step per turn, five named scenarios passing through a real MCP client without a network, and a headless job over a saved project |
| M11 | Final render | One command renders the view the viewport shows into an image at print size through our own GPU tracer: the frame's triangles from the kernel, the catalogue's decor at its real texel scale with the grain answer, its banding and hardware, diffuse, GGX metal and rough dielectric under next-event estimation with a low-discrepancy sampler, and a denoiser measured against a converged reference, with progress and a cancel (Y1–Y4) |

## Open model questions (M1)

These are deliberately unresolved. Do not pick an answer inside an unrelated task; design them together.

- **Named views.** Cameras are document objects (ADR 0036); whether named views return as bookmarks over them, or are dropped, is open.
- **Selection.** In v1, can the user select objects and faces only, or edges too? How are faces identified after a rebuild? Mesh element references are indices valid within one revision (ADR 0037).
- **Hardware anchoring.** A catalogue part carries its own anchors and drilling objects inside its part document, and the crossing with a panel derives the hole (ADR 0149, 0150). Whether a fitting that spans two panels — a hinge between a door and a side — is one instance placed once or two instances tied together is still open. Derived holes are computed in the panel's nominal frame.
- **Derived versus edited.** Which panels are produced by a prototype script, which are hand-placed, and what happens when a parameter changes under a hand-edited panel?
- **Reusable assemblies.** Settled for catalogue parts: the scene holds an instance and the contents are derived (ADR 0149). Whether a person's own assembly can be shared between projects the same way is still open.
- **Grain.** How is grain direction stored and how does it constrain rotation, cutting and edge banding?
- **Dimensions.** Product parameters are typed properties read by a user prototype script. Whether a property can be an expression of other properties is deferred with the script runtime.
- **Property schema.** The directory owns a typed property registry — a workshop's own property is a
  registry row, and its external key is the integration surface (ADR 0148). The remaining question is
  the document side: user properties in a scene are still a free-form bag, and how a prototype declares
  the properties it writes is open.
- **User scripts.** Product prototypes are scripts, not built-in builders. The sandbox, the language, the unit boundary and the failure policy (missing script/DB is a warning, never a load failure) are undecided.
- **Invariants.** Panel-owned cutouts outside the core and overlapping cutouts are command errors in v1; loading a scene keeps machining that no longer fits as a problem panel instead of rejecting the file. ADR 0009 replaces these v1 rules in stage 3 with a union of through cutouts, boundary notches and a connected-core invariant; the union layer is the in-house `geom::boolean` module over `geom::ring` (ADR 0012). Panel larger than the sheet and overlapping hardware-generated holes remain open.
- **Persistent naming.** Features reference their inputs only (ADR 0037); fillet and chamfer on a face generated by an earlier feature wait for a naming design.
- **Scene file.** The envelope and its versions are specified in [`docs/domain/scene-file.md`](docs/domain/scene-file.md); the binary form, autosave and asset storage remain open.
