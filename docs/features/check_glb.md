# Validate the exported GLB

Check a flat export against budgets and UV requirements.

Supply `inputs.glb` to `check` or call `check_glb(path, require_uv="uv0", budgets={"placed_triangles":48})` for the [bollards](../../examples/file-check/README.md). Inspect `result.cost` and diagnostics. Set the actual budget explicitly. Use asset review for general scene hierarchies.

[All features](../usage.md) · [Export a model](compile.md) · [Review an external mesh](check_asset.md)
