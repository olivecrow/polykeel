"""Large search boxes with very small results. Measure actual SDK round trips."""

import argparse
import json
from pathlib import Path
import sys
from time import perf_counter_ns

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "sdk/python"))
from polykeel import PolykeelSession, Sel


def run(folder, n, exe, samples=100):
    assert n >= 128
    f, e = Sel.faces, Sel.edges
    first = (n + 1) ** 2 + 8
    tris = 2 * n**2 + 1
    lo, hi = [0, 0, -1], [n, n, 1]
    box = f.bounds(lo, hi)
    traces = {}
    with PolykeelSession(exe) as pk:
        pk.load_mesh(folder / "positions.f64", folder / "triangles.u32")
        edit = pk.edit_mesh()
        for point in [(0, 0, 0.5), (0.03, 0, 0.5), (1, 1, 0.5), (1.25, 1, 0.5), (1, 1.25, 0.5)]:
            edit.add_vertex(point)
        edit.add_edge(first, first + 1).add_face([first + 2, first + 3, first + 4]).commit()
        wire = pk.select("mesh", e.between(first, first + 1))["selections"][0]["indices"]
        assert len(wire) == 1
        tiny = f.area(max=0.04)
        cases = [
            ("box_id", box & f.indices(0), [0]),
            ("box_area", box & tiny, [tris]),
            ("box_length", e.bounds(lo, hi) & e.length(max=0.1), wire),
            ("box_nearest", box.nearest([0.7, 0.3, 0]), [0]),
            ("length_nearest", e.length(min=0.9).nearest([0.5, 0, 0]), [0]),
            ("box_island", box & f.island(face=tris - 1), [tris - 1]),
            ("mixed_union", f.bounds(lo, [1, 1, 0]) | tiny, [0, 1, tris - 1, tris]),
        ]
        for name, query, expected in cases:
            times = []
            for _ in range(samples):
                start = perf_counter_ns()
                answer = pk.select("mesh", query)
                times.append((perf_counter_ns() - start) / 1000)
                assert answer["selections"][0]["indices"] == expected, (name, answer)
            traces[name] = times
            print(name, len(times), sorted(times)[(len(times) - 1) // 2], max(times), flush=True)
        info = pk.query("mesh")["indexed"]
        assert info["vertices"] == first + 5 and info["triangles"] == tris + 1
        assert info["loose_edges"] == 1
        return dict(n=n, final=info, us=traces)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("n", type=int)
    parser.add_argument("output", type=Path)
    parser.add_argument("--exe", type=Path)
    parser.add_argument("--samples", type=int, default=100)
    args = parser.parse_args()
    result = run(args.folder, args.n, args.exe, args.samples)
    args.output.write_text(json.dumps(result, indent=1), encoding="utf-8")
