# The K3-Mebel wiki corpus

`k3_wiki_cache.jsonl` is the research corpus `cargo xtask k3` reads: the pages of K3-Mebel's own
documentation, collected by the owner from the public wiki and checked in here so no session depends
on a folder outside the checkout.

This folder holds **one file and this page**. Nothing in the program reads the corpus, no test opens
it, and nothing of it ships with Z3L: it is the prior art a task cites, not a resource.

## What the file is

One JSON object per line. The first line is the manifest — `version`, `created_at` and the page
count — and every line after it is one page:

| field | what it holds |
|---|---|
| `title` | the page's title, in Russian |
| `url` | the page's address on the source wiki |
| `text` | the page's text with the wiki's navigation and service blocks stripped, headings kept |
| `section`, `fetched_at` | the section the page belongs to and when it was read |

Two wikis are covered: `wiki.k3-mebel.ru`, the program's documentation, and `wikimacro.k3info.ru`,
the macro language's.

## How it is read

`cargo xtask k3 <words…>` searches the corpus and cites the page title and its address;
`k3 --titles [word]` lists the pages and `k3 --page <title>` prints one. `K3_WIKI_PATH` and
`--path <file>` still point the command at another copy, so a session can search a corpus this
checkout does not carry.

## How it is used

`AGENTS.md` §4.6 is the rule and this folder does not relax it: the corpus is read for the
**behaviour and the look** of the domain — what a groove is in a workshop, which operation stores a
tool, what an end treatment's numbers mean — and the answer is written into `plan/notes/<ID>.md` in
our own words, naming the page it came from. The corpus is never copied into the program, its data
files, its tests, its interface text or its documentation, and a page's wording is never reused as
ours.

The text belongs to K3-Mebel. It stays in this repository as the owner's own collection of public
pages, for research only; `ATTRIBUTION.md` carries the row.

## Refreshing it

The file is a cache: a page that the publisher changed after `created_at` is stale. It is refreshed
outside the program by re-collecting the two wikis and replacing this file whole — one commit,
never a hand edit of a line. Nothing depends on the refresh's timing.
