//! A synthetic Basis-Mebelshchik document, written by this build for a test that imports one.
//!
//! No sample of the program's own output is checked in — those are paid library items — so the shell's
//! tests are handed a document this module writes in the same grammar `docs/domain/basis-file.md`
//! states: the `BZ85` container, two uncompressed blocks with their own name dictionaries, a header
//! that names the document type, and a document whose model holds a block, a panel and an instance.
//!
//! The scene is deliberately the smallest one that exercises the import end to end: a block at a
//! known place holding a board with a round hole and one banded segment, and an instance of a
//! two-material component, so a test can say where every object stands and which material it wears.

#![allow(clippy::expect_used)]

/// The four bytes every Basis document begins with.
const MAGIC: &[u8] = b"BZ85";

/// The block marker, little-endian bytes `01 00 00 ff`.
const BLOCK: &[u8] = b"\x01\x00\x00\xff";

/// Where the block of the synthetic scene stands, in millimetres.
pub const BLOCK_AT: [f64; 3] = [10.0, 20.0, 30.0];

/// Where the instance of the fitting stands, in millimetres, relative to the block.
pub const FITTING_AT: [f64; 3] = [1.0, 2.0, 3.0];

/// The board's outline before the import anchors it: `x` from 18 to 546, `y` from -6 to 540.
pub const BOARD_CORNER: [f64; 2] = [18.0, -6.0];

/// The board's length and width, in millimetres.
pub const BOARD_SIZE: [f64; 2] = [528.0, 546.0];

/// The board's thickness, in millimetres.
pub const BOARD_THICKNESS: f64 = 18.0;

/// The board's material, as the file states it: `name\rcode`.
pub const BOARD_MATERIAL: &str = "ДСП 18\rДСП 18";

/// The name of the block the scene's objects stand in.
pub const BLOCK_NAME: &str = "Блок4";

/// The name the file gives the board.
pub const BOARD_NAME: &str = "Горизонтальная1";

/// The name of the fitting the scene places.
pub const FITTING_NAME: &str = "Hettich Rastex 15";

/// The identifier the instance names its component by.
pub const COMPONENT_ID: i32 = 42;

/// The two materials of the placed component, in the order the file writes its parts.
pub const PART_MATERIALS: [&str; 2] = ["сталь\rS-6012", "пластик"];

/// The two holes the placed component states, in its own frame: a point, an axis, a radius and a
/// depth. The component carries no mesh transform, so the instance that names it is what puts them in
/// the scene, which is how the owner's own cabinet states a confirmat's pair.
pub const FITTING_HOLES: [([f64; 3], [f64; 3], f64, f64); 2] =
    [([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 3.5, 18.0), ([18.0, 0.0, 0.0], [1.0, 0.0, 0.0], 2.5, 34.0)];

/// The name the file gives the scene's drill body.
pub const DRILL_BODY_NAME: &str = "Отверстие";

/// Where the drill body stands, in millimetres, relative to the block: its own point is the zero of
/// its frame and its axis the frame's `+Z`, so the placement is the whole of the line.
pub const DRILL_BODY_AT: [f64; 3] = [40.0, 50.0, 60.0];

/// The drill body's tool radius and depth, in millimetres.
pub const DRILL_BODY: (f64, f64) = (7.5, 13.5);

/// The profile of the hardware document's body: a rectangle at its own zero, and its thickness.
pub const BODY_PROFILE: [f64; 2] = [40.0, 20.0];

/// The board-like thickness the fixture's profile is swept by.
pub const BODY_THICKNESS: f64 = 12.0;

/// Where the cutter of the fixture's difference stands, in the body's own frame.
pub const BODY_TOOL_AT: [f64; 3] = [10.0, 5.0, 0.0];

/// The side of the square the fixture's cutter cuts.
pub const BODY_TOOL_SIZE: f64 = 6.0;

/// The material the fixture's body states.
pub const BODY_MATERIAL: &str = "сталь\rS-5";

/// Where the body stands, in millimetres.
pub const BODY_AT: [f64; 3] = [5.0, 6.0, 7.0];

/// The field names of the document block, in the order its dictionary writes them.
const NAMES: &[&str] = &[
    "",
    "Document",
    "VersionMajor",
    "VersionMinor",
    "FurnList",
    "Model",
    "ModelParams",
    "Camera",
    "Obj",
    "Objs",
    "Type",
    "Name",
    "Trans",
    "X",
    "Y",
    "Z",
    "Rx",
    "Ry",
    "Rz",
    "Rw",
    "Contour",
    "Thick",
    "Mat",
    "Butts",
    "Butt",
    "Elem",
    "Width",
    "FastID",
    "TriData",
    "Holes",
    "Hole",
    "DirX",
    "DirY",
    "DirZ",
    "Radius",
    "Depth",
    "Thickness",
    "CSGType",
    "Cuts",
    "Cut",
    "Trajectory",
];

/// The four bands the board is edged with, as the file states them: the segment each one sits on,
/// its material with the code the base sells it by, its thickness and its width.
///
/// A width of `0` is a file that leaves the number out — 1 335 of the 713 measured bands do — and
/// the board's own thickness is what it means (K11).
pub const BOARD_BANDS: [(i32, &str, f64, f64); 4] = [
    (0, "ПВХ 08/23\r1", 0.8, 0.0),
    (1, "ПВХ 08/23\r1", 0.8, 22.0),
    (2, "ПВХ 2/19\r2", 2.0, 19.0),
    (3, "ПВХ 08/23\r1", 0.8, 22.0),
];

/// The slot the file cuts into the board's first end: its width across the thickness, how far it
/// reaches in from the end face, and its offset from face B.
pub const BOARD_GROOVE: (f64, f64, f64) = (4.0, 8.0, 7.0);

/// The channel the file cuts into the board's first face beside its left end: how far from that end
/// it stands, how wide it is, and how deep it goes from the face it opens at.
pub const BOARD_CHANNEL: (f64, f64, f64) = (75.0, 4.0, 7.0);

/// The board with one rounded corner, and the radius the file states for it.
///
/// A rounded corner is a treatment of the nominal rectangle, so this board has to arrive as the
/// parametric panel with that radius and not as a ring (the owner's ruling of 2026-12-13, I6).
pub const BOARD_WITH_RADIUS_NAME: &str = "Скруглённая";
/// The radius of that board's rounded corner, in millimetres.
pub const BOARD_WITH_RADIUS: f64 = 40.0;
/// The size of that board, in millimetres.
pub const BOARD_WITH_RADIUS_SIZE: [f64; 2] = [200.0, 100.0];

/// The field names of the header block.
const HEADER_NAMES: &[&str] = &["", "Header", "Version", "Thumbnail", "Article", "Name", "FileType", "Code"];

/// The id of a name in the document's dictionary.
fn at(name: &str) -> u32 {
    let index = NAMES.iter().position(|candidate| *candidate == name).expect("a written name");
    u32::try_from(index).expect("a short dictionary")
}

/// A whole file holding the synthetic scene.
pub fn scene() -> Vec<u8> {
    let mut file = MAGIC.to_vec();
    file.extend_from_slice(&raw(&header()));
    file.extend_from_slice(&raw(&document()));
    file
}

/// A whole hardware document: one solid body stated as a profile and a difference over it.
///
/// This is the shape every `.f3d` fitting in the owner's collection states — a tree whose left
/// operand is an extrusion and whose step freezes the second extrusion as its cutter (I5) — so a
/// shell test can import one without a paid library sample.
pub fn hardware() -> Vec<u8> {
    let mut file = MAGIC.to_vec();
    file.extend_from_slice(&raw(&hardware_header()));
    file.extend_from_slice(&raw(&hardware_document()));
    file
}

/// A whole hardware document holding **two** models and no boolean step.
///
/// The downloaded sets state this shape in 4 890 of their 6 810 documents — a hinge beside the cups
/// it ships with — and I7's ruling of 2026-12-14 is one group in the tree for the file, one node per
/// model.
pub fn hardware_pair() -> Vec<u8> {
    let mut file = MAGIC.to_vec();
    file.extend_from_slice(&raw(&hardware_header()));
    file.extend_from_slice(&raw(&hardware_pair_document()));
    file
}

/// The header block of a hardware document: its article and its own file type (`2`).
fn hardware_header() -> Vec<u8> {
    header_with("Держатель", None, 2, None)
}

/// A hardware document whose header states the article code and the preview picture a set's file
/// carries, for a catalogue import test that joins the document by its article.
pub fn hardware_article(code: &str, name: &str, thumbnail: &[u8]) -> Vec<u8> {
    let mut file = MAGIC.to_vec();
    file.extend_from_slice(&raw(&header_with(name, Some(code), 2, Some(thumbnail))));
    file.extend_from_slice(&raw(&hardware_document()));
    file
}

/// One header block: version 11, an optional thumbnail, the name, the file type and an optional
/// article code.
fn header_with(name: &str, code: Option<&str>, file_type: i32, thumbnail: Option<&[u8]>) -> Vec<u8> {
    let mut fields = vec![int(2, 11)];
    if let Some(bytes) = thumbnail {
        fields.push(blob(3, bytes));
    }
    let mut article = vec![text(5, name), int(6, file_type)];
    if let Some(code) = code {
        article.push(text(7, code));
    }
    fields.push(object(4, &article));
    body(HEADER_NAMES, &[object(1, &fields)])
}

/// The document block of a hardware document: one `1004` over two `2004`s.
fn hardware_document() -> Vec<u8> {
    let base = node(
        2004,
        "Профиль",
        Some([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]),
        &[
            blob(at("Contour"), &rectangle([0.0, 0.0], BODY_PROFILE)),
            real(at("Thickness"), BODY_THICKNESS),
            text(at("Mat"), BODY_MATERIAL),
        ],
    );
    let cutter = node(
        2004,
        "Профиль2",
        Some([BODY_TOOL_AT[0], BODY_TOOL_AT[1], BODY_TOOL_AT[2], 0.0, 0.0, 0.0, 1.0]),
        &[
            blob(at("Contour"), &rectangle([0.0, 0.0], [BODY_TOOL_SIZE, BODY_TOOL_SIZE])),
            real(at("Thickness"), BODY_THICKNESS),
            text(at("Mat"), BODY_MATERIAL),
        ],
    );
    let step = node(
        1004,
        "Вычитание тел1",
        Some([BODY_AT[0], BODY_AT[1], BODY_AT[2], 0.0, 0.0, 0.0, 1.0]),
        &[object(at("Objs"), &[base, cutter])],
    );
    body(
        NAMES,
        &[object(
            at("Document"),
            &[
                int(at("VersionMajor"), 25),
                int(at("VersionMinor"), 17),
                object(at("FurnList"), &[]),
                object(at("Model"), &[step]),
                object(at("ModelParams"), &[]),
                object(at("Camera"), &[]),
            ],
        )],
    )
}

/// The document block of a hardware document whose model holds two profiles.
fn hardware_pair_document() -> Vec<u8> {
    let arm = profile("Плечо", [0.0, 0.0, 0.0], BODY_PROFILE);
    let cup = profile("Чашка", [0.0, 40.0, 0.0], [20.0, 20.0]);
    body(
        NAMES,
        &[object(
            at("Document"),
            &[
                int(at("VersionMajor"), 25),
                int(at("VersionMinor"), 17),
                object(at("FurnList"), &[]),
                object(at("Model"), &[arm, cup]),
                object(at("ModelParams"), &[]),
                object(at("Camera"), &[]),
            ],
        )],
    )
}

/// One `2004` extrusion: a rectangle profile at `placed`, its thickness and its material.
fn profile(name: &str, placed: [f64; 3], extent: [f64; 2]) -> Vec<u8> {
    node(
        2004,
        name,
        Some([placed[0], placed[1], placed[2], 0.0, 0.0, 0.0, 1.0]),
        &[
            blob(at("Contour"), &rectangle([0.0, 0.0], extent)),
            real(at("Thickness"), BODY_THICKNESS),
            text(at("Mat"), BODY_MATERIAL),
        ],
    )
}

/// The contour of a rectangle from `min` to `max`, as four lines in the file's own grammar.
fn rectangle(min: [f64; 2], extent: [f64; 2]) -> Vec<u8> {
    let (x0, y0) = (min[0], min[1]);
    let (x1, y1) = (x0 + extent[0], y0 + extent[1]);
    let mut out = Vec::new();
    out.extend_from_slice(&4u32.to_le_bytes());
    for (start, end) in [([x0, y0], [x1, y0]), ([x1, y0], [x1, y1]), ([x1, y1], [x0, y1]), ([x0, y1], [x0, y0])] {
        out.push(0x10);
        for value in [start[0], start[1], end[0], end[1]] {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out
}

/// The header block's body: the article and the document type.
fn header() -> Vec<u8> {
    let article = object(4, &[text(5, "Шкаф"), int(6, 1)]);
    body(HEADER_NAMES, &[object(1, &[int(2, 11), article])])
}

/// The document block's body: its version, the component list, the model and the camera.
fn document() -> Vec<u8> {
    let component = object(
        at("Obj"),
        &[
            int(at("FastID"), COMPONENT_ID),
            text(at("Name"), FITTING_NAME),
            blob(at("TriData"), &tridata()),
            object(at("Holes"), &FITTING_HOLES.iter().map(|hole| self::hole(*hole)).collect::<Vec<_>>()),
        ],
    );
    let board = panel();
    let instance = node(
        3001,
        FITTING_NAME,
        Some([FITTING_AT[0], FITTING_AT[1], FITTING_AT[2], 0.0, 0.0, 0.0, 1.0]),
        &[int(at("FastID"), COMPONENT_ID)],
    );
    // A drill body is a cylinder whose whole line is its own placement: its point is zero and its
    // axis the frame's `+Z`. It is imported as a drilling and never as a mesh object (I4).
    let drill = node(
        3000,
        DRILL_BODY_NAME,
        Some([DRILL_BODY_AT[0], DRILL_BODY_AT[1], DRILL_BODY_AT[2], 0.0, 0.0, 0.0, 1.0]),
        &[
            real(at("DirX"), 0.0),
            real(at("DirY"), 0.0),
            real(at("DirZ"), 1.0),
            real(at("Radius"), DRILL_BODY.0),
            real(at("Depth"), DRILL_BODY.1),
        ],
    );
    let block = node(
        1005,
        BLOCK_NAME,
        Some([BLOCK_AT[0], BLOCK_AT[1], BLOCK_AT[2], 0.0, 0.0, 0.0, 1.0]),
        &[object(at("Objs"), &[board, instance, drill, rounded()])],
    );
    body(
        NAMES,
        &[object(
            at("Document"),
            &[
                int(at("VersionMajor"), 25),
                int(at("VersionMinor"), 11),
                object(at("FurnList"), &[component]),
                object(at("Model"), &[block]),
                object(at("ModelParams"), &[]),
                object(at("Camera"), &[]),
            ],
        )],
    )
}

/// The board: a rectangle with one round hole, its thickness, its material and one band.
fn panel() -> Vec<u8> {
    let [x0, y0] = BOARD_CORNER;
    let (x1, y1) = (x0 + BOARD_SIZE[0], y0 + BOARD_SIZE[1]);
    let mut ring = Vec::new();
    ring.extend_from_slice(&4u32.to_le_bytes());
    for (start, end) in [([x0, y0], [x1, y0]), ([x1, y0], [x1, y1]), ([x1, y1], [x0, y1]), ([x0, y1], [x0, y0])] {
        ring.push(0x10);
        for value in [start[0], start[1], end[0], end[1]] {
            ring.extend_from_slice(&value.to_le_bytes());
        }
    }
    // A circle is a record of its own and a ring of its own: the import makes it a hole through the
    // board, which is the one machining a Basis scene states directly.
    let mut with_hole = Vec::new();
    with_hole.extend_from_slice(&5u32.to_le_bytes());
    with_hole.extend_from_slice(&ring[4..]);
    with_hole.push(0x11);
    for value in [x0 + 100.0, y0 + 100.0, 20.0] {
        with_hole.extend_from_slice(&value.to_le_bytes());
    }
    let butts: Vec<Vec<u8>> = BOARD_BANDS
        .iter()
        .map(|(elem, material, thickness, width)| {
            object(
                at("Butt"),
                &[
                    int(at("Elem"), *elem),
                    text(at("Mat"), material),
                    real(at("Thick"), *thickness),
                    real(at("Width"), *width),
                ],
            )
        })
        .collect();
    node(
        4002,
        BOARD_NAME,
        None,
        &[
            blob(at("Contour"), &with_hole),
            real(at("Thick"), BOARD_THICKNESS),
            text(at("Mat"), BOARD_MATERIAL),
            object(at("Butts"), &butts),
            object(at("Cuts"), &cuts()),
        ],
    )
}

/// The board's `Cuts`: a slot in its first end and a channel in its first face.
///
/// Both are stated in the section's own frame — `x` across the run, positive to its left, and `y`
/// across the board's thickness from face B — which is what makes one of them a slot cut into an
/// end and the other a channel under a face (I6, `plan/notes/I6.md`).
fn cuts() -> Vec<Vec<u8>> {
    let [x0, y0] = BOARD_CORNER;
    let (x1, y1) = (x0 + BOARD_SIZE[0], y0 + BOARD_SIZE[1]);
    let (width, depth, offset) = BOARD_GROOVE;
    let slot = cut("Паз в торце", rectangle([0.0, offset], [depth, width]), run([x0, y0], [x1, y0]));
    let (from, width, depth) = BOARD_CHANNEL;
    let channel = cut("Паз в пласти", rectangle([from, 0.0], [width, depth]), run([x0, y1], [x0, y0]));
    vec![slot, channel]
}

/// The board with one rounded corner: a `200 × 100` rectangle whose top-right corner is a radius.
///
/// The ring is written the way the program writes one — the two edges that meet at the corner are
/// cut short by the radius and a quarter arc joins them — which is exactly the ring our parametric
/// panel draws, so the reader has to recognise it from the geometry alone.
fn rounded() -> Vec<u8> {
    let [length, width] = BOARD_WITH_RADIUS_SIZE;
    let radius = BOARD_WITH_RADIUS;
    // The ring in its travel order: the two edges that meet the rounded corner run into it, and the
    // quarter arc about the corner's own centre joins them.
    let mut ring = Vec::new();
    ring.extend_from_slice(&5u32.to_le_bytes());
    for (start, end) in [([0.0, 0.0], [length, 0.0]), ([length, 0.0], [length, width - radius])] {
        ring.push(0x10);
        for value in [start[0], start[1], end[0], end[1]] {
            ring.extend_from_slice(&value.to_le_bytes());
        }
    }
    // The quarter arc at the top-right corner, a counter-clockwise turn about the corner's centre.
    ring.push(0x12);
    let center = [length - radius, width - radius];
    for value in [center[0], center[1], length, width - radius, length - radius, width] {
        ring.extend_from_slice(&value.to_le_bytes());
    }
    ring.push(1);
    for (start, end) in [([length - radius, width], [0.0, width]), ([0.0, width], [0.0, 0.0])] {
        ring.push(0x10);
        for value in [start[0], start[1], end[0], end[1]] {
            ring.extend_from_slice(&value.to_le_bytes());
        }
    }
    node(
        4002,
        BOARD_WITH_RADIUS_NAME,
        None,
        &[blob(at("Contour"), &ring), real(at("Thick"), BOARD_THICKNESS), text(at("Mat"), BOARD_MATERIAL)],
    )
}

/// One `Cut`: its name, its profile and the run it is carried along.
fn cut(name: &str, section: Vec<u8>, path: Vec<u8>) -> Vec<u8> {
    object(at("Cut"), &[text(at("Name"), name), blob(at("Contour"), &section), blob(at("Trajectory"), &path)])
}

/// One straight run, as a cut's `Trajectory` states it.
fn run(from: [f64; 2], to: [f64; 2]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&1u32.to_le_bytes());
    out.push(0x10);
    for value in [from[0], from[1], to[0], to[1]] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

/// One `Hole` of a component: its point, its axis, its tool radius and its depth.
fn hole((point, axis, radius, depth): ([f64; 3], [f64; 3], f64, f64)) -> Vec<u8> {
    object(
        at("Hole"),
        &[
            real(at("X"), point[0]),
            real(at("Y"), point[1]),
            real(at("Z"), point[2]),
            real(at("DirX"), axis[0]),
            real(at("DirY"), axis[1]),
            real(at("DirZ"), axis[2]),
            real(at("Radius"), radius),
            real(at("Depth"), depth),
        ],
    )
}

/// One `Obj` of `kind`, with its name, its placement and the fields `extra` adds.
fn node(kind: i32, name: &str, placed: Option<[f64; 7]>, extra: &[Vec<u8>]) -> Vec<u8> {
    let mut fields = vec![int(at("Type"), kind), text(at("Name"), name)];
    if let Some([x, y, z, rx, ry, rz, rw]) = placed {
        fields.push(object(
            at("Trans"),
            &[
                real(at("X"), x),
                real(at("Y"), y),
                real(at("Z"), z),
                real(at("Rx"), rx),
                real(at("Ry"), ry),
                real(at("Rz"), rz),
                real(at("Rw"), rw),
            ],
        ));
    }
    fields.extend_from_slice(extra);
    object(at("Obj"), &fields)
}

/// A `TriData` blob of two one-triangle parts, each with its own material and the identity matrix.
fn tridata() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&2u32.to_le_bytes());
    for (index, material) in PART_MATERIALS.iter().enumerate() {
        let units: Vec<u16> = material.encode_utf16().collect();
        out.extend_from_slice(&u32::try_from(units.len()).expect("a short material").to_le_bytes());
        for unit in units {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        for row in 0..4 {
            for column in 0..4 {
                let value = if row == column { 1.0f64 } else { 0.0 };
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        out.push(0);
        out.extend_from_slice(&1u32.to_le_bytes());
        let offset = index as f32 * 10.0;
        let mut triangle = [0.0f32; 28];
        for (corner, point) in [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]].iter().enumerate() {
            for (axis, value) in point.iter().enumerate() {
                if let Some(slot) = triangle.get_mut(corner.saturating_mul(3).saturating_add(axis)) {
                    *slot = value + offset;
                }
            }
        }
        for value in triangle {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out
}

/// One field: a name id, a zero child count, a type and its payload.
fn field(id: u32, kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.push(kind);
    out.extend_from_slice(payload);
    out
}

/// An object field holding `kids`.
fn object(id: u32, kids: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&u32::try_from(kids.len()).expect("few children").to_le_bytes());
    out.push(0x00);
    for kid in kids {
        out.extend_from_slice(kid);
    }
    out
}

/// A text field, which the file writes in little-endian UTF-16.
fn text(id: u32, value: &str) -> Vec<u8> {
    let units: Vec<u16> = value.encode_utf16().collect();
    let mut payload = Vec::new();
    payload.extend_from_slice(&u32::try_from(units.len()).expect("a short text").to_le_bytes());
    for unit in units {
        payload.extend_from_slice(&unit.to_le_bytes());
    }
    field(id, 0x06, &payload)
}

/// A blob field.
fn blob(id: u32, bytes: &[u8]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&u32::try_from(bytes.len()).expect("a short blob").to_le_bytes());
    payload.extend_from_slice(bytes);
    field(id, 0x07, &payload)
}

/// A signed thirty-two-bit integer field.
fn int(id: u32, value: i32) -> Vec<u8> {
    field(id, 0x04, &value.to_le_bytes())
}

/// A double field.
fn real(id: u32, value: f64) -> Vec<u8> {
    field(id, 0x05, &value.to_le_bytes())
}

/// A block body: the name dictionary followed by the root fields.
fn body(names: &[&str], roots: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&u32::try_from(names.len()).expect("few names").to_le_bytes());
    for name in names {
        out.extend_from_slice(&u32::try_from(name.len()).expect("a short name").to_le_bytes());
        out.extend_from_slice(name.as_bytes());
    }
    for root in roots {
        out.extend_from_slice(root);
    }
    out
}

/// An uncompressed block around a body.
fn raw(body: &[u8]) -> Vec<u8> {
    let mut out = BLOCK.to_vec();
    out.push(0);
    out.extend_from_slice(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_synthetic_scene_is_a_document_the_reader_frames() {
        // The fixture is what a shell test imports, so its own gate is the import crate's reader: a
        // container, a header that states a model and a document with a component and a model.
        let document = import::basis::read(&scene()).expect("a frameable document");
        assert_eq!(document.kind(), Some(import::basis::Kind::Model));
        assert!(document.model().is_some(), "the document states a model");
        assert!(document.furn_list().is_some(), "and the component its instance names");
    }
}
