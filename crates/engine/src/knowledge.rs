//! The Furniture Knowledge Base: compact construction knowledge looked up on demand.
//!
//! The domain guide in [`crate::guide`] says what the program is — words, worlds, units, stances,
//! classes, placements and checks — and is the single source for those facts. The construction
//! rules a maker works by are a second body of knowledge: how a carcass, drawer, mezzanine, front,
//! plinth, rail, back, material, hardware joint and gap are composed in Z3L, what is actually
//! implemented today, and how a result is verified. Putting all of it in the assistant's system
//! prompt bloats every request and anchors the model on examples; putting none of it leaves the
//! model inventing `drawer.create` and guessing workshop gaps.
//!
//! This module is that knowledge as stable topics with ids, concise rules, class codes, command
//! ids, workshop-profile field names and real source citations. A lookup asks for one topic (or
//! lists the index) and writes nothing. Facts already stated by the guide are referenced through
//! `guide_keys` rather than copied, so there is one source for each fact.
//!
//! Changes when: a construction rule, a capability limit, a profile number or a verification gate
//! changes. Add or rename a topic only with its tests and its documentation row.

use serde_json::{Value, json};

/// The schema word every knowledge answer carries.
pub const KNOWLEDGE_SCHEMA: &str = "z3l.knowledge/1";

/// The byte budget of one topic answer (J55): a topic is a short card, never a chapter.
pub const TOPIC_BUDGET_BYTES: usize = 4096;

/// The byte budget of the topic index answer: the whole list fits one small read.
pub const INDEX_BUDGET_BYTES: usize = 6144;

/// One stable topic of the Furniture Knowledge Base.
struct Topic {
    /// The stable dotted id, unique in the base and referenced by skills.
    id: &'static str,
    /// One of the five expert directions: semantics, geometry, construction, capabilities, verification.
    category: &'static str,
    /// Short human title.
    title: &'static str,
    /// One-sentence summary for the index.
    summary: &'static str,
    /// Concise rules; each is one actionable sentence.
    rules: &'static [&'static str],
    /// Semantic class codes the topic ties to (`model::class::registry()`).
    classes: &'static [&'static str],
    /// Command ids the topic names (`engine::CommandRegistry`).
    commands: &'static [&'static str],
    /// Keys of [`crate::guide`] that already own a fact, never restated here.
    guide_keys: &'static [&'static str],
    /// Fields of `model::WorkshopProfile` the rules read.
    profile_fields: &'static [&'static str],
    /// Real repository sources (file path, optional `#section`).
    sources: &'static [&'static str],
    /// Related topic ids.
    related: &'static [&'static str],
}

/// Every topic of the base, grouped in the five categories.
const TOPICS: &[Topic] = &[
    Topic {
        id: "semantics.drawing",
        category: "semantics",
        title: "Drawing and construction semantics",
        summary: "Clear-opening spacing, depth including fronts, and the guide keys that own axes and units",
        rules: &[
            "Axes, sides, units, placement shape and panel stances are stated once in `guide` under `sides`, `units`, `placements` and `stances`; read those keys instead of restating them.",
            "A spacing is the clear opening between two surfaces, never a pitch or a centre step; when a count is quoted with a spacing, the one cell that cannot hold a full opening absorbs the remainder as an ordinary cell.",
            "A depth includes the fronts: carcass depth = overall depth minus the front thickness.",
            "Person-facing sizes are millimetres in width x depth x height order; a command's schema and `guide.units` say when a number is micrometres or millimetres. Run every sum, angle, area and conversion through `calculate`.",
            "The product frame is anchored at its base minimum corner; parts and niches are measured in that frame.",
        ],
        classes: &[],
        commands: &[],
        guide_keys: &["sides", "units", "placements", "stances"],
        profile_fields: &[],
        sources: &[
            "docs/domain/products.md#2.1-the-words-a-dimension-uses",
            "docs/domain/panels.md#3.1-the-three-stances",
            "crates/engine/src/guide.rs",
        ],
        related: &["geometry.product-frame", "geometry.panels"],
    },
    Topic {
        id: "semantics.status-ledger",
        category: "semantics",
        title: "Status ledger and uncertainty",
        summary: "CONFIRMED/INFERRED/UNKNOWN statuses, blocking questions, contradiction and loop caps",
        rules: &[
            "Every fact is `{value, status, source, evidence}` with status `CONFIRMED` (read or stated), `INFERRED` (visible-context deduction), `UNKNOWN`, `ASSUMED` or `ASKED`; never promote `INFERRED` to `CONFIRMED` silently.",
            "Never invent a part, filler, wall or extra board to close an arithmetic remainder; record the remainder as `UNKNOWN` and ask one blocking question.",
            "Structural `UNKNOWN` is blocking: envelope size, unit, bay count, section bounds, door type, sliding system, gap rule and missing part.",
            "An `ASSUMED` non-blocking value comes from the catalogue, scene settings or workshop standards with its reason, and requires confirmation.",
            "Totals, bay and height chains close in whole millimetres within 0.5 mm; record contradictions and never repair them silently.",
            "Loop caps: at most 2 interpretation passes per ambiguous item and 1 recalculation per disputed chain per changed input, then record `UNKNOWN` and ask.",
            "No CAD command runs before the Furniture Blueprint passes; `blueprint_check` validates it and `blueprint_verify` compares it with the document, both read-only in Plan and Build.",
        ],
        classes: &[],
        commands: &[],
        guide_keys: &[],
        profile_fields: &[],
        sources: &[
            "docs/research/Z3L_DeepSeek_Flash_Skills_Upgrade_v1.md",
            "crates/mcp/src/blueprint.rs",
            "docs/decisions/0411-furniture-blueprint-validation-is-programmatic-and-read-only.md",
        ],
        related: &["capabilities.recipes", "verification.pre-build"],
    },
    Topic {
        id: "geometry.product-frame",
        category: "geometry",
        title: "Product frame and envelope",
        summary: "A product is a container with an authored envelope; one open product; footprint shapes",
        rules: &[
            "A product is an ordinary container whose class has level `product` and which stores an authored envelope of three sides; it is not a node kind or a new id space.",
            "The envelope is authored once and never derived or resized by a child; a child outside it is the `envelope_out` finding, not a silent resize.",
            "Envelope footprint shapes are rectangle, cut corners (chamfer or radius offsets along each edge) and a closed base ring; sloped or tapered envelopes are not supported.",
            "Creating a product opens it; at most one product is open at a time and openness is session view state, never a document field. Commands name their parent explicitly.",
            "A part is born inside the product's container; a free geometry body belongs under the root and needs no product.",
            "The product frame's local zero is its base minimum corner and its six virtual faces stop a probe and take a snap like a panel.",
        ],
        classes: &["70.01", "10.01", "10.01.01", "10.01.02", "10.01.03"],
        commands: &["product.create", "product.envelope.set"],
        guide_keys: &["frames", "steps"],
        profile_fields: &[],
        sources: &[
            "docs/domain/products.md#1-the-entity",
            "docs/domain/products.md#2-the-envelope",
            "crates/engine/src/guide.rs",
            "docs/decisions/0097-a-product-is-a-container-with-an-authored-envelope.md",
            "docs/decisions/0159-a-product-frame-reserves-a-footprint.md",
        ],
        related: &["geometry.panels", "geometry.niche-fill"],
    },
    Topic {
        id: "geometry.panels",
        category: "geometry",
        title: "Panels, stances, banding, trims and bends",
        summary: "Panel local frame, thickness from a material record or panel.thickness.set, nominal/core/overall sizes, banding, trims, contour and bent panels",
        rules: &[
            "A panel is one atomic group: the board plus its edge banding; selection, movement and deletion act on the whole panel. A panel takes its thickness from the material record named at creation (the starter catalogue carries a 3 mm `HDF back sheet 3 mm` record) or is authored by its own number through `panel.thickness.set`, which clears the material link (D8, ADR 0277); nominal size is length and width only.",
            "Panel local frame: origin at the nominal minimum corner, +X length, +Y width, +Z thickness; faces A at z=thickness and B at z=0; vertices 1..4 counter-clockwise from zero and edge i joins vertex i to i+1.",
            "The three stances are the same flat frame turned, never mirrored (see `guide.stances`); a post grows towards -X, so a post whose board must stay at x >= 0 stands with its node at x = thickness.",
            "Included banding is taken from the core so overall stays nominal; non-included banding is added outside so overall grows. `core_length = nominal_length - included(left) - included(right)`, likewise width, and the core must stay positive.",
            "End trims (`panel.trim.set`) store one signed length per nominal edge (1 bottom, 2 right, 3 top, 4 left); positive cuts in, negative lets out, zero restores nominal, and the frame and placement never move.",
            "One banding per segment (rectangle edge, corner segment or contour ring segment); a band wider than the panel thickness is trimmed flush; band order matters at joints. A bevel and a band or profile exclude each other on one edge.",
            "A contour panel is sized by its stored ring, has no nominal ends or trims and refuses rectangle resize; `panel.outline.set` edits its ring. A bent panel is a straight panel with an optional `BentForm` (`panel.bend.set`/`.clear`), class `10.16` while bent, keeping its flat developed data.",
            "End profiles (`panel.edge_profile.set`/`.clear`) round over an edge or a whole contour and trim the band on that edge; `panel.corner.set`/`panel.bow.set` shape a rectangle outline.",
        ],
        classes: &["10.10", "10.11", "10.12", "10.16", "20.02"],
        commands: &[
            "panel.create",
            "panel.create.standard",
            "panel.fill",
            "panel.resize",
            "panel.trim.set",
            "panel.edge_banding.set",
            "panel.bevel.set",
            "panel.edge_profile.set",
            "panel.bend.set",
            "panel.outline.set",
            "panel.machining.add",
            "panel.cutout.cut",
        ],
        guide_keys: &["stances"],
        profile_fields: &[],
        sources: &[
            "docs/domain/panels.md#3-local-coordinate-system",
            "docs/domain/panels.md#4-panel-dimensions",
            "docs/domain/panels.md#5-edge-banding",
            "docs/domain/panels.md#6.2-bent-panels",
            "crates/engine/src/guide.rs",
            "docs/decisions/0105-a-panel-stance-is-the-flat-frame-turned.md",
            "docs/decisions/0390-a-bent-panel-is-a-straight-panel-with-a-bend-operation.md",
        ],
        related: &["geometry.product-frame", "geometry.niche-fill", "construction.materials"],
    },
    Topic {
        id: "geometry.niche-fill",
        category: "geometry",
        title: "Niche and fill",
        summary: "A niche is a derived convex cell; panel.fill creates one panel from it",
        rules: &[
            "A niche is derived on demand, never stored: the convex empty cell around a point inside the product, bounded by the envelope faces and the parts or products around it.",
            "`query` `niche` at a world millimetre point answers the product, the reserved box, the supporting planes and corners; `panel.fill` creates one panel from that cell in one revision and undo entry.",
            "A fill is `fit` (largest rectangle in the cut section) or `shape` (the niche section when no standard rectangle matches); a class's `fill` trait chooses its axis pair: `10.10` h+d, `10.11` w+d, `10.12` w+h.",
            "A void that is not one convex cell is refused readably, not approximated; a curved boundary is measured by the enclosing box.",
            "A point in no product, a void of another product than `parent`, and a class whose traits carry no fill pair are refused with a readable sentence.",
        ],
        classes: &["10.10", "10.11", "10.12"],
        commands: &["panel.fill"],
        guide_keys: &["niches", "classes"],
        profile_fields: &[],
        sources: &[
            "docs/domain/products.md#4-the-niche",
            "docs/domain/products.md#7-filling-a-niche",
            "crates/engine/src/guide.rs",
            "docs/decisions/0099-a-niche-is-the-space-a-frame-reserves.md",
            "docs/decisions/0106-a-niche-is-a-convex-cell-of-wall-planes.md",
        ],
        related: &["geometry.product-frame", "geometry.panels"],
    },
    Topic {
        id: "geometry.bodies",
        category: "geometry",
        title: "Free geometry bodies",
        summary: "Constructive bodies, primitives, paths and booleans; not cutting-list parts",
        rules: &[
            "A geometry object is free-form, not a panel and never a cutting-list part; it is a leaf with one payload: mesh, constructive path plus features, primitive, or path.",
            "A closed drawn profile extrudes along local +Z into one constructive body; primitives are sphere and cone (box and cylinder are constructive swept profiles).",
            "A boolean step (`object.boolean.set`) freezes the tool's shape in the target frame; a baked mesh accepts a boolean once and loses history; an unmarked cutter node is spent in the same undo entry.",
            "A body with a hole is one body whose outline carries the hole, never a frame plus a subtraction; `object.collapse` bakes a derived body to a mesh and is refused while evaluation fails.",
            "This is the honest fallback for a fitting with no creation command: build it as geometry only when the person asks, with known placement, otherwise record the limitation.",
        ],
        classes: &[],
        commands: &[
            "object.primitive.create",
            "object.cuboid.create",
            "object.cylinder.create",
            "object.extrude.create",
            "object.path.create",
            "object.boolean.set",
            "object.tool.set",
            "object.collapse",
            "object.mesh.create",
        ],
        guide_keys: &["worlds", "steps"],
        profile_fields: &[],
        sources: &[
            "docs/domain/geometry.md#1-two-authoring-paths",
            "docs/domain/geometry.md#4-constructive-payload",
            "docs/domain/geometry.md#11-commands",
            "docs/decisions/0054-a-primitive-keeps-the-parameters-that-built-it.md",
            "docs/decisions/0206-a-boolean-result-is-one-object.md",
        ],
        related: &["geometry.profiles-and-plinth", "construction.rails", "construction.hardware"],
    },
    Topic {
        id: "geometry.profiles-and-plinth",
        category: "geometry",
        title: "Furniture profiles and plinths",
        summary: "Section swept along a guide, and the plinth run built from contact lines",
        rules: &[
            "`object.profile.create` sweeps a stored section along a straight or curved guide; the section contour, guide, ends and orientation are separate commands, and classes `20.02`..`20.08` ride on the profile.",
            "`object.plinth.create` builds one plinth per joined run from selected facade lower edges, every floor-standing product, or two free points (optionally bent around a corner); each is a panel of the allowed plinth heights or a furniture profile.",
            "`object.plinth.type.set` swaps a stored plinth between panel and profile in place; a panel plinth takes a board material or thickness, a profile plinth takes a section contour or catalogue profile record, never both.",
            "A non-furniture linear member (for example a fitted hanging rail) has no fitting creation command; use `object.profile.create` only when explicitly asked with a known guide and section, otherwise record the limitation.",
        ],
        classes: &["20.02", "20.03", "20.05", "20.06", "20.07", "20.08"],
        commands: &[
            "object.profile.create",
            "object.profile.guide.set",
            "object.profile.contour.set",
            "object.profile.section.set",
            "object.profile.ends.set",
            "object.profile.orientation.set",
            "object.plinth.create",
            "object.plinth.type.set",
        ],
        guide_keys: &[],
        profile_fields: &[],
        sources: &[
            "docs/domain/classes.md#7.2-boards-and-trim-20",
            "docs/decisions/0354-a-furniture-profile-compiles-onto-the-shared-sweep.md",
            "docs/decisions/0355-a-plinth-is-built-as-k3-builds-it.md",
        ],
        related: &["geometry.bodies", "construction.plinth", "construction.rails"],
    },
    Topic {
        id: "construction.carcass",
        category: "construction",
        title: "Carcass and sections",
        summary: "Uprights, horizontals and back panels from one coordinate table",
        rules: &[
            "A carcass is built from the product frame and classed panels: uprights `10.10`, bottom/top/shelves `10.11`, back `10.12`; drawer box parts are `10.13`.",
            "Every part has a class, parent, material/thickness, stance and one coordinate row in the Blueprint; derive coordinates once from confirmed sizes and never retype them.",
            "Clear openings drive shelves and compartments; a spacing is a clear opening, never a pitch.",
            "Back panels are `10.12` with fill w+h in a wall stance; their mounting (overlay/inset) is part data edited after creation.",
            "Parts must stay inside the product envelope (`envelope_out`) and not share volume (`body_overlap`).",
        ],
        classes: &["10.10", "10.11", "10.12", "10.13"],
        commands: &[
            "product.create",
            "panel.create",
            "panel.create.standard",
            "panel.fill",
            "node.placement.set",
            "panel.edge_banding.set",
        ],
        guide_keys: &["classes", "steps"],
        profile_fields: &[],
        sources: &[
            "docs/domain/classes.md#7.1-case-10",
            "docs/domain/products.md#7-filling-a-niche",
            "docs/decisions/0215-the-domain-is-taught-and-a-construction-is-composed.md",
        ],
        related: &["construction.shelves", "construction.back-panels", "construction.gaps-and-standards"],
    },
    Topic {
        id: "construction.shelves",
        category: "construction",
        title: "Shelves and clear openings",
        summary: "Shelf class, shelf_gap and shelf_loose, and clear opening counts",
        rules: &[
            "A shelf, bottom or top is class `10.11` horizontal (fill w+d); a shelf is cut narrower than its opening by the workshop's `shelf_gap`.",
            "`shelf_fit` compares a horizontal panel's span with the opening between its uprights: default `shelf_gap` is 2 mm; a shelf narrower than opening - 2*shelf_gap - shelf_loose (default `shelf_loose` 2 mm) is a warning, not a fit.",
            "A count quoted with a spacing yields clear openings; one ordinary cell absorbs the remainder instead of squeezing every spacing.",
            "Check shelf coordinates and clear openings in the Blueprint before building; a wrong shelf height is a FAIL row in verification.",
        ],
        classes: &["10.11"],
        commands: &["panel.create", "panel.create.standard", "panel.fill"],
        guide_keys: &[],
        profile_fields: &["shelf_gap", "shelf_loose"],
        sources: &[
            "crates/model/src/profile.rs",
            "crates/engine/src/inspect.rs",
            "docs/domain/products.md#2.1-the-words-a-dimension-uses",
            "docs/domain/classes.md#7.1-case-10",
        ],
        related: &["construction.carcass", "construction.gaps-and-standards", "verification.inspect"],
    },
    Topic {
        id: "construction.fronts",
        category: "construction",
        title: "Fronts and doors",
        summary: "Made/bought front classes, mounting form, door_gap and door_tolerance",
        rules: &[
            "Fronts are components closing an opening: hinged `10.20` made / `10.21` bought, sliding `10.22`/`10.23`, lift-up `10.24`/`10.25`, drawer front `10.26`/`10.27`.",
            "A made front is cut, banded and machined in the shop; a bought front is counted and admits no in-house machining. The mounting form (overlay/inset/half-overlay) rides the hinge class `50.01`/`50.02`.",
            "Gaps come from workshop `door_gap` (default 2 mm) and `door_tolerance` (default 0.5 mm); `door_gap` inspects fronts of one opening. Never guess sliding-system clearances: ask or read the system data.",
            "Use `calculate` for front arithmetic and record any assumed value with its reason; an unconfirmed default is a blocking question.",
        ],
        classes: &["10.20", "10.21", "10.22", "10.23", "10.24", "10.25", "10.26", "10.27", "50.01", "50.02"],
        commands: &["panel.create", "panel.create.standard", "panel.edge_banding.set"],
        guide_keys: &[],
        profile_fields: &["door_gap", "door_tolerance"],
        sources: &[
            "docs/domain/classes.md#7.1-case-10",
            "docs/domain/classes.md#7.5-fittings-50",
            "crates/model/src/profile.rs",
            "crates/engine/src/inspect.rs",
        ],
        related: &["construction.gaps-and-standards", "construction.drawers"],
    },
    Topic {
        id: "construction.drawers",
        category: "construction",
        title: "Drawers",
        summary: "Drawer parts, assembly recipe, runner/catalogue limits and no drawer.create command",
        rules: &[
            "A drawer is class `10.30` made or `10.31` bought; its front is `10.26`/`10.27` and its box parts are `10.13` (two sides, bottom, back). There is no `drawer.create` command.",
            "Compose a made drawer as one `assembly.create` group inside the product with front + left side + right side + bottom + back; a labelled drawer without the full set is missing, not a shelf gap.",
            "Box size fits the opening minus runner clearance from the workshop settings/sheet or a blocking question; use `calculate` and never encode an unconfirmed default.",
            "Runners `50.03` are fittings: create one from a catalogue record with `catalogue.fitting.create` (the record carries its class, dimensions and mounting rule); omit it with a `fitting_not_modelled` limitation only when no fitting record exists.",
            "A bought drawer `10.31` uses `catalogue.insert` when a record exists; otherwise ask, never replace a drawer with an opening, shelf or front alone.",
        ],
        classes: &["10.30", "10.31", "10.13", "10.26", "10.27", "50.03"],
        commands: &[
            "assembly.create",
            "panel.create",
            "panel.create.standard",
            "catalogue.insert",
            "catalogue.fitting.create",
        ],
        guide_keys: &[],
        profile_fields: &[],
        sources: &[
            "docs/domain/classes.md#7.1-case-10",
            "docs/domain/classes.md#7.5-fittings-50",
            "docs/domain/nomenclature.md",
            "crates/engine/src/knowledge.rs",
        ],
        related: &["construction.fronts", "construction.hardware", "capabilities.status"],
    },
    Topic {
        id: "construction.mezzanines",
        category: "construction",
        title: "Mezzanines",
        summary: "Own bottom and top/roof assembly; no mezzanine.create command",
        rules: &[
            "A mezzanine (антресоль) is an upper compartment with its own bottom and its own top/roof, built from an `assembly.create` group; it is never the main shelf and not automatically the piece roof.",
            "Use uprights `10.10` where shown, bottom `10.11` at its own height, top/roof `10.11` where shown, back `10.12` if confirmed, fronts `10.20`..`10.25` if closed; there is no `mezzanine.create` command.",
            "Record `has_bottom=true` and `has_top=true` in the Blueprint; if it is unclear whether the piece roof is its top, mark `UNKNOWN` and ask, never substitute a main shelf.",
        ],
        classes: &["10.10", "10.11", "10.12", "10.20", "10.22", "10.24"],
        commands: &["assembly.create", "panel.create", "panel.create.standard"],
        guide_keys: &[],
        profile_fields: &[],
        sources: &[
            "docs/domain/classes.md#7.1-case-10",
            "docs/decisions/0215-the-domain-is-taught-and-a-construction-is-composed.md",
            "crates/engine/src/knowledge.rs",
        ],
        related: &["construction.carcass", "verification.pre-build"],
    },
    Topic {
        id: "construction.plinth",
        category: "construction",
        title: "Plinth",
        summary: "Board or joined profile run via object.plinth.create; never a filler",
        rules: &[
            "A plinth is class `20.02` linear stock; a plain run is a panel, and a joined or bent run is built with `object.plinth.create` (a panel of the allowed plinth heights or a furniture profile).",
            "`object.plinth.create` measures one run per joined line of contact: selected facade lower edges, every floor-standing product, or two free points; `object.plinth.type.set` swaps panel/profile in place.",
            "A panel plinth takes a board material/thickness; a profile plinth takes a section contour or catalogue profile record, never both; with nothing named the defaults are a 40 x 20 mm section and an 18 mm panel.",
            "Never create a filler `20.07` as a plinth; if neither a board nor a run fits, ask.",
        ],
        classes: &["20.02", "20.07"],
        commands: &["object.plinth.create", "object.plinth.type.set", "panel.create"],
        guide_keys: &[],
        profile_fields: &[],
        sources: &[
            "docs/domain/classes.md#7.2-boards-and-trim-20",
            "docs/decisions/0355-a-plinth-is-built-as-k3-builds-it.md",
            "crates/engine/src/plinth_cmds.rs",
        ],
        related: &["geometry.profiles-and-plinth", "construction.gaps-and-standards"],
    },
    Topic {
        id: "construction.rails",
        category: "construction",
        title: "Hanging rails",
        summary: "Rail class 20.06, rail_drop/tolerance/clearance and the geometry fallback",
        rules: &[
            "A hanging rail is class `20.06` (`штанга`/`rod`), a linear part hosted by the tall cabinet `10.01.03`; it is not a level-fitting record, so `catalogue.fitting.create` refuses it.",
            "`rail_place` checks the rail runs along the width, sits in its compartment and hangs at the workshop's `rail_drop` below the underside of the top above it (default 40 mm, tolerance `rail_tolerance` 5 mm), clear of any shelf by at least `rail_clearance` (default 50 mm).",
            "Model a rail as a panel or `object.profile.create` body only when explicitly asked with a known placement and section; otherwise record a `fitting_not_modelled` limitation with class `20.06` and its reason.",
        ],
        classes: &["20.06", "10.01.03"],
        commands: &["panel.create", "object.profile.create"],
        guide_keys: &[],
        profile_fields: &["rail_drop", "rail_tolerance", "rail_clearance"],
        sources: &[
            "crates/model/src/profile.rs",
            "crates/engine/src/inspect.rs",
            "docs/domain/classes.md#7.2-boards-and-trim-20",
        ],
        related: &["construction.hardware", "geometry.profiles-and-plinth"],
    },
    Topic {
        id: "construction.back-panels",
        category: "construction",
        title: "Back panels",
        summary: "Back class 10.12 with fill w+h and wall stance",
        rules: &[
            "A back is class `10.12` (`стенка`/`back`), hosted only in the case family `10.01`; its fill trait is w+h so a niche fill spans width and height in a wall stance.",
            "A back panel is a `Panel` like any other: nominal length/width, material thickness, banding and mounting are its own data; create it with `panel.create`, `panel.create.standard` or `panel.fill`.",
            "A back must stay inside the envelope and not overlap a part's volume; verify its class and dimensions in the parts table.",
        ],
        classes: &["10.12"],
        commands: &["panel.create", "panel.create.standard", "panel.fill"],
        guide_keys: &["classes"],
        profile_fields: &[],
        sources: &[
            "docs/domain/classes.md#7.1-case-10",
            "docs/domain/panels.md#3.1-the-three-stances",
            "docs/domain/products.md#7-filling-a-niche",
        ],
        related: &["construction.carcass", "construction.shelves"],
    },
    Topic {
        id: "construction.materials",
        category: "construction",
        title: "Materials and catalogue",
        summary: "Sheet/banding records from the catalogue, record thickness, render materials separate",
        rules: &[
            "Sheet material, banding and hardware are catalogue records with stable ids, never constants in code or guessed standards: read `query` `materials` (filterable and paged) for a board's id, thickness and sheet.",
            "A panel takes its thickness from its catalogue material record; authoring a board by its own thickness through `panel.thickness.set` clears the material link and its name is stored as the `material.name` property (D8, ADR 0277). A missing material is a diagnostic with a fallback, never a silent substitution. Render materials are a separate appearance library (`render_materials`; the `materials` tool edits only it).",
            "`catalogue.insert` places a catalogue part model and its instance; use it only when the record exists, never invent an id or substitute a panel for a bought item.",
            "The workshop fallback sheet is `WorkshopProfile::sheet` (default 2800 x 2070 mm) when neither the document nor the catalogue names one; `sheet_fit` checks parts fit it in either turn.",
            "An edge banding record carries thickness, width and inclusion in size; one segment carries at most one banding record.",
        ],
        classes: &[],
        commands: &["node.material.set", "panel.edge_banding.set", "catalogue.insert"],
        guide_keys: &[],
        profile_fields: &["sheet"],
        sources: &[
            "docs/domain/panels.md#4-panel-dimensions",
            "docs/domain/nomenclature.md",
            "docs/domain/materials.md",
            "crates/model/src/profile.rs",
            "crates/engine/src/inspect.rs",
        ],
        related: &["construction.gaps-and-standards", "construction.hardware", "verification.inspect"],
    },
    Topic {
        id: "construction.hardware",
        category: "construction",
        title: "Hardware and fittings",
        summary: "Fitting classes 50.*, catalogue placement, derived drilling and rule tables",
        rules: &[
            "Fittings are bought classes in family `50`: card/cup hinges `50.01`/`50.02`, runners `50.03`, handles `50.04`, cam connectors `50.05`, shelf pins `50.06`, lift mechanisms `50.07`, locks `50.08`, supports `50.12`, fasteners `50.13`. Create one from a fitting record with `catalogue.fitting.create`, which stores the record link, its class and its dimensions as the phantom box.",
            "The class carries the mounting surface (a runner underside, a hinge or handle face) and the insertion tool enforces it; the command refuses a record whose class is absent or not level `fitting`, naming the record and class. Omit a fitting only when no record exists and report `fitting_not_modelled` with its class and reason.",
            "Hardware machining is derived, not stored on the panel: a fastener drills through the line in its own part model, and `instance.drill.set` switches that off without touching the model or record.",
            "Hinge tables and fastener patterns are closed rule tables (item -> prototype -> workshop standard); an uncovered axis value is a refusal naming the axis and the value.",
            "Findings already cover fastener runs, stacked joints and empty contact patches; plugs from exposure and per-detail choices are not implemented yet and must be reported as limitations.",
        ],
        classes: &["50.01", "50.02", "50.03", "50.04", "50.05", "50.06", "50.07", "50.08", "50.12", "50.13"],
        commands: &[
            "catalogue.insert",
            "catalogue.fitting.create",
            "catalogue.detach",
            "catalogue.relink",
            "instance.drill.set",
        ],
        guide_keys: &[],
        profile_fields: &[],
        sources: &[
            "docs/domain/classes.md#7.5-fittings-50",
            "docs/domain/technology.md",
            "docs/domain/fasteners.md",
            "docs/domain/nomenclature.md",
        ],
        related: &["construction.joins", "construction.gaps-and-standards"],
    },
    Topic {
        id: "construction.joins",
        category: "construction",
        title: "Joints and fasteners",
        summary: "Connection record, fastener line to joint, rule tables and known limitations",
        rules: &[
            "A connection is a project-level record, not a tree node: it names the panels it joins, the surface each contributes, the span/count, its layout rule and per-detail choices; `connection.create` and the other `connection.*` commands edit it.",
            "A fastener line on a panel's end becomes a joint when it names the board it stands against (`connection.join`); derived lines/bores and the order package read one derivation.",
            "A joint's rule table is the item's, else the prototype's, else the workshop standard's; a joint may name its own rule without editing the catalogue. Uncovered combinations are refusals naming the axis and value.",
            "`connection.patch.set` measures the contact patch; findings `connection_lost`, `connection_stack` and `connection_patch` name a deleted panel, stacked joints and empty patches. A deleted panel keeps the connection and reports it.",
            "The free line, plug-from-exposure, per-detail choices and a viewport gesture authoring a joint from two picked surfaces are not implemented; report them as limitations, not commands.",
        ],
        classes: &["50.13"],
        commands: &[
            "connection.create",
            "connection.join",
            "connection.fastener.set",
            "connection.joints.set",
            "connection.span.set",
            "connection.rule.set",
            "connection.plug.set",
            "connection.patch.set",
            "connection.remove",
            "drilling.create",
            "drilling.apply",
            "drilling.blank.apply",
        ],
        guide_keys: &[],
        profile_fields: &[],
        sources: &[
            "docs/domain/fasteners.md#5-the-connection-in-the-document",
            "docs/domain/technology.md#5-rules-are-tables",
            "docs/decisions/0260-a-placement-rule-is-a-closed-table-with-declared-results.md",
            "docs/decisions/0269-a-bore-is-the-kernels-operation-and-the-directory-carries-no-drilling.md",
            "docs/decisions/0295-a-fastener-line-becomes-the-joint-when-it-names-the-board.md",
        ],
        related: &["construction.hardware", "construction.gaps-and-standards"],
    },
    Topic {
        id: "construction.gaps-and-standards",
        category: "construction",
        title: "Gaps and workshop standards",
        summary: "WorkshopProfile fields, defaults, ranges and standards.json",
        rules: &[
            "Workshop numbers come from `model::WorkshopProfile` read by the inspector and rules, never hard-coded: `board_thickness` 18 mm, `shelf_gap` 2 mm, `shelf_loose` 2 mm, `door_gap` 2 mm, `door_tolerance` 0.5 mm, `rail_drop` 40 mm, `rail_tolerance` 5 mm, `rail_clearance` 50 mm, fallback `sheet` 2800 x 2070 mm and factory `blanks` (empty until the shop states one).",
            "All profile lengths are whole micrometres; gaps and tolerances are 0..100 mm, rail drop 0..1000 mm, sheet sides 100 mm..10 m; a false value is a readable refusal naming the field, never clamped.",
            "`standards.json` is versioned (`STANDARDS_VERSION` 1) beside the workspace settings; a missing field takes its default, an unknown key or another version is refused.",
            "The Blueprint reads a gap, material or thickness from the catalogue, sheet or settings, or asks a blocking question; never encode an unconfirmed workshop standard in a recipe.",
        ],
        classes: &[],
        commands: &[],
        guide_keys: &[],
        profile_fields: &[
            "board_thickness",
            "shelf_gap",
            "shelf_loose",
            "door_gap",
            "door_tolerance",
            "rail_drop",
            "rail_tolerance",
            "rail_clearance",
            "sheet",
            "blanks",
        ],
        sources: &[
            "crates/model/src/profile.rs",
            "docs/decisions/0191-the-inspectors-first-seven-findings.md",
            "crates/engine/src/inspect.rs",
        ],
        related: &["construction.shelves", "construction.fronts", "construction.rails", "semantics.status-ledger"],
    },
    Topic {
        id: "capabilities.status",
        category: "capabilities",
        title: "What this build can do today",
        summary: "Real creation commands, absent commands, honest fallback and mode rules",
        rules: &[
            "Real furniture commands include `product.create`/`envelope.set`, `assembly.create`, `panel.create`/`create.standard`/`fill`/`contour.create`, `panel.outline.set`, `panel.resize`, `panel.trim.set`, `panel.edge_banding.*`, `panel.bevel.*`, `panel.edge_profile.*`, `panel.bend.*`, `panel.machining.*`/`cutout.cut`, `object.plinth.create`/`type.set`, `object.profile.*`, `catalogue.insert`, `catalogue.fitting.create`, `connection.*`, `drilling.*` and `node.*`.",
            "There is no `drawer.create` or `mezzanine.create` command, and the prototype expander, prototype card and prototype library are not built (`docs/domain/prototypes.md` §1.3); never invent a command or class code.",
            "A fitting is created from a fitting catalogue record with `catalogue.fitting.create`; a fixture with no creation path or record is modeled as ordinary panels, placed from the catalogue when a record exists, or recorded as `fitting_not_modelled`; never substitute a panel or body silently.",
            "Plan mode forbids every document-mutating call (`command_batch`, `undo`, mutating commands and material writes) and allows reads and view actions; the person owns the Plan/Build switch (Ctrl+J).",
            "Read a command schema from `command_list` before first use; one batch names created nodes with `as` and refers to them with `{\"$ref\":\"<name>\"}`; one batch is one undo entry.",
        ],
        classes: &[],
        commands: &[
            "product.create",
            "panel.create",
            "panel.create.standard",
            "panel.fill",
            "assembly.create",
            "object.plinth.create",
            "catalogue.insert",
            "connection.create",
            "drilling.create",
        ],
        guide_keys: &["worlds", "steps"],
        profile_fields: &[],
        sources: &[
            "docs/domain/classes.md",
            "docs/domain/prototypes.md#1.3-the-machinery-that-already-exists",
            "crates/engine/src/guide.rs",
            "docs/decisions/0215-the-domain-is-taught-and-a-construction-is-composed.md",
        ],
        related: &["capabilities.recipes", "construction.drawers", "construction.mezzanines"],
    },
    Topic {
        id: "capabilities.recipes",
        category: "capabilities",
        title: "Furniture pipeline and loop limits",
        summary: "Understand, Blueprint, pre-build, construct, verify, visual check, report; honesty limits",
        rules: &[
            "The staged furniture pipeline: 1 understand images into an Observation Sheet (`image-brief` skill); 2 build the Furniture Blueprint (`furniture-blueprint`); 3 run the pre-build gate (`verification.pre-build`); 4 construct with `command_batch`; 5 post-build check; 6 visual check; 7 honest report.",
            "Skills are procedures, not the knowledge base: read the matching skill for its sequence and this knowledge base for the rules it references by topic id.",
            "One coherent unit is one `command_batch`; a refusal names a field or unit, so fix that and retry once in the same turn; a repeated refusal stops and asks or reports.",
            "Honesty limits: at most 2 interpretation passes per ambiguous element, 1 recalculation per disputed chain per changed input, 1 retry per refused command and 3 check-fix cycles; then return BLOCKED with failed rows and questions.",
            "Report `READY` only when the pre-build gate passed, post-build checks pass with no error findings, and built vs unknown/omitted items are named; otherwise `PARTIAL` or `BLOCKED`.",
            "After a build call `render_preview` when a device exists and compare it with the Blueprint; with no device write `visual_check: UNAVAILABLE` and never claim visual verification.",
        ],
        classes: &[],
        commands: &[],
        guide_keys: &[],
        profile_fields: &[],
        sources: &[
            "docs/research/Z3L_DeepSeek_Flash_Skills_Upgrade_v1.md",
            "crates/mcp/src/blueprint.rs",
            "docs/decisions/0411-furniture-blueprint-validation-is-programmatic-and-read-only.md",
            "docs/decisions/0413-assistant-preview-images-turn-caps-and-bounded-context.md",
        ],
        related: &[
            "semantics.status-ledger",
            "verification.pre-build",
            "verification.post-build",
            "capabilities.status",
        ],
    },
    Topic {
        id: "verification.inspect",
        category: "verification",
        title: "Inspector findings and panel diagnostics",
        summary: "What inspect and query diagnostics prove, and what a clean inspector does not prove",
        rules: &[
            "`inspect` proves only Z3L rules and writes nothing: `envelope_out`, `body_overlap`, `shelf_fit`, `rail_place`, `edge_band`, `door_gap`, `sheet_fit`, `fasten_fit`, `connection_lost`, `connection_stack`, `connection_patch`, `coplanar_faces`, `import_leftover`, plus hardware findings (`hardware_inside_panel`, `hardware_overlap`).",
            "`query` `diagnostics` reports per-panel derivation problems (missing material, vanished core, machining outside the core, blind depth not shorter than the thickness); it is not an envelope or assembly check.",
            "Zero findings never prove the drawing was built: missing drawers, a missing mezzanine bottom, an invented filler or a filled void can all be legal geometry. Compare counts and coordinates with the Blueprint.",
        ],
        classes: &[],
        commands: &[],
        guide_keys: &["checks"],
        profile_fields: &[],
        sources: &["crates/engine/src/guide.rs", "crates/engine/src/inspect.rs", "crates/mcp/src/blueprint.rs"],
        related: &["verification.post-build", "verification.pre-build"],
    },
    Topic {
        id: "verification.pre-build",
        category: "verification",
        title: "Pre-build gate",
        summary: "The 12 checks before any CAD command and blueprint_check",
        rules: &[
            "The gate runs before any CAD command; if any check fails, stop and ask rather than build.",
            "12 checks: 1 overall width/depth/height equal confirmed sheet values with a stated unit; 2 width chain closes (sections + uprights/trims = overall within 0.5 mm); 3 height chain closes (base/plinth + openings + horizontal thicknesses = overall within 0.5 mm); 4 every space has top/bottom bounds and every shelf has coordinates and clear opening; 5 every drawer has its full part set; 6 every mezzanine has its own bottom and top; 7 no part sits in a free opening unless confirmed and no unapproved filler/dobor; 8 no overlapping parts and no unexplained gaps; 9 every part has confirmed material/thickness or a labelled non-structural assumption; 10 every blocking UNKNOWN is answered and no contradiction is silently repaired; 11 part/component counts match the Blueprint and sheet; 12 all arithmetic is computed once with `calculate` and stored in one table.",
            "Validate the Blueprint with `blueprint_check` (schema, statuses, chains, drawers, mezzanines, classes, questions, part sheet fit and cut-list stock feasibility) before building.",
        ],
        classes: &[],
        commands: &[],
        guide_keys: &[],
        profile_fields: &[],
        sources: &[
            "crates/mcp/src/blueprint.rs",
            "docs/research/Z3L_DeepSeek_Flash_Skills_Upgrade_v1.md",
            "docs/decisions/0411-furniture-blueprint-validation-is-programmatic-and-read-only.md",
            "crates/engine/src/knowledge.rs",
        ],
        related: &["semantics.status-ledger", "verification.post-build"],
    },
    Topic {
        id: "verification.post-build",
        category: "verification",
        title: "Post-build verification and visual check",
        summary: "Query/inspect comparison, PASS/FAIL rows, blueprint_verify, visual check and the verdict",
        rules: &[
            "After every batch read `query` `tree`, `nodes`, `parts`, `node` (`full`) or `bounds`, `diagnostics`, and `inspect`; compare each Blueprint part and count with the document.",
            "Record check, expected, actual, delta and verdict `PASS|FAIL|UNKNOWN` with tolerance 0.5 mm; a missing or extra part is `FAIL` even when `inspect` reports nothing.",
            "Check assemblies explicitly: each drawer has front + 2 sides + bottom + back; each mezzanine has its own bottom and top; each opening is empty or intentionally filled.",
            "Fix each named cause once in a new batch (or ask), then re-query; at most 3 check-fix cycles, then stop and report the exact failed rows. Never repeat an already-run batch and never claim success while a check is `FAIL`/`UNKNOWN`.",
            "`blueprint_verify` compares the Blueprint with the scene and answers PASS/FAIL/UNKNOWN rows and an overall verdict; it is read-only and writes nothing. Never claim the build is done or READY until it returns `verdict: PASS` on the current scene.",
            "Visual reverse check: with a picture tool call `render_preview` and compare regions for extra/missing panels or drawers, wrong shelf heights, missing mezzanine bottoms, filled voids and wrong front gaps; with no device record `visual_check: UNAVAILABLE`.",
            "Return `checks_passed/total`, `findings` (code + node ids), `missing`, `extra`, `coordinate_deltas`, `visual_check` and `verdict` (`READY|PARTIAL|BLOCKED`; READY only when the pre-build gate passed, post-build checks pass, no errors remain and built vs unknown/omitted is named).",
        ],
        classes: &[],
        commands: &[],
        guide_keys: &["checks"],
        profile_fields: &[],
        sources: &[
            "crates/mcp/src/blueprint.rs",
            "docs/research/Z3L_DeepSeek_Flash_Skills_Upgrade_v1.md",
            "crates/engine/src/knowledge.rs",
        ],
        related: &["verification.pre-build", "verification.inspect", "capabilities.recipes"],
    },
];

/// The five expert directions, in the order the index prints them.
pub const CATEGORIES: [&str; 5] = ["semantics", "geometry", "construction", "capabilities", "verification"];

/// Every stable topic id, in the base's order.
pub fn ids() -> Vec<&'static str> {
    TOPICS.iter().map(|topic| topic.id).collect()
}

/// One topic as a JSON value, or `None` when the id is not in the base.
fn topic_value(topic: &Topic) -> Value {
    json!({
        "schema": KNOWLEDGE_SCHEMA,
        "topic": topic.id,
        "category": topic.category,
        "title": topic.title,
        "summary": topic.summary,
        "rules": topic.rules,
        "classes": topic.classes,
        "commands": topic.commands,
        "guide_keys": topic.guide_keys,
        "profile_fields": topic.profile_fields,
        "sources": topic.sources,
        "related": topic.related,
    })
}

/// The bounded index: every topic with its id, category, title and one-line summary.
///
/// No topic returns this; one topic returns [`lookup`]. It writes nothing and never touches a
/// document.
pub fn index() -> Value {
    let topics: Vec<Value> = TOPICS
        .iter()
        .map(|topic| {
            json!({
                "topic": topic.id,
                "category": topic.category,
                "title": topic.title,
                "summary": topic.summary,
            })
        })
        .collect();
    json!({
        "schema": KNOWLEDGE_SCHEMA,
        "read_only": true,
        "budget_bytes": TOPIC_BUDGET_BYTES,
        "index_budget_bytes": INDEX_BUDGET_BYTES,
        "note": "Ask for one `topic` to read its card. Rules already in `guide` are referenced by `guide_keys` instead of repeated; sources cite the repository files the rule comes from.",
        "categories": CATEGORIES,
        "topics": topics,
    })
}

/// One topic's card, or `None` when `id` is unknown.
pub fn topic(id: &str) -> Option<Value> {
    TOPICS.iter().find(|topic| topic.id == id.trim()).map(topic_value)
}

/// Looks one topic up, or returns the index when no topic is named.
///
/// An unknown id is a readable refusal naming the known ids, because a model learns from the
/// sentence and the turn continues without touching the document.
pub fn lookup(topic: Option<&str>) -> Result<Value, String> {
    match topic.map(str::trim).filter(|id| !id.is_empty()) {
        None => Ok(index()),
        Some(id) => match self::topic(id) {
            Some(value) => Ok(value),
            None => Err(format!("unknown knowledge topic `{id}`: known topics are {}", ids().join(", "))),
        },
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::collections::BTreeSet;
    use std::path::Path;

    use model::{ClassCode, WorkshopProfile, registry};
    use std::str::FromStr;

    use crate::CommandRegistry;
    use serde_json::Value;

    use super::*;

    fn workspace_root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).expect("the workspace root")
    }

    #[test]
    fn every_topic_has_a_unique_stable_id_and_covers_all_five_directions() {
        let mut seen = BTreeSet::new();
        let mut categories = BTreeSet::new();
        for topic in TOPICS {
            assert!(seen.insert(topic.id), "duplicate topic id {}", topic.id);
            assert!(topic.id.starts_with(&format!("{}.", topic.category)), "{} is named under its category", topic.id);
            assert!(CATEGORIES.contains(&topic.category), "{} names a known category", topic.category);
            assert!(!topic.title.trim().is_empty(), "{} has a title", topic.id);
            assert!(!topic.summary.trim().is_empty(), "{} has a summary", topic.id);
            assert!(!topic.rules.is_empty(), "{} carries rules", topic.id);
            assert!(topic.rules.iter().all(|rule| !rule.trim().is_empty()), "{} has no blank rule", topic.id);
            assert!(!topic.sources.is_empty(), "{} cites a real source", topic.id);
            categories.insert(topic.category);
        }
        for category in CATEGORIES {
            assert!(categories.contains(category), "category {category} has at least one topic");
        }
        assert_eq!(ids().len(), TOPICS.len(), "ids() lists every topic once");
    }

    #[test]
    fn every_topic_names_only_existing_classes_commands_guide_keys_profile_fields_and_sources() {
        let guide = crate::guide();
        let registry = CommandRegistry::new();
        let profile = serde_json::to_value(WorkshopProfile::default()).expect("the default profile serializes");
        let mut topic_ids = BTreeSet::new();
        for topic in TOPICS {
            topic_ids.insert(topic.id);
        }
        let root = workspace_root();
        for topic in TOPICS {
            for code in topic.classes {
                let parsed = ClassCode::from_str(code).expect("a class code shape");
                assert!(
                    registry_classes().any(|value| value == parsed.value()),
                    "{} names class {code}, which is not in model::registry()",
                    topic.id
                );
            }
            for id in topic.commands {
                assert!(
                    registry.get(id).is_some(),
                    "{} names command {id}, which the CommandRegistry does not dispatch",
                    topic.id
                );
            }
            for key in topic.guide_keys {
                assert!(guide.get(key).is_some(), "{} references missing guide key `{key}`", topic.id);
            }
            for field in topic.profile_fields {
                assert!(
                    profile.get(field).is_some(),
                    "{} references missing WorkshopProfile field `{field}`",
                    topic.id
                );
            }
            for source in topic.sources {
                let path = source.split('#').next().unwrap_or(source);
                assert!(root.join(path).exists(), "{} cites `{source}`, which does not exist in the tree", topic.id);
            }
            for related in topic.related {
                assert!(topic_ids.contains(related), "{} relates to unknown topic `{related}`", topic.id);
            }
        }
    }

    fn registry_classes() -> impl Iterator<Item = u32> {
        registry().iter().map(|row| row.code())
    }

    #[test]
    fn a_lookup_answers_one_bounded_topic_and_refuses_an_unknown_id_readably() {
        let index = lookup(None).expect("the index answers without a topic");
        assert_eq!(index["schema"], json!(KNOWLEDGE_SCHEMA));
        assert_eq!(index["read_only"], json!(true));
        assert_eq!(index["topics"].as_array().map(Vec::len), Some(TOPICS.len()));
        assert!(
            serde_json::to_string(&index).expect("index serializes").len() <= INDEX_BUDGET_BYTES,
            "the index stays inside the {} byte budget",
            INDEX_BUDGET_BYTES
        );

        for id in ids() {
            let card = lookup(Some(id)).expect("every listed id answers");
            assert_eq!(card["topic"], json!(id));
            assert_eq!(card["schema"], json!(KNOWLEDGE_SCHEMA));
            assert!(card["rules"].as_array().is_some_and(|rules| !rules.is_empty()));
            let size = serde_json::to_string(&card).expect("topic serializes").len();
            assert!(size <= TOPIC_BUDGET_BYTES, "topic {id} is {size} bytes, over {TOPIC_BUDGET_BYTES}");
        }
        let error = lookup(Some("no.such.topic")).expect_err("an unknown topic refuses");
        assert!(error.contains("unknown knowledge topic"), "the refusal names the mistake: {error}");
        assert!(error.contains("construction.carcass"), "the refusal lists known ids: {error}");
        assert!(lookup(Some("  ")).is_ok(), "an empty topic is the index, not a failure");
    }

    #[test]
    fn the_guide_owns_the_facts_the_base_references() {
        let drawing = topic("semantics.drawing").expect("drawing topic");
        for key in ["sides", "units", "placements", "stances"] {
            assert!(
                drawing["guide_keys"].as_array().is_some_and(|keys| keys.iter().any(|value| value == key)),
                "drawing semantics references guide.{key} rather than copying it"
            );
        }
        let checks = topic("verification.inspect").expect("inspect topic");
        assert!(
            checks["guide_keys"].as_array().is_some_and(|keys| keys.iter().any(|value| value == "checks")),
            "inspection references guide.checks"
        );
    }

    #[test]
    fn the_construction_topics_cover_the_five_expert_directions_and_named_areas() {
        let ids: BTreeSet<&str> = ids().into_iter().collect();
        for expected in [
            "semantics.drawing",
            "semantics.status-ledger",
            "geometry.product-frame",
            "geometry.panels",
            "geometry.niche-fill",
            "construction.carcass",
            "construction.shelves",
            "construction.fronts",
            "construction.drawers",
            "construction.mezzanines",
            "construction.plinth",
            "construction.rails",
            "construction.back-panels",
            "construction.materials",
            "construction.hardware",
            "construction.joins",
            "construction.gaps-and-standards",
            "capabilities.status",
            "capabilities.recipes",
            "verification.inspect",
            "verification.pre-build",
            "verification.post-build",
        ] {
            assert!(ids.contains(expected), "the knowledge base has the topic {expected}");
        }
        let drawers = topic("construction.drawers").expect("drawers topic");
        let drawers_text: String =
            drawers["rules"].as_array().expect("rules").iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ");
        assert!(drawers_text.contains("There is no `drawer.create`"), "the capability note is honest");
        let status = serde_json::to_string(&topic("capabilities.status").expect("status topic")).expect("serializes");
        assert!(status.contains("There is no `drawer.create`"), "capabilities.status states the absent drawer command");
        assert!(status.contains("prototype"), "capabilities.status states the prototype status");
    }
}
