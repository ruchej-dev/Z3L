# Kernel envelope measured in N38 and what to re-check

Source: `plan/notes/N38.md`, the kitchen studio session. Later tasks changed the implementation
(X159 analytic profile mesh, N39 top/bottom radii shift offset length, N40 contour rings), so these
are lessons and checks, not current constants: re-run the measurement on the current build.

## What failed and why

- **Concave spandrel profile**: refused as a non-simple wire. A concave cutter that fits the
  intended shape exactly does not make a valid kernel profile.
- **Convex tangent triangular prisms**: subtracted cleanly. Cutting a corner with a convex,
  overshot cutter is the safe direction.
- **One tangent prism per edge**: worked everywhere it was tried.
- **Two tangents on a rectangular panel**: worked.
- **3–4 adjacent tangent prisms / corner cutters overlapping**: failed with
  `shell is not oriented and closed`. More cutters or overlapping volumes break the shell.
- **More than two edges cut**: even opposite edges failed at higher tangent counts in the first
  implementation.
- **Contour ring segment**: every tested ring segment failed; the feature was refused before
  evaluation rather than disappearing at render. N40 later supported whole-contour ring profiles
  through the analytic mesh builder with a measured rim volume.
- **Coplanar contacts**: a face exactly on another face or on a wall renders as large black noisy
  patches. Overshoot the cutter past the face, offset walls by about 1 mm (a furniture-side cause,
  not only a kernel one).
- **Late discovery**: a recipe could pass `--dry-run`, save, and the panel disappear at render with
  the renderer printing and exiting zero. U190 now makes `validate` and `run` fail nonzero on
  geometry failures; still run `validate` before trusting a picture.

## The narrow proof before wiring

Write the smallest test that builds a real body through `TruckKernel` and measures its volume:

1. Build `TruckKernel::new()` in the crate's test module.
2. Construct the candidate cutter and the base body (the same `param` path the feature will use).
3. Boolean the candidate, assert `Ok` and a finite positive volume close to an analytic estimate
   (within a small percentage; profile arcs use a chord count, so expect a small difference).
4. Try the boundary shapes the feature will accept: rectangle, contour ring, shaped/bowed outline,
   adjacent edges, partial span, both faces.
5. Confirm the kernel refusal (if any) is caught in `model` validation as a typed error rather than
   surfacing only at render.

Only after this proof, propagate the record type to project, mesh cache, engine, UI and docs.

## Checks that catch the old failures

- Volume of a 6 mm roundover on a 38 mm worktop edge matches the expected corner volume; a radius
  change changes the volume and triggers a mesh rebuild.
- A profiled edge that had banding has no band strip left sticking out; the band body is gone on
  that edge and kept on the others.
- A profiled panel still takes a cutout/groove step through the kernel (booleans compose).
- A contour ring profile stays in the frame (drawable present, no failure list entry).
- A cutout target that is not evaluated is refused by name (`ProfileTargetUnsupported`) and the
  record round-trips through the scene wire and export.
- Frame UV on a side/end face does not collapse to a single picture line (check with a striped
  decor); side-face coordinate blends across adjacent face normals under 0.02 mm per degree.
