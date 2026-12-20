# Edit an unpacked group

Use existing v1 patch operations in the local coordinate frame.

Use the matching SDK and a binary advertising `nested_prefabs`. Run from the package root with `sdk/python` on `PYTHONPATH`. Use a fresh output directory for saves.

```python
from polykeel import PolykeelSession

with PolykeelSession() as p:
    p.load_path("examples/nested-prefabs/scene.json")
    shaft = "east/post/shaft"
    p.unpack_all("east")
    p.edit_group("east/post", [{"op":"set_transform", "part":"shaft", "transform":{"translation":[0,2,0]}}])
```

Query `east/post/shaft`. Its highest point is 5 m. The same `shaft` ID under the west bay is unchanged. Every segment of the group path must already be local.

[All features](../usage.md) · [Nested prefabs](nested_prefabs.md) · [Patch preview](patch_preview.md)
