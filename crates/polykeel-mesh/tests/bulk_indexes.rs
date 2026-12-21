use polykeel_core::{Aabb3, ContentHash, DVec3, hash_f64_canonical};
use polykeel_mesh::{EditableMesh, TriMesh};
use std::sync::Arc;

#[test]
fn bulk_streams_match_v1_for_signed_zero_and_large_buffers() {
    let mut m = TriMesh {
        positions: (0..100_000)
            .map(|i| DVec3::new(i as f64, 0., -1.))
            .collect(),
        indices: (0..99_998).map(|i| [i, i + 2, i + 1]).collect(),
        ..Default::default()
    };
    m.positions[0].x = -0.;
    m.positions[49_510].y = -0.;
    m.positions.last_mut().unwrap().z = -0.;
    for geometry in [false, true] {
        let mut h = blake3::Hasher::new();
        h.update(if geometry {
            b"TriMesh/geometry/v1"
        } else {
            b"TriMesh/topology/v1"
        });
        h.update(&(m.positions.len() as u64).to_le_bytes());
        h.update(&(m.indices.len() as u64).to_le_bytes());
        for i in m.indices.iter().flatten() {
            h.update(&i.to_le_bytes());
        }
        if geometry {
            for p in &m.positions {
                for v in p.to_array() {
                    hash_f64_canonical(&mut h, v).unwrap();
                }
            }
        }
        assert_eq!(
            if geometry {
                m.geometry_hash().unwrap()
            } else {
                m.topology_hash()
            },
            ContentHash(h.finalize().into())
        );
    }
    m.positions[80_000].y = f64::INFINITY;
    assert!(m.geometry_hash().is_err());
}

#[test]
fn parallel_edge_blocks_keep_global_ids_across_sparse_strips() {
    // Several short, non-aligned blocks, with a completely empty strip.
    let mut mesh = TriMesh {
        positions: vec![DVec3::ZERO; 131_100],
        ..Default::default()
    };
    for (v, length) in [
        (1, 1.),
        (32767, 2.),
        (32775, 3.),
        (65536, 4.),
        (131072, 10.),
    ] {
        mesh.positions[v + 1].x = length;
        mesh.positions[v + 2].y = 1.;
        mesh.indices.push([v as u32, v as u32 + 1, v as u32 + 2]);
    }
    let mut m = EditableMesh::from_triangles(Arc::new(mesh)).unwrap();
    m.prepare_queries();
    assert_eq!(m.edge_count(), 15);
    assert_eq!(m.boundary_candidates(), (0..15).collect::<Vec<_>>());
    for i in 0..15 {
        let e = m.edge_at(i).unwrap();
        assert_eq!(m.edge_id(e), Some(i));
        if i > 0 {
            assert!(m.edge_at(i - 1).unwrap() < e);
        }
    }
    let check_long = |m: &EditableMesh<'_>| {
        let hits = m.length_candidates(Some(9.), None).unwrap();
        assert!(hits.contains(&m.edge_id((131072, 131073)).unwrap()));
        assert!(hits.contains(&m.edge_id((131073, 131074)).unwrap()));
    };
    check_long(&m);
    m.transaction(|work| work.delete_face(1), |_, _| Ok(()))
        .unwrap();
    assert_eq!(m.edge_count(), 12);
    check_long(&m);
}

#[test]
fn parallel_validation_reports_the_first_invalid_triangle() {
    let mut mesh = TriMesh {
        positions: vec![DVec3::ZERO, DVec3::X, DVec3::Y],
        indices: vec![[0, 1, 2]; 131_073],
        ..Default::default()
    };
    mesh.indices[3456] = [2, 2, 0];
    mesh.indices[80000] = [2, 1, 1];
    let err = EditableMesh::from_triangles(Arc::new(mesh)).unwrap_err();
    assert!(err.to_string().contains("face 3456,"), "{err}");
}

#[test]
fn part_scope_and_partial_leaves_match_live_extrema() {
    let mesh = TriMesh {
        positions: (0..2100)
            .map(|x| DVec3::new(x as f64, (x % 3) as f64, 0.))
            .collect(),
        indices: vec![[0, 1, 3], [3, 4, 6]],
        ..Default::default()
    };
    let mut m = EditableMesh::from_triangles(Arc::new(mesh)).unwrap();
    let check = |m: &EditableMesh<'_>| {
        let coords: Vec<_> = m.vertex_ids().map(|i| m.point(i).unwrap()).collect();
        let live = Aabb3::from_points(&coords).unwrap();
        for x in [
            -500., -30., 0., 0.5, 1., 2.5, 3., 4., 1840., 2098., 2099., 3000.,
        ] {
            for y in [-1., 0., 0.5, 2., 4.] {
                let min = DVec3::new(x, y, 0.);
                let area = Aabb3 {
                    min,
                    max: min + DVec3::splat(0.1),
                };
                let overlaps =
                    |b: Aabb3| b.min.cmple(area.max).all() && b.max.cmpge(area.min).all();
                assert_eq!(m.vertex_bounds_overlap(area), overlaps(live), "{area:?}");
                if y == 0. {
                    let faces = m
                        .face_ids()
                        .filter(|&i| {
                            let points: Vec<_> = m
                                .face_vertices(i)
                                .unwrap()
                                .iter()
                                .map(|&v| m.point(v).unwrap())
                                .collect();
                            overlaps(Aabb3::from_points(&points).unwrap())
                        })
                        .collect::<Vec<_>>();
                    assert_eq!(m.candidates(area, false, 100).unwrap(), faces);
                    let vertices = m
                        .vertex_ids()
                        .filter(|&i| {
                            let p = m.point(i).unwrap();
                            overlaps(Aabb3 { min: p, max: p })
                        })
                        .collect::<Vec<_>>();
                    assert_eq!(m.candidates(area, true, 100).unwrap(), vertices);
                }
            }
        }
    };
    let gap = Aabb3 {
        min: DVec3::new(0.4, 0.4, 0.),
        max: DVec3::new(0.6, 0.6, 0.),
    };
    assert!(m.vertex_bounds_overlap(gap));
    m.prepare_queries();
    check(&m);
    let original = m.clone();
    m.move_vertex(0, DVec3::new(-30., -1., 0.)).unwrap();
    m.delete_vertex(2099, false).unwrap();
    let loose = m.add_vertex(DVec3::new(3000., 4., 0.)).unwrap();
    check(&m);
    m.delete_vertex(loose, false).unwrap();
    m.move_vertex(0, DVec3::new(1., 0., 0.)).unwrap();
    check(&m);
    check(&original);
}
