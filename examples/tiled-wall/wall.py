"""Two wall skins with coping, open ends and a shared physical tile frame."""

import argparse
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "sdk/python"))
from polykeel import PolykeelSession, Scene, Sel, TileMapping, check_glb


def panel(scene, name, width, x):
    w = width
    points = [(0, 0, 0), (w, 0, 0), (w, 2, 0), (0, 2, 0), (w, 2, -0.2), (0, 2, -0.2)]
    return scene.poly_build(name, points, [[0, 1, 2, 3], [3, 2, 4, 5]]).at(x, 0, 0)


def wall(space="world", shift=0, rotate_deg=0, albedo=None):
    scene = Scene("TiledWall")
    scene.material("brick", [0.68, 0.32, 0.2], albedo=albedo)
    scene.material("coping", [0.55, 0.54, 0.5])
    tile = TileMapping(
        tile_size=1,
        origin=(0.125, 0.375, -0.25),
        space=space,
        rotate_deg=rotate_deg,
        offset=(0.5, 0.25),
    )
    for name, width, x in [("short", 3, 0), ("long", 6, 3)]:
        part = panel(scene, name, width, x + shift)
        tile.apply(part, "brick", overrides=[(Sel.faces.top().expect(1), "coping")])
    return scene


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new output directory")
    parser.add_argument("tile", type=Path, nargs="?", help="brick albedo PNG")
    args = parser.parse_args()
    dest = args.output.resolve()
    if dest.exists():
        parser.error(f"choose a new output directory, {dest} exists")
    if args.tile and not args.tile.is_file():
        parser.error(f"missing tile file {args.tile}")
    texture = args.tile.resolve() if args.tile else None
    dest.mkdir(parents=True)
    path = wall(albedo=texture).save(dest / "scene.json")
    with PolykeelSession() as pk:
        pk.load_path(path)
        glb = pk.compile(dest)["geometry_path"]
    audit = check_glb(glb, scene=path, require_uv="uv0", allow_open=["short", "long"])
    if not audit["passed"]:
        raise RuntimeError(audit["diagnostics"])
    print(glb, audit["result"]["cost"])
