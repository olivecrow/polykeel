"""CPU-only fixture. No instances or duplicated grid references.

grid | topology inspected at the junctions, static | two CCW triangles/cell
| no projection or material | 2*n*n + one overlapping detached face, once
"""

from pathlib import Path
import argparse
import numpy as np


def build(root, n):
    root.mkdir(exist_ok=True, parents=True)
    stride = n + 1
    with (root / "positions.f64").open("wb") as pos, (root / "triangles.u32").open("wb") as tri:
        row = np.zeros((stride, 3), dtype="<f8")
        row[:, 0] = np.arange(stride)
        a = np.arange(n, dtype="<u4")
        indices = np.stack([a, a + 1, a + stride + 1, a, a + stride + 1, a + stride], axis=1)
        for y in range(stride):
            row[:, 1] = y
            row.tofile(pos)
            if y < n:
                (indices + y * stride).tofile(tri)
        # Coincident coordinates with different IDs. Five loose vertices for
        # wire and face creation, separated from the grid and from one another.
        np.array(
            [
                [0, 0, 0],
                [1, 0, 0],
                [1, 1, 0],
                [0, 0, 2],
                [1, 0, 2],
                [0, 0, 3],
                [1, 0, 3],
                [1, 1, 3],
            ],
            dtype="<f8",
        ).tofile(pos)
        (stride * stride + np.arange(3, dtype="<u4")).tofile(tri)
    print(root, stride**2 + 8, "vertices", 2 * n * n + 1, "triangles")


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("root", type=Path)
    p.add_argument("size", type=int)
    a = p.parse_args()
    build(a.root, a.size)
