# Local mesh editing on the CPU

[Current development results](../performance.md#indexed-geometry) include startup, capture and the updated selector. The tables on this page preserve the original measurements and reproduction commands.

Use [one Python session](../../docs/local-edit.md) to load and index the geometry once. The largest flat grid contained **100,820,001 distinct triangle records**. On this machine each of the 12 common operations took less than **0.21 ms at p95** through the Python SDK on that grid. Budget separately for the initial 10.810 s of loading and preparation, file export, and the number of IDs returned.

[All 356 series](summary.csv) · [33,026 measurements in 27 traces](results/) · [File round trip](roundtrip.json) · [How to repeat the measurements](#repeat-the-measurements)

## What was measured

These are local Windows runs with existing input files and no GPU uploads, rendering, UI refresh, full scene rebuild or save inside an edit. Each repeated row contains 100 samples in one process, including the first. The CSV uses nearest-rank p50, p95 and maximum in microseconds. Preparation and bulk subdivision are each a single observation per run. Disk caching, thread scheduling and runtime warmup can affect individual runs.

- **PolyKeel core** calls [the Rust kernel and selector](../../crates/polykeel-engine/src/indexed/bench.rs) on a loaded indexed mesh. A typed edit includes local validation and publication. Its input is ready before the timer starts.
- **PolyKeel SDK** measures [Python calls](run_polykeel.py) through a persistent `serve --stdio` process. It includes requests, revision checks, operation IDs, tracked provenance, patch results and decoding. The main edit loop makes one commit per row. The engine and SDK timings come from separate runs.
- **Three.js** uses [CPU BufferGeometry](three.mjs), preallocated Float32 positions, Uint32 indices, update ranges and a separate line geometry. The harness supplies incidence lists, island labels, a box hierarchy and topology operations. It reuses capacity, adjusts the draw range or fills holes with tail triangles. Face IDs can move. The original incidence lists are valid for the disjoint edits being timed. It does not maintain general revision or provenance data.
- **Blender** runs the [BMesh workload](bmesh_workload.py) in a background process once per fixture. It times operations inside Blender using pre-resolved handles. Smooth groups match the two connected islands on this smooth flat grid. A KD-tree supplies candidates and the same box and property tests decide hits. The temporary triangle's unused edges are cleared outside the face removal timer. The archived runs used an external launcher, identified in the raw traces. Its full calls took 8.04 s and 74.10 s including startup and the entire workload. The per-operation timings exclude the launcher. The reproduction commands below start Blender directly. For Blender I measured up to 20,480,001 triangles. I left the 100-million case unmeasured due to the memory needed for BMesh and its auxiliary structures.

At each shared size all three tools read the same [CCW grid](fixture.py) with two triangles per square, one coincident disconnected triangle and five extra vertices. The island, box, normal and area test must return faces 0 and 1 while rejecting the coincident face. On Three.js and Blender, this query runs before edits using the original indexes. PolyKeel also measures it after edits. No placements or instances multiply the counts.

The add/remove cycle appends a vertex, a loose edge and a separate triangle, then removes them in reverse order. Interior removals target a surface vertex with six faces, an edge with two and a single face, in disjoint cells. An edge cut inserts a midpoint into two loops. A triangular face cut adds three midpoints, four child faces in place of one, and splits the shared boundaries of its three neighbors. Together these cuts add eight export triangles. Three.js stores those triangles immediately. PolyKeel and BMesh retain polygons. After 100 cycles every driver must agree on the live vertex and triangle counts.

## Preparation

Times in seconds include file reads and the indexes used by each driver. The memory column reports the Windows CLI child's peak working set during the SDK run. It excludes the Python client and the machine's file cache.

| Input triangles | PolyKeel core | PolyKeel SDK | SDK peak GiB | Three.js | Blender |
| --- | ---: | ---: | ---: | ---: | ---: |
| 991,233 | 0.102 | 0.107 | 0.070 | 0.138 | 3.000 |
| 20,480,001 | 2.213 | 2.241 | 1.227 | 2.325 | 64.036 |
| 100,820,001 | 10.828 | 10.810 | 6.021 | 10.040 | — |

## 20,480,001 triangles

Cells are **p50 / p95 in µs**. Calls within one process are in the first three timing columns. The final column measures the Python round trip.

| Operation | PolyKeel core | Three.js | Blender BMesh | PolyKeel SDK |
| --- | ---: | ---: | ---: | ---: |
| Island + box + normal + area | 4.0 / 4.6 | 15.5 / 100.0 | 13.7 / 15.0 | 128.6 / 148.1 |
| Add vertex | 0.9 / 1.2 | 0.6 / 2.8 | 0.6 / 0.8 | 137.2 / 170.9 |
| Add wire | 1.1 / 1.4 | 0.5 / 2.2 | 0.6 / 0.7 | 138.3 / 176.1 |
| Add triangle | 2.3 / 3.3 | 0.6 / 1.6 | 0.7 / 0.8 | 145.2 / 182.6 |
| Remove temporary vertex | 1.2 / 1.4 | 0.2 / 0.3 | 0.4 / 0.5 | 141.8 / 174.8 |
| Remove wire | 1.5 / 1.8 | 0.2 / 0.7 | 0.4 / 0.4 | 159.2 / 210.5 |
| Remove temporary triangle | 2.0 / 2.5 | 0.3 / 0.5 | 0.5 / 0.5 | 143.7 / 179.5 |
| Remove interior vertex and faces | 9.1 / 14.0 | 5.0 / 10.3 | 3.5 / 5.3 | 178.8 / 217.6 |
| Remove interior edge and faces | 5.2 / 8.8 | 3.5 / 32.1 | 1.5 / 2.0 | 192.2 / 235.4 |
| Remove interior face | 4.1 / 5.4 | 0.5 / 1.2 | 0.8 / 1.5 | 164.1 / 207.3 |
| Bisect one edge | 7.3 / 9.5 | 3.3 / 5.3 | 1.4 / 2.6 | 177.0 / 337.4 |
| Subdivide one triangle | 21.4 / 28.9 | 8.5 / 33.0 | 15.8 / 21.8 | 181.6 / 341.8 |

PolyKeel had the lowest median for the combined selection here. Three.js and BMesh had lower median times for the basic edits. The operations have different bookkeeping and validation costs. Check the individual traces for cold outliers. For example, Blender's first region query and slowest face subdivision reached about 811 ms and 1,418 ms respectively.

## 100,820,001 triangles

All columns are in µs. The last two include the original SDK request and response.

| Operation | PolyKeel core p50 / p95 | Three.js p50 / p95 | PolyKeel SDK p50 / p95 | SDK max |
| --- | ---: | ---: | ---: | ---: |
| Island + box + normal + area | 10.7 / 11.0 | 23.9 / 498.3 | 133.2 / 152.9 | 348.9 |
| Add vertex | 1.3 / 1.8 | 0.7 / 3.9 | 132.9 / 156.3 | 454.7 |
| Add wire | 1.9 / 2.1 | 0.7 / 3.3 | 134.1 / 165.4 | 205.3 |
| Add triangle | 3.8 / 4.9 | 0.8 / 2.5 | 139.5 / 170.3 | 206.3 |
| Remove temporary vertex | 1.7 / 2.1 | 0.2 / 0.3 | 135.8 / 154.1 | 170.6 |
| Remove wire | 2.5 / 2.8 | 0.2 / 0.7 | 153.5 / 188.4 | 223.6 |
| Remove temporary triangle | 3.4 / 3.7 | 0.3 / 0.9 | 137.9 / 171.1 | 197.8 |
| Remove interior vertex and faces | 9.4 / 12.2 | 3.4 / 7.3 | 151.7 / 179.1 | 217.5 |
| Remove interior edge and faces | 5.3 / 6.1 | 2.4 / 11.1 | 158.8 / 190.1 | 193.5 |
| Remove interior face | 4.3 / 5.1 | 0.4 / 1.5 | 142.6 / 160.7 | 215.5 |
| Bisect one edge | 7.9 / 12.4 | 3.1 / 8.0 | 169.8 / 205.9 | 229.3 |
| Subdivide one triangle | 21.9 / 33.8 | 7.3 / 34.0 | 172.6 / 194.1 | 247.8 |

Additional PolyKeel SDK selections, in µs.

| Selection | 20,480,001 p50 / p95 / max | 100,820,001 p50 / p95 / max |
| --- | ---: | ---: |
| Island + box after add/remove | 149.1 / 197.6 / 395.4 | 147.2 / 183.3 / 197.5 |
| Island + box after cuts | 156.0 / 292.8 / 338.5 | 151.6 / 170.9 / 256.9 |
| Island + box after interior deletion | 172.6 / 212.0 / 242.1 | 148.4 / 180.8 / 203.7 |
| Nearest face | 110.4 / 127.7 / 143.1 | 184.8 / 220.6 / 233.1 |
| Detached triangle by island | 96.5 / 119.6 / 129.6 | 97.3 / 115.6 / 132.4 |
| 400 small faces by area | 343.4 / 445.1 / 459.5 | 326.5 / 379.8 / 431.8 |

## Compatibility and locality

The [compatibility harness](dense.rs) times one `mesh_edit` on the same 8,193-triangle input each time. It includes materializing the full result. The original tree at `5aa75c4` did not expose the resident API. This table compares the four common operations supported by that revision and tested here.

| Operation | Before p50 / p95 µs | After p50 / p95 µs |
| --- | ---: | ---: |
| Add vertex | 6995.1 / 10720.4 | 2465.4 / 3773.7 |
| Remove temporary vertex | 6753.7 / 10305.8 | 2533.2 / 3724.5 |
| Remove interior face | 6761.5 / 10510.2 | 2503.7 / 3533.3 |
| Bisect one edge | 9096.2 / 14603.1 | 2619.5 / 3715.8 |

Both normal scene modifiers and indexed edits use [one target resolver](../../crates/polykeel-engine/src/direct.rs) and the [same local edit transaction](../../crates/polykeel-kernel/src/edit.rs). The [editable mesh](../../crates/polykeel-mesh/src/editable/mod.rs) shares the base streams, tracks changed records in copy-on-write pages, and updates affected incidence lists and edge ranks. Local subdivision and loop cuts share edge splitting and corner interpolation. Weighted Catmull-Clark subdivision remains a separate smoothing algorithm.

Local cost still depends on the edited neighborhood, accumulated overrides and output size. A genuine split with no local connectivity proof can require rebuilding component labels. Broad predicates with no useful index, large result sets and full exports can still visit the whole mesh. Use `prepare=False` only when you can tolerate index construction on first use. A full scene build still evaluates its modifier stack.

## Nonplanar mesh with shuffled IDs

[shuffled.py](shuffled.py) uses a sloping surface with alternating diagonals, a separate overlapping 512-face island, and five spare vertices. Both vertex IDs and face order are independently permuted with PCG64 seed 8135. Each of 100 iterations uses a different patch, runs the add/remove cycle, cuts an edge and a face, removes a face, an edge and an eight-face vertex, and verifies both selections by exact ID. File generation is outside the timer.

| SDK operation (µs) | 20,480,512 p50 / p95 / max | 100,820,512 p50 / p95 / max |
| --- | ---: | ---: |
| Island + box + normal + area | 536.1 / 690.8 / 995.3 | 638.5 / 985.5 / 1295.5 |
| Add vertex | 163.0 / 213.6 / 403.0 | 183.2 / 258.1 / 411.7 |
| Add wire | 163.1 / 197.9 / 211.9 | 182.4 / 248.7 / 316.9 |
| Add triangle | 168.6 / 196.2 / 242.5 | 188.6 / 263.3 / 324.8 |
| Remove temporary vertex | 163.2 / 199.7 / 264.7 | 179.6 / 259.6 / 301.8 |
| Remove wire | 186.3 / 216.9 / 258.0 | 205.3 / 263.0 / 291.9 |
| Remove temporary triangle | 166.2 / 202.1 / 217.3 | 186.9 / 247.6 / 317.9 |
| Remove interior vertex and faces | 196.4 / 224.2 / 252.5 | 213.4 / 296.0 / 354.0 |
| Remove interior edge and faces | 197.6 / 232.2 / 256.4 | 214.5 / 288.5 / 360.0 |
| Remove interior face | 171.6 / 201.8 / 240.3 | 189.1 / 256.0 / 314.4 |
| Bisect one edge | 201.0 / 236.8 / 259.0 | 219.4 / 301.0 / 410.3 |
| Subdivide one triangle | 210.4 / 248.6 / 327.5 | 230.5 / 295.5 / 382.1 |
| Overlapping 512-face island | 323.3 / 398.9 / 483.3 | 338.2 / 455.4 / 581.9 |

These runs expose the effect of memory locality on preparation. The 100,820,512-triangle surface took 60.380 s to load and index. The largest single-edit latency on this run was 0.412 ms. In the 20,480,512-triangle test the island and box query fell from 2.602 ms p50 in an intermediate build to 0.536 ms. The earlier version lost its component cache when the temporary face and wire disappeared. The final version can undo those joins when the affected endpoints are isolated.

## Selection under load

[wide.py](wide.py) adds a single short wire and a small triangle, then uses boxes that cover the entire surface. Each query returns known IDs. The planner can cap an oversized candidate list, try a property or island index and use distance-ordered traversal for the nearest match. When a broad box needs all its results, it still returns all of them.

| SDK query (µs) | Intermediate 991,233 p50 | Final 991,233 p50 | Final 100,820,001 p50 / p95 / max |
| --- | ---: | ---: | ---: |
| Box + ID | 15044.7 | 97.6 | 96.1 / 116.5 / 1007.2 |
| Box + small area | 115412.8 | 97.1 | 96.0 / 119.3 / 145.2 |
| Box + short edge | 512162.7 | 108.6 | 108.2 / 129.4 / 147.7 |
| Box + nearest face | 69260.5 | 119.2 | 162.4 / 192.0 / 260.5 |
| Common length + nearest edge | 12901.4 | 263.2 | 353.8 / 425.7 / 495.2 |
| Box + detached island | 99325.1 | 98.3 | 96.5 / 111.5 / 152.7 |
| Local box or small area | 101297.6 | 109.4 | 108.9 / 137.7 / 150.7 |

[after_patch.py](after_patch.py) subdivides 8,192 adjacent faces, checks the expected totals for 32,768 child triangles and 256 boundary transitions, then alternates single cuts and queries. On the largest grid the bulk commit took 150.045 ms. The first spatial lookup outside the modified area took 8.832 ms, including the first calculation of summaries for changed pages. The median across all 100 lookups was 0.127 ms. The short-wire and sharp-fold queries after the bulk edit took 0.119 and 0.122 ms p50.

Four sets of diagnostic traces in [results](results/) come from earlier builds of the new API. `patch-uncached` predates cached property ranges, `patch-deferred` constructed edge properties on the first lookup, and `wide-before` materialized broad search boxes. `shuffled-before` is the intermediate connectivity build. These traces isolate implementation changes during development. The repository baseline is labeled `dense-before` only.

## File round trip

[roundtrip.py](roundtrip.py) performs an independent edit and export on the 100,820,001-triangle grid. It cuts a diagonal and a face, removes an interior vertex with its six incident faces, adds a wire, and writes an indexed snapshot. A second process loads the result. See [the recorded counts](roundtrip.json).

- Save took 4.989 s and reload with preparation took 12.217 s.
- All **100,820,003** output triangles had in-range indices, positive orientation and nonzero area. The sum of twice their areas was **100,819,995**, exactly the original total minus six.
- The reloaded mesh retained **50,424,212** vertices and one loose edge. Checks cover the remapped endpoints, new midpoint, missing vertex and island-specific query.

This exchange compacts vertex IDs and triangulates polygons. For tags, polygon identity and revision-checked references, keep the editing session open.

## Repeat the measurements

The recorded host ran Windows 11 Home x64 build 26300, AMD Ryzen 5 5600X (6 cores, 12 threads), 63.9 GiB usable RAM, Samsung SSD 860 EVO 1 TB, Balanced power plan. Tool versions were Rust and Cargo 1.94.1, Python 3.14.4, NumPy 2.5.2, Node 24.15.0 with Three.js 0.187.0 and Blender 5.3.1. The generators and full file check use NumPy. The SDK itself runs with the Python standard library.

Recorded source was the `development` working tree based on `5aa75c4969a4f08e8b7796ccd82dfeb63ff80e48`. SHA-256 of Cargo.lock was `9a74a571e9bd63a97d4da7f261e9f134e4d81afb9ff56345384f2ea1bb815682`. The 151-file build and SDK manifest hashed to `efc8e87a6ff4b9bad6bc3778c3c4cfe0543473c6713d1d459191dc124dcbe55f`. To reconstruct it, take Cargo.lock, Cargo.toml, sdk/python/polykeel.py and every .rs and .toml file under crates. Sort by relative slash path and hash the UTF-8 concatenation of lowercase file SHA-256, two spaces, relative path and LF for each file. Line endings affect the digest.

From the repository root, use a fresh output directory. The last size alone uses about 2.42 GB for its input files. Use the smaller sizes first. Run one timing process at a time.

```powershell
cargo build --locked --release -p polykeel-cli
$bench = 'benchmarks/local_edit'
$work = (New-Item -ItemType Directory -Path 'target/local-edit-run').FullName
$traces = (New-Item -ItemType Directory -Path "$work/results").FullName
foreach ($n in 704, 3200, 7100) {
    $grid = "$work/grid-$n"
    python "$bench/fixture.py" $grid $n
    $env:PK_GRID = $grid
    $env:PK_GRID_SIZE = "$n"
    $env:PK_SAMPLES = "$traces/core-$n.json"
    cargo test --locked --release -p polykeel-engine --lib indexed::bench::local_edit_timings -- --ignored --nocapture
    python "$bench/run_polykeel.py" $grid $n "$traces/sdk-$n.json"
    python "$bench/wide.py" $grid $n "$traces/wide-$n.json"
    python "$bench/after_patch.py" $grid $n "$traces/patch-$n.json"
    python "$bench/shuffled.py" $n "$traces/shuffled-$n.json"
}
python "$bench/roundtrip.py" "$work/grid-7100" 7100 "$work/export"
python "$bench/summarize.py" $traces "$work/summary.csv"
```

To include the comparison tools, point `$threeModule` at the installed Three.js `build/three.module.js`. Set `$blender` to the Blender executable. Run its bundled Python in background mode with factory settings and no project file.

```powershell
foreach ($n in 704, 3200, 7100) {
    node "$bench/three.mjs" $threeModule "$work/grid-$n" $n "$traces/three-$n.json"
}
foreach ($n in 704, 3200) {
    & $blender --background --factory-startup --disable-autoexec --python-exit-code 1 --python "$bench/bmesh_workload.py" -- "$work/grid-$n" $n "$traces/blender-$n.json"
    if ($LASTEXITCODE) { throw "Blender failed on grid $n" }
}
python "$bench/summarize.py" $traces "$work/summary.csv"
```

For the dense comparison, prepare a size 64 fixture, then copy [dense.rs](dense.rs) into `crates/polykeel-kernel/tests/` in separate throwaway source trees of the baseline and current code. In each tree set `PK_GRID` to the absolute fixture directory and `PK_SAMPLES` to an absolute `dense-before.json` or `dense-after.json` path in the trace directory. Run `cargo test --locked --release -p polykeel-kernel --test dense -- --ignored`. To verify just the archived results use `python benchmarks/local_edit/summarize.py benchmarks/local_edit/results target/recomputed.csv` after creating the target directory.
