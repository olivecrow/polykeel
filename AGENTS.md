# PolyKeel repository instructions

## Quick start

[Feature index](docs/usage.md) · If `documentation` is advertised, run `polykeel describe --features --json` or `polykeel describe --feature check --json` offline.

Run `polykeel describe --json` once per build. Check `version`, `sdk_revision`, `features` and `session.only`. This source uses `0.1.0`, SDK revision `2` and interface v1. A release tag alone cannot establish compatibility. For one schema use `polykeel describe check --schema --json`.

### Scope of this development build

See [selection and check examples](examples/selection-review/README.md) for geodesic moves, smooth local subdivision, camera aim, isolated external inspection and measured thresholds. Check the corresponding feature flags before using them.

Use [modeling operations](docs/operations.md#build-only-the-unique-shape) on one representative part first. Try `Geo.box`, `Geo.extrude`, `Geo.loft` or `Geo.sweep` and placements for repeats. Use `Geo.poly_build` for explicit topology such as nonplanar rings. Compare exported parts, primitive counts and shape before repeating. Avoid one mesh per small detail.

Use [existing UVs or exchange](docs/exchange.md) and existing albedo for inspection. Keep old UV and PBR recipes in [read-only recovery](docs/features/legacy_snapshot.md). See [surface edits](examples/relief/README.md) and [scene or indexed captures](docs/features/inspect.md).

### Check and view a saved mesh

Require `check_asset` and `inspect_asset`. Run `polykeel check --request examples/asset-review/check.json --json`. For one OBJ, GLB or indexed JSON, set `inputs.asset` to its path and start with `params:{}`. Use `inspect` with `params:{"preview":{"views":["front","back","right","iso_fr"]}}` and a fresh `output_dir`.

For repeated work, put `sdk/python` on `PYTHONPATH` and keep one session. Send views together. With `session.load_preview`, combine the first load and capture via `pk.inspect_asset("first", source="model.obj", views=["front","back"])`. Reuse the loaded mesh and group related edits into one commit.

```python
from polykeel import PolykeelSession

with PolykeelSession() as pk:
    pk.load_asset("model.obj")
    print(pk.check_asset())
    pk.inspect_asset("views", views=["front", "iso_fr"], modes=["clay", "wireframe"])
```

Run [assembly checks](docs/asset-review.md#specify-assembly-intent) before accepting geometry. Bound intentional contacts by design. Treat hidden faces as candidates. For a photo match try [camera, reference overlay and comparison](docs/asset-review.md#preview-and-compare) before custom rendering. Inspect saved framing, dimensions and warnings. Confirm embedded materials in the target viewer. `check_glb(path)` checks only the [flat export contract](examples/file-check/README.md).

### Reuse a scene

Require `nested_prefabs`. Preview `polykeel patch --request examples/nested-prefabs/lift.json --json`. With a loaded session, use `pk.override("east/post/shaft", translation=[0,1,0])`, `pk.list_overrides()` and `pk.save_scene("edited")`. [Choose an Apply target, revert or unpack](docs/features/nested_prefabs.md).

### Build and edit

Save `lamp.json` at the package root. Run `polykeel check --request lamp.json --json`.

```json
{"interface_version":1,"request_id":"lamp-1","inputs":{"scene":"examples/desk-lamp/scene.json"},"params":{}}
```

Require exit 0 and `passed:true`. Exit 3 means failed checks or a rejected edit, 2 means fix the request, 1 means execution failed. Read `error.code` or `diagnostics`. Use `patch` with `dry_run:true`, check `would_apply` and group related edits. [Modeling calls](docs/operations.md) · [Local edits](docs/local-edit.md) · [Session protocol](docs/agent-use.md#reuse-a-session)

Keep editable parts and their source IDs. Prepare the runtime grouping before freezing a triangulated receiver. Verify pivots, slots, split normals and corner order on that revision. Test [UV handoff and attachment](docs/exchange.md) before writing converters. Keep projection sources separate.

## Shared rules for WorldYard and the Keel tools

1. **Develop on `development`. Release from `main`.** Apply this by default, including documentation, tests and commits. Check the branch and working tree before editing and again before committing. Track `origin/development` if available. If neither exists, create `development` from the intended base, normally `main`. Preserve staged, unstaged and untracked work. Never force a switch. Reserve promotion to `main`, release builds for distribution, tagging and publishing for an explicit release request.
2. **Use Rust and Keel v1.** PolyKeel, UVKeel and BakeKeel implement their core and CLI in Rust. Keep `describe --json`, operation schemas, `<op> --request FILE|- --json`, read-only `check`, UTF-8 responses, request IDs and exits 0 (success), 1 (execution or incomplete check), 2 (invalid request), 3 (completed rejection) consistent. Extend discovery additively. Keep optional bindings compatible.
3. **Target Windows, macOS and Linux.** Keep the CLI and core portable. Isolate platform-specific code and optional acceleration, provide a usable baseline and document prerequisites. Report build, execution and hardware evidence per target. List untested targets explicitly.
4. **Keep Keel headless.** Provide no GUI, hidden window or interactive prompt. Offscreen renders and file previews are valid outputs.
5. **Use the terminal directly.** None of the four products ships or requires an MCP server. Keep commands local and noninteractive. An optional caller-owned stdio session may supplement one-shot jobs. WorldYard is a portable skill and may use an existing external bridge when available.
6. **Document each feature.** Give each operation or capability its own task guide, a short example, prerequisites, expected result and checks. Maintain a separate categorized index, links to related features and a path back. Keep discovery, embedded guides, examples and packaged files in sync. Check links and examples after changes.
7. **Distribute without an installer.** Document a terminal download, verification and first use from a clean directory. Publish portable Keel archives with checksums per supported target. Keep WorldYard installable by copying the skill from an authorized checkout. Require no project-specific path or global installation.
8. **Keep all four independent.** No sibling checkout, binary, private guide, engine or running service is a required dependency. Test standalone jobs with neutral inputs. Keep file exchange optional. Without PolyKeel, WorldYard can model with Blender (including external Blender MCP), Three.js or another modeler. Without BakeKeel use a capable baker such as TextureCraft or Substance Painter. Without UVKeel use Blender, Three.js with suitable UV tooling or another UV author. Verify the same deliverables and disclose missing coverage.
9. **Use current development builds.** For WorldYard and Keel development, examples and integration tests, use each selected tool’s latest local `development` tree, including pending edits, additions and removals. Rebuild changed inputs and verify the binary, matching SDK where applicable and `describe --json`. Honor explicit pins and preserve active jobs. Report unavailable builds instead of silently using a release. Keep WorldYard guidance in sync and release evidence separate. Never publish private material.

## Working in PolyKeel

See the [feature index](docs/usage.md). Build with `cargo build --locked --release -p polykeel-cli`. Run `cargo test --locked --release --workspace` and check the CLI from a fresh directory. Keep the executable and Python SDK revision paired. Preserve one-shot and session behavior.

## Product boundary

WorldYard gives production guidance. PolyKeel owns shape and visual inspection. UVKeel owns UV layout and UV checks. BakeKeel bakes mesh maps before texturing. Each runs independently.

- Accept static scenes, mesh files, indexed buffers, selections, reference images and height samples. Edit geometry, topology, normals, static placement and reusable model parts. Return scenes, meshes, optional exchange records, diagnostics, inspection images and measured camera data.
- Preserve imported corner streams, normals, slot IDs and existing appearance. Use color and existing image references for identification and inspection. Keep legacy UV recipes and PBR values behind read-only migration. Do not add projection, UV transforms, cross-mesh UV copying, material design, texture creation, animation, interactive brushes or engine components. Keep nested reuse limited to static geometry, placement and slot overrides.
- Review each new CLI, schema, binding and export path against these limits. Reject unsupported writes before commit, including nested and compact forms. Test geometry and untouched neighbors, source bytes, attribute round trips, absent UVs, legacy snapshots, selection framing and renderer reuse. Verify standalone jobs with the packaged guides, examples and paired SDK. Report platform coverage and development-only changes.
