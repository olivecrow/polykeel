"""Four bollards, one stored mesh. Inspect a completed failing budget check."""

import argparse
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "sdk/python"))
from polykeel import PolykeelSession, Scene, TileMapping, check_glb


def posts():
    scene = Scene("Bollards")
    post = TileMapping(space="local").apply(scene.box("post", [0.2, 1, 0.2]))
    for x in (1, 2, 3):
        post.instance_at((x, 0, 0))
    return scene


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new output directory")
    args = parser.parse_args()
    dest = args.output.resolve()
    if dest.exists():
        parser.error(f"choose a new output directory, {dest} exists")
    dest.mkdir(parents=True)
    scene = posts().save(dest / "scene.json")
    with PolykeelSession() as pk:
        pk.load_path(scene)
        path = pk.compile(dest)["geometry_path"]
    budgets = {"placed_triangles": 47}
    job = dict(
        interface_version=1,
        request_id="verify-posts",
        inputs=dict(scene=scene.name, glb=Path(path).relative_to(dest).as_posix()),
        params=dict(require_uv=["uv0"], budgets=budgets),
    )
    (dest / "budget.json").write_text(json.dumps(job, indent=2) + "\n", encoding="utf-8")
    result = check_glb(
        path, scene=scene, require_uv="uv0", budgets=budgets, output_dir=dest / "details"
    )
    print(path, result["result"]["cost"])
    print(result["passed"], result["diagnostics"])
