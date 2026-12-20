"""Irregular, nonplanar grids, independent vertex and face permutations.

One static surface with alternating diagonals and a coincident 16x16 patch.
Check both islands using their own IDs. No material, UVs or instancing.
"""

import argparse
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from time import perf_counter_ns

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "sdk/python"))
from polykeel import PolykeelSession, Sel

SEED = 8135
EXTRA = 16


def build(path, n):
    """Return the IDs of the original vertices and faces in the shuffled buffers."""
    assert n >= 256 and n % 2 == 0
    base = (n + 1) ** 2
    total = base + (EXTRA + 1) ** 2 + 5
    triangles = 2 * (n**2 + EXTRA**2)
    rng = np.random.Generator(np.random.PCG64(SEED))
    vertex = np.arange(total, dtype="<u4")
    face = np.arange(triangles, dtype="<u4")
    rng.shuffle(vertex)
    rng.shuffle(face)
    positions = np.empty((total, 3), dtype="<f8")
    grids = [(n, 0, 0), (EXTRA, base, 2 * n * n)]
    for size, v0, _ in grids:
        x = np.arange(size + 1)
        for y in range(size + 1):
            i = v0 + y * (size + 1)
            z = 0.9 * np.sin(0.13 * x) + 0.7 * np.cos(0.16 * y)
            positions[vertex[i : i + size + 1]] = np.column_stack((x, np.full(size + 1, y), z))
    positions[vertex[-5:]] = [[0, 0, 3], [1, 0, 3], [0, 0, 4], [1, 0, 4], [0, 1, 4]]
    positions.tofile(path / "positions.f64")
    del positions
    indices = np.empty((triangles, 3), dtype="<u4")
    for size, v0, f0 in grids:
        for y in range(size):
            a = v0 + (size + 1) * y + np.arange(size, dtype="<u4")
            b, c, d = a + 1, a + size + 1, a + size + 2
            even = np.stack([a, b, d, a, d, c], axis=1)
            odd = np.stack([a, b, c, b, d, c], axis=1)
            even[1 - y % 2 :: 2] = odd[1 - y % 2 :: 2]
            f = f0 + 2 * size * y
            indices[face[f : f + 2 * size]] = vertex[even.reshape(-1, 3)]
    indices.tofile(path / "triangles.u32")
    return vertex, face


def run(path, n, exe):
    vs, fs = build(path, n)
    times = {}

    def measure(name, call):
        start = perf_counter_ns()
        value = call()
        times.setdefault(name, []).append((perf_counter_ns() - start) / 1000)
        return value

    with PolykeelSession(exe) as pk:
        measure("prepare", lambda: pk.load_mesh(path / "positions.f64", path / "triangles.u32"))
        f = Sel.faces
        base = (n + 1) ** 2
        v0, v1 = int(vs[0]), int(vs[base])
        box = f.bounds([0, 0, -2], [1, 1, 2]) & f.normal("z", within=20) & f.area(0.49, 0.55)
        origin = (f.island(vertex=v0) & box).expect(2)
        detached = f.island(vertex=v1)
        island_ids = sorted(map(int, fs[2 * n * n :]))
        first = sorted(map(int, fs[:2]))

        def ids(q):
            return pk.select("mesh", q)["selections"][0]["indices"]

        assert ids((detached & box).expect(2)) == sorted(map(int, fs[2 * n * n : 2 * n * n + 2]))
        wire = tuple(map(int, vs[-5:-3]))
        tri = list(map(int, vs[-3:]))
        for i in range(100):
            x, y = [32 + j * 2 * ((n - 72) // 20) for j in (i % 10, i // 10)]

            def diagonal(dy, dx):
                a = (n + 1) * (y + dy) + x + dx
                return (int(vs[a]), int(vs[a + n + 2]))

            edge = diagonal(0, 0)
            face = int(fs[2 * (n * y + x + 4)])
            remove_edge = diagonal(6, 4)
            remove_vertex = int(vs[(n + 1) * (y + 8) + x + 8])
            remove_face = int(fs[2 * (n * (y + 6) + x)])
            new = measure("add_vertex", lambda: pk.edit_mesh().add_vertex([2, 2, 5]).commit())
            added_vertex = new["extensions"]["indexed"]["next_vertex"] - 1
            measure("add_edge", lambda: pk.edit_mesh().add_edge(*wire).commit())
            new = measure("add_face", lambda: pk.edit_mesh().add_face(tri).commit())
            added_face = new["extensions"]["indexed"]["next_face"] - 1
            measure("delete_face", lambda: pk.edit_mesh().delete_face(added_face).commit())
            measure("delete_edge", lambda: pk.edit_mesh().delete_edge(wire).commit())
            measure("delete_vertex", lambda: pk.edit_mesh().delete_vertex(added_vertex).commit())
            measure("subdivide_edge", lambda: pk.edit_mesh().subdivide_edge(edge).commit())
            measure("subdivide_face", lambda: pk.edit_mesh().subdivide_face(face).commit())
            measure(
                "delete_interior_face", lambda: pk.edit_mesh().delete_face(remove_face).commit()
            )
            measure(
                "delete_interior_edge",
                lambda: pk.edit_mesh().delete_edge(remove_edge, cascade=True).commit(),
            )
            measure(
                "delete_interior_vertex",
                lambda: pk.edit_mesh().delete_vertex(remove_vertex, cascade=True).commit(),
            )
            assert measure("island_box", lambda: ids(origin)) == first
            assert measure("medium_island", lambda: ids(detached)) == island_ids
        info = pk.query("mesh")["indexed"]
        assert info["vertices"] == len(vs) + 300 and info["loose_edges"] == 0
        # Each edge cut contributes two export triangles, each face cut six.
        # Remove one triangle, two at a diagonal and eight around an even vertex.
        assert info["triangles"] == len(fs) - 300 and info["faces"] == len(fs) - 800
        return dict(n=n, seed=SEED, triangles=len(fs), final=info, us=times)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("size", type=int)
    parser.add_argument("output", type=Path)
    parser.add_argument("--exe", type=Path)
    args = parser.parse_args()
    with TemporaryDirectory(dir=args.output.parent) as tmp:
        data = run(Path(tmp), args.size, args.exe)
    args.output.write_text(json.dumps(data, indent=1), encoding="utf-8")
    for k, v in data["us"].items():
        print(k, len(v), sorted(v)[(len(v) - 1) // 2], max(v))
