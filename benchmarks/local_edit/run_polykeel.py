"""Measure real Python -> stdio -> kernel -> Python latency in microseconds."""

import argparse
import json
import math
from pathlib import Path
import sys
from time import perf_counter_ns as clock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "sdk/python"))
from polykeel import PolykeelSession, Sel


def memory(proc):
    if sys.platform != "win32":
        return None
    import ctypes as c
    from ctypes import wintypes as w

    class Counters(c.Structure):
        _fields_ = [
            ("cb", w.DWORD),
            ("faults", w.DWORD),
            ("peak", c.c_size_t),
            ("current", c.c_size_t),
            ("other", c.c_size_t * 6),
        ]

    get = c.WinDLL("psapi", use_last_error=True).GetProcessMemoryInfo
    get.argtypes = [w.HANDLE, c.POINTER(Counters), w.DWORD]
    get.restype = w.BOOL
    info = Counters()
    info.cb = c.sizeof(info)
    if not get(int(proc._handle), c.byref(info), info.cb):
        raise c.WinError(c.get_last_error())
    return dict(working_set_bytes=info.current, peak_working_set_bytes=info.peak)


def run(folder, n, samples, mixed):
    raw = {}

    def timed(key, fn):
        start = clock()
        result = fn()
        raw.setdefault(key, []).append((clock() - start) / 1000)
        return result

    base = (n + 1) ** 2
    tris = 2 * n * n + 1
    with PolykeelSession(
        ROOT / "target/release" / ("polykeel.exe" if sys.platform == "win32" else "polykeel")
    ) as pk:
        timed("prepare", lambda: pk.load_mesh(folder / "positions.f64", folder / "triangles.u32"))
        assert pk.query("mesh")["indexed"]["triangles"] == tris

        def region():
            predicate = (
                Sel.faces.island(face=0)
                & Sel.faces.bounds([0, 0, -0.1], [1, 1, 0.1])
                & Sel.faces.normal("z")
                & Sel.faces.area(0.49, 0.51)
            ).expect(2)
            r = pk.select("mesh", predicate)
            assert r["selections"][0]["indices"] == [0, 1]

        for _ in range(samples):
            timed("island_box", region)

        def pick(i):
            picked = pk.select("mesh", Sel.faces.nearest([i + 0.7, 0.3, 0]).expect(1))
            assert picked["selections"][0]["indices"] == [2 * i]

        for i in range(samples):
            timed("nearest", lambda: pick(i % n))

        def detached():
            result = pk.select("mesh", Sel.faces.island(face=tris - 1).expect(1))
            assert result["selections"][0]["indices"] == [tris - 1]

        for _ in range(samples):
            timed("detached_island", detached)
        for i in range(samples):
            v = base + 8 + i
            timed("add_vertex", lambda: pk.edit_mesh().add_vertex([0, 0, 4]).commit())
            timed("add_edge", lambda: pk.edit_mesh().add_edge(base + 3, base + 4).commit())
            result = timed(
                "add_face", lambda: pk.edit_mesh().add_face([base + 5, base + 6, base + 7]).commit()
            )
            added = result["extensions"]["indexed"]
            assert added["triangles"] == tris + 1 and added["next_vertex"] == v + 1
            timed("delete_face", lambda: pk.edit_mesh().delete_face(f"f:{tris + i}").commit())
            timed(
                "delete_edge",
                lambda: pk.edit_mesh().delete_edge(Sel.edges.between(base + 3, base + 4)).commit(),
            )
            timed("delete_vertex", lambda: pk.edit_mesh().delete_vertex(f"v:{v}").commit())
            if i < mixed:
                timed("island_after_edit", region)
        assert pk.query("mesh")["indexed"]["vertices"] == base + 8
        for i in range(samples):
            # Disjoint interior patches. No sample touches the query box or
            # previously refined cells. The edge is the diagonal of its cell.
            x, y = 4 + (i % 10) * 5, 4 + (i // 10) * 5
            a = (n + 1) * y + x
            f = 2 * (n * y + x + 2)
            timed("subdivide_edge", lambda: pk.edit_mesh().subdivide_edge((a, a + n + 2)).commit())
            timed("subdivide_face", lambda: pk.edit_mesh().subdivide_face(f).commit())
            if i < mixed:
                timed("island_after_split", region)
        split = pk.query("mesh")["indexed"]
        assert split["triangles"] == tris + 8 * samples, split
        assert split["vertices"] == base + 8 + 4 * samples, split

        def by_area():
            r = pk.select("mesh", Sel.faces.area(max=0.125).expect(4 * samples))
            assert len(r["selections"][0]["indices"]) == 4 * samples

        for _ in range(samples):
            timed("small_faces", by_area)
        if n >= 128:
            for i in range(samples):
                x, y = 4 + (i % 10) * 5, 64 + (i // 10) * 5
                a = (n + 1) * y + x + 2
                v = (n + 1) * (y + 2) + x + 4
                timed(
                    "delete_interior_face",
                    lambda: pk.edit_mesh().delete_face(f"f:{2 * (n * y + x)}").commit(),
                )
                timed(
                    "delete_interior_edge",
                    lambda: (
                        pk.edit_mesh()
                        .delete_edge(Sel.edges.between(a, a + n + 2), cascade=True)
                        .commit()
                    ),
                )
                timed(
                    "delete_interior_vertex",
                    lambda: pk.edit_mesh().delete_vertex(f"v:{v}", cascade=True).commit(),
                )
                if i < mixed:
                    timed("island_after_delete", region)
        final = pk.query("mesh")["indexed"]
        if n >= 128:
            assert final["triangles"] == tris - samples, final
            assert final["vertices"] == base + 8 + 3 * samples, final
        else:
            assert final == split
        usage = memory(pk._proc)
    return dict(size=n, triangles=tris, final=final, memory=usage, us=raw)


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("folder", type=Path)
    p.add_argument("n", type=int)
    p.add_argument("output", type=Path)
    p.add_argument("--samples", type=int, default=100)
    p.add_argument("--mixed", type=int, default=100)
    args = p.parse_args()
    data = run(args.folder, args.n, args.samples, args.mixed)
    args.output.write_text(json.dumps(data, indent=1), encoding="utf-8")
    for k, values in data["us"].items():
        print(
            k,
            len(values),
            *(round(sorted(values)[math.ceil(q * len(values)) - 1], 3) for q in (0.5, 0.95, 1)),
        )
