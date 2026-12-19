use glam::{DVec2 as V2, DVec3 as V};
use polykeel_kernel::*;
use polykeel_mesh::{Profile2D, TriMesh};
fn closed(m: &TriMesh) -> f64 {
    let stats = m.check_manifold_stats().unwrap();
    assert!(stats.is_closed_manifold(), "{stats:?}");
    let v = m.signed_volume().unwrap();
    assert!(v > 0.);
    v
}
#[test]
#[cfg(feature = "csg-rust")]
fn windowed_wall() -> Result<()> {
    let p = Profile2D::new(
        vec![
            [0., 0.],
            [0.5, 0.],
            [0.5, 2.1],
            [1.5, 2.1],
            [1.5, 0.],
            [4., 0.],
            [4., 3.],
            [0., 3.],
        ]
        .into_iter()
        .map(V2::from)
        .collect(),
        vec![
            vec![[2.2, 0.9], [2.2, 2.1], [3.5, 2.1], [3.5, 0.9]]
                .into_iter()
                .map(V2::from)
                .collect(),
        ],
    )?;
    for d in [V::Z, V::NEG_Z] {
        let wall = extrude_profile(&p, 0.2, d, Caps::Both, 0., &RoleTags::new())?;
        let vol = closed(&wall.to_trimesh()?);
        println!("WindowedWall {vol:.12}");
        assert!((vol - 1.668).abs() < 1e-12);
        for r in ["cap.start", "cap.end", "side"] {
            assert!(wall.provenance.records().iter().any(|v| v.role == r));
        }
    }
    Ok(())
}

#[test]
#[cfg(feature = "csg-rust")]
fn desk_lamp() -> Result<()> {
    let c = V::Y * 0.01;
    let disk = make_disk(c, 0.12, V::Y, 96)?;
    let base = solidify(&disk, SolidifyMode::Planar, 0.02, 0., true)?.to_trimesh()?;
    let cutter = make_cylinder(c + V::X * 0.09, V::Y, 0.006, 0.04, 24)?;
    let seed = cutter.to_trimesh()?;
    let tools = radial_array(c, V::Y, 12, 360., false)?
        .into_iter()
        .map(|t| seed.transformed(t))
        .collect::<Result<Vec<_>>>()?;
    let mut inputs = vec![CsgInput {
        mesh: &base,
        provenance: Some(&disk.provenance),
    }];
    inputs.extend(tools.iter().map(|mesh| CsgInput {
        mesh,
        provenance: Some(&cutter.provenance),
    }));
    let out = RustManifoldCsg.evaluate(
        CsgOp::Subtract,
        &inputs,
        Some("vent_inner"),
        &Default::default(),
    )?;
    let v = closed(&out);
    let genus = 1 + out.indices.len() / 4 - out.positions.len() / 2;
    println!("DeskLamp genus={genus} volume={v}");
    assert_eq!(genus, 12);
    assert!((v - (closed(&base) - 6. * closed(&seed))).abs() < 1e-11);
    let mut slots = std::collections::BTreeSet::new();
    for (&id, &(slot, _)) in out.face_provenance.iter().zip(&out.sources) {
        let r = out.provenance.get(id).unwrap();
        assert_eq!(r.owner.as_str(), "disk");
        assert_eq!(r.tags.iter().any(|t| t == "vent_inner"), slot > 0);
        if slot > 0 {
            slots.insert(slot);
            assert_eq!(r.origin.as_str(), "cylinder.side");
        }
    }
    assert_eq!(slots.len(), 12);
    Ok(())
}

#[test]
fn primitive_topology() -> Result<()> {
    let o = V::ZERO;
    for m in [
        make_box(o, V::ONE, 0.)?,
        make_box(o, V::ONE, 0.12)?,
        make_cylinder(o, V::Y, 1., 2., 16)?,
        make_cone(o, V::X, 0., 1., 2., 12)?,
        make_cone(o, V::Y, 1., 0., 2., 12)?,
        make_sphere(o, 1., 16, 8)?,
        make_capsule(o, V::Z, 1., 3., 16, 3)?,
        make_capsule(o, V::Y, 1., 2., 16, 3)?,
        make_torus(o, V::Y, 2., 1., 20, 12)?,
        make_prism(5, 1., 1.)?,
        make_arch(2., 3., 0.2, 1., 12)?,
        make_arch(2., 1., 0.2, 1., 12)?,
        lathe(
            &[V2::new(1., 0.), V2::new(1., 1.)],
            V::Y,
            135.,
            8,
            true,
            Caps::Both,
            &RoleTags::new(),
        )?,
    ] {
        closed(&m.to_trimesh()?);
        assert!(
            m.faces
                .iter()
                .all(|f| f.face_group.is_some() && m.provenance.get(f.provenance).is_some())
        );
    }
    for l in 0..=5 {
        let s = make_icosphere(o, 1., l)?;
        assert_eq!(s.vertices.len(), 10 * 4usize.pow(l as u32) + 2);
        assert_eq!(s.faces.len(), 20 * 4usize.pow(l as u32));
        closed(&s.to_trimesh()?);
    }
    Ok(())
}
#[test]
fn profile_operations() -> Result<()> {
    let rect = |x: f64| {
        Profile2D::new(
            vec![V2::ZERO, V2::X, V2::ONE, V2::Y]
                .into_iter()
                .map(|v| v + V2::X * x)
                .collect(),
            vec![],
        )
    };
    let a = rect(0.)?;
    let b = rect(0.5)?;
    for (op, area) in [
        (ProfileOp::Union, 1.5),
        (ProfileOp::Difference, 0.5),
        (ProfileOp::Intersection, 0.5),
    ] {
        assert!((profile_boolean(op, &a, &b)?[0].area() - area).abs() < 1e-8);
    }
    assert!((profile_offset(&a, 0.25)?[0].area() - 2.25).abs() < 1e-7);
    assert_eq!(profile_fillet(&a, 0.2, 4)?.outer.len(), 20);
    assert!(extrude_profile(&a, 1., V::Z, Caps::Both, 0.6, &RoleTags::new()).is_err());
    Ok(())
}

#[test]
fn lamp_shade_roles_and_axis_errors() -> Result<()> {
    let profile = [
        [0., -0.008],
        [0.019, -0.008],
        [0.084, -0.11],
        [0.09, -0.11],
        [0.023, 0.],
        [0., 0.],
    ]
    .map(V2::from);
    let tags = RoleTags::from([
        ("lathe.band.2".into(), vec!["shade_rim".into()]),
        ("lathe.band.4".into(), vec!["shade_neck".into()]),
    ]);
    let shade = lathe(&profile, V::Y, 360., 96, true, Caps::Both, &tags)?;
    assert_eq!(shade.vertices.len(), 4 * 96 + 2);
    assert_eq!(shade.vertex_provenance.len(), 2);
    for id in shade.vertex_provenance.values() {
        assert_eq!(shade.provenance.get(*id).unwrap().role, "pole");
    }
    for tag in ["shade_rim", "shade_neck"] {
        assert_eq!(
            shade
                .faces
                .iter()
                .filter(|f| shade
                    .provenance
                    .get(f.provenance)
                    .unwrap()
                    .tags
                    .iter()
                    .any(|s| s == tag))
                .count(),
            96
        );
    }
    closed(&shade.to_trimesh()?);
    for path in [
        vec![V2::Y, V2::ZERO],
        vec![V2::X, V2::Y, V2::ONE],
        vec![V2::X, -V2::X],
    ] {
        assert!(lathe(&path, V::Y, 360., 24, false, Caps::None, &tags).is_err());
    }
    Ok(())
}
#[test]
fn curved_shell_and_mirror_seam() -> Result<()> {
    let r = 0.12;
    let profile = Profile2D::new(
        (0..8)
            .map(|i| V2::from_angle(i as f64 * std::f64::consts::FRAC_PI_4) * r)
            .collect(),
        vec![],
    )?;
    let curve = CurvePath::CubicBezier([V::ZERO, V::Z, V::new(1., 0., 1.), V::new(1., 1., 2.)]);
    let tube = make_curve_shell(&profile, &curve, 0.01, 0., 24)?;
    closed(&tube.to_trimesh()?);
    closed(&make_molding(&profile, &curve, FrameMode::Bishop, 24)?.to_trimesh()?);
    let mut half = make_box(V::ZERO, V::ONE, 0.)?.mesh;
    half.faces
        .retain(|f| f.face_group.as_ref().unwrap().as_str() != "negative_x");
    let mirrored = mirror(&half, V::ZERO, V::X, true)?;
    assert!((closed(&mirrored.to_trimesh()?) - 2.).abs() < 1e-10);
    Ok(())
}
