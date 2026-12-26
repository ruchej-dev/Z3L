# Changelog

What a person using Z3L notices, newest first: the feature that arrived, the behaviour that changed,
the thing that is gone and the defect that is fixed. A line says what that person can now do — not
which module changed — and cites the task that delivered it and its decision when there is one, so
the sentence leads to the record: `(Y10, ADR 0243)`.

The format is [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). `## Unreleased` stays on top,
then one section per release, each grouped `Added`, `Changed`, `Removed`, `Fixed` and `Security`. A
release replaces `## Unreleased` with `## <version> — <YYYY-MM-DD>` and the version the workspace
carries; a released heading is never rewritten and no line moves under a released one.

A file-format change is its own line and names the files that stop opening. Before `1.0` a schema
bump deletes the old loader (ADR 0096), so a reader who misses that line loses the day's work: the
entry is the warning.

`AGENTS.md` §6.3 says who writes a line and when — the primary checkout, in the change that delivers
it. A refactor, a test, a plan edit and a dependency nobody sees add no line, because the commit
already says what happened; history before this file is `git log --oneline`.

## Unreleased

### Changed

- CAD dimension tools now live on the Scene ribbon's Dimensions group: Smart linear (horizontal, vertical or aligned), baseline, chain, angular, radius and diameter, arc-length and ordinate tools place dimensions with pointer step hints in the status bar, snapping, a live preview, Escape cancel and Enter or click commit in one undo entry; committed labels paint over the viewport in the drafting grammar's height, rotation and alignment, and the selected dimension card edits offset, text offset, leader angle, orientation, text height, precision, unit, reference parentheses, terminators and a typed override with one undo per gesture, shows a readable stale-anchor diagnostic when measured geometry disappears, and offers Remove; offset and text grips drag live in one edit scope, the ribbon rows stay within 640 points in EN and RU, and no new icon family was needed (Z2).

- Dust shafts now come from every light source in the final CPU and GPU tracers: rectangular area lights and windows, emissive faces, the sky dome, HDRI maps and the uniform environment join key and extra suns, sky sun, points and spots through the same glass-aware visibility traversal, with area solid-angle sampling, emitter alias sampling, cosine hemisphere sky, equirectangular HDRI alias and uniform sphere environment densities and shared Sobol pairs; each light gains a `volume_scatter` checkbox (default on, one undo) that removes it from dust while keeping its surface lighting, the Render place gains world gates for emitting faces and environment and persists all volume settings in workspace settings across restarts, OFF and zero density stay byte-identical, and the window-lit evidence render shows visible shafts (Y94, ADR 0429).

- The final renderer now applies the remaining Blender light settings and carries every authored light without caps: `scene::Lighting` keeps all suns, points, spots and rectangles with parallel lobe and area settings; colour temperature resolves to linear blackbody colour, exposure folds into emitted power, radiance and irradiance, `cast_shadow` gates surface and volume shadows, diffuse and specular factors scale their lobes, `volume_factor` scales volume in-scatter, area lights support square, rectangle, disk and ellipse with spread cones and normalize power, and extra suns join the unified selector with finite-angle MIS; the GPU packs dynamic point, rectangle and sun tables with alias tables into `scene_data` and extends light-mix channels to 32 live named lights, while the viewport intentionally keeps its first 8 points, 4 areas and 1 sun for now; neutral legacy values keep the previous picture byte-identical, and a scene with 2 suns, 5 or more rectangles and 10 or more spots renders every light on both CPU and GPU paths (Y99, ADR 0428).

- Drafting dimensions and annotations are now document data: a dimension record covers linear horizontal, vertical and aligned single, baseline and chain, angular, radius, diameter, arc length and ordinate kinds with free point, node point, node vertex, panel edge and node curve anchors, editable text height, precision, units, reference parentheses, arrows or ticks, placement and an optional measurement override; annotations cover single-line and multiline text and leader notes with anchor, style and position; ids share the document id space, the new dimension and annotation create, set, remove and convert commands spend one revision and undo entry each, queries report derived and effective values with readable stale-anchor reasons when geometry disappears, and presentation derives world-millimetre lines and labels for the viewport and future drawings without ever mutating measured parts (Z1, ADR 0427).

- Viewport light glyphs and 3D scene markers now draw depth-tested instead of always on top: authored light glyphs (the three-plane star and dashed local `-Z` arrow for sun, area and spot, and the point star) are fixed-world-size polylines in the source pass, hidden by walls and furniture while still picked by the projected glyph hit-test and moving with drag previews; open-level brackets, selected chains, silhouettes and envelopes, the focus cube and ring, dimension leader runs and arrows, capture lines, mesh vertex and face markers and contact/plane preview fills go through a depth-tested marker pass or source drawables with physical-pixel strokes, while only true 2D interaction feedback — camera passepartout and render frame, transform gizmo handles and box grips, tool previews and ghosts, rubber band, readable labels and OSD — stays on top; the always-on-top paint paths are removed and the final render is untouched (X188, ADR 0426).

- The final renderer now samples finite-size emitters for soft shadows on both CPU and GPU: an authored sun's angle becomes a cone around the key direction with radiance E divided by π sin²(half-angle) and solid-angle density balanced by MIS against the BSDF (including the BSDF path entering the sun cone), while a point or spot light with radius above zero samples a uniform sphere shell around the lamp and keeps the P over 4π r² power term, preserving total power and widening the penumbra with distance; zero angle and zero radius keep the exact legacy delta position and direction without consuming the new sample pair, so legacy fixtures stay byte-identical and within the T0 gate, and volume single scattering still uses the light centre for now (Y98).

- Spot lights now render in the final renderer on both the CPU and GPU paths: a Spot emits along its local `-Z` with half of `spot_size` as the cone half-angle and `spot_blend` as a cubic smoothstep band (a hard cone at blend 0), keeping the point light's `P / (4π r²)` watt normalisation so the inner full-power region matches a point light and the edges fade to zero; the cone weight enters the unified light source selector, direct lighting, reservoir targets, photon emission and volume scattering, IES multiplies the cone factor, legacy scenes with no spots stay byte-identical and within the T0 baseline gate, while finite-radius soft sampling waits for the next task (Y97).

- The Array tool now creates a first-class array object (`Node::Array`) instead of a plain group: the scene tree shows one Array row with its own badge, the Array inspector card always shows the source, counts X/Y/Z, spacing X/Y/Z and Copies/Linked mode and edits each in one undo entry, member nodes stay real for geometry, picking, bounds, export and undo while linked members remain shared-geometry instances, and *Convert to objects* replaces Bake to dissolve the array into ordinary members at unchanged world placements with undo restoring the array (N49).

- Lights now include a fourth Spot kind and carry Blender-like settings in model units: common colour, optional colour temperature (1700–25000 K), exposure in stops, cast shadows, diffuse, specular and volume factors, sun angle, point and spot radius, spot cone angle and blend, and area shape (square, rectangle, disk or ellipse) with size, spread, normalize power and portal; the light inspector card shows only the selected kind's rows with EN/RU labels and validation naming out-of-range fields, `light.create` and `light.params.set` carry every setting, the MCP schema lists them, neutral defaults keep today's look so existing renders stay identical, and final rendering still ignores the new settings until the following light tasks consume them (Y96, ADR 0424).

- File format: scene files now use schema 67, adding the per-light `volume_scatter` switch to the drafting dimensions and annotations, first-class array node and Spot light settings; scene files written at schema 66 and earlier no longer open (Y96, N49, Z1, Y94, ADR 0096).

- Bodies built from triangle meshes, lofts, sweeps, extrusions and boolean results now merge connected coplanar planar triangles into whole planar faces: a rectangle-to-hexagon loft drops from 272 shell triangles to 90 faces with one bottom and one top face bounded by the full ring, a rounded-profile prism from 108 triangles to 30 faces, and a plate with a through hole from 32 triangles to 10 faces with both holes and outer walls preserved; blind-pocket and boolean-union results merge split coplanar faces while non-planar NURBS and B-spline faces stay untouched, a tight plane tolerance protects curved solids, volumes and watertight topology stay unchanged, and boolean timing keeps no measurable regression (F8).

- Picker previews now show a 72-point visual block: boards and banding show a material sample from their decor colour or initial, and fasteners show an isometric model box from the linked `PartRef` bounds (a unit box when bounds are unmeasured) or a dashed placeholder with `No model attached` and a Model fact naming the part path or absence; a single click on a row now only highlights and previews the record without writing anything, and the choice is confirmed explicitly with the Choose/Выбрать footer button (enabled only while a row is highlighted), by double-clicking the row or with Enter, while Escape still clears filters then closes unwritten; the fixed resizable shared window stays and every caller still writes one command in one undo entry (U265).

- The K3 project import now unwraps unit kind 75 linear members: panel members (worktops, cornices, wall panels and plinths) take the panel path with the long-type class, and profile members (cornices, plinths and balusters) become profile linear-member entities with the file's section, straight guide, length and end cuts; Basis `Bent`, `BentContour` and `BentDirection` panels map to `BentForm::Arc` or `BentForm::Wall` when the contour is representable while an unsupported bend is still refused by object name; K3 bent panels and bent profile guides remain unmeasured because no corpus project stores them, recorded as debt awaiting a K3 bent-panel sample (I9).

- The Prototypes window now works against real workshop catalogues: board and mechanism records are chosen from searchable pickers seeded with real catalogue defaults instead of built-in ids, an unclassified K3-style catalogue is accepted when the record carries no class (a classed record must still match), the built-in drawer falls back from `extension` to the record's `width` and then its card parameter, and a record with no usable number refuses readably naming the prototype, record and missing property; the card's status line is pinned below the scroll areas and always present, showing an idle ready sentence or a strong danger refusal that mirrors to the status bar so a refusal stays visible however the form is scrolled, the hinged door creates hinge instances through `catalogue.insert`, the window's rows, fields and controls register UI targets, and a follow-up lays the window out in two columns with a full-width syntax-coloured JSON editor that folds nested objects and arrays; further follow-ups size the window from the available room so it opens, holds still and shrinks by its corner, open the shared searchable catalogue picker from the board and mechanism fields (board families and filters, mechanism records with search, preview and mutually exclusive Escape), and build the built-in drawer and door prototypes as standing panels with upright drawer sides and back, a flat bottom, a frontal door leaf and non-overlapping world boxes (Q4).

- Placed fastener and hardware cards now explain in EN and RU why nothing is drawn — no model (`NoPart`), missing item, missing model file with its path, changed part, refused model, cycle, nesting too deep or budget exceeded — and joint rows and the fastener parameter card show a no-model-file sentence when a fastener record carries no part reference; `catalogue.insert` now falls back to the record's catalogue footprint when a resolved part has no recorded bounds, giving it a placeholder box, while resolved models still draw and the drilling lines section and switch keep working (X186).

- Panel cutouts can now be made blind from both entry paths: the armed Cut by contour tool card and its mirrored inspector gain a Through/Blind choice and a conditional blind depth field, and the panel card Machining depth editor works through one record update; choosing Blind defaults to half the panel thickness (editable), a depth at or beyond the thickness is refused inline with the existing EN and RU sentence, drawing commits one `panel.cutout.cut` and a record edit one `panel.machining.update` in one undo, and the mesh builds a closed-bottom blind pocket instead of a through opening while Through still works and no document schema changes (X185).

- The panel card audit fixes controls and layout across every family: the bent-panel Symmetric, Concave and axis choices now dispatch in one undo entry instead of being no-ops, the Fasteners joint list fits the 300-point inspector column with a truncating title and wrapped rule, patch and Remove controls, every rectangle edge is named with the panel type's own human word (Post, Wall, Rear, Left, Front, Right) in trims, profiles, bevels, bows, banding, machining anchors and diagnostics while contour rings keep `Segment N`, and the missing-material diagnostic reads as a sentence with the end name instead of a bare number; the shared Contact planes section is now last on every eligible body and container card and absent on product frames, cameras, lights and the root, and a headless matrix over every family in EN and RU and dark and light themes at 300 points confirms no clipped or overlapping text (U264).

- Viewport faces can now be shown in a flat Simple view mode (a sixth display style with its icon, EN/RU label, style popover row and Settings combo entry, saved in workspace view state) or simply by turning Shadows off: both draw flat base albedo plus emission in clamped sRGB with no key, point or area lighting, no specular, no shadow map, no ground shadow, no SSAO/AO and no tone curve, independently per leaf in split views, while the chosen display style is preserved across the Shadows switch and wireframe stays wireframe; the final render output, metadata and document revision are untouched, pinned by a byte-for-byte CPU final-render regression test, and both-theme screenshots are included (Y93).

- Gizmo handle presses now read the pointer press origin on the primary-press frame instead of the latest hover position, so dragging a rotation ring on a selected light grabs the ring and turns the light in one undo entry instead of starting a rubber-band selection, and dragging a move plane square moves panels and sun, point and area lights on exactly its two axes; every drawn handle (centre, plane squares, axis arrows and rotation rings) claims its press so the selected band never steals it, coalesced move-plus-press frames are covered by headless regression tests, and existing free-move, rotate and undo behaviour is preserved (X187).

- A panel with an edge profile carrying both a top and a bottom radius no longer disappears: equal-height shelf transitions now skip degenerate collinear side strips and split T-junctions at moved corner-joint vertices, producing a closed panel mesh for both-radii profiles on one edge or several edges at any shift, with the removed volume inside 5% of the analytic value for 16-chord arcs; single-radius and partial-span profiles keep their behaviour and genuinely unbuildable records keep their readable diagnostic (X184).

- The shared picker window now keeps a fixed size while browsing (default 760×520, minimum 420×340, clamped to the scene), has a visible bottom-right resize grip that drags within those bounds, scales its columns and drops the preview or family column on narrow scenes without overflow, keeps every column in a bounded scroll area, and left-aligns rows, preview facts and filter labels in both themes; picker filter and search fields are explicit bordered boxes with hover and accent focus rings, wrap as caption-and-field groups so a label never detaches, and use clearer captions (`Stock group`, `Sheet length ≥`, `Sheet width ≥`, `Boards`); the class picker rows and captions are left-aligned and wrapped with keyboard and empty-state tests, and the audit covers material, banding, cutter and fastener pickers (X183).

- Final renders can now run on a standalone CPU path tracer with `z3l render --backend cpu` or `render-batch --backend cpu` (also `auto`, `gpu-software` and `gpu-rt` through `Settings::with_backend`): the CPU path opens no GPU device or `wgpu::Device`, mirrors the shader's transport, Sobol seeds, materials, spectral transport, volume dust, NEE and MIS, clamps, retirement, AOVs, light mix, denoise, snapshots, progress, cancel and time budget, and refuses photon map, reservoir and learned denoiser by name; CPU matches GPU-software within sample noise (fixture RMSE 0.00000, studio 48x36 32 spp mean diff 0.77/255, spectral means within 0.2/255), records `backend=cpu` in render metadata, and renders the 32x24 32-sample studio probe in 117.8 ms trace/build with no new dependency (Y92).

- The final render now persists a keyed Vulkan pipeline cache in the workspace config (`render-pipeline-cache.bin`): the tracer requests `Features::PIPELINE_CACHE` when available, creates its compute pipelines through one audited `create_pipeline_cache` call, and loads or saves a checksummed envelope keyed by adapter, vendor, device, backend, driver, wgpu version, WGSL build id and layout revision; missing, foreign, corrupt or refused caches are ignored or dropped with a logged fallback, and `z3l render`, `render-batch` and the window render worker share the path; on RTX 5060 Ti a fresh-config cold render drops from 90.8 s to 3.0 s wall (tracer build 89.4 s to 1.6 s), while the RADV 143 s figure was not reproduced on this machine (Y91, ADR 0423).

- Final renders now choose one importance-weighted light source per vertex from the key sun, point lights, rectangles, emitting faces and environment instead of tracing a shadow ray to every light class; the flat bounded scan returns exact selection probabilities used in area, portal, emitter, environment and delta MIS and in BSDF-hit densities, keeps the reservoir distribution and light-mix channels compatible, and applies a receiver-cosine floor on large area lights so corners stay unbiased; the reservoir fixture's off-path error drops 58% (0.08013 to 0.03403) with wall 1.66 s to 1.56 s, the 32x24 64-sample interior probe trace time falls from 22.2 ms to 17.3 ms, and the stored reference bench passes all limits (Y90, ADR 0422).

- Geometry can now be exported from the interface through File > Export > Mesh… (choose Scene or Selection and GLB or STL, then pick a path in the system file manager; an existing file asks Replace or Cancel) and from the command line with `z3l export-mesh <scene> --out <path> [--format glb|stl] [--selection <ids>] [--force]`; both doors use the same deterministic writer, whole-scene export includes hidden and cutaway solids, Selection defaults when something is selected and is disabled with a hint otherwise, failures appear as localized status sentences, and exporting never changes the scene, selection or undo history (K33).

- Evaluated document geometry can now be written as a deterministic binary glTF 2.0 file (`.glb`, metres, Y-up, node names, transforms and basic PBR colours from the render material library, embedded binary chunk and no textures) or binary STL (millimetres, Z-up, world transforms baked into vertices, computed normals); the writer converts units and axes once, pads and orders bytes so two writes of the same scene are byte-identical, writes atomically and refuses an existing target unless overwrite is explicitly allowed, and reports empty geometry, invalid meshes or uncountable triangles as readable errors (K32).

- Final renders now actually retire converged pixels early: the relative-error target is calibrated to 12% (0.08 error bar at 1.5 sigma with the 32-sample floor), so on the 512-sample parity scene 74.5% of pixels retire, pixel-samples drop 31.7% and wall time falls 11.5% (117.4 s to 103.9 s) with mean luminance down 1.03% and PSNR 44.36 dB against the full render; `--no-retire` still forces the full count and the filter blend and metadata contract stay unchanged (Y89, ADR 0421).

- The free-move gizmo (`W`) now adds a round centre handle at the pivot that drags the selection in the screen-facing plane and a small square between each pair of axis arrows that drags on that two-axis plane (XY, XZ or YZ); arrows keep their single-axis and exact-distance behaviour, hover lifts a handle and the active handle takes the accent while the others fade, and a view-aligned axis hides its arrow and the two planes containing it; one release writes one `node.placement.set_many` undo entry, Escape cancels with no write, and sizes stay stable in screen points at every zoom (U263).

- In an open frame or group, the right-click menu on the frame/group row or on empty space inside it now offers Add panel and Add accessory: Add panel arms the existing Panel tool inside that container with its class and build choice, Add accessory opens the existing insertion card of catalogue records and interior assets, and the next click writes one create command in one undo entry; both rows honour the target lock and missing-open-product guards with their reasons, and Create fitting is removed from context menus while staying available in the palette and tool card (U262).

- The selected panel's card now shows active item counts as badges on the nine category cells and as counted family and Shape section headers with tooltips, hidden when zero; conflict sentences cross-link Shape to Banding and Banding to Shape without editing the document, and Dimensions and Shape show a compact read-only summary of size, material, thickness, bandings and treatments; Diagnostics stays hidden while empty and all strings are localized in EN and RU (U261).

- Final renders now default to the reference profile: 12 total bounces split into 6 diffuse, 8 glossy and 12 transmission, plus an indirect radiance clamp of 10 on the indirect sum while direct light and the separate total sample clamp stay unclamped; the parity benchmark's 32-sample trace time falls about half (14.78 s to 7.19 s, 4.3M to 8.5M samples/s) and bright specks drop from 2191 to 1906 on the 640x360 32-sample probe while matching the reference look; the Render place presets use 12 bounces, the CLI accepts `--diffuse-bounces`, `--glossy-bounces`, `--transmission-bounces` and `--indirect-clamp`, and saved metadata records the profile (Y88, ADR 0420).

- File format: render images and `render-batch` metadata now embed render metadata version 5 with diffuse, glossy and transmission bounce limits and indirect clamp fields, and version-4 render metadata records are refused by name (Y88, ADR 0096).

- Milling records now choose their router bit in the shared item picker with search, diameter and cutting-length filters, a preview of kind, diameter and cutting length (plus kerf or point angle when carried), and a one-undo `panel.machining.update` that keeps the offset and still names a missing cutter id; a groove row now names the blade kerf or router diameter and pass count that cuts its width, or refuses readably and lists the park's blade kerfs and bit diameters, while a groove stores no tool and no schema changes (U260).

- Fastener lines now choose their catalogue record in the shared item picker: the record button opens a searchable, previewed browser filtered to the fastener kind, missing kinds still show the readable no-fastener sentence, and picking a record only updates the draft until Apply writes one command; the Against row replaces its ComboBox with an inline search over the boards that really stand against the end, offers No second board, and keeps Escape in the picker while draft changes write nothing (U259).

- Panel edge banding is now chosen through the shared item picker instead of flat ComboBoxes: edge, corner and ring band rows open a modal picker with search and thickness, width and colour filters that preview the band record, while Add banding requires the maker to choose a banding material first, shows its size and colour, and only then offers the free segments, never silently taking the first catalogue band; picks dispatch the existing banding commands in one undo entry and add no document fields (U258).

- The final render now records which device produced a picture and `z3l render` and `render-batch` report the tracing backend, adapter name, vendor, device, API, driver and ray-query support and enablement; a cross-vendor adapter report and a software-only fallback render confirm the backend selection on devices without hardware ray query, while the opt-in render benchmark now enforces a performance gate of at least 100,000 trace samples per second and at most 5.0 s wall on the interior fixture (measured 2.18M trace samples/s, 1.069 s wall and 22.5 ms trace on RTX 5060 Ti; AMD hardware verification remains pending because no AMD adapter is present) (Y87).

- File format: render images and `render-batch` metadata now embed render metadata version 4 with backend, adapter and ray-query device fields, and version-3 render metadata records are refused by name (Y87, ADR 0096).

- Workshop skill cards are now data: a validated card names its materials, profile-bound standards, methods and gaps and references a workshop prototype; the new Build from card control in the Prototypes window dispatches `skill_card.build`, which resolves the card and its materials from the catalogue, takes numbers from the workshop profile (such as the board thickness) and instantiates the referenced prototype in one undo entry, refuses a missing material with its name and id, and stores only the card and prototype reference on the document (J12).

- Ray-traced shadows now use a terminate-on-first-hit query for opaque scenes and repeated closest-hit queries with `tmin` advancement for glass panes (up to 32 steps), accumulating the same Fresnel and Beer-Lambert transmittance and opaque blocking as the software BVH while camera-hidden shells still cast shadows; parity probes on sun/area shadows, tinted glass and portal/emitter rooms show zero difference with RT faster (10.63 vs 11.06 ms, 7.44 vs 9.04 ms, 37.37 vs 49.62 ms) (Y86).

- The panel material picker now filters boards by thickness range, sheet length and width minimums, colour/decor, supplier or stock group and catalogue versus plain built-in kind, shows a decor colour or initial swatch in rows and preview, and moves the highlighted preview with ArrowUp/ArrowDown while Enter picks and Escape clears filters before closing; filters combine with search and plain boards obey the same rules (U257).

- Drawers and doors are now data prototypes bound to their runner or hinge record: a prototype declares typed parameters, closed formula rules and command steps in a validated record, instantiates in one undo entry with its parts following the mechanism's numbers, and refuses a missing mechanism record naming both; a workshop can author, edit, copy and save user prototypes in a new Prototypes window beside settings and use them immediately without rebuilding, while built-ins stay read-only (Q3).

- The final render now traces closest hits through hardware ray query when the device supports it, built from the shared WGSL integrator plus a spliced `trace_rt.wgsl` traversal block without duplicating the 6000-line shader, preserving the Hit contract, materials, NEE/MIS and analytic emitters; `Tracer` exposes RT/Software backend switching and keeps software BVH as fallback, with the parity probe showing zero difference on the small frame and a 2.33x speedup on the 320x180 A/B probe (Y85).

- Settings now has a Workshop page where the maker edits the workshop's shelf, door and rail gaps and sheet size: every valid change is saved atomically to `standards.json` and applied live to every open session without changing document revision or undo, invalid input and read/write failures show readable EN/RU messages, and drilling presets stay read-only (J60).

- The material browser's searchable family/list/preview popup is now one shared ItemPicker host: the material picker keeps its existing board behaviour as a BoardView configuration, and banding, cutter and fastener configurations sit on the same single Middle popup with search, preview and Enter/Escape handling ready for the next card rows (U256, ADR 0419).

- The final render can now build and cache hardware ray-tracing acceleration structures from the same scene BVH: one opaque BLAS per geometry template, a TLAS over instances with 24-bit custom keys and an explicit primitive-to-face map, with cache invalidation split by topology, vertex, transform and material changes (transform-only rebuilds the TLAS with zero uploads and material edits rebuild nothing); the software shader remains the integrator until Y85 (Y84).

- End profiles on cutout contours are now refused before saving with a readable EN/RU message (owner Q5, variant B) instead of storing an unbuildable panel; legacy scenes still load and report the gap in Diagnostics, and the card lists an existing legacy cutout profile with a Clear action while the missing cutout-profile geometry remains recorded as debt (X177).

- Final render device creation now probes each GPU for hardware ray-query capability and enables the experimental wgpu feature only where the adapter offers it, behind one audited unsafe block and a one-triangle BLAS/TLAS smoke check; a refusal or failure logs the reason and falls back to a plain software-BVH device, while the software integrator and existing pictures remain unchanged until the RT integrator lands (Y83, ADR 0418).

- The panel card now shows geometry limits and inline mistakes before Apply: profile radii are capped by the panel thickness and a radius sum over it is named in place, corner radius and chamfer limits are derived from the adjacent sides, and cutout, groove, milling and fastener fields state their core, thickness, end and cutter bounds, mark invalid inputs and dispatch nothing until the value is valid (U255).

- The final render reports wall, GPU and CPU time plus build, trace and denoise phases in `z3l render` and per variant in `render-batch` metadata, and a checked-in parity baseline fixes the same 1920x1080, 512-sample, 12-bounce, clamp-10 scene and settings for reproducible Z3L-to-Blender comparison; measured throughput runs 734k to 950k samples/s across 8 to 64 samples (Y82).

- A single-radius end profile now derives its shift from the entered face (bottom-only goes to face B, top-only to face A), the panel card shows the derived face and keeps Shift editable only when both radii are set, and a profile that cannot be built is reported in Diagnostics instead of making the panel disappear (X176).

- Independent body evaluations now run in parallel across CPU workers, and repeated panels or objects with equal content reuse one content-addressed derivation, making batch and repeated geometry evaluation faster (7.6x on the 32-sphere probe) while preserving deterministic order and verifying the full payload so a hash collision never returns another body (M73).

- Curved surfaces now tessellate with curvature-adaptive Delaunay density (flat regions stay coarse, bends become denser within the deflection bound), sliver triangles are flipped or removed and meshes relaxed with boundary and crease vertices pinned and tangential projection preserving the surface, while flat panels keep their minimal triangles; the probe shows 8.3x fewer triangles on a 0.05 mm bumpy surface (F7).

- Multi-section lofts and Coons patches now sample contours at uniform arc length, match closed-ring seams and open-contour directions, interpolate sections with C1 or C2 continuity (periodic cubic in u for closed sections, clamped or natural cubic in v for C2, quadratic for C1) and cap closed ends with outward normals; the kernel port exposes resample_contour, align_contour, loft_surfaces and coons_surface, and NURBS jets provide exact first and second derivatives and curvature (F6).

- Final renders split across multiple bands no longer break at band boundaries, show black strips at the bottom or double the top: the GPU denoise combine now writes the whole padded band frame aligned with the caller's padded offset, covered by a multi-band regression test (Y81).

- Trajectory sweeps now use double-reflection rotation-minimizing Bishop frames, with closed-loop holonomy spread evenly so no seam twists or flips, and expose tensor-product NURBS side surfaces through the kernel port with exact rational evaluation, analytic normals and bounded tessellation; existing sweep solids and param behaviour are preserved (F5).

- Self-crossing profile outlines and mixed-winding holes now normalize before extrusion and extrude cleanly under NonZero or EvenOdd fill, and extrusions expose analytical ruled side surfaces with exact rulings, normals and millimetre UVs built from the same normalized components as the solid; exact predicates now live in `geom` for sharing with the kernel port, and the boolean cost probe stays at 3.23 ms/op (no regression) (F4).

- The viewport now adds screen-space ambient occlusion contact shadows in cabinet interiors, shelf joints and panel seams, samples key-light shadows with a 16-tap rotated Poisson-disk PCF without banding, and applies the Render place Filmic (ACES) or AgX tone curve with the same constants as the final render; default Filmic preserves existing pictures and the combined AO and PCF cost is about 285 microseconds at 1280x800 (under 0.5 ms) (Y80).

- Solid booleans now resolve coplanar faces, shared planes, near-coplanar offsets and sub-millimetre features reliably: kernel-truck uses adaptive coordinate/feature tolerances, exact Shewchuk-style orientation/incircle predicates for winding and overlap, and a below-precision outward nudge only when coplanar overlapping faces are detected, keeping ordinary boolean volumes unchanged with no measured performance regression (W3).

- Newly built panels without a render material now draw one consistent neutral grey placeholder instead of an id-derived orange or white tone, while the scene's configured finish and real render materials keep their colours (X182, ADR 0416).

- The final render now samples opaque reflections with bounded VNDF (zero below-horizon rejects on rough grazing surfaces), keeps 32-dimensional Sobol stratification, runs the firefly guard, distance gradient and edge-avoiding a-trous passes in GPU compute before the learned denoiser while keeping the CPU filter as diagnostic fallback, and batches up to 64 final-mode tile dispatches per submit while skipping converged 8x8 blocks after MIN_SAMPLES (323 submits to 10 on the 512x384 probe; reference bench green, glossy 47.18 dB) (Y79).

- Escape now resets any active tool or transform mode (Move, Object, Rotate, ObjectRotate, a duplicate carry and other armed tools) back to Select when no open menu, popup, dialog, focused field, live gesture or pinned distance owns the key; a live drag keeps its first Escape and view-state changes leave no document revision or undo (X181).

- Duplicating a node now immediately picks up the copy in the active object-move gesture: moving the pointer carries the copy from its source point without panning the camera, click or Enter places it, Escape rolls the copy and move back with no stray copy, and copy plus move remain one undo entry (X180).

- Context-menu rows now highlight clearly under the pointer in every menu kind and in both themes and languages: the shared menu grammar paints a menu-hover fill with an accent hairline while keeping 24 pt rows, tick/switch marks, disabled reasons and no document change (X179).

- Dragging a row in the scene tree now shows a thick insertion line before or after a sibling and an accent outline on a container, heading or background target, with a live EN/RU destination hint in the status bar; a node can be dragged into a container, back out of it or out of a product block and reordered among siblings, while locked or no-op targets refuse and each drop remains one undo entry (X178).

- The final render's reservoir light sampling now uses true one-winner ReSTIR DI with unshadowed target evaluation of fresh and neighbouring candidates, geometry-aware spatial reuse and the area-light Jacobian, tracing one visibility ray for the selected sample; secondary bounces on reservoir runs choose one light class stochastically instead of tracing every class, with the default picture and reference bench unchanged and the etalon speck budget re-measured for the schema 63 scene (Y78).

- Context menus now say Open frame / Close frame (Открыть каркас / Закрыть каркас) and offer Close group and Close frame level exits on nodes, selections and empty space; Close group closes the innermost open group and returns selection to it when it was inside, Close frame does nothing when no frame is open, both stay enabled on locked nodes and write no document revision or undo (U254, ADR 0415).

- Right-click menus in the viewport and scene tree now share one small menu per kind: a node offers Parameters, Rename, hide/lock/isolate, level exits, its own edits and Duplicate before Delete; a multi-selection offers Group and Delete selection with the same confirmation as Delete; empty space offers level exits and Show all; transform modes and creation commands left the menu, locked edits disable with a reason, and labels fit EN/RU (U253, ADR 0415).

- The catalogue window is now easier to work in: a resizable detail card beside the list, kind and class quick-filter chips with counts, decor swatches in rows, supplier quotes and stock compared side by side in a matrix with preferred source first, property templates that fill empty fields or save the record's values as a new set (asking before overwriting), and `.z3l` part models attached by drag-and-drop on the Model block or record list with a readable fallback (O53).

- The final render is faster without changing the reference pictures: opaque scenes test shadow rays with any-hit traversal, traversal stacks reuse cached box entry distances, and volumetric dust shafts integrate one jittered, pdf-compensated sample per sample instead of four (Y77).

- A reply cut off by the token bound inside hidden reasoning no longer ends the assistant turn as done: it shows a visible truncation note and continues within the turn caps, pauses with Continue after repeated truncations, uses a larger reply budget for reasoning models so hidden reasoning leaves room for the answer, and records a truncated outcome in the transcript and sidecar (J59, ADR 0413).

- The starter catalogue's 3 mm HDF back sheet can now be used to create a panel linked to its catalogue record (3 mm thickness, material link and order price intact) in one command, and the panel card's Thickness side now says that writing a thickness clears the catalogue material link (U252).

- The assistant can crop and zoom an attached or restored chat picture with a bounded read-only tool (at most 1024 px per side and 1 MiB), so sketch details can be inspected without temp files or document edits (J58).
- Bought fittings — a cup hinge, runner or handle — can now be created and placed from their catalogue records by command, the container context menu, the fitting insertion card and the command palette, with the record's class deciding the attachment surface and a readable refusal for a record that is not a fitting, in one undo entry (U251).

- Blueprint checks now refuse parts or cut lists that cannot fit the catalogue sheet before anything is built, schema failures name the field, and the assistant must pass verification on the current scene before claiming a build is done (J57).

- Re-running a full render after raising the sample count (or changing only exposure, look, denoise strength or the learned filter) now continues from the kept accumulation instead of tracing the picture again, produces the same result as one uninterrupted render and reports the new sample target; changing the camera, size, lighting, geometry or other transport settings starts fresh (Y74, ADR 0414).

- Dragging a row in the scene tree now reparents it — onto a container, or onto a group heading or empty tree background to move it to the root — with a grab cursor and an accent outline on valid targets while locked rows refuse, and every node row always shows its eye and padlock with the current hidden and locked state (X175).

- The assistant and its checks now have a deterministic Furniture Benchmark: a headless suite of blueprint, scene and scripted-turn fixtures with reference results proves known-good cases pass and seeded defects fail, and blueprint checks refuse a stated part that misses the workshop sheet before any build (J56).

- The inspector reports a split shelf as one run, checks drawer fronts against their own bay, and stops duplicating warnings (X174).

- The starter catalogue ships a 3 mm HDF back sheet and classed records with articles and prices for a cup hinge, a ball-bearing runner and a handle (O52).

- The assistant can now look up a compact Furniture Knowledge Base on demand: a read-only lookup answers steady topics for construction rules, gaps, materials, hardware, joins, capabilities and verification, while the base system prompt embeds only the five furniture skills and loads the render and material skills on request; the skills are shorter, cite topic ids and use synthetic example numbers instead of the real test-sketch values (J55).

- The camera card now explains lens depth of field where it is set: an f/0 aperture is named a pinhole that blurs nothing (even with the preview off), an open aperture with the viewport preview off says the final render uses the lens now and offers a one-click Turn on preview button that switches only that view's preview without editing the document or adding undo (U250).

- In the assistant chat, a render preview now comes back as a picture the model can look at and verify; a turn stops with a readable message after 4 batch commands, 32 tool calls or 16 rounds without a change, repeated identical reads and batches are refused, tool results are capped at 64 KiB and material queries gain filter and paging controls, replies carry a generation bound with a visible truncation note, the default 12-reply pause and 100 000-token warning are on, per-turn state can be carried in a scratchpad, and chat transcripts are compact with restored image attachments (J54, ADR 0413).

- The final render's volumetric medium is now dust light shafts instead of a global fog veil: the room outside a beam stays as bright as with the volume off, the light shaft has banded dust density, soft penumbra edges and distance/height falloff, Render → Setup → Light gains Falloff and Advanced noise scale, band depth and anisotropy controls, and off stays byte-identical (Y76, ADR 0412).

- Turning on the final render's volumetric fog no longer floods the picture with a flat colour: density in 1/m is converted to 1/mm for millimetre path lengths, so 0.05 1/m over 3 m is a light haze (~0.86 transmittance) instead of an opaque wall while off/zero-density output stays identical (Y75, ADR 0408).

- The assistant can now validate a Furniture Blueprint and verify a built scene against it with the read-only `blueprint_check` and `blueprint_verify` tools: typed strict schema/observation validation, dimension chains, class/status rules, blocking questions, and a PASS/FAIL/UNKNOWN comparison against the product envelope, node classes, order-package parts and bounds, with no document or undo change (J53, ADR 0411).

- Manual placements, resizes, creations and insertions now land instead of being refused when solids intersect, and report non-blocking warnings naming the objects and where the overlap is; a scene-wide interference check (header Check scene / Ctrl+Shift+K, status-bar chip and Findings rows) catches panel-panel, hardware-in-panel without matching machining and hardware-hardware overlaps on the existing contact/shape port (U249, ADR 0410).

- The assistant's built-in image-to-furniture skills are upgraded: `image-brief` separates geometry from grid/background, dimension lines and free space into a source-labelled Observation Sheet, and four new embedded skills require a Furniture Blueprint before CAD, component completeness (drawers, mezzanines), pre/post-build validation, staged execution, assumption/loop limits and honest `READY|PARTIAL|BLOCKED` verdicts (J52).

- A typed `0` in a distance, coordinate, length or row-count field is now an ordinary value: a zero gap places a panel face flush on its wall (0 mm), a zero coordinate or length locks at 0 and a zero contour length collapses, instead of snapping back to the pointer; a typed fixation is released by clearing the field (Enter or blur) or clicking its lock glyph, with Escape keeping release-then-leave (X171, ADR 0409).

- The assistant now checks the chat mode as the first step of every turn: in Plan mode it never calls `command_batch`/`undo` or any document-changing command and does not try to bypass the refusal, instead it studies the task, prepares the plan with reads/view actions, presents it and asks the person to switch the chat to Build in the assistant panel (Ctrl+J); in Build it works as before (J50).

- The assistant now carries a built-in `image-brief` skill: it reads attached images into a structured furniture brief before any build (image kinds, products/views, blocks/parts/fronts, dimensions marked read/assumed/asked, materials, construction facts, recipe-owned implied assemblies, blocking questions and a JSON brief), growing the system prompt by about 12.2 KiB (J49).

- The in-panel assistant now gets the same `ui_inspect` target-registry snapshot and generalized `ui_action` operations (`open_target`, `press`, `focus_target`, `type_target`, `select_target`, `reveal`, `highlight`) on its chat wire, so it opens windows/tabs, presses, fills, selects and highlights across the interface with readable EN/RU refusals while old actions and `show_material` stay compatible (J44).

- Final renders can add a global volumetric fog/haze in Render → Setup → Light (off by default): single scattering from the sun/key and point lamps with transmittance through glass and an HG anisotropy control, four steps, spectral+volume refused, OFF byte-identical, about +10.9% preview and +12.1% final cost (Y72, ADR 0408).

- The editor now keeps a bounded per-frame runtime UI target registry (stable target ids with label, kind, value, enabled/visible, tooltip, rect and optional command) exposed as a filterable, paged `ui_inspect` snapshot; `ui_action` gains generalized `open_target`, `press`, `focus_target`, `type_target`, `select_target`, `reveal` and `highlight` while old actions keep working, with read-only/limit checks and command-backed controls refused by command id (U245, ADR 0407).

- After creating or editing a material the assistant now reveals it itself: its instructions require calling `ui_action show_material` and reading the open tab, selected material and visible rows through `ui_inspect` instead of asking the person to open folders or click rows, and the catalogue is refreshed immediately after a material write so the revealed record is current — view state only, no document or library edit (J43).

- The assistant can now bring an exact material record into view in the Materials window (`show_material` with id or exact name and optional tab) and read the window's open tab, selected material and visible rows through `ui_inspect`, with the selected row/card/preview highlighted — view state only, no document or library edit (U244).

- The camera view's top-centre camera badge is now the clickable Quick render button (camera icon plus a compact lock when pinned) and the idle text strip is gone; the running/kept/out-of-date strip uses 28 px icon-only controls (Cancel, Hide/Show, Render again, Clear render) with tooltips, accessible names and keyboard activation, while all Y69 overlay behaviour is unchanged (Y73, ADR 0404).

- Cameras now support optional inline generic look profiles (3×3 colour matrix, tone curve, vignette, transmission/T-stop and grain) chosen from the camera card's Look section with one undo each (`camera.look.set`/`clear`); the final render and Render Adjust apply them while the realtime viewport stays untouched, and the scene format and render metadata versions were bumped so older scenes stop opening (U241, ADR 0406).

- Every numeric field and the assistant now share one calculator: arithmetic, powers, percentages, parentheses, functions, pi, units and conversions, variables and readable steps work in fields and through the new `calculate` tool (MCP/ACP/OpenAI), with EN/RU errors and the assistant instructed to compute dimensions, layouts, angles and percentages with it; also restores the fast render overlay frame tests after the Y69 merge (J48, ADR 0405).

- The authored camera view now has a fast render overlay inside its U213 frame with a compact strip for Fast render, Cancel, Hide/Show, Render again and Clear render, a preview-pipeline plate that auto-clears or goes Out of date on changes, first picture in 32.8 ms, done at 861 ms, 0.02 ms cancel control and 14.90 ms worst UI frame (Y69, ADR 0404).

- Assistant chat sessions are now saved as local sidecar files in the data directory with full transcript, reasoning, tool calls, errors and usage; names follow a manual title, the saved project name or a local chat title, retention defaults to 90 days / 500 chats / 512 MiB with pinned sessions exempt, the last session restores and continues after restart, Chats lists/searches/renames/pins/deletes sessions, CLI/MCP export JSONL or Markdown for local analysis, and nothing is uploaded or written into the document (J47, ADR 0402).

- The authored camera view now has a per-leaf viewport depth-of-field preview switch (off by default): a 16-tap gather capped at 12 pt blurs only that view for authored/pinned perspective cameras, leaves the final render untouched and adds about 136 µs per frame (U240, ADR 0403).

- The Render place is split into Setup and Adjust tabs with one Draft/Good/Final/Custom Quality preset system, Advanced engineering controls, an HDRI picker with previews, a single Out of date badge, honest Denoise availability (Render again when no filtered pair exists), a fixed Save/Render row, and a compact Quality preset in live panes instead of Samples scrubbing (Y60, ADR 0401).

- Assistant turns are unlimited by default (the 12-reply cap is removed), with optional reply, token and cost limits disabled by default in Settings → Assistant; a live status strip shows state, elapsed time, replies, tokens, cost, current step, Stop and Continue with a bounded 140 pt expandable detail, Continue keeps history and the same undo entry, the old hidden Session info panel is gone, consent and Error blocks remain, and a broad CPU-only fallback no longer starts GPU suites by itself (J46, ADR 0400).

- Render previews are now adaptive and configurable by explicit Performance modes: Interactive Preview uses 320–480 px at 1 sample, Progressive Preview reaches 480–960 px up to 16 samples or 2 s, and explicit Final Render is never reduced; Interactive/Balanced/Maximum replace the GPU load percent in workspace settings while the Final batch target stays 256 ms and Y64–Y70 behaviour is preserved (Y68).

- Testing now uses a task-scoped `cargo xtask ci --changed` gate that runs affected packages and tests; GPU tests are opt-in and run only when render/graphics code changed (or explicitly), the full `cargo xtask ci` is kept for merges to `main`, pushes and manual/foundation checks, and CPU gates no longer share a global ci lock (I12, ADR 0399).

- Normal Z3L startup, its editor and catalogue windows and ordinary product commands and preview no longer wait on the test GPU lock; the inter-process GPU lock now covers only test device creators and explicit headless/test GPU runs, while `cargo xtask ci` keeps its separate ci lock (I11, ADR 0397).

- The assistant chat now keeps its input zone pinned at the bottom with a vertical resize handle (60–320 pt, height remembered), separates Person/Agent/Tool/Note/Reasoning blocks with distinct fills, captions and gaps, and scrolls the auxiliary footer so long checklists or attachments never push the field out (U247).

- In a nomenclature record's card you can now add, edit and remove supplier quotes and on-hand stock directly, choose the workshop's preferred source, see each row's date and fresh or expired age, and read amounts in the dealer's own currency format; CSV price import still works and replaces that source's list (O51).

- The final render now keeps a GPU scene cache split into geometry, material, light and camera revisions: turning the camera rebuilds no BVH, uploads nothing and reuses the run buffers, a material edit keeps the BVH and updates face/material data, and a light edit rebuilds only light tables while reusing the accumulators and bind groups (Y67).

- Nomenclature Registries now uses human EN/RU labels for fields, types, quantities and behaviour, replaces CSV code lists with pickers and chips plus inline all-field validation, tucks field groups, units, folders and rules into collapsed groups that search opens when needed, and disables creation and editing in a read-only package with a visible reason while keeping it out of the creation package picker (O50).

- Assistant requests no longer stop at a fixed three-minute wall clock: a long streamed answer keeps going while the model is sending, connect/send/header/read-idle phases have their own limits, a silent server and a gateway cut produce distinct Error blocks, backend failures are logged without the key, and Stop closes the socket immediately (J45, ADR 0398).

- GPU tests and `cargo xtask ci` now take inter-process lock files (`z3l-gpu-test.lock` and `z3l-ci.lock`) and share one GPU device per process, so parallel test or ci processes wait instead of loading the GPU together and hanging it (I10, ADR 0397).

- The Reasoning block is now bounded to 200 pt with its own non-auto-scrolling scroll area and a pinned header with Collapse/Expand and Copy working during streaming; the chat follows only when the user is at the bottom, scrolling up pauses follow until the user returns or clicks Jump to latest (U246).

- Chat rule findings moved out of the permanent footer into a hidden-by-default header button with severity counts; the bounded scrollable panel filters and groups by severity and rule code, shows rule context and blamed nodes, selects/reveals nodes on click, aggregates repeated findings (for example N connections), and offers Suggest fix with explicit Plan/Build confirmation (never auto-write) while findings remain derived from session.inspect (U243).

- First-frame latency and render throughput are restored after the Y65 tiling regression: render batch targets now follow the mode (Interactive 8 ms, Progressive/Balanced 16 ms, Final 256 ms), the first 880×600 picture renders in ~55 ms (was 1485.7 ms), final throughput reaches ~1.37 Msample-px/s and heavy cancel stays ~11 ms, while Y64 no-pauses/no-FPS-repaint and Y66 persistent worker/latest-wins are preserved (Y70).

- The camera target marker (aim cube, Focus label, eye ray and ring) is now shown and interactive only while that camera is the selected node, in both the look-through view and free view; with no camera selected or another node selected it disappears and takes no click or drag, while the U213 dashed view frame stays (U242).

- In the camera card the Focal length, F-stop, Sensor height and Focus fields now preview the viewport live while scrubbing/dragging and commit the whole gesture as one undo entry (Escape rolls back with no undo); orthographic height, frame size and Aim stay on release (U239).

- The nomenclature table and record card now adapt to the kind: sheet goods get a swatch and columns for decor, thickness, sheet size, price with unit and supplier/stock, while hardware and tools show only their fields (no empty Decor/Thickness); cutting decor and render look are separate labelled facts with swatches, price is edited once in a Price and purchase block while Where-to-buy becomes a read-only supplier/stock/freshness summary, all invalid required fields are marked inline on save, and technical fields move to collapsible More (O49).

- In the camera view dragging the aim cube is damped so the camera turns more gently, the upward vertical dashed guide is removed, a completed focus-ring pick stays at the chosen screen point until the view/camera is reset, and Focus under cursor is available as a camera-card button and the contextual F key in one undo entry (U238).

- Rendering now runs through one persistent worker with a latest-wins queue and generation/revision freshness checks: a live preview opens Interactive (480 px, 4 samples), promotes to Progressive (640 px, 8 samples) after 800 ms of stillness, returns to Interactive on movement, Final Render stays explicit and cancellable, stale snapshots are rejected, and a changed scene marks the preview Out of date without restart storms (Y66).

- The nomenclature window now has a compact two-row toolbar that fits 720 px, a Packages tab with Connect/Disconnect/Open folder and package metadata, one view selector with sort arrows and separate total/matched counts, Registries search with counts and Escape, and window-local Ctrl+N/Ctrl+F/Ctrl+S/Escape shortcuts (O48).

- Rendering now splits each sample into adaptive bounded tiles/batches (default 8 ms target, in-flight 1, cancellation between batches, no pauses or throttling), keeping heavy renders interruptible; the throughput/occupancy tradeoff and measured p50/p95/p99 timings are recorded in docs/performance.md (Y65).

- The nomenclature window now saves the open registry row with Save/Ctrl+S, asks its own count confirmation when bulk-editing fields, shows and edits prices in human currency units with exact minor-scale conversion and keeps imported provenance until edited, guards unsaved drafts with Save/Discard before switching/New/Reload/close, confirms folder deletion, and disables creation/editing in a read-only starter package with an explained reason (O47).

- Rendering runs continuously at full speed again: the GPU load pauses and the Advanced GPU load control are removed (the legacy setting defaults to 100 and no longer delays a run); a live render pane opens with a light draft and runs a full render only on Render, camera moves no longer restart a heavy render, background renders no longer repaint the window and panels at 60 fps, and a live pane marks its frozen picture Out of date when the scene changes (Y64).

- The Render window's Advanced section gains a GPU load limit (10–100%, default 75%) that pauses between samples by duty cycle so a full render or live draft leaves the desktop responsive; 100% keeps the previous full-speed behaviour, and the limit is workspace/render state recorded in render metadata (Y63).

- **File format:** Saved render pictures (PNG, PNG16 and TIFF16) whose embedded `z3l:render` metadata block is version 1 no longer report their render metadata to `z3l render-info` — this build reads and writes version 2, which adds the GPU load limit (Y63).

- In the free view the camera aim cube now follows the cursor 1:1 during drag: the camera turns from its eye to face the pointed target and catches focus on the surface along the new aim ray in one undo entry, with Escape cancelling and the camera view's ring/cube unchanged (U237).

- In authored-camera mode the Render window now renders the camera's own field and film aspect, matching the camera view's passepartout frame: Draft fit-to-window, Camera size, presets and manual width/height keep the camera aspect (for example 4500×3000 stays 3:2 instead of the window's 16:9) in both the full window and a live pane (Y61).

- The Render window's bottom status/progress/Cancel strip stays fixed and unclipped above the window status bar at every size, Frame region is disabled with a "Render first" reason until a picture exists, and a finished picture is marked out of date after any change to pre-render settings — camera, lights, environment, frame, quality or size (Y59).

- In ordinary/free scene views a selected or active camera now shows its aim-target cube on the view axis with a ray from the camera apex, and dragging the cube turns that camera around its eye and catches focus on the surface it points at (one undo entry, Escape cancels); the camera look-through view keeps its existing U235 overlay without duplicating the marker (U236).

- The mouse wheel zooms the render camera again in the full Render window and in a live render pane, and document projection/lens changes keep that manual zoom instead of resetting it (Y58).

- In the camera view the focus-aiming ring still picks the focus surface under the cursor without turning the camera, while the central aim cube now turns the camera around its eye toward the dragged target and catches focus on the surface it points at with a live distance label; after the drag the camera figure, selection halo and camera view stay intact (U235).

- The live render stays responsive during continuous orbit, pan and wheel zoom, showing intermediate draft frames while the hand moves and settling to the full picture after a short pause (Y57, ADR 0395).

- The window header now shows the running build version and commit beside the wordmark (with the full build line on hover and in the window title), and Settings gains an About page showing the full build line and a hint; the display is read-only and uses the binary's own build info with dirty preserved (U234).

- A render window now keeps a compact view switcher above its picture controls — Scene/Render content, the Layout/View preset/Active view menu and a way back to the scene — while the live picture and controls stay clear; switching content or layout is view state with no undo entry (U233).

- The authored camera stays visible in the viewport and a selected camera draws the selection halo; lowering the focus distance or using Auto-focus/Pick focus now reaches the final render, the focus-centre handle drags continuously and snaps to the surface in front, a separate aim-target handle appears only for a selected camera in its camera view, and camera presets are an ordinary dropdown with search inside the popup (U232).

- The live render's intermediate frames stay clean during camera orbit, pan and zoom, the previous draft stays visible until a clean full frame replaces it, and the full render settles after a short pause instead of a second (Y54, ADR 0394).

- The assistant now opens, closes, navigates and operates the window's own surfaces and controls as view state — surfaces, tabs, side panels, node selection and tree find, field focus and typing, and named controls — with each action named in the status line and assistant panel and its target briefly highlighted on screen; plan mode permits all of it because it changes no document, while every document-mutating command stays refused (J37).

- The Settings window keeps one fixed size across every section, language and scrollbar, groups its controls into collapsible frequent-open and rare-collapsed sections under five navigation entries, and uses icon buttons with tooltips for Done, resets and remembered-endpoint actions (U231).
- The material window tree gains a **Scene materials** filter that shows only the render materials the active scene uses, combines with the search field and folder tree, and follows assignments and removals live; empty scenes and searches with no scene match explain themselves (U230).
- Starting a render no longer leaves a blocky camera draft as the first frame and finished renders no longer show a Settled/Готово badge over the picture; the picture transitions cleanly from progressive results to the final image (Y52).
- While a render runs the picture area now shows progressive intermediate results for full renders (including repeat renders) and evolving camera drafts, replaced cleanly by the finished denoised picture when complete; Cancel stops further updates (Y51).
- Render settings are reorganised around the render workflow: frame-area choice (whole scene or drawn region) sits at the top with no crop numbers or node picker, the selected authored camera gets its editable projection/lens/focus card, light settings put Global light before the atmosphere and name per-light kept channels **Multilight**, the scene name leaves the header, and copying the save path is an icon with status-bar feedback (Y50).
- The material window now has an **Assign to object** action: the window steps aside, shows a compact pick hint and assigns the open render material to the panel or object you click in the viewport in one undo entry, then returns with the assigned node named in its status; Escape or Cancel leaves the scene untouched and catalogue instances explain why they cannot take the material (U229).
- The live render pane now shows its picture centred and letterboxed with a compact centred bar of preview controls — camera, preset, samples, Scene view, a Settings gear that opens the full Render place, and Render/Stop — clear of the side panels (Y49).
- The camera card gains a folded **Camera presets** section with a searchable list of camera and phone lenses (sensor height, focal length, f-stop, focus distance and frame size); choosing one applies its projection, lens and frame in one undo entry, the fields stay editable, and any manual mix reads **Custom** (U228).
- In a camera view the viewport now draws the camera's focus target — a reticle, a draggable cube and the readable distance — and dragging the cube moves the focus plane in one undo entry; the camera card's Lens section gains **Auto-focus** and **Pick focus** so the nearest surface or a clicked surface sets the focus distance (U227).
- Linked array members now render as shared-geometry instances of their source: the source is evaluated once and its mesh, edge and material data are reused for every linked member with that member's own transform and selection id, so large linked arrays use far less memory and rebuild time while copies stay independent and saved scenes keep their member ids (U226, ADR 0392).

- Large linked arrays now render much faster and with far less memory in the final render: each member shares one source geometry and BVH template and differs only by its rigid transform (with its own emitter slot when it emits), while copies-mode arrays and ordinary scenes keep the unchanged expanded path (Y48).

- A bent panel is now an ordinary panel with an optional **bend operation** applied to its developed body instead of a separate bent-panel object: the panel card keeps every family — dimensions, placement, material, shape, banding, machining, fasteners, properties and diagnostics — with a **Bend** section in Dimensions offering Flat / Bent wall / Wall arc through `panel.bend.set` and `panel.bend.clear` in one undo entry each; the Furniture Panels `furniture.panels.bent` cell builds a board by four snapped **By ends** points (start, height, opposite end, bulge) in one `panel.create` with a fitted chord-arc bend, and class `10.16` follows the bend (U220, ADR 0390).

- The Render place now has a header with **Back to the scene** and the Render title, a framed letterboxed picture on a quiet backdrop, a status strip with progress and **Cancel** while rendering, Draft/Settled/Rendering badges and a readable empty state; its inspector is collapsible Output, Quality, Save, Light & environment, Materials and Look sections with units, **Draft / Preview / Final** preset cards, PNG/PNG16/TIFF16 save format, path with Browse, Open folder and Copy, and an HDRI map choice and path that stay as edited until **Apply** (U219, ADR 0387).

- A viewport leaf can be switched to a **Render** pane from the view layout popover while the other leaves keep editing the scene; the pane keeps its own camera, size, quality, live draft/settle and region frame, and switching back restores the scene view with the layout and split unchanged (U219, ADR 0387).

- **File format:** A `.z3l` scene or part file saved at schema 61, including the removed `Node::BentPanel` entity, no longer opens: this build reads schema 62 only; the golden scene and recipe fixtures were regenerated at schema 62 (U220, ADR 0390).

- **File format:** A `.z3l` scene or part file saved at schema 60, including a straight panel carrying the removed `bend` field, no longer opens: this build reads schema 61 only, and a schema-current straight panel with `bend` is refused by name; the golden scene and recipe fixtures were regenerated at schema 61 (U218, ADR 0386).

- **File format:** A scene or part `.z3l` file written before this build (schema 59) and an interior asset library at version 1 no longer open; this build reads schema 60 and interior library version 2 only, and the checked-in golden and recipe fixtures were regenerated (U215, ADR 0383).

- Box and Cylinder are presented as primitive aliases over ordinary constructive bodies and gain `object.cylinder.create` (radius, height and segments) beside `object.cuboid.create`, while the ribbon cells keep their drawing gestures; the cone pull now takes its base circle, then height (`H`), then top radius (`R`) with a cone-specific apex phantom, Enter or click advancing between steps and Escape cancelling in one scope (V7, ADR 0141 amended).

- The live render now answers a camera move with a cheap raw draft at once (480 pixels, four samples, no host filter), waits one second after the hand settles before the full-quality redraw, shows the first render's first picture from sample one with a tracer warmed in the background, caches the render frame and HDRI decode, and cancels a running render at the next filter row (Y43, ADR 0380).

- A final render now always runs the split direct/indirect denoise filter with a guide of geometric normal, roughness, material and primary visibility, so a shadow edge on a uniform wall survives the filter while indirect noise averages out; the demodulated indirect frame is filtered separately and the blend follows the pixel error against a 2 % target, the default filter depth becomes 2 levels (3 remains the diagnostic ceiling), and the Y36 bench RMSE improves on all four fixtures (Y41, ADR 0376).

- A pixel now stops sampling only when its error bar passes a wider 1.5-sigma confidence bound, so a heavy-tailed pixel over a window or through glass takes longer to retire instead of settling on a wrong mean while a smooth pixel still retires at 32 samples; `z3l render` and `z3l render-batch` gain `--no-retire` (and the batch manifest `no_retire`) to trace every pixel to the full requested sample count for an experiment (Y39, ADR 0373).

- A wall, floor or ceiling marked cut away now hides only from the viewport camera on its outer side and stays solid in the final render, casting its shadow and lighting secondary bounces; a room shell marks every piece and points its floor frame outward (U211, ADR 0370).

- Deleting a node that carries a contact host also detaches every surviving item bound to that host in the same revision, keeping each placement; before the fix a removed host left its bound items dangling and their next move failed with a non-finite host error (H5, ADR 0369).

### Added

- The assistant chat adds per-message copy, a Retry button that safely resends the last prompt after a refusal or answer, UTC timestamps on each block, a `↓ Latest` affordance when scrolled away from the newest message, error/refusal notes with recovery, and a quick model/process badge that opens Settings › Assistant (J42).

- The assistant chat now draws each speaker and work block as a distinct theme-coloured, wrapped dialogue block (person, agent, tool, note, reasoning) and replaces the single-line field with an auto-growing multiline input capped at six rows with internal scrolling, Enter to send, Shift+Enter for a newline, a visible keyboard hint and a draft that stays while a turn runs (J41).

- The assistant chat now shows a model's reported reasoning/thinking in a separate per-turn collapsible block (`▸ Thinking`), streamed live from OpenAI-compatible and ACP thought updates, kept out of the spoken answer, wire history, document and logs, and clearly reports when a backend provides none (J40).

- The assistant chat header gains **New chat** (clears the conversation, context brief, checklist, input, attachments and session id safely, refusing while a turn runs) and **Session info** (shows backend, message/turn/call/time counts, session and last-turn token usage parsed from OpenAI streaming/non-streaming and ACP reports with a dash where a backend reports nothing); both controls are translated and leave the document and settings untouched (J39).

- The assistant chat accepts up to four PNG, JPEG or WebP images per message through the paperclip button or drag-drop, shows removable preview chips, sends them as multimodal content to OpenAI-compatible vision endpoints, refuses unsupported backends and bad/oversized files with readable sentences, and keeps attachment bytes out of documents, undo history and logs (J38).

- The Render place environment card now offers the fourteen bundled standard HDRI maps in a grouped Standard map list beside a custom .hdr path; choosing one applies it in one undo entry and saved scenes reload it from the program with no external asset folder (Y53, ADR 0393).

- A scene now carries factory material defaults for newly created panels — a board, an edge band and a render finish chosen in Settings › Scene — and panel creation, fill and the palette take them deterministically, naming and falling back readably when a chosen catalogue or render record is missing; the defaults save with the scene and an empty set leaves older files unchanged (U225, ADR 0391).

- Saved render pictures (PNG, PNG16 and TIFF16) carry their render parameters and build version inside the file, and `z3l render-info <picture>` prints them (Y47, ADR 0389).

- A bent panel is now its own node entity, class `10.16`, with a validated K3 bend form — bent wall (two straight legs joined by an arc: L1/L2, angle A, radius R, width W, symmetric, bend axis, concave) or chord-arc (chord C, sagitta H, width W, shift T, bend axis, concave) — wrapping the developed flat panel body so thickness, faces and edges, material, banding, cutouts and order counts remain panel properties; the straight panel loses its bend field and toggle, and the Furniture Panels group gains a Bent panel ribbon cell with the `scene/bent` icon, palette command `panel.bent.create`, and a bent-only card editing the form through `panel.bent.set` (U218, ADR 0386, supersedes ADR 0346).

- Contact planes now catch a moving piece through scored candidate pairs: the Move and Rotate tools gain `Consider contact planes` switches (in the floating tool line and Settings › View), the active source/target pair is highlighted as quiet depth-tested planes within a 48 pt catch radius and a 28 % hysteresis, Tab/Shift+Tab or marker clicks cycle rivals, a tie waits for the pointer, and a drop writes one `node.contact.place` in one undo; Rotate keeps a bound item spinning only about its normal and magnetically snaps an unbound piece to a nearby opposing plane within 15°, while the Furniture ribbon gains a *Mate by contact* cell (`contact.mate`, `scene/contact-mate`) that picks a source then target plane with deterministic same-direction flip or minimal arc (U217, ADR 0385).

- Every selected body or container now draws the same `Contact planes` section in the common inspector: a plane list with the primary marker, `Add from face`, `Set primary`, `Remove plane`, `Move to…`, the bound target with `Detach`, and a view-state `Highlight contact plane` switch; planes render as muted, depth-tested source geometry (hidden behind solids, accent only for the selected, hovered or active plane), occluded planes are named in the status bar, Tab cycles target planes on one face, and all contact strings drop `host` wording for plain step phrases in both languages (U216, ADR 0384).

- A body now carries a set of contact planes instead of one: a node or part root can hold several planes (a cube top, bottom and side face), each with a stable id, origin, outward normal, tangent frame `(u, v)`, optional support/cutline and an optional primary flag; `node.contact_plane.add`, `.set`, `.remove`, `.primary` and `.clear` spend one undo entry each, mating two planes aligns anti-parallel normals (a same-direction source flips 180 degrees) and leaves in-plane slide and spin, a binding names the host, source and target plane ids and follows host motion or detaches when either plane goes, and a cutline derives its cutout against the named target plane (U215, ADR 0383).

- A generated project knowledge index and `cargo xtask kb <words>` lookup now search every registered command, class row, map row, ADR, domain chapter and skill offline and print ranked anchors, source paths and citations; `cargo xtask kb --write` regenerates `docs/knowledge/index.md`, `cargo xtask kb --check` runs in the gate, and `.pi/skills/project-knowledge/SKILL.md` documents the procedure (P36, ADR 0382).

- An array now repeats one object as a parametric grid: the placement card's Array section (and the command palette) creates an array controller with counts X/Y/Z, spacing X/Y/Z and Copies or Linked mode, its source and members are real nodes that render, pick and undo normally, linked members follow a source edit in the same revision while copies stay still, and *Bake array* flattens the controller to ordinary nodes in one undo entry (N48, ADR 0381).

- Moving a node to another group now preserves its world position: drag a selected scene-tree row onto a container row or use the container's context-menu *Move to group*, moving one or several top-most nodes in one undo entry while root moves, cycles, depth limits, locked nodes, product-inside-product and class host/mount rules are refused with a readable reason (N47).

- The render area can now be dragged directly over the picture with a visible frame: the Render place picture toolbar gains a `Region` tool beside `View` and `Camera`, a drag selects the rectangle live and keeps the Frame card's Area selector and four pixel fields synchronized both ways, dims the outside with a guide-ink outline, Escape cancels a drag before leaving the tool, and an around-node region is framed live (Y44, ADR 0379).

- A catalogue record now carries its Render appearance in the catalogue card — a Base render material and an optional Finish chosen from the workshop render library, with unset, missing-id and finish-needs-base states shown by name — and the same validated authoring is available headlessly through `z3l catalogue list|read|create|edit`, creating and editing thickness, width, properties and render material/finish; a missing record or a render base/finish the library does not carry is refused by name and role before anything is written (O46).

- Contact surfaces are now authored and placed from the Furniture tab's CONTACT SURFACE ribbon group — four icon cells for *Set contact plane*, *Place on contact*, *Detach from host* and *Clear contact plane* with step sentences in the status bar — instead of a placement-card form; an item carrying a contact plane now lands on an opposing allowed host face when carried in the move tool, a bound item in the rotate tool turns only about its contact normal, and the host face is highlighted live during both gestures (U214, ADR 0378).

- Dragging or rotating an authored camera now updates the view looking through that camera live in the same gesture instead of settling on release, and a camera view draws the camera's actual render field as a dashed passepartout frame matching its resolution, aspect and projection, following resolution, aspect and projection changes live (U213).

- A final render can now write diagnostic linear AOV pictures with `--aov <names>` (`raw`, `direct`, `indirect`, `albedo`, `normal`, `distance`, `variance`, `visibility` or `all`), each saved beside the output as `<stem>.<name>.png` with a stated scale and no exposure, look or sRGB curve, and `--denoise-levels 0..3` controls the filter depth (0 returns the raw samples unchanged); the default render path, render-batch, the document and the interface are unchanged (Y40, ADR 0375).

- A camera is now drawn in the viewport as a depth-tested wireframe object of fixed world size — a pyramid from its origin to a rectangular lens base with the camera aspect and a flat up triangle above the lens — so furniture occludes it, it scales with zoom, and it is picked and dragged like any frame geometry while staying out of the final render and out of the view looking through that same camera; Settings › View gains a Camera figure size slider (40–1600 mm, default 200 mm), and a camera created without a target now takes a level photographic default aim 20° down instead of looking at the floor (U212, ADR 0374).

- A final render can now sample one wavelength per path in an opt-in spectral mode (`z3l render --spectral`), evaluating light colours, glass absorption and continuous dispersion at that wavelength and converting through CIE XYZ to linear sRGB while the default RGB path stays byte-identical; `z3l render` also writes 16-bit PNG and TIFF (`--format png16|tiff16`) through the same look and sRGB transfer as the 8-bit PNG, and spectral mode names incompatible switches (photon map, light mix, reservoir, learned denoiser) as readable refusals (Y35, ADR 0371).

- An in-tree reference bench measures final-render quality against five stored converged 32 × 24 linear fixtures (interior daylight through glass, glossy metal and lacquer, a caustic through a pane, wood and parquet, plus a photon-map caustic estimate), prints per-fixture RMSE and PSNR with thresholds headlessly through the GPU device tests, checks that denoise off, one light off and the photon map move the metric in the expected direction, and documents the `Z3L_BENCH_REFRESH=1` refresh procedure (Y36, ADR 0372).

- The `node.cutaway.set` toggle is now drawn on the panel card above every family tab and on the object card for a single selection, in both cases in one undo entry (U211, ADR 0370).

- The placement Card now authors contact from the interface: *Set contact plane* arms a surface pick that writes the plane origin and outward normal in one undo, *Flip normal* negates it before the click, *Place on contact* picks an opposing allowed host face and binds the item, and *Clear contact plane* removes it; the translate tool slides a bound item on its host face, jumps it to another valid host under the pointer and refuses a lift with a named reason; deleting a host detaches its bound items while keeping their placements (H5, ADR 0369).

- Furniture finishes gain three physically based channels in the material window, CLI/MCP material edits and the tracer: subsurface scattering (weight and radius up to 100 mm), anisotropic GGX metal and coat along the drawable's grain, and glass dispersion that fans a bright edge into an ordered spectrum; neutral defaults keep existing materials and renders bit-identical, and a workshop library written before schema 13 no longer opens directly: Upgrade library (or `z3l materials --upgrade`) converts it explicitly and keeps the old `library.json` as a backup (Y34, ADR 0368).

- An interior asset library holds one origin-zero part per prop, filed in semantic folders beside the nomenclature packages: the scene tree gains an Interior assets section to save a selection as an asset, insert an asset and promote it to a nomenclature item, while `z3l assets list|save|promote` and `catalogue.relink` reach the same operations headlessly; four instances share one part document, a pure interior asset adds no order line and a promoted commodity is counted in the order (N45, ADR 0367).

- A room shell built by `scene.room.create` is now a group of constructive bodies instead of furniture panels: walls with openings are one extrusion with boolean difference cuts, frames and glass are box bodies, every piece carries the standard room material and cutaway flag, and room pieces have no panel kind, catalogue material, banding or machining (N46).

- The opt-in photon map now gathers indirect light in a compact normal-aware hash grid and also emits photons from emitting faces and an HDR environment, so glass caustics, metal, diffuse indirect light and partly occluded windows clean up at 32 samples while switching it off keeps the old picture byte-identical; the photon count and resolution caps are checked by name before a table past 16 MiB is allocated (Y33, ADR 0366).

- A panel or constructive body now blocks by its real surface, so a ball passes through a panel cutout and stops on its rim and a sink seated in a cutout worktop is accepted while a solid worktop refuses it; a mounted item's contact cutline derives an ordinary through cutout on its host panel that follows its slide and turn and disappears on detach in the same undo entry, and the panel card's Machining section gains Cut by contour (the same `panel.cutout.cut` command) to draw a closed contour on a face and cut it in one undo entry (H4, ADR 0365).

- Procedural decor pictures can now be generated in the material library: the Textures tab's Create asset menu gains `Generate texture…` for wood, parquet, laminate, marble, ceramic and fruit sheets with name, texel size, sheet size, repeat, seed, palette and optional Surface decor attachment, and the same operation is available through `z3l materials texture generate` and the MCP `materials` tool (Y30, ADR 0364).

- A render can clean many lights and partly occluded windows with opt-in reservoir reuse of direct-light samples (`--reservoir`, `--reservoir-lights`), off by default so the picture without it stays byte-identical, refusing by name a light mix, a hostile candidate count or past 1.5 GiB (Y29, ADR 0363).

- An asset can now carry a contact plane and stick to an opposing host face: a pendant hangs from a ceiling or a permitted panel underside, a handle slides along a facade face, and moving the host carries the attached item in the same undo entry, while lifting or tilting a bound item is refused with a sentence; a part document's root carries its plane, the placement card names the host and offers Detach from host, and insertion accepts only a host face whose normal opposes the plane within 15° (H3, ADR 0362).

- A class now names the contact surfaces an object or fitting may stand on, and the class registry gains the interior family with a pendant, faucet, vase, plant, fruit bowl and books: a chair or a pendant stays in its contact plane when the object move drags it, the insertion arm refuses a surface or host class the record's class does not admit with a sentence in both languages, and flattening a group or a component into its parent checks each child's host class (T22, ADR 0361).

- A solid can now be lofted through two or more ordered closed planar sections: the Model tab's Loft cell (and the command palette) collects closed drawings in click order with a live preview and commits one body in one undo entry while consuming the drawings, the object card lists the sections with earlier/later/remove rows and both capped or collapsed ends, and `object.loft.*` edits one part at a time as one undo entry (`object.loft.create`, `object.loft.from_paths`, `object.loft.section.add`/`remove`/`reorder`/`set`, `object.loft.ends.set`) (F2, ADR 0360). A scene file written before schema 59 no longer opens directly.

- A render can keep one channel per scene light with the opt-in `Light mix` switch (off by default, so the picture without it stays byte-identical): while a mixed picture is kept, the Scene lights card's rows switch, scale (0–400 %) and colour each light and recompose the shown and saved picture without tracing again, leaving the scene's lights and session visibility untouched; the mix refuses by name past 8 scene lights or 1.5 GiB and together with a photon map, a time budget or the learned denoiser (Y27, ADR 0356).

- The Render place's Frame card gains an Area selector — Whole frame, Crop rectangle with four pixel fields, or Around node with a scene-node picker — rendering the same padded plan as the CLI into an image of the rectangle's size, with one sentence for a crop outside the frame or a missing node and the crop kept across a light-mix recombination (Y28, ADR 0357).

- A plinth is built as K3-Mebel builds it: a Plinth cell in the Furniture ribbon's Panels group (and the same in the command palette) builds one plinth along the joined lower edges of facades, automatically across every floor-standing cabinet or freely between two points, straight or bent with a radius; it is a panel of 100, 120 or 150 mm or a furniture profile whose section is the chosen plastic plinth (`object.plinth.create`), adjacent runs join into one plinth in one undo entry, and the Type row on the panel and profile cards swaps the entity in place (`object.plinth.type.set`) (N43, ADR 0355).

- A furniture profile is one body for every linear purpose — plinth, cornice, edge profile, hanging rail, filler and sliding-door profile — the purpose coming from its class row: the profile card now shows K3's Parameters, Generatrix and end treatment, and Finishes groups, adds the section's angle to the guide tangent (`object.profile.orientation.set`), compiles onto the shared sweep, and draws a bent or round profile with smooth normals (N44, ADR 0354). A scene file written before schema 58 no longer opens directly.

- A section can now be swept along a 3D guide with a taper and a twist: pick a closed drawn profile and an open drawn path as the trajectory (the Model tab's Sweep cell and the command palette arm a two-step mode that names every step in the status bar, previews the swept body in place of the profile, and stores it in one undo entry on Enter or ✓ while consuming both drawings), then edit the tangent angle, the end closures and each station's scale and twist on the object card's Sweep section; `object.sweep.*` edits the parametric body, which the kernel cuts and measures beside its mesh (F1, F3, ADR 0353, ADR 0358). A scene file written before schema 57 no longer opens directly.

- The final render can be lit by an HDRI environment or a physical sun and sky, and a point or rectangular lamp can carry an IES photometric profile: the Render place gains an Environment card and the Light card a Photometry section, both editing the scene in one undo entry, while the CLI carries the scene's environment and a missing field leaves the old picture byte-identical (Y32, ADR 0352). A scene file written before schema 56 no longer opens directly.

- A camera's lens reads in photographic numbers: the camera card edits focal length in millimetres, f-stop, sensor height and focus distance, converts them to the stored aperture and field of view, and disables the f-stop in orthographic view with a sentence (Y31, ADR 0350).

- The Model tab gains a Profile cell in its Create group and the command palette gains the same entry: one press creates a profile member with a 40 × 20 mm section and a 600 mm straight guide in one undo entry, ready to edit on its card (X169). A new kind of object now always ships with its creation control, not only a command (AGENTS.md §1.3).

- A profile is a body of its own, as in K3-Mebel: a closed section contour is swept along a straight or quarter-arc bent guide with section placement (mirror X/Y, turn, offset) and trimmed or angle-cut ends, the object card gains a Profile section with the guide, section and end groups, and `object.profile.create`/`guide.set`/`section.set`/`ends.set` undo in one step (N42, ADR 0349). A scene file written before schema 54 no longer opens directly.

- A photon map cleans glass, metal and diffuse indirect light at 32 samples: `--photon-map`, `--photon-count` and `--photon-resolution` run a GPU photon pass into a world grid and gather it at diffuse surfaces, off by default so the picture without it stays byte-identical (Y26, ADR 0348).

- A panel can be bent as K3-Mebel's bent wall or wall arc: a bend record stores the two straight runs and radius or the sagitta, the finished board — cutouts, banding and end treatments included — deforms around the arc while its developed size stays the flat size, the Shape category gains a Bend section with the K3 numbers and a live preview, and `panel.bend.set`/`panel.bend.clear` undo in one step (D9, ADR 0346). A scene file written before schema 53 no longer opens directly.

- One command bands a matched panel set's edges, chamfered corners and contour ring segments from one catalogue record in one revision and one undo entry (`panel.edge_banding.set_many`), and a catalogue record's length starts at 0.4 mm so a 0.5 mm edge band can be stored (N41).

- A rectangular light behind a wall opening is sampled through the aperture itself, so a window behind its frame renders at 32 samples as clean and as bright as the same light standing in the opening (Y24, ADR 0345).

- The Frame card now carries Bounces (1 to 2048 paths deep, 24 by default) and Sample clamp (0 off, a linear-radiance ceiling on one sample), with `--bounces`, `--clamp` and the matching render-batch sweep keys, so a maker can trade indirect depth and fireflies for clean fast plates (ADR 0344).

- The Render place has a Global light switch, off at start: a scene's authored lamps are the whole lighting unless the maker turns on the built-in key and studio environment, and a Scene lights card lists every light of the scene with its own session checkbox beside the picture (ADR 0342).

- A finished render now ends in a look you can grade without tracing again: a choice between today's filmic curve and an AgX-like one, white balance, soft glare, contrast and saturation, vignette and chromatic aberration, whose neutral defaults keep today's picture and whose controls re-tone the kept picture and the next Save (Y22, ADR 0334).

- An optional learned denoiser refines the filtered picture on the linear samples and their guide in our own WGSL, off by default beside Denoise and selectable with `--neural-denoise`, beating the wavelet filter on 16- and 32-sample renders while leaving edges where it drew them (Y20, ADR 0335).

- A render can be given a time budget in seconds (`--time-budget` or the Frame card), so it finishes on the samples it has and reports how many it took, and a budget run filters the direct and diffuse indirect light apart with the indirect part demodulated by albedo to keep board decor sharp (Y21, ADR 0336).

- The render materials window gains a Procedural maps tab that manages the sixteen built-in relief structures and named workspace maps with generated previews, Use on material and Delete, and the Emboss card replaces its seed number with a four-tile Variation picker and a Save as map recipe that is stored with a backup; a materials library written before schema 11 no longer opens directly: Upgrade library (or `z3l materials --upgrade`) converts it explicitly, copying a decor's placement onto its normal map, and keeps the old `library.json` as a backup (U205, ADR 0333).

- A normal map has its own placement like V-Ray's per-map UVW transform — tile width and height, offset X and Y, grain angle and projection — so it renders without a decor and no longer inherits the decor's tiling; the material window also gives the preview an exposure control (0.25–4.0×), 4/12/32 sample buttons, three direct 512/1024/2048 px resolution buttons, closer wheel zoom and the owner's Pozitano facade as the default reference model, turned so its carved face meets the camera and key light (U205, ADR 0333).

- The assistant and the command line can now do every render-material act the window can: create Surface and Light assets with an immutable type, edit every rendered channel including emboss presets or custom rows and Light colour, temperature, mask, directionality, near fade and two-sided controls, manage textures, folders, external libraries and library packages, trace a material preview and read every channel back through the query — all through one shared, validated, backed-up layer that never writes the library files directly (J34, ADR 0323).

- The material window's inspector follows the asset type: a Light shows its own emission controls — temperature mode (kelvin) or colour, intensity, directionality, near fade start and end, a two-sided switch and an emission mask picture — and no Surface card; a Surface gains an Emboss card that switches the procedural relief on or off, picks a built-in pattern or a custom row, and edits depth, tile size, grain angle, seed, ridge roughness, valley contrast and the generator's own settings (U201, ADR 0332).

- The material window's preview draws one chosen shape at a time — a flat board, a cube, a sphere or a model (built-in handle, support and carving, or your own STL/glTF file) — in one of three studios (dark, studio room with softboxes, light), with Live/Paused, Render once, a 512/1024/2048 px preview size, a pin that holds the shown material and Reset camera, all view state that never touches the scene (U203, ADR 0331).

- The material window's Textures tab is an asset view over a library's `textures/` folder: a tree of the library's texture folders, a searchable list of the pictures (including ones no material names yet) and a preview that shows a decor's sRGB colour or a normal map's linear data; a workspace texture can be renamed or moved into a subfolder (the records that name it follow, keeping `library.json.bak`), replaced in place (the old picture kept as a `.bak`), duplicated and deleted while no material names it; a standard or external library's textures are read-only (U202, ADR 0330).

- A render material can carry a procedural emboss: sixteen built-in EGGER-like structure presets (gloss and matt films, pores, wood figures with knots and cracks, brushed fibres) or a workshop's own row of scale, depth, grain angle, seed, roughness contrast and generator settings generate a seamless normal-and-roughness relief map that the preview and the render read; a workshop material library written before schema 10 no longer opens directly: Upgrade library (or `z3l materials --upgrade`) converts it explicitly and keeps the old `library.json` as a backup (Y19, ADR 0329).

- A Light render material is an emission-only asset with its own controls: a colour or a blackbody temperature in kelvin, an intensity, an emission mask picture, a directionality that narrows the beam, a near fade that removes the hot spot close to the emitter while the far falloff stays and a two-sided switch; the renderer samples an emitting surface as a light source by its emitted power, so an emissive board lights the room and a closed sphere emits outward in every direction. A workshop material library written before schema 9 no longer opens directly: Upgrade library (or `z3l materials --upgrade`) converts it explicitly and keeps the old `library.json` as a backup (Y18, ADR 0328).

- A render material's decor grain is one continuous numeric angle 0–360° in the material window (one shared field, no quarter-turn buttons), and the Surface inspector no longer shows emission controls — emission belongs to the Light asset type; the library format carries the one direction field, and a workshop library written before schema 8 no longer opens directly: Upgrade library (or `z3l materials --upgrade`) converts it explicitly and keeps the old `library.json` as a backup (U200, ADR 0327).

- The render material library is managed as a portable folder package: folders nest and can be renamed or moved (their records follow), workspace materials and textures can be renamed (a texture rename rewrites every record path and keeps `library.json.bak`), an external library name can be renamed, Save library as writes a self-contained `library.json` + `textures/` folder, and Library actions exports or imports a stored `.zip` of the same layout and connects the imported library read-only; a conflicting target or read-only record is refused with a sentence and writes nothing (U199, ADR 0321, ADR 0326).

- The materials window is a render-asset editor: a library tree on the left selects libraries, folders and records (a click selects, the chevron folds), the centre shows a folder's contents or the selected record's settings, and the preview sits on the right with shape, environment and reset-camera icons plus live, render-once, resolution and pin view-state controls; Create asset offers Surface and Light (Texture on the Textures tab) separately from New folder scoped to the selected node, map slots use compact ellipsis and trash icon buttons, and `?` help buttons keep explanations in tooltips (U198, ADR 0319).
- A Light asset is a stored material type created as Light and never switched from Surface, a library records folders that hold no record yet, and a workshop library written before schema 7 upgrades explicitly to it with the old file kept as a backup (library schema 7, U198, ADR 0319).
- The materials window no longer opens by itself at start: an older workshop library is named in the status bar and keeps its Upgrade library / Keep the standard set offer on the window, which opens only when asked, and declining clears the sentence without writing (U198, ADR 0325).

- Materials are safer to tune: the material window's Save writes the draft, Reset discards it or restores a modified standard material to its built-in value, a standard record can be edited in place as a workspace override, the library list folds into collapsible libraries and type folders (Metal, Wood, Glass and so on), a record's folder is editable, a decor record shows its picture as a chip that follows the draft, and the 3D preview orbits by dragging, zooms with the wheel and resets its view (U197, ADR 0317).

- The workshop's render-material library can be edited and previewed without a window: `z3l materials set <id>` changes a record's roughness, colour, coat weight and gloss (`--coat`, `--finish`), coat ior and tint, fibre axis or name with the same range checks as the material window, prints the record it wrote back, and keeps the old `library.json` byte for byte as `library.json.bak` before the atomic write; `--dry-run` writes nothing, the standard set and an external library are refused by name as read-only, and `z3l materials preview <id> --out <path>` traces the record to a PNG with the window's preview scene. A recipe line `{"material": {…}}` stores a scene-local material record in the scene file, which a render and a viewport use in front of the workshop library without changing it (U194).

- A render can be cropped to a rectangle of the full frame (`z3l render --crop x,y,w,h`) or to the screen rectangle framing a node (`--region <node>`), with the same rays, tracer and exposure as the full render; `z3l render-batch` sweeps size, samples, studio, exposure and camera from repeated `--sweep key=v1,v2` flags or a JSON manifest, reading the scene once and writing numbered PNGs, a contact sheet and JSON metadata, with a bad parameter refused by name and a geometry failure naming the variant (U192).

- Command help now carries unit-explicit examples: `z3l command <id> --example` prints a minimal parameter object with the units its fields carry named and a sentence, `z3l commands --examples` prints every example, and `z3l run --dry-run` echoes each parsed parameter with its unit and refuses a placement or length past the scene's 1 km bound with a sentence naming both millimetres and micrometres (U193).

- A panel's and an object's card edits where the node places its material's picture: the tile width in millimetres, the offset on the node's own X and Y, a quarter turn and a clear row returning to the material record's numbers, beside the render material slot and only when the record names a picture (Y17, ADR 0252).

- `z3l query` is script-friendly: `node --id <n> --full` prints one node's placement, world matrix, outline segments with local and world coordinates, banding, bevels, profiles, machining and materials; `nodes` gains `--jsonl`, `--fields`, `--in-bounds x0,y0,z0,x1,y1,z1`, `--near x,y,z,r` and `--under <node>` alongside `--compact`; and `z3l scene info <scene>` and `z3l scene diff <a> <b>` print scene summaries and node-by-node changes, while the existing JSON answers keep their shape (U191).

- A material's decor states which axis of its picture the board's fibre runs along — the picture's width (the default for a file written before the field) or height (a portrait scan) — and a panel's texture direction now places that fibre: a portrait material with no panel direction runs its grain along the panel's length, `AlongLength` and `AlongWidth` put the fibre on the board's X and Y, the material window draws the fibre-axis choices, the Basis import carries a panel's `TexDir`/`TexAngle`, and the order package's `grain` column follows the panel's direction (U185, ADR 0314).

- A workshop material library written before schema 5 no longer opens as the current schema: it upgrades explicitly through `z3l materials --upgrade` or the material window's *Upgrade library* button, keeping the old file beside it as `library.json.v4.bak` (library schema 5, U185, ADR 0314).

- A compact camera button beside the viewport's orientation widget opens a picker that lists the active view's choices — *Free view*, the scene's authored cameras and the five standard orthographic views — marks the active leaf's current camera or standard view, and switches it without touching the document or the render camera; it fits beside the corner even at the narrowest window and opens from the keyboard (U188).

- Every viewport leaf keeps its own camera: the camera card can make the active view look through an authored scene camera or pin it, navigating an unpinned view returns to its free camera, a pinned view shows a camera badge with a lock, and the scene's active camera is only the render camera, so ticking the render toggle no longer replaces every view; the viewport cutaway follows the view's eye while the final render follows the active camera, and the scene still stores only `active_camera` (U184, ADR 0313).

- A scene can be geometry-checked before render: `z3l validate <scene>` (alias `z3l eval`) builds every panel, object and instance through the geometry kernel, reports each refused node id and sentence, exits nonzero on failure and writes nothing, with `--json` for a machine report; `z3l run` checks the result by default unless `--no-check`, `z3l render` fails instead of writing a blank picture when a visible node or its `--only` target cannot build, and `z3l inspect --geometry` carries the same checked and failures list (U190).

- The panel card's end-profile rows explain a refused or banded edge before a radius is typed: a beveled edge says why and offers *Clear bevel* with no radius field, a banded edge says the profile trims its band and offers *Clear band*, an overlapping whole-contour or edge profile names its conflict, and radii over the panel thickness are refused with a sentence (U189).

- *Find in tree* in the node context menu, the scene tree search header and on Ctrl+F clears the tree filter, opens every ancestor and scrolls the selected node's row into view, bringing the tree panel back if it was hidden or folded, without changing the document (U187).

- The inspector's first row names the selected node's kind — with a glyph for panel, group, object, camera, light, instance and drilling — its name and a readable identity such as a panel's thickness and material or a group's children, and a group offers *Enter group* to open its contents without changing the document (U186).

- A postform end profile follows a contour ring and curved plan edges: a whole-contour roundover on a rounded worktop and profiles on ring segments build, a baked rectangle carries its profiles onto the ring, and a decor on a curved side face reads continuously along the edge (N40, ADR 0312).

- A postform end profile carries K3's full roundover section — top and bottom radii, thickness shift, offset and length along the edge, an optional finish section and a cutout/contour target — edited in the panel card, exported in the order package's `profiles` table, and the K3 operation-25 input array imports to the record; scene files from schema 51 no longer open (N39, ADR 0311).

- A panel end can be rounded into a postformed worktop edge: `panel.edge_profile.set` / `.clear` give a rectangle edge a face-A roundover radius up to half the board thickness, edited in the panel card's *End profiles* section with a section preview, and planar decor now runs along the edge and across the thickness on side faces instead of smearing the end (N38, ADR 0308).

- A panel's material carries a texture direction: along its length, along its width or at an angle in 0°..360°, edited on the panel card beside the render material and written through `node.decor_direction.set` in one undo entry; a material record may name a default direction, and clearing the panel's direction returns to it. The viewport and the final tracer turn the decor coordinate by it, and an angle outside the range is refused by name (U183, ADR 0307). Scene files from earlier builds no longer open (scene schema 51) and a workshop material library from schema 2 or 3 upgrades through `z3l materials --upgrade` (library schema 4).

- An import names a node the source left unnamed from what its geometry is — a panel, board, profile, frame, cylinder, sphere, cone or mesh with its size — and keeps a name the source states; `node.name.auto` names existing nodes by an explicit list, a name pattern or the import's placeholders, and the scene tree gains a search field with kind, geometry, missing-material and hidden filters, a match count, and the same name filter on `z3l query nodes --name` (U182).

- A workshop's render material library of an older schema is now reported with its file, both schema numbers and the backup path an upgrade would keep the old bytes in, and can be upgraded explicitly from `z3l materials --upgrade` or the material window's *Upgrade library* button: the old file is kept byte for byte as `library.json.v<schema>.bak`, the validated records are written in the current schema, and a current, newer or unconvertible file, an external folder or a declined offer is written nowhere (U181, ADR 0306).

- The viewport picture can be saved as a PNG: **File > Save viewport picture…** and `z3l viewport <scene.z3l> --out <path> [--size <w>x<h>]` write what the viewport draws — the active authored camera when the scene has one, the fitted view otherwise, at that camera's frame size or 1920×1080 — without touching the scene, its selection or its undo history (U180).

- A diagnostic render can frame one node or group and omit named nodes: `z3l render --only <node>` and repeated `--hide <node>` (and the MCP `render_preview` request's `only`/`hide` fields) filter the evaluated frame on a copy without writing the scene, frame the isolated node's bounds, and refuse a node id not in the scene (U179).

- `z3l materials` and the `render_materials` query list the workshop's merged render material library — global id, name, library origin, read-only flag, base channels and compact decor and roughness summaries — with `--library`, `--name`, `--id` filters and a `--short` one-line mode; a library that cannot be read is reported as a sentence naming the file, and the assistant reads the same list through its `query` tool (U178).

- Cameras and lights can be aimed at a world point: `look_at` on `camera.create`/`light.create`, `camera.aim.set` and `light.aim.set` point local `-Z` at a target with up near world `+Z` and refuse a target at the eye, the camera and light cards carry target fields, and `light.rig.create` stages a room rig of Key sun, Window, Fill, Ceiling and Pendant lights in one undo entry (U177).

- One `scene.room.create` command builds a room shell — floor, ceiling, four walls and rectangular window openings with an optional jamb/sill/head frame and centred glass — as one group of painted boards with no catalogue board needed, the near side marked for the cutaway, in one undo entry (U176).

- A wall, object or room group can be marked to cut away from the camera: the saved `cutaway` flag (written by `node.cutaway.set`, one undo entry) leaves the wall out of the frame while the active camera stands outside its outer side and brings it back from the room side, so a reopened scene keeps its cutaway where the session's hidden flag does not (U175).

- The inspector now warns about two panels whose broad faces share a world plane and overlap (`coplanar_faces`, naming both parts, the axis, the plane and the area) and summarizes a scene's import leftovers once (`import_leftover`: closed paths, meshes under 5 mm, flat fragments, degenerate extrusions and empty containers); the command line, the assistant and the MCP `inspect` tool read the same list (U174).

- `node.material.set_many` and a `node.delete.many` selector edit a whole group of nodes in one command and one undo entry: the selector picks by kind, geometry kind, group subtree, world box, size threshold, render material or missing material and name substring, a dry run reports the matched ids and a selector that names an unknown key or matches nothing is refused with a sentence (U173).

- `z3l query <scene> nodes` and the assistant's `query` tool list one row per node with its geometry kind, vertex and face counts, local and world bounds, material, render material and import leftover class, filtered by kind, geometry kind, group or missing material and capped by a row limit, with `total` and a `leftovers` summary of closed paths, submicro meshes, flat fragments, degenerate extrusions and empty containers (U172).

- The built-in assistant carries two workflow skills inside the program — cleaning and materializing an imported scene, and checking a render visually — and reads them in full before acting when a request matches (U171).

- A built-in standard material library ships with the render: metals, glass (clear, frosted, mirror,
  brown and yellow tinted and a few RAL tints), wood, plastics, laminate floors, wall paints and RAL
  paints, wallpaper, a matte ceiling and two lacquer finishes, each base with procedural roughness
  variation; the material window groups records by library, copies a read-only record into the
  workspace to edit it, and connects or disconnects external material library folders (U170,
  ADR 0305).

- The material library schema is now 3: a base may name a procedural `roughness_noise` pattern,
  strength and scale, and the preview and final render vary roughness across it; library files of
  schema 2 no longer open (U170, ADR 0096).

- The Render menu opens the material window, and the window is a full surface editor with a 3D
  preview traced with the draft on a plane, sphere and cube: a decor tile has independent width and
  height in millimetres, offset, projection and turn; a base has specular, emission, sheen and bump;
  a normal map and a coat tint are authored beside them; and the tile and coat IOR fields keep
  their fractional parts (U169, ADR 0251, ADR 0243).

- The material library schema is now 2: `library.json` decor tiles carry `width_um`, `height_um`,
  `offset_um` and `projection`, and a base may name a tangent-space normal map; library files of
  schema 1 no longer open (U169, ADR 0096).

- The render place is a picture viewer with a camera mode, a card rail and a Render menu beside File
  (also `F12`): the picture pans and zooms by default with Fit and 1:1, Camera mode turns the scene
  with an immediate draft preview and redraws the full image on release, and the ready sizes now
  cover the window draft, four screen resolutions, A5/A4 at 300 dpi and two photo prints (U167,
  ADR 0304).

- A render can choose any camera in the scene without changing the document's active camera, and a
  camera now stores its own frame size in pixels, edited on the camera card and used by the render
  place's *Camera size* reset; a camera's frame defaults to 1920 × 1080 (U167, ADR 0304).

- The picture in the render place can be turned: drag to orbit the scene, right-drag or Shift-drag
  to pan and the wheel to zoom, with a `Free orbit` camera and `Reset to scene camera` in the rail; a
  settled gesture redraws the picture from the new camera and never changes the document (U163,
  ADR 0300).

- A studio still life ships as a recipe: a 1400 × 800 × 40 mm oak board carrying three blocks, a
  brass ball, a glass ball and a walnut vase on a grey floor, seen by an authored camera under a key,
  a fill and a rim; `app/tests/recipes/studio/` carries the scene and the workshop library it names,
  and an ignored test renders it to one PNG (U161).

  - The catalogue window edits the registries row by row — kinds, sets, properties, units and folders —
  and files records into a folder tree, including by dragging one onto a branch; deleting a folder that
  still holds records or children is refused naming them, and a package marked read-only refuses writes
  with a sentence (O23, O28).

- A supplier's price or stock arrives as an overlay from a named source, several sources can answer for
  one record at once, and the card lists them under *Where to buy* with the preferred source first
  (O24).

- A catalogue record names a picture or model as a file inside its package; the file is resolved
  through the workshop's own packages first and a changed file is reported as a new version rather than
  swapped silently (O25).

- Many records are selected in the catalogue table and edited in one write and one revision, with a
  bar that names the count and offers only the fields every selected kind accepts; archiving asks once
  before it writes (O29).

- A package states its own index and stamp, so the editor's poll reads one file per package instead of
  every record file; a package written by an older build still opens (O30).

- A fitting class names the surface it attaches to — a panel face, an edge, a niche's walls, an underside
  or freely — and the insertion preview clings to that surface, slides along it and refuses any other
  surface in words (O31, ADR 0094).

- A mechanism is a class whose parts a hardware rule table names: a hinge resolves its cup, plate and
  cap from the build's numbers, and the order package writes one priced fitting row per part (O32).

- A record whose library holds no model warns before it is placed, with the choice to place the
  phantom from its own numbers or to wait for a model and be refused by name (O33).

- The wardrobe recipe places its four legs and hanging rail as classed catalogue records, so they are
  cut in the list and priced in the order package instead of being drawn as uncounted bodies (O17).

- A bought system is one record whose articles, prices and stock live in a variant matrix keyed by its
  axes; a missing cell is a sentence naming the record, every axis value and the source (O40, ADR 0273).

- The catalogue card attaches a record's model: choose a scene file, and it is copied into the
  package's parts folder, hashed, and linked to the record in one revision (O41, ADR 0149).
- The catalogue imports a downloaded hardware set folder as one package: its XML nomenclature base
  becomes records filed under the group paths, each Basis `.fr3d`/`.f3d` document is converted into
  our own part scene file and linked by its article, its thumbnail becomes the record's picture, and
  supplier prices land as quotes in one overlay (O42).


- A part's surface is assembled from a base material and an optional finish chosen as two library
  records — a veneer and a lacquer — that compose into one surface; a finish named without a base is
  refused by name, and a catalogue record naming a missing base or finish reports the gap with the
  half it answers to (O18, ADR 0243).

- A placement rule is a row in the registries directory: it is created and edited in the catalogue
  window with its axes and its result, saved into the package it belongs to, and a read-only package
  refuses the write with a sentence; the records tab no longer carries a mode switch (O44).

- The catalogue window is three tabs over a navigator: a workshop's records arrive as a table whose
  header sorts it and whose filter answers a keystroke, with the record's card beside it, and a
  package of a million rows stays responsive because the table draws the rows an index answered
  instead of walking the catalogue inside every frame (O26, O27, ADR 0257).

- A part imported from a K3-Mebelshchik project whose own surface is a box, a ball or a cone arrives as
  that shape instead of a triangle soup: a box comes with the three sides its own geometry states, so
  its contour and its height are the document's numbers and the card resizes it, and the class the file
  did not state stays empty. A part that is no shape this build makes — a hinge, a bored block, a
  dowel — stays the mesh the file drew, and the log says how many of each (K15, ADR 0270).

- A board's fastener row names the board it stands against, and the line becomes a joint that measures
  the contact patch between the two; the joint's own row picks the rule it is laid by, and a click on
  the fasteners a joint places selects the joint (U159, ADR 0295).

- A panel's card lists the fastener joints that name it: the record, the boards it joins, how many
  fasteners the run places and the «Пятно контакта» switch, so a run that measures the stretch two
  boards really share says so and a joint whose patch meets nothing says it places nothing (K13).

- An order package carries a `joints` table: one row per fastener joint, with the boards it joins,
  the end that carries the run, the record it is bought as, the count its layout rule derives and the
  plug it wears, so a shop reading the package is told how many connectors hold two boards together
  instead of only what a single panel is drilled with (K13, ADR 0150).

- A panel's material is chosen in a browser window over the scene: the catalogue's sheet families on
  the left, a search field and the rows the directory holds in the middle, and a preview on the
  right; the panel's material row is a button naming its current record, and the pick is one undo
  entry (U141, ADR 0297).

- A panel's fastener section is one short row per line — the end it runs along, a button carrying the
  record's name and the delete button — and the `+` in its header opens the same parameter card the
  name opens; confirming writes one undo entry and Escape cancels without a write (U147).

### Changed

- A selected object is outlined by its silhouette — the outer contour seen from the current view — instead of every form edge lighting up in the selection colour, and the outline follows the camera as it turns (X168).

- Procedural emboss now keeps the grain spacing of a real 1300 × 2800 mm EGGER decor scan on every board size: wood presets draw finer bands and lines with gentler warp, fibre pores are physical millimetres, preset relief depths are calibrated so ST22 is linear deep pores rather than coarse grooves, and the existing EGGER materials in the workshop library carry their matching board-sized emboss (U210, ADR 0341).
- Procedural emboss now covers the whole board once instead of repeating a 240 mm tile: the Emboss card carries Board length and Board width (default 2800 × 1200 mm), the generator builds one non-periodic map at about 1 mm per texel with the long side capped at 2048, and wood figures stretch across the full board without a frequent repeat; an older workshop library (schema 11) must be upgraded to schema 12, and `--emboss-length-mm`/`--emboss-width-mm` replace `--emboss-scale-mm` (U209, ADR 0340).

- Emboss wood structures now run in long, flat-sawn grain: the Emboss card shows a Grain stretch control for every pattern, the wood presets carry values from 16 to 22 for long straight fibres and cathedral arches, and editing the stretch on a preset turns the draft into a custom row (U208, ADR 0339).

- The Learned denoise checkbox now says `next render` and its tooltip explains it refines the filtered picture on the next render, most visibly at 8–32 samples, because it needs the linear samples and cannot re-blend a kept picture live (Y20).

- The material window's 3D preview pans with a right or middle drag (Reset view clears it), the coat tile shows a labelled base and coat cross-section, an empty normal map says so without the yellow circles or a generic placeholder icon, roughness variation draws a smooth pattern, emboss wood figures flow in long grain with cathedral arches around knots, and the built-in Support preview model is named Bracket (U206, ADR 0337).

- The material window's centre is a fixed settings column beside live channel preview tiles for Base, Decor, Normal map, Coat and Roughness variation, with Emboss across the width and its relief preview on the right; a folder picker replaces the free-text Folder field, every colour row gains a colour well, labels share one left-aligned column while numbers right-align, adjacent buttons have a gap, toggles keep their rows in place, the redundant type/id/library line is gone, `?` opens on click, textures are filtered by All/Base/Normal maps/Masks/Unused, and the material and scene trees move with arrow keys while workspace materials drag onto folders with a backup (U205, ADR 0333).

- After a finished render the Denoise switch and its new strength (the share of the filtered picture blended into the samples, 100 % by default) rebuild the shown picture and the next Save from the kept pair without tracing a sample again, and `z3l render --denoise-strength` names the same share in percent on the command line (Y23).

- The render materials window is wider and calmer to scan: a 1216×752 golden-ratio layout with a 248 pt library tree and 320 pt preview, compact icon actions with tooltips and accessible names, two-column setting cards, aligned units and truncated labels, and a Textures tab built as a thumbnail card grid whose right inspector shows the selected picture, its facts and the materials that name it (U204).

- A K3 import no longer keeps a false stored name as a node's identity: where the file's name is machine-like (a group called `81_1`) or contradicts the geometry (a 4 mm back sheet called `Цоколь`, a 38 mm worktop called `Карниз`), the node takes a geometry-derived name — a panel with its millimetres, a group summarizing the panels and parts below it — while the source's own word stays beside it as the `source.name` property, a truthful name is unchanged, and the import report counts the corrections (I8).

- A material record can name a folder, and the material library schema is now 6: a workshop `library.json` from schema 5 no longer opens until it is upgraded through `z3l materials --upgrade` or the material window's *Upgrade library* button, which keeps the old file as `library.json.v5.bak` (U197, ADR 0317).

- The selection outline's width and colour are workspace settings in Settings › Viewport › Selection, with a reset, and a fresh workspace draws the outline thinner at 1.5 pt instead of 2.25 pt (U196).

- The viewport anti-aliases its panels and lines with 4× multisampling, so a slanted panel edge and its outline read as smooth pixels instead of a staircase (U195).

- Scene files written at schema 49 no longer open: a camera now carries its `size` in pixels, and
  the format is schema 50 (U167, ADR 0304).

- Render is a mode of the scene in front rather than a tab of its own: the window's header opens it,
  the place names that scene and its camera, carries a way back, and every open scene keeps its own
  picture, numbers and run, so switching documents no longer shows the previous cabinet's plate (U161, ADR 0298).

- The render rail puts Render first, lets a preset choose a format without starting a run, stops a
  run from the line under the picture, names the exposure as a multiplier rather than "stops", and
  adds atmosphere presets and a denoise switch; a draft takes 32 samples and the preview is drawn up
  to 2048 pixels instead of 1024, so a print plate no longer looks soft before it is saved (U161).

- A panel's ends are labelled by their number, with the product word in the hover — a post's edge 1
  is the rear and edge 2 the top — in the trim rows, the band picker, the corner rows and the
  machining end picker (U140).

- A saved scene's schema moves to 49, so a `.z3l` file written by an earlier build stops opening:
  a panel now stores its type and an identity placement instead of carrying the quarter turn in the
  quaternion (U139, ADR 0296).

- A fresh shelf, post or wall is born with placement 0/0/0 and the inspector reads zero; the panel's
  type stands it in the product, and a typed turn writes the placement directly (U139, ADR 0296).

- A saved scene's schema moves to 48, so a `.z3l` file written by an earlier build stops opening: a
  node's render material is now written as its base and optional finish (O18, ADR 0096).

- A fastener's layout rule is picked from the rules its package declares instead of typed, and a
  package naming a rule nobody declares is refused at load with the record and the rule named (O45).

- Every panel takes a cutout: the inspector offers one on a shelf, a back panel, a plinth, a cornice and
  every other board, and a project imported from K3 keeps the holes its boards state instead of
  counting them as not carried. A trim profile and a hanging rail are not boards and keep their own
  operations (T21, the owner's ruling of 2026-12-13).

- Every tool that waits for a click says in the status bar what that click does and which keys it
  takes: the drill names its mouth, its axis and the face a click has already named (with `Ctrl` for
  a free axis, `Shift` to lock it, `R` and the arrows on a live phantom), a finished frame or box asks
  for its height opposite Enter and Esc, and an extrusion pull names the arrow the height comes from.
  A click the tool refuses says why on the same row instead of only in the log (U133).

- A saved scene's schema moves to 47, so a `.z3l` file written by an earlier build stops opening
  (K13, ADR 0096).

- A Basis-Mebelshchik document now imports: `File ▸ Import ▸ Basis document…` takes a product
  (`.b3d`), a hardware document (`.f3d`) or a fragment (`.fr3d`) and lands it in the open scene in
  one undo entry — the file's blocks as containers, its panels with their own outlines, holes,
  thickness and material, one body per part of every fitting it places with that part's material,
  and its bands on the edges the file names. A board the file states with no sheet, or one it
  states bent, is named in the log rather than made into something it is not, and what this build
  cannot draw yet — a constructive body or a cut — is counted by kind. The piece arrives standing
  and facing the front view: the program is Y-up and the document is Z-up, so a scene is turned
  once at its root, with the maker's left staying their left (I3, ADR 0283).

- A Basis document's drillings now arrive as drilling lines: a fitting's hole lands in the frame of
  the instance that places it, with the file's own axis, diameter and depth, and the boards it
  crosses get the hole when they stand beside it or arrive later in the same file. A drill
  cylinder that only denotes a hole never becomes a body, a cut that subtracts one keeps its other
  operand and drops the step, two records of one point, axis, diameter and depth are one line, and
  a hole whose point, axis, diameter or depth is not a number a line can hold is named in the log
  instead of refusing the file. A hole's own pattern of drill points is counted, never drilled,
  because the file states no basis for the plane it lies in (I4).

- A Basis hardware document now brings its solid bodies in: a fitting arrives as the profile the
  file sweeps by its own thickness — on the side the file's signed number names — with the boolean
  steps it already froze, each cutter the shape the file wrote and no second object beside it. A
  revolution arrives as the surface its profile turns, a profile that is several pieces apart and a
  body that begins with a revolution are named in the log instead of being guessed at, and a
  difference that subtracts a drill cylinder keeps its other operand (I5, ADR 0291).

- A Basis board now arrives as the board a maker can edit, not as a frozen shape: its `Butts`
  become edge bands on the ends the file names — with the band's material, thickness, width,
  allowance and overhang — and its `Cuts` become the operation its geometry is, so a slot cut into
  an end is a groove with the file's width, depth and offset, a channel under a face is a blind
  cutout with its depth, and a mitre is an edge bevel with its angle. A board whose ring our own
  features draw — the nominal rectangle, a corner radius, a chamfer, a bowed side — is imported as
  the parametric panel, so its bands land on the four ends and its treatments are numbers on the
  card; a cut this build cannot make is named under words that say what it is and counted, never
  guessed (I6).

- A Basis library document that holds several models now arrives as one group named after the
  document's own article, so a fitting brings its spare cups and its drills with it as one row in
  the tree instead of a row of orphan siblings, and a Kinvaro lifting mechanism — whose single root
  is a semi-finished part holding its brackets — is imported with its components instead of as an
  empty file. 129 documents of the owner's 6 810 still plan nothing, each named in the log (I7).

- A K3-Mebel 8.0 project now imports: its two-byte strings read as text, its geometry frames from the
  arrays each record states, and a wardrobe arrives as its product, its 35 boards with the element
  list's names, and the parts the file draws from parameters. The same reader takes a 7.4, a 7.6 and
  an 8.0 file with no rule keyed to a version; the 8.0 kitchen sample now reads its tree, and what
  still refuses it is a face with a grid of holes (K26, K27).

- A panel's thickness is authored directly as well as through a material: the card carries a
  «Материал | Толщина» switch, the thickness side has its own name and number fields and draws no
  record row, and choosing a catalogue record again returns the panel to that record's thickness.
  One command writes the number and the name, so one undo takes the whole change back, the two sides
  draw the same width so switching moves no edge, and the parts table prints the board's name where
  it printed a record (D8, ADR 0277).

- A K3 project's boards now arrive with the edge banding the file glued to them: each band lands on
  the end its own strip covers (a shelf all four, an upright three, a door none), and each end wears
  the narrowest catalogue band wide enough for the board until the workshop writes its K3-to-catalogue
  table, which wins when it exists. The file's own element list travels with the import on the
  product, so a part can be traced back to the list that named it (K11).

- A drilling starts from the face it drills into: one click on a plate or on an end runs the line into
  the material along that face's own normal for the main bore's depth, the hand then slides its mouth
  on that face while the card prints its offsets from the two edges (the arrows step 1 mm, Shift 32 mm),
  `R` turns the line round, and Ctrl+click keeps the free two-point segment for an angled hole (U132).

- The response bore of a drilling shows, greyed, in the panel behind the joint before the line is
  committed, and Alt+drag on a drilling line copies it: the copy follows the hand, Shift keeps it on
  the face's plane, the plate beside the hand prints the pitch from the original, and one undo takes
  the whole copy back (U132).

- The starter catalogue's confirmat is drawn as the fastener it is: a Ø9.9 head with a hexagonal
  socket, a neck tapering to Ø6.8 and a 42 mm threaded shank of fourteen truncated cones, while its
  drilling line keeps the response Ø7×14 in the face and the main Ø5×30 in the end (O38, O39).

- A fastener pattern can place one position at **each end** of a run, not only at a pitch: the shop's
  confirmat rule is 37 mm from each end with no pitch of its own, so a joint of two is two positions
  and not a grid (O35, ADR 0260).

- A drilling line is a segment a person keeps: it has its **own length**, it is drawn as a line and can
  be clicked in the viewport to select and move it — the cylinders follow it while it is dragged, not
  only when the drop commits. Its start is the point both bores are measured from: the **main** bore
  runs forward along the line into the panel the line points at, and the **response** bore runs
  backwards from the same start into the panel behind, so a confirmat's Ø5 goes into the end of the
  post and its Ø7 back through the face of the board the head stands on. A line also **exists without
  drilling**: **«Сверлить»** and **«Удалить сверловку»** sit in the ribbon's machining group beside the
  drill, act on the selected lines or — with nothing selected — on every line of the open product,
  take the machining away and leave every line standing, and put it back — one undo entry each (U131,
  ADR 0274).

- A drilling is drawn: its axis from the position point and a **cylinder for each bore**, as wide and
  as deep as the card says, so a hole is seen where it was placed — the near bore in the panel the
  axis enters and the far one behind it, a through bore as long as the board it crosses. The picture is
  drawn over the model, because a bore lies inside the material: the panel itself is still not cut
  (X149, ADR 0272).

- A factory's **blank** is one click on the drilling card: «Наколка» is a Ø7 bit one millimetre deep
  on one line and Ø5 on another, so the preset keeps the drill it mounts and the numbers it drills
  by, with a through flag that spares the depth and a second bore for the panel behind. The blanks
  live in `standards.json` beside the shop's other numbers, and the card says when the standards have
  lost the blank a segment was made by — the segment still drills the numbers it stored (O38).

- A fastener drills through the **line in its own model**: the line is a drilling segment of the
  part document, the placed instance composes it into the scene, and the board its axis crosses gets
  the hole. The placement's own switch turns that off without deleting the line — K3's «Без
  сверловки» — and the instance's card lists the model's lines and says when they are switched off,
  so a hole can be drilled «по месту» while the line stays in the model (O39, ADR 0272).

- A hole can be drilled by hand: the drill cell takes two clicks — the hole's centre and a point along
  its axis — and its card names both bores, how wide each one is and how far it travels, so a hole is
  placed where the shop needs it and not only where a catalogue fastener asks for one. The segment's
  inspector card lists the panels it drills, in the order the axis crosses them, with the depth each
  bore really takes: a «through» bore is as deep as the 16 mm shelf or the 18 mm side it meets, and
  the number is never typed (K10, ADR 0272).

- A drill is a class of tool beside the blade and the bit, and the tools have a section of their own:
  the starter files the blade, the two straight bits and four drills — Ø3, Ø5, Ø7 and Ø8 at the
  common 118° point — under «Tools», and a drill states its diameter, its cutting length and its
  point angle, which the record's card edits in the unit the record declares (O37).

- A board can be named by its thickness when no catalogue record exists: the program ships its own
  plain boards — chipboard 10/16/18/22/25 mm, MDF 10/16/18, HDF 3, fibreboard 4 and plywood
  4/6/8/10 — with no decor, price or stock, so they can never be sold, priced or written into an
  order package, and every board list offers them after the workshop's own (O36).

- A fastener — a screw, a confirmat, a dowel or a biscuit — is a class of its own, «Крепёж», while
  the cam connector keeps its row and its two bores. The starter ships one fastener record laid by the
  shop's 32 mm side pattern, and a workshop's own rule table replaces that pitch without a code change
  (O35, ADR 0260, ADR 0268).

- A fastener the panel cannot hold is a sentence in the inspector instead of a silent line: a bore
  that leaves less than the workshop's wall beside it, and a screw or a dowel longer than the stack it
  crosses — the panel's own thickness plus the depth its rule bites into the panel behind, both named
  in the sentence (O35).

- The order package's `fittings` table now names a run of fasteners beside a classed node: `node_id`
  is the panel that carries the run, a new `machining_id` column names the record, and the count is
  derived from the record's own rule, so a shop installing eighteen confirmats is told to buy
  eighteen. **A reader of `fittings.csv` or `fittings.jsonl` written by an earlier build stops at the
  new column** and has to read the published table again (O35, ADR 0095, ADR 0150).

- *File › Import* is split by what a file is: **3D model…** reads a supplier's STL or glTF as it
  always did, and **K3 project…** reads a K3-Mebel project into the scene in front — its parts as
  welded bodies at their own world placements, named by the file's element list, and its guides as
  chains — all as one undo entry (K9).

- An imported K3 project keeps the tree the shop designed in: the project becomes one product whose
  frame is the box of its carcass, its groups become nested components in the file's own order, and
  a board carries the class the file states for it — an upright, a shelf or a back — so the tree,
  the inspector and the reports read a cabinet the way they read one drawn here (K9).

- A K3 project's boards arrive as **panels**, not as meshes: each keeps its own outline and thickness,
  a hole that goes through it is cut out, and it is cut from the program's own plain board of that
  thickness, so a shelf, a side or a back is edited, measured and ordered like a board drawn here —
  while the banded edges and the blind bores the file drew are counted and left behind (K9, O36).

- A catalogue record — a hinge, a leg, a rail — is put into the piece by pointing at it: the tree's
  row arms the tool, the card lists the records, and one click hangs the chosen record on the face
  under the pointer as a single undo entry, with the tool still in hand for the next one (O14,
  ADR 0149).

- A panel's card has its own fasteners section: a line names the end it runs along — any of a
  rectangular board's four ends, or a contour's segments — the record it screws in and the stretch
  of that end it covers, and it removes nothing from the board (O14, ADR 0150).

- A snap catches an imported body's own corners, edge middles and face middles, so a hinge can be
  lined up with a shelf by the places its material really stands at instead of by the corners of a
  box drawn around it. A body with more places than a snap answers in full offers the ones the eye
  can see, keeps its box beside them, and the status bar says so rather than letting a place it did
  not offer go missing quietly (U130, ADR 0265).

- A supplier's 3D model — an STL, ASCII or binary, or a binary glTF — imports into the scene in front
  as a mesh object: *File › Import model…* asks for the file and the hinge appears at its real size,
  stored once in the scene however many objects carry it, and the whole import is one undo entry. A
  file that is not a model, or one that would sit outside the document's range, is a sentence in the
  status bar instead of a change (H1, ADR 0264).

- A catalogue record can carry a part document, and every object that places it draws that
  document's contents: a hinge appears inside each door, the hinge is one object to select, move and
  delete, and editing the record reaches every door that places it without a rebuild of the scene. A
  record whose file is gone or whose hash moved since the link is drawn as the plain box it was last
  measured at, so the project still opens and the thing still stands where it stood (O13, ADR 0149).

- A placed record can be detached into nodes the document owns, as one undo entry: the object keeps
  its name, place, pivot, properties and machining, the record's contents become the scene's own,
  and a later change to the catalogue no longer reaches that copy. A command reaches it today; the
  gesture arrives with insertion (O13, ADR 0149).

- A workshop's fastener pattern and a supplier's hinge table are records a package carries, and the
  catalogue checks them when it loads: a combination no row answers is a sentence naming the axis and
  the value, two rows claiming one combination are refused, and the row that answers a rule is the
  record's own, then its prototype's, then the workshop standard's. A System 32 row already answers a
  side panel's thickness with the positions it drills (O11, ADR 0260).

- `z3l --version` and the first line of the log name the build that is running: the version, the
  commit it was compiled from and the scene file format it reads, so a report says which build
  produced it while every development build still calls itself `0.1.0` (K6).

- A panel can be milled along its outline: the cutter chosen from the workshop's park shapes the part
  and leaves its own radius at every corner, so the same document reaches a second machine without
  its geometry changing (O12).

- A groove says who cuts it: the panel card answers, before anything is sent to the shop, whether one
  pass of a blade whose kerf is the slot's width will do, how many passes of which bit otherwise, and
  which width no tool in the park can cut at all (O12).

- A panel whose cutter left the workshop's park — or whose pass would stop short of the outline and
  cut the outer band free — says so on its card, and the body keeps the numbers the maker wrote
  instead of a guessed radius or a quietly narrowed cut (O12).

- An imported supplier's model is welded into one closed body as it comes in: corners a file spelled
  once per facet become one vertex, and the status bar says how many it joined. How far apart two
  corners may be is a workshop's answer and not the document's, so it is a number in the settings
  under *File import*, clamped to its range; a body whose shell stays open is refused with the count
  of open edges instead of arriving as a surface that draws as nothing (W2, ADR 0264).

- An imported body is a body: Subtract, Unite and Intersect apply to a hinge the way they apply to a
  drawn one, and the hinge itself can be the cutter — a panel standing beside it is refused in words
  instead of by a cell that appears to work. The cut is stored as the body, so a saved scene reopens
  with it and one undo entry takes it back; what cut it is not listed on the card, because a mesh
  keeps no history (W2, ADR 0266).
- The transform handles can follow the piece instead of the world: the viewport's new **Оси** picker
  (and **Shift+Q**, and the node menu's two rows) switches the free move and the free turn between
  the world's axes and the selected piece's own, so a cube turned by 30° is slid along its own face
  and turned about its own axes. The workspace remembers the choice, the object move and the object
  turn keep the world's axes their rule answers in, and the distance fields measure along the frame
  the handles draw in (U152, ADR 0280).

### Changed

- The first family of the class picker is called «Корпус» / Case instead of «Хранение» / Storage,
  because that is what it holds: the cabinet, its panels, its fronts and its drawers. No class
  code changed, the digits did not move, and typing either old word still finds the tree; the order
  package's `classes` table names the family `case` (T20, ADR 0294).

- A corner treatment is one button on the panel card: it names what is set — None, Radius or
  Chamfer — its hover lists the numbers the treatment holds, and pressing it opens a parameter
  card over the scene where the treatment and its radius or two chamfer lengths are edited.
  *Apply* writes the treatment as one undo entry; Escape, the close and *Cancel* write nothing
  (U146, ADR 0292).

- Every inspector section starts folded, so the right panel opens on the name and the
  transform instead of a wall of headers and fields; the transform stays open because it is the
  live readout of a carried piece, a section a person opens stays open for the session, and a
  folded section writes nothing (U143).

- The panel card reads in the order a maker works: dimensions, material, surface, edge banding,
  fastener lines, then the shape — where the end trims now stand beside the outline — the cuts and
  the diagnostics. The bow's caption reads «Прогибы торцов» instead of «Изогнутые торцы» (U150).

- The transform reads as one column of numbers: X, Y and Z stand one row's spacing from the box they
  name instead of at the far side of the inspector's label column, and the coordinate and rotation
  fields are the panel size fields' width, so the card no longer draws two field widths (U149).

- The material section reads as one grid: the row under the switch carries no label of its own, so
  the record — or the board's name — fills the column, and a board left unnamed shows the board's
  own sentence («Плита 18 мм» in Russian), the words the order package already printed for it (U148).

- The scene tree reads by what an object **means** instead of by the frame that holds it: the root
  row is gone and the top level is four groups — «Элементы верха» for the products that hang on a
  wall, «Элементы низа» for the ones that stand on the floor, «Длинномеры» for the parts cut to
  length from linear stock, and «Прочее» for the rest — each a row with its count that opens and
  closes, with a product's own parts still inside the product. A group with nothing in it draws no
  row, opening one writes nothing and leaves no undo entry, and a title a maker types never moves a
  part from one group to another (U158, ADR 0287).

- A wall panel is a length of stock rather than a sheet: it is cut to length from a panel-section
  blank like a worktop, so its report line is metres, it leaves the cutting plan and its dimensions
  resize on the length only (U158, ADR 0286).

- A name too long for the scene tree is read by dragging the list sideways instead of being cut with
  «…»: every level moves by the same offset, so the rows keep their column, and the offset returns to
  the left when the tree is reopened, another root is shown or another scene comes forward. The tree's
  panel and the inspector's are one width — the workspace's own `panels.width`, 300 points or less —
  so the two panels stand either side of the scene and the model no longer starts off-centre
  (U157).

- The two steps a drag lands on are in the bottom bar's display popover as well as in
  **Settings › Snapping**: «Шаг смещения» in millimetres and «Шаг угла поворота» in degrees stand at
  the top of the popover a maker already opens beside the model, with the same field, the same range
  and the same hover as the page, so the two surfaces write one number and the next drag on the piece
  follows it without a restart (U156).

- The bottom bar's transform cells are five drawings and no letters: the keys **Q**, **W**, **E** and
  their shifted pair moved into the hover, so a glyph never shares its cell with a letter. The pan is
  an open hand, the free turn is the two-arc arrow with a pivot at its centre, and the object turn is
  that arrow around the body (T19, ADR 0284).

- The two measured transform tools wear their own marks: the object move draws the body inside a
  four-way arrow and the object turn draws the same body inside a ring with a head, so a cell says
  which gesture it arms rather than pointing one arrow sideways (T18).

- The scene's shading is one cell in the bottom bar instead of five: the cell prints the style in
  force with its own glyph and word, a press opens the list of the five with the one in use ticked,
  and **Escape**, a choice or a press anywhere else closes it. The bottom bar is 45 to 56 points
  narrower for it, and no stray press can change the shading any more (U155, ADR 0282).

- Pan wears a hand and the crosshair is the move tool's: the navigation cells draw the gesture a
  maker knows them by, and the five transform cells draw their own tools — an arrow for select, the
  crosshair for the free move, a ring with its head for the turn, and the body beside the same mark
  for the two tools the document measures (U154).

- The five transform tools — select, the free move, the object move, the free turn and the object
  turn — have moved from the header to the bottom bar over the scene, beside the axes switch that
  decides which frame the handles follow. Each cell now wears the key that arms it instead of its
  word, the word and what the gesture does are in the hover, and the axes switch appears beside them
  only while the free move or the free turn is armed (U153, ADR 0281).

- A move and a turn land on a step the workspace sets: **Settings › Snapping** has «Шаг смещения» in
  millimetres and «Шаг угла поворота» in degrees, 1 mm and 1° in a fresh workspace, and a zero leaves
  the hand exact in fractions. Both steps hold for the free and the measured move and for both
  turns, a surface that captures the drag still wins over the step, and **Alt** lifts both for the
  gesture (U151, ADR 0279).

- Carrying a piece no longer puts two gap fields into the inspector: the gaps are read on the arrows
  that measure them, and the panel shows the piece's own X, Y, Z and angles instead — live, so the
  numbers follow the hand while the piece is carried or turned. A coordinate's scrub now moves whole
  millimetres, one per point of the drag, and prints them whole (U137, ADR 0278).

- A panel without a catalogue material is no longer a warning: it is a board authored by its
  thickness, the inspector opens on that side, and the order package reports such a part as
  **unpriced** — its row names the board and no sheet or material row claims a zero price (D8,
  ADR 0277).

- The inspector's card folds its **Transform** block, starts every field label on the column's left
  edge, clips a row that does not fit instead of scrolling the card sideways, and drops the *Made* and
  *Resolved* lines and the "no machining / banding / fasteners / properties" sentences; the bowed
  section speaks of ends, not edges (U145).

- The inspector begins with the node's name, then **Location** and **Rotation** the way Blender's
  object tab does: the sentence naming the parent frame and the *Place at world zero* button are gone,
  and the coordinates fill the card's width (U144).

- The inspector fits a furniture panel: the right panel is 300 points wide, every number in a card
  starts on one label column instead of stepping with the width of its word, and the panel card has
  no read-only world-origin row, no derived-pivot card, no end-trim hint and no *Rename* button — a
  name is written as it is typed, and one typing run is one undo entry (U136).

- After importing a K3 project one node is selected — the product the file made — instead of every
  part of it, so the window keeps its frame rate where a kitchen of seven thousand parts used to
  drop it to one a second (K19, K18).

- A K3 project lands its parts in the time the file deserves: the owner's 6.9 MB kitchen of 7 868
  parts goes from 13.4 s to 0.9 s of importing, with the picture that follows it paid as the rebuild
  every edit pays. The import is one planned edit instead of one edit per command, and a step the plan
  gets wrong now ends the import and puts the document back where it was, instead of leaving a quarter
  of a kitchen behind (K18, ADR 0275, ADR 0276).

- The drilling card's two chip rows switch the bore they sit on: the card draws the **main** bore first,
  so pressing «Глухое» on that row makes the main bore blind with its depth instead of switching the
  response one behind the hand (U131).

- A scene file written by an earlier build no longer opens: a drilling segment names the factory's
  blank it was made by, and an instance states whether its model's lines drill, so the file carries
  schema 45 — a scene and every part document written by an earlier build have to be re-saved
  (O38, O39, ADR 0096).

- The drilling card's two chip rows switch the bore they sit on: the card draws the **main** bore first,
  so pressing «Глухое» on that row makes the main bore blind with its depth instead of switching the
  response one behind the hand (U131).

- A scene file written by an earlier build no longer opens: a document can hold a drilling segment —
  a placed axis with the bores it drills — so the file carries schema 43 (K10, ADR 0272).

- The drilling card's two chip rows switch the bore they sit on: the card draws the **main** bore first,
  so pressing «Глухое» on that row makes the main bore blind with its depth instead of switching the
  response one behind the hand (U131).

- A scene file written by an earlier build no longer opens: a panel's machining stores a fastener
  line, so the document carries schema 42, and the scene the tests keep and the recipe scenes that
  ship with the program were re-saved (O14, ADR 0096).

- A scene is one file: a saved `.z3l` is a container that carries its meshes inside it, so a
  cabinet with imported hinges is a single file you can copy or mail, and two objects that share
  a mesh store it once. A scene file written by an earlier build no longer opens: the container
  is format version 2 and the document carries schema 41, and the recipe scenes that ship with
  the program were re-saved. A mesh is held once per scene, so twenty doors that place one imported
  hinge no longer carry twenty copies of it (K7, K8, ADR 0262, ADR 0263).

- The drilling card's two chip rows switch the bore they sit on: the card draws the **main** bore first,
  so pressing «Глухое» on that row makes the main bore blind with its depth instead of switching the
  response one behind the hand (U131).

- A scene file written by an earlier build no longer opens: a node can place a catalogue record, so
  the file carries schema 40 (O13, ADR 0096).

- The drilling card's two chip rows switch the bore they sit on: the card draws the **main** bore first,
  so pressing «Глухое» on that row makes the main bore blind with its depth instead of switching the
  response one behind the hand (U131).

- A scene file written by an earlier build no longer opens: a milling is a pass through the board, so
  the record stores the cutter and the offset and no depth. The file carries schema 39, and the
  recipes that ship with the program were re-saved (O12, ADR 0096).

- A catalogue package's `manifest.json` moved to schema 2 so it can name the rule tables the package
  carries. A `nomenclature/` written by an earlier build no longer loads: each package's
  `manifest.json` names the schema it was written with, and setting it to `2` is the whole edit,
  because a schema 1 manifest had no table to keep (O11, ADR 0096, ADR 0260).
- The numbers a workshop builds by — the clearance around a shelf, the gap between fronts, the drop
  of a hanging rail and the sheet a part is cut from — live in `standards.json` beside the settings,
  which the first start writes with the commonest numbers so a shop can edit it; the inspector
  measures by that file, and one this build cannot read is a sentence in the status bar while the
  record's numbers stay (O2, ADR 0259).

### Fixed

- In the look-through camera view, the viewed camera's aim and focus marker and its handles are shown and editable regardless of which node is selected, while a free view still shows the marker only for a selected camera (X173).

- In the look-through camera view, the focus ring stays where a quick focus pick left it and can now be hovered, pressed and dragged there to change focus, while the aim cube still works at the axis centre (X172).

- Creating panels no longer picks an arbitrary catalogue board, and arraying a panel no longer changes the displayed tone of a panel in another frame: panel fallback colours follow the node id instead of tree order, and new panels take the scene's configured board, edge band and render finish (U225, ADR 0391).

- Bright indirect firefly specks on the etalon render are suppressed by the filter's uncertainty guard, while converged highlights stay crisp (Y45, ADR 0388).

- The HDRI environment choice stays selected and its path field keeps edits until Apply (Y46).

- A window with a non-rectangular or mullioned opening now samples its real aperture as a triangulated mesh of up to eight triangles by its own area distribution instead of only an inscribed rectangle, so the area behind the mullions is lit through the portal strategy and its variance drops, while a fine grid past the triangle cap keeps the inscribed rectangle fallback and rectangular windows keep the same sampling and picture (Y42, ADR 0377).

- Secondary rays now leave a surface along its geometric normal instead of the bump-bent shading normal, with an offset that starts at 0.1 mm, grows with the distance travelled and is clamped at 0.5 mm: a textured board no longer leaks light at contacts or shows dark dots along a terminator, and a grazing shadow ray stays on the face it left (Y38).

- A glass pane no longer casts a black shadow: a shadow ray crosses glazing with its Fresnel reflectance and Beer-Lambert absorption, so daylight through a window lights the room and a floor under the pane reads its physical transmittance; an opaque face still stops the ray (Y37, ADR 0247).

- The profile card now fits the narrowest inspector column in Russian, and a profile's section contour can be chosen from a catalogue profile record or a closed scene contour with a small preview; replacing it is one undo entry (`object.profile.contour.set`) (X170).

- An edge band now draws in the material its catalogue record names — its own base and finish, decor, normal map and relief — instead of borrowing the board's surface; a band record with no appearance keeps the neutral band ink (X166).
- A refused length on a render material now names the value and bounds in micrometres — the unit the `materials` JSON request and MCP tool speak — and the materials help states that lengths are micrometres on the wire and colours are linear RGB, so `scale: 400` reads as 400 µm rather than 400 mm (X167).
- The viewport and the saved viewport/agent preview show the scene's materials and tones as the final render does: decor pictures reach the preview again and the viewport uses the tracer's light scale and film curve, so the kitchen is no longer washed out white (X165, ADR 0347).

- Denoise no longer darkens a dim room or freezes black holes: a pixel whose samples all came back black is unknown rather than converged and takes its neighbours' light, the median firefly guard fires only on a true 32-times outlier, and `z3l render --hide <lamp>` now hides the lamp from the lighting too (ADR 0344).

- A room lit by a window, a light strip or several lamps now samples like the studio did: a pixel keeps one Sobol scramble for all its samples instead of a new one per sample, an area light no longer enters the final render twice as its viewport centre point, dead lamps are skipped before the alias table is packed so a zero watt light neither breaks the light table nor blocks rays, and Denoise leaves the raw samples alone below 32 samples instead of turning five-sample grain into large blotches (ADR 0343).

- Denoise now uses a variance-guided three-level edge-avoiding filter that leaves far fewer blotches and specks at 32 samples while keeping board edges and grain lines, and the learned filter refines that same picture with a 48-unit network instead of barely changing the old wavelet (Y20, ADR 0335); a render stops publishing a snapshot when the window has not yet read the previous one.

- The material window's channel previews (Base, Decor, Normal map and map slots) now draw a sharp 512 px picture instead of the 24 px list chip, and the 3D preview frames a 520 × 390 mm sample board under a raking dark-studio key so decor grain and an enabled Emboss relief are visible (U207, ADR 0338).

- Rotating the camera in the render place keeps the tracer between draft previews, so each move reuses the compiled pipeline and the scene's BVH instead of rebuilding both, and a draft no longer waits behind a cancelled full render (U167).

- Turning the render camera in Camera mode stays fast again: each 480-pixel draft preview keeps the page's exposure, studio and wavelet Denoise but no longer runs the learned denoiser or the time budget, and waits for a cancelled full render to leave the GPU first (Y20, Y21).

- Fractional number fields keep a decimal point that was typed with a pause or on a Russian keyboard, and picking a picture that already sits in the library's `textures/` folder names it in place instead of recording a missing `-2.png` copy (U206).

- The material window's map-slot picture and thumbnail now follow the draft's chosen picture instead of the last saved record, a truncated picture name shows one tooltip rather than two, and the `?` help buttons answer a click instead of doing nothing (U205).

- The Textures tab now draws every texture picture as a card thumbnail and as the selected preview instead of showing names alone (U204).

- The material window's tree names stay readable: each record shows its compact `#number` beside a truncated name instead of the long localized id, and the record header keeps clear space between the Surface/Light badge and its id (U198).

- The material window keeps the size it opens at while the pointer moves and frames repaint: the upgrade banner no longer asks for more room than the border leaves, the list and field columns are measured rather than echoing the window width, and dragging the corner still resizes the window both ways (X164).
- The material window opens by itself when the workshop's material library is written by an older version, showing an *Upgrade library* / *Keep the standard set* banner instead of leaving a raw refusal in the status bar; the library list scrolls through every standard, workspace and external record in a bounded scroll, the editor fields have their own independent scroll, long names and folders truncate with the full text on hover instead of overlapping, and the window fits its minimum size (X163, ADR 0318).

- An open product frame is transparent for picking: a click in its empty space selects nothing, only its drawn edges pick the frame — and picking it then shows the frame alone, without highlighting the parts inside; a closed frame still picks as one object with everything inside it (X162, ADR 0316).

- A selected panel's form edges light up in the selection colour and are drawn over its surface, so picking a panel is visible instead of a near-invisible tint (X161).

- A material's coat edited in the material window now reaches the render like the preview: a base
  record that carries its own coat keeps it when a node names that record alone, and the preview and
  the window keep a record's decor fibre axis and default direction through an edit (X160).

- An end profile on a 38 mm worktop is now a real smooth roundover instead of two straight chords:
  the profiled body is an analytic mesh with sixteen arc chords per edge, a banded edge takes the
  profile and has its band trimmed away in the same undo entry, and adjacent rectangle edges — the
  front and end of the worktop — take profiles together up to all four edges; contour rings still
  refuse by name (X159, ADR 0310).

- Editing a large scene stays responsive: parameter and placement scrubs show their number live and
  commit one command, one revision and one undo entry on release instead of rebuilding the whole
  scene every pointer frame, and a rebuild reads and decodes each material decor once instead of
  once per drawable, so shifting a panel or changing a parameter in a kitchen no longer stalls the
  window (X158).

- A click on the visible worktop picks the worktop instead of a hidden hole, a fastener or a light's
  translucent pane: accounting for source light panes and occlusion in the drilling overlay, a click
  on a solid surface returns that board, a ray through a real cutout reaches the panel behind it, and
  a light is selected by its glyph or outline (X157, ADR 0309).

- Opening a scene shows a progress state at once and keeps the window responsive while a large file
  is read, decoded and prepared: the state names the file and the stage, draws a determinate bar
  while bytes are being read (and a spinner after), and lets Esc or Cancel stop the wait without
  changing the tab in front; a refusal stays readable in the same surface, and a scene file is read
  in bounded chunks (X156).

- Wheel zoom in the render place no longer stops after a few notches: the picture now zooms up to
  4096× instead of freezing at 32×, and in Camera mode the wheel narrows the camera's lens instead
  of dollying into the fixed orbit target and saturating there (U167, ADR 0304).

- A light's symbol follows the hand: a window's face and outline move and turn under the drag
  instead of standing still until the release, and a rectangle now wears the same direction arrow as a
  sun so its turn can be read (U162).

- A rectangular light is a window and not an obstacle: seen from behind it is transparent in the
  viewport and in the final render, so the cabinet behind it is drawn instead of a dark pane (U161,
  ADR 0299).

- A lamp is as bright as its watts say: a thousand-watt point light one metre away now reads about
  half of a key light of intensity one in both the viewport and the final render, instead of a
  millionth of it in one and a rival of the sun in the other (U161, ADR 0299).

- Switching a light's kind converts its number both ways — a sun of one becomes a thousand-watt lamp
  and a thousand-watt lamp becomes a sun of one again — so a switched light no longer blows a scene
  out (U161).

- An armed boolean now says in the status bar what it waits for and why its last pick was refused,
  the same one-sentence-per-step shape the draft tools have (U160).

- Every number field is a calculator: an expression such as `1000/2-18` or `(12+8)*2` is evaluated
  on Enter and shown as its number, and a division by zero, an overflow or a broken expression is
  refused with a readable sentence in both languages (U138).

- A K3-Mebelshchik fixing unit arrives as the joint and the drilling it states, never as its tiny
  symbol bodies: the boards it crosses keep their holes, the joint is written with them, and a
  prototype whose surface has no area is counted and named instead of becoming an empty object (K31).

- A K3-Mebelshchik fixing segment that states drilling parameters now arrives as a drilling line with
  its two bores, instead of a guide path, so the boards it crosses derive their holes; a segment that
  states no parameters stays a guide (K30).

- An imported board named «Стойка» is an upright and one named «Полка» is a shelf, whichever order
  the shop stored its element list in, so a shelf no longer wears a side panel's name and a side
  panel a shelf's (K23).

- Selecting and dragging one part of an imported kitchen holds the frame budget: a click answers in
  9 ms, and a drag frame costs 2.7 ms because the preview copies the scene once instead of twice per
  pointer move (K22, K19).

- An imported K3-Mebelshchik board wears the edge band its file draws, 0.4–1 mm thick and as wide as
  the strip, instead of a catalogue record's 2 mm guess: a matching catalogue record names the
  material, and a band no record carries keeps the file's numbers as a temporary record named on the
  card (K21).

- A K3-Mebelshchik project whose geometry lives in a separate file is refused with a sentence saying
  it carries no geometry, instead of a byte offset that names no fault a person can act on (K17).

- Importing a K3-Mebelshchik project no longer names a part after an element size its file does not pair
  with the part: a ragged size column claims no size at all, a board keeps the name its product's
  element block gives it, and the log says how many placed parts still carry the shell's own name (K29).

- A new record's card draws the rows its kind accepts the moment another kind is chosen, instead of
  a row of em dashes nothing can be typed into, and the card's labels are the registry's in both
  languages (O43).

- A scene that holds a body with no surface — a part whose every face has zero area, which a project
  imported from K3 can carry — no longer leaves the viewport on the last picture it drew, with a
  shadow under nothing: such a body draws nothing and casts nothing, and the rest of the scene is
  drawn as it is (X155).

- Importing a K3-Mebelshchik project no longer ends on an operation a board's class refuses: a hole
  that a shelf or a back panel may not carry leaves the board whole, the rest of the file still lands,
  and the bar's *not carried* number counts what the import dropped instead of taking the whole scene
  back (X154).

- The inspector's material section holds a record with a long name: the board's name stood a second
  time under the picker that already showed it, and that row grew the column by 90 pt, so
  «White melamine chipboard 18 mm» pushed the panel card past its own width. The picker truncates its
  text now, and each side draws one row per fact, so switching «Материал» for «Толщина» moves neither
  an edge nor a row (X153).

- A K3-Mebel 8.0 kitchen imports. Its boards' faces are cut by the nearest visible bridge first and,
  where that cannot see past a grid of holes — an 880 × 2090 back with eight of them — by taking the
  holes left to right along the ring, so the kitchen arrives as 7 931 nodes and 127 boards with the
  element list's names (K28, ADR 0289).

- A K3-Mebel 8.0 kitchen's scene tree now reads. A panel container writes a trailing block that
  states its own length — kind `2` and a length with a presence bit, where the 8.0 wardrobe writes
  the empty statement — and the reader frames it by that length instead of refusing the file, so the
  kitchen's products, panels, names and sizes arrive with 47 roots and 127 boards. Accepting a
  trailer of any length stays a refusal, because it framed six false trees (K27).

- The two halves of a K3 part's seam are found by the nearest partner, within a micrometre plus five
  parts in a million of the corner's own size, instead of a fixed micrometre. The file rounds a
  seam corner through its transforms — the 8.0 kitchen's worst pair is 0.0005 mm apart on a corner
  119 mm out — and a record may answer the same neighbour on two sides a micrometre apart, which is
  a drawing and not a fault (K27, ADR 0288).

- A catalogue part of an imported K3 scene is drawn at the size the file gives it: a screw, a hinge
  and a fitting carry the factor that fits their model into the shop's world in the part's own
  matrix, and the reader was taking only the turn, so a 7 mm screw arrived 90 mm wide and a fitting
  authored in metres arrived a thousand times too small. The factor is now applied to the part's
  surface, and the parts a scaled group holds stand at the world points the file states (K25).

- A K3 project saved by 7.4.2295 imports the shop's own tree again: the reader began a project's
  geometry at the first parameter record instead of at the page that opens it, so the blocks before
  that record lost their place in the list of prototypes and every part named the wrong one. Boards
  whose blank had been read as a 1 mm strip now arrive as the panels they are, a kitchen of 22 roots
  no longer reads as a false tree of 43, and a cabinet project that was refused outright before now
  opens (K24).

- A kitchen with thousands of parts selected answers the hand again: the window found every selected
  node by walking the whole document once per node and per surface, so a frame took 745 ms with all
  7 868 nodes of the imported kitchen selected and 13 ms with a thousand — it now costs 10.5 ms and
  2.4 ms, and the curve is linear in the selection. Every window is faster, not only a large one: a
  document lookup no longer scans the tree (K19).

- An imported K3-Mebel board now wears **its own name**: the list of the file's elements is read as
  one block per product — a board's blank, its banded edges, then the part — and a product's boards
  take the parts whose band counts are their own, so a side panel is «Стойка» instead of the name of a
  screw line, and a node the file names no longer arrives as «Group 5156». A board the list states no
  part for keeps the shell's own name and the import says how many did (K20).

- A K3-Mebel board arrives as its **own panel**, and its edge strips as **bands on that panel**: the
  conversion used to pick any part of the board's solid that read as a plank, so a 7.4 board's edge
  strip became a one-millimetre panel standing in the wrong place and the strip itself was lost. The
  blank is now the part the file calls one, or the largest part of the board's solid, and every other
  part is a strip on the end it covers (`72.k3`: 155 panels and 320 bands instead of 137 panels with
  285 bands and parts adrift) (K12).

- A K3-Mebel import now runs a **batch a frame** and says how far it has got: the status bar counts
  the parts as they land with a turning dot, instead of the window freezing for the whole file (K12).

- A K3-Mebel project saved by a **7.4 build now opens as the kitchen its file draws**: its boards
  arrive as panels, its bought parts as bodies, and the parts it states as parameters — a cylinder of
  a radius and a height, a box of three sizes — are drawn at exactly those sizes. The reader had
  assumed three things the 7.4 files do not share: a group's matrix may sit closer to the payload
  than the scan looked, a geometry chain runs past the block count its page states, and a leaf's
  prototype is counted with the parts that carry no mesh. `72.k3` reads as 43 objects, 3 024
  containers, 137 boards and 3 125 placed parts (K12).

- A K3-Mebel import now **says what it could not carry**: the status bar adds how many parts were
  left behind, and the log lists them by kind — machining (grooves, milling passes) that a panel has
  no field for, the file's own milling records, panel containers whose board did not read, band
  strips without an edge, blind bores. A K3-Mebel file this build cannot read names the title the
  file itself states instead of a byte offset (K12).

- A fastener row draws the **record's model itself**: the confirmat's head, tapered neck and threaded
  shank appear at each position the record's rule places, so the hardware is seen where it stands —
  the head proud of the end, the shank hidden by the material it sits in (turn on the translucent or
  x-ray display to see all of it). Until now the row drew nothing at all, or only the holes it cuts
  (U135).

- A **fastener line drills**: the record's own rule decides where the fasteners sit along the end — the
  starter's confirmat is two of them 37 mm from each end of an 18 mm board — and the record's model
  decides what each one drills, so its Ø5 runs into the panel and its Ø7 back into the panel behind.
  The cylinders appear in the viewport where a hand-authored drilling's do, so adding «Конфирмат» to
  an upright's end is no longer a row that stores and shows nothing (U134).

- The fastener row's **record list offers the fasteners** the directory carries, not every record it
  holds: a board, an edge, a drill or a cutter stays out of a fastener line's picker, which used to
  be the whole directory in one heap. A directory that declares no fastener kind says so in words
  instead of drawing an empty list (X151).

- A fastener line can be added to **any** panel, whatever its class says about cutting: «Крепёж» on a
  shelf, an upright, a back or a glass shelf offers the line again, and `panel.machining.add` stores
  it. The panel's class still refuses every cut it does not admit — a cutout in a plinth, a groove in
  a board whose row allows none — because a fastener line places a fitting and removes nothing, and
  the fitting's own class says where it may sit (X150).

- A catalogue fastener whose record carries its model is no longer judged by the article numbers in its
  name: the wall and stack findings read the model's own line as what drills, so a fastener with a
  line is not refused for the length of its article (O39).

- A line whose axis lies in the face of a board is refused with the board named, instead of storing a
  bore that runs along the surface: a mouth on a shelf's top face and a second click elsewhere in that
  same face used to drill 600 mm along the 700 mm board inside its 16 mm of material. The same line
  tilted one degree into the material still stores and drills it (X148).

- The drill's axis can be locked: holding Shift while the second click moves keeps it on the world
  axis the hand points along — X, Y or Z — instead of the surface under the pointer, so a hole can be
  drilled straight into the face the mouth was clicked on. Shift used to change nothing at all, because
  the face under the pointer answered before the lock did (X147).

- A drilling the document refused no longer leaves the tool spent: the mouth and the card's numbers
  stay, the axis re-opens, and the next click names the direction again. It used to keep both points
  with nothing left to click, so the only way on was Escape (X147).

- A K3-Mebel project now arrives as the product its carcass states: the cabinet is one object with
  the file's own box, its own name and its coordinate, the boards under it are panels with their
  classes, and the carcass's skeleton of segments and hidden dimensions — which used to become a pile
  of guides, an over-sized product box around them — is counted and left out. A project saved by a
  7.4 build now imports its boards as panels too: the unit tag that build writes is read like the one
  a 7.6 build writes (K16).

- The drilling card's two chip rows switch the bore they sit on: the card draws the **main** bore first,
  so pressing «Глухое» on that row makes the main bore blind with its depth instead of switching the
  response one behind the hand (U131).

- A scene file written by an earlier build no longer opens: the drilling line gained its own length and
  the state of its machining, so the format moves to schema 46 (U131, ADR 0096).

- Zooming in an orthographic view — the axonometric one included — now scales the picture and leaves
  the camera where it stands. It used to walk the eye into the cabinet, and everything the eye had
  passed dropped out of the picture, so the model appeared cut open with its inside showing (X146).

- Zooming in no longer slices the model open: the near clip plane sits a thousandth of the view
distance from the eye instead of one millimetre always, so a board a person has zoomed into keeps its
face and its inside stays inside (X145).

- A K3 project that holds node types Z3L does not model — a room, or a board's own machining — now
  imports whole: the room is skipped and counted, and every board of every product arrives as a
  panel instead of one panel per product, which is what a mis-framed tree gave (K14).

- A hanging rail can be classed in the wardrobe it hangs in, and a cornice no longer names a table
  as the thing it caps: both rows pointed at a furniture code the registry no longer carries, so the
  rail could be given its class nowhere at all (X144).

- The panel tool no longer traps the maker in it: Escape leaves on the first press when no
  distance was typed, a typed one returns to the pointer before the next press leaves, and the
  tool's right-click menu offers *Finish*, so a run of shelves ends without reaching for the cell
  that armed it (X143, ADR 0261).
