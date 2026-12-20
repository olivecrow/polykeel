# Transfer surface attributes

Copy nearby normals and UVs while retaining positions.

Use `part.transfer_surface("wall", max_distance=.005, uv_channels=["uv0"])`. Review maximum hit distance and transferred corner counts. If a preview reports `ATTACHMENT_UNRESOLVED`, check alignment and the distance limit. See [world details](../../examples/world-details/README.md).

[All features](../usage.md) · [Project onto a target](project_vertices.md) · [Review an external mesh](check_asset.md)
