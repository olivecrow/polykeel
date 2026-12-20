# PolyKeel for agents

[Feature index](docs/usage.md) · If `documentation` is advertised, run `polykeel describe --features --json` or `polykeel describe --feature check --json` offline.

Run `polykeel describe --json` once per build. Check `version`, `sdk_revision`, `features` and `session.only`. This source uses `0.1.0`, SDK revision `2` and interface v1. A release tag alone cannot establish compatibility. For one schema use `polykeel describe check --schema --json`.

## Scope of this development build

See [selection and check examples](examples/selection-review/README.md) for geodesic moves, smooth local subdivision, camera aim, isolated external inspection and measured thresholds. Check the corresponding feature flags before using them.

Use static geometry, normals, selection, placement and inspection. Use [existing UVs or optional exchange](docs/exchange.md). New scenes accept slot colors and existing albedo bindings. For old UV and PBR recipes use [read-only recovery](docs/features/legacy_snapshot.md). With `height_stamp` and `soft_move` in discovery, [edit a selected surface](examples/relief/README.md). Use [inspect](docs/features/inspect.md) for scene or indexed captures. These features require this development pair.

## Check and view a saved mesh

Require `check_asset` and `inspect_asset`. Run `polykeel check --request examples/asset-review/check.json --json`. For one OBJ, GLB or indexed JSON, set `inputs.asset` to its path and start with `params:{}`. Use `inspect` with `params:{"preview":{"views":["front","back","right","iso_fr"]}}` and a fresh `output_dir`.

For repeated work, put `sdk/python` on `PYTHONPATH` and keep one session. Send views together. With `session.load_preview`, combine the first load and capture via `pk.inspect_asset("first", source="model.obj", views=["front","back"])`. Reuse the loaded mesh and group related edits into one commit.

```python
from polykeel import PolykeelSession

with PolykeelSession() as pk:
    pk.load_asset("model.obj")
    print(pk.check_asset())
    pk.inspect_asset("views", views=["front", "iso_fr"], modes=["clay", "wireframe"])
```

[Declare expected shells and joint bounds, inspect specific faces or compare materials](docs/asset-review.md). Preserve strict defaults until the design explains a finding. Use `check_glb(path)` for the [flat export contract](examples/file-check/README.md).

## Reuse a scene

Require `nested_prefabs`. Preview `polykeel patch --request examples/nested-prefabs/lift.json --json`. With a loaded session, use `pk.override("east/post/shaft", translation=[0,1,0])`, `pk.list_overrides()` and `pk.save_scene("edited")`. [Choose an Apply target, revert or unpack](docs/features/nested_prefabs.md).

## Build and edit

Save `lamp.json` at the package root. Run `polykeel check --request lamp.json --json`.

```json
{"interface_version":1,"request_id":"lamp-1","inputs":{"scene":"examples/desk-lamp/scene.json"},"params":{}}
```

Require exit 0 and `passed:true`. Exit 3 means failed checks or a rejected edit, 2 means fix the request, 1 means execution failed. Read `error.code` or `diagnostics`. Use `patch` with `dry_run:true`, check `would_apply` and group related edits. [Modeling calls](docs/operations.md) · [Local edits](docs/local-edit.md) · [Session protocol](docs/agent-use.md#reuse-a-session)

For a bake receiver, export the final triangulated LOD0. Preserve part IDs, pivots, material indices, UV corners and split normals. Check the exported file and record its revision and tangent convention. Keep any projection sources separate.
