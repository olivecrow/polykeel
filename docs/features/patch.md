# Apply a guarded edit

Write an edited scene after a successful preview.

Use `inputs.scene` and `inputs.patch` from the [wall repair](../agent-use.md#compact-json-jobs). Copy the preview's `result.scene_sha256` to `params.scene_sha256`, disable `dry_run` and set a fresh `output_dir`. Run `polykeel patch --request edit.json --json` and check the new scene. Rebuild the preview if the source changed.

[Keep scene metadata](metadata.md) · [All features](../usage.md) · [Preview an edit](patch_preview.md) · [Check geometry](check.md)
