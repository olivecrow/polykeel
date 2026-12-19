use polykeel_core::*;
use polykeel_mesh::*;
use std::collections::BTreeMap;

fn square(x: f64, y: f64, width: f64) -> Vec<DVec2> {
    [DVec2::ZERO, DVec2::X, DVec2::ONE, DVec2::Y]
        .map(|p| p * width + DVec2::new(x, y))
        .to_vec()
}

#[test]
fn profile_closure_winding_and_holes() {
    let mut outer = square(0., 0., 4.);
    outer.reverse();
    outer.push(outer[0]);
    let p = Profile2D::new(outer, vec![square(1., 1., 2.)]).unwrap();
    assert_eq!(p.outer.len(), 4);
    assert_eq!(p.area(), 12.);
    let turn = |v: &[DVec2]| (v[1] - v[0]).perp_dot(v[2] - v[0]);
    assert!(turn(&p.outer) > 0. && turn(&p.holes[0]) < 0.);
    for invalid in [
        vec![square(0., 1., 1.)],
        vec![square(-2., 1., 1.)],
        vec![square(3., 1., 2.)],
        vec![square(1., 1., 2.), square(1.5, 1.5, 0.1)],
        vec![square(1., 1., 1.), square(2., 1., 1.)],
    ] {
        assert!(Profile2D::new(p.outer.clone(), invalid).is_err());
    }
    let mut bow = square(0., 0., 3.);
    bow.swap(1, 2);
    assert!(matches!(
        Profile2D::new(bow, vec![]),
        Err(PolykeelError::Diagnostic {
            code: DiagnosticCode::ProfileSelfIntersection,
            ..
        })
    ));
    for invalid in [
        vec![],
        vec![DVec2::ZERO; 3],
        vec![DVec2::NAN, DVec2::X, DVec2::Y],
        square(0., 0., 1e-7),
    ] {
        assert!(Profile2D::new(invalid, vec![]).is_err());
    }
}

#[test]
fn provenance_is_interned_by_all_fields() {
    let mut table = ProvenanceTable::default();
    let record = ProvenanceRecord {
        owner: PartId::new("wall").unwrap(),
        origin: FeatureId::new("cutter").unwrap(),
        operation: "difference".into(),
        role: "jamb".into(),
        tags: vec!["opening".into()],
        mapping_quality: MappingQuality::Traced,
        mapping_shape: MappingShape::Split,
    };
    let a = table.intern(record.clone()).unwrap();
    assert_eq!(table.intern(record.clone()).unwrap(), a);
    let mut b = record.clone();
    b.tags.clear();
    assert_ne!(table.intern(b).unwrap(), a);
    assert_eq!(table.get(a), Some(&record));
    assert_eq!(table.len(), 2);
    assert!(table.get(ProvenanceId(2)).is_none());
}

fn face(vertices: &[u32]) -> PolyFace {
    PolyFace {
        vertices: vertices.to_vec(),
        corners: vec![],
        material_slot: "wall".parse().unwrap(),
        face_group: Some("panel".parse().unwrap()),
        provenance: ProvenanceId(9),
    }
}

fn panel() -> PolyMesh {
    let mut polygon = face(&[0, 1, 2, 3, 4]);
    let vertices = vec![
        DVec3::ZERO,
        DVec3::X * 2.,
        DVec3::new(2., 2., 0.),
        DVec3::new(1., 0.5, 0.),
        DVec3::Y * 2.,
    ];
    polygon.corners = vertices
        .iter()
        .enumerate()
        .map(|(i, p)| CornerAttr {
            normal: None,
            uvs: BTreeMap::from([("local".into(), p.truncate())]),
            color: Some([i as f32 / 4.; 4]),
        })
        .collect();
    let mut mesh = PolyMesh {
        vertices,
        faces: vec![polygon],
        ..Default::default()
    };
    mesh.external_uvs.insert(
        "atlas".into(),
        ExternalUvStream {
            part: "a".parse().unwrap(),
            variant: "base".into(),
            topology_hash: mesh.topology_hash(),
            corner_mapping_hash: mesh.corner_mapping_hash(),
            values: (0..5).map(|i| DVec2::splat(i as f64)).collect(),
            corner_indices: vec![4, 3, 2, 1, 0],
        },
    );
    mesh
}

#[test]
fn concave_ears_preserve_original_edges_and_corner_data() {
    let poly = panel();
    let tri = poly.to_trimesh().unwrap();
    assert_eq!(tri, poly.to_trimesh().unwrap());
    assert_eq!(tri.indices, [[1, 2, 3], [0, 1, 3], [0, 3, 4]]);
    assert_eq!(tri.surface_area().unwrap(), 2.5);
    assert_eq!(
        tri.is_original_edge
            .iter()
            .flatten()
            .filter(|&&b| b)
            .count(),
        5
    );
    assert_eq!(tri.check_manifold_stats().unwrap().boundary_edges, 5);
    for (i, &v) in tri.indices.iter().flatten().enumerate() {
        assert_eq!(tri.sources[i / 3].corners[i % 3], v);
        assert_eq!(
            tri.corner_uvs["local"][i],
            poly.vertices[v as usize].truncate()
        );
        assert_eq!(tri.corner_uvs["atlas"][i], DVec2::splat((4 - v) as f64));
        assert_eq!(tri.corner_colors[i], [v as f32 / 4.; 4]);
        assert_eq!(tri.corner_normals[i], DVec3::Z);
        assert_eq!(tri.face_provenance[i / 3], ProvenanceId(9));
        assert_eq!(tri.face_materials[i / 3].as_str(), "wall");
        assert_eq!(tri.face_groups[i / 3].as_ref().unwrap().as_str(), "panel");
    }
    let mut reverse = poly.clone();
    reverse.external_uvs.clear();
    reverse.faces[0].vertices.reverse();
    reverse.faces[0].corners.reverse();
    let back = reverse.to_trimesh().unwrap();
    assert_eq!(back.surface_area().unwrap(), 2.5);
    assert!(back.corner_normals.iter().all(|n| *n == -DVec3::Z));
}

#[test]
fn external_uv_mapping_survives_movement_but_rejects_stale_topology() {
    let mut mesh = panel();
    let original = mesh.external_uvs.clone();
    mesh.vertices[3].y = 0.25;
    mesh.to_trimesh().unwrap();
    assert_eq!(mesh.external_uvs, original);
    mesh.faces[0].vertices.rotate_left(1);
    assert!(matches!(
        mesh.to_trimesh(),
        Err(PolykeelError::Diagnostic {
            code: DiagnosticCode::UvRebindRequired,
            ..
        })
    ));
    let mut mesh = panel();
    mesh.external_uvs.get_mut("atlas").unwrap().corner_indices[0] = 5;
    assert!(mesh.to_trimesh().is_err());
    mesh.external_uvs.clear();
    mesh.vertices[1].z = 1.;
    assert!(mesh.to_trimesh().is_err());
    mesh.faces[0].vertices[1] = 5;
    assert!(mesh.to_trimesh().is_err());
}

#[test]
fn smoothing_fans_stop_at_hard_edges_only() {
    let mut p = PolyMesh {
        vertices: vec![DVec3::ZERO, DVec3::X, DVec3::Y, DVec3::Z * 2.],
        faces: vec![face(&[0, 1, 2]), face(&[1, 0, 3])],
        ..Default::default()
    };
    p.edge_creases.insert((0, 1), 4.);
    p.uv_seams.insert((0, 1));
    let adj = p.adjacency().unwrap();
    assert_eq!(adj.half_edges[0].twin, Some(3));
    assert_eq!(adj.half_edges[3].twin, Some(0));
    assert_eq!(adj.half_edges[2].next, 0);
    assert!(adj.half_edges[1].twin.is_none());
    let hash = p.to_trimesh().unwrap().geometry_hash().unwrap();
    p.compute_vertex_normals().unwrap();
    assert!(
        p.faces[0].corners[0]
            .normal
            .unwrap()
            .abs_diff_eq((DVec3::Y + DVec3::Z).normalize(), 1e-12)
    );
    p.compute_weighted_normals().unwrap();
    assert!(
        p.faces[0].corners[0]
            .normal
            .unwrap()
            .abs_diff_eq((2. * DVec3::Y + DVec3::Z).normalize(), 1e-12)
    );
    p.hard_edges.insert((0, 1));
    p.compute_weighted_normals().unwrap();
    assert_eq!(p.faces[0].corners[0].normal, Some(DVec3::Z));
    assert_eq!(p.faces[1].corners[1].normal, Some(DVec3::Y));
    assert_eq!(p.edge_creases[&(0, 1)], 4.);
    assert!(p.uv_seams.contains(&(0, 1)));
    assert_eq!(hash, p.to_trimesh().unwrap().geometry_hash().unwrap());
    p.faces.push(face(&[0, 1, 3]));
    let adj = p.adjacency().unwrap();
    assert_eq!(adj.incidence[&(0, 1)].len(), 3);
    assert!(adj.half_edges[0].twin.is_none());
    assert_eq!(
        p.to_trimesh()
            .unwrap()
            .check_manifold_stats()
            .unwrap()
            .non_manifold_edges,
        1
    );
}

fn tetrahedron() -> TriMesh {
    PolyMesh {
        vertices: vec![DVec3::ZERO, DVec3::X, DVec3::Y, DVec3::Z],
        faces: vec![
            face(&[0, 2, 1]),
            face(&[0, 1, 3]),
            face(&[1, 2, 3]),
            face(&[0, 3, 2]),
        ],
        ..Default::default()
    }
    .to_trimesh()
    .unwrap()
}

#[test]
fn logical_hashes_ignore_layout_and_shading() {
    let mut tri = tetrahedron();
    let h = tri.geometry_hash().unwrap();
    let t = tri.topology_hash();
    tri.chunk_size = 16384;
    tri.corner_normals.clear();
    tri.positions[0].z = -0.;
    tri.face_provenance[0] = ProvenanceId(0);
    assert_eq!(h, tri.geometry_hash().unwrap());
    tri.positions[1].x = 2.;
    assert_eq!(t, tri.topology_hash());
    assert_ne!(h, tri.geometry_hash().unwrap());
    tri.flip_winding();
    assert_ne!(t, tri.topology_hash());
    tri.positions[0].x = f64::INFINITY;
    assert!(tri.geometry_hash().is_err());
}

#[test]
fn reflected_geometry_keeps_outward_normals_and_positive_volume() {
    let mut tri = tetrahedron();
    assert!(tri.check_manifold_stats().unwrap().is_closed_manifold());
    assert_eq!(tri.signed_volume().unwrap(), 1. / 6.);
    assert!((tri.surface_area().unwrap() - (3. + 3f64.sqrt()) / 2.).abs() < 1e-12);
    let reflected = tri
        .transformed(Transform3 {
            translation: DVec3::splat(1e6),
            scale: DVec3::new(-2., 3., 1.),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(reflected.signed_volume().unwrap(), 1.);
    assert_eq!(
        reflected.compute_aabb().unwrap().size(),
        DVec3::new(2., 3., 1.)
    );
    for (i, indices) in reflected.indices.iter().enumerate() {
        let [a, b, c] = indices.map(|v| reflected.positions[v as usize]);
        assert!(
            reflected.corner_normals[3 * i].abs_diff_eq((b - a).cross(c - a).normalize(), 1e-12)
        );
    }
    tri.flip_winding();
    assert_eq!(tri.signed_volume().unwrap(), -1. / 6.);
    tri.append(&reflected).unwrap();
    assert_eq!(tri.positions.len(), 8);
    assert!(tri.indices[4].iter().all(|i| *i >= 4));
    assert_eq!(tri.sources[4].face, 4);
    tri.validate().unwrap();
}

#[test]
fn flipping_and_failed_append_are_reversible() {
    let mut tri = panel().to_trimesh().unwrap();
    let original = tri.clone();
    tri.flip_winding();
    assert_eq!(tri.is_original_edge[0], [false, true, true]);
    assert_eq!(tri.corner_colors[1], original.corner_colors[2]);
    assert_eq!(tri.corner_uvs["atlas"][1], original.corner_uvs["atlas"][2]);
    tri.flip_winding();
    assert_eq!(tri, original);
    assert!(tri.append(&tetrahedron()).is_err());
    assert_eq!(tri, original);
    tri.indices[0][0] = u32::MAX;
    assert!(tri.validate().is_err());
    assert!(tri.signed_volume().is_err());
    assert!(tri.check_manifold_stats().is_err());
}

#[test]
fn closed_shells_sharing_a_single_vertex_are_non_manifold() {
    let mut tri = tetrahedron();
    let mirrored = tri
        .transformed(Transform3 {
            scale: -DVec3::ONE,
            ..Default::default()
        })
        .unwrap();
    tri.append(&mirrored).unwrap();
    assert!(tri.check_manifold_stats().unwrap().is_closed_manifold());
    for index in tri.indices.iter_mut().flatten() {
        if *index == 4 {
            *index = 0;
        }
    }
    let stats = tri.check_manifold_stats().unwrap();
    assert_eq!(stats.non_manifold_vertices, 1);
    assert_eq!(stats.non_manifold_edges, 0);
    assert!(!stats.is_closed_manifold());
}

#[test]
fn winding_and_thin_triangles_are_diagnosed() {
    let mut tri = tetrahedron();
    tri.indices[0].swap(1, 2);
    assert_eq!(tri.check_manifold_stats().unwrap().inconsistent_winding, 3);
    let poly = PolyMesh {
        vertices: vec![DVec3::ZERO, DVec3::X, DVec3::new(0.5, 1e-8, 0.)],
        faces: vec![face(&[0, 1, 2])],
        ..Default::default()
    };
    assert!(poly.to_trimesh().is_err());
    let thin = TriMesh {
        positions: poly.vertices,
        indices: vec![[0, 1, 2]],
        ..Default::default()
    };
    assert_eq!(thin.check_manifold_stats().unwrap().degenerate_faces, 1);
    assert!(
        !TriMesh::default()
            .check_manifold_stats()
            .unwrap()
            .is_closed_manifold()
    );
}
