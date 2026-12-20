# Apply to a source

Choose the source that should inherit an instance change.

Use the matching SDK and a binary advertising `nested_prefabs`. Run from the package root with `sdk/python` on `PYTHONPATH`. Use a fresh output directory for saves.

```python
from polykeel import PolykeelSession

with PolykeelSession() as p:
    p.load_path("examples/nested-prefabs/scene.json")
    shaft = "east/post/shaft"
    p.override(shaft, translation=[0, 1, 0])
    v = p.apply_override(shaft, "translation", to="east/post", dry_run=True)
    impact = v["extensions"]["prefab"][0]
    assert impact["placements"] == 3
    p.apply_override(shaft, "translation", to="east/post", source_hash=impact["source_hash"])
    p.save_scene("applied")
```

Open `applied/scene.json`. All three shafts reach 4 m. Use `to="east"` instead for the two bays only. Omit the field to promote every matching field. Apply consumes matching overrides. A changed inherited value, stale source hash or pinned source blocks promotion. Review and explicitly re-author the override or revert it.

[All features](../usage.md) · [Nested prefabs](nested_prefabs.md) · [Patch preview](patch_preview.md)
