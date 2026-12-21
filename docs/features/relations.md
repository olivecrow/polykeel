# Constrain placement

Apply path placement or test containment and clearance.

Call `scene.relation(id, kind, **fields)` using the [relation table](../operations.md#place-copy-or-constrain). For `keep_clear` supply the part, obstacles and clearance. Resolve a failing constraint before exporting. A successful static check alone gives no moving clearance guarantee.

[All features](../usage.md) · [Sample a path](sample_path.md) · [Check geometry](check.md)
