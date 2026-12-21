//! A one-record edit may bypass the transaction only after preflight.
//! Run the same edit under an outer journal to exercise the general path.
use polykeel_core::{DVec3, MaterialSlotId};
use polykeel_kernel::{MeshEdit, MeshEdit::*, Result, apply_local_edits};
use polykeel_mesh::{EditableMesh, PolyFace, PolyMesh, ProvenanceId, TriMesh};
use std::sync::Arc;

fn face(ids: [u32; 3]) -> PolyFace {
    PolyFace {
        vertices: ids.into(),
        corners: vec![],
        material_slot: MaterialSlotId::new("wood").unwrap(),
        face_group: None,
        provenance: ProvenanceId(0),
    }
}

fn grid() -> Arc<TriMesh> {
    let positions = (0..25)
        .map(|v| DVec3::new((v % 5) as f64, (v / 5) as f64, 0.))
        .collect();
    let indices = (0..20)
        .filter(|v| v % 5 != 4)
        .flat_map(|v| [[v, v + 1, v + 6], [v, v + 6, v + 5]])
        .collect();
    Arc::new(TriMesh {
        positions,
        indices,
        ..Default::default()
    })
}

fn compare(a: &mut EditableMesh<'_>, b: &mut EditableMesh<'_>, edit: MeshEdit) -> Result<()> {
    assert!(a.can_commit_directly());
    let edits = &[edit];
    apply_local_edits(a, edits)?;
    b.transaction(
        |work| {
            assert!(!work.can_commit_directly());
            apply_local_edits(work, edits)
        },
        |_, _| Ok(()),
    )?;
    assert_eq!(a.to_polygons()?, b.to_polygons()?);
    assert_eq!(a.next_vertex(), b.next_vertex());
    assert_eq!(a.next_face(), b.next_face());
    assert_eq!(a.triangle_count(), b.triangle_count());
    let ids: Vec<_> = a.vertex_ids().collect();
    for &v in &ids {
        assert_eq!(a.incident_faces(v), b.incident_faces(v));
        let label = b.island(v)?;
        let expected: Vec<_> = ids
            .iter()
            .copied()
            .filter(|&u| b.island(u).unwrap() == label)
            .collect();
        assert_eq!(a.indexed_island(v, 1000), Some(expected));
    }
    Ok(())
}

#[test]
fn preflight_and_journal_keep_the_same_ids_fans_and_components() -> Result<()> {
    let mesh = grid();
    let mut a = EditableMesh::from_triangles(mesh.clone())?;
    let mut b = EditableMesh::from_triangles(mesh)?;
    a.prepare_queries();
    b.prepare_queries();
    let before = a.clone();
    for edit in [
        AddVertex(DVec3::new(0., 7., 0.)),
        AddVertex(DVec3::new(1., 7., 0.)),
        AddVertex(DVec3::new(1., 8., 0.)),
        AddEdge((26, 25)),
        DeleteEdge {
            edge: (26, 25),
            cascade: false,
        },
        AddEdge((25, 26)),
        CreateFace(face([25, 26, 27])),
        AddEdge((24, 27)),
        DeleteEdges {
            edges: vec![(24, 27)],
            cascade: false,
        },
        DeleteFace(32),
        DeleteVertex(25),
        DeleteVertex(26),
        DeleteVertex(27),
        SplitEdge {
            edge: (6, 0),
            t: 0.25,
        },
        SubdivideEdges {
            edges: vec![(4, 3)],
            levels: 1,
        },
        SubdivideFaces {
            faces: vec![12],
            levels: 1,
        },
        DeleteFace(25),
        DeleteEdge {
            edge: (22, 23),
            cascade: true,
        },
        DeleteVertexCascade(16),
    ] {
        compare(&mut a, &mut b, edit)?;
    }
    assert_eq!(a.point(28), Some(DVec3::new(0.75, 0.75, 0.)));
    assert_eq!(before.vertex_count(), 25);
    assert_eq!(before.indexed_island(0, 25), Some((0..25).collect()));
    assert_eq!(before.face_vertices(0), Some(&[0, 1, 6][..]));
    assert_eq!(a.edge_count(), b.edge_count());
    for i in 0..a.edge_count() as u32 {
        assert_eq!(a.edge_at(i), b.edge_at(i));
    }
    Ok(())
}

#[test]
fn direct_rejections_and_late_batch_failures_leave_no_records() -> Result<()> {
    let mut m = EditableMesh::from_triangles(grid())?;
    m.prepare_queries();
    let before = m.to_polygons()?;
    for edits in [
        vec![AddEdge((0, 1))],
        vec![AddVertex(DVec3::NAN)],
        vec![DeleteVertex(12)],
        vec![CreateFace(face([0, 6, 1]))],
        vec![CreateFace(face([0, 1, 2]))],
        vec![SplitEdge {
            edge: (0, 1),
            t: f64::EPSILON,
        }],
        vec![SubdivideFaces {
            faces: vec![44],
            levels: 1,
        }],
        vec![DeleteFace(0), DeleteFace(0)],
        vec![AddVertex(DVec3::Z), AddEdge((26, 25))],
    ] {
        assert!(apply_local_edits(&mut m, &edits).is_err(), "{edits:?}");
        assert_eq!(m.to_polygons()?, before);
        assert_eq!(m.changed_records(), (0, 0));
        assert_eq!((m.next_vertex(), m.next_face()), (25, 32));
    }
    Ok(())
}

#[test]
fn malformed_source_cannot_publish_half_a_cascade() -> Result<()> {
    let mesh = PolyMesh {
        vertices: vec![DVec3::ZERO, DVec3::X, DVec3::Y],
        faces: vec![face([0, 1, 2]), face([2, 2, 1])],
        ..Default::default()
    };
    let mut m = EditableMesh::from_polygons(&mesh)?;
    for edit in [
        DeleteVertexCascade(2),
        SplitEdge {
            edge: (1, 2),
            t: 0.5,
        },
    ] {
        assert!(apply_local_edits(&mut m, &[edit]).is_err());
        assert_eq!(m.changed_records(), (0, 0));
        assert_eq!(m.next_vertex(), 3);
        assert_eq!(m.face_count(), 2);
    }
    Ok(())
}
