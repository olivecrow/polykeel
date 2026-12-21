# Development performance measurements

## SDK 2 comparison

20 December 2026 UTC · Windows 11 x64 · Ryzen 5 5600X · RTX 3070 · PolyKeel `df22d70`, SDK 2 · Three.js r187 · Blender 5.3.1. The locked release profile was built locally on `development`. Only documentation and guide tests changed after checkout. These measurements supersede the SDK 1 comparisons below for the two workloads repeated here.

### Loaded mesh

Use the [fixture and drivers](local_edit/README.md#repeat-the-measurements) with grid size 3200. Rotate process order across three runs per tool. The base order was Rust, Node and Blender. Each occupied each position once. All began with 20,480,001 triangles and ended with 10,246,709 vertices and 20,479,901 triangles. SDK transport, UI, export and preparation are excluded from edit totals.

| Driver | Preparation in seconds, three runs | All 1,200 calls, median ms | Warm calls in ms, three runs | Warm median ms |
| --- | ---: | ---: | ---: | ---: |
| PolyKeel | 1.0874 / 1.0118 / 1.1683 | 2.727 | 2.3034 / 2.5621 / 3.0713 | **2.562** |
| Three.js | 1.8543 / 1.9409 / 1.7537 | 7.070 | 4.7061 / 4.9111 / 5.5089 | **4.911** |
| Blender | 53.3305 / 52.2443 / 51.5232 | 1933.107 | 4.836 / 3.8392 / 4.7267 | **4.727** |

The 12 common operations each have 100 samples. Sum their measured times within each process before taking the median. The warm series discards the first call of **each** operation for every driver, leaving 1,188 calls. The full series retains the initial BMesh indexing cost. Three.js uses preallocated buffers with application-provided adjacency. Blender uses resolved handles. PolyKeel preserves stable IDs. Totals do not rank every operation.

### Twelve shield views

Each process loaded the [same shield OBJ](../docs/measurements.md#standalone-asset-review), wrote all 12 PNGs to a fresh folder and exited. One warm-up per renderer preceded three measured runs in rotating order. All 144 files decoded at the requested sizes and had varying pixels. File system and driver caches remained available.

| Renderer | Warm-up ms | Three runs in ms | Median ms |
| --- | ---: | ---: | ---: |
| PolyKeel | 868.43 | 455.92 / 414.64 / 465.04 | **455.92** |
| Three.js | 1676.46 | 1449.54 / 1460.84 / 1432.37 | **1449.54** |
| Blender | 4218.53 | 4147.96 / 4004.88 / 3667.6 | **4004.88** |

PolyKeel used one `inspect` call with clay shading and Vulkan. Three.js used Chrome with ANGLE D3D11, OBJLoader, antialiasing, a local file server and canvas PNG export. Blender ran Workbench in a fresh background process with factory settings, studio lighting and FXAA. Browser timing includes startup through close, excluding the controller and local server startup. These measure time to obtain inspection images. They do not establish identical image quality.

Use a Y-up, +Z front asset, a perspective camera and a 50° vertical field of view except where specified. Target the origin unless listed. In degrees, the eye direction is `(sin(azimuth) cos(elevation), sin(elevation), cos(azimuth) cos(elevation))`. Multiply by distance and add the target. Camera positions and FOVs were checked against the PolyKeel manifest.

| Size | Azimuth / elevation / distance in mm | Target in mm | Vertical FOV |
| --- | --- | --- | --- |
| 1920 × 1080 | 0/0/755, 55/8/815, 180/0/675, 90/0/840, 137/12/785, −46/−6/795, 25/25/790, 205/25/790 | Origin | 50° |
| 1920 × 1080 | 180/0/550 | −119, 25, −47 | 50° |
| 1300 × 1000 | 0/0/550 | −140, 110, 33 | 18° |
| 1150 × 850 | 163/−12/550 | 73, 60, −37 | 11° |
| 1400 × 1040 | 48/7/705 | 0, 0, 60 | 16° |

The executable SHA-256 was `9085ac2997793e9e5d0649765355fc7789bc5dc07fea7d4d475619967ba2ae70`. The SDK SHA-256 was `4327cf9d2d9259456aec3da14ead6c3522b40b771bd6614b6b2eba707346fbcd`.

### Python OBJ review

Both Python callers loaded a geometry-only copy of the shield and returned 64 source triangles as nested lists. All 192 vertex positions matched the OBJ exactly in every round. This tests file input and a small geometry query. It does not measure editing or rendering.

| Python 3.11.9 · NumPy 2.4.6 | Warm-up ms | Six measured calls in ms | Median ms |
| --- | ---: | ---: | ---: |
| PolyKeel SDK 2 | 69.22 | 51.27 / 77.04 / 64.07 / 56.61 / 60.81 / 61.91 | 61.36 |
| Trimesh 5.2.5 | 278.04 | 281.14 / 269.23 / 239.18 / 224.73 / 225.46 / 251.95 | 245.57 |

Keep the original 60,018 `v` lines and the 120,008 `f` lines in order. Retain only the position index before each slash. Use LF and single spaces in faces. The resulting OBJ SHA-256 was `13d4d75ba79392919c09d1a6d9fa0874fca5d4aaed55532d1d1a3bf2b9b08481`. Select IDs with `np.linspace(0, 120007, 64, dtype=np.int64).tolist()`. Alternate order across six rounds, with a new load per round. Imports and opening each new session are outside the timer. The SDK time includes stdio, source metadata and conversion to lists.

```python
# Time each block separately with time.perf_counter().
session.load_asset(str(path))
positions = [f["positions"] for f in session.asset_faces(*ids)]

mesh = trimesh.load_mesh(path, process=False, maintain_order=True, skip_materials=True)
positions = mesh.vertices[mesh.faces[ids]].tolist()
```

## SDK 1 archive

Windows 11 x64, Ryzen 5 5600X, 64 GiB RAM, RTX 3070, 2026-12-20. These numbers describe one machine running other applications. A new process can still benefit from filesystem and driver caches. “Current” in these tables refers to the locked, optimized PolyKeel 0.1.0 build with SDK revision 1 used in this study. Later builds have separate results. No release is implied. macOS, Linux and other adapters were not timed.

## Which path to use

- For a single external preview, call `inspect` with all views together. For more work, use one `PolykeelSession`. Pass `source=` to [load and inspect](../docs/features/inspect_asset.md) together, then omit it until the input changes. QA alone does not need a renderer.
- Reuse a loaded indexed mesh. Chain related edits in [one transaction](../docs/features/indexed_mesh.md). Each separate SDK call adds serialization, scheduling and revision checks.
- Keep the default stdio supervisor for concurrent status or cancellation. The synchronous SDK opts into [sequential processing](../docs/features/stdio.md) in its own child process.

## Session lifetime

Milliseconds, median of 30 fresh empty sessions per PolyKeel build and Node, five for Blender. Ready includes spawning the child and reaching its first usable response. PolyKeel negotiates v1. Node imports Three.js and constructs a BufferGeometry. Blender 5.3.1 opens an empty file and executes a short script via its installed add-on handler. No GUI or network round trip was timed in that control. Exit includes waiting for process termination.

| CPU session | Ready | Exit |
| --- | ---: | ---: |
| Previous Python SDK | 19.27 | 5.26 |
| Current Python SDK | 19.04 | 3.89 |
| Three.js on Node | 99.46 | 10.33 |
| Blender background | 2,729.11 | 145.77 |

CPU startup changed little between PolyKeel builds. Windows executable size changed from 32,622,592 to 33,112,576 bytes. The additional direct dependencies already existed in the lockfile.

## Capture to disk

Milliseconds for the [120,008-triangle shield](../docs/measurements.md#standalone-asset-review). Nine 1920 × 1080 views and three details at 1300 × 1000, 1150 × 850 and 1400 × 1040. The same eye, target, vertical FOV and image dimensions were used. The engines use different materials, antialiasing, lighting and shadows. These are workflow comparisons. Only PolyKeel outputs are required to be byte-identical across versions.

| External asset | Previous | Current | Three.js | Blender |
| --- | ---: | ---: | ---: | ---: |
| First 12 | 535.64 | 403.73 | 425.90 | 1,966.92 |
| Changed light, 12 | 189.50 | 100.35 | 329.70 | — |
| Changed light, 1 | 19.25 | 18.96 | 35.90 | — |
| Exact repeat, 12 | 176.11 | 20.07 | — | — |
| Exact repeat, 1 | 20.68 | 3.66 | — | — |
| Exit after GPU work | 72.09 | 63.87 | 240.21 | — |
| Fresh process through exit | 818.29 | 501.01 | 1,903.64 | 6,128.98 |

| Session request | Previous | Current |
| --- | ---: | ---: |
| Load OBJ | 142.44 | 109.14 |
| Load and capture in two requests | 679.98 | 508.15 |
| Load and capture in one request | — | 414.22 |

- The two PolyKeel builds and Chrome 159 with Three.js r187 ran in each of the six orders twice. Values pool the 12 trials per build. Each browser run included three changed single views and four relit sets. First 12 starts with a loaded subject. PolyKeel initializes Vulkan lazily. The browser has WebGL contexts before the first draw. PNG encoding and completed file writes are included. WebGL used ANGLE D3D11, canvas PNG export and a loopback file writer.
- The last row times the full `inspect` process for PolyKeel. The browser value sums launch through import, first capture and exit within each trial. Blender Workbench uses three fresh background jobs launched from an already running external controller. The first row times drawing and writing inside Blender. The last includes dispatch, startup, file import, rendering and exit, with a controller connection check. A separate resident Workbench run took 1627.18 ms to redraw 12 unchanged views and 127.48 ms for one. It did not reuse PNGs. Dashes indicate no equivalent measurement.
- In a fresh PolyKeel session, a changed light forced every image to be redrawn. Exact repeats reused 12 or 1 compressed images, writing each to a new directory. All corresponding new and previous camera sets, changed lights, repeated captures and one-shot PNGs matched by SHA-256. Combined loads matched the initial set and reused zero images. No texture, reference or comparison result was reused.
- Exit after graphics work varied substantially. In the two passes the current medians were 107.47 and 60.26 ms. Background load reached saturation. No samples were discarded. Small differences, especially in first capture or single-view timings, may reverse on another run.

Three separate sessions per build also checked the [nested prefab example](../examples/nested-prefabs/scene.json) with four review views. Timings below are milliseconds for the capture call after the indicated edit or load. All four images matched across builds in each state. Only the unchanged repeat reused images. Revert and reload matched the original.

| Four scene views | Previous | Current |
| --- | ---: | ---: |
| First | 437.85 | 227.30 |
| Same request | 24.96 | 1.85 |
| After override | 26.79 | 12.69 |
| After revert | 24.02 | 12.63 |
| After reload | 120.45 | 13.52 |

### Final build check

After changing spatial selection, we reran [the latency script](latency.py) three times. The median one-shot time was 434.31 ms. The combined load and first preview took 341.92 ms. Relighting all 12 views took 84.05 ms, writing an identical request to another folder took 12.48 ms and GPU shutdown took 51.66 ms. Use the interleaved trials above to compare tools.

## Indexed geometry

The [original workload and commands](local_edit/README.md#repeat-the-measurements) define the grid, selector, edits and validation. Three orders of the previous kernel, current kernel and Node on the same files were rotated per size. Blender and the current SDK each ran once per supported size. All matched the final vertex and triangle counts. We omitted BMesh at 100.82 million to bound memory. The counts are distinct triangles, without instancing.

Preparation in seconds includes reading the buffers and building the driver's editing indexes. Current CLI peak working set in a separate SDK run was 72.1 MiB, 1.18 GiB and 5.74 GiB in ascending size order.

| Triangles | Previous | Current | Three.js | Blender |
| --- | ---: | ---: | ---: | ---: |
| 991,233 | 0.106 | 0.041 | 0.110 | 2.280 |
| 20,480,001 | 2.258 | 0.928 | 1.727 | 46.159 |
| 100,820,001 | 10.790 | 4.750 | 8.337 | — |

The following totals are milliseconds summed over the 12 shared operations × 100 samples in each process, then the median across processes. They exclude preparation, extra PolyKeel-only probes, outer loop work, UI, export and SDK transport. First-use work can dominate, especially for BMesh. The last row removes the first sample of **each** operation for all implementations, leaving 1,188 calls. Individual operations can still favor BMesh or Three.js.

| Triangles | Previous | Current | Three.js | Blender |
| --- | ---: | ---: | ---: | ---: |
| 991,233 | 10.777 | 2.057 | 7.383 | 80.174 |
| 20,480,001 | 7.414 | 2.445 | 7.239 | 1,674.921 |
| 100,820,001 | 9.726 | 1.985 | 7.824 | — |
| 20,480,001 excluding first of each | 7.179 | 2.284 | 5.326 | 3.569 |

Medians in microseconds on 20,480,001 triangles. Core columns time typed operations in the process. The last column times a separate Python call per operation with the full session protocol. Each column includes the first sample. Timer granularity limits sub-microsecond comparisons.

| Loaded operation | Previous | Current | Three.js | Blender | Python SDK |
| --- | ---: | ---: | ---: | ---: | ---: |
| Select island + box + normal + area | 4.40 | 3.50 | 17.00 | 16.30 | 128.05 |
| Add vertex | 1.20 | 0.10 | 0.60 | 0.40 | 117.90 |
| Add wire | 1.30 | 0.30 | 0.60 | 0.30 | 116.40 |
| Add triangle | 2.90 | 0.60 | 0.60 | 0.40 | 119.55 |
| Delete temporary triangle | 2.60 | 0.30 | 0.30 | 0.30 | 118.95 |
| Delete wire | 1.70 | 0.40 | 0.20 | 0.20 | 133.20 |
| Delete temporary vertex | 1.50 | 0.10 | 0.20 | 0.20 | 117.20 |
| Bisect edge | 10.15 | 2.50 | 2.80 | 1.10 | 147.75 |
| Subdivide triangle | 27.20 | 8.10 | 7.00 | 11.00 | 134.45 |
| Delete interior face | 5.60 | 0.80 | 0.40 | 0.60 | 121.30 |
| Delete interior edge | 7.30 | 1.50 | 1.90 | 1.40 | 135.20 |
| Delete interior vertex | 12.20 | 3.10 | 2.50 | 2.90 | 121.95 |

PolyKeel maintains stable IDs and validates edits. Three.js uses the workload's preallocated buffers and disjoint edits with precomputed incidence. BMesh uses pre-resolved handles. Several individual deletes and edge operations remain faster in other implementations. Locality matters. The [shuffled, nonplanar workload](local_edit/shuffled.py) with 20,480,512 triangles took 5.249 s to prepare. Over 100 SDK requests on that mesh the island and box selection took 183 µs at p50 and 282 µs at p95. An [8,192-face refinement](local_edit/after_patch.py) on the ordered grid took 136.44 ms. Subsequent box, edge, property and nearest queries passed. The renderer also passed a single-thread pool test.

### Whole-part bounds

The part-level `scope.bounds` gate tests overlap with the whole part's AABB. For element-level filtering use [a geometric bounds predicate](../docs/local-edit.md#select-by-intent). On the 20,480,001-triangle fixture, each row is the median of ten SDK calls in milliseconds with a prepared index. The selector asked for face IDs 1 and 0 with an X slice at 0.5 or 3201, Y from 0.45 to 0.55 and Z at 0. A new loose vertex at (3204, 0, 0) extended the part, then its deletion restored the original result.

| SDK part scope | Previous | Current |
| --- | ---: | ---: |
| Gap inside part | 144.216 | 0.092 |
| Outside part | 144.273 | 0.082 |
| After adding distant vertex | 153.376 | 0.094 |
| After deleting that vertex | 154.038 | 0.085 |

The prepared vertex tree can reject a disjoint part without a full point scan. After edits the query checks live extrema and skips stale records. Element queries prune unaffected records at the boundary of spatial leaves before evaluating the full selector. The scope test on the prepared grid uses the same SDK calls as this example. Change `x` to 3201 for the outside case and add then remove a loose vertex to repeat the last two rows.

```python
from polykeel import Sel
x = .5
scope = {"bounds": {"min": [x, .45, 0], "max": [x, .55, 0]}}
result = pk.select("mesh", dict(Sel.faces.indices(1, 0), scope=scope))
```

## Reproduce

Build with `cargo build --locked --release -p polykeel-cli`. Use the matching SDK. From the repository root, time any supported external file with a fresh output path.

```sh
python benchmarks/latency.py model.obj --runs 3 --combined --output measurements.json
```

The default uses four views. Pass `--preview views.json` for a camera-only preview object. Supply `--sdk DIR --exe FILE` to compare another pair and omit `--combined` for older versions. The script records raw samples, adapter, hashes and reuse counters. It checks successful process termination and output consistency. The study OBJ and other tools are external inputs. The comparison tools are unnecessary for running PolyKeel.

The paired GPU runs preceded the final spatial selector change. That change did not touch the renderer. We repeated the file and session captures, including combined loads, three times on the final executable, checked all PNG hashes and cache-hit counts, and reran the prefab comparison. The final executable is 33,112,576 bytes. Its SHA-256 is `ce2d3867251e2e88f536d3f73b4a6bb412473a9854d81bf604df58205dc92703`. The editing tables use its matching kernel.

| SHA-256 | Previous | Paired GPU runs |
| --- | --- | --- |
| Windows CLI | `3b32b9886ccb257ef6ce38caea56d9872033bf9eedefd98c77bc09dd2cb2c4e2` | `eaad8255d2640f26387a3d7d3e916d1cc6001e38d76bdf0187f2db6e8b5d87aa` |
| Python SDK | `c6dceffbefc1109d3c5287053e84453b6c9932958be7b02f21758c51a8556ce9` | `c24c90ae66716cda8b1ae0bba906344bf7f8131f2118e482ad50bb1efd318d9b` |

[Indexed benchmark details](local_edit/README.md) · [Earlier production case studies](../docs/measurements.md)
