# Stamp a grayscale height image

Displace selected vertices of an existing mesh using an 8-bit or 16-bit grayscale PNG.

Load a scene or [indexed mesh](indexed_mesh.md). Subdivide sparse faces [locally](subdivide_selected.md) first. Use the same call on a scene part or an edit. For example, run `pk.edit_mesh().height_stamp("f:0", "relief.png", center=[0,0,0], direction=[0,0,1], up=[0,1,0], size=[2,2], height=.02, falloff=.25).commit()`.

The v1 patch uses `insert_modifier` with `kind: "mesh_edit"` and an edit with `op: "height_stamp"`, a target and those fields. Supply `png_hex` as the complete PNG file encoded in hexadecimal. The SDK embeds the bytes so replays need no image path. Use one grayscale channel without alpha, at most 4096 pixels per side and 8 MiB compressed. Respect the separate file job request limit. Large edits belong in the patch file.

All coordinates are local metres. Direction is normalized. The top of the image follows projected up and right is up cross direction. Size gives full width and height. Projection has no depth limit, so select only the receiving surface. Sample pixel centers bilinearly from edge to edge. Displacement is height times (sample in [0,1] minus midlevel). Negative heights carve. Falloff in [0,1] fades smoothly inwards from each edge over that fraction of the half extent. Both optional values default to zero.

Inspect the result from the side. Unselected or out-of-bounds points stay fixed. Parallel axes, no covered vertex, invalid PNGs and degenerate edits fail without a commit. [Example](../../examples/relief/README.md) · [All features](../usage.md) · [Soft move](soft_move.md)
