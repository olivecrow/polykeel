# Render an inspection

Capture a scene selection without opening a viewer.

Copy the lamp job beside its source. Set `params` to `{"target":"shade","direction":"iso_fr"}` and add a new `output_dir`. Run `polykeel inspect --request examples/desk-lamp/view.json --json`. Inspect the returned PNG paths and camera. A compatible adapter is required. Check the [platform notes](../../README.md#platform-targets).

[All features](../usage.md) · [Preview an external mesh](inspect_asset.md) · [Check geometry](check.md)
