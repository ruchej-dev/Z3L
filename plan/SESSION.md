# Session

```text
task: U131
goal: a drilling line is a segment with main and response bores, it draws and picks, and its machining is applied or removed

steps:
  [ ] starting the task

now: main forward, response backward, the cylinders follow a drag
blocked: nothing
run: the two ribbon cells for drilling.apply and drilling.remove, then the ADR that reopens 0272
resume: crates/ui/src/toolbars/spec.rs: a cell each for drilling.apply and drilling.remove
```
