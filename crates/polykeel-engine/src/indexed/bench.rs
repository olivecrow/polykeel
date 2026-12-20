//! Opt-in CPU timing harness. See benchmarks/local_edit/README.md.
use super::*;
use k::MeshEdit::*;
use polykeel_mesh::{PolyFace, ProvenanceId};
use std::time::Instant;

#[derive(Default)]
struct Samples(BTreeMap<&'static str, Vec<f64>>);
impl Samples {
    fn time<T>(&mut self, label: &'static str, call: impl FnOnce() -> Result<T>) -> Result<T> {
        let t = Instant::now();
        let result = call()?;
        let us = t.elapsed().as_secs_f64() * 1e6;
        self.0.entry(label).or_default().push(us);
        Ok(result)
    }
    fn edit(
        &mut self,
        m: &mut EditableMesh<'_>,
        label: &'static str,
        edit: k::MeshEdit,
    ) -> Result<()> {
        self.time(label, || k::apply_local_edits(m, &[edit]))
    }
    fn select(
        &mut self,
        p: &IndexedPart,
        q: &QueryRequest,
        label: &'static str,
        expected: &[u32],
    ) -> Result<()> {
        let request = q.clone();
        let result = self.time(label, || p.query(request, Revision(1)))?;
        assert_eq!(result.selections[0].indices, expected);
        Ok(())
    }
}

#[test]
#[ignore = "requires raw positions and triangle buffers"]
fn local_edit_timings() -> Result<()> {
    let n: u32 = std::env::var("PK_GRID_SIZE").unwrap().parse().unwrap();
    assert!(n >= 64);
    let path = PathBuf::from(std::env::var_os("PK_GRID").unwrap());
    let output = PathBuf::from(std::env::var_os("PK_SAMPLES").unwrap());
    let samples = 100;
    let base = (n + 1) * (n + 1);
    let tris = 2 * n * n + 1;
    let mut data = Samples::default();
    let mut session = Session::new();
    let input = IndexedInput {
        part: PartId::new("mesh")?,
        positions: path.join("positions.f64"),
        triangles: path.join("triangles.u32"),
        edges: None,
        prepare: true,
    };
    data.time("prepare", || session.load_indexed(input, false, None))?;
    let p = session.indexed.as_mut().unwrap();
    let query: QueryRequest = serde_json::from_value(json!({
        "kind":"select","part":"mesh","selector":{
            "scope":{"parts":["mesh"]},"domain":"face","guard":{"expected_count":2},
            "where":{"and":[
                {"geometric":{"kind":"island","face":0}},
                {"geometric":{"kind":"bounds","bounds":{"min":[0,0,-0.1],"max":[1,1,0.1]}}},
                {"geometric":{"kind":"normal_within","normal":[0,0,1],"angle_deg":5}},
                {"geometric":{"kind":"area","min":0.49,"max":0.51}}
            ]}
        }
    }))
    .map_err(invalid)?;
    for _ in 0..samples {
        data.select(p, &query, "island_box", &[0, 1])?;
    }
    for i in 0..samples {
        let v = base + 8 + i;
        let e = (base + 3, base + 4);
        let f = PolyFace {
            vertices: vec![base + 5, base + 6, base + 7],
            material_slot: MaterialSlotId::new("default")?,
            corners: vec![],
            face_group: None,
            provenance: ProvenanceId(0),
        };
        data.edit(&mut p.mesh, "add_vertex", AddVertex(DVec3::new(0., 0., 4.)))?;
        data.edit(&mut p.mesh, "add_edge", AddEdge(e))?;
        data.edit(&mut p.mesh, "add_face", CreateFace(f))?;
        assert_eq!(p.mesh.triangle_count(), tris as usize + 1);
        data.edit(&mut p.mesh, "delete_face", DeleteFace((tris + i) as usize))?;
        data.edit(
            &mut p.mesh,
            "delete_edge",
            DeleteEdge {
                edge: e,
                cascade: false,
            },
        )?;
        data.edit(&mut p.mesh, "delete_vertex", DeleteVertex(v))?;
        data.select(p, &query, "island_after_edit", &[0, 1])?;
    }
    for i in 0..samples {
        let (x, y) = (4 + (i % 10) * 5, 4 + (i / 10) * 5);
        let a = (n + 1) * y + x;
        let f = 2 * (n * y + x + 2);
        data.edit(
            &mut p.mesh,
            "subdivide_edge",
            SubdivideEdges {
                edges: vec![(a, a + n + 2)],
                levels: 1,
            },
        )?;
        data.edit(
            &mut p.mesh,
            "subdivide_face",
            SubdivideFaces {
                faces: vec![f],
                levels: 1,
            },
        )?;
        data.select(p, &query, "island_after_split", &[0, 1])?;
    }
    assert_eq!(p.mesh.triangle_count(), (tris + 8 * samples) as usize);
    assert_eq!(p.mesh.vertex_count(), (base + 8 + 4 * samples) as usize);
    if n >= 128 {
        for i in 0..samples {
            let (x, y) = (4 + (i % 10) * 5, 64 + (i / 10) * 5);
            let a = (n + 1) * y + x + 2;
            let v = (n + 1) * (y + 2) + x + 4;
            data.edit(
                &mut p.mesh,
                "delete_interior_face",
                DeleteFace((2 * (n * y + x)) as usize),
            )?;
            data.edit(
                &mut p.mesh,
                "delete_interior_edge",
                DeleteEdge {
                    edge: (a, a + n + 2),
                    cascade: true,
                },
            )?;
            data.edit(
                &mut p.mesh,
                "delete_interior_vertex",
                DeleteVertexCascade(v),
            )?;
            data.select(p, &query, "island_after_delete", &[0, 1])?;
        }
        assert_eq!(p.mesh.triangle_count(), (tris - samples) as usize);
        assert_eq!(p.mesh.vertex_count(), (base + 8 + 3 * samples) as usize);
    }
    let raw = json!({"size":n,"triangles":tris,"final":p.info(),"us":data.0});
    fs::write(output, serde_json::to_vec_pretty(&raw).map_err(invalid)?).map_err(invalid)?;
    Ok(())
}
