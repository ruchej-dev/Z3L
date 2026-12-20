# 0367. An interior asset is an origin-zero part in the workspace library

- Status: Accepted
- Date: 2026-12-20

## Context

The interior props and fixtures a scene places — a chair, a sink, a pendant, a vase — were raw mesh
objects with duplicate copies at grid coordinates. A workshop wants one model per kind at the world
origin, filed by meaning, with its class, contact plane and render material beside it, and a placed
copy that names that one geometry instead of carrying a copy of it. A bought commodity such as a
sink also has to become a nomenclature item so an order counts and prices it, while a decor prop
stays a placed object and adds no order line.

The tree already had two pieces this rests on: a part document is a scene file under a narrow
contract with a root container, no camera and no light (ADR 0149), and a scene node may be an
instance of a catalogue item whose geometry is derived, never copied. The nomenclature directory,
however, is what a workshop *buys*: a package is a unit of supply, price and stock, and an interior
prop has none of those facts.

## Decision

**The workspace has its own interior asset library, beside the nomenclature directory and separate
from its packages.** It lives in `interior/` beside `settings.json`: `library.json` holds the
semantic folders and one record per asset, `parts/` holds one origin-zero part document per asset,
and `thumbs/` holds the optional thumbnail.

**An asset id is an `ItemId` in the reserved interior package.** The package number sits in the
reserved top nibble and is distinct from the plain boards and the temporary edge bands. A scene
places an asset with the ordinary `Instance` node, so the document format does not move and four
instances of one asset resolve one shared part document through the `PartSource` port.

**An asset record carries the metadata a card and an instance read:** the semantic folder, the
class, the optional contact plane with its cutline, the optional render appearance, the optional
thumbnail, the part reference (path, content hash and fallback bounds) and an optional linked
nomenclature item. Saving a scene selection extracts the top-most geometry nodes into a fresh part
document at the origin (`Project::extract_part`), lifts the first node's contact plane into the part
root's frame, checks the part contract and writes the part and the thumbnail before `library.json`.
The library is validated as a whole, and a broken record, unsafe path, missing part or moved hash
is a named refusal.

**A pure interior asset adds no order line; a promoted commodity does.** `InteriorStore::promote`
either links the asset to an existing nomenclature item or creates one in a workshop package, and in
both cases the item shares the same part document: the asset's bytes are copied into the package's
`parts/` under a free name (reusing an identical file by hash) and the record hashes the same
bytes. The asset records the item id, and `catalogue.relink` points the scene's instances from the
asset id at the commodity in one revision and one undo entry. The order package writes a `fittings`
line for a catalogue instance whose class buys by the piece (`Supply::BuyPiece`), so the promoted
sink is counted while an interior-only asset, naming no catalogue record, stays a node row.

**The interface has one asset section in the scene tree.** It saves the selection, filters by
semantic folder, inserts an asset through the existing insertion tool and offers an inline
promotion form. Saving and promoting are shell workspace operations; only the relink is a document
command.

## Consequences

- The document format does not change: an interior asset is an ordinary instance whose id happens
  to be in the reserved package, so picking, selection, gizmos and undo need no new node kind.
- A part document's root may carry a contact plane but no product class: the class travels on the
  library record, and an instance of a catalogue product is allowed a product class without an
  editable envelope of its own.
- The library is a workspace resource like the render material library: saving or promoting it
  swaps a snapshot into every tab and moves no document revision.
- A promoted item and the asset duplicate one part file by content hash; the library is not a
  package and does not travel with one, so the copy is the price of a portable package.
- A thumbnail is stored and validated but the editor does not generate one from a render; a later
  step may fill it.

## References

- ADR [0149](0149-a-catalogue-part-is-a-document-and-the-scene-holds-an-instance-of-it.md),
  [0362](0362-a-contact-plane-binds-an-asset-to-an-opposing-host-face.md),
  [0365](0365-a-contact-cutline-derives-a-cutout-on-its-host-panel.md),
  [0361](0361-a-class-names-the-contact-surfaces-it-stands-on.md).
- `crates/catalog/src/interior.rs`, `crates/model/src/project/asset_part.rs`,
  `app/src/interior_assets.rs`, `.pi/skills/interior-assets/SKILL.md`.
