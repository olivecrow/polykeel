# Isolate external triangles and markers

Draw a selected source part, face, edge or vertex without other surfaces.

Run `polykeel inspect --request examples/selection-review/isolate.json --json` on a capture adapter. Use `pk.inspect_asset("views", source="plates.obj", views=[dict(direction="front", focus={"edge":[0,1]}, isolate=True, context_rings=1)], modes=["simple_lit","wireframe"])`. Read `captures[].selection.rendered_triangles` in the manifest.

Each `params.preview.views[]` object can focus by part or group and at most one face, vertex or edge. Use zero-based source triangle IDs and position indices from `pk.asset_faces(0)`. An edge is a pair of indices in the same triangle. Coincident positions with distinct indices remain distinct. `focus` alone frames the full subject. A point or line adds a selection marker. With `isolate:true` only matching geometry is submitted. Vertex and edge views with zero rings show only a marker. Use 1–32 vertex-adjacent rings for surrounding surfaces. Part/group isolation takes no rings. Surface lines use depth testing. Selection markers are overlays.

Use one geometry subject without comparisons or material overrides for isolation and point or edge selection. Compare material previews separately. Bad IDs, empty matches and unsupported combinations fail before image publication.

[All features](../usage.md) · [Related operation](inspect_asset.md) · [Examples](../../examples/selection-review/README.md)
