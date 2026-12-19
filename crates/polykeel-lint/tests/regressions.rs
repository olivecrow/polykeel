use polykeel_core::{
    AnchorId, DVec2, DVec3, DiagnosticCode as Code, FaceGroupId, FeatureId, MaterialSlotId, PartId,
    Transform3,
};
use polykeel_lint::*;
use polykeel_mesh::{
    AnchorPose, MappingQuality, MappingShape, PolyFace, PolyMesh, Profile2D, ProvenanceRecord,
    ProvenanceTable, TriMesh,
};
use polykeel_spatial::*;

fn key(name: &str) -> AssemblyKey {
    PartId::new(name).unwrap().into()
}
fn placed(name: &str, mesh: TriMesh) -> PlacedPart {
    PlacedPart::new(
        key(name),
        mesh.into(),
        Transform3::default(),
        MaterialSlotId::new("test").unwrap(),
    )
    .unwrap()
}

fn cuboid(min: [f64; 3], size: [f64; 3]) -> TriMesh {
    let o = DVec3::from_array(min);
    let (x, y, z) = (DVec3::X * size[0], DVec3::Y * size[1], DVec3::Z * size[2]);
    TriMesh {
        positions: vec![
            o,
            o + x,
            o + x + z,
            o + z,
            o + y,
            o + x + y,
            o + x + y + z,
            o + y + z,
        ],
        indices: vec![
            [0, 1, 2],
            [0, 2, 3],
            [4, 7, 6],
            [4, 6, 5],
            [0, 4, 5],
            [0, 5, 1],
            [1, 5, 6],
            [1, 6, 2],
            [2, 6, 7],
            [2, 7, 3],
            [3, 7, 4],
            [3, 4, 0],
        ],
        ..Default::default()
    }
}
fn rect(x: f64, z: f64, x1: f64, z1: f64, y: f64) -> TriMesh {
    TriMesh {
        positions: vec![
            DVec3::new(x, y, z),
            DVec3::new(x, y, z1),
            DVec3::new(x1, y, z1),
            DVec3::new(x1, y, z),
        ],
        indices: vec![[0, 1, 2], [0, 2, 3]],
        ..Default::default()
    }
}
fn ring(x: f64, z: f64, w: f64, d: f64) -> Vec<DVec2> {
    vec![
        DVec2::new(x, z),
        DVec2::new(x + w, z),
        DVec2::new(x + w, z + d),
        DVec2::new(x, z + d),
    ]
}
fn support(part: &str, support: &str) -> Placement {
    Placement {
        part: key(part),
        kind: PlacementKind::SupportedBy {
            support: key(support),
            mode: SupportMode::Validate,
        },
    }
}

#[test]
fn court_two_missing_regions_and_duplicate_coverage() {
    let mut floor = TriMesh::default();
    // Independent design fixture from benchmarks-and-acceptance, XZ [0,3] x [0,5].
    for strip in [
        rect(0., 0., 0.25, 5., 0.),
        rect(0.25, 0., 1.25, 0.5, 0.),
        rect(0.25, 1.63019804, 1.25, 5., 0.),
        rect(1.25, 0., 1.75, 5., 0.),
        rect(1.75, 0., 2.75, 3.5, 0.),
        rect(1.75, 3.61479992, 2.75, 5., 0.),
        rect(2.75, 0., 3., 5., 0.),
    ] {
        floor.append(&strip).unwrap();
    }
    let floor = placed("court", floor);
    let upper = placed("upstairs", rect(0., 0., 3., 5., 3.));
    let expected = Profile2D::new(ring(0., 0., 3., 5.), vec![]).unwrap();
    for parts in [vec![&floor], vec![&floor, &upper, &floor]] {
        let gaps = check_floor_gap(&expected, 0., 0.001, parts).unwrap();
        assert_eq!(gaps.len(), 2, "{gaps:?}");
        let total = gaps.iter().map(|g| g.area).sum::<f64>();
        println!("Court {} regions, {total:.8} m²", gaps.len());
        assert!((total - 1.24499796).abs() <= 0.0001, "{total}");
        for g in &gaps {
            assert_eq!(g.code, Code::FloorGap);
            assert!((g.bounds.size().x - 1.).abs() < 1e-8);
            assert!(g.witness.cmpge(g.bounds.min).all() && g.witness.cmple(g.bounds.max).all());
        }
    }
    let expected = Profile2D::new(expected.outer, vec![ring(0.25, 0.5, 1., 1.13019804)]).unwrap();
    let gaps = check_floor_gap(&expected, 0., 0.001, [&floor]).unwrap();
    assert_eq!(gaps.len(), 1);
    assert!((gaps[0].area - 0.11479992).abs() < 1e-8);
}

#[test]
fn windowed_wall_middle_collision_then_post_patch() {
    let floor = placed("floor", cuboid([-0.5, -0.1, -0.5], [5., 0.1, 2.5]));
    let mut wall_mesh = cuboid([0.; 3], [0.5, 3., 0.2]);
    // Wall split around the door and window openings, preserving its footprint.
    for block in [
        cuboid([0.5, 2.1, 0.], [1., 0.9, 0.2]),
        cuboid([1.5, 0., 0.], [0.7, 3., 0.2]),
        cuboid([2.2, 0., 0.], [1.3, 0.9, 0.2]),
        cuboid([2.2, 2.1, 0.], [1.3, 0.9, 0.2]),
        cuboid([3.5, 0., 0.], [0.5, 3., 0.2]),
    ] {
        wall_mesh.append(&block).unwrap();
    }
    let mut wall = placed("wall", wall_mesh);
    let pivot = DVec3::new(0.5, 0., 0.22);
    let hinge = AnchorId::new("hinge").unwrap();
    let mount = AnchorId::new("door_hinge").unwrap();
    wall.anchors.insert(
        mount.clone(),
        AnchorPose {
            position: pivot,
            axis: Some(DVec3::Y),
            frame: None,
        },
    );
    let mut door = placed("door", cuboid([0.01, 0.01, -0.02], [0.98, 2.08, 0.04]));
    door.anchors.insert(hinge.clone(), AnchorPose::default());
    let mut post = placed("post", cuboid([-0.05, 0., -0.05], [0.1, 1.1, 0.1]));
    post.transform.translation = DVec3::new(1.06, 0., 0.78);
    let mut scene = solve_placements(
        [door, wall, post, floor],
        &[
            Placement {
                part: key("door"),
                kind: PlacementKind::Attach {
                    source: hinge,
                    target: AnchorRef {
                        part: key("wall"),
                        anchor: Some(mount),
                    },
                    align: AttachAlign::Position,
                },
            },
            support("wall", "floor"),
            support("post", "floor"),
        ],
    )
    .unwrap();
    let check = DoorSweep {
        door: key("door"),
        pivot,
        axis: DVec3::Y,
        range_deg: [0., -100.],
        obstacles: vec![key("post")],
        clearance: 0.01,
        tolerance: 0.001,
    };
    for angle in [0., -100.] {
        assert!(
            check_door_sweep(
                &scene,
                &DoorSweep {
                    range_deg: [angle; 2],
                    ..check.clone()
                }
            )
            .unwrap()
            .is_empty()
        );
    }
    let hits = check_door_sweep(&scene, &check).unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    let hit = &hits[0];
    println!("WindowedWall 10 mm clearance {:?} degrees", hit.range);
    assert_eq!(hit.code, Code::SweepBlocked);
    assert!(!hit.uncertain && hit.min_clearance < 1e-9);
    assert!(hit.range[0] > -45. && hit.range[1] < -45.);
    assert!(
        (hit.range[0] + 37.74).abs() < 0.07 && (hit.range[1] + 52.26).abs() < 0.07,
        "{hit:?}"
    );
    let contact = check_door_sweep(
        &scene,
        &DoorSweep {
            clearance: 0.,
            ..check.clone()
        },
    )
    .unwrap();
    assert_eq!(contact.len(), 1);
    let [start, end] = contact[0].range;
    println!("WindowedWall physical contact {start} to {end} degrees");
    assert!(!contact[0].uncertain && (start + 38.46).abs() < 0.07 && (end + 51.54).abs() < 0.07);
    let moved = Transform3 {
        translation: DVec3::new(1.8, 0., 0.78),
        ..Default::default()
    };
    scene.set_transform(&key("post"), moved).unwrap();
    assert!(check_door_sweep(&scene, &check).unwrap().is_empty());
    assert!(
        check_door_sweep(
            &scene,
            &DoorSweep {
                clearance: 0.,
                ..check
            }
        )
        .unwrap()
        .is_empty()
    );
    for id in ["post", "wall"] {
        let report = check_support(&scene, &key(id), 0.001, 0.95, None).unwrap();
        assert_eq!(report.code, None, "{report:?}");
    }
}

#[test]
fn coplanar_union_visibility_and_edge_control() {
    let a = placed("a", rect(0., 0., 1., 1., 0.));
    let b = placed("b", rect(0.5, 0., 1.5, 1., 0.0004));
    let mut split = rect(0.5, 0., 1., 1., 0.0004);
    split.append(&rect(1., 0., 1.5, 1., 0.0004)).unwrap();
    let opt = CoplanarOptions::default();
    for patch in [b.clone(), placed("split", split)] {
        let scene = SceneAssembly::new([a.clone(), patch]).unwrap();
        let overlaps = check_exposed_coplanar(&scene, opt).unwrap();
        assert_eq!(overlaps.len(), 1, "{overlaps:?}");
        assert_eq!(overlaps[0].code, Some(Code::ExposedCoplanar));
        assert_eq!(overlaps[0].exposure, Exposure::Exposed);
        assert!((overlaps[0].area - 0.5).abs() < 1e-9);
    }
    for (x, z, y) in [(1., 0., 0.), (1., 1., 0.), (0., 0., 0.00051)] {
        let scene =
            SceneAssembly::new([a.clone(), placed("edge", rect(x, z, x + 1., z + 1., y))]).unwrap();
        assert!(check_exposed_coplanar(&scene, opt).unwrap().is_empty());
    }
    let cover = placed("roof", rect(-2., -2., 3., 3., 1.));
    let scene = SceneAssembly::new([a, b, cover]).unwrap();
    let view = CoplanarOptions {
        view: Some(DVec3::new(0.5, 4., 0.5)),
        ..opt
    };
    let hidden = check_exposed_coplanar(&scene, view).unwrap();
    assert_eq!(hidden[0].exposure, Exposure::Occluded);
    assert_eq!(hidden[0].code, None);
}

#[test]
fn sloped_surfaces_clip_at_the_actual_height_limit() {
    let mut slope = rect(0., 0., 1., 1., 0.);
    for v in &mut slope.positions {
        v.y = -v.x * 0.002;
    }
    let ramp = placed("ramp", slope);
    let expected = Profile2D::new(ring(0., 0., 1., 1.), vec![]).unwrap();
    let gaps = check_floor_gap(&expected, 0., 0.001, [&ramp]).unwrap();
    assert_eq!(gaps.len(), 1);
    assert!((gaps[0].area - 0.5).abs() < 1e-8);
    let object = placed("block", cuboid([0.; 3], [1.; 3]));
    let scene = solve_placements([ramp, object], &[support("block", "ramp")]).unwrap();
    let report = check_support(&scene, &key("block"), 0.001, 0.6, None).unwrap();
    assert!((report.area_ratio.unwrap() - 0.5).abs() < 1e-8);
    assert_eq!(report.code, Some(Code::Floating));
}

#[test]
fn nearly_parallel_faces_clip_by_distance_and_internal_joint_is_occluded() {
    let a = placed("a", rect(0., 0., 1., 1., 0.));
    for slope in [0.0008, 0.001] {
        let mut b = rect(0., 0., 1., 1., 0.);
        for v in &mut b.positions {
            v.y += slope * v.x;
        }
        let scene = SceneAssembly::new([a.clone(), placed("b", b)]).unwrap();
        let report = check_exposed_coplanar(&scene, Default::default()).unwrap();
        if slope < 0.0009 {
            assert_eq!(report.len(), 1, "{report:?}");
            assert!((report[0].area - 0.625).abs() < 1e-6, "{report:?}");
        } else {
            assert!(report.is_empty());
        }
    }
    let scene = SceneAssembly::new([
        placed("left", cuboid([0.; 3], [1.; 3])),
        placed("right", cuboid([1., 0., 0.], [1.; 3])),
    ])
    .unwrap();
    let reports = check_exposed_coplanar(&scene, Default::default()).unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].exposure, Exposure::Occluded);
    assert_eq!(reports[0].code, None);
}

#[test]
fn previous_neighbors_and_support_loss_on_move_or_removal() {
    let post = placed("post", cuboid([0.; 3], [1.; 3]));
    let beam = placed("beam", cuboid([0., 1., 0.], [1.; 3]));
    let floor = placed("floor", cuboid([-1., -0.1, -1.], [12., 0.1, 4.]));
    let neighbor = placed("neighbor", cuboid([8., 0., 0.], [1.; 3]));
    let mut scene = solve_placements(
        [post, beam, floor, neighbor],
        &[support("beam", "post"), support("post", "floor")],
    )
    .unwrap();
    let ok = check_support(&scene, &key("beam"), 0.001, 0.95, None).unwrap();
    let post_ok = check_support(&scene, &key("post"), 0.001, 0.95, None).unwrap();
    assert!(scene.relations.supports[&key("beam")].contains(&key("post")));
    assert!(scene.relations.supported_parts[&key("post")].contains(&key("beam")));
    assert_eq!(ok.code, None);
    assert_eq!(post_ok.code, None);
    let old = scene.parts[&key("post")].world_aabb;
    scene
        .set_transform(
            &key("post"),
            Transform3 {
                translation: 8. * DVec3::X,
                ..Default::default()
            },
        )
        .unwrap();
    let changed = scene.affected_parts_for_change(
        &key("post"),
        Some(old),
        Some(scene.parts[&key("post")].world_aabb),
    );
    assert!(changed.contains(&key("beam")) && changed.contains(&key("neighbor")));
    assert_eq!(
        check_support(&scene, &key("beam"), 0.001, 0.95, Some(&ok))
            .unwrap()
            .code,
        Some(Code::SupportLost)
    );
    assert_eq!(
        check_support(&scene, &key("beam"), 0.002, 0.95, Some(&ok))
            .unwrap()
            .code,
        Some(Code::Floating)
    );
    let deleted = scene.remove_part(&key("floor")).unwrap().unwrap();
    assert!(
        scene
            .affected_parts_for_change(&key("floor"), Some(deleted.world_aabb), None)
            .contains(&key("post"))
    );
    let lost = check_support(&scene, &key("post"), 0.001, 0.95, Some(&post_ok)).unwrap();
    assert_eq!(lost.code, Some(Code::SupportLost));
    assert_eq!(lost.gap_range, None);
}

#[test]
fn support_union_and_validation_leave_five_mm_gap() {
    let base = placed("base", cuboid([0.; 3], [1.; 3]));
    let a = placed("a", cuboid([0., -0.1, 0.], [0.6, 0.1, 1.]));
    let b = placed("b", cuboid([0., -0.1, 0.], [0.6, 0.1, 1.]));
    let rules = [support("base", "a"), support("base", "b")];
    let mut scene = solve_placements([base, a, b], &rules).unwrap();
    let check = |s: &SceneAssembly| check_support(s, &key("base"), 0.001, 0.95, None).unwrap();
    let partial = check(&scene);
    assert_eq!(partial.code, Some(Code::Floating));
    assert!((partial.area_ratio.unwrap() - 0.6).abs() < 1e-9);
    scene
        .set_transform(
            &key("base"),
            Transform3 {
                translation: DVec3::Y * 0.005,
                ..Default::default()
            },
        )
        .unwrap();
    let unchanged = solve_placements(scene.parts.into_values(), &rules).unwrap();
    let report = check(&unchanged);
    assert_eq!(report.code, Some(Code::Floating));
    assert!((report.gap_range.unwrap()[0] - 0.005).abs() < 1e-10);
}

#[test]
fn penetration_ignores_contact_and_allows_only_listed_pairs() {
    let a = placed("a", cuboid([0.; 3], [1.; 3]));
    for (origin, size, expected) in [
        ([1., 0., 0.], [1.; 3], false),
        ([1.; 3], [1.; 3], false),
        ([0.9, 0.1, 0.1], [1.; 3], true),
        ([0.2; 3], [0.1; 3], true),
        ([0.; 3], [1.; 3], true),
        ([-0.5, 0.45, 0.45], [2., 0.1, 0.1], true),
    ] {
        let b = placed("b", cuboid(origin, size));
        let scene = SceneAssembly::new([a.clone(), b]).unwrap();
        let hits = check_penetration(&scene, &[]);
        assert_eq!(hits.len(), usize::from(expected), "{origin:?}");
        if expected {
            assert_eq!(hits[0].code, Code::Penetration);
        }
        assert!(check_penetration(&scene, &[(key("b"), key("a"))]).is_empty());
    }
}

#[test]
fn crossing_thin_surfaces_are_not_a_boundary_touch() {
    let floor = placed("floor", rect(-1., -1., 1., 1., 0.));
    for (y, expected) in [(-0.5, 1), (0., 0)] {
        let mut wall = rect(-1., 0., 1., 1., 0.);
        for p in &mut wall.positions {
            *p = DVec3::new(p.x, p.z + y, 0.);
        }
        let scene = SceneAssembly::new([floor.clone(), placed("wall", wall)]).unwrap();
        let hits = check_penetration(&scene, &[]);
        assert_eq!(hits.len(), expected);
        if expected > 0 {
            assert!(!hits[0].containment);
        }
    }
}

#[test]
fn capsule_and_volume_clearance_detect_only_middle_of_path() {
    let wall = placed("wall", cuboid([-0.1, 0., -0.1], [0.2, 1., 0.2]));
    let scene = SceneAssembly::new([wall]).unwrap();
    let object = placed("object", cuboid([-0.2, 0., -0.2], [0.4, 0.6, 0.4]));
    let capsule = ClearanceShape::Capsule {
        start: DVec3::Y * 0.2,
        end: DVec3::Y * 0.8,
        radius: 0.2,
    };
    for shape in [capsule, ClearanceShape::Volume(&object)] {
        let blocked = check_clearance(
            &scene,
            shape,
            &[-DVec3::X, DVec3::ZERO, DVec3::X],
            &[key("wall")],
            0.05,
            0.001,
        )
        .unwrap();
        assert_eq!(blocked.len(), 1, "{blocked:?}");
        let hit = &blocked[0];
        assert_eq!(hit.code, Code::ClearanceBlocked);
        assert!(
            (hit.range[0] - 0.65).abs() < 0.002 && (hit.range[1] - 1.35).abs() < 0.002,
            "{hit:?}"
        );
        assert!(
            check_clearance(&scene, shape, &[DVec3::Z], &[key("wall")], 0.05, 0.001)
                .unwrap()
                .is_empty()
        );
    }
}

fn planar_grid() -> (PolyMesh, ProvenanceTable) {
    let mut poly = PolyMesh::default();
    let mut table = ProvenanceTable::default();
    for y in 0..=10 {
        for x in 0..=10 {
            poly.vertices.push(DVec3::new(x as f64, y as f64, 0.) * 0.1);
        }
    }
    for i in 0..100 {
        let v = i + i / 10;
        let role = format!("face.{i}");
        let provenance = table
            .intern(ProvenanceRecord {
                owner: PartId::new("panel").unwrap(),
                origin: FeatureId::new(format!("poly_build.{role}")).unwrap(),
                operation: "poly_build".into(),
                role: role.clone(),
                tags: vec![],
                mapping_quality: MappingQuality::Exact,
                mapping_shape: MappingShape::OneToOne,
            })
            .unwrap();
        poly.faces.push(PolyFace {
            vertices: vec![v, v + 1, v + 12, v + 11],
            corners: vec![],
            material_slot: MaterialSlotId::new("panel").unwrap(),
            face_group: Some(FaceGroupId::new(role).unwrap()),
            provenance,
        });
    }
    (poly, table)
}

#[test]
fn planar_redundancy_cube_and_empty_mesh() {
    let poly = PolyMesh::default();
    let table = ProvenanceTable::default();
    let cube = cuboid([0.; 3], [1.; 3]);
    assert_eq!(cube.positions.len(), 8);
    let report = planar_redundancy(&poly, &cube, &table).unwrap();
    assert_eq!(report.total_triangles, 12);
    assert_eq!(report.redundant_triangles, 0);
    assert_eq!(report.redundancy_ratio, 0.);
    assert!(report.regions.is_empty());
    assert_eq!(
        planar_redundancy(&poly, &TriMesh::default(), &table).unwrap(),
        PlanarRedundancyReport::default()
    );
}

#[test]
fn planar_redundancy_auto_groups_and_hole() {
    let (mut poly, table) = planar_grid();
    let report = planar_redundancy(&poly, &poly.to_trimesh().unwrap(), &table).unwrap();
    assert_eq!(
        (report.total_triangles, report.redundant_triangles),
        (200, 198)
    );
    assert_eq!(report.redundancy_ratio, 0.99);
    assert_eq!(
        report.regions,
        [PlanarRegion {
            face_indices: (0..100).collect(),
            triangles: 200,
            min_triangles: 2,
            boundary_vertices: 4,
            holes: 0,
            ratio: 0.99,
        }]
    );
    for i in [55, 54, 45, 44] {
        poly.faces.remove(i);
    }
    let ring = planar_redundancy(&poly, &poly.to_trimesh().unwrap(), &table).unwrap();
    assert_eq!((ring.total_triangles, ring.redundant_triangles), (192, 184));
    assert_eq!(ring.regions.len(), 1);
    let r = &ring.regions[0];
    assert_eq!((r.boundary_vertices, r.holes, r.min_triangles), (8, 1, 8));
}

#[test]
fn planar_redundancy_respects_authored_and_corner_barriers() {
    let (base, table) = planar_grid();
    let cut = (0..10).map(|i| (5 + 11 * i, 16 + 11 * i));
    let split = |poly: &PolyMesh, tri: &TriMesh| {
        let report = planar_redundancy(poly, tri, &table).unwrap();
        assert_eq!(report.regions.len(), 2);
        assert_eq!(report.redundant_triangles, 178);
        for (side, r) in report.regions.iter().enumerate() {
            // Keep all 11 protected seam vertices and the two opposite corners.
            assert_eq!(
                (r.triangles, r.boundary_vertices, r.min_triangles),
                (100, 13, 11)
            );
            assert_eq!(r.face_indices.len(), 50);
            assert!(r.face_indices.iter().all(|f| (f % 10) / 5 == side as u32));
        }
    };
    let tri = base.to_trimesh().unwrap();
    let mut marked = base.clone();
    marked.uv_seams.extend(cut.clone());
    split(&marked, &tri);
    marked.uv_seams.clear();
    marked.hard_edges.extend(cut.clone());
    split(&marked, &tri);
    marked.hard_edges.clear();
    marked.edge_creases.extend(cut.map(|e| (e, 0.5)));
    split(&marked, &tri);
    marked.edge_creases.values_mut().for_each(|v| *v = 0.);
    assert_eq!(
        planar_redundancy(&marked, &tri, &table)
            .unwrap()
            .redundant_triangles,
        198
    );

    let mut material = tri.clone();
    let mut group = tri.clone();
    let mut normals = tri.clone();
    let mut colors = tri.clone();
    colors.corner_colors = vec![[1.; 4]; 600];
    let mut uvs = tri.clone();
    let mut uv = vec![DVec2::ZERO; 600];
    for (i, source) in tri.sources.iter().enumerate() {
        if source.face % 10 >= 5 {
            material.face_materials[i] = MaterialSlotId::new("trim").unwrap();
            group.face_groups[i] = Some(FaceGroupId::new("bevel.strip").unwrap());
            normals.corner_normals[3 * i..3 * i + 3].fill(DVec3::Y);
            colors.corner_colors[3 * i..3 * i + 3].fill([0.5; 4]);
            uv[3 * i..3 * i + 3].fill(DVec2::X);
        }
    }
    uvs.corner_uvs.insert("uv1".into(), uv);
    for mesh in [material, group, normals, colors, uvs] {
        split(&base, &mesh);
    }
}

#[test]
fn planar_redundancy_smooth_sphere() {
    let mut sphere = TriMesh::default();
    // Latitude rings share vertices and smooth normals, including the wrap.
    let n = 24;
    sphere.positions.push(DVec3::Z);
    for row in 1..12 {
        let phi = std::f64::consts::PI * f64::from(row) / 12.;
        for i in 0..n {
            let a = std::f64::consts::TAU * f64::from(i) / f64::from(n);
            sphere.positions.push(DVec3::new(
                phi.sin() * a.cos(),
                phi.sin() * a.sin(),
                phi.cos(),
            ));
        }
    }
    let south = sphere.positions.len() as u32;
    sphere.positions.push(-DVec3::Z);
    for i in 0..n {
        let (mut a, mut b) = (1 + i, 1 + (i + 1) % n);
        sphere.indices.push([0, a, b]);
        for _ in 0..10 {
            sphere.indices.extend([[a, a + n, b], [b, a + n, b + n]]);
            a += n;
            b += n;
        }
        sphere.indices.push([a, south, b]);
    }
    sphere.corner_normals = sphere
        .indices
        .iter()
        .flatten()
        .map(|&v| sphere.positions[v as usize])
        .collect();
    assert!(sphere.check_manifold_stats().unwrap().is_closed_manifold());
    let r = planar_redundancy(&PolyMesh::default(), &sphere, &ProvenanceTable::default()).unwrap();
    assert_eq!((r.total_triangles, r.redundant_triangles), (528, 0));
    assert!(r.regions.is_empty());
}

#[test]
fn planar_redundancy_uses_seed_plane_and_local_extent() {
    let strip = |width: f64, rise: f64| {
        let mut tri = TriMesh::default();
        for (i, height) in [0., 0., rise, 3. * rise].into_iter().enumerate() {
            let p = DVec3::new(i as f64 * width, 0., height);
            tri.positions.extend([p, p + DVec3::Y]);
        }
        for i in [0, 2, 4] {
            tri.indices
                .extend([[i, i + 2, i + 1], [i + 1, i + 2, i + 3]]);
        }
        tri.positions.push(DVec3::splat(1e6)); // unrelated to this region
        planar_redundancy(&PolyMesh::default(), &tri, &ProvenanceTable::default()).unwrap()
    };
    // Each successive fold is ~0.06 degrees, the last is ~0.12 from the seed.
    let angled = strip(1e-4, 1.05e-7);
    assert_eq!(angled.regions.len(), 1);
    assert_eq!(angled.regions[0].triangles, 4);
    assert_eq!(strip(1., 2e-6).redundant_triangles, 0);
    assert_eq!(strip(30., 2e-6).redundant_triangles, 4);
}

#[test]
fn planar_redundancy_rechecks_distance_when_the_region_grows() {
    let tri = TriMesh {
        positions: vec![
            DVec3::ZERO,
            DVec3::X,
            DVec3::Y,
            DVec3::new(0., -1., 2e-6),
            DVec3::X * 30.,
        ],
        indices: vec![[0, 1, 2], [1, 0, 3], [2, 1, 4]],
        ..Default::default()
    };
    let r = planar_redundancy(&PolyMesh::default(), &tri, &ProvenanceTable::default()).unwrap();
    assert_eq!(r.regions.len(), 1);
    assert_eq!(r.regions[0].face_indices, [0, 1, 2]);
}

#[test]
fn planar_redundancy_non_manifold_edges_separate_coplanar_faces() {
    let (mut poly, table) = planar_grid();
    for i in 0..10 {
        let v = 5 + 11 * i;
        let tip = poly.vertices.len() as u32;
        poly.vertices.push(poly.vertices[v as usize] + DVec3::Z);
        poly.faces.push(PolyFace {
            vertices: vec![v, v + 11, tip],
            ..poly.faces[0].clone()
        });
    }
    let tri = poly.to_trimesh().unwrap();
    assert_eq!(tri.check_manifold_stats().unwrap().non_manifold_edges, 10);
    let r = planar_redundancy(&poly, &tri, &table).unwrap();
    assert_eq!((r.total_triangles, r.redundant_triangles), (210, 178));
    assert_eq!(r.regions.len(), 2);
    assert!(r.regions.iter().all(|region| region.triangles == 100));
}

#[test]
fn invalid_degenerate_non_manifold_disconnected_and_sampled_lod() {
    let mut a = cuboid([0.; 3], [1.; 3]);
    assert!(check_topology(&a).codes.is_empty());
    let b = cuboid([2., 0., 0.], [1.; 3]);
    a.append(&b).unwrap();
    assert_eq!(check_topology(&a).codes, [Code::Disconnected]);
    let report = check_lod_deviation(&b, &a, 0.1).unwrap();
    assert_eq!(report.code, Some(Code::LodDeviation));
    assert_eq!(report.directed_distances, [0., 2.]);
    a.indices.push([0, 0, 1]);
    let report = check_topology(&a);
    assert!(
        report.codes.contains(&Code::NonManifold) && report.codes.contains(&Code::DegenerateFace)
    );
    a.indices[0][0] = u32::MAX;
    assert_eq!(check_topology(&a).codes, [Code::InvalidGeometry]);
    assert!(
        check_topology_with(&rect(0., 0., 1., 1., 0.), true, false)
            .codes
            .is_empty()
    );
}
