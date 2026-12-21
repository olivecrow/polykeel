# Inspect overrides

Read inherited values, local values and source conflicts without rendering.

Use the matching SDK and a binary advertising `nested_prefabs`. Run from the package root with `sdk/python` on `PYTHONPATH`. Use a fresh output directory for saves.

```python
from polykeel import PolykeelSession

with PolykeelSession() as p:
    p.load_path("examples/nested-prefabs/scene.json")
    shaft = "east/post/shaft"
    p.override(shaft, translation=[0, 1, 0])
    print(p.list_overrides("east", limit=8))
```

Expect one row for `east/post/shaft`. `conflict:true` flags a changed inherited value or an unresolved path. Page with `offset` and `limit` (1–64). Large values return a digest and byte count.

[All features](../usage.md) · [Nested prefabs](nested_prefabs.md) · [Patch preview](patch_preview.md)
