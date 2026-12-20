use crate::{Result, planar::*};
use polykeel_core::{Aabb3, DVec3, DiagnosticCode, PolykeelError::InvalidGeometry};
use polykeel_spatial::{
    AssemblyKey, SceneAssembly, Triangle, clip_polygon, expanded, transform_bounds, triangle_normal,
};

#[derive(Clone, Copy, Debug)]
pub struct CoplanarOptions {
    pub max_distance: f64,
    pub max_angle_deg: f64,
    pub min_area: f64,
    /// World eye position, or exterior rays along the common normal.
    pub view: Option<DVec3>,
}
impl Default for CoplanarOptions {
    fn default() -> Self {
        Self {
            max_distance: 0.0005,
            max_angle_deg: 0.05,
            min_area: 0.0001,
            view: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exposure {
    Exposed,
    Occluded,
    Uncertain,
}

#[derive(Debug, Clone)]
pub struct CoplanarOverlap {
    pub code: Option<DiagnosticCode>,
    pub parts: [AssemblyKey; 2],
    pub area: f64,
    pub witness: DVec3,
    pub normal: DVec3,
    pub distance: f64,
    pub angle_deg: f64,
    pub exposure: Exposure,
}

struct Patch {
    origin: DVec3,
    n: DVec3,
    u: DVec3,
    v: DVec3,
    reversed: bool,
    rings: Shape,
    distance: f64,
    angle_deg: f64,
}
impl Patch {
    fn project(&self, p: DVec3) -> [f64; 2] {
        let d = p - self.origin;
        [d.dot(self.u), d.dot(self.v)]
    }
    fn lift(&self, [x, y]: [f64; 2]) -> DVec3 {
        self.origin + self.u * x + self.v * y
    }
    fn add(&mut self, a: Triangle, b: Triangle, max_gap: f64) {
        let na = triangle_normal(a);
        let nb = triangle_normal(b);
        let gap = |p: DVec3| na.dot(a[0] - p) / na.dot(self.n) - nb.dot(b[0] - p) / nb.dot(self.n);
        let project = |t: Triangle| t.map(|p| self.project(p)).to_vec();
        for overlap in intersection(&project(a), &project(b)) {
            // Intersections of two triangles are convex. Height difference is affine.
            let pts: Vec<_> = overlap[0].iter().map(|&p| self.lift(p)).collect();
            let pts = clip_polygon(&pts, |p| max_gap - gap(p));
            let pts = clip_polygon(&pts, |p| max_gap + gap(p));
            if pts.len() < 3 {
                continue;
            }
            for &p in &pts {
                self.distance = self.distance.max(gap(p).abs());
            }
            self.rings
                .push(pts.iter().map(|&p| self.project(p)).collect());
        }
    }
}

fn add_candidate(patches: &mut Vec<Patch>, a: Triangle, b: Triangle, opt: CoplanarOptions) {
    let na = triangle_normal(a);
    let nb = triangle_normal(b);
    let dot = na.dot(nb).clamp(-1., 1.);
    if dot.abs() < opt.max_angle_deg.to_radians().cos() {
        return;
    }
    let reversed = dot < 0.;
    let n = (na + nb * dot.signum()).normalize();
    let origin = a[0] + n * (nb.dot(b[0] - a[0]) / nb.dot(n) * 0.5);
    let angle_deg = dot.abs().acos().to_degrees();
    if let Some(p) = patches.iter_mut().find(|p| {
        p.reversed == reversed && p.n.dot(n) > 1. - 1e-12 && (p.origin - origin).dot(n).abs() < 1e-8
    }) {
        p.angle_deg = p.angle_deg.max(angle_deg);
        p.add(a, b, opt.max_distance);
    } else {
        let u = n.any_orthonormal_vector();
        let mut patch = Patch {
            origin,
            n,
            u,
            v: n.cross(u),
            reversed,
            rings: vec![],
            distance: 0.,
            angle_deg,
        };
        patch.add(a, b, opt.max_distance);
        if !patch.rings.is_empty() {
            patches.push(patch);
        }
    }
}

/// Triangle evidence for a source asset. Reuse the same gap-clipped
/// intersection as the assembly check, before merging triangles into patches.
pub(crate) fn plane_overlap(
    a: Triangle,
    b: Triangle,
    opt: CoplanarOptions,
) -> Option<(DVec3, f64)> {
    let na = triangle_normal(a);
    let nb = triangle_normal(b);
    let dot = na.dot(nb);
    if dot.abs() < opt.max_angle_deg.to_radians().cos() {
        return None;
    }
    let axis = na + nb * dot.signum();
    // A shared edge or vertex has zero projected area. Reject it before
    // allocating planar rings. Avoid treating coplanar neighbors as overlaps.
    for (x, y) in [(a, b), (b, a)] {
        for i in 0..3 {
            let origin = x[i];
            let edge = x[(i + 1) % 3] - origin;
            let inward = axis.cross(edge) * triangle_normal(x).dot(axis).signum();
            if y.iter()
                .all(|&point| (point - origin).dot(inward) <= inward.length() * 1e-12)
            {
                return None;
            }
        }
    }
    let mut patches = vec![];
    add_candidate(&mut patches, a, b, opt);
    let patch = patches.first()?;
    let ring = patch.rings.first()?;
    if signed_area(ring).abs() <= opt.min_area {
        return None;
    }
    let center = ring.iter().map(|&p| patch.lift(p)).sum::<DVec3>() / ring.len() as f64;
    Some((center, patch.distance))
}

fn visibility(
    scene: &SceneAssembly,
    patch: &Patch,
    shape: &Shape,
    opt: CoplanarOptions,
    span: f64,
) -> (Exposure, DVec3) {
    let mut sample = None;
    let mut tested = false;
    let bias = opt.max_distance + 1e-8;
    for uv in samples(shape) {
        let p = patch.lift(uv.to_array());
        sample = Some(p);
        let eyes = [
            p + patch.n * span,
            p - patch.n * span,
            p + (patch.n + patch.u * 0.4) * span,
            p + (patch.n - patch.v * 0.4) * span,
        ];
        for eye in opt
            .view
            .as_slice()
            .iter()
            .chain(eyes.iter().filter(|_| opt.view.is_none()))
        {
            let ray = p - *eye;
            let cos = -ray.normalize_or_zero().dot(patch.n);
            if cos.abs() <= 1e-9 || (cos < 0. && !patch.reversed) {
                continue;
            }
            let limit = ray.length() - bias / cos.abs();
            if limit <= 0. {
                continue;
            }
            tested = true;
            if scene.tlas.raycast_world(*eye, ray, limit).is_none() {
                if patch.reversed {
                    return (Exposure::Uncertain, p);
                }
                return (Exposure::Exposed, p);
            }
        }
    }
    (
        if tested {
            Exposure::Occluded
        } else {
            Exposure::Uncertain
        },
        sample.unwrap_or(patch.origin),
    )
}

/// Keep occluded evidence for inspection, but only emit a diagnostic for exposed
/// or uncertain patches. The visibility model assumes opaque, single-sided surfaces.
pub fn check_exposed_coplanar(
    scene: &SceneAssembly,
    opt: CoplanarOptions,
) -> Result<Vec<CoplanarOverlap>> {
    if !opt.max_distance.is_finite()
        || opt.max_distance < 0.
        || !(0.0..90.).contains(&opt.max_angle_deg)
        || !opt.min_area.is_finite()
        || opt.min_area < 0.
        || opt.view.is_some_and(|p| !p.is_finite())
    {
        return Err(InvalidGeometry("invalid coplanar policy"));
    }
    let span = scene
        .parts
        .values()
        .map(|p| p.world_aabb)
        .reduce(Aabb3::union)
        .map_or(1., |b| b.diagonal() + 1.);
    let mut out = vec![];
    for (ka, a) in &scene.parts {
        for kb in scene
            .tlas
            .query_aabb_instances(expanded(a.world_aabb, opt.max_distance))
        {
            if &kb < ka {
                continue;
            }
            let b = &scene.parts[&kb];
            let inv = b.matrix().inverse();
            let mut patches = Vec::new();
            for (i, tri) in a.triangles().enumerate() {
                let bounds = expanded(Aabb3::from_points(&tri).unwrap(), opt.max_distance + 1e-10);
                for j in b.blas.query_aabb(transform_bounds(bounds, inv)) {
                    if ka == &kb && j <= i {
                        continue;
                    }
                    add_candidate(&mut patches, tri, b.world_triangle(j), opt);
                }
            }
            for patch in patches {
                for shape in union(&patch.rings) {
                    let area = area(std::slice::from_ref(&shape));
                    if area <= 0. || area < opt.min_area {
                        continue;
                    }
                    let (exposure, witness) = visibility(scene, &patch, &shape, opt, span);
                    out.push(CoplanarOverlap {
                        code: (exposure != Exposure::Occluded)
                            .then_some(DiagnosticCode::ExposedCoplanar),
                        parts: [ka.clone(), kb.clone()],
                        area,
                        witness,
                        normal: patch.n,
                        distance: patch.distance,
                        angle_deg: patch.angle_deg,
                        exposure,
                    });
                }
            }
        }
    }
    Ok(out)
}
