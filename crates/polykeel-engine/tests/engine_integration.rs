use polykeel_core::DiagnosticCode;
use polykeel_engine::*;
use serde_json::{Value, json};
use std::{
    f64::consts::FRAC_1_SQRT_2,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
        .canonicalize()
        .unwrap()
}
struct Temp(PathBuf);
impl Temp {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "polykeel-engine-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap()
    }
}
fn load(name: &str) -> Session {
    let dir = fixture(name);
    let mut s = Session::new();
    assert!(!s.describe().gpu_initialized);
    if name == "world-composition" {
        // This example explicitly supplies the three external sources as
        // fenced inputs, not as files. Never substitute them in production.
        let md = fs::read_to_string(dir.join("README.md"))
            .unwrap()
            .replace("\r\n", "\n");
        for part in md.split("### `buildings/").skip(1) {
            let (relative, rest) = part.split_once('`').unwrap();
            let data = rest
                .split_once("```json\n")
                .unwrap()
                .1
                .split_once("```")
                .unwrap()
                .0;
            s.register_reference(dir.join("buildings").join(relative), data);
        }
    }
    let r = s.load_path(&dir.join("scene.json"), false, None).unwrap();
    assert_eq!(r.revision, Revision(1));
    s
}
fn patch(s: &mut Session, id: &str, ops: Value) -> PatchResult {
    let req = json!({"schema_version":1,"scene_id":s.document().unwrap().scene_id,"base_revision":s.revision(),"operation_id":id,"ops":ops});
    s.patch(serde_json::from_value(req).unwrap(), None).unwrap()
}
fn sample_patch(name: &str, path: &str) -> PatchRequest {
    PatchRequest::parse_json(&fs::read_to_string(fixture(name).join(path)).unwrap()).unwrap()
}
fn assert_png(path: &Path, size: (u32, u32)) {
    let png = fs::read(path).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let dim = |i| u32::from_be_bytes(png[i..i + 4].try_into().unwrap());
    assert_eq!((dim(16), dim(20)), size);
    assert!(png.len() > 128);
}
#[test]
fn four_real_examples_build_and_reuse_surfaces() {
    for (name, count) in [
        ("desk-lamp", 3),
        ("windowed-wall", 5),
        ("organic-blend", 2),
        ("world-composition", 7),
    ] {
        let mut s = load(name);
        let first = s.build().unwrap_or_else(|e| panic!("{name}: {e}"));
        eprintln!(
            "{name} vertices={} triangles={}",
            first.total_vertices, first.total_triangles
        );
        assert!(first.total_vertices > 0 && first.total_triangles > 0);
        let w = s.world().unwrap();
        assert_eq!(w.parts.len(), count);
        assert!(w.bounds.unwrap().diagonal() > 0.);
        for p in w.parts.values() {
            p.mesh.validate().unwrap();
            assert!(!p.mesh.indices.is_empty());
            assert!(w.placed(p).world_aabb.diagonal() > 0.);
        }
        let warm = s.build().unwrap();
        assert!(warm.recomputed_nodes.is_empty() && warm.recomputed_parts.is_empty());
        assert_eq!(warm.recomputed_geometry, 0);
        assert!(!s.status().gpu_initialized);
    }
}
#[test]
fn toggle_smooth_preserves_control_and_sibling_geometry() {
    let dir = Temp::new("lamp");
    let mut s = load("desk-lamp");
    s.build().unwrap();
    let base = s.world().unwrap().part("base").unwrap().mesh.clone();
    assert!((base.signed_volume().unwrap() - 0.0008772985).abs() < 1e-8);
    assert!(
        base.face_materials
            .iter()
            .any(|m| m.as_str() == "vent_metal")
    );
    let before = s.world().unwrap().part("shade").unwrap().clone();
    let req = sample_patch("desk-lamp", "patch-toggle-smooth.json");
    let r = s.patch(req.clone(), Some(&dir.0)).unwrap();
    assert!(r.applied);
    assert_eq!(r.artifacts.len(), 12, "{:?}", r.diagnostics);
    let shade = s.world().unwrap().part("shade").unwrap();
    assert_eq!(before.control_hash, shade.control_hash);
    assert_eq!(shade.geometry_hash, shade.control_hash);
    assert_ne!(before.geometry_hash, shade.geometry_hash);
    assert!(Arc::ptr_eq(
        &base,
        &s.world().unwrap().part("base").unwrap().mesh
    ));
    assert_eq!(
        s.document()
            .unwrap()
            .parts
            .iter()
            .find(|(id, _)| id.as_str() == "shade")
            .unwrap()
            .1
            .modifiers
            .iter()
            .map(|m| m.enabled())
            .collect::<Vec<_>>(),
        [true, false, false, true]
    );
    assert_eq!(r, s.patch(req, None).unwrap());
    let h = (
        shade_hash(&s),
        s.world().unwrap().part("shade").unwrap().topology_hash,
    );
    patch(
        &mut s,
        "normals",
        json!([{"op":"set_modifier_enabled","part":"shade","modifier_id":"shade_normals","enabled":false}]),
    );
    assert_eq!(
        h,
        (
            shade_hash(&s),
            s.world().unwrap().part("shade").unwrap().topology_hash
        )
    );
}
fn shade_hash(s: &Session) -> polykeel_core::ContentHash {
    s.world().unwrap().part("shade").unwrap().geometry_hash
}
#[test]
fn door_sweep_resolves_without_rebuilding_wall() {
    let dir = Temp::new("wall");
    let mut s = load("windowed-wall");
    let blocked = |d: &&polykeel_core::Diagnostic| {
        d.check_id.as_deref() == Some("door_sweep") && d.code == DiagnosticCode::SweepBlocked
    };
    let before = s.check(ValidateRequest::default()).unwrap();
    assert!(before.diagnostics.iter().any(|d| blocked(&d)));
    let wall = s.world().unwrap().part("wall").unwrap().mesh.clone();
    let mut req = sample_patch("windowed-wall", "patch-move-post.json");
    let result = s.patch(req.clone(), Some(&dir.0)).unwrap();
    assert!(result.applied);
    assert!(result.recomputed_nodes.is_empty());
    assert_eq!(result.recomputed_geometry, 0);
    assert_eq!(result.artifacts.len(), 12, "{:?}", result.diagnostics);
    assert!(
        result
            .resolved_diagnostics
            .iter()
            .any(|s| s.starts_with("door_sweep."))
    );
    for f in &result.artifacts {
        assert_png(Path::new(&f.path), (1024, 1024));
    }
    assert!(
        s.status()
            .last_build
            .unwrap()
            .cached_nodes
            .iter()
            .any(|n| n.as_str() == "wall_solid")
    );
    assert!(Arc::ptr_eq(
        &wall,
        &s.world().unwrap().part("wall").unwrap().mesh
    ));
    assert_eq!(
        s.check(ValidateRequest::default())
            .unwrap()
            .diagnostics
            .iter()
            .filter(blocked)
            .count(),
        0
    );
    assert_eq!(result, s.patch(req.clone(), None).unwrap());
    req.inspect = None;
    assert!(matches!(
        s.patch(req.clone(), None),
        Err(PolykeelError::Diagnostic {
            code: DiagnosticCode::OperationIdConflict,
            ..
        })
    ));
    req.operation_id = "conflict".into();
    assert!(matches!(
        s.patch(req, None),
        Err(PolykeelError::Diagnostic {
            code: DiagnosticCode::RevisionConflict,
            ..
        })
    ));
    assert_eq!(s.revision(), Revision(2));
}
#[test]
fn review_is_independent_and_idempotent() {
    let mut s = load("windowed-wall");
    let add:ReviewPatchRequest=serde_json::from_value(json!({"schema_version":1,"scene_id":"WindowedWall","operation_id":"add","base_review_revision":0,"ops":[{"op":"add_reference_image","image":{"mode":"world_plane","id":"sample","uri":"sample.png","enabled":true,"opacity":0.5,"position":[0,0,0],"rotation_xyzw":[0,0,0,1],"width":2,"depth_mode":"behind"}}]})).unwrap();
    let result = s.review_patch(add.clone()).unwrap();
    assert_eq!(s.review_patch(add).unwrap(), result);
    let q = s.query(QueryRequest::new("reference_images")).unwrap();
    assert_eq!(q.reference_images.len(), 1);
    assert_eq!(q.review_revision, ReviewRevision(1));
    let clear=serde_json::from_value(json!({"schema_version":1,"scene_id":"WindowedWall","operation_id":"clear","base_review_revision":1,"ops":[{"op":"clear_reference_images"}]})).unwrap();
    assert_eq!(
        s.review_patch(clear).unwrap().new_review_revision,
        ReviewRevision(2)
    );
    assert!(
        s.query(QueryRequest::new("reference_images"))
            .unwrap()
            .reference_images
            .is_empty()
    );
    assert_eq!(s.revision(), Revision(1));
    assert!(s.status().last_build.is_none());
}
#[test]
fn freeze_restart_thaw_round_trip() {
    let mut s = load("desk-lamp");
    s.build().unwrap();
    let before = shade_hash(&s);
    let r = patch(
        &mut s,
        "freeze",
        json!([{"op":"freeze_modifiers","part":"shade","through":"shade_subd","checkpoint_id":"frozen","profile":"final","retain_recipe":true}]),
    );
    assert!(r.applied);
    assert_eq!(before, shade_hash(&s));
    assert_eq!(s.build().unwrap().recomputed_geometry, 0);
    assert_eq!(s.status().checkpoints, ["frozen"]);
    let saved = serde_json::to_string(s.document().unwrap()).unwrap();
    let mut fresh = Session::new();
    fresh
        .load_inline(
            SceneDocument::parse_json(&saved).unwrap(),
            None,
            false,
            None,
        )
        .unwrap();
    fresh.build().unwrap();
    assert_eq!(before, shade_hash(&fresh));
    patch(
        &mut fresh,
        "thaw",
        json!([{"op":"thaw_checkpoint","part":"shade","checkpoint_id":"frozen"}]),
    );
    assert_eq!(before, shade_hash(&fresh));
    assert!(fresh.status().checkpoints.is_empty());
}
#[test]
fn actual_headless_png_presets_and_glb_bundle() {
    let dir = Temp::new("gpu");
    let mut s = load("windowed-wall");
    s.build().unwrap();
    assert!(!s.status().gpu_initialized);
    let bundle = s
        .compile(CompileRequest {
            output_dir: dir.0.clone(),
            ..Default::default()
        })
        .unwrap();
    assert!(!s.status().gpu_initialized);
    assert_eq!(&fs::read(&bundle.geometry_path).unwrap()[..4], b"glTF");
    let imported = polykeel_io::import_gltf(&bundle.geometry_path, None).unwrap();
    assert_eq!(
        imported.triangle_count,
        s.status().last_build.unwrap().total_triangles
    );
    for path in [bundle.meta_path, bundle.report_path, bundle.build_path] {
        let _: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    }
    for (preset, size) in [
        ("quick384", (384, 384)),
        ("showcase1080", (1920, 1080)),
        ("sheet4", (1024, 1024)),
    ] {
        let req = serde_json::from_value(json!({"preset":preset,"target":"wall","isolate":true}))
            .unwrap();
        let result = s.inspect(req, &dir.0).unwrap();
        eprintln!(
            "{} {} {} {:?} {}x MSAA",
            preset, result.adapter, result.backend, size, result.samples
        );
        assert_eq!(result.drawn_instances, ["wall"]);
        assert_eq!(result.paths.len(), 1);
        assert_eq!(
            result.cameras[0].views.len(),
            if preset == "sheet4" { 4 } else { 1 }
        );
        assert_png(&result.paths[0], size);
    }
    assert!(s.status().gpu_initialized);
    s.shutdown();
    assert!(!s.status().gpu_initialized);
    assert!(s.document().is_err());
}
#[test]
fn named_perspective_camera_fits_large_scene_depth() {
    let dir = Temp::new("depth");
    let mut s = Session::new();
    let scene = json!({
        "schema_version":1, "scene_id":"LargeScene",
        "nodes":{"block":{"op":"box","min":[-50,-10,-50],"size":[100,20,100]}},
        "parts":{"building":{"geometry":"block"}},
        "cameras":{
            "distant":{"projection":"perspective","position":[120,0,-160],"target":[0,0,0]},
            "inside":{"projection":"perspective","position":[0,0,0],"target":[0,0,1]}
        }
    });
    s.load_inline(serde_json::from_value(scene).unwrap(), None, false, None)
        .unwrap();
    let req = serde_json::from_value(json!({
        "target":"building","views":["distant","inside"],"size":96
    }))
    .unwrap();
    let out = s.inspect(req, &dir.0).unwrap();
    let distant = &out.cameras[0].views[0];
    assert!(distant.near >= 0.01);
    assert!((distant.near - 65.0).abs() < 1e-9);
    assert_eq!(distant.far, 400.0);
    let inside = &out.cameras[1].views[0];
    assert!((inside.far - 57.5).abs() < 1e-9);
    assert_eq!(inside.near, inside.far * 5e-4);
}
#[test]
fn reference_move_and_removal_report_placed_parts() {
    let mut s = load("world-composition");
    let mut tower = json!(s.document().unwrap().references)["tower_north"].take();
    tower["transform"]["translation"] = json!([-9, 0, -5]);
    let ops = json!([{"op":"set_reference","reference":"tower_north","value":tower}]);
    let moved = patch(&mut s, "move", ops.clone());
    let unchanged = patch(&mut s, "unchanged", ops);
    assert!(unchanged.changed_parts.is_empty());
    assert!(unchanged.extensions.is_empty());
    let removed = patch(
        &mut s,
        "remove",
        json!([{"op":"remove_reference","reference":"tower_north"}]),
    );
    for result in [moved, removed] {
        assert!(result.applied);
        assert_eq!(json!(result.changed_parts), json!(["tower"]));
        assert_eq!(
            result.extensions["invalidated_parts"],
            json!(["tower_north/tower"])
        );
        assert_eq!(result.recomputed_geometry, 0);
        assert_eq!(
            serde_json::from_value::<PatchResult>(json!(result)).unwrap(),
            result
        );
    }
    assert!(!s.world().unwrap().parts.contains_key("tower_north/tower"));
}
#[test]
fn reference_changes_are_local_and_instances_share_meshes() {
    let mut s = load("world-composition");
    s.build().unwrap();
    let gate = s
        .world()
        .unwrap()
        .part("gatehouse/gate")
        .unwrap()
        .mesh
        .clone();
    assert!(
        (s.world()
            .unwrap()
            .part("bollard")
            .unwrap()
            .mesh
            .compute_aabb()
            .unwrap()
            .min
            .y)
            .abs()
            < 1e-9
    );
    let pose = s
        .query(QueryRequest {
            target: Some("bollard".into()),
            ..QueryRequest::new("bounds")
        })
        .unwrap();
    assert!(pose.bounds.unwrap().min.y.abs() < 1e-9);
    let dir = fixture("world-composition");
    let tower = json!({"schema_version":1,"scene_id":"TowerNorth","nodes":{"drum":{"op":"cylinder","center":[0,5,0],"axis":[0,1,0],"radius":2,"height":10,"segments":16}},"parts":{"tower":{"geometry":"drum","detail_tier":"rough"}}});
    s.register_reference(
        dir.join("buildings/tower-north/scene.json"),
        tower.to_string(),
    );
    let summary = s.build().unwrap();
    assert_eq!(summary.recomputed_references, ["tower_north"]);
    assert_eq!(summary.recomputed_nodes.len(), 1);
    assert_eq!(summary.recomputed_nodes[0].as_str(), "drum");
    assert!(Arc::ptr_eq(
        &gate,
        &s.world().unwrap().part("gatehouse/gate").unwrap().mesh
    ));
    let mut s = Session::new();
    let doc=serde_json::from_value(json!({"schema_version":1,"scene_id":"demo","nodes":{"n":{"op":"box","min":[0,0,0],"size":[1,1,1]}},"parts":{"a":{"geometry":"n"}},"instances":{"i":{"part":"a","transform":{"translation":[3,0,0]}}}})).unwrap();
    s.load_inline(doc, None, false, None).unwrap();
    s.build().unwrap();
    let world = s.world().unwrap();
    let p = world.part("a").unwrap();
    let q = world.part("a/i").unwrap();
    assert!(Arc::ptr_eq(&p.mesh, &q.mesh));
    assert!(Arc::ptr_eq(&world.placed(p).blas, &world.placed(q).blas));
}
#[test]
fn compact_selectors_and_failed_patch_are_atomic() {
    let mut s = load("windowed-wall");
    s.build().unwrap();
    let query = |count| {
        serde_json::from_value(json!({"kind":"selector","selector":{"domain":"part","where":{"and":[{"semantic":{"tag":"obstacle"}},{"relational":{"kind":"supported_by","target":"floor"}}]},"guard":{"expected_count":count}}})).unwrap()
    };
    assert_eq!(s.query(query(1)).unwrap().selections[0].part, "post");
    assert!(
        s.query(query(2))
            .unwrap_err()
            .to_string()
            .contains("SelectorGuardFailed")
    );
    for target in ["wall/v:0", "wall/e:0", "wall/f:0"] {
        let q = s
            .query(QueryRequest {
                target: Some(target.into()),
                ..QueryRequest::new("snapshot")
            })
            .unwrap();
        assert_eq!(q.selections[0].indices, [0]);
    }
    let before = s.document().unwrap().canonical_hash();
    let bad=serde_json::from_value(json!({"schema_version":1,"scene_id":"WindowedWall","base_revision":1,"operation_id":"rollback","ops":[{"op":"set_transform","part":"post","transform":{"translation":[1.6,0,0]}},{"op":"insert_modifier","part":"post","modifier":{"kind":"crease","enabled":true,"id":"guard","sharpness":1,"selector":{"domain":"edge","where":{"geometric":{"kind":"sharp"}},"guard":{"expected_count":0}}}}]})).unwrap();
    assert!(
        s.patch(bad, None)
            .unwrap_err()
            .to_string()
            .contains("SelectorGuardFailed")
    );
    assert_eq!(s.document().unwrap().canonical_hash(), before);
    assert_eq!(s.revision(), Revision(1));
    let compact: CompactPatchRequest = serde_json::from_value(
        json!({"s":"WindowedWall","r":1,"id":"move","do":[["move_to","post",[1.8,0,0.78]]]}),
    )
    .unwrap();
    let full = s.expand_compact(&compact).unwrap();
    let result = s.patch_compact(compact, None).unwrap();
    assert_eq!(result, s.patch(full, None).unwrap());
    assert_eq!(s.revision(), Revision(2));
}
#[test]
fn uv_and_texture_changes_do_not_regenerate_geometry() {
    let mut s = load("windowed-wall");
    s.build().unwrap();
    let old = s.world().unwrap().part("post").unwrap().geometry_hash;
    let r = patch(
        &mut s,
        "uv",
        json!([{"op":"uv_project","part":"post","channel":"uv0","method":"box","output":"authored"},{"op":"uv_transform","part":"post","channel":"uv0","offset":[0.25,0.5]},{"op":"set_texture","material":"iron","slot":"albedo","texture":{"uri":"texture.png"}}]),
    );
    assert_eq!(r.recomputed_geometry, 0);
    let p = s.world().unwrap().part("post").unwrap();
    assert_eq!(p.geometry_hash, old);
    let before = p.mesh.corner_uvs["uv0"][0];
    patch(
        &mut s,
        "reset",
        json!([{"op":"reset_uv_transform","part":"post","channel":"uv0"}]),
    );
    let after = s.world().unwrap().part("post").unwrap().mesh.corner_uvs["uv0"][0];
    assert!((before - after - polykeel_core::DVec2::new(0.25, 0.5)).length() < 1e-9);
}
#[test]
fn uv_attachment_handoff_and_manual_bake_pairs() {
    let dir = Temp::new("handoff");
    let mut s = Session::new();
    let doc=serde_json::from_value(json!({
        "schema_version":1,"scene_id":"Exchange",
        "resources":{"uv_file":{"kind":"uv_attachment","uri":"uv/item/attachment.json"}},
        "nodes":{"box":{"op":"box","min":[0,0,0],"size":[1,1,1]},"rounded":{"op":"box","min":[0,0,0],"size":[1,1,1],"chamfer":0.03}},
        "parts":{"item":{"geometry":"box","variants":{"low":{"geometry":"box"},"high":{"geometry":"rounded"}}}}
    })).unwrap();
    s.load_inline(doc, Some(dir.0.clone()), false, None)
        .unwrap();
    let req = CompileRequest {
        output_dir: dir.0.clone(),
        uv_handoff: vec!["item".parse().unwrap()],
        bake_handoff: vec![BakeRequest {
            part: "item".parse().unwrap(),
            pair_id: "pair".into(),
            cage_offset: Some(0.01),
        }],
        ..Default::default()
    };
    let result = s.compile(req).unwrap();
    let uv = &result.uv_handoff[0];
    assert!(dir.0.join("uv/item").join(&uv.mesh_path).exists());
    let pair = &result.bake_handoff.unwrap().pairs[0];
    assert_eq!(
        pair.cage.as_ref().unwrap().topology_hash,
        pair.low_poly.topology_hash
    );
    assert!(dir.0.join("bake").join(&pair.high_poly.path).exists());
    let path = dir.0.join("uv/item/attachment.json");
    let data = vec![[0.25, 0.75]; uv.corner_count as usize];
    let mut manifest = json!({
        "schema_version":1,"kind":"uv_attachment","part_id":"item","variant":"default",
        "source_geometry_hash":uv.geometry_hash,"source_topology_hash":uv.topology_hash,"channel":"uv0",
        "encoding":"float32x2","indexing":"corner","corner_map":uv.corner_map_path,"data":data
    });
    fs::write(&path, manifest.to_string()).unwrap();
    let attach = json!({"op":"attach_uv","resource":"uv_file","part":"item","channel":"uv0"});
    let result = patch(
        &mut s,
        "external",
        json!([attach,{"op":"uv_transform","part":"item","channel":"uv0","offset":[0.5,0]}]),
    );
    assert_eq!(result.recomputed_geometry, 0);
    let part = s.world().unwrap().part("item").unwrap();
    assert_eq!(part.mesh.corner_uvs["uv0"][0].x, 0.25);
    assert_eq!(part.mesh.corner_uvs["uv0.transformed"][0].x, 0.75);
    manifest["data"] = json!([[0, 0]]);
    fs::write(path, manifest.to_string()).unwrap();
    assert!(s.build().is_err());
    assert_eq!(
        s.world().unwrap().part("item").unwrap().geometry_hash,
        uv.geometry_hash
    );
    patch(
        &mut s,
        "detach",
        json!([{"op":"reset_uv_transform","part":"item","channel":"uv0"},{"op":"detach_uv","part":"item","channel":"uv0"}]),
    );
    assert!(
        s.world()
            .unwrap()
            .part("item")
            .unwrap()
            .mesh
            .corner_uvs
            .is_empty()
    );
}
#[test]
fn compact_allocated_ids_retry_and_destructive_confirmation() {
    let mut s = load("windowed-wall");
    for rev in [1, 2] {
        let req: CompactPatchRequest = serde_json::from_value(
            json!({"s":"WindowedWall","r":rev,"id":format!("sub{rev}"),"do":[["sub","post",1,1]]}),
        )
        .unwrap();
        let result = s.patch_compact(req.clone(), None).unwrap();
        assert_eq!(result, s.patch_compact(req, None).unwrap());
    }
    let before = s.world().unwrap().part("post").unwrap().geometry_hash;
    patch(
        &mut s,
        "collapse",
        json!([{"op":"collapse_modifiers","part":"post","through":"subdivide.2","checkpoint_id":"committed","confirm_destructive":true}]),
    );
    assert_eq!(
        s.world().unwrap().part("post").unwrap().geometry_hash,
        before
    );
    let thaw=serde_json::from_value(json!({"schema_version":1,"scene_id":"WindowedWall","base_revision":4,"operation_id":"bad_thaw","ops":[{"op":"thaw_checkpoint","part":"post","checkpoint_id":"committed"}]})).unwrap();
    assert!(s.patch(thaw, None).is_err());
    assert_eq!(s.revision(), Revision(4));
}
#[test]
fn capture_modes_styles_and_reference_layer() {
    let dir = Temp::new("modes");
    let mut s = load("windowed-wall");
    let capture = |s: &mut Session, value| {
        s.inspect(serde_json::from_value(value).unwrap(), &dir.0)
            .unwrap()
    };
    let desc = s.describe();
    for (i, mode) in desc.modes.iter().enumerate() {
        let mut req = json!({"mode":mode,"style":desc.styles[i%desc.styles.len()],"size":[129,97],"preset":"custom","target":"wall","hide":["floor"]});
        if *mode == polykeel_ir::InspectMode::CreaseMask {
            req["crease_mask_channel"] = json!("crease");
        }
        let out = capture(&mut s, req);
        assert_png(&out.paths[0], (129, 97));
        assert!(!out.drawn_instances.iter().any(|id| id == "floor"));
    }
    for e in ["wall/v:0", "wall/e:0", "wall/f:0"] {
        let out = capture(&mut s, json!({"target":e,"isolate":true,"size":96}));
        assert_png(&out.paths[0], (96, 96));
        assert!(out.drawn_instances.iter().all(|id| id == "wall"));
    }
    let preview = capture(
        &mut s,
        json!({"target":"post","visibility":"ghost","preset":"vision512"}),
    );
    assert_png(&preview.paths[0], (512, 512));
    let path = &preview.paths[0];
    s.review_patch(serde_json::from_value(json!({"schema_version":1,"scene_id":"WindowedWall","operation_id":"overlay","base_review_revision":0,
        "ops":[{"op":"add_reference_image","image":{"id":"drawing","mode":"camera_overlay","camera":"front","projection":"orthographic","uri":path,
        "opacity":1,"enabled":true,"fit":"contain","blend":"alpha","depth_mode":"overlay"}}]})).unwrap()).unwrap();
    let overlay = capture(
        &mut s,
        json!({"target":"wall","views":["front"],"refs":["drawing"],"preset":"detail768"}),
    );
    let model = capture(
        &mut s,
        json!({"target":"wall","views":["front"],"refs":["drawing"],"preset":"detail768","compare_layer":"model_only"}),
    );
    assert_ne!(
        fs::read(&model.paths[0]).unwrap(),
        fs::read(&overlay.paths[0]).unwrap()
    );
    let review = capture(
        &mut s,
        json!({"target":"wall","views":["front"],"refs":["drawing"],"preset":"review1024","compare_layer":"reference_only"}),
    );
    assert_png(&review.paths[0], (1024, 1024));
    assert!(review.drawn_instances.is_empty());
    let req = json!({"target":"wall","style":"textured_lit","isolate":true,"preset":"quick384"});
    let plain = capture(&mut s, req.clone());
    let h = s.world().unwrap().part("wall").unwrap().geometry_hash;
    let applied = patch(
        &mut s,
        "texture",
        json!([{
            "op":"set_texture","material":"stone","slot":"albedo","texture":{"uri":path}
        }]),
    );
    assert_eq!(applied.recomputed_geometry, 0);
    let textured = capture(&mut s, req.clone());
    assert_ne!(
        fs::read(&plain.paths[0]).unwrap(),
        fs::read(&textured.paths[0]).unwrap()
    );
    let projected = patch(
        &mut s,
        "project",
        json!([{
            "op":"uv_project","part":"wall","method":"box","channel":"uv0","output":"authored"
        }]),
    );
    assert_eq!(projected.recomputed_geometry, 0);
    let before = capture(&mut s, req.clone());
    let shifted = patch(
        &mut s,
        "transform",
        json!([{
            "op":"uv_transform","part":"wall","channel":"uv0","offset":[0.3,0.4],"flip_u":true
        }]),
    );
    assert_eq!(shifted.recomputed_geometry, 0);
    let after = capture(&mut s, req);
    assert_ne!(
        fs::read(&before.paths[0]).unwrap(),
        fs::read(&after.paths[0]).unwrap()
    );
    assert_eq!(s.world().unwrap().part("wall").unwrap().geometry_hash, h);
}
#[test]
fn straight_polyline_rope_subdivides_only_for_twist() {
    // Each triangular span adds six side triangles, plus two caps per rope.
    for (twist, expected) in [(0, 8), (180, 194)] {
        let scene = json!({
            "schema_version":1, "scene_id":"rope_test",
            "nodes":{"string":{"op":"rope","radius":0.01,"segments":3,"twist_deg":twist,
                "path":{"kind":"polyline","points":[[0,0,0],[0,0,2]]}}},
            "parts":{"piece":{"geometry":"string"}}
        });
        let mut s = Session::new();
        s.load_inline(serde_json::from_value(scene).unwrap(), None, false, None)
            .unwrap();
        assert_eq!(
            s.build().unwrap().total_triangles,
            expected,
            "twist={twist}"
        );
    }
}
#[test]
fn remaining_node_operations_build_through_the_dag() {
    let dir = Temp::new("generators");
    fs::write(
        dir.0.join("tri.obj"),
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )
    .unwrap();
    let path = json!({"kind":"polyline","points":[[0,0,0],[0,0,2]]});
    let inputs = [
        json!({"op":"cone","bottom_radius":1,"top_radius":0,"height":2,"segments":12}),
        json!({"op":"icosphere","radius":1,"subdivisions":1}),
        json!({"op":"capsule","radius":0.3,"height":2,"segments":12,"rings":4}),
        json!({"op":"torus","major_radius":1,"minor_radius":0.2,"major_segments":16,"minor_segments":8}),
        json!({"op":"prism","radius":1,"height":2,"sides":5,"axis":[1,0,0]}),
        json!({"op":"tube","path":path,"outer_radius":0.2,"inner_radius":0.1,"segments":8}),
        json!({"op":"arch","width":2,"height":3,"depth":0.3,"segments":12}),
        json!({"op":"plane","center":[0,0,0],"size":[2,3],"up_hint":[0,0,1]}),
        json!({"op":"grid","size":[1,2],"subdivisions_x":3,"subdivisions_y":2}),
        json!({"op":"extrude","profile":"difference","depth":0.3}),
        json!({"op":"loft","sections":[{"profile":"outer"},{"profile":"outer","transform":{"translation":[0,0,2]}}]}),
        json!({"op":"rope","path":path,"radius":0.2,"segments":12,"twist_deg":20}),
        json!({"op":"ribbon","path":path,"width":0.2}),
        json!({"op":"curve_wall","path":path,"height":1,"thickness":0.1,"frame":"upright"}),
        json!({"op":"curve_shell","path":path,"profile":"inner","thickness":0.03}),
        json!({"op":"molding","path":path,"profile":"inner"}),
        json!({"op":"grid_array","input":"a","count":[2,2,1],"step":[2,2,0]}),
        json!({"op":"mirror","input":"a","normal":[1,0,0],"point":[-1,0,0]}),
        json!({"op":"union","inputs":["a","b"]}),
        json!({"op":"intersect","inputs":["a","b"]}),
        json!({"op":"poly_build","vertices":[[0,0,0],[1,0,0],[0,1,0]],"faces":[[0,1,2]],"face_tags":[["panel"]]}),
        json!({"op":"proxy_collider","input":"a","kind":"bounds"}),
        json!({"op":"projection_cage","low":"a","offset":0.02}),
        json!({"op":"import_mesh","resource":"obj","fit":{"mode":"preserve"},"orientation":{"up":"+Y","forward":"+Z"},"pivot":"preserve","repair":{},"budget":{"max_triangles":2}}),
    ];
    for value in inputs {
        let op = value["op"].as_str().unwrap();
        let scene = json!({"schema_version":1,"scene_id":"ops",
            "resources":{"obj":{"kind":"mesh","uri":"tri.obj"}},
            "nodes":{
                "result":value,
                "a":{"op":"box","min":[0,0,0],"size":[1,1,1]},
                "b":{"op":"box","min":[0.5,0.5,0.5],"size":[1,1,1]},
                "outer":{"op":"profile","outer":[[-1,-1],[1,-1],[1,1],[-1,1]]},
                "inner":{"op":"profile","outer":[[-0.2,-0.2],[0.2,-0.2],[0.2,0.2],[-0.2,0.2]]},
                "difference":{"op":"profile_boolean","inputs":["outer","inner"],"mode":"subtract"}
            },"parts":{"piece":{"geometry":"result"}}
        });
        let doc =
            SceneDocument::parse_json(&scene.to_string()).unwrap_or_else(|e| panic!("{op}: {e}"));
        let mut s = Session::new();
        s.load_inline(doc, Some(dir.0.clone()), false, None)
            .unwrap();
        let summary = s.build().unwrap_or_else(|e| panic!("{op}: {e}"));
        assert!(summary.total_triangles > 0, "{op}");
        assert_eq!(s.build().unwrap().recomputed_geometry, 0);
    }
}
#[test]
fn remaining_modifiers_toggle_back_to_control() {
    let inputs = [
        json!({"kind":"displace","amount":0.01,"frequency":2,"seed":1}),
        json!({"kind":"hard_edge"}),
        json!({"kind":"uv_seam"}),
        json!({"kind":"qem_decimate","target_ratio":0.8}),
        json!({"kind":"projection_cage","offset":0.01}),
        json!({"kind":"mesh_edit","edits":[{"op":"tag","target":"piece/f:0","tag":"detail"}]}),
        json!({"kind":"soft_move","target":"piece/v:0","translation":[0.01,0,0],"radius":0.2,"falloff":0.2,"curve":"smoothstep","distance_metric":"connected"}),
        json!({"kind":"weld","distance":0.001,"scope":"part"}),
        json!({"kind":"edge_finish","width":0.02,"angle_deg":30,"segments":2,"weighted_normals":true}),
        json!({"kind":"edge_curve","width":0.02,"segments":2,"profile":0.5}),
        json!({"kind":"field_blend","field":"blob","mode":"smooth_union","k":0.1}),
    ];
    for mut m in inputs {
        m["id"] = json!("test");
        m["enabled"] = json!(true);
        let scene = json!({"schema_version":1,"scene_id":"stack","nodes":{
            "control":{"op":"box","min":[0,0,0],"size":[1,1,1]},
            "blob":{"op":"field_primitive","shape":"sphere","center":[0,0,0],"radius":0.05}
        },"parts":{"piece":{"geometry":"control","modifiers":[m]}}});
        let mut s = Session::new();
        s.load_inline(
            SceneDocument::parse_json(&scene.to_string()).unwrap(),
            None,
            false,
            None,
        )
        .unwrap();
        s.build().unwrap_or_else(|e| panic!("{m}: {e}"));
        let control = s
            .world()
            .unwrap()
            .part("piece")
            .unwrap()
            .control_surface
            .clone();
        let result = patch(
            &mut s,
            "off",
            json!([{"op":"set_modifier_enabled","part":"piece","modifier_id":"test","enabled":false}]),
        );
        assert_eq!(result.recomputed_geometry, 0);
        let p = s.world().unwrap().part("piece").unwrap();
        assert_eq!(p.geometry_hash, control.geometry_hash().unwrap());
        assert_eq!(p.topology_hash, control.topology_hash());
    }
}
#[test]
fn transformed_noisy_fields_build_and_reuse_their_inputs() {
    let scene = json!({"schema_version":1,"scene_id":"fields","nodes":{
        "body":{"op":"field_primitive","shape":"rounded_box","min":[-0.4,-0.4,-0.4],"size":[0.8,0.8,0.8],"radius":0.1},
        "cap":{"op":"field_primitive","shape":"ellipsoid","center":[0,0,0],"radii":[0.5,0.42,0.35]},
        "tube":{"op":"field_primitive","shape":"cylinder","center":[0,0,0],"axis":[0,1,0],"radius":0.33,"height":1},
        "tip":{"op":"field_primitive","shape":"cone","center":[0,0,0],"axis":[0,1,0],"bottom_radius":0.5,"top_radius":0,"height":1.1},
        "floor":{"op":"field_primitive","shape":"plane","normal":[0,-1,0],"offset":0.3},
        "top":{"op":"field_primitive","shape":"height_noise","height":0.24,"amplitude":0.04,"frequency":3,"octaves":4,"seed":1},
        "round":{"op":"field_boolean","mode":"smooth_intersection","inputs":["body","cap"],"k":0.08},
        "core":{"op":"field_boolean","mode":"union","inputs":["tube","tip"]},
        "shape":{"op":"field_boolean","mode":"intersection","inputs":["round","core"]},
        "slice":{"op":"field_boolean","mode":"intersection","inputs":["floor","top"]},
        "cut":{"op":"field_boolean","mode":"intersection","inputs":["shape","slice"]},
        "move":{"op":"field_transform","input":"cut","transform":{"translation":[1,0,0],"scale":[-1,0.8,1]}},
        "noise":{"op":"field_displace","input":"move","amplitude":0.015,"frequency":5,"octaves":3,"seed":42},
        "surface":{"op":"field_surface","field":"noise","method":"surface_nets","voxel_size":0.05,
            "bounds":{"min":[0.4,-0.6,-0.6],"max":[1.6,0.6,0.6]},"max_cells":20000}
    },"parts":{"piece":{"geometry":"surface"}}});
    let doc = SceneDocument::parse_json(&scene.to_string()).unwrap();
    let count = doc.nodes.len();
    let mut s = Session::new();
    s.load_inline(doc, None, false, None).unwrap();
    let first = s.build().unwrap();
    assert_eq!(first.recomputed_nodes.len(), count);
    assert!(first.total_triangles > 0);
    let bounds = s.world().unwrap().bounds.unwrap();
    assert!((bounds.center().x - 1.).abs() < 0.05);
    assert!((bounds.min.y + 0.24).abs() < 0.03);
    assert_eq!(s.build().unwrap().cached_nodes.len(), count);
}
#[test]
fn field_blend_on_analytic_source_matches_smooth_boolean() {
    let scene = json!({"schema_version":1,"scene_id":"sdf","nodes":{
        "a":{"op":"field_primitive","shape":"sphere","center":[0,0,0],"radius":0.5},
        "b":{"op":"field_primitive","shape":"sphere","center":[0.4,0,0],"radius":0.4},
        "both":{"op":"field_boolean","mode":"smooth_union","inputs":["a","b"],"k":0.15},
        "base":{"op":"field_surface","method":"surface_nets","field":"a","bounds":{"min":[-1,-1,-1],"max":[1,1,1]},"voxel_size":0.1,"max_cells":20000},
        "reference":{"op":"field_surface","method":"surface_nets","field":"both","bounds":{"min":[-1,-1,-1],"max":[1,1,1]},"voxel_size":0.1,"max_cells":20000}
    },"parts":{"blend":{"geometry":"base","modifiers":[{"id":"blend","kind":"field_blend","field":"b","mode":"smooth_union","k":0.15,"enabled":true}]},"other":{"geometry":"reference"}}});
    let mut s = Session::new();
    s.load_inline(serde_json::from_value(scene).unwrap(), None, false, None)
        .unwrap();
    s.build().unwrap();
    let world = s.world().unwrap();
    assert_eq!(
        world.part("blend").unwrap().geometry_hash,
        world.part("other").unwrap().geometry_hash
    );
}
#[test]
fn placement_validation_and_rejection_keep_previous_world() {
    let scene = json!({"schema_version":1,"scene_id":"checks","nodes":{
        "solid":{"op":"box","min":[0,0,0],"size":[1,1,1]},
        "small":{"op":"box","min":[0,0,0],"size":[0.5,0.5,0.5]}
    },"parts":{
        "floor":{"geometry":"solid"},
        "floating":{"geometry":"small","transform":{"translation":[0.1,2,0.1]}},
        "seated":{"geometry":"small","transform":{"translation":[0.2,3,0.2]}},
        "offset":{"geometry":"solid","variants":{"high":{"geometry":"solid"},"low":{"geometry":"small"}}}
    },"relations":{
        "support":{"kind":"supported_by","mode":"validate","part":"floating","support":"floor"},
        "seat":{"kind":"on_top_of","part":"seated","support":"floor"},
        "offset":{"kind":"offset_from","source":"offset","target":"floor","offset":[0.4,0,0.3]}
    },"checks":{
        "support":{"kind":"support","relations":["support"],"max_gap":0.001,"min_area_ratio":0.8},
        "topology":{"kind":"topology","parts":["seated"]},
        "penetration":{"kind":"penetration","parts":["offset","floor"]},
        "clearance":{"kind":"clearance","part":"seated","obstacles":["floor"],"clearance":0.1},
        "floor_gap":{"kind":"floor_gap","parts":["offset"],"floor":"floor","max_gap":0.01},
        "coplanar":{"kind":"exposed_coplanar","parts":["floor","offset"]},
        "lod":{"kind":"lod_deviation","part":"offset","reference":"high","variant":"low","max_distance":0.01}
    }});
    let mut s = Session::new();
    s.load_inline(serde_json::from_value(scene).unwrap(), None, false, None)
        .unwrap();
    let report = s.check(ValidateRequest::default()).unwrap();
    assert_eq!(report.checks_run.len(), 7);
    for code in [
        DiagnosticCode::Floating,
        DiagnosticCode::Penetration,
        DiagnosticCode::ClearanceBlocked,
        DiagnosticCode::FloorGap,
        DiagnosticCode::LodDeviation,
    ] {
        assert!(
            report.diagnostics.iter().any(|d| d.code == code),
            "{code:?} {:?}",
            report.diagnostics
        );
    }
    let seated = &s.world().unwrap().part("seated").unwrap();
    assert!((s.world().unwrap().placed(seated).world_aabb.min.y - 1.).abs() < 1e-8);
    let req = serde_json::from_value(
        json!({"schema_version":1,"scene_id":"checks","operation_id":"reject","base_revision":1,
        "ops":[{"op":"set_transform","part":"floating","transform":{"translation":[0,5,0]}}],
        "validate":{"scope":"affected","checks":["support"],"reject_on":["error"]}}),
    )
    .unwrap();
    let result = s.patch(req, None).unwrap();
    assert!(!result.applied);
    assert_eq!(s.revision(), Revision(1));
    let world = s.world().unwrap();
    assert_eq!(
        world
            .placed(world.part("floating").unwrap())
            .transform
            .translation
            .y,
        2.
    );
}

fn model(mut scene: Value) -> Session {
    scene["schema_version"] = json!(1);
    scene["scene_id"] = json!("model");
    let mut s = Session::new();
    s.load_inline(
        SceneDocument::parse_json(&scene.to_string()).unwrap(),
        None,
        false,
        None,
    )
    .unwrap();
    s.build().unwrap();
    s
}

fn select(s: &mut Session, selector: Value) -> Vec<Selection> {
    s.query(QueryRequest {
        selector: Some(serde_json::from_value(selector).unwrap()),
        ..QueryRequest::new("select")
    })
    .unwrap()
    .selections
}

fn bore_scene() -> Value {
    json!({"nodes":{
        "stock":{"op":"box","min":[-1,-1,-0.25],"size":[2,2,0.5]},
        "cylinder":{"op":"cylinder","center":[0,0,0],"axis":[0,1,0],"height":2,"radius":0.25,"segments":32},
        "tool":{"op":"transform","input":"cylinder","transform":{"translation":[0.4,0.2,0],"rotation_xyzw":[FRAC_1_SQRT_2,0,0,FRAC_1_SQRT_2]}},
        "body":{"op":"subtract","base":"stock","cutters":["tool"],"cut_tag":"bore"}
    },"parts":{"plate":{"geometry":"body"}}})
}

#[test]
fn transformed_bore_boundary_and_clamped_finish() {
    let mut s = model(bore_scene());
    let selector =
        json!({"domain":"edge","where":{"geometric":{"kind":"cut_boundary","tag":"bore"}}});
    let result = select(&mut s, selector.clone());
    let stats = result[0].edge_stats.as_ref().unwrap();
    assert!(stats.convex >= 64 && stats.suggested_max_width > 0.);
    assert_eq!(stats.convex, result[0].indices.len());
    assert!(
        select(
            &mut s,
            json!({"domain":"edge","where":{"geometric":{"kind":"cut_boundary","tag":"elsewhere"}}})
        )
        .is_empty()
    );
    let p = s.world().unwrap().part("plate").unwrap();
    let m = &p.evaluated.mesh;
    let edges = m
        .adjacency()
        .unwrap()
        .incidence
        .into_keys()
        .collect::<Vec<_>>();
    for i in &result[0].indices {
        let v = m.vertices[edges[*i as usize].0 as usize];
        assert!(
            ((v.x - 0.4).hypot(v.y - 0.2) - 0.25).abs() < 0.002 && (v.z.abs() - 0.25).abs() < 1e-6
        );
    }
    let before = p.mesh.signed_volume().unwrap();
    assert!((1.90..1.91).contains(&before));
    let result = patch(
        &mut s,
        "finish",
        json!([{"op":"insert_modifier","part":"plate","modifier":{
        "id":"rim","kind":"edge_finish","enabled":true,"selector":selector,"width":0.5,"angle_deg":30,
        "segments":3,"weighted_normals":true,"clamp_overlap":true}}]),
    );
    assert!(result.applied);
    let widths = &s.status().last_build.unwrap().applied_bevel_widths["plate/rim"];
    assert_eq!(widths.len(), 2);
    assert!(widths.iter().all(|&w| w > 0. && w < 0.5));
    let tri = &s.world().unwrap().part("plate").unwrap().mesh;
    assert!(tri.check_manifold_stats().unwrap().is_closed_manifold());
    assert!(tri.signed_volume().unwrap() < before);
}

#[test]
fn patch_auxiliary_nodes_in_reverse_order_and_reuse_tool() {
    let nodes = &bore_scene()["nodes"];
    let mut s = model(
        json!({"nodes":{"stock":nodes["stock"],"body":nodes["stock"]},"parts":{"plate":{"geometry":"body"}}}),
    );
    let ops: Vec<_> = ["body", "tool", "cylinder"]
        .iter()
        .map(|&node| json!({"op":"replace_node","node":node,"value":nodes[node]}))
        .collect();
    assert!(patch(&mut s, "bore", json!(ops)).applied);
    assert_eq!(s.world().unwrap().parts.len(), 1);
    let mut tool = nodes["tool"].clone();
    tool["transform"]["translation"] = json!([-0.4, 0.2, 0]);
    let changed = patch(
        &mut s,
        "move",
        json!([{"op":"replace_node","node":"tool","value":tool}]),
    );
    assert_eq!(
        changed
            .recomputed_nodes
            .iter()
            .map(|n| n.as_str())
            .collect::<Vec<_>>(),
        ["tool", "body"]
    );
    assert!(
        s.status()
            .last_build
            .unwrap()
            .cached_nodes
            .iter()
            .any(|n| n.as_str() == "cylinder")
    );
}

#[test]
fn bracket_finish_combines_concave_and_convex_edges() {
    let mut s = model(json!({"nodes":{
        "section":{"op":"profile","outer":[[0,0],[2,0],[2,1],[1,1],[1,2],[0,2]]},
        "body":{"op":"extrude","profile":"section","depth":1}
    },"parts":{"part":{"geometry":"body"}}}));
    let selector = json!({"domain":"edge","where":{"or":[{"geometric":{"kind":"convex"}},{"geometric":{"kind":"concave"}}]}});
    let result = select(&mut s, selector.clone());
    let stats = result[0].edge_stats.as_ref().unwrap();
    assert_eq!((stats.convex, stats.concave), (17, 1));
    assert_eq!(
        select(
            &mut s,
            json!({"domain":"edge","where":{"geometric":{"kind":"concave"}}})
        )[0]
        .indices
        .len(),
        1
    );
    assert!(patch(&mut s,"round",json!([{"op":"insert_modifier","part":"part","modifier":{"kind":"edge_finish","id":"round","enabled":true,"selector":selector,"width":0.03,"angle_deg":30,"segments":3,"weighted_normals":true}}])).applied);
    assert!(
        s.world()
            .unwrap()
            .part("part")
            .unwrap()
            .mesh
            .check_manifold_stats()
            .unwrap()
            .is_closed_manifold()
    );
}

#[test]
fn sharp_excludes_plane_boundary_and_top_matches_stack_space() {
    let mut s = model(
        json!({"nodes":{"surface":{"op":"plane","center":[0,0,0],"size":[1,1]}},"parts":{"sheet":{"geometry":"surface"}}}),
    );
    assert!(
        select(
            &mut s,
            json!({"domain":"edge","where":{"geometric":{"kind":"sharp"}}})
        )
        .is_empty()
    );
    let sel = select(
        &mut s,
        json!({"domain":"edge","where":{"geometric":{"kind":"boundary"}}}),
    );
    assert_eq!(sel[0].edge_stats.as_ref().unwrap().boundary, 4);
    let local = json!({"domain":"face","where":{"geometric":{"kind":"top"}}});
    let world = json!({"domain":"face","space":"world","where":{"geometric":{"kind":"top"}}});
    let mut s = model(
        json!({"nodes":{"box":{"op":"box","min":[0,0,0],"size":[1,1,1]}},
        "parts":{"p":{"geometry":"box","transform":{"rotation_xyzw":[0,0,FRAC_1_SQRT_2,FRAC_1_SQRT_2]},
        "modifiers":[{"kind":"mesh_edit","id":"label","enabled":true,"edits":[
            {"op":"tag","tag":"local","target":local},{"op":"tag","tag":"world","target":world}]}]}}}),
    );
    let top = |s: &mut Session, selector: Value, tag: &str| {
        let ids = select(s, selector)[0].indices.clone();
        assert_eq!(ids.len(), 1);
        assert_eq!(
            ids,
            select(s, json!({"domain":"face","where":{"semantic":{"tag":tag}}}))[0].indices
        );
        assert_eq!(ids,select(s,json!({"domain":"face","space":tag,"where":{"geometric":{"kind":"normal_within","normal":[0,1,0],"angle_deg":1}}}))[0].indices);
        ids
    };
    let l = top(&mut s, local.clone(), "local");
    assert_ne!(l, top(&mut s, world.clone(), "world"));
    patch(
        &mut s,
        "rotate",
        json!([{"op":"set_transform","part":"p","transform":{"rotation_xyzw":[0,0,0,1]}}]),
    );
    assert_eq!(l, top(&mut s, world, "world"));
}

#[test]
fn cut_group_material_covers_every_cutter_face() {
    let mut scene = bore_scene();
    scene["materials"] = json!({"paint":{"base_color":[1,0,0,1]}});
    let group = json!({"domain":"face_group","where":{"semantic":{"face_group":"cut"}},"guard":{"expected_count":1}});
    scene["parts"]["plate"]["material_overrides"] = json!([{"selector":group,"material":"paint"}]);
    let mut s = model(scene);
    let ids = &select(&mut s, group)[0].indices;
    assert!(ids.len() > 32);
    for predicate in [
        json!({"generated_by":"tool"}),
        json!({"generated_by":"cylinder"}),
        json!({"tag":"bore"}),
        json!({"material":"paint"}),
        json!({"role":"cut"}),
    ] {
        assert_eq!(
            *ids,
            select(
                &mut s,
                json!({"domain":"face","where":{"semantic":predicate}})
            )[0]
            .indices
        );
    }
    for op in ["union", "intersect"] {
        let mut scene = bore_scene();
        scene["nodes"]["body"] = json!({"op":op,"inputs":["stock","tool"]});
        let mut s = model(scene);
        let faces = select(
            &mut s,
            json!({"domain":"face","where":{"semantic":{"generated_by":"tool"}}}),
        );
        assert!(
            faces[0].indices.len()
                < s.world()
                    .unwrap()
                    .part("plate")
                    .unwrap()
                    .evaluated
                    .faces
                    .len()
        );
    }
}

#[test]
fn zero_strength_and_width_then_tagged_inset_and_extrusion() {
    let mut s = model(
        json!({"nodes":{"box":{"op":"box","min":[0,0,0],"size":[1,1,1]}},
        "parts":{"p":{"geometry":"box","modifiers":[
            {"kind":"crease","enabled":true,"id":"off","sharpness":3,"strength":0},
            {"kind":"edge_finish","enabled":true,"id":"shade","width":0,"angle_deg":30,"weighted_normals":true,"segments":1,
                "selector":{"domain":"edge","where":{"geometric":{"kind":"sharp"}}}}
        ]}}}),
    );
    let p = s.world().unwrap().part("p").unwrap();
    assert!(p.evaluated.edge_creases.is_empty());
    assert_eq!(p.control_hash, p.geometry_hash);
    assert_eq!(p.mesh.corner_normals.len(), 36);
    let cap =
        json!({"domain":"face","where":{"semantic":{"tag":"inner"}},"guard":{"expected_count":1}});
    patch(
        &mut s,
        "raise",
        json!([{"op":"insert_modifier","part":"p","modifier":{"kind":"mesh_edit","id":"detail","enabled":true,"edits":[
            {"op":"inset_face","target":{"domain":"face","where":{"geometric":{"kind":"top"}}},"width":0.1,"tag":"inner"},
            {"op":"extrude_face","target":cap,"distance":0.2,"tag":"inner"}
        ]}}]),
    );
    let i = select(&mut s, cap)[0].indices[0];
    let p = s.world().unwrap().part("p").unwrap();
    let m = &p.evaluated;
    assert!(
        m.faces[i as usize]
            .vertices
            .iter()
            .all(|&v| (m.vertices[v as usize].y - 1.2).abs() < 1e-9)
    );
    assert!((p.mesh.signed_volume().unwrap() - 1.128).abs() < 1e-9);
    assert!(p.mesh.check_manifold_stats().unwrap().is_closed_manifold());
}

#[test]
fn loft_resamples_rings_and_ends_in_one_pole_and_arch_styles_build() {
    let s = model(json!({"nodes":{
        "square":{"op":"profile","outer":[[-1,-1],[1,-1],[1,1],[-1,1]]},
        "oct":{"op":"profile","outer":[[-0.6,-0.3],[-0.3,-0.6],[0.3,-0.6],[0.6,-0.3],[0.6,0.3],[0.3,0.6],[-0.3,0.6],[-0.6,0.3]]},
        "roof":{"op":"loft","sections":[{"profile":"square"},{"profile":"oct","transform":{"translation":[0,0,1]}},{"pole":[0,0,3]}]},
        "arch":{"op":"arch","width":2,"height":3,"depth":0.4,"segments":16,"style":"pointed"},
        "ogee":{"op":"arch","width":2,"height":3,"depth":0.4,"segments":16,"style":"ogee"},
        "round":{"op":"arch","width":2,"height":3,"depth":0.4,"segments":16},
        "trim":{"op":"profile","outer":[[-1,-1],[1,-1],[1,1],[-1,1]],"fillet_radius":0.1,"offset":0.2},
        "rim":{"op":"extrude","profile":"trim","depth":0.2}
    },"parts":{"tip":{"geometry":"roof"},"a":{"geometry":"arch"},"o":{"geometry":"ogee"},"r":{"geometry":"round"},"trim":{"geometry":"rim"}}}));
    let w = s.world().unwrap();
    for p in w.parts.values() {
        assert!(p.mesh.check_manifold_stats().unwrap().is_closed_manifold());
        assert!(p.mesh.signed_volume().unwrap() > 0.);
    }
    let tip = &w.part("tip").unwrap().mesh;
    assert_eq!(tip.positions.len(), 17);
    assert_eq!(tip.positions.iter().filter(|v| v.z == 3.).count(), 1);
    assert_ne!(
        w.part("a").unwrap().geometry_hash,
        w.part("r").unwrap().geometry_hash
    );
    assert_ne!(
        w.part("o").unwrap().geometry_hash,
        w.part("a").unwrap().geometry_hash
    );
    let trim = &w.part("trim").unwrap().mesh;
    assert!(trim.positions.len() > 8);
    assert!((trim.compute_aabb().unwrap().size().x - 2.4).abs() < 1e-6);
}

#[test]
fn planar_redundancy_is_advisory_per_part() {
    let mut s = model(json!({"nodes":{
        "box":{"op":"box","min":[0,0,0],"size":[1,1,1]},
        "plane":{"op":"grid","size":[1,1],"subdivisions_x":10,"subdivisions_y":10}
    },"parts":{"cube":{"geometry":"box"},"sheet":{"geometry":"plane"}}}));
    let report = s.check(ValidateRequest::default()).unwrap();
    assert!(report.passed && report.diagnostics.is_empty());
    assert_eq!(report.planar_redundancy["cube"].redundant_triangles, 0);
    let grid = &report.planar_redundancy["sheet"];
    assert_eq!(grid.total_triangles, 200);
    assert!(grid.redundancy_ratio >= 0.9);
    assert_eq!(
        json!(report)["planar_redundancy"]["sheet"]["redundant_triangles"],
        grid.redundant_triangles
    );
}

#[test]
fn twenty_multimaterial_instances_share_glb_mesh_and_keep_slots() {
    let dir = Temp::new("multi");
    let mut scene = json!({"nodes":{"box":{"op":"box","min":[0,0,0],"size":[1,1,1]}},
        "materials":{"base":{"base_color":[0,1,0,1]},"top":{"base_color":[1,0,0,1]},"blue":{"base_color":[0,0,1,1]}},
        "parts":{"p":{"geometry":"box","material":"base","material_overrides":[
            {"selector":{"domain":"face","where":{"geometric":{"kind":"top"}}},"material":"top"}
        ]}},"instances":{}});
    for i in 1..=20 {
        scene["instances"][format!("i{i}")] =
            json!({"part":"p","transform":{"translation":[i*2,0,0]}});
    }
    for replace in [false, true] {
        if replace {
            scene["instances"]["i20"]["material"] = json!("blue");
        }
        let mut s = model(scene.clone());
        let out = s
            .compile(CompileRequest {
                output_dir: dir.0.clone(),
                base_name: format!("instances{replace}"),
                ..Default::default()
            })
            .unwrap();
        let bytes = fs::read(out.geometry_path).unwrap();
        assert_eq!(&bytes[..4], b"glTF");
        let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let glb: Value = serde_json::from_slice(&bytes[20..20 + len]).unwrap();
        let nodes = glb["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 21);
        let meshes = glb["meshes"].as_array().unwrap();
        assert_eq!(meshes.len(), 1 + usize::from(replace));
        let mut blue = 0;
        for node in nodes {
            let groups = meshes[node["mesh"].as_u64().unwrap() as usize]["primitives"]
                .as_array()
                .unwrap();
            assert_eq!(groups.len(), 2);
            let mut has_top = false;
            for group in groups {
                let material = &glb["materials"][group["material"].as_u64().unwrap() as usize];
                let slot = material["name"].as_str().unwrap();
                let color = &material["pbrMetallicRoughness"]["baseColorFactor"];
                assert_eq!(
                    color
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_f64().unwrap())
                        .collect::<Vec<_>>(),
                    scene["materials"][slot]["base_color"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_f64().unwrap())
                        .collect::<Vec<_>>()
                );
                has_top |= slot == "top";
                blue += usize::from(slot == "blue");
            }
            assert!(has_top);
        }
        assert_eq!(blue, usize::from(replace));
    }
}

#[test]
fn sweep_limit_and_soft_move_falloff_reach_the_kernel() {
    let mut s = model(json!({"nodes":{
        "section":{"op":"profile","outer":[[-0.1,-0.1],[0.1,-0.1],[0.1,0.1],[-0.1,0.1]]},
        "curve":{"op":"sweep","profile":"section","path":{"kind":"polyline","points":[[0,0,0],[0,0,2],[2,0,2]]},"frame":"bishop","miter_limit":2},
        "grid":{"op":"grid","size":[2,2],"subdivisions_x":2,"subdivisions_y":2}
    },"parts":{"sweep":{"geometry":"curve"},"sheet":{"geometry":"grid","modifiers":[
        {"kind":"soft_move","id":"shift","enabled":true,"target":"sheet/v:4","translation":[0,0,1],"radius":0.5,"falloff":1,"curve":"linear","distance_metric":"euclidean"}
    ]}}}));
    let position = |s: &Session| s.world().unwrap().part("sheet").unwrap().evaluated.vertices[5].z;
    assert_eq!(position(&s), 0.5);
    patch(
        &mut s,
        "flat",
        json!([{"op":"set_modifier_parameter","part":"sheet","modifier_id":"shift","path":"falloff","value":0}]),
    );
    assert_eq!(position(&s), 0.);
    let mut curve = json!(s.document().unwrap().nodes)["curve"].clone();
    curve["miter_limit"] = json!(1.1);
    let req = json!({"schema_version":1,"scene_id":"model","operation_id":"limit","base_revision":s.revision(),"ops":[{"op":"replace_node","node":"curve","value":curve}]});
    let err = s
        .patch(serde_json::from_value(req).unwrap(), None)
        .unwrap_err();
    assert!(err.to_string().contains("miter limit"), "{err}");
}

#[test]
fn diagonal_free_edge_curve_and_selector_finish_match() {
    let mut scene = json!({"nodes":{"box":{"op":"poly_build","vertices":[[0,0,0],[1,0,0],[1,1,0],[0,1,0],[0,0,1],[1,0,1],[1,1,1],[0,1,1]],
        "faces":[[0,2,1],[0,3,2],[4,5,6],[4,6,7],[0,1,5],[0,5,4],[1,2,6],[1,6,5],[2,3,7],[2,7,6],[3,0,4],[3,4,7]]}},
        "parts":{"p":{"geometry":"box","modifiers":[{"kind":"edge_curve","id":"detail","enabled":true,"width":0.8,"segments":2,"clamp_overlap":true}]}}});
    let result = model(scene.clone());
    let applied = result.status().last_build.unwrap().applied_bevel_widths["p/detail"][0];
    assert!(applied > 0. && applied < 0.5);
    let mut finish = json!({"kind":"edge_finish","id":"detail","enabled":true,"width":0.04,"angle_deg":45,"segments":3,"weighted_normals":true,
        "breakup":{"amplitude":0.001,"scale":0.2,"seed":42}});
    scene["parts"]["p"]["modifiers"][0] = finish.clone();
    let reference = model(scene.clone());
    finish["selector"] =
        json!({"domain":"edge","where":{"geometric":{"kind":"sharp","min_angle_deg":0}}});
    scene["parts"]["p"]["modifiers"][0] = finish;
    let filtered = model(scene);
    let hash = |s: &Session| s.world().unwrap().part("p").unwrap().geometry_hash;
    assert_eq!(hash(&reference), hash(&filtered));
}

#[test]
fn closed_loft_joins_last_ring_without_caps() {
    let q = FRAC_1_SQRT_2;
    let s = model(json!({"nodes":{
        "square":{"op":"profile","outer":[[-0.2,-0.2],[0.2,-0.2],[0.2,0.2],[-0.2,0.2]]},
        "ring":{"op":"loft","closed_v":true,"sections":[
            {"profile":"square","transform":{"translation":[2,0,0]}},
            {"profile":"square","transform":{"translation":[0,0,2],"rotation_xyzw":[0,-q,0,q]}},
            {"profile":"square","transform":{"translation":[-2,0,0],"rotation_xyzw":[0,1,0,0]}},
            {"profile":"square","transform":{"translation":[0,0,-2],"rotation_xyzw":[0,q,0,q]}}
        ]}},"parts":{"loop":{"geometry":"ring"}}}));
    let tri = &s.world().unwrap().part("loop").unwrap().mesh;
    assert_eq!(tri.indices.len(), 32);
    assert!(tri.check_manifold_stats().unwrap().is_closed_manifold());
}

#[test]
fn oblique_bore_shares_wall_trims_across_coplanar_triangles() {
    for angle in [45_f64, 60., 75.] {
        let (sin, cos) = (angle.to_radians() / 2.).sin_cos();
        let mut scene = bore_scene();
        scene["nodes"]["cylinder"] = json!({"op":"cylinder","center":[0,0,0],"axis":[0,1,0],"height":3,"radius":0.2,"segments":24});
        scene["nodes"]["tool"]["transform"] =
            json!({"rotation_xyzw":[sin,0,0,cos],"translation":[0.32,0.05,0]});
        scene["parts"]["plate"]["modifiers"] = json!([{"kind":"edge_finish","enabled":true,"id":"round","width":0.1,"segments":3,"weighted_normals":true,"angle_deg":25,"clamp_overlap":true,"selector":{"domain":"edge","where":{"geometric":{"kind":"cut_boundary"}}}}]);
        let s = model(scene);
        let p = s.world().unwrap().part("plate").unwrap();
        assert!(p.mesh.check_manifold_stats().unwrap().is_closed_manifold());
        assert!(p.mesh.signed_volume().unwrap() < p.control_surface.signed_volume().unwrap());
    }
}

#[test]
fn world_tile_phase_and_glb_audit_distinguish_placements_from_bytes() {
    let scene = json!({
        "nodes":{"post":{"op":"box","min":[0,0,0],"size":[1,1,1]}},
        "parts":{"post":{"geometry":"post","modifiers":[{
            "kind":"uv_project","id":"tile","enabled":true,"method":"box","space":"world",
            "output":"authored","channel":"uv0","tile_size":1,"check_instance_phase":true
        }]}},
        "instances":{
            "second":{"part":"post","transform":{"translation":[2,0,0]}},
            "third":{"part":"post","transform":{"translation":[4,0,0]}},
            "last":{"part":"post","transform":{"translation":[6,0,0]}}
        }
    });
    let mut s = model(scene);
    let directory = Temp::new("stored");
    let path = s
        .compile(CompileRequest {
            output_dir: directory.0.clone(),
            ..Default::default()
        })
        .unwrap()
        .geometry_path;
    let original = fs::read(&path).unwrap();
    let options =
        serde_json::from_value(json!({"require_uv":["uv0"],"budgets":{"placed_triangles":47}}))
            .unwrap();
    let audit = audit::check_glb(&path, &options, Some(s.world().unwrap())).unwrap();
    let c = audit.cost;
    assert_eq!((c.placements, c.unique_meshes, c.stored_meshes), (4, 1, 1));
    assert_eq!(
        (c.unique_triangles, c.placed_triangles, c.stored_triangles),
        (12, 48, 12)
    );
    assert_eq!(
        (
            c.scene_vertices,
            c.stored_vertices,
            c.placed_vertices,
            c.geometry_bytes
        ),
        (Some(32), 24, 96, 912)
    );
    assert_eq!(audit.findings.len(), 1);
    assert_eq!(audit.findings[0].code, "BUDGET_EXCEEDED");
    assert_eq!(audit.findings[0].parts.len(), 4);
    assert!(
        audit::check_glb(&path, &Default::default(), None)
            .unwrap()
            .findings
            .is_empty()
    );
    assert_eq!(fs::read(&path).unwrap(), original);

    let mut doc = s.document().unwrap().clone();
    doc.instances
        .get_mut(&"last".parse().unwrap())
        .unwrap()
        .transform
        .translation
        .x += 0.25;
    let mut invalid = Session::new();
    invalid.load_inline(doc, None, false, None).unwrap();
    let problem = invalid.build().unwrap_err().to_string();
    assert!(
        problem.contains("last") && problem.contains("uv0"),
        "{problem}"
    );
}

#[test]
fn scatter_handles_antiparallel_normals_and_reports_a_finite_shortfall() {
    use polykeel_core::DVec3;
    let mut scene = model(json!({
        "nodes":{"ceiling":{"op":"poly_build","vertices":[[0,0,0],[1,0,0],[1,0,1],[0,0,1]],"faces":[[0,1,2,3]]}},
        "parts":{"ceiling":{"geometry":"ceiling","transform":{"scale":[2,1,3]}}}
    }));
    let request = || {
        serde_json::from_value(json!({"part":"ceiling","density":2,
        "min_distance":10,"max_attempts":27,"seed":8675,"rotation_deg":[10,45]}))
        .unwrap()
    };
    let rev = scene.revision();
    let a = scene.scatter_surface(request()).unwrap();
    assert_eq!(a, scene.scatter_surface(request()).unwrap());
    assert_eq!(
        (a.area_m2, a.requested, a.attempts, a.shortfall),
        (6., 12, 27, 11)
    );
    assert_eq!(a.placements.len(), 1);
    let p = &a.placements[0];
    assert!(p.rotation_xyzw.is_normalized());
    assert!((p.rotation_xyzw * DVec3::Y).abs_diff_eq(-DVec3::Y, 1e-9));
    assert_eq!(rev, scene.revision());
}
