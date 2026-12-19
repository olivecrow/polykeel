use polykeel_core::{ContentHash, DVec3, PolykeelError, ReviewRevision, Revision};
use polykeel_ir::*;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::json;

const DESK: &str = include_str!("../../../examples/desk-lamp/scene.json");
const TOGGLE: &str = include_str!("../../../examples/desk-lamp/patch-toggle-smooth.json");
const WALL: &str = include_str!("../../../examples/windowed-wall/scene.json");
const MOVE: &str = include_str!("../../../examples/windowed-wall/patch-move-post.json");
const ORGANIC: &str = include_str!("../../../examples/organic-blend/scene.json");
const WORLD: &str = include_str!("../../../examples/world-composition/scene.json");

fn roundtrip<T: Serialize + DeserializeOwned + std::fmt::Debug + PartialEq>(item: &T) {
    let encoded = serde_json::to_string(item).unwrap();
    assert_eq!(item, &serde_json::from_str::<T>(&encoded).unwrap());
}

#[test]
fn four_scenes_and_two_patches() {
    for (source, patch) in [
        (DESK, Some(TOGGLE)),
        (WALL, Some(MOVE)),
        (ORGANIC, None),
        (WORLD, None),
    ] {
        let scene = SceneDocument::parse_json(source).unwrap();
        scene.validate_references().unwrap();
        roundtrip(&scene);
        if let Some(input) = patch {
            let patch = PatchRequest::parse_json(input).unwrap();
            patch.validate_references(&scene).unwrap();
            roundtrip(&patch);
        }
    }
}

#[test]
fn canonical_order_defaults_and_signed_zero() {
    let a=SceneDocument::parse_json(r#"{"schema_version":1,"scene_id":"s","nodes":{"n":{"op":"box","min":[-0.0,0,0],"size":[1,1,1]}},"parts":{"p":{"geometry":"n","tags":["z","a"]}},"extensions":{"b":{"k":0,"x":null},"a":true}}"#).unwrap();
    let b = SceneDocument::parse_json(
        r#"{
      "units":"m","extensions":{"a":true,"b":{"x":null,"k":-0.0}},
      "nodes":{"n":{"size":[1,1,1],"op":"box","min":[0,0.0,0]}},
      "parts":{"p":{"tags":["a","z"],"geometry":"n","transform":{"rotation_xyzw":[0,0,0,-1]}}},
      "scene_id":"s", "schema_version":1
    }"#,
    )
    .unwrap();
    assert_eq!(a.canonical_hash(), b.canonical_hash());
    let mut edited = SceneDocument::parse_json(DESK).unwrap();
    let hash = edited.canonical_hash();
    edited
        .parts
        .get_mut(&"shade".parse().unwrap())
        .unwrap()
        .modifiers
        .swap(0, 1);
    assert_ne!(hash, edited.canonical_hash());
}

#[test]
fn missing_references_cycles_and_nonfinite_values() {
    let mut scene = SceneDocument::parse_json(WALL).unwrap();
    let part = scene.parts.get_mut(&"post".parse().unwrap()).unwrap();
    part.transform.translation = DVec3::splat(f64::INFINITY);
    assert!(matches!(
        scene.validate_references(),
        Err(PolykeelError::NonFinite)
    ));
    for nodes in [
        json!({"n":{"op":"union","inputs":["missing","n"]}}),
        json!({"n":{"op":"mirror","input":"b","normal":[0,1,0],"point":[0,0,0]},"b":{"op":"union","inputs":["n","n"]}}),
        json!({"n":{"op":"project_decal","target_parts":["p"],"volume":{"center":[0,0,0],"size":[1,1,1]},"normal_offset":0,"depth_bias":0}}),
    ] {
        let scene: SceneDocument = serde_json::from_value(
            json!({"schema_version":1,"scene_id":"s","nodes":nodes,"parts":{"p":{"geometry":"n"}}}),
        )
        .unwrap();
        assert!(scene.validate_references().is_err());
    }
    for bad in [
        WALL.replace("door_mount", "bad/name"),
        DESK.replace("arm_socket\"}", "missing\"}"),
        WORLD.replace("tower_source\",", "missing\","),
        DESK.replace("base_metal\",", "missing\","),
    ] {
        assert!(
            SceneDocument::parse_json(&bad)
                .and_then(|s| s.validate_references())
                .is_err()
        );
    }
    for bad in [
        WALL.replace("\"schema_version\": 1", "\"schema_version\": 2"),
        DESK.replace("\"DeskLamp\"", "\"s\",\"scene_id\":\"x\""),
        ORGANIC.replace("0.385", "1e9999"),
    ] {
        assert!(SceneDocument::parse_json(&bad).is_err());
    }
}

#[test]
fn snapshot_targets_and_explicit_guards() {
    for s in [
        "part/v:42",
        "part/e:17",
        "part/f:8",
        "part/inst/v:0",
        "part/feature:rim",
        "part/tag:top",
        "part",
    ] {
        let target = SnapshotTarget::parse(s).unwrap();
        assert_eq!(s, target.to_string());
        roundtrip(&target);
    }
    for s in [
        "part/v:-1",
        "part/v:01",
        "part/e:+1",
        "part/f:",
        "part/i",
        "part//v:0",
        "part/tag:1",
        "part/i/j/e:0",
    ] {
        assert!(SnapshotTarget::parse(s).is_err());
    }
    let hash = ContentHash::from_bytes(b"mesh");
    let r: ElementRef = serde_json::from_value(
        json!({"part":"p","kind":"face","revision":3,"snapshot_hash":hash,"indices":[0,1]}),
    )
    .unwrap();
    r.validate_snapshot(Revision(3), hash, 2).unwrap();
    assert!(r.validate_snapshot(Revision(2), hash, 2).is_err());
    assert!(r.validate_snapshot(Revision(3), hash, 1).is_err());
    assert!(
        r.validate_snapshot(Revision(3), ContentHash::from_bytes(b"other"), 2)
            .is_err()
    );
}

fn compact(data: serde_json::Value) -> CompactPatchRequest {
    serde_json::from_value(data).unwrap()
}

#[test]
fn compact_and_formal_windowed_wall_are_identical() {
    let c = compact(
        json!({"s":"WindowedWall","r":1,"id":"move_post_02","do":[["move_to","post",[1.8,0,0.78]]],"check":["support","door_sweep"],"see":{"target":["wall","door","post"],"dir":"iso_fr","preset":"custom","size":1024,"style":"textured_wire"}}),
    );
    roundtrip(&c);
    let scene = SceneDocument::parse_json(WALL).unwrap();
    let patch = lower_compact_patch_in_scene(&c, &scene).unwrap();
    let mut full=PatchRequest::parse_json(r#"{"schema_version":1,"scene_id":"WindowedWall","base_revision":1,"operation_id":"move_post_02","ops":[{"op":"set_transform","part":"post","transform":{"translation":[1.8,0,0.78]}}],"validate":{"scope":"affected","checks":["support","door_sweep"],"reject_on":["fatal"]},"inspect":{"target":["wall","door","post"],"direction":"iso_fr","preset":"custom","size":1024,"style":"textured_wire"}}"#).unwrap();
    assert_eq!(patch, full);
    full.response_mode = ResponseMode::Full;
    assert_eq!(patch.canonical_hash(), full.canonical_hash());
    assert_eq!(
        serde_json::to_value(&patch.ops[0]).unwrap()["transform"],
        json!({"translation":[1.8,0.0,0.78]})
    );
}

#[test]
fn compact_all_tuple_forms_and_stack_ids() {
    let c = compact(json!({"s":"DeskLamp","r":1,"id":"edit","do":[
        ["box","panel",[1,2,3]],["move_to","panel",[2,1,0]],
        ["finish","panel",0.02],["finish","panel",0.03,5],
        ["bevel","panel",0.01],["bevel","panel",0.02,3],
        ["round","panel",0.03],["round","panel",0.03,5],
        ["sub","panel",1],["sub","panel",0,2],
        ["soft_move","panel/v:1",[0,0.1,0],0.3],
        ["weld","panel",0.001],["weld","panel",0.002,"part"],
        ["texture","enamel","albedo","color.png"],
        ["uv_project","panel",{"channel":"uv","method":"planar","output":"preview"}],
        ["uv_project","panel","uv","box"],["uv_project","panel","uv2","spherical",[2,1]],
        ["uv_transform","panel","uv",{"scale":[2,1]}],
        ["freeze","panel","edge_finish.1","ck"],["freeze","panel","edge_finish.2","ck2","preview"],
        ["toggle","panel","edge_curve.1",false]
    ],"check":"affected","see":{"target":"panel","dir":"front","isolate":true}}));
    let scene = SceneDocument::parse_json(DESK).unwrap();
    let patch = lower_compact_patch_in_scene(&c, &scene).unwrap();
    assert_eq!(patch, lower_compact_patch(&c).unwrap());
    roundtrip(&patch);
    let v = serde_json::to_value(&patch).unwrap();
    let ops = v["ops"].as_array().unwrap();
    assert_eq!(ops.len(), 22);
    assert_eq!(ops[0]["node"], "panel.geometry");
    assert_eq!(ops[1]["value"]["geometry"], ops[0]["node"]);
    assert_eq!(ops[3]["modifier"]["segments"], 2);
    assert_eq!(ops[4]["modifier"]["id"], "edge_finish.2");
    assert_eq!(ops[5]["modifier"]["segments"], 1);
    assert_eq!(ops[7]["modifier"]["segments"], 4);
    assert_eq!(ops[7]["modifier"]["id"], "edge_curve.3");
    assert_eq!(ops[9]["modifier"]["final_levels"], 1);
    assert_eq!(ops[11]["modifier"]["falloff"], 0.3);
    assert_eq!(ops[12]["modifier"]["scope"], "boundary");
    assert_eq!(ops[14]["texture"], json!({"uri":"color.png"}));
    assert_eq!(ops[16]["output"], "authored");
    assert_eq!(ops[19]["retain_recipe"], true);
    assert_eq!(ops[19]["profile"], "final");
    assert_eq!(ops[21]["enabled"], false);
    assert_eq!(v["inspect"]["preset"], "quick384");
}

#[test]
fn compact_failures_and_reservations() {
    for tuple in [
        json!(["box", "p", [1, 2, 0]]),
        json!(["finish", "p", 0]),
        json!(["sub", "p", "2"]),
        json!(["weld", "p", 1, "part", 0]),
        json!(["bevel", "p", 1, 0]),
        json!(["texture","mat","albedo",{"resource":"r","uri":"file.png"}]),
        json!(["uv_transform","p","uv",{"channel":"other","scale":[1,1]}]),
        json!(["uv_transform","p","uv",{"pivot":[1,1]}]),
        json!(["soft_move",{"part":"p","revision":0,"indices":[1],"kind":"vertex"},[0,1,0],1]),
        json!(["toggle", "p", "m", 1]),
        json!(["wrong", "p"]),
    ] {
        let c = compact(json!({"s":"s","r":1,"id":"k","do":[tuple]}));
        assert!(lower_compact_patch(c).is_err(), "{tuple}");
    }
    let scene = SceneDocument::parse_json(&DESK.replace("rim_crease", "edge_curve.1")).unwrap();
    let patch = lower_compact_patch_in_scene(
        compact(json!({"s":"DeskLamp","r":1,"id":"k","do":[["round","shade",0.002]]})),
        &scene,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&patch.ops[0]).unwrap()["modifier"]["id"],
        "edge_curve.2"
    );
    assert!(
        lower_compact_patch_in_scene(
            compact(json!({"s":"DeskLamp","r":1,"id":"k","do":[["box","shade",[1,1,1]]]})),
            &scene
        )
        .is_err()
    );
    let capture: CompactCaptureRequest = serde_json::from_value(
        json!({"target":"p/e:17","direction":[1,0,0],"wire_color":"#FFB020","style":"lit_wire"}),
    )
    .unwrap();
    roundtrip(&lower_compact_capture(capture).unwrap());
    assert!(
        serde_json::from_value::<CompactCaptureRequest>(
            json!({"target":"p","dir":"top","direction":"top"})
        )
        .is_err()
    );
    let bad: CompactCaptureRequest =
        serde_json::from_value(json!({"target":"p","dir":"top","preset":"custom"})).unwrap();
    assert!(lower_compact_capture(bad).is_err());
}

#[test]
fn review_is_separate_from_modeling() {
    let plane = json!({"id":"a","mode":"world_plane","uri":"ref.png","position":[0,0,0],"rotation_xyzw":[0,0,0,1],"width":2,"opacity":0.3,"depth_mode":"in_scene","enabled":true});
    let overlay = json!({"id":"b","mode":"camera_overlay","uri":"front.png","camera":"front","projection":"orthographic","fit":"contain","opacity":0.8,"blend":"difference","depth_mode":"overlay","enabled":true});
    let mut value = json!({"schema_version":1,"scene_id":"s","base_review_revision":5,"operation_id":"ref","ops":[
        {"op":"add_reference_image","image":plane},{"op":"add_reference_image","image":overlay},
        {"op":"update_reference_image","id":"a","changes":{"opacity":0.4}},
        {"op":"align_camera","camera":"front","reference_id":"b"},
        {"op":"remove_reference_image","id":"a"},{"op":"clear_reference_images"}
    ]});
    let review: ReviewPatchRequest = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(review.base_review_revision, ReviewRevision(5));
    roundtrip(&review);
    assert!(serde_json::from_value::<PatchRequest>(value.clone()).is_err());
    value["base_revision"] = json!(1);
    assert!(serde_json::from_value::<ReviewPatchRequest>(value).is_err());
    let mut bad = overlay;
    bad["depth_mode"] = json!("in_scene");
    assert!(serde_json::from_value::<ReferenceImage>(bad).is_err());
}

#[test]
fn handoff_and_sidecar_digest_formats() {
    let hash = ContentHash::from_bytes(b"source");
    let mut attachment = json!({
        "schema_version":1,"kind":"uv_attachment","part_id":"plate","variant":"default",
        "source_topology_hash":hash,"source_geometry_hash":hash,"channel":"uv0",
        "encoding":"float32x2","indexing":"corner","corner_map":[2,0,1],
        "data":[[0,0],[1,0],[0,1]],"derived_transform":[{"flip_u":true}]
    });
    roundtrip(&serde_json::from_value::<UvAttachment>(attachment.clone()).unwrap());
    attachment["corner_map"] = json!([0, 1, 1]);
    assert!(serde_json::from_value::<UvAttachment>(attachment).is_err());
    let mut manifest = json!({
        "schema_version":1,"job_id":"job/1","input_hash":hash,"status":"completed",
        "polykeel_version":"0.1.0","kernel_backends":{"mesh":"rust"},
        "outputs":[{"kind":"mesh","path":"p.obj","blake3":"a".repeat(64),"bytes":3}]
    });
    roundtrip(&serde_json::from_value::<BuildManifest>(manifest.clone()).unwrap());
    manifest["outputs"][0]["blake3"] = json!(hash);
    assert!(serde_json::from_value::<BuildManifest>(manifest).is_err());
}

#[test]
fn invalid_operations_and_inspection_constraints() {
    let patch = |op: serde_json::Value| {
        PatchRequest::parse_json(&json!({
        "schema_version":1,"scene_id":"DeskLamp","base_revision":1,"operation_id":"id","ops":[op]
    }).to_string())
    };
    for op in [
        json!({"op":"set_mask","part":"shade","modifier_id":"soften_neck"}),
        json!({"op":"collapse_modifiers","part":"shade","through":"shade_subd","checkpoint_id":"ck","confirm_destructive":false}),
        json!({"op":"move_modifier","part":"shade","modifier_id":"shade_subd","after":"rim_crease","index":1}),
        json!({"op":"set_transform","part":"shade","transform":{}}),
        json!({"op":"set_modifier_parameter","part":"shade","modifier_id":"shade_subd","params":{}}),
    ] {
        assert!(patch(op.clone()).is_err(), "{op}")
    }
    let clear =
        patch(json!({"op":"set_mask","part":"shade","modifier_id":"soften_neck","mask":null}))
            .unwrap();
    roundtrip(&clear);
    for request in [
        json!({"target":"p","mode":"crease_mask"}),
        json!({"target":"p","isolate":true,"visibility":"ghost"}),
        json!({"target":"p","preset":"custom"}),
        json!({"target":"p","msaa":3}),
    ] {
        assert!(InspectRequest::parse_json(&request.to_string()).is_err())
    }
    let update = json!({"schema_version":1,"scene_id":"s","base_review_revision":0,"operation_id":"a",
        "ops":[{"op":"update_reference_image","id":"a","changes":{}}]});
    assert!(ReviewPatchRequest::parse_json(&update.to_string()).is_err());
}

#[test]
fn array_spacing_and_active_layers_affect_hash() {
    let a = SceneDocument::parse_json(WORLD).unwrap();
    let b = SceneDocument::parse_json(&WORLD.replace("[3.4, 0, 0]", "[6.8, 0, 0]")).unwrap();
    assert_ne!(a.canonical_hash(), b.canonical_hash());
    let mut c = a;
    c.active_layers = None;
    let implicit = c.canonical_hash();
    c.active_layers = Some(vec![]);
    assert_ne!(implicit, c.canonical_hash());
}

#[test]
fn patch_rejects_unreachable_missing_and_cyclic_auxiliaries() {
    let scene = SceneDocument::parse_json(&json!({"schema_version":1,"scene_id":"aux","nodes":{"a":{"op":"box","min":[0,0,0],"size":[1,1,1]}},"parts":{"body":{"geometry":"a"}}}).to_string()).unwrap();
    for (input, linked) in [("a", false), ("missing", true), ("a", true)] {
        let mut ops = vec![
            json!({"op":"replace_node","node":"aux","value":{"op":"transform","input":input,"transform":{"translation":[1,0,0]}}}),
        ];
        if linked {
            ops.push(json!({"op":"replace_node","node":"a","value":{"op":"transform","input":"aux","transform":{"scale":[2,2,2]}}}));
        }
        let patch=PatchRequest::parse_json(&json!({"schema_version":1,"scene_id":"aux","operation_id":"patch","base_revision":1,"ops":ops}).to_string()).unwrap();
        assert!(patch.validate_references(&scene).is_err());
    }
}
