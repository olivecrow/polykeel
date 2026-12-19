use glam::DVec3 as V;
use polykeel_core::{Aabb3, DiagnosticCode, PolykeelError};
use polykeel_field::{SdfNode::*, *};

#[test]
fn organic_blend() {
    let pier = |s: f64| Capsule {
        start: V::new(0.96 * s, 0.405, 0.),
        end: V::new(0.84 * s, 1.58, 0.),
        radius: 0.385,
    };
    let piers = Union(pier(-1.).into(), pier(1.).into());
    let span = Capsule {
        start: V::new(-0.83, 1.65, 0.),
        end: V::new(0.83, 1.65, 0.),
        radius: 0.447,
    };
    let crown = Sphere {
        center: V::new(0.025, 1.8, 0.03),
        radius: 0.52,
    };
    let opening = Capsule {
        start: V::new(0., 0.96, -0.9),
        end: V::new(0., 0.96, 0.9),
        radius: 0.67,
    };
    let lintel = SmoothUnion {
        k: 0.18,
        a: span.into(),
        b: crown.into(),
    };
    let arch = SmoothUnion {
        k: 0.16,
        a: piers.into(),
        b: lintel.into(),
    };
    let field = SmoothDifference {
        k: 0.09,
        a: arch.into(),
        b: opening.into(),
    };
    let bounds = Aabb3 {
        min: V::new(-1.6, -0.2, -0.8),
        max: V::new(1.6, 2.6, 0.8),
    };
    assert!(matches!(
        extract_surface_nets(&field, bounds, 0.0125, 1_000_000),
        Err(PolykeelError::Diagnostic {
            code: DiagnosticCode::ResourceBudgetExceeded,
            ..
        })
    ));
    assert!(matches!(
        extract_dual_contouring(&field, bounds, 1e-100, usize::MAX),
        Err(PolykeelError::Diagnostic {
            code: DiagnosticCode::ResourceBudgetExceeded,
            ..
        })
    ));
    let mesh = extract_surface_nets(&field, bounds, 0.025, 1_000_000).unwrap();
    let stats = mesh.check_manifold_stats().unwrap();
    println!("OrganicBlend V={} {stats:?}", mesh.positions.len());
    assert!(stats.is_closed_manifold());
    assert!(mesh.signed_volume().unwrap() > 0.);
    assert!(mesh.corner_normals.iter().all(|n| n.is_normalized()));
    let mut edges = vec![Vec::new(); mesh.positions.len()];
    for &[a, b, c] in &mesh.indices {
        for (i, j) in [(a, b), (b, c), (c, a)] {
            edges[i as usize].push(j as usize);
        }
    }
    let mut seen = vec![false; edges.len()];
    let mut stack = vec![0];
    while let Some(i) = stack.pop() {
        if !seen[i] {
            seen[i] = true;
            stack.extend(&edges[i]);
        }
    }
    assert!(seen.iter().all(|&x| x));
}
#[test]
fn hermite_sharp_corner_and_determinism() {
    let field = Box {
        min: V::splat(-0.53),
        size: V::splat(1.06),
    };
    let bounds = Aabb3 {
        min: V::splat(-1.),
        max: V::ONE,
    };
    let extract = |n| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .build()
            .unwrap()
            .install(|| extract_dual_contouring(&field, bounds, 0.1, 8000).unwrap())
    };
    let mesh = extract(1);
    assert_eq!(mesh, extract(4));
    assert!(mesh.check_manifold_stats().unwrap().is_closed_manifold());
    assert!(
        mesh.positions
            .iter()
            .any(|p| p.distance(V::splat(0.53)) < 1e-5)
    );
    let nets = extract_surface_nets(&field, bounds, 0.1, 8000).unwrap();
    assert!(
        !nets
            .positions
            .iter()
            .any(|p| p.distance(V::splat(0.53)) < 0.01)
    );
}
