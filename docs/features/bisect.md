# Cut and cap a mesh

Keep one side of a planar cut and close the section.

Use `part.bisect([.5,0,0], "x", space="local", cap=True)` on the [cut example](../../examples/mesh-edits/README.md). Check the retained side, cap normal and open boundaries. Review the resulting section in wireframe.

[All features](../usage.md) · [Connect boundary rings](bridge_loops.md) · [Render an inspection](inspect.md)
