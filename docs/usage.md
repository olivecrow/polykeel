# PolyKeel feature index

Choose a task below. Use `polykeel describe --json` to check the installed build. Only names in `operations` are one-shot jobs. Use the matching source build for development features. A published archive can have fewer capabilities.

```sh
polykeel describe --features --json
polykeel describe --feature check --json
polykeel describe check --schema --json
```

The first two commands require `documentation` in discovery. They work offline with just the binary. The third returns the request and result schemas.

[Quick start](../AGENTS.md#quick-start) · [Build and download](../README.md) · [Modeling recipes](operations.md) · [Session examples](agent-use.md)

## Terminal jobs

- [`describe`](features/describe.md) — Identify one-shot operations, optional methods, guides and SDK compatibility.
- [`file_jobs`](features/file_jobs.md) — Resolve input and output paths relative to the job.
- [`stdin`](features/stdin.md) — Pipe a single JSON document and close the input stream.
- [`build`](features/build.md) — Compute geometry and inspect its cost before writing a model.
- [`check`](features/check.md) — Get a verdict on a scene, a compiled GLB or an external asset.
- [`lod_deviation`](features/lod_deviation.md) — Compare projected variant coverage in each named camera.
- [`penetration`](features/penetration.md) — Test a positive penetration tolerance in world metres.
- [`patch`](features/patch.md) — Write an edited scene after a successful preview.
- [`metadata`](features/metadata.md) — Store annotations without changing the model.
- [`patch_preview`](features/patch_preview.md) — Find blocked changes before publishing a new scene.
- [`inspect`](features/inspect.md) — Capture a scene selection without opening a viewer.
- [`look_at`](features/look_at.md) — Center a camera independently of the selection.
- [`compile`](features/compile.md) — Write GLB or OBJ and read the artifact inventory.

## Existing meshes and exchange

- [`check_asset`](features/check_asset.md) — Audit a static OBJ, GLB or indexed mesh without a scene.
- [`automatic_visibility`](features/automatic_visibility.md) — Choose one precision level to place cameras and review hidden faces.
- [`face_visibility`](features/face_visibility.md) — Find unseen triangles using exterior cameras and point probes.
- [`visibility_sampling`](features/visibility_sampling.md) — Check small faces with perspective tiles, orbits and connected interior cameras.
- [`inspect_asset`](features/inspect_asset.md) — Compare cameras and shading modes for a saved model.
- [`asset_isolation`](features/asset_isolation.md) — Draw a selected source part, face, edge or vertex without other surfaces.
- [`check_glb`](features/check_glb.md) — Check a flat export against budgets and UV requirements.
- [`uv_handoff`](features/uv_handoff.md) — Export triangulated geometry and bind a returned channel.
- [`bake_handoff`](features/bake_handoff.md) — Deliver matching high, low and optional cage geometry.

## Prefabs

- [Nested prefabs](features/nested_prefabs.md) — Edit linked scenes and unpack local groups.
- [`override`](features/override.md) — Change one child without editing siblings.
- [`list_overrides`](features/list_overrides.md) — Read inherited values, local values and source conflicts without rendering.
- [`apply_override`](features/apply_override.md) — Choose the source that should inherit an instance change.
- [`revert_override`](features/revert_override.md) — Drop an override and inherit the current source value.
- [`unpack`](features/unpack.md) — Own one editable group while retaining nested links.
- [`unpack_all`](features/unpack_all.md) — Make all nested scene links local under a selected placement.
- [`edit_group`](features/edit_group.md) — Use existing v1 patch operations in the local coordinate frame.
- [`make_unique`](features/make_unique.md) — Fork one source and keep the remaining child links.
- [`create_variant`](features/create_variant.md) — Give an edited placement a reusable source that inherits the base scene.

## Sessions and revisions

- [`stdio`](features/stdio.md) — Reuse a loaded scene for multiple JSON-RPC requests.
- [`load`](features/load.md) — Select a scene or a mesh and retain its revision.
- [`query`](features/query.md) — Read a subset without exporting the full scene.
- [`status`](features/status.md) — Read live state before retrying a revisioned change.
- [`cancel`](features/cancel.md) — Target a request by its in-flight ID.
- [`close`](features/close.md) — Release a caller-owned process when work is complete.

## Selection and topology

- [`indexed_mesh`](features/indexed_mesh.md) — Keep position and topology indexes warm across local changes.
- [`subdivide_selected`](features/subdivide_selected.md) — Add local resolution while retaining the surrounding shape.
- [`smooth_subdivision`](features/smooth_subdivision.md) — Relax a selected patch while fixing its perimeter.
- [`grow_faces`](features/grow_faces.md) — Extend a seed across shared edges.
- [`bridge_loops`](features/bridge_loops.md) — Join two open boundaries on a single mesh.
- [`bisect`](features/bisect.md) — Keep one side of a planar cut and close the section.
- [`loop_cut`](features/loop_cut.md) — Insert a ring at a fraction of a selected edge.
- [`cleanup`](features/cleanup.md) — Weld compatible boundaries and simplify safe flat regions.

## Shape and placement

- [`loft_preserve_samples`](features/loft_preserve_samples.md) — Retain authored ring samples when adjacent sections differ.
- [`curve_deform`](features/curve_deform.md) — Fit a segmented part to an open path.
- [`project_vertices`](features/project_vertices.md) — Move selected vertices along a direction to a named surface.
- [`bend`](features/bend.md) — Turn a segmented axis toward a second axis.
- [`taper`](features/taper.md) — Scale the transverse dimensions along an axis.
- [`twist`](features/twist.md) — Rotate successive cross sections about a local axis.
- [`sample_path`](features/sample_path.md) — Place instances at equal distances or a fixed count.
- [`scatter_surface`](features/scatter_surface.md) — Sample loaded faces with separation and a repeatable seed.
- [`legacy_snapshot`](features/legacy_snapshot.md) — Recover a static copy of a saved UV or PBR recipe and inspect [legacy repeat checks](features/check_instance_phase.md).
- [`height_stamp`](features/height_stamp.md) — Stamp a grayscale PNG on existing selected vertices.
- [`soft_move`](features/soft_move.md) — Move a neighborhood with distance falloff.
- [`geodesic`](features/geodesic.md) — Limit a proportional move by the shortest path along mesh edges.
- [`transfer_surface`](features/transfer_surface.md) — Copy nearby normals and material slots while retaining positions.

## Modeling recipes

- [`python`](features/python.md) — Keep one CLI session and its matching Python module together.
- [`subdivide`](features/subdivide.md) — Increase resolution across a complete surface.
- [`fair`](features/fair.md) — Smooth positions with a controlled change in shape.
- [`smooth_shading`](features/smooth_shading.md) — Share shading across appropriate angles without moving vertices.
- [`edge_finish`](features/edge_finish.md) — Bevel an edge and control highlight width.
- [`sweep`](features/sweep.md) — Make a rail from a section and a path.
- [`lathe`](features/lathe.md) — Create a turned part around an axis.
- [`poly_build`](features/poly_build.md) — Mix authored polygon data with generated parts.
- [`instances`](features/instances.md) — Place one source at multiple transforms.
- [`relations`](features/relations.md) — Apply path placement or test containment and clearance.
