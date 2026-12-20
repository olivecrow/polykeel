# Expand a face region

Extend a seed across shared edges.

Try `Sel.faces.tag("start").grow(1).expect(2)` on the [mesh edits](../../examples/mesh-edits/README.md). Inspect the selected IDs and preserve a count guard to catch a change in topology. A positional coincidence alone does not establish adjacency.

[All features](../usage.md) · [Edit an indexed mesh](indexed_mesh.md) · [Split a selection](subdivide_selected.md)
