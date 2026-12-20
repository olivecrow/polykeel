# Preview an edit

Find blocked changes before publishing a new scene.

Save the [wall preview request](../agent-use.md#compact-json-jobs) at the package root. Run `polykeel patch --request preview.json --json` with `dry_run:true`. Require `would_apply:true`, inspect reads and writes and keep the source digest. A preview lists requested captures without rendering them.

[All features](../usage.md) · [Apply a guarded edit](patch.md) · [Render an inspection](inspect.md)
