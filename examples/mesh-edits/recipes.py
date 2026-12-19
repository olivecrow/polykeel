"""Write five small scene files to a new directory, or build them in memory."""
import math
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "sdk/python"))
from polykeel import PolykeelSession, Scene, Sel


def strip(scene):
    points = [(x, 0, i / 2) for i in range(5) for x in (-.2, .2)]
    quads = [[a, a + 2, a + 3, a + 1] for a in range(0, 8, 2)]
    return scene.poly_build("strip", points, quads, face_tags=[["start"], [], [], []])


def bend():
    scene = Scene("Bend")
    strip(scene).uv_project(method="planar", axis="+Y").curve_deform(
        [(0, 0, 0), (0, 0, 1), (1, 0, 1)], axis="+Z", source=(0, 2))
    return scene


def ribbon():
    scene = Scene("Ribbon")
    ramp = scene.plane("ramp", [2, 2]).scale([1.5, 1, .8]).rot_deg(0, 0, 20).at(3, 0, 1)
    points = [(-.5, 0, -.1), (-.5, 0, .1), (.5, 0, -.1), (.5, 0, .1),
              (1.5, 0, -.1), (1.7, 0, .1)]
    band = scene.poly_build("band", points, [[0, 1, 3, 2], [2, 3, 5, 4]]).at(3, 2, 1)
    selected = Sel.vertices.world_bounds([2, 1, 0], [4.6, 3, 2]).expect(5)
    band.project_vertices(selected, ramp, direction="-Y", max_distance=3,
                          normal_offset=.02, keep_on_miss=True)
    return scene


def grow():
    scene = Scene("Grow")
    scene.material("accent", [.9, .3, .1])
    region = Sel.faces.tag("start").grow(steps=1).expect(2)
    strip(scene).material_override(region, "accent")
    return scene


def bridge():
    scene = Scene("Bridge")
    scene.material("side", [.2, .5, .8])
    ring = [(round(math.cos(i * math.pi / 4), 8), round(math.sin(i * math.pi / 4), 8))
            for i in range(8)]
    points = [(x, y, z) for z in (0, 1) for x, y in ring]
    bottom, top = list(range(8)), list(range(8, 16))
    shell = scene.poly_build("shell", points, [bottom[::-1], top])
    shell.uv_project().bridge_loops(bottom, [10, 9, 8, 15, 14, 13, 12, 11],
                                    offset=2, reverse=True, material="side", tag="join")
    return scene


def bisect():
    scene = Scene("Bisect")
    scene.material("cut", [.8, .6, .25])
    scene.box("block", 1).uv_project().bisect(
        [.5, 0, 0], "+X", space="local", cap=True, cap_material="cut", tag="sawn")
    return scene


RECIPES = (bend, ribbon, grow, bridge, bisect)


if __name__ == "__main__":
    if len(sys.argv) == 2:
        folder = Path(sys.argv[1])
        folder.mkdir(parents=True)
        for recipe in RECIPES:
            recipe().save(folder / f"{recipe.__name__}.json")
    elif len(sys.argv) == 1:
        with PolykeelSession() as pk:
            for recipe in RECIPES:
                pk.load_inline(recipe())
                result = pk.build()
                print(recipe.__name__, result["total_triangles"], "triangles",
                      result.get("projection", ""))
    else:
        raise SystemExit("Usage: python examples/mesh-edits/recipes.py [new-directory]")
