use polykeel_core::{DQuat, DVec3, DiagnosticCode, PolykeelError};
use polykeel_engine::{PatchRequest, QueryRequest, Revision, SceneDocument, Session};
use serde_json::{Value, json};
use std::sync::Arc;

fn scene(doc: Value) -> Session {
    let mut s = Session::new();
    s.load_inline(
        SceneDocument::parse_json(&doc.to_string()).unwrap(),
        None,
        false,
        None,
    )
    .unwrap();
    s.build().unwrap();
    s
}

fn patch(s: &Session, id: &str, ops: Value) -> PatchRequest {
    serde_json::from_value(
        json!({"schema_version":1,"scene_id":s.document().unwrap().scene_id,
        "base_revision":s.revision(),"operation_id":id,"ops":ops}),
    )
    .unwrap()
}

fn query(s: &mut Session, selector: Value) -> Vec<u32> {
    let results = s
        .query(QueryRequest {
            selector: Some(serde_json::from_value(selector).unwrap()),
            ..QueryRequest::new("select")
        })
        .unwrap()
        .selections;
    assert!(results.len() <= 1);
    results.into_iter().flat_map(|x| x.indices).collect()
}

fn ribbon() -> Value {
    serde_json::from_str(include_str!("../../../examples/mesh-edits/ribbon.json")).unwrap()
}

#[test]
fn filtered_rays_use_world_distances_normals_and_keep_unselected_vertices() {
    let mut doc = ribbon();
    doc["parts"]["band"]["transform"]["rotation_xyzw"] = json!(DQuat::from_rotation_x(0.2));
    doc["parts"]["band"]["transform"]["scale"] = json!([1, 1.4, 1.1]);
    doc["parts"]["band"]["modifiers"][0]["target_parts"] = json!(["band", "ramp"]);
    doc["parts"]["band"]["modifiers"][0]["direction"] = json!([0, -10, 0]);
    // A nearer, unlisted surface must not intercept the rays.
    doc["parts"]["decoy"] =
        json!({"geometry":"ramp.geometry","transform":{"translation":[3,1.5,1]}});
    let mut s = scene(doc);
    let world = s.world().unwrap();
    let band = world.part("band").unwrap();
    let ramp = world.part("ramp").unwrap();
    assert_eq!(ramp.control.mesh, ramp.evaluated.mesh);
    assert_eq!(ramp.geometry_hash, ramp.control_hash);
    let m = world.placed(band).matrix();
    let angle = 20_f64.to_radians();
    let normal = DVec3::new(-angle.sin(), angle.cos(), 0.);
    for (i, (&before, &after)) in band
        .control
        .vertices
        .iter()
        .zip(&band.evaluated.vertices)
        .enumerate()
    {
        if i >= 4 {
            // #4 missed. #5 was never selected.
            assert_eq!(before, after);
            continue;
        }
        let from = m.transform_point3(before);
        let expected = from.with_y((from.x - 3.) * angle.tan()) + 0.02 * normal;
        assert!(m.transform_point3(after).distance(expected) < 1e-10);
    }
    let stats = band.mesh.check_manifold_stats().unwrap();
    assert_eq!((stats.degenerate_faces, stats.inconsistent_winding), (0, 0));
    for &tri in &band.mesh.indices {
        let [a, b, c] = tri.map(|i| m.transform_point3(band.mesh.positions[i as usize]));
        assert!((b - a).cross(c - a).y > 0.);
    }
    assert!(
        band.mesh
            .corner_normals
            .iter()
            .all(|n| (n.length() - 1.).abs() < 1e-10)
    );
    let target = ramp.mesh.clone();
    let before = band.mesh.positions.clone();
    let warm = s.build().unwrap();
    assert_eq!(warm.recomputed_geometry, 0);
    let counts = warm.projection.unwrap();
    assert_eq!((counts.projected, counts.kept_on_miss), (4, 1));
    let req = patch(
        &s,
        "raise",
        json!([{"op":"set_transform","part":"ramp","transform":{"translation":[3,0.25,1]}}]),
    );
    let result = s.patch(req, None).unwrap();
    assert_eq!(
        result.extensions["projection"],
        json!({"projected":4,"kept_on_miss":1})
    );
    assert!(result.changed_parts.iter().any(|p| p.as_str() == "band"));
    let w = s.world().unwrap();
    assert!(Arc::ptr_eq(&target, &w.part("ramp").unwrap().mesh));
    let after = &w.part("band").unwrap().mesh.positions;
    for i in 0..4 {
        assert!(
            (m.transform_point3(after[i]) - m.transform_point3(before[i]))
                .distance(DVec3::Y * 0.25)
                < 1e-10
        );
    }
    assert_eq!(&before[4..], &after[4..]);
}

#[test]
fn strict_projection_is_atomic_on_late_miss_or_bad_direction_or_distance() {
    let mut doc = ribbon();
    let mut op = doc["parts"]["band"]
        .as_object_mut()
        .unwrap()
        .remove("modifiers")
        .unwrap()[0]
        .clone();
    op.as_object_mut().unwrap().remove("keep_on_miss");
    let mut s = scene(doc);
    let hash = s.document().unwrap().canonical_hash();
    let old = s.world().unwrap().part("band").unwrap().mesh.clone();
    for (id, dir, max, miss) in [
        ("late", -1, 3., 4),
        ("up", 1, 3., 0),
        ("short", -10, 0.5, 0),
    ] {
        op["direction"] = json!([0, dir, 0]);
        op["max_distance"] = json!(max);
        let req = patch(
            &s,
            id,
            json!([{"op":"insert_modifier","part":"band","modifier":op}]),
        );
        let err = s.patch(req, None).unwrap_err();
        assert!(
            err.to_string().contains(&format!("missed vertex {miss}")),
            "{err}"
        );
        assert_eq!(hash, s.document().unwrap().canonical_hash());
        assert_eq!(s.revision(), Revision(1));
        assert!(Arc::ptr_eq(
            &old,
            &s.world().unwrap().part("band").unwrap().mesh
        ));
    }
}

#[test]
fn projection_rejects_self_only_and_cycles_including_decal_nodes() {
    let mut doc = ribbon();
    doc["parts"]["band"]["modifiers"][0]["target_parts"] = json!(["band"]);
    let validate = |doc: &Value| {
        SceneDocument::parse_json(&doc.to_string())
            .unwrap()
            .validate_references()
    };
    assert!(validate(&doc).is_err());
    doc["parts"]["band"]["modifiers"][0]["target_parts"] = json!(["ramp"]);
    let mut decal = doc.clone();
    decal["nodes"]["ramp.geometry"] = json!({"op":"project_decal","target_parts":["band"],
        "volume":{"center":[0,0,0],"size":[1,1,1]},"normal_offset":0,"depth_bias":0});
    doc["parts"]["ramp"]["modifiers"] = doc["parts"]["band"]["modifiers"].clone();
    doc["parts"]["ramp"]["modifiers"][0]["target_parts"] = json!(["band"]);
    for candidate in [doc, decal] {
        assert!(matches!(
            validate(&candidate),
            Err(PolykeelError::Diagnostic {
                code: DiagnosticCode::ModifierCycleDetected,
                ..
            })
        ));
    }
}

fn boundary(kind: &str, z: f64) -> Value {
    json!({"kind":kind,"id":kind,"enabled":true,"selector":{"domain":"edge",
        "where":{"geometric":{"kind":"bounds","bounds":{"min":[-1,-1,z-0.01],"max":[1,1,z+0.01]}}},
        "guard":{"expected_count":1}}})
}

#[test]
fn shared_edges_only_and_independent_stops_including_material_and_seams() {
    let mut doc: Value =
        serde_json::from_str(include_str!("../../../examples/mesh-edits/grow.json")).unwrap();
    let node = &mut doc["nodes"]["strip.geometry"];
    // An independent quad touches the last edge exactly but shares no IDs.
    node["vertices"].as_array_mut().unwrap().extend([
        json!([-0.2, 0, 2]),
        json!([0.2, 0, 2]),
        json!([-0.2, 0, 3]),
        json!([0.2, 0, 3]),
    ]);
    node["faces"]
        .as_array_mut()
        .unwrap()
        .push(json!([10, 12, 13, 11]));
    node["face_tags"].as_array_mut().unwrap().push(json!([]));
    doc["parts"]["strip"]["modifiers"] = json!([boundary("hard_edge", 0.5)]);
    let mut s = scene(doc.clone());
    doc["parts"]["strip"]["modifiers"] =
        json!([boundary("hard_edge", 0.5), boundary("uv_seam", 1.5)]);
    let path = std::env::temp_dir().join(format!(
        "archived-seams-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(&path, doc.to_string()).unwrap();
    let mut archive = Session::new();
    assert!(archive.load_path(&path, false, None).is_err());
    archive.load_legacy_path(&path, false, None).unwrap();
    std::fs::remove_file(path).unwrap();
    archive.build().unwrap();
    for (grow, n) in [
        (json!({"steps":0}), 1),
        (json!({"steps":1}), 2),
        (json!({"steps":2}), 3),
        (json!({}), 4),
        (json!({"stop_at_hard_edge":true}), 1),
        (json!({"stop_at_material":true}), 2),
        (json!({"stop_at_uv_seam":true}), 3),
        (json!({"stop_at_material":true,"stop_at_hard_edge":true}), 1),
    ] {
        let ids = query(
            &mut archive,
            json!({"domain":"face","where":{"semantic":{"tag":"start"}},"grow":grow,
            "guard":{"expected_count":n}}),
        );
        assert_eq!(ids, (0..n).collect::<Vec<u32>>());
    }
    let ids = query(
        &mut s,
        json!({"domain":"face","where":{"semantic":{"material":"accent"}}}),
    );
    assert_eq!(ids, [0, 1]);
    let before = s.document().unwrap().canonical_hash();
    let req = PatchRequest::parse_json(include_str!(
        "../../../examples/mesh-edits/grow.fail.patch.json"
    ))
    .unwrap();
    let err = s.patch(req, None).unwrap_err();
    assert!(
        err.to_string().contains("expected Exact(2), got 4"),
        "{err}"
    );
    assert_eq!(s.document().unwrap().canonical_hash(), before);
    assert_eq!(s.revision(), Revision(1));
}

#[test]
fn face_angle_is_inclusive_and_guards_cover_the_grown_region() {
    let mut s = scene(
        json!({"schema_version":1,"scene_id":"Cube","nodes":{"b":{"op":"box","min":[0,0,0],"size":[1,1,1]}},
        "parts":{"box":{"geometry":"b"}}}),
    );
    for (deg, n) in [(89.9, 1), (90., 6)] {
        let ids = query(
            &mut s,
            json!({"domain":"face","where":{"geometric":{"kind":"normal_within","normal":[0,1,0],"angle_deg":1}},
            "grow":{"max_angle_deg":deg},"guard":{"expected_count":{"min":n,"max":n}}}),
        );
        assert_eq!(ids.len(), n);
    }
    let mut s = scene(
        serde_json::from_str(include_str!("../../../examples/mesh-edits/bisect.json")).unwrap(),
    );
    let selector = json!({"domain":"face","where":{"semantic":{"tag":"sawn"}},"grow":{},"guard":{"allow_split":false}});
    let q = QueryRequest {
        selector: Some(serde_json::from_value(selector).unwrap()),
        ..QueryRequest::new("select")
    };
    assert!(
        s.query(q)
            .unwrap_err()
            .to_string()
            .contains("SelectorGuardFailed")
    );
}

#[test]
fn world_plane_is_pulled_back_through_rotated_nonuniform_scale() {
    let mut doc: Value =
        serde_json::from_str(include_str!("../../../examples/mesh-edits/bisect.json")).unwrap();
    let q = DQuat::from_rotation_z(0.6) * DQuat::from_rotation_y(0.2);
    let scale = DVec3::new(2., 0.5, 1.);
    let translation = DVec3::new(2., 3., -4.);
    let center = translation + q * (0.5 * scale);
    let part = &mut doc["parts"]["block"];
    part["transform"] = json!({"translation":translation,"rotation_xyzw":q,"scale":scale});
    part["modifiers"][0]["space"] = json!("world");
    part["modifiers"][0]["point"] = json!(center);
    let mut s = scene(doc);
    let w = s.world().unwrap();
    let block = w.part("block").unwrap();
    let p = w.placed(block);
    let cap = block
        .evaluated
        .faces
        .iter()
        .find(|f| f.material_slot.as_str() == "cut")
        .unwrap();
    assert!(cap.vertices.iter().all(|&i| {
        (p.matrix()
            .transform_point3(block.mesh.positions[i as usize])
            .x
            - center.x)
            .abs()
            < 1e-10
    }));
    assert!(p.world_vertices().all(|v| v.x >= center.x - 1e-10));
    assert!(
        block
            .mesh
            .check_manifold_stats()
            .unwrap()
            .is_closed_manifold()
    );
    assert!((block.mesh.signed_volume().unwrap() - 0.5).abs() < 1e-10);
    assert_eq!(
        query(
            &mut s,
            json!({"domain":"face","where":{"semantic":{"role":"cut","tag":"sawn"}}})
        )
        .len(),
        1
    );
    let req = patch(
        &s,
        "move",
        json!([{"op":"set_transform","part":"block","transform":{"translation":[10,3,-4]}}]),
    );
    s.patch(req, None).unwrap();
    assert!(
        (s.world()
            .unwrap()
            .part("block")
            .unwrap()
            .mesh
            .signed_volume()
            .unwrap()
            - 1.)
            .abs()
            < 1e-10
    );
}

#[test]
fn cut_after_external_uv_attachment_requests_rebind_and_does_not_commit() {
    let mut s = Session::new();
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/door/bound.json");
    s.load_path(&path, false, None).unwrap();
    s.build().unwrap();
    let original = s.world().unwrap().part("door").unwrap().mesh.clone();
    assert_eq!(original.corner_uvs["bake_uv"].len(), 36);
    let cut = json!({"op":"insert_modifier","part":"door","modifier":{"id":"halve","kind":"bisect",
        "enabled":true,"point":[0,0,0],"normal":[1,0,0],"space":"local","keep":"positive","cap":true}});
    let req = patch(&s, "invalid_uv", json!([cut]));
    let err = s.patch(req, None).unwrap_err();
    assert!(
        matches!(
            err,
            PolykeelError::Diagnostic {
                code: DiagnosticCode::UvRebindRequired,
                ..
            }
        ),
        "{err}"
    );
    assert_eq!(s.revision(), Revision(1));
    assert!(Arc::ptr_eq(
        &original,
        &s.world().unwrap().part("door").unwrap().mesh
    ));
}

#[test]
fn world_edits_use_solved_poses_and_reject_placement_feedback() {
    let mut doc = ribbon();
    let along = |part: &str, end: DVec3| {
        json!({"kind":"along_path","part":part,"t":1.,
        "path":{"kind":"polyline","points":[[0,0,0],end]}})
    };
    doc["relations"] = json!({
        "ramp_slide":along("ramp",DVec3::new(3.,0.25,1.)),
        "source_slide":along("band",DVec3::new(3.,2.,1.))
    });
    doc["parts"]["ramp"]["transform"]["translation"] = json!([10, 0, 0]);
    doc["parts"]["band"]["transform"]["translation"] = json!([-10, 0, 0]);
    let mut s = scene(doc.clone());
    let summary = s.build().unwrap();
    assert_eq!(summary.recomputed_geometry, 0);
    let counts = summary.projection.unwrap();
    assert_eq!((counts.projected, counts.kept_on_miss), (4, 1));
    let w = s.world().unwrap();
    let band = w.part("band").unwrap();
    let a = 20_f64.to_radians();
    let n = DVec3::new(-a.sin(), a.cos(), 0.);
    let anchor = DVec3::new(3., 0.25, 1.);
    for p in w.placed(band).world_vertices().take(4) {
        assert!(((p - anchor).dot(n) - 0.02).abs() < 1e-10);
    }

    let mut cube: Value =
        serde_json::from_str(include_str!("../../../examples/mesh-edits/bisect.json")).unwrap();
    cube["relations"] = json!({"place":along("block",DVec3::X*4.)});
    cube["parts"]["block"]["modifiers"][0]["space"] = json!("world");
    cube["parts"]["block"]["modifiers"][0]["point"] = json!([4.5, 0, 0]);
    let cut = scene(cube);
    assert!(
        (cut.world()
            .unwrap()
            .part("block")
            .unwrap()
            .mesh
            .signed_volume()
            .unwrap()
            - 0.5)
            .abs()
            < 1e-10
    );

    doc["relations"]["ramp_slide"] =
        json!({"kind":"offset_from","source":"ramp","target":"band","offset":[0,-2,0]});
    let mut cycle = Session::new();
    cycle
        .load_inline(serde_json::from_value(doc).unwrap(), None, false, None)
        .unwrap();
    assert!(matches!(
        cycle.build(),
        Err(PolykeelError::Diagnostic {
            code: DiagnosticCode::ModifierCycleDetected,
            ..
        })
    ));
}
