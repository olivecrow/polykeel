"""One end-to-end geometry check. Run separately from the latency samples."""

import argparse
import json
from pathlib import Path
import sys
from time import perf_counter

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "sdk/python"))
from polykeel import PolykeelSession, Sel


def verify(files, n):
    base = (n + 1) ** 2
    tris = 2 * n * n + 1
    vertices = np.memmap(files["positions"], dtype="<f8", mode="r").reshape(-1, 3)
    indices = np.memmap(files["triangles"], dtype="<u4", mode="r").reshape(-1, 3)
    wires = np.fromfile(files["edges"], dtype="<u4")
    assert vertices.shape == (base + 11, 3)
    assert indices.shape == (tris + 2, 3)
    # One original vertex was removed before these wire endpoints.
    assert wires.tolist() == [base + 2, base + 3]
    assert vertices[wires].tolist() == [[0.0, 0.0, 2.0], [1.0, 0.0, 2.0]]
    assert vertices[base + 7].tolist() == [10.5, 10.5, 0.0]
    double_area = 0.0
    for start in range(0, len(indices), 262144):
        batch = indices[start : start + 262144]
        assert int(batch.max()) < len(vertices)
        xyz = vertices[batch]
        assert (xyz[:, :, 2] == 0).all()
        a, b, c = xyz[:, 0], xyz[:, 1], xyz[:, 2]
        ab, ac = b - a, c - a
        cross = ab[:, 0] * ac[:, 1] - ab[:, 1] * ac[:, 0]
        assert (cross > 0).all(), "zero-area or flipped triangle"
        double_area += cross.sum()
    # All cuts are linear. Only removing an interior vertex loses area.
    assert double_area == tris - 6, double_area
    return double_area


def main(folder, n, output):
    assert n >= 64
    base = (n + 1) ** 2
    tris = 2 * n * n + 1
    with PolykeelSession() as pk:
        pk.load_mesh(folder / "positions.f64", folder / "triangles.u32")
        a = (n + 1) * 10 + 10
        v = (n + 1) * 32 + 42
        pk.edit_mesh().subdivide_edge((a, a + n + 2)).subdivide_face(2 * (n * 16 + 18)).commit()
        pk.edit_mesh().delete_vertex(f"v:{v}", cascade=True).add_edge(base + 3, base + 4).commit()
        before = pk.query("mesh")["indexed"]
        assert before["vertices"] == base + 11 and before["triangles"] == tris + 2
        t = perf_counter()
        files = pk.save_mesh(output)
        save = perf_counter() - t
        assert json.loads((output / "indexed.json").read_text(encoding="utf-8")) == files
    double_area = verify(files, n)
    with PolykeelSession() as pk:
        t = perf_counter()
        pk.load_mesh(files["positions"], files["triangles"], edges=files["edges"])
        reload = perf_counter() - t
        after = pk.query("mesh")["indexed"]
        for key in ["vertices", "triangles", "loose_edges"]:
            assert after[key] == before[key]
        assert after["faces"] == before["triangles"]
        f, e = Sel.faces, Sel.edges
        pk.select("mesh", (f.island(vertex=0) & f.bounds([0, 0, 0], [1, 1, 0])).expect(2))
        pk.select("mesh", (e.loose() & e.between(base + 2, base + 3)).expect(1))
        pk.select("mesh", f.island(vertex=base - 1).expect(1))
        pk.select("mesh", Sel.vertices.near([42, 32, 0], 0).expect(0))
        pk.select("mesh", Sel.vertices.near([10.5, 10.5, 0], 0).expect(1))
    print(
        json.dumps(
            dict(
                n=n,
                triangles=tris,
                reloaded=after,
                double_area=double_area,
                save_seconds=save,
                reload_seconds=reload,
            ),
            indent=2,
        )
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("n", type=int)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    main(args.folder, args.n, args.output)
