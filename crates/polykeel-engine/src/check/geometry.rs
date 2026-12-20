//! World-space measurements used only by explicit, opt-in check thresholds.
use super::*;

struct Convex {
    points: Vec<DVec3>,
    normals: Vec<DVec3>,
    edges: Vec<DVec3>,
}
impl Convex {
    fn new(part: &PlacedPart) -> Result<Self> {
        if !part.mesh.check_manifold_stats()?.is_closed_manifold() {
            return Err(invalid(
                "positive penetration tolerance requires closed convex parts",
            ));
        }
        let mut points = Vec::new();
        let mut normals = Vec::new();
        let mut edges = Vec::new();
        let mut planes = vec![];
        for [a, b, c] in part.triangles() {
            let n = (b - a)
                .cross(c - a)
                .try_normalize()
                .ok_or_else(|| invalid("degenerate penetration face"))?;
            points.extend([a, b, c]);
            planes.push((a, n));
            normals.push(n);
            for e in [b - a, c - b, a - c] {
                edges.push(e.normalize());
            }
        }
        let eps = 1e-9 * part.world_aabb.diagonal().max(1.);
        for (a, n) in planes {
            let (lo, hi) = interval(&points, n, a);
            if lo < -eps && hi > eps {
                return Err(invalid(
                    "positive penetration tolerance requires convex parts. Split concave parts or omit tolerance",
                ));
            }
        }
        Ok(Self {
            points,
            normals,
            edges,
        })
    }
}
fn interval(points: &[DVec3], axis: DVec3, origin: DVec3) -> (f64, f64) {
    points
        .iter()
        .map(|&p| (p - origin).dot(axis))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        })
}

/// Minimum separating translation for closed convex polyhedra, including containment.
/// Face normals and edge cross products cover the separating axes.
pub(super) fn convex_depth(a: &PlacedPart, b: &PlacedPart) -> Result<f64> {
    let n = a.mesh.indices.len();
    let m = b.mesh.indices.len();
    // Bound the number of vertex projections, including the convexity test.
    let total = n.saturating_add(m);
    let cost = total.saturating_mul(3).saturating_mul(
        total
            .saturating_mul(2)
            .saturating_add(n.saturating_mul(m).saturating_mul(9)),
    );
    if cost > 50_000_000 {
        return Err(error(
            DiagnosticCode::ResourceBudgetExceeded,
            "penetration tolerance exceeds 50M projections. Use convex proxies",
        ));
    }
    let origin = a.world_aabb.center();
    let (a, b) = (Convex::new(a)?, Convex::new(b)?);
    let mut depth = f64::INFINITY;
    let axes = a
        .normals
        .iter()
        .chain(&b.normals)
        .copied()
        .chain(a.edges.iter().flat_map(|x| {
            b.edges.iter().filter_map(move |y| {
                let cross = x.cross(*y);
                (cross.length_squared() > 1e-24).then(|| cross.normalize())
            })
        }));
    for axis in axes {
        let (a0, a1) = interval(&a.points, axis, origin);
        let (b0, b1) = interval(&b.points, axis, origin);
        depth = depth.min((a1 - b0).min(b1 - a0));
    }
    Ok(depth.max(0.))
}

const SIDE: usize = 384;
/// Two-sided binary coverage, pixel centers, no lighting or other subjects.
fn coverage(part: &PlacedPart, view: &polykeel_render::CameraView) -> Result<Vec<bool>> {
    let vp = view.projection_matrix * view.view;
    let mut mask = vec![false; SIDE * SIDE];
    let mut remaining = 100_000_000usize;
    for tri in part.triangles() {
        let proj = tri.map(|p| vp * p.extend(1.));
        if proj
            .iter()
            .any(|p| !p.is_finite() || p.w <= 0. || p.z < 0. || p.z > p.w)
        {
            return Err(invalid(
                "LOD camera clips depth. Place both variants between the near and far planes",
            ));
        }
        let [a, b, c] =
            proj.map(|p| (p.truncate().truncate() / p.w + DVec2::ONE) * (SIDE as f64 / 2.));
        let lo = a
            .min(b)
            .min(c)
            .floor()
            .clamp(DVec2::ZERO, DVec2::splat(SIDE as f64))
            .as_uvec2();
        let hi = a
            .max(b)
            .max(c)
            .ceil()
            .clamp(DVec2::ZERO, DVec2::splat(SIDE as f64))
            .as_uvec2();
        let area = (b - a).perp_dot(c - a);
        if area.abs() < 1e-12 {
            continue;
        }
        remaining = remaining
            .checked_sub(((hi.x - lo.x) * (hi.y - lo.y)) as usize)
            .ok_or_else(|| {
                error(
                    DiagnosticCode::ResourceBudgetExceeded,
                    "LOD silhouette exceeds 100M sample tests",
                )
            })?;
        for y in lo.y..hi.y {
            for x in lo.x..hi.x {
                let p = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
                if [(a, b), (b, c), (c, a)]
                    .iter()
                    .all(|&(a, b)| (b - a).perp_dot(p - a) * area.signum() >= -1e-10)
                {
                    mask[y as usize * SIDE + x as usize] = true;
                }
            }
        }
    }
    Ok(mask)
}
pub(super) fn silhouette(a: &PlacedPart, b: &PlacedPart, c: &CameraDef) -> Result<f64> {
    if (c.target - c.position)
        .cross(c.up.unwrap_or(DVec3::Y))
        .try_normalize()
        .is_none()
    {
        return Err(invalid(
            "LOD camera needs a nonzero view and independent up vector",
        ));
    }
    let snapshot = inspect::named_camera(
        c,
        a.world_aabb.union(b.world_aabb),
        polykeel_render::CapturePreset::Quick384,
    );
    let view = &snapshot.views[0];
    let (x, y) = (coverage(a, view)?, coverage(b, view)?);
    if !x.contains(&true) {
        return Err(invalid(
            "LOD reference has no visible pixels in this camera",
        ));
    }
    let (mut union, mut changed) = (0usize, 0usize);
    for (&p, &q) in x.iter().zip(&y) {
        union += usize::from(p || q);
        changed += usize::from(p != q);
    }
    Ok(changed as f64 / union as f64)
}
