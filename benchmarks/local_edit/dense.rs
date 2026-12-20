//! Compatibility benchmark shared with the original, pre-indexed kernel.
//! Copy into polykeel-kernel/tests in a throwaway source tree and run with
//! cargo test --release -p polykeel-kernel --test dense -- --ignored
use polykeel_core::{DVec3, MaterialSlotId};
use polykeel_kernel::{MeshEdit, mesh_edit};
use polykeel_mesh::{PolyFace, PolyMesh, ProvenanceId};
use std::{collections::BTreeMap, env, fs, path::PathBuf, time::Instant};

#[test]
#[ignore = "set PK_GRID to grid64 and PK_SAMPLES to a fresh JSON filename"]
fn dense_transactions() {
    let src = PathBuf::from(env::var_os("PK_GRID").unwrap());
    let mut mesh = PolyMesh::default();
    for row in fs::read(src.join("positions.f64"))
        .unwrap()
        .chunks_exact(24)
    {
        let xyz =
            std::array::from_fn(|i| f64::from_le_bytes(row[8 * i..][..8].try_into().unwrap()));
        mesh.vertices.push(DVec3::from_array(xyz));
    }
    let material = MaterialSlotId::new("default").unwrap();
    for row in fs::read(src.join("triangles.u32"))
        .unwrap()
        .chunks_exact(12)
    {
        mesh.faces.push(PolyFace {
            vertices: row
                .chunks_exact(4)
                .map(|i| u32::from_le_bytes(i.try_into().unwrap()))
                .collect(),
            material_slot: material.clone(),
            corners: vec![],
            face_group: None,
            provenance: ProvenanceId(0),
        });
    }
    assert_eq!(mesh.faces.len(), 8193);
    let mut us = BTreeMap::<_, Vec<f64>>::new();
    for i in 0..100 {
        let a = (4 + i / 10 * 5) * 65 + 4 + i % 10 * 5;
        for (label, op, verts, polys) in [
            (
                "add_vertex",
                MeshEdit::AddVertex(DVec3::new(0., 0., 4.)),
                4234,
                8193,
            ),
            ("delete_vertex", MeshEdit::DeleteVertex(4232), 4232, 8193),
            (
                "delete_interior_face",
                MeshEdit::DeleteFace(i as usize + 510),
                4233,
                8192,
            ),
            (
                "subdivide_edge",
                MeshEdit::SplitEdge {
                    edge: (a, a + 66),
                    t: 0.5,
                },
                4234,
                8193,
            ),
        ] {
            let start = Instant::now();
            let output = mesh_edit(&mesh, &[op]).unwrap();
            let dt = start.elapsed().as_secs_f64() * 1e6;
            assert_eq!(output.vertices.len(), verts);
            assert_eq!(output.faces.len(), polys);
            us.entry(label).or_default().push(dt);
        }
    }
    fs::write(env::var_os("PK_SAMPLES").unwrap(), format!("{us:?}")).unwrap();
}
