# Find triangles missed by sampled views

Review unseen source triangles from outside a static asset and from selected camera positions.

Require `face_visibility` in development discovery. Use `check` with `inputs.asset` in metres. Run `polykeel check --request examples/asset-review/visibility.json --json`. Expect 26 exterior views and 6 probe views. Supply a fresh `output_dir` for `review.json` with full IDs.

```python
with PolykeelSession() as pk:
    pk.load_asset("house.glb")
    report = pk.check_asset(details=True, visibility=dict(
        preset="standard", points=[[1, 1.6, 2], [3, 1.6, 4]]))
    print(report["visibility"]["backend"], report["candidate_faces"][:10])
```

In `params.review.visibility`, select `fast` (26 × 512²), `standard` (default, 98 × 1024²) or `precise` (386 × 2048²). Optional `grid` 1–4 overrides the exterior count with 24g² + 2 orthographic views. `resolution` 32–2048 overrides each square side. Each of up to 128 `points` adds six overlapping perspective views in the same world coordinates as the loaded asset. Use accessible rooms, narrow openings and close approaches. For points alone set `exterior:false`, omit grid and include at least one point.

With `automatic_visibility`, [choose one precision level](automatic_visibility.md) to place cameras and inspect in one call.

For small faces, close perspective coverage, orbits and seed-connected interior probes, check for `visibility_sampling` and follow [sampling controls and measurements](visibility_sampling.md). Start with `visibility:{"tiles":{}}`. A plain `visibility:{}` preserves the original exterior check.

`backend` defaults to `auto`. Check the actual backend, optional adapter and fallback reason. Force `gpu` to require a headless device or `cpu` for software. Pixel ties and edge coverage can differ. The GPU reduces depth-winning IDs to bitsets before readback. One winning sample in any view protects a face. Read `visibility.seen` for the union, `exterior_seen` and `point_seen` for overlapping counts.

| Review fields | Selected IDs |
| --- | --- |
| `hidden_candidates:true` alone | Original nine-ray center test |
| `visibility:{}` alone | Unseen in all requested views |
| Both | Unseen and a ray candidate |

`hidden_candidates` counts selected triangles. Full results include zero-based `candidate_faces`. With visibility, `visibility.face_flags[i]` uses bit 1 for exterior visibility, 2 for point visibility and 4 for a ray candidate when requested. Optional `containment:true` adds bit 8 and `contained_unseen` for unseen triangles with all corners more than 1 mm inside every supporting plane of another closed, positive-volume shell of up to 128 triangles. This is a conservative subset for small solids. It never changes the selection. A closed room can also enclose other geometry. Place probes inside accessible spaces.

Recheck IDs after changing the asset. No source changes. These findings are informational.

Opaque geometry only. Winding controls front faces. Set `two_sided:true` for sheets when appropriate. Inspect transparent surfaces separately. Low resolution, clipping, missed gaps, nearly coincident faces and unsampled motion can hide visible geometry. Protect shadows, openings, collision and bake sources. Compare views before removing anything.

[Asset checks](../asset-review.md) · [All features](../usage.md)
