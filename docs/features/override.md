# Override one placement

Change one child without editing siblings.

Use the matching SDK and a binary advertising `nested_prefabs`. Run from the package root with `sdk/python` on `PYTHONPATH`. Use a fresh output directory for saves.

```python
from polykeel import PolykeelSession

with PolykeelSession() as p:
    p.load_path("examples/nested-prefabs/scene.json")
    shaft = "east/post/shaft"
    p.override(shaft, translation=[0, 1, 0], material="copper")
```

Expect two local fields. The east shaft reaches 4 m. The other two remain 3 m. Use `node={"size": [1, 5, 1]}` for a box parameter. The stored field name is `node.size`.

[All features](../usage.md) · [Nested prefabs](nested_prefabs.md) · [Patch preview](patch_preview.md)
