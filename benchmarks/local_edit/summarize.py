"""Verify each trace and emit nearest-rank percentiles, in microseconds."""

import argparse
import csv
import json
import math
from pathlib import Path

COMMON = (
    "island_box",
    "add_vertex",
    "add_edge",
    "add_face",
    "delete_vertex",
    "delete_edge",
    "delete_face",
    "delete_interior_vertex",
    "delete_interior_edge",
    "delete_interior_face",
    "subdivide_edge",
    "subdivide_face",
)
DENSE = ("add_vertex", "delete_vertex", "delete_interior_face", "subdivide_edge")
MIXED = ("island_after_edit", "island_after_split", "island_after_delete")
EXTRAS = ("nearest", "detached_island", "small_faces")
WIDE = (
    "box_id",
    "box_area",
    "box_length",
    "box_nearest",
    "length_nearest",
    "box_island",
    "mixed_union",
)
PATCH = (
    "prepare",
    "short_wire_before",
    "sharp_fold_before",
    "refine",
    "short_wire_after",
    "sharp_fold_after",
    "cut",
    "box_outside",
    "box_inside",
    "nearest_outside",
    "nearest_inside",
    "grow",
    "rare_area",
    "rare_sides",
    "endpoint_pair",
    "near_vertices",
)


def verify(path):
    result = json.loads(path.read_text(encoding="utf-8"))
    group, size = path.stem.rsplit("-", 1)
    if group == "dense" and size in ("before", "after"):
        if set(result) != set(DENSE):
            raise ValueError(f"{path}: invalid compatibility trace")
        return 8193, path.stem, result, DENSE
    if group in ("shuffled", "shuffled-before"):
        n, data, final = result["n"], result["us"], result["final"]
        tris = 2 * n**2 + 512
        count = len(data["add_vertex"])
        order = ("prepare",) + COMMON + ("medium_island",)
        if (
            int(size) != n
            or set(data) != set(order)
            or result["seed"] != 8135
            or tris != result["triangles"]
            or final["triangles"] != tris - 3 * count
            or final["vertices"] != (n + 1) ** 2 + 17**2 + 5 + 3 * count
            or final["faces"] != tris - 8 * count
            or final["loose_edges"] != 0
        ):
            raise ValueError(f"{path}: invalid shuffled grid trace")
        return tris, group, data, order
    if group in ("wide", "wide-before"):
        n, data, final = result["n"], result["us"], result["final"]
        tris = 2 * n**2 + 1
        if (
            int(size) != n
            or set(data) != set(WIDE)
            or final["triangles"] != tris + 1
            or final["vertices"] != (n + 1) ** 2 + 13
            or final["loose_edges"] != 1
        ):
            raise ValueError(f"{path}: invalid wide search trace")
        return tris, group, data, WIDE
    if group in ("patch", "patch-uncached", "patch-deferred"):
        n, width, data = result["n"], result["width"], result["us"]
        if int(size) != n or not 2 <= width < n - 64 or set(data) != set(PATCH):
            raise ValueError(f"{path}: invalid local refinement trace")
        tris = 2 * n**2 + 1
        refined = tris + 2 + 6 * width**2 + 4 * width
        for key, cuts in (("after_patch", 0), ("final", len(data["cut"]))):
            counts = result[key]
            if (
                counts["triangles"] != refined + 2 * cuts
                or counts["faces"] != tris + 2 + 6 * width**2
                or counts["vertices"] != (n + 1) ** 2 + 10 + 3 * width**2 + 2 * width + cuts
                or counts["loose_edges"] != 1
            ):
                raise ValueError(f"{path}: unexpected refinement counts in {key}")
        return tris, group, data, PATCH
    if group not in ("core", "sdk", "blender", "three") or int(size) < 128:
        raise ValueError(f"{path}: invalid trace name or missing interior edits")
    n = result["size"]
    data = result["us"]
    tris = 2 * n**2 + 1
    count = len(data["add_vertex"])
    if int(size) != n or result["triangles"] != tris:
        raise ValueError(f"{path}: mismatched fixture")
    final = result["final"]
    expected = {"vertices": (n + 1) ** 2 + 8 + 3 * count, "triangles": tris - count}
    if group != "three":
        expected["faces"] = tris - 6 * count
    if group in ("core", "sdk"):
        expected.update(
            loose_edges=0, next_vertex=(n + 1) ** 2 + 8 + 5 * count, next_face=tris + 4 * count
        )
    if any(final[key] != value for key, value in expected.items()):
        raise ValueError(f"{path}: expected {expected}, received {final}")
    order = ("prepare",) + COMMON
    if group in ("core", "sdk"):
        order += MIXED
    if group == "sdk":
        order += EXTRAS
    if set(order) != set(data):
        raise ValueError(f"{path}: unexpected operations {set(order) ^ set(data)}")
    return tris, group, data, order


def summarize(path):
    tris, group, data, order = verify(path)
    runs = len(data[next(name for name in order if name not in ("prepare", "refine"))])
    for key in order:
        times = sorted(data[key])
        n = len(times)
        if any(t < 0 or not math.isfinite(t) for t in times):
            raise ValueError(f"{path}: invalid samples for {key}")
        row = (tris, group, key, n)
        if key in ("prepare", "refine"):
            if n != 1:
                raise ValueError(f"{path}: expected one {key} measurement")
            yield (*row, "", "", "", round(times[0], 3))
        else:
            if n < 100 or n != runs:
                raise ValueError(f"{path}: incomplete {key} sample count {n}")
            values = (round(times[math.ceil(q * n) - 1], 3) for q in (0.50, 0.95, 1))
            yield (*row, *values, "")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("results", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    files = sorted(args.results.glob("*.json"))
    if not files:
        parser.error("no input traces")
    rows = [row for file in files for row in summarize(file)]
    rows.sort(key=lambda row: row[:2])
    with args.output.open("w", encoding="utf-8", newline="") as out:
        writer = csv.writer(out, lineterminator="\n")
        writer.writerow(
            ("triangles", "tool", "operation", "n", "p50_us", "p95_us", "max_us", "single_us")
        )
        writer.writerows(rows)
    print(
        f"Validated {len(files)} traces, {len(rows)} series and {sum(row[3] for row in rows)} observations"
    )


if __name__ == "__main__":
    main()
