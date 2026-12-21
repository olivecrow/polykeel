# Review local changes

Use a development build reporting `geodesic`, `smooth_subdivision`, `look_at`, `asset_isolation`, `penetration` and `lod_deviation`. Run from this directory with fresh output folders.

```sh
polykeel patch --request move.json --json
polykeel patch --request smooth.json --json
polykeel check --request check.json --json
polykeel inspect --request inspect.json --json
polykeel inspect --request isolate.json --json
```

On the folded sheet, vertex 0 moves by 0.1 m along Y. Vertex 10 stays fixed despite a straight-line separation of 0.1 m. The second patch relaxes the selected box faces. Check the originals remain unchanged.

The check passes at 0.05 m penetration tolerance and 0.5 silhouette delta. In a copy, lower either threshold to trigger exit 3. Front coverage is identical. The side loses half the silhouette. The scene camera aims at [0.3, 0.4, 0.5]. The external manifest lists the triangles actually drawn for each view and mode.

[Feature index](../../docs/usage.md) · [Editing](../../docs/local-edit.md) · [Inspection](../../docs/features/inspect.md)
