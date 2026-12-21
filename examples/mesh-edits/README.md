# Deform and edit a mesh

For adding or deleting individual elements, selecting a region on overlapping islands and subdividing one edge or face, see [Edit part of a mesh](../../docs/local-edit.md).

Run from the repository root. Each entry in [recipes.py](recipes.py) returns a `Scene` builder. With no directory, the script prints build counts. Pass a new directory to save all five files.

```sh
cargo build --release -p polykeel-cli
python examples/mesh-edits/recipes.py
target/release/polykeel build examples/mesh-edits/ribbon.json
target/release/polykeel patch --request examples/mesh-edits/preview.json --json
```

Use a part handle or, after loading [bisect.json](bisect.json), `edit = pk.edit(pk.scene_id, pk.revision, "change").part("block")`. Queue the cut with `edit.bisect([0, .5, 0], "y", space="local", keep="negative", cap=True)`. Check `edit.commit(dry_run=True)["would_apply"]` before `edit.commit()`. [File jobs](../../docs/agent-use.md#compact-json-jobs) write to a new directory.

| Scene | Expected result | Rejected patch |
| --- | --- | --- |
| [bend](bend.json) | Five 0.4 m sections, 90° turn, eight triangles | [Empty source interval](bend.fail.patch.json) |
| [ribbon](ribbon.json) | Four hits, one miss, one unselected vertex | [Strict miss](ribbon.fail.patch.json) |
| [grow](grow.json) | First two of four faces receive accent | [Four faces exceed guard](grow.fail.patch.json) |
| [bridge](bridge.json) | Eight side quads, zero open edges | [Incompatible winding](bridge.fail.patch.json) |
| [bisect](bisect.json) | Closed half cube, 0.5 m³ | [Empty result](bisect.fail.patch.json) |

[Preview](preview.json) applies a [second cut](quarter.patch.json) in memory. To test a failure, replace both input filenames with a scene and its rejected patch. Neither preview nor failure changes the input or revision.

## Geometry

For a transformed part, pass world-space corners to `Sel.vertices.bounds(lo, hi)` even if the selector uses `.space("local")`. To diagnose an unexpected count, load the scene before the edit and call `pk.select(part_id, selector)["count"]` without the `.expect(...)` guard.

Create the scene with a space-free ID, e.g. `Scene("Panel_01")`. When you expect `n > 0` vertices, `Sel.vertices.world_bounds(lo, hi).expect(n)` catches an empty selection. The count includes misses. Check `pk.build()["projection"]["projected"]` for hits.

- `curve_deform(path, axis="+Z", source=(0, 2))` fits increasing signed local coordinates `dot(position, axis)` to an open path by [arc length](../path-fence/README.md#sample-first). Sections are offsets from the axis through the origin. Use ±X, ±Y or ±Z. Polylines, cubic Béziers and Catmull–Rom paths use transported tangent frames and 0.0005 m default tolerance. Keep every vertex in range. Supply at least two rows plus one per polyline turn, or three for a bent spline. Put rows at sharp turns. The edit adds none. Remove zero-length spans or reversals. For folds, add rows or narrow the section.
- `project_vertices(selector, targets, direction="-Y", max_distance=3)` casts normalized world rays from selected vertices. The nearest listed part wins, excluding the source. Pass IDs or handles (scene `target_parts`). `normal_offset` defaults to 0 m along the world triangle normal. A miss fails the edit. Adjust direction or distance, or set `keep_on_miss=True`. Read `projection.projected` and `projection.kept_on_miss` in build summaries or file results (`extensions.projection` in session patches). Cached edits count once per source.

Both keep connectivity and corner UVs. Instances share the edited mesh. Break projection cycles and use explicit transforms when an edit affects its own placement.

## Topology

- `Sel.faces.tag("start").grow(1).expect(2)` adds one shared-edge step. Zero keeps seeds. Omit steps for a connected region. Combine predicates first and guard the final count last. `max_angle_deg` is inclusive in selector space. `stop_at_material`, `stop_at_hard_edge` and `stop_at_uv_seam` default to false. They test current slots and marked edges. Part material overrides run after modifiers. On `SELECTOR_GUARD_FAILED`, check the actual count with `pk.select` using the unguarded selector and narrow the seed or reduce growth.
- `bridge_loops(first, second, offset=0, reverse=False)` joins two disjoint simple boundary rings of equal length. List each current vertex ID once. Pair the first vertex with `second[offset]`, then step forward or backward to match winding. Faces use role `bridge`, the adjacent first-ring slot or `material`, and existing corner values from the two boundaries.
- `bisect(point, normal, space="world", keep="positive")` keeps the normal side or use `"negative"`. Specify `local` or `world`. Whole coplanar faces default to `coplanar="keep"` or use `"discard"`. Split corners interpolate UVs, colors and normals per face. Cuts stay open by default. Use `cap=True` only for disjoint simple closed cut loops. Caps use role `cut`, hard rims, existing corner values from adjacent edges, and one adjacent slot or `cap_material`. An outside plane keeps the mesh or fails on an empty result.

`tag` labels bridge faces or caps. New faces inherit adjacent values. Check their layout in an external UV tool before texturing. On `UV_REBIND_REQUIRED`, detach the stale external stream and bind a fresh [handoff](../../docs/exchange.md) for the edited mesh.
