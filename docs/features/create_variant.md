# Create an inherited variant

Give an edited placement a reusable source that inherits the base scene.

Use the matching SDK and a binary advertising `nested_prefabs`. Run from the package root with `sdk/python` on `PYTHONPATH`. Use a fresh output directory for saves.

```python
from polykeel import PolykeelSession

with PolykeelSession() as p:
    p.load_path("examples/nested-prefabs/scene.json")
    shaft = "east/post/shaft"
    p.override(shaft, translation=[0, 1, 0])
    p.create_variant("east", "raisedBay")
    p.save_scene("variant")
```

The new resource `raisedBay` contains a `base` reference to the original bay and the local change. Query `east/base/post/shaft`. Unchanged properties still follow the base. Use `set_reference` with the new resource ID to place the variant again.

[All features](../usage.md) · [Nested prefabs](nested_prefabs.md) · [Patch preview](patch_preview.md)
