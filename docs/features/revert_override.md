# Revert local fields

Drop an override and inherit the current source value.

Use the matching SDK and a binary advertising `nested_prefabs`. Run from the package root with `sdk/python` on `PYTHONPATH`. Use a fresh output directory for saves.

```python
from polykeel import PolykeelSession

with PolykeelSession() as p:
    p.load_path("examples/nested-prefabs/scene.json")
    shaft = "east/post/shaft"
    p.override(shaft, translation=[0, 1, 0])
    p.revert_override(shaft, "translation")
    assert p.list_overrides("east")["total"] == 0
```

Expect the shaft to return to the current source height. Omit the field to remove all local changes under the target. This does not undo an earlier Apply.

[All features](../usage.md) · [Nested prefabs](nested_prefabs.md) · [Patch preview](patch_preview.md)
