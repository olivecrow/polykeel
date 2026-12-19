use crate::agent::schema::{Spec, count, object, text};
use serde_json::{Value, json};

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
        "stdio"
    ]);
    doc["session"] =
        json!({"protocol_versions":[1],"only":["load","query","status","cancel","close"]});
    doc["formats"] = json!(["scene_v1", "patch_v1", "glb", "obj", "png"]);
}
pub fn spec(op: &str) -> Spec {
    let mut inputs = object(
        json!({"scene":{"type":"string","minLength":1,"description":"PolyKeel v1 scene JSON"}}),
        &["scene"],
    );
    let mut writes: &'static [&'static str] = &[];
    let boolean = json!({"type":"boolean"});
    let names = json!({"type":"array","minItems":1,"items":text()});
    let (params, result) = match op {
        "build" => (
            object(json!({}), &[]),
            object(
                json!({"revision":count(),"parts":count(),"vertices":count(),"triangles":count()}),
                &["revision", "parts", "vertices", "triangles"],
            ),
        ),
        "check" => (
            object(
                json!({"checks":names,"scope":{"enum":["all","affected"],"default":"all","description":"A new file session evaluates the full scene."},
                "reject_on":{"type":"array","minItems":1,"items":{"enum":["fatal","error","warning","info"]},"default":["fatal","error"],"description":"Additional rejection levels cannot silence errors."}}),
                &[],
            ),
            object(
                json!({"revision":count(),"checks_run":strings(),"checks_total":count(),"effective_scope":{"const":"all"}}),
                &["revision", "checks_run"],
            ),
        ),
        "patch" => {
            inputs = object(
                json!({"scene":text(),"patch":{"type":"string","minLength":1,"description":"Scene patch v1 or compact patch JSON"}}),
                &["scene", "patch"],
            );
            writes = &["scene.json", "optional captures", "keel_result.json"];
            (
                object(
                    json!({"scene_sha256":{"type":"string","minLength":64,"maxLength":64,"description":"Guard the input scene bytes with their SHA-256 hex digest."}}),
                    &[],
                ),
                object(
                    json!({"revision":count(),"applied":boolean,"would_apply":boolean,"changed_parts":strings(),"changed_total":count(),"scene_sha256":text(),"would_read":strings(),"would_write":strings()}),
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
    }
}
