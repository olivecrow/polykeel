# PolyKeel · agent quick start

Run `polykeel describe --json` once per build. Use `operations` for jobs, `features` for optional support and `session.only` for stdio methods. Read one schema with `polykeel describe check --schema --json`.

[Find a modeling call](docs/operations.md) · [repeat posts](examples/path-fence/README.md) · [edit a mesh](examples/mesh-edits/README.md) · [tile LOD0](examples/tiled-wall/README.md) · [scatter or transfer](examples/world-details/README.md) · [check a GLB](examples/file-check/README.md)

Save `lamp.json` at the package root.

```json
{"interface_version":1,"request_id":"lamp-1","inputs":{"scene":"examples/desk-lamp/scene.json"},"params":{}}
```

Run `polykeel check --request lamp.json --json`. Require exit 0 and `passed:true`. Exit 3 means failed checks or a rejected edit, 2 means fix the request, 1 means execution or validation could not finish. Read `error.code` or `diagnostics`.

Preview `patch` with `dry_run:true`. Check `would_apply`. Use fresh output directories for writes. For many edits use [one SDK session](docs/agent-use.md#reuse-a-session). Keep placement records in Python. Save and compile the scene. Use Python `check_glb(path)` or the CLI `check` job with `inputs.glb`.
