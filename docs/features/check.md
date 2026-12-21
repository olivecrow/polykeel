# Check geometry

Get a verdict on a scene, a compiled GLB or an external asset.

Run `polykeel check --request examples/desk-lamp/job.json --json`. Require exit 0, `ok:true` and `passed:true`. Exit 3 reports a completed rejection. An empty scene check set can return `CHECK_INCOMPLETE` with exit 1. For a full audit supply a fresh output directory and inspect the file even on rejection.

[Allow shallow solid overlap](penetration.md) · [Measure LOD silhouette changes](lod_deviation.md) · [All features](../usage.md) · [Validate the exported GLB](check_glb.md) · [Review an external mesh](check_asset.md)
