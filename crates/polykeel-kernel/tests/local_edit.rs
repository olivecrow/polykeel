use polykeel_core::{DVec2, DVec3, DiagnosticCode, MaterialSlotId, PolykeelError};
use polykeel_kernel::{MeshEdit::*, Result, apply_local_edits, make_box, make_grid, mesh_edit};
use polykeel_mesh::{CornerAttr, EditableMesh, PolyFace, ProvenanceId, TriMesh, edge_key};
use std::sync::Arc;

#[test]
fn single_face_has_one_shared_transition_and_keeps_corner_data() -> Result<()> {
    let mut cube = make_box(DVec3::ZERO, DVec3::ONE, 0.)?.mesh;
    let [a, b] = [cube.faces[0].vertices[0], cube.faces[0].vertices[1]];
    let key = edge_key(a, b);
    cube.hard_edges.insert(key);
    cube.uv_seams.insert(key);
    cube.edge_creases.insert(key, 2.5);
    for (i, f) in cube.faces.iter_mut().enumerate() {
        f.corners = f
            .vertices
            .iter()
            .map(|&v| CornerAttr {
                uvs: [("uv".into(), DVec2::new(i as f64, v as f64))].into(),
                color: Some([1.; 4]),
                normal: None,
            })
            .collect();
    }
    let result = mesh_edit(
        &cube,
        &[SubdivideFaces {
            faces: vec![0],
            levels: 1,
        }],
    )?;
    // The single planar face has only its centre free. The same shared
    // transitions, interpolated corners, flags and untouched back must survive.
    let relaxed = mesh_edit(
        &cube,
        &[SmoothFaces {
            faces: vec![0],
            levels: 1,
        }],
    )?;
    assert_eq!(result, relaxed);
    assert_eq!((result.faces.len(), result.vertices.len()), (9, 13));
    assert_eq!(
        result
            .faces
            .iter()
            .filter(|f| f.vertices.len() == 5)
            .count(),
        4
    );
    assert_eq!(
        result
            .faces
            .iter()
            .filter(|f| cube.faces.contains(f))
            .count(),
        1
    );
    let tri = result.to_trimesh()?;
    assert!(tri.check_manifold_stats()?.is_closed_manifold());
    assert!((tri.signed_volume()? - 1.).abs() < 1e-12);
    assert_eq!(result.hard_edges.len(), 2);
    assert_eq!(result.hard_edges, result.uv_seams);
    for e in &result.hard_edges {
        assert_eq!(result.edge_creases[e], 2.5);
    }
    let mid = result.hard_edges.first().unwrap().1;
    let uvs: Vec<_> = result
        .faces
        .iter()
        .flat_map(|f| f.vertices.iter().zip(&f.corners))
        .filter_map(|(&v, c)| (v == mid).then_some(c.uvs["uv"]))
        .collect();
    assert!(uvs.iter().any(|p| p.x == 0.) && uvs.iter().any(|p| p.x != 0.));
    assert!(uvs.iter().all(|p| p.y == (a + b) as f64 * 0.5));
    assert_eq!(cube.vertices.len(), 8);
    for level in [2, 3] {
        let m = mesh_edit(
            &cube,
            &[SubdivideFaces {
                faces: vec![0],
                levels: level,
            }],
        )?;
        let relaxed = mesh_edit(
            &cube,
            &[SmoothFaces {
                faces: vec![0],
                levels: level,
            }],
        )?;
        assert_eq!(relaxed.faces, m.faces);
        assert_eq!(relaxed.uv_seams, m.uv_seams);
        assert_eq!(relaxed.hard_edges, m.hard_edges);
        assert_eq!(relaxed.edge_creases, m.edge_creases);
        assert_eq!(&relaxed.vertices[..8], &cube.vertices[..]);
        assert!(
            relaxed
                .to_trimesh()?
                .check_manifold_stats()?
                .is_closed_manifold()
        );
        assert_eq!(m.faces.len(), 5 + 4usize.pow(level as u32));
        assert!(m.to_trimesh()?.check_manifold_stats()?.is_closed_manifold());
    }
    Ok(())
}
#[test]
fn single_edge_split_is_local_and_respects_input_direction() -> Result<()> {
    let cube = make_box(DVec3::ZERO, DVec3::ONE, 0.)?.mesh;
    let result = mesh_edit(
        &cube,
        &[SubdivideEdges {
            edges: vec![(1, 0), (0, 1)],
            levels: 2,
        }],
    )?;
    assert_eq!(result.faces.len(), 6);
    assert_eq!(result.vertices.len(), 11);
    assert_eq!(
        result
            .faces
            .iter()
            .filter(|f| f.vertices.len() == 7)
            .count(),
        2
    );
    assert!(
        result
            .to_trimesh()?
            .check_manifold_stats()?
            .is_closed_manifold()
    );
    let part = mesh_edit(
        &cube,
        &[SplitEdge {
            edge: (1, 0),
            t: 0.25,
        }],
    )?;
    assert_eq!(
        part.vertices[8],
        cube.vertices[1].lerp(cube.vertices[0], 0.25)
    );
    Ok(())
}

#[test]
fn oblique_midpoints_are_never_ears_or_warped_diagonals() -> Result<()> {
    let pts = [
        DVec3::new(0.13, 0.71, 0.19),
        DVec3::new(0.23, 0.05, 1.3),
        DVec3::new(0.91, 0.84, 0.17),
    ];
    let area = (pts[1] - pts[0]).cross(pts[2] - pts[0]);
    for reverse in [false, true] {
        for shift in 0..3 {
            let mut indices = if reverse { [2, 1, 0] } else { [0, 1, 2] };
            indices.rotate_left(shift);
            for levels in 1..=4 {
                let mut m = EditableMesh::from_triangles(Arc::new(TriMesh {
                    positions: pts.to_vec(),
                    indices: vec![indices],
                    ..Default::default()
                }))?;
                apply_local_edits(
                    &mut m,
                    &[SubdivideEdges {
                        edges: vec![(0, 1)],
                        levels,
                    }],
                )?;
                let (tri, _) = polykeel_kernel::indexed_geometry(&m)?;
                assert_eq!(tri.indices.len(), 1 << levels);
                let expected = if reverse { -area } else { area } / (1 << levels) as f64;
                for ids in tri.indices {
                    let [a, b, c] = ids.map(|i| tri.positions[i as usize]);
                    assert!(((b - a).cross(c - a) - expected).length() < 1e-12);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn cached_summaries_and_edge_ranks_match_whole_net_across_empty_bands() -> Result<()> {
    // Distinct square islands exercise starts, gaps and ends of the sorted edge table.
    let mut base = TriMesh::default();
    for i in 0..256u32 {
        let x = 3. * i as f64;
        let a = i * 4;
        base.positions.extend([
            DVec3::new(x, 0., 0.),
            DVec3::new(x + 1., 0., 0.),
            DVec3::new(x + 1., 1., 0.),
            DVec3::new(x, 1., 0.),
        ]);
        base.indices.extend([[a, a + 1, a + 2], [a, a + 2, a + 3]]);
    }
    let mut m = EditableMesh::from_triangles(Arc::new(base))?;
    m.prepare_queries();
    verify(&m)?;
    let frozen = m.clone();
    let tall = polykeel_core::Aabb3 {
        min: DVec3::new(-1., -1., 8.),
        max: DVec3::new(800., 2., 20.),
    };
    assert!(m.candidates(tall, false, usize::MAX).unwrap().is_empty());
    assert!(m.length_candidates(Some(5.), None).unwrap().is_empty());
    assert!(m.sharp_candidates(35.).unwrap().is_empty());

    for start in [0, 128, 160, 480] {
        let remove: Vec<_> = (start..start + 32).map(DeleteFace).collect();
        apply_local_edits(&mut m, &remove)?;
        verify(&m)?;
    }
    apply_local_edits(
        &mut m,
        &[AddEdge((0, 962)), AddEdge((259, 260)), AddEdge((962, 1023))],
    )?;
    verify(&m)?;
    // Prime both caches, then change a vertex in a previously visited page.
    for i in [50, 51, 97, 139, 225] {
        let v = i * 4;
        let edge = m.edge_id((v, v + 2)).unwrap();
        let point = m.point(v + 2).unwrap();
        for height in [2., 10., 0.] {
            apply_local_edits(
                &mut m,
                &[MoveVertex {
                    vertex: v + 2,
                    position: point + DVec3::Z * height,
                }],
            )?;
            verify(&m)?;
            let hits = m.candidates(tall, false, usize::MAX).unwrap();
            let range = m.property_candidates(|r| r.area[1] > 4.).unwrap();
            if height > 8. {
                assert!(m.sharp_candidates(35.).unwrap().contains(&edge));
                assert!(m.length_candidates(Some(5.), None).unwrap().contains(&edge));
                for f in [i * 2, i * 2 + 1] {
                    assert!(hits.contains(&f) && range.contains(&f));
                }
            } else {
                assert!(hits.is_empty() && range.is_empty());
            }
        }
    }
    verify(&frozen)?;
    assert!(
        frozen
            .candidates(tall, false, usize::MAX)
            .unwrap()
            .is_empty()
    );
    assert!(frozen.sharp_candidates(35.).unwrap().is_empty());
    Ok(())
}

#[test]
fn cleanup_keeps_wire_endpoints_when_repair_compacts_unrelated_vertices() -> Result<()> {
    use polykeel_kernel::{CleanupOptions, cleanup};
    let mut grid = make_grid(DVec2::ONE, 1, 1)?;
    let v = grid.vertices.len() as u32;
    grid.mesh
        .vertices
        .extend([DVec3::splat(2.), DVec3::splat(3.), DVec3::splat(4.)]);
    grid.mesh.loose_edges.insert((v + 1, v + 2));
    let (fixed, stats) = cleanup(
        &grid,
        CleanupOptions {
            repair: true,
            weld: false,
            dissolve: false,
            preserve_face_ids: true,
        },
    )?;
    assert_eq!(stats.removed_unused, 1);
    assert_eq!(
        fixed.loose_edges.iter().copied().collect::<Vec<_>>(),
        vec![(v, v + 1)]
    );
    assert_eq!(fixed.vertices[v as usize], DVec3::splat(3.));
    fixed.check_indices()?;
    Ok(())
}

#[test]
fn adjacent_selected_triangles_share_their_diagonal() -> Result<()> {
    let src = Arc::new(TriMesh {
        positions: vec![DVec3::ZERO, DVec3::X, DVec3::ONE - DVec3::Z, DVec3::Y],
        indices: vec![[0, 1, 2], [0, 2, 3]],
        ..Default::default()
    });
    let mut m = EditableMesh::from_triangles(src.clone())?;
    apply_local_edits(
        &mut m,
        &[SubdivideFaces {
            faces: vec![0, 1],
            levels: 1,
        }],
    )?;
    assert_eq!(
        (m.vertex_count(), m.face_count(), m.edge_count()),
        (9, 8, 16)
    );
    let tri = m.to_polygons()?.to_trimesh()?;
    assert!((tri.surface_area()? - 1.).abs() < 1e-12);
    assert_eq!(tri.check_manifold_stats()?.boundary_edges, 8);
    assert_eq!(src.indices.len(), 2);
    Ok(())
}

#[test]
fn add_delete_wires_caps_and_rollback() -> Result<()> {
    let grid = make_grid(DVec2::ONE, 2, 2)?;
    let mut m = EditableMesh::from_polygons(&grid)?;
    let before = m.clone();
    let face = PolyFace {
        vertices: vec![9, 10, 11],
        material_slot: MaterialSlotId::new("material")?,
        provenance: ProvenanceId(0),
        face_group: None,
        corners: vec![],
    };
    apply_local_edits(
        &mut m,
        &[
            AddVertex(DVec3::ZERO),
            AddVertex(DVec3::X),
            AddVertex(DVec3::Y),
            AddEdge((10, 9)),
        ],
    )?;
    assert_eq!(m.loose_edges().len(), 1);
    assert_ne!(m.island(0)?, m.island(9)?);
    let edge = m.edge_id((9, 10)).unwrap();
    assert_eq!(m.edge_at(edge), Some((9, 10)));
    apply_local_edits(&mut m, &[CreateFace(face)])?;
    assert!(m.loose_edges().is_empty());
    assert_eq!(m.edge_faces((9, 10)), [4]);
    assert_ne!(m.island(0)?, m.island(9)?);
    let mut temporary = m.clone();
    for edit in [
        DeleteFace(4),
        AddEdge((11, 9)),
        DeleteEdge {
            edge: (9, 11),
            cascade: false,
        },
        AddEdge((0, 10)),
        DeleteEdge {
            edge: (10, 0),
            cascade: false,
        },
    ] {
        apply_local_edits(&mut temporary, &[edit])?;
        verify(&temporary)?;
    }
    assert_eq!(temporary.indexed_island(11, 1).unwrap(), [11]);
    assert_eq!(m.indexed_island(11, 3).unwrap(), [9, 10, 11]);
    let saved = m.to_polygons()?;
    assert!(apply_local_edits(&mut m, &[DeleteFace(2), DeleteVertex(9)]).is_err());
    assert_eq!(saved, m.to_polygons()?);
    assert!(
        apply_local_edits(
            &mut m,
            &[DeleteEdge {
                edge: (9, 10),
                cascade: false
            }]
        )
        .is_err()
    );
    apply_local_edits(
        &mut m,
        &[
            DeleteEdge {
                edge: (9, 10),
                cascade: true,
            },
            DeleteVertex(9),
            DeleteVertex(10),
            DeleteVertex(11),
        ],
    )?;
    assert_eq!(before.to_polygons()?, m.to_polygons()?);
    assert_eq!(before.edge_count(), m.edge_count());
    assert!(m.edge_at(m.edge_count() as u32).is_none());
    assert_eq!(m.face_ids().collect::<Vec<_>>(), [0, 1, 2, 3]);
    assert!(matches!(
        apply_local_edits(
            &mut m,
            &[SubdivideFaces {
                faces: vec![0],
                levels: 11
            }]
        ),
        Err(PolykeelError::Diagnostic {
            code: DiagnosticCode::ResourceBudgetExceeded,
            ..
        })
    ));
    Ok(())
}

// Recompute fans and graph connectivity without using any of the read indices.
fn verify(m: &EditableMesh<'_>) -> Result<()> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut edges: BTreeMap<_, Vec<u32>> = BTreeMap::new();
    let mut fans = vec![vec![]; m.next_vertex() as usize];
    let mut triangles = 0;
    for i in m.face_ids() {
        let vs = m.face_vertices(i).unwrap();
        triangles += vs.len() - 2;
        for (j, &v) in vs.iter().enumerate() {
            fans[v as usize].push(i);
            edges
                .entry(edge_key(v, vs[(j + 1) % vs.len()]))
                .or_default()
                .push(i);
        }
    }
    for e in m.loose_edges().iter() {
        assert!(edges.insert(e, vec![]).is_none());
    }
    assert_eq!(m.triangle_count(), triangles);
    assert_eq!(m.edge_count(), edges.len());
    let mut neighbors = vec![vec![]; m.next_vertex() as usize];
    let mut expected_boundary = vec![];
    for (idx, (&(a, b), faces)) in edges.iter().enumerate() {
        assert_eq!(m.edge_id((b, a)), Some(idx as u32));
        assert_eq!(m.edge_at(idx as u32), Some((a, b)));
        assert_eq!(&m.edge_faces((b, a)), faces);
        if faces.len() == 1 {
            expected_boundary.push(idx as u32);
        }
        neighbors[a as usize].push(b);
        neighbors[b as usize].push(a);
    }
    assert_eq!(m.edge_at(edges.len() as u32), None);
    let actual: Vec<_> = m
        .boundary_candidates()
        .into_iter()
        .filter(|&i| m.edge_faces(m.edge_at(i).unwrap()).len() == 1)
        .collect();
    assert_eq!(actual, expected_boundary);
    let mut seen = BTreeSet::new();
    let mut labels = BTreeSet::new();
    let mut isolated = vec![];
    for i in m.vertex_ids() {
        assert_eq!(m.incident_faces(i), &fans[i as usize]);
        if neighbors[i as usize].is_empty() {
            isolated.push(i);
        }
        if !seen.insert(i) {
            continue;
        }
        let label = m.island(i)?;
        assert!(
            labels.insert(label),
            "two disconnected components share a label"
        );
        let mut members = vec![];
        let mut todo = vec![i];
        while let Some(v) = todo.pop() {
            members.push(v);
            assert_eq!(m.island(v)?, label);
            for &other in &neighbors[v as usize] {
                if seen.insert(other) {
                    todo.push(other);
                }
            }
        }
        members.sort_unstable();
        assert_eq!(m.indexed_island(i, usize::MAX).unwrap(), members);
        assert!(m.indexed_island(i, members.len() - 1).is_none());
    }
    assert_eq!(m.loose_vertices(), isolated);
    let (tri, wires) = polykeel_kernel::indexed_geometry(m)?;
    let dense = m.to_polygons()?;
    let published = dense.to_trimesh()?;
    assert_eq!(tri.positions, published.positions);
    assert_eq!(tri.indices, published.indices);
    assert_eq!(wires, dense.loose_edges.iter().copied().collect::<Vec<_>>());
    Ok(())
}

#[test]
fn topology_indices_match_rebuilt_mesh_through_mixed_edits() -> Result<()> {
    let grid = make_grid(DVec2::ONE, 8, 7)?;
    let mut m = EditableMesh::from_polygons(&grid)?;
    m.prepare_queries();
    let original = m.clone();
    let mut state = 7u32;
    for step in 0..120 {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        let v = state % m.next_vertex();
        let f = state % m.next_face();
        let e = m.edge_at(state % (m.edge_count().max(1) as u32));
        let p = DVec3::new(step as f64, 2., 1.);
        let edit = match step % 8 {
            0 if m.face_vertices(f).is_some() => DeleteFace(f as usize),
            1 if m.point(v).is_some() => DeleteVertexCascade(v),
            2 if e.is_some() => SubdivideEdges {
                edges: vec![e.unwrap()],
                levels: 1,
            },
            3 if e.is_some() => DeleteEdge {
                edge: e.unwrap(),
                cascade: true,
            },
            4 if m.point(v).is_some()
                && m.point(m.next_vertex() - 1).is_some()
                && v != m.next_vertex() - 1
                && !m.has_edge((v, m.next_vertex() - 1)) =>
            {
                AddEdge((v, m.next_vertex() - 1))
            }
            5 if !m.loose_edges().is_empty() => DeleteEdge {
                edge: m.loose_edges().iter().next().unwrap(),
                cascade: false,
            },
            6 if m.face_vertices(f).is_some_and(|v| v.len() == 4) => SubdivideFaces {
                faces: vec![f],
                levels: 1,
            },
            _ => AddVertex(p),
        };
        apply_local_edits(&mut m, &[edit])?;
        verify(&m)?;
    }
    assert_eq!(original.to_polygons()?, grid.mesh);
    verify(&original)?;
    Ok(())
}

#[test]
fn shared_pages_and_true_bridge_removal() -> Result<()> {
    let mut source = TriMesh {
        positions: vec![DVec3::ZERO; 32767],
        ..Default::default()
    };
    source.positions.extend([
        DVec3::ZERO,
        DVec3::X,
        DVec3::Y,
        DVec3::Z,
        DVec3::Y + DVec3::Z,
    ]);
    source
        .indices
        .extend([[32767, 32768, 32769], [32769, 32770, 32771]]);
    let mut m = EditableMesh::from_triangles(Arc::new(source))?;
    m.prepare_queries();
    let original = m.clone();
    assert_eq!(m.island(32767)?, m.island(32771)?);
    apply_local_edits(&mut m, &[DeleteVertexCascade(32769)])?;
    assert_ne!(m.island(32767)?, m.island(32771)?);
    assert_eq!(original.island(32767)?, original.island(32771)?);
    assert_eq!(original.triangle_count(), 2);
    assert_eq!(m.triangle_count(), 0);
    let mut linked = original.clone();
    apply_local_edits(&mut linked, &[DeleteFace(1)])?;
    assert_ne!(linked.island(32767)?, linked.island(32771)?);
    apply_local_edits(&mut linked, &[AddEdge((32771, 32767))])?;
    assert_eq!(linked.island(32767)?, linked.island(32771)?);
    apply_local_edits(
        &mut linked,
        &[DeleteEdge {
            edge: (32767, 32771),
            cascade: false,
        }],
    )?;
    assert_ne!(linked.island(32767)?, linked.island(32771)?);
    Ok(())
}

#[test]
fn compatibility_and_transaction_failure_do_not_retarget_neighbors() -> Result<()> {
    let grid = make_grid(DVec2::ONE, 3, 2)?;
    let compact = mesh_edit(&grid, &[DeleteFace(1), DeleteFace(1)])?;
    assert_eq!(compact.faces[1], grid.faces[3]);
    let mut indexed = EditableMesh::from_polygons(&grid)?;
    assert!(apply_local_edits(&mut indexed, &[DeleteFace(1), DeleteFace(1)]).is_err());
    assert_eq!(indexed.to_polygons()?, grid.mesh);
    let mut generated = grid.clone();
    let before = generated.provenance.len();
    assert!(
        generated
            .apply_edits(
                &[
                    SubdivideFaces {
                        faces: vec![0],
                        levels: 1
                    },
                    MoveVertex {
                        vertex: 0,
                        position: DVec3::NAN
                    }
                ],
                None
            )
            .is_err()
    );
    assert_eq!(generated.provenance.len(), before);
    assert_eq!(generated.mesh, grid.mesh);
    Ok(())
}

#[test]
fn large_grid_transition_crosses_face_chunks_and_survives_republication() -> Result<()> {
    let n = 130u32;
    let vertices = (0..=n)
        .flat_map(|y| (0..=n).map(move |x| DVec3::new(x as f64, y as f64, 0.)))
        .collect();
    let indices = (0..n)
        .flat_map(|y| {
            (0..n).flat_map(move |x| {
                let a = y * (n + 1) + x;
                [[a, a + 1, a + n + 2], [a, a + n + 2, a + n + 1]]
            })
        })
        .collect();
    let mut m = EditableMesh::from_triangles(Arc::new(TriMesh {
        positions: vertices,
        indices,
        ..Default::default()
    }))?;
    m.prepare_queries();
    let all = polykeel_core::Aabb3 {
        min: DVec3::splat(-1.),
        max: DVec3::splat(131.),
    };
    assert!(m.candidates(all, false, 16_384).is_none());
    assert!(m.edge_candidates(all, 16_384).is_none());
    assert!(m.indexed_island(0, 128).is_none());
    assert_eq!(
        m.indexed_island(0, 65_536).unwrap(),
        m.vertex_ids().collect::<Vec<_>>()
    );
    let before = m.clone();
    let f = 32768;
    let original = before.face_vertices(f).unwrap().to_vec();
    // The left edge borders a face in the preceding 32K chunk.
    let edge = (original[0], original[0] + n + 1);
    assert_eq!(m.edge_faces(edge), [f - 2, f + 1]);
    apply_local_edits(
        &mut m,
        &[SubdivideEdges {
            edges: vec![edge],
            levels: 2,
        }],
    )?;
    assert_eq!(m.changed_records(), (3, 2));
    assert_eq!(m.face_vertices(f - 2).unwrap().len(), 6);
    assert_eq!(m.face_vertices(f + 1).unwrap().len(), 6);
    assert_eq!(before.face_vertices(f + 1).unwrap().len(), 3);
    let (surface, _) = polykeel_kernel::indexed_geometry(&m)?;
    assert_eq!(surface.indices.len(), (2 * n * n + 6) as usize);
    let stats = surface.check_manifold_stats()?;
    assert_eq!(stats.boundary_edges, 4 * n as usize);
    assert_eq!(
        stats.non_manifold_edges + stats.inconsistent_winding + stats.degenerate_faces,
        0
    );
    Ok(())
}
