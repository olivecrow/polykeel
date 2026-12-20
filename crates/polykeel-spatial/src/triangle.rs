use polykeel_core::DVec3;

pub type Triangle = [DVec3; 3];

pub fn triangle_normal([a, b, c]: Triangle) -> DVec3 {
    (b - a).cross(c - a).normalize_or_zero()
}

/// Two-sided Möller–Trumbore. Keep the ray parameter in the caller's space.
pub(crate) fn ray_triangle(o: DVec3, d: DVec3, [a, b, c]: Triangle) -> Option<(f64, DVec3)> {
    let (u, v) = (b - a, c - a);
    let p = d.cross(v);
    let det = u.dot(p);
    if det.abs() <= 1e-14 * u.length() * p.length() {
        return None;
    }
    let t = o - a;
    let q = t.cross(u);
    let s = t.dot(p) / det;
    let r = d.dot(q) / det;
    let distance = v.dot(q) / det;
    (s >= -1e-12 && r >= -1e-12 && s + r <= 1. + 1e-12 && distance >= 0.)
        .then_some((distance, DVec3::new(1. - s - r, s, r)))
}

fn nearest_on_segment(p: DVec3, a: DVec3, b: DVec3) -> DVec3 {
    let v = b - a;
    if v == DVec3::ZERO {
        return a;
    }
    a + v * ((p - a).dot(v) / v.length_squared()).clamp(0., 1.)
}

pub fn closest_on_triangle(p: DVec3, [a, b, c]: Triangle) -> DVec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let n = ab.cross(ac);
    let w = n.length_squared();
    let u = ap.cross(ac).dot(n);
    let v = ab.cross(ap).dot(n);
    if w > 0. && u >= 0. && v >= 0. && u + v <= w {
        return p - n * (ap.dot(n) / w);
    }
    [
        nearest_on_segment(p, a, b),
        nearest_on_segment(p, b, c),
        nearest_on_segment(p, c, a),
    ]
    .into_iter()
    .min_by(|a, b| p.distance_squared(*a).total_cmp(&p.distance_squared(*b)))
    .unwrap()
}

#[derive(Clone, Copy, Debug)]
pub struct ClosestPair {
    pub first: DVec3,
    pub second: DVec3,
}
impl ClosestPair {
    pub fn distance(self) -> f64 {
        self.first.distance(self.second)
    }
    pub(crate) fn consider(&mut self, first: DVec3, second: DVec3) {
        if first.distance_squared(second) < self.first.distance_squared(self.second) {
            *self = Self { first, second };
        }
    }
}

/// Exact segment/triangle closest pair, including segments parallel to the plane.
pub fn segment_triangle(a: DVec3, b: DVec3, tri: Triangle) -> ClosestPair {
    let u = b - a;
    if let Some((t, _)) = ray_triangle(a, u, tri)
        && t <= 1.
    {
        let p = a + u * t;
        return ClosestPair {
            first: p,
            second: p,
        };
    }
    let mut best = ClosestPair {
        first: a,
        second: closest_on_triangle(a, tri),
    };
    if a == b {
        return best;
    }
    best.consider(b, closest_on_triangle(b, tri));
    for i in 0..3 {
        let c = tri[i];
        best.consider(nearest_on_segment(c, a, b), c);
        let v = tri[(i + 1) % 3] - c;
        let n = u.cross(v);
        let denom = n.length_squared();
        if denom > 0. {
            let s = (c - a).cross(v).dot(n) / denom;
            let t = (c - a).cross(u).dot(n) / denom;
            if (0.0..=1.).contains(&s) && (0.0..=1.).contains(&t) {
                best.consider(a + u * s, c + v * t);
            }
        }
    }
    best
}

pub fn triangle_distance(a: Triangle, b: Triangle) -> ClosestPair {
    let mut best = ClosestPair {
        first: a[0],
        second: b[0],
    };
    for i in 0..3 {
        for (x, y, swap) in [(a, b, false), (b, a, true)] {
            let p = segment_triangle(x[i], x[(i + 1) % 3], y);
            if swap {
                best.consider(p.second, p.first);
            } else {
                best.consider(p.first, p.second);
            }
            if best.first == best.second {
                return best;
            }
        }
    }
    best
}

/// Midpoint of a positive-length transversal intersection, excluding tangencies.
pub fn triangle_crossing(a: Triangle, b: Triangle, eps: f64) -> Option<DVec3> {
    triangle_crossing_segment(a, b, eps).map(|[p, q]| p.lerp(q, 0.5))
}

/// Both endpoints of a proper crossing. A bounded joint must cover both.
pub fn triangle_crossing_segment(a: Triangle, b: Triangle, eps: f64) -> Option<[DVec3; 2]> {
    let na = triangle_normal(a);
    let nb = triangle_normal(b);
    let axis = na.cross(nb).try_normalize()?;
    let section = |tri: Triangle, origin: DVec3, n: DVec3| {
        let d = tri.map(|p| (p - origin).dot(n));
        if !d.iter().any(|&x| x > eps) || !d.iter().any(|&x| x < -eps) {
            return None;
        }
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        let mut base = DVec3::ZERO;
        for i in 0..3 {
            let j = (i + 1) % 3;
            if (d[i] > 0.) != (d[j] > 0.) {
                base = tri[i].lerp(tri[j], d[i] / (d[i] - d[j]));
                let t = (base - a[0]).dot(axis);
                lo = lo.min(t);
                hi = hi.max(t);
            }
        }
        Some((lo, hi, base))
    };
    let (s, t, p) = section(a, b[0], nb)?;
    let (u, v, _) = section(b, a[0], na)?;
    let (l, h) = (s.max(u), t.min(v));
    (h - l > eps).then(|| [l, h].map(|t| p + axis * (t - (p - a[0]).dot(axis))))
}
