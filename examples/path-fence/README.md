# Repeat rigid posts by distance

From the repository root, build the CLI once and run the [recipe](fence.py) with a fresh scene path.

```sh
cargo build --release -p polykeel-cli
python examples/path-fence/fence.py fence.json
polykeel build fence.json
polykeel compile fence.json --out-dir fence-out --name fence
```

Use `target/release/polykeel` if the executable is outside PATH. The path goes 1 m along +X, then 4 m along +Z. Expect four posts at 0, 1.5, 3 and 4.5 m, one shared mesh and 48 placed triangles. The [saved scene](scene.json) builds without Python.

## Sample first

Check for `sample_path` in `pk.describe()["capabilities"]`. The method returns a tuple without loading or changing a scene. Each `PathPlacement` has `distance` and world XYZ `position` in meters, plus absolute `rotation_xyzw` or `None` to keep the source rotation.

```python
import sys
sys.path.insert(0, "sdk/python")
from polykeel import Scene, PolykeelSession

scene = Scene("Fence")
with PolykeelSession() as pk:
    path = [(0, 0, 0), (1, 0, 0), (1, 0, 4)]
    posts = pk.sample_path(path, count=3)  # 0, 2.5, 5 m
    post = scene.box("post", [.12, 1.2, .08], center=[0, .6, 0])
    post.place_instances(posts)           # returns the part handle

    square = [(0, 0, 0), (1, 0, 0), (1, 0, 1), (0, 0, 1)]
    corners = pk.sample_path(square, closed=True, count=4, orientation="upright")
    bend = dict(kind="cubic_bezier", points=[(0,0,0), (0,0,5), (5,0,5), (5,0,0)])
    ties = pk.sample_path(bend, spacing=.5, orientation="tangent", forward="+X")
    loop = dict(kind="catmull_rom", points=square, closed=True, tension=.25)
    ring = pk.sample_path(loop, count=12, tolerance=.0002)
    assert [p.distance for p in posts] == [0, 2.5, 5]
```

- Choose one positive `spacing` or positive integer `count`. Zero spacing fails before placement. Spacing leaves a remainder and includes an exact open end once. Count includes both open ends above one. One starts at zero. Closed paths omit the final repeat.
- Paths default to open. A point list means `polyline`. Closed polylines and Catmull–Rom paths wrap automatically. Closed cubic Béziers need matching ends. Catmull–Rom tension defaults to 0 and ranges from 0 to 1.
- `keep` (default) preserves rotation. `upright` follows the horizontal heading with +Y up. `tangent` follows the 3D direction with transported up. Local `forward` defaults to +Z. Use ±X or ±Z, also ±Y for tangent. Joints bisect the two unit directions, projected first for upright.
- Use a source without instances or a relation that controls its pose. The first record moves the part. Later records create `post.i.1`, `post.i.2`, etc. Scale stays fixed. Filter records in Python before placing. Invalid input, including an export ID collision, leaves the scene unchanged.
- Remove zero-length segments. For reversed joints or zero tangents (including tension 1), fix the indicated zero-based segment or use `keep`. Vertical segments allow `tangent` and `keep`.
- Curved distance tolerance defaults to 0.0005 m. Increase it at the subdivision cap (4,096 pieces or depth 32) or inversion cap (56 iterations). Request at most 65,536 placements.

[All features](../../docs/usage.md) · [Placement guide](../../docs/features/sample_path.md)
