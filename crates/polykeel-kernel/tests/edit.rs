use glam::{DQuat, DVec2 as V2, DVec3 as V};
use polykeel_kernel::*;
use polykeel_mesh::edge_key;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn catmull_clark_common_topology() -> Result<()> {
    let m = make_box(V::ZERO, V::ONE, 0.)?;
    let control = m.mesh.clone();
    let all: BTreeMap<_, _> = m
        .adjacency()?
        .incidence
        .keys()
        .map(|&e| (e, f64::INFINITY))
        .collect();
    let smooth = subdivide_catmull_clark(&m, 1, &BTreeMap::new(), None, false)?;
    let sharp = subdivide_catmull_clark(&m, 1, &all, None, false)?;
    assert_eq!((smooth.vertices.len(), smooth.faces.len()), (26, 24));
    assert!(smooth.vertices[0].distance(V::splat(2. / 9.)) < 1e-12);
    assert_eq!(&sharp.vertices[..8], &m.vertices);
    assert_eq!(sharp.edge_creases.len(), 24);
    let half = all.keys().map(|&k| (k, 0.5)).collect();
    let mid = subdivide_catmull_clark(&m, 1, &half, None, false)?;
    assert!(mid.vertices[0].distance(smooth.vertices[0] * 0.5) < 1e-12);
    assert!(mid.edge_creases.is_empty());
    let weights = [0., 1., 1., 0., 0., 1., 1., 0.];
    let local = subdivide_catmull_clark(&m, 2, &BTreeMap::new(), Some(&weights), false)?;
    assert_eq!(local.vertices[0], m.vertices[0]);
    assert_eq!((local.vertices.len(), local.faces.len()), (98, 96));
    assert!(
        local
            .adjacency()?
            .half_edges
            .iter()
            .all(|e| e.twin.is_some())
    );
    let tris = surface_trimesh(&local)?;
    assert!(tris.check_manifold_stats()?.is_closed_manifold());
    for &(a, b) in local.adjacency()?.incidence.keys() {
        let (p, q) = (local.vertices[a as usize], local.vertices[b as usize]);
        for (i, &r) in local.vertices.iter().enumerate() {
            if i as u32 == a || i as u32 == b {
                continue;
            }
            assert!(
                (r - p).cross(q - p).length() > 1e-10 || (r - p).dot(r - q) >= 0.,
                "T-junction"
            );
        }
    }
    assert_eq!(m.mesh, control);
    Ok(())
}

#[test]
fn deformation_and_fairing() -> Result<()> {
    let m = make_grid(V2::splat(4.), 4, 4)?;
    let preserve = BTreeSet::from([0, 1, 2, 7]);
    let moved = soft_move(
        &m,
        &[12],
        V::Z,
        DQuat::IDENTITY,
        V::ONE,
        V::ZERO,
        2.,
        Falloff::Smoothstep,
        true,
        &preserve,
    )?;
    assert_eq!(moved.vertices[12], V::Z);
    assert_eq!(moved.vertices[11].z, 0.5);
    assert_eq!(moved.vertices[7], m.vertices[7]);
    let fair = fair_mesh(&moved, FairMethod::Taubin, 3, 0.32, None, &preserve)?;
    assert!(fair.vertices[12].z < 1.);
    for &i in &preserve {
        assert_eq!(fair.vertices[i as usize], m.vertices[i as usize]);
    }
    let mask = SpatialFalloffMask {
        shape: MaskShape::Sphere {
            center: V::ZERO,
            radius: 0.8,
        },
        falloff: 1.,
        curve: Falloff::Linear,
        invert: false,
        strength: 1.,
        distance: DistanceMode::Connected,
        preserve,
    };
    let displace = || displace_mesh(&m, 0.1, 1.23, 77, Some(&mask), None);
    let a = displace()?;
    assert_eq!(a, displace()?);
    assert_ne!(a.vertices[12], m.vertices[12]);
    assert_eq!(a.vertices[7], m.vertices[7]);
    Ok(())
}
#[test]
fn welding_and_direct_edit() -> Result<()> {
    let mut p = poly_build(
        &[V::ZERO, V::X, V::Y, V::X + V::Y, V::X * 1.00001, V::Y],
        &[vec![0, 1, 2], vec![4, 3, 5]],
        &[],
    )?;
    let (w, s) = weld_vertices(&p, 0.0001, true, true)?;
    assert_eq!(
        (s.merged_vertices, w.vertices.len(), s.removed_faces),
        (2, 4, 0)
    );
    assert!((s.max_displacement - 0.00001).abs() < 1e-12);
    p.uv_seams.insert((1, 2));
    assert_eq!(weld_vertices(&p, 0.0001, true, true)?.1.merged_vertices, 0);
    let m = make_grid(V2::ONE, 1, 1)?;
    let cut = mesh_edit(
        &m,
        &[
            MeshEdit::ConnectEdge((0, 3)),
            MeshEdit::SplitEdge {
                edge: (0, 3),
                t: 0.5,
            },
        ],
    )?;
    assert_eq!((cut.faces.len(), cut.vertices.len()), (2, 5));
    let raised = mesh_edit(
        &m,
        &[
            MeshEdit::InsetFace {
                face: 0,
                width: 0.1,
            },
            MeshEdit::ExtrudeFace {
                face: 0,
                distance: 0.2,
            },
        ],
    )?;
    assert_eq!(raised.faces.len(), 9);
    assert!(mesh_edit(&m, &[MeshEdit::DeleteVertex(0)]).is_err());
    Ok(())
}
#[test]
fn bevel_shading_and_protection() -> Result<()> {
    let m = make_box(V::ZERO, V::ONE, 0.)?;
    for n in [1, 2, 4] {
        let b = edge_finish(&m, 45., 0.08, n, true, None)?;
        let tri = b.to_trimesh()?;
        assert!(tri.check_manifold_stats()?.is_closed_manifold());
        assert!(tri.signed_volume()? < 1.);
        assert!(tri.corner_normals.iter().all(|n| n.is_normalized()));
        let e = bevel_edges(&m, &BTreeSet::from([edge_key(0, 1)]), 0.1, n)?;
        assert!(e.to_trimesh()?.check_manifold_stats()?.is_closed_manifold());
    }
    let b = edge_finish(
        &m,
        45.,
        0.08,
        3,
        true,
        Some(Breakup {
            amplitude: 0.001,
            scale: 0.05,
            seed: 4,
        }),
    )?;
    assert!(b.to_trimesh()?.check_manifold_stats()?.is_closed_manifold());
    assert!(edge_finish(&m, 30., 0.6, 1, true, None).is_err());
    let a = auto_smooth(&m, 45.)?;
    assert_eq!(
        a.to_trimesh()?.geometry_hash()?,
        m.to_trimesh()?.geometry_hash()?
    );
    Ok(())
}
#[test]
fn curves_frames_and_loft() -> Result<()> {
    let p = CurvePath::CubicBezier([
        V::ZERO,
        V::Y * 0.48,
        V::new(0.24, 0.48, 0.),
        V::new(0.24, 0.32, 0.),
    ]);
    let arm = make_rope(&p, 0.01, 12, 64, 0.)?;
    assert!(
        arm.to_trimesh()?
            .check_manifold_stats()?
            .is_closed_manifold()
    );
    let path = CurvePath::Polyline(vec![V::ZERO, V::Z, V::Z + V::X]);
    let wall = make_curve_wall(&path, 2., 0.2, 2)?;
    assert!(
        wall.to_trimesh()?
            .check_manifold_stats()?
            .is_closed_manifold()
    );
    assert!(wall.vertices.iter().all(|p| p.y == 0. || p.y == 2.));
    let straight = CurvePath::CatmullRom(vec![V::ZERO, V::Z, V::Z * 2.]);
    assert_eq!(straight.sample(8)?.len(), 9);
    let r = make_ribbon(&straight, 1., 0., V::Y, 8, 90.)?;
    assert!((r.vertices[16].x - r.vertices[17].x).abs() < 1e-10);
    #[cfg(feature = "csg-rust")]
    assert!(
        make_tube(&straight, 0.2, 0.1, 12, 8, 30.)?
            .to_trimesh()?
            .check_manifold_stats()?
            .is_closed_manifold()
    );
    let rows: Vec<_> = (0..4)
        .map(|i| {
            [V::ZERO, V::X, V::X + V::Y, V::Y]
                .map(|p| p * (1. + 0.1 * i as f64) + V::Z * i as f64)
                .to_vec()
        })
        .collect();
    let shape = loft(&rows, true, false, Caps::Both)?;
    assert!(
        shape
            .to_trimesh()?
            .check_manifold_stats()?
            .is_closed_manifold()
    );
    Ok(())
}

#[test]
fn subdivision_external_corners_and_features() -> Result<()> {
    let mut m = make_grid(V2::ONE, 1, 1)?.mesh;
    m.external_uvs.insert(
        "uv".into(),
        polykeel_mesh::ExternalUvStream {
            part: polykeel_core::PartId::new("control")?,
            variant: "base".into(),
            topology_hash: m.topology_hash(),
            corner_mapping_hash: m.corner_mapping_hash(),
            values: vec![V2::ZERO, V2::X, V2::ONE, V2::Y],
            corner_indices: vec![0, 1, 2, 3],
        },
    );
    m.edge_creases.insert((0, 1), 2.5);
    m.uv_seams.insert((0, 2));
    m.hard_edges.insert((1, 3));
    let sub = subdivide_catmull_clark(&m, 1, &BTreeMap::new(), None, true)?;
    assert_eq!(sub.faces[0].corners[2].uvs["uv"], V2::splat(0.5));
    assert_eq!(sub.faces[0].corners[1].uvs["uv"], V2::X * 0.5);
    assert_eq!(
        sub.edge_creases.values().copied().collect::<Vec<_>>(),
        vec![1.5, 1.5]
    );
    assert_eq!((sub.uv_seams.len(), sub.hard_edges.len()), (2, 2));
    assert_eq!(&sub.vertices[..4], m.vertices);
    assert_eq!(m.external_uvs["uv"].values.len(), 4);
    assert!(sub.to_trimesh()?.corner_uvs.contains_key("uv"));
    Ok(())
}

#[test]
fn bevel_ring_and_chains() -> Result<()> {
    let cylinder = make_cylinder(V::ZERO, V::Y, 1., 2., 24)?;
    let b = edge_finish(&cylinder, 45., 0.1, 3, true, None)?;
    assert!(b.to_trimesh()?.check_manifold_stats()?.is_closed_manifold());
    let m = make_box(V::ZERO, V::ONE, 0.)?;
    let chain = BTreeSet::from([(0, 1), (1, 2)]);
    for profile in [0., 0.5, 1.] {
        let r = edge_curve(&m, &chain, 0.1, 3, profile)?;
        assert!(r.to_trimesh()?.check_manifold_stats()?.is_closed_manifold());
    }
    Ok(())
}

#[test]
fn reflected_trs_keeps_attributes_and_anchor_frame() -> Result<()> {
    use polykeel_core::{AnchorId, Transform3};
    use polykeel_mesh::AnchorPose;
    let mut g = make_box(V::ZERO, V::ONE, 0.)?;
    g.mesh = smooth_shading(&g)?;
    let edge = edge_key(0, 1);
    g.mesh.uv_seams.insert(edge);
    g.mesh.hard_edges.insert(edge);
    g.mesh.edge_creases.insert(edge, 0.8);
    let anchor = AnchorId::new("socket")?;
    g.mesh.anchors.insert(
        anchor.clone(),
        AnchorPose {
            position: V::X,
            axis: Some(V::Y),
            frame: Some(DQuat::IDENTITY),
        },
    );
    let t = Transform3 {
        translation: V::Z,
        rotation: DQuat::from_rotation_z(0.4),
        scale: V::new(-2., 3., 1.),
    };
    let result = transform(&g, t)?;
    let mat = t.matrix()?;
    for (f, r) in g.faces.iter().zip(&result.faces) {
        assert!(r.vertices.iter().eq(f.vertices.iter().rev()));
        for (a, b) in f.corners.iter().rev().zip(&r.corners) {
            let expected = mat
                .inverse()
                .transpose()
                .transform_vector3(a.normal.unwrap())
                .normalize();
            assert!(expected.distance(b.normal.unwrap()) < 1e-10);
        }
        assert_eq!(f.provenance, r.provenance);
    }
    assert_eq!(g.provenance.records(), result.provenance.records());
    assert_eq!(g.uv_seams, result.uv_seams);
    assert_eq!(g.hard_edges, result.hard_edges);
    assert_eq!(g.edge_creases, result.edge_creases);
    assert!((result.to_trimesh()?.signed_volume()? - 6.).abs() < 1e-9);
    let a = &result.anchors[&anchor];
    assert_eq!(a.position, mat.transform_point3(V::X));
    assert!(a.axis.unwrap().distance(t.rotation * V::Y) < 1e-10);
    assert!(a.axis.unwrap().distance(a.frame.unwrap() * V::Y) < 1e-10);
    Ok(())
}

#[test]
fn concave_and_convex_fillet_on_bracket() -> Result<()> {
    let p = polykeel_mesh::Profile2D::new(
        vec![
            V2::ZERO,
            V2::X * 2.,
            V2::new(2., 1.),
            V2::ONE,
            V2::new(1., 2.),
            V2::Y * 2.,
        ],
        vec![],
    )?;
    let m = extrude_profile(&p, 1., V::Z, Caps::Both, 0., &RoleTags::new())?;
    let inside = edge_key(3, 9);
    for segments in [1, 3] {
        let single = bevel_edges(&m, &BTreeSet::from([inside]), 0.08, segments)?.to_trimesh()?;
        assert!(single.check_manifold_stats()?.is_closed_manifold());
        assert!(single.signed_volume()? > 3.);
        let all = edge_finish(&m, 30., 0.08, segments, true, None)?.to_trimesh()?;
        assert!(all.check_manifold_stats()?.is_closed_manifold());
        assert!((2.8..3.).contains(&all.signed_volume()?));
    }
    Ok(())
}

#[test]
fn bevel_limits_are_per_chain_and_strict_by_default() -> Result<()> {
    let mut m = make_box(V::ZERO, V::ONE, 0.)?;
    let small = make_box(V::X * 2., V::splat(0.2), 0.)?;
    let offset = m.vertices.len() as u32;
    m.mesh.vertices.extend(&small.vertices);
    for mut face in small.mesh.faces {
        for v in &mut face.vertices {
            *v += offset;
        }
        m.mesh.faces.push(face);
    }
    let edges = sharp_edges(&m, 30.)?;
    assert!(matches!(
        edge_curve(&m, &edges, 0.15, 2, 0.5),
        Err(polykeel_core::PolykeelError::Diagnostic {
            code: polykeel_core::DiagnosticCode::ChamferWidthExceeded,
            ..
        })
    ));
    let (out, widths) = bevel(&m, &edges, 0.15, 2, 0.5, None, true)?;
    assert_eq!(widths.len(), 2);
    assert_eq!(widths[0], 0.15);
    assert!(widths[1] > 0. && widths[1] < 0.1);
    assert!(
        out.to_trimesh()?
            .check_manifold_stats()?
            .is_closed_manifold()
    );
    Ok(())
}
