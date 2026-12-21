# Transfer surface attributes

Copy nearby normals and existing material slots while retaining positions.

Use `part.transfer_surface("wall", max_distance=.005, materials=True)`. The default copies normals alone. Set normals=False for slots alone. Existing UVs stay on their own mesh. For saved UV transfers use [migration](legacy_snapshot.md). Review maximum hit distance and transferred corner counts. If a preview reports `ATTACHMENT_UNRESOLVED`, check alignment and the distance limit. See [world details](../../examples/world-details/README.md).

[All features](../usage.md) · [Project onto a target](project_vertices.md) · [Review an external mesh](check_asset.md)
