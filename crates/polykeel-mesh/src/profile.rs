use crate::Result;
use polykeel_core::{
    DVec2, DiagnosticCode,
    PolykeelError::{self, InvalidGeometry},
    Tolerance,
};

/// Closed XY rings. The closing point is implicit in normalized profiles.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile2D {
    pub outer: Vec<DVec2>,
    pub holes: Vec<Vec<DVec2>>,
}

fn segments(ring: &[DVec2]) -> impl Iterator<Item = (DVec2, DVec2)> {
    ring.iter()
        .copied()
        .zip(ring.iter().copied().cycle().skip(1))
}

pub(crate) fn signed_area(ring: &[DVec2]) -> f64 {
    segments(ring)
        .map(|(a, b)| (a - ring[0]).perp_dot(b - ring[0]))
        .sum::<f64>()
        * 0.5
}

fn intersects(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    if a.max(b).cmplt(c.min(d)).any() || c.max(d).cmplt(a.min(b)).any() {
        return false;
    }
    let straddles = |u: DVec2, v: DVec2, p: DVec2, q: DVec2| {
        let left = (v - u).perp_dot(p - u);
        let right = (v - u).perp_dot(q - u);
        left == 0. || right == 0. || left.is_sign_positive() != right.is_sign_positive()
    };
    straddles(a, b, c, d) && straddles(c, d, a, b)
}

fn contains(ring: &[DVec2], point: DVec2) -> bool {
    segments(ring)
        .filter(|&(a, b)| {
            (a.y > point.y) != (b.y > point.y) && ((b - a).perp_dot(point - a) > 0.) == (b.y > a.y)
        })
        .count()
        % 2
        == 1
}

pub(crate) fn check_ring(ring: &[DVec2], min_edge: f64) -> Result<()> {
    let n = ring.len();
    if n < 3 {
        return Err(InvalidGeometry("a ring needs three points"));
    }
    for (i, (a, b)) in segments(ring).enumerate() {
        if a.distance(b) < min_edge {
            return Err(InvalidGeometry("edge is too short"));
        }
        let next = ring[(i + 2) % n] - b;
        if (b - a).perp_dot(next) == 0. && (b - a).dot(next) < 0. {
            return Err(InvalidGeometry("backtracking edge"));
        }
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            if intersects(a, b, ring[j], ring[(j + 1) % n]) {
                return Err(PolykeelError::Diagnostic {
                    code: DiagnosticCode::ProfileSelfIntersection,
                    message: "non-adjacent edges intersect".into(),
                });
            }
        }
    }
    let area = signed_area(ring);
    if !area.is_finite() {
        return Err(PolykeelError::NonFinite);
    }
    if area == 0. {
        return Err(InvalidGeometry("zero area ring"));
    }
    Ok(())
}

impl Profile2D {
    /// True only when neither simple ring contains or touches the other.
    /// Used by cutters that support independent caps but no nested holes.
    pub fn rings_disjoint(a: &[DVec2], b: &[DVec2]) -> bool {
        !a.is_empty()
            && !b.is_empty()
            && !contains(a, b[0])
            && !contains(b, a[0])
            && !segments(a).any(|(p, q)| segments(b).any(|(r, s)| intersects(p, q, r, s)))
    }

    pub fn new(outer: Vec<DVec2>, holes: Vec<Vec<DVec2>>) -> Result<Self> {
        let mut profile = Self { outer, holes };
        profile.normalize_winding();
        profile.validate()?;
        Ok(profile)
    }

    /// Returns reversal flags in outer-then-hole order. Keep the starting vertex fixed.
    pub fn normalize_winding(&mut self) -> Vec<bool> {
        std::iter::once(&mut self.outer)
            .chain(&mut self.holes)
            .enumerate()
            .map(|(i, ring)| {
                if ring.len() > 1 && ring.first() == ring.last() {
                    ring.pop();
                }
                let reverse = (signed_area(ring) < 0.) != (i != 0);
                if reverse && ring.len() > 1 {
                    ring[1..].reverse();
                }
                reverse
            })
            .collect()
    }

    pub fn area(&self) -> f64 {
        signed_area(&self.outer).abs()
            - self.holes.iter().map(|h| signed_area(h).abs()).sum::<f64>()
    }

    pub fn validate(&self) -> Result<()> {
        let mut min = DVec2::INFINITY;
        let mut max = DVec2::NEG_INFINITY;
        for &p in self.outer.iter().chain(self.holes.iter().flatten()) {
            if !p.is_finite() {
                return Err(PolykeelError::NonFinite);
            }
            min = min.min(p);
            max = max.max(p);
        }
        let min_edge = 10. * Tolerance::default().at(min.distance(max));
        check_ring(&self.outer, min_edge)?;
        if signed_area(&self.outer) < 0. {
            return Err(InvalidGeometry("outer must be CCW"));
        }
        for (i, hole) in self.holes.iter().enumerate() {
            check_ring(hole, min_edge)?;
            if signed_area(hole) > 0. {
                return Err(InvalidGeometry("holes must be CW"));
            }
            let touches = |other: &[DVec2]| {
                segments(other).any(|(a, b)| segments(hole).any(|(c, d)| intersects(a, b, c, d)))
            };
            if !contains(&self.outer, hole[0]) || touches(&self.outer) {
                return Err(InvalidGeometry("hole must be strictly inside outer"));
            }
            for prev in &self.holes[..i] {
                if touches(prev) || contains(prev, hole[0]) || contains(hole, prev[0]) {
                    return Err(InvalidGeometry("intersecting or nested holes"));
                }
            }
        }
        Ok(())
    }
}
