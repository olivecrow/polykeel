# Load a session input

Select a scene or a mesh and retain its revision.

After negotiation use `pk.load_path(path)` with an absolute scene path in a Python session. For review use `pk.load_asset("model.obj")` and check the reported groups. Reload after external edits. Keep the revision for guarded changes.

For a first preview, send `load` with `{"asset":"model.obj","preview":{"views":["front","back"]},"out_dir":"views"}`. Check the negotiated `load_preview` capability. The result includes `captures` plus the normal load fields. To replace an existing subject, include `replace:true` and the current `base_revision`. This operation requires a new output directory and a GPU. For CPU-only review, omit both `preview` and `out_dir`.

[All features](../usage.md) · [Start a local session](stdio.md) · [Inspect selected elements](query.md) · [Edit an indexed mesh](indexed_mesh.md)
