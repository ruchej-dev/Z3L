# Session

```text
task: H1
goal: an imported 3D model becomes a mesh asset, so a hardware model is authored once

steps:
  [x] starting the task
  [x] crates/import reads an STL and a binary glTF into model::Mesh
  [x] object.mesh.create stores the asset; the shell's Import model row lands it in one undo entry
  [ ] the gate: cargo xtask ci

now: the gate
blocked: nothing
run: cargo xtask ci
resume: commit, then close H1 with its hash
```
