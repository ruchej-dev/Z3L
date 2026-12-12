#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Read a Basis-Mebelshchik document (``BZ85`` container) and print what it states.

This is a research reader, not a shipped importer. It is the reference for the grammar written in
``docs/domain/basis-file.md``: it takes one file from the owner's collection, walks the container,
the name dictionary and the typed field tree, and prints the header, the document, the objects, the
meshes, the mounting (holes and drill bodies) and the contours. It never writes anything and never
guesses a value whose meaning is not proven: a field it does not know is printed as bytes or as a
number with its type, and a structure it cannot frame is a sentence, not a reinterpretation.

Usage:
    python3 basis_read.py <file> [--tree] [--scene] [--mount] [--json] [--max-objects N]

The default report is the summary: container, header, document, the object types and their counts,
the component count, the meshes and the mountings. ``--tree`` prints the field tree, ``--scene``
the object tree with panels and banding, ``--mount`` the drilling lines and the cut patterns, and
``--json`` the same summary as one JSON document.

The samples are not checked in. They sit in the gitignored ``local/basis/`` and are paid library
items of the owner's collection, so this script takes any path and ships nothing.
"""

from __future__ import annotations

import json
import math
import struct
import sys
import zlib
from dataclasses import dataclass, field

MAGIC = b"BZ85"
BLOCK = b"\x01\x00\x00\xff"

# Field types of the typed tree. A type outside this table is refused, never skipped.
TYPE_NAMES = {
    0x00: "object",
    0x01: "false",
    0x02: "true",
    0x03: "u8",
    0x04: "i32",
    0x05: "f64",
    0x06: "string",
    0x07: "blob",
    0x08: "empty",
    0x09: "i64",
}

# The document types the header states. Extensions are a file manager's hint; the field is the fact.
FILE_TYPES = {1: "model (.b3d)", 2: "hardware (.f3d)", 3: "fragment (.fr3d)"}

# The object kinds measured across the owner's samples, named by what their fields prove. `None` of
# a kind means the samples do not prove what it is; the reader prints such an object and counts it.
OBJECT_KINDS = {
    1001: "dimension frame",
    1004: "boolean (CSG)",
    1005: "block",
    2001: "sweep: contour along a trajectory",
    2002: "revolution of a contour",
    2004: "extrusion of a contour",
    3000: "drill body (a cylinder marking a drilling)",
    3001: "instance of a FurnList component",
    4001: "container",
    4002: "panel",
    4004: "container",
    4006: "cutout",
    6000: "point (unproven)",
    8001: "line",
    8002: "circle",
    8100: "contour set",
    9000: "annotation",
    10000: "mesh body",
    10001: "container",
}

# Contour record: the type byte decides the payload. Measured on 785 blobs; every one framed.
CONTOUR_RECORDS = {
    0x10: ("line", 32, "<4d"),  # x1, y1, x2, y2
    0x11: ("circle", 24, "<3d"),  # cx, cy, r
    0x12: ("arc", 49, "<6dB"),  # cx, cy, start x, start y, end x, end y, a direction flag
    0x14: ("circle", 24, "<3d"),  # cx, cy, r; nothing proves how it differs from 0x11
}


class Refused(Exception):
    """A file or a structure this reader refuses to frame."""


# --------------------------------------------------------------------------- #
# The container: blocks, name dictionary, typed fields
# --------------------------------------------------------------------------- #


@dataclass
class Node:
    name: str
    typ: int
    value: object = None
    kids: list["Node"] = field(default_factory=list)

    def child(self, name: str) -> "Node | None":
        for kid in self.kids:
            if kid.name == name:
                return kid
        return None

    def children(self, name: str) -> list["Node"]:
        return [kid for kid in self.kids if kid.name == name]

    def text(self, name: str, default: str = "") -> str:
        kid = self.child(name)
        return kid.value if kid is not None and isinstance(kid.value, str) else default

    def number(self, name: str, default: float = 0.0) -> float:
        kid = self.child(name)
        return float(kid.value) if kid is not None and isinstance(kid.value, (int, float)) else default

    def integer(self, name: str, default: int = 0) -> int:
        kid = self.child(name)
        return int(kid.value) if kid is not None and isinstance(kid.value, int) else default

    def blob(self, name: str) -> bytes | None:
        kid = self.child(name)
        return kid.value if kid is not None and isinstance(kid.value, bytes) else None


@dataclass
class Block:
    compression: int
    names: list[str]
    roots: list[Node]
    trailing: int = 0


def _u32(body: bytes, at: int) -> int:
    if at + 4 > len(body):
        raise Refused(f"a u32 at {at:#x} runs past the block of {len(body)} bytes")
    return struct.unpack_from("<I", body, at)[0]


def read_names(body: bytes) -> tuple[list[str], int]:
    count = _u32(body, 0)
    if count > 4096:
        raise Refused(f"the name dictionary claims {count} names")
    at = 4
    names: list[str] = []
    for _ in range(count):
        length = _u32(body, at)
        at += 4
        if at + length > len(body):
            raise Refused(f"a name at {at:#x} runs past the block")
        names.append(body[at : at + length].decode("utf-8", "replace"))
        at += length
    return names, at


def read_value(body: bytes, at: int, names: list[str]) -> tuple[Node, int]:
    if at + 9 > len(body):
        raise Refused(f"a field header at {at:#x} runs past the block")
    field_id, count, typ = struct.unpack_from("<IIB", body, at)
    at += 9
    name = names[field_id] if field_id < len(names) else f"#{field_id}"
    if typ == 0x00:
        if count > 100_000:
            raise Refused(f"the field `{name}` claims {count} children")
        kids: list[Node] = []
        for _ in range(count):
            kid, at = read_value(body, at, names)
            kids.append(kid)
        return Node(name, typ, None, kids), at
    if typ in (0x01, 0x02, 0x08):
        return Node(name, typ, {0x01: False, 0x02: True, 0x08: None}[typ]), at
    if typ == 0x03:
        if at + 1 > len(body):
            raise Refused(f"`{name}` runs past the block")
        return Node(name, typ, body[at]), at + 1
    if typ == 0x04:
        if at + 4 > len(body):
            raise Refused(f"`{name}` runs past the block")
        return Node(name, typ, struct.unpack_from("<i", body, at)[0]), at + 4
    if typ == 0x05:
        if at + 8 > len(body):
            raise Refused(f"`{name}` runs past the block")
        return Node(name, typ, struct.unpack_from("<d", body, at)[0]), at + 8
    if typ == 0x06:
        chars = _u32(body, at)
        at += 4
        if at + 2 * chars > len(body):
            raise Refused(f"`{name}` claims {chars} characters and runs past the block")
        return Node(name, typ, body[at : at + 2 * chars].decode("utf-16-le", "replace")), at + 2 * chars
    if typ == 0x07:
        length = _u32(body, at)
        at += 4
        if at + length > len(body):
            raise Refused(f"`{name}` claims {length} bytes and runs past the block")
        return Node(name, typ, body[at : at + length]), at + length
    if typ == 0x09:
        if at + 8 > len(body):
            raise Refused(f"`{name}` runs past the block")
        return Node(name, typ, struct.unpack_from("<q", body, at)[0]), at + 8
    raise Refused(f"`{name}` uses the field type {typ:#04x}, which this reader does not frame")


def read_body(body: bytes) -> Block:
    names, at = read_names(body)
    roots: list[Node] = []
    while at < len(body):
        root, at = read_value(body, at, names)
        roots.append(root)
    if at != len(body):
        raise Refused(f"the field tree ends at {at:#x} of a {len(body):#x}-byte block")
    return Block(0, names, roots)


def read_blocks(path: str) -> list[Block]:
    data = open(path, "rb").read()
    if not data.startswith(MAGIC):
        raise Refused("the file does not start with the `BZ85` marker")
    blocks: list[Block] = []
    at = 4
    while at < len(data):
        if data[at : at + 4] != BLOCK:
            raise Refused(f"the block marker is missing at {at:#x}")
        compression = data[at + 4]
        start = at + 5
        trailing = 0
        if compression == 0:
            end = data.find(BLOCK, start)
            if end < 0:
                end = len(data)
            body = data[start:end]
            at = end
        elif compression == 1:
            stream = zlib.decompressobj()
            body = stream.decompress(data[start:])
            if not stream.eof:
                raise Refused("the zlib stream does not end inside the file")
            trailing = len(stream.unused_data)
            at = len(data)
        else:
            raise Refused(f"the block at {at:#x} uses the compression {compression}")
        block = read_body(body)
        block.compression = compression
        block.trailing = trailing if compression == 1 else 0
        blocks.append(block)
    if not blocks:
        raise Refused("the file holds no block")
    return blocks


# --------------------------------------------------------------------------- #
# Small geometry helpers (plain Python: the research script has no dependencies)
# --------------------------------------------------------------------------- #


IDENTITY = (((1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, 0.0, 1.0)), (0.0, 0.0, 0.0))


def placement(node: Node | None) -> tuple[tuple[float, ...], tuple[float, float, float]]:
    """The local placement as a row-major 3x3 and a translation; a missing `Trans` is identity."""
    if node is None:
        return IDENTITY
    x, y, z = node.number("X"), node.number("Y"), node.number("Z")
    qx, qy, qz, qw = node.number("Rx"), node.number("Ry"), node.number("Rz"), node.number("Rw", 1.0)
    n = math.sqrt(qx * qx + qy * qy + qz * qz + qw * qw)
    if n == 0:
        raise Refused("a placement carries the zero quaternion")
    qx, qy, qz, qw = qx / n, qy / n, qz / n, qw / n
    return (
        (
            1 - 2 * (qy * qy + qz * qz),
            2 * (qx * qy - qz * qw),
            2 * (qx * qz + qy * qw),
        ),
        (
            2 * (qx * qy + qz * qw),
            1 - 2 * (qx * qx + qz * qz),
            2 * (qy * qz - qx * qw),
        ),
        (
            2 * (qx * qz - qy * qw),
            2 * (qy * qz + qx * qw),
            1 - 2 * (qx * qx + qy * qy),
        ),
    ), (x, y, z)


def rotate(matrix: tuple[tuple[float, ...], ...], point: tuple[float, float, float]) -> tuple[float, float, float]:
    return tuple(sum(matrix[i][j] * point[j] for j in range(3)) for i in range(3))



def compose(
    parent: tuple[tuple[float, ...], tuple[float, float, float]],
    local: tuple[tuple[float, ...], tuple[float, float, float]],
) -> tuple[tuple[float, ...], tuple[float, float, float]]:
    pr, pt = parent
    lr, lt = local
    matrix = tuple(tuple(sum(pr[i][k] * lr[k][j] for k in range(3)) for j in range(3)) for i in range(3))
    moved = tuple(pr[i][0] * lt[0] + pr[i][1] * lt[1] + pr[i][2] * lt[2] + pt[i] for i in range(3))
    return matrix, moved



# --------------------------------------------------------------------------- #
# Contours and trajectories
# --------------------------------------------------------------------------- #


@dataclass
class Segment:
    kind: str
    values: tuple[float, ...]


def read_contour(raw: bytes) -> tuple[list[Segment], int]:
    count = _u32(raw, 0)
    if count > 100_000:
        raise Refused(f"a contour claims {count} records")
    at = 4
    segments: list[Segment] = []
    for _ in range(count):
        if at >= len(raw):
            raise Refused("a contour ends before its record count")
        typ = raw[at]
        at += 1
        entry = CONTOUR_RECORDS.get(typ)
        if entry is None:
            raise Refused(f"a contour record uses the type {typ:#04x}, which is not framed")
        name, size, layout = entry
        if at + size > len(raw):
            raise Refused(f"a `{name}` record runs past its contour")
        segments.append(Segment(name, struct.unpack_from(layout, raw, at)))
        at += size
    return segments, len(raw) - at


def _ends(segment: Segment) -> tuple[tuple[float, float], tuple[float, float]]:
    if segment.kind == "line":
        return (segment.values[0], segment.values[1]), (segment.values[2], segment.values[3])
    return (segment.values[2], segment.values[3]), (segment.values[4], segment.values[5])


def _reverse(segment: Segment) -> Segment:
    if segment.kind == "line":
        v = segment.values
        return Segment("line", (v[2], v[3], v[0], v[1]))
    v = segment.values
    return Segment("arc", (v[0], v[1], v[4], v[5], v[2], v[3], v[6]))


def contour_rings(segments: list[Segment]) -> tuple[list[list[Segment]], list[str]]:
    """Group records into rings.

    A circle is a ring of its own. Lines and arcs are chained by matching an end to a start, in any
    order, because the file does not store the records in a walk order: a chain may begin in the
    middle. A chain that closes is a ring; one that does not is an open profile (a lathe or sweep
    section), which is a legal shape and is reported as such rather than called broken.
    """
    rings: list[list[Segment]] = []
    loose: list[Segment] = []
    for segment in segments:
        if segment.kind == "circle":
            rings.append([segment])
        else:
            loose.append(segment)
    notes: list[str] = []
    while loose:
        chain = [loose.pop(0)]
        growing = True
        while growing:
            growing = False
            head = _ends(chain[0])[0]
            tail = _ends(chain[-1])[1]
            for index, candidate in enumerate(loose):
                start, end = _ends(candidate)
                if math.dist(tail, start) <= 1e-4:
                    chain.append(loose.pop(index))
                    growing = True
                    break
                if math.dist(tail, end) <= 1e-4:
                    chain.append(_reverse(candidate))
                    loose.pop(index)
                    growing = True
                    break
                if math.dist(head, end) <= 1e-4:
                    chain.insert(0, loose.pop(index))
                    growing = True
                    break
                if math.dist(head, start) <= 1e-4:
                    chain.insert(0, _reverse(loose.pop(index)))
                    growing = True
                    break
        rings.append(chain)
    for index, ring in enumerate(rings):
        if ring[0].kind == "circle":
            continue
        first = _ends(ring[0])[0]
        last = _ends(ring[-1])[1]
        if math.dist(first, last) > 1e-3:
            notes.append(f"profile {index} is open between {first} and {last}")
    return rings, notes


def contour_bounds(segments: list[Segment]) -> tuple[tuple[float, float], tuple[float, float]] | None:
    points: list[tuple[float, float]] = []
    for segment in segments:
        if segment.kind == "line":
            points += [(segment.values[0], segment.values[1]), (segment.values[2], segment.values[3])]
        elif segment.kind == "circle":
            cx, cy, radius = segment.values
            points += [(cx - radius, cy - radius), (cx + radius, cy + radius)]
        else:
            points += [
                (segment.values[2], segment.values[3]),
                (segment.values[4], segment.values[5]),
            ]
    if not points:
        return None
    return (
        (min(p[0] for p in points), min(p[1] for p in points)),
        (max(p[0] for p in points), max(p[1] for p in points)),
    )


# --------------------------------------------------------------------------- #
# Meshes (TriData) and the hole patterns
# --------------------------------------------------------------------------- #


@dataclass
class MeshPart:
    material: str
    matrix: tuple[float, ...]
    flag: int
    triangles: int

    @property
    def identity(self) -> bool:
        canonical = (1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0)
        return tuple(round(v, 9) for v in self.matrix) == canonical


def read_mesh(raw: bytes) -> tuple[list[MeshPart], tuple[tuple[float, float, float], ...]]:
    """`TriData`: a part count, then per part a material, a matrix, a flag and its triangles."""
    parts = _u32(raw, 0)
    if parts > 10_000:
        raise Refused(f"a mesh claims {parts} parts")
    at = 4
    out: list[MeshPart] = []
    points: list[tuple[float, float, float]] = []
    for _ in range(parts):
        chars = _u32(raw, at)
        at += 4
        if at + 2 * chars + 128 + 1 + 4 > len(raw):
            raise Refused("a mesh part header runs past its blob")
        material = raw[at : at + 2 * chars].decode("utf-16-le", "replace")
        at += 2 * chars
        matrix = struct.unpack_from("<16d", raw, at)
        at += 128
        flag = raw[at]
        at += 1
        count = _u32(raw, at)
        at += 4
        if at + count * 112 > len(raw):
            raise Refused(f"a mesh part claims {count} triangles and runs past its blob")
        for _ in range(count):
            floats = struct.unpack_from("<28f", raw, at)
            at += 112
            points += [(floats[0], floats[1], floats[2]), (floats[3], floats[4], floats[5]), (floats[6], floats[7], floats[8])]
        out.append(MeshPart(material, matrix, flag, count))
    if at != len(raw):
        raise Refused(f"a mesh ends at {at:#x} of a {len(raw):#x}-byte blob")
    return out, tuple(points)


def read_hole(node: Node) -> dict:
    """A drilling: the axis, the tool and, when the file states one, a pattern on its plane."""
    hole = {
        "at": (node.number("X"), node.number("Y"), node.number("Z")),
        "axis": (node.number("DirX"), node.number("DirY"), node.number("DirZ")),
        "radius": node.number("Radius"),
        "depth": node.number("Depth"),
        "mode": node.integer("DrillMode", -1),
        "pattern": None,
    }
    raw = node.blob("Contour")
    if raw is not None:
        segments, tail = read_contour(raw)
        rings, notes = contour_rings(segments)
        circles = sum(1 for segment in segments if segment.kind == "circle")
        chains = [ring for ring in rings if ring[0].kind != "circle"]
        hole["pattern"] = {
            "records": len(segments),
            "circles": circles,
            "chains": len(chains),
            "tail": tail,
            "notes": notes,
        }
    return hole


# --------------------------------------------------------------------------- #
# The report
# --------------------------------------------------------------------------- #


@dataclass
class Report:
    path: str
    blocks: list[Block]
    header: Node | None
    document: Node | None
    objects: dict[int, int] = field(default_factory=dict)
    meshes: int = 0
    panels: int = 0
    components: int = 0
    holes: int = 0
    drill_bodies: int = 0
    notes: list[str] = field(default_factory=list)

    def summary(self) -> dict:
        header = self.header
        article = header.child("Article") if header is not None else None
        version = (self.document.integer("VersionMajor"), self.document.integer("VersionMinor")) if self.document else None
        return {
            "file": self.path,
            "blocks": [
                {"compression": block.compression, "names": len(block.names), "roots": [r.name for r in block.roots]}
                for block in self.blocks
            ],
            "header": {
                "version": header.integer("Version") if header is not None else None,
                "file_type": FILE_TYPES.get(article.integer("FileType") if article else -1, "not stated"),
                "name": article.text("Name") if article else "",
                "code": article.text("Code") if article else "",
                "furn_type": article.text("FurnType") if article else "",
                "order": article.text("OrderName") if article else "",
                "thumbnail": len(header.blob("Thumbnail") or b"") if header is not None else 0,
            },
            "document": {
                "version": version,
                "furnlist": len(self.document.children("FurnList")[0].kids) if self.document and self.document.children("FurnList") else 0,
                "model": len(self.document.children("Model")[0].kids) if self.document and self.document.children("Model") else 0,
                "app_version": self.document.text("AppVersion") if self.document else "",
            },
            "objects": {f"{kind} {OBJECT_KINDS.get(kind, 'unproven')}": count for kind, count in sorted(self.objects.items())},
            "meshes": self.meshes,
            "panels": self.panels,
            "components": self.components,
            "holes": self.holes,
            "drill_bodies": self.drill_bodies,
            "notes": self.notes,
        }


def walk(node: Node):
    yield node
    for kid in node.kids:
        yield from walk(kid)


def find_roots(blocks: list[Block]) -> tuple[Node | None, Node | None]:
    header = document = None
    for block in blocks:
        for root in block.roots:
            if root.name == "Header" and header is None:
                header = root
            if root.name == "Document" and document is None:
                document = root
    return header, document


def model_objects(document: Node | None) -> list[Node]:
    if document is None:
        return []
    model = document.child("Model")
    return model.children("Obj") if model is not None else []


def look_object(node: Node, report: Report, depth: int = 0) -> None:
    typ = node.integer("Type", -1)
    report.objects[typ] = report.objects.get(typ, 0) + 1
    if typ == 4002:
        report.panels += 1
    if typ == 3000:
        report.drill_bodies += 1
    if typ == 10000:
        report.meshes += 1
    for holes in node.children("Holes"):
        report.holes += len(holes.children("Hole"))
    for kids in node.children("Objs"):
        for kid in kids.children("Obj"):
            look_object(kid, report, depth + 1)


def build_report(path: str) -> Report:
    blocks = read_blocks(path)
    header, document = find_roots(blocks)
    report = Report(path, blocks, header, document)
    for index, block in enumerate(blocks):
        if block.trailing:
            report.notes.append(f"{block.trailing} bytes follow the zlib stream of block {index} and are not framed")
    if document is not None:
        for furnlist in document.children("FurnList"):
            for component in furnlist.kids:
                report.components += 1
                for holes in component.children("Holes"):
                    report.holes += len(holes.children("Hole"))
    for node in model_objects(document):
        look_object(node, report)
    return report


def print_tree(node: Node, depth: int = 0) -> None:
    if node.typ == 0:
        shown = f"[{len(node.kids)}]"
    elif node.typ == 6:
        shown = repr(node.value)
    elif node.typ == 7:
        shown = f"blob {len(node.value)} B {node.value[:8].hex()}"
    elif node.typ == 8:
        shown = "empty"
    else:
        shown = repr(node.value)
    print("  " * depth + (f"{node.name} = {shown}" if node.typ else f"{node.name} {shown}"))
    for kid in node.kids:
        print_tree(kid, depth + 1)


def print_drill_line(label: str, hole: dict, world: tuple | None = None) -> None:
    (x, y, z), (dx, dy, dz) = hole["at"], hole["axis"]
    if world is not None:
        matrix, translation = world
        x, y, z = (
            matrix[0][0] * x + matrix[0][1] * y + matrix[0][2] * z + translation[0],
            matrix[1][0] * x + matrix[1][1] * y + matrix[1][2] * z + translation[1],
            matrix[2][0] * x + matrix[2][1] * y + matrix[2][2] * z + translation[2],
        )
        dx, dy, dz = rotate(matrix, (dx, dy, dz))
    print(
        f"  {label}: point ({x:.4f}, {y:.4f}, {z:.4f}) axis ({dx:.4f}, {dy:.4f}, {dz:.4f}) "
        f"radius {hole['radius']:.4f} depth {hole['depth']:.4f} mode {hole['mode']}"
    )
    if hole["pattern"]:
        pattern = hole["pattern"]
        print(
            f"    pattern: {pattern['records']} records, {pattern['circles']} drill points, "
            f"{pattern['chains']} chains, tail {pattern['tail']} bytes"
        )
        for note in pattern["notes"]:
            print(f"    {note}")


def print_mount(document: Node | None, report: Report) -> None:
    if document is None:
        return
    print("\n== mounting: what the file states about how a fitting is fixed")
    for furnlist in document.children("FurnList"):
        for component in furnlist.kids:
            name = component.text("Name")
            fast = component.integer("FastID")
            holes = []
            for group in component.children("Holes"):
                holes += group.children("Hole")
            if not holes:
                continue
            print(f"  component {fast} {name!r}")
            for index, hole in enumerate(holes):
                print_drill_line(f"hole {index}", read_hole(hole))
    for node in model_objects(document):
        for walked in walk(node):
            if walked.integer("Type", -1) == 3000:
                hole = {
                    "at": (walked.number("X"), walked.number("Y"), walked.number("Z")),
                    "axis": (walked.number("DirX"), walked.number("DirY"), walked.number("DirZ")),
                    "radius": walked.number("Radius"),
                    "depth": walked.number("Depth"),
                    "mode": walked.integer("DrillMode", -1),
                    "pattern": None,
                }
                print(f"  drill body {walked.integer('ID')} {walked.text('Name')!r} (import as a line, never as a body)")
                print_drill_line("axis", hole, placement(walked.child("Trans")))


def print_scene(document: Node | None) -> None:
    if document is None:
        return
    print("\n== the model tree")

    def show(node: Node, world, depth: int) -> None:
        typ = node.integer("Type", -1)
        matrix, translation = compose(world, placement(node.child("Trans")))
        what = OBJECT_KINDS.get(typ, "unproven")
        line = f"{'  ' * depth}{typ} {what} #{node.integer('ID')} {node.text('Name')!r}"
        if typ in (4002, 2004):
            thickness = node.number("Thick", node.number("Thickness"))
            line += f" material {node.text('Mat')!r} thickness {thickness:.4f}"
        if typ == 3001:
            line += f" component {node.integer('FastID')}"
        if typ == 3000:
            line += " (a drilling, imported as a line)"
        print(line)
        raw = node.blob("Contour")
        if raw is not None:
            segments, tail = read_contour(raw)
            rings, notes = contour_rings(segments)
            bounds = contour_bounds(segments)
            if bounds is not None:
                print(
                    f"{'  ' * (depth + 1)}contour: {len(segments)} records in {len(rings)} rings, "
                    f"bounds ({bounds[0][0]:.4f}, {bounds[0][1]:.4f})..({bounds[1][0]:.4f}, {bounds[1][1]:.4f}), "
                    f"tail {tail} bytes, world ({translation[0]:.4f}, {translation[1]:.4f}, {translation[2]:.4f})"
                )
            for note in notes:
                print(f"{'  ' * (depth + 1)}{note}")
        for butts in node.children("Butts"):
            for butt in butts.children("Butt"):
                print(
                    f"{'  ' * (depth + 1)}banding segment {butt.integer('Elem')}: {butt.text('Mat')!r} "
                    f"width {butt.number('Width'):.4f} thickness {butt.number('Thick'):.4f} "
                    f"allowance {butt.number('Allowance'):.4f} overhang {butt.number('Overhung'):.4f}"
                )
        for cuts in node.children("Cuts"):
            for cut in cuts.children("Cut"):
                params = cut.child("Params")
                numbers = ""
                if params is not None:
                    numbers = ", ".join(f"{kid.name} {kid.value!r}" for kid in params.kids if kid.typ in (3, 5, 6))
                print(f"{'  ' * (depth + 1)}cut {cut.text('Name')!r} {cut.text('Sign')!r}: {numbers}")
        for groove in node.children("GrooveParams"):
            raw = groove.blob("Contour")
            if raw is not None:
                segments, tail = read_contour(raw)
                print(f"{'  ' * (depth + 1)}cutout contour: {len(segments)} records, tail {tail} bytes")
            raw = groove.blob("Trajectory")
            if raw is not None:
                segments, tail = read_contour(raw)
                print(f"{'  ' * (depth + 1)}cutout trajectory: {len(segments)} records, tail {tail} bytes")
        raw = node.blob("TriData")
        if raw is not None:
            parts, points = read_mesh(raw)
            lo = [min(p[i] for p in points) for i in range(3)]
            hi = [max(p[i] for p in points) for i in range(3)]
            print(
                f"{'  ' * (depth + 1)}mesh: {len(parts)} parts, {sum(p.triangles for p in parts)} triangles, "
                f"bounds ({lo[0]:.3f}, {lo[1]:.3f}, {lo[2]:.3f})..({hi[0]:.3f}, {hi[1]:.3f}, {hi[2]:.3f})"
            )
            for part in parts:
                print(
                    f"{'  ' * (depth + 2)}part {part.material!r}: {part.triangles} triangles, "
                    f"flag {part.flag}, matrix {'identity' if part.identity else 'not identity'}"
                )
        for kids in node.children("Objs"):
            for kid in kids.children("Obj"):
                show(kid, (matrix, translation), depth + 1)

    for node in model_objects(document):
        show(node, IDENTITY, 0)


def main(argv: list[str]) -> int:
    if len(argv) < 2 or argv[1].startswith("--"):
        print(__doc__)
        return 2
    path = argv[1]
    flags = argv[2:]
    try:
        report = build_report(path)
    except Refused as refusal:
        print(f"refused: {refusal}")
        return 1
    except OSError as error:
        print(f"refused: {error}")
        return 1
    if "--json" in flags:
        print(json.dumps(report.summary(), ensure_ascii=False, indent=2))
        return 0
    summary = report.summary()
    header, document = summary["header"], summary["document"]
    print(f"file: {path}")
    print(f"  blocks: " + ", ".join(f"{b['compression']} ({b['names']} names, {', '.join(b['roots'])})" for b in summary["blocks"]))
    print(
        f"  header: version {header['version']}, {header['file_type']}, name {header['name']!r}, "
        f"code {header['code']!r}, furn type {header['furn_type']!r}, order {header['order']!r}, "
        f"thumbnail {header['thumbnail']} B"
    )
    version = document["version"]
    print(
        f"  document: {version[0]}.{version[1]}, {document['furnlist']} components, "
        f"{document['model']} model roots, app {document['app_version']!r}"
    )
    print("  objects: " + ", ".join(f"{kind} {OBJECT_KINDS.get(kind, 'unproven')} × {count}" for kind, count in sorted(report.objects.items())))
    print(
        f"  meshes {report.meshes}, panels {report.panels}, components {report.components}, "
        f"holes {report.holes}, drill bodies {report.drill_bodies}"
    )
    for note in report.notes:
        print(f"  note: {note}")
    if "--tree" in flags:
        print("\n== the field tree")
        for block in report.blocks:
            print(f"-- block {report.blocks.index(block)} compression {block.compression}, names {block.names}")
            for root in block.roots:
                print_tree(root)
    if "--scene" in flags:
        print_scene(report.document)
    if "--mount" in flags:
        print_mount(report.document, report)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
