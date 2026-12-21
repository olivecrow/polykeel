# Two bays and a standalone pillar

Each bay references one [pillar](modules/pillar.json). The [court](scene.json) places both bays and another copy of the pillar. Run these from the package root.

```sh
polykeel build examples/nested-prefabs/scene.json
polykeel patch --request examples/nested-prefabs/lift.json --json
```

Expect three placements, 36 triangles and a successful dry run. The patch lifts only `east/post/shaft`. Apply to `east` for both bays or to `east/post` for all three pillars. Keep the root placement transforms independent. Use a new directory for each saved revision.

[Agent recipes and field names](../../docs/features/nested_prefabs.md)
