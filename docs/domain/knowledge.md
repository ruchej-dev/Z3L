# Furniture Knowledge Base

Status: domain specification. The Furniture Knowledge Base is the compact, machine-readable body of
construction knowledge the assistant reads on demand (J55). It is separate from the domain guide
and from the workflow skills: the guide says what the program is, the skills say the order of a
procedure, and the knowledge base says how furniture is composed, what this build actually
supports and how a result is verified.

Related documents:

- [Products](products.md) — product frame, envelope, niche and filling.
- [Panels and edge banding](panels.md) — panel frame, stances, sizes, banding, trims, profiles and
  bends.
- [Semantic classes](classes.md) — the class registry, traits and fitting families.
- [Processing and rules](technology.md) — machining, derived holes and rule tables.
- [Fasteners](fasteners.md) — connections, joints and the fastener domain.
- [Prototypes](prototypes.md) — the prototype mechanism and what is not built yet.

Related decisions: [0215](../decisions/0215-the-domain-is-taught-and-a-construction-is-composed.md),
[0411](../decisions/0411-furniture-blueprint-validation-is-programmatic-and-read-only.md),
[0413](../decisions/0413-assistant-preview-images-turn-caps-and-bounded-context.md).

## 1. What it is

- **One source per fact.** Facts the domain guide already states — words, worlds, build order,
  frame shapes, stances, classes, units, sides, placements, aiming and checks — are referenced by
  `guide_keys` and never copied into a topic. Construction rules that exist only in the skills or
  the incident analysis live in the base as the single source.
- **Stable topic ids.** Every topic has a dotted id `<category>.<name>` in one of the five expert
  directions: `semantics` (drawing and construction semantics), `geometry` (furniture geometry
  rules), `construction` (carcass, shelves, fronts, drawers, mezzanines, plinth, rails, back
  panels, materials, hardware, joints, gaps), `capabilities` (what this build can do and the
  pipeline limits) and `verification` (inspect, pre-build and post-build gates).
- **Concise cards.** A topic carries a title, one-sentence summary, a short list of rules, the
  class codes and command ids it ties to, the guide keys and `WorkshopProfile` fields it reads,
  real repository source paths and related topic ids. A card is bounded to 4 KiB; the index to
  6 KiB.
- **Honest capabilities.** The base names the real commands and states the absent ones: there is
  no `drawer.create` or `mezzanine.create` command, and the prototype expander, card and library
  are not built. A fitting is created from a fitting catalogue record with
  `catalogue.fitting.create`. A limitation is reported as `fitting_not_modelled` or a blocking
  question, never filled with an invented command or class.
- **Read-only lookup.** `knowledge` answers the index when no topic is named, one card for a
  known topic, and a readable refusal naming the known ids for an unknown topic. It takes no
  document, writes nothing, moves no revision and leaves no undo entry in Plan and Build. The same
  lookup is reachable from the MCP server, the attached window channel, the chat wire and the CLI
  `z3l knowledge [<topic>]`.

## 2. Topic register

The machine-readable source is `crates/engine/src/knowledge.rs`; this table is the human index.

| Category | Topics |
|---|---|
| `semantics` | `semantics.drawing`, `semantics.status-ledger` |
| `geometry` | `geometry.product-frame`, `geometry.panels`, `geometry.niche-fill`, `geometry.bodies`, `geometry.profiles-and-plinth` |
| `construction` | `construction.carcass`, `construction.shelves`, `construction.fronts`, `construction.drawers`, `construction.mezzanines`, `construction.plinth`, `construction.rails`, `construction.back-panels`, `construction.materials`, `construction.hardware`, `construction.joins`, `construction.gaps-and-standards` |
| `capabilities` | `capabilities.status`, `capabilities.recipes` |
| `verification` | `verification.inspect`, `verification.pre-build`, `verification.post-build` |

## 3. Prompt hygiene

The assistant's base system prompt carries the domain guide, the command catalogue, the
instructions and only the five furniture workflow skills (`image-brief`, `furniture-blueprint`,
`furniture-components`, `furniture-validation`, `cad-execution`), shortened to reference topic ids
instead of repeating rules. The four render/material skills (`scene-clean-materialize`,
`visual-render-check`, `material-authoring`, `material-library`) are not embedded in every
request; they are served on demand as `skill.<name>` topics through the same `knowledge` lookup.
The base prompt has a byte budget test (`BASE_PROMPT_BUDGET_BYTES`), the embedded skills are
checked to be the furniture five only, and the skill examples use synthetic numbers rather than
the numbers of any real test sketch.

## 4. Tests

- Every topic has a unique stable id under its category, non-empty rules and at least one source.
- Every class code exists in `model::registry()`, every command id in `engine::CommandRegistry`,
  every guide key in `engine::guide()`, every profile field in `WorkshopProfile`, every source
  path in the tree, and every related id in the base.
- A lookup answers the bounded index, one bounded card per topic, and refuses an unknown topic
  with the known ids; the lookup takes no session and never touches a document.
- The embedded skills are only the furniture five, reference real topic ids, carry no real
  test-sketch numbers, and the base system prompt stays within its byte budget.
- The on-demand render/material skills answer as `skill.<name>` topics within their budget.
- The Furniture Benchmark under `app/tests/recipes/benchmark/` executes those topic-backed checks
  headlessly with fixtures and expected JSON (J56); every new failure becomes a fixture and the
  cheapest proving fix (program check, then skill rule, then example), as
  `docs/research/furniture-benchmark-J56.md` records.
