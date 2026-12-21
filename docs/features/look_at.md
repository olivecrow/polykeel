# Aim at a coordinate

Center a camera independently of the selection.

Run `polykeel inspect --request examples/selection-review/inspect.json --json`. Read `result.cameras[0].views[0].target` and expect [0.3,0.4,0.5]. Use `polykeel capture examples/selection-review/scene.json a iso_fr --isolate --look-at "[0.3,0.4,0.5]" --out-dir views` or `pk.capture("a", "iso_fr", look_at=[.3,.4,.5], isolate=True)`.

`target` selects geometry and `look_at` aims at a world point. Local space needs one placement and transforms the point with it. Indexed meshes have identity placement. A named CameraDef supplies its own aim and cannot be combined with look_at. Use distance or orthographic height to zoom. Repeated captures reuse only matching requests and revisions.

[All features](../usage.md) · [Related operation](inspect.md) · [Examples](../../examples/selection-review/README.md)
