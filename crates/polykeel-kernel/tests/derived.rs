use glam::{DMat4, DVec2 as U, DVec3 as V};
use polykeel_core::{MaterialSlotId, PartId};
use polykeel_kernel::*;
use polykeel_mesh::{ExternalUvStream, TriMesh};

#[test]
fn lod_error_topology_and_features() -> Result<()> {
    let mut sphere = make_icosphere(V::ZERO, 1., 2)?;
    let m = sphere.to_trimesh()?;
    let low = qem_decimate(&m, 160, 0.6, true, true)?;
    println!(
        "QEM {} -> {}, volume {}",
        m.indices.len(),
        low.indices.len(),
        low.signed_volume()?
    );
    assert_eq!(low.indices.len(), 160);
    assert!(low.check_manifold_stats()?.is_closed_manifold());
    assert!((low.signed_volume()? / m.signed_volume()? - 1.).abs() < 0.1);
    assert_eq!(qem_decimate(&m, 160, 0., true, true)?, m);
    assert_eq!(low, qem_decimate(&m, 160, 0.6, true, true)?);
    let mut by_mat = m.clone();
    by_mat.face_materials[0] = MaterialSlotId::new("protect")?;
    let protected = qem_decimate(&by_mat, 140, 0.6, true, true)?;
    for &i in &m.indices[0] {
        assert!(protected.positions.contains(&m.positions[i as usize]));
    }
    let edge = *sphere.adjacency()?.incidence.keys().next().unwrap();
    sphere.mesh.edge_creases.insert(edge, 3.);
    let protected = qem_decimate_poly(&sphere, 140, 0.6, true, true)?;
    for i in [edge.0, edge.1] {
        assert!(protected.positions.contains(&m.positions[i as usize]));
    }
    let grid = make_grid(U::ONE, 6, 6)?.to_trimesh()?;
    let reduced = qem_decimate(&grid, 36, 1., true, true)?;
    assert_eq!(reduced.check_manifold_stats()?.boundary_edges, 24);
    assert!(reduced.indices.len() < grid.indices.len());
    Ok(())
}
#[test]
fn project_and_transform_preserve_source() -> Result<()> {
    let m = make_box(V::ZERO, V::ONE, 0.)?;
    for method in [
        UvMethod::Planar,
        UvMethod::Box,
        UvMethod::Spherical,
        UvMethod::Cylindrical,
        UvMethod::WorldTiled,
    ] {
        let p = uv_project(
            &m,
            "tex",
            method,
            U::ONE,
            V::ZERO,
            V::Z,
            0.,
            Some(DMat4::from_translation(V::ONE)),
        )?;
        let original = p.faces[0].corners[0].uvs["tex"];
        let q = uv_transform(
            &p,
            "tex",
            U::new(2., 3.),
            U::X,
            90.,
            true,
            false,
            U::Y,
            Some(&[0].into()),
        )?;
        assert!(
            q.faces[0].corners[0].uvs["tex"]
                .distance(U::new(1. - 3. * (original.y - 1.), 1. - 2. * original.x))
                < 1e-10
        );
        assert_eq!(q.faces[1], p.faces[1]);
        assert_eq!(
            q.to_trimesh()?.geometry_hash()?,
            m.to_trimesh()?.geometry_hash()?
        );
        assert_eq!(p.faces[0].corners[0].uvs["tex"], original);
    }
    let mut plane = make_grid(U::ONE, 1, 1)?.mesh;
    let stream = ExternalUvStream {
        part: PartId::new("part")?,
        variant: "low".into(),
        topology_hash: plane.topology_hash(),
        corner_mapping_hash: plane.corner_mapping_hash(),
        values: vec![U::ZERO, U::X, U::ONE, U::Y],
        corner_indices: vec![0, 1, 2, 3],
    };
    plane.external_uvs.insert("ext".into(), stream);
    let derived = uv_transform(&plane, "ext", U::ONE, U::X, 0., false, false, U::ZERO, None)?;
    assert_eq!(derived.external_uvs, plane.external_uvs);
    assert_eq!(
        derived.faces[0].corners[1].uvs["ext.transformed"],
        2. * U::X
    );
    assert_eq!(derived.to_trimesh()?.corner_uvs.len(), 2);
    Ok(())
}
#[test]
fn cage_proxy_and_decal() -> Result<()> {
    let m = make_box(V::ZERO, V::new(1., 2., 3.), 0.)?.to_trimesh()?;
    let cage = make_projection_cage(&m, 0.04)?;
    assert_eq!(cage.indices, m.indices);
    assert_eq!(cage.sources, m.sources);
    assert_eq!(cage.topology_hash(), m.topology_hash());
    for (&a, &b) in m.positions.iter().zip(&cage.positions) {
        assert!((a.distance(b) - 0.04).abs() < 1e-12);
    }
    for kind in [
        ProxyKind::Bounds,
        ProxyKind::Box,
        ProxyKind::Capsule,
        ProxyKind::Sphere,
        #[cfg(feature = "csg-rust")]
        ProxyKind::ConvexHull,
    ] {
        let p = make_proxy_collider(&m, kind)?;
        assert!(p.check_manifold_stats()?.is_closed_manifold());
        assert!(p.signed_volume()? >= 6. - 1e-8);
        for &tri in &p.indices {
            let [a, b, c] = tri.map(|i| p.positions[i as usize]);
            let n = (b - a).cross(c - a).normalize();
            assert!(
                m.positions.iter().all(|&q| n.dot(q - a) <= 1e-9),
                "{kind:?} misses source corner"
            );
        }
    }
    let plane = make_grid(U::splat(4.), 1, 1)?.to_trimesh()?;
    let patch = project_decal(&[&plane], DMat4::IDENTITY, V::ONE, 0.01)?;
    assert!((patch.surface_area()? - 1.).abs() < 1e-10);
    assert_eq!(patch.check_manifold_stats()?.boundary_edges, 4);
    assert!(patch.positions.iter().all(|p| p.z == 0.01));
    assert!(patch.corner_uvs.is_empty());
    let patch = project_decal_compat(&[&plane], DMat4::IDENTITY, V::ONE, 0.01, true)?;
    assert!(
        patch.corner_uvs["uv0"]
            .iter()
            .all(|p| p.min_element() >= 0. && p.max_element() <= 1.)
    );
    Ok(())
}
#[test]
fn repair_array_mirror() -> Result<()> {
    let m = TriMesh {
        positions: vec![V::X, V::Y, V::Z, V::ZERO, V::Z, V::ONE],
        indices: vec![[0, 1, 2], [1, 3, 4], [1, 2, 4]],
        ..Default::default()
    };
    let (out, s) = auto_heal(&m, 1e-6)?;
    assert_eq!(
        (s.merged_vertices, s.removed_unused, s.removed_faces),
        (1, 1, 1)
    );
    assert_eq!(out.positions.len(), 4);
    assert_eq!(linear_array(5, V::X)?.len(), 5);
    assert_eq!(grid_array([2, 3, 4], V::ONE)?.len(), 24);
    assert!(grid_array([usize::MAX, 5, 8], V::ONE).is_err());
    let box_mesh = make_box(V::ZERO, V::ONE, 0.)?;
    let reflected = mirror(&box_mesh, V::ZERO, V::X, false)?;
    assert!((reflected.to_trimesh()?.signed_volume()? - 1.).abs() < 1e-12);
    Ok(())
}
#[test]
#[cfg(feature = "csg-rust")]
fn csg_ops_and_cancel() -> Result<()> {
    let a = make_box(V::ZERO, V::ONE, 0.)?.to_trimesh()?;
    let b = make_box(V::X * 0.5, V::ONE, 0.)?.to_trimesh()?;
    for (op, vol) in [
        (CsgOp::Union, 1.5),
        (CsgOp::Subtract, 0.5),
        (CsgOp::Intersect, 0.5),
    ] {
        let c = csg_boolean(op, &a, &[&b], Some("cut"))?;
        assert!((c.signed_volume()? - vol).abs() < 1e-11);
        assert_eq!(c.sources.len(), c.indices.len());
    }
    assert!(
        csg_boolean(CsgOp::Subtract, &a, &[&a], None)?
            .indices
            .is_empty()
    );
    let cancel = polykeel_core::CancelToken::new();
    cancel.cancel();
    assert!(matches!(
        RustManifoldCsg.evaluate(CsgOp::Union, &[], None, &cancel),
        Err(polykeel_core::PolykeelError::Cancelled)
    ));
    Ok(())
}
