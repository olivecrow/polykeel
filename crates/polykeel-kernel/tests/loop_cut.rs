use polykeel_core::{DVec2, DVec3};
use polykeel_kernel::*;
use polykeel_mesh::edge_key;

#[test]
fn closed_strip_preserves_face_varying_uvs_normals_and_edge_marks() {
    let mut post = make_box(DVec3::ZERO, DVec3::ONE, 0.).unwrap();
    let seed = *post
        .adjacency()
        .unwrap()
        .incidence
        .keys()
        .find(|(a, b)| (post.vertices[*a as usize].y - post.vertices[*b as usize].y).abs() > 0.5)
        .unwrap();
    post.mesh.uv_seams.insert(seed);
    post.mesh.hard_edges.insert(seed);
    post.mesh.edge_creases.insert(seed, 0.75);
    post.mesh = weighted_normals(&post).unwrap();
    post.mesh = uv_project(
        &post,
        "detail",
        UvMethod::Box,
        DVec2::ONE,
        DVec3::ZERO,
        DVec3::Y,
        0.,
        None,
    )
    .unwrap();
    let cut = loop_cut(&post, seed, 0.25, false).unwrap();
    assert!(cut.closed);
    assert_eq!((cut.added_vertices, cut.split_faces), (4, 4));
    let result = &cut.mesh;
    assert_eq!((result.vertices.len(), result.faces.len()), (12, 10));
    let tri = surface_trimesh(result).unwrap();
    assert!(tri.check_manifold_stats().unwrap().is_closed_manifold());
    assert_eq!(tri.indices.len(), 20);
    assert_eq!(
        result.vertices[8],
        post.vertices[seed.0 as usize].lerp(post.vertices[seed.1 as usize], 0.25)
    );
    for end in [seed.0, seed.1] {
        let e = edge_key(8, end);
        assert!(result.hard_edges.contains(&e) && result.uv_seams.contains(&e));
        assert_eq!(result.edge_creases[&e], 0.75);
    }
    let expected = uv_project(
        result,
        "detail",
        UvMethod::Box,
        DVec2::ONE,
        DVec3::ZERO,
        DVec3::Y,
        0.,
        None,
    )
    .unwrap();
    for (f, check) in result.faces.iter().zip(expected.faces) {
        for (a, b) in f.corners.iter().zip(check.corners) {
            assert!(a.normal.unwrap().is_normalized());
            assert_eq!(a.uvs, b.uvs);
        }
    }
    assert_eq!(post.mesh.faces.len(), 6);
}

#[test]
fn open_strips_need_permission_and_non_quads_do_not_partially_split() {
    let mut grid = make_grid(DVec2::ONE, 2, 1).unwrap();
    let edge = *grid
        .adjacency()
        .unwrap()
        .incidence
        .iter()
        .find(|(_, h)| h.len() == 2)
        .unwrap()
        .0;
    assert!(
        loop_cut(&grid, edge, 0.5, false)
            .unwrap_err()
            .to_string()
            .contains("boundary")
    );
    let cut = loop_cut(&grid, edge, 0.5, true).unwrap();
    assert!(!cut.closed);
    assert_eq!((cut.added_vertices, cut.split_faces), (3, 2));
    assert!(loop_cut(&grid, edge, 0., true).is_err());
    assert!(loop_cut(&grid, (99, 100), 0.5, true).is_err());
    let mut f = grid.faces[0].clone();
    let i = f
        .vertices
        .iter()
        .position(|v| ![edge.0, edge.1].contains(v))
        .unwrap();
    f.vertices.remove(i);
    if !f.corners.is_empty() {
        f.corners.remove(i);
    }
    grid.mesh.faces[0] = f;
    let before = grid.mesh.clone();
    assert!(
        loop_cut(&grid, edge, 0.5, true)
            .unwrap_err()
            .to_string()
            .contains("non-quad")
    );
    assert_eq!(before, grid.mesh);
}

#[test]
fn extraordinary_quad_fan_stops_at_a_five_way_pole() {
    let point = |i: f64| {
        let a = std::f64::consts::TAU * i / 5.;
        DVec3::new(a.cos(), 0., a.sin())
    };
    let mut vertices = vec![DVec3::ZERO];
    vertices.extend((0..5).map(|i| point(i as f64)));
    vertices.extend((0..5).map(|i| point(i as f64 + 0.5) * 1.6));
    let quads = (0..5)
        .map(|i| vec![0, i + 1, i + 6, (i + 1) % 5 + 1])
        .collect::<Vec<_>>();
    let fan = poly_build(&vertices, &quads, &[]).unwrap();
    let original = fan.mesh.clone();
    assert!(
        loop_cut(&fan, (0, 1), 0.5, true)
            .unwrap_err()
            .to_string()
            .contains("pole vertex 0")
    );
    assert_eq!(original, fan.mesh);
}
