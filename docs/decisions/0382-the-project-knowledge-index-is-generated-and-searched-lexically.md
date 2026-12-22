# 0382. The project knowledge index is generated and searched lexically

- Status: Accepted
- Date: 2026-12-21

## Context

The tree records what exists in several registers that do not know each other: the engine command
registry, the semantic class table, `plan/map.md`, the decision records, the domain chapters and the
skills. An agent missed an existing mechanism because finding it meant guessing which register to
grep, and the owner asked for a persistent project knowledge base without embedding services or a
network dependency.

The facts are already in the repository and carry their own paths, so a second hand-written inventory
would only drift from them. The useful index is one generated from those registers, checked by the
gate, and searchable by plain words against its anchors and the entry's own source.

## Decision

- **One generated index.** `xtask/src/kb.rs` builds `docs/knowledge/index.md` from:
  the command registry (`crates/engine/src/commands.rs` resolved through `xtask/src/inventory.rs`
  and labels read from `crates/text/src/messages.rs`), the class rows of
  `docs/domain/classes.md` §7 (the document the model test checks row for row against
  `crates/model/src/class.rs`), the rows of `plan/map.md`, every ADR file in `docs/decisions/`,
  every domain chapter and its `##`/`###` headings, and every Markdown skill or reference under
  `.pi/skills/`. Each entry carries a stable anchor (`command:<id>`, `class:<code>`,
  `map:<feature-slug>`, `adr:<number>`, `domain:<file>` or `domain:<file>#<heading-slug>`,
  `skill:<relative-path>`), a title and a source path.
- **The gate checks it.** `cargo xtask kb --check` regenerates the expected index from the current
  tree and compares it with the checked-in file; it is a step of `cargo xtask ci`. A missing index, a
  new command, class row, map row, ADR, domain heading or skill, or a renamed one fails with a
  sentence naming the missing and unknown anchors and `cargo xtask kb --write`. Prose inside a row,
  chapter or skill does not change the index, because the lookup reads the source when asked.
- **Deterministic lexical lookup.** `cargo xtask kb <words…>` reads the checked-in index, drops
  common question words, splits terms on non-alphanumeric characters, scores each entry by term
  occurrences in its title, anchor, paths and its own source context (the map row line, the class
  row line, the ADR file, the domain section or the skill file), and prints a ranked list with the
  anchor, kind, source path, cited paths and a short excerpt. It is std-only and offline; no
  embeddings or service are used, and vectors are deferred until lexical lookup proves insufficient.
- **The procedure is a skill.** `.pi/skills/project-knowledge/SKILL.md` says to consult the lookup
  before building and to regenerate the index after adding an entry; `AGENTS.md` §1 points to it
  beside the prior-art and nomenclature corpora.
- **No document or runtime change.** The index is a repository document; `xtask` gains one module
  and one host command, and the product crates are untouched.

## Consequences

- An agent or a person finds the room shell, the contact-plane mechanism, a primitive, a class row,
  an ADR or the skill for a procedure from one query with file and document citations.
- Every change that adds a capability, class or map row must run `cargo xtask kb --write` and commit
  the regenerated index; the gate names the missing anchors when it is forgotten.
- The lookup is lexical and deterministic on this machine, with no ranking model and no network.
