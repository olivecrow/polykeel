# PolyKeel

**Private beta candidate** · Headless Rust modeler · CLI & Python · MIT

Describe a model in JSON, change one part, check the geometry and export a GLB or OBJ. An agent can work by part ID and read the results without opening an editor. The same scene drives the model, inspection images and geometry handoff.

| Material preview | Wireframe | Part IDs |
| :---: | :---: | :---: |
| ![Vented desk lamp with a brass arm and teal shade](docs/lamp-material_preview.png) | ![Triangle edges on the curved arm, vent holes and shade](docs/lamp-wireframe.png) | ![The base, arm and shade identified by color](docs/lamp-part_id.png) |

These are three captures from the [desk lamp scene](examples/desk-lamp/scene.json). A solid disk with a ring of cutters makes the base. A swept section makes the arm. A revolved profile makes the shade.

## Build the lamp

This candidate was checked on 64-bit Windows with Rust 1.94.1 and the MSVC toolchain. From the source root, use PowerShell to build the executable and make it available in this shell.

```powershell
cargo build --release --locked -p polykeel-cli
$env:Path = "$PWD\target\release;$env:Path"
polykeel describe
polykeel build examples/desk-lamp/scene.json
polykeel check examples/desk-lamp/scene.json
polykeel compile examples/desk-lamp/scene.json --out-dir out --name lamp
```

If you already have a locally prepared Windows package, use `$env:Path = "$PWD;$env:Path"` in its extracted root and start at `polykeel describe`. No release download is available yet.

Expect **3 parts, 18,308 triangles and 9,136 vertices** on the tested build. The topology check returns `passed: true`. Open the exact `geometry_path` printed by `compile`. It includes a fresh job directory. The build manifest lists the files for that export.

To reproduce the first view with a compatible graphics adapter, run

```sh
polykeel capture examples/desk-lamp/scene.json base,arm,shade iso_fr --size 512x512 --mode material_preview --style simple_lit --out-dir out
```

Read `paths` in the result. Change `--mode` to `wireframe` or `part_id` for the other views. These previews used Vulkan on an RTX 3070. Discovery and the basic modeling commands run without a viewer.

## Try a change

| Example | What to look for |
| --- | --- |
| [Window and door](examples/windowed-wall/scene.json) | A post blocks the door. [Preview a patch](docs/agent-use.md#preview-a-repair) and confirm the sweep clears. |
| [Door and handle](examples/door/README.md) | Match low and high parts, bind corner UVs and check cages before handing off geometry. |
| [Plaza](examples/world-composition/README.md) | Assemble three independent buildings using relative references. |
| [Organic blend](examples/organic-blend/scene.json) | Explore a sandstone form and its local material projection. |

For a single job, use the native CLI. For incremental edits, keep one `serve --stdio` process with the [Python SDK](sdk/python/polykeel.py) or speak JSON-RPC directly. See the [agent guide](docs/agent-use.md), [schemas](schemas/v1/) and [mesh exchange contract](docs/exchange.md).

## A modeling case study

Three agent-led workflows recreated St John's Abbey Gate in Colchester. Each had one production run. These are the archived results for untextured high-resolution geometry.

| Workflow | Production time | Placed triangles | Review / 100 |
| --- | ---: | ---: | ---: |
| Blender | **1 h 00 min 06 s** | 5,380,008 | 74 |
| Three.js | 1 h 49 min 06 s | 6,883,020 | 84 |
| Python + PolyKeel | 2 h 34 min 36 s | 6,234,264 | 85 |

Blender finished first. Only Three.js included the east lodge. The two highest reviews were one point apart under a subjective rubric. Python authored much of the PolyKeel geometry. Times include the agent's work. See [conditions, scoring sensitivity and 15 separate GLB reimports](docs/measurements.md) before drawing conclusions.

## Limits

- This build uses native subcommands such as `polykeel check <scene>`. It does not accept a common `--request … --json` job envelope. Use `--help` for command options and `describe` for capabilities.
- A check covers only the listed tests. Inspect diagnostics, export losses, UV channels and the imported model in the target environment. The exchange files stop at prepared geometry.
- Tested here on Windows x86-64. Capture requires a compatible graphics backend. No other platform or binary distribution has been verified for this candidate.

[MIT license](LICENSE) · [Third-party notices](THIRD-PARTY-NOTICES.txt)
