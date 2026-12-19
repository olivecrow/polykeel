# Check the exported GLB

From a [source build](../../README.md#build-the-lamp), run [posts.py](posts.py) once per fresh directory. It writes the scene, GLB, job and a detailed report. Run the second command separately. It deliberately exits 3.

```sh
python examples/file-check/posts.py out/posts
polykeel check --request out/posts/budget.json --json
```

The four bollards exceed the requested limit of 47 placed triangles. `ok` is true, `passed` is false and `BUDGET_EXCEEDED` reports 48. An inclusive limit of 48 passes.

```python
import sys
from pathlib import Path
sys.path.insert(0, "sdk/python")
from polykeel import check_glb

glb, = Path("out/posts").glob("*/Bollards.glb")
reply = check_glb(glb, require_uv="uv0", budgets={"placed_triangles": 48})
assert reply["passed"]
print(reply["result"]["cost"])
```

## Read the counts

| Field | Four bollards | Meaning |
| --- | ---: | --- |
| `part_triangles` | 12 | Per-placement limit. See `largest_parts[].triangles`. |
| `unique_triangles` | 12 | Each referenced glTF mesh index once. |
| `placed_triangles` | 48 | Every visible placement. |
| `stored_triangles` | 12 | Index data stored once per byte range. |
| `scene_vertices` | 32 | Evaluated positions before export splits, including instances. Requires a paired scene. |
| `stored_vertices` | 24 | Stored POSITION records after normal, UV or color splits. |
| `placed_vertices` | 96 | Split vertices summed over placements. |
| `geometry_bytes` | 912 | Stored attribute and index streams. |
| `file_bytes` | 2728 | Entire fixture GLB, including JSON and padding. Read the actual file size for your build. |

All rows except `scene_vertices` accept optional nonnegative integer limits in `params.budgets`. No inferred limits. `largest_meshes` ranks by placed triangles. Separate mesh indices can share physical bytes. Use `output_dir` to retain `audit.json` with all parts, meshes, findings and scene diagnostics, plus `keel_result.json`, on exit 0 or 3. The CLI shows up to five contributors, two diagnostic groups and five file IDs per group.

## Select checks

Use `inputs.glb` for a flat indexed PolyKeel GLB. File checks read stored positions, indices, normals, optional vertex color, named UVs and material references. Extra attribute streams and morph targets return `CHECK_INCOMPLETE` because their storage is outside this layout. They never fetch external textures. Equal f32 positions join for topology checks only, so coincident separate shells in a single mesh may look connected. Keep those shells in separate parts. The audit does not test UV overlap or image content.

- `params.require_uv` lists channels needed on **every** placement. For `MISSING_UV` author the channel or attach a valid one. A preview cannot satisfy this check.
- Close accidental holes. For intentional openings set `allow_open=["ribbon"]` in Python or `"allow_open":["ribbon"]` in params. Use exact export IDs such as `post.i.1.post`. This allows boundary edges only. Degenerate faces, broken materials and non-manifold topology still fail.
- Add `inputs.scene` to compare placement IDs and triangle counts and run declared scene checks. Select IDs via `params.checks` or omit it for all. Define clearance, floor gap or exposed coplanar checks on the source when relevant. `skipped_checks` explains omissions. Matching IDs and counts alone cannot prove a file is current.
- `check_glb` takes paths relative to the calling process. It returns the Keel dict on exits 0 and 3. Exits 1 and 2 raise `PolykeelError`. Check `code` and `field`. For `CHECK_INCOMPLETE` re-export a complete supported GLB. See [the job contract](../../docs/agent-use.md#compact-json-jobs) for path and exit rules.

[File tests](../../sdk/python/tests/test_file_check.py) cover missing streams, bad references, an open ribbon, a missing box lid, shared storage, all limits and 1,000 placements.
