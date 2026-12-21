use polykeel_core::{DMat4, DQuat, DVec3 as V};
use polykeel_mesh::TriMesh;
use polykeel_spatial::MeshBlas;

#[test]
fn nearest_uses_world_metric_original_indices_and_inward_tie_break() {
    let mesh = TriMesh {
        positions: vec![V::ZERO, V::X, V::Y, V::X + V::Y],
        indices: vec![[0, 1, 2], [2, 1, 3]],
        ..Default::default()
    };
    let tree = MeshBlas::build(&mesh).unwrap();
    let world = DMat4::from_scale_rotation_translation(
        V::new(-3., 2., 0.5),
        DQuat::from_rotation_y(0.4),
        V::new(3., 1., 4.),
    );
    let n = (world.inverse().transpose().transform_vector3(V::Z)).normalize();
    let point = world.transform_point3(V::new(0.5, 0.5, 0.));
    let probe = point + n * 0.01;
    for (id, hint) in [(0, V::ZERO), (1, V::X + V::Y)] {
        let hit = tree
            .closest_surface(world, probe, n, world.transform_point3(hint), 0.011)
            .unwrap();
        assert_eq!(hit.triangle, id);
        assert!(hit.normal.abs_diff_eq(n, 1e-12));
        assert!(hit.position.abs_diff_eq(point, 1e-12));
        assert!((hit.distance - 0.01).abs() < 1e-12);
        let [a, b, c] = tree.triangle(id).map(|p| world.transform_point3(p));
        let w = hit.barycentric;
        assert!((a * w.x + b * w.y + c * w.z).abs_diff_eq(point, 1e-12));
        assert!(
            tree.closest_surface(world, probe, n, point, 0.009)
                .is_none()
        );
    }
}

#[test]
fn nearest_is_not_minimum_distance_in_unscaled_space() {
    let mesh = TriMesh {
        positions: vec![
            V::X,
            V::X + V::Y,
            V::X + V::Z,
            V::Y * 2.,
            V::Y * 2. + V::X,
            V::Y * 2. + V::Z,
        ],
        indices: vec![[0, 1, 2], [3, 4, 5]],
        ..Default::default()
    };
    let tree = MeshBlas::build(&mesh).unwrap();
    let hit = tree
        .closest_surface(
            DMat4::from_scale(V::new(10., 0.25, 1.)),
            V::ZERO,
            V::X,
            V::ZERO,
            0.5,
        )
        .unwrap();
    assert_eq!(hit.triangle, 1);
    assert_eq!(hit.distance, 0.5);
}
