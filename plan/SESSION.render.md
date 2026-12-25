# Session

```text
task: Y88
goal: Clamp/firefly и бюджет bounce как у эталона

steps:
  [ ] starting the task

now: gate and final verification
blocked: nothing
run: cargo xtask ci --changed
resume: run cargo xtask ci --changed, inspect diff, commit
```
