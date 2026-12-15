# The wardrobe recipe

The first furniture build an agent is measured against (J13): one hinged wardrobe, written as one
recipe, so the same numbers are a test rather than a conversation. The owner's words:

> распашной шкаф ш800 в2200 г460. Фасады в кромке 2мм. Сверху антресольная полка 360мм. У шкафа две
> секции: справа 5 полок, слева штанга под одежду. Крыша накладная. Дно опорное. 4 ножки высотой
> 50мм, диаметром 60мм.

Later decisions from the same conversation: the doors are **overlaid**, the legs and the rail are
**bought catalogue records** (`1-301`, `1-402`) placed with `catalogue.insert`, and every part is
banded on its **visible ends**, with 0.5 or 1 mm edge — whichever the workshop stocks.

## The files

| file | what it is |
|---|---|
| `wardrobe-800x460x2200.prompt.md` | the same job as a person words it: the title, the two sentences the owner gave, and every number read out of them — this is the text an agent is handed |
| `wardrobe-800x460x2200.jsonl` | the recipe: 38 commands, one per line, one batch and one undo entry, each creating line named so a later line can refer to what it made |
| `wardrobe-start.z3l` | the scene it starts from: an empty document with the product frame (id 2) already made |
| `empty-scene.z3l` | the document `wardrobe-start.z3l` was made from, kept so the frame can be re-made |
| `catalogue/` | the workshop directory a test — and a person — points the program at: one package `workshop` with the vocabulary, twenty records, four part documents and the System 32 rule (O35, O38, O39) |
| `standards.json` | the same workshop's numbers, with the factory's two blanks — «Наколка» and «Конфирмат 7x50» — so the drilling card has presets to apply (O38) |

**A line names what it makes.** Every creating line carries `"as": "<name>"`, and a line that needs
that id writes `{"$ref": "<name>"}` in its place: `panel.edge_banding.set` bands the panel its own
line above made. The engine resolves the name while the batch runs (J18, ADR 0214), so the recipe
holds no document ids and builds into a scene that already holds parts. The one literal id left is
`"parent": 2`, the product frame: a recipe cannot make its own product (J17).

## Running it

```sh
mkdir -p /tmp/verify/z3l && cp -r app/tests/recipes/catalogue /tmp/verify/z3l/nomenclature
XDG_CONFIG_HOME=/tmp/verify target/debug/z3l run app/tests/recipes/wardrobe-start.z3l \
  --commands app/tests/recipes/wardrobe-800x460x2200.jsonl --out /tmp/wardrobe.z3l
XDG_CONFIG_HOME=/tmp/verify target/debug/z3l query /tmp/wardrobe.z3l parts
```

`--dry-run` plans all 38 steps and writes nothing. The catalogue is a fixture because the ids in a
recipe name records of one package: `1-2` is the board, `1-3` the back and `1-103` the edge here,
and the machine's own workshop package names other rows with the same numbers.

## The nomenclature base

`catalogue/` is a whole workshop, not only the rows the wardrobe names: one package, `workshop`, with
the vocabulary (`registry.json`), twenty records, four models and one rule. It is the fixture the MCP
scenarios copy, and it is what a person copies into the settings folder to try the editor against a
stocked workshop:

```sh
mkdir -p /tmp/workshop/z3l
cp -r app/tests/recipes/catalogue /tmp/workshop/z3l/nomenclature
cp app/tests/recipes/standards.json /tmp/workshop/z3l/standards.json
XDG_CONFIG_HOME=/tmp/workshop target/debug/z3l             # the editor, on this workshop
XDG_CONFIG_HOME=/tmp/workshop target/debug/z3l catalogue   # or the catalogue window alone
```

Use a scratch `XDG_CONFIG_HOME` and never your own: the editor reads that folder as its workspace,
so copying into `~/.config/z3l` replaces the workshop you work in.

| id | record | kind |
|---|---|---|
| `1-2`, `1-4`, `1-5`, `1-6` | chipboard 18 white, 16 white, 10 white, 18 oak | chipboard |
| `1-3` | HDF back sheet 4 mm | fibreboard |
| `1-101`, `1-103` | ABS edge 2 mm oak, 1 mm white | edge-banding |
| `1-201`, `1-202` | 4 mm kerf blade, 6 mm straight bit | saw-blade, router-bit |
| `1-205`, `1-206`, `1-207` | Ø5, Ø7 and Ø8 twist drills at 118° | drill |
| `1-301` | adjustable leg 60 x 60 x 50 | component |
| `1-302` | dowel 8 x 30, **no model** | fastener |
| `1-303` | confirmat 7 x 50, model drills Ø7 through | fastener |
| `1-304` | hinge 35, model drills Ø35 x 13 | component |
| `1-305`, `1-306` | runner 450, handle 128 | component |
| `1-401` | chrome hanging pipe 25 | bar |
| `1-401` | chrome hanging pipe 25, 2 m stock | bar |
| `1-402` | hanging rail 25 × 373 | bar |
| `1-501` | hanging rail assembly | assembly |

The four models under `packages/workshop/parts/` are drawn simply: a cylinder for the confirmat,
boxes for the hinge, the runner and the handle. A model's line of
drilling runs along its local `-Z`, so a placement whose `+Z` is the face normal drills into the
board it hangs on; the confirmat and the hinge carry one, the runner and the handle do not, and the
dowel has no model at all — a record with no model drills nothing (O39, ADR 0272). `standards.json`
names the two drills as the blanks a factory drills by: «Наколка» is Ø7 through, «Конфирмат 7x50»
is Ø7 blind 12 into the near board and Ø5 blind 10 into the far one (O38).

The package is generated, because a part document is a scene container and a record names the hash of
its bytes:

```sh
cargo test -p app --test make_catalogue -- --ignored
```

`app/tests/make_catalogue.rs` writes `directory.json`, the manifest, the registry, the rule, the four
part documents and every record, then reads the base back through the reader the program uses. Two
tests that do run with `cargo test` guard the checked-in copy: the base reads with its twenty records
and four parts linked to their exact bytes, and `standards.json` is one this build accepts.

## The numbers

Millimetres, in the product's own frame: the envelope is `[0..800] × [0..460] × [0..2200]`, and the
depth includes the overlaid fronts, so the carcass is 442 deep and the back sheet takes 4 of it.

**The two units of one command.** A recipe line carries `nominal_size` as `Length` — integer
micrometres — and `placement.translation` as `[f64; 3]` **millimetres** (`crates/model/src/placement.rs`
is where placement coordinates meet floating-point millimetres); the typed create spells the same pair
`length` and `width` in micrometres and `at` in millimetres. The JSON schema states neither, so a
recipe that writes micrometres in both is a wardrobe a thousand times its size: measured on
2026-11-21, 2200 mm became 2 200 000 mm, `query diagnostics` said nothing (X116) and the render asked
for a 3 585 601 mm camera distance. Every recipe here writes sizes in micrometres and positions in
millimetres (X115).

| part | size | position | class |
|---|---|---|---|
| Дно опорное | 800 × 438 × 18 | z 50..68, the sides stand on it | 10.11 |
| Стойка левая / правая | 2114 × 438 × 18 | left is `+X`: 782..800 / 0..18, z 68..2182 | 10.10 |
| Крыша накладная | 800 × 438 × 18 | z 2182..2200, over both sides | 10.11 |
| Перегородка | 1736 × 438 × 18 | x 391..409, z 68..1804, up to the антресоль | 10.10 |
| Антресольная полка | 764 × 438 × 18 | z 1804..1822, 360 clear above it | 10.11 |
| Полка 1..5 (справа, `−X`) | 373 × 438 × 18 | x 18..391, 274 clear apart, the top cell 276 | 10.11 |
| Задняя стенка | 800 × 2150 × 4 | y 0..4, HDF `1-3` | 10.12 |
| Дверь левая / правая | 399 × 2150 × 18 | y 442..460, z 50..2200, 2 mm gap; left is x 401..800 | 10.20 |
| Ножка 1..4 | Ø60 × 50 | inset 60 from the carcass edges | — |
| Штанга | Ø25 × 373 | axis y 223, z 1700, in the left section x 409..782 | — |

The five right-hand cells are one clear opening each, by the domain rule that a quoted spacing is the
opening between two surfaces, not a pitch between centres: 1646 mm of space over six cells gives
274, and the last cell takes the 2 mm the division leaves.

A panel's local frame has its zero at the minimum corner, the plate in XY and the thickness along
`+Z`, so a part stands up by a turn of that frame. The twelve carcass boards do not write that turn:
they name their type and their base corner — `panel.create.standard` — and the command answers the
stance of the class (`crates/model/src/panel_type.rs`, ADR 0105): `shelf` is the horizontal board
under the frame it carries, `post` the upright whose thickness runs along `+X` (`rotation_y(-90°)`,
which puts the board's zero corner at the **bottom**; a `+90°` turn hangs the origin at the top of
the board instead, X117), and `wall` the board in the frontal plane. The three are classes `10.11`,
`10.10` and `10.12`; the doors are `10.20`, which is no stance of the three, so they stay a raw
`panel.create` with `[-0.5, -0.5, -0.5, 0.5]`: length up, width across `+X`, thickness along `+Y`.
`RectEdge::Top` — edge 3, the `+Y` edge — is the one a maker sees on a carcass board, so that is the
edge banded; the doors are banded on all four.

**Left is `+X`.** The front view looks from `+Y`, so what a person standing in front of the piece
sees on their left lies at `+X` (`crates/model/src/side.rs`): the shelves are the right-hand section
(`−X`) and the rail hangs in the left-hand one (`+X`). Writing "left" into a coordinate without that
rule is how the first build came out mirrored (X118).

## What was measured on 2026-11-21

- 38 steps, one undo entry, one write; the run leaves the document at revision 53. Re-measured on
  2026-11-21 after the lines were rewritten to name their nodes: the same ids (parts 3–16, bodies
  17–21), the same revision, and no diagnostic on any part.
- 14 panel parts: 3 × `10.10`, 9 × `10.11`, 1 × `10.12`, 2 × `10.20`; plus the rail `1-402` cut to 373 mm in the cut list and four leg records `1-301` in the fittings table.
- `query parts` reports the sizes above; `query diagnostics` reports no issue on any of the 14 parts.
- The world box of every part was computed from the recipe and checked by hand: the furthest
  coordinate is 2200 mm, nothing lies outside the envelope, and no two parts overlap. The divider
  was shortened to 1736 because a full-height one crossed the антресоль shelf.
- Banding totals 19 edges: 11 × 1 m and 2 × 5.098 m on the doors.
- `z3l render --camera fit` draws it: 800 × 1000 at 24 samples, a closed carcass with two overlaid
  doors, a top that overhangs the sides by nothing and the gap between the doors where it should be.
  The image is not kept in the tree — the command in "What is not verified" below is the record —
  because this project stores no pictures.

## What is not verified, and why

- **Nothing checks a part against its product.** `query diagnostics` answers panel problems only, so a
  part placed kilometres away reports nothing; the only reason the render above is right is that the
  recipe was read line by line (X116). The wardrobe's own failure is the proof: it built, listed and
  passed with every coordinate a thousand times too large.
- **The machine's own workshop directory could not build this wardrobe**: it stocks a 25 mm board and
  a 2 mm edge, so the recipe runs against the fixture in `catalogue/` instead (O15).
- **The recipe cannot make its own product.** The CLI opens the product before it runs the batch, so
  the frame has to exist already; `wardrobe-start.z3l` is that frame (J17).

## The studio still life

`studio/studio-still-life.z3l` is a still life a person opens to judge the render: a 1400 × 800 ×
40 mm oak board carrying three blocks of different sizes and colours, a brass ball, a glass ball and
a walnut vase, seen by an authored camera under a key softbox, a fill and a rim. Its records live in
`studio/library.json`, because a render material is the workshop's and not the scene's.

```sh
mkdir -p /tmp/studio/z3l
cp app/tests/recipes/studio/library.json /tmp/studio/z3l/library.json
XDG_CONFIG_HOME=/tmp/studio target/debug/z3l app/tests/recipes/studio/studio-still-life.z3l
XDG_CONFIG_HOME=/tmp/studio target/debug/z3l render \
  app/tests/recipes/studio/studio-still-life.z3l --out /tmp/studio/still-life.png --studio 30
```

Both files are written by `cargo test -p app --test make_scenes -- --ignored`; review the diff rather
than editing them by hand, because a scene is a binary container whose layout moves with the schema.
