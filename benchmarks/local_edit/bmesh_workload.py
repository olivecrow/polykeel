"""Run with Blender in background mode. Pass FOLDER SIZE OUTPUT after --."""

import argparse
import json
from pathlib import Path
import sys

import bpy
import bmesh
import math
import numpy as np
import os
from mathutils.kdtree import KDTree
from time import perf_counter_ns as clock

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("folder", type=Path)
parser.add_argument("size", type=int)
parser.add_argument("output", type=Path)
parser.add_argument("--samples", type=int, default=100)
args = parser.parse_args(sys.argv[sys.argv.index("--") + 1 :])
n = args.size
samples = args.samples
if samples < 1 or n < max(53, 8 + 5 * ((samples - 1) // 10) + (60 if n >= 128 else 0)):
    parser.error("Use a grid with enough disjoint patches for the requested samples")
base = (n + 1) ** 2
tris = n * n * 2 + 1
times = {}


def measure(name, fn):
    t = clock()
    value = fn()
    times.setdefault(name, []).append((clock() - t) / 1000)
    return value


def load():
    mesh = bpy.data.meshes.new("local_edit_benchmark")
    root = args.folder
    xyz = np.fromfile(os.path.join(root, "positions.f64"), "<f8").astype("f4")
    mesh.vertices.add(base + 8)
    mesh.vertices.foreach_set("co", xyz)
    del xyz
    idx = np.fromfile(os.path.join(root, "triangles.u32"), "<i4")
    mesh.loops.add(tris * 3)
    mesh.polygons.add(tris)
    mesh.loops.foreach_set("vertex_index", idx)
    mesh.polygons.foreach_set("loop_start", np.arange(0, tris * 3, 3, dtype="i4"))
    del idx
    mesh.update(calc_edges=True)
    mesh.polygons.foreach_set("use_smooth", np.ones(tris, dtype=bool))
    groups, count = mesh.calc_smooth_groups()
    assert count == 2 and groups[0] != groups[-1], (count, groups[0], groups[-1])
    labels = np.asarray(groups, dtype="i4")
    del groups
    centers = np.empty((tris, 3), dtype="f4")
    mesh.polygons.foreach_get("center", centers.ravel())
    tree = KDTree(tris)
    for i, p in enumerate(centers):
        tree.insert(p, i)
    del centers
    tree.balance()
    bm = bmesh.new(use_operators=False)
    bm.from_mesh(mesh)
    bpy.data.meshes.remove(mesh)
    bm.faces.ensure_lookup_table()
    bm.verts.ensure_lookup_table()
    return bm, tree, labels


def region():
    hits = []
    for _, i, _ in tree.find_range((0.5, 0.5, 0), 0.72):
        face = bm.faces[i]
        if (
            labels[i] == labels[0]
            and face.normal.z >= math.cos(math.radians(5))
            and 0.49 <= face.calc_area() <= 0.51
            and all(
                0 <= v.co.x <= 1 and 0 <= v.co.y <= 1 and abs(v.co.z) <= 0.1 for v in face.verts
            )
        ):
            hits.append(i)
    assert sorted(hits) == [0, 1], hits


def split_edge(edge):
    return bmesh.utils.edge_split(edge, edge.verts[0], 0.5)[1]


def split_face(face):
    vertices = list(face.verts)
    mids = [split_edge(edge) for edge in list(face.edges)]
    for v in vertices:
        a, b = [e.other_vert(v) for e in v.link_edges if e.other_vert(v) in mids]
        f = next(f for f in v.link_faces if a in f.verts and b in f.verts)
        bmesh.utils.face_split(f, a, b)


bm, tree, labels = measure("prepare", load)
try:
    assert len(bm.verts) == base + 8 and len(bm.faces) == tris
    for _ in range(samples):
        measure("island_box", region)

    # Resolve BMesh handles while the original index tables are valid.
    wire = tuple(bm.verts[base + i] for i in (3, 4))
    tri = tuple(bm.verts[base + i] for i in (5, 6, 7))
    touched = set()
    patches = []
    removals = []
    for i in range(samples):
        x, y = 4 + (i % 10) * 5, 4 + (i // 10) * 5
        a = (n + 1) * y + x
        f = 2 * (n * y + x + 2)
        patches.append((bm.edges.get((bm.verts[a], bm.verts[a + n + 2])), bm.faces[f]))
        touched.update(patches[-1][0].verts)
        touched.update(patches[-1][1].verts)
        if n >= 128:
            y += 60
            a = (n + 1) * y + x + 2
            v = (n + 1) * (y + 2) + x + 4
            removals.append(
                (
                    bm.faces[2 * (n * y + x)],
                    bm.edges.get((bm.verts[a], bm.verts[a + n + 2])),
                    bm.verts[v],
                )
            )
    for _ in range(samples):
        v = measure("add_vertex", lambda: bm.verts.new((0, 0, 4)))
        e = measure("add_edge", lambda: bm.edges.new(wire))
        f = measure("add_face", lambda: bm.faces.new(tri))
        face_edges = list(f.edges)
        measure("delete_face", lambda: bm.faces.remove(f))
        for edge in face_edges:
            if edge.is_valid:
                bm.edges.remove(edge)
        measure("delete_edge", lambda: bm.edges.remove(e))
        measure("delete_vertex", lambda: bm.verts.remove(v))
    for e, f in patches:
        measure("subdivide_edge", lambda: split_edge(e))
        measure("subdivide_face", lambda: split_face(f))
    assert len(bm.verts) == base + 8 + 4 * samples
    assert len(bm.faces) == tris + 3 * samples
    extra = sum(len(f.verts) - 3 for f in {f for v in touched for f in v.link_faces})
    assert extra == 5 * samples, extra
    for face, edge, vert in removals:
        measure("delete_interior_face", lambda: bm.faces.remove(face))
        measure("delete_interior_edge", lambda: bm.edges.remove(edge))
        measure("delete_interior_vertex", lambda: bm.verts.remove(vert))
    assert len(bm.faces) + extra == tris + 8 * samples - 9 * len(removals)
    assert len(bm.verts) == base + 8 + 4 * samples - len(removals)
    result = dict(
        version=bpy.app.version_string,
        size=n,
        triangles=tris,
        final=dict(vertices=len(bm.verts), faces=len(bm.faces), triangles=len(bm.faces) + extra),
        us=times,
    )
finally:
    bm.free()

args.output.write_text(json.dumps(result, indent=1), encoding="utf-8")
print(args.output, result["final"])
