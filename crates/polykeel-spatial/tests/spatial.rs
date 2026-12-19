use polykeel_core::{
    Aabb3, AnchorId, DMat4, DQuat, DVec3, DiagnosticCode, MaterialSlotId, PartId, PolykeelError,
    SceneInstanceId, Transform3,
};
use polykeel_mesh::{AnchorPose, TriMesh};
use polykeel_spatial::*;
use std::sync::Arc;

fn key(s: &str) -> AssemblyKey {
    PartId::new(s).unwrap().into()
}
fn tile() -> TriMesh {
    TriMesh {
        positions: vec![DVec3::ZERO, DVec3::Z, DVec3::X + DVec3::Z, DVec3::X],
        indices: vec![[0, 1, 2], [0, 2, 3]],
        ..Default::default()
    }
}
fn part(id: &str, p: DVec3) -> PlacedPart {
    PlacedPart::new(
        key(id),
        tile().into(),
        Transform3 {
            translation: p,
            ..Default::default()
        },
        MaterialSlotId::new("test").unwrap(),
    )
    .unwrap()
}
fn step(name: &str, kind: PlacementKind) -> Placement {
    Placement {
        part: key(name),
        kind,
    }
}
fn assert_close(a: DVec3, b: DVec3) {
    assert!(a.distance(b) < 1e-9, "{a} vs {b}");
}

#[test]
fn median_tree_refit_matches_rebuild_and_all_triangle_bounds() {
    let mut mesh = TriMesh::default();
    for i in 0..40 {
        let mut m = tile();
        for p in &mut m.positions {
            p.x += 2. * i as f64;
        }
        mesh.append(&m).unwrap();
    }
    let mut tree = MeshBlas::build(&mesh).unwrap();
    let fixed = tree.bounds();
    let mut bad = mesh.positions.clone();
    bad[2].y = f64::NAN;
    assert!(tree.refit_from_positions(&bad, Some(&[0, 2])).is_err());
    assert_eq!(fixed, tree.bounds());
    for dirty in [Some(&[0, 2, 56, 81][..]), None] {
        if let Some(ids) = dirty {
            for &id in ids {
                mesh.positions[id as usize].y = 2.;
            }
        } else {
            for p in &mut mesh.positions {
                p.x += 0.25;
            }
        }
        tree.refit_from_positions(&mesh.positions, dirty).unwrap();
        let rebuilt = MeshBlas::build(&mesh).unwrap();
        assert_eq!(tree.bounds(), rebuilt.bounds());
        for i in 0..80 {
            let p = DVec3::new(i as f64 + 0.4, 5., 0.5);
            let b = Aabb3 {
                min: p - 5. * DVec3::Y,
                max: p,
            };
            let brute = mesh
                .indices
                .iter()
                .enumerate()
                .filter_map(|(i, tri)| {
                    let bounds =
                        Aabb3::from_points(&tri.map(|v| mesh.positions[v as usize])).unwrap();
                    overlaps(bounds, b).then_some(i)
                })
                .collect::<Vec<_>>();
            assert_eq!(tree.query_aabb(b), brute);
            assert_eq!(
                tree.raycast(p, -DVec3::Y, 8.),
                rebuilt.raycast(p, -DVec3::Y, 8.)
            );
        }
    }
}

#[test]
fn blas_contact_miss_and_crossing() {
    let t = MeshBlas::build(&tile()).unwrap();
    assert!(
        t.intersect_blas(&t, DMat4::from_translation(DVec3::Y))
            .is_empty()
    );
    assert_eq!(t.intersect_blas(&t, DMat4::IDENTITY).len(), 4);
    let m = DMat4::from_rotation_translation(
        DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
        DVec3::new(0., 0.5, 0.5),
    );
    assert!(!t.intersect_blas(&t, m).is_empty());
    assert!(t.raycast(DVec3::ONE, DVec3::ZERO, 10.).is_none());
    let hit = t.raycast(DVec3::splat(0.5), -2. * DVec3::Y, 0.5).unwrap();
    assert_eq!(hit.triangle, 0);
    assert_eq!(hit.distance, 0.5);
    assert_eq!(hit.normal, DVec3::Y);
    assert_close(hit.position, DVec3::new(0.5, 0., 0.5));
}

#[test]
fn occurrence_tie_break_shared_geometry_and_scaled_world_distances() {
    let mut a = part("deck", DVec3::ZERO);
    a.key.scene_instance = Some(SceneInstanceId::new("north").unwrap());
    a.transform.scale = DVec3::new(-2., 0.25, 3.);
    a.transform.rotation = DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
    let mut b = a.clone();
    b.key.scene_instance = Some(SceneInstanceId::new("south").unwrap());
    let ka = a.key.clone();
    let kb = b.key.clone();
    let mut scene = SceneAssembly::new([b, a]).unwrap();
    assert!(Arc::ptr_eq(&scene.parts[&ka].blas, &scene.parts[&kb].blas));
    assert_eq!(
        scene.tlas.query_overlapping_pairs(),
        vec![(ka.clone(), kb.clone())]
    );
    let o = DVec3::new(-4., -1., 1.);
    assert!(scene.tlas.raycast_world(o, DVec3::X, 3.99).is_none());
    let h = scene.tlas.raycast_world(o, 3. * DVec3::X, 4.01).unwrap();
    assert_eq!(h.key, ka);
    assert!((h.hit.distance - 4.).abs() < 1e-10);
    assert_close(h.hit.normal, -DVec3::X);
    let mut t = scene.parts[&kb].transform;
    t.translation = -DVec3::X;
    scene.set_transform(&kb, t).unwrap();
    assert!(scene.tlas.query_overlapping_pairs().is_empty());
    let h = scene.tlas.raycast_world(o, DVec3::X, 4.).unwrap();
    assert_eq!(h.key, kb);
    assert!((h.hit.distance - 3.).abs() < 1e-10);
}

#[test]
fn dag_resolves_frame_offset_between_align_and_look_at() {
    let mut root = part("root", DVec3::new(0., 1., 0.));
    root.transform.scale = DVec3::new(2., 3., 4.);
    let pin = AnchorId::new("pin").unwrap();
    root.anchors.insert(
        pin.clone(),
        AnchorPose {
            position: DVec3::X,
            axis: Some(DVec3::X),
            frame: None,
        },
    );
    let mut latch = part("a", DVec3::ZERO);
    latch.anchors.insert(
        pin.clone(),
        AnchorPose {
            position: DVec3::Y,
            ..Default::default()
        },
    );
    let rules = [
        step(
            "mid",
            PlacementKind::Between {
                start: key("a").into(),
                end: key("other").into(),
                t: 0.5,
            },
        ),
        step(
            "a",
            PlacementKind::Attach {
                source: pin.clone(),
                target: AnchorRef {
                    part: key("root"),
                    anchor: Some(pin.clone()),
                },
                align: AttachAlign::Frame,
            },
        ),
        step(
            "other",
            PlacementKind::OffsetFrom {
                source: None,
                target: key("root").into(),
                offset: 4. * DVec3::X,
            },
        ),
        step(
            "look",
            PlacementKind::Align {
                source: None,
                target: key("mid").into(),
                axis: DVec3::Y,
            },
        ),
        step(
            "look",
            PlacementKind::LookAt {
                target: key("mid").into(),
                up_hint: DVec3::Y,
            },
        ),
    ];
    let scene = solve_placements(
        [
            part("mid", DVec3::ZERO),
            part("look", DVec3::Z),
            latch,
            part("other", DVec3::ZERO),
            root,
        ],
        &rules,
    )
    .unwrap();
    let (p, q) = scene.parts[&key("a")].world_anchor(Some(&pin)).unwrap();
    assert_close(p, DVec3::new(2., 1., 0.));
    assert_close(q * DVec3::Y, DVec3::X);
    let mid = scene.parts[&key("mid")].transform.translation;
    assert_close(mid, DVec3::new(2.5, 1., 0.));
    let look = scene.parts[&key("look")].transform;
    assert_close(look.translation, DVec3::new(0., 1., 1.));
    assert_close(
        look.rotation * DVec3::Z,
        (mid - look.translation).normalize(),
    );
}

#[test]
fn supported_solve_and_on_top_use_overlapping_footprint_only() {
    let mut support = tile();
    let mut high = tile();
    for p in &mut high.positions {
        *p += DVec3::new(3., 6., 0.);
    }
    support.append(&high).unwrap();
    let floor = PlacedPart::new(
        key("floor"),
        support.into(),
        Transform3::default(),
        MaterialSlotId::new("base").unwrap(),
    )
    .unwrap();
    let mut bottom = tile();
    bottom.flip_winding();
    let object = PlacedPart::new(
        key("object"),
        bottom.into(),
        Transform3 {
            translation: 4. * DVec3::Y,
            ..Default::default()
        },
        MaterialSlotId::new("base").unwrap(),
    )
    .unwrap();
    for (kind, y) in [
        (
            PlacementKind::OnTopOf {
                support: key("floor"),
                gap: 0.2,
            },
            0.2,
        ),
        (
            PlacementKind::SupportedBy {
                support: key("floor"),
                mode: SupportMode::Solve,
            },
            0.,
        ),
        (
            PlacementKind::SupportedBy {
                support: key("floor"),
                mode: SupportMode::Validate,
            },
            4.,
        ),
    ] {
        let scene =
            solve_placements([object.clone(), floor.clone()], &[step("object", kind)]).unwrap();
        assert_close(
            scene.parts[&key("object")].transform.translation,
            y * DVec3::Y,
        );
    }
}

#[test]
fn look_at_uses_solved_pivot_and_rejects_coincident_result() {
    let eye = part("eye", DVec3::ZERO);
    let target = part("target", DVec3::ZERO);
    let look = step(
        "eye",
        PlacementKind::LookAt {
            target: key("target").into(),
            up_hint: DVec3::Y,
        },
    );
    let offset = step(
        "eye",
        PlacementKind::OffsetFrom {
            source: None,
            target: key("target").into(),
            offset: DVec3::Y,
        },
    );
    let scene = solve_placements([eye.clone(), target.clone()], &[look.clone(), offset]).unwrap();
    let t = scene.parts[&key("eye")].transform;
    assert_close(t.translation, DVec3::Y);
    assert_close(t.rotation * DVec3::Z, -DVec3::Y);
    assert!(solve_placements([eye, target], &[look]).is_err());
}

#[test]
fn tlas_refit_matches_full_rebuild_and_brute_force_after_long_move() {
    let mut scene =
        SceneAssembly::new((0..32).map(|i| part(&format!("tile{i}"), DVec3::X * (i as f64 * 2.))))
            .unwrap();
    let k = key("tile0");
    let old = scene.parts[&k].world_aabb;
    scene
        .set_transform(
            &k,
            Transform3 {
                translation: DVec3::X * 60.5,
                ..Default::default()
            },
        )
        .unwrap();
    let new = scene.parts[&k].world_aabb;
    let changed = scene.affected_parts_for_change(&k, Some(old), Some(new));
    assert!(changed.contains(&key("tile15")) && changed.contains(&key("tile30")));
    assert!(!changed.contains(&key("tile31")));
    let rebuilt = WorldTlas::build(scene.parts.values()).unwrap();
    assert_eq!(
        scene.tlas.query_overlapping_pairs(),
        rebuilt.query_overlapping_pairs()
    );
    assert_eq!(scene.tlas.query_overlapping_pairs(), [(k, key("tile30"))]);
    for p in scene.parts.values() {
        let brute: Vec<_> = scene
            .parts
            .values()
            .filter(|q| overlaps(p.world_aabb, q.world_aabb))
            .map(|q| q.key.clone())
            .collect();
        assert_eq!(scene.tlas.query_aabb_instances(p.world_aabb), brute);
    }
}

#[test]
fn filtered_snap_errors_and_placement_cycles() {
    let parts = [
        part("floor", DVec3::ZERO),
        part("other", DVec3::Y),
        part("a", DVec3::new(0.5, 2., 0.5)),
    ];
    let snap = |d| {
        step(
            "a",
            PlacementKind::SnapToSurface {
                targets: vec![key("floor")],
                direction: -DVec3::Y,
                max_distance: d,
            },
        )
    };
    let scene = solve_placements(parts.clone(), &[snap(2.)]).unwrap();
    assert_close(
        scene.parts[&key("a")].transform.translation,
        DVec3::new(0.5, 0., 0.5),
    );
    assert!(matches!(
        solve_placements(parts.clone(), &[snap(1.)]),
        Err(PolykeelError::Diagnostic {
            code: DiagnosticCode::AttachmentUnresolved,
            ..
        })
    ));
    let align = |a, b| {
        step(
            a,
            PlacementKind::Align {
                source: None,
                target: key(b).into(),
                axis: DVec3::Y,
            },
        )
    };
    let err = solve_placements(parts.clone(), &[align("a", "floor"), align("floor", "a")])
        .unwrap_err()
        .to_string();
    assert!(err.contains("cycle") && err.contains("floor") && err.contains("\"a\""));
    let err = solve_placements(parts, &[align("a", "floor"), align("a", "other")])
        .unwrap_err()
        .to_string();
    assert!(err.contains("conflicting"));
}
