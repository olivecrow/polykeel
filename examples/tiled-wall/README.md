# Tile two wall modules at LOD0

From the checkout root use a [source build](../../README.md#build-the-lamp) and a fresh directory. [wall.py](wall.py) saves an editable scene, exports a GLB and checks both open panels. Pass a local repeating albedo PNG as the optional second argument. The default uses colored materials and authored UVs.

```sh
python examples/tiled-wall/wall.py out/wall
```

## One frame for both parts

```python
import sys
sys.path.insert(0, "examples/tiled-wall")
from wall import Scene, Sel, TileMapping, panel

scene = Scene("Facade")
scene.material("brick", (.7, .3, .2)).material("coping", (.5, .5, .5))
tile = TileMapping(tile_size=1, origin=(.125, .375, -.25), offset=(.5, .25))
for name, width, x in [("short", 3, 0), ("long", 6, 3)]:
    p = panel(scene, name, width, x)
    tile.apply(p, "brick", overrides=[(Sel.faces.top().expect(1), "coping")])
```

`apply` returns the same part handle. Set the base slot, optionally bevel selected edges (`bevel` in meters, `edges`, `segments=1`), mark sharp edges (`hard_angle=30`, `None` skips marking), then compute weighted normals. An authored `uv_project` writes `uv0`. A nonzero `offset` adds `uv_transform`. Face material overrides run after all modifiers. Add finish steps after shaping the geometry.

- Defaults are world space, zero origin, zero offset and `rotate_deg=0`. Box mapping uses the dominant normal. A +Z wall maps +X to U and +Y to V. For planar mapping pass `axis="+Z"` or a plane normal. Use the same frame across modules.
- Subtract the origin in meters, project, divide by `tile_size` (one meter or separate U/V sizes, each at least 0.00001 m), rotate counterclockwise in UV, then add the offset in tiles. In `space="local"` the pattern moves and scales with the part. World UVs use the evaluated pose in the authoring scene. Moving the exported model in another application leaves its UVs fixed.
- Choose a free `channel` for imported assets. Projecting into an existing authored channel replaces it. Leave externally attached channels intact. `uv_project(output="preview")` only changes preview settings. Use [UVKeel exchange](../../docs/exchange.md) for unwrap or packing.

When a mesh already has `uv0`, bind the texture to your new channel explicitly. For example, use `scene.material("brick", albedo={"uri":"tile.png", "uv_channel":"brickUV"})` with `TileMapping(channel="brickUV").apply(part, "brick")`. This keeps `uv0` and selects `brickUV` for the albedo. Without a channel the texture uses the first exported set, normally `uv0`.

The recipe writes base part fields. If the selected variant replaces a field you are about to write, edit that variant directly or omit the replacement to inherit the base field. An empty variant modifier list still replaces the entire stack.

## Shared meshes

World mapping enables `check_instance_phase`. A shared GLB mesh has one UV stream per channel. Use repeat sampling, equal rotation and scale, and translations that shift each used projection by whole tiles (tolerance 0.0001 tile). A quarter-meter shift on a 1 m tile fails with `UV_MAPPING_AMBIGUOUS`. Whole-channel UV transforms participate. For face-specific scale, flip or rotation, use separate parts for translated copies.

For local repeats choose `space="local"`. For different world phases explicitly create separate parts, e.g. `tile.apply(scene.part(name, geo).at(x, 0, 0))` for each pose with a shared geometry expression. No automatic duplication. Existing raw `uv_project` calls keep the guard off unless requested.

[GLB readback tests](../../sdk/python/tests/test_tiling.py) verify 3 and 6 repeats, a matching seam at x = 3 m, 512 px/m with a 512 px image, a 90° rotation and a +0.25 m translation (+0.25 U in world space, zero local change). Each panel has four triangles. Both retain separate +Z brick and +Y coping normals, one hard edge and two material slots.
