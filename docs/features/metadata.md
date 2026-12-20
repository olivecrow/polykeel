# Keep scene metadata

Store annotations without changing the model.

In a scene with `parameters: {"label":"original"}` use `{"op":"set_parameter","parameter":"label","value":"reviewed"}` in a patch. Check the saved parameter and unchanged geometry. Parameters and material hints are stored annotations. They do not drive expressions. Edit a node or modifier to change the mesh. ComputePolicy is a Rust type with no v1 control.

Albedo uses sRGB. UV channel and GLB sampler settings are retained. Vertex tint, channel selection, linear albedo and normal conventions are unsupported for new scenes. Preview tile size needs a preview projection. Existing seam flags remain readable through `Sel.edges.uv_seam()`. Use [legacy recovery](legacy_snapshot.md) for old seam-writing recipes.

For reference planes, omit height to match source aspect or set dimensions directly. Flip, preserve_aspect and double_sided fields are unsupported. An anchor needs a part. For overlays use fit, blend and opacity. Offset, scale, rotation, principal point and crop are unsupported. The projection and matching lens fields are used by `align_camera`. Check reference IDs and review revision after updates.

[All features](../usage.md) · [Related operation](patch.md) · [Examples](../../examples/selection-review/README.md)
