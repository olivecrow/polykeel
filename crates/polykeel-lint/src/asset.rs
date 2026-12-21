//! Read-only triangle witnesses. Asset identity and intent belong to the engine.
use crate::coplanar::{CoplanarOptions, plane_overlap};
use polykeel_core::{Aabb3, DVec3};
use polykeel_spatial::{MeshBlas, Triangle, overlaps, triangle_crossing_segment, triangle_normal};
use rayon::prelude::*;

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub faces: [usize; 2],
    pub point: DVec3,
    pub half_segment: DVec3,
    /// None for a transverse crossing. Otherwise maximum clipped plane gap.
    pub plane_gap: Option<f64>,
}

pub const CROSSING_EPS: f64 = 1e-9;

/// One BLAS for both inter-shell and intra-shell checks. The source triangle
/// order is the stable tie breaker, independent of the Rayon worker count.
pub fn intersections(blas: &MeshBlas, faces: usize, gap: f64) -> Vec<Hit> {
    let opt = CoplanarOptions {
        max_distance: gap,
        min_area: 1e-16,
        ..Default::default()
    };
    let block = 256;
    let batches: Vec<_> = (0..faces.div_ceil(block))
        .into_par_iter()
        .map(|chunk| {
            let mut rows = vec![];
            for i in chunk * block..faces.min((chunk + 1) * block) {
                let a = blas.triangle(i);
                let bounds = Aabb3::from_points(&a).unwrap();
                let normal = triangle_normal(a);
                if normal == DVec3::ZERO {
                    continue;
                }
                blas.visit_later_faces(i, gap, |j, b| {
                    let pair = [i, j];
                    let nb = triangle_normal(b);
                    if nb == DVec3::ZERO {
                        return;
                    }
                    if normal.dot(nb).abs() >= opt.max_angle_deg.to_radians().cos()
                        && let Some((point, d)) = plane_overlap(a, b, opt)
                    {
                        rows.push(Hit {
                            faces: pair,
                            point,
                            plane_gap: Some(d),
                            half_segment: DVec3::ZERO,
                        });
                    }
                    // An oblique sliver can also be a real crossing.
                    if overlaps(bounds, Aabb3::from_points(&b).unwrap())
                        && let Some([p, q]) = triangle_crossing_segment(a, b, CROSSING_EPS)
                    {
                        rows.push(Hit {
                            faces: pair,
                            point: p.lerp(q, 0.5),
                            half_segment: (q - p) * 0.5,
                            plane_gap: None,
                        });
                    }
                });
            }
            rows.sort_unstable_by_key(|h| (h.faces, h.plane_gap.is_some()));
            rows
        })
        .collect();
    batches.into_iter().flatten().collect()
}

pub fn center([a, b, c]: Triangle) -> DVec3 {
    (a + b + c) / 3.
}

/// A center with all outward samples blocked is a review candidate, never
/// proof of invisibility. Thin sheets and open meshes also need human review.
pub fn occluded_candidates(blas: &MeshBlas, faces: usize) -> Vec<usize> {
    let span = blas.bounds().map_or(1., |b| b.diagonal());
    let bias = (span * 1e-10).max(1e-10);
    (0..faces)
        .into_par_iter()
        .filter(|&i| {
            let tri = blas.triangle(i);
            let n = triangle_normal(tri);
            if n == DVec3::ZERO {
                return false;
            }
            let p = center(tri) + n * bias;
            let blocked = |d| blas.raycast(p, d, span).is_some_and(|h| h.triangle != i);
            if !blocked(n) {
                return false;
            }
            let x = n.any_orthonormal_vector();
            let y = n.cross(x);
            [x, y, -x, -y, x + y, x - y, y - x, -x - y]
                .iter()
                .all(|&v| blocked(n + v * 1.5))
        })
        .collect()
}
