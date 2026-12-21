//! Positive geometric witnesses for triangles vulnerable to sub-pixel loss.
use super::*;
use rayon::prelude::*;

pub(super) fn thin([a, b, c]: [DVec3; 3], pass: &VisibilityPass) -> bool {
    let ab = b - a;
    let ac = c - a;
    let longest2 = ab
        .length_squared()
        .max(ac.length_squared())
        .max((c - b).length_squared());
    let pitch = 2.02 * pass.radius_m() / pass.resolution as f64;
    // Minimum altitude less than two pixels under the full orthographic framing.
    ab.cross(ac).length_squared() < 4. * pitch * pitch * longest2
}

/// Trace toward known interior points from beyond the entire bounding sphere.
/// Accept only the original face as *first hit*, even for two-sided occluders.
/// A ray that misses the mesh entirely never grants visibility.
pub(super) fn protect(f: &Facts, pass: &VisibilityPass, bits: &mut [u8], two_sided: bool) -> usize {
    let distance = 2.1 * pass.radius_m();
    bits.par_iter_mut()
        .enumerate()
        .map(|(id, mask)| {
            if *mask != 0 {
                return 0;
            }
            let tri = f.blas.triangle(id);
            if !thin(tri, pass) {
                return 0;
            }
            let center = lint::center(tri);
            let normal = spatial::triangle_normal(tri);
            if normal == DVec3::ZERO {
                return 0;
            }
            let mut count = 0;
            let mut hit = |pos: DVec3, dir: DVec3| {
                count += 1;
                f.blas
                    .raycast(pos + dir * distance, -dir, distance * 1.000001)
                    .is_some_and(|h| h.triangle == id)
            };
            for sign in [1., -1.].into_iter().take(if two_sided { 2 } else { 1 }) {
                let n = normal * sign;
                if hit(center, n)
                    || tri.into_iter().any(|v| {
                        let radial = (v - center).normalize_or_zero();
                        hit(center.lerp(v, 0.90), (n + radial * 0.45).normalize())
                            || hit(
                                center + (center - v) * 0.45,
                                (n - radial * 0.45).normalize(),
                            )
                    })
                {
                    *mask |= DETAIL;
                    break;
                }
            }
            count
        })
        .sum()
}
