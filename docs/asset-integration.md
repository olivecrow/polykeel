# Asset review integration changes

These contracts apply to a development build advertising `check_asset`, `inspect_asset` and `loft_preserve_samples`. Discover them from the installed binary. No release tag is implied.

| Area | Consumer action |
| --- | --- |
| Installation | Refresh the executable and `sdk/python/polykeel.py` together. Restart owned sessions. Check `tool`, `version`, `sdk_revision` and interface or protocol version. The SDK raises `CompatibilityError` with the resolved executable on negotiation failure. |
| Discovery | `describe --json` exposes supported features and the asset guide. Request a single operation schema if needed. The SDK checks identity on each one-shot response and during the existing stdio handshake. No additional child process is required. |
| File jobs | Keep interface v1. Send exactly one `inputs.asset` to `check` or `inspect` and read `params.review` or `params.preview` respectively. For strict flat export validation keep `inputs.glb` and its original options. |
| Stdio | Keep protocol v1. Send `load` with `asset` and use the returned revision for `check` or `inspect`. Use `query` with `kind:"asset_faces"` and `faces:[0]`. The asset occupies the active session until replaced or closed. A failed load preserves the prior input. |
| Data | Right-handed coordinates in metres. Source triangle IDs are zero-based in input traversal order. Persist the input file digest alongside inspection data. Session `input_hash` for asset loads covers positions and topology only. Reload after changing any source attribute or metadata. |
| Results | Check `passed` even after a completed job. Keep `review.json` when needed. Follow `result.captures` for the camera manifest and all relative PNG paths. Preserve warnings with captures. |
| Modeling | Loft nodes accept optional `preserve_samples`. Omit it for prior resampling and older binaries. `adaptive_curve`, `pixel_tolerance` and `Geo.relief` are Python helpers producing ordinary scene data. |

A matching executable and SDK are sufficient. See [asset review](asset-review.md) for input limits and examples.
