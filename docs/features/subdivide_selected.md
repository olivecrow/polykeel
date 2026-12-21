# Split a selection

Add local resolution while retaining the surrounding shape.

Use `part.subdivide_selected(selector)` on the [guarded selection](../local-edit.md). For one element use `part.subdivide_face(2)` or `part.subdivide_edge((a,b))`. Check face count, border continuity and new IDs before another edit.

[Smooth the interior of a local cut](smooth_subdivision.md) · [All features](../usage.md) · [Edit an indexed mesh](indexed_mesh.md) · [Cut a quad strip](loop_cut.md)
