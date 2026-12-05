#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Разбор 214.k3 (K3-Mebel 7.6.1289) -> scene214/*.

Формат секции 6: чанк = [u8 namelen][name\\0][u8 desclen][desc cp1251\\0][data]
data = [5-байтный заголовок] + записи [u8 type][u32 len][payload]
  type=1, len=8 -> f64; type=1, len!=8 -> строка cp1251;
  type=2, len=8 -> служебная запись (пропускается).

Дополнительно (7.6.x):
  * секция 2 — мировое положение изделия (6 f64) + каталог помещений;
  * секция 3 — UCS (ArtUcs...) + 4x4-матрица;
  * секция 5 — параметры, включая цвета и ID материалов;
  * секция 6 — таблица материалов, записи мешей и таблица мировых матриц;
  * секция 0 — превью 256x193 + палитра 256 цветов (текстур в файле нет).
"""
import argparse, csv, json, os, struct, sys
CP = "cp1251"
IMAGE_EXT = (".png",)


def sections(d):
    assert d[0] == 0xCA and d[1:7] == b"3Scene", "не .k3 / нет 3Scene"
    p = 8
    ver = d[p]; p += 1
    ln = d[p]; p += 1
    title = d[p:p + ln].split(b"\0")[0].decode(CP, "replace"); p += ln
    table = None
    while p < len(d):
        tag = d[p]; l = d[p + 1]; val = d[p + 2:p + 2 + l]
        if tag == 0:
            break
        if tag == 4 and l == 80:
            table = val
        p += 2 + l
    heap = struct.unpack_from("<I", table, 12)[0]
    return dict(ver=ver, title=title, heap=heap,
                sections=[struct.unpack_from("<II", table, 16 + 8 * i) for i in range(8)])


def chunks(sec):
    N = len(sec); cands = []

    def vn(n):
        return n and n[-1] == 0 and 2 <= len(n) - 1 <= 60 and all(32 <= b < 127 and b != 32 for b in n[:-1])

    def vd(n):
        return n and n[-1] == 0 and 1 <= len(n) - 1 <= 200 and \
            sum(1 for b in n[:-1] if 32 <= b < 127 or 0xc0 <= b <= 0xff or b in (0xa8, 0xb8)) >= max(1, (len(n) - 1) * 0.85)

    for i in range(N - 6):
        nl = sec[i]
        if not 3 <= nl <= 60:
            continue
        nm = sec[i + 1:i + 1 + nl]
        if not vn(nm):
            continue
        q = i + 1 + nl
        dl = sec[q]
        if not 1 <= dl <= 200:
            continue
        ds = sec[q + 1:q + 1 + dl]
        if not vd(ds):
            continue
        cands.append((i, nm[:-1].decode("ascii", "replace"), ds[:-1].decode(CP, "replace"), q + 1 + dl))
    starts = [c[0] for c in cands] + [N]
    return [dict(off=c[0], name=c[1], desc=c[2], data=c[3], end=starts[k + 1]) for k, c in enumerate(cands)]


def records(b):
    p = 5; out = []
    while p + 5 <= len(b):
        t = b[p]; L = struct.unpack_from("<I", b, p + 1)[0]
        if p + 5 + L > len(b):
            break
        out.append((t, b[p + 5:p + 5 + L])); p += 5 + L
    return out


def decode(b):
    out = []
    for t, pay in records(b):
        if t == 1 and len(pay) == 8:
            out.append(("f64", struct.unpack("<d", pay)[0]))
        elif t == 1:
            out.append(("str", pay.decode(CP, "replace").split("\0")[0]))
        elif t == 2 and len(pay) == 8:
            out.append(("i64", struct.unpack("<q", pay)[0]))
        else:
            out.append(("raw", pay.hex(" ")))
    return out


def multivalues(payload):
    parts = [x.decode(CP, "replace").lstrip("\x01") for x in payload.split(b"\0") if x]
    return [x for x in parts if x]


def load(path):
    d = open(path, "rb").read()
    h = sections(d)
    o, s = h["sections"][6]
    sec = d[o:o + s]
    cs = chunks(sec)
    data = {}
    for c in cs:
        b = sec[c["data"]:c["end"]]
        if c["name"] in ("$ProtoInfo", "ProtoParams"):
            data[c["name"]] = [multivalues(pay) for t, pay in records(b) if t != 2]
        else:
            data[c["name"]] = decode(b)
    return d, h, sec, cs, data



# ---------------------------------------------------------------- 2/3/5
def _name_at(b, i, ln):
    return b[i:i + ln].split(b"\0")[0].decode(CP, "replace")


def parse_section2(d, h):
    o, s = h["sections"][2]
    b = d[o:o + s]
    pos = list(struct.unpack_from("<6d", b, 0)) if len(b) >= 48 else []
    p = 48
    platform = _name_at(b, p, 12); p += 12
    ncls = struct.unpack_from("<I", b, p)[0]; p += 4
    classes = []
    for _ in range(ncls):
        L = b[p]; p += 1
        classes.append(_name_at(b, p, L)); p += L
    cnt = struct.unpack_from("<I", b, p)[0]; p += 4
    catalog = []
    for _ in range(cnt):
        nl = struct.unpack_from("<H", b, p)[0]; p += 2
        name = _name_at(b, p, nl); p += nl
        pay = b[p:p + 32]; p += 32
        if len(pay) == 32:
            v = struct.unpack("<6I d", pay)
            catalog.append(dict(name=name, payload=pay.hex(" "),
                                u32=list(v[:6]), f64=v[6]))
        else:
            catalog.append(dict(name=name, payload=pay.hex(" ")))
    return dict(offset=o, size=s, platform=platform, classes=classes,
                catalog=catalog,
                world=dict(x=pos[0], y=pos[1], z=pos[2],
                           x_max=pos[3], y_max=pos[4], z_max=pos[5]) if len(pos) == 6 else None)


def _valid_matrix(m):
    if not all(isinstance(x, float) and abs(x) < 1e6 for x in m):
        return False
    if [round(x, 9) for x in m[12:16]] != [0.0, 0.0, 0.0, 1.0]:
        return False
    R = [m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10]]
    det = (R[0] * (R[4] * R[8] - R[5] * R[7]) -
           R[1] * (R[3] * R[8] - R[5] * R[6]) +
           R[2] * (R[3] * R[7] - R[4] * R[6]))
    return abs(abs(det) - 1.0) < 1e-6


def parse_section3(d, h):
    o, s = h["sections"][3]
    b = d[o:o + s]
    name = None
    i = b.find(b"ArtUcs")
    if i >= 0:
        name = _name_at(b, i, 32)
    mat = None
    for p in range(0, len(b) - 127):
        m = struct.unpack_from("<16d", b, p)
        if _valid_matrix(m):
            mat = dict(offset=p, matrix=[round(x, 9) for x in m],
                       translation=[round(m[3], 4), round(m[7], 4), round(m[11], 4)],
                       rotation_3x3=[round(x, 6) for x in
                                     (m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10])])
            break
    return dict(offset=o, size=s, name=name, matrix=mat)


def _decode_param(typ, val):
    try:
        if typ in (2, 5, 7, 8, 0x0C) and len(val) == 8:
            return struct.unpack("<d", val)[0]
        if typ in (1, 6, 10, 13, 14, 15, 16, 17) and len(val) == 4:
            return struct.unpack("<i", val)[0]
        if typ == 3 and len(val) == 1:
            return val[0]
        if typ in (4, 0x12):
            return val.decode(CP, "replace").split("\0")[0]
    except Exception:
        pass
    return val.hex(" ")


def parse_section5(d, h):
    o, s = h["sections"][5]
    p, end = o, o + s
    out = []
    while p + 6 <= end:
        L = struct.unpack_from("<I", d, p)[0]
        if L == 0 or p + 6 + L > end:
            break
        typ = struct.unpack_from("<H", d, p + 4)[0]
        nl = struct.unpack_from("<H", d, p + 6)[0]
        name = _name_at(d, p + 8, nl)
        val = d[p + 8 + nl:p + 6 + L]
        out.append(dict(type=typ, name=name, value=_decode_param(typ, val),
                        raw=val.hex(" ")))
        p += 6 + L
    return out


# ---------------------------------------------------------------- textures / palette
def scan_textures(d):
    sigs = {
        "PNG": b"\x89PNG\r\n\x1a\n", "JPEG": b"\xff\xd8\xff", "BMP": b"BM",
        "GIF": b"GIF8", "TIFF_LE": b"II*\x00", "TIFF_BE": b"MM\x00*",
        "DDS": b"DDS ", "WEBP": b"RIFF", "KTX": b"\xabKTX",
    }
    found = []
    for name, sig in sigs.items():
        pos = []
        i = 0
        while True:
            i = d.find(sig, i)
            if i < 0:
                break
            # JPEG: реальный файл начинается с FFD8FFE0/FFD8FFE1/FFD8FFDB
            if name == "JPEG" and d[i + 3:i + 4] not in (b"\xe0", b"\xe1", b"\xdb", b"\xee"):
                i += 1
                continue
            # BMP: проверяем размер DIB-заголовка
            if name == "BMP":
                if i + 18 > len(d):
                    i += 1
                    continue
                dib = struct.unpack_from("<I", d, i + 14)[0]
                if dib not in (12, 40, 52, 56, 108, 124):
                    i += 1
                    continue
            if name == "RIFF" and d[i + 8:i + 12] != b"WEBP":
                i += 1
                continue
            pos.append(i); i += 1
        if pos:
            found.append(dict(type=name, signature=sig.hex(" "),
                              offsets=[hex(x) for x in pos[:50]], count=len(pos)))
    # картинок нет, если JPEG не найден по строгому признаку
    return dict(embedded_images=found,
                has_embedded_raster=bool(found),
                note=("Текстурных файлов нет; единственное растровое изображение — "
                      "превью в секции 0.") if not found else "Найдены растровые сигнатуры.")


def preview_palette(d, h):
    o, s = h["sections"][0]
    hdr, pal_size = 285, 768
    if s < hdr + pal_size:
        return []
    off = o + hdr
    return [tuple(d[off + 3 * i:off + 3 * i + 3]) for i in range(256)]


# ---------------------------------------------------------------- geometry / placements
def _mesh_records(b, limit=20000):
    out = []
    n = len(b)
    for i in range(n - 14):
        nv, n2, n3, n4, fl = struct.unpack_from("<5H", b, i)
        if not (0x8000 & fl) or b[i + 10:i + 14] != b"\0\0\0\0":
            continue
        if not (1 <= nv <= limit and n2 < 20000 and n3 < 20000 and n4 < 20000):
            continue
        off = i + 14
        if off + nv * 24 > n:
            continue
        ok = True
        mn = [1e30] * 3; mx = [-1e30] * 3
        for k in range(nv):
            v = struct.unpack_from("<3d", b, off + 24 * k)
            if any(not isinstance(x, float) or abs(x) > 1e10 or x != x for x in v):
                ok = False
                break
            for j in range(3):
                if v[j] < mn[j]: mn[j] = v[j]
                if v[j] > mx[j]: mx[j] = v[j]
        if not ok:
            continue
        out.append(dict(offset=i, verts_offset=off, nv=nv, n2=n2, n3=n3, n4=n4,
                        flags=fl, bbox=[round(x, 3) for x in mn + mx],
                        size=[round(mx[j] - mn[j], 3) for j in range(3)]))
    return out


def _material_names(b):
    out = []
    for i in range(len(b) - 3):
        if b[i] != 1:
            continue
        L = b[i + 1]
        if not 3 <= L <= 80:
            continue
        s = b[i + 2:i + 2 + L]
        if len(s) != L or s[-1] != 0 or not all(32 <= x < 127 for x in s[:-1]):
            continue
        out.append(dict(offset=i, name=s[:-1].decode("ascii", "replace")))
    return out


def parse_geometry(d, h, cs, world):
    o6, s6 = h["sections"][6]
    sec = d[o6:o6 + s6]
    cand = [c for c in cs if c["name"] in ("ProtoAtNm", "Komplekt", "FixHole")]
    if not cand:
        return dict(chunk=None, materials=[], models=[], placements=[])
    c = max(cand, key=lambda x: x["end"] - x["data"])
    b = sec[c["data"]:c["end"]]
    base = o6 + c["data"]
    models = _mesh_records(b)
    mats = _material_names(b)
    # ---- матрицы размещения: ищем по всей секции 6 после геометрии
    placements = []
    if world:
        x0, y0, z0 = world["x"], world["y"], world["z"]
        x1, y1, z1 = world["x_max"], world["y_max"], world["z_max"]
        lo = min(x0, x1) - 50; hi = max(x0, x1) + 50
        ly = min(y0, y1) - 50; hy = max(y0, y1) + 50
        lz = min(z0, z1) - 50; hz = max(z0, z1) + 50
        starts = []
        for p in range(0, len(sec) - 127):
            m = struct.unpack_from("<16d", sec, p)
            if not _valid_matrix(m):
                continue
            tx, ty, tz = m[3], m[7], m[11]
            if not (lo <= tx <= hi and ly <= ty <= hy and lz <= tz <= hz):
                continue
            starts.append((p, m))
        for k, (p, m) in enumerate(starts):
            nxt = starts[k + 1][0] if k + 1 < len(starts) else len(sec)
            entry_len = nxt - p
            index = None
            color = None
            if entry_len == 257:
                try:
                    v = struct.unpack_from("<I", sec, p + 180)[0]
                    if 0 <= v <= 2000:
                        index = v
                except Exception:
                    pass
                col = sec[p + 225:p + 229]
                if len(col) == 4 and col[3] == 0xFF:
                    color = "#%02X%02X%02X" % (col[0], col[1], col[2])
            placements.append(dict(
                offset=p, abs_offset=o6 + p, entry_len=entry_len,
                translation=[round(m[3], 3), round(m[7], 3), round(m[11], 3)],
                rotation_3x3=[round(x, 6) for x in
                              (m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10])],
                index=index, color=color))
    return dict(chunk=dict(name=c["name"], offset=o6 + c["data"], size=len(b)),
                materials=mats, models=models, placements=placements)


def floats(vals):
    return [v for k, v in vals if k == "f64"]


def strings(vals):
    return [v for k, v in vals if k == "str"]


def recipe(lines):
    d = {}
    for it in lines:
        if "=" in it:
            k, v = it.split("=", 1)
            d[k] = v
    return d


def get_recipe(params, code):
    for rec in params:
        if len(rec) > 1 and rec[1] == code:
            return recipe(rec)
    return {}


def build_parts(names, X, Y, Z):
    return [dict(index=i, name=n,
                 x=X[i] if i < len(X) else None,
                 y=Y[i] if i < len(Y) else None,
                 z=Z[i] if i < len(Z) else None)
            for i, n in enumerate(names)]


def layout(parts, rec111, rec110):
    """Восстановленная раскладка (в файле мировых матриц нет).
    Ось X: слева->справа (0..W), Y: спереди->назад (0..D), Z: снизу->вверх (0..H), мм.
    Начало координат — левый нижний передний угол корпуса."""
    W = float(rec110.get("w", 300.0))
    D = float(rec110.get("d", 298.0))
    H = float(rec110.get("h", 720.0))
    t = 16.0
    back_w, back_h, back_t = 283.0, 703.0, 3.0
    side_w = 16.0
    shelf_w, shelf_d = 264.0, 270.0
    door_w, door_h, door_t = 297.0, 717.0, 16.0

    def find(name, nth=0):
        c = [p for p in parts if p["name"] == name and p["x"]]
        return c[nth] if len(c) > nth else None

    shelf = find("Полка"); sides = [p for p in parts if p["name"] == "Стойка"]
    bottom = find("Дно"); top = find("Крышка"); back = find("Задняя стенка")
    facade = find("Фасад 'Глухой'")
    if shelf:
        shelf_w, shelf_d = shelf["x"], shelf["y"]
    if bottom:
        pass
    if back:
        back_w, back_h, back_t = back["y"], back["x"], back["z"]
    if facade:
        door_w, door_t, door_h = facade["x"], facade["y"], facade["z"]

    inset = (H - back_h) / 2.0  # ~8.5
    back_y = D - inset - back_t / 2.0
    shelf_back = back_y - back_t / 2.0
    shelf_y = shelf_back - shelf_d / 2.0

    L = {
        "body": dict(name="Корпус прямой", x=W, y=D, z=H, cx=W / 2, cy=D / 2, cz=H / 2),
        "side_left": dict(name="Стойка (левая)", x=t, y=D, z=H, cx=t / 2, cy=D / 2, cz=H / 2),
        "side_right": dict(name="Стойка (правая)", x=t, y=D, z=H, cx=W - t / 2, cy=D / 2, cz=H / 2),
        "bottom": dict(name="Дно", x=W - 2 * t, y=D, z=t, cx=W / 2, cy=D / 2, cz=t / 2),
        "top": dict(name="Крышка", x=W - 2 * t, y=D, z=t, cx=W / 2, cy=D / 2, cz=H - t / 2),
        "shelf": dict(name="Полка", x=shelf_w, y=shelf_d, z=t, cx=W / 2, cy=shelf_y, cz=H / 2),
        "back": dict(name="Задняя стенка", x=back_w, y=back_t, z=back_h, cx=W / 2, cy=back_y, cz=H / 2),
        "door": dict(name="Фасад 'Глухой' (дверь)", x=door_w, y=door_t, z=door_h,
                     cx=W / 2, cy=-door_t / 2.0, cz=H / 2),
    }
    return L


def panel_groups(parts):
    """Группы: 'Полотно панели' + следующие 'Кромка' + именованная деталь."""
    groups = []
    i = 0
    n = len(parts)
    while i < n:
        p = parts[i]
        if p["name"] != "Полотно панели" or not p["x"]:
            i += 1
            continue
        edges = []
        j = i + 1
        while j < n and parts[j]["name"] == "Кромка":
            edges.append(parts[j]); j += 1
        # именованная деталь / фасад
        parent = None
        k = j
        while k < n and k < j + 4:
            nm = parts[k]["name"]
            if nm == "фсГл" and k + 1 < n and parts[k + 1]["name"].startswith("Фасад"):
                k += 1
                continue
            if nm != "Кромка" and parts[k]["x"]:
                parent = parts[k]
                break
            k += 1
        groups.append(dict(blank=p, edges=edges, parent=parent))
        i = j if j > i else i + 1
    return groups


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("file")
    ap.add_argument("--out", default="scene214")
    args = ap.parse_args()
    os.makedirs(args.out, exist_ok=True)

    d, h, sec, cs, data = load(args.file)
    sec2 = parse_section2(d, h)
    sec3 = parse_section3(d, h)
    params5 = parse_section5(d, h)
    geometry = parse_geometry(d, h, cs, sec2.get("world"))
    textures = scan_textures(d)
    palette = preview_palette(d, h)
    X = floats(data.get("XUnit", [])); Y = floats(data.get("YUnit", [])); Z = floats(data.get("ZUnit", []))
    names = strings(data.get("ElemName", []))
    lengths = floats(data.get("Length", []))
    parts = build_parts(names, X, Y, Z)
    params = data.get("ProtoParams", [])
    rec111 = get_recipe(params, "111101")
    rec110 = get_recipe(params, "110101")
    L = layout(parts, rec111, rec110)
    groups = panel_groups(parts)

    # какая группа соответствует какой роли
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

    EDGE_SIDES = {
        "shelf": ["+X", "-X", "+Y", "-Y"],
        "side_left": ["+Z", "-Z", "-Y"],
        "side_right": ["+Z", "-Z", "-Y"],
        "bottom": ["-Y"],
        "top": ["-Y"],
    }
    rows = []
    for g in groups:
        role = role_of.get(id(g))
        par = g["parent"] or {}
        b = g["blank"]
        lay = L.get(role, {})
        final = (par.get("x"), par.get("y"), par.get("z"))
        if role == "door":
            final = (L["door"]["x"], L["door"]["y"], L["door"]["z"])  # X, Y, Z (стоймя)
        if role == "side_left" or role == "side_right":
            final = (L[role]["x"], L[role]["y"], L[role]["z"])
        if role == "back":
            final = (L["back"]["x"], L["back"]["y"], L["back"]["z"])
        rows.append(dict(
            blank_index=b["index"], blank_name=b["name"],
            blank_dims=(b["x"], b["y"], b["z"]),
            part_index=par.get("index"), part_name=par.get("name"),
            final_dims=final,
            role=role,
            edges=len(g["edges"]),
            edge_lengths=[e["x"] for e in g["edges"]],
            edge_sides=EDGE_SIDES.get(role, []),
            edge_material=7230 if g["edges"] else None,
            edge_color=260 if g["edges"] else None,
            center=(lay.get("cx"), lay.get("cy"), lay.get("cz")),
        ))

    # ---------- CSV: детали
    with open(os.path.join(args.out, "parts.csv"), "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["index", "name", "x_mm", "y_mm", "z_mm", "has_size"])
        for p in parts:
            w.writerow([p["index"], p["name"], p["x"], p["y"], p["z"], p["x"] is not None])

    # ---------- CSV: панели с кромками
    with open(os.path.join(args.out, "panels_edges.csv"), "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["panel_index", "panel", "part_index", "part",
                    "blank_x", "blank_y", "blank_z", "core_x", "core_y", "core_z",
                    "final_x", "final_y", "final_z", "edges", "edge_sides", "edge_lengths_mm",
                    "edge_material_id", "edge_color_id", "center_x", "center_y", "center_z"])
        for r in rows:
            fin = r["final_dims"]
            cen = r["center"]
            sides = r["edge_sides"]
            core = [fin[0] - 0.4 * (("+X" in sides) + ("-X" in sides)),
                    fin[1] - 0.4 * (("+Y" in sides) + ("-Y" in sides)),
                    fin[2] - 0.4 * (("+Z" in sides) + ("-Z" in sides))]
            w.writerow([r["blank_index"], r["blank_name"], r["part_index"], r["part_name"],
                        *[round(v, 1) if isinstance(v, float) else v for v in r["blank_dims"]],
                        *[round(v, 1) if isinstance(v, float) else v for v in core],
                        *[round(v, 1) if isinstance(v, float) else v for v in fin],
                        r["edges"], " ".join(sides), ";".join(str(round(v, 1)) for v in r["edge_lengths"]),
                        r["edge_material"] or "", r["edge_color"] or "",
                        *[round(v, 1) if isinstance(v, float) else v for v in cen]])

    # ---------- CSV: все элементы
    with open(os.path.join(args.out, "elements.csv"), "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["index", "name"])
        for p in parts:
            w.writerow([p["index"], p["name"]])

    # ---------- JSON: крепёж/сверловка
    fix = dict(fix_id=floats(data.get("FixID", [])),
               fix_hole=[v for k, v in data.get("FixHole", []) if k in ("str", "raw")],
               fix_side=strings(data.get("FixSide", [])),
               fix_hz=floats(data.get("FixHz", [])))
    with open(os.path.join(args.out, "fixholes.json"), "w", encoding="utf-8") as f:
        json.dump(fix, f, ensure_ascii=False, indent=1)

    # ---------- JSON: изделие/рецепты/материалы
    units = dict(program=h["title"], old_article=strings(data.get("OldArticle", [])),
                 unit_codes=strings(data.get("UnitCode", [])),
                 furniture_type=strings(data.get("FurnType", [])),
                 position=floats(data.get("Position", [])),
                 posit=floats(data.get("Posit", [])),
                 recipes=dict(params=[dict(code=r[1] if len(r) > 1 else "", values=recipe(r), raw=r) for r in params]),
                 proto_info=[dict(raw=r) for r in data.get("$ProtoInfo", [])],
                 materials=dict(price_id=floats(data.get("PriceID", [])),
                                group_id=floats(data.get("GroupID", [])),
                                kid=floats(data.get("KID", [])),
                                kbid=floats(data.get("KBID", [])),
                                kcid=floats(data.get("KCID", [])),
                                kdid=floats(data.get("KDID", [])),
                                keid=floats(data.get("KEID", []))),
                 propcod=strings(data.get("PropCod", [])),
                 konscod=strings(data.get("KonsCod", [])))
    with open(os.path.join(args.out, "units.json"), "w", encoding="utf-8") as f:
        json.dump(units, f, ensure_ascii=False, indent=1)

    # ---------- JSON: всё
    chunks_meta = [dict(offset=c["off"], name=c["name"], desc=c["desc"],
                        data_start=c["data"], data_end=c["end"], size=c["end"] - c["data"],
                        records=len(records(sec[c["data"]:c["end"]]))) for c in cs]
    scene = dict(
        file=args.file, version=h["ver"], program=h["title"],
        sections=[dict(index=i, offset=o, size=s) for i, (o, s) in enumerate(h["sections"])],
        section6=dict(offset=h["sections"][6][0], size=h["sections"][6][1]),
        chunks=chunks_meta,
        elements=parts, dimension_count=len(X),
        length_values=lengths,
        recipes=dict(params=[dict(code=r[1] if len(r) > 1 else "", values=recipe(r), raw=r) for r in params]),
        proto_info=[dict(raw=r) for r in data.get("$ProtoInfo", [])],
        materials=dict(price_id=floats(data.get("PriceID", [])),
                       group_id=floats(data.get("GroupID", [])),
                       kid=floats(data.get("KID", [])),
                       kbid=floats(data.get("KBID", [])),
                       kcid=floats(data.get("KCID", [])),
                       kdid=floats(data.get("KDID", [])),
                       keid=floats(data.get("KEID", []))),
        propcod=strings(data.get("PropCod", [])),
        konscod=strings(data.get("KonsCod", [])),
        fix=dict(fix_id=floats(data.get("FixID", [])),
                 fix_hole=strings(data.get("FixHole", [])) + [v for k, v in data.get("FixHole", []) if k == "raw"],
                 fix_side=strings(data.get("FixSide", [])),
                 fix_hz=floats(data.get("FixHz", []))),
        furniture_type=strings(data.get("FurnType", [])),
        unit_codes=strings(data.get("UnitCode", [])),
        old_article=strings(data.get("OldArticle", [])),
        position=floats(data.get("Position", [])),
        posit=floats(data.get("Posit", [])),
        layout=L, panels=rows,
        panels_with_edges=[r for r in rows if r["edges"] > 0],
    )
    scene.update(dict(world=sec2.get("world"), catalog=sec2.get("catalog"),
                      ucs=sec3, parameters=params5, geometry=geometry,
                      textures=textures, palette=palette))
    with open(os.path.join(args.out, "scene.json"), "w", encoding="utf-8") as f:
        json.dump(scene, f, ensure_ascii=False, indent=1)

    # ---------- CSV: мировые матрицы размещения
    with open(os.path.join(args.out, "placements.csv"), "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["offset", "abs_offset", "entry_len", "tx", "ty", "tz",
                    "index", "color", "r00", "r01", "r02", "r10", "r11", "r12", "r20", "r21", "r22"])
        for e in geometry.get("placements", []):
            w.writerow([e["offset"], e["abs_offset"], e["entry_len"],
                        *e["translation"], e.get("index"), e.get("color"),
                        *e["rotation_3x3"]])

    # ---------- CSV: записи мешей
    with open(os.path.join(args.out, "models.csv"), "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["offset", "nv", "n2", "n3", "n4", "flags",
                    "bbox_min_x", "bbox_min_y", "bbox_min_z",
                    "bbox_max_x", "bbox_max_y", "bbox_max_z",
                    "size_x", "size_y", "size_z"])
        for m in geometry.get("models", []):
            bb = m["bbox"]
            w.writerow([m["offset"], m["nv"], m["n2"], m["n3"], m["n4"], m["flags"],
                        *bb, *m["size"]])

    # ---------- CSV: материалы
    mat_rows = []
    for m in geometry.get("materials", []):
        mat_rows.append(["geometry_name", m["offset"], m["name"], "", ""])
    for p in params5:
        n = p["name"].lower()
        if any(k in n for k in ("mater", "band", "decor", "color")):
            mat_rows.append(["parameter", "", p["name"], p["type"], p["value"]])
    for key, chunk_name in (("price_id", "PriceID"), ("group_id", "GroupID"),
                            ("kid", "KID"), ("kbid", "KBID"), ("kcid", "KCID"),
                            ("kdid", "KDID"), ("keid", "KEID")):
        for i, v in enumerate(data.get(chunk_name, []) and floats(data.get(chunk_name, []))):
            mat_rows.append(["chunk", chunk_name, f"index={i}", "", v])
    with open(os.path.join(args.out, "materials.csv"), "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["source", "offset_or_id", "name", "type", "value"])
        w.writerows(mat_rows)

    # ---------- CSV: цвета
    color_param_names = {}
    for p in params5:
        if "color" in p["name"].lower() and isinstance(p["value"], int):
            color_param_names.setdefault(p["value"], []).append(p["name"])
    with open(os.path.join(args.out, "colors.csv"), "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["source", "index_or_offset", "name", "r", "g", "b", "hex", "used_by"])
        for i, (r, g, b) in enumerate(palette):
            if i in color_param_names:
                w.writerow(["palette", i, "", r, g, b, f"#{r:02X}{g:02X}{b:02X}",
                            ";".join(color_param_names[i])])
        for e in geometry.get("placements", []):
            if e.get("color"):
                c = e["color"]
                w.writerow(["placement", e["abs_offset"], f"index={e.get('index')}",
                            int(c[1:3], 16), int(c[3:5], 16), int(c[5:7], 16), c, "деталь"])
        # truecolor-блоки 06 04 00 00 <RGB>
        g = geometry.get("chunk") or {}
        base, size = g.get("offset"), g.get("size")
        if base is not None and size:
            blk = d[base:base + size]
            i = 0
            while True:
                i = blk.find(b"\x06\x04\x00\x00", i)
                if i < 0:
                    break
                rgb = blk[i + 4:i + 7]
                if len(rgb) == 3 and rgb != b"\x00\x00\x00" and rgb[0] >= 0x20:
                    w.writerow(["color_block", base + i, "", rgb[0], rgb[1], rgb[2],
                                "#%02X%02X%02X" % tuple(rgb), "материал детали"])
                i += 1

    with open(os.path.join(args.out, "catalog.csv"), "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["name", "payload", "u32", "f64"])
        for e in sec2.get("catalog", []):
            w.writerow([e["name"], e["payload"], " ".join(map(str, e.get("u32", []))), e.get("f64")])

    with open(os.path.join(args.out, "textures.json"), "w", encoding="utf-8") as f:
        json.dump(textures, f, ensure_ascii=False, indent=1)

    # ---------- превью
    try:
        from PIL import Image
        off, size = h["sections"][0]
        hdr, pal_size, footer, wpx = 285, 768, 8, 256
        rest = size - hdr - pal_size - footer
        if rest > 0 and rest % wpx == 0:
            hpx = rest // wpx
            pal = bytearray()
            for i in range(256):
                pal += d[off + hdr + i * 3:off + hdr + i * 3 + 3]
            pix = d[off + hdr + pal_size:off + hdr + pal_size + wpx * hpx]
            im = Image.new("P", (wpx, hpx))
            im.putpalette(bytes(pal))
            im.putdata(pix)
            im.save(os.path.join(args.out, "preview.png"))
    except Exception as e:
        print("preview:", e)

    # ---------- консоль
    print("Файл:", args.file)
    print("Программа:", h["title"])
    print("Секция 6:", hex(h["sections"][6][0]), hex(h["sections"][6][1]))
    print("Чанков:", len(cs))
    print("Элементов:", len(parts), "| с габаритами:", len(X))
    print("Рецепты:", [(r[1], {k: v for k, v in recipe(r).items() if k.lower() in ("w", "d", "h", "s", "hd")}) for r in params if len(r) > 1])
    print()
    print("Панели с кромками:")
    for r in scene["panels_with_edges"]:
        print(f"  {r['part_name']:22s} {r['final_dims']} кромок={r['edges']} {r['edge_lengths']} центр={tuple(round(v,1) if v else v for v in r['center'])}")
    print("Мировое положение:", sec2.get("world"))
    print("UCS:", sec3.get("name"), sec3.get("matrix", {}).get("translation") if sec3.get("matrix") else None)
    print("Геометрия:", geometry.get("chunk"))
    print("Материалы (таблица геометрии):", [m["name"] for m in geometry.get("materials", [])])
    print("Записей мешей:", len(geometry.get("models", [])), "| матриц размещения:", len(geometry.get("placements", [])))
    print("Картинки/текстуры:", textures.get("note"), textures.get("embedded_images"))
    print("Параметров цвета:", len([p for p in params5 if "color" in p["name"].lower()]))
    print("записано:", args.out)


if __name__ == "__main__":
    main()
