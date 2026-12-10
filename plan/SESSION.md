# Session

```text
task: K20
goal: a K3 node is named by the index the file states, not by a size match

steps:
  [ ] starting the task

now: dumped a 25-byte solid-part prefix (identical in 7.4 and 7.6); the attribute block is on the tree's own nodes, so the next probe lives in the reader's framing
blocked: nothing
run: cargo xtask task K20
resume: print the prefix of every node the reader frames, in crates/import/src/k3/scene.rs
```
