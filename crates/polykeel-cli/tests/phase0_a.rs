use manifold_rust::{
    linalg::{Vec3, cross, dot, length},
    manifold::Manifold,
    types::{Error, MeshGL64},
};
use std::collections::BTreeMap;

fn block(size: [f64; 3], offset: [f64; 3]) -> Manifold {
    Manifold::cube(size.into(), false)
        .translate(offset.into())
        .as_original()
}

fn triangle(mesh: &MeshGL64, t: usize) -> [Vec3; 3] {
    mesh.get_tri_verts(t)
        .map(|v| mesh.get_vert_pos(v as usize).into())
}

fn verify(label: &str, inputs: [&Manifold; 2], result: Manifold, volume: f64, area: f64) {
    let output = result.get_mesh_gl64(-1);
    let components = result.decompose().len();
    let mut x1_faces = 0;
    let mut degenerate = 0;
    let mut edges = BTreeMap::new();
    for t in 0..output.num_tri() {
        let [a, b, c] = triangle(&output, t);
        if [a, b, c].iter().all(|p| p.x == 1.0) {
            x1_faces += 1;
        }
        if length(cross(b - a, c - a)) < 1e-12 {
            degenerate += 1;
        }
        let [i, j, k] = output.get_tri_verts(t);
        for (u, v) in [(i, j), (j, k), (k, i)] {
            let entry = edges.entry((u.min(v), u.max(v))).or_insert([0_u32; 2]);
            entry[usize::from(u > v)] += 1;
        }
    }
    let bad_edges = edges.values().filter(|&&count| count != [1, 1]).count();
    println!(
        "{label}: status={:?} V={} A={} components={components} triangles={} x1_faces={x1_faces} degenerate={degenerate} bad_edges={bad_edges} original_id={:?} face_ids={}",
        result.status(),
        result.volume(),
        result.surface_area(),
        output.num_tri(),
        output.run_original_id,
        output.face_id.len()
    );
    assert_eq!(result.status(), Error::NoError);
    assert_eq!(components, 1);
    assert!((result.volume() - volume).abs() < 1e-10);
    assert!((result.surface_area() - area).abs() < 1e-10);
    if label.starts_with("A01") {
        assert_eq!(x1_faces, 0, "internal seam");
    }
    assert_eq!((degenerate, bad_edges), (0, 0));
    assert_eq!(output.face_id.len(), output.num_tri());
    assert_eq!(output.run_index.len(), output.run_original_id.len() + 1);
    assert_eq!(output.run_index[0], 0);
    assert_eq!(
        output.run_index.last().copied(),
        Some(output.tri_verts.len() as u64)
    );
    assert!(output.run_index.is_sorted() && output.run_index.iter().all(|i| i % 3 == 0));
    let sources = inputs.map(|m| (m.original_id() as u32, m.get_mesh_gl64(-1)));
    let mut counts = [0; 2];
    for (&id, range) in output
        .run_original_id
        .iter()
        .zip(output.run_index.windows(2))
    {
        let slot = sources
            .iter()
            .position(|s| s.0 == id)
            .expect("unknown original_id");
        let source = &sources[slot].1;
        for t in range[0] as usize / 3..range[1] as usize / 3 {
            let face = output.face_id[t];
            let original = source
                .face_id
                .iter()
                .position(|&f| f == face)
                .expect("unknown face_id");
            let [a, b, c] = triangle(source, original);
            let normal = cross(b - a, c - a);
            let [p, q, r] = triangle(&output, t);
            let reversed = dot(cross(q - p, r - p), normal) < 0.;
            assert_eq!(reversed, label == "subtract" && slot == 1);
            for point in triangle(&output, t) {
                assert!(
                    dot(point - a, normal).abs() < 1e-10,
                    "incorrect source plane"
                );
            }
            counts[slot] += 1;
        }
    }
    assert_eq!(counts.iter().sum::<usize>(), output.num_tri());
    assert!(counts.iter().all(|&n| n > 0));
    println!("{label}: mapped triangles by input={counts:?}");
}

#[test]
fn touching_ab() {
    let a = block([1.; 3], [0.; 3]);
    let b = block([1.; 3], [1., 0., 0.]);
    verify("A01 A+B", [&a, &b], a.union(&b), 2., 10.);
}

#[test]
fn touching_ba() {
    let a = block([1.; 3], [0.; 3]);
    let b = block([1.; 3], [1., 0., 0.]);
    verify("A01 B+A", [&b, &a], b.union(&a), 2., 10.);
}

#[test]
fn overlapping_union() {
    let a = block([1.; 3], [0.; 3]);
    let b = block([1.; 3], [0.5, 0., 0.]);
    verify("overlap", [&a, &b], a.union(&b), 1.5, 8.);
}

#[test]
fn through_opening() {
    let wall = block([4., 3., 0.5], [0.; 3]);
    let cutter = block([2., 1., 1.], [1., 1., -0.25]);
    let result = wall.difference(&cutter);
    assert_eq!(result.genus(), 1);
    verify("subtract", [&wall, &cutter], result, 5., 30.);
}
