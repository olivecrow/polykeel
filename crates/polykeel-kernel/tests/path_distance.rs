use glam::DVec3 as V;
use polykeel_core::{DiagnosticCode, PolykeelError};
use polykeel_kernel::{CurvePath, FrameMode, PathDistribution::*, PathSampling, Result};

fn settings(distribution: polykeel_kernel::PathDistribution) -> PathSampling {
    PathSampling {
        distribution,
        closed: false,
        tension: 0.,
        tolerance: 0.0005,
        frame: None,
        forward: V::Z,
    }
}

#[test]
fn uneven_open_path_and_decimal_endpoint() -> Result<()> {
    let rail = CurvePath::Polyline(vec![V::ZERO, V::X, V::X + 4. * V::Z]);
    let posts = rail.sample_by_distance(settings(Spacing(1.5)))?;
    assert_eq!(
        posts.iter().map(|p| p.distance).collect::<Vec<_>>(),
        [0., 1.5, 3., 4.5]
    );
    assert_eq!(posts[1].position, V::X + 0.5 * V::Z);
    assert!(posts.iter().all(|p| p.rotation_xyzw.is_none()));
    let three = rail.sample_by_distance(settings(Count(3)))?;
    assert_eq!(
        three.iter().map(|p| p.distance).collect::<Vec<_>>(),
        [0., 2.5, 5.]
    );
    assert_eq!(three[2].position, V::X + 4. * V::Z);
    for mode in [Spacing(6.), Count(1)] {
        let one = rail.sample_by_distance(settings(mode))?;
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].position, V::ZERO);
    }
    let alternating =
        CurvePath::Polyline((0..=4000).map(|i| V::X * (i % 2) as f64 * 0.1).collect());
    let end = alternating.sample_by_distance(settings(Spacing(1.)))?;
    assert_eq!(end.len(), 401);
    assert_eq!(end[400].position, V::ZERO);
    let short = CurvePath::Polyline(vec![V::ZERO, 0.3 * V::X]);
    let all = short.sample_by_distance(settings(Spacing(0.1)))?;
    assert_eq!(all.len(), 4);
    assert_eq!(all[3].position, 0.3 * V::X);
    assert_eq!(
        short.sample_by_distance(settings(Spacing(0.100001)))?.len(),
        3
    );
    Ok(())
}

#[test]
fn square_closes_once_and_uses_unit_bisectors() -> Result<()> {
    let mut corners = vec![V::ZERO, V::X, V::X + V::Z, V::Z];
    for mode in [Count(4), Spacing(1.)] {
        let path = CurvePath::Polyline(corners.clone());
        let posts = path.sample_by_distance(PathSampling {
            frame: Some(FrameMode::Upright),
            closed: true,
            forward: -V::X,
            ..settings(mode)
        })?;
        assert_eq!(posts.len(), 4);
        for (i, p) in posts.iter().enumerate() {
            assert_eq!(p.position, corners[i]);
            let q = p.rotation_xyzw.unwrap();
            assert!((q * V::Y).distance(V::Y) < 1e-12);
            let bisector = (corners[(i + 1) % 4] - corners[(i + 3) % 4]).normalize();
            assert!((q * -V::X).distance(bisector) < 1e-12);
        }
        corners.push(V::ZERO);
    }
    Ok(())
}

#[test]
fn analytic_ten_metre_cubic_and_nonuniform_straight_cubic() -> Result<()> {
    let curve = CurvePath::CubicBezier([V::ZERO, V::Z * 5., (V::X + V::Z) * 5., V::X * 5.]);
    assert_eq!(
        curve.sample_by_distance(settings(Spacing(10.00001)))?.len(),
        1
    );
    let short = curve.sample_by_distance(settings(Spacing(9.99999)))?;
    assert_eq!(short[1].distance, 9.99999);
    assert_ne!(short[1].position, 5. * V::X);
    let posts = curve.sample_by_distance(PathSampling {
        frame: Some(FrameMode::Bishop),
        ..settings(Spacing(0.125))
    })?;
    assert_eq!(posts.len(), 81);
    for (i, p) in posts.iter().enumerate() {
        // This cubic has speed 15(1 - 2t + 2t^2). Invert its exact integral.
        let distance = i as f64 / 8.;
        let (mut low, mut high) = (0., 1.);
        for _ in 0..52 {
            let t = (low + high) / 2.;
            if 15. * t - 15. * t * t + 10. * t * t * t < distance {
                low = t;
            } else {
                high = t;
            }
        }
        let t = high;
        let reference = V::new(5. * t * t * (3. - 2. * t), 0., 15. * t * (1. - t));
        assert!((p.distance - distance).abs() <= 0.0005);
        assert!(p.position.distance(reference) <= 0.0005);
        let tangent = V::new(2. * t * (1. - t), 0., 1. - 2. * t).normalize();
        assert!((p.rotation_xyzw.unwrap() * V::Z).distance(tangent) < 0.0005);
    }
    let straight = CurvePath::CubicBezier([V::ZERO, V::ZERO, V::ZERO, 10. * V::X]);
    for p in straight.sample_by_distance(settings(Count(101)))? {
        assert!((p.position.x - p.distance).abs() <= 0.0005);
    }
    Ok(())
}

#[test]
fn invalid_directions_are_indexed_even_if_spacing_skips_the_joint() {
    let tangent = PathSampling {
        frame: Some(FrameMode::Bishop),
        ..settings(Count(1))
    };
    let reversed = CurvePath::Polyline(vec![V::ZERO, V::X, V::ZERO]);
    let cusp = CurvePath::CubicBezier([V::ZERO, V::X, V::X, V::ZERO]);
    let vertical = CurvePath::Polyline(vec![V::ZERO, V::X, V::X + V::Y]);
    for (path, i, mode) in [
        (&reversed, 1, FrameMode::Bishop),
        (&cusp, 0, FrameMode::Bishop),
        (&vertical, 1, FrameMode::Upright),
    ] {
        let error = path
            .sample_by_distance(PathSampling {
                frame: Some(mode),
                ..tangent
            })
            .unwrap_err();
        assert!(
            matches!(error, PolykeelError::Diagnostic {
            code: DiagnosticCode::SweepDegenerateTangent, ref message
        } if message.contains(&format!("segment {i}"))),
            "{error}"
        );
    }
    let seam = CurvePath::Polyline(vec![V::ZERO, V::X, V::Y]);
    let error = seam
        .sample_by_distance(PathSampling {
            closed: true,
            frame: Some(FrameMode::Upright),
            ..tangent
        })
        .unwrap_err();
    assert!(error.to_string().contains("segment 2"), "{error}");
    assert!(vertical.sample_by_distance(tangent).is_ok());
    assert!(reversed.sample_by_distance(settings(Count(3))).is_ok());
}

#[test]
fn limits_fail_instead_of_returning_partial_results() {
    let curve = CurvePath::CubicBezier([V::ZERO, V::X * 3., V::Y * 4., V::Z * 5.]);
    let too_fine = PathSampling {
        tolerance: 1e-10,
        ..settings(Count(3))
    };
    let error = curve.sample_by_distance(too_fine).unwrap_err();
    assert!(
        matches!(error, PolykeelError::Diagnostic {
        code: DiagnosticCode::ResourceBudgetExceeded, ref message
    } if message.contains("tolerance") && message.contains("cap")),
        "{error}"
    );
    for mode in [
        Spacing(0.),
        Spacing(f64::INFINITY),
        Spacing(1e-30),
        Count(0),
        Count(65_537),
    ] {
        assert!(curve.sample_by_distance(settings(mode)).is_err());
    }
}
