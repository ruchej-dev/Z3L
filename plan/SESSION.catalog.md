# Session

```text
task: O21
goal: the registry carries sets, units and folders, and a record carries its folder and its unit

steps:
  [ ] starting the task

now: the schema landed and cargo xtask ci is green
blocked: nothing
run: cargo xtask ci
resume: merge stream/catalog into dev from the primary, then close O21 with the merged hash
```
