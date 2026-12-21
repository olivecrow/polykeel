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
        "check_glb"
    ]);
    doc["features"].as_array_mut().unwrap().extend(
        polykeel_engine::MODELING_FEATURES
            .iter()
            .map(|name| json!(name)),
    );
    doc["session"] = json!({"protocol_versions":[1],"sequential":"serve --stdio --sequential","inspect_reuse":"reused_images","load_preview":["asset","preview","out_dir"],"only":["load","query","status","cancel","close","sample_path","scatter_surface"]});
    doc["inspection"] = json!({"targets":["vertex","edge","face","mesh"],"styles":["simple_lit","wireframe","lit_wire","textured_lit","textured_wire"],"indexed":true,"isolate":true,"look_at":"[x,y,z]","cameras":"result.cameras","manifest":"captures.json"});
    doc["modeling"] = json!({"index":"docs/operations.md","python":"sdk/python/polykeel.py",
"height_stamp":{"kind":"mesh_edit","op":"height_stamp","image":"png_hex","max_bytes":8388608,"max_side":4096,"required":["target","center","direction","up","size","height","png_hex"],"optional":["falloff","midlevel"]},
"distance_metrics":["connected","euclidean","geodesic"],"geodesic":"bounded multi-source edge length","subdivide_selected":{"smooth":"faces only"},"indexed":["mesh_edit","soft_move","inspect"],"transfer_surface":["normals","materials"],"legacy_snapshot":"compile.params.legacy_snapshot"});
    doc["prefabs"] = json!({"capture_paths":true,"guide":"docs/features/nested_prefabs.md","list":"build params.list_overrides","edit":"patch params.ops","session_save":"compile format=scene","ops":["override","apply_override","revert_override","make_unique","create_variant","unpack","unpack_all","edit_group"]});
    doc["metadata"] = json!({"parameters":"stored scene values only, no expression evaluation","material_hints":"preserved annotations"});
    doc["scene_checks"] = json!({"penetration":{"tolerance":"positive values require closed convex parts","max_projections":50000000},"lod_deviation":{"silhouette":"binary XOR / union","size":[384,384],"requires":["max_silhouette_delta","cameras"]}});
    doc["formats"] = json!(["scene_v1", "patch_v1", "glb", "obj", "indexed", "png"]);
    doc["asset"] = json!({"input":"inputs.asset","check":"params.review","inspect":"params.preview","isolate":"preview.views[].isolate","focus":["part","group","face","vertex","edge"],"guide":"docs/asset-review.md"});
    doc["asset"]["visibility"] = json!({"input":"params.review.visibility",
        "presets":{"fast":[26,512],"standard":[98,1024],"precise":[386,2048]},
        "backends":["auto","gpu","cpu"],"max_points":128,"views_per_point":6,
        "face_flags":{"exterior":1,"point":2,"ray_candidate":4,"contained_unseen":8},
        "automatic":{"input":"params.review.visibility.precision","default":"standard",
            "voxel_divisions":32,"precision":["fast","standard","precise"],"max_positions":[8,28,48],
            "guide":"docs/features/automatic_visibility.md"},
        "sampling":{"projection":["orthographic","perspective","both"],"fov_degrees":60,
            "tiles":{"divisions":4,"edges":true,"refine":0,"max_divisions":12,"resolution":"min(2*resolution,2048)","precise_includes_standard":true},
            "auto_points":{"divisions":32,"limit":28,"max_divisions":128,"connectivity":6},
            "max_orbit_views":128,"face_sources":{"orthographic":1,"manual":2,"perspective":4,"tiles":8,
                "orbits":16,"auto_points":32,"refine":64,"detail_rays":128},
            "guide":"docs/features/visibility_sampling.md"}});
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
        triggers.push(
            json!({"required":["output_dir"],"properties":{"inputs":{"required":["scene"]}}}),
        );
    }
    json!({"if":{"anyOf":triggers},"then":{"properties":{"inputs":{"required":[role]}}}})
}

fn source_input() -> Value {
    let vertex =
        |n: usize, item: Value| json!({"type":"array","minItems":n,"maxItems":n,"items":item});
    let rows = |item: Value| json!({"type":"array","minItems":1,"items":item});
    let xyz = vertex(3, json!({"type":"number"}));
    let uv = rows(vertex(2, json!({"type":"number"})));
    let triangles = rows(vertex(3, count()));
    let surface = object(
        json!({
            "first":count(),"triangles":{"type":"integer","minimum":1},"part":text(),"group":text(),
            "material":text(),"material_index":count(),"pivot":xyz
        }),
        &["first", "triangles"],
    );
    let mut indexed = object(
        json!({
            "part":text(),"pivot":xyz,"positions":rows(xyz.clone()),"triangles":triangles,"indices":triangles,
            "uvs":uv,"corner_uvs":uv,"normals":rows(xyz.clone()),"corner_normals":rows(xyz),
            "surfaces":{"type":"array","items":surface},"join_seams":{"type":"boolean","default":false}
        }),
        &["positions"],
    );
    indexed["oneOf"] = json!([{"required":["triangles"]},{"required":["indices"]}]);
    json!({"description":"Read-only OBJ, static GLB or indexed JSON file in metres. Small triangle arrays may be supplied inline.",
        "oneOf":[text(),indexed]})
}

fn positions() -> Value {
    json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}})
}

fn visibility_options() -> Value {
    let positive = json!({"type":"number","exclusiveMinimum":0});
    let mut tiles = object(
        json!({
            "divisions":{"type":"integer","minimum":1,"maximum":12,"default":4},
            "size_m":positive,"offset_m":positive,"edges":{"type":"boolean","default":true},
            "resolution":{"type":"integer","minimum":32,"maximum":2048,"description":"Tile and refinement side. Defaults to min(2*resolution,2048)."},
            "refine":{"type":"integer","minimum":0,"maximum":48,"default":0}
        }),
        &[],
    );
    tiles["not"] = json!({"required":["divisions","size_m"]});
    let mut probes = object(
        json!({
            "seeds":{"type":"array","minItems":1,"maxItems":128,"items":positions()},
            "divisions":{"type":"integer","minimum":8,"maximum":128,"default":32},
            "voxel_m":positive,"spacing_m":positive,
            "limit":{"type":"integer","minimum":1,"maximum":128,"default":28}
        }),
        &["seeds"],
    );
    probes["not"] = json!({"required":["divisions","voxel_m"]});
    probes["description"] = json!(
        "Seed cells must be empty and in bounds. Seeds <= limit. Limit plus manual points <= 128."
    );
    let orbit = object(
        json!({
            "target":positions(),"distance_m":positive,
            "angles":{"type":"array","minItems":1,"maxItems":128,
                "items":{"type":"array","minItems":2,"maxItems":2,
                "prefixItems":[{"type":"number","minimum":-360,"maximum":360},{"type":"number","minimum":-90,"maximum":90}]}}
        }),
        &["target", "distance_m", "angles"],
    );
    let mut v = object(
        json!({
            "precision":{"enum":["fast","standard","precise"],"description":"Automatic placement and visibility in one request. Use alone in visibility."},
            "preset":{"enum":["fast","standard","precise"],"default":"standard"},
            "backend":{"enum":["auto","gpu","cpu"],"default":"auto"},
            "exterior":{"type":"boolean","default":true},
            "projection":{"enum":["orthographic","perspective","both"],"default":"orthographic"},
            "fov_degrees":{"type":"number","minimum":15,"maximum":120,"default":60},
            "tiles":tiles,"auto_points":probes,
            "orbits":{"type":"array","maxItems":128,"items":orbit,"description":"Up to 128 [yaw,pitch] angle pairs overall."},
            "detail_rays":{"type":"boolean","default":false},
            "two_sided":{"type":"boolean","default":false},
        "containment":{"type":"boolean","default":false,"description":"Mark unseen triangles strictly inside another small closed shell."},
            "points":{"type":"array","maxItems":128,"items":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}},"description":"World positions in asset metres. Six perspective views per point."},
            "resolution":{"type":"integer","minimum":32,"maximum":2048},
            "grid":{"type":"integer","minimum":1,"maximum":4,"description":"Exterior shell grid g, 24*g*g+2 views."}
        }),
        &[],
    );
    v["dependentSchemas"] = json!({"precision":{"maxProperties":1}});
    v["if"] = json!({"required":["exterior"],"properties":{"exterior":{"const":false}}});
    v["then"] = json!({"anyOf":[
        {"required":["points"],"properties":{"points":{"minItems":1}}},
        {"required":["orbits"],"properties":{"orbits":{"minItems":1}}},
        {"required":["auto_points"]}],
        "properties":{"projection":{"const":"orthographic"},"detail_rays":{"const":false}},
        "not":{"anyOf":[{"required":["grid"]},{"required":["tiles"]}]}});

    v
}
fn sampling_result() -> Value {
    let cameras = json!({"type":"array","items":positions(),"maxItems":128});
    let dims = json!({"type":"array","minItems":3,"maxItems":3,"items":count()});
    let group = object(
        json!({"views":count(),"seen":count(),"added":count()}),
        &["views", "seen", "added"],
    );
    let groups = [
        "orthographic",
        "manual",
        "perspective",
        "tiles",
        "orbits",
        "auto_points",
        "refine",
        "detail_rays",
    ];
    let table = object(
        Value::Object(
            groups
                .iter()
                .map(|&name| (name.to_owned(), group.clone()))
                .collect(),
        ),
        &groups,
    );
    let tiles = object(
        json!({"divisions":dims,"resolution":count(),"standard_views":count(),"cell_m":positions(),"offset_m":{"type":"number"},
        "face_views":count(),"edge_corner_views":count()}),
        &[
            "divisions",
            "cell_m",
            "standard_views",
            "resolution",
            "offset_m",
            "face_views",
            "edge_corner_views",
        ],
    );
    let probes = object(
        json!({"divisions":dims,"voxel_m":{"type":"number"},"spacing_m":{"type":"number"},
        "limit":count(),"occupied":count(),"reachable":count(),"touches_boundary":{"type":"boolean"},
        "capped":{"type":"boolean"},"points":cameras,"spaces":count(),"search_limited":{"type":"boolean"}}),
        &[
            "divisions",
            "voxel_m",
            "spacing_m",
            "limit",
            "occupied",
            "reachable",
            "touches_boundary",
            "capped",
            "points",
        ],
    );
    object(
        json!({"precision":{"enum":["fast","standard","precise"]},"projection":{"enum":["orthographic","perspective","both"]},"fov_degrees":{"type":"number"},
            "sphere_distance_m":{"type":"number"},"tiles":tiles,"auto_points":probes,"orbit_eyes":cameras,
            "groups":table,"rays_traced":count(),"face_sources":{"type":"array","items":{"type":"integer","minimum":0,"maximum":255}}
        }),
        &["projection", "fov_degrees", "groups"],
    )
}

fn visibility_result() -> Value {
    object(
        json!({
            "backend":{"enum":["gpu","cpu"]},"adapter":text(),"fallback":text(),"sampling":sampling_result(),
            "grid":count(),"resolution":count(),"two_sided":{"type":"boolean"},
            "exterior_views":count(),"point_views":count(),"triangles":count(),
            "exterior_seen":count(),"point_seen":count(),"seen":count(),"unseen":count(),
            "ray_candidates":count(),"contained_unseen":count(),"selection":{"enum":["unseen","intersection"]}
        }),
        &[
            "backend",
            "grid",
            "resolution",
            "two_sided",
            "exterior_views",
            "point_views",
            "triangles",
            "exterior_seen",
            "point_seen",
            "seen",
            "unseen",
            "selection",
        ],
    )
}
fn review_options() -> Value {
    let vec3 = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}});
    let bounds = object(json!({"min":vec3,"max":vec3}), &["min", "max"]);
    let pair = json!({"type":"array","minItems":2,"maxItems":2,"items":text()});
    let mut joint = object(
        json!({"parts":pair,"groups":pair,
        "components":{"type":"array","minItems":2,"maxItems":2,"items":count()},
        "kind":{"enum":["crossing","interior"],"default":"crossing"},
        "required":{"type":"boolean"},"bounds":bounds}),
        &[],
    );
    joint["anyOf"] =
        json!([{"required":["parts"]},{"required":["groups"]},{"required":["components"]}]);
    let expectation = json!({"anyOf":[{"type":"integer","minimum":1},{"type":"array","minItems":1,"items":strings()}]});
    object(
        json!({
            "expected_components":{"description":"Default 1 per part. Exact count or list of group sets for one part, or map keyed by part.",
                "anyOf":[expectation,{"type":"object","additionalProperties":expectation}]},
            "allowed_contacts":{"type":"array","items":joint},
            "require_uv":{"type":"boolean"},"require_normals":{"type":"boolean"},
            "hidden_candidates":{"type":"boolean","default":false,"description":"Ray test. With visibility, keep only unseen ray candidates."},
            "visibility":visibility_options(),
            "z_fighting_distance":{"type":"number","minimum":0,"default":0.00005}
        }),
        &[],
    )
}

fn preview_options() -> Value {
    let vec3 = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}});
    let size = json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":1,"maximum":8192}});
    let direction = json!({"enum":["front","back","right","left","top","bottom","iso_fr","iso_fl","iso_br","iso_bl"]});
    let mut focus = object(
        json!({"part":text(),"group":text(),"face":count(),"vertex":count(),
    "edge":{"type":"array","items":count(),"minItems":2,"maxItems":2,"uniqueItems":true}}),
        &[],
    );
    focus["anyOf"] = json!([{"required":["part"]},{"required":["group"]},{"required":["face"]},{"required":["vertex"]},{"required":["edge"]}]);
    focus["not"] = json!({"anyOf":[{"required":["face","vertex"]},{"required":["face","edge"]},{"required":["vertex","edge"]}]});
    let reference = object(
        json!({"path":text(),"blend":{"enum":["pair","alpha","outline","difference"]},
        "opacity":{"type":"number","minimum":0,"maximum":1}}),
        &["path", "blend"],
    );
    let distance = json!({"type":"number","exclusiveMinimum":0,"description":"Metres from target"});
    let fov = json!({"type":"number","exclusiveMinimum":0,"maximum":179.999999,"description":"Vertical degrees"});
    let mut view = object(
        json!({"name":text(),"direction":{"anyOf":[direction,vec3]},"target":vec3,
        "focus":focus,"isolate":{"type":"boolean","default":false},"context_rings":{"type":"integer","minimum":0,"maximum":32},"ray_origin":vec3,"size":size,"distance":distance,"fov_deg":fov,"reference":{"anyOf":[text(),reference]}}),
        &[],
    );
    view["allOf"] = json!([
        {"if":{"required":["isolate"],"properties":{"isolate":{"const":true}}},"then":{"required":["focus"]}},
        {"if":{"required":["context_rings"],"properties":{"context_rings":{"minimum":1}}},"then":{"required":["isolate"],"properties":{"isolate":{"const":true},"focus":{"anyOf":[{"required":["face"]},{"required":["vertex"]},{"required":["edge"]}]}}}},
        {"not":{"anyOf":[{"required":["focus","target"]},{"required":["focus","ray_origin"]},{"required":["target","ray_origin"]}]}}
    ]);
    let map = object(
        json!({"path":text(),"channel":{"enum":["r","g","b","a"]}}),
        &["path", "channel"],
    );
    let scalar = json!({"anyOf":[text(),map]});
    let material = object(
        json!({
            "base_color":{"anyOf":[text(),{"type":"array","minItems":3,"maxItems":4,
                "items":{"type":"number","minimum":0,"maximum":1}}]},
            "normal":text(),"invert_normal_y":{"type":"boolean"},
            "metallic":scalar,"roughness":scalar,"smoothness":scalar,"ao":{"anyOf":[text(),map]}
        }),
        &[],
    );
    let materials = json!({"type":"object","additionalProperties":material,
        "description":"By source name, #index or * for all. Choose roughness or smoothness."});
    let variant = object(json!({"asset":text(),"materials":materials}), &[]);
    object(
        json!({
            "views":{"type":"array","minItems":1,"items":{"anyOf":[direction,view]}},
            "modes":{"type":"array","minItems":1,"items":{"enum":["simple_lit","clay","wireframe","normal","face_normal","material"]}},
            "lights":{"type":"array","minItems":1,"items":vec3,"description":"Camera-space key directions"},
            "size":size,"target":vec3,"distance":distance,"fov_deg":fov,
            "measure_distance":{"type":"boolean"},"uv_origin":{"enum":["bottom_left","top_left"]},"materials":materials,
            "compare":{"type":"array","items":{"anyOf":[text(),variant]}}
        }),
        &[],
    )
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
        "build" => {
            let list = object(
                json!({"target":text(),"offset":count(),"limit":{"type":"integer","minimum":1,"maximum":64}}),
                &[],
            );
            let summary = object(
                json!({"revision":count(),"parts":count(),"vertices":count(),"triangles":count(),"projection":projection(),"edits":edits(),"edits_total":count()}),
                &["revision", "parts", "vertices", "triangles"],
            );
            let differences = object(
                json!({"revision":count(),"overrides":{"type":"array","items":{"type":"object"}},"offset":count(),"total":count(),"truncated":boolean}),
                &["revision", "overrides", "offset", "total", "truncated"],
            );
            (
                object(json!({"list_overrides":list}), &[]),
                json!({"oneOf":[summary,differences]}),
            )
        }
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
            inputs["properties"]["asset"] = source_input();
            inputs["anyOf"] =
                json!([{"required":["scene"]},{"required":["glb"]},{"required":["asset"]}]);
            conditions.push(
                json!({"if":{"properties":{"inputs":{"required":["asset"]}}},
                "then":{"properties":{"inputs":object(json!({"asset":{}}),&["asset"])}}}),
            );
            let mut params = scene_options.clone();
            params["properties"]
                .as_object_mut()
                .unwrap()
                .extend(file_options["properties"].as_object().unwrap().clone());
            params["properties"]["review"] = review_options();
            conditions.push(requires_input(
                "asset",
                &object(json!({"review":{}}), &[]),
                false,
            ));
            conditions.push(requires_input("glb", &file_options, true));
            conditions.push(requires_input("scene", &scene_options, false));
            writes = &[
                "optional audit.json (glb) or review.json (asset) and keel_result.json with output_dir",
            ];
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
            let asset_result = object(
                json!({
                    "format":{"enum":["obj","glb","indexed"]},"join_seams":{"type":"boolean"},"cost":{"type":"object"},"parts":count(),
                    "components":count(),"closed_components":count(),"counts":{"type":"object"},
                    "contacts":{"type":"object"},"warnings":strings(),"visibility":visibility_result(),"hidden_candidates":count(),"missing_contact_indices":{"type":"array","items":count()}
                }),
                &[
                    "format",
                    "cost",
                    "components",
                    "parts",
                    "closed_components",
                    "counts",
                    "contacts",
                ],
            );
            (params, json!({"oneOf":[result,asset_result]}))
        }
        "patch" => {
            inputs = object(
                json!({"scene":text(),"patch":{"type":"string","minLength":1,"description":"Scene patch v1 or compact patch JSON"}}),
                &["scene"],
            );
            conditions.push(json!({"oneOf":[{"properties":{"inputs":{"required":["patch"]}}},{"properties":{"params":{"required":["ops"]}}}]}));
            writes = &[
                "scene.json",
                "optional scene sources",
                "optional captures",
                "keel_result.json",
            ];
            (
                object(
                    json!({"ops":{"type":"array","minItems":1,"description":"Inline schema v1 ops. See schemas/v1/patch.schema.json and describe --feature height_stamp --json.","items":{"type":"object","required":["op"],"properties":{"op":text()}}},"scene_sha256":{"type":"string","minLength":64,"maxLength":64,"pattern":"^[0-9A-Fa-f]{64}$","description":"Guard the input scene bytes with their SHA-256 hex digest."}}),
                    &[],
                ),
                object(
                    json!({"revision":count(),"prefab":{"type":"array","items":{"type":"object"}},"prefab_total":count(),"invalidated_parts":strings(),"invalidated_total":count(),"recomputed_geometry":count(),"applied":boolean,"would_apply":boolean,"changed_parts":strings(),"changed_total":count(),"scene_sha256":text(),"would_read":strings(),"would_write":strings(),"projection":projection(),"edits":edits(),"edits_total":count()}),
                    &["revision", "applied", "changed_parts"],
                ),
            )
        }
        "inspect" => {
            writes = &["PNG", "captures.json", "keel_result.json"];
            inputs["properties"]["asset"] = source_input();
            inputs["required"] = json!([]);
            inputs["oneOf"] = json!([{"required":["scene"]},{"required":["asset"]}]);
            let target = json!({"oneOf":[text(),names,{"type":"object"}],"description":"Part, placement path, part/v:0, part/e:0, part/f:0, selector or element reference"});
            let side = json!({"type":"integer","minimum":1});
            let positive = json!({"type":"number","exclusiveMinimum":0});
            let scene = object(
                json!({"target":target,"views":names,
                "look_at":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3,"description":"Aim at this world or local point without changing selection."},
                "direction":{"oneOf":[{"enum":["front","back","right","left","top","bottom","iso_fr","iso_fl","iso_br","iso_bl"]},{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3}]},
                "style":{"enum":["simple_lit","wireframe","lit_wire","textured_lit","textured_wire"]},
                "size":{"oneOf":[side,{"type":"array","items":side,"minItems":2,"maxItems":2}]},
                "preset":{"enum":["quick384","vision512","detail768","review1024","showcase1080","sheet4","custom"],"default":"quick384"},
                "isolate":{"type":"boolean"},"hide":strings(),"context_rings":count(),"visibility":{"enum":["scene","isolate","ghost"]},
                "projection":{"enum":["perspective","orthographic"]},"distance":{"oneOf":[positive,{"const":"auto"}]},
                "space":{"enum":["world","local"]},"ortho_height":positive,"fov_deg":positive,"padding":{"type":"number","minimum":0},
                "frame":{"enum":["target","target_and_context"]},"wire_width":positive,"wire_color":{"oneOf":[text(),{"type":"array","items":{"type":"number"},"minItems":4,"maxItems":4}]},"wire_opacity":{"type":"number","minimum":0,"maximum":1},"wire_scope":{"enum":["polygon","triangle","selected"]},
                "mode":{"enum":["clay","material_preview","wireframe","control_cage","face_normal","hard_edge","crease_mask","part_id","error_overlay","depth","x_ray"],"default":"clay"}}),
                &["target"],
            );
            let asset = object(json!({"preview":preview_options()}), &[]);
            for (role, parameters) in [("scene", &scene), ("asset", &asset)] {
                conditions.push(json!({"if":{"properties":{"inputs":{"required":[role]}}},
                    "then":{"properties":{"params":parameters}}}));
            }
            let before = object(
                json!({"target":target,"width_px":count(),"height_px":count(),"images":count(),
                    "captures":text(),"paths":strings(),"cameras":{"type":"array","items":{"type":"object","required":["views"]}},
                    "samples":count(),"backend":text(),"adapter":text(),"warnings":strings()}),
                &[
                    "target",
                    "width_px",
                    "height_px",
                    "images",
                    "captures",
                    "paths",
                    "cameras",
                    "samples",
                    "backend",
                    "adapter",
                    "warnings",
                ],
            );
            let after = object(
                json!({"images":count(),"captures":text(),"adapter":text(),"backend":text(),"warnings":strings()}),
                &["images", "captures", "adapter", "backend", "warnings"],
            );
            (
                json!({"type":"object","oneOf":[scene,asset]}),
                json!({"oneOf":[before,after]}),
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
              "legacy_snapshot":{"type":"boolean","default":false,"description":"Read old UV and PBR recipes only to export a static copy."},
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
