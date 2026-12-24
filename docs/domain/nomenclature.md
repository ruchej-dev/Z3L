# Nomenclature catalogue

Status: domain specification, target state. This document describes the catalogue of nomenclature a
workshop works from: its items, their kinds, properties and families, the packages they arrive in,
the part documents that carry their geometry, the rules that pick and place them, and the contract
the editor reads them through. The program today reads one package: the starter rows in
`catalog::default_catalogue`, loaded as a `Catalogue` through the item envelope and its registries
(ADR 0148); a workshop's own packages arrive as folders beside the workspace settings. The instance
node and the part documents are the part of this specification that has not landed yet. Sections 4.1,
4.2 and 5.4–5.6 are the shape ADR 0255 accepted — a kind composes property sets, a record is filed in
a folder, and a unit is a registry row — and §11 is the one ADR 0256 accepted.

Related documents:

- [Scene document](document.md) — the scene file, the instance node and what a project stores.
- [Processing and rules](technology.md) — machinery, tools, placement rules and derived holes.
- [Panels and edge banding](panels.md) — the panel that references a material.
- [Order package](order-export.md) — the frozen copy an order is written as.
- [Prototypes](prototypes.md) — the parametric definitions that consume the catalogue.
- [Semantic classes](classes.md) — the class registry a part's objects take their class from.

Related decisions: [0094](../decisions/0094-a-class-registry-gives-the-machine-its-semantics.md),
[0148](../decisions/0148-a-nomenclature-directory-is-a-set-of-packages.md),
[0149](../decisions/0149-a-catalogue-part-is-a-document-instantiated-in-the-scene.md),
[0150](../decisions/0150-machining-is-derived-and-rules-are-tables.md),
[0031](../decisions/0031-external-resources-keep-their-own-system-of-record.md),
[0096](../decisions/0096-before-the-first-release-the-format-has-no-past.md),
[0120](../decisions/0120-sheets-and-money-are-additive-in-the-package.md),
[0255](../decisions/0255-a-kind-composes-property-sets-and-a-record-is-filed-in-a-folder.md),
[0256](../decisions/0256-a-price-and-a-stock-count-arrive-from-a-named-source.md).

## 1. Terms

- **Catalogue** — the whole set of packages a workshop has connected.
- **Package** — one transferable unit of the catalogue: a manifest and the records, part documents and
  rule tables it carries. A supplier's range, a board maker's decor list, a furniture series, a
  workshop's standards and its machine park are packages.
- **Item** — one nomenclature record: an `ItemId`, a kind, a name, typed properties.
- **Kind** — a registry row saying what an item is, which properties it may carry and which traits it
  has.
- **Trait** — a closed behaviour flag code reads instead of a kind code: sheet, linear, piece, banded,
  nestable, consumable, bought, shop, and the price unit.
- **Property** — a registry row declaring one attribute: type, unit, range, requiredness, external key.
- **Family** — a registry row grouping records for substitution, with a rank inside the family.
- **Folder** — a registry row of the directory's own tree: where a workshop files a record, by
  application, series or supplier. Never a behaviour and never a second kind (§4.2).
- **Property set** — a registry row naming a group of properties a kind cites, with their
  requiredness and the default a new record starts at (§4.1).
- **Unit** — a registry row naming a measure and its scale to the base integer of its quantity (§5.4).
- **Asset** — a file inside a package, named by a relative path and a content hash (§5.5).
- **Part document** — a scene document under a narrow contract that carries one item's geometry and
  meaning.
- **Instance** — a scene node that is an item: its placement is document data, its contents come from
  the item's part document.
- **Overlay** — a package of volatile values attached to items by id: stock on hand, a supplier's
  price list.
- **Revision** — a monotonic counter of the catalogue's content. A reader holds one snapshot of one
  revision.

## 2. Three layers, kept apart

| Layer | How fast it moves | What it is |
|---|---|---|
| **Nomenclature** | slowly, by a person | items, kinds, properties, families, render material, finish, part documents, compatibility |
| **Rules** | with the nomenclature | selection rules, fastener patterns and supplier tables (see [Processing and rules](technology.md)) |
| **Overlays** | often, from outside | stock on hand, a supplier's price list, external keys an importer fills |

A layer may reference the one before it and never the one after it: an item knows nothing of a
price list, and an overlay names items by `ItemId` only. Removing an overlay leaves the catalogue
complete; removing a package leaves items *absent*, which is a diagnostic and never a silent loss.

## 3. The item envelope

| Field | Rule |
|---|---|
| `id` | `ItemId`, composite `(package: u32, serial: u32)`, non-zero, unique in the catalogue, never reused, not a document `Id` |
| `kind` | a `KindCode` that exists in the connected packages' registry |
| `folder` | optional: the folder row the record is filed under (§4.2); an unfiled record is listed under *Unfiled* and never hidden |
| `name` | non-empty, shown to people |
| `slug` | non-empty, ASCII, unique within the kind; for search, export and generated names |
| `archived` | when true the item still resolves and every card says it is out of production |
| `unit` | optional: the unit row a stock count is read in (§5.4); absent means the kind's `PriceUnit` trait decides |
| `props` | the typed property set, validated against the kind's schema |
| `render_material` | optional: the appearance the record wears, `{"base": N, "finish": M?}`, naming a base and an optional finish of the render's library (§7) |
| `finish` | optional: the reportable finish (§7) |
| `part` | optional: the part document (§8) |
| `external` | zero or more `ExternalKey` rows (§5.3) |
| `axes` | optional: the variant axes this record uses, with the values it is offered in (§11.1); a record with none is one article at one price |

Rules:

- an item with no part document and no price is still a complete record: a workshop may know a material
  it does not stock;
- a record's properties are complete at its own id: a set's default is copied when the record is made
  (§4.1) and never resolved on read, so a later edit cannot change what a panel is made of;
- `article` is a reserved property slug — the maker's own code, searched and matched by an importer —
  and not a field; the reserved slugs are `thickness`, `width`, `length`, `extension`, `color`,
  `sheet-length`, `sheet-width`, `kerf`, `diameter`, `cutting-length`, `point-angle`, `group`,
  `article` and `price`; `depth`, `cut-multiple`, `material`, `layout-rule` and `default` are
  reserved the same way and are
  the ones `view` and `select` read — one list, held by the loader, not three lists that drift;
- **a record that declares axes carries neither `article` nor `price`** (§11.1): its article and its
  price belong to a cell of the supplier's matrix, so the loader refuses a record that holds both and
  names the property; a record without axes carries them as it always did;
- an item's kind never changes under the same id; a record that becomes a different thing is a new item
  and the old one is archived;
- a document that references an absent item keeps working from its fallback (§9.3), and the card
  reports it.

## 4. Kinds and traits

A kind row declares: `code`, `slug`, `label`, the property schema (the property codes it accepts,
which are required and which are optional), the traits it carries, and the categories its card groups
its properties under.

**Traits are the closed vocabulary and the only thing code reads** (ADR 0094 in the class registry,
repeated here for the catalogue):

| Trait | Means |
|---|---|
| `Stock::Sheet` | bought as a sheet: a stock block with two sides |
| `Stock::Linear` | bought by length: a stock block with one length or a profile |
| `Stock::Piece` | bought by the piece or the set |
| `Banded` | a panel made from it can be edge-banded, and the item can be the banding |
| `Nestable` | a part made from it is nested into a sheet |
| `Consumable` | not tracked on a part; a paint, an adhesive, a screw |
| `Supply::Bought` | the workshop buys the finished thing |
| `Supply::Shop` | the workshop makes it from bought stock |
| `PriceUnit::{Sheet, Metre, Piece, Set}` | what one price buys |
| `Expandable` | the item may carry a part document that instantiates other items |
| `Saw` | a blade: it enters the panel from an end and its kerf is the width of the slot it cuts |
| `Router` | a bit that plunges and follows an outline; its diameter is the narrowest slot it cuts |
| `Drill` | a drill that bores along its own axis; its point angle ends a blind bore, and it states no cut width |

The starter kinds, grouped the way the workshop speaks, are rows and not code:

| Group | Kinds |
|---|---|
| Boards and banding | sheet material, edge banding, worktop, wall panel, plinth, moulding profile |
| Long stock | profile, trim, plinth blank, handrail |
| Fixings | fastener (dowel, minifix, confirmat, screw, cam, shelf pin), plug, cap, glue |
| Turns and paint | finish material (veneer, lacquer, film, enamel, paint, stain), thinner, abrasive |
| Hardware | hinge, runner, drawer system, lift, handle, lock, leg, lighting |
| Doors and facades | facade, door slab, glass unit, mirror |
| Turned and carved | baluster, newel, carved detail |
| Tools | drill, router bit, saw blade (see [Processing and rules](technology.md)) |
| Decorative and other | panel decor, packaging, delivery service |

A new kind is a registry row in a package. A new trait is a code change and a decision, because a
trait is behaviour.

### 4.1. Property sets

A kind is a type; its schema is the **expansion** of the property sets it cites plus the rows it
declares itself, computed once when the catalogue loads. A set is one registry row:

| Field | Rule |
|---|---|
| `code` | allocated by the package that declares the row |
| `slug` | unique among the sets |
| `label` | non-empty, shown to people |
| `entries` | one per property: the row, whether the kind requires it, and the value a new record starts at |

The standard sets, shipped in the starter package, are `sheet` (length, width, thickness),
`sheet-material` (a sheet plus density, texture and homogeneity), `linear` (length and the profile's
two sides), `banding` (thickness and width), `price` and `purchase` (article, unit, stock group). A
workshop composes its own from the same rows, and a kind may cite as many sets as it needs.

Rules:

- `accepts` and `required` still answer the expansion, so every consumer and the loader keep asking the
  question they ask today;
- a set a kind cites, and a property a set entry names, must exist in the connected packages; both are
  load refusals naming the set;
- a default is **copied into a record when it is created**, not resolved when it is read: no query
  walks a chain, and a parent record cannot exist (§3);
- a required property is still refused when a record does not carry it, whatever its set says.

### 4.2. Folders

A folder is a registry row of the directory's own tree, and one tree serves every kind:

| Field | Rule |
|---|---|
| `code` | allocated by the package that declares the row |
| `slug` | unique among the folders |
| `label` | non-empty |
| `parent` | optional: another folder row; a root has none |

Rules:

- a kind says what a record **is**; a folder says where a workshop **looks for it**. Filing by
  application, series or supplier is a sentence about the shop and not about the thing, so a folder
  carries no trait and no consumer reads one;
- the tree is acyclic and bound to a depth of 16; a missing parent, a cycle or a deeper chain is a load
  refusal naming the folder;
- a record names at most one folder; an unfiled record is listed under *Unfiled* and is never hidden;
- a folder is as writable as the package that declares it (§12);
- the starter package files its records under *Materials*, *Profiles*, *Banding*, *Components*,
  *Assemblies* and *Tools*: the tools — a saw blade, a router bit, a drill — have a section of their
  own, because they are what a machine mounts and not a material a build is made of. A factory's own
  directory lists them the same way, and a record a workshop files elsewhere is filed there. The
  package's *Materials* hold both a 4 mm and a 3 mm HDF back sheet, and its *Components* hold one
  classed record each of a cup hinge (overlay), a ball-bearing runner and a handle with their
  articles and piece prices (O52).

## 5. Properties

### 5.1. Value types

| Type | Payload |
|---|---|
| `Length` | integer micrometres (ADR 0003), with an accepted range per property |
| `Number` | an integer in the base of the property's unit (§5.4), with an accepted range — a density in grams per cubic metre, a ratio in per-mille, a drill's 118° point held as 118 000 millidegrees |
| `Count` | an integer count, unsigned |
| `Bool` | a flag: whether a decor is textured, whether a material is homogeneous |
| `Money` | whole minor units plus the catalogue's currency |
| `Text` | a string with a maximum length |
| `Enum` | a slug from the property's own closed, **ordered** list: the shop's order, not the alphabet's |
| `Ref` | an `ItemId`; the referenced item exists, or the value is a diagnostic |
| `Rule` | the name of a rule table of one family (`fastener` or `hardware`) the package holds; a value naming no rule of that family is a load refusal naming the record and the rule (O45) |
| `Date` | a calendar date |
| `Color` | a colour in the document's colour form, for display |
| `Asset` | a file inside a package: a path relative to the package's root and a content hash (§5.5) |

A row also declares a **mode**: `single`, the default, or `set`. A set value is a list of values of
the row's own type, ordered and without repeats; it is how a record names several application areas
or several materials it is compatible with. A set of sets, and a set value that repeats one, are
refused.

No floating-point physical size ever enters a property. A value is stored typed, so a reader never
interprets a string.

### 5.2. Registry row and validation

A property row declares `code`, `slug`, `label`, its type with its unit or its ordered list, its mode,
its minimum and maximum, and its external key. The kinds that accept it are the sets and kinds that
cite it (§4.1). Loading a package refuses, with the package, item, property and value named: an
unknown type or unit, a value of the wrong type, a value outside its range, a mode that does not match
its value, a repeated value in an enum list or in a set value, a missing required property, a property
the kind does not accept, a duplicated property code, a `Ref` that resolves to nothing in the
connected packages, a `Rule` that names a rule no connected package declares for that family, and an
`Asset` whose path leaves its package or whose file the package does not carry (§5.5).

### 5.3. External keys

An item carries `ExternalKey { system, key }`. `system` is an `ExternalSystemId` from a registry row
(`1c`, `erp`, `supplier-egger`, …), never a free string, so `1C` and `1с` cannot become two worlds.
A property may carry its own external key, which is how an importer knows where a supplier's column
lands. Nothing is matched by name: a record without the declared key is not updated by an import.

### 5.4. Units

A unit is one registry row: `code`, `slug`, `label`, `quantity`, `scale`, `decimals`.

- **the quantity is closed and lives in code** — length, area, volume, mass, density, angle, count and
  time — because a consumer asks for a base integer and must know which one it is. The units
  themselves are data: `mm`, `m`, `µm`; `mm²`, `m²`; `kg/m³`, `g/cm³`; `%` and `‰`; `piece`, `sheet`,
  `metre`, `set`;
- **a value is stored in the quantity's base integer** — micrometres, square millimetres, grams per
  cubic metre, millidegrees, a count — and `scale` is the integer a person's unit multiplies by to
  reach it, so a unit is a presentation and never a second storage;
- `decimals` is what a field shows, and it never narrows what the file holds;
- a record's `unit` (§3) names what its stock count and its price are read in, and it must agree with
  its kind's `PriceUnit` trait; a disagreement is a load refusal naming both. A length unit goes with
  a per-metre price, and a count, area, mass or volume unit goes with a per-sheet, per-piece or
  per-set one. The trait says how code computes, the unit says how a person reads it.

### 5.5. Assets

An `Asset` names a file the package carries: a path relative to the package's root and a content
hash. A picture, a texture, a macro, a model — all the same way.

- **the path is relative and never absolute**, because a package is copied between workshops as a
  folder and an absolute path would break the copy;
- **reading searches the workshop's own packages first**, then the package that declared the record, so
  a workshop may replace a supplier's picture without editing the supplier's package. The fallback is
  for files only: a record overridden by another record is a refusal (ADR 0148);
- **the hash is the version**: a changed file at the same path is reported as a new version to accept,
  never applied silently, exactly as a part document's hash works (§8);
- a path that leaves the package (`..`, an absolute path, a symlink out) is a load refusal.

### 5.6. The millimetre a person types

The directory stores micrometres and shows millimetres. The card's length field reads and writes
millimetres, and a drag resolves to 0.1 mm, the resolution a shop works to.

- the field carries the stored value whole and commits only text a person typed (`Scrub`, X54), so a
  record an import placed at 18 050 µm is shown as 18.1 mm and keeps 18 050 µm through a rename;
- a range is shown in the unit it is typed in, so a refusal reads `thickness must be 1…60 mm`;
- no floating-point physical size enters the file: the float lives inside one field for as long as a
  pointer is over it, and the writer rounds to the micrometre (ADR 0003, `AGENTS.md` §4.3).

## 6. Families

A family is one registry row per grouping a workshop reasons with: `oak`, `white`, `anthracite`,
`satin steel`. Fields: `code`, `slug`, `label`, `rank`, and an optional reference sample. Rank orders
records *inside* a family, from the closest to the reference sample outwards.

One registry serves every record, so a board decor, its matching edge banding and a plug meet in the
same family; that is what "oak corpus, brown plug" needs, and a colour comparison cannot give it. A
record may be in one family. Ranks are unique within a family and a duplicate is a validation error.

## 7. The render material and the finish

Two independent blocks, because they answer two different questions:

| Block | Question | Consumers |
|---|---|---|
| `render_material` | what does it look like in the scene | `scene` and `render`, through the shell's translation |
| `Finish` | what is it finished with, as the shop writes it | reports, order package, card |

`render_material` is an **appearance: two references and never a description** (O18, ADR 0243). It
names a **base** — a library record whose base group is the veneer, paint, metal or patina a part is
made of — and, optionally, a **finish** — a library record whose coat group is the lacquer, with its
weight, gloss in percent and its own index. The record stores no colour, no picture, no roughness and
no gloss of its own, so one edit in the library reaches every record that names it, exactly as a
catalogue edit reaches every document (ADR 0244). The field is called `render_material` because a
workshop's own "material" is a *property* — chipboard, abs — while the render's is the picture the
surface wears; the two words must not become one.

A record's appearance is authored on its catalogue card as two pickers over the workshop's render
library: a base and an optional finish, with an unset base, an unset finish and a lost number each
shown as such, and the finish disabled until a base is chosen. The same write is available without a
window through `z3l catalogue list|read|create|edit`, which prints the record in its package JSON
form. Both go through one validated authoring operation in the catalogue write layer, which takes
`FolderWriter`'s lock and whole-directory validation; a base or finish the library does not carry is
refused by name and role before the folder moves, and a thickness or width outside its property row
is refused with the property's own slug named.

The frame merges the two records into one `Surface` before the tracer sees it: the base supplies the
base channels and the finish supplies the coat, never a second drawable and never a second lobe, so
30 veneers and 5 lacquers are 35 library records and 150 composed surfaces rather than 150 records.
The scene stores the same two ids (`model::Appearance`): a part naming a base alone reaches the frame
with the base record's own coat when that record carries one and with no coat otherwise; a named
finish supplies the coat over the base in place of the base record's own. A library edit reaches
every part that names it without a document revision.

A finish named without a base is a refusal naming the finish: a coat has nothing to be seen through.
A base that is itself a finish (a record with no base group) and a finish whose record carries no
coat are refusals naming the record, raised where the session or the frame composes the two. A
missing base or finish stays the quiet placeholder and the diagnostic of §7 below rather than a
substitution or a hard refusal.

The workshop's two lists — sheet materials and decorative coatings — are two **kinds** and not two
fields: a record's kind says which list it stands in, and both name their material the same way. A
board, an edge band and a hardware item therefore speak alike; what differs between them is their
kind, never how they speak about a material (`view::material`).

A material's decor record names which axis of its picture the board's fibre runs along —
`"fibre": "width"` (the picture's `U`, the default for a file written before the field) or
`"height"` (its `V`, for a portrait scan) — and may name a default texture direction for an
anisotropic picture — along the surface's length, along its width or at an angle in `0°..360°` —
which a panel's own direction overrides and clearing returns to (ADR 0307, ADR 0314, U183, U185).

A record may also name a folder in its optional `group` field; the material window groups each
library into collapsible folders and searches by name, id or folder, and an ungrouped record is
listed under *No folder*. The standard library files its records under Metal, Glass, Wood, Plastic,
Laminate, Paint, Wallpaper and Lacquer. A standard record is edited as a workspace override under
the standard id: the merged catalog shows the override, the list marks it with `*` and keeps it in
the standard library, `Catalog::standard_record` keeps the embedded default, and Reset returns the
embedded record by removing the override; a workspace record in the reserved standard id range that
names no embedded record is refused, and an external folder stays read-only (ADR 0317, U197).

`z3l materials` and the `render_materials` read question list the merged library: each record's
global id, name, group when it has one, library origin (`standard`, `workspace` or `external`),
read-only flag, base channels and compact decor and roughness summaries. Optional filters select one
library origin, a name substring without case or one global id; a library that cannot be read is
reported as the sentence naming its file, never an empty list (U178).

`z3l materials set <id>` edits one record of the workshop's own library from the line: roughness,
colour, metallic, ior, specular, bump, coat weight and gloss (`--coat`, `--finish`), coat ior and
tint, the decor's fibre axis and the name, each validated by the same ranges the material window
uses. `--dry-run` validates and prints the record it would write; a write keeps the old
`library.json` byte for byte in the first free sibling `library.json.bak`, `library.json.2.bak` and
so on before the atomic write, and prints the record read back from disk. The embedded standard set
stays read-only, while a standard record is written as a workspace override under its standard id
(ADR 0317). `z3l materials preview <id> --out <path>` traces one record to a PNG with the material
window's own preview scene (U194).

A scene may carry its own material records in its envelope's `materials` section, written by a
recipe's `{"material": {…}}` line; a render and a viewport stand them in front of the workshop
library in memory and the `render_materials` question lists them with the origin `scene`. The
workshop's file is never touched by a scene override (U194).

A workshop `library.json` declaring another schema is refused with its file and both schema numbers;
when it declares an older schema the current reader still accepts (schema 2 → 3 added one optional
field, schema 4 the optional decor direction, schema 5 the decor fibre axis and schema 6 the optional
folder), the refusal also
names the backup sibling an explicit upgrade would keep the old bytes as
(`library.json.v<schema>.bak`). `z3l materials --upgrade` and the material window's *Upgrade library*
button rewrite the file explicitly: the old schema is validated through the current reader, the old
bytes are copied byte for byte to the first free backup name, and the records are written in the
current schema; a current, newer or unconvertible file is refused and written nowhere, and a
declined offer leaves the file as it was. A connected external library is its owner's file and is
never offered the upgrade (ADR 0306, U181).

A record that names no material is complete — a workshop may know a plate it does not draw yet. A
record that names a base or a finish the library no longer carries **still resolves**: it keeps its
id, its kind and its numbers, and the gap is reported as a diagnostic beside the record with the
role the missing number answers to (`MaterialRole::Base` or `Finish`), never as a refusal to load,
exactly as an absent catalogue item leaves a panel working from its fallback (§9.3). The catalogue
never reads the library's file: the side that holds both values makes the comparison.

`Finish` (the reportable block, distinct from a finish library record) is structured facets: kind
(`veneer`, `lacquer`, `film`, `enamel`, `paint`, `stain`),
material or species (`oak`, `beech`, `aluminium`), effect (`patina-gold`, `matte`, `gloss`), coat
count, and gloss. **The report line is composed, never stored**: `crates/text` turns the facets into
the sentence, so word order, cases and localisation live in one place. A finish detail that is an
object in its own right — a moulding, a carved element — is an item of its own kind, not a facet.

The two may disagree on purpose: a white board (`render_material`) with a matte enamel finish
(`Finish`) is a normal record, not a data error. A face that is a veneer and then a lacquer names
two library records and composes them where the record becomes a frame (O18).

### 7.1 Temporary banding records

A workshop's directory carries the bands it buys; an imported project can state a band no record
carries (K21). The program therefore owns one kind of built-in banding record beside the plain
boards (O36): `temporary_banding_id` packs the file's thickness and width into an item id of the
reserved package range, and `Catalogue::banding` resolves that id with no catalogue beside it,
marking the view `temporary`. The card names it in the interface's language ("Temporary 0.5 × 16 mm
edge band"), the panel's geometry and the order package read its two numbers, and the id survives a
save because it encodes them. It is never listed by the catalogue window, priced or written into a
package, and a workshop manifest claiming the reserved range is refused.

## 8. Part documents

An item may carry a part document: our own scene file, stored in the package, referenced by a
relative path and a content hash (ADR 0149).

The contract a part document must satisfy:

- exactly one root container;
- no camera, no light, no named view, no workspace or session state;
- only node kinds the scene format already has, plus the instance node;
- the objects that carry meaning are ordinary nodes with a class from the class registry and typed
  properties: an anchor, a drilling object (a path with diameter and depth), a fastener point (a
  property reference to the fastener's item).

Violating the contract is a readable load error naming the path and the rule. There is one scene
format and one loader; a part document is a second *use* of the first.

The hash is the version: a part document that changes is a new version, the item records the hash it
was linked against, and a changed file is reported to a person as "accept the new version", never
applied silently — a moved cup bore changes the holes the shop drills.

**The window attaches a model.** A record's card draws a Model section: the current part's path and
whether the file is linked, gone, or changed since the hash was written, and one *Choose a model
file…* request row. The card opens no dialog (ADR 0182): the shell runs the file manager, reads the
chosen file as a scene and refuses one this build cannot open with its sentence and nothing written;
then the writer hashes the bytes, copies the file into the package's `parts/` under a free relative
name, reuses an identical file already there by its hash and never overwrites a different one, and
writes the record's part (path and hash, no measured box) with one manifest bump (O41).

**A downloaded set becomes a package.** A workshop's downloaded hardware set is a folder tree of
Basis-Mebelshchik `.fr3d`/`.f3d` documents and an XML nomenclature base (O42). The import reads every
`Material` row of the base into one record carrying `article`, `thickness`, `color` and `picture` as
its typed properties, the group path as the folder tree, `NoAvailable` as the archived flag, and the
six measured `Unit_Measure` spellings as four unit rows (piece, set, metre, square metre). Each
document joins its record **by the article inside the document** (`Header.Article.Code`), never by
its file name; it is converted through `crates/import` into our own scene file before it becomes the
record's `PartRef`, and its thumbnail is copied into the package's `assets/` as the record's picture.
A foreign container is never copied into a package. The supplier's `Price` is a quote in one price
overlay with the set's system and the workshop's currency, never the record's own price; a row with
no article, a refused row, a document matching no record and a second document for one article are
each reported by name rather than guessed at. The package is authored and connected in one write, so
a reader sees one revision, and a package installed beside a shop package takes codes and slugs the
shop's registry does not already claim (`SetBatch::plan_with`). A `.config` descriptor's numbers
still stay in the file's table until a hardware rule table has fields that can hold them.

### 8.1 Interior assets and promotion

A prop or fixture a scene *places* rather than buys lives in the workspace's own interior asset
library (`interior/`, beside the nomenclature directory), not in a package (N45, ADR 0367). Its
geometry is one origin-zero part document under the same contract; its record carries a semantic
folder, class, optional contact plane with its cutline, render appearance, optional thumbnail and
the part reference. A scene places it as an ordinary instance whose id is an `ItemId` in the
reserved interior package, so every instance shares one resolved part document.

Any asset may be promoted to a nomenclature item or linked to an existing one. The item shares the
same part document (the bytes are copied into the package's `parts/` and reused by content hash when
identical), the asset records the item id, and `catalogue.relink` points the scene's instances at
the commodity in one undo entry. A pure interior asset is a node row and adds no order line; a
promoted commodity whose class buys by the piece is counted in the `fittings` table.

## 9. Instances in the scene

### 9.1. The node

A scene node may be an instance of an item (`document.md` §2.4): the placement, the pivot, the
instance's own properties and its user-added machining are document data; the contents — geometry,
anchors, drilling objects, nested fasteners — are derived from the part document and cached by the
item's version and the catalogue revision.

An instance is one object for selection and the gizmos. Its internals are not separately editable;
that is what `catalogue.detach` is for: it turns the instance into ordinary nodes, drops the link and
says so. One command, one undo entry, and the default is always the instance.

### 9.2. Dependencies

Part documents may instantiate other items — a hinge brings its screws. The dependency graph is
**acyclic**:

- a diamond is legal and normal: two hinges may use the same screw item;
- a cycle is refused with the chain spelled out (`hinge → screw → hinge`), never truncated at a depth;
- two guards: the catalogue application refuses to save a part document that closes a cycle over the
  connected packages, and the resolve path holds a depth limit of 8 and a budget of 500 resolved
  parts, so a corrupt package is an error and not a hang;
- a *property reference* is not a dependency and never enters the check.

### 9.3. Absent and archived

| State | What the scene does |
|---|---|
| item present | full resolution |
| item archived | full resolution; every card says out of production |
| item absent | placeholder drawn from the item's recorded bounds if the package is gone, or from the last resolved bounds; diagnostic on the node; the project opens |
| part file missing | same as absent, with the path in the diagnostic |
| part file hash differs | resolved from the recorded version if the file is still available, otherwise a notice to re-link |

A fallback is a derived placeholder, not stored geometry: the document stores the id and its own
placements, never a derived value (`AGENTS.md` §4.2).

## 10. Compatibility and selection

The workshop's rule is not "find me a plug", it is "find me the plug that belongs to this corpus".
Selection is therefore a resolution with a fixed step order, and every step is a closed predicate
over the registries:

1. **a person's explicit choice** — always wins, and a rule never overrides it silently;
2. **compatibility** with the anchor: host constraints, a size or thickness range, `Stock`/`Banded`
   agreement;
3. **the same family** as the anchor's family (`oak` corpus → an `oak` plug);
4. **the nearest rank** inside the family, from the family's reference sample outwards;
5. **the item's own default**;
6. **nothing found** — a diagnostic naming the anchor, the slot kind and the last step that failed
   (`for corpus "Дуб Сонома" no confirmat plug in family "oak"`), never a silent `None`.

A selection result is cached by the anchor node and the slot, and the cache is dropped when **either**
revision moves — the document's or the catalogue's — because the answer depends on both (`engine::
SelectionCache`, `Stamp`). The rule that names the slot (`plug.confirmat`, `plug.minifix`,
`runner.colour`) lives in the catalogue beside the kinds; the engine executes it. A slot id is
lower-case letters, digits and `.`, `-`, `_` between them: a vocabulary of its own, never a record
slug and never a path.

A person's choice is stored on the document node as an ordinary property keyed by the slot id, of the
value kind `Item` — a catalogue record and not a document id, so the record survives the scene and a
later catalogue update cannot take the choice away. The anchor of a slot is the catalogue record the
node already names: a panel's material is the corpus its plugs belong to. Step 5 reads the anchor's
own `default` property, which is an ordinary `Ref` row. A node that names no record has no corpus and
answers a miss on the compatibility step rather than a guess.

## 11. Prices, stock and overlays

A price is an item property with provenance: `value` in whole minor units, `currency`, `source` and
`date`. The **unit** is not stored: it is the kind's `PriceUnit` trait, read as `PriceUnit::of(kind)`,
and a kind that names two units is refused when it loads.

The record's price is the **shop's own**: what an order costs a part from, with its provenance. A
supplier's price is a **quote** and lives in an overlay beside the record (§2), because one decor is
bought from two or three dealers at once and a record holds one number (ADR 0256).

- the stored value is `catalog::Price { minor, currency, source, date }`, so a price without a usable
  currency cannot be built; a file whose currency is not an ISO 4217 code with a minor scale is
  refused by the reader with that sentence;
- `source` says who wrote it: `typed` (a person at the card) or `imported` from a named system. A
  price a person typed carries no date — a card that rewrites the amount turns `imported` into
  `typed` and drops the date, and a card that only renames a record leaves the price untouched;
- the catalogue application edits one price at a time: one record, one revision;
- an importer reads a price list (`system,key,price_minor,currency,date`), matches every row through
  the item's foreign key and never by name, refuses a row on its own line, and writes the rows it
  applies as **one overlay and one revision** — the catalogue's history is its revision (`§13`), so a
  batch is one entry rather than one per price, and a supplier's list never restamps the shop's own
  price;
- a card and a report show the date and warn when a price is older than the workshop's limit, judged
  against a day the shell supplies (the catalogue has no clock) and against the package's own export
  time for an order package;
- **a supplier's price is a quote in an overlay**, and **stock on hand is not a property**: both are
  volatile and live in `packages/<package>/overlays/<name>.json` — `version`, `kind` (`stock` or
  `price`), `source` (a registry system), `date` and one row per record. `Catalogue::quotes(id)`
  answers every source's price and `Catalogue::price(id)` the record's own; `Catalogue::on_hand(id,
  source)` answers one source's count, and the card sums the sources it chooses to sum, so no total is
  stored and no query hides which counts it added;
- **two overlays may share a record only from different sources**: two that count one record from the
  same source are refused naming both files, and a quoted source wins nothing without a person's
  choice — the preferred source is the workshop's setting and never the record's;
- the window edits one quote or stock row at a time: a supplier quote lives in `prices-<source>`
  (the same overlay a CSV import writes, so a new import replaces that source's list), a stock count
  in `stock-<source>`, one inline confirmation removes a row and removes the file on its last row,
  and the overlay's source/date/currency header applies to every row of that source's list (O51);
- the card shows the sources side by side as a matrix — columns preferred first then by name, rows
  for quote amount and currency, on hand, date and freshness; a missing quote or count is an empty
  `—` cell with a tooltip, a stock-only source keeps its column, and more than three columns scroll
  horizontally inside the card (O53);
- an overlay for an absent record leaves the catalogue complete.

**A linear record also says how it is bought.** `cut-multiple` is the shortest run a bar, a profile or
a band is sold in, so a build that needs 0.6 m of a pipe bought in whole metres is charged for one.
The number is the record's, because what a supplier sells in is the supplier's answer and not a rule
of ours; a record that names none is bought at the length asked for, and the order package reads the
multiple from the record and never from a constant (`ADR 0267`).

### 11.1. A bought system and its variants

A drawer, a hinge, a runner — a thing a supplier sells as a *system* — reaches the workshop as a
matrix, not as a row per size: a commercial box system is one article per nominal length × box height
× design, and each cell carries its own article number and its own price. Authoring those cells as
records is the trap this section closes. The prior art did it and holds 599 assembly-unit records, of
which 347 are one stamped model file each and only 27 carry a size property, because the size went
into the name (`docs/research/k3/NOMENCLATURE_DB.md` §5; `ADR 0273`).

**One record, one part document.** A system is one item of a kind that carries `Stock::Piece`,
`Supply::Bought` and one `PriceUnit`, so a reader tells it from a sheet, a bar and a shop-made
assembly by the traits it declares and never by its kind code (`§4`).
Its properties are the system's own facts — the heights it is offered in, its load class, its opening
technology, the range of front thickness it takes, the narrowest cabinet it fits, and its purchase
norm (a pair, a set). Its part document is **one** model whose parameters are the axes, so the drawer
at 270 and the drawer at 500 are one document and two values.

**An axis is a registry row, and its values are data.** A row declares `code`, `slug`, `label`, the
ordered values it is offered in, and the quantity or type those values are (`§5.1`, `§5.4`): a nominal
length is a `Length`, a box height is an ordered `Enum`, a design is an ordered `Enum`. The **kind**
cites the axes its records may have; the **record** lists the axes it uses and the values it is
offered in. A workshop adds a length by editing a row, never by adding a file.

**The matrix is an overlay, and it is imported.** One row is
`(item, axis values) → article, price, currency, date, source, on hand`, and it lives in the package's
`overlays/` beside the quotes of `§11` — the same layer, the same source, the same date, the same
"one import is one revision". The record keeps no second copy of any cell, and the row is matched to
its record by the external key and the axis values, never by name.

Rules:

- a matrix row naming an axis value the registry does not declare, or an axis the record does not use,
  is a load refusal naming the file, the row and the axis;
- two rows of one source with one key are refused naming both;
- a matrix for an absent record leaves the catalogue complete, exactly as any other overlay does;
- **a missing cell is a sentence and never a number**: it names the record, every axis value and the
  source (`TANDEMBOX antaro, terra, NL 500: no article in the price list`) — not a zero, not the
  nearest cell, not a fallback to the record's own price, because the shop would buy the wrong thing
  quietly;
- **the axes may be absent in both directions**: a system offered in one length declares no axis for
  it, and a workshop with no price list types one row and is done. A record without axes is today's
  record — one article, one price — and nothing about it changes.

**A mechanism is a class whose parts a rule table names.** A hinge is not one record but a system —
a cup, a mounting plate and a cap — chosen by the build's own numbers; the same lookup serves one
whose system is a single record, so a pantograph takes no second path. The **axes** are the build's
numbers (carcass and door thickness, overlay, opening angle, cup mounting), the **fields** are the
records and their counts (`<field>` a record, `<field>-count` its count, absent means one), and the
cell that answers is the answer. The record must carry a class and name its table in its
`layout-rule` row; a record with no class, a missing axis value, a value no row covers or a field
naming an absent record is a refusal naming what found nothing (`Catalogue::mechanism_parts`, O32).
The articulation stays out of it: a rule table answers which parts and never how they move. In the
order package a mechanism node resolves to one fitting row per part, in the rule's field order, each
priced at its record's piece price times its count.

**The model holds it as data.** A package's registry carries the axis rows (`code`, `slug`, `label`
and the ordered values), its kinds cite the axes their records may use, and a record lists the axes
it uses and the values it offers; a record with axes that also carries `article` or `price` is refused
at load. The matrix is one overlay with `kind: matrix`, one row per `(record, axis values)`, carrying
the article, the price in the overlay's currency and the on-hand count. `Catalogue::variant_cell`,
`article_with_axes`, `price_with_axes`, `on_hand_with_axes` and `part_with_axes` read it; a missing
cell is a sentence naming the record, every axis value and the source, and a record with no axes
answers the same queries with the empty key from its own properties and overlays.

**A scene stores the axes it chose, never the cell.** An instance names the record and the axis values
as document data; the article and the price are resolved where the matrix is read. A supplier who
renumbers a cell, or a price list a month newer than the scene, must move nothing a person did
(`§13`), and the order package writes the article and the currency of the cell the scene resolved.

## 12. Packages

A manifest declares `id`, `name`, `version`, `requires`, the part documents it carries and the rule
tables it carries. `requires` names the packages it was written against — their number, the name a
person reads and the content version it needs — because the kinds, properties and families it
resolves through live inside those packages, so one version names them all.

- **connect / disconnect** — a package is enabled or disabled as a unit; disabling it makes its items
  absent (§9.3), which is visible, not silent. The list is written only when the loader accepts what
  would remain, so a package another one requires cannot be withdrawn silently;
- **export / import** — a package travels as a folder: the manifest, its records, its part documents,
  its rule tables; a workshop extends its catalogue by importing a package and exporting its own;
- **a supplier's set authors its package** — one folder of XML base and converted documents becomes
  one connected package in one write (`§8`), and the writer refuses a claimed number or name before
  it creates a folder;
- **conflicts refuse**: an id claimed twice, a package whose `requires` cannot be satisfied, a part
  document breaking the contract, a rule table that is incomplete or overlapping — each is a refusal
  naming the package and the row; no merge, no precedence by load order;
- **a package may be read-only** — the directory's own list marks it, and the window refuses a save
  into it with a sentence. A supplier's range is imported to be read; a record the shop wants to
  change is copied into the shop's own package, taking an id from that package's block (§18.1);
- a package that fails validation leaves the previous snapshot in place and reports the sentence.

### 12.1. The window

The catalogue application is its own screen (ADR 0158) and its layout is one tab per surface over a
navigator, a table and a card (ADR 0257). This is the target state, and O26–O30 are the steps.

| Part | Holds | Rule |
|---|---|---|
| Tabs | *Library*, *Registries*, *Packages* | a tab names a surface, never a kind; the filter, the open folder and the sort survive a switch |
| Navigator | the folder tree, a count per branch, *Unfiled*, and a by-folder/by-kind switch | folders are registry rows (§4.2), so the tree is as deep as the packages declare; the open branches are the window's view state |
| Table | name, kind, decor (with its swatch), thickness, price, folder, archived; a sortable header | only the rows inside the viewport are widgets; a frame draws a slice of one query's answer; the record list is the drop target for a `.z3l` part when the record accepts one (O53) |
| Card | the record's fields from its kind's sets (§4.1), the folder it is filed in, its render appearance (§7), the price's provenance (§11), the supplier price/stock matrix, a property template and the part model | one record per save, one revision through the validated authoring operation; a new record copies the sets' defaults; the card is resizable (default 360 px, 300–520 px) and leaves the table at least 240 px (160 px at 720) (O53) |
| Filter | one text field over the name, the slug, the article and the external keys (§5.3), kind and class quick-filter chips (counts under the text and archived scope), a folder filter, an archived switch, and the count that matched | the query runs off the frame path; a keystroke costs the worker, not the frame; `Query::class` filters by a `model` class without changing the counts beside it (O53) |
| Registries | Main (Kinds, Fields), collapsed Technical (Field groups, Units, Folders) and collapsed Workshop standards (rule tables) of the package; a registry row or a rule opens on the right | the directory and editor use human EN/RU labels (Search name, Fields, Field groups, Behaviour) and localized type, quantity and trait names; code lists are pickers and chips with inline validation that marks every invalid field and focuses the first; a registry row is one write of `registry.json` validated by the loader before any file moves, and the manifest moves last; a rule is one table and one write — `rules/<id>.json`, the manifest last — and a table answered in spans or over a continuous range is read, not edited; a package the directory's own list marks read-only disables editing and creation with a visible reason and is excluded from the creation package picker, while the bundled starter package is read-only (§12, §13, ADR 0148, ADR 0255; O50) |

- A catalogue of a million records is navigated rather than scrolled: a per-revision index answers
  the query, and the frame reads the visible rows of its answer.
- The window's own state — tab, open branches, sort, filter, selection — is the window's, never a
  package's, exactly as a camera is never a document's (§4.10).
- A folder is authored in the window and a record is filed into it there (§4.2); deleting a folder
  that still holds children or records is refused, naming them.
- Many records are edited as one write: one selection, one revision, one sentence naming what was
  written.

## 13. Revision and hot reload

- The catalogue carries a revision. The catalogue application bumps it on every committed write.
- The editor's shell watches it **off the frame path** (a polled file revision, never a per-frame
  stat) and validates a new snapshot when the revision moved.
- The new snapshot is applied **at a frame boundary, whole**: parse, validate, build the index
  (items by id, by kind, by slug, by family, by external key), then swap one value.
- What is recomputed afterwards is derived data only: a panel's material thickness and the picture it wears, an
  instance's resolved contents and holes, selection results, diagnostics. Untouched nodes are not
  rebuilt (the revision keys the cache).
- **Undo is untouched**: the catalogue is not the document, and a catalogue update invalidates nothing
  a person did. A person's explicit choices live on the document and survive.
- A failed load keeps the old snapshot and shows the refusal; the editor never runs on half a
  catalogue.
- A folder that lists no package — a first run, or a workshop that disconnected everything — is the
  starter package, because the editor needs rows to offer and the starter is the one every workshop
  has. Which packages are connected is stated by the catalogue application, not by an empty editor.

## 14. Storage and the port

`CatalogueSource` offers `snapshot()` and `revision()`. The port and its folder live in `crates/catalog`
and not in `model`, because `model` must not depend on the catalogue: a scene stores an `ItemId`, and
the record behind it is not document data. The first implementation is a folder:

```text
nomenclature/
  directory.json                  the connected packages, their order and which are read-only (§12)
  packages/<package>/manifest.json   the package's number, name and version
  packages/<package>/registry.json   the kinds, properties, families, sets, units and folders the package declares
  packages/<package>/items/*.json one record per file, stable order, diffable
  packages/<package>/index.json   the projection of the record files the poll reads instead of them (O30)
  packages/<package>/parts/*.z3l  part documents
  packages/<package>/assets/      pictures, textures and macros a record names (§5.5)
  packages/<package>/overlays/*.json quotes, stock on hand and variant matrices, one source per file (§11, §11.1)
  packages/<package>/rules/*.json rule tables
  lock                            the writer's lock file
```

- a record names its kind and its properties by **slug**, not by code, so a file a person edits
  reads `"thickness": 18000`; the loader resolves a slug through the registry and refuses one no row
  declares;
- writes are atomic per file (a temporary sibling, then a rename), and a write that changes several
  files bumps the revision last: the records first, then the package's manifest, then the package's own
  `index.json`, which states the package's stamp and lists its records in file-name order (`id`, `kind`,
  `name`, `slug`, `folder`, `unit`, `archived`, `file`) — so a poll reads one file per package instead
  of a million record files, and a package written by an older build without an index still opens. The
  candidate catalogue is validated with the loader's own rows before anything is written, so a save
  either lands whole or leaves the folder exactly as it was;
- one writer at a time, guarded by the lock file; readers never lock and never write. The writer
  creates it exclusively and refuses rather than waiting, the file names the process that holds it,
  and the value that holds the lock removes it when it is dropped; a crashed writer leaves the file
  behind, and the person removes a stale one deliberately;
- a record is one file named `<kind slug>-<serial>.json`, so a rename of the record's own slug
  rewrites one file and one path stays in a diff; a rewrite writes a temporary sibling and renames it
  over the target, so a failure in the middle leaves the old record whole;
- an asset is read through the package chain: the workshop's own packages first, the declaring package
  second (§5.5), and a record stores only the relative path and the hash, never a resolved path;
- the folder's `revision()` is the hash of the files a snapshot reads — its name, size and
  modification time — which for an indexed package are `directory.json`, its manifest, registry and
  index (and its overlays and rules), never its record files. A package without an index is stamped
  over its record files as before. A file that is not there is part of it too: a folder that gained its
  first package moves the stamp, and a reader that cannot tell `NotFound` from a failed stat cannot
  watch a folder at all. A store that keeps a numbered revision behind the same port is free to; the
  editor compares the value and never interprets it;
- the folder copies as a folder — a workshop moves its catalogue by copying it — and an archive of one
  package is its folder: an export copies every file of it — records, registry, part documents, rule
  tables — and its manifest last, so a reader pointed at the copy never sees a package missing one of
  its files; an import lands the copy in `packages/<name>`, checks it with the loader's own rows
  together with what is already connected, and writes `directory.json` last, so a catalogue a window
  polls moves once, after the whole package is in place. A copy the loader refuses is removed again
  and the catalogue is exactly as it was;
- an embedded pure-Rust store may replace the implementation behind the same port when the schema
  settles or the catalogue outgrows a load-into-memory snapshot; the model is normalized so its
  tables map one to one. A store that binds C is refused by `AGENTS.md` §2.

## 15. Queries consumers use

- `item(id) -> Option<&Item>`;
- `items(kind, filter) -> iterator` and `search(text, kind?) -> [ItemRef]` with a stable order;
- `by_external(system, key) -> Option<&Item>`;
- `family(code)`, `family_members(family) -> [ItemRef]` ordered by rank;
- `board(id) -> Option<BoardView>`, `banding(id) -> Option<BandingView>`, `tool(id) -> Option<ToolView>`
  — narrow typed views that check the kind's traits, so a consumer never matches a kind code; a tool
  view answers its class (`Saw`, `Router`), its own size (a kerf or a diameter), its cutting length,
  the width one pass clears and the radius a bit cuts with;
- `groove_cut(width) -> Option<GrooveCut>` — how the park cuts a slot of that width: one pass of a
  blade whose kerf is exactly the width, or the fewest passes of the widest bit that fits
  ([Processing and rules](technology.md) §4); `None` is the refusal, and the width is the sentence;
- `material(id) -> Option<MaterialRef>` — the render material the record names (§7), asked of every
  kind the same way; whether the library still carries that number is the consumer's question,
  because the catalogue never holds the library;
- `price(id, axes) -> Option<Price>`, `on_hand(id, axes) -> Option<Count>`, `quotes(id, axes)` — the
  cell a record's axes resolve to; a record without axes answers with the empty key, which is the same
  query (§11.1);
- `axes(id) -> Option<&[AxisUse]>` — the axes a record is offered in, so a card draws the switches it
  actually has and a caller never guesses an axis;
- `select(slot, anchor) -> Selection` (§10);
- `resolve_instance(item) -> ResolvedPart` with the graph guards of §9.2.

`param`, `mesh` and `engine` reach the catalogue through these queries only; they never read a file,
never see a package and never hold a revision.

## 16. Validation checklist

Loading refuses, naming package and row, when: an id is zero or duplicated; a name or slug is empty;
a slug repeats within its kind; a kind is unknown; a kind cites a set that does not exist, and a set
entry names a property that does not; a required property is missing; a property is not accepted by
its kind; a value has the wrong type, the wrong mode or leaves its range; a set value or an enum list
repeats one; a `Ref` resolves to nothing; a `Number` names an unknown unit, and a record's unit
contradicts its kind's `PriceUnit` trait; a folder's parent is missing, the folder tree has a cycle or
is deeper than 16; a family code is unknown or a rank repeats; an external system is unknown; an
`Asset` path leaves its package or the package does not carry the file; a part document breaks its
contract or its hash link; the dependency graph has a cycle; a rule table is incomplete or
overlapping; a price has no usable currency; a render material is written as zero, or a finish is
written with no base; a package `requires` a registry revision it cannot satisfy; the revision file is older than the newest file it names; a record declares axes and carries
`article` or `price`; an axis row repeats a value or a value of the wrong type; a matrix row names an
axis the record does not use or a value the axis does not declare; two rows of one source carry one key.

## 17. Tests

- an item of each starter kind loads and is found by id, kind, slug, folder, family and external key;
- a duplicate id, a missing required property, an out-of-range length and a wrong value type are each
  refused with the package and the row named;
- a kind that cites two sets accepts their union and still refuses a record missing a required row;
  a kind citing an unknown set is refused naming the set;
- a record created from a kind starts at its sets' defaults, keeps them as its own after the set
  changes, and a record's own value is what a reader answers;
- a folder tree with a cycle, a missing parent or seventeen levels is refused; a record names at most
  one folder and an unfiled record is listed, not hidden;
- a length typed at 18.5 mm is stored as 18 500 µm and read back as 18.5 mm; a record an import placed
  at 18 050 µm is shown as 18.1 mm and keeps 18 050 µm after a rename;
- an asset is found in the workshop's own package before the declaring one, and a path leaving the
  package is refused;
- a quote overlay and a stock overlay from two sources coexist on one record, and two stock overlays
  of one source are refused naming both files;
- an archived item resolves and a card says so; an absent item leaves the scene open with a
  diagnostic and a placeholder of the recorded size;
- a record answers the render material and finish it names, and one that names none answers nothing;
  a record naming a base or finish the library does not carry is a diagnostic over a record that
  still resolves; a finish named without a base is refused naming the finish;
- a part document that instantiates another item resolves recursively; a diamond resolves twice; a
  cycle is refused with the chain; depth and part-budget limits are enforced;
- a part document that violates the contract is refused, and so is a part document that changes
  without a re-link;
- a changed catalogue revision re-derives a panel's thickness without a restart and leaves the undo
  history intact;
- `detach` turns an instance into ordinary nodes in one undo entry;
- selection walks the six steps: an explicit choice wins, family and rank pick the plug, and a miss
  names the failing step;
- a package export imports into a second catalogue unchanged, and a package that claims an existing id
  is refused;
- a price batch writes one history entry and a price without a usable currency is refused;
- a system declares two axes, its part document resolves at either value of each, and the scene keeps
  the axis values it chose rather than an article;
- a matrix answers the article, the price and the stock of one cell; a cell it does not hold is a
  sentence naming the record, every axis value and the source, and a record with axes that also
  carries `article` or `price` is refused at load;
- a record with no axes answers the same three queries with the empty key and keeps its own price, so a
  workshop that never imports a matrix is unaffected;
- the catalogue never appears in a serialised scene, and no scene field stores a derived value.

## 18. The comparison with the K3 directory (O34)

The prior art's practice is read from its own public documentation (the pages listed in
`plan/notes/O34.md`): the nomenclature and assembly-unit directories, the Properties directory, the
kind-by-kind "how to add" chapters, the four accessory placement commands, the summary specification
and the order cost. Our model is set beside it; each row states what we keep, improve or refuse.

| Fact | K3-Mebel | Z3L | Verdict |
|---|---|---|---|
| The directory's shape | several directories (Номенклатура, Сборочные единицы, Свойства), each a tree of groups over a table | one package folder: `registry.json` (kinds, sets, properties, units, folders, families, systems), one file per record, overlays and rules | **improved**: one portable copyable package, diffable files |
| Record identity | automatic numeric `ID` and a `GUID`; the tree group is a second location | `ItemId` (`package-serial`) owned by the package block, slug inside its kind, one folder row | **kept** our stable id; no GUID because the package travels as a folder |
| Record fields | `Название`, `Тип материала`, `Артикул`, `Ед.изм.`, `Цена`, `Сорт.`, `GUID`, plus a property grid | envelope (id, kind, name, slug, folder, unit, archived, class, appearance, part) and typed properties by slug; article is a reserved property | **improved**: typed properties, no ad-hoc grid; article kept as a property |
| The type of a thing | `Тип материала` / `Тип единицы` selects a class-like row and auto-adds properties | `Kind` composes `Set`s of properties and carries closed `Trait`s; the semantic class is a separate registry row | **kept**: kind says what a record is, class says what the program may do with it |
| A property's definition | user-editable `Свойства` directory: identifier, name, type, list of values, tuple (cortege) and value set; system rows locked | `Property` rows in the package registry with typed values (length, number, count, bool, money, text, enum, set, ref, rule, date, colour, asset); a `Set` is also a UI template: the card applies its defaults to empty fields, asks before overwriting differing filled fields and can save the current record's values as a new `Set` in the writable package | **kept** typed vocabulary; **refused** the tuple-of-properties mechanism as data (a named combination is a record via `Ref`); **allowed** applying/saving a property set as a UI template (O53) |
| A workshop's own property | any user row prefixed `u`; attached per record | a property row in the workshop's own package; kinds cite it through sets | **improved**: shipped as data, versioned in the package |
| Values of a list / set | `Перечисляемое` and `Множественное` value lists in `Свойства` | `Enum` and `Set` property modes; a set is a list of values of the property's own type | **kept** |
| Units | `Ед.изм.` chosen per record (`шт.`, `п/м`, `м²`) | `Unit` registry rows by quantity and scale; the record's unit must agree with its kind's `PriceUnit` | **improved**: one base integer, one conversion place |
| A kind's groups | folder tree of material/assembly groups in the directory window | folder rows a workshop authors; filing is data, never read by consumers | **kept** as data, **improved** with the in-window authoring |
| The model file | `K3File` / image / `Файлы` property naming a path on the filesystem, and a separate macro file | `PartRef` (`parts/<path>` + content hash) inside the package; a record may name none; `Asset` for pictures/textures | **improved**: relative path and hash, copies with the package; **kept** a model is optional |
| Price | `Цена` on the record, per its unit; cost algorithms and coefficients applied at order calculation | record's own `Price` (amount, currency, source, date); supplier quotes/stock in overlays keyed by source; the order package reads the record's own price | **kept** per-record price; **improved** provenance and multi-source quotes; **refused** cost algorithms as macros |
| Markup and waste coefficients | `PriceCoeff` (ID 17) and `WasteCoeff` (ID 44) properties multiplied into the price | not properties of a record; a workshop's own coefficient belongs to the price report/standards, not smuggled into a price value | **refused** on the record (the price is what a supplier asks); **open** where the workshop keeps them |
| Price and quantity calculation | algorithms per `FurnType` selected in defaults, computable by macros (`SumCost`, `SumChildren`, …) | no macro engine: the order package derives columns from traits, rules and the record's properties; one deterministic table per table name | **refused** arbitrary macros; **improved** repeatable published tables |
| The article | `Артикул` field per record; supplier matrices per variant use separate records with their own article | `article` is a reserved property slug; a bought system is one record with axes and a variant matrix overlay | **improved** (O40): the prior art's 599 records with a size in the name are the cost we avoid |
| Selection of hardware | type (`FurnType`) decides the algorithm; hardware chosen by a type and properties, hinges as sets of cup/plate/cap chosen by supplier properties | mechanism = class + hardware rule table over build numbers; fields name records and counts; a mechanism with one record uses the same path (O32) | **kept** the system-of-parts idea; **improved** it as data rows, not code |
| Placement of an accessory | four commands — on a panel face, on an edge, in a niche, by shift vector — selected by an `AccPlace` attribute on the record | `Attach` trait (`face`, `edge`, `niche`, `underside`, `free`) on the class row; the insertion arm clings to that surface and refuses another in words (O31) | **kept** the four gestures; **improved** the surface is a class trait, not a per-record attribute |
| Length of purchased linear stock | a profile/rail is cut by the program from the opening it is placed in; purchase length enters only price/order | `bar`/profile records are bought linear stock; the order package cuts the instance's box to length, charges the record's cut multiple, and the price comes from the record's metre price (O17) | **kept** application-driven length; **improved** one explicit cut-multiple property |
| Placement recipe of a system | the accessory's placement kind and properties drive a macro that builds its parts (baskets, dryers, pantographs) | a class's `Attach` plus a hardware rule table answer which records and how many, in field order | **kept** the lookup; **refused** macros as the construction language |
| Specification | `Сводная спецификация` with tables for products, long stock, assembly units, rails, facades, panels with/without banding | the order package's published tables: `parts`, `fittings`, `banding`, `contours`, `facades`, `joints`, `machining`, `nodes`, `products`, `materials`, `sheets`, `classes`, `properties` | **kept** the report's facts; **improved** one stable schema with units and keys (ADR 0193) |
| Order cost | `Стоимость заказа` sums products, long stock and services using per-type algorithms and coefficients, or a catalogue price for a standard product | the package prices each part/fitting from the record's price and quantity, with provenance; no service lines or macro cost algorithms yet | **kept** sum of parts; **open** services and workshop coefficients; **refused** hidden per-type algorithms |
| Read/write access to the base | an SQL-like database behind the application; reports query it directly | flat folder packages with atomic per-file writes, one writer lock, a manifest that moves the revision and a per-package index for the poll | **improved** no server, portable packages, reviewable diffs |

**Questions only the owner can answer** (also in `plan/notes/O34.md`): where workshop markup and
waste coefficients live (a standards package, a price-report setting, or nowhere yet); whether
services (cutting, edge-banding, assembly) are order rows; whether the prior art's "cut by opening"
length may also size an inserted rail from the niche without a typed length (partly O31's niche
clamp). A supplier's naming groups import as folders (`§8`, O42).

## 19. Open questions

1. Who allocates a package's `id` block: the catalogue application, a registry file, or a range the
   workshop reserves? Two workshops extending the same supplier package must not collide.
2. Localisation of names, labels and finish facets: one string per record now, a table of translations
   later, or never.
3. Textures: an `Asset` inside the package answers where the file lives (§5.5); which of the two a
   surface draws — the record's own picture or the render material it names (§7) — is still open.
4. Grain direction, sheet nesting and stock accounting are properties of a board and rules of the
   cutting plan; their shape is not fixed here.
5. Multi-user editing: the same folder behind a lock with one writer, or a small server behind the same
   port.
6. Importers beyond CSV: Excel, 1C and a supplier's API each need an owner decision on where the
   adapter lives.
7. Whether the furniture-series catalogue is a package of this catalogue or a sibling catalogue that
   references it (the owner leans to a sibling that depends on the nomenclature).
