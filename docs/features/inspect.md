# Render an inspection

Capture a scene selection without opening a viewer.

From the package root run `polykeel inspect --request examples/desk-lamp/view.json --json`. The [job](../../examples/desk-lamp/view.json) writes to a fresh lamp-view directory beside the scene. Read result.paths and result.cameras in order. Paths are relative to output_dir. Both captures.json and keel_result.json record the actual camera views, including eye, target, up, view and projection matrices, viewport, frame bounds and clip planes. A compatible [adapter](../../README.md#platform-targets) is required.

For native capture use `polykeel capture examples/desk-lamp/scene.json shade/f:0 iso_fr --style wireframe --isolate --out-dir views`. For v1 use `params` with `{"target":"shade/f:0","direction":"iso_fr","style":"wireframe","isolate":true}`. In Python call `pk.capture("shade/f:0", "iso_fr", style="wireframe", isolate=True, out_dir="views")`. The same SDK call works after load_mesh with the resident part ID.

Choose a mesh (shade), vertex (shade/v:0), edge (shade/e:0) or face (shade/f:0). An isolated vertex or edge shows only the marker. Set context_rings to 1 to include incident faces for lighting and wire comparison. Use simple_lit or wireframe. Set direction to a named view or a nonzero vector. Use `look_at` to change the aim while keeping the selection. Set distance, projection, fov_deg, ortho_height, padding, space and size as needed. Native options include --distance, --projection, --fov, --ortho-height, --padding, --space, --size and --context-rings. Prefer the reported camera to an estimate from the request.

For several views use `pk.inspect(target=["shade"], views=["front", "iso_fr"], preset="quick384")`. An evaluated nested part such as `east/post/shaft` is also a valid target when `prefabs.capture_paths` is true. Ask `pk.query()` for the actual IDs. Multi-view images are returned in request order.

The session reports `reused_images` for exact repeat requests. Rebuilding, reloading or changing a scene or review revision prevents stale reuse. Mutable maps, reference images, comparisons and diagnostic overlays go through rendering. Replacing the subject can reuse the device and pipelines. Closing the scene releases them. [External previews](inspect_asset.md) use the same bounded compression queue and image limits.

[Aim at a coordinate](look_at.md) · [All features](../usage.md) · [Preview an external mesh](inspect_asset.md) · [Check geometry](check.md)
