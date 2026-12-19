# ADR 0302 — A curved primitive is shaded smoothly, and the filter keeps its detail

Status: Accepted (2026-12-15)

The owner opened the saved A4 plate of the studio still life and found it awful: the glass and brass
balls were faceted into blocky patches, small bright specks sat on the surfaces, and the reflections
were smeared. The render was also slow: 2480 × 3508 at 256 samples took about eighteen seconds on an
RTX 5060 Ti while the GPU read near 98 % busy, so the card was doing the work — the amount of work and
the shape of the picture were the defects.

Three changes answer it:

- **A curved primitive carries smooth shading normals.** `mesh::primitive_mesh` averages the normals
  of the faces that meet at a welded vertex within a crease angle of sixty degrees: a sphere is
  smooth all over, a cone is smooth along its side and sharp at its rim. `final` now carries the three
  corner normals through `soup::Face`, the `GpuFace` buffer and the shader, where `intersect_face`
  interpolates them across the triangle with the barycentric coordinates it already computed. A mesh
  with no normals — a flat panel, a test's quad — leaves the geometric normal as it was.
- **The filter runs two à-trous levels instead of three, and drops a firefly before it spreads.** The
  third level was what turned the glass ball's curved reflection into eight-pixel blocks. A three-by-
  three median of luminance, applied to the raw means inside `Frame::filtered`, scales an isolated
  bright speck back to its neighbourhood's median before the filter sees it; a straight edge keeps its
  own side's median, so grain and edges are not touched.
- **The bands of one sample are dispatched in one compute pass with one submit and one fence.** Nine
  bands on an A4 plate no longer mean nine driver drains per sample; a cancel is honoured at the
  sample boundary. Retirement is decoupled from the filter's blend target (`RETIRE_RELATIVE_ERROR`
  one percent against the filter's two thousandths), so a pixel that has converged to a percent may
  stop before the end of the run.

Consequences: `MeshData` from a primitive now has per-corner smooth normals, so the viewport draws
smooth balls too; `Face` and `GpuFace` grow by three `vec4`s per face (144 → 192 bytes) and the shader
interpolates their normals; the denoiser's filter is narrower and de-speckled; a render's submits per
sample are one. Tests cover the smooth normal on a sphere, the crease on a cone, the four-byte layout
change and the uncorrupted frosted-pane and furnace measurements.
