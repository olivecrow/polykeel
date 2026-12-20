# Render an inspection

Capture a scene selection without opening a viewer.

Copy the lamp job beside its source. Set `params` to `{"target":"shade","direction":"iso_fr"}` and add a new `output_dir`. Run `polykeel inspect --request examples/desk-lamp/view.json --json`. Inspect the returned PNG paths and camera. A compatible adapter is required. Check the [platform notes](../../README.md#platform-targets).

For a loaded scene use `pk.inspect(target=["body"], views=["front", "iso_fr"], preset="quick384")`. An evaluated nested part such as `east/post/shaft` is also a valid target when `prefabs.capture_paths` is true. Ask `pk.query()` for the actual IDs. Multi-view images are returned in request order.

The session reports `reused_images` for exact repeat requests. Rebuilding, reloading or changing a scene or review revision prevents stale reuse. Mutable maps, reference images, comparisons and diagnostic overlays go through rendering. Replacing the subject can reuse the device and pipelines. Closing the scene releases them. [External previews](inspect_asset.md) use the same bounded compression queue and image limits.

[All features](../usage.md) · [Preview an external mesh](inspect_asset.md) · [Check geometry](check.md)
