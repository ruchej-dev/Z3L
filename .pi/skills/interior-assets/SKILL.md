---
name: interior-assets
description: "Author an interior asset in the workspace library, file it in a semantic folder, instantiate it as a shared origin-zero part, and promote or link it to a nomenclature item so the order package counts the commodity. Use when saving a chair, sink, lamp or decor prop, editing an asset record, placing an asset instance, or promoting an asset to the catalogue."
license: MIT
compatibility: pi
metadata:
  audience: agents
  workflow: interior-assets
---

# An interior asset is one origin-zero model and a link

## Execution contract — read before saving an asset

1. Confirm the intended result: reusable interior-library asset, catalogue commodity, or ordinary scene node. These are different records and must not be conflated.
2. Inspect the current selection, ownership, geometry and class. Never include cameras/lights or silently change the source scene while extracting an asset.
3. Read the live asset schema and validation path before creating or editing records. Do not invent folder fields, ids, package links or promotion behavior.
4. Verify the saved part, library record, thumbnail and instance resolution independently. A successful file write alone does not prove the asset can be placed or counted in an order.
5. Ask before promotion, relinking existing instances, deleting/replacing an asset, or changing a shared catalogue item.

An interior asset is a prop or a fixture the workshop *places*, not a record the workshop buys:
the library lives beside `settings.json` and `nomenclature/`, in `interior/` (N45, ADR 0367). Its
geometry is one part document under the same contract a catalogue part obeys
(`crates/project/src/part.rs`), and a scene instance names it through an ordinary `Instance` node
whose `ItemId` sits in the reserved `ItemId::INTERIOR_PACKAGE`. The document format does not move
and four placed chairs share one resolved part document.

```text
<workspace>/
  interior/
    library.json       version, next serial, semantic folders and asset records
    parts/<name>.z3l   one origin-zero part document per asset
    thumbs/<name>.png  the optional thumbnail a card draws
```

The code is in `crates/catalog/src/interior.rs` (record, folders, validation, store, promotion),
`crates/model/src/project/asset_part.rs` (`Project::extract_part`, `Project::relink_instances`),
`crates/engine/src/parts.rs` (an asset id resolves its record's part) and
`app/src/interior_assets.rs` (the shell's save and promote flow).

## 1. Save a selection as an asset

Select the node or nodes in the scene, name the asset and choose a semantic folder. The shell:

1. reduces the selection to its top-most geometry nodes (root, cameras and lights are not part of
   an asset);
2. calls `Project::extract_part`, which copies them with fresh ids, rebases the union of their
   world bounds so its minimum corner is the part root's origin, and lifts the first node's contact
   plane into the part root's frame;
3. checks the result with `project::check_part` (one root, no camera, no light, no active camera);
4. writes the part and the optional thumbnail first and `library.json` last through
   `InteriorStore::save_asset`.

The record carries the metadata a card and an instance read: `folder`, `class`,
`contact_planes` (each including its `cutline`), `render_material`, optional `thumbnail`, the `part`
(`PartRef`: relative path, content hash, fallback bounds) and an optional `linked_item`.

The starter semantic folders are `seating`, `tables`, `lighting`, `fixtures`, `appliances`,
`decor`, `textiles` and `other`; a folder row may have a parent and the tree is checked for
missing parents, cycles and depth. Every write validates the whole library before touching the
file, and a bad record, an unsafe path, a missing part, a hash that moved or an unknown schema
version is a named `InteriorError` refusal.

From the command line:

```sh
z3l assets save scene.z3l --node 12,14 --name "Chair" --folder seating
z3l assets list --folder seating
```

## 2. Instantiate the asset

Inserting an interior asset is the same `catalogue.insert` command as a catalogue record: the
asset's id goes in `item`, its class is taken from the record and its contact plane set is used
when the caller does not pass `contact_planes`, and the part's recorded bounds become the placeholder box. The insertion arm
and the tool card offer both catalogue records and interior assets; the asset section in the scene
tree has an **Insert** button that arms the tool with one asset.

The resolver reads the asset's `PartRef` from the library snapshot and opens the file through the
`PartSource` port. A scene with four instances of one asset resolves one part document shared by
all four; editing the asset's part file changes all four at the next library reload.

```jsonl
{"command":"catalogue.insert","params":{"parent":1,"item":"4043309056-1","placement":{"translation":[0,0,0],"rotation":[0,0,0,1]}}}
```

Illustration only: discover the actual asset id, parent and placement. If contact placement is
intended, read `.pi/skills/interior-placement/SKILL.md` before using free placement.

## 3. Promote or link the asset to a nomenclature item

A pure interior asset is a placed prop and adds no order line. Promoting it makes it a bought
commodity that shares the same part document:

- **link an existing item** (`--item <item-id>`): the record must exist in a connected package; if
  its part hash differs from the asset's, the asset's bytes are copied into the package's `parts/`
  and the record is pointed at them;
- **create a new item** (`--package <folder> --kind <slug> --name <text> --slug <code>`): a new
  record is written into that workshop package with the asset's class and render appearance, and
  its part is the same bytes (an identical file already in the package is reused by hash).

`InteriorStore::promote` writes the package first and sets the asset's `linked_item` last. After a
promotion the shell reloads the catalogue snapshot and dispatches `catalogue.relink`
(`{"from": <asset-id>, "to": <item-id>}`), which points every scene instance naming the asset at
the commodity in one revision and one undo entry. Instantiating a linked asset afterwards names the
commodity directly.

The order package writes a `fittings` line for a catalogue instance whose class buys by the piece
(`Supply::BuyPiece`), so the promoted sink is counted and priced while an interior-only asset,
which names no catalogue record, stays a node row with no order line.

```sh
z3l assets promote 4043309056-1 --package shop --kind sink --name "Sink 600" --slug sink-600
z3l assets promote 4043309056-2 --item 7-1
```

## 4. UI and audit

The scene tree's **Interior assets** section draws the save row (name, folder, *Save selection*),
the semantic folder filter, the asset list with *Insert* and *Promote…*, and the inline promotion
form (package, kind, name, code, *Promote* / *Cancel*). Every action is view state or a shell
request: saving and promoting write workspace files, never a document revision; only
`catalogue.relink` touches the document and it is one undo entry.

## 5. Verify

```sh
cargo test -p catalog --lib interior
cargo test -p model --lib asset_part
cargo test -p engine --test interior_assets
cargo test -p export --lib an_interior_only
cargo test -p app --bin z3l interior_assets
cargo test -p ui --lib the_interior_asset_section
cargo xtask ui-rules
cargo xtask skills
cargo xtask ci
```
