#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Read a Basis-Mebelshchik .fr3d furniture file and export its geometry.

This is a research reader, not a shipped importer.  It was written against
one file the owner supplied (the .fr3d is not checked in) and the grammar is
written down in ``docs/domain/fr3d-file.md``; the Russian account is
``docs/research/fr3d/IMPORT_FROM_BASIS.ru.md``.  The output is a Wavefront OBJ
in metres and Blender's default Y-up orientation, plus an MTL, standalone
component OBJs and a preview PNG.

Usage:
    python3 fr3d_export.py source.fr3d out_dir
"""

from __future__ import annotations

import json
import math
import os
import struct
import sys
import zlib
from dataclasses import dataclass, field
from typing import Iterable

import numpy as np

MAGIC = b"BZ85"
BLOCK = b"\x01\x00\x00\xff"


# --------------------------------------------------------------------------- #
# The container: names, typed fields, blocks
# --------------------------------------------------------------------------- #


@dataclass
class Node:
    fid: int
    name: str
    typ: int
    value: object = None
    children: list["Node"] = field(default_factory=list)

    def child(self, name: str) -> "Node | None":
        for c in self.children:
            if c.name == name:
                return c
        return None

    def kids(self, name: str) -> list["Node"]:
        return [c for c in self.children if c.name == name]


@dataclass
class Block:
    compression: int
    names: list[str]
    root: list[Node]


def _u32(b: bytes, p: int) -> int:
    return struct.unpack_from("<I", b, p)[0]


def _read_names(body: bytes) -> tuple[list[str], int]:
    count = _u32(body, 0)
    p = 4
    names: list[str] = []
    for _ in range(count):
        n = _u32(body, p)
        p += 4
        names.append(body[p : p + n].decode("utf-8", "replace"))
        p += n
    return names, p


def _read_value(body: bytes, p: int, names: list[str]) -> tuple[Node, int]:
    fid, count, typ = struct.unpack_from("<IIB", body, p)
    p += 9
    name = names[fid] if fid < len(names) else f"#{fid}"
    if typ == 0:
        kids: list[Node] = []
        for _ in range(count):
            kid, p = _read_value(body, p, names)
            kids.append(kid)
        return Node(fid, name, typ, None, kids), p
    if typ == 1:
        return Node(fid, name, typ, False), p
    if typ == 2:
        return Node(fid, name, typ, True), p
    if typ == 3:
        return Node(fid, name, typ, body[p]), p + 1
    if typ == 4:
        return Node(fid, name, typ, struct.unpack_from("<i", body, p)[0]), p + 4
    if typ == 5:
        return Node(fid, name, typ, struct.unpack_from("<d", body, p)[0]), p + 8
    if typ == 6:
        n = _u32(body, p)
        p += 4
        s = body[p : p + 2 * n].decode("utf-16-le", "replace")
        return Node(fid, name, typ, s), p + 2 * n
    if typ == 7:
        n = _u32(body, p)
        p += 4
        return Node(fid, name, typ, body[p : p + n]), p + n
    if typ == 8:
        return Node(fid, name, typ, None), p
    if typ == 9:
        return Node(fid, name, typ, struct.unpack_from("<q", body, p)[0]), p + 8
    raise ValueError(f"unknown type {typ:#x} at {p - 9:#x}")


def _read_body(body: bytes) -> Block:
    names, p = _read_names(body)
    root: list[Node] = []
    while p < len(body):
        node, p = _read_value(body, p, names)
        root.append(node)
    if p != len(body):
        raise ValueError(f"trailing bytes: {p:#x} of {len(body):#x}")
    return Block(0, names, root)


def read_fr3d(path: str) -> list[Block]:
    d = open(path, "rb").read()
    if not d.startswith(MAGIC):
        raise ValueError("not a BZ85 file")
    blocks: list[Block] = []
    p = 4
    while p < len(d):
        if d[p : p + 4] != BLOCK:
            raise ValueError(f"block marker missing at {p:#x}")
        comp = d[p + 4]
        start = p + 5
        if comp == 0:
            nxt = d.find(BLOCK, start)
            if nxt < 0:
                nxt = len(d)
            body = d[start:nxt]
            p = nxt
        elif comp == 1:
            body = zlib.decompress(d[start:])
            p = len(d)
        else:
            raise ValueError(f"unknown compression {comp} at {p:#x}")
        block = _read_body(body)
        block.compression = comp
        blocks.append(block)
    return blocks


# --------------------------------------------------------------------------- #
# Small helpers over the document tree
# --------------------------------------------------------------------------- #


def text(node: Node | None, name: str, default: str = "") -> str:
    c = node.child(name) if node else None
    return str(c.value) if c and isinstance(c.value, str) else default


def number(node: Node | None, name: str, default: float = 0.0) -> float:
    c = node.child(name) if node else None
    if c is None:
        return default
    try:
        return float(c.value)  # type: ignore[arg-type]
    except (TypeError, ValueError):
        return default


def integer(node: Node | None, name: str, default: int = 0) -> int:
    c = node.child(name) if node else None
    if c is None:
        return default
    try:
        return int(c.value)  # type: ignore[arg-type]
    except (TypeError, ValueError):
        return default


def blob(node: Node | None, name: str) -> bytes | None:
    c = node.child(name) if node else None
    if c is None or not isinstance(c.value, (bytes, bytearray)):
        return None
    return bytes(c.value)


# --------------------------------------------------------------------------- #
# TriData: the triangle mesh of one component
# --------------------------------------------------------------------------- #


@dataclass
class Trimesh:
    material: str
    matrix: np.ndarray
    verts: np.ndarray  # (3n, 3)
    norms: np.ndarray  # (3n, 3)


def decode_tridata(raw: bytes) -> Trimesh:
    version, name_len = struct.unpack_from("<II", raw, 0)
    if version != 1:
        raise ValueError(f"TriData version {version}")
    material = raw[8 : 8 + 2 * name_len].decode("utf-16-le", "replace")
    p = 8 + 2 * name_len
    matrix = np.array(struct.unpack_from("<16d", raw, p), dtype=float).reshape(4, 4)
    p += 128
    flag = raw[p]
    p += 1
    count = _u32(raw, p)
    p += 4
    if p + count * 112 != len(raw):
        raise ValueError(f"TriData size mismatch: {p + count * 112:#x} != {len(raw):#x}")
    verts = np.empty((count * 3, 3), dtype=float)
    norms = np.empty((count * 3, 3), dtype=float)
    for i in range(count):
        f = struct.unpack_from("<28f", raw, p + i * 112)
        verts[i * 3 : i * 3 + 3] = np.array(f[0:9], dtype=float).reshape(3, 3)
        norms[i * 3 : i * 3 + 3] = np.array(f[9:18], dtype=float).reshape(3, 3)
    return Trimesh(material, matrix, verts, norms)


# --------------------------------------------------------------------------- #
# Contour: a closed 2-D outline, stored as line segments
# --------------------------------------------------------------------------- #


@dataclass
class Segment:
    typ: int
    a: np.ndarray
    b: np.ndarray


def decode_contour(raw: bytes) -> list[Segment] | None:
    """The 33-byte point form: u8 type + four f64 (x1, y1, x2, y2)."""
    if len(raw) < 4:
        return None
    n = _u32(raw, 0)
    if n > 100_000:
        return None
    if 4 + n * 33 + n * 4 != len(raw):
        return None
    segs: list[Segment] = []
    for i in range(n):
        o = 4 + i * 33
        typ = raw[o]
        x1, y1, x2, y2 = struct.unpack_from("<4d", raw, o + 1)
        segs.append(Segment(typ, np.array([x1, y1]), np.array([x2, y2])))
    return segs


def stitch(segs: list[Segment], tol: float = 0.02) -> list[list[np.ndarray]]:
    """Join segments into loops by their end points."""
    items = [(s.a.copy(), s.b.copy()) for s in segs if np.linalg.norm(s.a - s.b) > 1e-9]
    loops: list[list[np.ndarray]] = []
    while items:
        a, b = items.pop(0)
        loop = [a, b]
        while items:
            end = loop[-1]
            found = False
            for i, (c, d) in enumerate(items):
                if np.linalg.norm(end - c) <= tol:
                    loop.append(d)
                    items.pop(i)
                    found = True
                    break
                if np.linalg.norm(end - d) <= tol:
                    loop.append(c)
                    items.pop(i)
                    found = True
                    break
            if not found:
                break
        if len(loop) > 2 and np.linalg.norm(loop[-1] - loop[0]) <= tol:
            loop.pop()
        loops.append(loop)
    return loops


def signed_area(poly: list[np.ndarray]) -> float:
    s = 0.0
    for i in range(len(poly)):
        a = poly[i]
        b = poly[(i + 1) % len(poly)]
        s += a[0] * b[1] - b[0] * a[1]
    return 0.5 * s


def point_in_tri(p: np.ndarray, a: np.ndarray, b: np.ndarray, c: np.ndarray) -> bool:
    def cross(u: np.ndarray, v: np.ndarray, w: np.ndarray) -> float:
        return (v[0] - u[0]) * (w[1] - u[1]) - (v[1] - u[1]) * (w[0] - u[0])

    d1 = cross(a, b, p)
    d2 = cross(b, c, p)
    d3 = cross(c, a, p)
    return (d1 >= 0 and d2 >= 0 and d3 >= 0) or (d1 <= 0 and d2 <= 0 and d3 <= 0)


def ear_clip(poly: list[np.ndarray]) -> list[tuple[int, int, int]]:
    if len(poly) < 3:
        return []
    pts = list(poly)
    if signed_area(pts) < 0:
        pts.reverse()
    idx = list(range(len(pts)))
    tris: list[tuple[int, int, int]] = []
    guard = 0
    while len(idx) > 3 and guard < 100_000:
        guard += 1
        ear = False
        for k in range(len(idx)):
            i0 = idx[k - 1]
            i1 = idx[k]
            i2 = idx[(k + 1) % len(idx)]
            a, b, c = pts[i0], pts[i1], pts[i2]
            cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
            if cross <= 1e-9:
                continue
            inside = False
            for j in idx:
                if j in (i0, i1, i2):
                    continue
                if point_in_tri(pts[j], a, b, c):
                    inside = True
                    break
            if inside:
                continue
            tris.append((i0, i1, i2))
            idx.pop(k)
            ear = True
            break
        if not ear:
            # A degenerate or self-touching outline: fall back to a fan.
            tris.extend((idx[0], idx[k], idx[k + 1]) for k in range(1, len(idx) - 1))
            return tris
    if len(idx) == 3:
        tris.append((idx[0], idx[1], idx[2]))
    return tris


# --------------------------------------------------------------------------- #
# Transforms
# --------------------------------------------------------------------------- #


def quat_matrix(x: float, y: float, z: float, w: float) -> np.ndarray:
    n = math.sqrt(x * x + y * y + z * z + w * w)
    if n <= 1e-12:
        return np.eye(3)
    x, y, z, w = x / n, y / n, z / n, w / n
    return np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ]
    )


def local_transform(node: Node | None) -> tuple[np.ndarray, np.ndarray]:
    tr = node.child("Trans") if node else None
    if tr is None:
        return np.eye(3), np.zeros(3)
    t = np.array([number(tr, "X"), number(tr, "Y"), number(tr, "Z")])
    r = quat_matrix(number(tr, "Rx"), number(tr, "Ry"), number(tr, "Rz"), number(tr, "Rw"))
    return r, t


def compose(
    parent: tuple[np.ndarray, np.ndarray], local: tuple[np.ndarray, np.ndarray]
) -> tuple[np.ndarray, np.ndarray]:
    pr, pt = parent
    lr, lt = local
    return pr @ lr, pr @ lt + pt


# Blender's default OBJ orientation is Y-up, forward -Z; the document is Z-up.
def to_blender(p: np.ndarray) -> np.ndarray:
    return np.array([p[0] / 1000.0, p[2] / 1000.0, -p[1] / 1000.0])


def normal_to_blender(n: np.ndarray) -> np.ndarray:
    v = np.array([n[0], n[2], -n[1]], dtype=float)
    ln = np.linalg.norm(v)
    return v / ln if ln > 1e-12 else np.array([0.0, 0.0, 1.0])


def apply(R: np.ndarray, t: np.ndarray, p: np.ndarray) -> np.ndarray:
    return R @ p + t


# --------------------------------------------------------------------------- #
# OBJ writer
# --------------------------------------------------------------------------- #


class Obj:
    def __init__(self) -> None:
        self.v: list[np.ndarray] = []
        self.n: list[np.ndarray] = []
        self.faces: list[tuple[int, int, int]] = []
        self.lines: list[tuple[int, int]] = []
        self.points: list[int] = []
        self.groups: list[dict] = []
        self._g: dict | None = None

    def group(self, name: str, material: str) -> None:
        # A CR in a component name would end the OBJ line; collapse whitespace.
        name = " ".join(str(name).split()) or "object"
        self._g = {
            "name": name,
            "material": material,
            "f0": len(self.faces),
            "l0": len(self.lines),
            "p0": len(self.points),
        }
        self.groups.append(self._g)

    def tri(self, p0: np.ndarray, p1: np.ndarray, p2: np.ndarray, n: np.ndarray) -> None:
        b = len(self.v)
        for p in (p0, p1, p2):
            self.v.append(p)
            self.n.append(n)
        self.faces.append((b, b + 1, b + 2))

    def line(self, p0: np.ndarray, p1: np.ndarray) -> None:
        b = len(self.v)
        self.v.append(p0)
        self.v.append(p1)
        self.n.append(np.array([0.0, 0.0, 1.0]))
        self.n.append(np.array([0.0, 0.0, 1.0]))
        self.lines.append((b, b + 1))

    def point(self, p: np.ndarray) -> None:
        self.v.append(p)
        self.n.append(np.array([0.0, 0.0, 1.0]))
        self.points.append(len(self.v) - 1)

    def write(self, obj_path: str, mtl_name: str) -> None:
        with open(obj_path, "w", encoding="utf-8") as f:
            f.write("# Basis-Mebelshchik .fr3d, exported by fr3d_export.py\n")
            f.write(f"mtllib {mtl_name}\n")
            f.write("# units: metres; orientation: Blender default (Y up, -Z forward)\n")
            f.write(f"# vertices: {len(self.v)}, triangles: {len(self.faces)}, lines: {len(self.lines)}\n")
            for p in self.v:
                f.write(f"v {p[0]:.6f} {p[1]:.6f} {p[2]:.6f}\n")
            for n in self.n:
                f.write(f"vn {n[0]:.6f} {n[1]:.6f} {n[2]:.6f}\n")
            for gi, g in enumerate(self.groups):
                f.write(f"o {g['name']}\n")
                f.write(f"usemtl {g['material']}\n")
                f0 = g["f0"]
                f1 = self.groups[gi + 1]["f0"] if gi + 1 < len(self.groups) else len(self.faces)
                for a, b, c in self.faces[f0:f1]:
                    f.write(f"f {a + 1}//{a + 1} {b + 1}//{b + 1} {c + 1}//{c + 1}\n")
                l0 = g["l0"]
                l1 = self.groups[gi + 1]["l0"] if gi + 1 < len(self.groups) else len(self.lines)
                for a, b in self.lines[l0:l1]:
                    f.write(f"l {a + 1} {b + 1}\n")
                p0 = g["p0"]
                p1 = self.groups[gi + 1]["p0"] if gi + 1 < len(self.groups) else len(self.points)
                for a in self.points[p0:p1]:
                    f.write(f"p {a + 1}\n")


    def write_zup(self, obj_path: str, mtl_name: str) -> None:
        """The same scene in the document's own frame: Z up, millimetres."""
        with open(obj_path, "w", encoding="utf-8") as f:
            f.write("# Basis-Mebelshchik .fr3d, exported by fr3d_export.py\n")
            f.write(f"mtllib {mtl_name}\n")
            f.write("# units: millimetres; orientation: Z up (the document's own frame)\n")
            f.write(f"# vertices: {len(self.v)}, triangles: {len(self.faces)}, lines: {len(self.lines)}\n")
            for p in self.v:
                f.write(f"v {p[0] * 1000.0:.6f} {-p[2] * 1000.0:.6f} {p[1] * 1000.0:.6f}\n")
            for n in self.n:
                v = np.array([n[0], -n[2], n[1]], dtype=float)
                ln = np.linalg.norm(v)
                if ln > 1e-12:
                    v = v / ln
                f.write(f"vn {v[0]:.6f} {v[1]:.6f} {v[2]:.6f}\n")
            for gi, g in enumerate(self.groups):
                f.write(f"o {g['name']}\n")
                f.write(f"usemtl {g['material']}\n")
                f0 = g["f0"]
                f1 = self.groups[gi + 1]["f0"] if gi + 1 < len(self.groups) else len(self.faces)
                for a, b, c in self.faces[f0:f1]:
                    f.write(f"f {a + 1}//{a + 1} {b + 1}//{b + 1} {c + 1}//{c + 1}\n")
                l0 = g["l0"]
                l1 = self.groups[gi + 1]["l0"] if gi + 1 < len(self.groups) else len(self.lines)
                for a, b in self.lines[l0:l1]:
                    f.write(f"l {a + 1} {b + 1}\n")
                p0 = g["p0"]
                p1 = self.groups[gi + 1]["p0"] if gi + 1 < len(self.groups) else len(self.points)
                for a in self.points[p0:p1]:
                    f.write(f"p {a + 1}\n")


def write_mtl(path: str) -> None:
    materials = {
        "Steel": (0.56, 0.58, 0.62),
        "Plastic": (0.91, 0.91, 0.88),
        "Rail": (0.72, 0.58, 0.39),
        "Cutout": (0.85, 0.18, 0.14),
        "Drill": (1.00, 0.55, 0.10),
        "Notch": (1.00, 0.35, 0.05),
        "Default": (0.70, 0.70, 0.70),
    }
    with open(path, "w", encoding="utf-8") as f:
        f.write("# materials exported from source.fr3d\n")
        for name, (r, g, b) in materials.items():
            f.write(f"newmtl {name}\n")
            f.write(f"Ka {r * 0.25:.3f} {g * 0.25:.3f} {b * 0.25:.3f}\n")
            f.write(f"Kd {r:.3f} {g:.3f} {b:.3f}\n")
            f.write("Ks 0.25 0.25 0.25\n")
            f.write("Ns 40\n")
            f.write("d 1.0\n")
            f.write("illum 2\n\n")


# --------------------------------------------------------------------------- #
# Scene building
# --------------------------------------------------------------------------- #


def mesh_material(name: str) -> str:
    low = name.lower()
    if "стал" in low or "steel" in low or "met" in low:
        return "Steel"
    if "пласт" in low or "plast" in low:
        return "Plastic"
    return "Default"


def add_trimesh(
    obj: Obj,
    name: str,
    mesh: Trimesh,
    R: np.ndarray,
    t: np.ndarray,
    material: str | None = None,
) -> int:
    material = material or mesh_material(mesh.material)
    obj.group(name, material)
    # The TriData matrix is a component-local correction (identity in this file).
    M = mesh.matrix
    count = 0
    for i in range(0, len(mesh.verts), 3):
        ps = []
        ns = []
        for k in range(3):
            v = mesh.verts[i + k]
            v4 = np.array([v[0], v[1], v[2], 1.0])
            v = (M @ v4)[:3]
            ps.append(to_blender(apply(R, t, v)))
            ns.append(normal_to_blender(R @ mesh.norms[i + k]))
        obj.tri(ps[0], ps[1], ps[2], ns[0])
        count += 1
    return count


def add_extrusion(
    obj: Obj,
    name: str,
    material: str,
    loop: list[np.ndarray],
    thickness: float,
    R: np.ndarray,
    t: np.ndarray,
    close: bool = True,
) -> int:
    if len(loop) < 3:
        return 0
    pts = list(loop)
    if close and np.linalg.norm(pts[-1] - pts[0]) <= 1e-6:
        pts.pop()
    if len(pts) < 3:
        return 0
    if signed_area(pts) < 0:
        pts.reverse()
    tris = ear_clip(pts)
    obj.group(name, material)
    count = 0

    def wp(x: float, y: float, z: float) -> np.ndarray:
        return to_blender(apply(R, t, np.array([x, y, z])))

    def wn(n: np.ndarray) -> np.ndarray:
        return normal_to_blender(R @ n)

    # bottom
    for a, b, c in tris:
        obj.tri(wp(pts[a][0], pts[a][1], 0), wp(pts[b][0], pts[b][1], 0), wp(pts[c][0], pts[c][1], 0), wn(np.array([0.0, 0.0, -1.0])))
        count += 1
    # top
    for a, b, c in tris:
        obj.tri(wp(pts[a][0], pts[a][1], thickness), wp(pts[c][0], pts[c][1], thickness), wp(pts[b][0], pts[b][1], thickness), wn(np.array([0.0, 0.0, 1.0])))
        count += 1
    # sides
    for i in range(len(pts)):
        a = pts[i]
        b = pts[(i + 1) % len(pts)]
        n = np.array([b[1] - a[1], -(b[0] - a[0]), 0.0])
        ln = np.linalg.norm(n)
        if ln > 1e-12:
            n = n / ln
        a0 = wp(a[0], a[1], 0)
        b0 = wp(b[0], b[1], 0)
        a1 = wp(a[0], a[1], thickness)
        b1 = wp(b[0], b[1], thickness)
        obj.tri(a0, b0, b1, wn(n))
        obj.tri(a0, b1, a1, wn(n))
        count += 2
    return count


def add_cylinder(
    obj: Obj,
    name: str,
    material: str,
    center: np.ndarray,
    direction: np.ndarray,
    radius: float,
    depth: float,
    R: np.ndarray,
    t: np.ndarray,
    sides: int = 12,
) -> int:
    d = np.array(direction, dtype=float)
    ln = np.linalg.norm(d)
    if ln < 1e-12:
        return 0
    d = d / ln
    up = np.array([0.0, 0.0, 1.0]) if abs(d[2]) < 0.9 else np.array([0.0, 1.0, 0.0])
    u = np.cross(up, d)
    u = u / np.linalg.norm(u)
    v = np.cross(d, u)
    p0 = center
    p1 = center + d * depth
    obj.group(name, material)
    circ0 = [p0 + radius * (math.cos(2 * math.pi * k / sides) * u + math.sin(2 * math.pi * k / sides) * v) for k in range(sides)]
    circ1 = [p1 + radius * (math.cos(2 * math.pi * k / sides) * u + math.sin(2 * math.pi * k / sides) * v) for k in range(sides)]
    count = 0

    def wp(p: np.ndarray) -> np.ndarray:
        return to_blender(apply(R, t, p))

    for k in range(sides):
        a = circ0[k]
        b = circ0[(k + 1) % sides]
        c = circ1[(k + 1) % sides]
        e = circ1[k]
        n = (a + b) / 2 - p0
        n = n - np.dot(n, d) * d
        ln = np.linalg.norm(n)
        if ln > 1e-12:
            n = n / ln
        obj.tri(wp(a), wp(b), wp(c), normal_to_blender(R @ n))
        obj.tri(wp(a), wp(c), wp(e), normal_to_blender(R @ n))
        count += 2
    # caps
    for k in range(1, sides - 1):
        obj.tri(wp(circ0[0]), wp(circ0[k + 1]), wp(circ0[k]), normal_to_blender(R @ (-d)))
        obj.tri(wp(circ1[0]), wp(circ1[k]), wp(circ1[k + 1]), normal_to_blender(R @ d))
        count += 2
    return count


# --------------------------------------------------------------------------- #
# Protechki: a fallback point cloud
# --------------------------------------------------------------------------- #


def protechki_points(raw: bytes) -> list[np.ndarray]:
    """The 54-segment contour uses a variant we did not fully decode.

    The blob is full of clean f64 pairs separated by occasional type bytes; this
    keeps the pairs that are plainly in the part's range, so the owner can at
    least see where the notches sit.  It is *not* a claimed reconstruction.
    """
    out: list[np.ndarray] = []
    for off in range(4, len(raw) - 8):
        v = struct.unpack_from("<d", raw, off)[0]
        if v != v or abs(v) > 200:
            continue
        # Pair with the next clean value within the next 24 bytes.
        for off2 in range(off + 8, min(off + 24, len(raw) - 8)):
            w = struct.unpack_from("<d", raw, off2)[0]
            if w == w and abs(w) <= 200 and abs(w) > 1e-9:
                # Keep only pairs from the regular run of points: both values
                # should be a small fraction and the offsets should not be tiny.
                if off >= 30 and off2 > off + 1:
                    out.append(np.array([v, w]))
                break
    # Deduplicate very close points.
    clean: list[np.ndarray] = []
    for p in out:
        if all(np.linalg.norm(p - q) > 0.01 for q in clean):
            clean.append(p)
    return clean


# --------------------------------------------------------------------------- #
# A human-readable tree, for the report
# --------------------------------------------------------------------------- #


def write_tree(blocks: list[Block], path: str) -> None:
    def val(n: Node) -> str:
        if n.typ == 0:
            return ""
        if n.typ == 6:
            s = str(n.value).replace("\r", "\\r").replace("\n", "\\n")
            return repr(s[:120] + ("..." if len(s) > 120 else ""))
        if n.typ == 7:
            b = bytes(n.value)  # type: ignore[arg-type]
            return f"blob {len(b)} B  {b[:16].hex()}"
        if n.typ == 1:
            return "false"
        if n.typ == 2:
            return "true"
        if n.typ == 8:
            return "empty"
        return repr(n.value)

    def one(n: Node, out: list[str], ind: int) -> None:
        pad = "  " * ind
        if n.typ == 0:
            out.append(f"{pad}{n.name} [{len(n.children)}]")
            for c in n.children:
                one(c, out, ind + 1)
        else:
            out.append(f"{pad}{n.name} = {val(n)} (type {n.typ:#04x})")

    with open(path, "w", encoding="utf-8") as f:
        for bi, b in enumerate(blocks):
            f.write(f"block {bi}: compression={b.compression}, names={len(b.names)}\n")
            out: list[str] = []
            for n in b.root:
                one(n, out, 1)
            f.write("\n".join(out))
            f.write("\n\n")


# --------------------------------------------------------------------------- #
# The reader proper
# --------------------------------------------------------------------------- #


def build(input_path: str, out_dir: str) -> None:
    blocks = read_fr3d(input_path)
    print(f"blocks: {len(blocks)}")
    for i, b in enumerate(blocks):
        print(f"  block {i}: compression={b.compression} names={len(b.names)} root_fields={len(b.root)}")

    # The file: block 0 is a Header; block 1 is the Furniture document.
    header = blocks[0].root[0] if blocks[0].root else None
    article = header.child("Article") if header else None
    thumb = blob(header, "Thumbnail")
    print(f"article: {text(article, 'Name')!r}, id={integer(article, 'ID')}, type={text(article, 'FurnType')!r}")

    doc = blocks[1].root[0] if len(blocks) > 1 and blocks[1].root else None
    if doc is None or doc.name != "Document":
        raise ValueError("the second block is not a Document")

    # Components
    components: dict[int, Node] = {}
    furn = doc.child("FurnList")
    if furn:
        for c in furn.children:
            fast = integer(c, "FastID")
            if fast:
                components[fast] = c
                tri = blob(c, "TriData")
                if tri:
                    m = decode_tridata(tri)
                    print(f"  component {text(c, 'Name')!r}: FastID={fast}, {len(m.verts)//3} tris, material={m.material.splitlines()[0]!r}")

    # model
    model = doc.child("Model")
    if model is None:
        raise ValueError("no Model")

    obj = Obj()
    stats = {"objects": 0, "meshes": 0, "tris": 0, "rails": 0, "cutouts": 0, "drills": 0, "notches": 0}
    exported: list[dict] = []
    skipped: list[dict] = []

    def walk(node: Node, parent: tuple[np.ndarray, np.ndarray], path: str) -> None:
        R, t = compose(parent, local_transform(node))
        typ = integer(node, "Type")
        name = text(node, "Name") or f"Obj_{integer(node, 'ID')}"
        oid = integer(node, "ID")
        label = f"{name} [{oid}]"
        fast = integer(node, "FastID")
        kids = node.child("Objs")
        contour = blob(node, "Contour")
        mat_name = text(node, "Mat")
        thickness = number(node, "Thickness")
        holes = node.child("Holes")

        # A component instance: its mesh and its drill pattern.
        if fast and fast in components:
            comp = components[fast]
            tri = blob(comp, "TriData")
            if tri:
                mesh = decode_tridata(tri)
                n = add_trimesh(obj, f"{label} / {mesh.material.splitlines()[0]}", mesh, R, t)
                stats["meshes"] += 1
                stats["tris"] += n
                exported.append({"name": label, "kind": "mesh", "triangles": n, "material": mesh.material.splitlines()[0]})
            choles = comp.child("Holes")
            if choles:
                for hole in choles.kids("Hole"):
                    center = np.array([number(hole, "X"), number(hole, "Y"), number(hole, "Z")])
                    direction = np.array([number(hole, "DirX"), number(hole, "DirY"), number(hole, "DirZ")])
                    radius = number(hole, "Radius", 1.5)
                    depth = number(hole, "Depth", 1.0)
                    add_cylinder(obj, f"{label} / drill", "Drill", center, direction, radius, depth, R, t)
                    stats["drills"] += 1

        # A panel/profile (the rail): a closed outline extruded by Thickness.
        if contour and thickness > 0:
            segs = decode_contour(contour)
            if segs:
                for li, loop in enumerate(stitch(segs)):
                    if len(loop) >= 3:
                        add_extrusion(obj, f"{label} / profile {li + 1}", "Rail", loop, thickness, R, t)
                        stats["rails"] += 1
                        exported.append({"name": f"{label} / profile {li + 1}", "kind": "profile", "thickness": thickness})
        elif contour:
            # A contour with no thickness: draw the 33-byte form as lines.  The
            # 54-segment notch list of this file uses a variant we did not fully
            # decode, so it is counted as skipped rather than guessed at.
            segs = decode_contour(contour)
            if segs:
                for li, loop in enumerate(stitch(segs)):
                    if len(loop) >= 2:
                        obj.group(f"{label} / contour {li + 1}", "Notch")
                        for k in range(len(loop)):
                            a = to_blender(apply(R, t, np.array([loop[k][0], loop[k][1], 0.0])))
                            if k + 1 < len(loop):
                                b = to_blender(apply(R, t, np.array([loop[k + 1][0], loop[k + 1][1], 0.0])))
                            else:
                                b = to_blender(apply(R, t, np.array([loop[0][0], loop[0][1], 0.0])))
                            obj.line(a, b)
                        stats["notches"] += len(loop)
                        exported.append({"name": f"{label} / contour {li + 1}", "kind": "lines", "count": len(loop)})
            else:
                skipped.append({"name": label, "kind": "contour", "bytes": len(contour), "reason": "54-segment contour variant not fully decoded"})

        # A cutout: a closed 2D outline with no thickness; draw a thin red plate.
        if typ == 4006 and not contour:
            gp = node.child("GrooveParams")
            c2 = blob(gp, "Contour") if gp else None
            if c2:
                segs = decode_contour(c2)
                if segs:
                    for loop in stitch(segs):
                        if len(loop) >= 3:
                            add_extrusion(obj, f"{label} / cutout", "Cutout", loop, 1.0, R, t)
                            stats["cutouts"] += 1
                            exported.append({"name": f"{label} / cutout", "kind": "cutout"})
        elif typ == 4006 and contour:
            # Some cutouts keep the contour directly; same treatment.
            segs = decode_contour(contour)
            if segs:
                for loop in stitch(segs):
                    if len(loop) >= 3:
                        add_extrusion(obj, f"{label} / cutout", "Cutout", loop, 1.0, R, t)
                        stats["cutouts"] += 1
                        exported.append({"name": f"{label} / cutout", "kind": "cutout"})

        # Children.
        if kids:
            for k in kids.kids("Obj"):
                walk(k, (R, t), path + "/" + name)

    # Model root: its children are the top-level objects.
    for node in model.kids("Obj"):
        walk(node, (np.eye(3), np.zeros(3)), "Model")

    stats["objects"] = len(obj.groups)
    print(f"exported: {stats}")

    os.makedirs(out_dir, exist_ok=True)
    obj_path = os.path.join(out_dir, "full_assembly.obj")
    mtl_path = os.path.join(out_dir, "full_assembly.mtl")
    obj.write(obj_path, "full_assembly.mtl")
    obj.write_zup(os.path.join(out_dir, "full_assembly_zup_mm.obj"), "full_assembly.mtl")
    write_mtl(mtl_path)

    # Thumbnail
    if thumb:
        with open(os.path.join(out_dir, "thumbnail.png"), "wb") as f:
            f.write(thumb)

    # A component per OBJ, so one can inspect a hinge alone.
    comp_dir = os.path.join(out_dir, "components")
    os.makedirs(comp_dir, exist_ok=True)
    for fast, comp in components.items():
        tri = blob(comp, "TriData")
        if not tri:
            continue
        mesh = decode_tridata(tri)
        o = Obj()
        add_trimesh(o, text(comp, "Name") or f"component_{fast}", mesh, np.eye(3), np.zeros(3))
        safe = "".join(ch if ch.isalnum() or ch in "-_." else "_" for ch in (text(comp, "Name") or f"component_{fast}"))[:60]
        o.write(os.path.join(comp_dir, f"{fast}_{safe}.obj"), "../full_assembly.mtl")

    # A small JSON summary for the report.
    summary = {
        "source": os.path.basename(input_path),
        "blocks": [{"compression": b.compression, "names": len(b.names)} for b in blocks],
        "article": {"name": text(article, "Name"), "id": integer(article, "ID"), "furn_type": text(article, "FurnType")},
        "components": [
            {"fast_id": fast, "name": text(comp, "Name"), "has_mesh": bool(blob(comp, "TriData"))}
            for fast, comp in components.items()
        ],
        "stats": stats,
        "objects": exported,
        "skipped": skipped,
    }
    with open(os.path.join(out_dir, "summary.json"), "w", encoding="utf-8") as f:
        json.dump(summary, f, ensure_ascii=False, indent=2)
    write_tree(blocks, os.path.join(out_dir, "tree.txt"))

    print(f"wrote {obj_path}")
    print(f"wrote {mtl_path}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        print(__doc__)
        raise SystemExit(2)
    build(sys.argv[1], sys.argv[2])
