# Session

```text
task: N41
goal: One command replaces a matched panel set's edge banding with one catalogue band

steps:
  [ ] starting the task

now: narrow gates green; run cargo xtask ci
blocked: nothing
run: cargo xtask task N41
resume: run cargo xtask ci, then commit N41 and close the task with the commit hash
```
