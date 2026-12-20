# Edit part of a mesh

Use a [Python session](agent-use.md#reuse-a-session) from a source build. Check for `indexed_mesh` and `subdivide_selected` in `pk.describe()["capabilities"]`. The SDK starts the executable with `serve --stdio`.

Use the packaged executable or run `cargo build --release --locked -p polykeel-cli` from the repository root. Put `sdk/python` on the Python import path. In PowerShell use `$env:PYTHONPATH = (Resolve-Path sdk/python).Path` for the examples below. See the [indexed mesh guide](features/indexed_mesh.md). The source checkout also includes a raw JSON-RPC sequence in `crates/polykeel-cli/tests/cli_e2e.rs` under `stdio_indexed_mesh_roundtrip`.

## Pick one face on overlapping islands

The two squares below share coordinates, but use distinct vertex IDs. A box alone would select both. Use a seed on the intended island, restrict the region and properties, then take the closest matching center.

```python
from polykeel import PolykeelSession, Sel

square = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
faces = [(0, 1, 2), (0, 2, 3), (4, 5, 6), (4, 6, 7)]
with PolykeelSession() as pk:
    pk.load_mesh(square * 2, faces)
    f = Sel.faces
    area = (f.island("f:2") & f.bounds([0, 0, 0], [1, 1, 0], "center")
            & f.normal("z") & f.area(.49, .51))
    target = pk.pick("mesh", area.nearest([.7, .3, 0]).expect(1))
    assert target["indices"] == [2]
    pk.edit_mesh().subdivide_selected(target).commit()
    assert pk.select("mesh", f.island(face=0))["count"] == 2
    assert pk.select("mesh", f.island(face=2))["count"] == 5
    pk.edit_mesh().subdivide_edge((0, 2), levels=2).commit()
    assert pk.query("mesh")["indexed"]["triangles"] == 14
```

The same selectors and edits work on a regular scene. Use `part.subdivide_face(2)` on a builder or `pk.edit_mesh("tile").subdivide_face(2).commit()` for a loaded part.

## Select by intent

Use a geometric bounds predicate to select elements in part of a mesh. The optional `scope.bounds` instead filters parts whose overall box intersects a region, even if no vertex lies in that region. For example, `pk.select("mesh", dict(Sel.faces.indices(1, 0), scope={"bounds":{"min":[0,0,0],"max":[1,1,1]}}))` restricts the part and then picks the two named faces. Prepared indexed meshes reuse their vertex tree, including after moves and deletions. [Timing and scope example](../benchmarks/performance.md#whole-part-bounds).

Combine predicates from the same domain with `&`, `|` and `~`. Apply `nearest` to the filtered set, optionally grow the chosen face, then check the final size with `expect(1)` or `expect(min=1, max=16)`. A missing seed and an empty hit list are different outcomes.

| Intent | Example |
| --- | --- |
| Whole vertex-connected island, including loose edges | `Sel.faces.island(vertex=17)` or `Sel.edges.island("f:4")` |
| Face neighbors across shared edges | `Sel.faces.indices(9).grow(2, stop_at_uv_seam=True)` |
| Contained in a box, in world or part coordinates | `Sel.vertices.bounds(lo, hi)`, `Sel.faces.local_bounds(lo, hi)` |
| Box overlap or center in a box | `Sel.faces.bounds(lo, hi, "intersects")`, `Sel.edges.bounds(lo, hi, "center")` |
| Closest matching center within a radius | `Sel.faces.nearest(point, radius=.05)` |
| Nearby vertices, restricted by a second predicate | `Sel.vertices.near(point, .02) & ~Sel.vertices.loose()` |
| Two known endpoints or a list of IDs | `Sel.edges.between(4, 7)`, `Sel.faces.indices(2, 7, 8)` |
| Edge characteristics | `Sel.edges.sharp(35) & Sel.edges.length(min=.02) & ~Sel.edges.uv_seam()` |
| Face characteristics | `Sel.faces.sides(4) & Sel.faces.area(max=.1) & Sel.faces.normal("y")` |
| Mark an area for later edits | `pk.edit_mesh().tag_faces(area, "rim").commit()`, then `Sel.faces.tag("rim")` |

- An island follows shared vertex IDs. A `grow` step crosses an edge with exactly two incident faces. Touching at one vertex does not allow growth across it.
- `bounds` and its alias `world_bounds` always take world coordinates. `local_bounds` always takes part coordinates. Default `inside` requires the whole element. `intersects` tests overlapping axis-aligned bounding boxes. `near` and `nearest` use local coordinates unless you set `.space("world")`.
- A center is the vertex, edge midpoint or arithmetic mean of polygon vertices. Ties go to the lowest ID in each part. This is a center-distance query. A large face under a point can have its center far away.
- `pk.select(part, selector)` returns counts and IDs. `pk.pick(part, selector)` makes a nonempty reference with the current revision and snapshot hash. Use it at the start of an edit and pick again after a change. For large sets, pass a selector directly to the edit to avoid transferring every ID.

## Create and remove elements

```python
from polykeel import PolykeelSession, Sel

with PolykeelSession() as pk:
    pk.load_mesh([], [])
    (pk.edit_mesh().add_vertex([0, 0, 0]).add_vertex([1, 0, 0])
     .add_vertex([0, 1, 0]).add_edge(0, 1).add_face([0, 1, 2]).commit())
    pk.edit_mesh().delete_face(0).add_edge(0, 2).commit()
    pk.edit_mesh().delete_edge((0, 2)).delete_vertex(2).commit()
    assert pk.select("mesh", Sel.vertices.loose())["count"] == 2
```

- Pass integers to operations with a known element type, or addresses such as `"v:3"`, `"e:0"` and `"f:8"`. Prefer endpoint pairs over edge numbers, which can change after a topology edit. In a single indexed session deleted vertex and face IDs stay vacant. Read `next_vertex` and `next_face` from `pk.query("mesh")["indexed"]`.
- `add_edge` creates a loose edge. A matching face absorbs it. `connect_edge(a, b)` cuts a diagonal in one shared face. `delete_face` removes the polygon, with edges disappearing on their last use. To remove a referenced vertex or surface edge, opt into `cascade=True`. This removes the incident faces too.
- A commit applies its steps in order. One failure rolls back the group. Use `commit(dry_run=True)` to preview. A new edit gets a fresh operation ID. Retry the same request with its original base revision and ID.

## Subdivide locally

Use `subdivide_edge((a, b))`, `subdivide_face(id)` or `subdivide_selected(selector, levels=2)`. `subdivide(target=selector)` is shorthand. Each level bisects the selected edges. Selected triangles become four triangles. A polygon with four or more sides becomes one quad per corner. Later levels affect descendants of the selection. Existing vertices stay in place by default. Enable [smooth interior subdivision](features/smooth_subdivision.md) for face targets to relax closed interior fans.

Adjacent faces share each new boundary point. An unselected neighbor receives that point in its boundary loop and can gain export triangles. Only the selected region is recursively refined. The cut interpolates each side's corner data independently and preserves hard edges, seams and crease marks. Ambiguous non-manifold edges, inconsistent winding, unsupported concave fans and edits requiring external UV rebinding fail atomically. The level range is 1–10. The growth estimate for the requested cut must fit the four-million-element budget, regardless of the size of the original mesh.

For smooth surfaces in a regular scene, use the existing Catmull-Clark `subdivide(levels=1, selector=...)`. Its selector controls smoothing weights on shared topology.

## Large meshes and files

`pk.load_mesh(positions, triangles, edges=None, part_id="mesh", prepare=True)` keeps one indexed mesh in a session. Provide rows, contiguous little-endian buffers or local file paths. Binary records have no header. Positions are three float64 values in XYZ order, triangles three uint32 indices, loose edges two uint32 indices. NumPy is optional. Use existing files to minimize Python memory. Set `prepare=False` to build indexes on first use.

`files = pk.save_mesh(directory)` writes `indexed.json` and versioned geometry files. Reload with `pk.load_mesh(files["positions"], files["triangles"], edges=files["edges"])`. Saving compacts IDs, triangulates polygons and keeps loose edges. Tags, polygon identity and editing history remain session data. OBJ and GLB surface exports report any loss of loose edges.

The single-mesh path uses the existing `load`, `query`, `patch` and `compile` messages. It accepts appended `mesh_edit` steps, including direct cuts, tag edits, [PNG stamps](features/height_stamp.md), inset and extrusion. [Soft movement](features/soft_move.md) and [isolated captures](features/inspect.md) use the live indexed mesh. Use a regular scene for the full modifier stack, comparison history, scene checks and handoffs. The [CPU measurements](../benchmarks/local_edit/README.md) separate index preparation, repeated operations, and full file export.
