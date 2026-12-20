# One plaza, three linked buildings

Run `polykeel build examples/world-composition/scene.json` from the repository root. The plaza owns the ground, curb, bollard and painted stripe. The tower, gate and keep live in independent scene files. All three use the same ground level, with different detail tiers.

Try moving the tower reference in a copy of [the parent scene](scene.json). The gatehouse and keep should retain their own transforms. Keep the relative paths intact.

## Reference inputs

The standalone CLI reads the files under `buildings/`. The integration tests read the identical JSON blocks below in memory. Keep each block synchronized with its file.

### `buildings/gatehouse/scene.json`

```json
{
  "schema_version": 1,
  "scene_id": "Gatehouse",
  "workflow_stage": "detailed",
  "materials": {"sandstone": {"base_color": [0.61, 0.39, 0.22, 1], "roughness": 0.92}},
  "nodes": {
    "opening": {"op": "profile", "outer": [[-3, 0], [-1.6, 0], [-1.6, 3.2], [1.6, 3.2], [1.6, 0], [3, 0], [3, 5], [-3, 5]]},
    "gate_low": {"op": "extrude", "profile": "opening", "depth": 2, "caps": "both"},
    "gate_high": {"op": "extrude", "profile": "opening", "depth": 2, "caps": "both", "chamfer": 0.04},
    "gate_cage": {"op": "projection_cage", "low": "gate_low", "offset": 0.03}
  },
  "parts": {
    "gate": {
      "geometry": "gate_low",
      "material": "sandstone",
      "detail_tier": "detailed",
      "variant": "default",
      "variants": {"low": {"geometry": "gate_low"}, "high": {"geometry": "gate_high"}}
    }
  }
}
```

### `buildings/keep/scene.json`

```json
{
  "schema_version": 1,
  "scene_id": "KeepGuide",
  "workflow_stage": "graybox",
  "nodes": {"mass": {"op": "box", "min": [-2.5, 0, -2.5], "size": [5, 7, 5]}},
  "parts": {"keep": {"geometry": "mass", "detail_tier": "graybox"}}
}
```

### `buildings/tower-north/scene.json`

```json
{
  "schema_version": 1,
  "scene_id": "TowerNorth",
  "workflow_stage": "rough",
  "nodes": {
    "drum": {"op": "cylinder", "center": [0, 4.5, 0], "axis": [0, 1, 0], "radius": 2, "height": 9, "segments": 16}
  },
  "parts": {"tower": {"geometry": "drum", "detail_tier": "rough"}}
}
```

[All features](../../docs/usage.md) · [Placement guide](../../docs/features/instances.md)
