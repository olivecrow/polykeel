# Keel mesh exchange · v1

Use this contract to pass a triangulated part to a UV author, return coordinates, then prepare paired geometry for a baker. [JSON Schema 2020-12](../schemas/v1/handoff.schema.json) defines the three existing records. The [door and handle](../examples/door/README.md) are a complete file example. You can read or prepare the records without installing the tools.

For new models PolyKeel preserves corner attributes and accepts external attachments. Use [legacy recovery](features/legacy_snapshot.md) to freeze an old UV stack or PBR values into a separate file. Geometry, selection and inspection work without a sibling tool.

## Who produces each file?

| Record or step | Producer | Consumer and evidence |
| --- | --- | --- |
| `uv_handoff_export` | PolyKeel `compile` with `uv_handoff` | Read the manifest, OBJ, ordered corner map, channels and digests. |
| UV creation and validation | [UVKeel](https://github.com/olivecrow/uvkeel/blob/v1.0.0-beta.1/docs/cli.md) or another UV author | Preserve the corner mapping and check stored UVs per texture set. |
| `uv_attachment` | UVKeel `map` or `pack` on bound input, or a host | PolyKeel resolves a scene resource, validates identity and indices and binds it to a variant. |
| `bake_handoff` | PolyKeel `compile` with `bake_handoff` | Verify High, Low and optional cage files for each pair. |
| Bake request and result | [BakeKeel](https://github.com/olivecrow/bakekeel/blob/v0.1.0-beta.1/docs/usage.md) or another baker | Check coverage and output files after transferring the selected maps. |

### 1. Freeze one revision

Keep original assets read-only. Record the scene, source revision, stable asset and part IDs, active variant and placement ID where instances differ. The example has scene `Door`, export asset `door` and parts `door` and `handle`. The Low variants are named `low`. The High parts can have a different topology.

Resolve file paths from the manifest that names them, including generated job directories. Resolve scene resources from the scene. Stage fresh outputs under a host-approved root. Reject references that escape that scope. Retain a complete previous result until the next manifest and payloads pass validation.

Use `schema_version: 1`. Preserve `blake3:` values supplied for geometry and topology. They identify model content. For payload integrity, compare actual byte length and BLAKE3 of the file bytes with `extensions.outputs` when supplied. The `blake3` file field holds a bare hexadecimal digest. Never substitute an OBJ file digest for a geometry digest.

For an external model, export the final triangles once and assign stable IDs before any seam edits. Keep a table of triangle index, corner index, source vertex, source face, material slot and named UV arrays. Record the native geometry digests if they exist. Without PolyKeel-compatible source digests, keep a host-owned exchange or import the base into the provider first. Do not manufacture a binding against a different triangulation.

### 2. Preserve coordinates and corner order

Use the declared units, handedness, forward and up vectors. The sample's local frame is right-handed, meters, +Y up and +Z forward. Read `extensions.coordinates` on the UV export and `coordinates` on the paired handoff. Preserve the pivot. For the paired meshes, apply the recorded `extensions.transform` exactly once. For an external source record its transform and instance separately if the UV record lacks them.

Use final face order and winding. OBJ face indices start at 1. The corner stream starts at 0, with three entries per triangle. A shared position can have several UVs or normals. Retain per-corner normals, hard edges, smoothing splits and material slots. If converting axes, handle a mirrored transform's winding and transform normals with the inverse transpose. An OBJ lacks a portable tangent basis. Agree on the tangent generator, sign convention, normal-map Y direction and final triangulation with the target renderer before baking.

### 3. Attach and audit a channel

Read `corner_map_path` and `mesh_path` from `uv_handoff_export.json`. The map carries each corner and can carry `uv_channels`. Read both `existing_uv_channels` and `authored_uv_channels`. External binding status `none` can coexist with valid authored coordinates.

For `uv_attachment`, copy the original part ID, variant and both source digests. Set a distinct channel such as `bake_uv`, `indexing: corner` and `encoding: float32x2`. Pair each `data[i]` with the source corner indicated by `corner_map[i]`. Cover every corner exactly once with finite values. When provided, `corner_mapping_hash` hashes the ordered sequence of little-endian unsigned 32-bit corner indices. The [sample attachment](../examples/door/door.uv.json) uses inline data and an identity map. Its [scene resource](../examples/door/bound.json) binds the name on the Low variant.

Validate the coordinates after rounding to the target precision, independently per texture set. Record resolution, padding in pixels, chart membership and intended stack policy outside the strict record unless an extension supports them. Convert normalized UVs to pixels before a pixel-based audit. Reject overlap, insufficient separation, collapsed triangles, out-of-bounds charts or a truncated audit unless explicitly covered by the selected layout policy.

**Check the actual OBJ.** This exporter selects one eligible channel, preferring `uv0` and otherwise the first eligible name. A successful attachment does not choose the channel in the OBJ. Follow each face's texture index to its `vt` value and compare the resulting ordered stream with the intended channel. If they differ, choose an unambiguous export or reconstruct the selected stream with a verified host mapping before proceeding.

### 4. Deliver pairs

Match each `pair_id`, part ID, transform and material identity. Preserve `material_slots` and `id_mapping`. Here `door_pair` uses oak, `handle_pair` uses bronze, each with a separate texture set. Check Low and cage vertex count, ordered indices, topology digest and local frame. Inspect cage fit separately. Matching topology alone cannot establish projection coverage.

The host supplies the texture set, UV name, resolution, maps, projection distances and output conventions separately. With BakeKeel, put a selection file beside `bake_handoff.json` and include every pair. For the sample's `bake_uv`, set `uv_proof.channel`, `uv_proof.low_sha256` for the actual Low file and `uv_proof.corners` in OBJ face order. Build that array from the verified attachment using `corners[corner_map[i]] = data[i]`. Use separate sets for the two overlapping tiles. Run `plan`, `run` and `check` with the [baker's request format](https://github.com/olivecrow/bakekeel/blob/v0.1.0-beta.1/examples/job.json).

| Failure exercise | Expected stopping point |
| --- | --- |
| Replace the door's `source_topology_hash` with `blake3:` and 64 ones in a scratch copy. | The observed PolyKeel build rejected the attachment. Re-export the changed source before attaching. |
| Keep an authored `uv0` beside a different `bake_uv`. | The host must compare the OBJ stream. Stop before transfer if the required channel is missing or ambiguous. |
| Reorder indices in a cage or substitute a different cage. | Reject the mismatched file before projection. Verify the digest and ordered indices even after export. |

## Interpreting tool results

For a JSON `check` job require exit 0, `ok:true` and `passed:true`. A successful export with `passed:null` establishes no texture verdict. UVKeel's C validation status 0 still requires checking all violation counters and `incomplete`. See [one-shot and native CLI behavior](agent-use.md).

This optional **host-authored observation** summarizes a check in the sample. The host supplies tool identity, version, paths, settings, aggregation and status. It reads the counters from the library. None of the three exchange records requires this wrapper.

```json
{
  "tool": "uv_tools",
  "version": "1.0.0",
  "abi": "0x00010002",
  "operation": "validate",
  "inputs": ["examples/door/door.uv.json"],
  "outputs": [],
  "settings": {"resolution_px": [512, 512], "padding_px": 4},
  "status": "completed",
  "passed": true,
  "counts": {"overlaps": 0, "padding_violations": 0, "collapsed": 0, "outside": 0},
  "incomplete": false,
  "diagnostics": []
}
```

Keep file schema, release tag, executable version, session protocol and native ABI separate. Preserve required v1 meanings. Use existing `extensions` objects where allowed. Strict readers can reject new top-level fields. Keep additional host data separate when no extension point exists. An incompatible record needs a new version and migration instructions.
