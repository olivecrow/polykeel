# Sample small faces and connected spaces

Find faces missed at whole-object scale with perspective tiles, camera orbits and seed-connected probe positions.

Require `face_visibility` and `visibility_sampling` in `describe --json`. Check `asset.visibility.sampling` and `describe check --schema --json`. Use static OBJ, GLB or indexed geometry in metres with the same face order throughout. This is read-only. For a quick test run `polykeel check --request examples/asset-review/sampling.json --json`. Expect 204 exterior and 26 point or orbit views. A fresh `output_dir` adds `review.json` with source IDs.

For [automatic camera placement](automatic_visibility.md) without a seed, require `automatic_visibility` and use `review_hidden_faces(path)`.

## Start with the outside

Use `params.review.visibility: {"tiles":{}}` for the measured starting profile. Plain `visibility:{}` retains the original Standard sphere. To check a specific angle or a connected space, add the corresponding fields below. Use your own positions.

```python
from polykeel import PolykeelSession

with PolykeelSession() as pk:
    pk.load_asset("building.glb")
    result = pk.check_asset(details=True, visibility=dict(
        projection="both", tiles={}, fov_degrees=60,
        points=[[2, 1.6, 3]],
        auto_points={"seeds": [[2, 1.6, 3]]},
        orbits=[{"target": [4, 2, 1], "distance_m": 10,
                 "angles": [[0, 10], [45, 15], [90, 10]]}]))
    v = result["visibility"]
    print(v["backend"], v["sampling"]["groups"])
    print(v["sampling"]["auto_points"]["points"])
```

| Setting | Meaning |
| --- | --- |
| `projection` | `orthographic` (default), `perspective` or `both` for the global sphere. Each uses the selected grid. A perspective camera fits the bounding sphere of radius R at distance 1.01 R / sin(FOV/2). |
| `fov_degrees` | 15–120°, default 60°, for the perspective sphere, tiles and orbits. Manual and generated probes each keep six slightly overlapping 90° views to cover all directions. |
| `tiles.divisions` or `tiles.size_m` | Split the longest box side into 1–12 equal intervals (default 4) or specify a maximum tile width in metres. Round up each other axis to cover the bounds. Only the six surfaces are subdivided. |
| `tiles.offset_m` | Optional positive distance along each outward normal. Automatic distance is 1.15 times the widest tile span divided by 2 tan(FOV/2). A closer eye increases the splits to retain that overlap. A request exceeding 12 intervals per axis fails. |
| `tiles.edges` | Default true. Sample edge intervals from the two-face bisector and corners along the three-face diagonal. |
| `tiles.resolution` | 32–2048 pixels per side. Default twice the main resolution up to 2048. A tiled 4-grid, 2048-pixel check also renders Standard sphere and probe views to retain observations on the coarser pixel grid. Check `tiles.standard_views`. |
| `tiles.refine` | 0–48 parent tiles, default 0. Rank unresolved thin triangles by dominant normal and location. Split each selected tile into four and shoot from half the distance. |
| `detail_rays` | Optional CPU check, default false. Target up to seven interior positions per still unseen thin face per side. Only an exterior first hit on the same source ID protects it. This can be expensive. Thin means a minimum triangle altitude under twice the main orthographic pixel pitch. |
| `orbits` | For each target and positive distance, supply `angles` as [yaw, elevation] pairs in degrees. Yaw 0 faces the target from +Z, positive yaw moves toward +X. Elevation rises toward +Y. Ranges are ±360° and ±90°. At most 128 views total. Inspect the actual `orbit_eyes` for collisions. |

## Start inside

Give `auto_points.seeds` one or more known free positions in asset coordinates. A triangle-box intersection blocks a cell, even at touching edges. The search visits only six-connected empty cells from these seeds within the box grid. It starts at unique seed-cell centres, then repeatedly chooses a centre farthest by grid path from existing probes. A seed does not itself add an exact-position view. Include it in `points` as well if needed.

- Use `divisions` 8–128 along the longest axis (default 32) **or** a positive `voxel_m` with up to 128 cells per axis. When a seed touches a blocked cell, move it or reduce voxel size. An out-of-bounds or blocked seed fails the check.
- Set `spacing_m` to the minimum grid-path separation for additional probes (default longest side / 6). `limit` defaults to 28. The seed count cannot exceed it. Its sum with manual points cannot exceed 128.
- Check the returned `points`, `occupied`, `reachable`, `touches_boundary` and `capped`. Openings can connect the search to outside space. Coarse voxels can seal narrow passages. A seed in an enclosed solid can be geometrically valid and physically inaccessible.
- For probe or orbit views only, set `exterior:false`, include at least one enabled source, omit grid and tiles, and leave external projection and detail rays at their defaults.

## Interpret the evidence

A single observation protects a triangle. The [original selection and face flags](face_visibility.md) still apply. Exterior includes perspective, tile, subdivision and geometric first hits. Point exposure includes manual, orbit and generated cameras. `hidden_candidates:true` intersects unseen IDs with the original nine-ray candidates. Containment never overrides visibility.

For extended checks, `visibility.sampling.groups` reports overlapping `seen` and ordered `added` counts. The detailed `face_sources[i]` mask uses the same order. The bits are 1 orthographic, 2 manual, 4 perspective sphere, 8 tiles including edges, 16 orbits, 32 automatic positions, 64 refinement, 128 geometric first hits. The last group has zero cameras. See `rays_traced` for its cost. Use the backend, adapter and any fallback reason from `visibility`. After an error discard stale results. Review transparency, shadows, animation, interiors and changed topology separately. Sampling alone never proves safe deletion.

## Measured trade-offs

Windows x64, Vulkan, RTX 3070. A sweep on three meshes of 46,994–174,004 triangles compared 42 exterior combinations. On two assets with interiors, the automatic probe sweep compared 43 combinations plus an exact manual point. We minimized summed median time over seven warm runs, requiring at least 90% fewer visible misses versus Standard outside and 95% fewer versus one point inside on each tuning set. Within 5% of the fastest, prefer coarser grids then fewer views. Blocked seeds were ineligible. The resulting defaults were 4 surface divisions at 2048, 32 voxel divisions and at most 28 generated positions.

An independent double-precision CPU rasterizer identified 97,983 visible triangles from 103 held-out 1920 × 1440 exterior cameras at 60° on the largest building. Results below are nine-run medians of resident checks, excluding asset load, initial assembly QA and detailed JSON. A miss is an observed reference face still returned as unseen.

| Outside settings | Misses | Visible recall | Warm check |
| --- | ---: | ---: | ---: |
| Standard | 7,118 | 92.735% | 21 ms |
| Standard + tiles | 976 | 99.004% | 42 ms |
| Standard + both projections + tiles | 750 | 99.235% | 48 ms |
| Precise | 494 | 99.496% | 60 ms |
| Precise + tiles | 215 | 99.781% | 87 ms |
| Precise + both projections + tiles | 104 | 99.894% | 133 ms |

On this held-out building, the default tiles reduced misses by 86.3%. For triangles smaller in area than one Standard pixel footprint, misses fell from 3,976 to 494 out of 14,203. The other two exterior sets went from 1,125 to 62 and 1,061 to 67 misses. On 48 held-out building interior views, one manual point missed 659 of 2,072 observed faces. Generated centres from that seed missed 14. No sampled configuration exposed any of 26,003 independently identified embedded controls. These reference sets are partial. Timing and coverage vary with scale, openings, backend and camera choices.

[Original visibility](face_visibility.md) · [Asset checks](../asset-review.md) · [All features](../usage.md)
