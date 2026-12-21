# Modeling operation index

[CLI jobs and sessions](agent-use.md) | [Scene schemas](../schemas/v1/) | [Python signatures](../sdk/python/polykeel.py) | [Fixture results](measurements.md#static-world-fixtures)

Start with `polykeel describe --json`. Check `features` for modifier support and `check_glb`, and `session.only` for the samplers. Use a [source build](../README.md#build-the-lamp) and the matching SDK.

Use meters and XYZ vectors in the sample frame (right-handed, +Y up, +Z forward). Angles below are degrees. SDK defaults below need explicit fields where the scene schema requires them.

## Start with an existing asset

Use `check_asset(path)` for geometry QA and `inspect_asset(path, out_dir)` for previews. For a loop use `pk.load_asset(source)`, `pk.check_asset()`, `pk.asset_faces(12)` and `pk.inspect_asset(out_dir)` on one `PolykeelSession`. See [asset review](asset-review.md) and [integration changes](asset-integration.md).

## Build only the unique shape

| Need | Python call |
| --- | --- |
| Revolve a section | `scene.lathe("foot", [(.1,0),(.08,.04)], segments=curve_segments(.1,.0002))` |
| Sample a 2D profile or 3D sweep | `adaptive_curve(point, tolerance=pixel_tolerance(.6,45,1080))` |
| Keep unequal authored rings | `scene.loft("rim", sections, preserve_samples=True)` with `loft_preserve_samples` |
| Vary a local height field | `Geo.relief((.1,.2), height, tolerance=.0001).solidify(.002, offset=-1)` |
| Repeat a detail | `scene.box("pin",.01).radial_instances(8, center=[0,0,0], radius=.1, axis="z")` |
| Mix explicit faces with generators | `scene.poly_build("detail", vertices, faces)` |

Run the [adaptive modeling example](../examples/asset-review/model.py). The [sampling notes](asset-review.md#sampling) explain units, tolerances and budgets.

## Change a part

`Scene("Stand")` creates a scene. Scene and part IDs must match `[A-Za-z_][A-Za-z0-9_.-]*` (no spaces). Adding a shape with `scene.box("p", 1)` returns a `PartHandle`. These methods append to its modifier stack and return the same handle. Names in parentheses are equivalent Python calls. In a session, Edit queues changes and returns itself until commit. Compact arrays belong in patch `do`. A mixed edit can use full `ops` instead.

| Intent | Python | Scene modifier kind | Compact edit |
| --- | --- | --- | --- |
| Catmull-Clark subdivision | `subdivide(1)` (`sub`) | `subdivide` | `["sub","p",1]` |
| Relax vertex positions, possibly changing silhouette | `relax_vertices()` (`fair`, part only) | `fair` | none |
| Smooth shading without moving vertices | `smooth_shading(45)` (`smooth`) | `smooth_shading` | none |
| Bevel sharp edges with weighted normals | `edge_finish(.01)` (`finish`) | `edge_finish` | `["finish","p",0.01]` |

- Subdivision defaults to one preview level. Final levels follow preview unless supplied separately as the next argument. `sub` never subtracts.
- Fairing defaults to one Taubin iteration at strength 0.5. Edge finishing takes width, defaults to two segments and a 30-degree threshold, and leaves the stack editable.
- To checkpoint a stack prefix, use Edit `freeze_modifiers("m1","saved")` (`freeze`) or `["freeze","p","m1","saved"]`. Full patch op `freeze_modifiers` evaluates through modifier ID `m1` inclusive. The shorthand uses the final profile and retains the recipe. Later modifiers remain live.

## Deform geometry and edit topology

[Pick and edit a region](local-edit.md) using an island seed, a box and properties such as area or normal. For a linear cut, use `part.subdivide_edge((a, b))`, `part.subdivide_face(2)` or `part.subdivide_selected(selector)`. These append a `mesh_edit` step. For repeated changes on a large mesh, keep the indexes in one `pk.load_mesh` session.

Use these on a part handle or an Edit with a selected part. Optional stack metadata is limited to `id`, `enabled` and `extensions`. They return the same handle or Edit and append scene modifiers or full patch `insert_modifier` operations. Part methods here edit the base stack. If a variant replaces `modifiers`, edit that list or omit it to inherit the stack. The face selector also works in `pk.select` and material overrides. See [five runnable recipes, scene files and failure patches](../examples/mesh-edits/README.md).

| Intent | Python | Scene field |
| --- | --- | --- |
| Bend a segmented mesh onto an open path | `part.curve_deform(path, axis="+Z", source=(0, 2))` | `curve_deform` |
| Select vertices inside a box | `Sel.vertices.bounds(lo, hi)` takes world coordinates even with `.space("local")` | selector `bounds` |
| Drape selected vertices on named parts | `part.project_vertices(vertices, "ramp", direction="-Y", max_distance=3)` | `project_vertices` |
| Expand faces by shared edges (`grow_faces`) | `Sel.faces.tag("start").grow(1).expect(2)` | selector `grow` |
| Join two boundary rings in one mesh | `part.bridge_loops(first, second, offset=2, reverse=True)` | `bridge_loops` |
| Cut and close one side | `part.bisect([.5, 0, 0], "x", space="local", cap=True)` | `bisect` |

For [small world details](../examples/world-details/README.md), Python and scene modifiers use the same names. Axis intervals are signed local meters from the pivot. Start with a segmented mesh. Preview with `edit.commit(dry_run=True)` and check `would_apply` before committing. Build `edits` or patch `extensions.edits` give per-modifier measurements for the last three rows.

Even a preview can raise `PolykeelError` if `transfer_surface` exceeds `max_distance`. Check `exc.native_code` for `ATTACHMENT_UNRESOLVED`, adjust the alignment or limit and retry from the unchanged scene.

| Intent | Python | Effect |
| --- | --- | --- |
| Make a circular elbow | `part.bend(90, axis="y", toward="x", interval=(0, 2))` | Turn +Y toward +X. |
| Narrow a column | `part.taper(.5, axis="y", interval=(0, 2))` | Halve both transverse dimensions at the top. |
| Turn a fin | `part.twist(90, axis="y", interval=(0, 2))` | Rotate sections about +Y. |
| Cut a quad strip | `part.loop_cut((0, 4), .25)` | Split the ring a quarter along edge 0 → 4. |
| Clean a flat trim | `part.cleanup()` | Repair, weld matching boundaries and merge safe triangle pairs. |
| Copy nearby shading | `part.transfer_surface("wall", max_distance=.005)` | Sample world-space normals within 5 mm. Add `materials=True` for slots. Positions stay fixed. |

## Edit and check LOD0

For reproducible v1 jobs use the [selection and review examples](../examples/selection-review/README.md). Look up each option in the [feature index](usage.md). Keep scene [parameters](features/metadata.md) for annotations.

- Follow folded geometry with [geodesic soft moves](features/geodesic.md). Use [smooth local subdivision](features/smooth_subdivision.md) for selected faces with a fixed perimeter.
- [Aim at a point](features/look_at.md) independently of the selected part or element. [Isolate external geometry](features/asset_isolation.md) for a single mesh, triangle, edge or vertex.
- Check [penetration tolerance](features/penetration.md) on closed convex parts and [LOD silhouette changes](features/lod_deviation.md) in named cameras. Inspect measurements before changing thresholds.
- [height_stamp](features/height_stamp.md) uses `part.height_stamp("f:0", "height.png", center=[0,0,0], direction=[0,0,1], up=[0,1,0], size=[1,1], height=.01)` on an existing selection.
- [soft_move](features/soft_move.md) uses `part.soft_move("v:0", [0,.01,0], .02, falloff=.04)`. Use either edit on an indexed mesh or scene part.
- Set [wall slots](../examples/tiled-wall/README.md) on each part and [exchange corners](exchange.md) with an external author if needed. Use [legacy snapshots](features/legacy_snapshot.md) for old recipes.
- Export the loaded scene with `path = pk.compile("out")["geometry_path"]`. The GLB goes into a job subdirectory. Pass the returned path to `check_glb(path)`.
- [Check the compiled file](../examples/file-check/README.md) with `reply = check_glb(path, budgets={"placed_triangles": 48})`. This read-only SDK function runs the `check` job with `inputs.glb`. Read `reply["passed"]`, `reply["diagnostics"]` and `reply["result"]["cost"]`. No default budget. List intentional openings with `allow_open=["ribbon"]`.

## Place, copy or constrain

**Repeat posts at fixed distances** with `post.place_instances(pk.sample_path(path, spacing=1.5))`. Here `pk` is a `PolykeelSession`. Sampling returns a tuple of PathPlacement records. Placement returns the same part handle and reuses the post for the first record. For three placements use `count=3` in place of `spacing`. See the [fence example](../examples/path-fence/README.md) for curves, axes and limits. For one move with fixed rotation use `along_path` below.

**Scatter on a surface** with `points = pk.scatter_surface("deck", count=12, seed=42, min_distance=.25)` after loading the deck. Read `points.shortfall` and pass the iterable `ScatterResult` to `stud.place_instances(points)`. [The ramp](../examples/world-details/README.md#scatter-studs) uses selected faces, world area and normal alignment. Both samplers leave the scene unchanged.

Use `scene.relation(id, kind, **fields)` for the following relation kinds. It returns the builder. Evaluation applies placement before enforcing constraints. A violation can fail a build even without a check job.

| Kind | Fields | Effect |
| --- | --- | --- |
| `along_path` | part, path, t | Set one translation at t in [0,1] by interpolating sampled points. Rotation stays fixed. Equal t steps need not cover equal distances. |
| `inside` | part, container, optional clearance (0) | Require containment in a closed manifold with the given gap. No repositioning. |
| `keep_clear` | part, obstacles, clearance | Require static separation from listed obstacles. No automatic repair. |

For another placement of a shared part use `scene.instance("copy","p",translation=[2,0,0])` (returns builder). For repeated geometry in one part use `Geo.box(1).linear(3,[2,0,0])` (node op `linear_array`). Geo expressions return new nodes and leave their inputs intact.

## Choose a sweep

- **Make geometry** with node `op: "sweep"`. Supply a profile node ID, path and frame. Python `Geo.sweep(profile,path)` returns a new geometry expression. `scene.sweep("rail",profile,path)` adds a part and returns its handle. Both accept `profile = Profile.rect(.1, .2)` and `path = [(0, 0, 0), (0, 0, 2)]`, and default to the Bishop frame.
- **Test a swing** with check `kind: "sweep"`. In the [wall scene](../examples/windowed-wall/scene.json), `door_sweep` is a check ID. It tests the door from 0 to -100 degrees around the hinge anchor axis against the post, requiring 0.01 m clearance with 0.001 m tolerance. It creates no mesh and leaves the door in place. [Run the repair example](agent-use.md#preview-a-repair).

## Build in memory

Run from the repository root with a local CLI build.

```python
import sys
sys.path.insert(0, "sdk/python")
from polykeel import Scene, PolykeelSession

scene = Scene("Stand")
scene.box("p", [1, .1, 1]).edge_finish(.01).smooth_shading()
with PolykeelSession() as pk:
    pk.load_inline(scene.to_dict())
    print(pk.build()["total_triangles"])
```

The box starts at its minimum corner [0,0,0]. Pass `center=[0,0,0]` to center it instead. Building returns counts. Use [check](agent-use.md#compact-json-jobs) for a verdict.

## Nested scenes

For a group of linked parts, use [nested prefabs](features/nested_prefabs.md). Inspect differences, preview an Apply target, fork a copy, derive a variant or unpack a local group.
