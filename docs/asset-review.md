# Review a mesh

Use a [matching binary and SDK](asset-integration.md). The examples below are implemented on development. Work in metres. Run the CLI examples from the package root. Use a new output directory for each write. A GPU adapter is needed only for capture.

```sh
polykeel describe --json
polykeel check --request examples/asset-review/check.json --json
polykeel inspect --request examples/asset-review/inspect.json --json
```

The [fixture](../examples/asset-review/fixture.json) contains two shells and three crossing triangle pairs. [The check](../examples/asset-review/check.json) expects exactly those two groups and restricts the joint to a box. Removing the review options reports both `DISCONNECTED` and `PENETRATION`.

## Reuse work

Use a path for a large asset. A single check is `polykeel.check_asset("part.obj")` in Python or the following request on stdin for `polykeel check --request - --json`.

```json
{"interface_version":1,"request_id":"qa","inputs":{"asset":"part.obj"},"params":{}}
```

On the CLI, `output_dir` retains a complete `review.json` even on exit 3. With the SDK on `PYTHONPATH`, inspect the same file several ways without reloading it.

```python
import json
from pathlib import Path
from polykeel import PolykeelSession

job = Path("examples/asset-review/check.json")
options = json.loads(job.read_text())["params"]["review"]
with PolykeelSession() as pk:
    pk.load_asset(job.with_name("fixture.json"))
    print(pk.check_asset()["counts"])
    qa = pk.check_asset(**options, details=True)
    assert qa["passed"]
    print(qa["part_costs"], pk.asset_faces(2, 4))
    pk.inspect_asset("out/compare", views=["front", "iso_fr"], modes=["clay", "wireframe"])
```

A session caches geometry, component labels, topology, spatial queries and render batches. Changing only the expected parts or joint rules reuses the witnesses. Changing `z_fighting_distance` repeats spatial checks. Hidden candidates are computed on demand. Reload edited files explicitly. This review path is read-only. Use [local editing](local-edit.md) or the [scene API](operations.md) to model.

## Input identity

- **OBJ** keeps position, UV and normal references, object (`o`), group label (`g`) and `usemtl`. A group line with multiple names is one source label. Triangle order stays intact. Polygons use the existing triangulator and retain the source polygon ID. Without an authored pivot, the file origin is used. Missing material companions produce warnings in review. Keep relative companions within the source directory.
- **GLB** accepts static geometry with an embedded buffer. It walks the default scene, places node instances in world space and retains the world transform, node origin, primitive, material index and corner data. Part identity uses `extras.part_id`, then node or mesh name, then an index. Duplicate names are disambiguated. The original node name remains in `placement`. A reflected placement changes winding only in derived QA and render data. Supply evaluated geometry for skins and morphs. Use [file check](../examples/file-check/README.md) for the stricter PolyKeel export contract.
- **Indexed JSON** accepts `positions` as XYZ rows and `triangles` (alias `indices`) as zero-based triplets. Pass a small dict inline or point to a manifest. The CLI job limit is 8 MiB. A manifest can instead name two sibling raw little-endian files, float64 XYZ positions and uint32 triangle triplets. Optional `uvs` and `normals` are per position, `corner_uvs` and `corner_normals` are per triangle corner. Choose one representation per attribute. `part` defaults to `asset`, `pivot` to zero. Optional `surfaces` must cover all triangles in order with `first` and `triangles`. Each can set `part`, `pivot`, `group`, `material` and `material_index`.
- Group and material labels never define connectivity. Exact seam joining is enabled for GLB and opt-in for indexed geometry (`join_seams:true`). It joins identical coordinates within a placed part for topology only. Use distinct part IDs for coincident pieces. No distance-based welding occurs. A part can span multiple ranges.

From a Three.js script use [indexedAsset](../examples/asset-review/three.mjs) with a single static `BufferGeometry`. It reads the full geometry in its own coordinates. Set `joinSeams` when vertices split at attribute boundaries. Pass names in draw-group order. Use GLB for a hierarchy or instancing.

```js
import { writeFileSync } from "node:fs";
import { indexedAsset } from "./examples/asset-review/three.mjs";
writeFileSync("geometry.json", JSON.stringify(indexedAsset(geometry, {part: "piece", joinSeams: true})));
```

## Specify assembly intent

Use the following fields inside `params.review`, or as Python keyword arguments.

| Field | Meaning |
| --- | --- |
| `expected_components` | Default one connected shell per source part. For one part supply an exact positive count or an array of exact group sets, one per shell. Order is irrelevant. For many parts use a map such as `{"body":1,"trim":[["A"],["B"]]}`. Unlisted parts stay strict. |
| `allowed_contacts` | List of rules like `{"groups":["socket","pin"],"bounds":{"min":[0,0,0],"max":[0.1,0.1,0.1]},"required":true}`. Each rule pairs `parts`, `groups` or `components`, optionally together. The two sides are interchangeable. Multiple selectors must match the same two sides. Qualify ambiguous groups with component IDs. |
| `kind` within a rule | `crossing` by default. The entire intersection segment must fit optional world bounds. `interior` admits a sampled containment witness only. `required:true` catches an intended joint with no matching evidence. Same-shell intersections and coplanar overlaps cannot be waived. |
| `require_uv`, `require_normals` | Fail if any corner lacks the authored attribute. Generated display normals do not count. |
| `z_fighting_distance` | Maximum separation in metres for a near-parallel overlap warning, default 0.00005. Exact overlapping surfaces remain errors. |
| [`visibility`](features/face_visibility.md) | Use [one-call placement and review](features/automatic_visibility.md) or choose exterior views and point probes. Try [perspective tiles, orbits and automatic probes](features/visibility_sampling.md) for small faces or interiors. Combine with the ray test to select their intersection. |
| `hidden_candidates` | Test nine outward rays from each face center. Full results contain `candidate_faces`. Sampling cannot prove permanent invisibility. No faces are deleted. |

A proper crossing needs positive intersection length and vertices on both sides of each plane (1e-9 m tolerance). Tangent contact alone is allowed. Closed-shell containment is sampled when there is no transverse crossing. It does not measure overlap volume. A required crossing cannot certify clearance or a flush joint.

## Read the result

Check `passed` first. `counts` includes all codes. CLI diagnostics contain at most two groups. Session summaries include up to three. Each example has source face IDs, part, component, group, material and a position in metres. Request `details=True` in a session or read `review.json` for ordered `surfaces`, `shells`, `part_costs`, `group_costs`, `contact_pairs` and extra examples. Look up up to 64 source triangles with `pk.asset_faces(*ids)`. IDs are zero-based and specific to the loaded revision. OBJ attribute indices refer to UV and normal records. GLB references identify accessors.

- Errors include open boundaries, non-manifold edges and vertex fans, inconsistent winding, inverted or zero-volume shells, degenerate and coincident faces, missing required attributes, non-unit or reversed normals, assembly mismatches, unexpected crossings, interior overlaps and coplanar overlap.
- `Z_FIGHTING` and missing material files are warnings. `PLANAR_REDUNDANCY` estimates removable triangles within constrained planar patches. Degenerate input skips the estimate. `HIDDEN_CANDIDATE` is informational.
- `positions` counts stored positions. `topology_positions` counts used positions after the topology policy. `split_vertices` counts distinct used position/UV/normal records. `split_overhead` is the sum of per-part excess over topology. `group_costs` separates material ranges within a group. Do not sum group vertex counts to estimate asset cost. Groups may share vertices.
- Contact counts are triangle pairs. A pair record's `bounds` encloses representative crossing midpoints or containment samples. Choose allowance bounds from the design. Do not turn observed contacts into blanket permissions.

## Preview and compare

For a preview-first session with the `load_preview` capability, start with `pk.inspect_asset("out/first", source="part.obj", views=["front","back"])`. File loading and GPU startup overlap. Continue with `pk.check_asset()` or request more views without a source. For review without rendering, keep the CPU-only `pk.load_asset(...)` path. [Session fields](features/load.md).

Pass `params.preview` to the `inspect` job or keyword arguments to `inspect_asset`. [Example request](../examples/asset-review/inspect.json). Paths in CLI jobs are relative to the job file, or the current directory on stdin and in SDK calls.

```python
from polykeel import inspect_asset

result = inspect_asset("part.obj", "out/review",
    views=[{"direction":"front", "distance":.8, "fov_deg":45, "reference":"photo.png"},
           "back", "right", "iso_fr", {"direction":"front", "focus":{"group":"rim"}}],
    size=[960, 720], modes=["material", "normal"],
    lights=[[-1,1,.5], [1,.2,.4]],
    materials={"*":{"base_color":"color.png", "normal":"normal.png",
                    "metallic":{"path":"packed.png","channel":"r"},
                    "roughness":"roughness.png", "ao":{"path":"packed.png","channel":"g"}}},
    compare=["revision-b.obj"])
print(result["manifest"], result["warnings"])
```

- View names are `front` (+Z), `back`, `right` (−X), `left`, `top`, `bottom`, `iso_fr`, `iso_fl`, `iso_br` and `iso_bl`. A vector points from target toward camera. Supply `target` or `focus` on a part, group or source face. Focus frames a region while retaining occluders. `distance` measures from the target. FOV is vertical. View settings override request defaults. Light directions use camera space.
- For a surface detail, set `{"direction":"front","ray_origin":[0,0,2],"distance":0.55}`. A ray from that world origin along the viewing direction determines the target. A miss fails the request. Use one of `ray_origin`, `target` or `focus` per view. A ray or `measure_distance:true` adds primary-subject `measurements` with the nearest point, eye-to-surface distance in metres and any picked face. A nearby protrusion can be closer than the target.
- Modes are `clay`, `wireframe`, `normal` (corner), `face_normal` and `material`. One snapshot per view locks projection for all modes, lights and comparisons. The primary capture budget is 256 per request, including variants. `captures.json` records the cameras, dimensions, lights, modes, backend, files and warnings. Each comparison adds an absolute difference PNG. Replace the subject, the complete `materials` dictionary or both with `compare:[{"asset":"other.glb","materials":{...}}]`.
- Use `reference` for a side-by-side photo, or `{"path":"photo.png","blend":"alpha","opacity":0.5}` for a fitted overlay. Other blends are `pair`, `outline` and `difference`. Match the camera to the photograph yourself.
- Material overrides apply in order of `*`, source name, then `#index`. `base_color` accepts linear RGB(A) or an sRGB image. `normal` takes a tangent-space image with optional `invert_normal_y`. Specify `roughness` or `smoothness`, plus `metallic`, as existing linear maps. Numeric PBR overrides are rejected. Inspection maps affect only the preview. `ao` accepts a linear map. Scalar maps default to red or accept `{"path":"mask.png","channel":"a"}` for any RGBA channel. UV origin defaults to `top_left` for GLB, `bottom_left` otherwise. Use `uv_origin` to override it. Maps require complete UV0 on the affected material. Supply explicit maps for GLB. Only its scalar and color factors are imported for preview.

## Sampling

Run `python examples/asset-review/model.py out/samples` with [the SDK](../sdk/python/polykeel.py) on `PYTHONPATH`. [The sample](../examples/asset-review/model.py) mixes explicit triangles with procedural nodes, exports a GLB and checks the exported mesh.

- `pixel_tolerance(distance, fov_deg, height_px, pixels=.5)` estimates world-space error at a chosen depth. `adaptive_curve(point, tolerance=...)` samples a 2D or 3D function over [0,1] and tests quarter-point chord deviation. `closed=True` omits the duplicate endpoint.
- `preserve_samples=True` in a loft keeps authored section points and stitches rings by relative sample index. Align winding, feature order and starting phase across sections. Default loft resampling remains available.
- `Geo.relief(size, height, ...)` creates an open XY surface centered at the origin. Height runs along +Z. More samples are placed where the measured interpolation error exceeds tolerance. Neighboring cells share border points. Use `solidify` for thickness. Both adaptive helpers need an initial grid fine enough to hit narrow features. They raise errors when refinement exceeds the requested budget.

## Scope

The implemented checks are geometry and display checks. Atlas overlap, bake padding, renderer-specific tangent agreement and design-specific dimensional acceptance need separate validation. Automatic image registration, certified hidden-face removal and automatic repair are outside this interface.

For source triangle subsets and point or edge markers see [isolation](features/asset_isolation.md). Use [the two-plate example](../examples/selection-review/isolate.json) to compare simple lighting with wireframe.
