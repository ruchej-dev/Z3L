# Session

```text
task: Y81
goal: BUG: GPU denoise breaks the frame across band boundaries: bands shift, black strips at the bottom, top doubles — fix combine and add a multi-band test

steps:
  [ ] starting the task

now: combine fixed and multi-band regression passes
blocked: nothing
run: cargo xtask ci --changed
resume: run cargo xtask ci --changed
```
