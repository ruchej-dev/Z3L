# Session

```text
task: K20
goal: a K3 node is named by the index the file states, not by a size match

steps:
  [ ] starting the task

now: measured both originals: the name of a node is ElemName[CommonPos] and 7.4 carries the same chunks as 7.6; our reader pairs names by size (plan/notes/K20.md)
blocked: nothing
run: cargo xtask task K20
resume: read crates/import/src/k3/plan.rs name_for and the node record that carries CommonPos
```
