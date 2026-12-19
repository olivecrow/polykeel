use glam::{DMat4, DVec3 as V};
use polykeel_core::Aabb3;
use polykeel_field::{SdfNode::*, *};

#[test]
fn signed_primitives_and_transform() -> Result<()> {
    let shapes = [
        Sphere {
            center: V::ZERO,
            radius: 1.,
        },
        Capsule {
            start: V::ZERO,
            end: V::ZERO,
            radius: 1.,
        },
        Box {
            min: -V::ONE,
            size: V::splat(2.),
        },
        RoundedBox {
            min: -V::ONE,
            size: V::splat(2.),
            radius: 0.1,
        },
        Cylinder {
            center: V::ZERO,
            axis: V::Y,
            radius: 1.,
            height: 2.,
        },
        Ellipsoid {
            center: V::ZERO,
            radii: V::new(1., 2., 3.),
        },
        Cone {
            center: V::ZERO,
            axis: V::Y,
            bottom_radius: 2.,
            top_radius: 0.,
            height: 2.,
        },
        Plane {
            normal: V::X,
            offset: 1.,
        },
        Transform {
            inv_mat: DMat4::from_scale(V::splat(0.5)),
            scale_bound: 2.,
            child: Sphere {
                center: V::ZERO,
                radius: 0.5,
            }
            .into(),
        },
    ];
    for s in shapes {
        s.validate()?;
        assert!(
            s.eval(V::ZERO) < 0. && s.eval(V::X * 2.) > 0. && s.eval(V::X).abs() < 1e-12,
            "{s:?}"
        );
        assert!(s.gradient(V::X).dot(V::X) > 0.5);
    }
    let torus = Torus {
        center: V::ZERO,
        axis: V::Y,
        major_radius: 1.,
        minor_radius: 0.25,
    };
    assert!(torus.eval(V::ZERO) > 0. && torus.eval(V::X) < 0.);
    Ok(())
}
#[test]
fn booleans_noise_and_grid_boundaries() -> Result<()> {
    let a = Sphere {
        center: V::ZERO,
        radius: 1.,
    };
    let b = Sphere {
        center: V::X,
        radius: 1.,
    };
    let p = V::X * 0.5;
    assert_eq!(Difference(a.clone().into(), b.clone().into()).eval(p), 0.5);
    assert_eq!(
        Intersection(a.clone().into(), b.clone().into()).eval(p),
        -0.5
    );
    assert!(
        (SmoothIntersection {
            k: 0.2,
            a: a.clone().into(),
            b: b.into()
        }
        .eval(p)
            + 0.45)
            .abs()
            < 1e-12
    );
    let noise = |seed| NoiseDisplace {
        amplitude: 0.25,
        freq: 2.,
        octaves: 3,
        seed,
        child: a.clone().into(),
    };
    assert_eq!(noise(5).eval(p), noise(5).eval(p));
    assert_ne!(noise(5).eval(p), noise(6).eval(p));
    let terrain = HeightNoise {
        height: 0.,
        amplitude: 0.2,
        freq: 1.,
        octaves: 3,
        seed: 19,
    };
    let bounds = Aabb3 {
        min: -V::ONE,
        max: V::ONE,
    };
    let patch = extract_surface_nets(&terrain, bounds, 0.125, 4096)?;
    let s = patch.check_manifold_stats()?;
    assert!(s.boundary_edges > 0 && s.non_manifold_edges == 0);
    assert!(patch.corner_normals.iter().all(|n| n.y > 0.));
    let bad = Transform {
        inv_mat: DMat4::ZERO,
        scale_bound: 0.,
        child: a.into(),
    };
    assert!(extract_surface_nets(&bad, bounds, 0.25, 512).is_err());
    Ok(())
}
