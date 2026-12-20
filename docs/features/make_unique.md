# Make a unique source

Fork one source and keep the remaining child links.

Use the matching SDK and a binary advertising `nested_prefabs`. Run from the package root with `sdk/python` on `PYTHONPATH`. Use a fresh output directory for saves.

```python
from polykeel import PolykeelSession

with PolykeelSession() as p:
    p.load_path("examples/nested-prefabs/scene.json")
    shaft = "east/post/shaft"
    p.make_unique("solo", "customPillar")
    p.save_scene("fork")
```

Open `fork/scene.json` and follow `resources.customPillar.uri`. The new source owns the copied recipe and edits. Its parent placement retains its pose. Other placements still use the previous source.

[All features](../usage.md) · [Nested prefabs](nested_prefabs.md) · [Patch preview](patch_preview.md)
