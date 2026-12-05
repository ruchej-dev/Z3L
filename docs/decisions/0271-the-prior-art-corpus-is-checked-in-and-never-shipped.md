# 0271. The prior-art corpus is checked in, and it is read but never shipped

- Status: Accepted; governs `k3Wiki/`, `cargo xtask k3`, `ATTRIBUTION.md` and §4.6 of `AGENTS.md`
- Date: 2026-12-05

## Context

`AGENTS.md` §1 made K3-Mebel's documentation the prior art every domain task reads: what a groove is
in a workshop, which operation stores a tool, what an end treatment's numbers mean. §4.6 ruled that
we study behaviour and look only, and the corpus itself lived **outside** the repository, found by
`cargo xtask k3` through `K3_WIKI_PATH` or a `k3Wiki` folder within a few levels of the checkout.

The owner keeps that corpus himself: the pages of `wiki.k3-mebel.ru` and `wikimacro.k3info.ru`,
collected from the public wikis into one JSON lines file — 806 pages, 4.1 MB, with each page's title,
address and text. He asked on 2026-12-05 that it live in the project, so a session, a worktree or a
second machine does not depend on a folder somebody happened to leave beside the checkout.

The two rules that meet here: the corpus is somebody else's text with no licence stated, and it is
the owner's own collection of public pages. The first forbids shipping it; the second makes keeping
it the owner's call to make.

## Decision

**The corpus is checked in at `k3Wiki/`, it is read by one research command, and nothing of it
reaches the product.**

- **The data, not the tool.** `k3Wiki/` carries `k3_wiki_cache.jsonl` and a `README.md` of ours that
  says what the file is, where its pages came from and how to refresh it. The scraper that built it
  stays outside the repository: this tree is Rust only (§2), and a second runtime for a cache is not
  a cost the project pays.
- **Read by one command, cited by the notes.** `cargo xtask k3` is the only consumer; a task records
  what it learned in `plan/notes/<ID>.md` in our own words, naming the page it came from. The corpus
  is never copied into the program, its data files, its tests, its interface text or its
  documentation, and a page's wording is never reused as ours — that is §4.6, and checking the file
  in changes nothing about it.
- **A row in `ATTRIBUTION.md`.** The corpus is recorded with its source, its publisher and the fact
  that no licence is stated, so a reader of this repository meets the question here rather than in a
  diff.
- **A cache, replaced whole.** The file states when its pages were read; refreshing it is
  re-collecting the two wikis and replacing the file in one commit, never a hand edit of a line.

## Consequences

- A fresh clone, a second machine and every stream worktree now hold the prior art §1 says a task
  reads. `K3_WIKI_PATH` and `--path` still point the command at another copy, so an experiment does
  not edit the checked-in cache.
- The repository carries 4.1 MB of third-party text in its history, permanently. It is public, so a
  reader of the corpus is a reader who can already open the two wikis; the risk is the publisher's
  licence, not secrecy, and the owner accepted it.
- A stale page is a wrong answer with a date beside it: `created_at` is the boundary, and a task that
  leans on a page older than the question says so.
- The clean-room rule keeps its teeth where it matters: what leaves the corpus is our understanding,
  never its words — the same standard `docs/domain/k3-file.md` is written to.

## Related

- [0096](0096-the-file-format-has-no-past-before-the-first-release.md) — the other place where a
  date decides what the tree keeps.
- [0028](0028-the-assistant-is-a-client.md) — the same shape of rule for another input that must not
  reach the document.
