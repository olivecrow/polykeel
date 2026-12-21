# Preview an external mesh

Compare cameras and shading modes for a saved model.

Run `polykeel inspect --request examples/asset-review/inspect.json --json`. Use `params.preview` to choose views and modes. Open the capture manifest and compare the same group at the same camera in both modes. Resolve missing material warnings before judging the finish. See [the fixture](../asset-review.md).

For a first capture, use `pk.inspect_asset("views", source="model.obj", views=["front","back"])` on a build advertising `session.load_preview`. The GPU starts while the file loads. A successful call retains the new subject for checks and further views. If loading or rendering fails, the existing subject and revision survive. Omit `source` for subsequent shots.

Send several views in one request. In a warm session, repeated map-free views can reuse PNGs. Every request writes its own files. Check `reused_images` in the session reply. Loading a new subject discards old images. Changes to lighting, size, focus, mode or camera require a matching entry. Comparisons, reference overlays and material requests bypass reuse.

```python
pk.load_asset("model.obj")
for folder in ("first", "repeat"):
    out = pk.inspect_asset(folder, views=["front", "iso_fr"])
    print(out.get("reused_images", 0))
```

Expect 0 then 2 for these default views on a build advertising `session.inspect_reuse`. The per-subject cache holds at most 32 images and 32 MiB of compressed pixels. PNG encoding overlaps rendering for independent views, with at most four outstanding frames and 48 MiB of queued pixels. Oversized individual frames run alone.

[Isolate external triangles and markers](asset_isolation.md) · [All features](../usage.md) · [Review an external mesh](check_asset.md) · [Render an inspection](inspect.md)
