# Small world details

With a [source build](../../README.md#build-the-lamp), run from the checkout root into a new folder. [details.py](details.py) writes seven editable scenes, reloads them, exports GLBs and [checks](../file-check/README.md) each file with `uv0` required. The recipes use PolyKeel and its Python SDK, which needs only the standard library.

```sh
python examples/world-details/details.py out/details
polykeel build out/details/cladding.json
```

A part method appends a modifier and returns the same handle. An `Edit` queues the same operation until commit. The operation name is also the scene `kind`. To inspect loop cuts, cleanup or transfer read `build()["edits"]` or `commit(dry_run=True)["extensions"]["edits"]`. Reports cover the evaluated stack, including cached steps. Match `part` and `modifier`. The compact file jobs show the first eight and `edits_total` if longer.

## Shape an existing section

Use a signed local axis (`+X`, `-Y`, etc.). `interval=(a, b)` is in meters along that axis from `pivot` (default origin), with `a < b`. Before `a` positions stay fixed. After `b` the final frame or scale continues. Supply enough sections for the turn. These edits add no segments. A zero angle or unit end scale preserves the mesh.

| Asset | Minimal call | Result in this fixture |
| --- | --- | --- |
| Canopy bracket | `p.bend(90, axis="y", toward="x", pivot=(.25, 0, 0), interval=(0, math.pi/2))` | +Y turns toward +X. Radius 1 m, eight bands, 68 triangles. |
| Stone column | `p.taper(.5, axis="y", pivot=(.25, 0, 0), interval=(0, 2))` | Linear transverse scale. Width 0.2 → 0.1 m, 12 triangles. |
| Sunshade fin | `p.twist(90, axis="y", pivot=(.25, 0, 0), interval=(0, 2))` | Right-handed turn. +X ends along −Z, 68 triangles. |

Use a perpendicular `toward`. Increase the bend radius on a folded section. A zero taper scale or reversed twist interval is invalid. Check for self-intersections on large turns. For a varying path use [curve_deform](../mesh-edits/README.md#geometry).

## Scatter studs

```python
import sys
sys.path.insert(0, "examples/world-details")
from details import PolykeelSession, Sel, ramp

scene = ramp()
with PolykeelSession() as pk:
    pk.load_inline(scene)
    points = pk.scatter_surface("deck", faces=Sel.faces.tag("grip").expect(2),
                                density=4, seed=42, min_distance=.25)
    assert points and not points.shortfall
    scene.box("stud", [.05, .02, .05], min=(-.025, 0, -.025)).place_instances(points)
    print(points.area_m2, len(points))
```

`scatter_surface` reads one evaluated placement in a loaded session. Choose a positive integer `count` or points/m² `density` (world area × density rounded to nearest, halves up, possibly zero). It samples triangles by area. `faces` defaults to all polygons. Distances are 3D world meters between points across all selected faces. Check object clearance separately.

`ScatterResult` is iterable. Its `placements` tuple holds `SurfacePlacement` records with world `position`, absolute `rotation_xyzw`, uniform `scale` multiplier and polygon index `face`. [place_instances](../path-fence/README.md) consumes either sampler's records and reuses the first part. Skip an empty result. Save and reload the edited builder before compiling in the session.

- Defaults are `seed=0` (unsigned 64-bit), `min_distance=0`, `align_normal=True`, `scale=(1, 1)` and `rotation_deg=(0, 0)`. Both ranges are ordered pairs. Scale must be positive. Local +Y follows the triangle normal, then yaw turns around it. With alignment disabled yaw is around world +Y.
- Allow at most 65,536 placements. `max_attempts` defaults to 32 × requested, with a ceiling of 2,097,152. Inspect `requested`, `attempts` and `shortfall`. On 4.5 m² the recipe yields 18 studs and 222 total triangles. With `count=10`, 10 m spacing and 21 attempts it returns one and reports nine missing. Reduce the count or spacing.

## Cut the pilaster

`p.loop_cut((0, 4), .25)` follows opposite quad edges from a directed pair of current vertex indices. The default fraction is 0.5. Use `0 < t < 1`. Reverse the pair to measure from the other end. This ring splits four faces, adds four vertices and changes 12 triangles to 20. UVs interpolate independently on each side. Split edges retain hard, seam and crease marks.

A closed ring is required by default. `allow_boundary=True` accepts an open strip with two ends (`closed` is false). A non-quad, pole above valence four, crossing or ambiguous edge aborts the cut. Pick a regular strip. Rebind external UVs after changing topology.

## Clean window trim

```python
import sys
sys.path.insert(0, "examples/world-details")
from details import PolykeelSession, trim_source

with PolykeelSession() as pk:
    pk.load_inline(trim_source())
    edit = pk.edit(pk.scene_id, pk.revision, "clean").part("trim").cleanup()
    preview = edit.commit(dry_run=True)
    assert preview["would_apply"] and not preview["applied"]
    print(preview["extensions"]["edits"])
    assert edit.commit()["applied"]
```

Cleanup is opt-in. Start with a buildable mesh. `repair=True` removes unused positions and isolated degenerate triangles. `weld=True` stitches exact, compatible duplicate boundary edges. `dissolve=True` merges coplanar triangle pairs into convex quads with compatible attributes and affine UVs. Enable at least one step. Ambiguous topology can reject the edit. Keep intentional splits marked or disable the relevant step.

The trim loses one unused position, two duplicate positions and one diagonal. Its two output triangles remain. A second cleanup reports zero changes. Tests retain a 0.00001 m gap, hard edges, UV seams and material boundaries. A merged pair keeps the first face's provenance. Re-evaluate vertex and face selectors after cleanup.

## Transfer a corner patch

`patch.transfer_surface("wall", max_distance=.005, uv_channels=["uv0"], materials=True)` samples another active part in the same scene. The limit is a positive world distance in meters. Defaults copy only normals. Choose named channels, `materials=True` or `normals=False` to narrow the selection. Positions, topology and unselected channels stay fixed.

- Sample each receiving corner on the closest world triangle. Interpolate normals and UVs barycentrically. Ties prefer the aligned face normal, then the face interior and triangle order. A material slot uses the centroid of the largest triangle in each receiving polygon. Later overrides win. Split faces at material boundaries before transfer.
- The rotated, nonuniformly scaled parts share two sharp corners. Eight receiving corners keep their separate UVs and normals. Two materials transfer and `keep` stays unchanged. Maximum hit distance is about 4.243 mm. At 4 mm the whole edit fails with `ATTACHMENT_UNRESOLVED`. Align the parts or change the limit deliberately.
- Use an authored source channel and a writable target channel. Check names or detach an external target binding on `UV_REBIND_REQUIRED`. Avoid cycles. Each instance shares its source mesh. Use separate parts for different correspondences.

[Tests](../../sdk/python/tests/) read the actual GLBs and cover identity inputs, invalid edits, repeatability, spacing, seams, guarded previews and cache invalidation.
