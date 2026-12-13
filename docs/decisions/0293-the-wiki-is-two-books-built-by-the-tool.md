# 0293. The wiki is two books, written in the reader's language and built by the tool

- Status: Accepted
- Date: 2026-12-13

## Context

The tree explains itself in three ways, and none of them answers "how does this work": `docs/domain/`
states the domain as prose, `docs/decisions/` states why one choice beat another, and the crate doc
comments state what a module is for. A person entering the project — the owner included, who does not
read Rust — has to assemble the answer from all three, plus a walk through the call graph of one
feature, and there is no place that holds the walk once it was made. The owner asked for one, twice:
for the developer, so a newcomer can follow a feature from a click to the code that serves it, and for
the user, so a maker can follow a task.

Two constraints shaped the answer. A chapter cannot be written in reading order: a session has the
material for the niche and not yet for the coordinate frame the niche is measured in, and refusing to
write the second until the first is done loses the material. And the reading surface must be a book,
not a folder — the owner reads it as a sequence, with a sidebar and a next page.

## Decision

**A book is a directory of Markdown chapters whose frontmatter holds the place in the reading order;
`cargo xtask wiki` checks the order and builds the HTML from it.**

- `docs/wiki/<book>/` is one book; `_book.md` names it, every other `*.md` is one chapter, and the
  file's name is the chapter's id. Frontmatter states `order`, `part`, `title`, `status` (`draft` or
  `ready`), and — as a chapter grows — `files:` (the paths it explains) and `requires:` (the chapters
  it stands on). Chapters are read by `(part, order)` and written in any order.
- **A book is written in the reader's language.** This is the one exception to §2's English rule: a
  chapter exists for a person who is not reading the code, and a translation of it would be a second
  book nobody maintains. Identifiers, paths, code samples and ADR titles stay English, so a chapter
  quotes the tree rather than paraphrasing it.
- **Two books, one format.** `dev` explains the program to whoever reads the code; `user` explains it
  to whoever builds furniture. They share the format, the gate and the builder, and neither borrows the
  other's voice.
- **The gate refuses what would make the book lie**, in the sentences `plan/` already uses: a chapter
  with no place in the order or two chapters fighting for one slot, a `requires:` naming no chapter, a
  `requires:` circle, a `files:` path that is not in the tree, a link or an anchor that leads nowhere,
  a `README.md` that no longer matches the frontmatter, and — the rule that keeps the promise — a
  `ready` chapter standing on a `draft`.
- **The build is the tool's, not a second program's**: `cargo xtask wiki build` renders static pages
  into `target/wiki/<book>/` — sidebar in reading order, pager, an index of headings and identifiers —
  with `pulldown-cmark` (MIT, pure Rust) and **no JavaScript**, because a reader must not need a
  runtime the product itself refuses to ship (AGENTS.md §2).

## Consequences

- The HTML is a build product: a chapter is reviewed as a diff of Markdown and the book is
  regenerated, so there is one source and it is the repository.
- A chapter is a committed file with a place, so the book's coverage is visible: `plan/` says what is
  built, the wiki says what is explained, and the drafts are the gap between the two.
- `cargo xtask ci` gained the `wiki` step: a broken book blocks the merge the way a broken plan does.
- Writing a chapter is a task of its own in `plan/BACKLOG.md` (P35), one per batch of chapters, so the
  work is ordered and visible rather than done in a session's spare time.
- The cost: two books to keep true as the tree moves. The `files:` hints and the `ready` status are
  what make a stale chapter a gate failure rather than a surprise for the next reader.
