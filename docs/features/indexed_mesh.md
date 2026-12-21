# Edit an indexed mesh

Keep position and topology indexes warm across local changes.

Use `pk.load_mesh(positions, faces)` once. Select an island with a face seed, inspect the count and guard the edit. Save the resulting mesh and recheck affected neighbors. See [overlapping islands](../local-edit.md#pick-one-face-on-overlapping-islands).

Use [soft move](soft_move.md) and [height stamp](height_stamp.md) directly. Run [selection captures](inspect.md) before and after each revision. Use a scene for scene checks, comparison revisions and references.

Use contiguous buffers or paths to little-endian XYZ float64 and triangle uint32 files. Keep the default `prepare=True` for repeated picks. Choose `prepare=False` when the first task needs only a small subset of the indexes. Chain edits that share one transaction, for example `pk.edit_mesh().add_vertex([0,0,2]).add_vertex([0,1,2]).commit()`. This returns one revision. Commit separately when a later choice depends on an earlier reply.

[All features](../usage.md) · [Inspect selected elements](query.md) · [Split a selection](subdivide_selected.md)
