"""Run from the repository root with an output scene path."""
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "sdk/python"))
from polykeel import PolykeelSession, Scene


def post_positions(pk):
    path = [(0, 0, 0), (1, 0, 0), (1, 0, 4)]
    return pk.sample_path(path, spacing=1.5, orientation="upright", forward="+Z")


def fence(placements):
    scene = Scene("Fence")
    post = scene.box("post", [.12, 1.2, .08], center=[0, .6, 0])
    post.place_instances(placements)
    return scene


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Usage: python examples/path-fence/fence.py fence.json")
    with PolykeelSession() as pk:
        posts = post_positions(pk)
    fence(posts).save(sys.argv[1])
    print(f"{len(posts)} posts")
