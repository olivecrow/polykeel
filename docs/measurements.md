# Reading the evidence

See [development timings](../benchmarks/performance.md) for the latest indexed editing, selection, process lifetime and GPU capture comparisons. The original workload and asset studies below record earlier builds.

See [Local mesh editing](../benchmarks/local_edit/README.md) for CPU measurements on indexed meshes, including a comparison with Three.js and Blender BMesh. These tests time individual edits and queries in loaded geometry. The production case study below measures entire modeling workflows.

## Standalone asset review

A read-only [review](asset-review.md) used an existing ceremonial shield on Windows 11, Ryzen 5 5600X, RTX 3070 (Vulkan), Node 24.15.0, Three.js 0.187.0 and a locked release build of PolyKeel 0.1.0, SDK revision 1. The external OBJ has SHA-256 `69ce01a7f3f65bbdc87651429db2e2078523cdcf33a93ecf95699cda1bae3b67`. The study data is external to this package.

| Existing task | Reused code path | Adapter or remaining work |
| --- | --- | --- |
| Mesh records, rings, raised surfaces and placements | Indexed triangles, `poly_build`, lathe, sweep, loft, solidify, instances | Supply unique shapes. Use adaptive samples and authored ring counts where appropriate. |
| Reload, edge fans, normals and contacts | Ordered OBJ / GLB import, manifold analysis, BVH, triangle intersections, planar patches | Declare intended shells and local joints. Inspect compact counts or retain the report. |
| CPU previews, close shots and alternate lighting | Headless renderer, camera snapshots, raycast and closest point | Store a view list, maps and optional references. |
| UV atlas and asset-specific checks | Existing handoff or external checks | Retain chart overlap, padding, distortion, specific dimensional tests and tangent agreement checks. |

The OBJ had 120,008 triangles, 60,018 position records, 61,752 UV records, 63,585 normals, 64,920 split vertices and 180,012 edges. All 360,024 source corners matched in order including attributes and labels. The reference QA and PolyKeel agreed on 37 group counts and areas, 11 closed shell volumes and 352 crossing pairs in 14 group pairs. Strict QA rejected the extra components and crossings. An explicit list of group sets and bounded, required contacts accepted them. The 432 potentially redundant triangles and 2,865 optional occlusion candidates require review.

| Operation | Wall time | Peak working set |
| --- | ---: | ---: |
| Node common geometry checks | 2647.8 ms | 439.3 MiB |
| PolyKeel one-shot `check` | 399.3 ms | 94.5 MiB |
| Start stdio session with handshake | 22.0 ms | 8.0 MiB |
| Reload file and check in session | 347.6 ms | 105.3 MiB |
| Recheck only the joint policy | 0.23 ms | 105.3 MiB |
| Sample occlusion after QA | 28.4 ms | 105.3 MiB |
| Existing CPU preview scripts, ten plus two views | 20738.4 ms | 506.7 MiB |
| One-shot `inspect`, twelve views | 682.5 ms | 264.6 MiB |
| First capture after session QA | 584.9 ms | 311.7 MiB |
| Repeat in the same session | 167.2 ms | 311.7 MiB |

Geometry times are medians of three runs. Startup, optional occlusion and each render configuration used a single pass. Timings use a monotonic clock around process creation through exit or synchronous RPC through reply. Fresh process runs may benefit from OS file caches. Memory is the largest Windows peak working set for the measured process, cumulative across a session. It excludes child processes, the controlling Python script and GPU memory.

The common Node run uses the original loader, edge audit and intersection routines plus duplicate-face, area and connectivity checks from its QA script. The entire QA script took 4228.1 ms including additional UV and design checks. The two render paths matched pixel dimensions, target, eye and vertical FOV, ten nearest distances and two surface picks. Lighting, CPU supersampling, shader and hardware differed. PolyKeel produced byte-identical images on fresh and reused runs.

Of 21 JavaScript files (1,791 lines), seven covering reload, edges, contacts, QA, renderer and shot setup totalled 402 lines. A tested Python caller took 10 lines plus 32 lines of assembly policy and 16 lines of camera data. It used one `load`, one `check` and one `inspect` after negotiation, or two independent file jobs. The original used three Node invocations for QA, views and close-ups. The new flow adds spatial checks and leaves dedicated UV and design checks outside its scope. The original 29 min 19 s creation session was not repeated. These measurements cover review of the saved file only.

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
