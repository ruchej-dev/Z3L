# Session

```text
task: I10
goal: Serialize GPU use across test processes and concurrent cargo xtask ci runs with inter-process lock files (P0, no GPU tests on this machine)

steps:
  [ ] starting the task

now: starting the task
blocked: nothing
run: cargo xtask task I10
resume: read the first `files:` path and its callers
```
