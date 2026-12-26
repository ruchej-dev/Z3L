# Surfaces — tree, cards and catalogue

Current ownership, not a proposal. Search headings and read only the matching entry.
Capability placement is owned by `crates/ui/src/inventory.rs` (ADR 0117).

## Scene tree and its cards

**Owner:** `crates/ui/src/scene_tree.rs` , `inspector_header.rs` , `name_field.rs` , `panel_card.rs` , `object_card.rs` (`AliasKind`, `figure_fields` , `height_field`
), `container_card.rs` , `contact_card.rs` (`ContactCard`, `ContactAction` , shared `Contact planes` panel on every body and container), `placement_card.rs`
, `pivot_card.rs` , `properties_card.rs` , `camera_card.rs` , `light_card.rs` , `machining/` , `section.rs` , `form.rs` ; the camera card also edits the
camera's pixel frame size through `camera.size.set` (U167, ADR 0304), keeps the render-camera toggle and offers *Look from this camera* / *Free view* and
*Pin view* for the active leaf without a document revision (U184, ADR 0313); U232 makes the *Camera presets* an ordinary dropdown row (closed face reads the
matching preset or *Custom*, popup holds the search field, bounded rows from `model::CAMERA_PRESETS` and a no-match sentence; a click applies projection,
lens and frame in one undo entry), adds the selected-camera aim-target ring beside the centre focus cube (`app/src/focus_gizmo.rs`: drag catches a surface
under the pointer, live `Focus <mm>` label, one edit scope) and gives the selected camera its selection halo while its wireframe stays drawn in every view
except looking through itself; U227 adds the Lens focus row's *Auto-focus* and *Pick focus* buttons (pick shows its armed hint and a viewport crosshair) and
the camera-view focus overlay (reticle, aim-target cube, visual eye ray and readable `Focus <mm>` label, absent in free view); U239 makes the camera card's Focal length, F-stop, Sensor height and Focus fields live `Scrub` drags that update the viewport during the gesture inside one edit scope (Escape rolls back, release keeps one undo entry) while preserving their running text; U235 makes the cube the aim
target — dragging it pans/tilts the look-through camera around its eye through `camera.aim.set` and catches focus on the nearest surface along the new aim
ray through `camera.lens.set` in one edit scope — while the selected-camera ring keeps the U232 pointer focus pick without rotating, and a focus handle
press wins over an armed navigation gesture so the authored camera view and selected figure/halo stay after release; U236 draws the same aim-target cube,
eye ray and live focus label for the selected camera in a free/ordinary view, dragging that cube turns the camera and catches focus in one
undo scope with Escape rollback, while the camera look-through view keeps its single U235 overlay/ring (no free-view duplicate); U238 adds the Lens row's *Focus under cursor* button and hint (also the camera-view `F` key; F still frames all elsewhere), damps the look-through cube drag, drops the upward dashed guide, and keeps the picked ring at its chosen screen point until view/camera/reset clears it (`FocusTarget` in `app/src/focus_gizmo.rs` , `Document::focus_target` ); U242 shows that marker, its cube/ray/ring/label and its hit/drag handles in a free view only while that camera node is selected, hiding and refusing them for an unselected camera, the active-only camera or any other selected node, while X173 keeps the look-through camera's marker and handles shown and editable regardless of selection and the U213 dashed passepartout stays on the camera view; U240 adds the Lens section's viewport-only `Depth-of-field preview` checkbox (per-leaf view state, default off, disabled with a sentence in free view or orthographic, absent in Render place) that asks the renderer for a bounded per-view CoC gather from the document lens while U213/U235/U238 overlays stay crisp and the final render is untouched; U250 explains the lens in place under that checkbox: a pinhole (f-stop 0) says it blurs nothing whether the preview is off or on, an open aperture with the preview off says the final render uses the lens now while the viewport previews the blur only with Depth-of-field preview and offers a one-click `Turn on preview` button that sets the same per-leaf view state with no document revision or undo, and an open aperture with the preview on shows no hint; U241 adds the folded *Look* section after Frame size and before Aim: one combo row with `Off` plus the six built-in generic clean-room profiles (`model::LOOK_PRESETS`), a `Current: <name|Custom|Off>` readout, a dim T-stop/transmission line when below one and a `Final render only` hint, applying or clearing through `camera.look.set`/`camera.look.clear` in one undo entry with the optical fields untouched; the Render place Adjust tab draws a read-only active camera look label that `Reset adjustments` never clears; Y96 gives the selected light card a Spot kind beside Sun, Point and Window, adds the Blender-like common settings (colour temperature checkbox and kelvin scrub, strength in W/m² for a sun or watts for a lamp, exposure stops, Cast shadows, Diffuse/Specular/Volume factors) in the Light section, and a new folded Emission section whose rows follow the kind (sun angle; point/spot radius; spot cone angle and blend; area face shape combo, sides, spread, Normalize power and Is portal), each edit one undo entry with range sentences named in EN/RU

**Decisions:** ADR 0034, 0035 (typed properties, furniture types), 0092 (a field is a number with its unit outside), 0115 (the row's menu is the shared list), 0116 (the
object card is one reading order: head, the kind's fields, one action row, the live mode's detail); a product row opens the working product by a click, and
the open one reads strong; the tree's search field and filters narrow the rows by a name substring, structural kind, geometry kind, missing render material
and hidden state, with the count of matches out of all nodes and no revision (U182); Find in tree — in the node menu, the tree search header and on Ctrl+F —
clears the filter, opens the ancestors and scrolls the selected row into the tree, and shows the panel if it was hidden or folded (U187); X175 fixes scene-tree drag-and-drop through the real panel path: the wide scroller uses `DragScroll::Never` so a vertical row drag reparents into a container row or to the root on a group heading/empty tree background, with a grab cursor, accent outline only on a valid target, locked source/target refused and one undo entry, while every node row always shows its eye (eye/eye-slash) and padlock (open dim/closed strong) with action tooltips; X178 adds one ordered drop hit test over drawn row boxes: a row edge (top/bottom quarter of a container, top/bottom half of a leaf) paints a 3 pt accent insertion line and dispatches `node.reparent` with the sibling index after the moved nodes leave, a container middle paints a 2 pt accent outline and appends inside, a group heading or the empty background stays the root target, a no-op or locked target paints nothing, and the status-bar command zone names the destination in EN/RU while the hand still holds the row (`TreeDropBefore/After/Into/Root`); the inspector's
shared first row names the selected node's kind glyph and kind word, its imported source name and its readable identity (a panel's thickness and material, a
group's children), and a group's Enter group action opens its contents as view state (U186); the panel card groups its work into categories switched by the
inspector's vertical icon strip (dimensions, placement, material, shape, banding, machining, fasteners, properties, diagnostics only when the board reports
an issue); since U261 the strip and the Shape/Banding/Machining/Fasteners headers carry an active count (Shape profiles, all band records, cut records, fastener lines plus joints; hidden or quiet at zero, counted tooltip), the Dimensions and Shape families open with a compact read-only summary of size, material, thickness, banding and treatments, and conflict rows cross-link Shape ↔ Banding without a document write (a banded profile row opens Banding; a band/segment blocked by a bevel/profile opens Shape); a bent panel carries the Bend operation section in Dimensions (Flat / Bent wall / Wall arc and that form's K3 fields — L1, L2, A, R, W,
Symmetric, Concave, bend axis X/Y, or Chord C, Sagitta H, Width W, Shift T, Concave, axis — through shared live `Scrub` fields dispatching `panel.bend.set`
/`panel.bend.clear` in one edit scope, with the developed size read-only while bent) and keeps every panel family (U220, U223, ADR 0390); a flat panel card
has no make-bent conversion (the standalone `furniture.panels.bent` tool creates bent panels with furnType `10.16` ), Shape secondary sections (end trims,
profiles, bevels, bows), Material's Picture placement and Machining's Cut-by-contour tool sit folded closed at the bottom of their families, and a contour
panel omits end trims and bows; X185 makes the cutout record's Through/Blind depth editor and the armed Cut-by-contour tool card/inspector choice (Through/Blind plus a validated blind depth below the panel thickness) one shared depth model, with one command per commit; the Furniture Panels `furniture.panels.bent` cell (icon `scene/bent` ) arms the by-points *By ends* method — four snapped
points (start, height, opposite end, bulge) dispatch one `panel.create` with a fitted chord-arc bend in one undo entry (U220, ADR 0390), a parametric
treatment is a button that opens the shared operation card (U146, ADR 0292; X176: an end-profile card derives face A for a top-only radius and face B for a bottom-only one, shows Shift only when both radii are present, and reports a profile build refusal in Diagnostics; U255: the profile card caps each radius at the panel thickness and names a sum over it before Apply, the corner card states the adjacent-side radius/chamfer limits and refuses an oversized treatment before Apply, and the machining rows state their core, thickness, end and cutter bounds with an inline mistake line), a fastener line is one row whose name or the section header's `+` opens the
fastener parameter card, and the selected material row opens the catalogue browser (U141, U147); the placement card is the transform form alone; Array is its
own node kind (`Node::Array`, `crates/ui/src/array_card.rs`): the tree draws one Array row and hides the internal source/members, the inspector header says
Array and the always-editable array card draws Source, Count X/Y/Z, Spacing X/Y/Z, Copies/Linked and *Convert to objects* (`node.array.set` /
`node.array.convert_to_objects`, one edit scope per gesture); the standalone Model-tab tool (`model.arrays.array`, `crates/ui/src/editor/array.rs`,
`app/src/document.rs` `array_view`) still creates arrays and mirrors the same rows and action (N48, U222, N49, ADR 0425); the shared Contact
planes section is drawn through the common card shell for every body and container and closes it as the last section (U264), lists the planes with `Plane N` labels, offers *Add from face*, *Set
primary*, *Remove plane*, *Move to…*, the bound *Target plane* with *Detach* and the view-state `Highlight contact plane` switch, while the ribbon's
`furniture.contact` group drives the same commands and selected plane (U214, U216, ADR 0378, ADR 0384); U264 names every rectangle end by the panel type's maker word (Rear/Left/Front/Right or the Post/Wall words) in trims, bevels, profiles, bows, banding, machining and diagnostics with no mixed number, keeps `Segment N` only for contour ring segments, stacks the joint rows so they truncate and wrap inside the narrow inspector, and makes the bent panel's Symmetric/Concave checkboxes and axis choice commit one expression each; X183 keeps the class picker popup at its fixed 300 pt width with wrapped family captions and truncated, left-aligned class rows, focused search, Enter on a query and Escape close

## Product-frame card (three sides + type)

**Owner:** `crates/ui/src/product_card.rs` , `class_picker.rs` (`product_rows`, `ProductFamily` , `ProductType` ), `app/src/main.rs` (`product_frame_card`),
`app/src/ui_shots.rs` (`the_product_card_is_painted_offscreen`)

**Decisions:** ADR 0097, 0098, 0100 — the ribbon's *Product frame* cell opens it; three whole-millimetre sides on one label column (a grid, the unit outside the shared
field) and the registry's product classes as a foldable family/type tree behind one search field, the chosen branch open; the draft becomes `product.create`
and the new frame is opened as a session operation; the cell's second method, *Frame by drawing*, arms the box tool with the envelope as its owner (ADR
0101)

## Tool card (the armed tool's parameters at the pointer, and the same rows in the inspector — not for a hand carrying a piece, ADR 0278)

**Owner:** `crates/ui/src/tool_card.rs` (`ToolView`, `ToolView::lettered` , `ToolRow` , `show` , `section` ), `crates/ui/src/distance.rs` (`Distances::rows`, the gaps'
first instance), `crates/ui/src/scrub.rs` , `crates/ui/src/editor/cards.rs` (`Editor::show_card`), `app/src/document.rs` (`show_tool_card`, `height_view` ,
`tool_view` , `apply_tool_outcome` , `advance_or_finish_extrude` , `card_anchor` , `tool_card_rect` ), `app/src/extrude_gizmo.rs` (`ExtrudeGizmo`,
`ConeStep` ), `app/src/side_panels.rs` (`Chrome::tool`)

**Decisions:** ADR 0119 (one card near the pointer, the inspector mirrors the same draft, ✓/✕ only for a tool with one commit, the card is chrome and stays put while the
pointer is on it), 0092 (the shared field and its unit outside), 0093 (the preview it drives), 0278 (a carried piece's gaps are mirrored nowhere and the
placement card follows the hand); a cone pull shows one lettered plate per step — `H` then `R` — in place (ADR 0141 amended V7); typed zero is an ordinary value in every plate (0 mm gap flush on the wall, zero coordinate, zero collapse), a pinned row shows the lock glyph and clicking it or emptying a field and confirming with Enter/blur releases that field/end/parameter (count 1..=9999 clears to the hand), while Escape still releases all locks before leaving (ADR 0409)

## The catalogue window (a second window, `z3l catalogue`)

**Owner:** `crates/ui/src/catalogue.rs` (`CatalogueEditor`: the tabs, the navigator, the table, the card, the filter bar), `app/src/catalogue_app.rs` (`run`,
`CatalogueWindow` , `Queries` : the worker that answers a query off the frame path)

**Decisions:** ADR 0257 (tabs name surfaces, never kinds; the navigator is the folder tree with a count on every branch, *Unfiled* and the by-folder/by-kind switch; the
table is virtualized and its header orders by one column with a visible ▲/▼ arrow; the filter bar carries the text, the retired switch and the "N of M matched" count, while
the by-folder/by-kind switch is the only view selector and the kind tree keeps *All kinds*; O48 splits the toolbar into a document row (title, truncated folder path with
tooltip, Reload, dirty badge) and an action row (labelled package picker, New item, Save, overflow "…" with Import prices/Import hardware set behind an inline
confirmation), makes Packages manage connected and available folders through `FolderWriter::connect`/`disconnect` with inline disconnect confirmation, open folder via a
shell request, and no delete, shows package id/version/rules/records/read-only and a dash for the absent date, adds Registries search with Escape and the directory-wide
revision in the status line, and binds window-local Ctrl+N (no text focus), Ctrl+F and three-level Escape; the tab, the open branches, the sort, the filter and the
selection are the window's view state), 0158 (its own screen, no document, one record per save), 0255 (a kind composes sets, a record is filed in a folder),
0117 (a capability is a row, never a second list), O49 (the table shows kind-specific columns and a swatch cell by traits, keeps four priority columns at 720 px
with no empty Decor/Thickness for hardware or tools; the card groups Main, Dimensions, Price and purchase, Render look, Model only for parts and collapsible More, keeps Decor (for cutting) and the render look separate, edits price once with Where to buy as a read-only supplier/stock/freshness summary, marks every invalid field inline and focuses the first, truncates with tooltips); O50 (Registries speaks human EN/RU labels — Search name, Fields, Field groups, Behaviour — and localized type/quantity/trait names; CSV code fields become pickers and chips with inline all-field validation and first-error focus; the directory groups Main = Kinds + Fields, collapsed Technical = Field groups + Units + Folders and Workshop standards = Rules, and search auto-expands matching groups; a read-only package disables fields/New/Save with a visible reason and badge, is marked in the package list and excluded from the creation package picker; property rows round-trip Rule families and list mode); the query is a value the shell runs on a worker, so a keystroke costs the worker and a frame costs its rows; O51 makes Price and purchase editable: Preferred source combo persists the workshop setting through shell settings, supplier quote and on-hand rows show preferred marker, major-unit amount/count via `Currency::format_money`, date and fresh/expired age from `PriceAging`, Add/Edit inline forms validate source/amount/currency/date/count and note the shared overlay header and CSV replacement, Remove uses one inline confirmation and removes the file on its last row, declared systems only and read-only packages disable with a visible reason; O53 adds the resizable detail card (default 360 px, 300–520 px, table >= 240 px and 160 px at 720), kind/class quick-filter chips with counts under the text/archived scope, a swatch in the Decor column, a side-by-side supplier matrix (preferred first, Quote/On hand/Date/Freshness rows, `—` with tooltip for missing cells, horizontal scroll above three sources, Edit/Remove in each source header, O51 inline forms/confirmations kept), a Template section (apply a `Set`'s defaults to empty fields with an overwrite confirmation and applied/skipped counts, save the record's current values as a new `Set` in the writable package), and `.z3l` part drag-and-drop on the Model block or record list with a visible hint, `Save the record first` refusal on a dirty draft, and `Choose a model file…` kept as fallback

## Catalogue pickers (material, edge banding, fastener and cutter browsers over the scene)

**Owner:** `crates/ui/src/item_picker.rs` (`ItemPicker`, `PickerSource`, `PickerWords`, `PickerPreview`, `BandingSource`, `BandingFilter`, `ToolSource`, `ToolFilter`, `FastenerSource`), `crates/ui/src/material_picker.rs` (`MaterialPicker`, `BoardSource`, `BoardFilter`, `BuiltInFilter`, `families`, `visible_boards`, `show_preview`), `crates/ui/src/banding_picker.rs` (`BandingPicker`, `BandingTarget`), `crates/ui/src/fasten_picker.rs` (`FastenPicker`), `crates/ui/src/cutter_picker.rs` (`CutterPicker`, `CutterOpen`), `crates/ui/src/panel_card.rs` (`PanelCard::show_material_picker`/`show_banding_picker`/`show_fasten_picker`/`show_cutter_picker`, `Action::OpenMaterialPicker`/`OpenBandingPicker`), `crates/ui/src/editor/cards.rs` (`Editor::show_material_picker`/`show_banding_picker`/`show_fasten_picker`/`show_cutter_picker`), `app/src/document.rs` (`Document::show_material_picker`/`show_banding_picker`/`show_fasten_picker`/`show_cutter_picker`), `app/src/side_panels.rs` (`Chrome::picker`, `Chrome::banding_picker`, `Chrome::fasten_picker`, `Chrome::cutter_picker`), `app/src/main.rs` (`show_material_picker`/`show_banding_picker`/`show_fasten_picker`/`show_cutter_picker`), `crates/ui/src/targets.rs` (`MATERIAL_PICKER`, `BANDING_PICKER`, `FASTENER_PICKER`, `CUTTER_PICKER`), `xtask/src/ui_rules.rs` (`HOST_OWNERS`).

**Decisions:** ADR 0297 (a panel material is chosen in a browser window, not a combo box) and ADR 0419 (one shared host, configurations per record kind): an `Area` on `Order::Middle` over the scene with the source's families on the left, a search field and the matching rows in the middle, and a preview on the right; a pick writes one command, Escape clears an active filter then closes without a write, Enter takes the preview or first row, ArrowUp/ArrowDown move the highlighted preview through the visible rows, and the window is chrome (U141, U256). Since U257 the board configuration adds a compact filter bar (thickness range, minimum sheet length/width, decor colour, stock group, catalogue/plain choice, Clear), a decor-colour or initial swatch chip on board rows and preview (no new assets), and the preview's stock-group line; board filters combine with search and apply to plain boards too; since X183 `ItemPicker` keeps an explicit outer size in its view state (opens 760x520, shrinks to 420x340, clamped to the scene with a 16 pt margin), draws a visible bottom-right resize grip with a 24 pt drag target and `ResizeNwSe` cursor, and adapts its three body columns (dropping the preview, then the families, when the scene is too narrow), wrapping filter bar and bounded column scroll areas so a long name never grows the window, while row names truncate with their full name on hover and row, preview and filter text stay left-aligned in both themes.
Since U258 a band row's material is a button opening the banding picker (banded non-sheet families, thickness/width range and colour filters, name/thickness/width/colour/temporary preview); a row pick dispatches the row's existing `panel.edge_banding.set`/`panel.corner_banding.set`/`panel.ring_banding.set` keeping `included_in_size`, while Add banding requires choosing and showing a material record before its free-segment buttons write a band, and no banding model fields were added (Q3 A); since U259 the fastener parameter card's record row is a button opening the fastener picker (`FastenerSource`: the fastener kind, name/id/property preview), a pick updates the draft only and Apply writes the one existing machining update/add in one undo entry, while the Against row searches `Project::standing_against` candidates inline (No second board plus a bounded filtered row list) and choosing a board updates the draft only; since U260 a milling row's cutter is a full-width truncating button opening the router configuration (`ToolSource::of_class(Router)`: diameter and cutting-length mm ranges + Clear, search, Router bit/All tools family, rows, preview of Kind/Diameter/Cutting length and optional Kerf/Point angle), a pick dispatches `panel.machining.update` keeping the anchor, pass offset and cutter radius limit in one undo entry, a missing cutter keeps its id as `CutterMissing` text, and the document still stores no tool for a groove (Q2 A); a groove row's derived park answer now names the blade/router bit and its `kerf {}` or `diameter ⌀{}` beside the pass count, and a refusal lists the park's blades and bits with their cut widths; since U265 the shared picker has a dedicated visual block above the preview facts (a board/band material sample from its decor colour or initial, a fastener hardware model box schematic from the `PartRef` bounds or a `No model attached` placeholder and a Model line), single-clicking a row only highlights and previews it without dispatching, and the footer Choose/Выбрать button (enabled only with a highlighted record), a row double-click or Enter in the search field confirms the choice that closes the browser and writes the owner's one command and undo entry.

## Numeric field (scrub)

**Owner:** `crates/ui/src/scrub.rs` , `ui_scale.rs`

**Decisions:** ADR 0092

## Operation card (the parameter card an inspector button opens)

**Owner:** `crates/ui/src/operation_card.rs` (`OperationCard`, `Outcome` , `show` ), `crates/ui/src/panel_card.rs` (`show_corner_card`, `show_fasten_card` ),
`app/src/document.rs` (`show_operation_card`, `operation_card_rect` , `operation_card_is_open` ), `crates/ui/src/editor/cards.rs` (`show_operation_card`)

**Decisions:** ADR 0292 (one host draws the title, the close, Apply/Cancel and Escape; the operation's own module draws the rows), 0080 (an `Area` on `Order::Middle` over
the scene, its rectangle in `Chrome::covers` ), 0119 (the draft is view state), 0092 (the shared numeric field with the unit outside); the host answers
Enter when no field owns the keyboard and one primary confirm; the card never writes a document itself

## Drilling card (a selected drilling segment)

**Owner:** `crates/ui/src/drilling_card.rs` (`DrillingCard::show`, `blank_row` , `show_holes` ), `crates/ui/src/drilling.rs` , `crates/ui/src/tool_card.rs`
(`ToolView`, `section` ), `crates/ui/src/editor/cards.rs`

**Decisions:** ADR 0272 (a segment is its two bores and the holes they make), 0119 (the same rows the armed tool shows before the click), 0092 (one edit scope, one undo
entry), O38 (a workshop blank fills the numbers in one `drilling.blank.apply` , and a lost blank is named without erasing the stored numbers)

## Instance card (a placed catalogue record)

**Owner:** `crates/ui/src/instance_card.rs` (`InstanceCard::show`), `crates/ui/src/editor/cards.rs`

**Decisions:** ADR 0149, O39 (the record's name and lines, the resolution state, and the placement switch; the record is read, never edited from here)

## Material slot row (the render material on a panel or an object)

**Owner:** `crates/ui/src/material_slot.rs` (`field`, `row` ), `crates/ui/src/panel_card.rs` , `crates/ui/src/object_card.rs`

**Decisions:** ADR 0245 (one material record for the render; the catalogue material of a panel is the cut list's fact and stays its own row), U129 (one row shared by the
panel and the object cards, assigned through `node.material.set` )

## Decor mapping section (a node's own picture placement)

**Owner:** `crates/ui/src/decor_mapping.rs` (`section`, `run` , `DecorEdit` , `DecorOutcome` ), `crates/ui/src/material_slot.rs` (`record_of`),
`crates/ui/src/panel_card.rs` , `crates/ui/src/object_card.rs`

**Decisions:** ADR 0252 (the node's own tile width, offset on its own axes and quarter turn over the record's picture), Y17 (one section shared by both cards below the
render material row, the record's numbers as the quiet value with a clear row, `node.decor.set` in one edit scope and one undo entry, nothing drawn when the
record names no picture)

## Profile object card

**Owner:** `crates/ui/src/object_card.rs` (`ObjectCard::profile_fields`, `ProfileDraft` , `ProfileGuideKind` , `ProfileCutKind` , `replace_profile` ,
`profile_length_row` , `profile_angle_row` )

**Decisions:** the profile member's three groups in one reading order (N42, ADR 0349; X170): Guide (Straight / Bent segmented choice, Length X, Length Y and signed Bend
radius), Section (searchable Contour chooser listing catalogue profile records and closed scene contours with a small contour preview, Mirror X and Mirror Y
each on its own row, Turn, Offset X, Offset Y), Ends (Start and End each with Trim, a Cut combo of No cut / Width cut / Height cut and an angle shown only
for a cut); every field is the shared `Scrub` or a visible segmented choice, commits through its own `object.profile.*` command in the field's edit scope,
and a refusal is the card's one error sentence
