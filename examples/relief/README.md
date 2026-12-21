# Stamp a plate

Use a build advertising [height_stamp](../../docs/features/height_stamp.md). The input is a 32 by 32 quad grid in XY. A fixed asymmetric 3 by 3 grayscale PNG is embedded in the [patch](stamp.json). The file uses 16-bit linear samples. Run from the package root with a fresh output path.

```sh
polykeel patch --request examples/relief/stamp.json --json
polykeel capture examples/relief/stamped/scene.json plate iso_fr --style simple_lit --isolate --out-dir views
```

Check for an elevated area toward the upper right and unchanged outer corners. The original 1089 positions keep their indices. Only selected points within the footprint move. No UV or texture stream is needed. For your own image pass the PNG path to the SDK. For raw JSON replace png_hex with the file's hex bytes.

[All features](../../docs/usage.md) · [Inspect a selection](../../docs/features/inspect.md) · [Move with falloff](../../docs/features/soft_move.md)
