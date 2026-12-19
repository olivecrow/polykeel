use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::single::SingleFloatOverlay,
};
use polykeel_core::{DVec2, DVec3};

pub type Ring = Vec<[f64; 2]>;
pub type Shape = Vec<Ring>;

pub fn signed_area(ring: &Ring) -> f64 {
    if ring.len() < 3 {
        return 0.;
    }
    let p = DVec2::from_array(ring[0]);
    ring[1..]
        .windows(2)
        .map(|v| (DVec2::from_array(v[0]) - p).perp_dot(DVec2::from_array(v[1]) - p))
        .sum::<f64>()
        * 0.5
}
pub fn area(shapes: &[Shape]) -> f64 {
    shapes.iter().flatten().map(signed_area).sum::<f64>().abs()
}
pub fn push_xz(rings: &mut Shape, points: &[DVec3]) {
    let mut ring: Ring = points.iter().map(|v| [v.x, v.z]).collect();
    let a = signed_area(&ring);
    if a.abs() > 1e-15 {
        if a < 0. {
            ring.reverse();
        }
        rings.push(ring);
    }
}
pub fn union(rings: &Shape) -> Vec<Shape> {
    if rings.is_empty() {
        return vec![];
    }
    rings.overlay_as::<i64>(&Shape::new(), OverlayRule::Subject, FillRule::NonZero)
}
pub fn difference(subject: &Shape, clip: &Shape) -> Vec<Shape> {
    subject.overlay_as::<i64>(clip, OverlayRule::Difference, FillRule::NonZero)
}
pub fn intersection(a: &Ring, b: &Ring) -> Vec<Shape> {
    a.overlay_as::<i64>(b, OverlayRule::Intersect, FillRule::NonZero)
}

/// Midpoints of interior scanline spans, including concave regions with holes.
pub fn samples(shape: &Shape) -> Vec<DVec2> {
    let mut ys = shape.iter().flatten().map(|p| p[1]).collect::<Vec<_>>();
    ys.sort_unstable_by(f64::total_cmp);
    ys.dedup();
    let mut bands = ys.windows(2).collect::<Vec<_>>();
    bands.sort_by(|a, b| (b[1] - b[0]).total_cmp(&(a[1] - a[0])));
    let mut result = Vec::new();
    for band in bands.into_iter().take(3) {
        for t in [0.5, 0.23, 0.77] {
            let y = band[0] + (band[1] - band[0]) * t;
            let mut xs = Vec::new();
            for ring in shape {
                for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                    if (a[1] > y) != (b[1] > y) {
                        xs.push(a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]));
                    }
                }
            }
            xs.sort_unstable_by(f64::total_cmp);
            for w in xs.chunks_exact(2) {
                if w[1] > w[0] {
                    result.push(DVec2::new((w[0] + w[1]) * 0.5, y));
                }
            }
        }
    }
    result
}
