# Recover an older scene

Read a saved v1 scene with legacy UV recipes or PBR factors and export a static copy.

Keep the original scene, linked scenes, textures and attachments together. Save this request next to old.json and use a fresh directory.

```json
{"interface_version":1,"request_id":"archive","inputs":{"scene":"old.json"},"params":{"format":"glb","legacy_snapshot":true},"output_dir":"recovered"}
```

Run `polykeel compile --request archive.json --json`. Check loss_count, slot indices, split normals, UV channel order and corner samples in the GLB. With the SDK use `pk.load_legacy_path("old.json")` then `pk.compile("recovered")`. The compatibility session rejects geometry patches. Existing seam marks, projection, transform and surface-transfer recipes run only for this saved input. Old projection phase checks still protect placed copies. Missing resources or incompatible repeats require the original inputs.

A GLB freezes the evaluated surface. Importing that GLB preserves named corner channels, normals, slot names and existing base color, metallic, roughness and emission factors unless overridden. Keep the GLB and its images for texture bindings and extensions outside the geometry importer. New bridges and cut caps inherit boundary values. A new decal supplies geometry without a UV channel. Keep the source for history, constraints, variants and links. For new edits import the static mesh or attach externally authored UVs to matching geometry. Replace TileMapping with slot assignment and a separate UV workflow. Use inspection tints for new slots. No UV editor is required for geometry work.

[All features](../usage.md) · [Exchange](../exchange.md) · [Check a GLB](check_glb.md)
