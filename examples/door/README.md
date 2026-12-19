# A door, a handle and two UV sets

This fixture separates UV authoring from attachment and geometry export. It uses two materials, two independent texture sets and one chart per box face. The uniform face rectangles make corner mismatches easy to see. They distort the aspect ratios of the physical parts.

- [scene.json](scene.json) contains a door slab and handle. Both have a flat-sided Low and a chamfered High.
- [door.uv.json](door.uv.json) and [handle.uv.json](handle.uv.json) contain hand-prepared `bake_uv` coordinates and original source hashes. Each covers 36 corners in a separate 512 × 512 tile.
- [bound.json](bound.json) attaches the two files to their Low variants. Keep all four files together.

## Run the handoff

From the package or checkout root with [PolyKeel on PATH](../../README.md#build-the-lamp), run this Python example once with a new `out/door-demo` directory. It needs no UV library or baker.

```python
from pathlib import Path
from shutil import which
import sys
sys.path.insert(0, str(Path("sdk/python").resolve()))
from polykeel import PolykeelSession

parts = ["door", "handle"]
pairs = [dict(part=k, pair_id=k + "_pair", cage_offset=0.003) for k in parts]
exe = which("polykeel")
assert exe, "Add PolyKeel to PATH first"
for state in ["scene", "bound"]:
    dest = Path("out/door-demo", state).resolve()
    with PolykeelSession(exe_path=exe) as pk:
        pk.load_path(Path("examples/door", state + ".json").resolve())
        assert pk.build()["total_triangles"] == 24
        assert pk.check()["passed"]
        result = pk.compile(dest, base_name="door",
                            uv_handoff=parts, bake_handoff=pairs)
        for pair in result["bake_handoff"]["pairs"]:
            low = pair["low_poly"]
            assert low["topology_hash"] == pair["cage"]["topology_hash"]
            print(state, pair["part_id"], low["uv_binding_status"])
```

Expect `none` for both starting parts, then `attached` for both bound parts. Under each destination, read `uv/door/uv_handoff_export.json`, `uv/handle/uv_handoff_export.json` and `bake/bake_handoff.json`. Resolve each mesh path relative to its own manifest.

The two Low meshes have the **same topology hash** and different geometry hashes. Check the part, variant and both digests. Each final Low OBJ has 12 triangles and 36 texture coordinates. Follow the face references to compare every coordinate with `bake_uv`. The cage offset is 3 mm in a meter-based scene.

An independent caller checked the stored coordinates with the UVKeel library on each tile. At a 4 px margin both passed with no overlaps, padding violations, collapsed triangles or out-of-bounds triangles. Raising the threshold to 32 px gave 12 padding violations per tile. This result tests the example, with no dependency on UVKeel for the walkthrough.

See the [exchange contract](../../docs/exchange.md) for ownership, interpretation and stopping rules. No maps are baked.
