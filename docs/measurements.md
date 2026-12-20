# Reading the evidence

See [Local mesh editing](../benchmarks/local_edit/README.md) for CPU measurements on indexed meshes, including a comparison with Three.js and Blender BMesh. These tests time individual edits and queries in loaded geometry. The production case study below measures entire modeling workflows.

## Desk lamp · repeatable on this source

The [quick start](../README.md#build-the-lamp) uses a procedural scene included with this repository. The table below describes a local Windows x86-64 build of PolyKeel 0.1.0. Preserve the scene file and compare the same fields if you repeat it.

| Command | Observed result |
| --- | --- |
| `describe` | `gpu_initialized: false`, protocol 1, scene schema 1 |
| `build` | `arm` 1,556, `base` 2,928 and `shade` 13,824 triangles, 18,308 total |
| `check` | Topology passed. No diagnostics returned. |
| `compile` | GLB with a `glTF` header, build manifest and no reported losses |
| `capture` | Three 512 × 512 PNGs, one per invocation with matching camera settings |

Counts are useful for spotting a different input or build. A matching count alone says little about appearance, normals, UVs or editing quality.

## Static world fixtures

Run from the source root. The SDK tests use the local CLI and read the exported GLB streams and instance transforms.

```sh
cargo test --workspace
cargo build --release --locked -p polykeel-cli
python -m unittest discover -s sdk/python/tests
```

These results apply to the linked recipes in a local Windows x86-64 build. Changing the segmentation, selected faces or UV channels can change the counts.

| Fixture | Observed result |
| --- | --- |
| [Uneven fence](../examples/path-fence/README.md) | A 1 m segment followed by 4 m gave posts at 0, 1.5, 3 and 4.5 m. Count 3 gave 0, 2.5 and 5 m. |
| [Ribbon and half cube](../examples/mesh-edits/README.md) | Four projected vertices, one kept miss and one untouched vertex. The capped half cube had volume 0.5 m³. |
| [Tiled wall](../examples/tiled-wall/README.md) | 3 and 6 repeats at 512 px/m. Seam error 0 tiles. Moving +0.25 m in X added 0.25 U in world space and zero in local space. |
| [Four bollards](../examples/file-check/README.md) | 12 unique, 48 placed and 12 stored triangles. 24 stored split vertices. A 47 placed triangle limit failed with exit 3. |
| [Bracket, column and fin](../examples/world-details/README.md#shape-an-existing-section) | 90° bend of radius 1 m, top width 0.1 m and 90° twist. |
| [Ramp studs](../examples/world-details/README.md#scatter-studs) | Seed 42 placed 18 in 30 attempts. Minimum separation 0.319 m across the set and 0.614 m between faces. |
| [Pilaster and trim](../examples/world-details/README.md#cut-the-pilaster) | One closed cut added four vertices. Cleanup reduced the trim from seven positions to four. Repeating cleanup changed nothing. |
| [Corner patch](../examples/world-details/README.md#transfer-a-corner-patch) | Eight corners, two materials. The farthest match was 4.243 mm away. A 4 mm limit rejected the edit. |

## Abbey Gate · archived production comparison

On 15 December 2026, an agent-led run for each of three workflows aimed to model the same historic gate in Colchester. The [summary table](../README.md#a-modeling-case-study) counts triangles as placed, including repetitions. The time covers the production session, including planning, coding, tool execution, inspection and revisions. The number of trials was one per workflow. Geometry scope and process differed.

The review assigned up to 50 points to structure, 40 to detail and 10 to mesh quality. Only the Three.js scene contained the east lodge. Raising its five-point allowance to six would tie the two highest scores. Seven would reverse their order. The rubric offers no basis for a general quality ranking.

The Python + PolyKeel workflow generated geometry using both Python and PolyKeel. The recorded PolyKeel build covered 5,994,212 triangles within a larger composition. The review stopped before texturing, gameplay and LOD work. Original scene deliveries are no longer available. No timing here estimates how quickly the current executable will process another scene.

## Separate GLB round trips

A separate internal study retained 15 export and reimport results, covering five subjects at three detail settings. Triangle counts matched across all 15 round trips. Inputs and engine revisions changed together. This supports only the recorded count comparison. The study did not establish visual equivalence or an isolated performance change.

The two historical studies are presented as aggregate evidence. All files needed to reproduce the desk lamp and [exchange example](../examples/door/README.md) are included here.
