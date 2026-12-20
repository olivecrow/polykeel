# Wall panels and coping

Run `python examples/tiled-wall/wall.py out/wall` in a fresh directory from the [package root](../../README.md). Check that the GLB has two open panels with distinct brick and coping slots and no new UV stream.

```python
import sys
sys.path.insert(0, "examples/tiled-wall")
from wall import wall, PolykeelSession
with PolykeelSession() as pk:
    pk.load_inline(wall())
    assert pk.build()["total_triangles"] == 8
```

For a repeat use an [external UV author](../../docs/exchange.md) and verify phase along the 3 m joint. Existing mapped walls can be [exported as snapshots](../../docs/features/legacy_snapshot.md).

[All features](../../docs/usage.md) · [Check geometry](../file-check/README.md)
