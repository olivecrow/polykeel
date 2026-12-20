# Inspect selected elements

Read a subset without exporting the full scene.

After `pk.load_asset(path)`, use `pk.asset_faces(2, 4)` or send a query with `kind:"asset_faces"` and `faces:[2,4]`. Compare face IDs with the current input stream. For editable geometry see the [selector example](../local-edit.md).

[All features](../usage.md) · [Load a session input](load.md) · [Review an external mesh](check_asset.md)
