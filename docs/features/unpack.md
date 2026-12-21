# Unpack one level

Own one editable group while retaining nested links.

Use the matching SDK and a binary advertising `nested_prefabs`. Run from the package root with `sdk/python` on `PYTHONPATH`. Use a fresh output directory for saves.

```python
from polykeel import PolykeelSession

with PolykeelSession() as p:
    p.load_path("examples/nested-prefabs/scene.json")
    shaft = "east/post/shaft"
    p.unpack("east")
    p.edit_group("east", [{"op":"unpack", "target":"post"}])
```

The first call embeds the bay and keeps the post linked. The second call detaches that post only. The outer transform and placement paths stay stable. `remove_reference` would delete the placement.

[All features](../usage.md) · [Nested prefabs](nested_prefabs.md) · [Patch preview](patch_preview.md)
