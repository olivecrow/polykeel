use crate::agent::schema::{Spec, count, object, text};
use serde_json::{Value, json};

fn projection() -> Value {
    object(
        json!({"projected":count(),"kept_on_miss":count()}),
        &["projected", "kept_on_miss"],
    )
}

fn edits() -> Value {
    let cut = object(
        json!({
            "kind":{"const":"loop_cut"},"part":text(),"modifier":text(),
            "closed":{"type":"boolean"},"split_faces":count(),"added_vertices":count()
        }),
        &[
            "kind",
            "part",
            "modifier",
            "closed",
            "split_faces",
            "added_vertices",
        ],
    );
    let cleanup = object(
        json!({
            "kind":{"const":"cleanup"},"part":text(),"modifier":text(),
            "welded_vertices":count(),"dissolved_edges":count(),"removed_faces":count(),"removed_unused":count()
        }),
        &[
            "kind",
            "part",
            "modifier",
            "welded_vertices",
            "dissolved_edges",
            "removed_faces",
            "removed_unused",
        ],
    );
    let transfer = object(
        json!({
            "kind":{"const":"transfer_surface"},"part":text(),"modifier":text(),"corners":count(),
            "faces":count(),"max_hit_distance":{"type":"number","minimum":0,"description":"Metres"}
        }),
        &[
            "kind",
            "part",
            "modifier",
            "corners",
            "faces",
            "max_hit_distance",
        ],
    );
    json!({"type":"array","items":{"oneOf":[cut,cleanup,transfer]},"maxItems":8})
}

fn strings() -> Value {
    json!({"type":"array","items":text()})
}

pub fn describe(doc: &mut Value) {
    doc["features"] = json!([
        "file_jobs",
        "stdin",
        "patch_preview",
        "uv_handoff",
        "bake_handoff",
        "stdio",
        "indexed_mesh",
        "subdivide_selected",
        "curve_deform",
        "project_vertices",
        "grow_faces",
        "bridge_loops",
        "bisect",
        "check_instance_phase",
        "transfer_surface",
        "cleanup",
        "loop_cut",
        "bend",
        "taper",
        "twist",
        "check_glb"
    ]);
    doc["session"] = json!({"protocol_versions":[1],"only":["load","query","status","cancel","close","sample_path","scatter_surface"]});
    doc["modeling"] = json!({"index":"docs/operations.md","python":"sdk/python/polykeel.py"});
    doc["formats"] = json!(["scene_v1", "patch_v1", "glb", "obj", "png"]);
}
/// Make a missing input actionable, e.g. params.budgets needs inputs.glb.
fn requires_input(role: &str, params: &Value, with_output: bool) -> Value {
    let fields = params["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(|key| json!({"required":[key]}))
        .collect::<Vec<_>>();
    let mut triggers = vec![json!({"properties":{"params":{"anyOf":fields}}})];
    if with_output {
        triggers.push(json!({"required":["output_dir"]}));
    }
    json!({"if":{"anyOf":triggers},"then":{"properties":{"inputs":{"required":[role]}}}})
}

pub fn spec(op: &str) -> Spec {
    let mut inputs = object(
        json!({"scene":{"type":"string","minLength":1,"description":"PolyKeel v1 scene JSON"}}),
        &["scene"],
    );
    let mut writes: &'static [&'static str] = &[];
    let mut conditions = Vec::new();
    let boolean = json!({"type":"boolean"});
    let names = json!({"type":"array","minItems":1,"items":text()});
    let (params, result) = match op {
        "build" => (
            object(json!({}), &[]),
            object(
                json!({"revision":count(),"parts":count(),"vertices":count(),"triangles":count(),"projection":projection(),"edits":edits(),"edits_total":count()}),
                &["revision", "parts", "vertices", "triangles"],
            ),
        ),
        "check" => {
            let scene_options = object(
                json!({"checks":names,"scope":{"enum":["all","affected"],"default":"all","description":"A new file session evaluates the full scene."},
                "reject_on":{"type":"array","minItems":1,"items":{"enum":["fatal","error","warning","info"]},"default":["fatal","error"],"description":"Additional rejection levels cannot silence errors."}}),
                &[],
            );
            let mut budgets = object(
                json!({
                    "part_triangles":count(), "unique_triangles":count(), "placed_triangles":count(),
                    "stored_triangles":count(), "stored_vertices":count(), "placed_vertices":count(),
                    "geometry_bytes":count(), "file_bytes":count()
                }),
                &[],
            );
            budgets["description"] = json!(
                "Optional inclusive integer limits. part_triangles applies to each placement. Unique counts reference mesh indices, placed counts expand instances and stored counts use physical byte ranges."
            );
            for rule in budgets["properties"].as_object_mut().unwrap().values_mut() {
                rule["maximum"] = json!(u64::MAX);
            }
            let file_options = object(
                json!({
                    "budgets":budgets, "require_uv":{"type":"array","items":text(),"default":[],"description":"Named UV streams required on every placement. Preview projections supply none."},
                    "allow_open":{"type":"array","items":text(),"default":[],"description":"Exact exported part IDs allowed boundary edges. Closed by default."}
                }),
                &[],
            );
            inputs["properties"]["glb"] = json!({"type":"string","minLength":1,
                "description":"Final flat indexed PolyKeel GLB. Add scene to run declared checks and compare part IDs and triangle counts."});
            inputs["required"] = json!([]);
            inputs["anyOf"] = json!([{"required":["scene"]},{"required":["glb"]}]);
            let mut params = scene_options.clone();
            params["properties"]
                .as_object_mut()
                .unwrap()
                .extend(file_options["properties"].as_object().unwrap().clone());
            conditions.push(requires_input("glb", &file_options, true));
            conditions.push(requires_input("scene", &scene_options, false));
            writes =
                &["optional audit.json and keel_result.json when output_dir and glb are supplied"];
            let cost = object(
                json!({
                    "placements":count(),"unique_meshes":count(),"stored_meshes":count(),"scene_vertices":count(),
                    "unique_triangles":count(),"placed_triangles":count(),"stored_triangles":count(),
                    "placed_vertices":count(),"stored_vertices":count(),"geometry_bytes":count(),"file_bytes":count()
                }),
                &[
                    "placements",
                    "unique_meshes",
                    "stored_meshes",
                    "unique_triangles",
                    "placed_triangles",
                    "stored_triangles",
                    "placed_vertices",
                    "stored_vertices",
                    "geometry_bytes",
                    "file_bytes",
                ],
            );
            let part = object(
                json!({"id":text(),"mesh":count(),"triangles":count(),
                "split_vertices":count(),"boundary_edges":count()}),
                &[
                    "id",
                    "mesh",
                    "triangles",
                    "split_vertices",
                    "boundary_edges",
                ],
            );
            let mesh = object(
                json!({"mesh":count(),"triangles":count(),"split_vertices":count(),
                "placements":count(),"placed_triangles":count(),"example_part":{"type":["string","null"]}}),
                &[
                    "mesh",
                    "triangles",
                    "split_vertices",
                    "placements",
                    "placed_triangles",
                    "example_part",
                ],
            );
            let mut result = object(
                json!({"revision":count(),"checks_run":strings(),"checks_total":count(),"effective_scope":{"const":"all"},
                    "cost":cost, "file_checks":strings(), "skipped_checks":{"type":"object","additionalProperties":text()},
                    "largest_parts":{"type":"array","maxItems":5,"items":part},
                    "largest_meshes":{"type":"array","maxItems":5,"items":mesh}}),
                &["checks_run"],
            );
            result["anyOf"] = json!([{"required":["revision"]},{"required":["cost","file_checks","skipped_checks","largest_parts","largest_meshes"]}]);
            (params, result)
        }
        "patch" => {
            inputs = object(
                json!({"scene":text(),"patch":{"type":"string","minLength":1,"description":"Scene patch v1 or compact patch JSON"}}),
                &["scene", "patch"],
            );
            writes = &["scene.json", "optional captures", "keel_result.json"];
            (
                object(
                    json!({"scene_sha256":{"type":"string","minLength":64,"maxLength":64,"pattern":"^[0-9A-Fa-f]{64}$","description":"Guard the input scene bytes with their SHA-256 hex digest."}}),
                    &[],
                ),
                object(
                    json!({"revision":count(),"applied":boolean,"would_apply":boolean,"changed_parts":strings(),"changed_total":count(),"scene_sha256":text(),"would_read":strings(),"would_write":strings(),"projection":projection(),"edits":edits(),"edits_total":count()}),
                    &["revision", "applied", "changed_parts"],
                ),
            )
        }
        "inspect" => {
            writes = &["PNG", "keel_result.json"];
            (
                object(
                    json!({"target":{"oneOf":[text(),names],"description":"Part ID or list of part IDs"},
               "direction":{"enum":["front","back","right","left","top","bottom","iso_fr","iso_fl","iso_br","iso_bl"],"default":"iso_fr"},
               "preset":{"enum":["quick384","vision512","detail768","review1024","showcase1080","sheet4"],"default":"quick384"},
               "mode":{"enum":["clay","material_preview","wireframe","control_cage","face_normal","hard_edge","crease_mask","part_id","error_overlay","depth","x_ray"],"default":"clay"}}),
                    &["target"],
                ),
                object(
                    json!({"target":{"oneOf":[text(),names]},"width_px":count(),"height_px":count(),"images":count()}),
                    &["target", "width_px", "height_px", "images"],
                ),
            )
        }
        "compile" => {
            writes = &[
                "geometry",
                "build manifest",
                "optional handoffs",
                "keel_result.json",
            ];
            let pair = object(
                json!({"part":text(),"pair_id":text(),"cage_offset":{"type":"number","exclusiveMinimum":0,"description":"Cage offset in metres"}}),
                &["part", "pair_id"],
            );
            (
                object(
                    json!({"format":{"enum":["glb","obj"],"default":"glb"},"preset":{"enum":["gltf","unity","unreal","godot"],"default":"gltf"},
              "base_name":{"type":"string","default":"","description":"File stem. Empty uses the scene name."},
              "pivot":{"enum":["preserve","origin","bottom_center","bounds_center"],"default":"preserve"},
              "embed_textures":{"type":"boolean","default":true},
              "uv_handoff":strings(),"bake_handoff":{"type":"array","items":pair}}),
                    &[],
                ),
                object(
                    json!({"revision":count(),"loss_count":count(),"uv_manifests":strings(),"uv_count":count(),"bake_manifest":text()}),
                    &["revision", "loss_count"],
                ),
            )
        }
        _ => unreachable!(),
    };
    Spec {
        inputs,
        params,
        result,
        writes,
        preview: op == "patch",
        output_required: matches!(op, "inspect" | "compile"),
        conditions,
    }
}
