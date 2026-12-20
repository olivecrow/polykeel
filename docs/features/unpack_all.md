# Unpack an entire hierarchy

Make all nested scene links local under a selected placement.

Use the matching SDK and a binary advertising `nested_prefabs`. Run from the package root with `sdk/python` on `PYTHONPATH`. Use a fresh output directory for saves.

```python
from polykeel import PolykeelSession

with PolykeelSession() as p:
    p.load_path("examples/nested-prefabs/scene.json")
    shaft = "east/post/shaft"
    p.unpack_all("east")
    p.save_scene("local")
```

Open `local/scene.json`. East contains two local groups. West and the standalone shaft stay linked. External meshes, textures and UV files remain resources. Use `edit_group` for regular edits inside the owned scene.

[All features](../usage.md) · [Nested prefabs](nested_prefabs.md) · [Patch preview](patch_preview.md)
