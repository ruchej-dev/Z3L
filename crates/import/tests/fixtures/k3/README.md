# K3 fixtures

Three projects made by K3-Mebel PKM 7.6.1289, kept so the reader in `crates/import/src/k3/` is
tested by the gate on any machine rather than only on the one that holds the shop's folder. They are
the owner's own files, used as test data and nothing else: no part of them is shipped, read at run
time, or treated as a format we write.

| File | SHA-256 | What it is |
|---|---|---|
| `215.k3` | `a76d5143eba04b36027e9b190bb18a80a35b4e6e0d45a61db828fab91778b3cb` | a 100 mm cube with a 40 mm through hole — one block, one instance, closed |
| `Накладная.k3` | `1d96f6d787b3a7f39060fccf0a7112646f62b1de56aae54933236fe21efef9c4` | a furniture hinge — seven blocks, eight instances, open shells |
| `214.k3` | `cab4182b3b0cdc0d78a1d3c405c1c63bad2e1f17dfaef95157e6db07c29233d3` | a kitchen cabinet — 31 blocks, 55 instances, seven panel containers, 32 guide lines |

The numbers a reader must reproduce from them are in `docs/domain/k3-file.md` › *What the three
fixtures hold*. A change that moves one of those numbers is a defect.

The originals and the research that decoded them are in `docs/research/k3/`.
