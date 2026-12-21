# Move along mesh edges

Limit a proportional move by the shortest path along mesh edges.

Use `pk.edit_mesh("mesh").soft_move(Sel.vertices.indices(0,2), [0,.1,0], .2, falloff=.3, distance_metric="geodesic").commit()` on a scene part or indexed mesh. Each seed starts at zero. Multi-source Dijkstra stops at radius plus falloff. It follows polygon boundaries and loose edges, skips protected vertices and cannot cross disconnected islands. Edge paths can be longer than continuous surface paths across face interiors.

Lengths are local by default. Use `space="world"` to include nonuniform placement scale in geodesic edge lengths. Indexed coordinates have identity placement. Existing `connected` measures straight-line distance within an island and `euclidean` can cross islands. Spatial masks reject geodesic distance. Choose a soft move target directly.

Run `polykeel patch --request examples/selection-review/move.json --json`. The opposite folded tip stays fixed.

[All features](../usage.md) · [Related operation](soft_move.md) · [Examples](../../examples/selection-review/README.md)
