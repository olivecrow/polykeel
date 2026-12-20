# Nested prefabs

Reuse a scene by reference. Edit one placement or promote selected changes to a shared source.

Use a development binary advertising `nested_prefabs`. The authoring format is Scene v1. GLB and OBJ export evaluated placements. Keep the scene files for editing. No service or engine is required. References, variants, overrides and groups apply to static model parts only. Keep gameplay components, scripts, animation and engine serialization in the consuming application.

## One terminal job

Run `polykeel patch --request examples/nested-prefabs/lift.json --json` from the package root. The example has two bays that share a post and one separate copy of the same post. Placement paths use IDs separated by `/`. Use `pk.query()["parts"]` to find paths.

```json
{"interface_version":1,"request_id":"lift","inputs":{"scene":"examples/nested-prefabs/scene.json"},"params":{"ops":[{"op":"override","target":"east/post/shaft","field":"translation","value":[0,1,0]}]},"dry_run":true}
```

Send the JSON above to `polykeel patch --request - --json` from the root. Expect `would_apply:true` and one affected placement. To save, copy `result.scene_sha256` into `params.scene_sha256`, set `dry_run:false`, and add a fresh `output_dir`. Paths in a request file start at its folder. Supply either inline `params.ops` or a separate v1 `inputs.patch`. Inline operations share a single atomic patch.

Read differences without building geometry. Send this job to `polykeel build --request - --json` after saving to `edited`.

```json
{"interface_version":1,"request_id":"diff","inputs":{"scene":"edited/scene.json"},"params":{"list_overrides":{"target":"east","limit":8}}}
```

## Choose the scope

| Task | Patch op or query | Arguments |
| --- | --- | --- |
| [Change a field](override.md) | `override` | `target`, `field`, `value` |
| [Inspect differences](list_overrides.md) | `build` with `params.list_overrides` | Optional `target`, `offset`, `limit` |
| [Promote to a source](apply_override.md) | `apply_override` | `target`, `to`, optional `field` and `source_hash` |
| [Inherit again](revert_override.md) | `revert_override` | `target`, optional `field` |
| [Detach one level](unpack.md) | `unpack` | `target` |
| [Detach recursively](unpack_all.md) | `unpack_all` | `target` |
| [Edit an owned group](edit_group.md) | `edit_group` | `target`, nonempty local `ops` |
| [Fork a copy](make_unique.md) | `make_unique` | `target`, new resource `name` |
| [Derive a variant](create_variant.md) | `create_variant` | `target`, new resource `name` |

A reference places a whole scene. Give it a resource with `kind:"scene"` and a relative URI. Use `Scene.instance` for one extra placement of a single part. Use `set_reference` to insert or replace an entire root declaration. Retain any settings and overrides you want to keep. Removing a reference deletes that placement.

Overrides are relative to the linked scene. Values use local coordinates, metres and XYZW rotations. Use `translation`, `rotation_xyzw`, `scale` or `tags` on a child placement. Parts and their instances accept a source material ID. Parts also accept `geometry`, `modifiers`, `material_overrides`, `uv_attachments`, `detail_tier`, `variant`, `node.<parameter>` and `modifier.<id>.<parameter>`. Use existing typed parameters and valid source IDs. A child reference can select `active_layers`, `detail_tier` or `variant`. Variant selection is scoped to the referenced scene. Set the nested reference explicitly to change a deeper selection.

For visual review on a build with `prefabs.capture_paths`, pass the evaluated part paths returned by `pk.query()` directly to `pk.capture("east/post/shaft", "front", isolate=True)` or `pk.inspect(target=["east/post/shaft", "west/post/shaft"], views=["front", "iso_fr"])`. The path selects the entire placed part. Existing snapshot element syntax is unchanged.

The outermost override wins. Listing reads locally owned differences. Enter a linked file separately to inspect its own overrides. Apply and Revert accept a single target or a subtree. With a field filter they operate on matching fields only. To modify a nested link structurally, unpack its containing placement first. An unpacked group stores its editable recipe under `local`, without an external scene resource. Its ID and local frame stay intact.

## One session

Put `sdk/python` on `PYTHONPATH`. Use `pk.prefab_edit()` to queue these actions alongside ordinary edits. The SDK can also send any v1 op with `pk.patch`.

```python
from polykeel import PolykeelSession

with PolykeelSession() as pk:
    pk.load_path("examples/nested-prefabs/scene.json")
    bay = "east/post/shaft"
    edit = pk.prefab_edit().override(bay, translation=[0,1,0], material="copper")
    assert edit.commit(dry_run=True)["would_apply"]
    assert edit.commit()["applied"]
    print(pk.list_overrides(bay))
    pk.revert_override(bay, "material")
    pk.save_scene("revision-1")
```

One-shot preview returns `result.prefab`. Session preview returns `extensions.prefab`. For Apply, check the destination, the total source placements (including inactive or masked ones), up to eight examples and the destination hash. Pass that `source_hash` to guard the actual Apply. `invalidated_parts` identifies evaluated changes. Compact replies show at most eight events and eight changed paths. Check `prefab_total` and `invalidated_total` for overflow. Use a full session patch with `response_mode:"full"` for every path. A root scene digest alone cannot guard external sources. Fix conflicts by reviewing the new source, then reverting or explicitly authoring the field again. Call `build()` to pick up unpinned external changes in a live session.

Apply edits the shared source within the current graph. Saving writes one new revision with `scene.json`, edited sources and any ancestors needed to link them. Other files remain linked at their original locations. Use that new root for further work. Existing input files and unrelated scenes on disk are untouched. Use a fresh directory. Multi-file jobs require the job interface or `save_scene`. A native single-file `patch --out` cannot carry those sources.

[All features](../usage.md) · [Instances](instances.md) · [Patch](patch.md) · [Example](../../examples/nested-prefabs/README.md)
