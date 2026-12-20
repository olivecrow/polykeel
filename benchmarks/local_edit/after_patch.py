"""Exercise small queries after thousands of neighboring faces have changed."""

import argparse
import json
from pathlib import Path
import sys
from time import perf_counter_ns

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "sdk/python"))
from polykeel import PolykeelSession, Sel


def run(folder, n, width, samples, exe):
    assert n >= max(width + 64, 128) and 2 <= width < n - 64 and 1 <= samples <= 100
    traces = {}

    def timed(name, call):
        t = perf_counter_ns()
        result = call()
        elapsed = (perf_counter_ns() - t) / 1000
        traces.setdefault(name, []).append(elapsed)
        return result

    with PolykeelSession(exe) as pk:
        f, e, v = Sel.faces, Sel.edges, Sel.vertices
        timed("prepare", lambda: pk.load_mesh(folder / "positions.f64", folder / "triangles.u32"))
        base = (n + 1) ** 2
        # Add one right angle and one short wire as unique positive hits.
        (
            pk.edit_mesh()
            .add_vertex([0, 0, 4])
            .add_vertex([0.25, 0, 2])
            .add_edge(base + 3, base + 9)
            .add_face([base + 5, base + 6, base + 7])
            .add_face([base + 6, base + 5, base + 8])
            .commit()
        )

        def select(name, query, count):
            result = timed(name, lambda: pk.select("mesh", query))
            assert result["count"] == count, (name, result["count"], count)
            return result["selections"][0]["indices"] if count else []

        def properties(stage):
            wire = pk.select("mesh", e.between(base + 3, base + 9))["selections"][0]["indices"]
            fold = pk.select("mesh", e.between(base + 5, base + 6))["selections"][0]["indices"]
            for _ in range(samples):
                assert select("short_wire_" + stage, e.length(max=0.4), 1) == wire
                assert select("sharp_fold_" + stage, e.sharp(35), 1) == fold
            print("Checked edge properties", stage, flush=True)

        properties("before")
        local = f.bounds([16, 16, 0], [16 + width, 16 + width, 0])
        timed(
            "refine",
            lambda: pk.edit_mesh().subdivide_selected(local.expect(2 * width * width)).commit(),
        )
        info = pk.query("mesh")["indexed"]
        assert info["triangles"] == 2 * n * n + 3 + 6 * width * width + 4 * width
        properties("after")
        box = (
            f.island(vertex=0) & f.bounds([0, 0, 0], [1, 1, 0]) & f.normal("z") & f.area(0.49, 0.51)
        )
        for i in range(samples):
            a = (n + 1) * (width + 32 + i // 25 * 3) + (i % 25 * 4) + 1
            timed("cut", lambda: pk.edit_mesh().subdivide_edge((a, a + n + 2)).commit())
            assert select("box_outside", box, 2) == [0, 1]
            select("box_inside", f.bounds([17, 17, 0], [18, 18, 0]), 8)
            assert select("nearest_outside", f.nearest([0.65, 0.3, 0]), 1) == [0]
            select("nearest_inside", f.nearest([17.4, 17.5, 0]), 1)
            select("grow", f.indices(0).grow(1), 3)
            select("rare_area", f.area(max=0.1), 0)
            select("rare_sides", f.sides(6), 0)
            assert select("endpoint_pair", e.between(0, 1), 1) == [0]
            select("near_vertices", v.near([0, 0, 0], 0.1), 2)
        final = pk.query("mesh")["indexed"]
        assert final["triangles"] == info["triangles"] + 2 * samples
        return dict(n=n, width=width, after_patch=info, final=final, us=traces)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("n", type=int)
    parser.add_argument("output", type=Path)
    parser.add_argument("--width", type=int, default=64)
    parser.add_argument("--samples", type=int, default=100)
    parser.add_argument("--exe", type=Path)
    args = parser.parse_args()
    result = run(args.folder, args.n, args.width, args.samples, args.exe)
    args.output.write_text(json.dumps(result, indent=1), encoding="utf-8")
    for name, values in result["us"].items():
        print(name, len(values), sorted(values)[(len(values) - 1) // 2], max(values))
