# Smooth the interior of a local cut

Relax a selected patch while fixing its perimeter.

Use `pk.edit_mesh("mesh").subdivide_selected(Sel.faces.indices(4,5), levels=1, smooth=True).commit()` after checking the selection. In JSON add `smooth:true` to a `subdivide_selected` edit with a face target. Omit it for the original linear split. Edge targets require the linear mode.

Each level first shares boundary midpoints with adjacent loops to prevent cracks. Only closed interior fans move halfway to their one-ring mean in a simultaneous pass. Existing interior vertices can move. Open, hard, seam, crease, loose-wire and selection boundaries stay fixed. Neighbors can acquire matching midpoint corners. Unrelated faces retain their corner data. Check the silhouette and manifold counts. This relaxation can shrink curved surfaces. The same 1–10 levels, local growth budget and rollback apply.

Run `polykeel patch --request examples/selection-review/smooth.json --json`. Inspect the rounded box in the saved scene.

[All features](../usage.md) · [Related operation](subdivide_selected.md) · [Examples](../../examples/selection-review/README.md)
