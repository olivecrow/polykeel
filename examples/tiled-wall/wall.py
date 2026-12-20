"""Two wall skins with coping, open ends and two material slots."""

import argparse
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "sdk/python"))
from polykeel import PolykeelSession, Scene, Sel, check_glb


def panel(scene, name, width, x):
    w = width
    points = [(0, 0, 0), (w, 0, 0), (w, 2, 0), (0, 2, 0), (w, 2, -0.2), (0, 2, -0.2)]
    return scene.poly_build(name, points, [[0, 1, 2, 3], [3, 2, 4, 5]]).at(x, 0, 0)


def wall(shift=0):
    scene = Scene("TiledWall")
    scene.material("brick", [0.68, 0.32, 0.2])
    scene.material("coping", [0.55, 0.54, 0.5])
    for name, width, x in [("short", 3, 0), ("long", 6, 3)]:
        part = panel(scene, name, width, x + shift)
        part.material("brick").hard_edges(Sel.edges.sharp(30)).weighted_normals()
        part.material_override(Sel.faces.top().expect(1), "coping")
    return scene


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new output directory")
    args = parser.parse_args()
    dest = args.output.resolve()
    if dest.exists():
        parser.error(f"choose a new output directory, {dest} exists")
    dest.mkdir(parents=True)
    path = wall().save(dest / "scene.json")
    with PolykeelSession() as pk:
        pk.load_path(path)
        glb = pk.compile(dest)["geometry_path"]
    audit = check_glb(glb, scene=path, allow_open=["short", "long"])
    if not audit["passed"]:
        raise RuntimeError(audit["diagnostics"])
    print(glb, audit["result"]["cost"])
