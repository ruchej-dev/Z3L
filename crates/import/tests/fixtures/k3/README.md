# K3 fixtures

Six projects made by K3-Mebel PKM, kept so the reader in `crates/import/src/k3/` is
tested by the gate on any machine rather than only on the one that holds the shop's folder. They are
the owner's own files, used as test data and nothing else: no part of them is shipped, read at run
time, or treated as a format we write.

| File | SHA-256 | What it is |
|---|---|---|
| `215.k3` | `a76d5143eba04b36027e9b190bb18a80a35b4e6e0d45a61db828fab91778b3cb` | a 100 mm cube with a 40 mm through hole — one block, one instance, closed |
| `Накладная.k3` | `1d96f6d787b3a7f39060fccf0a7112646f62b1de56aae54933236fe21efef9c4` | a furniture hinge — seven blocks, eight instances, open shells |
| `214.k3` | `cab4182b3b0cdc0d78a1d3c405c1c63bad2e1f17dfaef95157e6db07c29233d3` | a kitchen cabinet — 31 blocks, 55 instances, seven panel containers, 32 guide lines |
| `1.k3` | `05867ff7e0e42d465b6ab4831c314bef5be2b707cb43d53aacb0123bd2d14ffa` | a room and seven products in it — eight roots, the room a node type this build keeps opaque, the products holding eighty-six boards between them |
| `1-74.k3` | `c515244ffa72bfe3a81b4c9ace9351fe579c61c004f4fdc7cc8cd639ad4698e5` | a 7.4.1659 project of 1 November 2018 — one carcass object with an upright, a shelf and two confirmats, six blocks, two boards, its unit blocks tagged `00 01 00 00` where the 7.6 samples write `ff f2 ff 00` |
| `80_7.k3` | `c259248315532077b793924eae01322daff1d161e9fb228ce81a22c280df6e54` | a wardrobe written by K3 8.0.1093.25324 — every string in UTF-16LE, 70 named chunks, 661 elements; the geometry pool is not read yet (K26) |
| `misnamed.k3` | `ccdfbe02ab31a9b97e5283d95a83f713e95a55456ab098575761e34a2d80aa30` | `214.k3` with two element names changed in place: the group `Корпус прямой` reads `81_1` and the shelf `Полка` reads `Стол` — the fixture for geometry-derived names with the source word kept (I8) |

The numbers a reader must reproduce from them are in `docs/domain/k3-file.md` › *What the
fixtures hold*. A change that moves one of those numbers is a defect.

The originals and the research that decoded them are in `docs/research/k3/`. The owner's files that
are too large to be fixtures — `72.k3`, `72_2.k3` and `3.k3` — sit in the gitignored `local/k3/` at
the root of the checkout, which is where a session opens them.
