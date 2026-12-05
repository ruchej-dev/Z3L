#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""K3-Mebel 7.6 -> Blender: geometry + real scene hierarchy + parametric panels.

Usage (inside Blender):
  blender -b -P k3_import_blender.py -- --file 214.k3 --out 214_import.blend

Panels (type-14 panel containers) are built as parametric boxes, not as
imported triangle meshes.  All other bodies are built from the K3 polygons.
The type-7/14 scene nodes are represented by parent Empties, so the Blender
Outliner follows the K3 scene tree.
"""
from __future__ import annotations

import argparse
import math
import os
import sys

import bpy
from mathutils import Matrix, Vector

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    sys.path.insert(0, HERE)
for _p in (os.environ.get("K3_SHAPELY_PATH"),):
    if _p and _p not in sys.path:
        sys.path.insert(0, _p)

import k3_core


# Known K3 hinge block IDs in the observed "Накладная.k3" dialect.
HINGE_NAMES = {
    0: "Чашка",
    1: "Крестовина",
    2: "Тело",
    3: "Винт",
    4: "Деталь_46",
    5: "Планка",
    6: "Корпус",
}

# Panel role is a *label*, not geometry.  These dimensions are observed in
# 214.k3; the actual geometry always comes from the type-14 block.
PANEL_DIMS = {
    (717.0, 297.0, 16.0): "Дверь",
    (703.0, 283.0, 3.0): "Задняя_стенка",
    (264.0, 270.0, 16.0): "Полка",
    (720.0, 298.0, 16.0): "Стойка",
    (268.0, 298.0, 16.0): "Дно_Крышка",
}


def clear_scene():
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    for coll in list(bpy.data.collections):
        try:
            bpy.data.collections.remove(coll)
        except Exception:
            pass
    for block in (bpy.data.meshes, bpy.data.curves, bpy.data.materials,
                  bpy.data.cameras, bpy.data.lights):
        for b in list(block):
            if b.users == 0:
                try:
                    block.remove(b)
                except Exception:
                    pass


def material(name, rgb, metallic=0.0, rough=0.55):
    m = bpy.data.materials.get(name)
    if m:
        return m
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    m.diffuse_color = (*rgb, 1.0)
    bsdf = m.node_tree.nodes.get("Principled BSDF")
    if bsdf:
        bsdf.inputs["Base Color"].default_value = m.diffuse_color
        bsdf.inputs["Metallic"].default_value = metallic
        bsdf.inputs["Roughness"].default_value = rough
    return m


def matrix_world(mm):
    """K3 row-major world matrix in mm -> Blender matrix in metres."""
    m = Matrix((tuple(mm[0]), tuple(mm[1]), tuple(mm[2]), tuple(mm[3])))
    m.translation = m.translation * 0.001
    return m


def determinant(matrix_mm):
    a = matrix_mm
    return (a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
            - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
            + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]))


def collection(parent, name):
    c = bpy.data.collections.new(name)
    parent.children.link(c)
    return c


def set_world_parent(ob, parent):
    if parent is not None:
        ob.parent = parent
        ob.matrix_parent_inverse = parent.matrix_world.inverted()


def make_box_object(name, bbox_mm, matrix_mm, mat, coll, parent, props=None):
    x0, y0, z0, x1, y1, z1 = bbox_mm
    vertices = [(x0, y0, z0), (x1, y0, z0), (x1, y1, z0), (x0, y1, z0),
                (x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)]
    faces = [(0, 3, 2, 1), (4, 5, 6, 7), (0, 1, 5, 4),
             (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7)]
    if determinant(matrix_mm) < 0:
        faces = [tuple(reversed(f)) for f in faces]
    me = bpy.data.meshes.new(name)
    me.from_pydata([tuple(x * 0.001 for x in p) for p in vertices], [], faces)
    me.update()
    me.materials.append(mat)
    ob = bpy.data.objects.new(name, me)
    coll.objects.link(ob)
    set_world_parent(ob, parent)
    ob.matrix_world = matrix_world(matrix_mm)
    ob["k3_parametric"] = True
    ob["k3_dims_mm"] = (x1 - x0, y1 - y0, z1 - z0)
    ob["k3_bbox_local_mm"] = bbox_mm
    if props:
        for k, v in props.items():
            ob[k] = v
    return ob


def make_mesh_object(name, vertices_mm, faces, matrix_mm, mat, coll, parent, props=None):
    if determinant(matrix_mm) < 0:
        faces = [tuple(reversed(f)) for f in faces]
    me = bpy.data.meshes.new(name)
    me.from_pydata([tuple(x * 0.001 for x in p) for p in vertices_mm], [], faces)
    me.update()
    if mat:
        me.materials.append(mat)
    ob = bpy.data.objects.new(name, me)
    coll.objects.link(ob)
    set_world_parent(ob, parent)
    ob.matrix_world = matrix_world(matrix_mm)
    if props:
        for k, v in props.items():
            ob[k] = v
    return ob


def panel_body_set(tree):
    """All body indices directly contained by type-14 panel containers."""
    out = set()
    if not tree:
        return out

    def visit(n):
        if n.get("type") == 14:
            for ch in n.get("children", []):
                if ch.get("kind") == "geometry_instance":
                    out.add(ch["body"])
        for ch in n.get("children", []):
            visit(ch)

    for root in tree["nodes"]:
        visit(root)
    return out


def panel_dims(n, bodies):
    """Union of direct type-6 body AABBs inside a panel container."""
    boxes = []
    for ch in n.get("children", []):
        if ch.get("kind") == "geometry_instance":
            boxes.append(bodies[ch["body"]]["bbox"])
    if not boxes:
        return None
    mn = [min(b[i] for b in boxes) for i in range(3)]
    mx = [max(b[i + 3] for b in boxes) for i in range(3)]
    return tuple(mx[i] - mn[i] for i in range(3)), (mn[0], mn[1], mn[2], mx[0], mx[1], mx[2])


def rounded_dims(d):
    return tuple(round(float(x), 1) for x in d)


def panel_label(dims):
    if not dims:
        return None
    return PANEL_DIMS.get(rounded_dims(dims))


def semantic_panels(path):
    """Read the K3 attribute layer for panel names/dimensions/edges.

    Returns rows from parse214 when the file exposes the observed 214/7.6
    panel attribute grammar.  Geometry is still taken from the scene tree.
    """
    try:
        import parse214
        d, h, sec, cs, data = parse214.load(path)
        names = [v for t, v in data.get("ElemName", []) if t == "str"]
        X = parse214.floats(data.get("XUnit", []))
        Y = parse214.floats(data.get("YUnit", []))
        Z = parse214.floats(data.get("ZUnit", []))
        parts = parse214.build_parts(names, X, Y, Z)
        params = data.get("ProtoParams", [])
        rec111 = parse214.get_recipe(params, "111101")
        rec110 = parse214.get_recipe(params, "110101")
        L = parse214.layout(parts, rec111, rec110)
        groups = parse214.panel_groups(parts)
        role_of = {}
        for g in groups:
            nm = (g["parent"] or {}).get("name", "")
            if nm == "Полка":
                role_of[id(g)] = "shelf"
            elif nm == "Стойка":
                role_of[id(g)] = "side_left" if len([1 for x in role_of.values() if x == "side_left"]) == 0 else "side_right"
            elif nm == "Дно":
                role_of[id(g)] = "bottom"
            elif nm == "Крышка":
                role_of[id(g)] = "top"
            elif nm == "Задняя стенка":
                role_of[id(g)] = "back"
            elif nm in ("фсГл", "Фасад 'Глухой'"):
                role_of[id(g)] = "door"
        edge_sides = {
            "shelf": ["+X", "-X", "+Y", "-Y"],
            "side_left": ["+Z", "-Z", "-Y"],
            "side_right": ["+Z", "-Z", "-Y"],
            "bottom": ["-Y"], "top": ["-Y"],
        }
        rows = []
        for g in groups:
            role = role_of.get(id(g))
            if not role:
                continue
            par = g["parent"] or {}
            name = par.get("name")
            if not name:
                continue
            lay = L.get(role, {})
            final = (par.get("x"), par.get("y"), par.get("z"))
            if role == "door":
                final = (L["door"]["x"], L["door"]["y"], L["door"]["z"])
            if role in ("side_left", "side_right"):
                final = (L[role]["x"], L[role]["y"], L[role]["z"])
            if role == "back":
                final = (L["back"]["x"], L["back"]["y"], L["back"]["z"])
            cx, cy, cz = lay.get("cx"), lay.get("cy"), lay.get("cz")
            blank = g.get("blank") or {}
            rows.append({
                "name": name, "role": role, "dims": final,
                "blank_dims": (blank.get("x"), blank.get("y"), blank.get("z")),
                "center": (cx, cy, cz),
                "world_center": (530.0 - cx, 754.0 - cy, 1438.0 + cz),
                "edge_sides": edge_sides.get(role, []),
                "edge_lengths": [e["x"] for e in g["edges"]],
                "edge_material": 7230 if g["edges"] else None,
                "edge_color": 260 if g["edges"] else None,
                "part_index": par.get("index"),
            })
        return rows
    except Exception as exc:
        print("K3 semantic names unavailable:", exc)
        return []


def element_name_lines(path):
    """Raw K3 element names/dimensions, preserved even if not mapped to nodes."""
    try:
        import parse214
        d, h, sec, cs, data = parse214.load(path)
        names = [v for t, v in data.get("ElemName", []) if t == "str"]
        if not names:
            return []
        X = parse214.floats(data.get("XUnit", []))
        Y = parse214.floats(data.get("YUnit", []))
        Z = parse214.floats(data.get("ZUnit", []))
        out = []
        for i, nm in enumerate(names):
            dims = ""
            if i < len(X) and i < len(Y) and i < len(Z):
                dims = "  dims_mm=(%g, %g, %g)" % (X[i] or 0, Y[i] or 0, Z[i] or 0)
            out.append("%03d  %s%s" % (i, nm, dims))
        return out
    except Exception:
        return []


def match_panel_semantic(rows, dims, world_center):
    if not rows or not dims:
        return None
    key = tuple(sorted(round(float(x), 1) for x in dims))
    cands = []
    for r in rows:
        rd = r.get("dims")
        if not rd:
            continue
        rk = tuple(sorted(round(float(x), 1) for x in rd))
        if rk == key:
            cands.append(r)
    if not cands:
        return None
    # top/bottom have equal dimensions; choose by world Z.
    def score(r):
        c = r.get("world_center") or (0, 0, 0)
        return abs(c[2] - world_center[2]) + abs(c[0] - world_center[0]) * 0.01
    cands.sort(key=score)
    return cands[0]


def parse(path, allow_partial=False, tol=1e-6):
    data = open(path, "rb").read()
    header = k3_core.parse_container(data)
    sec = header["sections"][6]
    start, end = sec["offset"], sec["offset"] + sec["size"]
    meshes, rejected, zeros = k3_core.scan_meshes(data, start, end, 20000)
    bodies = k3_core.partition(data, meshes, start)
    instances, bad_transforms = k3_core.scan_instances(
        data, meshes[-1]["record_end"], end, bodies, tol)
    tree = k3_core.parse_scene_tree(data, meshes[-1]["record_end"], end, instances)
    return dict(data=data, header=header, meshes=meshes, bodies=bodies,
                instances=instances, tree=tree, rejected=rejected,
                zero=zeros, bad_transforms=bad_transforms)


def build(args):
    clear_scene()
    parsed = parse(args.file, args.allow_partial, args.tolerance_mm)
    tree = parsed["tree"]
    bodies = parsed["bodies"]
    instances = parsed["instances"]

    sc = bpy.context.scene
    sc.unit_settings.system = "METRIC"
    sc.unit_settings.scale_length = 1.0
    root = bpy.data.collections.new("K3_Scene")
    sc.collection.children.link(root)
    lines_coll = bpy.data.collections.new("K3_Lines")
    root.children.link(lines_coll)

    mat_panel = material("K3_Панель", (0.62, 0.48, 0.30), rough=0.55)
    mat_edge = material("K3_Кромка", (0.82, 0.72, 0.55), rough=0.45)
    mat_body = material("K3_Деталь", (0.42, 0.45, 0.50), metallic=0.2, rough=0.45)
    mat_line = material("K3_Линия", (0.9, 0.2, 0.1), rough=0.5)

    panels = panel_body_set(tree)
    sem_rows = semantic_panels(args.file)
    name_lines = element_name_lines(args.file)
    if name_lines:
        txt = bpy.data.texts.new("K3_ElemName")
        txt.clear()
        txt.write("K3 element names (raw attribute layer)\n")
        txt.write("\n".join(name_lines))
    body_geo = {}
    for b in bodies:
        if b["index"] in panels:
            continue
        try:
            v, f, stats = k3_core.build_body(b, args.tolerance_mm, False)
        except Exception as exc:
            # Without shapely the mathutils tessellator can legitimately
            # report a different seam winding.  Keep the body, report it.
            print("K3 body %d partial: %s" % (b["index"], exc))
            v, f, stats = k3_core.build_body(b, args.tolerance_mm, True)
        body_geo[b["index"]] = (v, f, stats)

    empty_by_path = {}
    file_key = os.path.basename(args.file).lower()
    hinge_scene = ("накладная" in file_key) or ("hinge" in file_key)

    def node_empty(n, parent_empty, parent_coll):
        path = tuple(n.get("path", ()))
        typ = n.get("type")
        is_panel = typ == 14
        kind = "Panel" if is_panel else "Group"
        c = collection(parent_coll, "K3_%s_%s" % (kind.lower(), "_".join(map(str, path))))
        name = "%s_%s" % (kind, "_".join(map(str, path)))
        e = bpy.data.objects.new(name, None)
        e.empty_display_type = "PLAIN_AXES"
        e.empty_display_size = 0.006
        c.objects.link(e)
        if n.get("matrix"):
            set_world_parent(e, parent_empty)
            e.matrix_world = matrix_world(n["matrix"])
        else:
            set_world_parent(e, parent_empty)
        e["k3_type"] = typ
        e["k3_path"] = list(path)
        if is_panel:
            pd = panel_dims(n, bodies)
            e["k3_panel_container"] = True
            if pd:
                dims, bbox = pd
                e["k3_dims_mm"] = dims
                e["k3_bbox_local_mm"] = bbox
                # world bbox centre in mm
                center = e.matrix_world @ Vector((
                    (bbox[0] + bbox[3]) * 0.0005,
                    (bbox[1] + bbox[4]) * 0.0005,
                    (bbox[2] + bbox[5]) * 0.0005))
                wc = (center.x * 1000.0, center.y * 1000.0, center.z * 1000.0)
                sem = match_panel_semantic(sem_rows, dims, wc)
                if sem:
                    label = sem["name"]
                    e["k3_name"] = label
                    e["k3_role"] = sem["role"]
                    e["k3_part_index"] = sem["part_index"]
                    e["k3_blank_dims_mm"] = sem.get("blank_dims")
                    e["k3_edge_sides"] = sem["edge_sides"]
                    e["k3_edge_lengths"] = sem["edge_lengths"]
                    if sem["edge_material"]:
                        e["k3_edge_material"] = sem["edge_material"]
                        e["k3_edge_color"] = sem["edge_color"]
                else:
                    label = panel_label(dims)
                    if label == "Дно_Крышка":
                        label = "Дно" if wc[2] < 1800.0 else "Крышка"
                    if label == "Стойка":
                        label = "Стойка_левая" if wc[0] < 380.0 else "Стойка_правая"
                if label:
                    e.name = "%s_%s" % (label, "_".join(map(str, path)))
                else:
                    e.name = "Panel_%s__%s" % ("_".join(map(str, path)),
                                                "x".join(str(round(x, 1)) for x in dims))
        empty_by_path[path] = e
        return c, e

    def visit(n, parent_coll, parent_empty, panel_path=None):
        typ = n.get("type")
        path = tuple(n.get("path", ()))
        if typ in (7, 14):
            c, e = node_empty(n, parent_empty, parent_coll)
            if typ == 14:
                panel_path = path
            for ch in n.get("children", []):
                visit(ch, c, e, panel_path)
            return
        if typ not in (2, 6, 7, 14):
            # Unknown scene class: keep its place and raw framing, do not
            # invent geometry.  Children (if any) remain under this Empty.
            e = bpy.data.objects.new("Unknown_%s" % "_".join(map(str, path)), None)
            e.empty_display_type = "PLAIN_AXES"
            e.empty_display_size = 0.006
            parent_coll.objects.link(e)
            set_world_parent(e, parent_empty)
            e["k3_type"] = typ
            e["k3_path"] = list(path)
            e["k3_payload_size"] = n.get("payload_size")
            for ch in n.get("children", []):
                visit(ch, parent_coll, e, panel_path)
            return
        if typ == 6:
            inst = instances[n["instance_index"]]
            body = bodies[inst["body"]]
            coll = parent_coll
            body_id = inst["body"]
            if body_id in panels:
                dims = (body["bbox"][3] - body["bbox"][0],
                        body["bbox"][4] - body["bbox"][1],
                        body["bbox"][5] - body["bbox"][2])
                mat = mat_edge if min(abs(x) for x in dims) < 1.0 else mat_panel
                base = parent_empty.name if parent_empty is not None else "Panel"
                part = "кромка" if min(abs(x) for x in dims) < 1.0 else "полотно"
                name = "%s_%s_%03d" % (base, part, body_id)
                props = {"k3_body": body_id, "k3_instance": n["instance_index"],
                         "k3_path": list(path), "k3_panel": True,
                         "k3_name": name}
                if panel_path:
                    props["k3_panel_container"] = list(panel_path)
                make_box_object(name, body["bbox"], inst["matrix"], mat,
                                coll, parent_empty, props)
            else:
                v, f, stats = body_geo[body_id]
                if hinge_scene and body_id in HINGE_NAMES:
                    name = HINGE_NAMES[body_id]
                else:
                    name = "Body_%03d_%03d" % (body_id, n["instance_index"])
                props = {"k3_body": body_id, "k3_instance": n["instance_index"],
                         "k3_path": list(path)}
                make_mesh_object(name, v, f, inst["matrix"], mat_body,
                                 coll, parent_empty, props)
            return
        # type 2 leaves become curves below

    for root_node in tree["nodes"]:
        visit(root_node, root, None)

    # type-2 guides: world coordinates, parent to the closest scene group
    for i, line in enumerate(tree.get("line_records", [])):
        cu = bpy.data.curves.new("Guide_%03d" % i, type="CURVE")
        cu.dimensions = "3D"
        cu.resolution_u = 1
        sp = cu.splines.new("POLY")
        sp.points.add(1)
        for j, p in enumerate(line["endpoints_mm"]):
            sp.points[j].co = (p[0] * 0.001, p[1] * 0.001, p[2] * 0.001, 1.0)
        ob = bpy.data.objects.new("Guide_%03d" % i, cu)
        ob.data.materials.append(mat_line)
        lines_coll.objects.link(ob)
        path = tuple(line.get("scene_path", ()))
        parent = empty_by_path.get(path)
        if parent is None:
            # nearest existing group prefix
            for k in range(len(path), 0, -1):
                parent = empty_by_path.get(path[:k])
                if parent is not None:
                    break
        set_world_parent(ob, parent)
        ob["k3_path"] = list(path)
        ob["k3_type"] = 2

    # camera/light
    if not any(o.type == "CAMERA" for o in sc.objects):
        cam_data = bpy.data.cameras.new("K3_Камера")
        cam = bpy.data.objects.new("K3_Камера", cam_data)
        sc.collection.objects.link(cam)
        sc.camera = cam
        cam.location = (1.3, 2.2, 2.2)
        target = bpy.data.objects.new("K3_Цель", None)
        sc.collection.objects.link(target)
        target.location = (0.38, 0.60, 1.8)
        c = cam.constraints.new("TRACK_TO")
        c.target = target
        c.track_axis = "TRACK_NEGATIVE_Z"
        c.up_axis = "UP_Y"
        ld = bpy.data.lights.new("K3_Свет", "AREA")
        ld.energy = 500
        lo = bpy.data.objects.new("K3_Свет", ld)
        sc.collection.objects.link(lo)
        lo.location = (1.2, 1.8, 2.5)
        c = lo.constraints.new("TRACK_TO")
        c.target = target
        c.track_axis = "TRACK_NEGATIVE_Z"
        c.up_axis = "UP_Y"

    n_instances = len(instances)
    sc["k3_source"] = os.path.abspath(args.file)
    sc["k3_meshes"] = len(parsed["meshes"])
    sc["k3_bodies"] = len(bodies)
    sc["k3_instances"] = n_instances
    sc["k3_panel_bodies"] = len(panels)
    sc["k3_world_bbox_mm"] = list(parsed["header"]["world_bbox_mm"] or [])

    if args.out:
        bpy.ops.wm.save_as_mainfile(filepath=os.path.abspath(args.out))
        print("SAVED", os.path.abspath(args.out))
    if args.render:
        sc.render.filepath = os.path.abspath(args.render + ".png")
        bpy.ops.render.render(write_still=True)
        print("RENDER", sc.render.filepath)
    print("K3 IMPORT", len(parsed["meshes"]), "meshes", len(bodies), "bodies",
          n_instances, "instances", len(panels), "panel bodies")
    return parsed


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--file", required=True)
    ap.add_argument("--out", default="")
    ap.add_argument("--render", default="")
    ap.add_argument("--allow-partial", action="store_true")
    ap.add_argument("--tolerance-mm", type=float, default=1e-6)
    a = ap.parse_args(argv)
    build(a)


if __name__ == "__main__":
    main()
