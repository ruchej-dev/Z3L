# 0258. The changelog is written with the change, by the one checkout that writes shared files

- Status: Accepted; adds `AGENTS.md` §6.3 and `CHANGELOG.md`
- Date: 2026-11-27

## Context

Z3L has no changelog. What a build gives a person is recoverable only by a reader who knows the
commit history, and the three places that do say what landed — the `## Where we are` prose of
`plan/STATUS.md`, the plan's task entries and the commits — are written for the next session, not for
a workshop that opens the new build and wonders why its saved project no longer loads.

The obvious alternative is to generate the file from `git log`. It fails on the material the source
has: a subject is written for a person who edits the crates — `fix(ui): the shipped kinds and
property rows speak the window's language (X142)` is a real one — and most of the log is refactors,
tests and plan edits that nobody using the program can see. A generated list would be a second
`git log` with the same noise and less reach.

The second alternative — every stream writes its own line — collides with §6.2. Five worktrees share
one root file, so an append per stream is five hunks in one file at merge time, and a resolved
conflict in a list is a line lost or a line doubled.

## Decision

**`CHANGELOG.md` is one hand-written file at the root: what a person notices, newest first, written by
the primary checkout when it closes the task.**

- **One writer.** The primary writes the line in the commit that closes the task — §6.2's rule for
  `plan/`, applied to the one other root file every stream would touch. A stream commits code; the
  line arrives with the merge.
- **What a line is.** What the user can now do or no longer can, with the task id and the decision's
  number when there is one. Not a module, not a command id, not an account of the session.
- **A file-format change names the files that stop opening.** Before `1.0` a schema bump deletes the
  old loader (ADR 0096), so the changelog entry is the user's only warning; it is written even when
  the change is small.
- **No line without a person.** A refactor, a test, a plan edit and a dependency nobody sees add
  nothing. A changelog that lists everything is a `git log`, and nobody reads one of those.
- **The shape is Keep a Changelog.** `## Unreleased` on top, one section per release dated
  `YYYY-MM-DD`, the five groups `Added`, `Changed`, `Removed`, `Fixed` and `Security`, and a released
  heading that is never rewritten.

## Consequences

- `AGENTS.md` gains §6.3 (who writes a line and when), a row in §6's by-hand list, and the entry in
  §9. The rule is prose: no gate reads it, exactly as the plan's `## Where we are` prose is not
  machine-checked.
- Closing a task gains one act when the change is visible to a user, and none when it is not.
- `CHANGELOG.md` stays empty under `## Unreleased` until the first visible change lands. Nobody
  backfills: the history before this file is `git log`, and inventing entries for it would be a
  second, unverifiable record of the same work.
- A release takes the version the workspace carries, which is `0.1.0` and unpromoted today. The first
  release entry is written when the owner decides a build is a release, not by a session in passing.
