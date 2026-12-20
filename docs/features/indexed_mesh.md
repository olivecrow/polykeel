# Edit an indexed mesh

Keep position and topology indexes warm across local changes.

Use `pk.load_mesh(positions, faces)` once. Select an island with a face seed, inspect the count and guard the edit. Save the resulting mesh and recheck affected neighbors. See [overlapping islands](../local-edit.md#pick-one-face-on-overlapping-islands).

[All features](../usage.md) · [Inspect selected elements](query.md) · [Split a selection](subdivide_selected.md)
