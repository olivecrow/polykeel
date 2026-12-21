# PolyKeel

**Development · SDK revision 2 · Keel v1** · Headless Rust modeler · JSON CLI & Python · MIT

[Check and view a mesh](docs/asset-review.md) | [Operation index](docs/operations.md) | [All features](docs/usage.md) · [Agent quick start](AGENTS.md#quick-start) · [JSON jobs and native CLI](docs/agent-use.md) · [Mesh exchange](docs/exchange.md) · [Benchmarks](#benchmarks)

Describe a model in JSON, change one part, check the geometry and export a GLB or OBJ. An agent can work by part ID and read the results without opening an editor. The same scene drives the model, inspection images and geometry handoff.

| Material preview | Wireframe | Part IDs |
| :---: | :---: | :---: |
| ![Vented desk lamp with a brass arm and teal shade](docs/lamp-material_preview.png) | ![Triangle edges on the curved arm, vent holes and shade](docs/lamp-wireframe.png) | ![The base, arm and shade identified by color](docs/lamp-part_id.png) |

These beta captures show the original material settings from the [desk lamp scene](examples/desk-lamp/scene.json). A solid disk with a ring of cutters makes the base. A swept section makes the arm. A revolved profile makes the shade.

## Get the Windows CLI from a terminal

The published Windows x64 archive needs no installer. In PowerShell from an empty folder, use GitHub CLI to download this beta and verify the exact archive before extraction.

```powershell
$ErrorActionPreference = 'Stop'
$zip = 'PolyKeel-v0.1.0-beta.1-windows-x86_64.zip'
gh release download v0.1.0-beta.1 --repo olivecrow/polykeel --pattern $zip --pattern SHA256SUMS.txt
if ($LASTEXITCODE) { throw 'Download failed' }
$rows = @(Get-Content SHA256SUMS.txt | Where-Object { $_ -cmatch ('^[a-fA-F0-9]{64}\s+\*?' + [regex]::Escape($zip) + '$') })
if ($rows.Count -ne 1 -or (Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash -ne $rows[0].Substring(0,64)) { throw 'Checksum mismatch' }
if (Test-Path -LiteralPath 'PolyKeel') { throw 'Choose a fresh folder' }
Expand-Archive -LiteralPath $zip -DestinationPath 'PolyKeel'
Set-Location -LiteralPath 'PolyKeel'
.\polykeel.exe describe --json
```

Confirm `tool` is `polykeel`, `release_tag` is `v0.1.0-beta.1` and `interface_version` is 1. Use the guides shipped with that build. Check discovery before using features in this checkout.

### Platform targets

Windows, macOS and Linux are development targets. Only Windows x64 has a verified binary package here. Native macOS and Linux runs are unverified. Use the locked Cargo build below on a source checkout. On macOS and Linux, run `./target/release/polykeel describe --json` from the root. Source previews select Metal on macOS, Vulkan on Linux, and Vulkan with DX12 fallback on Windows. Modeling, checks and discovery need no graphics adapter.

### Find a feature offline

When discovery includes `documentation`, use `polykeel describe --features --json` and `polykeel describe --feature check --json`. See the [categorized guides](docs/usage.md) for walkthroughs. These lookups are available in the development build.

## Build the lamp

Download the [Windows x64 ZIP](https://github.com/olivecrow/polykeel/releases/download/v0.1.0-beta.1/PolyKeel-v0.1.0-beta.1-windows-x86_64.zip) and compare its SHA-256 with [SHA256SUMS.txt](https://github.com/olivecrow/polykeel/releases/download/v0.1.0-beta.1/SHA256SUMS.txt). Extract into a new folder. In PowerShell from that folder, run

```powershell
$env:Path = "$PWD;$env:Path"
polykeel describe --json
polykeel build --request examples/desk-lamp/job.json --json
polykeel check --request examples/desk-lamp/job.json --json
polykeel compile --request examples/desk-lamp/export.json --json
```

Expect **3 parts, 18,308 triangles and 9,136 vertices**. The topology check returns `passed: true`. Under `out/lamp`, open the GLB listed in `artifacts`. See `keel_result.json` for all files. To repeat the export, set a fresh `output_dir` in [export.json](examples/desk-lamp/export.json). Relative paths start at the request file.

For a source build, use Rust 1.94.1 or newer and `cargo build --release --locked -p polykeel-cli`. Add `target/release` to PATH in place of the package root. Discovery reports the build version and a separate `release_tag` for packaged binaries.

To reproduce the first view with a compatible graphics adapter, run

```sh
polykeel capture examples/desk-lamp/scene.json base,arm,shade iso_fr --size 512x512 --mode material_preview --style simple_lit --out-dir out
```

Read `paths` in the result. Change `--mode` to `wireframe` or `part_id` for the other views. These previews used Vulkan on an RTX 3070. Discovery and the basic modeling commands run without a viewer.

## Model a world asset

Use a [source build](#build-the-lamp) for the following Python recipes. Check `features` and `session.only` in `polykeel describe --json` before using an older binary. The v1 jobs are still `build`, `check`, `patch`, `inspect` and `compile`.

| Example | Result |
| --- | --- |
| [Path fence](examples/path-fence/README.md) | Sample an uneven path by distance and place shared posts. |
| [Mesh edits](examples/mesh-edits/README.md) | Bend a strip, project a ribbon, grow a selection, bridge rings or cap a cut. |
| [Local mesh edits](docs/local-edit.md) | Pick by island, region and properties. Add or delete elements and subdivide a single edge or face. |
| [Wall slots](examples/tiled-wall/README.md) | Keep hard edges and coping slots across two panels. |
| [PNG relief](examples/relief/README.md) | Stamp an existing mesh and inspect the changed area. |
| [World details](examples/world-details/README.md) | Shape a bracket, column and fin, scatter studs, cut a ring, clean trim and transfer corner attributes. |
| [Final GLB check](examples/file-check/README.md) | Inspect stored geometry and test a placement budget on four bollards. |

## Try a change

| Example | What to look for |
| --- | --- |
| [Window and door](examples/windowed-wall/scene.json) | A post blocks the door. [Preview a patch](docs/agent-use.md#preview-a-repair) and confirm the sweep clears. |
| [Door and handle](examples/door/README.md) | Match low and high parts, bind corner UVs and check cages before handing off geometry. |
| [Plaza](examples/world-composition/README.md) | Assemble three independent buildings using relative references. |
| [Organic blend](examples/organic-blend/scene.json) | Explore a sandstone form and its local material projection. |

For short machine-readable replies, use [one-shot JSON jobs](AGENTS.md#quick-start). For incremental edits, keep one `serve --stdio` process with the [Python SDK](sdk/python/polykeel.py) or speak JSON-RPC directly. See the [agent guide](docs/agent-use.md), [schemas](schemas/v1/) and [mesh exchange contract](docs/exchange.md).

## Benchmarks

On a mesh with **20,480,001 triangles**, the PolyKeel core took **2.284 ms** for 1,188 edits and queries after warm-up. Capturing 12 views of a different, 120,008-triangle shield took **501 ms** from launch to exit. The full modeling study also counted time spent planning, writing code and reviewing the asset.

![Warm edits in ms, PolyKeel 2.284, Three.js 5.326, Blender 3.569. Twelve views in ms, PolyKeel 501.01, Three.js 1,903.64, Blender 6,128.98. Blender finished the gate first.](docs/benchmarks.svg)

- [Loaded geometry](benchmarks/performance.md#indexed-geometry) covers 12 operations × 99 samples, excluding the first call per operation, preparation and SDK transport. Some individual edits were faster in BMesh or Three.js.
- [Capture to disk](benchmarks/performance.md#capture-to-disk) includes import, rendering and PNG writes. The cameras matched. Lighting, antialiasing and process lifetimes differed.

The first two panels use the archived PolyKeel 0.1.0 study with SDK revision 1, Three.js and Blender on Windows 11, Ryzen 5 5600X and RTX 3070. [Trial counts, commands and build hashes](benchmarks/performance.md) document that snapshot. The production study below used an earlier build.

## A modeling case study

Three agent-led workflows recreated St John's Abbey Gate in Colchester. Each had one production run. These are the archived results for untextured high-resolution geometry.

| Workflow | Production time | Placed triangles | Review / 100 |
| --- | ---: | ---: | ---: |
| Blender | **1 h 00 min 06 s** | 5,380,008 | 74 |
| Three.js | 1 h 49 min 06 s | 6,883,020 | 84 |
| Python + PolyKeel | 2 h 34 min 36 s | 6,234,264 | 85 |

Blender finished first. Only Three.js included the east lodge. The two highest reviews were one point apart under a subjective rubric. Python authored much of the PolyKeel geometry. Times include the agent's work. See [conditions, scoring sensitivity and 15 separate GLB reimports](docs/measurements.md) before drawing conclusions.

## Limits

- Use `describe <op> --schema --json` for a single job schema. Native commands such as `polykeel check <scene>` return additional detail and have their own output format.
- A check covers only the listed tests. Inspect diagnostics, export losses, UV channels and the imported model in the target environment. The exchange files stop at prepared geometry.
- The Windows x86-64 build uses MSVC. The Windows package requires a compatible DX12 or Vulkan adapter for capture.

[MIT license](LICENSE) · [Third-party notices](THIRD-PARTY-NOTICES.txt)
