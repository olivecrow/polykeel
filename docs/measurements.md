# Reading the evidence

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

## Abbey Gate · archived production comparison

On 15 December 2026, an agent-led run for each of three workflows aimed to model the same historic gate in Colchester. The [summary table](../README.md#a-modeling-case-study) counts triangles as placed, including repetitions. The time covers the production session, including planning, coding, tool execution, inspection and revisions. The number of trials was one per workflow. Geometry scope and process differed.

The review assigned up to 50 points to structure, 40 to detail and 10 to mesh quality. Only the Three.js scene contained the east lodge. Raising its five-point allowance to six would tie the two highest scores. Seven would reverse their order. The rubric offers no basis for a general quality ranking.

The Python + PolyKeel workflow generated geometry using both Python and PolyKeel. The recorded PolyKeel build covered 5,994,212 triangles within a larger composition. The review stopped before texturing, gameplay and LOD work. Original scene deliveries are no longer available. No timing here estimates how quickly the current executable will process another scene.

## Separate GLB round trips

A separate internal study retained 15 export and reimport results, covering five subjects at three detail settings. Triangle counts matched across all 15 round trips. Inputs and engine revisions changed together. This supports only the recorded count comparison. The study did not establish visual equivalence or an isolated performance change.

The two historical studies are presented as aggregate evidence. All files needed to reproduce the desk lamp and [exchange example](../examples/door/README.md) are included here.
