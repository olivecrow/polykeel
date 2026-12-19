"""Small, independent LOD0 recipes. Run from any directory with a built CLI."""

import argparse
import math
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "sdk/python"))
from polykeel import PolykeelSession, Scene, Sel, TileMapping, check_glb

PIVOT = (0.25, 0, 0)


def bar(scene, name, height=2, segments=8):
    """A closed rectangular post, bent only at authored cross sections."""
    section = [(-0.1, -0.05), (0.1, -0.05), (0.1, 0.05), (-0.1, 0.05)]
    points = [
        (PIVOT[0] + x, height * j / segments, z) for j in range(segments + 1) for x, z in section
    ]
    faces = [[0, 1, 2, 3]]
    for j in range(segments):
        for k in range(4):
            a, b = 4 * j + k, 4 * j + (k + 1) % 4
            faces.append([a, a + 4, b + 4, b])
    faces.append([4 * segments + i for i in (3, 2, 1, 0)])
    return (
        scene.poly_build(name, points, faces)
        .hard_edges(Sel.edges.sharp(45))
        .weighted_normals()
        .uv_project()
    )


def canopy():
    scene = Scene("CanopyBracket")
    bar(scene, "elbow", math.pi / 2).bend(
        90, axis="y", toward="x", pivot=PIVOT, interval=(0, math.pi / 2)
    )
    return scene


def column():
    scene = Scene("StoneColumn")
    bar(scene, "column", segments=1).taper(0.5, axis="y", pivot=PIVOT, interval=(0, 2))
    return scene


def fin():
    scene = Scene("Sunshade")
    bar(scene, "fin").twist(90, axis="y", pivot=PIVOT, interval=(0, 2))
    return scene


def ramp():
    scene = Scene("StuddedRamp")
    points = [(x, 0, z) for x in (-1, 0, 1, 2) for z in (-1, 1)]
    panel = scene.poly_build(
        "deck",
        points,
        [[a, a + 1, a + 3, a + 2] for a in (0, 2, 4)],
        face_tags=[["grip"], ["grip"], ["clear"]],
    )
    scene.material("stone", (0.3, 0.32, 0.35)).material("steel", (0.7, 0.72, 0.75), metallic=0.8)
    panel.scale([1.5, 1, 0.75]).rot_deg(0, 0, 15).at(3, 1, 0)
    TileMapping().apply(panel, "stone")
    return scene


def studs(pk):
    scene = ramp()
    pk.load_inline(scene)
    points = pk.scatter_surface(
        "deck",
        faces=Sel.faces.tag("grip").expect(2),
        density=4,
        seed=42,
        min_distance=0.25,
        scale=(0.8, 1.2),
        rotation_deg=(-30, 30),
    )
    if points.shortfall or not points:
        raise ValueError("reduce density or minimum distance")
    stud = scene.box("stud", [0.05, 0.02, 0.05], min=(-0.025, 0, -0.025))
    TileMapping(space="local").apply(stud, "steel").place_instances(points)
    return scene


def pilaster():
    scene = Scene("Pilaster")
    # Split the four side faces at 0.5 m to support a later change of profile.
    bar(scene, "shaft", segments=1).loop_cut((0, 4), 0.25)
    return scene


def trim_source(*, clean=False):
    scene = Scene("WindowTrim")
    # Two coplanar triangles with a duplicated diagonal and an unused vertex.
    points = [(0, 0, 0), (2, 0, 0), (0, 0.2, 0), (2, 0.2, 0), (2, 0, 0), (0, 0.2, 0), (0, 0, 1)]
    trim = scene.poly_build("trim", points, [[0, 1, 2], [4, 3, 5]])
    trim.uv_project(method="planar", axis="+Z")
    if clean:
        trim.cleanup()
    return scene


def trim():
    return trim_source(clean=True)


def cladding_source(gap=0.003):
    """Return a folded corner and a smaller repair plate, offset in X and Z."""
    scene = Scene("CornerRepair")
    scene.material("brick", (0.8, 0.28, 0.15)).material("metal", (0.5, 0.52, 0.55))
    faces = [[0, 1, 2, 3], [1, 4, 5, 2]]
    base = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0), (1, 0, -1), (1, 1, -1)]
    donor = scene.poly_build("wall", base, faces).material("brick")
    donor.material_override(Sel.faces.role("face.1").expect(1), "metal")
    donor.scale((2, 1, 1.5)).rot_deg(0, 28, 15).at(3, 1, 4).uv_project()
    # Both use the same rotated frame but different local coordinates and scales.
    plate = [
        (0.25, 0.2, 0),
        (1, 0.2, 0),
        (1, 0.8, 0),
        (0.25, 0.8, 0),
        (1, 0.2, -0.6),
        (1, 0.8, -0.6),
    ]
    local = [(4 * x + 2 * gap, y / 2, 0.75 * z + gap / 2) for x, y, z in plate]
    receiver = scene.poly_build("patch", local, faces)
    receiver.scale((0.5, 2, 2)).rot_deg(0, 28, 15).at(3, 1, 4)
    receiver.smooth(150).uv_project("keep").uv_project("uv0", tile_size=2)
    return scene, receiver


def cladding():
    scene, patch = cladding_source()
    patch.transfer_surface("wall", max_distance=0.005, uv_channels=["uv0"], materials=True)
    return scene


RECIPES = (canopy, column, fin, studs, pilaster, trim, cladding)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new output directory")
    args = parser.parse_args()
    dest = args.output.resolve()
    if dest.exists():
        parser.error(f"choose a new output directory, {dest} exists")
    dest.mkdir(parents=True)
    openings = {studs: ["deck"], trim: ["trim"], cladding: ["wall", "patch"]}
    with PolykeelSession() as pk:
        for recipe in RECIPES:
            scene = recipe(pk) if recipe is studs else recipe()
            path = scene.save(dest / (recipe.__name__ + ".json"))
            pk.load_path(path)
            glb = pk.compile(dest)["geometry_path"]
            result = check_glb(
                glb, scene=path, require_uv="uv0", allow_open=openings.get(recipe, [])
            )
            if not result["passed"]:
                raise RuntimeError(result["diagnostics"])
            print(path.name, result["result"]["cost"]["placed_triangles"], glb)
