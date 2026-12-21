# Review hidden faces in one call

Discover likely viewing spaces and sample them together with the exterior of a static mesh.

Require `automatic_visibility` in `describe --json`. Use a matching Python SDK for one call with a GLB, OBJ, indexed JSON path or indexed geometry dictionary. Positions use the same world coordinates in metres as the input triangles. This check is read-only.

```python
from polykeel import review_hidden_faces

result = review_hidden_faces("house.glb")  # precision="standard"
print(result["candidate_faces"])
print(result["visibility"]["sampling"]["auto_points"]["points"])
```

If the mesh is already loaded in a session, use `pk.review_hidden_faces("precise")`. For a file job run `polykeel check --request examples/asset-review/automatic.json --json`. Expect a completed review of eight triangles with `visibility.sampling.precision` set to `standard`. A fresh `output_dir` adds the full source IDs in `review.json`.

## Choose one level

Use `{"precision":"standard"}` as the complete `params.review.visibility` value. Mixing it with manual settings is rejected. Plain `visibility:{}` still runs the original exterior sphere.

| precision | Outside | Automatic positions |
| --- | --- | ---: |
| fast | 26 orthographic views at 1024² | up to 8 |
| standard | 98 orthographic views at 1024² and local perspective tiles at 2048², including edges and corners | up to 28 |
| precise | Standard plus 386 directions at 2048², both orthographic and perspective spheres at both resolutions | up to 48 |

The three levels use the same 32-division grid and extend the same camera sequence. Each generated position adds six overlapping views. The precise level also retains the 1024² samples. All levels use automatic backend selection, front faces and containment evidence. Check the actual backend and fallback. Software rendering can be much slower.

## Measured choices

A 174,004-triangle building had 99,444 distinct visible triangles across 103 independent outside views and 48 inside views. On Windows x64 with an RTX 3070 and Vulkan, a new SDK session per file gave these median times over five runs, including the full report. The reference views cover only some possible lines of sight.

| Mode | Positions | Visible triangles missed | Seconds |
| --- | ---: | ---: | ---: |
| Original Standard exterior sphere | 0 | 8,575 | 1.54 |
| Fast | 8 | 16,295 | 1.65 |
| Standard | 28 | 855 | 1.68 |
| Precise | 48 | 97 | 1.82 |

Fast spends fewer views on the exterior and can miss small faces. File loading and reporting may dominate. Start with Standard. In a separate interior test at 1024², using the first 20, 28 and 32 automatic positions missed 22, 11 and 10 visible faces respectively. See the [surface and voxel sweep](visibility_sampling.md#measured-trade-offs) for the grid choice. For an important room, also use a known camera position.

## Check coverage

Triangles block intersected cells. The detector searches separate six-connected empty regions of at least eight cells. It prefers surrounded cells with clearance, then spreads positions by grid distance. A camera needs front-facing first hits in at least three of six directions, including an opposing pair, and no back-facing hits. This avoids treating one sloping surface as a room. The search tests up to 32 initial candidates per region and 2,048 positions overall.

Read `visibility.sampling.auto_points`. The first positions represent distinct accepted regions. `spaces` counts detected regions before the position limit. `points` lists the actual cameras. An empty list means exterior only. Review `search_limited`, `capped` and `touches_boundary` before trusting coverage. Thin rooms, reversed winding, intersecting shells, open boundaries and inaccessible cavities can produce incomplete or unsuitable placements. Use [explicit probes or orbits](visibility_sampling.md) for known player paths.

A single observation protects a triangle. Inspect [face IDs and evidence](face_visibility.md) alongside the general quality verdict. Unseen faces are review candidates. Never delete them automatically.

[Asset checks](../asset-review.md) · [Feature index](../usage.md)
