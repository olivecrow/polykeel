# Measure LOD silhouette changes

Compare projected variant coverage in each named camera.

Keep `max_distance` for geometric deviation. Add `max_silhouette_delta` in [0,1] and a nonempty `cameras` list of scene camera IDs together. Both variants share each camera. A CPU test projects placed triangles onto 384×384 pixel centers and divides the count covered by just one variant by the union count. Every camera must pass, along with distance. No GPU is needed.

Run `polykeel check --request examples/selection-review/check.json --json`. In a copy reduce `checks.shape.max_silhouette_delta` to 0.4. Expect exit 3 with front delta 0 and right delta 0.5. The test measures visible viewport coverage without lighting, textures or other parts. Empty reference coverage, near/far clipping or over 100 million bounding-box sample tests per variant and camera fail explicitly. Reframe before retrying.

[All features](../usage.md) · [Related operation](check.md) · [Examples](../../examples/selection-review/README.md)
